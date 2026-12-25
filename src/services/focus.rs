//! Pomodoro-style focus sessions.
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Focus {
    pub session: Option<Session>,
    /// Focused minutes per day.
    pub log: std::collections::BTreeMap<chrono::NaiveDate, u32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub started: DateTime<Local>,
    pub ends: DateTime<Local>,
    pub on_break: bool,
    pub round: u32,
    pub paused_s: Option<u32>,
}

pub fn start() {}

pub fn demo() -> Focus {
    Focus::default()
}
