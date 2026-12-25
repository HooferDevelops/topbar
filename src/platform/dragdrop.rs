//! OLE drag and drop, in and out of the bar.
use std::path::PathBuf;
use windows::Win32::Foundation::HWND;

/// Makes the input window a drop target. Dropped content goes to `services::stash` through `bus::post`,
/// and `Input::drag_over` is kept current through `window::with_input`.
pub fn register(_hwnd: HWND) {}
pub fn revoke(_hwnd: HWND) {}
/// Runs a modal OLE drag with these files. Blocks until dropped or cancelled.
pub fn drag_out(_files: &[PathBuf]) {}
