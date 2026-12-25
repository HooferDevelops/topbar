//! Windows' notification database, read from plain file bytes. The WAL is replayed over the
//! main file in memory, so nothing is locked or written and the last commit is always seen.
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, ffi};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
use windows::core::{HSTRING, Interface};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toast {
    pub id: u32,
    pub app_id: String,
    /// Display name, when the source knows one.
    pub app: String,
    pub title: String,
    pub body: String,
    pub launch: Launch,
    /// Arrival, FILETIME ticks.
    pub at: i64,
}
/// What Windows hands to the app when the toast is clicked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub args: String,
    /// `args` is a URI to open.
    pub protocol: bool,
}

const FRAME: usize = 24;
const HEAD: usize = 32;

pub struct Store {
    path: PathBuf,
    /// WAL header at the last load; empty when there was no WAL.
    head: Vec<u8>,
    /// Where the first frame after the last seen commit would start.
    next: u64,
}

impl Store {
    pub fn new(path: PathBuf) -> Store {
        Store { path, head: vec![0], next: 0 }
    }
    pub fn system() -> Option<Store> {
        let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications\wpndatabase.db");
        p.is_file().then(|| Store::new(p))
    }
    fn wal(&self) -> PathBuf {
        let mut p = self.path.clone().into_os_string();
        p.push("-wal");
        p.into()
    }
    fn read_head(&self) -> Vec<u8> {
        let mut h = Vec::with_capacity(HEAD);
        if let Ok(f) = File::open(self.wal()) {
            let _ = f.take(HEAD as u64).read_to_end(&mut h);
        }
        if h.len() == HEAD { h } else { vec![] }
    }

    /// Something was written since the last `load`. Reads 56 bytes.
    pub fn changed(&self) -> bool {
        let h = self.read_head();
        if h != self.head {
            return true;
        }
        let mut f = [0u8; FRAME];
        let ok = !h.is_empty() && File::open(self.wal()).and_then(|mut w| w.seek(SeekFrom::Start(self.next)).and_then(|_| w.read_exact(&mut f))).is_ok();
        // Leftovers of an older WAL generation carry other salts.
        ok && f[8..16] == h[16..24]
    }

    /// The database as of the last commit.
    fn image(&mut self) -> Result<Vec<u8>> {
        for _ in 0..6 {
            let head = self.read_head();
            let mut db = fs::read(&self.path)?;
            let wal = if head.is_empty() { vec![] } else { fs::read(self.wal()).unwrap_or_default() };
            // A WAL restarted between the two reads would leave pages missing.
            if self.read_head() == head && wal.get(..HEAD).unwrap_or_default() == head {
                self.next = replay(&mut db, &wal) as u64;
                self.head = head;
                return Ok(db);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        bail!("notification database kept changing")
    }

    /// Toasts in the action centre, newest first.
    pub fn load(&mut self) -> Result<Vec<Toast>> {
        let mut buf = self.image()?;
        if buf.len() < 512 {
            bail!("notification database is empty");
        }
        // Journal mode "delete": the WAL is already merged.
        buf[18] = 1;
        buf[19] = 1;
        let c = Connection::open_in_memory()?;
        let flags = ffi::SQLITE_DESERIALIZE_READONLY as _;
        // SAFETY: `buf` is declared before `c`, so it outlives the connection that borrows it.
        let rc = unsafe { ffi::sqlite3_deserialize(c.handle(), c"main".as_ptr(), buf.as_mut_ptr(), buf.len() as i64, buf.len() as i64, flags) };
        if rc != ffi::SQLITE_OK {
            bail!("sqlite3_deserialize: {rc}");
        }
        query(&c).context("notification database")
    }
}

fn query(c: &Connection) -> rusqlite::Result<Vec<Toast>> {
    let mut q = c.prepare(
        "SELECT n.Id, h.PrimaryId, n.Payload, n.ArrivalTime,
                (SELECT AssetValue FROM HandlerAssets a WHERE a.HandlerId = h.RecordId AND a.AssetKey = 'DisplayName')
         FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId
         WHERE n.Type = 'toast' AND (n.ExpiryTime IS NULL OR n.ExpiryTime = 0 OR n.ExpiryTime > ?1)
         ORDER BY n.ArrivalTime DESC LIMIT 400",
    )?;
    let rows = q.query_map([now_ticks()], |r| {
        let xml = r.get_ref(2)?.as_bytes_or_null()?.map(decode).unwrap_or_default();
        let (title, body, launch) = parse(&xml).unwrap_or_default();
        let app = r.get::<_, Option<String>>(4).ok().flatten().filter(|a| !a.starts_with("ms-resource:")).unwrap_or_default();
        Ok(Toast { id: r.get::<_, i64>(0)? as u32, app_id: r.get(1)?, app, title, body, launch, at: r.get(3)? })
    })?;
    // One odd row must not hide the rest.
    Ok(rows.filter_map(|r| r.ok()).filter(|t| !t.title.is_empty()).collect())
}

fn decode(b: &[u8]) -> String {
    match b {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

fn checksum(big: bool, s: &mut (u32, u32), data: &[u8]) {
    for c in data.chunks_exact(8) {
        let word = |b: &[u8]| {
            let b = [b[0], b[1], b[2], b[3]];
            if big { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
        };
        s.0 = s.0.wrapping_add(word(&c[..4])).wrapping_add(s.1);
        s.1 = s.1.wrapping_add(word(&c[4..])).wrapping_add(s.0);
    }
}

/// Copies every committed page of `wal` into `db` and returns the offset after the last commit.
/// Format: https://sqlite.org/fileformat2.html#the_write_ahead_log
fn replay(db: &mut Vec<u8>, wal: &[u8]) -> usize {
    let be = |at: usize| u32::from_be_bytes([wal[at], wal[at + 1], wal[at + 2], wal[at + 3]]);
    if wal.len() < HEAD || be(0) & !1 != 0x377F_0682 {
        return HEAD;
    }
    let big = be(0) & 1 == 1;
    let page = be(8) as usize;
    if !(512..=65536).contains(&page) || !page.is_power_of_two() {
        return HEAD;
    }
    let mut sum = (0, 0);
    checksum(big, &mut sum, &wal[..24]);
    if sum != (be(24), be(28)) {
        return HEAD;
    }
    let (mut at, mut done) = (HEAD, HEAD);
    let mut pending: Vec<(usize, usize)> = vec![];
    while at + FRAME + page <= wal.len() && wal[at + 8..at + 16] == wal[16..24] {
        checksum(big, &mut sum, &wal[at..at + 8]);
        checksum(big, &mut sum, &wal[at + FRAME..at + FRAME + page]);
        if sum != (be(at + 16), be(at + 20)) {
            break;
        }
        let (no, pages) = (be(at) as usize, be(at + 4) as usize);
        pending.push((no, at + FRAME));
        at += FRAME + page;
        if pages > 0 {
            db.resize(pages * page, 0);
            for (no, from) in pending.drain(..) {
                if (1..=pages).contains(&no) {
                    db[(no - 1) * page..no * page].copy_from_slice(&wal[from..from + page]);
                }
            }
            done = at;
        }
    }
    done
}

/// Title, body and launch arguments of a toast payload.
pub fn parse(xml: &str) -> Option<(String, String, Launch)> {
    let d = XmlDocument::new().ok()?;
    d.LoadXml(&HSTRING::from(xml)).ok()?;
    let root = d.DocumentElement().ok()?;
    if root.NodeName().ok()? != "toast" {
        return None;
    }
    let attr = |e: &XmlElement, n: &str| e.GetAttribute(&HSTRING::from(n)).map(|s| s.to_string_lossy()).unwrap_or_default();
    let launch = Launch { args: attr(&root, "launch"), protocol: attr(&root, "activationType").eq_ignore_ascii_case("protocol") };
    let bindings = d.GetElementsByTagName(&HSTRING::from("binding")).ok()?;
    let bindings: Vec<XmlElement> = (0..bindings.Length().ok()?).filter_map(|i| bindings.Item(i).ok()?.cast().ok()).collect();
    let b = bindings.iter().find(|b| attr(b, "template").eq_ignore_ascii_case("ToastGeneric")).or(bindings.first())?;
    let read = |all: bool| -> Vec<String> {
        let list = if all { b.GetElementsByTagName(&HSTRING::from("text")) } else { b.ChildNodes() };
        let Ok(list) = list else { return vec![] };
        (0..list.Length().unwrap_or(0))
            .filter_map(|i| list.Item(i).ok()?.cast::<XmlElement>().ok())
            .filter(|e| e.NodeName().is_ok_and(|n| n == "text") && attr(e, "placement") != "attribution")
            .filter_map(|e| e.InnerText().ok())
            .map(|t| t.to_string_lossy())
            .collect()
    };
    let mut texts = lines(read(false));
    if texts.is_empty() {
        texts = lines(read(true));
    }
    let (title, body) = split(texts);
    Some((title, body, launch))
}

/// Cleans text elements and drops the ones without content of their own.
pub fn lines(texts: Vec<String>) -> Vec<String> {
    let clean = |s: String| {
        let s: String = s
            .chars()
            .map(|c| if c == '\t' || c == '\u{a0}' { ' ' } else { c })
            .filter(|c| {
                *c == '\n' || !(c.is_control() || matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{fffc}'))
            })
            .take(2000)
            .collect();
        s.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
    };
    texts.into_iter().map(clean).filter(|s| !s.is_empty() && !s.starts_with("ms-resource:") && !(s.starts_with('{') && s.ends_with('}') && !s.contains(' '))).collect()
}
pub fn split(mut texts: Vec<String>) -> (String, String) {
    if texts.is_empty() {
        return Default::default();
    }
    let title = texts.remove(0).replace('\n', " ");
    (title, texts.join("\n"))
}

const EPOCH: i64 = 116_444_736_000_000_000;

pub fn now_ticks() -> i64 {
    chrono::Utc::now().timestamp_micros() * 10 + EPOCH
}
pub fn local(ticks: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp_micros((ticks - EPOCH) / 10).map(|t| t.with_timezone(&chrono::Local))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(launch: &str, inner: &str) -> String {
        format!(r#"<toast {launch}><visual><binding template="ToastGeneric">{inner}</binding></visual></toast>"#)
    }

    #[test]
    fn parses_toasts() {
        let (t, b, l) = parse(&toast(
            r#"launch="chat=7&amp;msg=9""#,
            r#"<text> Sam </text><text>Still on
              for seven?</text><text placement="attribution">via web</text><image src="a.png"/>"#,
        ))
        .unwrap();
        assert_eq!((t.as_str(), b.as_str()), ("Sam", "Still on\nfor seven?"));
        assert_eq!(l, Launch { args: "chat=7&msg=9".into(), protocol: false });
        let (_, _, l) = parse(&toast(r#"activationType="protocol" launch="https://example.com/a""#, "<text>a</text>")).unwrap();
        assert!(l.protocol);
        let legacy = r#"<toast><visual version="1"><binding template="ToastText02"><text id="1">Hi</text><text id="2">There</text></binding></visual></toast>"#;
        assert_eq!(parse(legacy).unwrap().1, "There");
        let grouped = toast("", "<group><subgroup><text>One</text><text>Two</text></subgroup></group>");
        assert_eq!(parse(&grouped).map(|p| (p.0, p.1)), Some(("One".into(), "Two".into())));
        let bound = toast("", "<text>{title}</text><text>ms-resource:Hello</text><text>Real</text>");
        assert_eq!(parse(&bound).unwrap().0, "Real");
        assert_eq!(parse(&toast("", "")).unwrap().0, "");
        for bad in ["", "<toast", "<tile/>", "<toast/>", "\u{0}"] {
            assert!(parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn cleans_text() {
        assert_eq!(lines(vec!["\u{200e}a\tb\u{a0}c\r\n\n d ".into(), "  ".into()]), ["a b c\nd"]);
        assert_eq!(split(vec!["a\nb".into(), "c".into(), "d".into()]), ("a b".into(), "c\nd".into()));
        assert_eq!(decode(&[0xFF, 0xFE, b'a', 0, 0xE5, 0]), "aå");
        assert_eq!(decode(&[0xEF, 0xBB, 0xBF, b'a']), "a");
    }

    #[test]
    fn times() {
        let t = now_ticks();
        assert!((local(t).unwrap() - chrono::Local::now()).num_seconds().abs() < 2);
        assert_eq!(local(EPOCH).unwrap().timestamp(), 0);
    }

    /// Same tables as Windows', with a writer that stays open like the push service does.
    fn sample(name: &str) -> (Connection, Store) {
        let dir = std::env::temp_dir().join(format!("topbar-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("w.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = OFF; PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE NotificationHandler(RecordId INTEGER PRIMARY KEY, PrimaryId TEXT);
             CREATE TABLE HandlerAssets(HandlerId INTEGER, AssetKey TEXT, AssetValue TEXT);
             CREATE TABLE Notification([Order] INTEGER PRIMARY KEY, Id INTEGER, HandlerId INTEGER, Type TEXT, Payload BLOB, ArrivalTime INT64, ExpiryTime INT64);
             INSERT INTO NotificationHandler VALUES(1, 'Mail.App'); INSERT INTO HandlerAssets VALUES(1, 'DisplayName', 'Mail');",
        )
        .unwrap();
        (c, Store::new(p))
    }
    fn add(c: &Connection, id: u32) {
        let xml = toast(&format!("launch='{id}'"), &format!("<text>T{id}</text><text>{}</text>", "x".repeat(3000)));
        c.execute("INSERT INTO Notification(Id, HandlerId, Type, Payload, ArrivalTime, ExpiryTime) VALUES(?1, 1, 'toast', ?2, ?1, 0)", (id, xml.as_bytes())).unwrap();
    }

    #[test]
    fn follows_a_live_wal() {
        let (c, mut s) = sample("live");
        assert!(s.changed());
        assert_eq!(s.load().unwrap(), []);
        assert!(!s.changed());
        for id in 1..=20 {
            add(&c, id);
            assert!(s.changed());
            let l = s.load().unwrap();
            assert_eq!((l.len(), l[0].id, l[0].app.as_str(), l[0].launch.args.as_str()), (id as usize, id, "Mail", id.to_string().as_str()));
            assert!(!s.changed());
            if id % 6 == 0 {
                // The next write restarts the WAL with new salts over the old frames.
                c.query_row("PRAGMA wal_checkpoint(FULL)", [], |_| Ok(())).unwrap();
            }
        }
        c.execute("DELETE FROM Notification WHERE Id < 20", []).unwrap();
        c.execute("INSERT INTO Notification(Id, HandlerId, Type, Payload, ArrivalTime, ExpiryTime) VALUES(50, 1, 'toast', x'00FF', 1, 0), (51, 1, 'toast', NULL, 1, 0), (52, 1, 'tile', '', 1, 0), (53, 1, 'toast', '<toast/>', 1, 5)", []).unwrap();
        assert_eq!(s.load().unwrap().len(), 1);
        // Reading never got in the writer's way, and closing removes the WAL.
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0)).map(|busy| assert_eq!(busy, 0)).unwrap();
        c.close().unwrap();
        assert!(s.changed());
        assert_eq!(s.load().unwrap().len(), 1);
        assert!(!s.changed());
        let _ = fs::remove_dir_all(s.path.parent().unwrap());
    }

    #[test]
    fn ignores_uncommitted_and_torn_frames() {
        let (c, mut s) = sample("torn");
        add(&c, 1);
        s.load().unwrap();
        c.execute_batch("PRAGMA cache_size = 1; BEGIN").unwrap();
        for id in 2..60 {
            add(&c, id);
        }
        assert_eq!(s.load().unwrap().len(), 1);
        c.execute_batch("COMMIT").unwrap();
        assert_eq!(s.load().unwrap().len(), 59);
        let wal = fs::read(s.wal()).unwrap();
        let mut db = fs::read(&s.path).unwrap();
        for cut in [0, 10, 31, 32, 60, wal.len() / 2, wal.len() - 1] {
            assert!(replay(&mut db.clone(), &wal[..cut]) <= cut.max(HEAD));
        }
        let mut bad = wal.clone();
        bad[HEAD + FRAME + 100] ^= 0xFF;
        assert_eq!(replay(&mut db, &bad), HEAD);
        drop(c);
        let _ = fs::remove_dir_all(s.path.parent().unwrap());
    }

    /// `cargo test -- --ignored --nocapture live_store`: counts and timings only.
    #[test]
    #[ignore]
    fn live_store() {
        let mut s = Store::system().expect("no database");
        let t = std::time::Instant::now();
        let l = s.load().unwrap();
        println!("toasts {} in {:?}", l.len(), t.elapsed());
        let ids: std::collections::HashSet<u32> = l.iter().map(|t| t.id).collect();
        println!(
            "unique ids {}, with body {}, with launch {}, protocol {}, named {}",
            ids.len(),
            l.iter().filter(|t| !t.body.is_empty()).count(),
            l.iter().filter(|t| !t.launch.args.is_empty()).count(),
            l.iter().filter(|t| t.launch.protocol).count(),
            l.iter().filter(|t| !t.app.is_empty()).count()
        );
        let t = std::time::Instant::now();
        println!("changed {} in {:?}", s.changed(), t.elapsed());
    }
}
