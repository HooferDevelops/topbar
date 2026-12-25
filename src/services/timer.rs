//! Countdown timers and a stopwatch. Times are wall-clock so they survive restarts.
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Timers {
    pub items: Vec<Timer>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Timer {
    pub id: u64,
    pub label: String,
    pub total_s: u32,
    pub ends: DateTime<Local>,
    /// Seconds left while paused.
    pub paused: Option<u32>,
    #[serde(default)]
    pub ringing: bool,
}

impl Timer {
    pub fn left(&self, now: DateTime<Local>) -> f32 {
        self.paused.map_or_else(|| ((self.ends - now).num_milliseconds() as f32 / 1000.0).max(0.0), |p| p as f32)
    }
}
impl Timers {
    /// The timer to show in the island: ringing first, then soonest.
    pub fn front(&self, now: DateTime<Local>) -> Option<&Timer> {
        self.items.iter().min_by(|a, b| (!a.ringing).cmp(&!b.ringing).then(a.left(now).total_cmp(&b.left(now))))
    }
}

pub fn start() {}

pub fn demo() -> Timers {
    Timers::default()
}
