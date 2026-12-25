//! The desktop picture: what it is, the colour the theme takes from it, and a folder to pick from.
use crate::bus::Chan;
use crate::config;
use crate::gfx::Image;
use crate::ui::{Color, hex};
use anyhow::{Context, Result};
use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

#[derive(Clone, Debug, Default)]
pub struct Wallpaper {
    pub path: PathBuf,
    /// Current wallpaper, small.
    pub thumb: Option<Image>,
    pub color: Option<Color>,
    /// Picker contents, newest first. Thumbnails are only held near the visible rows.
    pub items: Vec<Item>,
    /// Changes whenever `items` is replaced.
    pub list: u32,
    /// The folder `items` came from.
    pub folder: PathBuf,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub thumb: Option<Image>,
    /// Not a readable picture.
    pub broken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picker {
    File,
    Folder,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WallpaperCmd {
    /// Load picker thumbnails.
    List,
    Set(PathBuf),
    Folder(PathBuf),
    Browse(Picker),
    /// The picker shows items a..b of this `list`.
    Visible(u32, usize, usize),
    /// The picker closed.
    Release,
    Check,
}

pub static CMD: Chan<WallpaperCmd> = Chan::new();

const THUMB: (u32, u32) = (304, 171);
const MAX_FILES: usize = 20_000;
const MAX_CACHED: usize = 4000;

pub fn same_file(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

pub fn start() {
    super::spawn("wallpaper", run);
}

fn run() {
    let rx = CMD.open();
    config::on_change(|| CMD.send(WallpaperCmd::Check));
    super::spawn("wallpaper-watch", watch);
    let wic = Wic::new();
    let mut shown: Option<Look> = None;
    let mut release: Option<Instant> = None;
    loop {
        match Look::current() {
            Ok(l) if shown.as_ref() != Some(&l) => {
                publish(&l, wic.as_ref());
                shown = Some(l);
            }
            Ok(_) => {}
            Err(e) if shown.is_none() => {
                crate::log!("wallpaper: {e:#}");
                shown = Some(Look::default());
            }
            Err(_) => {}
        }
        loop {
            let wait = release.map_or(Duration::from_secs(300), |t| t.saturating_duration_since(Instant::now()));
            let Ok(c) = rx.recv_timeout(wait) else {
                if release.take().is_some() {
                    unload();
                    continue;
                }
                break;
            };
            match c {
                WallpaperCmd::Check => break,
                WallpaperCmd::List => {
                    release = None;
                    list();
                }
                WallpaperCmd::Visible(l, a, b) => {
                    release = None;
                    visible(l, a, b);
                }
                WallpaperCmd::Release => release = Some(Instant::now() + Duration::from_secs(4)),
                WallpaperCmd::Browse(picker) => browse(picker),
                WallpaperCmd::Folder(p) => {
                    config::update(|c| c.wallpaper.folder = p.to_string_lossy().into_owned());
                    list();
                }
                WallpaperCmd::Set(p) => {
                    if let Err(e) = set(&p) {
                        crate::log!("wallpaper: {e:#}");
                    }
                    // The picker already shows the choice; publish what is really there.
                    shown = None;
                    break;
                }
            }
        }
    }
}

// ---- the current picture ----

/// What the bar's monitor shows, comparable without decoding it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    /// Set for a plain background.
    solid: Option<u32>,
}

/// Owned string from an API that allocates with CoTaskMemAlloc.
fn take(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn desktop() -> Result<IDesktopWallpaper> {
    Ok(unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)? })
}

fn bar_monitor() -> RECT {
    unsafe extern "system" fn cb(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> windows::core::BOOL {
        unsafe { (*(lp.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    unsafe {
        let mut all: Vec<HMONITOR> = vec![];
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut all as *mut _ as isize));
        let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        all.sort_by_key(|m| *m != primary);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(all.get(config::get().monitor).copied().unwrap_or(primary), &mut i);
        i.rcMonitor
    }
}

/// Device paths of the attached monitors, the bar's first.
fn monitors(d: &IDesktopWallpaper) -> Vec<HSTRING> {
    let bar = bar_monitor();
    let mut out = vec![];
    unsafe {
        for i in 0..d.GetMonitorDevicePathCount().unwrap_or(0) {
            let Ok(id) = d.GetMonitorDevicePathAt(i).map(take) else { continue };
            let id = HSTRING::from(id);
            let Ok(r) = d.GetMonitorRECT(&id) else { continue };
            if r.right > r.left {
                let away = (r.left + r.right - bar.left - bar.right).abs() + (r.top + r.bottom - bar.top - bar.bottom).abs();
                out.push((away, id));
            }
        }
    }
    out.sort_by_key(|m| m.0);
    out.into_iter().map(|m| m.1).collect()
}

fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok().filter(|m| m.is_file())?;
    Some((m.modified().ok()?, m.len()))
}

/// The copy Explorer keeps of what it draws.
fn transcoded() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Themes");
    ["TranscodedWallpaper", "Transcoded_000"].into_iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

fn no_picture_set() -> bool {
    let mut b = [0u16; 4];
    let mut n = size_of_val(&b) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!(r"Control Panel\Desktop"), w!("WallPaper"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
    r == ERROR_SUCCESS && b[0] == 0
}

impl Look {
    fn current() -> Result<Look> {
        let d = desktop().context("IDesktopWallpaper")?;
        let id = monitors(&d).into_iter().next();
        let id = id.as_ref().map_or(PCWSTR::null(), |i| PCWSTR(i.as_ptr()));
        let path = PathBuf::from(unsafe { d.GetWallpaper(id) }.map(take).unwrap_or_default());
        if let Some(s) = stamp(&path) {
            return Ok(Look { path, stamp: Some(s), solid: None });
        }
        if path.as_os_str().is_empty() && no_picture_set() {
            return Ok(Look { solid: Some(unsafe { d.GetBackgroundColor() }?.0), ..Default::default() });
        }
        let copy = transcoded().context("no wallpaper file")?;
        Ok(Look { stamp: stamp(&copy), path: copy, solid: None })
    }
}

fn publish(l: &Look, wic: Option<&Wic>) {
    let thumb = match l.solid {
        // COLORREF is 0x00BBGGRR.
        Some(c) => Some(Image::from_rgba(16, 9, [c as u8, (c >> 8) as u8, (c >> 16) as u8, 255].repeat(16 * 9))),
        None => decode(wic, &l.path, Fit::Inside(360)),
    };
    let color = thumb.as_ref().map(seed);
    let path = l.path.clone();
    crate::bus::post(move |s| {
        let w = &mut s.wallpaper;
        w.path = path;
        if let Some(t) = thumb {
            (w.thumb, w.color) = (Some(t), color);
        }
    });
}

/// Sends `Check` when Explorer records a new picture, slide or background colour.
fn watch() {
    unsafe {
        let mut keys = vec![];
        for k in [w!(r"Control Panel\Desktop"), w!(r"Control Panel\Colors"), w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers")] {
            let mut h = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, k, None, KEY_NOTIFY, &mut h) == ERROR_SUCCESS {
                match CreateEventW(None, false, false, None) {
                    Ok(e) => keys.push((h, e)),
                    Err(_) => drop(RegCloseKey(h)),
                }
            }
        }
        let arm = |(h, e): &(HKEY, HANDLE)| RegNotifyChangeKeyValue(*h, false, REG_NOTIFY_CHANGE_LAST_SET, Some(*e), true) == ERROR_SUCCESS;
        let events: Vec<HANDLE> = keys.iter().map(|k| k.1).collect();
        if !keys.is_empty() && keys.iter().all(arm) {
            loop {
                let i = WaitForMultipleObjects(&events, false, INFINITE).0 as usize;
                let Some(k) = keys.get(i) else { break };
                // Several values are written per change, and the picture a moment before or after.
                std::thread::sleep(Duration::from_millis(500));
                if !arm(k) {
                    break;
                }
                CMD.send(WallpaperCmd::Check);
            }
        }
        for (h, e) in keys {
            let _ = RegCloseKey(h);
            let _ = CloseHandle(e);
        }
    }
}

/// Every monitor changes together unless they already show different pictures.
fn set(path: &Path) -> Result<()> {
    let d = desktop()?;
    let plain = Look::current().is_ok_and(|l| l.solid.is_some());
    unsafe {
        let ids = monitors(&d);
        let shown: HashSet<String> = ids.iter().map(|i| d.GetWallpaper(i).map(take).unwrap_or_default().to_lowercase()).collect();
        let only = ids.first().filter(|_| shown.len() > 1);
        d.SetWallpaper(only.map_or(PCWSTR::null(), |i| PCWSTR(i.as_ptr())), &HSTRING::from(path)).context("SetWallpaper")?;
        if plain {
            let _ = d.Enable(true);
        }
    }
    Ok(())
}

// ---- picking ----

struct Shelf {
    list: u32,
    files: Vec<Entry>,
    /// Items that should have a thumbnail.
    want: std::ops::Range<usize>,
    have: HashSet<usize>,
    busy: HashSet<usize>,
    queue: VecDeque<usize>,
    workers: bool,
}
static SHELF: Mutex<Option<Shelf>> = Mutex::new(None);
static WORK: Condvar = Condvar::new();

fn shelf() -> MutexGuard<'static, Option<Shelf>> {
    SHELF.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn folder() -> PathBuf {
    let f = config::get().wallpaper.folder.trim().to_string();
    if !f.is_empty() {
        return f.into();
    }
    unsafe { SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) }.map(take).unwrap_or_default().into()
}

const PICTURE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "jfif", "png", "bmp", "webp", "gif", "tif", "tiff", "heic", "avif", "jxl", "jxr"];

fn is_picture(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURE_EXTENSIONS.iter().any(|ext| e.eq_ignore_ascii_case(ext)))
}

/// A picture as the folder listing describes it, so that nothing has to be opened to find its
/// cached thumbnail: (last write, size, path).
type Entry = (SystemTime, u64, PathBuf);

fn collect(dir: &Path, depth: u32, out: &mut Vec<Entry>) {
    const SKIP: u32 = FILE_HIDDEN | FILE_SYSTEM | OFFLINE | RECALL_ON_OPEN | RECALL_ON_READ;
    const FILE_HIDDEN: u32 = 0x2;
    const FILE_SYSTEM: u32 = 0x4;
    // Reading these would make OneDrive download them.
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_READ: u32 = 0x40_0000;
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut dirs = vec![];
    for e in rd.flatten() {
        if out.len() >= MAX_FILES {
            return;
        }
        let Ok(m) = e.metadata() else { continue };
        if m.file_attributes() & SKIP != 0 {
            continue;
        }
        if m.is_dir() {
            dirs.push(e.path());
        } else if m.len() > 0 && is_picture(&e.path()) {
            out.push((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len(), e.path()));
        }
    }
    if depth < 3 {
        dirs.iter().for_each(|d| collect(d, depth + 1, out));
    }
}

fn list() {
    let dir = folder();
    let mut files = vec![];
    collect(&dir, 0, &mut files);
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    let mut g = shelf();
    let (old, workers) = g.as_ref().map_or((0, false), |s| (s.list, s.workers));
    if g.as_ref().is_some_and(|s| s.files == files) {
        crate::bus::post(move |s| s.wallpaper.folder = dir);
        return;
    }
    if !workers {
        let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 3).clamp(1, 4);
        (0..n).for_each(|_| super::spawn("thumbs", worker));
        super::spawn("thumbs-trim", trim);
    }
    let items: Vec<Item> = files.iter().map(|f| Item { path: f.2.clone(), thumb: None, broken: false }).collect();
    let list = old + 1;
    *g = Some(Shelf { list, files, want: 0..0, have: HashSet::new(), busy: HashSet::new(), queue: VecDeque::new(), workers: true });
    crate::bus::post(move |s| {
        let w = &mut s.wallpaper;
        (w.items, w.list, w.folder) = (items, list, dir);
    });
}

fn visible(list: u32, a: usize, b: usize) {
    let mut g = shelf();
    let Some(s) = g.as_mut().filter(|s| s.list == list) else { return };
    let n = s.files.len();
    let (a, b) = (a.min(n), b.min(n));
    s.want = a.saturating_sub(48)..(b + 48).min(n);
    s.queue = (a..b).chain(b..(b + 32).min(n)).chain((a.saturating_sub(8)..a).rev()).filter(|i| !s.have.contains(i) && !s.busy.contains(i)).collect();
    let far: Vec<usize> = s.have.iter().copied().filter(|i| !s.want.contains(i)).collect();
    s.have.retain(|i| s.want.contains(i));
    if !far.is_empty() {
        drop_thumbs(list, far);
    }
    WORK.notify_all();
}

fn unload() {
    let mut g = shelf();
    let Some(s) = g.as_mut() else { return };
    s.queue.clear();
    s.want = 0..0;
    let all: Vec<usize> = s.have.drain().collect();
    if !all.is_empty() {
        drop_thumbs(s.list, all);
    }
}

fn drop_thumbs(list: u32, which: Vec<usize>) {
    crate::bus::post(move |s| {
        if s.wallpaper.list == list {
            for i in which {
                if let Some(it) = s.wallpaper.items.get_mut(i) {
                    it.thumb = None;
                }
            }
        }
    });
}

fn worker() {
    let wic = Wic::new();
    let mut g = shelf();
    loop {
        let Some((i, list, file)) = g.as_mut().and_then(|s| {
            let i = s.queue.pop_front()?;
            s.busy.insert(i);
            Some((i, s.list, s.files.get(i)?.clone()))
        }) else {
            g = WORK.wait(g).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        drop(g);
        let img = thumbnail(wic.as_ref(), &file);
        g = shelf();
        let Some(s) = g.as_mut().filter(|s| s.list == list) else { continue };
        s.busy.remove(&i);
        if !s.want.contains(&i) {
            continue;
        }
        s.have.insert(i);
        crate::bus::post(move |s| {
            if s.wallpaper.list == list
                && let Some(it) = s.wallpaper.items.get_mut(i)
            {
                it.broken = img.is_none();
                it.thumb = img;
            }
        });
    }
}

fn browse(picker: Picker) {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    // Shell dialogs need a single-threaded apartment and pump messages themselves.
    let t = std::thread::Builder::new().name("wallpaper-dialog".into()).spawn(move || {
        let picked = unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok() {
                let r = ask(picker);
                CoUninitialize();
                r
            } else {
                None
            }
        };
        OPEN.store(false, Ordering::Release);
        if let Some(path) = picked {
            match picker {
                Picker::File => CMD.send(WallpaperCmd::Set(path)),
                Picker::Folder => {
                    CMD.send(WallpaperCmd::Folder(path));
                    crate::bus::post(|s| s.request = Some(crate::state::Request::Open(crate::island::Panel::Wallpaper)));
                }
            }
        }
    });
    if t.is_err() {
        OPEN.store(false, Ordering::Release);
    }
}

fn dialog(picker: Picker) -> windows::core::Result<IFileOpenDialog> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR;
        match picker {
            Picker::Folder => d.SetOptions(options | FOS_PICKFOLDERS)?,
            Picker::File => {
                d.SetOptions(options | FOS_FILEMUSTEXIST)?;
                let spec = HSTRING::from(format!("*.{}", PICTURE_EXTENSIONS.join(";*.")));
                d.SetFileTypes(&[Common::COMDLG_FILTERSPEC { pszName: w!("Pictures"), pszSpec: PCWSTR(spec.as_ptr()) }])?;
                d.SetTitle(w!("Choose wallpaper"))?;
                d.SetOkButtonLabel(w!("Set wallpaper"))?;
            }
        }
        Ok(d)
    }
}

fn ask(picker: Picker) -> Option<PathBuf> {
    unsafe {
        let d = dialog(picker).ok()?;
        if let Ok(at) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder().as_path()), None) {
            let _ = d.SetFolder(&at);
        }
        // Fails when cancelled.
        d.Show(None).ok()?;
        let path = PathBuf::from(take(d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?));
        if path.as_os_str().is_empty() || (picker == Picker::File && !is_picture(&path)) {
            return None;
        }
        Some(path)
    }
}

// ---- thumbnails ----

fn thumbs_dir() -> PathBuf {
    config::dir().join("thumbs")
}

/// From the cache on disk, or made and cached.
fn thumbnail(wic: Option<&Wic>, file: &Entry) -> Option<Image> {
    let mut h = DefaultHasher::new();
    (file, THUMB).hash(&mut h);
    let dir = thumbs_dir();
    let cached = dir.join(format!("{:016x}.jpg", h.finish()));
    if let Some(i) = std::fs::read(&cached).ok().and_then(|b| Image::decode(&b, 4096)) {
        return Some(i);
    }
    let img = decode(wic, &file.2, Fit::Cover(THUMB.0, THUMB.1))?;
    let rgb: Vec<u8> = img.px.chunks_exact(4).flat_map(|p| [0, 1, 2].map(|i| (p[i] as u32 * p[3] as u32 / 255) as u8)).collect();
    let mut out = vec![];
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode(&rgb, img.w, img.h, image::ExtendedColorType::Rgb8);
    if enc.is_ok() && std::fs::create_dir_all(&dir).is_ok() {
        config::write_atomic(&cached, &out);
    }
    Some(img)
}

/// Keeps the cache folder from growing without end.
fn trim() {
    let Ok(rd) = std::fs::read_dir(thumbs_dir()) else { return };
    let mut all: Vec<_> = rd.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if all.len() > 2 * MAX_CACHED {
        all.sort();
        for (_, p) in &all[..all.len() - MAX_CACHED] {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[derive(Clone, Copy)]
enum Fit {
    Inside(u32),
    Cover(u32, u32),
}

/// Windows' own decoders: more formats than ours, and large JPEGs are decoded at reduced size.
struct Wic(IWICImagingFactory);

impl Wic {
    fn new() -> Option<Wic> {
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok().map(Wic)
    }
    fn open(&self, path: &Path, fit: Fit) -> windows::core::Result<Image> {
        unsafe {
            let f = &self.0;
            let dec = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let frame = dec.GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            if w == 0 || h == 0 {
                return Err(E_INVALIDARG.into());
            }
            let turn = orientation(&frame);
            let sideways = turn.0 & 1 != 0;
            let (vw, vh) = if sideways { (h, w) } else { (w, h) };
            let k = match fit {
                Fit::Inside(m) => m as f32 / vw.max(vh) as f32,
                Fit::Cover(a, b) => (a as f32 / vw as f32).max(b as f32 / vh as f32),
            }
            .min(1.0);
            let size = |v: u32| ((v as f32 * k).round() as u32).max(1);
            let scaler = f.CreateBitmapScaler()?;
            scaler.Initialize(&frame, size(w), size(h), WICBitmapInterpolationModeFant)?;
            let conv = f.CreateFormatConverter()?;
            conv.Initialize(&scaler, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            // Rotating reads column by column, which must not decode the file each time.
            let small = f.CreateBitmapFromSource(&conv, WICBitmapCacheOnLoad)?;
            let rot = f.CreateBitmapFlipRotator()?;
            rot.Initialize(&small, turn)?;
            let (mut w, mut h) = (0, 0);
            rot.GetSize(&mut w, &mut h)?;
            let mut r = WICRect { X: 0, Y: 0, Width: w as i32, Height: h as i32 };
            if let Fit::Cover(a, b) = fit {
                // Pictures smaller than the thumbnail keep their pixels and lose only the overhang.
                let q = (w as f32 / a as f32).min(h as f32 / b as f32).min(1.0);
                let (a, b) = (((a as f32 * q) as u32).clamp(1, w), ((b as f32 * q) as u32).clamp(1, h));
                r = WICRect { X: ((w - a) / 2) as i32, Y: ((h - b) / 2) as i32, Width: a as i32, Height: b as i32 };
            }
            let mut px = vec![0u8; (r.Width * r.Height * 4) as usize];
            rot.CopyPixels(&r, r.Width as u32 * 4, &mut px)?;
            Ok(Image::from_rgba(r.Width as u32, r.Height as u32, px))
        }
    }
}

/// EXIF orientation as the transform that undoes it. WIC flips first, then rotates.
fn orientation(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    upright(exif_orientation(frame).unwrap_or(1))
}
fn exif_orientation(frame: &IWICBitmapFrameDecode) -> Option<u16> {
    let q = unsafe { frame.GetMetadataQueryReader() }.ok()?;
    let mut v = Default::default();
    [w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}")].into_iter().find_map(|n| {
        unsafe { q.GetMetadataByName(n, &mut v) }.ok()?;
        u16::try_from(&v).ok()
    })
}
fn upright(tag: u16) -> WICBitmapTransformOptions {
    match tag {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

fn decode(wic: Option<&Wic>, path: &Path, fit: Fit) -> Option<Image> {
    if let Some(i) = wic.and_then(|w| w.open(path, fit).ok()) {
        return Some(i);
    }
    let img = image::load_from_memory(&std::fs::read(path).ok()?).ok()?;
    let img = match fit {
        Fit::Inside(m) => img.thumbnail(m, m),
        Fit::Cover(w, h) => img.resize_to_fill(w, h, image::imageops::FilterType::Triangle),
    }
    .to_rgba8();
    let (w, h) = img.dimensions();
    Some(Image::from_rgba(w, h, img.into_raw()))
}

// ---- colour ----

/// Colour to tint the theme with: the hue most of the colourful area shares, at a strength that
/// follows how colourful the picture is. Grey pictures give a near-grey.
pub fn seed(img: &Image) -> Color {
    const N: usize = 36;
    let ramp = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // Per hue: weight, weighted cos and sin, weighted saturation, area.
    let mut bins = [[0f32; 5]; N];
    let mut area = 0.0;
    let step = ((img.w * img.h) as usize / 12_000).max(1);
    for p in img.px.chunks_exact(4).step_by(step).filter(|p| p[3] > 127) {
        let (l, c, h) = Color::rgb(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0).to_oklch();
        // Chroma over lightness does not change with exposure, so a dark blue counts as blue.
        let sat = (c / l.max(0.05)).min(0.45);
        let seen = ramp(0.08, 0.32, l) * (1.0 - 0.5 * ramp(0.88, 1.0, l));
        area += seen;
        // Yellow-greens turn to mud in a dark theme: they win only when little else is there.
        let olive = ramp(0.60, 1.0, (h - 1.88).cos().max(0.0));
        let w = seen * sat * ramp(0.02, 0.12, sat) * (1.0 - 0.55 * olive);
        let b = &mut bins[((h / std::f32::consts::TAU + 1.0).fract() * N as f32) as usize % N];
        for (v, x) in b.iter_mut().zip([w, w * h.cos(), w * h.sin(), w * sat, seen * ramp(0.03, 0.10, sat)]) {
            *v += x;
        }
    }
    let near = |i: usize, k: usize| (0..N).filter(move |j| (i + N - j) % N <= k || (j + N - i) % N <= k);
    let best = (0..N).max_by(|a, b| near(*a, 1).map(|j| bins[j][0]).sum::<f32>().total_cmp(&near(*b, 1).map(|j| bins[j][0]).sum())).unwrap_or(0);
    let mut sum = [0f32; 5];
    for j in near(best, 2) {
        sum.iter_mut().zip(bins[j]).for_each(|(a, b)| *a += b);
    }
    if sum[0] <= 1e-4 || area <= 1e-4 {
        return Color::from_oklch(0.62, 0.0, 0.0);
    }
    let hue = sum[2].atan2(sum[1]);
    // A speck of colour in a grey picture should not take over.
    let share = ramp(0.0, 0.10, sum[4] / area);
    Color::from_oklch(0.62, (sum[3] / sum[0] * 0.62 * share).min(0.15), hue)
}

/// A painted-looking landscape: sky from `a` to `b`, sun, and three ridges.
fn landscape(a: u32, b: u32, ground: u32, n: u32) -> Image {
    let (w, h) = (160u32, 90u32);
    let (a, b, g) = (hex(a), hex(b), hex(ground));
    let f = n as f32;
    let (sx, sy) = (0.25 + (f * 0.37).fract() * 0.5, 0.42 + (f * 0.23).fract() * 0.15);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let cloud = ((u * 9.0 + v * 14.0 + f).sin() * (u * 4.0 - v * 21.0 + f * 1.7).sin()).max(0.0) * 0.16 * (1.0 - v);
            let mut c = a.mix(b, (v * 1.5).min(1.0)).mix(hex(0xFFFFFF), cloud);
            let d = (((u - sx) * 1.78).powi(2) + (v - sy).powi(2)).sqrt();
            c = c.mix(hex(0xFFF3D6), (1.0 - d / 0.34).clamp(0.0, 1.0).powi(2) * 0.6);
            for r in 0..3 {
                let r = r as f32;
                let top = 0.60 + r * 0.12 + 0.055 * (u * (6.0 + r * 3.0) + f * 2.1 + r * 4.0).sin() + 0.02 * (u * 27.0 + f + r).sin();
                if v > top {
                    c = b.mix(g, 0.45 + r * 0.25);
                }
            }
            px.extend([(c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8, 255]);
        }
    }
    Image::from_rgba(w, h, px)
}

pub fn demo() -> Wallpaper {
    let all = [
        ("twilight", 0x5A1D16, 0xE2A04A, 0x1A0F0A),
        ("ocean", 0x0E3355, 0x6FC3D6, 0x062033),
        ("forest", 0x25483A, 0xB9CF8A, 0x0C1D12),
        ("dusk", 0x2B1B4E, 0xF08C72, 0x150B24),
        ("dunes", 0xC9925A, 0xF6DDB0, 0x6B3F20),
        ("aurora", 0x07131F, 0x3FBF9A, 0x04090F),
        ("cherry", 0xE9A8B8, 0xFBE3E4, 0x8A4A5E),
        ("slate", 0x4A4F57, 0xAEB4BC, 0x1E2126),
        ("canyon", 0x7A2E1C, 0xF0B277, 0x3A130B),
        ("glacier", 0x4C7FA8, 0xDCEEF7, 0x1F3F5A),
        ("lavender", 0x5B4B8A, 0xD9C4EC, 0x2A2145),
        ("harbor", 0x1D2F4F, 0xE8B96A, 0x0A1222),
        ("meadow", 0x5FA3D6, 0xDDEDB2, 0x2F5A24),
        ("ember", 0x160A08, 0xD8481E, 0x0A0403),
        ("fog", 0x8D9698, 0xD9DEDD, 0x3E4748),
        ("lagoon", 0x0B5E6B, 0xA8E6CF, 0x063039),
        ("midnight", 0x05070F, 0x2C3A78, 0x020308),
        ("autumn", 0x8C5A2B, 0xF3C969, 0x4A2410),
        ("coral", 0xD95F59, 0xFCD5B5, 0x5E2230),
        ("pine", 0x10302C, 0x7FB39B, 0x061412),
    ];
    let items: Vec<Item> =
        all.iter().enumerate().map(|(i, (n, a, b, g))| Item { path: format!("C:/Pictures/{n}.jpg").into(), thumb: Some(landscape(*a, *b, *g, i as u32)), broken: false }).collect();
    Wallpaper { path: items[0].path.clone(), thumb: items[0].thumb.clone(), color: Some(hex(0xB8402A)), items, list: 1, folder: "C:/Pictures".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(c: u32) -> Image {
        Image::from_rgba(32, 18, [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255].repeat(32 * 18))
    }
    fn chroma_hue(i: &Image) -> (f32, f32) {
        let (_, c, h) = seed(i).to_oklch();
        (c, h.to_degrees().rem_euclid(360.0))
    }

    #[test]
    fn seeds() {
        for grey in [0x000000, 0x202020, 0x808080, 0xFFFFFF] {
            assert!(chroma_hue(&flat(grey)).0 < 0.01, "{grey:x}");
        }
        // Dark and light versions of a colour give about the same tint.
        let (dark, light) = (chroma_hue(&flat(0x0A1430)), chroma_hue(&flat(0x5F7FD8)));
        assert!(dark.0 > 0.06 && (dark.1 - light.1).abs() < 25.0, "{dark:?} {light:?}");
        let red = chroma_hue(&flat(0xA02018));
        assert!(red.0 > 0.10 && (red.1 < 45.0 || red.1 > 350.0), "{red:?}");
    }

    #[test]
    fn a_speck_does_not_tint() {
        let mut px = [128u8, 128, 128, 255].repeat(100 * 50);
        px[..4 * 10].copy_from_slice(&[255u8, 0, 0, 255].repeat(10));
        assert!(chroma_hue(&Image::from_rgba(100, 50, px)).0 < 0.03);
    }

    #[test]
    fn pictures() {
        assert!(is_picture(Path::new("a/B.JPG")) && is_picture(Path::new("x.webp")));
        assert!(!is_picture(Path::new("desktop.ini")) && !is_picture(Path::new("jpg")));
        assert!(same_file(Path::new(r"C:\A\b.JPG"), Path::new(r"c:\a\B.jpg")));
    }

    #[test]
    fn picker_modes() -> windows::core::Result<()> {
        let (file, folder) = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let options = |picker| dialog(picker).and_then(|d| d.GetOptions());
            let modes = (options(Picker::File), options(Picker::Folder));
            CoUninitialize();
            modes
        };
        let file = file?;
        assert!(file.contains(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST));
        assert!(!file.contains(FOS_PICKFOLDERS));
        assert!(!file.contains(FOS_ALLOWMULTISELECT));
        assert!(folder?.contains(FOS_FORCEFILESYSTEM | FOS_PICKFOLDERS));
        Ok(())
    }

    fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    #[test]
    fn decodes_and_crops() {
        com();
        let dir = std::env::temp_dir().join(format!("topbar-wall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.png");
        image::RgbImage::from_fn(900, 1200, |_, y| image::Rgb([if y < 600 { 255 } else { 0 }, 0, 0])).save(&p).unwrap();
        let wic = Wic::new();
        assert!(wic.is_some());
        for w in [wic.as_ref(), None] {
            let i = decode(w, &p, Fit::Cover(THUMB.0, THUMB.1)).unwrap();
            assert_eq!((i.w, i.h), THUMB);
            assert!(i.px[0] > 250 && i.px[i.px.len() - 4] < 5);
            let i = decode(w, &p, Fit::Inside(360)).unwrap();
            assert_eq!((i.w, i.h), (270, 360));
        }
        std::fs::write(&p, b"not a picture").unwrap();
        assert!(decode(wic.as_ref(), &p, Fit::Inside(360)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exif_turns() {
        com();
        let f = Wic::new().unwrap().0;
        // Stored 3x2 pixels, numbered row by row; what each tag should show.
        let px: Vec<u8> = (0..6u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let want: [(u16, u32, [u8; 6]); 8] = [
            (1, 3, [0, 1, 2, 3, 4, 5]),
            (2, 3, [2, 1, 0, 5, 4, 3]),
            (3, 3, [5, 4, 3, 2, 1, 0]),
            (4, 3, [3, 4, 5, 0, 1, 2]),
            (5, 2, [0, 3, 1, 4, 2, 5]),
            (6, 2, [3, 0, 4, 1, 5, 2]),
            (7, 2, [5, 2, 4, 1, 3, 0]),
            (8, 2, [2, 5, 1, 4, 0, 3]),
        ];
        for (tag, w, want) in want {
            let mut out = [0u8; 24];
            unsafe {
                let b = f.CreateBitmapFromMemory(3, 2, &GUID_WICPixelFormat32bppRGBA, 12, &px).unwrap();
                let r = f.CreateBitmapFlipRotator().unwrap();
                r.Initialize(&b, upright(tag)).unwrap();
                r.CopyPixels(std::ptr::null(), w * 4, &mut out).unwrap();
            }
            assert_eq!(out.chunks(4).map(|c| c[0]).collect::<Vec<_>>(), want, "tag {tag}");
        }
    }

    /// Reads the real state; prints kinds, counts and timings only.
    #[test]
    #[ignore]
    fn live() {
        com();
        let wic = Wic::new();
        let t = Instant::now();
        let d = desktop().unwrap();
        println!("{} monitors", monitors(&d).len());
        let l = Look::current().unwrap();
        println!(
            "look in {:?}: file {}, plain {}, fallback copy {}",
            t.elapsed(),
            l.stamp.is_some(),
            l.solid.is_some(),
            l.path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Transcoded"))
        );
        let t = Instant::now();
        let i = decode(wic.as_ref(), &l.path, Fit::Inside(360));
        println!("decoded {} in {:?}", i.is_some(), t.elapsed());
        let t = Instant::now();
        let c = i.as_ref().map(seed);
        println!("seed {} in {:?}", c.is_some(), t.elapsed());
        let t = Instant::now();
        let mut found = vec![];
        collect(&folder(), 0, &mut found);
        println!("{} pictures listed in {:?}", found.len(), t.elapsed());
        let t = Instant::now();
        let ok = found.iter().take(12).filter(|f| decode(wic.as_ref(), &f.2, Fit::Cover(THUMB.0, THUMB.1)).is_some()).count();
        println!("{ok} of {} thumbnails in {:?}", found.len().min(12), t.elapsed());
    }

    /// TOPBAR_SEEDS=dir;out.png: writes a sheet of pictures next to the theme they give.
    #[test]
    #[ignore]
    fn sheet() {
        com();
        let v = std::env::var("TOPBAR_SEEDS").unwrap();
        let (dir, out) = v.split_once(';').unwrap();
        let wic = Wic::new();
        let mut found = vec![];
        collect(Path::new(dir), 0, &mut found);
        found.sort_by(|a, b| a.2.cmp(&b.2));
        let (cw, ch, cols) = (410u32, 112u32, 4u32);
        let mut sheet = image::RgbImage::new(cw * cols, ch * (found.len() as u32).div_ceil(cols));
        for (n, f) in found.iter().enumerate() {
            let Some(i) = decode(wic.as_ref(), &f.2, Fit::Cover(192, 108)) else { continue };
            let (x0, y0) = (n as u32 % cols * cw, n as u32 / cols * ch);
            for y in 0..i.h {
                for x in 0..i.w {
                    let k = ((y * i.w + x) * 4) as usize;
                    sheet.put_pixel(x0 + x, y0 + y, image::Rgb([i.px[k], i.px[k + 1], i.px[k + 2]]));
                }
            }
            let c = seed(&i);
            let t = crate::ui::Theme::from_seed(c, 1.0);
            for (j, c) in [c, t.pill, t.panel_top, t.panel_bottom, t.accent, t.strong].into_iter().enumerate() {
                for y in 0..108 {
                    for x in 0..34 {
                        sheet.put_pixel(x0 + 196 + j as u32 * 34 + x, y0 + y, image::Rgb([c.r, c.g, c.b].map(|v| (v * 255.0) as u8)));
                    }
                }
            }
        }
        sheet.save(out).unwrap();
    }
}
