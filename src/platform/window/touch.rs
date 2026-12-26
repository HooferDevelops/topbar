//! The hidden bar needs a touch target of its own. The visible bar keeps Windows'
//! normal tap, press-and-hold and drag handling, with vertical pans for lists.
use super::{P, appbar, create};
use crate::config::Edge as Dock;
use crate::ui;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, RGN_ERROR, SetWindowRgn};
use windows::Win32::UI::Input::Touch::*;
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMDT_TOUCH, INPUT_MESSAGE_SOURCE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

// Display units, independent of the user's bar scale.
const STRIP: f32 = 12.0;
const PULL: f32 = 24.0;
const SLOP: f32 = 10.0;
const HOLD: Duration = Duration::from_millis(650);

pub(super) fn duration() -> u32 {
    let mut seconds = 0u32;
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETMESSAGEDURATION, 0, Some((&raw mut seconds).cast()), Default::default());
    }
    seconds
}

pub(super) fn from_touch() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    unsafe { GetCurrentInputMessageSource(&mut source) }.is_ok() && source.deviceType == IMDT_TOUCH
}

#[derive(Default)]
pub(super) struct Edge {
    hwnd: Option<HWND>,
    strip: Option<(RECT, Dock)>,
    gap: Option<i32>,
}

impl Edge {
    fn window(&mut self) -> anyhow::Result<HWND> {
        if let Some(h) = self.hwnd {
            return Ok(h);
        }
        let h = create(w!("TopbarTouchEdge"), Some(edge_proc), WS_EX_NOACTIVATE)?;
        if let Err(e) = unsafe { RegisterTouchWindow(h, TWF_FINETOUCH) } {
            let _ = unsafe { DestroyWindow(h) };
            return Err(e.into());
        }
        self.hwnd = Some(h);
        Ok(h)
    }

    pub fn position(&mut self, monitor: RECT, dpi: f32, enabled: bool, edge: Dock) {
        P.with_borrow_mut(|p| p.swipe = Swipe { dpi, edge, ..Default::default() });
        let devices = if enabled { unsafe { GetSystemMetrics(SM_DIGITIZER) as u32 } } else { 0 };
        if devices & NID_READY == 0 || devices & (NID_INTEGRATED_TOUCH | NID_EXTERNAL_TOUCH) == 0 {
            self.strip = None;
            if let Some(h) = self.hwnd {
                let _ = unsafe { ShowWindow(h, SW_HIDE) };
            }
            return;
        }
        let Ok(h) = self.window() else { return };
        let r = appbar::strip(monitor, (STRIP * dpi).ceil() as i32, edge);
        self.strip = Some((r, edge));
        if self.gap.take().is_some() {
            unsafe { SetWindowRgn(h, None, false) };
        }
        self.pass_mouse(super::reveal::pointer());
        let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
        let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, flags) };
    }

    /// HTTRANSPARENT only guarantees pass-through within a thread. Leave the area
    /// around a real mouse completely outside our window for other apps' title bars.
    pub fn pass_mouse(&mut self, pointer: Option<(i32, i32)>) {
        let (Some(hwnd), Some((r, edge))) = (self.hwnd, self.strip) else { return };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let thickness = if edge.vertical() { w } else { h };
        let near = appbar::strip(r, thickness * 2, edge);
        let Some((x, y)) = pointer.filter(|&(x, y)| (near.left..near.right).contains(&x) && (near.top..near.bottom).contains(&y)) else {
            if self.gap.take().is_some() {
                unsafe { SetWindowRgn(hwnd, None, false) };
            }
            return;
        };
        let pos = if edge.vertical() { y - r.top } else { x - r.left };
        if self.gap.is_some_and(|old| (pos - old).abs() < thickness * 2) {
            return;
        }
        unsafe {
            let region = CreateRectRgn(0, 0, w, h);
            let (a, b) = (pos - thickness * 4, pos + thickness * 4);
            let gap = if edge.vertical() { CreateRectRgn(0, a, w, b) } else { CreateRectRgn(a, 0, b, h) };
            if CombineRgn(Some(region), Some(region), Some(gap), RGN_DIFF) != RGN_ERROR && SetWindowRgn(hwnd, Some(region), false) != 0 {
                self.gap = Some(pos);
            } else {
                let _ = DeleteObject(region.into());
            }
            let _ = DeleteObject(gap.into());
        }
    }
}

impl Drop for Edge {
    fn drop(&mut self) {
        if let Some(h) = self.hwnd {
            unsafe {
                let _ = UnregisterTouchWindow(h);
                let _ = DestroyWindow(h);
            }
        }
    }
}

unsafe extern "system" fn edge_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        // WM_TOUCH still reaches a registered HTTRANSPARENT window.
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATEANDEAT as isize),
        WM_POINTERACTIVATE => return LRESULT(PA_NOACTIVATE as isize),
        WM_TOUCH => {
            let handle = HTOUCHINPUT(lp.0 as _);
            let mut point = TOUCHINPUT::default();
            let single = wp.0 & 0xffff == 1 && unsafe { GetTouchInputInfo(handle, std::slice::from_mut(&mut point), size_of::<TOUCHINPUT>() as i32) }.is_ok();
            let _ = unsafe { CloseTouchInputHandle(handle) };
            P.with_borrow_mut(|p| {
                if single {
                    p.edge_swipe |= p.swipe.contact(&point, Instant::now());
                } else {
                    p.swipe.start = None;
                }
            });
            return LRESULT(0);
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => P.with_borrow_mut(|p| p.swipe.start = None),
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

#[derive(Default)]
pub(super) struct Swipe {
    dpi: f32,
    edge: Dock,
    start: Option<TOUCHINPUT>,
    hold: Option<Instant>,
}

impl Swipe {
    fn contact(&mut self, point: &TOUCHINPUT, now: Instant) -> bool {
        let flags = point.dwFlags;
        if flags.contains(TOUCHEVENTF_PEN) || flags.contains(TOUCHEVENTF_PALM) || !flags.contains(TOUCHEVENTF_PRIMARY) {
            self.start = None;
            return false;
        }
        if flags.contains(TOUCHEVENTF_DOWN) {
            self.start = Some(*point);
            self.hold = Some(now);
            return false;
        }
        let Some(start) = self.start else { return false };
        if (point.hSource, point.dwID) != (start.hSource, start.dwID) {
            return false;
        }
        // TOUCHINPUT coordinates are hundredths of a physical screen pixel.
        let dx = (point.x as f32 - start.x as f32) / (100.0 * self.dpi);
        let dy = (point.y as f32 - start.y as f32) / (100.0 * self.dpi);
        let (along, inward) = ui::Pan::motion(self.edge, (dx, dy));
        if along.abs() > SLOP || inward.abs() > SLOP {
            self.hold = None;
        }
        let reveal = (inward >= PULL && inward >= along.abs()) || self.held(now);
        if reveal || flags.contains(TOUCHEVENTF_UP) || (along.abs() > PULL && along.abs() > inward) || inward < -SLOP {
            self.start = None;
        }
        reveal
    }

    pub fn held(&self, now: Instant) -> bool {
        self.start.is_some() && self.hold.is_some_and(|t| now.saturating_duration_since(t) >= HOLD)
    }
}

pub(super) fn enable_pan(h: HWND, edge: Dock) {
    // WinUser.h gesture configuration flags aren't exported by windows-rs.
    const GC_PAN: u32 = 1;
    const GC_PAN_WITH_SINGLE_FINGER_VERTICALLY: u32 = 2;
    const GC_PAN_WITH_SINGLE_FINGER_HORIZONTALLY: u32 = 4;
    let horizontal = GC_PAN_WITH_SINGLE_FINGER_HORIZONTALLY;
    let (want, block) = if edge.vertical() { (horizontal, 0) } else { (0, horizontal) };
    let pan = GESTURECONFIG { dwID: GID_PAN, dwWant: GC_PAN | GC_PAN_WITH_SINGLE_FINGER_VERTICALLY | want, dwBlock: block };
    let _ = unsafe { SetGestureConfig(h, 0, &[pan], size_of::<GESTURECONFIG>() as u32) };
}

pub(super) fn gesture(lp: LPARAM) -> bool {
    let handle = HGESTUREINFO(lp.0 as _);
    let mut g = GESTUREINFO { cbSize: size_of::<GESTUREINFO>() as u32, ..Default::default() };
    if unsafe { GetGestureInfo(handle, &mut g) }.is_err() || g.dwID != GID_PAN.0 {
        return false; // DefWindowProc owns the handle.
    }
    let _ = unsafe { CloseGestureInfoHandle(handle) };
    P.with_borrow_mut(|p| {
        p.pan.update(&g);
        p.touched |= g.dwFlags & (GF_BEGIN | GF_END) != 0;
    });
    true
}

#[derive(Default)]
pub(super) struct PanTracker {
    contact: Option<(u32, POINTS)>,
    origin: (i32, i32),
    last: Option<i32>,
    delta: i32,
    finger: (i32, i32),
    inertia: bool,
    ended: bool,
}

impl PanTracker {
    // The pan recognizer can start partway through the short trip from a pill to the bezel.
    pub fn begin(&mut self, notice: &GESTURENOTIFYSTRUCT) {
        self.contact = Some((notice.dwInstanceID, notice.ptsLocation));
    }

    fn update(&mut self, g: &GESTUREINFO) {
        let (x, y) = (i32::from(g.ptsLocation.x), i32::from(g.ptsLocation.y));
        if let Some(last) = self.last
            && g.dwFlags & GF_BEGIN == 0
        {
            self.delta += y - last;
        } else {
            self.origin = self.contact.take().filter(|(id, _)| *id == g.dwInstanceID).map_or((x, y), |(_, p)| (p.x.into(), p.y.into()));
            self.finger = self.origin;
            self.inertia = false;
            self.delta = 0;
        }
        self.inertia |= g.dwFlags & GF_INERTIA != 0;
        if !self.inertia {
            self.finger = (x, y);
        }
        self.ended = g.dwFlags & GF_END != 0;
        self.last = (!self.ended).then_some(y);
    }

    pub fn take(&mut self, mon: RECT, scale: f32, dpi: f32, edge: Dock) -> Option<ui::Pan> {
        let dy = std::mem::take(&mut self.delta);
        let start = |k: f32| ((self.origin.0 - mon.left) as f32 / k, (self.origin.1 - mon.top) as f32 / k);
        let swipe_out = std::mem::take(&mut self.ended)
            && ui::Pan::outward(
                edge,
                ((mon.right - mon.left) as f32 / dpi, (mon.bottom - mon.top) as f32 / dpi),
                start(dpi),
                ((self.finger.0 - self.origin.0) as f32 / dpi, (self.finger.1 - self.origin.1) as f32 / dpi),
            );
        (dy != 0 || swipe_out).then(|| ui::Pan { start: start(scale), dy: dy as f32 / scale, swipe_out })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "checks native touch registration on Windows"]
    fn live_registration() -> anyhow::Result<()> {
        use windows::Win32::Graphics::Gdi::{GetWindowRgn, PtInRegion};
        let mut edge = Edge::default();
        let h = edge.window()?;
        unsafe {
            println!("digitizer {:#x}, message duration {}s", GetSystemMetrics(SM_DIGITIZER), duration());
            assert!(IsTouchWindow(h, None).as_bool());
            assert!(!IsWindowVisible(h).as_bool());
            assert_eq!(SendMessageW(h, WM_NCHITTEST, None, None).0, HTTRANSPARENT as isize);
            let mon = RECT { left: -1600, top: -900, right: 0, bottom: 0 };
            for side in [Dock::Top, Dock::Bottom, Dock::Left, Dock::Right] {
                let strip = appbar::strip(mon, 18, side);
                edge.strip = Some((strip, side));
                let point = |v| if side.vertical() { (5, v) } else { (v, 5) };
                let (x, y) = point(400);
                edge.pass_mouse(Some((strip.left + x, strip.top + y)));
                let r = CreateRectRgn(0, 0, 0, 0);
                let result = GetWindowRgn(h, r);
                let hits = [240, 400, 560].map(point).map(|(x, y)| PtInRegion(r, x, y).as_bool());
                let _ = DeleteObject(r.into());
                assert_ne!(result, RGN_ERROR);
                assert_eq!(hits, [true, false, true]);
                edge.pass_mouse(None);
                assert!(edge.gap.is_none());
            }
            drop(edge);
            assert!(!IsWindow(Some(h)).as_bool());

            let input = create(w!("TopbarTestPan"), Some(super::super::input_proc), WS_EX_NOACTIVATE)?;
            let results = [Dock::Top, Dock::Left, Dock::Bottom].map(|side| {
                enable_pan(input, side);
                let mut pan = GESTURECONFIG { dwID: GID_PAN, ..Default::default() };
                GetGestureConfig(input, 0, 0, &1, &mut pan, size_of::<GESTURECONFIG>() as u32).map(|()| pan.dwWant & 7)
            });
            DestroyWindow(input)?;
            for (result, expected) in results.into_iter().zip([3, 7, 3]) {
                assert_eq!(result?, expected);
            }
        }
        Ok(())
    }

    fn finger(flags: TOUCHEVENTF_FLAGS, x: i32, y: i32) -> TOUCHINPUT {
        TOUCHINPUT { dwID: 7, dwFlags: flags | TOUCHEVENTF_PRIMARY, x: x * 100, y: y * 100, ..Default::default() }
    }

    #[test]
    fn pull_is_dpi_scaled_can_be_slow_and_fires_once() {
        let t = Instant::now();
        let mut swipe = Swipe { dpi: 1.5, ..Default::default() };
        assert!(!swipe.contact(&finger(TOUCHEVENTF_DOWN, -800, -1000), t));
        assert!(!swipe.contact(&finger(TOUCHEVENTF_MOVE, -810, -965), t + Duration::from_millis(450)));
        assert!(!swipe.held(t + HOLD));
        assert!(swipe.contact(&finger(TOUCHEVENTF_MOVE, -811, -964), t + Duration::from_secs(3)));
        assert!(!swipe.contact(&finger(TOUCHEVENTF_UP, -810, -900), t + Duration::from_secs(4)));
    }

    #[test]
    fn touch_reveals_inward_and_dismisses_outward_at_every_edge() {
        let t = Instant::now();
        let mon = RECT { left: -900, top: -600, right: 0, bottom: 0 };
        for (edge, x, y, dx, dy) in [(Dock::Top, -450, -597, 0, 36), (Dock::Bottom, -450, -3, 0, -36), (Dock::Left, -897, -300, 36, 0), (Dock::Right, -3, -300, -36, 0)] {
            let mut swipe = Swipe { dpi: 1.5, edge, ..Default::default() };
            assert!(!swipe.contact(&finger(TOUCHEVENTF_DOWN, x, y), t));
            assert!(!swipe.contact(&finger(TOUCHEVENTF_UP, x - dx, y - dy), t));
            assert!(!swipe.contact(&finger(TOUCHEVENTF_DOWN, x, y), t));
            assert!(swipe.contact(&finger(TOUCHEVENTF_UP, x + dx, y + dy), t));

            // A short stroke to within 4 display units of the bezel.
            let g = |x, y, flags| GESTUREINFO { ptsLocation: POINTS { x: x as i16, y: y as i16 }, dwFlags: flags, ..Default::default() };
            let mut pan = PanTracker::default();
            pan.update(&g(x + dx / 3, y + dy / 3, GF_BEGIN));
            pan.update(&g(x, y, GF_END));
            assert!(pan.take(mon, 2.0, 1.5, edge).is_some_and(|p| p.swipe_out));
            assert_eq!(pan.take(mon, 2.0, 1.5, edge), None);
        }
    }

    #[test]
    fn accepts_fast_pull_on_release_or_a_steady_hold_with_jitter() {
        let t = Instant::now();
        let mut swipe = Swipe { dpi: 1.0, ..Default::default() };
        assert!(!swipe.contact(&finger(TOUCHEVENTF_DOWN, 400, 8), t));
        assert!(swipe.contact(&finger(TOUCHEVENTF_UP, 395, 50), t));
        assert!(!swipe.contact(&finger(TOUCHEVENTF_DOWN, 400, 8), t));
        assert!(!swipe.contact(&finger(TOUCHEVENTF_MOVE, 407, 11), t));
        assert!(!swipe.held(t + HOLD / 2));
        assert!(swipe.held(t + HOLD));
    }

    #[test]
    fn taps_sideways_motion_palms_and_extra_contacts_do_not_reveal() {
        let t = Instant::now();
        for stop in [
            finger(TOUCHEVENTF_UP, 401, 10),
            finger(TOUCHEVENTF_MOVE, 450, 35),
            finger(TOUCHEVENTF_MOVE, 400, -10),
            finger(TOUCHEVENTF_MOVE | TOUCHEVENTF_PALM, 400, 40),
            finger(TOUCHEVENTF_MOVE | TOUCHEVENTF_PEN, 400, 40),
            TOUCHINPUT { dwID: 8, dwFlags: TOUCHEVENTF_DOWN, ..Default::default() },
        ] {
            let mut swipe = Swipe { dpi: 1.0, ..Default::default() };
            assert!(!swipe.contact(&finger(TOUCHEVENTF_DOWN, 400, 8), t));
            assert!(!swipe.contact(&stop, t));
            assert!(!swipe.held(t + HOLD));
            assert!(!swipe.contact(&finger(TOUCHEVENTF_UP, 400, 60), t + HOLD));
        }
    }

    #[test]
    fn pan_stays_with_its_start_and_consumes_motion_once() {
        let g = |x, y, flags| GESTUREINFO { ptsLocation: POINTS { x, y }, dwFlags: flags, ..Default::default() };
        let mut p = PanTracker::default();
        p.update(&g(-1200, -600, GF_BEGIN));
        p.update(&g(-1210, -660, 0));
        p.update(&g(-1250, -690, 0));
        let mon = RECT { left: -1500, top: -900, right: 0, bottom: 0 };
        assert_eq!(p.take(mon, 1.5, 1.5, Dock::Top), Some(ui::Pan { start: (200.0, 200.0), dy: -60.0, swipe_out: false }));
        assert_eq!(p.take(mon, 1.5, 1.5, Dock::Top), None);
        p.update(&g(-1250, -675, GF_END));
        assert_eq!(p.take(mon, 1.5, 1.5, Dock::Top), Some(ui::Pan { start: (200.0, 200.0), dy: 10.0, swipe_out: true }));
    }

    #[test]
    fn short_stroke_uses_the_original_contact_and_fires_once_at_release() {
        let mut p = PanTracker::default();
        p.begin(&GESTURENOTIFYSTRUCT { ptsLocation: POINTS { x: -200, y: -554 }, dwInstanceID: 9, ..Default::default() });
        let g = |y, flags| GESTUREINFO { ptsLocation: POINTS { x: -197, y }, dwFlags: flags, dwInstanceID: 9, ..Default::default() };
        p.update(&g(-564, GF_BEGIN));
        p.update(&g(-572, 0));
        let take = |p: &mut PanTracker| p.take(RECT { left: -400, top: -576, right: 0, bottom: 0 }, 2.0, 1.5, Dock::Top);
        assert_eq!(take(&mut p), Some(ui::Pan { start: (100.0, 11.0), dy: -4.0, swipe_out: false }));
        p.update(&g(-572, GF_END));
        assert_eq!(take(&mut p), Some(ui::Pan { start: (100.0, 11.0), dy: 0.0, swipe_out: true }));
        assert_eq!(take(&mut p), None);
    }

    #[test]
    fn small_sideways_downward_and_inertial_motion_do_not_dismiss() {
        for (x, y, flags) in [(102, 23, 0), (160, 4, 0), (100, 61, 0), (100, 0, GF_INERTIA)] {
            let mut p = PanTracker::default();
            p.update(&GESTUREINFO { ptsLocation: POINTS { x: 100, y: 28 }, dwFlags: GF_BEGIN, ..Default::default() });
            p.update(&GESTUREINFO { ptsLocation: POINTS { x, y }, dwFlags: GF_END | flags, ..Default::default() });
            assert!(p.take(RECT { left: 0, top: 0, right: 800, bottom: 600 }, 1.0, 1.0, Dock::Top).is_some_and(|pan| !pan.swipe_out));
        }
    }
}
