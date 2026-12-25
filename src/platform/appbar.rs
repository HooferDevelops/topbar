//! Reserves the strip of screen under the bar.
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const WM_APPBAR: u32 = WM_APP + 2;

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, uCallbackMessage: WM_APPBAR, uEdge: ABE_TOP, ..Default::default() }
}

/// Reserves `height` pixels at the top of `mon`; `None` releases them.
pub fn reserve(hwnd: HWND, registered: &mut bool, area: Option<(RECT, i32)>) {
    let mut d = data(hwnd);
    unsafe {
        let Some((mon, height)) = area else {
            if std::mem::take(registered) {
                SHAppBarMessage(ABM_REMOVE, &mut d);
            }
            return;
        };
        if !*registered {
            *registered = SHAppBarMessage(ABM_NEW, &mut d) != 0;
        }
        d.rc = RECT { bottom: mon.top + height, ..mon };
        SHAppBarMessage(ABM_QUERYPOS, &mut d);
        d.rc.bottom = d.rc.top + height;
        SHAppBarMessage(ABM_SETPOS, &mut d);
    }
}
/// Keeps the reservation ordered correctly among other appbars.
pub fn notify_activate(hwnd: HWND) {
    let mut d = data(hwnd);
    d.lParam = LPARAM(1);
    unsafe { SHAppBarMessage(ABM_ACTIVATE, &mut d) };
}
