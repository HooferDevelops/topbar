//! Global shortcut and Windows-key handling for the launcher.
use crate::island::Panel;
use crate::state::Request;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// WM_HOTKEY ids.
const SHORTCUT: usize = 1;
const WIN_KEY: usize = 2;

#[derive(Default)]
struct Active {
    /// Text the current registration came from.
    text: String,
    registered: bool,
    hook: Option<Hook>,
}
struct Hook {
    thread: u32,
    join: JoinHandle<()>,
}
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

/// (Re)registers shortcuts from the config. Called at start and when settings change, on the UI thread.
pub fn apply(hwnd: HWND) {
    let cfg = crate::config::get();
    let mut g = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let a = g.get_or_insert_default();
    let text = cfg.hotkey.trim().to_lowercase();
    // The Windows key alone can only be caught by the hook.
    let win_alone = matches!(text.as_str(), "win" | "windows" | "super");
    if text != a.text {
        unregister(hwnd, a);
        a.text = text.clone();
        if !text.is_empty() && !win_alone {
            match parse(&text) {
                Some((mods, vk)) => match unsafe { RegisterHotKey(Some(hwnd), SHORTCUT as i32, mods | MOD_NOREPEAT, vk as u32) } {
                    Ok(()) => a.registered = true,
                    Err(e) if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() => crate::log!("shortcut {text} is taken by another app"),
                    Err(e) => crate::log!("shortcut {text}: {e}"),
                },
                None => crate::log!("shortcut {text:?} is not valid"),
            }
        }
    }
    let want = cfg.win_key || win_alone;
    if want && a.hook.is_none() {
        a.hook = hook::start(hwnd);
    } else if !want {
        drop_hook(a);
    }
}
/// WM_HOTKEY arrived; returns what the bar should do.
pub fn pressed(id: usize) -> Option<Request> {
    matches!(id, SHORTCUT | WIN_KEY).then_some(Request::Toggle(Panel::Launcher))
}
pub fn stop(hwnd: HWND) {
    if let Some(mut a) = ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).take() {
        unregister(hwnd, &mut a);
        drop_hook(&mut a);
    }
}

fn unregister(hwnd: HWND, a: &mut Active) {
    if std::mem::take(&mut a.registered) {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), SHORTCUT as i32);
        }
    }
}
fn drop_hook(a: &mut Active) {
    if let Some(h) = a.hook.take() {
        unsafe {
            let _ = PostThreadMessageW(h.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        let _ = h.join.join();
    }
}

/// "ctrl+shift+space" to modifiers and a virtual key. At least one modifier, unless it is an F key.
fn parse(s: &str) -> Option<(HOT_KEY_MODIFIERS, u16)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    // A trailing plus is the key itself.
    let (s, plus) = s.strip_suffix("++").map_or((s, false), |s| (s, true));
    for p in s.split('+').map(str::trim) {
        match p {
            "alt" | "option" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "win" | "windows" | "super" | "meta" | "cmd" => mods |= MOD_WIN,
            _ if key.is_none() => key = Some(virtual_key(p)?),
            _ => return None,
        }
    }
    let key = if plus && key.is_none() { VK_OEM_PLUS.0 } else { key.filter(|_| !plus)? };
    let alone = (VK_F1.0..=VK_F24.0).contains(&key) || matches!(VIRTUAL_KEY(key), VK_PAUSE | VK_SCROLL | VK_CAPITAL);
    (mods.0 != 0 || alone).then_some((mods, key))
}
fn virtual_key(s: &str) -> Option<u16> {
    let b = s.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0].to_ascii_uppercase() as u16);
    }
    if let Some(n) = s.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then(|| VK_F1.0 + n - 1);
    }
    let named = match s {
        "space" => VK_SPACE,
        "enter" | "return" => VK_RETURN,
        "tab" => VK_TAB,
        "esc" | "escape" => VK_ESCAPE,
        "back" | "backspace" => VK_BACK,
        "del" | "delete" => VK_DELETE,
        "ins" | "insert" => VK_INSERT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" | "pgup" => VK_PRIOR,
        "pagedown" | "pgdn" => VK_NEXT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "pause" => VK_PAUSE,
        "scrolllock" => VK_SCROLL,
        "capslock" => VK_CAPITAL,
        "menu" | "apps" => VK_APPS,
        "plus" => VK_OEM_PLUS,
        "minus" => VK_OEM_MINUS,
        "comma" => VK_OEM_COMMA,
        "period" | "dot" => VK_OEM_PERIOD,
        _ => {
            // Punctuation, wherever the keyboard layout has it.
            let c = s.encode_utf16().next().filter(|_| s.chars().count() == 1)?;
            let k = unsafe { VkKeyScanW(c) };
            return (k != -1).then_some((k & 0xFF) as u16);
        }
    };
    Some(named.0)
}

/// A press of the Windows key on its own.
mod hook {
    use super::*;

    /// Not assigned to anything; tells the shell the Windows key was used, so Start stays shut.
    const DUMMY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    /// Marks our own input.
    const TAG: usize = 0x7470_6272;
    /// Windows drops hooks that were slow a few times, without telling, so renew it now and then.
    const RENEW_MS: u32 = 10 * 60 * 1000;

    static TARGET: AtomicIsize = AtomicIsize::new(0);
    /// Only the Windows key has been pressed since it went down.
    static ALONE: AtomicBool = AtomicBool::new(false);

    pub fn start(hwnd: HWND) -> Option<Hook> {
        TARGET.store(hwnd.0 as isize, Ordering::Release);
        let (tx, rx) = channel();
        let join = std::thread::Builder::new()
            .name("win-key".into())
            .spawn(move || unsafe {
                // Every key press on the system waits for this thread.
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                let mut m = MSG::default();
                // Creates the message queue, so a quit sent right away is not lost.
                let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
                let set = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), GetModuleHandleW(None).ok().map(Into::into), 0);
                let mut hook = match set() {
                    Ok(h) => h,
                    Err(e) => {
                        crate::log!("windows key: {e}");
                        let _ = tx.send(None);
                        return;
                    }
                };
                let _ = tx.send(Some(GetCurrentThreadId()));
                let timer = SetTimer(None, 0, RENEW_MS, None);
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    if m.message == WM_TIMER
                        && let Ok(h) = set()
                    {
                        let _ = UnhookWindowsHookEx(hook);
                        hook = h;
                    }
                }
                let _ = KillTimer(None, timer);
                let _ = UnhookWindowsHookEx(hook);
            })
            .ok()?;
        match rx.recv() {
            Ok(Some(thread)) => Some(Hook { thread, join }),
            _ => None,
        }
    }

    /// What to do after a key event. `held`: the key was already down before it.
    pub(super) fn step(alone: &mut bool, vk: VIRTUAL_KEY, down: bool, held: bool, other_mods: bool) -> bool {
        let win = vk == VK_LWIN || vk == VK_RWIN;
        match (win, down) {
            (true, true) => {
                if !held {
                    *alone = !other_mods;
                }
                false
            }
            (true, false) => std::mem::take(alone),
            (false, true) => {
                *alone = false;
                false
            }
            (false, false) => false,
        }
    }

    unsafe extern "system" fn proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
            if k.dwExtraInfo != TAG {
                let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let vk = VIRTUAL_KEY(k.vkCode as u16);
                let is_down = |v: VIRTUAL_KEY| unsafe { GetAsyncKeyState(v.0 as i32) } < 0;
                let win = vk == VK_LWIN || vk == VK_RWIN;
                // The key state still is what it was before this event.
                let held = win && down && is_down(vk);
                let mods = win && down && !held && [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(is_down);
                let mut alone = ALONE.load(Ordering::Relaxed);
                let open = step(&mut alone, vk, down, held, mods);
                ALONE.store(alone, Ordering::Relaxed);
                if open {
                    let h = HWND(TARGET.load(Ordering::Acquire) as _);
                    if launch(h, k, |keys| unsafe { SendInput(keys, size_of::<INPUT>() as i32) }) {
                        return LRESULT(1);
                    }
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wp, lp) }
    }

    /// Replaces the release `k` with the dummy key followed by the same release, in that order.
    /// False if the original must go through.
    pub(super) fn launch(h: HWND, k: &KBDLLHOOKSTRUCT, send: impl FnOnce(&[INPUT]) -> u32) -> bool {
        let key = |vk, scan, flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, dwExtraInfo: TAG, time: 0 } } };
        let all =
            [key(DUMMY, 0, Default::default()), key(DUMMY, 0, KEYEVENTF_KEYUP), key(VIRTUAL_KEY(k.vkCode as u16), k.scanCode as u16, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY)];
        if send(&all) != all.len() as u32 {
            return false;
        }
        // The input window receives messages even while hidden. The request reveals it.
        let _ = unsafe { PostMessageW(Some(h), WM_HOTKEY, WPARAM(WIN_KEY), LPARAM(0)) };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts() {
        let is = |s: &str, m: HOT_KEY_MODIFIERS, k: VIRTUAL_KEY| assert_eq!(parse(s), Some((m, k.0)), "{s}");
        is("alt+space", MOD_ALT, VK_SPACE);
        is("ctrl + shift + p", MOD_CONTROL | MOD_SHIFT, VK_P);
        is("win+j", MOD_WIN, VK_J);
        is("f13", HOT_KEY_MODIFIERS(0), VK_F13);
        is("ctrl++", MOD_CONTROL, VK_OEM_PLUS);
        for bad in ["", "space", "a", "alt", "alt+", "alt+foo", "alt+a+b", "f25+alt", "+"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
    #[test]
    fn win_key_posts_to_hidden_window() {
        use windows::core::w;

        let key = KBDLLHOOKSTRUCT { vkCode: VK_LWIN.0 as u32, ..Default::default() };
        unsafe {
            let h = CreateWindowExW(Default::default(), w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None).expect("test window");
            assert!(!IsWindowVisible(h).as_bool());
            let mut msg = MSG::default();
            assert!(!hook::launch(h, &key, |_| 0));
            assert!(!PeekMessageW(&mut msg, Some(h), WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool());
            assert!(hook::launch(h, &key, |keys| keys.len() as u32));
            let posted = PeekMessageW(&mut msg, Some(h), WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool();
            let _ = DestroyWindow(h);
            assert!(posted);
            assert_eq!(pressed(msg.wParam.0), Some(Request::Toggle(Panel::Launcher)));
        }
    }

    #[test]
    fn lone_windows_key() {
        // (key, down, held, other modifiers) and whether the launcher opens at the end.
        let run = |ev: &[(VIRTUAL_KEY, bool, bool, bool)]| {
            let mut alone = false;
            ev.iter().fold(false, |_, e| hook::step(&mut alone, e.0, e.1, e.2, e.3))
        };
        assert!(run(&[(VK_LWIN, true, false, false), (VK_LWIN, false, false, false)]));
        assert!(run(&[(VK_RWIN, true, false, false), (VK_RWIN, false, false, false)]));
        // Auto-repeat while held.
        assert!(run(&[(VK_LWIN, true, false, false), (VK_LWIN, true, true, false), (VK_LWIN, false, false, false)]));
        // Win+E, released in either order.
        assert!(!run(&[(VK_LWIN, true, false, false), (VK_E, true, false, false), (VK_E, false, false, false), (VK_LWIN, false, false, false)]));
        assert!(!run(&[(VK_LWIN, true, false, false), (VK_E, true, false, false), (VK_LWIN, false, false, false), (VK_E, false, false, false)]));
        // Repeats after a combination do not count as a new press.
        assert!(!run(&[(VK_LWIN, true, false, false), (VK_E, true, false, false), (VK_LWIN, true, true, false), (VK_LWIN, false, false, false)]));
        // Ctrl+Win
        assert!(!run(&[(VK_LWIN, true, false, true), (VK_LWIN, false, false, false)]));
        // Win+L hides the release; the next press starts over.
        assert!(run(&[(VK_LWIN, true, false, false), (VK_L, true, false, false), (VK_LWIN, true, false, false), (VK_LWIN, false, false, false)]));
        // A key released during the press was down before it.
        assert!(run(&[(VK_LWIN, true, false, false), (VK_A, false, false, false), (VK_LWIN, false, false, false)]));
    }
}
