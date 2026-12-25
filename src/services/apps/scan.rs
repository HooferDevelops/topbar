//! Follows top-level windows and turns them into the app list.
use super::shell::{self, Ident, Known, Resolver, Source};
use super::{AppItem, Win};
use crate::gfx::Image;
use crate::{bus, config};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{s, w};

/// What the command thread needs to know about the list on screen.
#[derive(Default)]
pub struct Model {
    pub groups: Vec<Group>,
    /// Window the user is in; stays put while the bar itself has the focus.
    pub focused: isize,
    /// Most recently used first.
    pub recent: Vec<isize>,
    /// Order of apps that are not pinned, by group id.
    pub order: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: String,
    pub known: Known,
    /// The entry of `config.launcher.pinned` behind this group.
    pub pin: Option<String>,
    pub windows: Vec<isize>,
    pub framed: bool,
}

pub static MODEL: Mutex<Option<Model>> = Mutex::new(None);
/// Runs `f` on the shared model.
pub fn model<R>(f: impl FnOnce(&mut Model) -> R) -> R {
    let mut m = MODEL.lock().unwrap_or_else(|e| e.into_inner());
    f(m.get_or_insert_default())
}

static HOOK: AtomicIsize = AtomicIsize::new(0);
const WM_RESCAN: u32 = WM_APP + 1;
const WM_ICONS: u32 = WM_APP + 2;
const T_SCAN: usize = 1;
const T_TITLES: usize = 2;
const T_SLOW: usize = 3;
const T_FLASH: usize = 4;
const T_LATE: usize = 5;

fn notify(msg: u32) {
    let h = HOOK.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}
/// Asks for a fresh look at pins and windows.
pub fn rescan() {
    notify(WM_RESCAN);
}

// ---- which windows count ----

pub fn owner_pid(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}
fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    let ok = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as _, 4) }.is_ok();
    ok && v != 0
}

/// Styles that decide whether a window gets a taskbar button.
#[derive(Clone, Copy, Default)]
struct Traits {
    visible: bool,
    owned: bool,
    app: bool,
    tool: bool,
    no_activate: bool,
    /// The app removed its button through ITaskbarList.
    removed: bool,
}
fn wanted(t: Traits) -> bool {
    t.visible && !t.tool && !t.removed && (t.app || !t.owned && !t.no_activate)
}

/// Shell surfaces that look like ordinary windows.
const SHELL_CLASSES: [&str; 14] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "TaskListThumbnailWnd",
    "TopLevelWindowForOverflowXamlIsland",
    "NotifyIconOverflowWindow",
    "Shell_InputSwitchTopLevelWindow",
    "ForegroundStaging",
    "EdgeUiInputTopWndClass",
    "ApplicationManager_DesktopShellWindow",
];

fn on_taskbar(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let t = Traits {
            visible: true,
            owned: GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()),
            app: ex & WS_EX_APPWINDOW.0 != 0,
            tool: ex & WS_EX_TOOLWINDOW.0 != 0,
            no_activate: ex & WS_EX_NOACTIVATE.0 != 0,
            removed: !GetPropW(h, w!("ITaskList_Deleted")).is_invalid(),
        };
        wanted(t) && !cloaked(h) && owner_pid(h) != GetCurrentProcessId() && !SHELL_CLASSES.contains(&shell::class_name(h).as_str())
    }
}

/// Windows replaces a hung window with a stand-in; this finds the original.
fn behind_ghost(h: HWND) -> HWND {
    if shell::class_name(h) != "Ghost" {
        return h;
    }
    type F = unsafe extern "system" fn(HWND) -> HWND;
    unsafe {
        let f = GetModuleHandleW(w!("user32.dll")).ok().and_then(|m| GetProcAddress(m, s!("HungWindowFromGhostWindow")));
        let real = f.map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, F>(f)(h)).unwrap_or_default();
        if real.is_invalid() { h } else { real }
    }
}

fn top_windows() -> Vec<HWND> {
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        unsafe { (*(lp.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(&mut v as *mut _ as isize)) };
    v.retain(|h| on_taskbar(*h));
    v
}

/// An app's window reaches into this part of the screen.
pub fn windows_over(area: &RECT) -> bool {
    struct Check<'a> {
        area: &'a RECT,
        found: bool,
    }
    unsafe extern "system" fn visit(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let check = unsafe { &mut *(lp.0 as *mut Check<'_>) };
        if !on_taskbar(h) || unsafe { IsIconic(h) }.as_bool() {
            return true.into();
        }
        // Without the invisible borders.
        let mut r = RECT::default();
        unsafe {
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32).is_err() && GetWindowRect(h, &mut r).is_err() {
                return true.into();
            }
        }
        let area = check.area;
        check.found = r.left < area.right && area.left < r.right && r.top < area.bottom && area.top < r.bottom;
        (!check.found).into()
    }
    let mut check = Check { area, found: false };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut check as *mut _ as isize)) };
    check.found
}

// ---- grouping ----

/// Comparable form of an app id or path.
fn key(id: &str) -> String {
    let k = shell::expand(id).replace('/', "\\").to_lowercase();
    if k.ends_with("\\explorer.exe") && k.matches('\\').count() == 2 { "microsoft.windows.explorer".into() } else { k }
}

#[derive(Clone, Debug, Default)]
struct Keys {
    aumid: String,
    exe: String,
    explicit: bool,
}
impl Keys {
    fn new(aumid: &str, exe: &str, explicit: bool) -> Keys {
        Keys { aumid: key(aumid), exe: key(exe), explicit }
    }
    fn of_pin(k: &Known) -> Keys {
        let own = !k.aumid.is_empty() && !k.aumid.starts_with('{') && !k.aumid.starts_with("Microsoft.AutoGenerated");
        Keys::new(&k.aumid, &k.exe, own)
    }
    /// How well a window with keys `w` fits a pin with these keys: 0 not, 1 same program, 2 same app.
    fn claims(&self, w: &Keys) -> u8 {
        let same = |a: &str, b: &str| !a.is_empty() && a == b;
        if same(&self.aumid, &w.aumid) || same(&self.exe, &w.aumid) || (w.aumid.is_empty() && same(&self.aumid, &w.exe)) {
            2
        } else if same(&self.exe, &w.exe) && !(self.explicit && w.explicit) {
            1
        } else {
            0
        }
    }
    fn main(&self) -> &str {
        if self.aumid.is_empty() { &self.exe } else { &self.aumid }
    }
}

struct Pin {
    entry: String,
    known: Known,
    keys: Keys,
}

/// Index of the pin a window belongs to.
fn pin_for(pins: &[Pin], w: &Keys) -> Option<usize> {
    let best = pins.iter().map(|p| p.keys.claims(w)).max().filter(|b| *b > 0)?;
    pins.iter().position(|p| p.keys.claims(w) == best)
}

struct Tracked {
    pid: u32,
    ident: Ident,
    keys: Keys,
    seen: Instant,
    /// Position in opening order.
    seq: u64,
    title: String,
    minimized: bool,
}

struct Tracker {
    hook: HWND,
    resolver: Resolver,
    windows: HashMap<isize, Tracked>,
    seq: u64,
    pins: Vec<Pin>,
    pin_entries: Vec<String>,
    pins_at: Instant,
    known: HashMap<String, Known>,
    icons: HashMap<String, Option<Image>>,
    asked: HashSet<String>,
    ask: Sender<(String, Source, Option<isize>)>,
    flashing: HashSet<isize>,
    last: Vec<AppItem>,
}

static ICONS: Mutex<Vec<(String, Option<Image>)>> = Mutex::new(vec![]);

/// Loads icons one after another so that a slow one never holds up the window list.
fn icon_thread() -> Sender<(String, Source, Option<isize>)> {
    let (tx, rx) = std::sync::mpsc::channel::<(String, Source, Option<isize>)>();
    shell::sta("apps-icons", move || {
        for (id, src, window) in rx {
            let i = shell::icon(&src, window);
            ICONS.lock().unwrap_or_else(|e| e.into_inner()).push((id, i));
            notify(WM_ICONS);
        }
    });
    tx
}

impl Tracker {
    fn new(hook: HWND) -> Tracker {
        Tracker {
            hook,
            resolver: Resolver::new(),
            windows: HashMap::new(),
            seq: 0,
            pins: vec![],
            pin_entries: vec![],
            pins_at: Instant::now(),
            known: HashMap::new(),
            icons: HashMap::new(),
            asked: HashSet::new(),
            ask: icon_thread(),
            flashing: HashSet::new(),
            last: vec![],
        }
    }

    fn load_pins(&mut self) {
        let want = &config::get().launcher.pinned;
        // Entries that could not be found are tried again now and then: drives come and go.
        let missing = self.pins.len() < self.pin_entries.len() && self.pins_at.elapsed() > Duration::from_secs(60);
        if *want == self.pin_entries && !missing {
            return;
        }
        self.pins_at = Instant::now();
        let mut old = std::mem::take(&mut self.pins);
        for e in want {
            let known = old.iter().position(|p| p.entry == *e).map(|i| old.swap_remove(i));
            let pin = known.or_else(|| {
                let known = shell::known_pin(&self.resolver, e)?;
                Some(Pin { entry: e.clone(), keys: Keys::of_pin(&known), known })
            });
            if let Some(p) = pin
                && !self.pins.iter().any(|q| q.keys.main() == p.keys.main())
            {
                self.pins.push(p);
            }
        }
        self.pin_entries = want.clone();
    }

    /// Looks at every window again and publishes what changed.
    fn scan(&mut self) {
        self.load_pins();
        let found = top_windows();
        let mut fresh: Vec<(HWND, u32)> = vec![];
        let mut alive = HashSet::new();
        // EnumWindows goes from top to bottom, so the reverse is closest to opening order.
        for h in found.into_iter().rev() {
            let id = h.0 as isize;
            alive.insert(id);
            let pid = owner_pid(h);
            match self.windows.get_mut(&id) {
                Some(t) if t.pid == pid => {
                    t.minimized = unsafe { IsIconic(h) }.as_bool();
                    t.title = shell::title(h);
                    // Apps may set their id shortly after showing the window.
                    if t.seen.elapsed() < Duration::from_secs(6) {
                        t.ident = self.resolver.ident(behind_ghost(h));
                        t.keys = Keys::new(&t.ident.aumid, &t.ident.exe, t.ident.explicit);
                    }
                }
                _ => fresh.push((h, pid)),
            }
        }
        self.windows.retain(|h, _| alive.contains(h));
        self.flashing.retain(|h| alive.contains(h));
        if self.last.is_empty() {
            fresh.sort_by_key(|(h, _)| shell::started(*h));
        }
        let new = !fresh.is_empty();
        for (h, pid) in fresh {
            let ident = self.resolver.ident(behind_ghost(h));
            let keys = Keys::new(&ident.aumid, &ident.exe, ident.explicit);
            self.seq += 1;
            let t = Tracked { pid, ident, keys, seen: Instant::now(), seq: self.seq, title: shell::title(h), minimized: unsafe { IsIconic(h) }.as_bool() };
            self.windows.insert(h.0 as isize, t);
        }
        if new {
            unsafe { SetTimer(Some(self.hook), T_LATE, 1500, None) };
        }
        self.track_focus();
        self.publish();
    }

    /// Follows the foreground window. The bar's own windows do not count.
    fn track_focus(&mut self) {
        let f = unsafe { GetForegroundWindow() };
        if !f.is_invalid() && owner_pid(f) == unsafe { GetCurrentProcessId() } {
            return;
        }
        let root = unsafe { GetAncestor(f, GA_ROOTOWNER) };
        let id = [root, f].map(|h| h.0 as isize).into_iter().find(|h| self.windows.contains_key(h)).unwrap_or(0);
        self.flashing.remove(&id);
        model(|m| {
            m.focused = id;
            if id != 0 {
                m.recent.retain(|h| *h != id);
                m.recent.insert(0, id);
            }
        });
    }

    fn titles(&mut self, changed: HashSet<isize>) {
        let mut any = false;
        for h in changed {
            if let Some(t) = self.windows.get_mut(&h) {
                let n = shell::title(HWND(h as _));
                any |= n != t.title;
                t.title = n;
            }
        }
        if any {
            self.publish();
        }
    }

    fn flash(&mut self, h: HWND, on: bool) {
        let root = unsafe { GetAncestor(h, GA_ROOTOWNER) };
        let Some(id) = [h, root].map(|h| h.0 as isize).into_iter().find(|h| self.windows.contains_key(h)) else { return };
        let changed = if on { model(|m| m.focused) != id && self.flashing.insert(id) } else { self.flashing.remove(&id) };
        if changed {
            self.publish();
        }
    }

    fn collect_icons(&mut self) {
        for (id, i) in ICONS.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            self.icons.insert(id, i);
        }
        self.publish();
    }

    fn groups(&mut self) -> Vec<Group> {
        let mut out: Vec<Group> = self
            .pins
            .iter()
            .map(|p| {
                let id = [&p.known.aumid, &p.known.exe, &p.entry].into_iter().find(|s| !s.is_empty()).unwrap().clone();
                Group { id, known: p.known.clone(), pin: Some(p.entry.clone()), windows: vec![], framed: false }
            })
            .collect();
        let mut wins: Vec<(&isize, &Tracked)> = self.windows.iter().collect();
        wins.sort_by_key(|w| w.1.seq);
        let mut rest: Vec<(String, Group)> = vec![];
        for (h, t) in wins {
            let g = if let Some(i) = pin_for(&self.pins, &t.keys) {
                &mut out[i]
            } else {
                let k = match t.keys.main() {
                    "" => format!("window {h}"),
                    k => k.to_string(),
                };
                let i = rest.iter().position(|r| r.0 == k).unwrap_or_else(|| {
                    let known = self.known.entry(k.clone()).or_insert_with(|| shell::known_window(HWND(*h as _), &t.ident)).clone();
                    let id = [&t.ident.aumid, &t.ident.exe, &k].into_iter().find(|s| !s.is_empty()).unwrap().clone();
                    rest.push((k, Group { id, known, pin: None, windows: vec![], framed: t.ident.framed }));
                    rest.len() - 1
                });
                &mut rest[i].1
            };
            g.framed |= t.ident.framed;
            g.windows.push(*h);
        }
        model(|m| {
            m.order.retain(|o| rest.iter().any(|r| r.1.id == *o));
            for (_, g) in &rest {
                if !m.order.contains(&g.id) {
                    m.order.push(g.id.clone());
                }
            }
            rest.sort_by_key(|r| m.order.iter().position(|o| *o == r.1.id));
        });
        out.extend(rest.into_iter().map(|r| r.1));
        out
    }

    fn publish(&mut self) {
        let groups = self.groups();
        let focused = model(|m| {
            m.groups = groups.clone();
            m.recent.retain(|h| self.windows.contains_key(h));
            m.focused
        });
        let items: Vec<AppItem> = groups
            .iter()
            .map(|g| {
                if !self.icons.contains_key(&g.id) && self.asked.insert(g.id.clone()) {
                    let _ = self.ask.send((g.id.clone(), g.known.source.clone(), g.windows.first().copied()));
                }
                let win = |h: &isize| self.windows.get(h).map(|t| Win { hwnd: *h, title: t.title.clone(), minimized: t.minimized, task: t.ident.task });
                AppItem {
                    id: g.id.clone(),
                    name: g.known.name.clone(),
                    exe: g.known.exe.clone(),
                    icon: self.icons.get(&g.id).cloned().flatten(),
                    pinned: g.pin.is_some(),
                    windows: g.windows.iter().filter_map(win).collect(),
                    focused: g.windows.iter().any(|h| *h == focused && self.windows.get(h).is_some_and(|t| !t.minimized)),
                    flashing: g.windows.iter().any(|h| self.flashing.contains(h)),
                    can_elevate: !g.framed && g.known.can_elevate,
                }
            })
            .collect();
        if items != self.last {
            self.last = items.clone();
            bus::post(move |s| s.apps.items = items);
        }
    }
}

// ---- event thread ----

#[derive(Default)]
struct Pending {
    scan: bool,
    slow: bool,
    focus: bool,
    icons: bool,
    titles: HashSet<isize>,
    titles_due: bool,
    flash: Vec<isize>,
    redraw: Vec<isize>,
    flash_check: bool,
    scan_armed: bool,
    titles_armed: bool,
}
thread_local! {
    static P: RefCell<Pending> = RefCell::default();
}

fn arm(id: usize, ms: u32) {
    unsafe { SetTimer(Some(HWND(HOOK.load(Ordering::Relaxed) as _)), id, ms, None) };
}
fn want_scan(p: &mut Pending) {
    if !std::mem::replace(&mut p.scan_armed, true) {
        arm(T_SCAN, 50);
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if h.is_invalid() || (object != OBJID_WINDOW.0 || child != 0) && event != EVENT_SYSTEM_FOREGROUND {
        return;
    }
    let top = || unsafe { GetAncestor(h, GA_PARENT) == GetDesktopWindow() };
    P.with_borrow_mut(|p| match event {
        EVENT_SYSTEM_FOREGROUND => p.focus = true,
        EVENT_OBJECT_NAMECHANGE => {
            if top() {
                p.titles.insert(h.0 as isize);
                if !std::mem::replace(&mut p.titles_armed, true) {
                    arm(T_TITLES, if super::WATCHING.load(Ordering::Relaxed) { 150 } else { 1000 });
                }
            }
        }
        // The parent of a destroyed window is already gone.
        EVENT_OBJECT_DESTROY => {
            if unsafe { !IsWindow(Some(h)).as_bool() || GetAncestor(h, GA_PARENT).is_invalid() } || top() {
                want_scan(p);
            }
        }
        _ => {
            if top() {
                want_scan(p);
            }
        }
    });
}

thread_local! {
    static SHELL_MSG: u32 = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
}

unsafe extern "system" fn hook_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    P.with_borrow_mut(|p| match m {
        WM_TIMER => match wp.0 {
            T_SCAN => {
                p.scan = true;
                p.scan_armed = false;
                let _ = unsafe { KillTimer(Some(h), T_SCAN) };
            }
            T_LATE => {
                p.scan = true;
                let _ = unsafe { KillTimer(Some(h), T_LATE) };
            }
            T_TITLES => {
                p.titles_due = true;
                p.titles_armed = false;
                let _ = unsafe { KillTimer(Some(h), T_TITLES) };
            }
            T_FLASH => {
                p.flash_check = true;
                let _ = unsafe { KillTimer(Some(h), T_FLASH) };
            }
            _ => p.slow = true,
        },
        WM_RESCAN => p.scan = true,
        WM_ICONS => p.icons = true,
        _ if m == SHELL_MSG.with(|m| *m) => match wp.0 as u32 {
            HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED => want_scan(p),
            c if c == HSHELL_REDRAW | HSHELL_HIGHBIT => p.flash.push(lp.0),
            HSHELL_REDRAW => p.redraw.push(lp.0),
            _ => {}
        },
        _ => {}
    });
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Body of the window-tracking thread; returns only if it cannot start.
pub fn run() {
    unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW { lpfnWndProc: Some(hook_proc), hInstance: inst.into(), lpszClassName: w!("TopbarApps"), ..Default::default() };
        RegisterClassW(&class);
        // Shell messages only reach real top-level windows, so this one exists but is never shown.
        let hook = match CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("TopbarApps"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None) {
            Ok(h) => h,
            Err(e) => return crate::log!("apps: {e}"),
        };
        HOOK.store(hook.0 as isize, Ordering::Release);
        let _ = RegisterShellHookWindow(hook);
        for (a, b) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            if SetWinEventHook(a, b, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS).is_invalid() {
                crate::log!("apps: no window events {a:#x}");
            }
        }
        SetTimer(Some(hook), T_SLOW, 10_000, None);

        super::pins::import();
        let mut t = Tracker::new(hook);
        t.scan();
        // Windows whose repaint might have ended their flashing.
        let mut calm: HashSet<isize> = HashSet::new();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
            // Handlers only leave notes; the work happens here, where nothing can re-enter it.
            let p = P.with_borrow_mut(|p| {
                let titles = if p.titles_due { std::mem::take(&mut p.titles) } else { HashSet::new() };
                let n = Pending { titles: std::mem::take(&mut p.titles), scan_armed: p.scan_armed, titles_armed: p.titles_armed, ..Default::default() };
                Pending { titles, ..std::mem::replace(p, n) }
            });
            for h in p.flash {
                calm.remove(&h);
                t.flash(HWND(h as _), true);
            }
            for h in p.redraw {
                // A repaint is either the dark half of a blink, a new title, or the app calling it off.
                if t.flashing.contains(&h) && t.windows.get(&h).is_some_and(|w| w.title == shell::title(HWND(h as _))) {
                    calm.insert(h);
                    arm(T_FLASH, 1600);
                }
            }
            if p.flash_check {
                for h in calm.drain() {
                    t.flash(HWND(h as _), false);
                }
            }
            if p.icons {
                t.collect_icons();
            }
            if p.scan || p.slow {
                t.scan();
            } else if p.focus {
                let f = GetForegroundWindow();
                let root = GetAncestor(f, GA_ROOTOWNER).0 as isize;
                if t.windows.contains_key(&root) || !on_taskbar(HWND(root as _)) {
                    t.track_focus();
                    t.publish();
                } else {
                    t.scan();
                }
            }
            t.titles(p.titles);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(aumid: &str, exe: &str) -> Pin {
        let known = Known { aumid: aumid.into(), exe: exe.into(), name: String::new(), source: Source::Apps(aumid.into()), can_elevate: true };
        Pin { entry: aumid.into(), keys: Keys::of_pin(&known), known }
    }

    #[test]
    fn windows_find_their_pin() {
        let chrome = r"C:\Apps\chrome.exe";
        let pins =
            [pin("Chrome", chrome), pin("", r"C:\Apps\tool.exe"), pin("Chrome._crx_abc", ""), pin("Vendor.App", r"C:\Apps\Update.exe"), pin("Microsoft.Windows.Explorer", "")];
        let at = |a: &str, e: &str, x| pin_for(&pins, &Keys::new(a, e, x));
        assert_eq!(at("Chrome", chrome, true), Some(0));
        assert_eq!(at("chrome._CRX_abc", chrome, true), Some(2));
        assert_eq!(at("Chrome._crx_other", chrome, true), None);
        assert_eq!(at("", chrome, false), Some(0));
        assert_eq!(at("", r"c:\apps\TOOL.exe", false), Some(1));
        assert_eq!(at(r"C:\Apps\tool.exe", r"C:\Apps\tool.exe", false), Some(1));
        assert_eq!(at("Tool.Own.Id", r"C:\Apps\tool.exe", true), Some(1));
        assert_eq!(at("Vendor.App", r"C:\Apps\app-2\App.exe", true), Some(3));
        assert_eq!(at("", r"C:\Windows\explorer.exe", false), Some(4));
        assert_eq!(at("", "", false), None);
    }

    #[test]
    fn button_rules() {
        let t = Traits { visible: true, ..Default::default() };
        assert!(wanted(t));
        assert!(!wanted(Traits { visible: false, ..t }));
        assert!(!wanted(Traits { owned: true, ..t }));
        assert!(wanted(Traits { owned: true, app: true, ..t }));
        assert!(!wanted(Traits { no_activate: true, ..t }));
        assert!(!wanted(Traits { tool: true, app: true, ..t }));
        assert!(!wanted(Traits { removed: true, ..t }));
    }

    /// Runs the whole service against the real desktop, read-only, and prints counts and timings:
    /// `cargo test live_apps -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_apps() {
        let home = std::env::temp_dir().join("topbar-test-apps");
        let _ = std::fs::remove_dir_all(&home);
        unsafe { std::env::set_var("TOPBAR_HOME", &home) };
        let rx = bus::init();
        let mut s = crate::state::State::empty(config::get());
        let t0 = Instant::now();
        super::super::start();
        let (mut n, mut first, mut icons) = (0, None, None);
        let cpu = || unsafe {
            use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
            let mut t = [FILETIME::default(); 4];
            let [a, b, k, u] = &mut t;
            let _ = GetProcessTimes(GetCurrentProcess(), a, b, k, u);
            (k.dwLowDateTime as u64 + u.dwLowDateTime as u64) / 10_000
        };
        let mut settled = None;
        while t0.elapsed() < Duration::from_secs(8) {
            if let Ok(f) = rx.recv_timeout(Duration::from_millis(100)) {
                f(&mut s);
                n += 1;
                if !s.apps.items.is_empty() {
                    first.get_or_insert(t0.elapsed());
                    if s.apps.items.iter().all(|a| a.icon.is_some()) {
                        icons.get_or_insert(t0.elapsed());
                    }
                }
            }
            if t0.elapsed() > Duration::from_secs(3) {
                settled.get_or_insert((cpu(), n));
            }
        }
        if let Some((c, m)) = settled {
            println!("settled: {} ms CPU and {} updates in 5 s", cpu() - c, n - m);
        }
        let a = &s.apps.items;
        println!("first list {first:?}, all icons {icons:?}, {n} updates in 8 s");
        println!(
            "apps {} pinned {} running {} windows {}",
            a.len(),
            a.iter().filter(|a| a.pinned).count(),
            a.iter().filter(|a| !a.windows.is_empty()).count(),
            a.iter().map(|a| a.windows.len()).sum::<usize>()
        );
        println!(
            "pins in config {}, focused {}, unnamed {}, untitled windows {}",
            s.cfg.launcher.pinned.len(),
            a.iter().filter(|a| a.focused).count(),
            a.iter().filter(|a| a.name.is_empty()).count(),
            a.iter().flat_map(|a| &a.windows).filter(|w| w.title.is_empty()).count()
        );
        println!("icon sizes {:?}", a.iter().filter_map(|a| a.icon.as_ref().map(|i| i.w)).collect::<Vec<_>>());
        let full = |i: &Image| i.px.chunks_exact(4).all(|p| p[3] == 255);
        println!("opaque icons {}", a.iter().filter(|a| a.icon.as_ref().is_some_and(full)).count());
        let ids: HashSet<_> = a.iter().map(|a| key(&a.id)).collect();
        let exes = a.iter().filter(|a| !a.exe.is_empty()).map(|a| a.exe.to_lowercase()).collect::<Vec<_>>();
        println!("distinct ids {}, distinct exes {} of {}", ids.len(), exes.iter().collect::<HashSet<_>>().len(), exes.len());

        let f = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) };
        println!("foreground class {:?}, gets a button {}", shell::class_name(f), on_taskbar(f));

        let r = Resolver::new();
        let w = top_windows();
        let t = Instant::now();
        let id: Vec<Ident> = w.iter().map(|h| r.ident(*h)).collect();
        println!(
            "identity of {} windows in {:?}; explicit {}, by path {}, framed {}, without exe {}",
            w.len(),
            t.elapsed(),
            id.iter().filter(|i| i.explicit).count(),
            id.iter().filter(|i| i.aumid.starts_with('{') || i.aumid.contains(":\\")).count(),
            id.iter().filter(|i| i.framed).count(),
            id.iter().filter(|i| i.exe.is_empty()).count()
        );
        let t = Instant::now();
        for _ in 0..20 {
            top_windows();
        }
        println!("window list in {:?}", t.elapsed() / 20);
        let _ = std::fs::remove_dir_all(&home);
    }
}
