//! Hiding the Windows taskbar, and always putting it back.
use anyhow::Result;

/// Applies `Config::hide_taskbar`. Called at start, when the setting changes and when Explorer restarts.
pub fn apply(_hide: bool) {}
/// Shows the taskbar again.
pub fn restore() {}
/// `topbar --watchdog PID`: waits for the bar to exit, however it does, then restores the taskbar.
pub fn watchdog(_pid: u32) -> Result<()> {
    Ok(())
}
