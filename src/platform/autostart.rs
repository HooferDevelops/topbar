//! Start with Windows (HKCU Run key).
use super::wide;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, w};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager records entries that were switched off there.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const NAME: PCWSTR = w!("Topbar");

fn command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// The registered command line.
fn current() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut n = size_of_val(&buf) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1)]))
}

/// Called at start and when the setting changes. Writes only what differs.
pub fn apply(on: bool) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    let toggled = STARTED.swap(true, Ordering::Relaxed);
    if !toggled && !crate::config::exists() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let (want, have) = (command(&exe), current());
    let r = unsafe {
        if on && have.as_ref() != Some(&want) {
            let v = wide(&want);
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(v.as_ptr() as _), size_of_val(&v[..]) as u32)
        } else if !on && have.is_some() {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
        } else {
            ERROR_SUCCESS
        }
    };
    if r != ERROR_SUCCESS {
        crate::log!("autostart: {}", r.0);
    }
    if on && toggled {
        // Switching it on here outranks an earlier "Disable" in Task Manager. Usually there is nothing to delete.
        let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted() {
        assert_eq!(command(Path::new("C:\\Program Files\\Topbar\\topbar.exe")), "\"C:\\Program Files\\Topbar\\topbar.exe\"");
    }
    /// Read only.
    #[test]
    #[ignore]
    fn reads_the_registry() {
        println!("registered: {}", current().is_some());
    }
}
