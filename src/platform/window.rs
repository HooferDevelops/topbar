//! A click-through view and an invisible input window shaped like the pills and panels.
//! On touchscreens a narrow strip receives gestures while the bar is hidden.
mod touch;

use super::capture::{self, Capture};
use super::reveal::{self, Cover, Look, Reveal};
use super::{appbar, dragdrop, hotkey, taskbar};
use crate::app::{App, Outside};
use crate::bar;
use crate::bus;
use crate::config::{self, Edge, Show, Style};
use crate::gfx::{Gfx, backdrop::Backdrop, target::WindowTarget};
use crate::island::Panel;
use crate::state::{Request, State};
use crate::ui::{Anim, Input, Key, Rect, Spring};
use anyhow::{Result, bail};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateMutexW, CreateWaitableTimerExW, SetWaitableTimer, TIMER_ALL_ACCESS};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForMonitor;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Touch::GESTURENOTIFYSTRUCT;
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

struct Button {
    index: usize,
    down: bool,
    double: bool,
    /// Touch taps can arrive along with a mouse leave before the next frame.
    touch: Option<(i32, i32)>,
}

/// Things the window procedures record for the loop.
#[derive(Default)]
struct Pending {
    buttons: std::collections::VecDeque<Button>,
    swipe: touch::Swipe,
    edge_swipe: bool,
    pan: touch::PanTracker,
    touched: bool,
    mouse: Option<(i32, i32)>,
    moved: bool,
    wheel: f32,
    keys: Vec<Key>,
    text: String,
    high: u16,
    drag_over: bool,
    woke: bool,
    deactivated: bool,
    relayout: bool,
    explorer: bool,
    fullscreen_check: bool,
    hotkey: Option<usize>,
    open: Option<Panel>,
    quit: bool,
    tracking: bool,
}

thread_local! {
    static P: RefCell<Pending> = RefCell::default();
    static TASKBAR_MSG: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
}

/// Lets drag-and-drop report pointer position and hover state (screen pixels).
pub fn drag_input(over: bool, screen: Option<(i32, i32)>) {
    P.with_borrow_mut(|p| {
        p.drag_over = over;
        if let Some(q) = screen {
            p.mouse = Some(q);
        }
        p.moved = true;
        p.woke = true;
    });
}

fn mods() -> (bool, bool, bool) {
    let d = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    (d(VK_CONTROL), d(VK_SHIFT), d(VK_MENU))
}

unsafe extern "system" fn input_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let point = || (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let button = |b: usize, down: bool, dbl: bool| {
        let (x, y) = point();
        let mut pt = POINT { x, y };
        let _ = unsafe { ClientToScreen(h, &mut pt) };
        let touch = touch::from_touch();
        P.with_borrow_mut(|p| {
            let at = (pt.x, pt.y);
            p.touched |= touch;
            p.mouse = (!touch || down).then_some(at);
            p.moved = true;
            p.buttons.push_back(Button { index: b, down, double: dbl, touch: touch.then_some(at) });
        });
        unsafe {
            if down {
                SetCapture(h);
            } else {
                let _ = ReleaseCapture();
            }
        }
        LRESULT(0)
    };
    match m {
        bus::WM_WAKE => P.with_borrow_mut(|p| p.woke = true),
        super::WM_OPEN => P.with_borrow_mut(|p| {
            p.open = Panel::ALL.get(wp.0).copied();
            p.woke = true;
        }),
        appbar::WM_APPBAR => P.with_borrow_mut(|p| match wp.0 as u32 {
            ABN_POSCHANGED => p.relayout = true,
            ABN_FULLSCREENAPP => p.fullscreen_check = true,
            _ => {}
        }),
        WM_MOUSEMOVE => {
            let (x, y) = point();
            let mut pt = POINT { x, y };
            let _ = unsafe { ClientToScreen(h, &mut pt) };
            let track = P.with_borrow_mut(|p| {
                p.mouse = Some((pt.x, pt.y));
                p.moved = true;
                !std::mem::replace(&mut p.tracking, true)
            });
            if track {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = unsafe { TrackMouseEvent(&mut t) };
            }
        }
        WM_MOUSELEAVE => P.with_borrow_mut(|p| {
            p.mouse = None;
            p.moved = true;
            p.tracking = false;
        }),
        WM_LBUTTONDOWN => return button(0, true, false),
        WM_LBUTTONDBLCLK => return button(0, true, true),
        WM_LBUTTONUP => return button(0, false, false),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => return button(1, true, false),
        WM_RBUTTONUP => return button(1, false, false),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => return button(2, true, false),
        WM_MBUTTONUP => return button(2, false, false),
        WM_MOUSEWHEEL => P.with_borrow_mut(|p| p.wheel += (wp.0 >> 16) as i16 as f32 / 120.0),
        WM_GESTURENOTIFY => P.with_borrow_mut(|p| {
            p.touched = true;
            if let Some(notice) = unsafe { (lp.0 as *const GESTURENOTIFYSTRUCT).as_ref() } {
                p.pan.begin(notice);
            }
        }),
        WM_GESTURE if touch::gesture(lp) => return LRESULT(0),
        WM_CANCELMODE => P.with_borrow_mut(|p| p.pan = Default::default()),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let (ctrl, shift, alt) = mods();
            P.with_borrow_mut(|p| p.keys.push(Key { vk: wp.0 as u16, ctrl, shift, alt }));
            if m == WM_SYSKEYDOWN && wp.0 as u16 == VK_F4.0 {
                return LRESULT(0);
            }
        }
        WM_CHAR => P.with_borrow_mut(|p| {
            let u = wp.0 as u16;
            if (0xD800..0xDC00).contains(&u) {
                p.high = u;
            } else if (0xDC00..0xE000).contains(&u) {
                p.text.extend(char::decode_utf16([p.high, u]).flatten());
            } else if u >= 32 && u != 127 {
                p.text.extend(char::from_u32(u as u32));
            }
        }),
        WM_ACTIVATE if (wp.0 & 0xFFFF) == 0 => P.with_borrow_mut(|p| p.deactivated = true),
        WM_HOTKEY => P.with_borrow_mut(|p| p.hotkey = Some(wp.0)),
        WM_DEVICECHANGE => P.with_borrow_mut(|p| p.relayout = true),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => P.with_borrow_mut(|p| p.relayout |= m != WM_SETTINGCHANGE || wp.0 == SPI_SETWORKAREA.0 as usize),
        WM_CLOSE | WM_DESTROY => {
            P.with_borrow_mut(|p| p.quit = true);
            return LRESULT(0);
        }
        WM_ENDSESSION if wp.0 != 0 => {
            config::flush();
            taskbar::restore()
        }
        WM_ERASEBKGND => return LRESULT(1),
        _ if m == TASKBAR_MSG.with(|t| *t) => P.with_borrow_mut(|p| p.explorer = true),
        _ => return unsafe { DefWindowProcW(h, m, wp, lp) },
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

unsafe extern "system" fn view_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    P.with_borrow_mut(|p| {
        p.fullscreen_check = true;
        p.woke = true;
    });
}

struct Monitor {
    handle: HMONITOR,
    rect: RECT,
    dpi: f32,
}

fn monitor(index: usize) -> Monitor {
    unsafe extern "system" fn cb(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> windows::core::BOOL {
        unsafe { (*(lp.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    unsafe {
        let mut all: Vec<HMONITOR> = vec![];
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut all as *mut _ as isize));
        let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        all.sort_by_key(|m| *m != primary);
        let m = all.get(index).copied().unwrap_or(primary);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut x, &mut y);
        Monitor { handle: m, rect: i.rcMonitor, dpi: x as f32 / 96.0 }
    }
}

struct Shell {
    view: HWND,
    input: HWND,
    edge: touch::Edge,
    app: App,
    target: WindowTarget,
    mon: Monitor,
    /// Work area with our own reservation added back.
    bounds: RECT,
    /// Cropped drawing surface inside the fixed view window.
    strip: RECT,
    scale: f32,
    region: Vec<(Rect, f32)>,
    reserved: bool,
    /// Off the screen altogether: nothing is drawn.
    hidden: bool,
    reveal: Reveal,
    /// 0 in place .. 1 outside the screen
    slide: Anim,
    cover: Cover,
    excluded: bool,
    capture: Option<Capture>,
    prev_foreground: HWND,
    focused: bool,
    dirty: bool,
    last: Instant,
    cfg: std::sync::Arc<config::Config>,
    rx: Receiver<bus::Update>,
    /// Picture the last still was taken of.
    still: Option<u64>,
}

/// How far the bar slides, in logical units: itself and its shadow.
const COMPACT_BOTTOM: f32 = bar::TOP + bar::SIDE_W + 4.0;
const TRAVEL: f32 = COMPACT_BOTTOM + 38.0;

fn surface_height(bottom: f32, scale: f32, current: u32, full: u32) -> u32 {
    if bottom <= COMPACT_BOTTOM {
        return ((TRAVEL * scale).ceil() as u32).min(full);
    }
    // Grow in chunks, then keep that allocation until the panel closes.
    let needed = ((bottom + 72.0) * scale).ceil() as u32;
    current.max(needed.next_multiple_of(128)).min(full)
}

fn reserves(c: &config::Config) -> bool {
    c.show == Show::Always && c.reserve_space
}

fn usable_area(mon: &Monitor, reserved: Option<RECT>, edge: Edge) -> RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(mon.handle, &mut info) }.as_bool() {
        return mon.rect;
    }
    let mut work = info.rcWork;
    if let Some(r) = reserved {
        match edge {
            Edge::Top => work.top = r.top,
            Edge::Bottom => work.bottom = r.bottom,
            Edge::Left => work.left = r.left,
            Edge::Right => work.right = r.right,
        }
    }
    if work.right > work.left && work.bottom > work.top { work } else { mon.rect }
}

fn at_edge(bounds: RECT, (x, y): (i32, i32), edge: Edge) -> bool {
    let strip = appbar::strip(bounds, 1, edge);
    (strip.left..strip.right).contains(&x) && (strip.top..strip.bottom).contains(&y)
}

fn surface_rect(bounds: RECT, edge: Edge, depth: f32, scale: f32, current: (u32, u32)) -> RECT {
    let (cross, full) = if edge.vertical() { (current.0, bounds.right - bounds.left) } else { (current.1, bounds.bottom - bounds.top) };
    appbar::strip(bounds, surface_height(depth, scale, cross, full as u32) as i32, edge)
}

fn surface_size(r: RECT) -> (u32, u32) {
    ((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32)
}

fn crop_origin(bounds: RECT, strip: RECT) -> (f32, f32) {
    ((strip.left - bounds.left) as f32, (strip.top - bounds.top) as f32)
}

fn surface_depth(app: &App) -> f32 {
    let (edge, sc) = (app.s.cfg.edge, app.s.screen);
    let full = edge.axes(sc.w, sc.h).1;
    app.shapes()
        .chain(app.island.targets(&app.s).map(|(r, _)| r))
        .map(|r| {
            let q = edge.orient(r);
            if edge.far() { full - q.y } else { q.bottom() }
        })
        .fold(0.0, f32::max)
}

fn capture_mode(cfg: &config::Config, hidden: bool, cover: Cover, excluded: bool) -> capture::Mode {
    if hidden || cover == Cover::Fullscreen || cfg.style != Style::Glass {
        capture::Mode::Off
    } else if excluded && !cfg.in_screenshots {
        capture::Mode::Live
    } else {
        capture::Mode::Still
    }
}

fn create(class: PCWSTR, proc: WNDPROC, ex: WINDOW_EX_STYLE) -> Result<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: proc,
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        });
        Ok(CreateWindowExW(ex | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP, class, w!("Topbar"), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None)?)
    }
}

pub fn run() -> Result<()> {
    unsafe {
        let _single = CreateMutexW(None, true, super::mutex())?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            bail!("already running");
        }
        OleInitialize(None)?;
    }
    let old = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        crate::log!("panic: {i}");
        old(i);
    }));

    let cfg = config::get();
    let rx = bus::init();
    let view = create(w!("TopbarView"), Some(view_proc), WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)?;
    let input = create(super::class(), Some(input_proc), WINDOW_EX_STYLE(0))?;
    unsafe {
        SetLayeredWindowAttributes(view, COLORREF(0), 255, LWA_ALPHA)?;
        for (a, b) in
            [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND)]
        {
            SetWinEventHook(a, b, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        }
    }
    bus::set_window(input);

    let mon = monitor(cfg.monitor);
    let scale = mon.dpi * cfg.scale;
    let gfx = Gfx::new(&cfg.font)?;
    let initial = surface_rect(mon.rect, cfg.edge, 0.0, scale, (0, 0));
    let target = WindowTarget::new(&gfx, view, surface_size(initial))?;
    let state = State::empty(cfg.clone());
    let cover = reveal::cover(unsafe { GetForegroundWindow() }, None, &mon.rect);
    let mut sh = Shell {
        view,
        input,
        edge: touch::Edge::default(),
        app: App::new(gfx, state),
        target,
        bounds: mon.rect,
        strip: initial,
        mon,
        scale,
        region: vec![],
        reserved: false,
        hidden: false,
        reveal: Reveal::default(),
        slide: Anim::default(),
        cover,
        excluded: false,
        capture: None,
        still: None,
        prev_foreground: HWND::default(),
        focused: false,
        dirty: true,
        last: Instant::now(),
        cfg,
        rx,
    };
    sh.relayout();
    unsafe {
        let _ = ShowWindow(view, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(input, SW_SHOWNOACTIVATE);
    }
    dragdrop::register(input);
    hotkey::apply(input);
    super::autostart::apply(sh.cfg.autostart);
    config::watch();
    crate::services::start_all();
    crate::services::update::start();
    sh.frame()?;
    taskbar::apply(sh.cfg.hide_taskbar);

    let up = Instant::now();
    // Comes back after a crash, unless it crashed right away.
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sh.pump())).unwrap_or_else(|_| if up.elapsed().as_secs() > 30 { Ok(true) } else { bail!("crashed") });

    config::flush();
    taskbar::restore();
    hotkey::stop(input);
    dragdrop::revoke(input);
    let _ = appbar::reserve(input, &mut sh.reserved, None);
    match r {
        Ok(true) => {
            // The mutex is released when this process exits, so the new one retries briefly.
            std::process::Command::new(std::env::current_exe()?).arg("--after").arg(std::process::id().to_string()).spawn()?;
            Ok(())
        }
        Ok(false) => Ok(()),
        Err(e) => Err(e),
    }
}

impl Shell {
    fn relayout(&mut self) {
        let mon = monitor(self.cfg.monitor);
        if mon.handle != self.mon.handle || mon.rect != self.mon.rect {
            self.capture = None;
            self.app.ui.backdrop = None;
        }
        self.mon = mon;
        self.scale = self.mon.dpi * self.cfg.scale;
        let edge = self.cfg.edge;
        touch::enable_pan(self.input, edge);
        let area = reserves(&self.cfg).then_some((self.mon.rect, ((bar::TOP + edge.thickness() + 8.0) * self.scale).ceil() as i32, edge));
        let reserved = appbar::reserve(self.input, &mut self.reserved, area);
        let r = usable_area(&self.mon, reserved, edge);
        self.bounds = r;
        self.app.s.island_center = 0.0;
        let sc = &mut self.app.s.screen;
        sc.origin = (r.left, r.top);
        sc.w = (r.right - r.left) as f32 / self.scale;
        sc.h = (r.bottom - r.top) as f32 / self.scale;
        sc.scale = self.scale;
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            for window in [self.view, self.input] {
                let _ = SetWindowPos(window, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, flags);
            }
        }
        self.region.clear();
        self.touch_edge();
        self.glass();
        self.dirty = true;
    }

    /// Sets up what glass needs, or takes it down.
    fn glass(&mut self) {
        let exclude = self.cfg.style == Style::Glass && !self.cfg.in_screenshots;
        if self.excluded != exclude && unsafe { SetWindowDisplayAffinity(self.view, if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) }.is_ok() {
            self.excluded = exclude;
        }
        let mode = capture_mode(&self.cfg, self.hidden, self.cover, self.excluded);
        if mode == capture::Mode::Off {
            if self.hidden || self.cover == Cover::Fullscreen {
                self.capture = None;
                self.app.ui.backdrop = None;
                return;
            }
            if let Some(c) = &self.capture {
                c.set(mode);
            }
            return;
        }
        let r = self.mon.rect;
        let size = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        if self.app.ui.backdrop.as_ref().is_none_or(|b| b.size != size) {
            self.capture = None;
            match Backdrop::new(&self.app.ui.d3d, size) {
                Ok(b) => {
                    self.capture = Some(Capture::new(capture::Target { dev: self.app.ui.d3d.clone(), monitor: self.mon.handle, rect: r }));
                    self.app.ui.backdrop = Some(b);
                }
                Err(e) => crate::log!("glass: {e:#}"),
            }
        }
        if let Some(c) = &self.capture {
            c.set(mode);
        }
    }

    fn touch_edge(&mut self) {
        let enabled = !self.reveal.shown() && self.cfg.touch_reveal && reveal::allows_overlay(self.cover);
        self.edge.position(self.mon.rect, self.mon.dpi, enabled, self.cfg.edge);
    }

    /// Decides whether the bar is on the screen. True if it has to be asked again soon.
    fn visibility(&mut self, t: f64) -> bool {
        let away = self.reveal.away(&self.cfg, self.cover);
        let i = &self.app.ui.input;
        // A late release from the input window must not bring back a dismissed bar.
        let (touched, edge_swipe) = P.with_borrow_mut(|p| (std::mem::take(&mut p.touched), std::mem::take(&mut p.edge_swipe) || p.swipe.held(Instant::now())));
        if away && ((touched && self.reveal.accepts_hover()) || (edge_swipe && self.cfg.touch_reveal && reveal::allows_overlay(self.cover))) {
            self.reveal.touch(t, touch::duration());
        }
        let busy = self.app.s.request.is_some() || self.app.wants_focus() || i.drag_over || (self.reveal.shown() && i.down.contains(&true));
        let mut look = Look { away, edge: false, needed: busy, urgent: self.cover != Cover::Fullscreen && self.app.urgent(), cover: self.cover };
        if away && !look.needed {
            let (o, k) = (self.app.s.screen.origin, self.scale);
            let cursor = reveal::pointer();
            self.edge.pass_mouse(cursor);
            if let Some(pos) = cursor {
                let (x, y) = ((pos.0 - o.0) as f32 / k, (pos.1 - o.1) as f32 / k);
                let p = self.app.place();
                let side = self.cfg.edge;
                let q = side.orient(p);
                let along = side.axes(x, y).0;
                let inside = (q.x - 30.0..q.right() + 30.0).contains(&along);
                let edge = inside && (at_edge(self.mon.rect, pos, side) || at_edge(self.bounds, pos, side));
                let screen = self.app.s.screen;
                let over = self.reveal.accepts_hover()
                    && (0.0..screen.w).contains(&x)
                    && (0.0..screen.h).contains(&y)
                    && (q.inset_xy(-30., -10.).contains(along, side.axes(x, y).1) || self.region.iter().any(|(r, _)| r.inset(-10.0).contains(x, y)));
                if (edge || over) && reveal::asks(self.cover) {
                    look.edge = edge;
                    look.needed = over;
                }
            }
        }
        let was = self.reveal.shown();
        let on = self.reveal.step(t, look);
        if on != was {
            self.touch_edge();
            unsafe {
                // Nothing on its way out takes clicks.
                let _ = ShowWindow(self.input, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
                if on && self.hidden {
                    self.hidden = false;
                    self.glass();
                    let _ = ShowWindow(self.view, SW_SHOWNOACTIVATE);
                    for w in [self.view, self.input] {
                        let _ = SetWindowPos(w, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE);
                    }
                }
            }
            if !on {
                P.with_borrow_mut(|p| (p.mouse, p.moved, p.tracking) = (None, true, false));
            }
            self.dirty = true;
        }
        if !on && !self.hidden && self.slide.settled() && self.slide.v == 1.0 {
            self.hidden = true;
            let _ = unsafe { ShowWindow(self.view, SW_HIDE) };
            self.glass();
            self.app.ui.suspend();
        }
        away
    }

    /// Fit the swapchain to the strip in use and slide it toward the selected edge.
    fn fit(&mut self, dt: f32) -> (f32, f32) {
        let edge = self.cfg.edge;
        let depth = surface_depth(&self.app);
        self.strip = surface_rect(self.bounds, edge, depth, self.scale, surface_size(self.strip));
        let away = !self.reveal.shown();
        self.slide.step(away as u8 as f32, Spring { response: if away { 0.24 } else { 0.30 }, damping: 1.0 }, dt);
        self.dirty |= !self.slide.settled();
        let offset = edge.inward(-(self.slide.v * TRAVEL.max(depth + 38.0) * self.scale).round());
        self.app.crop = crop_origin(self.bounds, self.strip);
        let position = (self.app.crop.0 + offset.0, self.app.crop.1 + offset.1);
        let origin = crop_origin(self.mon.rect, self.bounds);
        self.app.glass_origin = (origin.0 + position.0, origin.1 + position.1);
        position
    }

    fn frame(&mut self) -> Result<Vec<Outside>> {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.app.s.now = chrono::Local::now();
        self.app.layout(surface_size(self.bounds).0, self.scale, dt);
        let position = self.fit(dt);
        let sf = self.target.surface(&self.app.ui, surface_size(self.strip))?;
        let out = self.app.paint(sf, None)?;
        self.target.present(position)?;
        self.update_region();
        if let Some(c) = &self.capture {
            // Glass also shows a little of what is around it.
            let k = self.scale;
            let dx = self.app.glass_origin.0 - self.app.crop.0;
            let dy = self.app.glass_origin.1 - self.app.crop.1;
            let px = |r: Rect| RECT { left: (r.x * k + dx) as i32, top: (r.y * k + dy) as i32, right: (r.right() * k + dx) as i32, bottom: (r.bottom() * k + dy) as i32 };
            c.watch(self.app.shapes().map(|r| px(r.inset(-24.0))));
            let picture = self.app.s.wallpaper.thumb.as_ref().map(|t| t.id);
            if std::mem::replace(&mut self.still, picture) != picture {
                c.again();
            }
        }
        Ok(out)
    }

    fn update_region(&mut self) {
        let r = self.app.regions();
        if r == self.region {
            return;
        }
        unsafe {
            let k = self.scale;
            let all = CreateRectRgn(0, 0, 0, 0);
            for (q, radius) in &r {
                let d = (radius * 2.0 * k) as i32;
                let one = CreateRoundRectRgn((q.x * k) as i32, (q.y * k) as i32, (q.right() * k).ceil() as i32 + 1, (q.bottom() * k).ceil() as i32 + 1, d, d);
                CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
                let _ = DeleteObject(one.into());
                // Extend the hit target right to the edge, across the outer padding.
                let edge = self.cfg.edge;
                let screen = self.app.s.screen;
                let a = edge.orient(*q);
                let inset = if edge.far() { edge.axes(screen.w, screen.h).1 - a.bottom() } else { a.y };
                if inset <= bar::TOP + 0.01 {
                    let e = edge.place(screen, a.x, 0.0, a.w, inset + radius);
                    let strip = CreateRectRgn((e.x * k) as i32, (e.y * k) as i32, (e.right() * k).ceil() as i32, (e.bottom() * k).ceil() as i32);
                    CombineRgn(Some(all), Some(all), Some(strip), RGN_OR);
                    let _ = DeleteObject(strip.into());
                }
            }
            if SetWindowRgn(self.input, Some(all), false) == 0 {
                let _ = DeleteObject(all.into());
                return;
            }
        }
        self.region = r;
    }

    fn set_focus(&mut self, on: bool) {
        if on == self.focused {
            return;
        }
        self.focused = on;
        // For tests while someone is using the computer.
        if cfg!(debug_assertions) && std::env::var_os("TOPBAR_NO_FOCUS").is_some() {
            return;
        }
        unsafe {
            if on {
                self.prev_foreground = GetForegroundWindow();
                // Taking the foreground is only allowed right after user input; attach to be sure.
                let other = GetWindowThreadProcessId(self.prev_foreground, None);
                let me = windows::Win32::System::Threading::GetCurrentThreadId();
                let joined = other != 0 && other != me && windows::Win32::System::Threading::AttachThreadInput(me, other, true).as_bool();
                let _ = SetForegroundWindow(self.input);
                let _ = SetFocus(Some(self.input));
                if joined {
                    let _ = windows::Win32::System::Threading::AttachThreadInput(me, other, false);
                }
                P.with_borrow_mut(|p| p.deactivated = false);
            } else if GetForegroundWindow() == self.input && !self.prev_foreground.is_invalid() {
                let _ = SetForegroundWindow(self.prev_foreground);
            }
        }
    }

    /// Moves queued OS events into `ui.input`; at most one button change per frame.
    fn feed(&mut self) {
        let hot = P.with_borrow_mut(|p| {
            let i: &mut Input = &mut self.app.ui.input;
            let o = self.app.s.screen.origin;
            let k = self.scale;
            let edge = self.cfg.edge;
            let sc = self.app.s.screen;
            let logical = |(x, y): (i32, i32)| {
                let (along, cross) = edge.axes((x - o.0) as f32 / k, (y - o.1) as f32 / k);
                let limit = bar::TOP + 2.0;
                edge.axes(along, if edge.far() { cross.min(edge.axes(sc.w, sc.h).1 - limit) } else { cross.max(limit) })
            };
            if p.moved {
                p.moved = false;
                i.mouse = p.mouse.map(logical);
                i.drag_over = p.drag_over;
                self.dirty = true;
            }
            if let Some(pan) = p.pan.take(self.bounds, k, self.mon.dpi, edge) {
                i.pan = Some(pan);
                self.dirty = true;
            }
            let (ctrl, shift, _) = mods();
            (i.ctrl, i.shift) = (ctrl, shift);
            if p.wheel != 0.0 {
                i.wheel += std::mem::take(&mut p.wheel);
                self.dirty = true;
            }
            if !p.keys.is_empty() || !p.text.is_empty() {
                i.keys.append(&mut p.keys);
                i.text.push_str(&std::mem::take(&mut p.text));
                self.dirty = true;
            }
            if let Some(button) = p.buttons.pop_front() {
                if let Some(at) = button.touch {
                    i.mouse = Some(logical(at));
                    p.moved = true;
                }
                i.down[button.index] = button.down;
                if button.down {
                    i.pressed[button.index] = true
                } else {
                    i.released[button.index] = true
                }
                i.double = button.double;
                self.dirty = true;
            }
            if let Some(o) = p.open.take() {
                self.app.s.request = Some(Request::Toggle(o));
                self.dirty = true;
            }
            p.hotkey.take()
        });
        if let Some(r) = hot.and_then(hotkey::pressed) {
            self.app.s.request = Some(r);
            self.dirty = true;
        }
    }

    /// Returns true to restart.
    fn pump(&mut self) -> Result<bool> {
        let start = Instant::now();
        let mut check_at = start;
        // Plain timeouts are only as good as the 15.6 ms system tick.
        let timer = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.ok();
        // Development aid: what keeps the bar drawing.
        let trace = cfg!(debug_assertions) && std::env::var_os("TOPBAR_TRACE").is_some();
        let mut stats = (Instant::now(), 0, 0, HashMap::<String, u32>::new());
        loop {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            // Updates stamp things with `State::time`, which stands still while no frames are drawn.
            self.app.s.time = self.app.ui.time + self.last.elapsed().as_secs_f64();
            let mut n = 0;
            while let Ok(f) = self.rx.try_recv() {
                f(&mut self.app.s);
                n += 1;
            }
            stats.2 += n;
            let (quit, deact, relayout, explorer, full) = P.with_borrow_mut(|p| {
                p.woke = false;
                (p.quit, std::mem::take(&mut p.deactivated), std::mem::take(&mut p.relayout), std::mem::take(&mut p.explorer), std::mem::take(&mut p.fullscreen_check))
            });
            if quit {
                return Ok(false);
            }
            self.dirty |= n > 0 || self.app.s.request.is_some();
            let changed = !std::sync::Arc::ptr_eq(&self.cfg, &self.app.s.cfg);
            if changed {
                let old = std::mem::replace(&mut self.cfg, self.app.s.cfg.clone());
                if old.edge.vertical() != self.cfg.edge.vertical() {
                    self.strip = RECT::default();
                }
                if (old.monitor, old.scale, old.edge, reserves(&old)) != (self.cfg.monitor, self.cfg.scale, self.cfg.edge, reserves(&self.cfg)) {
                    self.relayout();
                } else if (old.style, old.in_screenshots) != (self.cfg.style, self.cfg.in_screenshots) {
                    self.glass();
                }
                if old.hide_taskbar != self.cfg.hide_taskbar {
                    taskbar::apply(self.cfg.hide_taskbar);
                }
                if old.touch_reveal != self.cfg.touch_reveal {
                    self.touch_edge();
                }
                if old.autostart != self.cfg.autostart {
                    super::autostart::apply(self.cfg.autostart);
                }
                hotkey::apply(self.input);
                self.dirty = true;
            }
            if explorer {
                self.reserved = false;
                taskbar::apply(self.cfg.hide_taskbar);
            }
            if relayout || explorer {
                self.relayout();
            }
            if deact && self.focused {
                self.focused = false;
                self.app.s.request = Some(Request::Close);
                self.app.island.close_popover(&mut self.app.ui);
                self.dirty = true;
            }
            let every = if self.cfg.show == Show::Auto && self.cover != Cover::Fullscreen { 250 } else { 1000 };
            if full || relayout || changed || check_at.elapsed().as_millis() >= every {
                check_at = Instant::now();
                let (p, m, k) = (self.app.place(), self.mon.rect, self.scale);
                let r = self.bounds;
                let area = RECT { left: r.left + (p.x * k) as i32, top: r.top + (p.y * k) as i32, right: r.left + (p.right() * k) as i32, bottom: r.top + (p.bottom() * k) as i32 };
                let fg = unsafe { GetForegroundWindow() };
                // Opening a panel takes focus, but the game is still underneath it.
                let fg = if fg == self.input { self.prev_foreground } else { fg };
                let cover = reveal::cover(fg, (self.cfg.show == Show::Auto).then_some(&area), &m);
                let was_full = self.cover == Cover::Fullscreen;
                self.cover = cover;
                if was_full != (cover == Cover::Fullscreen) {
                    self.touch_edge();
                    self.glass();
                    self.dirty = true;
                }
            }
            self.feed();
            let polls = self.visibility(start.elapsed().as_secs_f64());
            if let (Some(c), Some(b)) = (&self.capture, &self.app.ui.backdrop)
                && let Some(near) = c.copy(&self.app.ui.imm, &b.tex, b.size)
            {
                b.touch();
                self.dirty |= near;
            }

            let (animating, at) = self.app.ui.wants();
            let since = self.last.elapsed().as_secs_f64();
            let due = at - self.app.ui.time - since;
            if !self.hidden && (self.dirty || animating || due <= 0.0) {
                let running = animating || !self.slide.settled() || at - self.app.ui.time < 0.05;
                if !running || since > 0.1 {
                    // Waking from idle: do not integrate the time spent asleep into springs.
                    self.app.ui.time += (since - 1.0 / 120.0).max(0.0);
                    self.last = Instant::now() - std::time::Duration::from_micros(8333);
                }
                self.dirty = false;
                self.target.wait();
                let out = match self.frame() {
                    Ok(o) => o,
                    Err(e) => {
                        crate::log!("frame: {e:#}; recreating device");
                        self.recover()?;
                        vec![]
                    }
                };
                if trace {
                    stats.1 += 1;
                    let u = &self.app.ui;
                    let why = if u.wants().0 { u.why.map_or(String::new(), |w| format!("{}:{}", w.file(), w.line())) } else { "-".into() };
                    *stats.3.entry(why).or_default() += 1;
                    if stats.0.elapsed().as_secs() >= 2 {
                        crate::log!("{} frames, {} updates, {:?}", stats.1, stats.2, stats.3);
                        stats = (Instant::now(), 0, 0, HashMap::new());
                    }
                }
                let f = self.app.wants_focus();
                self.set_focus(f);
                self.place_ime();
                for o in out {
                    match o {
                        Outside::Quit => return Ok(false),
                        Outside::Restart => return Ok(true),
                        Outside::Dismiss => self.reveal.dismiss(self.app.urgent()),
                        Outside::DragFiles(f) => {
                            dragdrop::drag_out(&f);
                            self.app.ui.input.down = [false; 3];
                            self.dirty = true;
                        }
                    }
                }
                continue;
            }
            let most = match (polls, self.cfg.show) {
                (true, _) => self.reveal.poll_ms(self.cover) as f64,
                (_, Show::Auto) => 250.0,
                _ => 2000.0,
            };
            let ms = if self.hidden { most } else { (due * 1000.0).clamp(0.0, most) };
            unsafe {
                let more = P.with_borrow(|p| !p.buttons.is_empty() || p.woke);
                if !more {
                    let exact = timer.filter(|t| !self.hidden && ms < 100.0 && SetWaitableTimer(*t, &(-(ms * 1e4) as i64).min(-1), 0, None, None, false).is_ok());
                    let (h, ms) = (exact.map(|t| [t]), if exact.is_some() { 200 } else { ms.ceil() as u32 });
                    MsgWaitForMultipleObjectsEx(h.as_ref().map(|h| &h[..]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
            }
        }
    }

    fn recover(&mut self) -> Result<()> {
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let size = self.target.size();
            if let Ok(g) = Gfx::new(&self.cfg.font)
                && let Ok(t) = WindowTarget::new(&g, self.view, size)
            {
                self.target = t;
                self.app.ui.replace_gfx(g);
                self.capture = None;
                self.glass();
                self.dirty = true;
                return Ok(());
            }
        }
        bail!("graphics device could not be recreated")
    }

    fn place_ime(&self) {
        let Some(r) = self.app.ui.ime else { return };
        unsafe {
            let c = ImmGetContext(self.input);
            if !c.is_invalid() {
                let pt = POINT { x: (r.x * self.scale) as i32, y: (r.bottom() * self.scale) as i32 };
                let _ = ImmSetCompositionWindow(c, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: pt, rcArea: RECT::default() });
                let _ = ImmReleaseContext(self.input, c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use capture::Mode;

    #[test]
    #[ignore = "needs an interactive desktop and desktop duplication"]
    fn live_glass_resume() -> Result<()> {
        let m = monitor(0);
        let size = ((m.rect.right - m.rect.left) as u32, (m.rect.bottom - m.rect.top) as u32);
        let mut g = Gfx::new("")?;
        println!("renderer created, monitor {size:?}");
        let bar = crate::gfx::target::TextureTarget::new(&g, (size.0, 96))?;
        let b = Backdrop::new(&g.d3d, size)?;
        let c = Capture::new(capture::Target { dev: g.d3d.clone(), monitor: m.handle, rect: m.rect });
        println!("capture ready");
        for _ in 0..2 {
            c.set(Mode::Live);
            let start = Instant::now();
            let mut first = None;
            let mut costs = vec![];
            while start.elapsed().as_secs() < 3 && (first.is_none() || costs.len() < 120) {
                let t = Instant::now();
                if c.copy(&g.imm, &b.tex, size).is_some() {
                    b.touch();
                    b.prepare(&g.imm, [0, 0, size.0, 96]);
                    first.get_or_insert(start.elapsed());
                }
                g.begin(&bar.surface.bmp, 1.0);
                g.fill(crate::ui::rect(0.0, 0.0, 200.0, 40.0), 20.0, crate::ui::white(0.5));
                g.end()?;
                unsafe { g.imm.Flush() };
                costs.push(t.elapsed());
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            c.set(Mode::Off);
            costs.sort();
            println!("first picture {first:?}, UI submit median {:?}, p95 {:?}, max {:?}", costs[costs.len() / 2], costs[costs.len() * 95 / 100], costs.last());
            assert!(first.is_some());
        }
        Ok(())
    }

    #[test]
    #[ignore = "needs a Windows desktop with DirectComposition"]
    fn native_panel_resizes_keep_the_far_edge_fixed() -> Result<()> {
        let view = create(w!("TopbarTestView"), Some(view_proc), WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)?;
        let run = || -> Result<()> {
            unsafe {
                SetLayeredWindowAttributes(view, COLORREF(0), 255, LWA_ALPHA)?;
                SetWindowPos(view, None, 0, 0, 1280, 720, SWP_NOACTIVATE | SWP_NOZORDER)?;
            }
            let bounds = RECT { right: 1280, bottom: 720, ..Default::default() };
            let mut app = App::new(Gfx::new("")?, State::demo(Default::default()));
            app.s.screen.h = 720.;
            let mut target = WindowTarget::new(&app.ui, view, (1280, 104))?;
            for edge in [Edge::Bottom, Edge::Right] {
                std::sync::Arc::make_mut(&mut app.s.cfg).edge = edge;
                let mut strip = RECT::default();
                for request in [None, Some(Request::Open(Panel::Media)), Some(Request::Open(Panel::Settings)), Some(Request::Close)] {
                    let open = matches!(request, Some(Request::Open(_)));
                    app.s.request = request;
                    for _ in 0..12 {
                        app.layout(1280, 1., 0.05);
                        strip = surface_rect(bounds, edge, surface_depth(&app), 1., surface_size(strip));
                        app.crop = crop_origin(bounds, strip);
                        let surface = target.surface(&app.ui, surface_size(strip))?;
                        app.paint(surface, None)?;
                        target.present(app.crop)?;
                        let (w, h) = target.size();
                        assert_eq!((app.crop.0 + w as f32, app.crop.1 + h as f32), (1280., 720.));
                    }
                    assert_eq!(edge.axes(target.size().0 as f32, target.size().1 as f32).1 > TRAVEL, open);
                }
            }
            Ok(())
        };
        let result = run();
        unsafe { DestroyWindow(view)? };
        result
    }

    #[test]
    fn cropped_surfaces_and_reveal_pixels_follow_the_work_area() {
        let r = RECT { left: -1920, top: -320, right: -640, bottom: 400 };
        for (edge, point, inside) in
            [(Edge::Top, (-1200, -320), (-1200, -319)), (Edge::Bottom, (-1200, 399), (-1200, 398)), (Edge::Left, (-1920, 0), (-1919, 0)), (Edge::Right, (-641, 0), (-642, 0))]
        {
            let compact = surface_rect(r, edge, 62., 1.25, (1280, 720));
            assert_eq!(compact, appbar::strip(r, (TRAVEL * 1.25).ceil() as i32, edge));
            let expanded = surface_rect(r, edge, 320., 1.25, surface_size(compact));
            assert_eq!(expanded, appbar::strip(r, 512, edge));
            assert!(at_edge(r, point, edge));
            assert!(!at_edge(r, inside, edge));
        }
    }

    #[test]
    fn compact_shadow_fits_and_short_panels_avoid_full_surfaces() {
        for k in [0.75, 1.0, 1.25, 1.5, 2.0] {
            let small = surface_height(0.0, k, 0, 2160);
            for bottom in [44.0, 50.0, 54.0] {
                assert_eq!(surface_height(bottom, k, 2160, 2160), small);
                assert!(small as f32 >= (bottom + 38.0) * k);
            }
            let panel = surface_height(300.0, k, small, 2160);
            assert!(panel as f32 >= 372.0 * k && panel < 2160);
            assert_eq!(surface_height(245.0, k, panel, 2160), panel);
            assert_eq!(surface_height(2160.0 / k, k, panel, 2160), 2160);
        }
    }

    #[test]
    fn glass_pauses_for_games_even_with_the_launcher_open() {
        let mut cfg = config::Config::default();
        assert_eq!(capture_mode(&cfg, false, Cover::Desktop, true), Mode::Live);
        assert_eq!(capture_mode(&cfg, true, Cover::Window, true), Mode::Off);
        for hidden in [true, false] {
            assert_eq!(capture_mode(&cfg, hidden, Cover::Fullscreen, true), Mode::Off);
        }
        assert_eq!(capture_mode(&cfg, false, Cover::Window, true), Mode::Live);
        assert_eq!(capture_mode(&cfg, false, Cover::Desktop, false), Mode::Still);
        cfg.in_screenshots = true;
        assert_eq!(capture_mode(&cfg, false, Cover::Desktop, true), Mode::Still);
        cfg.style = Style::Solid;
        assert_eq!(capture_mode(&cfg, false, Cover::Desktop, true), Mode::Off);
    }
}
