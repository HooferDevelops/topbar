//! Reserves the strip of screen under the bar.
use crate::config::Edge;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const WM_APPBAR: u32 = WM_APP + 2;

pub fn strip(mon: RECT, thickness: i32, edge: Edge) -> RECT {
    match edge {
        Edge::Top => RECT { bottom: mon.top + thickness, ..mon },
        Edge::Bottom => RECT { top: mon.bottom - thickness, ..mon },
        Edge::Left => RECT { right: mon.left + thickness, ..mon },
        Edge::Right => RECT { left: mon.right - thickness, ..mon },
    }
}

/// Returns the strip assigned by the shell, taking other app bars into account.
/// Passing `None` releases it.
pub fn reserve(hwnd: HWND, registered: &mut bool, area: Option<(RECT, i32, Edge)>) -> Option<RECT> {
    let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, uCallbackMessage: WM_APPBAR, ..Default::default() };
    unsafe {
        let Some((mon, thickness, edge)) = area else {
            if std::mem::take(registered) {
                SHAppBarMessage(ABM_REMOVE, &mut d);
            }
            return None;
        };
        d.uEdge = match edge {
            Edge::Top => ABE_TOP,
            Edge::Bottom => ABE_BOTTOM,
            Edge::Left => ABE_LEFT,
            Edge::Right => ABE_RIGHT,
        };
        if !*registered {
            *registered = SHAppBarMessage(ABM_NEW, &mut d) != 0;
        }
        d.rc = strip(mon, thickness, edge);
        if !*registered || SHAppBarMessage(ABM_QUERYPOS, &mut d) == 0 {
            return None;
        }
        d.rc = strip(d.rc, thickness, edge);
        (SHAppBarMessage(ABM_SETPOS, &mut d) != 0).then_some(d.rc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_follow_the_monitor_edge_even_at_negative_origins() {
        let mon = RECT { left: -1920, top: -480, right: -640, bottom: 240 };
        assert_eq!(strip(mon, 52, Edge::Top), RECT { bottom: -428, ..mon });
        assert_eq!(strip(mon, 52, Edge::Bottom), RECT { top: 188, ..mon });
        assert_eq!(strip(mon, 52, Edge::Left), RECT { right: -1868, ..mon });
        assert_eq!(strip(mon, 52, Edge::Right), RECT { left: -692, ..mon });
    }
}
