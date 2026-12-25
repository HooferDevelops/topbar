use super::wide;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

fn exec(verb: PCWSTR, target: &str, args: &str) {
    let (t, a) = (wide(target), wide(args));
    unsafe {
        ShellExecuteW(None, verb, PCWSTR(t.as_ptr()), if args.is_empty() { PCWSTR::null() } else { PCWSTR(a.as_ptr()) }, None, SW_SHOWNORMAL);
    }
}
/// Opens a file, folder, URL, `ms-settings:` page or `shell:AppsFolder\<AUMID>`.
pub fn open(target: &str) {
    exec(w!("open"), target, "");
}
pub fn open_with(target: &str, args: &str) {
    exec(w!("open"), target, args);
}
pub fn run_as_admin(target: &str) {
    exec(w!("runas"), target, "");
}
/// Shows a file in Explorer.
pub fn reveal(path: &std::path::Path) {
    open_with("explorer.exe", &format!("/select,\"{}\"", path.display()));
}
