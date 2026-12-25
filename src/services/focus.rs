//! Focus sessions: work and break phases in rounds, with the focused minutes of each day.
//!
//! UI code changes `State::focus` directly; `tick` runs every frame and at the end of each phase.
use super::timer::{Alarm, Sound, chime};
use crate::bus;
use crate::config::{self, FocusCfg};
use crate::state::State;
use chrono::{DateTime, Duration, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Focus {
    pub session: Option<Session>,
    /// Focused minutes per day.
    pub log: std::collections::BTreeMap<NaiveDate, u32>,
    /// When the last session ran through all its rounds.
    #[serde(skip)]
    pub done: Option<DateTime<Local>>,
}
/// The current phase; `started` and `ends` move along when it is resumed after a pause.
#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct Session {
    pub started: DateTime<Local>,
    pub ends: DateTime<Local>,
    pub on_break: bool,
    pub round: u32,
    pub paused_s: Option<u32>,
}

const FILE: &str = "focus.json";
/// A phase that ended longer ago than this (the PC slept) ends the session.
const LATE_MIN: i64 = 5;

impl Session {
    pub fn total(&self) -> f32 {
        ((self.ends - self.started).num_milliseconds() as f32 / 1000.0).max(1.0)
    }
    pub fn left(&self, now: DateTime<Local>) -> f32 {
        self.paused_s.map_or_else(|| ((self.ends - now).num_milliseconds() as f32 / 1000.0).max(0.0), |p| p as f32)
    }
    /// Fraction of the phase still left, 0..1.
    pub fn frac(&self, now: DateTime<Local>) -> f32 {
        (self.left(now) / self.total()).clamp(0.0, 1.0)
    }
    fn phase(now: DateTime<Local>, on_break: bool, round: u32, c: &FocusCfg) -> Session {
        let min = if on_break { c.break_min } else { c.work_min }.clamp(1, 600);
        Session { started: now, ends: now + Duration::minutes(min as i64), on_break, round, paused_s: None }
    }
    fn focused_s(&self, now: DateTime<Local>) -> i64 {
        if self.on_break { 0 } else { (self.total() - self.left(now)).max(0.0).round() as i64 }
    }
}

impl Focus {
    pub fn begin(&mut self, now: DateTime<Local>, c: &FocusCfg) {
        self.done = None;
        self.session = Some(Session::phase(now, false, 1, c));
    }
    pub fn toggle_pause(&mut self, now: DateTime<Local>) {
        let Some(s) = &mut self.session else { return };
        match s.paused_s.take() {
            Some(p) => {
                let len = s.ends - s.started;
                s.ends = now + Duration::seconds(p as i64);
                s.started = s.ends - len;
            }
            None => s.paused_s = Some(s.left(now).ceil() as u32),
        }
    }
    /// Ends the session, keeping the minutes so far.
    pub fn finish(&mut self, now: DateTime<Local>) {
        if let Some(s) = self.session.take() {
            self.credit(s.focused_s(now), now);
        }
    }
    /// On to the next phase; the session ends after the last work phase.
    pub fn skip(&mut self, now: DateTime<Local>, c: &FocusCfg) -> Option<Sound> {
        let s = self.session.take()?;
        self.credit(s.focused_s(now), now);
        if !s.on_break && s.round >= c.rounds.max(1) {
            self.done = Some(now);
            return Some(Sound::Done);
        }
        let round = s.round + s.on_break as u32;
        self.session = Some(Session::phase(now, !s.on_break, round, c));
        Some(if s.on_break { Sound::Work } else { Sound::Break })
    }
    /// Adds focused time that ended at `end`, split at midnight.
    fn credit(&mut self, secs: i64, end: DateTime<Local>) {
        let day = end.date_naive();
        let since_midnight = end.time().signed_duration_since(chrono::NaiveTime::MIN).num_seconds();
        let today = secs.min(since_midnight);
        for (day, secs) in [(Some(day), today), (day.pred_opt(), secs - today)] {
            let min = ((secs + 30) / 60) as u32;
            if let (Some(day), 1..) = (day, min) {
                *self.log.entry(day).or_default() += min;
            }
        }
    }
    /// Minutes focused on a day, including the running phase.
    pub fn minutes(&self, day: NaiveDate, now: DateTime<Local>) -> u32 {
        let live = self.session.as_ref().filter(|_| day == now.date_naive()).map_or(0, |s| s.focused_s(now) / 60);
        self.log.get(&day).copied().unwrap_or(0) + live as u32
    }

    fn advance(&mut self, now: DateTime<Local>, c: &FocusCfg) -> Option<Sound> {
        let s = self.session.as_ref()?;
        if s.paused_s.is_some() || s.ends > now {
            return None;
        }
        if now - s.ends > Duration::minutes(LATE_MIN) {
            let (secs, end) = (s.focused_s(now), s.ends);
            self.session = None;
            self.credit(secs, end);
            return None;
        }
        self.skip(now, c)
    }
    fn stamp(&self) -> u64 {
        let mut h = DefaultHasher::new();
        (&self.session, &self.log).hash(&mut h);
        h.finish()
    }
}

static ALARM: Alarm = Alarm::new();

thread_local! {
    /// Stamp of what is on disk; `None` until loaded.
    static SAVED: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Brings the session up to `s.now`. Cheap; runs every frame.
pub fn tick(s: &mut State) {
    let cfg = s.cfg.clone();
    if let Some(sound) = s.focus.advance(s.now, &cfg.focus) {
        chime(s, sound);
    }
    if s.demo {
        return;
    }
    ALARM.set(s.focus.session.as_ref().filter(|q| q.paused_s.is_none()).map(|q| q.ends));
    let stamp = s.focus.stamp();
    if SAVED.get().is_some_and(|old| old != stamp) {
        SAVED.set(Some(stamp));
        config::save_json(FILE, &s.focus);
    }
}

pub fn start() {
    ALARM.start("focus", tick);
    let f: Focus = config::load_json(FILE);
    bus::post(move |s| {
        SAVED.set(Some(f.stamp()));
        s.focus = f;
        tick(s);
    });
}

pub fn demo() -> Focus {
    let day = |d| NaiveDate::from_ymd_opt(2026, 11, d).unwrap_or_default();
    let mut log: std::collections::BTreeMap<_, _> = [(25, 75), (26, 125), (27, 50), (28, 0), (29, 25), (30, 150)].map(|(d, m)| (day(d), m)).into();
    log.insert(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap_or_default(), 50);
    Focus { log, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 1, h, m, 0).unwrap()
    }
    fn cfg() -> FocusCfg {
        FocusCfg { work_min: 25, break_min: 5, rounds: 2, ..Default::default() }
    }
    fn log(f: &Focus) -> Vec<u32> {
        f.log.values().copied().collect()
    }

    #[test]
    fn runs_all_rounds() {
        let (mut f, c) = (Focus::default(), cfg());
        f.begin(at(10, 0), &c);
        assert_eq!(f.advance(at(10, 24), &c), None);
        assert_eq!(f.advance(at(10, 25), &c), Some(Sound::Break));
        assert!(f.session.as_ref().unwrap().on_break);
        assert_eq!(f.advance(at(10, 30), &c), Some(Sound::Work));
        assert_eq!(f.session.as_ref().unwrap().round, 2);
        assert_eq!(f.advance(at(10, 55), &c), Some(Sound::Done));
        assert!(f.session.is_none() && f.done.is_some());
        assert_eq!(log(&f), [50]);
    }

    #[test]
    fn pause_keeps_the_phase_length() {
        let (mut f, c) = (Focus::default(), cfg());
        f.begin(at(10, 0), &c);
        f.toggle_pause(at(10, 10));
        assert_eq!(f.advance(at(11, 0), &c), None);
        assert_eq!(f.minutes(at(11, 0).date_naive(), at(11, 0)), 10);
        f.toggle_pause(at(11, 0));
        let s = f.session.as_ref().unwrap();
        assert_eq!((s.left(at(11, 0)), s.total(), s.ends), (900.0, 1500.0, at(11, 15)));
        f.finish(at(11, 5));
        assert_eq!(log(&f), [15]);
    }

    #[test]
    fn skipping_credits_only_time_spent() {
        let (mut f, c) = (Focus::default(), cfg());
        f.begin(at(10, 0), &c);
        f.skip(at(10, 7), &c);
        f.skip(at(10, 8), &c);
        assert_eq!(log(&f), [7]);
        assert_eq!(f.session.as_ref().unwrap().round, 2);
    }

    #[test]
    fn sleeping_through_a_phase_ends_the_session() {
        let (mut f, c) = (Focus::default(), cfg());
        f.begin(at(10, 0), &c);
        assert_eq!(f.advance(at(14, 0), &c), None);
        assert!(f.session.is_none());
        assert_eq!(log(&f), [25]);
    }

    #[test]
    fn splits_at_midnight() {
        let mut f = Focus::default();
        f.credit(25 * 60, at(0, 10));
        assert_eq!(log(&f), [15, 10]);
    }
}
