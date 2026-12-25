//! The stand-in taskbar window. It runs on a thread of its own that does nothing slow: programs
//! wait for its answer, some without a time limit.
use super::core;
use super::table::Applied;
use super::wire::{self, Nid, Op};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, PCWSTR, PWSTR, w};

const CLASS: PCWSTR = w!("Shell_TrayWnd");
const TICK: usize = 1;
const FLUSH: usize = 2;
/// Longest wait for Explorer. The shell API gives up after 7 s.
const PATIENCE: u32 = 3000;

#[derive(Clone, Copy)]
struct Host {
    me: HWND,
    /// Explorer's window.
    real: HWND,
    class: PCWSTR,
    /// Checked now and then; the window goes away once it says no.
    keep: fn() -> bool,
    /// Programs are asked to add their icons. Off in tests: it reaches every program.
    announce: bool,
    announced: Option<Instant>,
    /// When the window was last known to be first, as a FILETIME.
    first_at: u64,
    /// Times it was put first since the last tick.
    raised: u32,
    done: bool,
}

thread_local! {
    static HOST: Cell<Option<Host>> = const { Cell::new(None) };
    /// Windows' own settings, read again when they are older than a minute.
    static SETTINGS: RefCell<Option<(Instant, Vec<Setting>)>> = const { RefCell::new(None) };
}

fn change(f: impl FnOnce(&mut Host)) {
    if let Some(mut h) = HOST.get() {
        f(&mut h);
        HOST.set(Some(h));
    }
}

fn wanted() -> bool {
    let c = crate::config::get();
    c.tray && c.left.iter().chain(&c.right).any(|id| id == "tray")
}

/// Keeps a stand-in up while the setting is on and Explorer is running.
pub fn run() {
    loop {
        if !wanted() {
            core().clear();
        } else if let Some(real) = explorer_taskbar() {
            if above(real) {
                crate::log!("tray: off while Topbar runs with more rights than Explorer");
                return;
            }
            session(CLASS, real, wanted, true);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Explorer's taskbar window. `FindWindow("Shell_TrayWnd")` can return the stand-in, so code
/// that wants the real one has to ask here.
pub fn explorer_taskbar() -> Option<HWND> {
    unsafe {
        let shell = pid_of(GetShellWindow());
        let mut h = None;
        loop {
            h = Some(FindWindowExW(None, h, CLASS, None).ok()?);
            if shell != 0 && pid_of(h?) == shell {
                return h;
            }
        }
    }
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

struct Process(HANDLE);
impl Process {
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Process> {
        if pid == 0 { None } else { unsafe { OpenProcess(access, false, pid) }.ok().map(Process) }
    }
    fn started(&self) -> u64 {
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        match unsafe { GetProcessTimes(self.0, a, b, c, d) } {
            Ok(()) => ticks(t[0]),
            Err(_) => 0,
        }
    }
    fn file_name(&self) -> String {
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        match unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n) } {
            Ok(()) => wire::file_name(&String::from_utf16_lossy(&b[..n as usize])),
            Err(_) => String::new(),
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn ticks(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}
fn now() -> u64 {
    ticks(unsafe { GetSystemTimeAsFileTime() })
}

fn elevated(process: HANDLE) -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
        let ok = GetTokenInformation(token, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
        let _ = CloseHandle(token);
        ok.is_ok() && e.TokenIsElevated != 0
    }
}
/// Elevated, and Explorer is not. Messages from ordinary programs would then be blocked, and
/// Explorer could not open the memory that app-bar messages share with the window's process.
fn above(real: HWND) -> bool {
    unsafe { elevated(GetCurrentProcess()) && !Process::open(pid_of(real), PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|p| elevated(p.0)) }
}

/// Runs a stand-in for `real` until Explorer exits or `keep` says no.
fn session(class: PCWSTR, real: HWND, keep: fn() -> bool, announce: bool) {
    unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return };
        // Fails if it exists from an earlier session, which is fine.
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: class, ..Default::default() });
        HOST.set(Some(Host { me: HWND::default(), real, class, keep, announce, announced: None, first_at: now(), raised: 0, done: false }));
        let explorer = Process::open(pid_of(real), PROCESS_SYNCHRONIZE);
        // Layered and never painted: invisible and click-through whatever happens to it.
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let Ok(me) = CreateWindowExW(style, class, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None) else {
            HOST.set(None);
            return;
        };
        change(|h| h.me = me);
        mirror(me, real);
        raise(me, real);

        let pid = pid_of(real);
        let hooks = [
            // The taskbar moves up whenever it is used,
            SetWinEventHook(EVENT_OBJECT_REORDER, EVENT_OBJECT_REORDER, None, Some(on_event), pid, 0, WINEVENT_OUTOFCONTEXT),
            // and comes back down when something else is.
            SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT),
        ];
        SetCoalescableTimer(Some(me), TICK, 2000, None, 500);
        if announce {
            super::core().table.items.retain(|e| IsWindow(Some(HWND(e.hwnd as _))).as_bool());
            change(|h| h.announced = Some(Instant::now()));
            invite(None);
        }

        let wait: Vec<HANDLE> = explorer.iter().map(|p| p.0).collect();
        while HOST.get().is_some_and(|h| !h.done) {
            let r = MsgWaitForMultipleObjectsEx((!wait.is_empty()).then_some(&wait[..]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            // A new Explorer must not find a taskbar already there, so leave at once.
            if r == WAIT_OBJECT_0 && !wait.is_empty() {
                break;
            }
            if r == WAIT_FAILED {
                std::thread::sleep(Duration::from_millis(100));
            }
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }

        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        for (name, _) in properties(me) {
            let _ = RemovePropW(me, PCWSTR(name.as_ptr()));
        }
        let _ = DestroyWindow(me);
        HOST.set(None);
    }
}

fn is_first(h: &Host) -> bool {
    unsafe { FindWindowW(h.class, None) }.is_ok_and(|f| f == h.me)
}

/// Puts the window first in z-order, over the taskbar's place on screen. It stays hidden.
fn raise(me: HWND, real: HWND) {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(real, &mut r);
        let f = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOREDRAW | SWP_NOSENDCHANGING;
        let _ = SetWindowPos(me, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, f);
        let _ = SetWindowPos(me, Some(HWND_TOP), 0, 0, 0, 0, f | SWP_NOMOVE | SWP_NOSIZE);
    }
}

/// Makes sure messages arrive here first.
fn check() {
    let Some(h) = HOST.get().filter(|h| !h.me.is_invalid()) else { return };
    if is_first(&h) {
        return change(|h| h.first_at = now());
    }
    // Something else may insist on being first, or the taskbar may be out of reach while the
    // Start menu is open. Do not fight over it.
    if h.raised >= 5 {
        return;
    }
    change(|h| h.raised += 1);
    raise(h.me, h.real);
    if is_first(&h) {
        change(|h| h.first_at = now());
        if h.announce {
            invite(Some(h.first_at));
        }
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let _ = catch_unwind(check);
}

/// Asks programs to add their icons, as Explorer does when it starts: all of them, or those that
/// were started after a point in time. Our own windows are left out, since the bar takes the
/// message for a restart of Explorer.
fn invite(since: Option<u64>) {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    unsafe {
        let m = RegisterWindowMessageW(w!("TaskbarCreated"));
        let mut all: Vec<HWND> = vec![];
        let _ = EnumWindows(Some(cb), LPARAM(&mut all as *mut _ as isize));
        let mut ask = HashMap::from([(0, false), (GetCurrentProcessId(), false)]);
        for h in all {
            let pid = pid_of(h);
            let yes = *ask.entry(pid).or_insert_with(|| since.is_none_or(|t| Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|p| p.started() >= t)));
            if yes {
                let _ = SendNotifyMessageW(h, m, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Properties programs look up on the taskbar window: the task list that receives progress
/// bars, and docked windows.
fn properties(h: HWND) -> Vec<(Vec<u16>, HANDLE)> {
    unsafe extern "system" fn cb(_: HWND, name: PCWSTR, v: HANDLE, l: usize) -> BOOL {
        // Small values are atoms, not strings.
        if name.0 as usize > 0xFFFF {
            unsafe { (*(l as *mut Vec<(Vec<u16>, HANDLE)>)).push((name.as_wide().iter().copied().chain([0]).collect(), v)) };
        }
        true.into()
    }
    let mut out: Vec<(Vec<u16>, HANDLE)> = vec![];
    unsafe { EnumPropsExW(h, Some(cb), LPARAM(&mut out as *mut _ as isize)) };
    out.retain(|(n, _)| {
        let n = String::from_utf16_lossy(n);
        ["TaskbandHWND", "LastAutoHideBarStuckMonitor", "WindowOnEdge:", "IsAutoHideEnabled", "TaskbarDPI_", "TaskbarMonitor"].iter().any(|p| n.starts_with(p))
    });
    out
}

/// Copies Explorer's properties onto our window.
fn mirror(me: HWND, real: HWND) {
    let (want, have) = (properties(real), properties(me));
    unsafe {
        for (n, _) in have.iter().filter(|(n, _)| want.iter().all(|w| w.0 != *n)) {
            let _ = RemovePropW(me, PCWSTR(n.as_ptr()));
        }
        for p in want.iter().filter(|p| !have.contains(p)) {
            let _ = SetPropW(me, PCWSTR(p.0.as_ptr()), Some(p.1));
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match catch_unwind(|| handle(h, m, wp, lp)) {
        Ok(Some(r)) => r,
        Ok(None) => unsafe { DefWindowProcW(h, m, wp, lp) },
        Err(_) => LRESULT(0),
    }
}

fn handle(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match m {
        WM_COPYDATA => return Some(LRESULT(copy_data(wp, lp))),
        WM_TIMER if wp.0 == TICK => tick(),
        WM_TIMER if wp.0 == FLUSH => {
            if !core().flush() {
                let _ = unsafe { KillTimer(Some(h), FLUSH) };
            }
        }
        // Commands for the taskbar. Broadcasts use registered messages, which start at 0xC000 and
        // reach Explorer by themselves.
        WM_COMMAND | WM_SYSCOMMAND | WM_HOTKEY | WM_USER..=0xBFFF => return Some(LRESULT(pass_on(m, wp, lp))),
        // On the real taskbar this opens the shut-down dialog.
        WM_CLOSE => {}
        // Some programs show "the taskbar" when they exit. Nothing is ever drawn, but stay hidden.
        WM_WINDOWPOSCHANGED if lp.0 != 0 && unsafe { (*(lp.0 as *const WINDOWPOS)).flags }.contains(SWP_SHOWWINDOW) => {
            let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

fn tick() {
    let Some(h) = HOST.get() else { return };
    if !(h.keep)() || !unsafe { IsWindow(Some(h.real)) }.as_bool() {
        return change(|h| h.done = true);
    }
    change(|h| h.raised = 0);
    check();
    mirror(h.me, h.real);
    core().sweep(|w, pid| pid_of(HWND(w as _)) == pid);
}

/// Sends a message to Explorer and waits for the answer. While waiting, this thread keeps
/// answering other programs. None if Explorer hangs.
fn forward(m: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
    let real = HOST.get()?.real;
    let mut answer = 0usize;
    let r = unsafe { SendMessageTimeoutW(real, m, wp, lp, SMTO_ABORTIFHUNG, PATIENCE, Some(&mut answer)) };
    (r.0 != 0).then_some(answer as isize)
}

fn pass_on(m: u32, wp: WPARAM, lp: LPARAM) -> isize {
    // Only a plain SendMessage waits for an answer.
    if unsafe { InSendMessageEx(None) } & (ISMEX_SEND | ISMEX_REPLIED) == ISMEX_SEND {
        return forward(m, wp, lp).unwrap_or(0);
    }
    if let Some(h) = HOST.get() {
        let _ = unsafe { PostMessageW(Some(h.real), m, wp, lp) };
    }
    0
}

/// Everything goes to Explorer as it came, whether or not it is understood here.
fn copy_data(wp: WPARAM, lp: LPARAM) -> isize {
    let Some(c) = (unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }) else { return 0 };
    let data: &[u8] = if c.lpData.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize) } };
    // A mistake on our side must not cost the sender Explorer's answer.
    let safe = |f: &mut dyn FnMut()| {
        let _ = catch_unwind(AssertUnwindSafe(f));
    };
    match c.dwData {
        wire::NOTIFY => {
            let (mut msg, mut own, mut again) = (None, false, false);
            safe(&mut || {
                msg = wire::notify(data);
                if let Some((op, n)) = &msg {
                    (own, again) = before(*op, n);
                }
            });
            if own {
                return 1;
            }
            let mut answer = forward(WM_COPYDATA, wp, lp);
            if again && answer == Some(0) {
                // Explorer still has the icon that we asked the program to add again.
                let mut copy = data.to_vec();
                copy[4..8].copy_from_slice(&wire::NIM_MODIFY.to_le_bytes());
                let c = COPYDATASTRUCT { lpData: copy.as_mut_ptr() as _, ..*c };
                answer = forward(WM_COPYDATA, wp, LPARAM(&c as *const _ as isize));
            }
            if let Some((op, n)) = &msg {
                safe(&mut || after(*op, n, answer == Some(1)));
            }
            answer.unwrap_or(0)
        }
        wire::QUERY => {
            let mut place = None;
            safe(&mut || place = wire::query(data).and_then(|q| core().table.place(&q, Instant::now())));
            match place {
                Some(p) => p as isize,
                None => forward(WM_COPYDATA, wp, lp).unwrap_or(0),
            }
        }
        _ => forward(WM_COPYDATA, wp, lp).unwrap_or(0),
    }
}

/// Returns (the message ends here, a refused add should be retried as a change).
fn before(op: Op, n: &Nid) -> (bool, bool) {
    let mut c = core();
    let at = c.table.find(n.hwnd, n.uid, n.guid);
    match op {
        // The program gives focus back to "the tray" after its menu. If the menu was opened from
        // the bar, Explorer's taskbar has nothing to do with it.
        Op::SetFocus => (at.is_some_and(|i| std::mem::take(&mut c.table.items[i].ours)), false),
        Op::Add => {
            let asked = HOST.get().and_then(|h| h.announced).is_some_and(|t| t.elapsed() < Duration::from_secs(20));
            (false, at.is_none() || asked)
        }
        _ => (false, false),
    }
}

fn after(op: Op, n: &Nid, accepted: bool) {
    let owner = || {
        let pid = pid_of(HWND(n.hwnd as _));
        let exe = if n.exe.is_empty() { Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).map(|p| p.file_name()).unwrap_or_default() } else { String::new() };
        (pid, exe)
    };
    let mut c = core();
    let Some(Applied { key, changed, new, icon }) = c.table.apply(op, n, accepted, owner) else { return };
    let mut wait = false;
    if let Some(i) = icon {
        wait = c.image(key, i);
    }
    let mut lost = None;
    if new && let Some(e) = c.table.get(key) {
        e.promoted = promoted(&e.id, n);
        if op == Op::Modify && n.callback.is_none() {
            lost = Some(e.hwnd);
        }
    }
    if changed || new || (icon.is_some() && !wait) {
        c.publish();
    }
    drop(c);
    unsafe {
        if let Some(h) = HOST.get().filter(|_| wait) {
            SetTimer(Some(h.me), FLUSH, super::FRAME.as_millis() as u32, None);
        }
        // It missed the invitation, and without the callback its icon cannot be clicked.
        if let Some(h) = lost.filter(|_| HOST.get().is_some_and(|h| h.announce)) {
            let _ = SendNotifyMessageW(HWND(h as _), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
        }
    }
}

/// Whether Windows' settings keep this icon in the taskbar and out of the overflow.
fn promoted(id: &str, n: &Nid) -> bool {
    let exe = id.split([':', '#']).next().unwrap_or_default();
    let guid = n.guid.map(|g: GUID| format!("{{{g:?}}}"));
    let hit = |s: &Setting| match (&guid, &s.guid) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => s.exe == exe && s.uid == n.uid,
        _ => false,
    };
    SETTINGS.with_borrow_mut(|c| {
        if c.as_ref().is_none_or(|c| c.0.elapsed().as_secs() > 60) {
            *c = Some((Instant::now(), settings()));
        }
        c.as_ref().is_some_and(|c| c.1.iter().any(hit))
    })
}

struct Setting {
    exe: String,
    uid: u32,
    guid: Option<String>,
}

/// Entries that are switched on in Settings > Taskbar > Other system tray icons.
fn settings() -> Vec<Setting> {
    let mut out = vec![];
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("Control Panel\\NotifyIconSettings"), None, KEY_READ, &mut root).is_err() {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut n = name.len() as u32;
            if RegEnumKeyExW(root, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                break;
            }
            let key = PCWSTR(name.as_ptr());
            let number = |v| {
                let (mut d, mut size) = (0u32, 4);
                RegGetValueW(root, key, v, RRF_RT_REG_DWORD, None, Some(&mut d as *mut _ as _), Some(&mut size)).is_ok().then_some(d)
            };
            let text = |v| {
                let mut b = [0u16; 1024];
                let mut size = size_of_val(&b) as u32;
                let ok = RegGetValueW(root, key, v, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut size)).is_ok();
                ok.then(|| String::from_utf16_lossy(&b[..(size as usize / 2).saturating_sub(1)]))
            };
            if number(w!("IsPromoted")) == Some(1) {
                out.push(Setting {
                    exe: wire::file_name(&text(w!("ExecutablePath")).unwrap_or_default()),
                    uid: number(w!("UID")).unwrap_or(0),
                    guid: text(w!("IconGuid")).filter(|g| !g.is_empty()),
                });
            }
        }
        let _ = RegCloseKey(root);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::wire::tests::Raw;
    use super::super::{Core, TrayIcon};
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
    use std::sync::mpsc;

    // A private class, so that nothing outside this test ever sees these windows.
    const TEST: PCWSTR = w!("TopbarTestTray");
    static KEEP: AtomicBool = AtomicBool::new(true);
    /// What the pretend Explorer saw last, and what it answers.
    static OPS: AtomicU32 = AtomicU32::new(0);
    static ANSWER: AtomicIsize = AtomicIsize::new(1);
    static KIND: AtomicU32 = AtomicU32::new(99);

    unsafe extern "system" fn explorer(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match m {
                WM_COPYDATA => {
                    let c = &*(lp.0 as *const COPYDATASTRUCT);
                    KIND.store(c.dwData as u32, SeqCst);
                    let op = if c.cbData >= 8 { *(c.lpData as *const u32).add(1) } else { 0 };
                    OPS.store(OPS.load(SeqCst) << 4 | (op + 1), SeqCst);
                    // Like Explorer, refuse to add an icon that is there already.
                    LRESULT(if ANSWER.load(SeqCst) == -1 { (op != 0) as isize } else { ANSWER.load(SeqCst) })
                }
                WM_USER => LRESULT(wp.0 as isize * 2),
                _ => DefWindowProcW(h, m, wp, lp),
            }
        }
    }

    fn pump(ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    unsafe fn hidden(class: PCWSTR, proc: WNDPROC) -> HWND {
        unsafe {
            // Classes belong to a module; the stand-in registers the same name for this one.
            let inst = GetModuleHandleW(w!("kernel32.dll")).unwrap();
            RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: proc, hInstance: inst.into(), lpszClassName: class, ..Default::default() });
            CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, None, WS_POPUP, 0, 0, 40, 40, None, None, Some(inst.into()), None).unwrap()
        }
    }

    fn send(kind: usize, mut data: Vec<u8>) -> isize {
        unsafe {
            let c = COPYDATASTRUCT { dwData: kind, cbData: data.len() as u32, lpData: data.as_mut_ptr() as _ };
            let to = FindWindowW(TEST, None).unwrap();
            SendMessageW(to, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&c as *const _ as isize))).0
        }
    }

    /// The whole path with hidden windows of a private class: a pretend Explorer, the stand-in
    /// above it, and a program that talks to whichever comes first.
    #[test]
    fn stand_in() {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let h = hidden(TEST, Some(explorer));
            SetPropW(h, w!("TaskbandHWND"), Some(HANDLE(0x77 as _))).unwrap();
            tx.send(h.0 as isize).unwrap();
            loop {
                pump(1000);
            }
        });
        let real = rx.recv().unwrap();
        let host = std::thread::spawn(move || session(TEST, HWND(real as _), || KEEP.load(SeqCst), false));
        let start = Instant::now();
        while unsafe { FindWindowW(TEST, None) }.is_ok_and(|h| h.0 as isize == real) {
            assert!(start.elapsed().as_secs() < 5, "stand-in is not first");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        let me = unsafe { FindWindowW(TEST, None) }.unwrap();
        assert_ne!(me.0 as isize, real);
        unsafe {
            assert!(!IsWindowVisible(me).as_bool());
            assert_eq!(GetPropW(me, w!("TaskbandHWND")).0 as usize, 0x77);
            // Showing "the taskbar" does not show the stand-in.
            let _ = ShowWindow(me, SW_SHOWNOACTIVATE);
            std::thread::sleep(Duration::from_millis(100));
            assert!(!IsWindowVisible(me).as_bool());
        }

        let owner = unsafe { hidden(w!("TopbarTestOwner"), Some(explorer)) };
        let icon = unsafe { LoadIconW(None, IDI_WARNING) }.unwrap();
        let raw = Raw { hwnd: owner.0 as u32, flags: 0x7, callback: 0x8001, icon: icon.0 as u32, tip: "Test", path: "C:\\x\\Test.exe", ..Default::default() };
        let count = || core().table.items.len();

        // Refused adds stay out; a refusal because Explorer has it already becomes a change.
        ANSWER.store(0, SeqCst);
        assert_eq!((send(wire::NOTIFY, raw.bytes()), count()), (0, 0));
        ANSWER.store(-1, SeqCst);
        OPS.store(0, SeqCst);
        assert_eq!((send(wire::NOTIFY, raw.bytes()), count()), (1, 1));
        assert_eq!(OPS.load(SeqCst), 0x12);
        ANSWER.store(1, SeqCst);
        {
            let c = core();
            let e = &c.table.items[0];
            assert_eq!((e.id.as_str(), e.pid, e.tip.as_str()), ("test.exe", unsafe { GetCurrentProcessId() }, "Test"));
            assert!(e.image.as_ref().is_some_and(|i| i.w >= 16) && c.shown.len() == 1);
        }

        // Quick changes are held back, but the last one arrives.
        let first = core().table.items[0].image.clone();
        let other = unsafe { LoadIconW(None, IDI_INFORMATION) }.unwrap();
        for i in [icon, other, icon, other] {
            assert_eq!(send(wire::NOTIFY, Raw { op: 1, icon: i.0 as u32, ..raw.clone() }.bytes()), 1);
        }
        std::thread::sleep(Duration::from_millis(500));
        assert!(core().table.items[0].image.is_some() && core().table.items[0].image != first);

        // Unknown and app-bar data goes through untouched, with Explorer's answer.
        ANSWER.store(1234, SeqCst);
        for kind in [0usize, 2, 77] {
            assert_eq!(send(kind, vec![1, 2, 3]), 1234);
            assert_eq!(KIND.load(SeqCst), kind as u32);
        }
        assert_eq!(send(wire::NOTIFY, vec![]), 1234);
        assert_eq!(unsafe { SendMessageW(me, WM_USER, Some(WPARAM(21)), None) }.0, 42);

        // Going back on top after the taskbar was raised.
        unsafe {
            let _ = SetWindowPos(HWND(real as _), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let t = Instant::now();
        while unsafe { FindWindowW(TEST, None) }.unwrap() != me {
            assert!(t.elapsed().as_secs() < 5, "stayed below");
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("back on top after {:?}", t.elapsed());

        // The program's window goes away without a word.
        unsafe { DestroyWindow(owner).unwrap() };
        std::thread::sleep(Duration::from_millis(3000));
        assert_eq!(count(), 0);

        // Switched off: Explorer is first again.
        KEEP.store(false, SeqCst);
        host.join().unwrap();
        assert_eq!(unsafe { FindWindowW(TEST, None) }.unwrap().0 as isize, real);
        assert_eq!(send(wire::NOTIFY, raw.bytes()), 1234);
        assert_eq!(count(), 0);
    }

    /// Reads this computer's state; prints counts only.
    #[test]
    #[ignore]
    fn live() {
        let real = explorer_taskbar();
        println!("explorer taskbar found: {}, own rights above it: {}", real.is_some(), real.is_some_and(above));
        println!("properties to mirror: {}", real.map_or(0, |h| properties(h).len()));
        let t = Instant::now();
        println!("icons kept in the taskbar: {} (read in {:?})", settings().len(), t.elapsed());
    }

    #[test]
    fn publishes_only_what_shows() {
        let mut c = Core::default();
        let n = |tip: &str| Nid { hwnd: 5, uid: 1, icon: Some(1), tip: Some(tip.into()), ..Default::default() };
        c.table.apply(Op::Add, &n("a"), true, || (1, "x.exe".into()));
        c.publish();
        let tip = |c: &Core| c.shown.first().map(|i: &TrayIcon| i.tip.clone());
        assert_eq!(tip(&c).as_deref(), Some("a"));
        c.table.apply(Op::Modify, &n("b"), true, || (1, String::new()));
        c.publish();
        assert_eq!(tip(&c).as_deref(), Some("a"));
        c.pointed = c.table.items[0].key;
        c.publish();
        assert_eq!(tip(&c).as_deref(), Some("b"));
        c.clear();
        assert!(c.shown.is_empty());
    }
}
