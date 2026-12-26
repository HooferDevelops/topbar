//! Everything the UI shows. Owned by the UI thread; services change it through `bus::post`.
use crate::config::Config;
use crate::services::*;
use chrono::{DateTime, Local, Timelike};
use std::sync::Arc;

pub struct State {
    pub cfg: Arc<Config>,
    /// Wall clock for this frame. Always use this, not `Local::now()`, in UI code.
    pub now: DateTime<Local>,
    /// Monotonic seconds, same as `Ui::time`.
    pub time: f64,
    /// Running in the simulator with sample data: no side effects.
    pub demo: bool,
    pub screen: Screen,
    pub user: user::User,
    pub update: update::Status,
    pub sys: system::Sys,
    pub mods: mods::Catalog,
    pub mod_list: mods::Inventory,
    pub mod_notice: Option<(f64, bool, String)>,
    pub return_to_mods: bool,
    pub media: media::Media,
    pub audio: audio::Audio,
    pub net: network::Net,
    pub weather: weather::Weather,
    pub github: github::Github,
    pub ai: ai::Ai,
    pub apps: apps::Apps,
    pub search: search::Search,
    pub notes: notifications::Notes,
    pub calendar: calendar::Calendar,
    pub todos: todo::Todos,
    pub timers: timer::Timers,
    pub focus: focus::Focus,
    pub stash: stash::Stash,
    pub layouts: layouts::Layouts,
    pub tray: tray::Tray,
    pub wallpaper: wallpaper::Wallpaper,
    /// Brief level read-out in the island (volume, brightness).
    pub osd: Option<Osd>,
    /// The island shows something other than the clock.
    pub island_busy: bool,
    /// Centre of the island along the bar, in logical units.
    pub island_center: f32,
    /// Pills are being rearranged on the bar.
    pub edit_bar: bool,
    /// A badge covers the right end of the compact island.
    pub island_badge: bool,
    /// Set by services to open or close a panel from outside the UI (hotkeys, timers).
    pub request: Option<Request>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Open(crate::island::Panel),
    Toggle(crate::island::Panel),
    Close,
}

/// Bar geometry on screen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    /// Pixel origin of the usable area on the bar's monitor.
    pub origin: (i32, i32),
    /// Usable size in logical units.
    pub w: f32,
    pub h: f32,
    pub scale: f32,
}

impl Screen {
    /// Logical point to screen pixels.
    pub fn to_px(&self, x: f32, y: f32) -> (i32, i32) {
        (self.origin.0 + (x * self.scale) as i32, self.origin.1 + (y * self.scale) as i32)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Osd {
    pub kind: OsdKind,
    pub value: f32,
    /// Hide once `State::time` passes this.
    pub until: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OsdKind {
    Volume,
    Muted,
    Brightness,
}

impl State {
    pub fn empty(cfg: Arc<Config>) -> State {
        State {
            cfg,
            now: Local::now(),
            time: 0.0,
            demo: false,
            screen: Screen::default(),
            user: Default::default(),
            update: Default::default(),
            sys: Default::default(),
            mods: Default::default(),
            mod_list: Default::default(),
            mod_notice: None,
            return_to_mods: false,
            media: Default::default(),
            audio: Default::default(),
            net: Default::default(),
            weather: Default::default(),
            github: Default::default(),
            ai: Default::default(),
            apps: Default::default(),
            search: Default::default(),
            notes: Default::default(),
            calendar: Default::default(),
            todos: Default::default(),
            timers: Default::default(),
            focus: Default::default(),
            stash: Default::default(),
            layouts: Default::default(),
            tray: Default::default(),
            wallpaper: Default::default(),
            osd: None,
            island_busy: false,
            island_center: 0.0,
            edit_bar: false,
            island_badge: false,
            request: None,
        }
    }
    pub fn demo(cfg: Arc<Config>) -> State {
        use chrono::TimeZone;
        State {
            now: Local.with_ymd_and_hms(2026, 12, 1, 12, 12, 0).unwrap(),
            demo: true,
            user: user::demo(),
            update: update::demo(),
            sys: system::demo(),
            media: media::demo(),
            audio: audio::demo(),
            net: network::demo(),
            weather: weather::demo(),
            github: github::demo(),
            ai: ai::demo(),
            apps: apps::demo(),
            search: search::demo(),
            notes: notifications::demo(),
            calendar: calendar::demo(),
            todos: todo::demo(),
            timers: timer::demo(),
            focus: focus::demo(),
            stash: stash::demo(),
            layouts: layouts::demo(),
            tray: tray::demo(),
            wallpaper: wallpaper::demo(),
            ..State::empty(cfg)
        }
    }

    /// "12:12" or "12:12 PM".
    pub fn clock(&self, t: impl Timelike, suffix: bool) -> String {
        let (h, m) = (t.hour(), t.minute());
        if self.cfg.time_24h {
            return format!("{h:02}:{m:02}");
        }
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        if suffix { format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" }) } else { format!("{h12}:{m:02}") }
    }
    /// "41°" in the configured unit.
    pub fn temp(&self, c: f32) -> String {
        let t = if self.cfg.celsius { c } else { c * 1.8 + 32.0 };
        // Adding zero turns -0 into 0.
        format!("{:.0}°", t.round() + 0.0)
    }
}
