//! Events: a local calendar in calendar.json plus read-only ICS feeds.
mod ics;
pub mod quick;
pub mod rrule;
pub mod zones;

use super::notifications::Note;
use crate::bus::{self, Chan};
use crate::config;
use chrono::{DateTime, Datelike, Days, Duration, FixedOffset, Local, NaiveDate, NaiveTime};
use quick::Style;
use rrule::Rule;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct Calendar {
    /// Sorted by start; local and subscribed events together. Repeating events appear once
    /// per occurrence, with the id "series@yyyymmdd".
    pub events: Vec<Event>,
    /// Day selected in the UI; None = today.
    pub selected: Option<NaiveDate>,
    /// Local events as stored, one entry per series.
    pub local: Vec<Event>,
    remote: Vec<Event>,
    /// Feeds that could not be refreshed.
    pub failed: usize,
    /// Centre of the window repeating events are expanded for.
    today: Option<NaiveDate>,
    pub ui: Face,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub start: DateTime<Local>,
    /// Exclusive; all-day events end at midnight after their last day.
    pub end: DateTime<Local>,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default)]
    pub location: String,
    /// From an ICS feed, so read-only.
    #[serde(default)]
    pub remote: bool,
    /// Recurrence rule, "" = once.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repeat: String,
    /// Days of the series that were removed or changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<NaiveDate>,
}

/// What the calendar widgets remember between frames.
#[derive(Clone, Debug, Default)]
pub struct Face {
    /// Text in the quick-add field.
    pub draft: String,
    /// Last thing added there: label, is an event, when.
    pub added: Option<(String, bool, f64)>,
    /// Event to open in the Calendar panel.
    pub reveal: Option<String>,
    pub edit: Option<Edit>,
    /// Week shown by the strip relative to this one, and the selection it was made for.
    pub week: (i32, Option<NaiveDate>),
}
/// An event being added or changed.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    /// None = new.
    pub id: Option<String>,
    pub event: Event,
    /// Apply to the whole series.
    pub all: bool,
    /// Text in the date and time fields: start day, start time, end time, end day.
    pub fields: [String; 4],
    /// Start and end when the current field got focus.
    pub base: (DateTime<Local>, DateTime<Local>),
    /// Focused field: title, the four above, location.
    pub field: usize,
    /// Times to return to when "all day" is switched off.
    pub times: Option<(NaiveTime, NaiveTime)>,
}

impl Event {
    /// Id of the stored event this one comes from.
    pub fn series(&self) -> &str {
        if self.remote { &self.id } else { series(&self.id) }
    }
    pub fn days(&self) -> i64 {
        (self.end.date_naive() - self.start.date_naive()).num_days()
    }
    fn touches(&self, d: NaiveDate) -> bool {
        let (a, b) = (self.start.date_naive(), self.end.date_naive());
        a == d || (a < d && (b > d || (b == d && self.end.time() != NaiveTime::MIN)))
    }
}
fn series(id: &str) -> &str {
    id.split('@').next().unwrap_or(id)
}

impl Calendar {
    /// Events touching `d`, in order.
    pub fn on(&self, d: NaiveDate) -> Vec<&Event> {
        self.events.iter().filter(|e| e.touches(d)).collect()
    }
    /// Number of events on each of the `n` days from `from`.
    pub fn counts(&self, from: NaiveDate, n: usize) -> Vec<u8> {
        let mut out = vec![0u8; n];
        for e in &self.events {
            let a = (e.start.date_naive() - from).num_days();
            if a >= n as i64 {
                break;
            }
            for i in a.max(0)..n as i64 {
                if !e.touches(from + Days::new(i as u64)) {
                    break;
                }
                out[i as usize] = out[i as usize].saturating_add(1);
            }
        }
        out
    }
    /// Next timed event later today.
    pub fn next(&self, now: DateTime<Local>) -> Option<&Event> {
        self.events.iter().find(|e| !e.all_day && e.start > now && e.start.date_naive() == now.date_naive())
    }
    pub fn get(&self, id: &str) -> Option<&Event> {
        self.events.iter().find(|e| e.id == id)
    }
    /// Adds an event and returns the id of its first occurrence.
    pub fn add(&mut self, mut e: Event) -> String {
        e.id = series(&e.id).to_string();
        while e.id.is_empty() || self.local.iter().any(|x| x.id == e.id) {
            e.id.push('x');
        }
        let id = e.id.clone();
        self.local.push(e);
        self.changed();
        self.events.iter().find(|e| !e.remote && series(&e.id) == id).map_or(id, |e| e.id.clone())
    }
    /// Removes an event; of a series, only the occurrence `id` names.
    pub fn remove(&mut self, id: &str) {
        let Some(day) = id.split_once('@').and_then(|x| NaiveDate::parse_from_str(x.1, "%Y%m%d").ok()) else { return self.remove_all(id) };
        if let Some(e) = self.local.iter_mut().find(|e| e.id == series(id)) {
            e.skip.push(day);
        }
        self.changed();
    }
    pub fn remove_all(&mut self, id: &str) {
        self.local.retain(|e| e.id != series(id));
        self.changed();
    }
    /// Stores a changed event. For a series, `all` changes every occurrence, otherwise the
    /// one `id` names becomes an event of its own. Returns its new id.
    pub fn update(&mut self, id: &str, mut e: Event, all: bool) -> String {
        let old = self.get(id).cloned();
        let key = series(id).to_string();
        let Some(m) = self.local.iter_mut().find(|e| e.id == key) else { return self.add(e) };
        if m.repeat.is_empty() || all {
            if let Some(o) = old.filter(|_| !m.repeat.is_empty() && !e.repeat.is_empty()) {
                // Move the series by as much as this occurrence was moved.
                let len = e.end - e.start;
                let days = e.start.date_naive() - o.start.date_naive();
                let first = m.start.date_naive() + days;
                let end_days = e.days();
                e.start = zones::local(first.and_time(e.start.time()));
                e.end = if e.all_day { zones::midnight(first + Duration::days(end_days)) } else { e.start + len };
                e.skip = m.skip.iter().map(|d| *d + days).collect();
                e.repeat = follow(&e.repeat, days.num_days());
            } else {
                e.skip.clear();
            }
            e.id = key;
            *m = e;
            self.changed();
            let near = self.events.iter().filter(|x| !x.remote && series(&x.id) == series(id));
            return near.min_by_key(|x| (x.id != id, x.id.clone())).map_or(id.to_string(), |x| x.id.clone());
        }
        m.skip.extend(id.split_once('@').and_then(|x| NaiveDate::parse_from_str(x.1, "%Y%m%d").ok()));
        e.id = format!("{key}-{}", id.split_once('@').map_or("", |x| x.1));
        e.repeat.clear();
        e.skip.clear();
        self.add(e)
    }
    fn changed(&mut self) {
        self.rebuild();
        self.save();
    }
    fn rebuild(&mut self) {
        self.events = merged(&self.local, &self.remote, self.today.unwrap_or_else(|| Local::now().date_naive()));
    }
    fn save(&self) {
        CMD.send(CalCmd::Save(self.local.clone()));
    }
}

/// Shifts the weekdays of a weekly rule when its events move to another day.
fn follow(rule: &str, days: i64) -> String {
    let turn = days.rem_euclid(7) as usize;
    let one = |d: &str| rrule::DAYS.iter().position(|x| x.0 == d).map_or(d, |i| rrule::DAYS[(i + turn) % 7].0).to_string();
    rule.split(';')
        .map(|p| match p.strip_prefix("BYDAY=") {
            Some(d) if turn != 0 && d.split(',').count() < 5 => format!("BYDAY={}", d.split(',').map(one).collect::<Vec<_>>().join(",")),
            _ => p.to_string(),
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn merged(local: &[Event], remote: &[Event], today: NaiveDate) -> Vec<Event> {
    let (from, to) = ics::window(today);
    let mut out = remote.to_vec();
    for e in local {
        let Some(rule) = Rule::parse(&e.repeat) else {
            out.push(e.clone());
            continue;
        };
        let (len, days) = (e.end - e.start, e.days());
        for t in rule.starts(e.start.naive_local(), to, |t| zones::local(t).to_utc()) {
            let d = t.date();
            if d + Duration::days(days) < from || e.skip.contains(&d) {
                continue;
            }
            let start = zones::local(t);
            let end = if e.all_day { zones::midnight(d + Duration::days(days)) } else { start + len };
            out.push(Event { id: format!("{}@{}", e.id, d.format("%Y%m%d")), start, end, skip: vec![], ..e.clone() });
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| b.all_day.cmp(&a.all_day)).then_with(|| a.title.cmp(&b.title)));
    out
}

/// What a quick-add line means.
#[derive(Clone, Debug, PartialEq)]
pub enum Quick {
    Event(Event),
    Todo { text: String, due: Option<NaiveDate> },
}
/// Parses "Dentist 3pm", "Lunch tomorrow 12-13", "buy milk".
pub fn parse_quick(line: &str, day: NaiveDate, now: DateTime<Local>) -> Quick {
    quick::parse(line, day, now, style())
}

/// Reading order of dates and times, from the settings and the system's date format.
pub fn style() -> Style {
    static MONTH_FIRST: OnceLock<bool> = OnceLock::new();
    let month_first = *MONTH_FIRST.get_or_init(|| {
        use windows::Win32::System::Registry::*;
        use windows::core::w;
        let mut buf = [0u16; 8];
        let mut n = size_of_val(&buf) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\International"), w!("iDate"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) };
        r.is_err() || buf[0] == b'0' as u16
    });
    Style { h24: config::get().time_24h, month_first }
}

/// "Today", "Tomorrow", "Fri", "Fri, Dec 18", "Dec 18, 2027".
pub fn day_label(d: NaiveDate, today: NaiveDate) -> String {
    match (d - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => d.format("%a").to_string(),
        _ if d.year() == today.year() || (d - today).num_days().abs() < 180 => d.format("%a, %b %-d").to_string(),
        _ => d.format("%b %-d, %Y").to_string(),
    }
}

// ---- service ----

pub enum CalCmd {
    Save(Vec<Event>),
    /// Refresh the feeds now.
    Refresh,
    /// Settings changed.
    Config,
    Fetched(String, Result<Fetch, String>),
}
pub static CMD: Chan<CalCmd> = Chan::new();

pub enum Fetch {
    Same,
    New(Cached),
}
/// Copy of a feed kept for offline starts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Cached {
    etag: String,
    modified: String,
    body: String,
}

struct Feed {
    url: String,
    events: Vec<Event>,
    etag: String,
    modified: String,
    next: Instant,
    busy: bool,
    fails: u32,
}

const FILE: &str = "calendar.json";
const REFRESH: u64 = 15 * 60;
const MAX_FEED: u64 = 32 << 20;
/// First reminder, before the start.
const AHEAD: i64 = 10;

/// All-day events keep their date when the computer's time zone changes.
#[derive(Deserialize)]
struct Stored {
    start: DateTime<FixedOffset>,
    end: DateTime<FixedOffset>,
    #[serde(flatten)]
    rest: serde_json::Value,
}
/// Sets a data file that cannot be read aside, so that the next save does not replace it.
pub(super) fn keep_broken<T: serde::de::DeserializeOwned>(name: &str) {
    let p = config::dir().join(name);
    if let Ok(b) = std::fs::read(&p)
        && let Err(e) = serde_json::from_slice::<T>(&b)
    {
        crate::log!("{name}: {e}");
        let _ = std::fs::rename(&p, p.with_extension("json.bad"));
    }
}
fn load() -> Vec<Event> {
    keep_broken::<Vec<serde_json::Value>>(FILE);
    let raw: Vec<serde_json::Value> = config::load_json(FILE);
    raw.into_iter()
        .filter_map(|v| {
            let s: Stored = serde_json::from_value(v.clone()).ok()?;
            let mut e: Event = serde_json::from_value(v).ok()?;
            if s.rest.get("all_day").and_then(|b| b.as_bool()) == Some(true) {
                e.start = zones::midnight(s.start.date_naive());
                e.end = zones::midnight(s.end.date_naive());
            }
            Some(e)
        })
        .collect()
}

fn cache_name(url: &str) -> String {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    format!("feed-{:016x}.json", h.finish())
}

/// Error text without the address, which is a secret.
fn explain(e: ureq::Error) -> String {
    match e {
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => "bad address".into(),
        e => e.to_string(),
    }
}
fn fetch(url: &str, etag: &str, modified: &str) -> Result<Fetch, String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let u = match url.split_once("://") {
        Some((s, r)) if s.eq_ignore_ascii_case("webcal") || s.eq_ignore_ascii_case("webcals") => format!("https://{r}"),
        _ => url.to_string(),
    };
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    let mut q = ureq::get(&u)
        .config()
        .tls_config(tls)
        .timeout_global(Some(std::time::Duration::from_secs(45)))
        .http_status_as_error(false)
        .build()
        .header("Accept", "text/calendar, */*;q=0.5");
    if !etag.is_empty() {
        q = q.header("If-None-Match", etag);
    }
    if !modified.is_empty() {
        q = q.header("If-Modified-Since", modified);
    }
    let mut r = q.call().map_err(explain)?;
    match r.status().as_u16() {
        304 => return Ok(Fetch::Same),
        200 => {}
        n => return Err(format!("HTTP {n}")),
    }
    let head = |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (etag, modified) = (head("etag"), head("last-modified"));
    let body = r.body_mut().with_config().limit(MAX_FEED).read_to_vec().map_err(explain)?;
    Ok(Fetch::New(Cached { etag, modified, body: String::from_utf8_lossy(&body).into_owned() }))
}

pub fn start() {
    super::spawn("calendar", run);
}

fn run() {
    let rx = CMD.open();
    let mut today = Local::now().date_naive();
    let mut local = load();
    {
        let l = local.clone();
        bus::post(move |s| {
            let c = &mut s.calendar;
            let early = std::mem::replace(&mut c.local, l);
            let any = !early.is_empty();
            c.local.extend(early);
            c.today = Some(today);
            c.rebuild();
            if any {
                c.save();
            }
        });
    }
    let mut feeds: Vec<Feed> = vec![];
    let mut all = vec![];
    let (mut configure, mut merge) = (true, true);
    let mut publish = false;
    let mut last = Local::now();
    loop {
        let now = Local::now();
        if now.date_naive() != today {
            today = now.date_naive();
            for f in &mut feeds {
                f.events = expand(&f.url, today).unwrap_or_default().0;
            }
            (publish, merge) = (true, true);
        }
        if std::mem::take(&mut configure) {
            let urls: Vec<String> = config::get().calendar.ics.iter().map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).collect();
            let before = feeds.len();
            feeds.retain(|f| urls.contains(&f.url));
            publish |= feeds.len() != before;
            for u in urls {
                if !feeds.iter().any(|f| f.url == u) {
                    let (events, c) = expand(&u, today).unwrap_or_default();
                    publish |= !events.is_empty();
                    feeds.push(Feed { url: u, events, etag: c.etag, modified: c.modified, next: Instant::now(), busy: false, fails: 0 });
                }
            }
            merge |= publish;
            clean(&feeds);
        }
        for f in feeds.iter_mut().filter(|f| !f.busy && f.next <= Instant::now()) {
            f.busy = true;
            let (url, etag, modified) = (f.url.clone(), f.etag.clone(), f.modified.clone());
            super::spawn("calendar feed", move || {
                let r = std::panic::catch_unwind(|| fetch(&url, &etag, &modified)).unwrap_or_else(|_| Err("failed".into()));
                CMD.send(CalCmd::Fetched(url, r));
            });
        }
        if std::mem::take(&mut publish) {
            let mut seen = HashSet::new();
            let remote: Vec<Event> = feeds.iter().flat_map(|f| &f.events).filter(|e| seen.insert(&e.id)).cloned().collect();
            let failed = feeds.iter().filter(|f| f.fails > 0).count();
            bus::post(move |s| {
                let c = &mut s.calendar;
                (c.remote, c.failed, c.today) = (remote, failed, Some(today));
                c.rebuild();
            });
        }
        if std::mem::take(&mut merge) {
            let remote: Vec<Event> = feeds.iter().flat_map(|f| &f.events).cloned().collect();
            all = merged(&local, &remote, today);
        }

        let (due, next) = reminders(&all, last, now);
        last = now;
        if let Some(n) = due {
            bus::post(move |s| {
                if !s.notes.dnd {
                    s.notes.popup = Some((n, s.time + 8.0));
                }
            });
        }
        // Waits do not advance while the computer sleeps, so stay short of the target near one.
        let mut wait = match next.map(|t| (t - now).to_std().unwrap_or_default()) {
            Some(d) if d.as_secs() < 86_400 => d.min(std::time::Duration::from_secs(60)),
            _ => std::time::Duration::from_secs(900),
        };
        for f in feeds.iter().filter(|f| !f.busy) {
            wait = wait.min(f.next.saturating_duration_since(Instant::now()));
        }
        match rx.recv_timeout(wait + std::time::Duration::from_millis(20)) {
            Ok(CalCmd::Save(v)) => {
                config::save_json(FILE, &v);
                local = v;
                merge = true;
            }
            Ok(CalCmd::Refresh) => feeds.iter_mut().for_each(|f| f.next = Instant::now()),
            Ok(CalCmd::Config) => configure = true,
            Ok(CalCmd::Fetched(url, r)) => {
                let i = feeds.iter().position(|f| f.url == url);
                let Some(f) = feeds.iter_mut().find(|f| f.url == url) else { continue };
                f.busy = false;
                let failed = f.fails > 0;
                let ok = match r {
                    Ok(Fetch::Same) => Ok(()),
                    Ok(Fetch::New(c)) => match ics::Feed::parse(c.body.as_bytes()) {
                        Some(p) => {
                            let (a, b) = ics::window(today);
                            let events = p.expand(a, b);
                            if events != f.events {
                                f.events = events;
                                (publish, merge) = (true, true);
                            }
                            (f.etag, f.modified) = (c.etag.clone(), c.modified.clone());
                            config::save_json(&cache_name(&url), &c);
                            Ok(())
                        }
                        None => Err("not a calendar".to_string()),
                    },
                    Err(e) => Err(e),
                };
                let secs = match ok {
                    Ok(()) => {
                        f.fails = 0;
                        REFRESH
                    }
                    Err(e) => {
                        if !failed {
                            crate::log!("calendar feed {}: {e}", i.unwrap_or(0) + 1);
                        }
                        f.fails += 1;
                        (60 << (f.fails - 1).min(4)).min(REFRESH)
                    }
                };
                f.next = Instant::now() + std::time::Duration::from_secs(secs);
                publish |= failed != (f.fails > 0);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Events of a feed from its cached copy.
fn expand(url: &str, today: NaiveDate) -> Option<(Vec<Event>, Cached)> {
    let mut c: Cached = config::load_json(&cache_name(url));
    let feed = ics::Feed::parse(c.body.as_bytes())?;
    c.body = String::new();
    let (a, b) = ics::window(today);
    Some((feed.expand(a, b), c))
}
/// Deletes copies of feeds that are no longer subscribed to.
fn clean(feeds: &[Feed]) {
    let keep: Vec<PathBuf> = feeds.iter().map(|f| config::dir().join(cache_name(&f.url))).collect();
    let Ok(dir) = std::fs::read_dir(config::dir()) else { return };
    for p in dir.flatten().map(|e| e.path()) {
        let ours = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("feed-") && n.ends_with(".json"));
        if ours && !keep.contains(&p) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The popup for what came due after `last`, and when to look again.
fn reminders(events: &[Event], last: DateTime<Local>, now: DateTime<Local>) -> (Option<Note>, Option<DateTime<Local>>) {
    let mut due: Vec<(&Event, bool)> = vec![];
    let mut next: Option<DateTime<Local>> = None;
    for e in events.iter().filter(|e| !e.all_day && e.start > now - Duration::minutes(5)) {
        if e.start > now + Duration::days(2) {
            break;
        }
        let ahead = e.start - Duration::minutes(AHEAD);
        for t in [ahead, e.start] {
            if t > now {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        let hit = |t: DateTime<Local>| last < t && t <= now;
        if hit(e.start) || (hit(ahead) && e.start > now) {
            if !due.iter().any(|d| d.0.title == e.title && d.0.start == e.start) {
                due.push((e, e.start <= now));
            }
        }
    }
    let note = due.first().map(|(e, started)| {
        let clock = |t: DateTime<Local>| if config::get().time_24h { t.format("%H:%M").to_string() } else { t.format("%-I:%M %p").to_string() };
        let mins = ((e.start - now).num_seconds() as f64 / 60.0).ceil() as i64;
        let mut body = if *started { format!("Now, until {}", clock(e.end)) } else { format!("In {mins} min, {}", clock(e.start)) };
        if *started && e.end == e.start {
            body = "Now".into();
        }
        if !e.location.is_empty() {
            body += &format!(" \u{b7} {}", e.location);
        }
        let title = due.iter().map(|d| d.0.title.as_str()).collect::<Vec<_>>().join(", ");
        Note { id: 0xCA1E_0000 | (e.start.timestamp() as u32 & 0xFFFF), app: "Calendar".into(), app_id: "topbar.calendar".into(), title, body, at: Some(now), ..Default::default() }
    });
    (note, next)
}

pub fn demo() -> Calendar {
    use chrono::TimeZone;
    let e = |d: u32, mo: u32, h, m, title: &str| {
        let start = Local.with_ymd_and_hms(2026, mo, d, h, m, 0).unwrap();
        Event { id: format!("{mo}-{d}-{h}"), title: title.into(), start, end: start + Duration::minutes(45), ..Default::default() }
    };
    let day = |d: u32, n: i64, title: &str| {
        let start = NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        Event { id: format!("day{d}"), title: title.into(), start: zones::midnight(start), end: zones::midnight(start + Duration::days(n)), all_day: true, ..Default::default() }
    };
    let local = vec![
        e(1, 12, 9, 30, "Standup"),
        e(1, 12, 19, 30, "Dinner with Sam"),
        e(1, 12, 20, 45, "Call home"),
        e(1, 12, 22, 0, "Backup"),
        e(29, 11, 11, 0, "Brunch"),
        e(30, 11, 10, 0, "Planning"),
        e(2, 12, 9, 30, "Standup"),
        e(2, 12, 16, 0, "1:1"),
        e(3, 12, 13, 0, "Dentist"),
        Event { repeat: "FREQ=WEEKLY;BYDAY=MO,WE".into(), ..e(7, 12, 18, 0, "Climbing") },
        day(11, 3, "Uppsala"),
        day(24, 3, "Holiday"),
    ];
    let remote = vec![
        Event { id: "review#1".into(), location: "Room 4".into(), remote: true, ..e(1, 12, 14, 0, "Design review") },
        Event { id: "review#2".into(), location: "Room 4".into(), remote: true, ..e(15, 12, 14, 0, "Design review") },
        Event { id: "lunch#1".into(), location: "Canteen".into(), remote: true, ..e(17, 12, 12, 0, "Team lunch") },
    ];
    let mut c = Calendar { local, remote, today: NaiveDate::from_ymd_opt(2026, 12, 1), ..Default::default() };
    c.rebuild();
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(d: u32, h: u32, m: u32) -> DateTime<Local> {
        zones::local(NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, m, 0).unwrap())
    }
    fn cal() -> Calendar {
        Calendar { today: NaiveDate::from_ymd_opt(2026, 12, 1), ..Default::default() }
    }
    fn ev(id: &str, start: DateTime<Local>, mins: i64, repeat: &str) -> Event {
        Event { id: id.into(), title: id.into(), start, end: start + Duration::minutes(mins), repeat: repeat.into(), ..Default::default() }
    }
    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn days_touched() {
        let mut c = cal();
        c.add(ev("late", t(4, 22, 0), 240, ""));
        c.add(ev("to midnight", t(4, 22, 0), 120, ""));
        c.add(Event { all_day: true, ..ev("trip", t(4, 0, 0), 24 * 60 * 2, "") });
        c.add(ev("moment", t(6, 0, 0), 0, ""));
        let names = |d| c.on(day(d)).iter().map(|e| e.title.clone()).collect::<Vec<_>>().join(",");
        assert_eq!(names(3), "");
        assert_eq!(names(4), "trip,late,to midnight");
        assert_eq!(names(5), "trip,late");
        assert_eq!(names(6), "moment");
        assert_eq!(c.counts(day(3), 5), [0, 3, 2, 1, 0]);
        assert_eq!(c.counts(day(5), 1), [2]);
    }
    #[test]
    fn one_of_a_series() {
        let mut c = cal();
        let id = c.add(ev("a", t(1, 9, 30), 15, "FREQ=DAILY;COUNT=4"));
        assert_eq!(id, "a@20261201");
        c.remove("a@20261202");
        assert_eq!(c.counts(day(1), 5), [1, 0, 1, 1, 0]);
        let e = Event { title: "moved".into(), start: t(3, 11, 0), end: t(3, 11, 15), ..c.get("a@20261203").unwrap().clone() };
        let id = c.update("a@20261203", e, false);
        assert_eq!(c.get(&id).unwrap().repeat, "");
        assert_eq!(c.on(day(3)).len(), 1);
        assert_eq!(c.on(day(3))[0].title, "moved");
        assert_eq!(c.on(day(4))[0].title, "a");
        c.remove_all("a@20261204");
        assert_eq!(c.events.len(), 1);
    }
    #[test]
    fn whole_series() {
        let mut c = cal();
        c.add(ev("a", t(1, 9, 30), 15, "FREQ=WEEKLY;BYDAY=TU;COUNT=3"));
        c.remove("a@20261208");
        let old = c.get("a@20261215").unwrap().clone();
        c.update("a@20261215", Event { start: t(16, 10, 0), end: t(16, 10, 30), ..old }, true);
        let got: Vec<String> = c.events.iter().map(|e| e.start.format("%d %H:%M").to_string()).collect();
        assert_eq!(got, ["02 10:00", "16 10:00"]);
        assert_eq!(c.local[0].repeat, "FREQ=WEEKLY;BYDAY=WE;COUNT=3");
    }
    #[test]
    fn ids_stay_unique() {
        let mut c = cal();
        c.add(ev("a", t(1, 9, 0), 15, ""));
        c.add(ev("a", t(2, 9, 0), 15, ""));
        c.add(ev("", t(3, 9, 0), 15, ""));
        assert_eq!(c.local.iter().map(|e| &e.id).collect::<HashSet<_>>().len(), 3);
    }
    #[test]
    fn stored_form() {
        let e = Event { all_day: true, ..ev("trip", t(4, 0, 0), 1440, "FREQ=YEARLY") };
        let v: Event = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(v, e);
        let old: Event = serde_json::from_str(r#"{"id":"1","title":"x","start":"2026-12-01T09:00:00Z","end":"2026-12-01T10:00:00Z"}"#).unwrap();
        assert!(old.repeat.is_empty() && !old.all_day);
    }
    #[test]
    fn reminder_times() {
        let events = [Event { all_day: true, ..ev("day", t(1, 0, 0), 1440, "") }, ev("a", t(1, 9, 30), 15, ""), ev("b", t(1, 9, 30), 15, "")];
        let r = |last, now| {
            let (n, next) = reminders(&events, last, now);
            (n.map(|n| (n.title, n.body.split([',', ' ']).next().unwrap().to_string())), next)
        };
        assert_eq!(r(t(1, 9, 0), t(1, 9, 1)), (None, Some(t(1, 9, 20))));
        assert_eq!(r(t(1, 9, 19), t(1, 9, 20)), (Some(("a, b".into(), "In".into())), Some(t(1, 9, 30))));
        assert_eq!(r(t(1, 9, 20), t(1, 9, 21)), (None, Some(t(1, 9, 30))));
        assert_eq!(r(t(1, 9, 29), t(1, 9, 30)), (Some(("a, b".into(), "Now".into())), None));
        // Woken from sleep past the start, then far past it.
        assert_eq!(r(t(1, 8, 0), t(1, 9, 33)).0.unwrap().1, "Now");
        assert_eq!(r(t(1, 8, 0), t(1, 9, 40)), (None, None));
    }
    /// Answers one request per item: status line, headers and body for the request it got.
    fn serve(answers: Vec<fn(&str) -> String>) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap().to_string();
        let h = std::thread::spawn(move || {
            for f in answers {
                let (mut c, _) = l.accept().unwrap();
                let mut buf = vec![];
                let mut part = [0u8; 1024];
                // A TLS greeting (22) is answered in plain text at once.
                while buf.first() != Some(&22) && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut part) {
                        Ok(n) if n > 0 => buf.extend(&part[..n]),
                        _ => break,
                    }
                }
                let _ = c.write_all(f(&String::from_utf8_lossy(&buf).to_lowercase()).as_bytes());
            }
        });
        (at, h)
    }
    const ICS: &str =
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Standup\r\nDTSTART:20200101T093000Z\r\nDTEND:20200101T094500Z\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    fn page(req: &str) -> String {
        if req.contains("if-none-match: \"v1\"") {
            return "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".into();
        }
        format!("HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ICS}", ICS.len())
    }
    fn missing(_: &str) -> String {
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
    }
    fn login(_: &str) -> String {
        "HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>".into()
    }

    #[test]
    fn fetching() {
        let (at, h) = serve(vec![page, page, missing]);
        let url = format!("http://{at}/cal.ics?key=secret");
        let Ok(Fetch::New(c)) = fetch(&url, "", "") else { panic!() };
        assert_eq!((c.etag.as_str(), c.body.as_str()), ("\"v1\"", ICS));
        assert!(matches!(fetch(&url, &c.etag, ""), Ok(Fetch::Same)));
        assert_eq!(fetch(&url, "", "").err().unwrap(), "HTTP 404");
        h.join().unwrap();
        let e = fetch(&url, "", "").err().unwrap();
        assert!(!e.contains("secret"), "{e}");
        // Reaches the system's TLS, which turns this server down.
        let (at, h) = serve(vec![login]);
        let e = fetch(&format!("webcal://{at}/secret"), "", "").err().unwrap();
        assert!(!e.contains("secret") && !e.to_lowercase().contains("provider"), "{e}");
        println!("{e}");
        h.join().unwrap();
    }
    /// The whole service against a local server, in a data folder of its own. Run alone:
    /// it sets TOPBAR_HOME for the process.
    #[test]
    #[ignore]
    fn service() {
        let home = std::env::temp_dir().join(format!("topbar-test-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        unsafe { std::env::set_var("TOPBAR_HOME", &home) };
        let (at, h) = serve(vec![page, page, login, missing, page]);
        std::fs::write(home.join("config.toml"), format!("[calendar]\nics = [\"http://{at}/a.ics\"]\n")).unwrap();
        std::fs::write(home.join(FILE), "{ broken").unwrap();
        std::fs::write(home.join("feed-0.json"), "{}").unwrap();
        let rx = bus::init();
        let mut s = crate::state::State::empty(config::get());
        start();
        let mut until = |what: &str, ok: &dyn Fn(&crate::state::State) -> bool| {
            let t = Instant::now();
            while !ok(&s) {
                assert!(t.elapsed().as_secs() < 10, "{what}");
                if let Ok(f) = rx.recv_timeout(std::time::Duration::from_millis(50)) {
                    f(&mut s);
                }
            }
        };
        until("events", &|s| s.calendar.events.len() > 400);
        assert!(home.join("calendar.json.bad").exists() && !home.join("feed-0.json").exists());
        let files = || std::fs::read_dir(&home).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("feed-")).count();
        assert_eq!(files(), 1);
        let settle = || std::thread::sleep(std::time::Duration::from_millis(400));
        // Unchanged, then a page that is no calendar, an error, and good again.
        CMD.send(CalCmd::Refresh);
        settle();
        CMD.send(CalCmd::Refresh);
        until("failed", &|s| s.calendar.failed == 1 && s.calendar.events.len() > 400);
        CMD.send(CalCmd::Refresh);
        settle();
        CMD.send(CalCmd::Refresh);
        until("recovered", &|s| s.calendar.failed == 0);
        h.join().unwrap();
        // An event of our own is saved and reminds.
        let start = Local::now() + Duration::seconds(2);
        CMD.send(CalCmd::Save(vec![Event { id: "x".into(), title: "x".into(), start, end: start + Duration::minutes(5), ..Default::default() }]));
        until("reminder", &|s| s.notes.popup.as_ref().is_some_and(|p| p.0.title == "x" && p.0.app == "Calendar"));
        assert_eq!(load().len(), 1);
        config::update(|c| c.calendar.ics.clear());
        until("unsubscribed", &|s| s.calendar.events.iter().all(|e| !e.remote));
        settle();
        assert_eq!(files(), 0);
        std::fs::remove_dir_all(&home).unwrap();
    }
    #[test]
    fn labels() {
        let l = |d| day_label(d, day(1));
        assert_eq!([l(day(1)), l(day(2)), l(day(4)), l(day(18))], ["Today", "Tomorrow", "Fri", "Fri, Dec 18"]);
        assert_eq!(l(NaiveDate::from_ymd_opt(2028, 1, 5).unwrap()), "Jan 5, 2028");
    }
}
