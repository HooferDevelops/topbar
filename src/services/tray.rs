//! Hosts notification-area icons.
use crate::bus::Chan;
use crate::gfx::Image;

#[derive(Clone, Debug, Default)]
pub struct Tray {
    pub icons: Vec<TrayIcon>,
}
#[derive(Clone, Debug, Default)]
pub struct TrayIcon {
    pub key: u64,
    pub tip: String,
    pub icon: Option<Image>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    Right,
    Middle,
    Double,
}
#[derive(Clone, Debug)]
pub enum TrayCmd {
    /// (icon key, button, screen position in pixels)
    Click(u64, Click, (i32, i32)),
}

pub static CMD: Chan<TrayCmd> = Chan::new();

pub fn start() {}

pub fn demo() -> Tray {
    let i = |key, tip: &str, c| TrayIcon { key, tip: tip.into(), icon: Some(super::apps::demo_icon(c)) };
    Tray { icons: vec![i(1, "Steam", [40, 60, 90]), i(2, "Backup", [80, 170, 120]), i(3, "VPN", [230, 150, 60])] }
}
