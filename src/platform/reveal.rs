//! When the bar is on the screen: out of the way of windows, and back for the pointer.
use crate::services::apps::windows_over;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::*;

/// What is in the bar's place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cover {
    #[default]
    Desktop,
    Window,
    Fullscreen,
}

/// `area` is the bar's place, `mon` its monitor.
pub fn cover(foreground: HWND, area: Option<&RECT>, mon: &RECT) -> Cover {
    if fullscreen_app(foreground, mon) {
        Cover::Fullscreen
    } else if area.is_some_and(windows_over) {
        Cover::Window
    } else {
        Cover::Desktop
    }
}

/// The window in front covers the whole monitor, and is not ours or the shell's.
fn fullscreen_app(f: HWND, mon: &RECT) -> bool {
    unsafe {
        if f.is_invalid() || !IsWindowVisible(f).as_bool() || IsIconic(f).as_bool() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(f, Some(&mut pid));
        if pid == std::process::id() || f == GetShellWindow() || f == GetDesktopWindow() {
            return false;
        }
        let mut name = [0u16; 64];
        let n = GetClassNameW(f, &mut name) as usize;
        if matches!(String::from_utf16_lossy(&name[..n]).as_str(), "WorkerW" | "Progman" | "XamlExplorerHostIslandWindow" | "Windows.UI.Core.CoreWindow" | "MultitaskingViewFrame")
        {
            return false;
        }
        let mut r = RECT::default();
        let _ = GetWindowRect(f, &mut r);
        let maximised_frame = GetWindowLongPtrW(f, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        !maximised_frame && r.left <= mon.left && r.top <= mon.top && r.right >= mon.right && r.bottom >= mon.bottom
    }
}

pub fn pointer() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x, p.y))
}

/// The pointer at the top edge is meant for the bar, not for the program below.
pub fn asks(cover: Cover) -> bool {
    unsafe {
        // Dragging a window to the top maximises it; dragging a file there is for the stash.
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 && (GetGUIThreadInfo(0, &mut g).is_err() || (g.flags.0 & GUI_INMOVESIZE.0) != 0) {
            return false;
        }
        if cover != Cover::Fullscreen {
            return true;
        }
        // Games hide the pointer while it steers. Ones that own the display would be thrown out of it.
        let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        GetCursorInfo(&mut c).is_ok() && c.flags.0 & CURSOR_SHOWING.0 != 0 && SHQueryUserNotificationState().is_ok_and(|s| s != QUNS_RUNNING_D3D_FULL_SCREEN)
    }
}

/// How long the bar stays after it was last needed.
const LINGER: f64 = 0.35;

/// What there is to go by at one moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// The bar should be away unless it is needed.
    pub away: bool,
    /// The pointer rests at the top edge.
    pub edge: bool,
    /// The bar is in use, or has something to say.
    pub needed: bool,
    pub cover: Cover,
}

pub struct Reveal {
    shown: bool,
    used: f64,
    edge: Option<f64>,
}

impl Default for Reveal {
    fn default() -> Self {
        Reveal { shown: true, used: 0.0, edge: None }
    }
}

impl Reveal {
    /// Whether the bar should be on the screen now; `t` in seconds.
    pub fn step(&mut self, t: f64, l: Look) -> bool {
        // Long enough for a throw at a tab or a close button to pass.
        let dwell = if l.cover == Cover::Fullscreen { 0.30 } else { 0.12 };
        let since = if l.edge { *self.edge.get_or_insert(t) } else { t };
        if !l.edge {
            self.edge = None;
        }
        if !l.away || l.needed || (l.edge && (self.shown || t - since >= dwell)) {
            self.shown = true;
            self.used = t;
        } else if t - self.used > LINGER {
            self.shown = false;
        }
        self.shown
    }
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// Only the pointer needs polling. Foreground changes and shortcuts wake the loop directly.
    pub fn poll_ms(&self, cover: Cover) -> u32 {
        if self.shown || self.edge.is_some() {
            33
        } else if cover == Cover::Fullscreen {
            125
        } else {
            50
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_after_a_moment_and_comes_back_for_the_pointer() {
        let mut r = Reveal::default();
        let away = Look { away: true, cover: Cover::Window, ..Default::default() };
        assert!(r.step(10.0, Look::default()));
        assert!(r.step(10.3, away));
        assert!(!r.step(10.4, away));
        let edge = Look { edge: true, ..away };
        assert!(!r.step(11.0, edge), "passing the edge is not enough");
        assert!(!r.step(11.1, edge));
        assert!(r.step(11.13, edge));
        // Leaving the edge for the pills keeps it.
        assert!(r.step(11.3, Look { needed: true, ..away }));
        assert!(r.step(11.6, away));
        assert!(!r.step(11.7, away));
    }

    #[test]
    fn the_edge_has_to_be_held_without_a_break() {
        let mut r = Reveal { shown: false, ..Default::default() };
        let away = Look { away: true, cover: Cover::Window, ..Default::default() };
        let edge = Look { edge: true, ..away };
        for i in 0..20 {
            let t = 5.0 + i as f64 * 0.1;
            assert!(!r.step(t, edge) && !r.step(t + 0.05, away));
        }
    }

    #[test]
    fn full_screen_programs_need_a_longer_wait() {
        let mut r = Reveal { shown: false, ..Default::default() };
        let l = Look { away: true, edge: true, needed: false, cover: Cover::Fullscreen };
        assert!(!r.step(5.0, l) && !r.step(5.2, l));
        assert!(r.step(5.31, l));
    }

    #[test]
    fn hidden_game_polls_slowly_until_edge_or_launcher() {
        let mut r = Reveal::default();
        let away = Look { away: true, cover: Cover::Fullscreen, ..Default::default() };
        assert!(!r.step(1.0, away));
        assert_eq!(r.poll_ms(away.cover), 125);
        assert!(!r.step(1.125, Look { edge: true, ..away }));
        assert_eq!(r.poll_ms(away.cover), 33);
        assert!(r.step(1.13, Look { needed: true, ..away }));
        assert!(r.step(1.4, away));
        assert!(!r.step(1.5, away));
    }

    #[test]
    fn shows_at_once_when_needed_or_when_the_desktop_is_free() {
        for l in [Look { away: true, needed: true, ..Default::default() }, Look::default()] {
            let mut r = Reveal { shown: false, ..Default::default() };
            assert!(r.step(5.0, l));
        }
    }

    /// Lists what counts as being in the bar's place: `cargo test live_cover -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_cover() {
        let mon = RECT { left: 0, top: 0, right: unsafe { GetSystemMetrics(SM_CXSCREEN) }, bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) } };
        let mid = (mon.left + mon.right) / 2;
        let t = std::time::Instant::now();
        let area = RECT { left: mid - 600, top: mon.top, right: mid + 600, bottom: mon.top + 44 };
        let c = cover(unsafe { GetForegroundWindow() }, Some(&area), &mon);
        println!("{c:?} in {:?}, pointer {:?}, asks {}", t.elapsed(), pointer(), asks(c));
    }
}
