//! Files and folders: the Windows Search index, a scan of the usual folders where it does not
//! reach, and direct paths.
use super::{Entry, Kind, apps::take, fuzzy, icon};
use crate::bus;
use crate::gfx::{Image, icons};
use std::collections::{HashMap, HashSet};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::System::Com::*;
use windows::Win32::System::Search::*;
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HSTRING, Interface, Result, w};

/// Rows shown for one query.
pub const MAX: usize = 6;
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);

/// Number of the newest query; work for older ones stops early.
static NEWEST: AtomicU64 = AtomicU64::new(0);
type Query = (u64, Option<String>);
static TX: OnceLock<Sender<Query>> = OnceLock::new();

struct Running(ICommandText);
// OLE DB commands may be cancelled from any thread.
unsafe impl Send for Running {}
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

/// An empty query warms up the index. None cancels it when the launcher closes.
pub fn query(q: Option<&str>) {
    let n = NEWEST.fetch_add(1, Ordering::AcqRel) + 1;
    if let Some(c) = &*RUNNING.lock().unwrap_or_else(|e| e.into_inner()) {
        unsafe {
            let _ = c.0.Cancel();
        }
    }
    if let Some(tx) = TX.get() {
        let _ = tx.send((n, q.map(|s| s.trim().to_string())));
    }
}
fn stale(n: u64) -> bool {
    NEWEST.load(Ordering::Acquire) != n
}

#[derive(Clone, Debug)]
struct Hit {
    path: String,
    dir: bool,
    /// Seconds since it was changed.
    age: f64,
}

// ---- Windows Search ----

struct Index {
    create: IDBCreateCommand,
}

const TEXT: usize = 1040;
#[repr(C)]
struct Row {
    status: [u32; 3],
    modified: u64,
    url: [u16; TEXT],
    kind: [u16; 64],
}

impl Index {
    fn open() -> Result<Index> {
        unsafe {
            let init: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
            let mut src = None;
            init.GetDataSource(None, CLSCTX_INPROC_SERVER.0, w!("provider=Search.CollatorDSO.1;EXTENDED PROPERTIES=\"Application=Windows\""), &IDBInitialize::IID, &mut src)?;
            let db: IDBInitialize = src.ok_or_else(windows::core::Error::empty)?.cast()?;
            db.Initialize()?;
            let create = db.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID)?.cast()?;
            Ok(Index { create })
        }
    }

    fn run(&self, sql: &str, n: u64) -> Result<Vec<Hit>> {
        unsafe {
            let cmd: ICommandText = self.create.CreateCommand(None, &ICommandText::IID)?.cast()?;
            cmd.SetCommandText(&DBGUID_DEFAULT, &HSTRING::from(sql))?;
            *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running(cmd.clone()));
            let mut out = None;
            let r = if stale(n) { Ok(()) } else { cmd.Execute(None, &IRowset::IID, None, None, Some(&mut out)) };
            *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = None;
            r?;
            let Some(rows) = out else { return Ok(vec![]) };
            let rows: IRowset = rows.cast()?;
            Self::read(&rows, n)
        }
    }

    unsafe fn read(rows: &IRowset, n: u64) -> Result<Vec<Hit>> {
        let col = |i: usize, value: usize, ty: u16, len: usize| DBBINDING {
            iOrdinal: i,
            obValue: value,
            obLength: 0,
            obStatus: std::mem::offset_of!(Row, status) + (i - 1) * 4,
            pTypeInfo: ManuallyDrop::new(None),
            pObject: std::ptr::null_mut(),
            pBindExt: std::ptr::null_mut(),
            dwPart: (DBPART_VALUE.0 | DBPART_STATUS.0) as u32,
            dwMemOwner: DBMEMOWNER_CLIENTOWNED.0 as u32,
            eParamIO: DBPARAMIO_NOTPARAM.0 as u32,
            cbMaxLen: len,
            dwFlags: 0,
            wType: ty,
            bPrecision: 0,
            bScale: 0,
        };
        let binds = [
            col(1, std::mem::offset_of!(Row, url), DBTYPE_WSTR.0 as u16, TEXT * 2),
            col(2, std::mem::offset_of!(Row, kind), DBTYPE_WSTR.0 as u16, 128),
            col(3, std::mem::offset_of!(Row, modified), DBTYPE_FILETIME.0 as u16, 8),
        ];
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        let mut hits = vec![];
        unsafe {
            let acc: IAccessor = rows.cast()?;
            let mut h = HACCESSOR::default();
            acc.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, binds.len(), binds.as_ptr(), size_of::<Row>(), &mut h, None)?;
            let mut row: Box<Row> = Box::new(std::mem::zeroed());
            loop {
                let mut handles = [0usize; 32];
                // Only the first pointer is read; the length of the slice sets the row count.
                let mut to = [handles.as_mut_ptr(); 32];
                let mut got = 0usize;
                let _ = rows.GetNextRows(0, 0, &mut got, &mut to);
                for r in &handles[..got] {
                    if rows.GetData(*r, h, &mut *row as *mut Row as _).is_ok() && row.status[0] == DBSTATUS_S_OK.0 as u32 {
                        let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
                        let url = text(&row.url);
                        let Some(p) = url.strip_prefix("file:") else { continue };
                        let dir = row.status[1] == DBSTATUS_S_OK.0 as u32 && text(&row.kind).eq_ignore_ascii_case("directory");
                        let age = if row.status[2] == DBSTATUS_S_OK.0 as u32 { now - (row.modified as f64 / 1e7 - 11_644_473_600.0) } else { 1e9 };
                        hits.push(Hit { path: p.trim_start_matches("///").replace('/', "\\"), dir, age: age.max(0.0) });
                    }
                }
                if got > 0 {
                    let _ = rows.ReleaseRows(got, handles.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
                }
                if got < handles.len() || stale(n) {
                    break;
                }
            }
            let _ = acc.ReleaseAccessor(h, None);
        }
        Ok(hits)
    }
}

const ROWS: usize = 80;

/// Index query for names containing words that start with each part of `q`, below `scope`.
fn sql(q: &str, scope: &[PathBuf]) -> Option<String> {
    let words: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(6).map(|w| format!("\"{w}*\"")).collect();
    if words.is_empty() {
        return None;
    }
    let scope: Vec<String> = scope.iter().map(|p| format!("SCOPE='file:{}'", p.to_string_lossy().replace('\\', "/").replace('\'', "''"))).collect();
    let scope = if scope.is_empty() { "SCOPE='file:'".to_string() } else { format!("({})", scope.join(" OR ")) };
    // Sorting the many matches of a short word by date is slow; by index time it is not.
    let order = if q.chars().count() < 3 { "System.Search.GatherTime" } else { "System.DateModified" };
    Some(format!(
        "SELECT TOP {ROWS} System.ItemUrl, System.ItemType, System.DateModified FROM SystemIndex WHERE {scope} AND CONTAINS(System.FileName, '{}') ORDER BY {order} DESC",
        words.join(" AND ")
    ))
}

// ---- scan ----

fn known(id: &GUID) -> Option<PathBuf> {
    take(unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }).map(PathBuf::from)
}
fn usual_folders() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads].iter().filter_map(known).collect();
    v.dedup();
    v
}
/// Folders the index leaves out, or all of them if it is off.
fn outside_index(folders: Vec<PathBuf>, index: bool) -> Vec<PathBuf> {
    if !index {
        return folders;
    }
    let scope =
        unsafe { CoCreateInstance::<_, ISearchManager>(&CSearchManager, None, CLSCTX_ALL).and_then(|m| m.GetCatalog(w!("SystemIndex"))).and_then(|c| c.GetCrawlScopeManager()) };
    let Ok(scope) = scope else { return folders };
    folders.into_iter().filter(|f| !unsafe { scope.IncludedInCrawlScope(&HSTRING::from(format!("file:///{}\\", f.display()))) }.is_ok_and(|b| b.as_bool())).collect()
}

fn skip_folder(name: &str) -> bool {
    name.starts_with(['.', '$']) || matches!(name.to_lowercase().as_str(), "node_modules" | "target" | "__pycache__" | "appdata" | "venv" | "obj" | "bin")
}

/// Breadth-first listing, limited in depth, count and time.
fn scan(roots: &[PathBuf], n: Option<u64>) -> Vec<Hit> {
    use std::os::windows::fs::MetadataExt;
    let (start, now) = (Instant::now(), SystemTime::now());
    let mut out = vec![];
    let mut level: Vec<PathBuf> = roots.to_vec();
    for _ in 0..5 {
        let mut next = vec![];
        for d in level {
            if out.len() > 60_000 || start.elapsed() > Duration::from_secs(3) || n.is_some_and(stale) {
                return out;
            }
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let Ok(m) = e.metadata() else { continue };
                // Hidden or system.
                if m.file_attributes() & 6 != 0 {
                    continue;
                }
                let p = e.path();
                let age = m.modified().ok().and_then(|t| now.duration_since(t).ok()).map_or(0.0, |d| d.as_secs_f64());
                if m.is_dir() && !m.is_symlink() && !skip_folder(&e.file_name().to_string_lossy()) {
                    next.push(p.clone());
                }
                out.push(Hit { path: p.to_string_lossy().into_owned(), dir: m.is_dir(), age });
            }
        }
        level = next;
    }
    out
}

// ---- direct paths ----

/// "c:\win", "~\doc", "%temp%": the folder to list and what its entries must start with.
fn as_path(q: &str) -> Option<(PathBuf, String)> {
    let q = q.trim_matches('"').replace('/', "\\");
    let b = q.as_bytes();
    let q = if q == "~" || q.starts_with("~\\") {
        format!("{}{}", std::env::var("USERPROFILE").ok()?, &q[1..])
    } else if let Some((var, rest)) = q.strip_prefix('%').and_then(|r| r.split_once('%')) {
        std::env::var(var).ok()? + rest
    } else if b.len() >= 3 && b[0].is_ascii_alphabetic() && &q[1..3] == ":\\" || q.starts_with("\\\\") && q.matches('\\').count() > 3 {
        q
    } else {
        return None;
    };
    match q.rsplit_once('\\') {
        Some((d, name)) if !d.is_empty() => Some((PathBuf::from(format!("{d}\\")), name.to_lowercase())),
        _ => Some((PathBuf::from(q), String::new())),
    }
}
fn browse(q: &str) -> Option<Vec<Hit>> {
    let (dir, start) = as_path(q)?;
    let mut v: Vec<Hit> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(5000)
        .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(&start))
        .map(|e| Hit { path: e.path().to_string_lossy().into_owned(), dir: e.path().is_dir(), age: 0.0 })
        .collect();
    v.sort_by_key(|h| (h.path.len() != dir.as_os_str().len() + start.len(), !h.dir, h.path.to_lowercase()));
    if start.is_empty() && dir.is_dir() {
        v.insert(0, Hit { path: dir.to_string_lossy().trim_end_matches('\\').to_string() + if dir.parent().is_none() { "\\" } else { "" }, dir: true, age: 0.0 });
    }
    v.truncate(MAX);
    Some(v)
}

// ---- ranking ----

fn file_name(p: &str) -> &str {
    p.trim_end_matches('\\').rsplit('\\').next().filter(|n| !n.is_empty()).unwrap_or(p)
}

fn rank(q: &fuzzy::Query, h: &Hit, home: &str) -> Option<f32> {
    let name = file_name(&h.path);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !h.dir && !s.is_empty() => (s, e.to_lowercase()),
        _ => (name, String::new()),
    };
    let s = fuzzy::best(fuzzy::score(q, stem), fuzzy::score(q, name))?;
    let low = h.path.to_lowercase();
    let inner = low.get(..low.len() - name.len().min(low.len())).unwrap_or("");
    if ext == "lnk" && inner.contains("\\start menu\\") {
        return None;
    }
    let mut pts = s;
    pts += match h.age / 86400.0 {
        d if d < 2.0 => 90.0,
        d if d < 14.0 => 60.0,
        d if d < 90.0 => 25.0,
        _ => 0.0,
    };
    if [
        "\\appdata\\",
        "\\node_modules\\",
        "\\.git\\",
        "\\target\\",
        "\\$recycle.bin\\",
        "\\windows\\",
        "\\programdata\\",
        "\\program files",
        "\\site-packages\\",
        "\\.cargo\\",
        "\\.vscode\\",
    ]
    .iter()
    .any(|d| low.contains(d))
    {
        pts -= 320.0;
    }
    if !home.is_empty() && low.starts_with(home) {
        pts += 30.0;
    }
    if matches!(ext.as_str(), "dll" | "tmp" | "log" | "sys" | "pdb" | "obj" | "cache" | "lock" | "ini" | "dat") {
        pts -= 120.0;
    }
    pts += if h.dir { 20.0 } else { 0.0 };
    pts -= low.matches('\\').count() as f32 * 6.0;
    (pts > 150.0).then_some(pts)
}

/// "~\Documents\Work" for the row under a file name.
fn place(path: &str, home: &str) -> String {
    let dir = Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if !home.is_empty() && dir.to_lowercase().starts_with(home) && dir.is_char_boundary(home.len()) && matches!(dir.as_bytes().get(home.len()), None | Some(b'\\')) {
        return format!("~{}", &dir[home.len()..]);
    }
    dir
}

fn best(q: &str, mut hits: Vec<Hit>, home: &str) -> Vec<Hit> {
    let k = fuzzy::Query::new(q);
    let mut seen = HashSet::new();
    hits.retain(|h| seen.insert(h.path.to_lowercase()));
    let mut r: Vec<(f32, Hit)> = hits.into_iter().filter_map(|h| Some((rank(&k, &h, home)?, h))).collect();
    r.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.len().cmp(&b.1.path.len())));
    // Copies of one name crowd out everything else.
    let mut names: HashMap<String, u32> = HashMap::new();
    r.retain(|(_, h)| {
        let n = names.entry(file_name(&h.path).to_lowercase()).or_default();
        *n += 1;
        *n <= 2
    });
    r.into_iter().map(|r| r.1).collect()
}

// ---- service ----

struct Files {
    index: Option<Index>,
    retry: Instant,
    /// Cached listing of `roots`.
    listing: Vec<Hit>,
    listed: Option<Instant>,
    roots: Vec<PathBuf>,
    usual: Vec<PathBuf>,
    icons: HashMap<String, Image>,
    /// Last seen thumbnails, shown until they are loaded again.
    previews: HashMap<String, Image>,
    home: String,
}

impl Files {
    fn new() -> Files {
        Files {
            index: None,
            retry: Instant::now(),
            listing: vec![],
            listed: None,
            roots: vec![],
            usual: usual_folders(),
            icons: HashMap::new(),
            previews: HashMap::new(),
            home: std::env::var("USERPROFILE").unwrap_or_default().to_lowercase(),
        }
    }
    /// Connects to the index and lists what it does not cover.
    fn prepare(&mut self, n: Option<u64>) {
        if self.index.is_none() && Instant::now() >= self.retry {
            self.index = Index::open().inspect_err(|e| crate::log!("search index: {:x}", e.code().0)).ok();
            self.retry = Instant::now() + Duration::from_secs(60);
            self.roots = outside_index(self.usual.clone(), self.index.is_some());
            self.listed = None;
        }
        if !self.roots.is_empty() && self.listed.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            let l = scan(&self.roots, n);
            if n.is_none_or(|n| !stale(n)) {
                self.listing = l;
                self.listed = Some(Instant::now());
            }
        }
    }
    fn find(&mut self, q: &str, n: u64) -> Vec<Hit> {
        if let Some(h) = browse(q) {
            return h;
        }
        self.prepare(Some(n));
        let mut hits = vec![];
        if let (Some(ix), Some(text)) = (&self.index, sql(q, &[])) {
            match ix.run(&text, n) {
                Ok(h) => {
                    hits = h;
                    // Too many matches to see them all: make sure the user's own folders are covered.
                    let own = hits.iter().filter(|h| self.usual.iter().any(|u| Path::new(&h.path).starts_with(u))).count();
                    if hits.len() >= ROWS
                        && own < MAX
                        && !self.usual.is_empty()
                        && let Some(own) = sql(q, &self.usual).and_then(|t| ix.run(&t, n).ok())
                    {
                        hits.extend(own);
                    }
                }
                Err(_) if stale(n) => return vec![],
                Err(e) => {
                    crate::log!("search index: {:x}", e.code().0);
                    self.index = None;
                    self.retry = Instant::now() + Duration::from_secs(60);
                    self.roots = self.usual.clone();
                    self.listed = None;
                    self.prepare(Some(n));
                }
            }
        }
        let k = fuzzy::Query::new(q);
        hits.extend(self.listing.iter().filter(|h| fuzzy::score(&k, file_name(&h.path)).is_some_and(|s| s > 450.0)).cloned());
        // The index remembers files that are gone.
        best(q, hits, &self.home).into_iter().take(60).filter(|h| Path::new(&h.path).exists()).take(MAX).collect()
    }
    fn icon(&mut self, path: &str, dir: bool) -> Option<Image> {
        let key = icon_key(path, dir);
        if let Some(i) = self.icons.get(&key) {
            return Some(i.clone());
        }
        if self.icons.len() > 400 {
            self.icons.clear();
        }
        let i = icon::path(path)?;
        self.icons.insert(key, i.clone());
        Some(i)
    }
    fn answer(&mut self, q: String, n: u64) {
        let hits = self.find(&q, n);
        let mut rows = vec![];
        for h in hits {
            if stale(n) {
                return;
            }
            rows.push(Entry {
                title: file_name(&h.path).to_string(),
                sub: place(&h.path, &self.home),
                icon: self.previews.get(&h.path).or_else(|| self.icons.get(&icon_key(&h.path, h.dir))).cloned(),
                glyph: if h.dir { icons::FOLDER } else { icons::FILE },
                kind: if h.dir { Kind::Folder } else { Kind::File },
                target: h.path.clone(),
                path: h.path,
            });
        }
        if stale(n) {
            return;
        }
        let list: Vec<(String, bool, bool)> = rows.iter().map(|r| (r.path.clone(), r.kind == Kind::Folder, r.icon.is_none())).collect();
        let asked = q.clone();
        bus::post(move |s| {
            s.search.query = q;
            s.search.results = rows;
        });
        // Icons and then previews follow, as they take a while.
        let show = |path: &str, img: Image| {
            let (asked, path) = (asked.clone(), path.to_string());
            bus::post(move |s| {
                if s.search.query == asked
                    && let Some(r) = s.search.results.iter_mut().find(|r| r.path == path)
                {
                    r.icon = Some(img);
                }
            });
        };
        for (p, dir, _) in list.iter().filter(|l| l.2) {
            if stale(n) {
                return;
            }
            if let Some(i) = self.icon(p, *dir) {
                show(p, i);
            }
        }
        for (p, _, _) in list.iter().filter(|l| !l.1 && has_preview(&l.0)) {
            if stale(n) {
                return;
            }
            if let Some(i) = icon::thumbnail(p) {
                if self.previews.len() > 100 {
                    self.previews.clear();
                }
                self.previews.insert(p.clone(), i.clone());
                show(p, i);
            }
        }
    }
}

/// Icons are shared by file type, except where files have their own.
fn icon_key(path: &str, dir: bool) -> String {
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if dir || matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "msi" | "scr" | "appref-ms") { path.to_lowercase() } else { format!(".{ext}") }
}

fn has_preview(p: &str) -> bool {
    let e = Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(e.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" | "mp4" | "mov" | "mkv" | "webm" | "avi" | "psd" | "svg")
}

pub fn start() {
    let (tx, rx): (_, Receiver<Query>) = channel();
    let _ = TX.set(tx);
    crate::services::spawn("files", move || {
        let mut files = None;
        while let Ok(mut m) = rx.recv() {
            // Only the newest query matters.
            while let Ok(later) = rx.try_recv() {
                m = later;
            }
            if stale(m.0) {
                continue;
            }
            let Some(q) = m.1.filter(|_| crate::config::get().launcher.files) else {
                files = None;
                continue;
            };
            let f = files.get_or_insert_with(Files::new);
            match q.chars().count() {
                0 => f.prepare(Some(m.0)),
                1 if q != "~" => {}
                _ => f.answer(q, m.0),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(p: &str) -> Hit {
        Hit { path: p.into(), dir: false, age: 1e9 }
    }

    #[test]
    fn query_text_is_safe() {
        assert!(sql("a'b\"c; drop", &[]).unwrap().contains("'\"a*\" AND \"b*\" AND \"c*\" AND \"drop*\"'"));
        assert_eq!(sql("' \" *", &[]), None);
        assert!(sql("abc", &["C:\\it's".into(), "D:\\x".into()]).unwrap().contains("(SCOPE='file:C:/it''s' OR SCOPE='file:D:/x')"));
    }
    #[test]
    fn paths() {
        assert_eq!(as_path("c:\\win"), Some(("c:\\".into(), "win".into())));
        assert_eq!(as_path("C:/Windows/"), Some(("C:\\Windows\\".into(), "".into())));
        assert_eq!(as_path("c"), None);
        assert_eq!(as_path("c:"), None);
        assert_eq!(as_path("18%"), None);
        assert_eq!(as_path("%nope%"), None);
        assert!(as_path("~").is_some());
        assert_eq!(as_path("é:\\x"), None);
        let w = browse("c:\\windows").unwrap();
        assert!(w[0].dir && w[0].path.eq_ignore_ascii_case("c:\\windows"));
    }
    #[test]
    fn ranking() {
        let r = best(
            "report",
            vec![
                hit("C:\\Users\\a\\AppData\\Local\\report.txt"),
                hit("C:\\Users\\a\\Documents\\Report 2026.docx"),
                hit("C:\\Users\\a\\Documents\\my report.docx"),
                hit("C:\\Users\\a\\Documents\\other.docx"),
            ],
            "c:\\users\\a",
        );
        let names: Vec<_> = r.iter().map(|h| file_name(&h.path)).collect();
        assert_eq!(names, ["Report 2026.docx", "my report.docx", "report.txt"]);
    }
    #[test]
    fn places() {
        assert_eq!(place("C:\\Users\\a\\Documents\\x.txt", "c:\\users\\a"), "~\\Documents");
        assert_eq!(place("C:\\Users\\ab\\x.txt", "c:\\users\\a"), "C:\\Users\\ab");
        assert_eq!(place("D:\\x.txt", "c:\\users\\a"), "D:\\");
    }
    #[test]
    #[ignore = "reads this machine"]
    fn live_search() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut f = Files::new();
        let t = Instant::now();
        f.prepare(None);
        println!("ready in {:?}: index {}, {} of {} folders outside it, {} entries listed", t.elapsed(), f.index.is_some(), f.roots.len(), f.usual.len(), f.listing.len());
        for q in ["re", "read", "readme", "image", "main rs", "png", "zzqqxx"] {
            let t = Instant::now();
            let raw = f.index.as_ref().map(|i| i.run(&sql(q, &[]).unwrap(), 0));
            let ran = t.elapsed();
            let raw = raw.map(|r| r.map_err(|e| e.code())).transpose();
            let h = raw.as_ref().ok().and_then(|r| r.as_ref()).cloned().unwrap_or_default();
            let there = h.iter().filter(|h| Path::new(&h.path).exists()).count();
            let sorted = h.windows(2).all(|w| w[0].age <= w[1].age + 1.0);
            let t = Instant::now();
            let found = f.find(q, 0);
            let took = t.elapsed();
            let t = Instant::now();
            let icons = found.iter().filter(|h| f.icon(&h.path, h.dir).is_some()).count();
            println!(
                "{q:?}: {:?} {} rows in {ran:?}, {there} exist, {} folders, sorted {sorted}; {} shown in {took:?}, {icons} icons in {:?}",
                raw.err(),
                h.len(),
                h.iter().filter(|h| h.dir).count(),
                found.len(),
                t.elapsed()
            );
        }
    }
}
