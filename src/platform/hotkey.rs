//! Global shortcut and Windows-key handling for the launcher.
use windows::Win32::Foundation::HWND;

/// (Re)registers shortcuts from the config. Called at start and when settings change, on the UI thread.
pub fn apply(_hwnd: HWND) {}
/// WM_HOTKEY arrived; returns what the bar should do.
pub fn pressed(_id: usize) -> Option<crate::state::Request> {
    None
}
pub fn stop(_hwnd: HWND) {}
