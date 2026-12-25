use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default)]
pub struct Calendar {
    /// Sorted by start; local and subscribed events together.
    pub events: Vec<Event>,
    /// Day selected in the UI; None = today.
    pub selected: Option<NaiveDate>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub start: DateTime<Local>,
    pub end: DateTime<Local>,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default)]
    pub location: String,
    /// From an ICS feed, so read-only.
    #[serde(default)]
    pub remote: bool,
}

impl Calendar {
    /// Events touching `d`, in order.
    pub fn on(&self, d: NaiveDate) -> Vec<&Event> {
        self.events
            .iter()
            .filter(|e| {
                e.start.date_naive() <= d
                    && (e.end.date_naive() >= d)
                    && (e.start.date_naive() == d || e.end > d.and_hms_opt(0, 0, 0).unwrap().and_local_timezone(Local).earliest().unwrap_or(e.end))
            })
            .collect()
    }
    /// Next timed event later today.
    pub fn next(&self, now: DateTime<Local>) -> Option<&Event> {
        self.events.iter().find(|e| !e.all_day && e.start > now && e.start.date_naive() == now.date_naive())
    }
    pub fn add(&mut self, e: Event) {
        self.events.push(e);
        self.events.sort_by_key(|e| e.start);
        self.save();
    }
    pub fn remove(&mut self, id: &str) {
        self.events.retain(|e| e.id != id || e.remote);
        self.save();
    }
    fn save(&self) {}
}

/// What a quick-add line means.
#[derive(Clone, Debug, PartialEq)]
pub enum Quick {
    Event(Event),
    Todo { text: String, due: Option<NaiveDate> },
}
/// Parses "Dentist 3pm", "Lunch tomorrow 12-13", "buy milk".
pub fn parse_quick(line: &str, _day: NaiveDate, _now: DateTime<Local>) -> Quick {
    Quick::Todo { text: line.trim().into(), due: None }
}

pub fn start() {}

pub fn demo() -> Calendar {
    use chrono::{Duration, TimeZone};
    let e = |d: u32, mo: u32, h, m, title: &str| {
        let start = Local.with_ymd_and_hms(2026, mo, d, h, m, 0).unwrap();
        Event { id: format!("{mo}-{d}-{h}"), title: title.into(), start, end: start + Duration::minutes(45), all_day: false, location: String::new(), remote: false }
    };
    let mut events = vec![
        e(1, 12, 9, 30, "Standup"),
        e(1, 12, 14, 0, "Design review"),
        e(1, 12, 19, 30, "Dinner with Sam"),
        e(1, 12, 20, 45, "Call home"),
        e(1, 12, 22, 0, "Backup"),
        e(29, 11, 11, 0, "Brunch"),
        e(30, 11, 10, 0, "Planning"),
        e(2, 12, 9, 30, "Standup"),
        e(2, 12, 16, 0, "1:1"),
        e(3, 12, 13, 0, "Dentist"),
    ];
    events.sort_by_key(|e| e.start);
    Calendar { events, selected: None }
}
