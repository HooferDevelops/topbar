use crate::bus::Chan;
use crate::gfx::Image;

#[derive(Clone, Debug, Default)]
pub struct Notes {
    /// Newest first.
    pub items: Vec<Note>,
    /// Shown in the island until `State::time` passes the second field.
    pub popup: Option<(Note, f64)>,
    pub code: Option<Code>,
    /// Popups silenced.
    pub dnd: bool,
    /// Windows allows us to read notifications.
    pub allowed: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub app_id: String,
    pub icon: Option<Image>,
    pub title: String,
    pub body: String,
    pub at: Option<chrono::DateTime<chrono::Local>>,
}
/// One-time code found in a notification.
#[derive(Clone, Debug, Default)]
pub struct Code {
    pub code: String,
    pub app: String,
    pub from: f64,
    pub until: f64,
}

#[derive(Clone, Debug)]
pub enum NoteCmd {
    Dismiss(u32),
    Clear,
    Open(u32),
    Dnd(bool),
}

pub static CMD: Chan<NoteCmd> = Chan::new();

pub fn start() {}

pub fn demo() -> Notes {
    use chrono::TimeZone;
    let t = |h, m| chrono::Local.with_ymd_and_hms(2026, 12, 1, h, m, 0).single();
    Notes {
        items: vec![
            Note { id: 1, app: "Mail".into(), title: "Your train tickets".into(), body: "Uppsala, 4 December, 08:12".into(), at: t(11, 48), ..Default::default() },
            Note { id: 2, app: "Discord".into(), title: "Sam".into(), body: "Sent you the new build".into(), at: t(10, 5), ..Default::default() },
        ],
        popup: None,
        code: None,
        dnd: false,
        allowed: true,
    }
}
