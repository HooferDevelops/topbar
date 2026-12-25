//! A shelf for files, images, links and text dropped on the bar. Files stay where they are; only
//! data without a file of its own is written to the stash folder.
use crate::bus::{self, Chan};
use crate::config;
use crate::gfx::Image;
use crate::platform::{shell, wide};
use crate::state::State;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::core::PCWSTR;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stash {
    /// Newest first.
    pub items: Vec<StashItem>,
    /// What is being dragged over the bar.
    #[serde(skip)]
    pub over: Option<StashKind>,
    /// When the drag left (`State::time`). It may only be crossing the gap between two pills.
    #[serde(skip)]
    pub left: Option<f64>,
    #[serde(skip)]
    pub landed: Option<Landed>,
    /// Last removal, for undo: positions and items, and when (`State::time`).
    #[serde(skip)]
    pub removed: Option<(Vec<(usize, StashItem)>, f64)>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StashItem {
    pub id: u64,
    pub name: String,
    pub kind: StashKind,
    /// File path, or the text/URL itself.
    pub path: PathBuf,
    #[serde(default)]
    pub text: String,
    /// Picture of the content.
    #[serde(skip)]
    pub thumb: Option<Image>,
    /// File type icon.
    #[serde(skip)]
    pub icon: Option<Image>,
    #[serde(skip)]
    pub missing: bool,
    /// The pictures have been asked for.
    #[serde(skip)]
    pub seen: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum StashKind {
    #[default]
    File,
    Folder,
    Image,
    Text,
    Link,
}
/// Something that just arrived, for the island.
#[derive(Clone, Copy, Debug)]
pub struct Landed {
    pub id: u64,
    pub count: usize,
    /// Hide once `State::time` passes this.
    pub until: f64,
}

const FILE: &str = "stash.json";
/// How long a removal can be undone.
pub const UNDO_S: f64 = 8.0;
const LANDED_S: f64 = 1.9;
const LINGER_S: f64 = 0.3;

impl Stash {
    pub fn dragging(&self, time: f64) -> Option<StashKind> {
        self.over.filter(|_| self.left.is_none_or(|t| time < t + LINGER_S))
    }
}

impl StashItem {
    pub fn is_file(&self) -> bool {
        !matches!(self.kind, StashKind::Text | StashKind::Link)
    }
}

/// Folder for data that has no file of its own.
pub fn dir() -> PathBuf {
    let d = config::dir().join("stash");
    let _ = std::fs::create_dir_all(&d);
    d
}

// ---- model, on the UI thread ----

fn save(s: &State) {
    if !s.demo {
        config::save_json(FILE, &s.stash);
    }
}
fn next_id(s: &State) -> u64 {
    let undo = s.stash.removed.iter().flat_map(|r| r.0.iter().map(|(_, i)| i.id));
    s.stash.items.iter().map(|i| i.id).chain(undo).max().unwrap_or(0) + 1
}
fn same(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}
/// Kind by extension, until the file has been looked at.
pub fn guess(p: &Path) -> StashKind {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "jfif" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" | "svg" | "heic" | "heif" | "avif" => StashKind::Image,
        _ => StashKind::File,
    }
}
/// Puts items in front, moving ones that are already there.
fn add(s: &mut State, new: Vec<StashItem>) {
    if new.is_empty() {
        return;
    }
    let count = new.len();
    for mut n in new.into_iter().rev() {
        let old = s.stash.items.iter().position(|i| i.is_file() == n.is_file() && if n.is_file() { same(&i.path, &n.path) } else { i.text == n.text });
        n = match old {
            Some(i) => s.stash.items.remove(i),
            None => StashItem { id: next_id(s), ..n },
        };
        s.stash.items.insert(0, n);
    }
    s.stash.over = None;
    s.stash.landed = Some(Landed { id: s.stash.items[0].id, count, until: s.time + LANDED_S });
    save(s);
    probe(s);
}

/// Something dropped onto the bar (called on the UI thread).
pub fn drop_files(s: &mut State, files: Vec<PathBuf>) {
    let item = |p: PathBuf| {
        let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
        StashItem { name, kind: guess(&p), path: p, ..Default::default() }
    };
    let mut seen: Vec<PathBuf> = vec![];
    for f in files {
        if !f.as_os_str().is_empty() && !seen.iter().any(|p| same(p, &f)) {
            seen.push(f);
        }
    }
    add(s, seen.into_iter().map(item).collect());
}
pub fn drop_text(s: &mut State, text: String) {
    let t = text.trim();
    if let Some(url) = as_url(t) {
        return drop_link(s, url, String::new());
    }
    add_text(s, t);
}
fn add_text(s: &mut State, t: &str) {
    if t.is_empty() {
        return;
    }
    let name: String = t.lines().next().unwrap_or("").trim().chars().take(80).collect();
    add(s, vec![StashItem { name, kind: StashKind::Text, path: t.into(), text: t.into(), ..Default::default() }]);
}
pub fn drop_link(s: &mut State, url: String, title: String) {
    // Pages can offer any scheme, and opening an item launches it: only web and mail links stay links.
    let Some(url) = as_url(&url) else { return add_text(s, url.trim()) };
    let title = title.trim();
    let name = if title.is_empty() || title == url { short_url(&url) } else { title.chars().take(120).collect() };
    add(s, vec![StashItem { name, kind: StashKind::Link, path: url.clone().into(), text: url, ..Default::default() }]);
}

pub fn remove(s: &mut State, ids: &[u64]) {
    let mut gone = vec![];
    let mut at = 0;
    s.stash.items.retain(|i| {
        let out = ids.contains(&i.id);
        if out {
            gone.push((at, i.clone()));
        }
        at += 1;
        !out
    });
    if !gone.is_empty() {
        s.stash.removed = Some((gone, s.time));
        save(s);
    }
}
pub fn can_undo(s: &State) -> bool {
    s.stash.removed.as_ref().is_some_and(|r| s.time - r.1 < UNDO_S)
}
pub fn undo(s: &mut State) {
    if let Some((gone, _)) = s.stash.removed.take() {
        for (at, item) in gone {
            let at = at.min(s.stash.items.len());
            s.stash.items.insert(at, item);
        }
        save(s);
        probe(s);
    }
}

pub fn open(s: &State, id: u64) {
    let Some(i) = s.stash.items.iter().find(|i| i.id == id).filter(|_| !s.demo).cloned() else { return };
    super::spawn("open", move || match i.kind {
        StashKind::Text => {
            // Swept at the next start, as nothing refers to it.
            let p = dir().join(format!("{}.txt", clean(&i.name, 40)));
            if std::fs::write(&p, &i.text).is_ok() {
                shell::open(&p.to_string_lossy());
            }
        }
        StashKind::Link => {
            if let Some(u) = as_url(&i.text) {
                shell::open(&u);
            }
        }
        _ => shell::open(&i.path.to_string_lossy()),
    });
}
pub fn reveal(s: &State, id: u64) {
    if let Some(i) = s.stash.items.iter().find(|i| i.id == id && i.is_file() && !i.missing).filter(|_| !s.demo).cloned() {
        super::spawn("reveal", move || shell::reveal(&i.path));
    }
}

// ---- text ----

/// The text as a URL if that is all it is.
pub fn as_url(t: &str) -> Option<String> {
    let t = t.trim();
    if t.len() > 4096 || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let low = t.to_lowercase();
    let rest = ["https://", "http://", "ftp://", "mailto:"].iter().find_map(|p| low.strip_prefix(p));
    match rest {
        Some(r) => (!r.is_empty()).then(|| t.to_string()),
        None => low.strip_prefix("www.").is_some_and(|r| r.contains('.') && !r.starts_with('.')).then(|| format!("https://{t}")),
    }
}
/// "example.com/page" from a full URL.
pub fn short_url(url: &str) -> String {
    let u = url.split_once("://").map_or(url, |p| p.1);
    let u = u.strip_prefix("mailto:").unwrap_or(u);
    let u = u.split(['?', '#']).next().unwrap_or(u);
    u.strip_prefix("www.").unwrap_or(u).trim_end_matches('/').to_string()
}
/// A valid file name of at most `max` characters.
pub fn clean(name: &str, max: usize) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).take(max).collect();
    let s = s.trim().trim_end_matches('.').trim_end();
    let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if s.is_empty() {
        "Untitled".into()
    } else if device {
        format!("_{s}")
    } else {
        s.into()
    }
}

// ---- thread: kinds, thumbnails, missing files ----

struct Ask {
    id: u64,
    path: PathBuf,
    known: bool,
    missing: bool,
}
static CMD: Chan<Vec<Ask>> = Chan::new();

/// Looks at every file again in the background.
pub fn probe(s: &State) {
    if s.demo {
        return;
    }
    let ask = |i: &StashItem| Ask { id: i.id, path: i.path.clone(), known: i.seen, missing: i.missing };
    CMD.send(s.stash.items.iter().filter(|i| i.is_file()).map(ask).collect());
}

fn look(a: Ask) {
    let meta = std::fs::metadata(&a.path);
    let missing = meta.as_ref().is_err_and(|e| e.kind() != std::io::ErrorKind::PermissionDenied);
    if missing == a.missing && (a.known || missing) {
        return;
    }
    let (mut thumb, mut icon) = (None, None);
    let mut kind = guess(&a.path);
    if !missing && !a.known {
        if meta.is_ok_and(|m| m.is_dir()) {
            kind = StashKind::Folder;
        } else {
            thumb = shell_image(&a.path, 200, SIIGBF_THUMBNAILONLY);
            if thumb.is_none() && kind == StashKind::Image {
                thumb = Image::open(&a.path, 200);
            }
        }
        icon = shell_image(&a.path, 80, SIIGBF_ICONONLY);
    }
    bus::post(move |s| {
        if let Some(i) = s.stash.items.iter_mut().find(|i| i.id == a.id && i.path == a.path) {
            i.missing = missing;
            if !missing && !a.known {
                (i.kind, i.thumb, i.icon, i.seen) = (kind, thumb, icon, true);
            }
        }
    });
}

/// Thumbnail or icon from the shell, at most `px` on a side.
pub fn shell_image(p: &Path, px: i32, flags: SIIGBF) -> Option<Image> {
    let w = wide(&p.to_string_lossy());
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
        let bmp = f.GetImage(SIZE { cx: px, cy: px }, flags).ok()?;
        let img = from_hbitmap(bmp);
        let _ = DeleteObject(bmp.into());
        img
    }
}
fn from_hbitmap(bmp: HBITMAP) -> Option<Image> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _)) == 0 || b.bmWidth <= 0 || b.bmHeight <= 0 {
            return None;
        }
        let (w, h) = (b.bmWidth, b.bmHeight);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut px = vec![0u8; w as usize * h as usize * 4];
        let dc = GetDC(None);
        let n = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n != h {
            return None;
        }
        let opaque = b.bmBitsPixel < 32 || px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            } else if p[3] != 0 {
                let a = p[3] as u32;
                for c in &mut p[..3] {
                    *c = (*c as u32 * 255 / a).min(255) as u8;
                }
            }
        }
        Some(Image::from_rgba(w as u32, h as u32, px))
    }
}

/// Deletes files in the stash folder that no item refers to.
fn sweep(items: &[PathBuf]) {
    let Ok(all) = std::fs::read_dir(dir()) else { return };
    for e in all.flatten() {
        let p = e.path();
        let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        if !items.iter().any(|i| low(i).starts_with(low(&p))) {
            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        }
    }
}

pub fn start() {
    let rx = CMD.open();
    let old: Option<Stash> = std::fs::read(config::dir().join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let files: Option<Vec<PathBuf>> = old.as_ref().map(|s| s.items.iter().map(|i| i.path.clone()).collect());
    super::spawn("stash", move || {
        // Without a readable list nothing can be told apart, so nothing is deleted.
        if let Some(f) = files {
            sweep(&f);
        }
        while let Ok(mut asks) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                asks = newer;
            }
            asks.into_iter().for_each(look);
        }
    });
    if let Some(old) = old {
        bus::post(move |s| {
            s.stash = old;
            probe(s);
        });
    }
}

pub fn demo() -> Stash {
    let f = |id, n: &str, kind| StashItem { id, name: n.into(), kind, path: format!("C:/{n}").into(), ..Default::default() };
    let mut img = f(1, "img0.jpg", StashKind::Image);
    img.thumb = super::wallpaper::demo().thumb;
    Stash {
        items: vec![img, f(2, "invoice.pdf", StashKind::File), f(3, "brand", StashKind::Folder), f(4, "notes.txt", StashKind::File), f(5, "example.com", StashKind::Link)],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn state() -> State {
        let mut s = State::demo(Arc::new(config::Config::default()));
        s.stash = Stash::default();
        s
    }
    fn names(s: &State) -> Vec<&str> {
        s.stash.items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn files_keep_order_and_do_not_repeat() {
        let mut s = state();
        drop_files(&mut s, vec!["C:/a.txt".into(), "C:/b.png".into(), "c:/A.TXT".into()]);
        assert_eq!(names(&s), ["a.txt", "b.png"]);
        assert_eq!(s.stash.items[1].kind, StashKind::Image);
        drop_files(&mut s, vec!["C:/c".into(), "C:/B.png".into()]);
        assert_eq!(names(&s), ["c", "b.png", "a.txt"]);
        assert_eq!(s.stash.landed.unwrap().count, 2);
        let mut ids: Vec<u64> = s.stash.items.iter().map(|i| i.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
        drop_files(&mut s, vec!["D:\\".into(), "".into()]);
        assert_eq!(names(&s)[0], "D:\\");
    }

    #[test]
    fn text_and_links() {
        let mut s = state();
        drop_text(&mut s, "  \r\n ".into());
        assert!(s.stash.items.is_empty());
        drop_text(&mut s, " https://www.example.com/a/b/?q=1 ".into());
        assert_eq!((names(&s)[0], s.stash.items[0].kind), ("example.com/a/b", StashKind::Link));
        assert_eq!(s.stash.items[0].path, PathBuf::from("https://www.example.com/a/b/?q=1"));
        drop_text(&mut s, "Hello there\nsecond line".into());
        assert_eq!((names(&s)[0], s.stash.items[0].kind), ("Hello there", StashKind::Text));
        drop_text(&mut s, "Hello there\nsecond line".into());
        assert_eq!(s.stash.items.len(), 2);
        drop_link(&mut s, "https://x.org/".into(), "X page".into());
        assert_eq!(names(&s)[0], "X page");
        for u in ["search-ms:query=x", "file://host/share/a.exe", "javascript:alert(1)"] {
            drop_link(&mut s, u.into(), "Click".into());
            assert_eq!((names(&s)[0], s.stash.items[0].kind), (u, StashKind::Text));
        }
    }

    #[test]
    fn recognises_urls() {
        for u in ["http://a.b", "HTTPS://A.B/c", "mailto:a@b.c", "www.a.com"] {
            assert!(as_url(u).is_some(), "{u}");
        }
        for u in ["https://", "a.com", "see https://a.b", "www.", "https://a b", ""] {
            assert!(as_url(u).is_none(), "{u}");
        }
    }

    #[test]
    fn removal_can_be_undone() {
        let mut s = state();
        drop_files(&mut s, ["C:/1", "C:/2", "C:/3", "C:/4"].map(PathBuf::from).into());
        let ids: Vec<u64> = s.stash.items.iter().map(|i| i.id).collect();
        remove(&mut s, &[ids[0], ids[2]]);
        assert_eq!(names(&s), ["2", "4"]);
        drop_files(&mut s, vec!["C:/5".into()]);
        assert!(!ids.contains(&s.stash.items[0].id));
        remove(&mut s, &[]);
        undo(&mut s);
        assert_eq!(names(&s), ["1", "5", "3", "2", "4"]);
        assert!(!can_undo(&s));
    }

    #[test]
    fn cleans_file_names() {
        let ok = [("a/b:c?.txt", "a b c .txt"), ("  ", "Untitled"), ("con", "_con"), ("COM1.txt", "_COM1.txt"), ("name...", "name"), ("ok.png", "ok.png"), ("комета", "комета")];
        for (a, b) in ok {
            assert_eq!(clean(a, 60), b);
        }
        assert_eq!(clean("abcdef", 3), "abc");
    }

    #[test]
    fn saved_list_has_no_runtime_state() {
        let mut s = state();
        drop_text(&mut s, "note".into());
        let v = serde_json::to_value(&s.stash).unwrap();
        assert_eq!(v.as_object().unwrap().keys().collect::<Vec<_>>(), ["items"]);
        let back: Stash = serde_json::from_value(v).unwrap();
        assert_eq!(back.items[0].text, "note");
    }

    /// Asks the shell for pictures of Windows' own files.
    #[test]
    #[ignore]
    fn live_shell_images() {
        std::thread::spawn(|| unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let win = PathBuf::from(std::env::var_os("WINDIR").unwrap());
            let t = std::time::Instant::now();
            for (p, icon) in [("notepad.exe", true), ("System32", true), ("win.ini", true), ("Web/Wallpaper/Windows/img0.jpg", false)] {
                let p = win.join(PathBuf::from(p.replace('/', "\\")));
                let i = shell_image(&p, if icon { 80 } else { 200 }, if icon { SIIGBF_ICONONLY } else { SIIGBF_THUMBNAILONLY }).expect("image");
                let clear = i.px.chunks_exact(4).filter(|p| p[3] == 0).count() * 100 / (i.w * i.h) as usize;
                println!("{}x{} {clear}% clear {:?}", i.w, i.h, t.elapsed());
            }
            assert!(shell_image(&win.join("no-such-file.txt"), 80, SIIGBF_ICONONLY).is_none());
        })
        .join()
        .unwrap();
    }
}
