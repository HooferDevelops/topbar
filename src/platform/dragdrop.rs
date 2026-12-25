//! OLE drag and drop, in and out of the bar, and the same formats on the clipboard.
use super::{wide, window};
use crate::bus;
use crate::services::stash::{self, StashKind};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::StructuredStorage::StgCreateDocfile;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, GetCursorPos};
use windows::core::{BOOL, HRESULT, PCWSTR, Ref, Result, w};
use windows_core::implement;

thread_local! {
    /// A drag that started in the bar is under way.
    static OUT: Cell<bool> = const { Cell::new(false) };
}

/// Makes the input window a drop target. Dropped content goes to `services::stash` through `bus::post`,
/// and `Input::drag_over` is kept current through `window::drag_input`.
pub fn register(hwnd: HWND) {
    let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    let t: IDropTarget = Target { hwnd, helper, kind: Cell::new(None) }.into();
    if let Err(e) = unsafe { RegisterDragDrop(hwnd, &t) } {
        crate::log!("drop target: {e}");
    }
}
pub fn revoke(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

// ---- formats ----

struct Formats {
    files: u16,
    contents: u16,
    url: u16,
    url_a: u16,
    moz_url: u16,
    png: u16,
}
fn formats() -> &'static Formats {
    static F: OnceLock<Formats> = OnceLock::new();
    F.get_or_init(|| {
        let f = |n: PCWSTR| unsafe { RegisterClipboardFormatW(n) } as u16;
        Formats {
            files: f(CFSTR_FILEDESCRIPTORW),
            contents: f(CFSTR_FILECONTENTS),
            url: f(CFSTR_INETURLW),
            url_a: f(w!("UniformResourceLocator")),
            moz_url: f(w!("text/x-moz-url")),
            png: f(w!("PNG")),
        }
    })
}
const HDROP_CF: u16 = CF_HDROP.0;
const TEXT_CF: u16 = CF_UNICODETEXT.0;
const DIB_CF: u16 = CF_DIB.0;
const DIB5_CF: u16 = CF_DIBV5.0;
const MEMORY: u32 = (TYMED_HGLOBAL.0 | TYMED_ISTREAM.0) as u32;

fn format(cf: u16, index: i32, tymed: u32) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed }
}
fn has(d: &IDataObject, cf: u16) -> bool {
    [-1, 0].iter().any(|i| unsafe { d.QueryGetData(&format(cf, *i, MEMORY)) } == S_OK)
}

struct Medium(STGMEDIUM);
impl Drop for Medium {
    fn drop(&mut self) {
        unsafe { ReleaseStgMedium(&mut self.0) }
    }
}
fn get(d: &IDataObject, cf: u16, index: i32, tymed: u32) -> Option<Medium> {
    unsafe { d.GetData(&format(cf, index, tymed)) }.ok().map(Medium)
}

fn read_global(h: HGLOBAL) -> Option<Vec<u8>> {
    unsafe {
        let n = GlobalSize(h);
        let p = GlobalLock(h) as *const u8;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, n).to_vec();
        let _ = GlobalUnlock(h);
        Some(v)
    }
}
/// Copies a stream from its start.
fn read_stream(st: &IStream, out: &mut dyn Write) -> std::io::Result<()> {
    let mut buf = vec![0u8; 1 << 16];
    unsafe {
        let _ = st.Seek(0, STREAM_SEEK_SET, None);
        loop {
            let mut n = 0u32;
            st.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut n)).ok().map_err(std::io::Error::other)?;
            if n == 0 {
                return Ok(());
            }
            out.write_all(&buf[..n as usize])?;
        }
    }
}
fn bytes(d: &IDataObject, cf: u16) -> Option<Vec<u8>> {
    let m = get(d, cf, -1, MEMORY)?;
    unsafe {
        match TYMED(m.0.tymed as i32) {
            TYMED_HGLOBAL => read_global(m.0.u.hGlobal),
            TYMED_ISTREAM => {
                let mut v = vec![];
                read_stream((*m.0.u.pstm).as_ref()?, &mut v).ok()?;
                Some(v)
            }
            _ => None,
        }
    }
}
fn utf16(b: &[u8]) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u)
}

// ---- reading ----

enum Got {
    Files(Vec<PathBuf>),
    Link(String, String),
    Text(String),
    Png(Vec<u8>),
    Dib(Vec<u8>),
}

/// What a data object can give us, without asking for the data.
fn offers(d: &IDataObject) -> Option<StashKind> {
    let f = formats();
    let any = |c: &[u16]| c.iter().any(|c| has(d, *c));
    let url = any(&[f.url, f.url_a, f.moz_url]);
    // Pages offer a picture as a file next to its address, and a link as a ".url" file.
    let first = bytes(d, f.files).and_then(|b| descriptors(&b).into_iter().next()).filter(|v| !url || !shortcut(&v.name));
    if has(d, HDROP_CF) {
        Some(StashKind::File)
    } else if let Some(v) = first {
        Some(if v.folder { StashKind::Folder } else { stash::guess(Path::new(&v.name)) })
    } else if url {
        Some(StashKind::Link)
    } else if has(d, TEXT_CF) {
        Some(StashKind::Text)
    } else {
        any(&[f.png, DIB5_CF, DIB_CF]).then_some(StashKind::Image)
    }
}

fn shortcut(name: &str) -> bool {
    name.to_lowercase().ends_with(".url")
}
/// Takes the best form on offer. Data without a file of its own is written to `dir`.
fn read(d: &IDataObject, dir: &Path) -> Option<Got> {
    let f = formats();
    if let Some(v) = hdrop(d).filter(|v| !v.is_empty()) {
        return Some(Got::Files(v.into_iter().map(|p| keep(p, dir)).collect()));
    }
    let list = bytes(d, f.files).map(|b| descriptors(&b)).unwrap_or_default();
    let save = || Some(save_files(d, &list, dir)).filter(|v| !v.is_empty()).map(Got::Files);
    if list.iter().any(|v| !shortcut(&v.name))
        && let Some(g) = save()
    {
        return Some(g);
    }
    let moz = bytes(d, f.moz_url).map(|b| utf16(&b)).unwrap_or_default();
    let (moz_url, moz_title) = moz.split_once('\n').unwrap_or((&moz, ""));
    let url = bytes(d, f.url).map(|b| utf16(&b)).or_else(|| bytes(d, f.url_a).map(|b| String::from_utf8_lossy(&b).split('\0').next().unwrap_or("").into()));
    if let Some(url) = url.as_deref().into_iter().chain([moz_url]).map(str::trim).find(|u| !u.is_empty()) {
        let named = list.first().and_then(|v| v.name.rsplit_once('.')).map_or("", |p| p.0);
        let title = if moz_title.trim().is_empty() { named } else { moz_title };
        return Some(Got::Link(url.into(), title.into()));
    }
    if let Some(g) = save() {
        return Some(g);
    }
    if let Some(t) = bytes(d, TEXT_CF).map(|b| utf16(&b)).filter(|t| !t.trim().is_empty()) {
        return Some(Got::Text(t));
    }
    if let Some(b) = bytes(d, f.png) {
        return Some(Got::Png(b));
    }
    bytes(d, DIB5_CF).or_else(|| bytes(d, DIB_CF)).map(Got::Dib)
}

fn hdrop(d: &IDataObject) -> Option<Vec<PathBuf>> {
    let m = get(d, HDROP_CF, -1, TYMED_HGLOBAL.0 as u32)?;
    if m.0.tymed != TYMED_HGLOBAL.0 as u32 {
        return None;
    }
    unsafe {
        let h = HDROP(m.0.u.hGlobal.0);
        let n = DragQueryFileW(h, u32::MAX, None);
        let one = |i| {
            let mut buf = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
            let n = DragQueryFileW(h, i, Some(&mut buf)) as usize;
            PathBuf::from(String::from_utf16_lossy(&buf[..n]))
        };
        Some((0..n).map(one).collect())
    }
}

#[derive(Debug, PartialEq)]
struct Descriptor {
    name: String,
    folder: bool,
    size: Option<u64>,
}
/// Parses a FILEGROUPDESCRIPTORW.
fn descriptors(b: &[u8]) -> Vec<Descriptor> {
    const LEN: usize = 592;
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    if b.len() < 4 {
        return vec![];
    }
    let n = u32_at(b, 0) as usize;
    b[4..]
        .chunks_exact(LEN)
        .take(n)
        .map(|e| {
            let flags = u32_at(e, 0);
            let set = |f: FD_FLAGS| flags & f.0 as u32 != 0;
            Descriptor {
                name: utf16(&e[72..]),
                folder: set(FD_ATTRIBUTES) && u32_at(e, 36) & 0x10 != 0,
                size: set(FD_FILESIZE).then(|| ((u32_at(e, 64) as u64) << 32) | u32_at(e, 68) as u64),
            }
        })
        .collect()
}
/// Safe relative path of a dropped virtual file.
fn parts(name: &str) -> Vec<String> {
    name.split(['\\', '/']).filter(|p| !p.is_empty() && *p != "." && *p != "..").map(|p| stash::clean(p, 120)).collect()
}

/// Writes virtual files into `dir`; returns the top-level paths.
fn save_files(d: &IDataObject, list: &[Descriptor], dir: &Path) -> Vec<PathBuf> {
    let (mut tops, mut out) = (HashMap::<String, PathBuf>::new(), vec![]);
    for (i, v) in list.iter().enumerate() {
        let p = parts(&v.name);
        let Some((first, rest)) = p.split_first() else { continue };
        let top = tops.entry(first.clone()).or_insert_with(|| unique(dir, first)).clone();
        let path = rest.iter().fold(top.clone(), |a, b| a.join(b));
        let ok = if v.folder {
            std::fs::create_dir_all(&path).is_ok()
        } else {
            let _ = path.parent().map(std::fs::create_dir_all);
            save_file(d, i as i32, &path, v.size).inspect_err(|e| crate::log!("drop: {e}")).is_ok()
        };
        if ok && !out.contains(&top) {
            out.push(top);
        }
    }
    out
}
fn save_file(d: &IDataObject, index: i32, path: &Path, size: Option<u64>) -> anyhow::Result<()> {
    let m = get(d, formats().contents, index, MEMORY | TYMED_ISTORAGE.0 as u32).ok_or_else(|| anyhow::anyhow!("no contents"))?;
    unsafe {
        match TYMED(m.0.tymed as i32) {
            TYMED_HGLOBAL => {
                let mut b = read_global(m.0.u.hGlobal).unwrap_or_default();
                // Memory blocks are rounded up.
                b.truncate(size.unwrap_or(u64::MAX).min(b.len() as u64) as usize);
                std::fs::write(path, b)?;
            }
            TYMED_ISTREAM => {
                let st = (*m.0.u.pstm).as_ref().ok_or_else(|| anyhow::anyhow!("no stream"))?;
                let r = std::fs::File::create(path).and_then(|mut f| read_stream(st, &mut f));
                if r.is_err() {
                    let _ = std::fs::remove_file(path);
                }
                r?;
            }
            TYMED_ISTORAGE => {
                let st = (*m.0.u.pstg).as_ref().ok_or_else(|| anyhow::anyhow!("no storage"))?;
                let p = wide(&path.to_string_lossy());
                let to = StgCreateDocfile(PCWSTR(p.as_ptr()), STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE, None)?;
                st.CopyTo(None, None, &to)?;
                to.Commit(STGC_DEFAULT.0 as u32)?;
            }
            t => anyhow::bail!("medium {}", t.0),
        }
    }
    // Came from a browser or a mail: keep Windows' warnings when it is opened.
    let _ = std::fs::write(format!("{}:Zone.Identifier", path.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
    Ok(())
}
/// A path in `dir` that does not exist yet.
fn unique(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = name.rsplit_once('.').filter(|s| !s.0.is_empty()).map_or((name, String::new()), |(a, b)| (a, format!(".{b}")));
    (2..).map(|i| dir.join(format!("{stem} ({i}){ext}"))).find(|p| !p.exists()).unwrap_or(p)
}
/// Files in the temp folder are deleted by whoever put them there, so those are copied.
fn keep(p: PathBuf, dir: &Path) -> PathBuf {
    let (Ok(full), Ok(tmp), Ok(own)) = (p.canonicalize(), std::env::temp_dir().canonicalize(), dir.canonicalize()) else { return p };
    if !full.starts_with(&tmp) || full.starts_with(&own) || full == tmp {
        return p;
    }
    let to = unique(dir, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    match copy_all(&p, &to) {
        Ok(()) => to,
        Err(_) => p,
    }
}
fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(|_| ());
    }
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        copy_all(&e.path(), &to.join(e.file_name()))?;
    }
    Ok(())
}

/// Turns a packed DIB into PNG bytes.
fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(dib.get(i..i + 4)?.try_into().ok()?));
    let header = u32_at(0)?;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let (compression, used) = (u32_at(16)?, u32_at(32)?);
    let palette = if bits <= 8 { if used == 0 { 1 << bits } else { used } } else { used };
    let masks = if header == 40 && compression == BI_BITFIELDS.0 { 12 } else { 0 };
    let offset = 14 + header.checked_add(masks)?.checked_add(palette.checked_mul(4)?)?;
    let mut bmp = Vec::with_capacity(dib.len() + 14);
    bmp.extend(b"BM");
    bmp.extend((dib.len() as u32 + 14).to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(offset.to_le_bytes());
    bmp.extend(dib);
    let mut img = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).ok()?.to_rgba8();
    if img.pixels().all(|p| p[3] == 0) {
        img.pixels_mut().for_each(|p| p[3] = 255);
    }
    let mut out = std::io::Cursor::new(vec![]);
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Hands what was dropped or pasted to the stash; pictures are written to disk on the way.
fn deliver(g: Got) {
    match g {
        Got::Files(v) => bus::post(|s| stash::drop_files(s, v)),
        Got::Link(url, title) => bus::post(|s| stash::drop_link(s, url, title)),
        Got::Text(t) => bus::post(|s| stash::drop_text(s, t)),
        Got::Png(_) | Got::Dib(_) => crate::services::spawn("picture", move || {
            let png = match g {
                Got::Png(b) => Some(b),
                Got::Dib(b) => dib_to_png(&b),
                _ => None,
            };
            let p = unique(&stash::dir(), &chrono::Local::now().format("Image %H.%M.%S.png").to_string());
            if png.is_some_and(|b| std::fs::write(&p, b).is_ok()) {
                bus::post(|s| stash::drop_files(s, vec![p]));
            }
        }),
    }
}

/// Runs on a new thread with OLE. The clipboard needs a single-threaded apartment, which
/// `services::spawn` does not give.
fn with_ole(name: &str, f: impl FnOnce() + Send + 'static) -> Option<std::thread::JoinHandle<()>> {
    let run = move || unsafe {
        match OleInitialize(None) {
            Ok(()) => {
                f();
                OleUninitialize();
            }
            Err(e) => crate::log!("ole: {e}"),
        }
    };
    std::thread::Builder::new().name(name.into()).spawn(run).ok()
}

/// Adds whatever is on the clipboard. The owner may be slow to answer, so this has its own thread.
pub fn paste() {
    with_ole("paste", || {
        if let Some(g) = unsafe { OleGetClipboard() }.ok().and_then(|d| read(&d, &stash::dir())) {
            deliver(g);
        }
    });
}

// ---- drop target ----

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    /// Shows the source's drag picture while over the bar.
    helper: Option<IDropTargetHelper>,
    kind: Cell<Option<StashKind>>,
}

/// Copy, or link where copying is not offered; never move.
fn effect(allowed: DROPEFFECT, wanted: bool) -> DROPEFFECT {
    [DROPEFFECT_COPY, DROPEFFECT_LINK].into_iter().find(|e| wanted && allowed.0 & e.0 != 0).unwrap_or(DROPEFFECT_NONE)
}

impl Target {
    fn hover(&self, kind: Option<StashKind>, pt: Option<&POINTL>) {
        window::drag_input(kind.is_some(), Some(pt.map_or((-32000, -32000), |p| (p.x, p.y))));
        if self.kind.replace(kind) != kind {
            bus::post(move |s| match kind {
                Some(_) => (s.stash.over, s.stash.left) = (kind, None),
                None => s.stash.left = Some(s.time),
            });
        }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, fx: *mut DROPEFFECT) -> Result<()> {
        let d = data.ok()?;
        unsafe {
            let kind = if OUT.get() { None } else { offers(d) };
            *fx = effect(*fx, kind.is_some());
            self.hover(kind.filter(|_| *fx != DROPEFFECT_NONE), Some(pt));
            if let Some(h) = &self.helper {
                let _ = h.DragEnter(self.hwnd, d, &POINT { x: pt.x, y: pt.y }, *fx);
            }
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, fx: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *fx = effect(*fx, self.kind.get().is_some());
            self.hover(self.kind.get(), Some(pt));
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, *fx);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.hover(None, None);
        if let Some(h) = &self.helper {
            let _ = unsafe { h.DragLeave() };
        }
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, fx: *mut DROPEFFECT) -> Result<()> {
        let d = data.ok()?;
        unsafe {
            let can = effect(*fx, self.kind.get().is_some());
            if let Some(h) = &self.helper {
                let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, can);
            }
            let got = if can == DROPEFFECT_NONE { None } else { read(d, &stash::dir()) };
            *fx = if got.is_some() { can } else { DROPEFFECT_NONE };
            if let Some(g) = got {
                deliver(g);
            }
        }
        self.hover(None, Some(pt));
        Ok(())
    }
}

// ---- drag source ----

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() || keys.contains(MK_RBUTTON) {
            DRAGDROP_S_CANCEL
        } else if !keys.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Runs a modal OLE drag. Blocks until dropped or cancelled. Entries that are not existing files are
/// dragged as text or links.
pub fn drag_out(files: &[PathBuf]) {
    let Ok(data) = data_object(files).inspect_err(|e| crate::log!("drag: {e}")) else { return };
    set_drag_image(&data, files);
    let source: IDropSource = Source.into();
    let mut fx = DROPEFFECT_NONE;
    OUT.set(true);
    unsafe {
        let _ = DoDragDrop(&data, &source, DROPEFFECT_COPY | DROPEFFECT_LINK, &mut fx);
    }
    OUT.set(false);
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    window::drag_input(false, Some((p.x, p.y)));
}

fn is_file(p: &Path) -> bool {
    p.is_absolute() && p.exists()
}
/// The files as the shell would offer them; anything else as text, plus a small file for the desktop.
fn data_object(items: &[PathBuf]) -> Result<IDataObject> {
    let (files, texts): (Vec<_>, Vec<_>) = items.iter().partition(|p| is_file(p));
    let ids: Vec<Pidl> = files.iter().filter_map(|p| Pidl::new(p)).collect();
    let raw: Vec<*const ITEMIDLIST> = ids.iter().map(|p| p.0 as *const _).collect();
    let d: IDataObject =
        unsafe { if raw.is_empty() { SHCreateDataObject(None, None, None)? } else { SHCreateShellItemArrayFromIDLists(&raw)?.BindToHandler(None, &BHID_DataObject)? } };
    if texts.is_empty() {
        return if raw.is_empty() { Err(E_INVALIDARG.into()) } else { Ok(d) };
    }
    let texts: Vec<String> = texts.iter().map(|t| t.to_string_lossy().into_owned()).collect();
    let all = texts.join("\r\n");
    let bytes16 = |s: &str| wide(s).iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>();
    set(&d, TEXT_CF, -1, &bytes16(&all))?;
    let f = formats();
    if let [one] = &texts[..]
        && files.is_empty()
    {
        let (name, body) = match stash::as_url(one) {
            Some(u) => {
                set(&d, f.url, -1, &bytes16(&u))?;
                (format!("{}.url", stash::clean(&stash::short_url(&u), 80)), format!("[InternetShortcut]\r\nURL={u}\r\n"))
            }
            None => (format!("{}.txt", stash::clean(one.lines().next().unwrap_or(""), 60)), one.clone()),
        };
        set(&d, f.files, -1, &descriptor(&name, body.len() as u32))?;
        set(&d, f.contents, 0, body.as_bytes())?;
    }
    Ok(d)
}
fn descriptor(name: &str, size: u32) -> Vec<u8> {
    let mut b = vec![0u8; 4 + 592];
    b[0] = 1;
    b[4..8].copy_from_slice(&(FD_FILESIZE.0 as u32 | FD_UNICODE.0 as u32).to_le_bytes());
    b[72..76].copy_from_slice(&size.to_le_bytes());
    for (i, c) in name.encode_utf16().take(259).enumerate() {
        b[76 + i * 2..78 + i * 2].copy_from_slice(&c.to_le_bytes());
    }
    b
}
fn set(d: &IDataObject, cf: u16, index: i32, data: &[u8]) -> Result<()> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?;
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return Err(E_OUTOFMEMORY.into());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(h);
        let mut m = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, pUnkForRelease: ManuallyDrop::new(None) };
        // On success the data object owns the memory.
        d.SetData(&format(cf, index, TYMED_HGLOBAL.0 as u32), &m, true).inspect_err(|_| ReleaseStgMedium(&mut m))
    }
}

struct Pidl(*mut ITEMIDLIST);
impl Pidl {
    fn new(p: &Path) -> Option<Pidl> {
        let (w, mut id) = (wide(&p.to_string_lossy()), std::ptr::null_mut());
        unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut id, 0, None) }.ok()?;
        (!id.is_null()).then_some(Pidl(id))
    }
}
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) }
    }
}

const DRAG_PX: i32 = 96;

fn set_drag_image(d: &IDataObject, items: &[PathBuf]) {
    let Some(first) = items.first() else { return };
    let bmp = if is_file(first) { file_picture(first) } else { stock_picture(if stash::as_url(&first.to_string_lossy()).is_some() { SIID_WORLD } else { SIID_DOCNOASSOC }) };
    let Some(bmp) = bmp else { return };
    unsafe {
        let mut b = BITMAP::default();
        GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _));
        let (cx, cy) = (b.bmWidth, b.bmHeight);
        let img = SHDRAGIMAGE { sizeDragImage: SIZE { cx, cy }, ptOffset: POINT { x: cx / 2, y: cy * 3 / 4 }, hbmpDragImage: bmp, crColorKey: COLORREF(CLR_INVALID) };
        // The helper owns the bitmap once this succeeds.
        let r = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).and_then(|h: IDragSourceHelper| h.InitializeFromBitmap(&img, d));
        if r.is_err() {
            let _ = DeleteObject(bmp.into());
        }
    }
}
fn file_picture(p: &Path) -> Option<HBITMAP> {
    let w = wide(&p.to_string_lossy());
    unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
        f.GetImage(SIZE { cx: DRAG_PX, cy: DRAG_PX }, SIIGBF_RESIZETOFIT).ok()
    }
}
fn stock_picture(id: SHSTOCKICONID) -> Option<HBITMAP> {
    unsafe {
        let mut i = SHSTOCKICONINFO { cbSize: size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
        SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_LARGEICON, &mut i).ok()?;
        let n = 48;
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: n, biHeight: -n, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut px = std::ptr::null_mut();
        let bmp = CreateDIBSection(None, &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut px, None, 0).ok();
        if let Some(b) = bmp {
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, b.into());
            let _ = DrawIconEx(dc, 0, 0, i.hIcon, n, n, 0, None, DI_NORMAL);
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
        }
        let _ = DestroyIcon(i.hIcon);
        bmp
    }
}

// ---- copy ----

/// Puts items on the clipboard: files as files, a single picture also as a picture, the rest as text.
pub fn copy(items: Vec<PathBuf>) {
    with_ole("copy", move || {
        let r = data_object(&items).and_then(|d| unsafe {
            if let [one] = &items[..] {
                add_picture(&d, one);
            }
            OleSetClipboard(&d)?;
            // Makes the data independent of this thread.
            OleFlushClipboard()
        });
        if let Err(e) = r {
            crate::log!("copy: {e}");
        }
    });
}
fn add_picture(d: &IDataObject, p: &Path) {
    let small = std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() < 64 << 20);
    let Some(b) = small.then(|| std::fs::read(p).ok()).flatten() else { return };
    let Ok(img) = image::load_from_memory(&b) else { return };
    if image::guess_format(&b).is_ok_and(|f| f == image::ImageFormat::Png) {
        let _ = set(d, formats().png, -1, &b);
    }
    let _ = set(d, DIB_CF, -1, &to_dib(&img.to_rgba8()));
}
/// 24-bit DIB, transparent parts over white.
fn to_dib(img: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let stride = (w as usize * 3).div_ceil(4) * 4;
    let size = stride * h as usize;
    let mut out = Vec::with_capacity(40 + size);
    for v in [40, w, h, 1 | 24 << 16, BI_RGB.0, size as u32, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for row in img.rows().rev() {
        let start = out.len();
        for p in row {
            let over = |c: u8| ((c as u32 * p[3] as u32 + 255 * (255 - p[3] as u32)) / 255) as u8;
            out.extend([over(p[2]), over(p[1]), over(p[0])]);
        }
        out.resize(start + stride, 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::SHCreateMemStream;

    /// Runs on a thread with OLE, with an empty folder that is removed afterwards.
    fn ole(name: &str, f: impl FnOnce(&Path) + Send + 'static) {
        let dir = std::env::temp_dir().join(format!("topbar-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (d, ran) = (dir.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let flag = ran.clone();
        let r = with_ole(name, move || {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            f(&d)
        })
        .unwrap()
        .join();
        let _ = std::fs::remove_dir_all(&dir);
        r.unwrap();
        assert!(ran.load(std::sync::atomic::Ordering::Relaxed));
    }
    fn repo(p: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(p)
    }
    // The shell can expand 8.3 names in paths returned by HDROP.
    fn canonical_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
        paths.iter().map(|p| p.canonicalize().expect("resolve test path")).collect()
    }
    fn empty() -> IDataObject {
        unsafe { SHCreateDataObject(None, None, None).unwrap() }
    }
    fn bytes16(s: &str) -> Vec<u8> {
        wide(s).iter().flat_map(|c| c.to_le_bytes()).collect()
    }

    /// Offers a descriptor list, "abc..." in memory as file 0 and "stream" as a stream for file 1.
    #[implement(IDataObject)]
    struct Virtual(Vec<u8>);
    impl IDataObject_Impl for Virtual_Impl {
        fn GetData(&self, f: *const FORMATETC) -> Result<STGMEDIUM> {
            let f = unsafe { *f };
            let memory = |b: &[u8]| unsafe {
                let h = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
                std::ptr::copy_nonoverlapping(b.as_ptr(), GlobalLock(h) as *mut u8, b.len());
                let _ = GlobalUnlock(h);
                Ok(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, pUnkForRelease: ManuallyDrop::new(None) })
            };
            if f.cfFormat == formats().files {
                memory(&self.0)
            } else if f.cfFormat == formats().contents && f.lindex == 0 {
                memory(b"abc-rounded-up")
            } else if f.cfFormat == formats().contents && f.lindex == 1 {
                let st = unsafe { SHCreateMemStream(Some(b"stream")) };
                Ok(STGMEDIUM { tymed: TYMED_ISTREAM.0 as u32, u: STGMEDIUM_0 { pstm: ManuallyDrop::new(st) }, pUnkForRelease: ManuallyDrop::new(None) })
            } else {
                Err(DV_E_FORMATETC.into())
            }
        }
        fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn QueryGetData(&self, f: *const FORMATETC) -> HRESULT {
            if unsafe { (*f).cfFormat } == formats().files { S_OK } else { DV_E_FORMATETC }
        }
        fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
            E_NOTIMPL
        }
        fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn EnumFormatEtc(&self, _: u32) -> Result<IEnumFORMATETC> {
            Err(E_NOTIMPL.into())
        }
        fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
            Err(E_NOTIMPL.into())
        }
        fn DUnadvise(&self, _: u32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
            Err(E_NOTIMPL.into())
        }
    }

    #[test]
    fn files_from_several_folders_round_trip() {
        ole("files", |dir| {
            let all = vec![repo("Cargo.toml"), repo("src\\main.rs"), repo("src")];
            let d = data_object(&all).unwrap();
            assert_eq!(offers(&d), Some(StashKind::File));
            let Some(Got::Files(v)) = read(&d, dir) else { panic!() };
            assert_eq!(canonical_paths(&v), canonical_paths(&all));
        });
    }

    #[test]
    fn temporary_files_are_copied() {
        ole("temp", |dir| {
            let (src, own) = (dir.join("src"), dir.join("own"));
            std::fs::create_dir_all(src.join("sub")).unwrap();
            std::fs::create_dir_all(&own).unwrap();
            std::fs::write(src.join("a.txt"), "one").unwrap();
            std::fs::write(src.join("sub/b.txt"), "two").unwrap();
            std::fs::write(own.join("a.txt"), "taken").unwrap();
            let d = data_object(&[src.join("a.txt"), src.join("sub"), own.join("a.txt")]).unwrap();
            let Some(Got::Files(v)) = read(&d, &own) else { panic!() };
            let expected = ["a (2).txt", "sub", "a.txt"].map(|name| own.join(name));
            assert_eq!(canonical_paths(&v), canonical_paths(&expected));
            assert_eq!(std::fs::read_to_string(&v[0]).unwrap(), "one");
            assert_eq!(std::fs::read_to_string(v[1].join("b.txt")).unwrap(), "two");
            assert_eq!(std::fs::read_to_string(&v[2]).expect("read original file"), "taken");
        });
    }

    #[test]
    fn links_and_text_go_out_in_all_forms() {
        ole("text", |dir| {
            let url = "https://www.example.com/a?b=1";
            let d = data_object(&[url.into()]).unwrap();
            assert_eq!(offers(&d), Some(StashKind::Link));
            let Some(Got::Link(u, t)) = read(&d, dir) else { panic!() };
            assert_eq!((u.as_str(), t.as_str()), (url, "example.com a"));
            assert_eq!(utf16(&bytes(&d, TEXT_CF).unwrap()), url);

            let d = data_object(&["Dear Sam,\nhello".into()]).unwrap();
            let list = descriptors(&bytes(&d, formats().files).unwrap());
            assert_eq!(list, [Descriptor { name: "Dear Sam,.txt".into(), folder: false, size: Some(15) }]);
            let v = save_files(&d, &list, dir);
            assert_eq!(std::fs::read_to_string(&v[0]).unwrap(), "Dear Sam,\nhello");

            let d = data_object(&["one".into(), "two".into(), repo("Cargo.toml")]).unwrap();
            assert_eq!(utf16(&bytes(&d, TEXT_CF).unwrap()), "one\r\ntwo");
            assert_eq!(canonical_paths(&hdrop(&d).unwrap()), canonical_paths(&[repo("Cargo.toml")]));
            assert!(data_object(&[]).is_err());
        });
    }

    #[test]
    fn reads_virtual_files_from_memory_and_streams() {
        ole("virtual", |dir| {
            let mut b = vec![];
            for (n, name) in ["photo.png", "pack\\in\\..\\x?.txt", "photo.png"].iter().enumerate() {
                b.extend(&descriptor(name, 3)[if n == 0 { 0 } else { 4 }..]);
            }
            b[0] = 3;
            let d: IDataObject = Virtual(b).into();
            assert_eq!(offers(&d), Some(StashKind::Image));
            let Some(Got::Files(v)) = read(&d, dir) else { panic!() };
            assert_eq!(v, [dir.join("photo.png"), dir.join("pack")]);
            assert_eq!(std::fs::read(&v[0]).unwrap(), b"abc");
            assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", v[0].display())).unwrap().contains("ZoneId=3"));
            assert_eq!(std::fs::read(v[1].join("in").join("x .txt")).unwrap(), b"stream");
        });
    }

    #[test]
    fn browser_formats() {
        ole("browser", |dir| {
            let d = empty();
            set(&d, formats().moz_url, -1, &bytes16("https://a.org/x\nA page")).unwrap();
            set(&d, TEXT_CF, -1, &bytes16("https://a.org/x")).unwrap();
            let Some(Got::Link(u, t)) = read(&d, dir) else { panic!() };
            assert_eq!((u.as_str(), t.as_str()), ("https://a.org/x", "A page"));

            let d = empty();
            set(&d, TEXT_CF, -1, &bytes16("plain")).unwrap();
            assert_eq!(offers(&d), Some(StashKind::Text));
            assert!(matches!(read(&d, dir), Some(Got::Text(t)) if t == "plain"));
            assert_eq!(offers(&empty()), None);
            assert!(read(&empty(), dir).is_none());
        });
    }

    #[test]
    fn target_never_moves() {
        ole("target", |_| unsafe {
            let t: IDropTarget = Target { hwnd: HWND::default(), helper: None, kind: Cell::new(None) }.into();
            let d = data_object(&[repo("Cargo.toml")]).unwrap();
            let (keys, pt) = (MK_LBUTTON, POINTL { x: 5, y: 5 });
            let cases =
                [(DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK, DROPEFFECT_COPY), (DROPEFFECT_MOVE | DROPEFFECT_LINK, DROPEFFECT_LINK), (DROPEFFECT_MOVE, DROPEFFECT_NONE)];
            for (allowed, want) in cases {
                let mut fx = allowed;
                t.DragEnter(&d, keys, pt, &mut fx).unwrap();
                assert_eq!(fx, want);
                fx = allowed;
                t.DragOver(keys, pt, &mut fx).unwrap();
                assert_eq!(fx, want);
                t.DragLeave().unwrap();
                fx = allowed;
                t.DragOver(keys, pt, &mut fx).unwrap();
                assert_eq!(fx, DROPEFFECT_NONE);
            }
            OUT.set(true);
            let mut fx = DROPEFFECT_COPY;
            t.DragEnter(&d, keys, pt, &mut fx).unwrap();
            assert_eq!(fx, DROPEFFECT_NONE);
        });
    }

    #[test]
    fn source_follows_the_buttons() {
        let s: IDropSource = Source.into();
        unsafe {
            assert_eq!(s.QueryContinueDrag(false, MK_LBUTTON), S_OK);
            assert_eq!(s.QueryContinueDrag(false, MODIFIERKEYS_FLAGS(0)), DRAGDROP_S_DROP);
            assert_eq!(s.QueryContinueDrag(true, MK_LBUTTON), DRAGDROP_S_CANCEL);
        }
    }

    #[test]
    fn drag_pictures_attach() {
        ole("picture", |_| {
            for p in [repo("Cargo.toml"), "https://a.org".into(), "text".into()] {
                let d = data_object(std::slice::from_ref(&p)).unwrap();
                set_drag_image(&d, std::slice::from_ref(&p));
                assert!(has(&d, unsafe { RegisterClipboardFormatW(w!("DragImageBits")) } as u16), "{}", p.display());
            }
        });
    }

    #[test]
    fn bitmaps_convert() {
        let img = image::RgbaImage::from_fn(3, 2, |x, y| image::Rgba([x as u8 * 80, y as u8 * 90, 7, 255]));
        let back = image::load_from_memory(&dib_to_png(&to_dib(&img)).unwrap()).unwrap().to_rgba8();
        assert_eq!(back, img);
        // 32-bit with bit masks, as screenshots come.
        let mut d = vec![];
        for v in [40u32, 1, 1, 1 | 32 << 16, BI_BITFIELDS.0, 4, 0, 0, 0, 0, 0xFF0000, 0xFF00, 0xFF, 0x00_10_20_30] {
            d.extend(v.to_le_bytes());
        }
        let one = image::load_from_memory(&dib_to_png(&d).unwrap()).unwrap().to_rgba8();
        assert_eq!(one.get_pixel(0, 0).0, [0x10, 0x20, 0x30, 255]);
        for n in 0..d.len() {
            let _ = dib_to_png(&d[..n]);
        }
        assert!(dib_to_png(&[0xFF; 60]).is_none());
    }

    #[test]
    fn descriptor_lists_survive_garbage() {
        assert!(descriptors(&[]).is_empty());
        assert!(descriptors(&[9, 0, 0, 0, 1, 2]).is_empty());
        assert_eq!(parts("..\\..\\a/./b:c"), ["a", "b c"]);
    }
}
