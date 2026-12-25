//! The app behind a notification: its name, icon, and how to hand a click back to it.
use super::store::Launch;
use crate::gfx::Image;
use std::ffi::c_void;
use windows::Foundation::Uri;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ToastActivatorCLSID;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoAllowSetForegroundWindow, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result};

#[derive(Clone, Debug, Default)]
pub struct Sender {
    pub name: String,
    pub icon: Option<Image>,
    /// COM server that takes toast clicks.
    activator: Option<GUID>,
    /// Can be started through shell:AppsFolder.
    listed: bool,
}

#[windows::core::interface("53E31837-6600-4A81-9395-75CFFE746F94")]
unsafe trait INotificationActivationCallback: IUnknown {
    fn activate(&self, app: PCWSTR, args: PCWSTR, data: *const c_void, count: u32) -> HRESULT;
}

impl Sender {
    /// `hint` is the name the notification source gave, if any.
    pub fn resolve(id: &str, hint: &str) -> Sender {
        let mut s = Sender::default();
        if id.is_empty() {
            s.name = hint.into();
            return s;
        }
        if let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None) } {
            s.listed = true;
            unsafe {
                if let Ok(p) = item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                    s.name = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                }
                s.activator = item.GetCLSID(&PKEY_AppUserModel_ToastActivatorCLSID).ok().filter(|g| *g != GUID::zeroed());
            }
            s.icon = shell_icon(&item);
        }
        // Apps without a Start menu entry describe themselves in the registry.
        let class = format!("Software\\Classes\\AppUserModelId\\{id}");
        let reg = |v: &str| read_reg(&class, v);
        if s.name.is_empty() {
            s.name = reg("DisplayName")
                .filter(|n| !n.starts_with('@') && !n.starts_with("ms-resource:"))
                .or_else(|| Some(hint.to_string()).filter(|h| !h.is_empty()))
                .unwrap_or_else(|| pretty_id(id));
        }
        if s.icon.is_none() {
            s.icon = reg("IconUri").filter(|p| p.as_bytes().get(1) == Some(&b':')).and_then(|p| Image::open(p, 64));
        }
        if s.activator.is_none() {
            s.activator = reg("CustomActivator").and_then(|g| GUID::try_from(g.trim_matches(['{', '}'])).ok());
        }
        s
    }

    /// Does what clicking the toast in Windows would do. May wait for the app to start.
    pub fn open(&self, id: &str, launch: &Launch) {
        if launch.protocol && open_uri(&launch.args).unwrap_or(false) {
            return;
        }
        if !launch.protocol {
            if self.activator.is_some_and(|c| call_activator(&c, id, &launch.args).is_ok()) {
                return;
            }
            if id.contains('!') && !launch.args.is_empty() && launch_packaged(id, &launch.args).is_ok() {
                return;
            }
        }
        if self.listed {
            shell_open(format!("shell:AppsFolder\\{id}"));
        }
    }
}

/// Shell extensions expect a single-threaded apartment, which services do not have.
pub fn shell_open(target: String) {
    let _ = std::thread::Builder::new().name("shell-open".into()).spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        crate::platform::shell::open(&target);
        if com.is_ok() {
            CoUninitialize();
        }
    });
}

fn open_uri(uri: &str) -> Result<bool> {
    super::listener::wait!(windows::System::Launcher::LaunchUriAsync(&Uri::CreateUri(&HSTRING::from(uri))?)?)
}

fn call_activator(clsid: &GUID, id: &str, args: &str) -> Result<()> {
    unsafe {
        let cb: INotificationActivationCallback = CoCreateInstance(clsid, None, CLSCTX_LOCAL_SERVER)?;
        let _ = CoAllowSetForegroundWindow(&cb.cast::<IUnknown>()?, None);
        let (id, args) = (HSTRING::from(id), HSTRING::from(args));
        cb.activate(PCWSTR(id.as_ptr()), PCWSTR(args.as_ptr()), std::ptr::null(), 0).ok()
    }
}

fn launch_packaged(id: &str, args: &str) -> Result<()> {
    unsafe {
        let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
        let _ = CoAllowSetForegroundWindow(&m.cast::<IUnknown>()?, None);
        m.ActivateApplication(&HSTRING::from(id), &HSTRING::from(args), AO_NONE).map(|_| ())
    }
}

fn read_reg(key: &str, value: &str) -> Option<String> {
    let (key, value) = (HSTRING::from(key), HSTRING::from(value));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| unsafe {
        let mut buf = [0u16; 1024];
        let mut size = size_of_val(&buf) as u32;
        // Expands %VARIABLES% as well.
        RegGetValueW(root, &key, &value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut size)).ok().ok()?;
        let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n])).filter(|s| !s.is_empty())
    })
}

fn shell_icon(item: &IShellItem2) -> Option<Image> {
    unsafe {
        let f: IShellItemImageFactory = item.cast().ok()?;
        let b = f.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_ICONONLY).ok()?;
        let img = from_bitmap(b);
        let _ = DeleteObject(b.into());
        img
    }
}

/// Copies a premultiplied 32-bit bitmap.
fn from_bitmap(b: HBITMAP) -> Option<Image> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as _)) == 0 || info.bmWidth <= 0 || info.bmHeight == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if w > 1024 || h > 1024 {
            return None;
        }
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        let mut bi = BITMAPINFO { bmiHeader: head, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let got = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if got == 0 {
            return None;
        }
        let opaque = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            let a = if opaque { 255 } else { p[3] as u32 };
            let un = |c: u8| if a == 0 { 0 } else { (c as u32 * 255 / a).min(255) as u8 };
            (p[0], p[1], p[2], p[3]) = (un(p[2]), un(p[1]), un(p[0]), a as u8);
        }
        px.chunks_exact(4).any(|p| p[3] > 0).then(|| Image::from_rgba(w as u32, h as u32, px))
    }
}

/// Readable name out of an id nobody described.
fn pretty_id(id: &str) -> String {
    let s = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let s = s.strip_suffix(".exe").unwrap_or(s);
    // Package family names end in "_<publisher hash>!<app>".
    let s = s.split('!').next().unwrap_or(s);
    let s = s.split_once('_').map_or(s, |p| p.0);
    let s = s.rsplit('.').find(|p| !p.is_empty() && !p.bytes().all(|b| b.is_ascii_digit())).unwrap_or(s);
    let mut out = String::new();
    let mut prev = ' ';
    for c in s.chars() {
        let c = if matches!(c, '_' | '-') { ' ' } else { c };
        if c.is_uppercase() && prev.is_lowercase() {
            out.push(' ');
        }
        out.push(c);
        prev = c;
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_ids() {
        for (id, name) in [
            ("com.squirrel.Discord.Discord", "Discord"),
            ("Windows.SystemToast.SecurityAndMaintenance", "Security And Maintenance"),
            ("Contoso.MailClient_8wekyb3d8bbwe!App", "Mail Client"),
            (r"C:\Tools\backup-agent.exe", "backup agent"),
            (r"{6D809377-6AF0-444B-8957-A3773F02200E}\Vendor\tool.exe", "tool"),
            ("Vendor.Product.12", "Product"),
            ("", ""),
        ] {
            assert_eq!(pretty_id(id), name);
        }
    }

    /// Counts only.
    #[test]
    #[ignore]
    fn live_senders() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let ids: std::collections::HashSet<String> = super::super::store::Store::system().unwrap().load().unwrap().into_iter().map(|t| t.app_id).collect();
        let t = std::time::Instant::now();
        let l: Vec<Sender> = ids.iter().map(|i| Sender::resolve(i, "")).collect();
        println!("senders {} in {:?}", l.len(), t.elapsed());
        let n = |f: fn(&Sender) -> bool| l.iter().filter(|s| f(s)).count();
        println!("listed {}, icons {}, activators {}, names {}", n(|s| s.listed), n(|s| s.icon.is_some()), n(|s| s.activator.is_some()), n(|s| !s.name.is_empty()));
        println!(
            "packaged {}, packaged with activator {}",
            ids.iter().filter(|i| i.contains('!')).count(),
            ids.iter().zip(&l).filter(|(i, s)| i.contains('!') && s.activator.is_some()).count()
        );
        for s in &l {
            if let Some(i) = &s.icon {
                let solid = i.px.chunks_exact(4).filter(|p| p[3] > 200).count();
                println!("icon {}x{} covered {}%", i.w, i.h, solid * 100 / (i.w * i.h) as usize);
            }
        }
    }
}
