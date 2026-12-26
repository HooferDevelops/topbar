//! Window tiling on the bar's monitor.
//!
//! One thread with a message loop. Hooks and timers exist only while a preset is active, so
//! switched off this costs nothing.
use crate::bus::{self, Chan};
use crate::config::{self, Config, Edge};
use crate::ui::{Rect, rect};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PWSTR;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layouts {
    /// Active preset; None = off.
    pub active: Option<Preset>,
    /// Saved window arrangements.
    pub saved: Vec<String>,
    /// Window rectangles of each saved arrangement, as fractions of the work area.
    pub shapes: Vec<Vec<Rect>>,
    /// Windows a preset would arrange right now. Refreshed by `LayoutCmd::Count`.
    pub count: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Preset {
    Halves,
    Thirds,
    MainStack,
    Centered,
    Grid,
    Columns,
}

/// Smallest comfortable window, in units of the screen's short side.
const MIN_W: f32 = 0.42;
const MIN_H: f32 = 0.24;

/// How badly a w*h window works; lower is better.
fn awkward(w: f32, h: f32) -> f32 {
    (w / h / 1.4).ln().abs() + 4.0 * (1.0 - w / MIN_W).max(0.0) + 4.0 * (1.0 - h / MIN_H).max(0.0)
}

/// Splits `k` windows over columns in a band `w` long and 1 high: how many go in each column.
/// `turned` means the axes are swapped on screen (portrait).
fn pack(k: usize, w: f32, turned: bool) -> Vec<usize> {
    let cost = |c: usize| {
        let (a, b) = (w / c as f32, c as f32 / k as f32);
        (if turned { awkward(b, a) } else { awkward(a, b) }) + if k % c == 0 { 0.0 } else { 0.15 }
    };
    let c = (1..=k).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(1);
    spread(k, c)
}
/// `k` things over `c` places as evenly as possible, the surplus at the end.
fn spread(k: usize, c: usize) -> Vec<usize> {
    (0..c).map(|i| k / c + (i >= c - k % c) as usize).collect()
}

impl Preset {
    pub const ALL: [Preset; 6] = [Preset::Halves, Preset::Thirds, Preset::MainStack, Preset::Centered, Preset::Grid, Preset::Columns];
    pub fn name(self) -> &'static str {
        match self {
            Preset::Halves => "Halves",
            Preset::Thirds => "Thirds",
            Preset::MainStack => "Main",
            Preset::Centered => "Center",
            Preset::Grid => "Grid",
            Preset::Columns => "Columns",
        }
    }
    /// Cell 0 is for the window being worked in.
    fn has_main(self) -> bool {
        matches!(self, Preset::MainStack | Preset::Centered)
    }
    /// Cells for `n` windows as fractions of a work area with this aspect ratio (width / height).
    /// They cover it exactly and never overlap.
    pub fn cells(self, n: usize, aspect: f32) -> Vec<Rect> {
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect.clamp(0.1, 10.0) } else { 16.0 / 9.0 };
        let turned = aspect < 1.0;
        let len = aspect.max(1.0 / aspect);
        let even = |v: Vec<usize>| {
            let c = v.len() as f32;
            v.into_iter().enumerate().map(|(i, k)| (i as f32 / c, (i + 1) as f32 / c, k)).collect::<Vec<_>>()
        };
        // Bands along the long side: (from, to, windows inside).
        let bands = match self {
            _ if n == 0 => vec![],
            _ if n == 1 => vec![(0.0, 1.0, 1)],
            Preset::Halves => even(vec![n / 2, n - n / 2]),
            Preset::Thirds if n == 2 => vec![(0.0, 2.0 / 3.0, 1), (2.0 / 3.0, 1.0, 1)],
            Preset::Thirds => even(spread(n, 3)),
            Preset::MainStack => {
                let m = if len > 2.2 { 0.5 } else { 0.6 };
                vec![(0.0, m, 1), (m, 1.0, n - 1)]
            }
            Preset::Centered if n == 2 => vec![(0.35, 1.0, 1), (0.0, 0.35, 1)],
            Preset::Centered => {
                let left = (n - 1) / 2;
                vec![(0.25, 0.75, 1), (0.0, 0.25, left), (0.75, 1.0, n - 1 - left)]
            }
            Preset::Grid => vec![(0.0, 1.0, n)],
            Preset::Columns => {
                let most = (len / if turned { MIN_H } else { MIN_W }).floor().max(1.0) as usize;
                even(spread(n, n.min(most)))
            }
        };
        let mut out = Vec::with_capacity(n);
        for (from, to, k) in bands.into_iter().filter(|b| b.2 > 0) {
            let cols = if self == Preset::Columns { vec![k] } else { pack(k, (to - from) * len, turned) };
            let at = |i: usize| if i == cols.len() { to } else { from + (to - from) * i as f32 / cols.len() as f32 };
            for (i, rows) in cols.iter().enumerate() {
                let (x0, x1) = (at(i), at(i + 1));
                for j in 0..*rows {
                    let (y0, y1) = (j as f32 / *rows as f32, (j + 1) as f32 / *rows as f32);
                    out.push(if turned { rect(y0, x0, y1 - y0, x1 - x0) } else { rect(x0, y0, x1 - x0, y1 - y0) });
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub enum LayoutCmd {
    Set(Option<Preset>),
    Save(String),
    Restore(String),
    Delete(String),
    /// Refresh `Layouts::count`.
    Count,
}

pub static CMD: Chan<LayoutCmd> = Chan::new();

pub fn demo() -> Layouts {
    let work = vec![rect(0.0, 0.0, 0.58, 1.0), rect(0.6, 0.0, 0.4, 0.55), rect(0.6, 0.58, 0.4, 0.42)];
    let stream = vec![rect(0.0, 0.0, 0.7, 0.72), rect(0.72, 0.0, 0.28, 1.0), rect(0.0, 0.75, 0.34, 0.25), rect(0.36, 0.75, 0.34, 0.25)];
    Layouts { active: None, saved: vec!["Work".into(), "Stream".into()], shapes: vec![work, stream], count: 4 }
}

// ---- geometry ----

pub const GAP: f32 = 8.0;

/// Pixel rect of a cell. `area` already excludes the outer gap.
fn to_px(c: &Rect, area: &RECT, gap: i32) -> RECT {
    let x = |f: f32| area.left + (f as f64 * (area.right - area.left + gap) as f64).round() as i32;
    let y = |f: f32| area.top + (f as f64 * (area.bottom - area.top + gap) as f64).round() as i32;
    RECT { left: x(c.x), top: y(c.y), right: x(c.right()) - gap, bottom: y(c.bottom()) - gap }
}
fn to_frac(r: &RECT, area: &RECT) -> Rect {
    let (w, h) = ((area.right - area.left).max(1) as f32, (area.bottom - area.top).max(1) as f32);
    rect((r.left - area.left) as f32 / w, (r.top - area.top) as f32 / h, (r.right - r.left) as f32 / w, (r.bottom - r.top) as f32 / h)
}
fn near(a: &RECT, b: &RECT, tol: i32) -> bool {
    [(a.left, b.left), (a.top, b.top), (a.right, b.right), (a.bottom, b.bottom)].iter().all(|(p, q)| (p - q).abs() <= tol)
}
fn covers(a: &RECT, b: &RECT) -> bool {
    a.left <= b.left && a.top <= b.top && a.right >= b.right && a.bottom >= b.bottom
}

/// Invisible resize borders: how far the window rect reaches past what is drawn, per side.
/// Falls back to the standard width when the two do not fit together, as in the middle of a
/// maximise or restore animation.
fn borders(full: &RECT, seen: &RECT, scale: f32) -> [i32; 4] {
    let b = [seen.left - full.left, seen.top - full.top, full.right - seen.right, full.bottom - seen.bottom];
    let most = (12.0 * scale) as i32;
    if b.iter().all(|v| (0..=most).contains(v)) {
        b
    } else {
        let d = (7.0 * scale).round() as i32;
        [d, 0, d, d]
    }
}
fn grow(r: &RECT, b: [i32; 4]) -> RECT {
    RECT { left: r.left - b[0], top: r.top - b[1], right: r.right + b[2], bottom: r.bottom + b[3] }
}

/// The window for every cell. Lower ranks choose first; within a rank the closest pair does.
fn assign(cells: &[Rect], wins: &[(Rect, u8)]) -> Vec<usize> {
    let dist = |a: &Rect, b: &Rect| (a.cx() - b.cx()).powi(2) + (a.cy() - b.cy()).powi(2);
    let mut out = vec![usize::MAX; cells.len()];
    let mut left: Vec<usize> = (0..wins.len()).collect();
    for _ in 0..cells.len().min(wins.len()) {
        let mut best: Option<(u8, f32, usize, usize)> = None;
        for (k, &w) in left.iter().enumerate() {
            for (c, cell) in cells.iter().enumerate().filter(|(c, _)| out[*c] == usize::MAX) {
                let d = dist(cell, &wins[w].0);
                if best.is_none_or(|b| wins[w].1 < b.0 || (wins[w].1 == b.0 && d < b.1 - 1e-6)) {
                    best = Some((wins[w].1, d, k, c));
                }
            }
        }
        let Some((_, _, k, c)) = best else { break };
        out[c] = left.remove(k);
    }
    out
}

/// Whether a finished drag changed the size by its edges, rather than moving the window.
fn was_resize(from: &RECT, to: &RECT) -> bool {
    let size = |r: &RECT| (r.right - r.left, r.bottom - r.top);
    size(from) != size(to) && (from.left == to.left || from.right == to.right) && (from.top == to.top || from.bottom == to.bottom)
}

// ---- windows ----

/// The bar's monitor.
struct Desk {
    mon: HMONITOR,
    full: RECT,
    /// Work area clear of the bar, minus the outer gap.
    area: RECT,
    gap: i32,
    scale: f32,
}

impl Desk {
    fn current() -> Option<Desk> {
        unsafe {
            let input = crate::platform::main_window();
            let mon = match input {
                Some(h) => MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY),
                None => MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY),
            };
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(mon, &mut i).as_bool() {
                return None;
            }
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            // The input window includes Topbar's own reservation, but excludes other app bars.
            let mut screen = i.rcWork;
            if let Some(h) = input {
                GetWindowRect(h, &mut screen).ok()?;
            }
            Desk::new(mon, i.rcMonitor, i.rcWork, screen, x as f32 / 96.0, &config::get())
        }
    }
    fn new(mon: HMONITOR, full: RECT, work: RECT, screen: RECT, scale: f32, cfg: &Config) -> Option<Desk> {
        let gap = (GAP * scale).round() as i32;
        let inset = ((crate::bar::TOP + cfg.edge.thickness()) * (scale * cfg.scale)).ceil() as i32 + gap;
        let mut area = RECT { left: work.left + gap, top: work.top + gap, right: work.right - gap, bottom: work.bottom - gap };
        // The shell reservation can already include the gap on this edge.
        match cfg.edge {
            Edge::Top => area.top = work.top.max(screen.top + inset),
            Edge::Bottom => area.bottom = work.bottom.min(screen.bottom - inset),
            Edge::Left => area.left = work.left.max(screen.left + inset),
            Edge::Right => area.right = work.right.min(screen.right - inset),
        }
        (area.right - area.left > 200 && area.bottom - area.top > 200).then_some(Desk { mon, full, area, gap, scale })
    }
    fn aspect(&self) -> f32 {
        (self.area.right - self.area.left) as f32 / (self.area.bottom - self.area.top) as f32
    }
}

/// What decides whether a window can be tiled.
#[derive(Clone, Copy, Debug, Default)]
struct Facts {
    visible: bool,
    minimised: bool,
    maximised: bool,
    cloaked: bool,
    style: u32,
    ex: u32,
    owned: bool,
    ours: bool,
    titled: bool,
    here: bool,
    covers_monitor: bool,
    hung: bool,
}

impl Facts {
    fn tileable(&self) -> bool {
        let ex = |f: WINDOW_EX_STYLE| self.ex & f.0 != 0;
        let main = !self.owned || ex(WS_EX_APPWINDOW);
        let aux = ex(WS_EX_TOOLWINDOW) || ex(WS_EX_TOPMOST) || ex(WS_EX_TRANSPARENT) || (ex(WS_EX_NOACTIVATE) && !ex(WS_EX_APPWINDOW));
        let resizable = self.style & WS_THICKFRAME.0 != 0 && self.style & WS_CHILD.0 == 0;
        self.shown() && !self.ours && self.titled && !self.hung && resizable && main && !aux && !self.fullscreen()
    }
    fn shown(&self) -> bool {
        self.visible && !self.minimised && !self.cloaked && self.here
    }
    fn fullscreen(&self) -> bool {
        self.covers_monitor && !self.maximised
    }
}

fn hw(h: isize) -> HWND {
    HWND(h as _)
}
fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}
/// (window rect, drawn rect)
fn bounds(h: HWND) -> Option<(RECT, RECT)> {
    let (mut full, mut seen) = (RECT::default(), RECT::default());
    unsafe {
        GetWindowRect(h, &mut full).ok()?;
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut seen as *mut _ as _, size_of::<RECT>() as u32).is_err() {
            seen = full;
        }
    }
    Some((full, seen))
}
fn facts(h: HWND, d: &Desk) -> Facts {
    unsafe {
        let mut cloak = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as _, 4);
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        Facts {
            visible: IsWindowVisible(h).as_bool(),
            minimised: IsIconic(h).as_bool(),
            maximised: IsZoomed(h).as_bool(),
            cloaked: cloak != 0,
            style: GetWindowLongPtrW(h, GWL_STYLE) as u32,
            ex: GetWindowLongPtrW(h, GWL_EXSTYLE) as u32,
            owned: GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()),
            ours: pid_of(h) == GetCurrentProcessId(),
            titled: GetWindowTextLengthW(h) > 0,
            here: MonitorFromWindow(h, MONITOR_DEFAULTTONULL) == d.mon,
            covers_monitor: covers(&r, &d.full),
            hung: IsHungAppWindow(h).as_bool(),
        }
    }
}

/// Top-level windows, topmost first.
fn all_windows() -> Vec<HWND> {
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        unsafe { (*(lp.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize)) };
    v
}

fn integrity(process: HANDLE) -> Option<u32> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let (mut buf, mut n) = ([0u64; 16], 0);
        let ok = GetTokenInformation(token, TokenIntegrityLevel, Some(buf.as_mut_ptr() as _), size_of_val(&buf) as u32, &mut n);
        let _ = CloseHandle(token);
        ok.ok()?;
        let sid = (*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid;
        let count = *GetSidSubAuthorityCount(sid) as u32;
        (count > 0).then(|| *GetSidSubAuthority(sid, count - 1))
    }
}
fn with_process<T>(pid: u32, f: impl FnOnce(HANDLE) -> Option<T>) -> Option<T> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let out = f(p);
        let _ = CloseHandle(p);
        out
    }
}
/// Windows of processes above our integrity level cannot be moved.
fn reachable(pid: u32) -> bool {
    let mine = integrity(unsafe { GetCurrentProcess() }).unwrap_or(0);
    with_process(pid, integrity).is_some_and(|l| l <= mine)
}
fn exe_of(pid: u32) -> Option<String> {
    with_process(pid, |p| {
        let (mut b, mut n) = ([0u16; 1024], 1024);
        unsafe { QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()? };
        let path = String::from_utf16_lossy(&b[..n as usize]);
        Some(path.rsplit('\\').next().unwrap_or(&path).to_lowercase())
    })
}
fn title_of(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

const POS: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);

/// Moves windows so that what is drawn fills `RECT`; `raise` also brings them forward, last one
/// on top. Returns the windows that refuse to be moved.
fn place(moves: &[(isize, RECT)], raise: bool, d: &Desk) -> Vec<isize> {
    let mut refused = vec![];
    let mut todo = vec![];
    let flags = if raise { POS } else { POS | SWP_NOZORDER };
    let after = raise.then_some(HWND_TOP);
    unsafe {
        for &(id, want) in moves {
            let h = hw(id);
            if IsHungAppWindow(h).as_bool() {
                continue;
            }
            let odd = || IsZoomed(h).as_bool() || IsIconic(h).as_bool();
            // Twice, because a minimised window may come back maximised.
            for _ in 0..2 {
                if odd() {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }
            }
            if odd() {
                refused.push(id);
                continue;
            }
            let Some((full, seen)) = bounds(h) else { continue };
            let to = grow(&want, borders(&full, &seen, d.scale));
            if raise || to != full {
                todo.push((id, want, to));
            }
        }
        let batch = || -> windows::core::Result<()> {
            let mut b = BeginDeferWindowPos(todo.len() as i32)?;
            for (id, _, r) in &todo {
                // On failure the batch is gone and must not be ended.
                b = DeferWindowPos(b, hw(*id), after, r.left, r.top, r.right - r.left, r.bottom - r.top, flags)?;
            }
            EndDeferWindowPos(b)
        };
        let alone = todo.is_empty() || batch().is_err();
        for (id, want, to) in &todo {
            let h = hw(*id);
            let Some((full, seen)) = bounds(h) else { continue };
            if !alone && near(&seen, want, 1) {
                continue;
            }
            let to = if alone { *to } else { grow(want, borders(&full, &seen, d.scale)) };
            if let Err(e) = SetWindowPos(h, after, to.left, to.top, to.right - to.left, to.bottom - to.top, flags) {
                if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                    refused.push(*id);
                }
                continue;
            }
            // A window with a minimum size may stick out of the work area; pull it back in.
            let Some((full, seen)) = bounds(h) else { continue };
            let (dx, dy) = (pull(seen.left, seen.right, d.area.left, d.area.right), pull(seen.top, seen.bottom, d.area.top, d.area.bottom));
            if (dx, dy) != (0, 0) && covers(&seen, want) {
                let _ = SetWindowPos(h, None, full.left + dx, full.top + dy, 0, 0, POS | SWP_NOZORDER | SWP_NOSIZE);
            }
        }
    }
    refused
}
/// Shift that brings [a, b] inside [lo, hi], keeping the start visible if it is too long.
fn pull(a: i32, b: i32, lo: i32, hi: i32) -> i32 {
    (hi - b).min(0).max(lo - a)
}

// ---- saved arrangements ----

const FILE: &str = "layouts.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    arrangements: Vec<Arrangement>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Arrangement {
    name: String,
    /// Topmost first.
    windows: Vec<Spot>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Spot {
    exe: String,
    title: String,
    /// x, y, w, h as fractions of the work area.
    at: [f32; 4],
    maximised: bool,
}

impl Book {
    fn find(&self, name: &str) -> Option<usize> {
        self.arrangements.iter().position(|a| a.name.to_lowercase() == name.to_lowercase())
    }
    fn put(&mut self, a: Arrangement) {
        match self.find(&a.name) {
            Some(i) => self.arrangements[i] = a,
            None => self.arrangements.push(a),
        }
    }
}

/// 0..1, from shared letter pairs.
fn alike(a: &str, b: &str) -> f32 {
    let pairs = |s: &str| {
        let c: Vec<char> = s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        c.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>()
    };
    if a.trim().to_lowercase() == b.trim().to_lowercase() {
        return 1.0;
    }
    let (x, mut y) = (pairs(a), pairs(b));
    let total = x.len() + y.len();
    if total == 0 {
        return 0.0;
    }
    let same = x.iter().filter(|p| y.iter().position(|q| q == *p).map(|i| y.swap_remove(i)).is_some()).count();
    2.0 * same as f32 / total as f32
}

/// The open window (exe, title) for each saved spot: same program, most similar title first.
fn find_windows(spots: &[Spot], open: &[(String, String)]) -> Vec<Option<usize>> {
    let mut pairs: Vec<(f32, usize, usize)> = vec![];
    for (i, s) in spots.iter().enumerate() {
        for (j, o) in open.iter().enumerate().filter(|(_, o)| o.0.eq_ignore_ascii_case(&s.exe)) {
            pairs.push((alike(&s.title, &o.1), i, j));
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![None; spots.len()];
    let mut used = HashSet::new();
    for (_, i, j) in pairs {
        if out[i].is_none() && used.insert(j) {
            out[i] = Some(j);
        }
    }
    out
}

// ---- engine ----

const WM_CMD: u32 = WM_APP + 1;
const WM_EVENT: u32 = WM_APP + 2;
const DEBOUNCE_MS: u32 = 140;
/// Catches what the hooks do not report: a window un-maximised, a changed work area.
const AUDIT_MS: u32 = 3000;

thread_local! {
    static EVENTS: RefCell<Vec<(u32, isize)>> = const { RefCell::new(vec![]) };
    static TILED: RefCell<Vec<isize>> = const { RefCell::new(vec![]) };
}

/// Runs on the service thread, possibly inside another window call, so it only takes notes.
unsafe extern "system" fn on_event(_: HWINEVENTHOOK, ev: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
        return;
    }
    let ours = TILED.with_borrow(|t| t.contains(&(h.0 as isize)));
    let wanted = match ev {
        EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED => unsafe { !ours && GetAncestor(h, GA_ROOT) == h && GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0 },
        EVENT_OBJECT_HIDE | EVENT_OBJECT_DESTROY | EVENT_OBJECT_CLOAKED | EVENT_SYSTEM_MINIMIZESTART => ours,
        EVENT_SYSTEM_MINIMIZEEND | EVENT_SYSTEM_MOVESIZESTART | EVENT_SYSTEM_MOVESIZEEND => true,
        _ => false,
    };
    if wanted {
        let first = EVENTS.with_borrow_mut(|e| {
            e.push((ev, h.0 as isize));
            e.len() == 1
        });
        if first {
            unsafe {
                let _ = PostThreadMessageW(GetCurrentThreadId(), WM_EVENT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Where a window was before it was first arranged.
struct Origin {
    pid: u32,
    rect: RECT,
    placement: WINDOWPLACEMENT,
}

#[derive(Default)]
struct Engine {
    active: Option<Preset>,
    /// Arranged windows, by cell.
    slots: Vec<(isize, Rect)>,
    main: Option<isize>,
    /// Arranged windows the user has maximised since; they keep their cell.
    zoomed: HashSet<isize>,
    origins: HashMap<isize, Origin>,
    refused: HashSet<isize>,
    /// Cached `reachable` by process.
    reach: HashMap<u32, bool>,
    area: RECT,
    hooks: Vec<HWINEVENTHOOK>,
    debounce: usize,
    audit: usize,
    /// Window being dragged and its rect at the start.
    drag: Option<(isize, RECT)>,
    /// Window just dropped here from another monitor, and where (fractions).
    guest: Option<(isize, Rect)>,
    book: Book,
    shown: Option<Layouts>,
}

impl Engine {
    fn reachable(&mut self, h: HWND) -> bool {
        let pid = pid_of(h);
        *self.reach.entry(pid).or_insert_with(|| reachable(pid))
    }
    /// Windows that can be tiled, topmost first.
    fn windows(&mut self, d: &Desk) -> Vec<isize> {
        all_windows().into_iter().filter(|h| facts(*h, d).tileable() && !self.refused.contains(&(h.0 as isize)) && self.reachable(*h)).map(|h| h.0 as isize).collect()
    }
    /// Arranged windows still on screen, and tileable ones that are not arranged yet.
    fn members(&mut self, d: &Desk) -> (Vec<isize>, Vec<isize>) {
        let old: Vec<isize> = self.slots.iter().map(|s| s.0).filter(|h| facts(hw(*h), d).shown() && !self.refused.contains(h)).collect();
        let new = self.windows(d).into_iter().filter(|h| !old.contains(h)).collect();
        (old, new)
    }

    fn command(&mut self, c: LayoutCmd) {
        match c {
            LayoutCmd::Set(Some(p)) => {
                self.active = Some(p);
                self.slots.clear();
                self.zoomed.clear();
                self.main = None;
                self.reach.clear();
                self.watch(true);
                self.arrange();
            }
            LayoutCmd::Set(None) => {
                self.stop();
                self.put_back();
            }
            LayoutCmd::Save(name) => self.save(name.trim()),
            LayoutCmd::Restore(name) => {
                self.stop();
                self.origins.clear();
                self.restore(&name);
            }
            LayoutCmd::Delete(name) => {
                if let Some(i) = self.book.find(&name) {
                    self.book.arrangements.remove(i);
                    config::save_json(FILE, &self.book);
                }
            }
            LayoutCmd::Count => return self.report(),
        }
        // The UI may have guessed ahead, so report even if nothing changed here.
        self.shown = None;
        self.report();
    }

    fn report(&mut self) {
        let cells = |a: &Arrangement| a.windows.iter().map(|w| rect(w.at[0], w.at[1], w.at[2], w.at[3])).collect();
        let count = if self.active.is_some() { self.slots.len() } else { Desk::current().map_or(0, |d| self.windows(&d).len()) };
        let now = Layouts {
            active: self.active,
            saved: self.book.arrangements.iter().map(|a| a.name.clone()).collect(),
            shapes: self.book.arrangements.iter().map(cells).collect(),
            count,
        };
        if self.shown.as_ref() != Some(&now) {
            self.shown = Some(now.clone());
            bus::post(move |s| s.layouts = now);
        }
    }

    fn watch(&mut self, on: bool) {
        unsafe {
            if on && self.hooks.is_empty() {
                for (a, b) in [
                    (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
                    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
                    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
                ] {
                    let h = SetWinEventHook(a, b, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                    if !h.is_invalid() {
                        self.hooks.push(h);
                    }
                }
                self.audit = SetTimer(None, self.audit, AUDIT_MS, None);
            } else if !on {
                for h in self.hooks.drain(..) {
                    let _ = UnhookWinEvent(h);
                }
                for t in [std::mem::take(&mut self.audit), std::mem::take(&mut self.debounce)] {
                    if t != 0 {
                        let _ = KillTimer(None, t);
                    }
                }
                EVENTS.with_borrow_mut(|e| e.clear());
                TILED.with_borrow_mut(|t| t.clear());
            }
        }
    }
    fn stop(&mut self) {
        self.watch(false);
        self.active = None;
        self.slots.clear();
        self.zoomed.clear();
        self.refused.clear();
        (self.main, self.drag, self.guest) = (None, None, None);
    }
    fn soon(&mut self) {
        self.debounce = unsafe { SetTimer(None, self.debounce, DEBOUNCE_MS, None) };
    }

    fn event(&mut self, ev: u32, h: isize) {
        match ev {
            EVENT_SYSTEM_MOVESIZESTART => self.drag = bounds(hw(h)).map(|b| (h, b.0)),
            EVENT_SYSTEM_MOVESIZEEND => {
                let start = self.drag.take().filter(|d| d.0 == h).map(|d| d.1);
                self.dropped(h, start);
                self.soon();
            }
            _ => self.soon(),
        }
    }
    fn timer(&mut self, id: usize) {
        if id == self.debounce {
            unsafe {
                let _ = KillTimer(None, id);
            }
            self.debounce = 0;
            // The end of the drag, or the audit, picks it up again.
            if !self.dragging() {
                self.arrange();
                self.report();
            }
        } else if id == self.audit && !self.dragging() {
            let Some(d) = Desk::current() else { return };
            let (old, new) = self.members(&d);
            let back = self.zoomed.iter().any(|h| old.contains(h) && !unsafe { IsZoomed(hw(*h)) }.as_bool());
            if back || !new.is_empty() || old.len() != self.slots.len() || d.area != self.area {
                self.arrange();
                self.report();
            }
        }
    }
    fn dragging(&mut self) -> bool {
        let Some((h, _)) = self.drag else { return false };
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let busy = unsafe {
            let t = GetWindowThreadProcessId(hw(h), None);
            t != 0 && GetGUIThreadInfo(t, &mut g).is_ok() && g.flags.0 & GUI_INMOVESIZE.0 != 0
        };
        if !busy {
            self.drag = None;
        }
        busy
    }

    /// A drag ended: swap with the window whose cell the pointer is in, or take a cell if the
    /// window came from another monitor.
    fn dropped(&mut self, h: isize, start: Option<RECT>) {
        let (Some(d), Some((full, seen))) = (Desk::current(), bounds(hw(h))) else { return };
        if unsafe { MonitorFromWindow(hw(h), MONITOR_DEFAULTTONULL) } != d.mon {
            // Moved away on purpose, so switching off should not fetch it.
            self.origins.remove(&h);
            return;
        }
        if unsafe { IsZoomed(hw(h)) }.as_bool() || start.is_some_and(|s| was_resize(&s, &full)) {
            return;
        }
        let dot = |x, y| RECT { left: x, top: y, right: x, bottom: y };
        let mut p = POINT::default();
        let inside = unsafe { GetCursorPos(&mut p) }.is_ok() && covers(&seen, &dot(p.x, p.y));
        if !inside {
            p = POINT { x: (seen.left + seen.right) / 2, y: (seen.top + seen.bottom) / 2 };
        }
        let f = to_frac(&dot(p.x, p.y), &d.area);
        match self.slots.iter().position(|s| s.0 == h) {
            Some(i) => self.swap(i, f.x, f.y),
            None => self.guest = Some((h, f)),
        }
    }
    /// Exchanges the cells of window `i` and whichever window has the cell at (x, y).
    fn swap(&mut self, i: usize, x: f32, y: f32) {
        let Some(j) = self.slots.iter().position(|s| s.1.contains(x, y)).filter(|j| *j != i) else { return };
        let (a, b) = (self.slots[i], self.slots[j]);
        (self.slots[i], self.slots[j]) = ((b.0, a.1), (a.0, b.1));
        self.main = match self.main {
            m if m == Some(a.0) => Some(b.0),
            m if m == Some(b.0) => Some(a.0),
            m => m,
        };
    }

    fn arrange(&mut self) {
        let (Some(p), Some(d)) = (self.active, Desk::current()) else { return };
        self.origins.retain(|h, o| pid_of(hw(*h)) == o.pid);
        self.refused.retain(|h| unsafe { IsWindow(Some(hw(*h))) }.as_bool());
        self.area = d.area;
        let guest = self.guest.take();
        // Again without the windows that turned out to refuse.
        for _ in 0..3 {
            let (old, new) = self.members(&d);
            let ids: Vec<isize> = old.iter().chain(&new).copied().collect();
            let cells = p.cells(ids.len(), d.aspect());
            if p.has_main() && !self.main.is_some_and(|m| ids.contains(&m)) {
                self.main = all_windows().into_iter().map(|h| h.0 as isize).find(|h| ids.contains(h));
            }
            let wishes: Vec<(Rect, u8)> = ids
                .iter()
                .map(|h| {
                    if let Some((_, at)) = guest.filter(|g| g.0 == *h) {
                        (cells.iter().find(|c| c.contains(at.x, at.y)).copied().unwrap_or(at), 0)
                    } else if p.has_main() && self.main == Some(*h) {
                        (cells[0], 1)
                    } else if let Some(s) = self.slots.iter().find(|s| s.0 == *h) {
                        (s.1, 2)
                    } else {
                        (bounds(hw(*h)).map_or(Rect::default(), |b| to_frac(&b.1, &d.area)), 3)
                    }
                })
                .collect();
            let order = assign(&cells, &wishes);
            let (mut slots, mut moves) = (vec![], vec![]);
            self.zoomed.clear();
            for (c, w) in cells.iter().zip(order) {
                let Some(&h) = ids.get(w) else { continue };
                slots.push((h, *c));
                let f = facts(hw(h), &d);
                if f.maximised && old.contains(&h) {
                    self.zoomed.insert(h);
                } else if !f.fullscreen() {
                    self.remember(h);
                    moves.push((h, to_px(c, &d.area, d.gap)));
                }
            }
            if p.has_main() {
                self.main = slots.first().map(|s| s.0);
            }
            self.slots = slots;
            TILED.with_borrow_mut(|t| *t = ids);
            let refused = place(&moves, false, &d);
            if refused.is_empty() {
                break;
            }
            self.refused.extend(refused);
        }
    }

    fn remember(&mut self, h: isize) {
        if self.origins.contains_key(&h) {
            return;
        }
        let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if let Some((rect, _)) = bounds(hw(h))
            && unsafe { GetWindowPlacement(hw(h), &mut placement) }.is_ok()
        {
            self.origins.insert(h, Origin { pid: pid_of(hw(h)), rect, placement });
        }
    }

    /// Everything back to where it was before the first preset.
    fn put_back(&mut self) {
        let mut origins = std::mem::take(&mut self.origins);
        if origins.is_empty() {
            return;
        }
        let front = unsafe { GetForegroundWindow() };
        // Bottom first, so windows that maximise again end up in their old order.
        for h in all_windows().into_iter().rev() {
            let Some(o) = origins.remove(&(h.0 as isize)) else { continue };
            unsafe {
                if pid_of(h) != o.pid || IsHungAppWindow(h).as_bool() {
                    continue;
                }
                let maximised = o.placement.showCmd == SW_SHOWMAXIMIZED.0 as u32;
                if IsIconic(h).as_bool() {
                    let flags = if maximised { WPF_RESTORETOMAXIMIZED } else { WINDOWPLACEMENT_FLAGS(0) };
                    let _ = SetWindowPlacement(h, &WINDOWPLACEMENT { showCmd: SW_SHOWMINNOACTIVE.0 as u32, flags, ..o.placement });
                } else if maximised {
                    let _ = SetWindowPlacement(h, &o.placement);
                } else {
                    if IsZoomed(h).as_bool() {
                        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    }
                    let r = o.rect;
                    let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, POS | SWP_NOZORDER);
                }
            }
        }
        refocus(front);
    }

    fn save(&mut self, name: &str) {
        let Some(d) = Desk::current() else { return };
        if name.is_empty() {
            return;
        }
        let mut windows = vec![];
        for id in self.windows(&d) {
            let h = hw(id);
            let (Some((_, seen)), Some(exe)) = (bounds(h), exe_of(pid_of(h))) else { continue };
            let maximised = unsafe { IsZoomed(h) }.as_bool();
            let f = if maximised { rect(0.0, 0.0, 1.0, 1.0) } else { to_frac(&seen, &d.area) };
            windows.push(Spot { exe, title: title_of(h), at: [f.x, f.y, f.w, f.h], maximised });
        }
        if !windows.is_empty() {
            self.book.put(Arrangement { name: name.into(), windows });
            config::save_json(FILE, &self.book);
        }
    }

    fn restore(&mut self, name: &str) {
        let (Some(d), Some(i)) = (Desk::current(), self.book.find(name)) else { return };
        let spots = self.book.arrangements[i].windows.clone();
        // Also windows that are minimised or on another monitor.
        let open: Vec<HWND> = all_windows().into_iter().filter(|h| Facts { minimised: false, here: true, ..facts(*h, &d) }.tileable() && self.reachable(*h)).collect();
        let names: Vec<(String, String)> = open.iter().map(|h| (exe_of(pid_of(*h)).unwrap_or_default(), title_of(*h))).collect();
        let found = find_windows(&spots, &names);
        let (w, h) = ((d.area.right - d.area.left) as f32, (d.area.bottom - d.area.top) as f32);
        let front = unsafe { GetForegroundWindow() };
        // Bottom first, so the saved stacking order comes back.
        for (s, j) in spots.iter().zip(&found).rev() {
            let Some(win) = j.map(|j| open[j]) else { continue };
            let [x, y, sw, sh] = s.at;
            let (x, y) = (d.area.left + (x * w).round() as i32, d.area.top + (y * h).round() as i32);
            let to = RECT { left: x, top: y, right: x + (sw * w).round() as i32, bottom: y + (sh * h).round() as i32 };
            unsafe {
                if !s.maximised {
                    place(&[(win.0 as isize, to)], true, &d);
                } else if !IsHungAppWindow(win).as_bool() {
                    // Maximising happens on whichever monitor holds the window.
                    if MonitorFromWindow(win, MONITOR_DEFAULTTONULL) != d.mon {
                        place(&[(win.0 as isize, d.area)], true, &d);
                    }
                    let _ = ShowWindow(win, SW_SHOWMAXIMIZED);
                }
            }
        }
        refocus(front);
    }
}

/// Maximising activates; give the focus back.
fn refocus(front: HWND) {
    unsafe {
        if !front.is_invalid() && GetForegroundWindow() != front && IsWindow(Some(front)).as_bool() {
            let _ = SetForegroundWindow(front);
        }
    }
}

pub fn start() {
    let rx = CMD.open();
    super::spawn("layouts", move || {
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let mut m = MSG::default();
        let me = unsafe {
            // Creates the message queue before anyone posts to it.
            let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
            GetCurrentThreadId()
        };
        let q = queue.clone();
        super::spawn("layouts-cmd", move || {
            while let Ok(c) = rx.recv() {
                q.lock().unwrap_or_else(|e| e.into_inner()).push_back(c);
                unsafe {
                    let _ = PostThreadMessageW(me, WM_CMD, WPARAM(0), LPARAM(0));
                }
            }
        });
        let mut e = Engine { book: config::load_json(FILE), ..Default::default() };
        e.report();
        while unsafe { GetMessageW(&mut m, None, 0, 0) }.0 > 0 {
            match m.message {
                WM_CMD => loop {
                    let c = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    let Some(c) = c else { break };
                    e.command(c);
                },
                WM_EVENT => {
                    for (ev, h) in EVENTS.with_borrow_mut(std::mem::take) {
                        if e.active.is_some() {
                            e.event(ev, h);
                        }
                    }
                }
                WM_TIMER if e.active.is_some() => e.timer(m.wParam.0),
                _ => unsafe {
                    DispatchMessageW(&m);
                },
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASPECTS: [f32; 8] = [16.0 / 9.0, 16.0 / 10.0, 4.0 / 3.0, 1.0, 21.0 / 9.0, 32.0 / 9.0, 9.0 / 16.0, 10.0 / 16.0];

    fn overlap(a: &Rect, b: &Rect) -> f32 {
        let i = a.intersect(b);
        i.w * i.h
    }

    #[test]
    fn cells_cover_without_overlap() {
        for p in Preset::ALL {
            assert!(p.cells(0, 1.78).is_empty());
            for a in ASPECTS {
                for n in 1..=30 {
                    let c = p.cells(n, a);
                    assert_eq!(c.len(), n, "{p:?} {n} {a}");
                    let area: f32 = c.iter().map(|r| r.w * r.h).sum();
                    assert!((area - 1.0).abs() < 1e-3, "{p:?} {n} {a}: area {area}");
                    for (i, r) in c.iter().enumerate() {
                        assert!(r.x >= -1e-5 && r.y >= -1e-5 && r.right() <= 1.0 + 1e-5 && r.bottom() <= 1.0 + 1e-5, "{p:?} {n} {a}: {r:?}");
                        assert!(c[i + 1..].iter().all(|q| overlap(r, q) < 1e-5), "{p:?} {n} {a}: overlap at {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn cells_stay_usable() {
        // In units of the short side: 0.33 is 356 px on a 1080p screen, 0.16 is 173 px.
        for p in Preset::ALL {
            for a in ASPECTS.into_iter().filter(|a| *a != 1.0) {
                let (w, h) = if a >= 1.0 { (a, 1.0) } else { (1.0, 1.0 / a) };
                for n in 1..=12 {
                    for r in p.cells(n, a) {
                        let (cw, ch) = (r.w * w, r.h * h);
                        let (mw, mh) = if n <= 4 { (0.33, 0.29) } else { (0.24, 0.16) };
                        assert!(cw >= mw - 1e-3 && ch >= mh - 1e-3, "{p:?} n={n} a={a:.2}: {cw:.2} x {ch:.2}");
                    }
                }
            }
        }
    }

    #[test]
    fn preset_shapes() {
        let wide = 16.0 / 9.0;
        assert_eq!(Preset::Halves.cells(2, wide), vec![rect(0.0, 0.0, 0.5, 1.0), rect(0.5, 0.0, 0.5, 1.0)]);
        assert_eq!(Preset::Halves.cells(2, 0.5625), vec![rect(0.0, 0.0, 1.0, 0.5), rect(0.0, 0.5, 1.0, 0.5)]);
        assert_eq!(Preset::Columns.cells(3, wide).iter().filter(|c| c.h == 1.0).count(), 3);
        assert_eq!(Preset::Columns.cells(8, 32.0 / 9.0).iter().filter(|c| c.h == 1.0).count(), 8);
        assert_eq!(Preset::Grid.cells(4, wide)[3], rect(0.5, 0.5, 0.5, 0.5));
        for a in ASPECTS {
            for n in 3..=12 {
                let c = Preset::Centered.cells(n, a)[0];
                assert!((c.cx() - 0.5).abs() < 1e-5 && (c.cy() - 0.5).abs() < 1e-5);
                let m = Preset::MainStack.cells(n, a);
                assert!(m[1..].iter().all(|r| r.w * r.h <= m[0].w * m[0].h));
            }
        }
        // Halves of an ultrawide are full screens themselves, so they split side by side.
        assert!(Preset::Halves.cells(4, 32.0 / 9.0).iter().all(|c| c.h == 1.0));
        assert!(Preset::Halves.cells(4, wide).iter().all(|c| c.h == 0.5));
    }

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn pixels_keep_the_gap() {
        for (w, h, scale) in [(1920, 1080, 1.0), (2560, 1440, 1.25), (5120, 1440, 1.5), (1080, 1920, 1.0)] {
            let full = r(-w, 0, 0, h);
            let work = r(-w, (52.0 * scale) as i32, 0, h);
            let d = Desk::new(HMONITOR::default(), full, work, full, scale, &Config::default()).unwrap();
            for p in Preset::ALL {
                for n in 1..=12 {
                    let px: Vec<RECT> = p.cells(n, d.aspect()).iter().map(|c| to_px(c, &d.area, d.gap)).collect();
                    for (i, a) in px.iter().enumerate() {
                        assert!(covers(&d.area, a), "{p:?} {n}: {a:?} outside {:?}", d.area);
                        for b in &px[i + 1..] {
                            let (dx, dy) = ((b.left - a.right).max(a.left - b.right), (b.top - a.bottom).max(a.top - b.bottom));
                            assert!(dx.max(dy) >= d.gap - 1, "{p:?} {n}: {a:?} {b:?}");
                        }
                    }
                    let right = px.iter().map(|q| q.right).max().unwrap();
                    let bottom = px.iter().map(|q| q.bottom).max().unwrap();
                    assert_eq!((right, bottom), (d.area.right, d.area.bottom));
                }
            }
        }
    }

    #[test]
    fn desk_leaves_room_for_the_bar() {
        let full = r(0, 0, 1920, 1080);
        let screen = r(0, 0, 1920, 1040); // Windows taskbar at the bottom.
        for (edge, reserved, expected) in [
            (Edge::Top, r(0, 52, 1920, 1040), r(8, 52, 1912, 1032)),
            (Edge::Bottom, r(0, 0, 1920, 988), r(8, 8, 1912, 988)),
            (Edge::Left, r(70, 0, 1920, 1040), r(70, 8, 1912, 1032)),
            (Edge::Right, r(0, 0, 1850, 1040), r(8, 8, 1850, 1032)),
        ] {
            let cfg = Config { edge, ..Default::default() };
            for work in [screen, reserved] {
                let d = Desk::new(HMONITOR::default(), full, work, screen, 1.0, &cfg).unwrap();
                assert_eq!(d.area, expected, "{edge:?}, {work:?}");
            }
        }
        let tiny = r(0, 0, 100, 100);
        assert!(Desk::new(HMONITOR::default(), full, tiny, tiny, 1.0, &Config::default()).is_none());
    }

    #[test]
    fn desk_respects_the_taskbar_and_ui_scale_on_a_secondary_monitor() {
        let full = r(-1920, -240, 0, 840);
        let screen = r(-1880, -240, 0, 840);
        let cfg = Config { edge: Edge::Left, scale: 1.2, ..Default::default() };
        let d = Desk::new(HMONITOR::default(), full, screen, screen, 1.25, &cfg).unwrap();
        assert_eq!(d.area, r(-1777, -230, -10, 830));
    }

    #[test]
    fn borders_are_compensated() {
        let want = r(8, 52, 960, 1032);
        assert_eq!(grow(&want, borders(&r(93, 100, 807, 607), &r(100, 100, 800, 600), 1.0)), r(1, 52, 967, 1039));
        // Mid-animation bounds do not fit; use the standard border.
        assert_eq!(borders(&r(-8, -8, 1928, 1048), &r(300, 200, 900, 700), 1.0), [7, 0, 7, 7]);
        assert_eq!(borders(&r(0, 0, 500, 500), &r(0, 0, 500, 500), 1.0), [0; 4]);
    }

    #[test]
    fn oversized_windows_are_pulled_in() {
        assert_eq!(pull(100, 200, 0, 300), 0);
        assert_eq!(pull(250, 350, 0, 300), -50);
        assert_eq!(pull(-20, 80, 0, 300), 20);
        // Too long either way: the start wins.
        assert_eq!(pull(50, 450, 0, 300), -50);
    }

    #[test]
    fn windows_go_to_the_nearest_cell() {
        let c = Preset::Halves.cells(2, 1.78);
        let left = (rect(0.05, 0.1, 0.3, 0.3), 3);
        let right = (rect(0.6, 0.1, 0.3, 0.3), 3);
        assert_eq!(assign(&c, &[right, left]), vec![1, 0]);
        // Rank wins over distance.
        assert_eq!(assign(&c, &[(rect(0.55, 0.0, 0.1, 0.1), 0), (rect(0.9, 0.0, 0.1, 0.1), 3)]), vec![1, 0]);
        for p in Preset::ALL {
            for n in 1..=12 {
                let same: Vec<_> = p.cells(n, 1.78).iter().map(|r| (*r, 2)).collect();
                assert_eq!(assign(&p.cells(n, 1.78), &same), (0..n).collect::<Vec<_>>(), "{p:?} {n}");
                // One more window leaves nobody without a cell.
                let mut more = same.clone();
                more.push((rect(0.4, 0.4, 0.1, 0.1), 3));
                let mut got = assign(&p.cells(n + 1, 1.78), &more);
                got.sort();
                assert_eq!(got, (0..=n).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn dropping_on_a_cell_swaps() {
        let c = Preset::MainStack.cells(3, 1.78);
        let mut e = Engine { slots: c.iter().enumerate().map(|(i, c)| (i as isize + 1, *c)).collect(), main: Some(1), ..Default::default() };
        e.swap(1, 0.1, 0.5);
        assert_eq!(e.slots.iter().map(|s| s.0).collect::<Vec<_>>(), vec![2, 1, 3]);
        assert_eq!(e.slots.iter().map(|s| s.1).collect::<Vec<_>>(), c);
        assert_eq!(e.main, Some(2));
        // Onto itself, or outside every cell.
        e.swap(0, 0.1, 0.5);
        e.swap(0, 1.4, 0.5);
        assert_eq!(e.slots.iter().map(|s| s.0).collect::<Vec<_>>(), vec![2, 1, 3]);
    }

    #[test]
    fn resize_is_not_a_move() {
        let a = r(100, 100, 500, 500);
        assert!(was_resize(&a, &r(100, 100, 700, 500)));
        assert!(was_resize(&a, &r(40, 100, 500, 620)));
        assert!(!was_resize(&a, &r(300, 100, 700, 500)));
        assert!(!was_resize(&a, &r(960, 0, 1920, 1040)));
        assert!(!was_resize(&a, &a));
    }

    #[test]
    fn filter() {
        let ok = Facts { visible: true, titled: true, here: true, style: (WS_THICKFRAME | WS_CAPTION).0, ..Default::default() };
        assert!(ok.tileable());
        assert!(Facts { maximised: true, covers_monitor: true, ..ok }.tileable());
        assert!(Facts { owned: true, ex: WS_EX_APPWINDOW.0, ..ok }.tileable());
        let no = [
            Facts { visible: false, ..ok },
            Facts { minimised: true, ..ok },
            Facts { cloaked: true, ..ok },
            Facts { style: WS_CAPTION.0, ..ok },
            Facts { style: ok.style | WS_CHILD.0, ..ok },
            Facts { owned: true, ..ok },
            Facts { ours: true, ..ok },
            Facts { titled: false, ..ok },
            Facts { here: false, ..ok },
            Facts { covers_monitor: true, ..ok },
            Facts { hung: true, ..ok },
            Facts { ex: WS_EX_TOOLWINDOW.0, ..ok },
            Facts { ex: WS_EX_TOPMOST.0, ..ok },
            Facts { ex: WS_EX_NOACTIVATE.0, ..ok },
        ];
        for f in no {
            assert!(!f.tileable(), "{f:?}");
        }
    }

    #[test]
    fn saved_windows_are_found_again() {
        assert_eq!(alike("Inbox - Mail", "inbox - mail"), 1.0);
        assert!(alike("notes.txt - Editor", "notes.txt * - Editor") > 0.8);
        assert!(alike("notes.txt - Editor", "Weather") < 0.3);
        assert_eq!(alike("", "abc"), 0.0);
        let s = |exe: &str, title: &str| Spot { exe: exe.into(), title: title.into(), ..Default::default() };
        let o = |exe: &str, title: &str| (exe.to_string(), title.to_string());
        let spots = [s("code.exe", "main.rs - topbar"), s("code.exe", "index.ts - site"), s("chat.exe", "General"), s("gone.exe", "x")];
        let open = [o("chat.exe", "Friends"), o("Code.exe", "app.ts - site"), o("code.exe", "lib.rs - topbar"), o("other.exe", "General")];
        assert_eq!(find_windows(&spots, &open), vec![Some(2), Some(1), Some(0), None]);
    }

    #[test]
    fn book_round_trip() {
        let mut b = Book::default();
        b.put(Arrangement { name: "Work".into(), windows: vec![Spot { exe: "a.exe".into(), title: "A".into(), at: [0.0, 0.0, 0.5, 1.0], maximised: false }] });
        b.put(Arrangement { name: "work".into(), windows: vec![] });
        assert_eq!((b.arrangements.len(), b.find("WORK")), (1, Some(0)));
        let j = serde_json::to_string(&b).unwrap();
        assert_eq!(serde_json::from_str::<Book>(&j).unwrap(), b);
        assert_eq!(serde_json::from_str::<Book>("{}").unwrap(), Book::default());
    }

    /// Reads the live desktop without touching it; prints counts only.
    #[test]
    #[ignore]
    fn live_counts() {
        unsafe {
            use windows::Win32::UI::HiDpi::*;
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let d = Desk::current().expect("monitor");
        println!("monitor {:?} area {:?} gap {} scale {}", d.full, d.area, d.gap, d.scale);
        let t = std::time::Instant::now();
        let all = all_windows();
        let f: Vec<Facts> = all.iter().map(|h| facts(*h, &d)).collect();
        let took = t.elapsed();
        let n = |p: &dyn Fn(&Facts) -> bool| f.iter().filter(|x| p(x)).count();
        println!(
            "top-level {} visible {} cloaked {} minimised {} maximised {} here {} tileable {} ({took:?})",
            all.len(),
            n(&|x| x.visible),
            n(&|x| x.visible && x.cloaked),
            n(&|x| x.visible && x.minimised),
            n(&|x| x.visible && x.maximised),
            n(&|x| x.shown()),
            n(&|x| x.tileable())
        );
        let mut e = Engine::default();
        let t = std::time::Instant::now();
        let w = e.windows(&d);
        let took = t.elapsed();
        let above = all.iter().zip(&f).filter(|(h, f)| f.visible && !reachable(pid_of(**h))).count();
        println!("arrangeable {} above our level {above} ({took:?})", w.len());
        let b: Vec<[i32; 4]> = w.iter().filter_map(|h| bounds(hw(*h))).map(|(a, b)| borders(&a, &b, d.scale)).collect();
        println!("borders {b:?}");
        println!("exe names {} titles {}", w.iter().filter(|h| exe_of(pid_of(hw(**h))).is_some()).count(), w.iter().filter(|h| !title_of(hw(**h)).is_empty()).count());
        assert!(w.len() <= all.len());
    }

    /// The service thread answers with a count; run with TOPBAR_HOME set to an empty folder.
    #[test]
    #[ignore]
    fn live_report() {
        let rx = bus::init();
        let t = std::time::Instant::now();
        start();
        CMD.send(LayoutCmd::Count);
        let mut s = crate::state::State::empty(Default::default());
        rx.recv_timeout(std::time::Duration::from_secs(5)).expect("no report")(&mut s);
        println!("windows {} saved {} active {} after {:?}", s.layouts.count, s.layouts.saved.len(), s.layouts.active.is_some(), t.elapsed());
        // Asking again changes nothing, so nothing is posted.
        CMD.send(LayoutCmd::Count);
        assert!(s.layouts.active.is_none());
    }
}
