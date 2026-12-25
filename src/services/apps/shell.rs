//! Shell lookups: application identity, names, shortcuts, icons and launching.
use crate::gfx::Image;
use crate::platform::wide;
use crate::services::system::{self, Task};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemServices::SFGAO_VALIDATE;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, HRESULT, Interface, PCWSTR, PWSTR, w};

/// Pixel size icons are loaded at.
const ICON: i32 = 64;

/// Runs `f` on a new thread with a single-threaded apartment, as shell calls prefer.
pub fn sta(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || unsafe {
        let ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        f();
        if ok {
            CoUninitialize();
        }
    });
}

/// Takes ownership of a string allocated by the shell.
fn take(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.is_empty())
    }
}

// ---- identity ----

/// The shell's own window-to-app mapping. It knows about ids a process set for itself, which no
/// documented call reports for other processes. Absent on systems without this interface.
#[windows::core::interface("DE25675A-72DE-44B4-9373-05170450C140")]
unsafe trait IApplicationResolver: windows::core::IUnknown {
    unsafe fn app_id_for_shortcut(&self, item: *mut c_void, id: *mut PWSTR) -> HRESULT;
    unsafe fn app_id_for_shortcut_object(&self, link: *mut c_void, item: *mut c_void, id: *mut PWSTR) -> HRESULT;
    unsafe fn app_id_for_window(&self, h: HWND, id: *mut PWSTR, no_pin: *mut BOOL, explicit: *mut BOOL, embedded: *mut BOOL) -> HRESULT;
}
const RESOLVER: GUID = GUID::from_u128(0x660b90c8_73a9_4b58_8cae_355b7f55341b);

/// Which app a window belongs to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ident {
    /// AppUserModelID, or empty.
    pub aumid: String,
    /// The app chose its id itself, so it must not be mixed with others sharing the exe.
    pub explicit: bool,
    pub exe: String,
    pub task: Option<Task>,
    /// Runs in a store-app frame: always one instance, never elevated.
    pub framed: bool,
}

pub struct Resolver(Option<IApplicationResolver>);

impl Resolver {
    pub fn new() -> Resolver {
        Resolver(unsafe { CoCreateInstance(&RESOLVER, None, CLSCTX_INPROC_SERVER) }.ok())
    }
    fn window(&self, h: HWND) -> Option<(String, bool)> {
        unsafe {
            let (mut id, mut a, mut explicit, mut c) = (PWSTR::null(), BOOL(0), BOOL(0), BOOL(0));
            self.0.as_ref()?.app_id_for_window(h, &mut id, &mut a, &mut explicit, &mut c).ok().ok()?;
            Some((take(id)?, explicit.as_bool()))
        }
    }
    fn shortcut(&self, item: &IShellItem) -> Option<String> {
        unsafe {
            let mut id = PWSTR::null();
            self.0.as_ref()?.app_id_for_shortcut(item.as_raw(), &mut id).ok().ok()?;
            take(id)
        }
    }

    pub fn ident(&self, h: HWND) -> Ident {
        let owner = super::scan::owner_pid(h);
        let class = class_name(h);
        let framed = class == "ApplicationFrameWindow";
        let pid = if framed { framed_process(h, owner).unwrap_or(owner) } else { owner };
        let (mut exe, package, mut task) = process(pid);
        // Never target a stand-in for a hung window or a frame still waiting for its app.
        if class == "Ghost" || framed && pid == owner {
            task = None;
        }
        if framed && exe.to_lowercase().ends_with("applicationframehost.exe") {
            exe.clear();
        }
        let prop = window_prop(h, &PKEY_AppUserModel_ID);
        let explicit = prop.is_some() || package.is_some();
        // A frame asks before its content exists, so only trust what the frame itself says then.
        if !framed && let Some((aumid, e)) = self.window(h) {
            return Ident { aumid, explicit: e || explicit, exe, framed, task };
        }
        Ident { aumid: prop.or(package).unwrap_or_default(), explicit, exe, framed, task }
    }
}

pub fn class_name(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n.min(b.len())])
}

/// The process whose content a store-app frame hosts.
fn framed_process(frame: HWND, host: u32) -> Option<u32> {
    unsafe {
        let mut c = HWND::default();
        for _ in 0..32 {
            c = FindWindowExW(Some(frame), Some(c), w!("Windows.UI.Core.CoreWindow"), None).ok()?;
            let mut pid = 0;
            GetWindowThreadProcessId(c, Some(&mut pid));
            if pid != 0 && pid != host {
                return Some(pid);
            }
        }
        None
    }
}

/// Exe path, package AppUserModelID and process instance.
fn process(pid: u32) -> (String, Option<String>, Option<Task>) {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return Default::default() };
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let exe = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).map(|_| String::from_utf16_lossy(&b[..n as usize])).unwrap_or_default();
        let mut n = b.len() as u32;
        let ok = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr()))) == ERROR_SUCCESS;
        let id = (ok && n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]));
        let task = system::process_created(p).and_then(|t| Task::new(pid, t, Path::new(&exe).file_name()?.to_str()?));
        let _ = CloseHandle(p);
        (exe, id, task)
    }
}
/// When the window's process started, for ordering.
pub fn started(h: HWND) -> u64 {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return u64::MAX };
        let started = system::process_created(p);
        let _ = CloseHandle(p);
        started.unwrap_or(u64::MAX)
    }
}

fn store_str(s: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let v = unsafe { s.GetValue(key) }.ok()?;
    let v = windows::core::BSTR::try_from(&v).ok()?.to_string();
    (!v.is_empty()).then_some(v)
}
fn window_prop(h: HWND, key: &PROPERTYKEY) -> Option<String> {
    store_str(&unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(h) }.ok()?, key)
}

/// Turns "{known folder}\rest" into a path; other ids are returned as they are.
pub fn expand(id: &str) -> String {
    let Some((g, rest)) = id.strip_prefix('{').and_then(|s| s.split_once("}\\")) else { return id.into() };
    let Ok(guid) = GUID::try_from(g) else { return id.into() };
    match unsafe { SHGetKnownFolderPath(&guid, KF_FLAG_DONT_VERIFY, None) }.ok().and_then(take) {
        Some(dir) => format!("{dir}\\{rest}"),
        None => id.into(),
    }
}

// ---- apps ----

/// How an app is started, named and drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Entry of the Applications folder, by AppUserModelID.
    Apps(String),
    /// Executable, shortcut or any other file.
    File(PathBuf),
    /// Command line, icon resource and name that a window supplied about itself.
    Relaunch { command: String, icon: String, name: String },
}

fn apps_item(aumid: &str) -> Option<IShellItem2> {
    let id = wide(aumid);
    let it: IShellItem2 = unsafe { SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DONT_VERIFY, PCWSTR(id.as_ptr())) }.ok()?;
    unsafe { it.GetAttributes(SFGAO_VALIDATE) }.ok()?;
    Some(it)
}
fn file_item(p: &Path) -> Option<IShellItem2> {
    let p = wide(&p.to_string_lossy());
    unsafe { SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None) }.ok()
}
fn display_name(it: &IShellItem2) -> Option<String> {
    unsafe { it.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok().and_then(take)
}
fn item_str(it: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    unsafe { it.GetString(key) }.ok().and_then(take)
}

/// An app as known to the shell, whether or not it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub aumid: String,
    /// Target executable; empty when unknown or when it needs arguments.
    pub exe: String,
    pub name: String,
    pub source: Source,
    /// "Run as administrator" makes sense.
    pub can_elevate: bool,
}

const PACKAGE_DIR: PROPERTYKEY = PROPERTYKEY { fmtid: PKEY_AppUserModel_ID.fmtid, pid: 15 };

/// Install folder of a store app, and the part of its manifest that describes it.
fn manifest(it: &IShellItem2, aumid: &str) -> Option<(PathBuf, String)> {
    let app = aumid.rsplit_once('!')?.1;
    let dir = PathBuf::from(item_str(it, &PACKAGE_DIR)?);
    let m = std::fs::read_to_string(dir.join("AppxManifest.xml")).ok()?;
    Some((dir, application(&m, app)?.into()))
}
/// The `<Application>` element with this id.
fn application<'a>(manifest: &'a str, app: &str) -> Option<&'a str> {
    let id = format!("Id=\"{app}\"");
    manifest
        .split("<Application")
        .skip(1)
        .filter(|t| t.starts_with(char::is_whitespace))
        .find(|t| t.split_once('>').is_some_and(|t| t.0.contains(&id)))
        .map(|t| t.split("</Application>").next().unwrap_or(t))
}
/// Store apps run in a sandbox unless their manifest declares a desktop program.
fn declares_desktop(app: &str) -> bool {
    app.split_once('>').is_some_and(|(tag, _)| tag.to_lowercase().contains("fulltrust"))
}
/// The app's small logo, relative to the install folder.
fn logo(app: &str) -> Option<&str> {
    let (_, v) = app.split_once("Square44x44Logo=\"")?;
    v.split('"').next()
}

fn stem(p: &str) -> String {
    Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Looks an installed app up by AppUserModelID.
pub fn known_app(aumid: &str) -> Option<Known> {
    let it = apps_item(aumid)?;
    let args = item_str(&it, &PKEY_Link_Arguments);
    let exe = item_str(&it, &PKEY_Link_TargetParsingPath).filter(|p| args.is_none() && p.to_lowercase().ends_with(".exe"));
    Some(Known {
        aumid: aumid.into(),
        exe: exe.unwrap_or_default(),
        name: display_name(&it)?,
        source: Source::Apps(aumid.into()),
        can_elevate: !aumid.contains('!') || manifest(&it, aumid).is_some_and(|m| declares_desktop(&m.1)),
    })
}

/// Resolves an entry of `config.launcher.pinned`.
pub fn known_pin(r: &Resolver, pin: &str) -> Option<Known> {
    let low = pin.to_lowercase();
    if low.ends_with(".lnk") {
        return shortcut(r, Path::new(pin));
    }
    if let Some(k) = known_app(pin) {
        return Some(k);
    }
    let path = expand(pin);
    let p = PathBuf::from(&path);
    if !p.is_absolute() || !p.exists() {
        return None;
    }
    Some(Known { aumid: String::new(), name: file_title(&p), exe: path, source: Source::File(p), can_elevate: true })
}

/// Reads a .lnk file.
pub fn shortcut(r: &Resolver, lnk: &Path) -> Option<Known> {
    if !lnk.exists() {
        return None;
    }
    let it = file_item(lnk)?;
    let own = item_str(&it, &PKEY_AppUserModel_ID);
    let args = item_str(&it, &PKEY_Link_Arguments);
    let target = item_str(&it, &PKEY_Link_TargetParsingPath).unwrap_or_default();
    let aumid = own.or_else(|| it.cast::<IShellItem>().ok().and_then(|i| r.shortcut(&i)));
    let exe = if args.is_none() && target.to_lowercase().ends_with(".exe") { expand(&target) } else { String::new() };
    Some(Known { aumid: aumid.unwrap_or_default(), exe, name: stem(&lnk.to_string_lossy()), source: Source::File(lnk.into()), can_elevate: true })
}

/// Product name of an executable.
fn file_title(p: &Path) -> String {
    let s = p.to_string_lossy();
    if !s.to_lowercase().ends_with(".exe") {
        return stem(&s);
    }
    let d = file_item(p).and_then(|i| item_str(&i, &PKEY_FileDescription)).map(|d| d.trim().to_string());
    d.filter(|d| !d.is_empty() && d.chars().count() <= 48).unwrap_or_else(|| stem(&s))
}

/// Works out name and source for a running window that no pin claims.
pub fn known_window(h: HWND, id: &Ident) -> Known {
    let known = |name, source| Known { aumid: id.aumid.clone(), exe: id.exe.clone(), name, source, can_elevate: true };
    if !id.aumid.is_empty()
        && let Some(k) = known_app(&id.aumid)
    {
        return Known { exe: id.exe.clone(), ..k };
    }
    let exe = PathBuf::from(&id.exe);
    if id.explicit
        && let Ok(s) = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(h) }
        && let Some(command) = store_str(&s, &PKEY_AppUserModel_RelaunchCommand)
    {
        let name = store_str(&s, &PKEY_AppUserModel_RelaunchDisplayNameResource).and_then(|n| if n.starts_with('@') { indirect(&n) } else { Some(n) });
        let icon = store_str(&s, &PKEY_AppUserModel_RelaunchIconResource).unwrap_or_default();
        let name = name.unwrap_or_else(|| file_title(&exe));
        return known(name.clone(), Source::Relaunch { command, icon, name });
    }
    let name = if id.exe.is_empty() { title(h) } else { file_title(&exe) };
    known(name, Source::File(exe))
}

fn indirect(s: &str) -> Option<String> {
    let mut b = [0u16; 256];
    let s = wide(s);
    unsafe { SHLoadIndirectString(PCWSTR(s.as_ptr()), &mut b, None) }.ok()?;
    let n = b.iter().position(|c| *c == 0)?;
    (n > 0).then(|| String::from_utf16_lossy(&b[..n]))
}

pub fn title(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n.min(b.len())])
}

// ---- icons ----

/// Loads an app's icon, straight alpha, `ICON` pixels where the source allows.
/// `window` supplies the icon of programs that run inside a generic host such as Java or Python.
pub fn icon(src: &Source, window: Option<isize>) -> Option<Image> {
    let from_window = || window.and_then(|h| window_icon(HWND(h as _)));
    match src {
        Source::Apps(id) => {
            let i = apps_item(id)?;
            manifest(&i, id).and_then(|(dir, app)| store_icon(&dir.join(logo(&app)?))).or_else(|| item_icon(&i)).or_else(from_window)
        }
        Source::File(p) => {
            let host = matches!(
                stem(&p.to_string_lossy()).to_lowercase().as_str(),
                "java"
                    | "javaw"
                    | "python"
                    | "pythonw"
                    | "py"
                    | "pyw"
                    | "mmc"
                    | "rundll32"
                    | "wscript"
                    | "mshta"
                    | "node"
                    | "electron"
                    | "autohotkey"
                    | "autohotkey64"
                    | "autohotkeyu64"
            );
            if host && let Some(i) = from_window() {
                return Some(i);
            }
            file_item(p).filter(|_| p.exists()).and_then(|i| item_icon(&i)).or_else(from_window)
        }
        Source::Relaunch { icon, .. } => resource_icon(icon).or_else(from_window),
    }
}

/// A store app's logo without the coloured tile the shell puts behind it. The manifest names
/// "Logo.png"; the files are called "Logo.targetsize-48_altform-unplated.png" and so on.
fn store_icon(logo: &Path) -> Option<Image> {
    let base = stem(&logo.to_string_lossy()).to_lowercase() + ".";
    let files = std::fs::read_dir(logo.parent()?).ok()?.flatten();
    let best = files.filter_map(|f| Some((logo_rank(f.file_name().to_string_lossy().to_lowercase().strip_prefix(&base)?)?, f.path()))).max_by_key(|f| f.0)?;
    let i = Image::open(best.1, ICON as u32)?;
    crop(i.w, i.h, i.px.to_vec())
}
/// Preference among the variants of a logo, from the part of the name after "logo.".
fn logo_rank(rest: &str) -> Option<(u8, i32)> {
    let quals = rest.strip_suffix("png").or_else(|| rest.strip_suffix("jpg"))?;
    let (mut size, mut kind) = (44, 1);
    for q in quals.split(['.', '_']) {
        match q.split_once('-') {
            Some(("contrast", v)) if v != "standard" => return None,
            Some(("altform", "unplated")) => kind = 3,
            Some(("altform", "lightunplated")) => kind = 0,
            Some(("targetsize", n)) => {
                size = n.parse().ok()?;
                kind = kind.max(2);
            }
            Some(("scale", n)) => size = n.parse::<i32>().ok()? * 44 / 100,
            _ => {}
        }
    }
    // Enough pixels first, then as few as possible.
    Some((kind, if size >= ICON { 1000 - size } else { size }))
}

fn item_icon(it: &IShellItem2) -> Option<Image> {
    unsafe {
        let f: IShellItemImageFactory = it.cast().ok()?;
        let bmp = f.GetImage(SIZE { cx: ICON, cy: ICON }, SIIGBF_ICONONLY).ok()?;
        let (w, h, px) = pixels(bmp)?;
        let _ = DeleteObject(bmp.into());
        finish(w, h, px, true)
    }
}

/// "path,index" as used in icon resources.
fn resource_icon(s: &str) -> Option<Image> {
    let (path, index) = match s.rsplit_once(',') {
        Some((p, i)) => (p, i.trim().parse().ok()?),
        None => (s, 0),
    };
    let path = path.trim().trim_matches('"');
    if path.is_empty() {
        return None;
    }
    unsafe {
        let p = wide(&expand_env(path));
        let mut h = HICON::default();
        if SHDefExtractIconW(PCWSTR(p.as_ptr()), index, 0, Some(&mut h), None, ICON as u32).is_err() || h.is_invalid() {
            return None;
        }
        let img = hicon(h);
        let _ = DestroyIcon(h);
        img
    }
}
/// Replaces a leading "%VARIABLE%".
fn expand_env(s: &str) -> String {
    let Some((var, rest)) = s.strip_prefix('%').and_then(|s| s.split_once('%')) else { return s.into() };
    std::env::var(var).map_or_else(|_| s.into(), |v| v + rest)
}

/// The icon a window shows in its title bar. Never waits for a hung window for long.
fn window_icon(h: HWND) -> Option<Image> {
    unsafe {
        let ask = |kind: u32| {
            let mut r = 0usize;
            SendMessageTimeoutW(h, WM_GETICON, WPARAM(kind as usize), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 150, Some(&mut r));
            r
        };
        let mut i = ask(ICON_BIG);
        if i == 0 {
            i = GetClassLongPtrW(h, GCLP_HICON);
        }
        if i == 0 {
            i = ask(ICON_SMALL2);
        }
        if i == 0 {
            i = GetClassLongPtrW(h, GCLP_HICONSM);
        }
        if i == 0 { None } else { hicon(HICON(i as _)) }
    }
}

/// 32-bit pixels of a bitmap, top-down BGRA.
fn pixels(bmp: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _)) == 0 || b.bmWidth <= 0 || b.bmHeight == 0 {
            return None;
        }
        let (w, h) = (b.bmWidth, b.bmHeight.abs());
        let mut i = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut i, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n == h).then_some((w as u32, h as u32, px))
    }
}

pub fn hicon(h: HICON) -> Option<Image> {
    unsafe {
        let mut i = ICONINFO::default();
        GetIconInfo(h, &mut i).ok()?;
        let color = (!i.hbmColor.is_invalid()).then(|| pixels(i.hbmColor)).flatten();
        let mask = pixels(i.hbmMask);
        let _ = DeleteObject(i.hbmColor.into());
        let _ = DeleteObject(i.hbmMask.into());
        let (w, h, mut px) = color?;
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            // No alpha channel: the mask is black where the icon is opaque.
            let m = mask.filter(|m| m.0 == w && m.1 >= h)?;
            for (p, m) in px.chunks_exact_mut(4).zip(m.2.chunks_exact(4)) {
                p[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        finish(w, h, px, false)
    }
}

/// BGRA to straight RGBA, cropped.
fn finish(w: u32, h: u32, mut px: Vec<u8>, premultiplied: bool) -> Option<Image> {
    if premultiplied && px.chunks_exact(4).all(|p| p[3] == 0) {
        px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if premultiplied && a > 0 && a < 255 {
            p[..3].iter_mut().for_each(|c| *c = (*c as u32 * 255 / a).min(255) as u8);
        }
        p.swap(0, 2);
    }
    unframe(w, h, &mut px);
    crop(w, h, px)
}

/// The shell centres icons without a large version in a faint frame, two pixels wide. Clears it.
fn unframe(w: u32, h: u32, px: &mut [u8]) {
    if w < 16 || h < 16 {
        return;
    }
    // Distance from the nearest edge.
    let depth = |i: usize| {
        let (x, y) = (i as u32 % w, i as u32 / w);
        x.min(y).min(w - 1 - x).min(h - 1 - y)
    };
    let framed = px.chunks_exact(4).enumerate().all(|(i, p)| match depth(i) {
        0 => (1..=96).contains(&p[3]),
        2 => p[3] == 0,
        _ => true,
    });
    if framed {
        px.chunks_exact_mut(4).enumerate().filter(|(i, _)| depth(*i) < 2).for_each(|(_, p)| p.fill(0));
    }
}

/// Cuts empty margins off, keeping the image square and centred, so that icons end up equally large.
fn crop(w: u32, h: u32, px: Vec<u8>) -> Option<Image> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (i, _) in px.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 8) {
        let (x, y) = (i as u32 % w, i as u32 / w);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
    }
    if x1 <= x0 {
        return None;
    }
    // Square around the centre that still holds everything.
    let half = |a: u32, b: u32, n: u32| (n as f32 / 2.0 - a as f32).max(b as f32 - n as f32 / 2.0);
    let side = (half(x0, x1, w).max(half(y0, y1, h)) * 2.0).ceil() as u32;
    if w != h || side + 2 >= w {
        return Some(Image::from_rgba(w, h, px));
    }
    let side = side.max(8) + (w - side.max(8)) % 2;
    let o = (w - side) / 2;
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in o..o + side {
        let i = ((y * w + o) * 4) as usize;
        out.extend_from_slice(&px[i..i + side as usize * 4]);
    }
    Some(Image::from_rgba(side, side, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exercise the app command with two disposable processes running the same executable.
    #[test]
    #[ignore]
    fn end_task_only_ends_selected_child() -> anyhow::Result<()> {
        use crate::services::apps::{AppItem, Win, act};
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        use std::process::{Command, Stdio};

        let spawn = || Command::new("cmd.exe").args(["/d", "/q"]).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::piped()).stdout(Stdio::null()).spawn();
        let mut child = spawn()?;
        let mut other = spawn()?;
        let task = process(child.id()).2;
        let app = AppItem { windows: vec![Win { task, ..Default::default() }], ..Default::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(app.end_task().expect("missing End task"))?;
        drop(tx);
        act::run(rx);
        assert_eq!(unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 2000) }, WAIT_OBJECT_0);
        assert_eq!(child.wait()?.code(), Some(1));
        assert!(other.try_wait()?.is_none());
        other.wait()?;
        Ok(())
    }

    #[test]
    fn manifest_describes_store_apps() {
        let m = r#"<Applications><Application Id="App" Executable="a.exe" EntryPoint="Windows.FullTrustApplication"><uap:VisualElements Square44x44Logo="Assets\Small.png"/></Application>
            <Application Id="Two" Executable="b.exe" EntryPoint="B.App"></Application></Applications>"#;
        let (one, two) = (application(m, "App").unwrap(), application(m, "Two").unwrap());
        assert!(declares_desktop(one) && !declares_desktop(two));
        assert_eq!((logo(one), logo(two)), (Some(r"Assets\Small.png"), None));
        assert!(application(m, "None").is_none());
    }

    #[test]
    fn logo_variants_are_ranked() {
        let names = [
            "png",
            "scale-200.png",
            "scale-100_contrast-black.png",
            "targetsize-16_altform-unplated.png",
            "targetsize-48_altform-unplated.png",
            "targetsize-256_altform-unplated.png",
            "targetsize-48_altform-lightunplated.png",
            "targetsize-48.png",
        ];
        let best = |n: &[&str]| n.iter().filter_map(|s| Some((logo_rank(s)?, s.to_string()))).max().unwrap().1;
        assert_eq!(best(&names), names[5]);
        assert_eq!(best(&names[..5]), names[4]);
        assert_eq!(best(&[names[0], names[1], names[2]]), names[1]);
        assert_eq!(best(&[names[1], names[7]]), names[7]);
        assert!(logo_rank("scale-100_contrast-black.png").is_none() && logo_rank("xml").is_none());
    }

    #[test]
    fn shell_frames_are_removed() {
        let icon = |edge: u8| -> Vec<u8> {
            (0..64 * 64u32)
                .flat_map(|i| {
                    let (x, y) = (i % 64, i / 64);
                    match x.min(y).min(63 - x).min(63 - y) {
                        0 => [160, 160, 160, edge],
                        1 => [255, 255, 255, edge / 7],
                        2..16 => [0; 4],
                        _ => [9, 9, 9, 255],
                    }
                })
                .collect()
        };
        assert_eq!(finish(64, 64, icon(51), true).map(|i| (i.w, i.h)), Some((32, 32)));
        // A solid border belongs to the icon.
        assert_eq!(finish(64, 64, icon(255), true).map(|i| (i.w, i.h)), Some((64, 64)));
    }

    #[test]
    fn small_icons_are_cropped() {
        let (n, mut px) = (32u32, vec![0u8; 32 * 32 * 4]);
        for y in 12..20 {
            for x in 12..20 {
                px[((y * n + x) * 4) as usize..][..4].copy_from_slice(&[0, 0, 128, 128]);
            }
        }
        let i = finish(n, n, px, true).unwrap();
        assert_eq!((i.w, i.h), (8, 8));
        assert_eq!(&i.px[..4], [255, 0, 0, 128]);
        assert!(finish(4, 4, vec![0; 64], false).is_none());
    }

    /// Reads real windows and prints counts only: `cargo test live_shell -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_shell() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        println!("bogus app found: {}", known_app("Nobody.Nothing_8wekyb3d8bbwe!App").is_some());
        for id in [
            "Microsoft.Windows.Explorer",
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
            "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
            "MSEdge",
            r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe",
        ] {
            let t = std::time::Instant::now();
            let k = known_app(id);
            let i = k.as_ref().and_then(|k| icon(&k.source, None));
            println!(
                "{id}: {:?} exe {} admin {:?} icon {:?} in {:?}",
                k.as_ref().map(|k| &k.name),
                k.as_ref().is_some_and(|k| !k.exe.is_empty()),
                k.as_ref().map(|k| k.can_elevate),
                i.as_ref().map(|i| (i.w, i.h)),
                t.elapsed()
            );
            if let Some(i) = i {
                let name = id.chars().filter(|c| c.is_alphanumeric()).take(30).collect::<String>();
                let dir = std::env::temp_dir().join("topbar-icons");
                let _ = std::fs::create_dir_all(&dir);
                let _ = ::image::RgbaImage::from_raw(i.w, i.h, i.px.to_vec()).unwrap().save(dir.join(format!("{name}.png")));
            }
        }
        for p in [r"C:\Windows\regedit.exe", r"C:\Windows\System32\cmd.exe", r"C:\Windows\System32\mstsc.exe"] {
            let i = icon(&Source::File(p.into()), None);
            println!("{p}: {} {:?}", file_title(Path::new(p)), i.map(|i| (i.w, i.h)));
        }
        println!("resolver {}", Resolver::new().0.is_some());
    }
}
