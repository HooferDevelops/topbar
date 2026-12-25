//! Windows integration: the overlay windows, message loop and shell hooks.
pub mod appbar;
pub mod autostart;
pub mod capture;
pub mod clipboard;
pub mod dragdrop;
pub mod hotkey;
pub mod reveal;
pub mod secret;
pub mod shell;
pub mod taskbar;
mod window;

pub use window::run;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
use windows::core::{PCWSTR, w};

/// A debug build with a data folder of its own is a test, and runs next to the real bar.
fn testing() -> bool {
    cfg!(debug_assertions) && std::env::var_os("TOPBAR_HOME").is_some()
}
fn class() -> PCWSTR {
    if testing() { w!("TopbarInputTest") } else { w!("TopbarInput") }
}
fn mutex() -> PCWSTR {
    if testing() { w!("Local\\TopbarTestInstance") } else { w!("Local\\TopbarSingleInstance") }
}

/// The running bar's input window.
pub fn main_window() -> Option<HWND> {
    unsafe { FindWindowW(class(), None).ok() }
}
pub fn quit_running() -> anyhow::Result<()> {
    if let Some(h) = main_window() {
        unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0))? };
    }
    Ok(())
}
pub const WM_OPEN: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
/// `topbar --open PANEL`: toggles a panel in the running bar.
pub fn open_running(name: &str) -> anyhow::Result<()> {
    let i = crate::island::Panel::ALL.iter().position(|p| format!("{p:?}").eq_ignore_ascii_case(name));
    if let (Some(h), Some(i)) = (main_window(), i) {
        unsafe { PostMessageW(Some(h), WM_OPEN, WPARAM(i), LPARAM(0))? };
    }
    Ok(())
}
pub fn attach_console() {
    if !cfg!(debug_assertions) {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
/// Null-terminated UTF-16.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
/// Blocks until a process ends (or does not exist).
pub fn wait_exit(pid: u32) {
    use windows::Win32::System::Threading::*;
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
}
