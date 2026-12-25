//! Index of installed apps, kept current.
use super::{Entry, Kind, icon, usage};
use crate::bus;
use crate::gfx::Image;
use crate::platform::wide;
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::ApplicationModel::{PackageCatalog, PackageInstallingEventArgs, PackageUninstallingEventArgs, PackageUpdatingEventArgs};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, Interface, PCWSTR, PWSTR, w};

pub const PACKAGE_PATH: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 15 };
const WM_CHANGED: u32 = WM_APP + 20;

/// Takes ownership of a COM string.
pub fn take(p: windows::core::Result<PWSTR>) -> Option<String> {
    let p = p.ok()?;
    if p.is_null() {
        return None;
    }
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn wanted(name: &str, id: &str, path: &str) -> bool {
    let n = name.to_lowercase();
    let doc = |p: &str| {
        let p = p.to_lowercase();
        ["url", "html", "htm", "chm", "txt", "pdf", "rtf", "md", "ini", "hlp", "xps", "doc", "docx"].iter().any(|e| p.strip_suffix(e).is_some_and(|p| p.ends_with('.')))
    };
    !(name.is_empty() || n.starts_with("uninstall") || n.ends_with("uninstall") || n.ends_with("uninstaller") || id.contains("://") || doc(id) || doc(path))
}

/// Everything in the Applications folder, sorted by name, without icons.
pub fn enumerate() -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DONT_VERIFY, None) else { return out };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else { return out };
        loop {
            let mut buf = [const { None }; 32];
            let mut n = 0;
            let _ = items.Next(&mut buf, Some(&mut n));
            if n == 0 {
                break;
            }
            for it in buf.into_iter().flatten() {
                let (Some(name), Some(id)) = (take(it.GetDisplayName(SIGDN_NORMALDISPLAY)), take(it.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))) else { continue };
                let prop = |k: &PROPERTYKEY| it.cast::<IShellItem2>().ok().and_then(|i| take(i.GetString(k))).filter(|s| !s.is_empty());
                let path = prop(&PKEY_Link_TargetParsingPath).or_else(|| prop(&PACKAGE_PATH)).unwrap_or_default();
                if wanted(&name, &id, &path) {
                    out.push(Entry { title: name, kind: Kind::App, target: id, path, ..Default::default() });
                }
            }
        }
    }
    let key = |e: &Entry| e.title.chars().map(super::fuzzy::fold).collect::<String>();
    out.sort_by_cached_key(|e| (!key(e).starts_with(|c: char| c.is_ascii_digit()), key(e), e.target.clone()));
    // Shortcuts to the same thing in two menus.
    out.dedup_by(|a, b| a.title == b.title && (a.target == b.target || (!a.path.is_empty() && a.path.eq_ignore_ascii_case(&b.path))));
    out
}

thread_local! {
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_CHANGED {
        CHANGED.set(true);
        unsafe {
            let lock = SHChangeNotification_Lock(HANDLE(wp.0 as _), lp.0 as u32, None, None);
            if !lock.is_invalid() {
                let _ = SHChangeNotification_Unlock(lock);
            }
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Reports changes in the Applications folder to this thread.
fn watch_folder() -> Option<()> {
    unsafe {
        let inst = GetModuleHandleW(None).ok()?;
        let class = w!("TopbarAppIndex");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: class, ..Default::default() });
        let h = CreateWindowExW(Default::default(), class, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(inst.into()), None).ok()?;
        let pidl = SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None).ok()?;
        let e = SHChangeNotifyEntry { pidl, fRecursive: true.into() };
        let ev = SHCNE_CREATE.0 | SHCNE_DELETE.0 | SHCNE_RENAMEITEM.0 | SHCNE_UPDATEITEM.0 | SHCNE_UPDATEDIR.0 | SHCNE_ASSOCCHANGED.0;
        SHChangeNotifyRegister(h, SHCNRF_ShellLevel | SHCNRF_InterruptLevel | SHCNRF_NewDelivery, ev as i32, WM_CHANGED, 1, &e);
        ILFree(Some(pidl));
    }
    Some(())
}
fn watch_packages() -> windows::core::Result<PackageCatalog> {
    let me = unsafe { GetCurrentThreadId() };
    let ping = move || unsafe {
        let _ = PostThreadMessageW(me, WM_CHANGED, WPARAM(0), LPARAM(0));
    };
    let c = PackageCatalog::OpenForCurrentUser()?;
    macro_rules! on {
        ($ev:ident, $args:ty) => {
            c.$ev(&TypedEventHandler::new(move |_, a: windows::core::Ref<$args>| {
                if a.as_ref().is_some_and(|a| a.IsComplete().unwrap_or(false)) {
                    ping();
                }
                Ok(())
            }))?
        };
    }
    on!(PackageInstalling, PackageInstallingEventArgs);
    on!(PackageUpdating, PackageUpdatingEventArgs);
    on!(PackageUninstalling, PackageUninstallingEventArgs);
    Ok(c)
}
/// Change handles for the Start menu folders, where installers put shortcuts.
fn watch_start_menu() -> Vec<HANDLE> {
    [FOLDERID_Programs, FOLDERID_CommonPrograms]
        .iter()
        .filter_map(|f| unsafe {
            let p = wide(&take(SHGetKnownFolderPath(f, KF_FLAG_DEFAULT, None))?);
            FindFirstChangeNotificationW(PCWSTR(p.as_ptr()), true, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE).ok()
        })
        .collect()
}

fn refresh(icons: &mut HashMap<String, Image>, last: &mut Vec<(String, String)>) {
    let mut apps = enumerate();
    if apps.is_empty() {
        return;
    }
    let now: Vec<_> = apps.iter().map(|a| (a.target.clone(), a.title.clone())).collect();
    let known = now == *last;
    if known && now.iter().all(|a| icons.contains_key(&a.0)) {
        return;
    }
    icons.retain(|k, _| now.iter().any(|a| a.0 == *k));
    let mut missing: Vec<String> = now.iter().map(|a| a.0.clone()).filter(|t| !icons.contains_key(t)).collect();
    if !known {
        for a in &mut apps {
            a.icon = icons.get(&a.target).cloned();
        }
        *last = now;
        bus::post(move |s| s.search.apps = apps);
    }
    // The ones most likely to be seen first.
    let used = usage::snapshot();
    let pinned = crate::config::get().launcher.pinned.clone();
    missing.sort_by_cached_key(|t| (!pinned.contains(t), !used.contains_key(t)));
    for chunk in missing.chunks(12) {
        let got: Vec<(String, Image)> = chunk.iter().filter_map(|t| Some((t.clone(), icon::app(t)?))).collect();
        icons.extend(got.iter().cloned());
        bus::post(move |s| {
            for (t, i) in got {
                if let Some(a) = s.search.apps.iter_mut().find(|a| a.target == t) {
                    a.icon = Some(i);
                }
            }
        });
    }
}

pub fn start() {
    let _ = std::thread::Builder::new().name("app-index".into()).spawn(|| {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let (mut icons, mut last) = (HashMap::new(), vec![]);
        refresh(&mut icons, &mut last);
        watch_folder();
        let _packages = watch_packages();
        let dirs = watch_start_menu();
        // Installers change many things at once; wait until they are done.
        let mut due: Option<Instant> = None;
        loop {
            let ms = due.map_or(u32::MAX, |d| d.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
            let r = unsafe { MsgWaitForMultipleObjects(Some(&dirs), false, ms, QS_ALLINPUT) };
            let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if r == WAIT_FAILED {
                std::thread::sleep(Duration::from_secs(5));
            } else if i < dirs.len() {
                unsafe {
                    let _ = FindNextChangeNotification(dirs[i]);
                }
                CHANGED.set(true);
            }
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.hwnd.is_invalid() && m.message == WM_CHANGED {
                        CHANGED.set(true);
                    }
                    DispatchMessageW(&m);
                }
            }
            if CHANGED.take() {
                due = Some(Instant::now() + Duration::from_secs(2));
            }
            if due.is_some_and(|d| Instant::now() >= d) {
                due = None;
                refresh(&mut icons, &mut last);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_clutter() {
        assert!(wanted("Paint", "Microsoft.Paint_8wekyb3d8bbwe!App", ""));
        assert!(wanted("Notepad++", "{6D809377-6AF0-444B-8957-A3773F02200E}\\Notepad++\\notepad++.exe", "C:\\x\\notepad++.exe"));
        assert!(!wanted("Uninstall Foo", "x", ""));
        assert!(!wanted("Foo website", "http://foo.example/", ""));
        assert!(!wanted("Foo manual", "x", "C:\\foo\\manual.CHM"));
    }
    #[test]
    #[ignore = "reads this machine"]
    fn live_index() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let t = Instant::now();
        let a = enumerate();
        println!(
            "{} apps in {:?}; {} with a path; {} packaged",
            a.len(),
            t.elapsed(),
            a.iter().filter(|a| !a.path.is_empty()).count(),
            a.iter().filter(|a| a.target.contains('!')).count()
        );
        let t = Instant::now();
        let icons: Vec<_> = a.iter().filter_map(|a| icon::app(&a.target)).collect();
        println!("{} icons in {:?}; {} not square", icons.len(), t.elapsed(), icons.iter().filter(|i| i.w != i.h).count());
        assert!(a.len() > 20 && icons.len() * 10 > a.len() * 9);
        println!("folder watch {}, package watch {}, menu watches {}", watch_folder().is_some(), watch_packages().is_ok(), watch_start_menu().len());
    }
}
