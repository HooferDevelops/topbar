//! The taskbar: pinned apps and open windows.
use crate::bus::Chan;
use crate::gfx::Image;
use crate::services::system::Task;
use crate::state::State;
use std::sync::atomic::AtomicBool;

mod act;
mod pins;
mod scan;
mod shell;

pub use scan::windows_over;

/// One entry of the app pill: a pinned app and/or its open windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppItem {
    /// AppUserModelID if known, else exe path.
    pub id: String,
    pub name: String,
    pub exe: String,
    pub icon: Option<Image>,
    pub pinned: bool,
    pub windows: Vec<Win>,
    pub focused: bool,
    /// Wants attention.
    pub flashing: bool,
    /// Can be run as administrator.
    pub can_elevate: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub minimized: bool,
    task: Option<Task>,
}

impl Win {
    fn demo(hwnd: isize, title: String, minimized: bool) -> Self {
        Self { hwnd, title, minimized, task: Some(Task::DEMO) }
    }
}

impl AppItem {
    /// Capture the owners of all windows when the menu opens, including those beyond the title list.
    pub fn end_task(&self) -> Option<AppCmd> {
        let mut tasks = Vec::new();
        for task in self.windows.iter().filter_map(|w| w.task) {
            if !tasks.contains(&task) {
                tasks.push(task);
            }
        }
        (!tasks.is_empty()).then_some(AppCmd::EndTask(tasks))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Apps {
    /// Pinned first in pin order, then running in open order.
    pub items: Vec<AppItem>,
}

#[derive(Clone, Debug)]
pub enum AppCmd {
    /// Taskbar click: launch, focus, cycle or minimise.
    Activate(String),
    NewInstance(String),
    RunAsAdmin(String),
    Focus(isize),
    Close(isize),
    CloseAll(String),
    EndTask(Vec<Task>),
    Pin(String),
    Unpin(String),
    /// Move an app to an index of `Apps::items`. Pinned and other apps stay in their own part.
    Move(String, usize),
    /// `config.launcher.pinned` changed.
    Refresh,
}

pub static CMD: Chan<AppCmd> = Chan::new();
/// Window titles are on screen, so changes should show quickly.
pub static WATCHING: AtomicBool = AtomicBool::new(false);

pub fn start() {
    let rx = CMD.open();
    shell::sta("apps-cmd", move || act::run(rx));
    shell::sta("apps", scan::run);
}

/// Flat coloured rounded square, standing in for real app icons.
pub fn demo_icon(c: [u8; 3]) -> Image {
    let n = 48i32;
    let mut px = vec![];
    for y in 0..n {
        for x in 0..n {
            let q = |v: i32| ((v as f32 + 0.5 - 24.0).abs() - 11.0).max(0.0);
            let d = (q(x) * q(x) + q(y) * q(y)).sqrt() - 11.0;
            px.extend(c);
            px.push(((0.5 - d).clamp(0.0, 1.0) * 255.0) as u8);
        }
    }
    Image::from_rgba(n as u32, n as u32, px)
}

pub fn demo() -> Apps {
    let mut n = 0;
    let mut a = |id: &str, name: &str, c, titles: &[&str]| AppItem {
        id: id.into(),
        name: name.into(),
        exe: format!("C:/{id}.exe"),
        icon: Some(demo_icon(c)),
        pinned: true,
        windows: titles
            .iter()
            .map(|t| {
                n += 1;
                Win::demo(n, t.to_string(), false)
            })
            .collect(),
        focused: id == "spotify",
        flashing: false,
        can_elevate: true,
    };
    Apps {
        items: vec![
            a("wt", "Terminal", [60, 60, 66], &["topbar"]),
            a("discord", "Discord", [88, 101, 242], &["Discord"]),
            a("spotify", "Spotify", [30, 215, 96], &["Spotify Premium"]),
            a("msedge", "Microsoft Edge", [36, 150, 200], &["Weekend in Lisbon", "Inbox", "Rust documentation: std::collections"]),
            a("code", "Visual Studio Code", [30, 130, 220], &["taskbar.rs - topbar"]),
        ],
    }
}

/// Simulator: `apps N`, or `apps flash|open|focus|close|unpin|add ID`.
pub fn sim(s: &mut State, args: &str) {
    let items = &mut s.apps.items;
    let (what, id) = args.split_once(' ').unwrap_or((args, ""));
    if let Ok(n) = what.parse::<usize>() {
        items.truncate(n);
        for i in items.len()..n {
            let c = crate::ui::Color::from_oklch(0.65, 0.15, i as f32 * 0.7);
            let icon = Some(demo_icon([c.r, c.g, c.b].map(|v| (v * 255.0) as u8)));
            let w = Win::demo(100 + i as isize, format!("Window {i}"), i % 3 == 0);
            items.push(AppItem { id: format!("app{i}"), name: format!("App {i}"), icon, windows: vec![w], ..Default::default() });
        }
        return;
    }
    if what == "add" {
        items.push(AppItem { id: id.into(), name: id.into(), icon: Some(demo_icon([230, 140, 60])), windows: vec![Win::demo(90, id.into(), false)], ..Default::default() });
    }
    if what == "focus" {
        items.iter_mut().for_each(|a| a.focused = a.id == id);
    }
    let Some(i) = items.iter().position(|a| a.id == id) else { return };
    match what {
        "flash" => items[i].flashing = true,
        "open" => {
            let w = Win::demo(200 + items[i].windows.len() as isize, items[i].name.clone(), false);
            items[i].windows.push(w);
        }
        "close" => {
            items[i].windows.pop();
            items[i].focused &= !items[i].windows.is_empty();
            if items[i].windows.is_empty() && !items[i].pinned {
                items.remove(i);
            }
        }
        "unpin" => items[i].pinned = false,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_task_captures_each_window_owner_once() {
        let mut app = AppItem { pinned: true, ..Default::default() };
        assert!(app.end_task().is_none());
        app.windows.push(Win::default());
        assert!(app.end_task().is_none());

        let a = Task::new(101, 1, "app.exe").expect("first owner");
        let b = Task::new(103, 2, "app.exe").expect("second owner");
        app.windows.extend((1..=10).map(|hwnd| Win { hwnd, task: Some(a), ..Default::default() }));
        app.windows.push(Win { hwnd: 11, task: Some(b), minimized: true, ..Default::default() });
        let Some(AppCmd::EndTask(tasks)) = app.end_task() else { panic!("missing End task") };
        assert_eq!(tasks, [a, b]);
    }
}
