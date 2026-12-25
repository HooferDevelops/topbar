//! Hiding the Windows taskbar, and always putting it back.
//!
//! Hiding switches the taskbar to auto-hide, which frees its strip of screen, and then hides its
//! windows. The user's own setting is written to disk first and only removed once it is back in
//! place, so neither a crash nor an Explorer restart can lose it.
use crate::config;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, w};

const MAIN: PCWSTR = w!("Shell_TrayWnd");
const SECOND: PCWSTR = w!("Shell_SecondaryTrayWnd");
const FILE: &str = "taskbar.json";

static HIDING: AtomicBool = AtomicBool::new(false);
/// Held while the taskbar is being changed.
static BUSY: Mutex<()> = Mutex::new(());
/// Thread that keeps the taskbar hidden; 0 until it can take messages.
static KEEPER: AtomicU32 = AtomicU32::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);

/// Applies `Config::hide_taskbar`. Called at start, when the setting changes and when Explorer restarts.
pub fn apply(hide: bool) {
    HIDING.store(hide, Ordering::SeqCst);
    if hide {
        if !STARTED.swap(true, Ordering::SeqCst) {
            let _ = std::thread::Builder::new().name("taskbar".into()).spawn(keep_hidden);
        }
        let t = KEEPER.load(Ordering::SeqCst);
        if t != 0 {
            let _ = unsafe { PostThreadMessageW(t, WM_APP, WPARAM(0), LPARAM(0)) };
        }
    } else if Desktop.load().is_some() {
        // Explorer may take its time to answer.
        let _ = std::thread::Builder::new().name("taskbar-back".into()).spawn(|| {
            let _busy = lock();
            if !HIDING.load(Ordering::SeqCst) {
                put_back(&Desktop);
            }
        });
    }
}

/// Shows the taskbar again.
pub fn restore() {
    HIDING.store(false, Ordering::SeqCst);
    let _busy = lock();
    for _ in 0..4 {
        if put_back(&Desktop) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `topbar --watchdog PID`: waits for the bar to exit, however it does, then restores the taskbar.
pub fn watchdog(pid: u32) -> Result<()> {
    if pid == 0 {
        bail!("--watchdog needs a process id");
    }
    super::wait_exit(pid);
    // A restarted bar takes over within a moment, and brings its own watchdog.
    for _ in 0..12 {
        if Desktop.load().is_none() || bar_running() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(125));
    }
    // Explorer may be restarting as well.
    for _ in 0..600 {
        if bar_running() || put_back(&Desktop) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}
fn bar_running() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\TopbarSingleInstance")) }.map(|h| unsafe { CloseHandle(h) }).is_ok()
}

// ---- what to do ----

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    /// The user's ABS_* flags.
    state: u32,
}

/// The parts of Windows this needs, so that the logic can be tested without them.
trait Shell {
    /// Taskbar windows on all monitors; empty while Explorer is not running.
    fn bars(&self) -> Vec<isize>;
    fn visible(&self, bar: isize) -> bool;
    fn show(&self, bar: isize, on: bool);
    fn state(&self) -> u32;
    fn set_state(&self, state: u32);
    fn load(&self) -> Option<Saved>;
    fn save(&self, s: Option<Saved>);
}

/// False if nothing was hidden.
fn put_away(sh: &impl Shell) -> bool {
    let bars = sh.bars();
    if bars.is_empty() {
        return false;
    }
    let state = sh.state();
    if sh.load().is_none() {
        sh.save(Some(Saved { state }));
        if sh.load().is_none() {
            return false;
        }
    }
    if state & ABS_AUTOHIDE == 0 {
        sh.set_state(state | ABS_AUTOHIDE);
    }
    for b in bars {
        if sh.visible(b) {
            sh.show(b, false);
        }
    }
    true
}

/// True once everything is as the user had it. Safe to call at any time and any number of times.
fn put_back(sh: &impl Shell) -> bool {
    let bars = sh.bars();
    let saved = sh.load();
    if bars.is_empty() {
        return saved.is_none();
    }
    // Only this flag is changed here, and not every Windows version reports the other one.
    let differs = |s: Saved| (sh.state() ^ s.state) & ABS_AUTOHIDE != 0;
    if let Some(s) = saved
        && differs(s)
    {
        sh.set_state(s.state);
    }
    for b in bars {
        if !sh.visible(b) {
            sh.show(b, true);
        }
    }
    if let Some(s) = saved {
        if differs(s) {
            return false;
        }
        sh.save(None);
    }
    true
}

// ---- Windows ----

struct Desktop;

fn appbar(msg: u32, state: u32) -> usize {
    let bar = Desktop.bars().first().copied().unwrap_or_default();
    let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: HWND(bar as _), lParam: LPARAM(state as isize), ..Default::default() };
    unsafe { SHAppBarMessage(msg, &mut d) }
}

fn owner(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}
/// Other programs create windows of the same class to receive tray icons.
fn is_explorer(h: HWND) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, owner(h)) else { return false };
        let mut b = [0u16; 512];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        ok && String::from_utf16_lossy(&b[..n as usize]).to_lowercase().ends_with("\\explorer.exe")
    }
}

impl Shell for Desktop {
    fn bars(&self) -> Vec<isize> {
        let all = |class| {
            let mut v: Vec<HWND> = vec![];
            while let Ok(h) = unsafe { FindWindowExW(None, v.last().copied(), class, None) } {
                if h.is_invalid() || v.contains(&h) {
                    break;
                }
                v.push(h);
            }
            v.retain(|h| is_explorer(*h));
            v
        };
        let main = all(MAIN);
        // Without the main one the others are left-overs of an Explorer that just went away.
        if main.is_empty() {
            return vec![];
        }
        main.into_iter().chain(all(SECOND)).map(|h| h.0 as isize).collect()
    }
    fn visible(&self, bar: isize) -> bool {
        unsafe { IsWindowVisible(HWND(bar as _)) }.as_bool()
    }
    fn show(&self, bar: isize, on: bool) {
        // Asynchronous, so that a busy Explorer cannot hold the bar up.
        let _ = unsafe { ShowWindowAsync(HWND(bar as _), if on { SW_SHOWNA } else { SW_HIDE }) };
    }
    fn state(&self) -> u32 {
        appbar(ABM_GETSTATE, 0) as u32 & (ABS_AUTOHIDE | ABS_ALWAYSONTOP)
    }
    fn set_state(&self, state: u32) {
        appbar(ABM_SETSTATE, state);
    }
    fn load(&self) -> Option<Saved> {
        config::load_json(FILE)
    }
    fn save(&self, s: Option<Saved>) {
        match s {
            Some(s) => config::save_json(FILE, &s),
            None => {
                let _ = std::fs::remove_file(config::dir().join(FILE));
            }
        }
    }
}

/// Starts the watchdog unless it runs. Without one the taskbar is left alone.
fn guarded(dog: &mut Option<Child>) -> bool {
    if dog.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
        return true;
    }
    let start = |flags: u32| {
        let exe = std::env::current_exe()?;
        let mut c = Command::new(exe);
        c.args(["--watchdog", &std::process::id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c.creation_flags(flags).spawn()
    };
    // Outside the job of whatever started the bar, if that is allowed, so it is not killed along with it.
    match start(CREATE_NO_WINDOW.0 | CREATE_BREAKAWAY_FROM_JOB.0).or_else(|_| start(CREATE_NO_WINDOW.0)) {
        Ok(c) => *dog = Some(c),
        Err(e) => {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| crate::log!("taskbar: no watchdog, not hiding: {e}"));
            *dog = None;
        }
    }
    dog.is_some()
}

/// Windows brings the taskbar back on several occasions, such as the Start menu opening or a
/// monitor being plugged in.
unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || !HIDING.load(Ordering::SeqCst) {
        return;
    }
    let mut b = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    if matches!(String::from_utf16_lossy(&b[..n.min(b.len())]).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        let _busy = lock();
        // Not when the bar is just giving the taskbar back, and never without a record of the setting.
        if HIDING.load(Ordering::SeqCst) && Desktop.load().is_some() {
            Desktop.show(h.0 as isize, false);
        }
    }
}

fn keep_hidden() {
    let mut dog = None;
    let mut hook: (u32, HWINEVENTHOOK) = Default::default();
    let mut m = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        KEEPER.store(GetCurrentThreadId(), Ordering::SeqCst);
        SetTimer(None, 0, 5000, None);
        loop {
            if HIDING.load(Ordering::SeqCst) && guarded(&mut dog) {
                let _busy = lock();
                if HIDING.load(Ordering::SeqCst) {
                    put_away(&Desktop);
                }
                let pid = Desktop.bars().first().map_or(0, |h| owner(HWND(*h as _)));
                if pid != hook.0 {
                    if !hook.1.is_invalid() {
                        let _ = UnhookWinEvent(hook.1);
                    }
                    let h =
                        if pid == 0 { HWINEVENTHOOK::default() } else { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), pid, 0, WINEVENT_OUTOFCONTEXT) };
                    hook = (pid, h);
                }
            }
            // Until the timer or `apply` asks for another look. Events are handled inside.
            loop {
                if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                    return;
                }
                if m.message == WM_TIMER || m.message == WM_APP {
                    break;
                }
                DispatchMessageW(&m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Fake {
        bars: RefCell<Vec<(isize, bool)>>,
        state: Cell<u32>,
        saved: Cell<Option<Saved>>,
        /// The disk refuses writes.
        broken: bool,
        changes: Cell<u32>,
    }
    impl Shell for Fake {
        fn bars(&self) -> Vec<isize> {
            self.bars.borrow().iter().map(|b| b.0).collect()
        }
        fn visible(&self, bar: isize) -> bool {
            self.bars.borrow().iter().any(|b| *b == (bar, true))
        }
        fn show(&self, bar: isize, on: bool) {
            self.changes.set(self.changes.get() + 1);
            self.bars.borrow_mut().iter_mut().filter(|b| b.0 == bar).for_each(|b| b.1 = on);
        }
        fn state(&self) -> u32 {
            self.state.get()
        }
        fn set_state(&self, s: u32) {
            self.changes.set(self.changes.get() + 1);
            self.state.set(s);
        }
        fn load(&self) -> Option<Saved> {
            self.saved.get()
        }
        fn save(&self, s: Option<Saved>) {
            if !self.broken {
                self.saved.set(s);
            }
        }
    }
    fn desktop(state: u32) -> Fake {
        Fake { bars: RefCell::new(vec![(1, true), (2, true)]), state: Cell::new(state), ..Default::default() }
    }
    fn all_shown(f: &Fake) -> bool {
        f.bars.borrow().iter().all(|b| b.1)
    }

    #[test]
    fn hides_and_restores_the_users_setting() {
        for original in [0, ABS_ALWAYSONTOP, ABS_AUTOHIDE, ABS_AUTOHIDE | ABS_ALWAYSONTOP] {
            let f = desktop(original);
            assert!(put_away(&f));
            assert!(f.bars.borrow().iter().all(|b| !b.1));
            assert_ne!(f.state.get() & ABS_AUTOHIDE, 0);
            // Again after a crash or an Explorer restart: the record must not be overwritten.
            assert!(put_away(&f));
            assert_eq!(f.saved.get(), Some(Saved { state: original }));
            assert!(put_back(&f));
            assert!(all_shown(&f));
            assert_eq!((f.state.get(), f.saved.get()), (original, None));
            let n = f.changes.get();
            assert!(put_back(&f));
            assert_eq!(f.changes.get(), n, "a second restore changes nothing");
        }
    }

    #[test]
    fn nothing_changes_without_a_record() {
        let f = Fake { broken: true, ..desktop(0) };
        assert!(!put_away(&f));
        assert!(all_shown(&f));
        assert_eq!(f.changes.get(), 0);
    }

    #[test]
    fn record_survives_until_explorer_is_back() {
        let f = desktop(ABS_ALWAYSONTOP);
        put_away(&f);
        let bars = f.bars.take();
        assert!(!put_back(&f));
        assert!(f.saved.get().is_some());
        f.bars.replace(bars);
        assert!(put_back(&f));
        assert_eq!((f.state.get(), f.saved.get()), (ABS_ALWAYSONTOP, None));
    }

    #[test]
    fn missing_taskbar_is_shown_even_without_a_record() {
        let f = desktop(0);
        f.show(1, false);
        assert!(put_back(&f) && all_shown(&f));
    }

    /// Reads the real state, changes nothing: `cargo test live_taskbar -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_taskbar() {
        let b = Desktop.bars();
        println!("taskbars {}, visible {}, state {:#x}, another bar running {}", b.len(), b.iter().filter(|b| Desktop.visible(**b)).count(), Desktop.state(), bar_running());
    }
}
