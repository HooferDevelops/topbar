//! Countdown timers and a stopwatch. Times are wall-clock so they survive sleep and restarts.
//!
//! UI code changes `State::timers` directly; `tick` runs every frame and at each deadline and does the
//! rest: ringing, saving and waking up in time.
use crate::bus::{self, Chan};
use crate::config;
use crate::state::State;
use chrono::{DateTime, Duration, Local};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Timers {
    pub items: Vec<Timer>,
    pub watch: Stopwatch,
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
#[derive(Clone, Debug, Default, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Stopwatch {
    /// Set while running.
    pub since: Option<DateTime<Local>>,
    /// Milliseconds counted before `since`.
    pub before_ms: i64,
    /// When it was last paused.
    pub stopped: Option<DateTime<Local>>,
    /// Total at each lap in milliseconds, oldest first.
    pub laps: Vec<i64>,
}

const FILE: &str = "timers.json";
/// A ring stops by itself after this long.
const RING_S: i64 = 60;
/// Timers that ran out longer ago than this while the bar was not running are dropped silently.
const STALE_H: i64 = 1;
pub const SNOOZE_S: u32 = 300;
pub const MAX_S: u32 = 100 * 3600 - 1;

impl Timer {
    pub fn left(&self, now: DateTime<Local>) -> f32 {
        self.paused.map_or_else(|| ((self.ends - now).num_milliseconds() as f32 / 1000.0).max(0.0), |p| p as f32)
    }
    /// Fraction of the time still left, 0..1.
    pub fn frac(&self, now: DateTime<Local>) -> f32 {
        (self.left(now) / self.total_s.max(1) as f32).clamp(0.0, 1.0)
    }
    pub fn toggle_pause(&mut self, now: DateTime<Local>) {
        match self.paused.take() {
            Some(p) => self.ends = now + Duration::seconds(p as i64),
            None if self.ringing => {}
            None => self.paused = Some(self.left(now).ceil() as u32),
        }
    }
    pub fn add(&mut self, secs: u32, now: DateTime<Local>) {
        if self.ringing {
            self.snooze(secs, now);
            return;
        }
        let secs = secs.min(MAX_S.saturating_sub(self.left(now).ceil() as u32));
        match &mut self.paused {
            Some(p) => *p += secs,
            None => self.ends += Duration::seconds(secs as i64),
        }
        self.total_s = self.total_s.saturating_add(secs);
    }
    pub fn snooze(&mut self, secs: u32, now: DateTime<Local>) {
        (self.ringing, self.paused, self.total_s, self.ends) = (false, None, secs, now + Duration::seconds(secs as i64));
    }
    /// What it is called: the label, or how long it was set for.
    pub fn name(&self) -> String {
        if self.label.is_empty() { human(self.total_s) } else { self.label.clone() }
    }
}

impl Timers {
    /// The timer to show in the island: ringing first, then running, then soonest.
    pub fn front(&self, now: DateTime<Local>) -> Option<&Timer> {
        let key = |t: &Timer| (!t.ringing, t.paused.is_some());
        self.items.iter().min_by(|a, b| key(a).cmp(&key(b)).then(a.left(now).total_cmp(&b.left(now))))
    }
    pub fn get(&mut self, id: u64) -> Option<&mut Timer> {
        self.items.iter_mut().find(|t| t.id == id)
    }
    pub fn start(&mut self, secs: u32, label: &str, now: DateTime<Local>) -> u64 {
        let id = self.next_id();
        let total_s = secs.clamp(1, MAX_S);
        self.items.push(Timer { id, label: label.trim().into(), total_s, ends: now + Duration::seconds(total_s as i64), paused: None, ringing: false });
        id
    }
    pub fn remove(&mut self, id: u64) {
        self.items.retain(|t| t.id != id);
    }
    fn next_id(&self) -> u64 {
        self.items.iter().map(|t| t.id).max().unwrap_or(0) + 1
    }

    /// Advances to `now`; returns when it next needs to run.
    fn advance(&mut self, now: DateTime<Local>) -> Option<DateTime<Local>> {
        for i in 1..self.items.len() {
            if self.items[..i].iter().any(|t| t.id == self.items[i].id) {
                self.items[i].id = self.next_id();
            }
        }
        for t in &mut self.items {
            if !t.ringing && t.paused.is_none() && t.ends <= now {
                t.ringing = true;
                // Late because the PC slept: still give it a whole ring.
                if now - t.ends > Duration::seconds(2) {
                    t.ends = now;
                }
            } else if t.ringing && t.ends > now {
                t.ends = now;
            }
        }
        let ring = Duration::seconds(RING_S);
        self.items.retain(|t| !t.ringing || now - t.ends < ring);
        self.items.iter().filter(|t| t.paused.is_none()).map(|t| if t.ringing { t.ends + ring } else { t.ends }).min()
    }
    fn stamp(&self) -> u64 {
        let mut h = DefaultHasher::new();
        for t in &self.items {
            (t.id, &t.label, t.total_s, t.ends, t.paused, t.ringing).hash(&mut h);
        }
        self.watch.hash(&mut h);
        h.finish()
    }
}

impl Stopwatch {
    pub fn ms(&self, now: DateTime<Local>) -> i64 {
        self.before_ms + self.since.map_or(0, |s| (now - s).num_milliseconds().max(0))
    }
    pub fn running(&self) -> bool {
        self.since.is_some()
    }
    pub fn idle(&self) -> bool {
        self.since.is_none() && self.before_ms == 0
    }
    pub fn toggle(&mut self, now: DateTime<Local>) {
        let ms = self.ms(now);
        (self.since, self.stopped) = if self.running() { (None, Some(now)) } else { (Some(now), None) };
        self.before_ms = ms;
    }
    pub fn lap(&mut self, now: DateTime<Local>) {
        if self.running() {
            self.laps.push(self.ms(now));
        }
    }
    /// Duration of lap `i`.
    pub fn split(&self, i: usize) -> i64 {
        self.laps[i] - if i > 0 { self.laps[i - 1] } else { 0 }
    }
}

// ---- text ----

/// "10" (minutes), "1:30", "1:05:00", "90s", "1h 15m", "1h15", "1.5h", "20 min". Seconds.
pub fn parse(s: &str) -> Option<u32> {
    let s = s.trim().to_lowercase().replace(',', ".");
    if s.is_empty() {
        return None;
    }
    let secs = if s.contains(':') {
        let parts: Vec<&str> = s.split(':').map(str::trim).collect();
        if parts.len() > 3 {
            return None;
        }
        let mut total = 0.0;
        for (i, p) in parts.iter().enumerate() {
            let v: u32 = if p.is_empty() { 0 } else { p.parse().ok()? };
            if i > 0 && v > 59 {
                return None;
            }
            total = total * 60.0 + v as f64;
        }
        total
    } else {
        let (mut total, mut rest, mut unit) = (0.0, s.as_str(), None);
        while !rest.is_empty() {
            let n = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
            let v: f64 = rest[..n].parse().ok()?;
            rest = rest[n..].trim_start();
            let u = rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len());
            let k = match &rest[..u] {
                // A bare number continues with the next smaller unit: 1h15, 5m30.
                "" => match unit {
                    None => 60.0,
                    Some(k) if k > 1.0 => k / 60.0,
                    _ => return None,
                },
                "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
                "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
                "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
                _ => return None,
            };
            if unit.is_some_and(|p| k >= p) {
                return None;
            }
            unit = Some(k);
            total += v * k;
            rest = rest[u..].trim_start();
        }
        total
    };
    (1.0..=MAX_S as f64).contains(&secs.round()).then_some(secs.round() as u32)
}

/// "4:05" or "1:04:05"; a started second counts as whole, so a countdown shows 0:00 only when done.
pub fn clock(secs: f32) -> String {
    let s = secs.max(0.0).ceil() as u32;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}
/// "10 min", "1h 15m", "45 sec", "1:30".
pub fn human(secs: u32) -> String {
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s} sec"),
        (0, m, 0) => format!("{m} min"),
        (h, 0, 0) => format!("{h} h"),
        (h, m, 0) => format!("{h}h {m}m"),
        _ => clock(secs as f32),
    }
}

// ---- deadlines ----

/// Runs a function on the UI thread at a wall-clock time, or right after the PC wakes if it slept through it.
pub struct Alarm {
    ch: Chan<Option<DateTime<Local>>>,
    at: Mutex<Option<DateTime<Local>>>,
}
impl Alarm {
    pub const fn new() -> Alarm {
        Alarm { ch: Chan::new(), at: Mutex::new(None) }
    }
    pub fn set(&self, at: Option<DateTime<Local>>) {
        let mut cur = self.at.lock().unwrap_or_else(|e| e.into_inner());
        if *cur != at {
            *cur = at;
            self.ch.send(at);
        }
    }
    pub fn start(&'static self, name: &str, f: fn(&mut State)) {
        use std::sync::mpsc::RecvTimeoutError;
        let rx = self.ch.open();
        super::spawn(name, move || {
            let mut at: Option<DateTime<Local>> = None;
            loop {
                let Some(t) = at else {
                    match rx.recv() {
                        Ok(v) => at = v,
                        Err(_) => return,
                    }
                    continue;
                };
                let left = (t - Local::now()).to_std().unwrap_or_default();
                if left.is_zero() {
                    at = None;
                    bus::post(move |s| {
                        *self.at.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        // Frames stop while a full-screen app hides the bar.
                        s.now = s.now.max(Local::now());
                        f(s)
                    });
                    continue;
                }
                // Waits do not count time spent asleep, so look at the clock now and then.
                match rx.recv_timeout(left.min(std::time::Duration::from_secs(5))) {
                    Ok(v) => at = v,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
    }
}

static ALARM: Alarm = Alarm::new();

thread_local! {
    /// Stamp of what is on disk; `None` until loaded.
    static SAVED: Cell<Option<u64>> = const { Cell::new(None) };
    static RINGING: Cell<bool> = const { Cell::new(false) };
}

/// Brings the timers up to `s.now`. Cheap; runs every frame.
pub fn tick(s: &mut State) {
    let next = s.timers.advance(s.now);
    if s.demo {
        return;
    }
    ALARM.set(next);
    let ring = !s.audio.muted && s.timers.items.iter().any(|t| t.ringing);
    if RINGING.replace(ring) != ring {
        SOUND.send(if ring { Sound::Ring } else { Sound::Quiet });
    }
    let stamp = s.timers.stamp();
    if SAVED.get().is_some_and(|old| old != stamp) {
        SAVED.set(Some(stamp));
        config::save_json(FILE, &s.timers);
    }
}

pub fn start() {
    start_sound();
    ALARM.start("timer", tick);
    let mut t: Timers = config::load_json(FILE);
    let old = Local::now() - Duration::hours(STALE_H);
    t.items.retain(|t| t.paused.is_some() || t.ends > old);
    bus::post(move |s| {
        SAVED.set(Some(t.stamp()));
        s.timers = t;
        tick(s);
    });
}

pub fn demo() -> Timers {
    Timers::default()
}

// ---- chimes ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// Repeats until `Quiet`.
    Ring,
    Quiet,
    Work,
    Break,
    Done,
}
static SOUND: Chan<Sound> = Chan::new();

/// Plays a short chime unless the PC is muted.
pub fn chime(s: &State, sound: Sound) {
    if !s.demo && !s.audio.muted {
        SOUND.send(sound);
    }
}

fn start_sound() {
    use windows::Win32::Media::Audio::*;
    use windows::core::PCWSTR;
    let rx = SOUND.open();
    super::spawn("chime", move || {
        // PlaySound reads the buffers after returning, so they live forever.
        static WAVES: OnceLock<[Vec<u8>; 4]> = OnceLock::new();
        let mut ringing = false;
        while let Ok(snd) = rx.recv() {
            let w = WAVES.get_or_init(|| [Sound::Ring, Sound::Work, Sound::Break, Sound::Done].map(wave));
            let data = match snd {
                Sound::Quiet => {
                    ringing = false;
                    unsafe {
                        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
                    }
                    continue;
                }
                Sound::Ring => &w[0],
                _ if ringing => continue,
                Sound::Work => &w[1],
                Sound::Break => &w[2],
                Sound::Done => &w[3],
            };
            ringing |= snd == Sound::Ring;
            let repeat = if ringing { SND_LOOP } else { SND_FLAGS(0) };
            unsafe {
                let _ = PlaySoundW(PCWSTR(data.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT | repeat);
            }
        }
    });
}

const RATE: u32 = 44100;

/// A soft struck-bar sound as a WAV file: notes of (start s, Hz, level) in `len` seconds.
fn wave(s: Sound) -> Vec<u8> {
    let (len, notes): (f32, &[(f32, f32, f32)]) = match s {
        Sound::Ring => (2.6, &[(0.0, 659.26, 0.8), (0.16, 830.61, 0.9), (0.32, 987.77, 1.0), (0.64, 1318.51, 0.7)]),
        Sound::Work => (1.6, &[(0.0, 587.33, 0.8), (0.18, 880.0, 0.9)]),
        Sound::Break => (1.6, &[(0.0, 880.0, 0.8), (0.18, 659.26, 0.9)]),
        Sound::Done => (2.2, &[(0.0, 587.33, 0.8), (0.15, 739.99, 0.85), (0.30, 880.0, 0.9), (0.45, 1174.66, 0.8)]),
        Sound::Quiet => (0.0, &[]),
    };
    let n = (len * RATE as f32) as usize;
    let mut mix = vec![0.0f32; n];
    for &(at, hz, level) in notes {
        let from = (at * RATE as f32) as usize;
        for (i, out) in mix.iter_mut().skip(from).enumerate() {
            let t = i as f32 / RATE as f32;
            let part = |k: f32, a: f32, decay: f32| (std::f32::consts::TAU * hz * k * t).sin() * a * (-t * decay).exp();
            let attack = (t / 0.004).min(1.0);
            *out += attack * level * (part(1.0, 1.0, 5.0) + part(2.0, 0.22, 8.0) + part(3.93, 0.16, 18.0));
        }
    }
    let peak = mix.iter().fold(0.001f32, |a, v| a.max(v.abs()));
    let tail = 0.12 * RATE as f32;
    let data: Vec<u8> = mix
        .iter()
        .enumerate()
        .flat_map(|(i, v)| {
            let end = ((n - i) as f32 / tail).min(1.0);
            ((v / peak * 0.32 * end * i16::MAX as f32) as i16).to_le_bytes()
        })
        .collect();
    let mut w = Vec::with_capacity(44 + data.len());
    w.extend(b"RIFF");
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 2).to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t0() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap()
    }
    fn at(s: i64) -> DateTime<Local> {
        t0() + Duration::seconds(s)
    }

    #[test]
    fn parses_durations() {
        let ok = [
            ("10", 600),
            (" 1:30 ", 90),
            ("90s", 90),
            ("1h 15m", 4500),
            ("1h15", 4500),
            ("1h15m30", 4530),
            ("5m30", 330),
            ("5m 30s", 330),
            ("1.5h", 5400),
            ("1,5h", 5400),
            ("2.5", 150),
            ("20 min", 1200),
            ("1 Hour 5 Minutes", 3900),
            ("1:05:00", 3900),
            ("90:00", 5400),
            (":45", 45),
            ("3:", 180),
            ("0.5s", 1),
        ];
        for (s, v) in ok {
            assert_eq!(parse(s), Some(v), "{s}");
        }
        for s in ["", "0", "abc", "10x", "1:75", "1:2:3:4", "15m 1h", "5s 3", "h", "-5", "1.2.3", "100h", "1e5", "0:00", "10m 5m"] {
            assert_eq!(parse(s), None, "{s}");
        }
    }

    #[test]
    fn formats() {
        assert_eq!(clock(600.0), "10:00");
        assert_eq!(clock(599.2), "10:00");
        assert_eq!(clock(0.4), "0:01");
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(3845.0), "1:04:05");
        assert_eq!([45, 90, 600, 3600, 4500, 3661].map(human), ["45 sec", "1:30", "10 min", "1 h", "1h 15m", "1:01:01"]);
    }

    #[test]
    fn rings_then_stops() {
        let mut t = Timers::default();
        t.start(60, " Tea ", t0());
        assert_eq!(t.items[0].label, "Tea");
        assert_eq!(t.advance(at(30)), Some(at(60)));
        assert_eq!(t.advance(at(60)), Some(at(120)));
        assert!(t.items[0].ringing);
        t.advance(at(119));
        assert_eq!(t.items.len(), 1);
        assert_eq!(t.advance(at(120)), None);
        assert!(t.items.is_empty());
    }

    #[test]
    fn rings_a_full_minute_after_sleep() {
        let mut t = Timers::default();
        t.start(60, "", t0());
        assert_eq!(t.advance(at(7200)), Some(at(7260)));
        assert!(t.items[0].ringing);
        t.advance(at(7259));
        assert_eq!(t.items.len(), 1);
    }

    #[test]
    fn pause_snooze_add() {
        let mut t = Timers::default();
        let id = t.start(100, "", t0());
        t.get(id).unwrap().toggle_pause(at(40));
        assert_eq!(t.items[0].paused, Some(60));
        assert_eq!(t.advance(at(5000)), None);
        t.get(id).unwrap().add(60, at(5000));
        t.get(id).unwrap().toggle_pause(at(5000));
        assert_eq!(t.items[0].left(at(5000)), 120.0);
        assert_eq!(t.advance(at(5000)), Some(at(5120)));
        t.advance(at(5120));
        t.get(id).unwrap().snooze(SNOOZE_S, at(5130));
        assert_eq!(t.advance(at(5130)), Some(at(5430)));
        assert!(!t.items[0].ringing);
        t.get(id).unwrap().add(MAX_S, at(5130));
        assert!(t.items[0].left(at(5130)) <= MAX_S as f32);
    }

    #[test]
    fn front_prefers_ringing_then_running() {
        let mut t = Timers::default();
        let a = t.start(10, "", t0());
        let b = t.start(500, "", t0());
        t.get(a).unwrap().toggle_pause(t0());
        assert_eq!(t.front(t0()).unwrap().id, b);
        let c = t.start(900, "", t0());
        t.get(c).unwrap().ringing = true;
        assert_eq!(t.front(t0()).unwrap().id, c);
    }

    #[test]
    fn duplicate_ids_are_repaired() {
        let mut t = Timers::default();
        t.start(10, "", t0());
        let copy = t.items[0].clone();
        t.items.push(copy);
        t.advance(t0());
        assert_ne!(t.items[0].id, t.items[1].id);
    }

    #[test]
    fn stopwatch_counts_and_laps() {
        let mut w = Stopwatch::default();
        w.toggle(t0());
        w.lap(at(3));
        w.lap(at(5));
        w.toggle(at(8));
        assert_eq!(w.ms(at(100)), 8000);
        w.toggle(at(100));
        assert_eq!(w.ms(at(101)), 9000);
        assert_eq!((w.split(0), w.split(1)), (3000, 2000));
    }

    #[test]
    fn old_files_load() {
        let t: Timers = serde_json::from_str(r#"{"items":[{"id":1,"label":"a","total_s":5,"ends":"2026-12-01T12:00:00+01:00","paused":null}]}"#).unwrap();
        assert_eq!(t.items.len(), 1);
        assert!(t.watch.idle());
    }

    #[test]
    fn waves_are_clean() {
        for s in [Sound::Ring, Sound::Work, Sound::Break, Sound::Done] {
            let w = wave(s);
            assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
            assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
            let pcm: Vec<i16> = w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!((9000..12000).contains(&peak), "{peak}");
            assert!(pcm[0].abs() < 50 && pcm[pcm.len() - 1].abs() < 50);
        }
    }
}
