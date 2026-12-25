//! Lock, sleep, restart, shut down, sign out.
use super::Power;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, LUID, WPARAM};
use windows::Win32::Security::*;
use windows::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES, SetSuspendState};
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND};
use windows::core::Result;

/// Shutting down and sleeping need this privilege, which is present but off.
fn allow_shutdown() -> Result<()> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t)?;
        let mut id = LUID::default();
        let r = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut id).and_then(|_| {
            let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }] };
            AdjustTokenPrivileges(t, false, Some(&p), 0, None, None)
        });
        let _ = CloseHandle(t);
        r
    }
}

pub fn run(p: Power) {
    if p != Power::Lock && p != Power::SignOut {
        let _ = allow_shutdown();
    }
    let why = SHTDN_REASON_FLAG_PLANNED | SHTDN_REASON_MAJOR_OTHER;
    // Without EWX_FORCE apps with unsaved work can still object.
    let r = unsafe {
        match p {
            Power::Lock => LockWorkStation(),
            Power::Sleep => sleep(),
            Power::Restart => ExitWindowsEx(EWX_REBOOT | EWX_RESTARTAPPS, why),
            Power::Shutdown => ExitWindowsEx(EWX_POWEROFF | EWX_SHUTDOWN | EWX_HYBRID_SHUTDOWN, why),
            Power::SignOut => ExitWindowsEx(EWX_LOGOFF, why),
        }
    };
    if let Err(e) = r {
        crate::log!("{p:?}: {e}");
    }
}

fn sleep() -> Result<()> {
    unsafe {
        let mut c = SYSTEM_POWER_CAPABILITIES::default();
        let known = GetPwrCapabilities(&mut c);
        if known && c.AoAc && !(c.SystemS1 || c.SystemS2 || c.SystemS3) {
            // Modern standby starts when the display turns off.
            if let Some(h) = crate::platform::main_window() {
                PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2))?;
            }
            return Ok(());
        }
        if SetSuspendState(false, false, false) { Ok(()) } else { Err(windows::core::Error::from_thread()) }
    }
}
