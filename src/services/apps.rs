use crate::bus::Chan;
use crate::gfx::Image;

/// One entry of the app pill: a pinned app and/or its open windows.
#[derive(Clone, Debug, Default)]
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
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub minimized: bool,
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
    Pin(String),
    Unpin(String),
    /// Move a pinned app to an index.
    Move(String, usize),
}

pub static CMD: Chan<AppCmd> = Chan::new();

pub fn start() {}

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
    let a = |id: &str, name: &str, c, focused| AppItem {
        id: id.into(),
        name: name.into(),
        exe: format!("C:/{id}.exe"),
        icon: Some(demo_icon(c)),
        pinned: true,
        windows: vec![Win { hwnd: 1, title: name.into(), minimized: false }],
        focused,
        flashing: false,
    };
    Apps {
        items: vec![
            a("wt", "Terminal", [60, 60, 66], false),
            a("discord", "Discord", [88, 101, 242], false),
            a("spotify", "Spotify", [30, 215, 96], true),
            a("msedge", "Microsoft Edge", [36, 150, 200], false),
            a("code", "Visual Studio Code", [30, 130, 220], false),
        ],
    }
}
