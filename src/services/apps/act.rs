//! Acting on windows and starting programs.
use super::AppCmd;
use super::scan::{Group, model, owner_pid};
use super::shell::{self, Source};
use super::{pins, scan};
use crate::platform::wide;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

pub fn run(rx: Receiver<AppCmd>) {
    // Joining input queues needs one of our own.
    let mut m = MSG::default();
    let _ = unsafe { PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE) };
    for c in rx {
        match c {
            AppCmd::Activate(id) => activate(&id),
            AppCmd::NewInstance(id) => launch(&id, false),
            AppCmd::RunAsAdmin(id) => launch(&id, true),
            AppCmd::Focus(h) => focus(HWND(h as _)),
            AppCmd::Close(h) => close(HWND(h as _)),
            AppCmd::CloseAll(id) => {
                for h in group(&id).map(|g| g.windows).unwrap_or_default() {
                    close(HWND(h as _));
                }
            }
            AppCmd::EndTask(tasks) => {
                for task in tasks {
                    task.end();
                }
            }
            AppCmd::Pin(id) => pins::pin(&id),
            AppCmd::Unpin(id) => pins::unpin(&id),
            AppCmd::Move(id, to) => pins::move_to(&id, to),
            AppCmd::Refresh => scan::rescan(),
        }
    }
}

fn group(id: &str) -> Option<Group> {
    model(|m| m.groups.iter().find(|g| g.id == id || g.pin.as_deref() == Some(id)).cloned())
}

/// What a click on the app's button does.
#[derive(Debug, PartialEq)]
enum Click {
    Launch,
    Focus(isize),
    Minimise(isize),
}
fn click(windows: &[isize], focused: isize, recent: &[isize]) -> Click {
    match (windows, windows.iter().position(|w| *w == focused)) {
        ([], _) => Click::Launch,
        ([w], Some(_)) => Click::Minimise(*w),
        (_, Some(i)) => Click::Focus(windows[(i + 1) % windows.len()]),
        _ => Click::Focus(recent.iter().find(|r| windows.contains(r)).copied().unwrap_or(windows[windows.len() - 1])),
    }
}

fn activate(id: &str) {
    let (windows, focused, recent) = model(|m| {
        let g = m.groups.iter().find(|g| g.id == id || g.pin.as_deref() == Some(id));
        (g.map(|g| g.windows.clone()).unwrap_or_default(), m.focused, m.recent.clone())
    });
    // The window may have been minimised without another one taking over.
    let focused = if focused != 0 && unsafe { IsIconic(HWND(focused as _)) }.as_bool() { 0 } else { focused };
    match click(&windows, focused, &recent) {
        Click::Launch => launch(id, false),
        Click::Focus(h) => focus(HWND(h as _)),
        Click::Minimise(h) => minimise(HWND(h as _)),
    }
}

fn minimise(h: HWND) {
    unsafe {
        if GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_MINIMIZEBOX.0 == 0 {
            return focus(h);
        }
        if PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)).is_err() {
            let _ = ShowWindowAsync(h, SW_MINIMIZE);
        }
    }
}

fn close(h: HWND) {
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return;
        }
        // Blocked by a dialog of its own: show that instead.
        if !IsWindowEnabled(h).as_bool() {
            return focus(h);
        }
        if PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)).is_err() {
            crate::log!("apps: window cannot be closed from here");
        }
    }
}

/// Brings a window to the front, restoring it first. Windows only lets the process that got the
/// last input do so; the later attempts make this process that one.
fn focus(h: HWND) {
    unsafe {
        if !IsWindow(Some(h)).as_bool() {
            return;
        }
        let _ = AllowSetForegroundWindow(owner_pid(h));
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        // A window with an open dialog is brought up through that dialog.
        let popup = GetLastActivePopup(h);
        let to = if !popup.is_invalid() && IsWindowVisible(popup).as_bool() { popup } else { h };
        let there = || {
            let f = GetForegroundWindow();
            f == to || f == h || !f.is_invalid() && GetAncestor(f, GA_ROOTOWNER) == h
        };
        let arrived = || {
            (0..6).any(|i| {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(8));
                }
                there()
            })
        };
        for _ in 0..2 {
            for step in 0..4 {
                match step {
                    0 => {
                        let _ = SetForegroundWindow(to);
                    }
                    1 => {
                        let me = GetCurrentThreadId();
                        let front = GetForegroundWindow();
                        let other = GetWindowThreadProcessId(front, None);
                        // Joined to a program that hangs, this thread would hang too.
                        let joined =
                            other != 0 && other != me && !IsHungAppWindow(front).as_bool() && !IsHungAppWindow(to).as_bool() && AttachThreadInput(me, other, true).as_bool();
                        let _ = BringWindowToTop(to);
                        let _ = SetForegroundWindow(to);
                        if joined {
                            let _ = AttachThreadInput(me, other, false);
                        }
                    }
                    2 => {
                        // An empty mouse event: no effect other than counting as input from here.
                        SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
                        let _ = SetForegroundWindow(to);
                    }
                    _ => SwitchToThisWindow(to, true),
                }
                if arrived() {
                    break;
                }
            }
            // Closing a menu of ours hands the focus back at about the same time; have the last word.
            std::thread::sleep(Duration::from_millis(60));
            if there() || !IsWindow(Some(h)).as_bool() {
                return;
            }
        }
    }
}

// ---- starting ----

/// Program and arguments of a command line.
fn split_command(c: &str) -> (String, String) {
    let c = c.trim();
    if let Some((exe, rest)) = c.strip_prefix('"').and_then(|r| r.split_once('"')) {
        return (exe.into(), rest.trim().into());
    }
    let cut = c.to_lowercase().find(".exe ").map(|i| i + 4).or_else(|| c.find(' ')).unwrap_or(c.len());
    match c.is_char_boundary(cut) {
        true => (c[..cut].into(), c[cut..].trim().into()),
        false => (c.into(), String::new()),
    }
}

fn launch(id: &str, admin: bool) {
    let source = match group(id) {
        Some(g) => g.known.source,
        None if shell::known_app(id).is_some() => Source::Apps(id.into()),
        None => Source::File(shell::expand(id).into()),
    };
    let (file, args) = match &source {
        Source::Apps(a) => (format!("shell:AppsFolder\\{a}"), String::new()),
        Source::File(p) => (p.to_string_lossy().into_owned(), String::new()),
        Source::Relaunch { command, .. } => split_command(command),
    };
    // On its own thread: a consent prompt keeps this waiting for as long as it is open.
    shell::sta("apps-launch", move || unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let dir = Path::new(&file).parent().filter(|d| d.is_absolute() && file.to_lowercase().ends_with(".exe")).map(|d| d.to_path_buf());
        let dir = dir.or_else(|| std::env::var_os("USERPROFILE").map(Into::into)).unwrap_or_default();
        let (f, a, d) = (wide(&file), wide(&args), wide(&dir.to_string_lossy()));
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: if admin { w!("runas") } else { PCWSTR::null() },
            lpFile: PCWSTR(f.as_ptr()),
            lpParameters: PCWSTR(a.as_ptr()),
            lpDirectory: PCWSTR(d.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if let Err(e) = ShellExecuteExW(&mut i)
            && e.code() != ERROR_CANCELLED.to_hresult()
        {
            crate::log!("apps: start failed: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_matches_the_taskbar() {
        assert_eq!(click(&[], 0, &[]), Click::Launch);
        assert_eq!(click(&[5], 0, &[]), Click::Focus(5));
        assert_eq!(click(&[5], 9, &[9, 5]), Click::Focus(5));
        assert_eq!(click(&[5], 5, &[5]), Click::Minimise(5));
        assert_eq!(click(&[5, 6, 7], 0, &[9, 6, 5]), Click::Focus(6));
        assert_eq!(click(&[5, 6, 7], 0, &[]), Click::Focus(7));
        assert_eq!(click(&[5, 6, 7], 7, &[7]), Click::Focus(5));
    }

    #[test]
    fn command_lines_split() {
        let s = |c: &str| split_command(c);
        assert_eq!(s(r#""C:\Program Files\A\a.exe" --profile="x y""#), (r"C:\Program Files\A\a.exe".into(), r#"--profile="x y""#.into()));
        assert_eq!(s(r"C:\Program Files\A\a.exe --app"), (r"C:\Program Files\A\a.exe".into(), "--app".into()));
        assert_eq!(s("notepad file.txt"), ("notepad".into(), "file.txt".into()));
        assert_eq!(s("notepad"), ("notepad".into(), "".into()));
    }
}
