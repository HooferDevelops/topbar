//! What is playing, from the media sessions apps register with Windows.
mod levels;

pub use levels::want as want_levels;

use crate::bus::{self, Chan};
use crate::gfx::Image;
use crate::state::State;
use crate::ui::Color;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::ApplicationModel::AppInfo;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Com, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Props, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};
use windows::core::HSTRING;

#[derive(Clone, Debug, Default)]
pub struct Media {
    /// A session exists.
    pub active: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_id: String,
    pub app_name: String,
    pub art: Option<Image>,
    pub art_color: Option<Color>,
    /// Seconds, as of `State::time == at`. Use `Media::pos`.
    pub position: f64,
    pub at: f64,
    /// 0 when unknown, as for live streams.
    pub duration: f64,
    /// Playback speed; 0 counts as normal.
    pub rate: f64,
    pub shuffle: Option<bool>,
    /// 0 none, 1 track, 2 list
    pub repeat: Option<u8>,
    pub can_seek: bool,
    pub can_next: bool,
    pub can_prev: bool,
    /// Titles of every session (app names), and which one is shown.
    pub sessions: Vec<String>,
    pub current: usize,
    /// Output levels per band, 0..1, for the visualiser.
    pub bands: [f32; 5],
}

impl Media {
    /// Playback position now, given `State::time`.
    pub fn pos(&self, time: f64) -> f64 {
        let rate = if self.rate > 0.0 { self.rate } else { 1.0 };
        let p = if self.playing { self.position + (time - self.at) * rate } else { self.position };
        if self.duration > 0.0 { p.clamp(0.0, self.duration) } else { p.max(0.0) }
    }
    /// Equal apart from the position and levels.
    fn same_track(&self, o: &Media) -> bool {
        let head = |m: &Media| (m.active, m.playing, m.duration, m.rate, m.shuffle, m.repeat, m.can_seek, m.can_next, m.can_prev, m.current);
        head(self) == head(o)
            && self.art == o.art
            && [&self.title, &self.artist, &self.album, &self.app_id, &self.app_name] == [&o.title, &o.artist, &o.album, &o.app_id, &o.app_name]
            && self.sessions == o.sessions
    }
}

#[derive(Clone, Debug)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    Seek(f64),
    Shuffle,
    Repeat,
    Session(usize),
}

pub static CMD: Chan<MediaCmd> = Chan::new();

/// Off, list, track.
fn next_repeat(r: u8) -> u8 {
    [2, 0, 1][r.min(2) as usize]
}

/// Sends a command to the player and shows its effect at once.
pub fn send(s: &mut State, c: MediaCmd) {
    let t = s.time;
    let m = &mut s.media;
    match c {
        MediaCmd::PlayPause => {
            m.position = m.pos(t);
            m.at = t;
            m.playing = !m.playing;
        }
        MediaCmd::Seek(p) => {
            m.position = p.clamp(0.0, m.duration.max(0.0));
            m.at = t;
        }
        MediaCmd::Shuffle => m.shuffle = m.shuffle.map(|v| !v),
        MediaCmd::Repeat => m.repeat = m.repeat.map(next_repeat),
        MediaCmd::Session(i) if i < m.sessions.len() => m.current = i,
        _ => {}
    }
    if s.demo {
        demo_skip(m, t, &c);
    } else {
        CMD.send(c);
    }
}

pub fn start() {
    levels::start();
    super::spawn("media", run);
}

// ---- position ----

/// What a player last said about its timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Report {
    pos: f64,
    duration: f64,
    /// `LastUpdatedTime`, only compared.
    stamp: i64,
    /// Seconds since `stamp`.
    age: f64,
}

/// Position of one session on the service's own clock.
#[derive(Clone, Copy, Debug, Default)]
struct Clock {
    pos: f64,
    at: f64,
    rate: f64,
    running: bool,
    duration: f64,
    last: Option<(i64, f64)>,
    /// A seek was requested: (target, until). Older reports are ignored meanwhile.
    seek: Option<(f64, f64)>,
}

impl Clock {
    fn now(&self, t: f64) -> f64 {
        let p = if self.running { self.pos + (t - self.at) * self.rate } else { self.pos };
        if self.duration > 0.0 { p.clamp(0.0, self.duration) } else { p.max(0.0) }
    }
    fn run(&mut self, t: f64, running: bool, rate: f64) {
        if (running, rate) != (self.running, self.rate) {
            self.pos = self.now(t);
            self.at = t;
            self.running = running;
            self.rate = rate;
        }
    }
    fn report(&mut self, t: f64, r: Report) {
        self.duration = r.duration;
        // An unchanged report says nothing new; extrapolating it again would add time spent paused.
        if self.last == Some((r.stamp, r.pos)) {
            return;
        }
        let p = if self.running { r.pos + r.age * self.rate } else { r.pos };
        if let Some((target, until)) = self.seek {
            if t < until && (p - target).abs() > 2.0 {
                return;
            }
            self.seek = None;
        }
        self.last = Some((r.stamp, r.pos));
        self.pos = p;
        self.at = t;
    }
    fn seek(&mut self, t: f64, pos: f64) {
        self.pos = pos.clamp(0.0, self.duration.max(0.0));
        self.at = t;
        self.seek = Some((self.pos, t + 1.5));
    }
}

fn timeline(com: &Com) -> Option<(Report, bool)> {
    let p = com.GetTimelineProperties().ok()?;
    let secs = |ticks: i64| ticks as f64 / 1e7;
    let start = secs(p.StartTime().ok()?.Duration);
    let len = secs(p.EndTime().ok()?.Duration) - start;
    let stamp = p.LastUpdatedTime().map_or(0, |d| d.UniversalTime);
    // 100 ns ticks since 1601.
    let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() + 11_644_473_600.0;
    let age = wall - secs(stamp);
    let report = Report {
        pos: (secs(p.Position().ok()?.Duration) - start).max(0.0),
        // Live streams report nothing, or an absurd length.
        duration: if (0.5..3.6e6).contains(&len) { len } else { 0.0 },
        stamp,
        age: if stamp > 0 && (0.0..86_400.0).contains(&age) { age } else { 0.0 },
    };
    let room = p.MaxSeekTime().ok()?.Duration > p.MinSeekTime().ok()?.Duration;
    Some((report, room))
}

// ---- sessions ----

#[derive(Clone, Debug, Default, PartialEq)]
struct Meta {
    title: String,
    artist: String,
    album: String,
}

#[derive(Clone, Debug)]
struct Art {
    hash: u64,
    image: Image,
    color: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Play {
    playing: bool,
    shuffle: Option<bool>,
    repeat: Option<u8>,
    rate: f64,
    seek: bool,
    next: bool,
    prev: bool,
    play: bool,
    pause: bool,
}

enum Msg {
    Cmd(MediaCmd),
    /// Sessions came, went, or another one became current.
    Sessions,
    Event(u32, u8),
    /// (session, request, final attempt, result)
    Props(u32, u32, bool, Option<Props>),
    Art(u32, u32, Option<Art>),
    /// The player refused a command.
    Refused(u32),
}

const PROPS: u8 = 1;
const PLAYBACK: u8 = 2;
const TIMELINE: u8 = 4;

/// How long a vanished session stays up, so that players that close it between tracks do not flicker.
const LINGER: f64 = 4.0;
/// How long a requested state is shown before the player's own word counts again.
const PENDING: f64 = 1.5;
/// Players often announce a track before its cover; they are asked again after this.
const SETTLE: f64 = 1.2;
/// Slow check while playing, in case an event got lost.
const CHECK: f64 = 20.0;

struct Session {
    id: u32,
    com: Com,
    app_id: String,
    app_name: String,
    tokens: [windows::core::Result<i64>; 3],
    dirty: u8,
    meta: Meta,
    art: Option<Art>,
    seq: u32,
    seen: u32,
    seen_art: u32,
    ask_again: Option<f64>,
    /// As reported by the player.
    play: Play,
    /// Requested by the user, shown until the player follows or time runs out.
    want: Option<(Play, f64)>,
    /// Status is in between; counts as playing until then.
    limbo: Option<f64>,
    room: bool,
    clock: Clock,
    /// Order in which sessions began playing.
    started: u64,
}

impl Drop for Session {
    fn drop(&mut self) {
        let [a, b, c] = &self.tokens;
        if let Ok(t) = a {
            let _ = self.com.RemoveMediaPropertiesChanged(*t);
        }
        if let Ok(t) = b {
            let _ = self.com.RemovePlaybackInfoChanged(*t);
        }
        if let Ok(t) = c {
            let _ = self.com.RemoveTimelinePropertiesChanged(*t);
        }
    }
}

impl Session {
    fn new(id: u32, com: Com, app_id: String, app_name: String, tx: &Sender<Msg>) -> Session {
        macro_rules! on {
            ($f:ident, $bit:expr) => {{
                let tx = tx.clone();
                com.$f(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(Msg::Event(id, $bit));
                    Ok(())
                }))
            }};
        }
        let tokens = [on!(MediaPropertiesChanged, PROPS), on!(PlaybackInfoChanged, PLAYBACK), on!(TimelinePropertiesChanged, TIMELINE)];
        Session {
            id,
            com,
            app_id,
            app_name,
            tokens,
            dirty: PROPS | PLAYBACK | TIMELINE,
            meta: Meta::default(),
            art: None,
            seq: 0,
            seen: 0,
            seen_art: 0,
            ask_again: None,
            play: Play::default(),
            want: None,
            limbo: None,
            room: false,
            clock: Clock::default(),
            started: 0,
        }
    }
    fn shown_play(&self) -> Play {
        self.want.map_or(self.play, |(w, _)| Play { playing: w.playing, shuffle: w.shuffle, repeat: w.repeat, ..self.play })
    }
    fn usable(&self) -> bool {
        !self.meta.title.is_empty() || self.play.playing
    }

    fn ask(&mut self, last: bool, tx: &Sender<Msg>) {
        self.seq += 1;
        let (id, seq, tx) = (self.id, self.seq, tx.clone());
        if let Ok(op) = self.com.TryGetMediaPropertiesAsync() {
            let _ = op.when(move |r| {
                let _ = tx.send(Msg::Props(id, seq, last, r.ok()));
            });
        }
    }

    fn read_playback(&mut self, t: f64) {
        let Ok(info) = self.com.GetPlaybackInfo() else { return };
        let Ok(c) = info.Controls() else { return };
        let on = |r: windows::core::Result<bool>| r.unwrap_or(false);
        let was = self.play.playing;
        let playing = match info.PlaybackStatus() {
            Ok(Status::Playing) => {
                self.limbo = None;
                true
            }
            Ok(Status::Opened | Status::Changing) if was => t < *self.limbo.get_or_insert(t + 2.5),
            _ => {
                self.limbo = None;
                false
            }
        };
        let toggle = on(c.IsPlayPauseToggleEnabled());
        self.play = Play {
            playing,
            shuffle: on(c.IsShuffleEnabled()).then(|| on(info.IsShuffleActive().and_then(|v| v.Value()))),
            repeat: on(c.IsRepeatEnabled()).then(|| match info.AutoRepeatMode().and_then(|v| v.Value()) {
                Ok(RepeatMode::Track) => 1,
                Ok(RepeatMode::List) => 2,
                _ => 0,
            }),
            rate: info.PlaybackRate().and_then(|v| v.Value()).ok().filter(|r| (0.05..=16.0).contains(r)).unwrap_or(1.0),
            seek: on(c.IsPlaybackPositionEnabled()),
            next: on(c.IsNextEnabled()),
            prev: on(c.IsPreviousEnabled()),
            play: toggle || on(c.IsPlayEnabled()),
            pause: toggle || on(c.IsPauseEnabled()),
        };
        if self.want.is_some_and(|(w, _)| (w.playing, w.shuffle, w.repeat) == (self.play.playing, self.play.shuffle, self.play.repeat)) {
            self.want = None;
        }
    }

    fn read_timeline(&mut self, t: f64) {
        if let Some((r, room)) = timeline(&self.com) {
            self.clock.report(t, r);
            self.room = room;
        }
    }

    fn set_meta(&mut self, t: f64, last: bool, p: Option<Props>, tx_art: &Sender<ArtJob>) {
        let Some(p) = p else { return };
        let get = |r: windows::core::Result<HSTRING>| r.map(|h| h.to_string_lossy().trim().to_string()).unwrap_or_default();
        let mut meta = Meta { title: get(p.Title()), artist: get(p.Artist()), album: get(p.AlbumTitle()) };
        if meta.artist.is_empty() {
            meta.artist = get(p.AlbumArtist());
        }
        if meta.title.is_empty() && !self.meta.title.is_empty() && !last {
            self.ask_again = Some(t + SETTLE);
            return;
        }
        if meta != self.meta {
            self.meta = meta;
            if !last {
                self.ask_again = Some(t + SETTLE);
            }
            self.dirty |= TIMELINE;
        }
        if p.Thumbnail().is_ok() {
            let _ = tx_art.send((self.id, self.seen, p));
        } else if self.ask_again.is_none() {
            self.art = None;
        }
    }

    fn media(&self, t: f64) -> Media {
        let p = self.shown_play();
        Media {
            active: true,
            playing: p.playing,
            title: if self.meta.title.is_empty() { self.app_name.clone() } else { self.meta.title.clone() },
            artist: self.meta.artist.clone(),
            album: self.meta.album.clone(),
            app_id: self.app_id.clone(),
            app_name: self.app_name.clone(),
            art: self.art.as_ref().map(|a| a.image.clone()),
            art_color: self.art.as_ref().map(|a| a.color),
            position: self.clock.now(t),
            at: t,
            duration: self.clock.duration,
            rate: p.rate,
            shuffle: p.shuffle,
            repeat: p.repeat,
            can_seek: p.seek && self.clock.duration > 0.0 && self.room,
            can_next: p.next,
            can_prev: p.prev,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Cand {
    id: u32,
    playing: bool,
    /// 0 if it has not played since we began watching.
    started: u64,
    /// Has a timeline or a next track, so more likely a player than a web page.
    player: bool,
}

/// Which session to show: the user's pick, then whatever plays, then whatever was there.
fn choose(all: &[Cand], shown: Option<u32>, pinned: Option<u32>, system: Option<u32>) -> Option<u32> {
    let find = |id: Option<u32>| all.iter().find(|c| Some(c.id) == id);
    find(pinned)
        .or(find(system).filter(|c| c.playing))
        .or(find(shown).filter(|c| c.playing))
        .or(all.iter().filter(|c| c.playing).max_by_key(|c| c.started))
        .or(find(shown).filter(|c| c.started > 0))
        .or(find(system))
        .or(all.iter().max_by_key(|c| (c.started, c.player, c.id)))
        .map(|c| c.id)
}

struct Service {
    tx: Sender<Msg>,
    tx_art: Sender<ArtJob>,
    mgr: Manager,
    tokens: [windows::core::Result<i64>; 2],
    sessions: Vec<Session>,
    names: HashMap<String, String>,
    next_id: u32,
    plays: u64,
    shown: Option<u32>,
    pinned: Option<u32>,
    system: Option<u32>,
    /// The shown session is gone; its last state stays up until then.
    linger: Option<f64>,
    posted: Media,
    /// Session ids behind `Media::sessions`.
    listed: Vec<u32>,
    resync: bool,
    force: bool,
    check: f64,
    epoch: Instant,
}

impl Drop for Service {
    fn drop(&mut self) {
        let [a, b] = &self.tokens;
        if let Ok(t) = a {
            let _ = self.mgr.RemoveSessionsChanged(*t);
        }
        if let Ok(t) = b {
            let _ = self.mgr.RemoveCurrentSessionChanged(*t);
        }
    }
}

fn run() {
    let (tx, rx) = channel();
    let cmds = CMD.open();
    let fwd = tx.clone();
    super::spawn("media-cmd", move || {
        for c in cmds {
            let _ = fwd.send(Msg::Cmd(c));
        }
    });
    let (tx_art, rx_art) = channel();
    let back = tx.clone();
    super::spawn("media-art", move || art_loop(rx_art, back));

    let epoch = Instant::now();
    let (mut next_id, mut wait) = (1, 2);
    loop {
        let mgr = Manager::RequestAsync().ok().and_then(|op| {
            finish(|f| op.when(|_| f()), 10.0)?;
            op.GetResults().ok()
        });
        if let Some(mgr) = mgr {
            let mut s = Service::new(mgr, tx.clone(), tx_art.clone(), next_id, epoch);
            let began = s.t();
            s.pump(&rx);
            next_id = s.next_id;
            if s.t() - began > 60.0 {
                wait = 2;
            }
        }
        // The session service restarted or is missing.
        std::thread::sleep(Duration::from_secs(wait));
        wait = (wait * 2).min(120);
        for _ in rx.try_iter() {}
    }
}

impl Service {
    fn new(mgr: Manager, tx: Sender<Msg>, tx_art: Sender<ArtJob>, next_id: u32, epoch: Instant) -> Service {
        let (a, b) = (tx.clone(), tx.clone());
        let tokens = [
            mgr.SessionsChanged(&TypedEventHandler::new(move |_, _| {
                let _ = a.send(Msg::Sessions);
                Ok(())
            })),
            mgr.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                let _ = b.send(Msg::Sessions);
                Ok(())
            })),
        ];
        Service {
            tx,
            tx_art,
            mgr,
            tokens,
            sessions: vec![],
            names: HashMap::new(),
            next_id,
            plays: 0,
            shown: None,
            pinned: None,
            system: None,
            linger: None,
            posted: Media::default(),
            listed: vec![],
            resync: true,
            force: false,
            check: 0.0,
            epoch,
        }
    }

    fn t(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    /// Returns when the session manager stops answering.
    fn pump(&mut self, rx: &Receiver<Msg>) {
        loop {
            if self.refresh().is_err() {
                self.sessions.clear();
                self.post(Media::default());
                return;
            }
            let first = match self.deadline() {
                Some(d) => rx.recv_timeout(Duration::from_secs_f64((d - self.t()).max(0.0))).ok(),
                None => rx.recv().ok(),
            };
            for m in first.into_iter().chain(rx.try_iter()) {
                self.on(m);
            }
        }
    }

    fn deadline(&self) -> Option<f64> {
        let per = self.sessions.iter().flat_map(|s| [s.ask_again, s.limbo, s.want.map(|w| w.1), s.clock.seek.map(|k| k.1)]);
        per.chain([self.linger, self.posted.playing.then_some(self.check)]).flatten().reduce(f64::min)
    }

    fn on(&mut self, m: Msg) {
        let t = self.t();
        let tx_art = &self.tx_art;
        match m {
            Msg::Sessions => self.resync = true,
            Msg::Cmd(c) => self.command(c),
            Msg::Event(id, bits) => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    s.dirty |= bits;
                }
            }
            Msg::Props(id, seq, last, p) => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id && seq > s.seen) {
                    s.seen = seq;
                    s.set_meta(t, last, p, tx_art);
                }
            }
            Msg::Art(id, seq, art) => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id && seq >= s.seen_art) {
                    s.seen_art = seq;
                    match art {
                        Some(a) if s.art.as_ref().is_none_or(|o| o.hash != a.hash) => s.art = Some(a),
                        None if s.ask_again.is_none() => s.art = None,
                        _ => {}
                    }
                }
            }
            Msg::Refused(id) => {
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    s.want = None;
                    s.clock.seek = None;
                    s.clock.last = None;
                    s.dirty |= PLAYBACK | TIMELINE;
                }
            }
        }
    }

    fn command(&mut self, c: MediaCmd) {
        let t = self.t();
        // The UI already shows the expected result, so the truth has to be posted again.
        self.force = true;
        if let MediaCmd::Session(i) = c {
            self.pinned = self.listed.get(i).copied();
            return;
        }
        let Some(s) = self.sessions.iter_mut().find(|s| Some(s.id) == self.shown) else { return };
        let mut p = s.shown_play();
        let op = match c {
            MediaCmd::PlayPause => {
                p.playing = !p.playing;
                s.want = Some((p, t + PENDING));
                let (com, able) = (&s.com, if p.playing { p.play } else { p.pause });
                match (able, p.playing) {
                    (true, true) => com.TryPlayAsync(),
                    (true, false) => com.TryPauseAsync(),
                    _ => com.TryTogglePlayPauseAsync(),
                }
            }
            MediaCmd::Next => s.com.TrySkipNextAsync(),
            MediaCmd::Prev => s.com.TrySkipPreviousAsync(),
            MediaCmd::Seek(pos) => {
                s.clock.seek(t, pos);
                let start = s.com.GetTimelineProperties().and_then(|p| p.StartTime()).map_or(0, |d| d.Duration);
                s.com.TryChangePlaybackPositionAsync(start + (s.clock.pos * 1e7) as i64)
            }
            MediaCmd::Shuffle => {
                let Some(on) = p.shuffle else { return };
                p.shuffle = Some(!on);
                s.want = Some((p, t + PENDING));
                s.com.TryChangeShuffleActiveAsync(!on)
            }
            MediaCmd::Repeat => {
                let Some(r) = p.repeat.map(next_repeat) else { return };
                p.repeat = Some(r);
                s.want = Some((p, t + PENDING));
                s.com.TryChangeAutoRepeatModeAsync([RepeatMode::None, RepeatMode::Track, RepeatMode::List][r as usize])
            }
            MediaCmd::Session(_) => return,
        };
        let (id, tx) = (s.id, self.tx.clone());
        let sent = op.and_then(|op| {
            op.when(move |r| {
                if !matches!(r, Ok(true)) {
                    let _ = tx.send(Msg::Refused(id));
                }
            })
        });
        if sent.is_err() {
            let _ = self.tx.send(Msg::Refused(id));
        }
    }

    /// Brings `sessions` in line with Windows' list.
    fn sync(&mut self) -> windows::core::Result<()> {
        let mut old = std::mem::take(&mut self.sessions);
        for com in self.mgr.GetSessions()? {
            if let Some(i) = old.iter().position(|s| s.com == com) {
                self.sessions.push(old.swap_remove(i));
                continue;
            }
            let Ok(app_id) = com.SourceAppUserModelId().map(|h| h.to_string_lossy()) else { continue };
            let name = self.names.entry(app_id.clone()).or_insert_with(|| app_name(&app_id)).clone();
            self.sessions.push(Session::new(self.next_id, com, app_id, name, &self.tx));
            self.next_id += 1;
        }
        self.sessions.sort_by_key(|s| s.id);
        let cur = self.mgr.GetCurrentSession().ok();
        self.system = cur.and_then(|c| self.sessions.iter().find(|s| s.com == c)).map(|s| s.id);
        Ok(())
    }

    /// Reads what changed, picks a session and posts it if it looks different.
    fn refresh(&mut self) -> windows::core::Result<()> {
        let t = self.t();
        if t >= self.check {
            self.check = t + CHECK;
            if self.posted.playing {
                self.resync = true;
                self.sessions.iter_mut().for_each(|s| s.dirty |= PLAYBACK | TIMELINE);
            }
        }
        if std::mem::take(&mut self.resync) {
            self.sync()?;
        }
        let mut began = None;
        for s in &mut self.sessions {
            if s.want.is_some_and(|w| t >= w.1) {
                s.want = None;
                s.dirty |= PLAYBACK;
            }
            if s.limbo.is_some_and(|l| t >= l) {
                s.dirty |= PLAYBACK;
            }
            if s.clock.seek.is_some_and(|k| t >= k.1) {
                s.clock.seek = None;
                s.dirty |= TIMELINE;
            }
            if s.ask_again.is_some_and(|a| t >= a) {
                s.ask_again = None;
                s.ask(true, &self.tx);
            }
            let dirty = std::mem::take(&mut s.dirty);
            if dirty & PROPS != 0 {
                s.ask(false, &self.tx);
            }
            if dirty & PLAYBACK != 0 {
                let was = s.play.playing;
                s.read_playback(t);
                if s.play.playing && !was {
                    self.plays += 1;
                    s.started = self.plays;
                    began = Some(s.id);
                }
            }
            let p = s.shown_play();
            s.clock.run(t, p.playing, p.rate);
            if dirty & TIMELINE != 0 {
                s.read_timeline(t);
            }
        }
        // Starting something else overrides an earlier pick that is not playing.
        if let (Some(b), Some(p)) = (began, self.pinned)
            && b != p
            && !self.sessions.iter().any(|s| s.id == p && s.shown_play().playing)
        {
            self.pinned = None;
        }

        let usable = || self.sessions.iter().filter(|s| s.usable());
        let cands: Vec<Cand> = usable().map(|s| Cand { id: s.id, playing: s.shown_play().playing, started: s.started, player: s.play.next || s.clock.duration > 0.0 }).collect();
        let mut pick = choose(&cands, self.shown, self.pinned, self.system);
        if self.shown.is_some() && !cands.iter().any(|c| Some(c.id) == self.shown) {
            let takes_over = usable().any(|s| Some(s.id) == pick && (s.play.playing || s.app_id == self.posted.app_id || Some(s.id) == self.pinned));
            if !takes_over && t < *self.linger.get_or_insert(t + LINGER) {
                pick = None;
            } else {
                self.linger = None;
                self.shown = None;
            }
        } else {
            self.linger = None;
        }

        let mut names: Vec<String> = usable().map(|s| s.app_name.clone()).collect();
        for (i, s) in usable().enumerate() {
            if cands.len() > 1 && !s.meta.title.is_empty() && usable().filter(|o| o.app_name == s.app_name).count() > 1 {
                names[i] = s.meta.title.clone();
            }
        }
        let listed: Vec<u32> = cands.iter().map(|c| c.id).collect();
        let mut m = match self.sessions.iter().find(|s| Some(s.id) == pick) {
            Some(s) => {
                self.shown = pick;
                s.media(t)
            }
            None if self.linger.is_some() => Media { playing: false, position: self.posted.pos(t), at: t, ..self.posted.clone() },
            None => Media::default(),
        };
        m.current = listed.iter().position(|id| Some(*id) == pick).unwrap_or(0);
        m.sessions = names;
        self.listed = listed;
        let slack = if m.playing { 0.4 } else { 0.05 };
        let moved = (m.pos(t) - self.posted.pos(t)).abs() > slack;
        if std::mem::take(&mut self.force) || moved || !m.same_track(&self.posted) {
            self.post(m);
        }
        Ok(())
    }

    fn post(&mut self, m: Media) {
        if m.playing && !self.posted.playing {
            self.check = self.t() + CHECK;
        }
        levels::set_playing(m.playing);
        self.posted = m.clone();
        let epoch = self.epoch;
        bus::post(move |s| {
            let position = m.pos(epoch.elapsed().as_secs_f64());
            s.media = Media { position, at: s.time, bands: s.media.bands, ..m };
        });
    }
}

/// Waits for a WinRT operation, at most `secs`: a hung player must not hang us.
fn finish(when: impl FnOnce(Box<dyn FnOnce() + Send>) -> windows::core::Result<()>, secs: f64) -> Option<()> {
    let (tx, rx) = channel();
    when(Box::new(move || {
        let _ = tx.send(());
    }))
    .ok()?;
    rx.recv_timeout(Duration::from_secs_f64(secs)).ok()
}

// ---- artwork ----

/// (session, request, properties)
type ArtJob = (u32, u32, Props);

fn art_loop(rx: Receiver<ArtJob>, tx: Sender<Msg>) {
    let mut recent: Vec<Art> = vec![];
    while let Ok(job) = rx.recv() {
        let mut jobs = vec![job];
        for j in rx.try_iter() {
            jobs.retain(|o| o.0 != j.0);
            jobs.push(j);
        }
        for (id, seq, props) in jobs {
            let art = read_thumbnail(&props).and_then(|bytes| {
                let mut h = DefaultHasher::new();
                bytes.hash(&mut h);
                let hash = h.finish();
                if let Some(i) = recent.iter().position(|a| a.hash == hash) {
                    let a = recent.remove(i);
                    recent.push(a.clone());
                    return Some(a);
                }
                let image = cover(&bytes)?;
                let a = Art { hash, color: image.dominant(), image };
                recent.push(a.clone());
                if recent.len() > 6 {
                    recent.remove(0);
                }
                Some(a)
            });
            let _ = tx.send(Msg::Art(id, seq, art));
        }
    }
}

fn read_thumbnail(p: &Props) -> Option<Vec<u8>> {
    const CHUNK: u32 = 256 * 1024;
    let op = p.Thumbnail().ok()?.OpenReadAsync().ok()?;
    finish(|f| op.when(|_| f()), 4.0)?;
    let stream = op.GetResults().ok()?;
    let mut out = vec![];
    while out.len() < 32 << 20 {
        let op = stream.ReadAsync(&Buffer::Create(CHUNK).ok()?, CHUNK, InputStreamOptions::None).ok()?;
        finish(|f| op.when(|_| f()), 4.0)?;
        let buf = op.GetResults().ok()?;
        let n = buf.Length().ok()? as usize;
        if n == 0 {
            break;
        }
        let at = out.len();
        out.resize(at + n, 0);
        DataReader::FromBuffer(&buf).ok()?.ReadBytes(&mut out[at..]).ok()?;
    }
    let _ = stream.Close();
    (!out.is_empty()).then_some(out)
}

/// Decodes a cover, at most 256 px, without the frame some players add.
fn cover(bytes: &[u8]) -> Option<Image> {
    let mut img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (x, y, w, h) = cover_rect(&img);
    if (w, h) != img.dimensions() {
        img = image::imageops::crop_imm(&img, x, y, w, h).to_image();
    }
    let k = 256.0 / w.max(h) as f32;
    if k < 1.0 {
        let q = |v: u32| ((v as f32 * k).round() as u32).max(1);
        img = image::imageops::resize(&img, q(w), q(h), image::imageops::FilterType::CatmullRom);
    }
    let (w, h) = img.dimensions();
    Some(Image::from_rgba(w, h, img.into_raw()))
}

fn cover_rect(img: &image::RgbaImage) -> (u32, u32, u32, u32) {
    let (w, h) = img.dimensions();
    // See-through edges.
    let clear = |x: u32, y: u32| img.get_pixel(x, y).0[3] < 240;
    let col = |x: u32| (0..h).all(|y| clear(x, y));
    let row = |y: u32| (0..w).all(|x| clear(x, y));
    let count = |n: u32, f: &dyn Fn(u32) -> bool| (0..n).take_while(|i| f(*i)).count() as u32;
    let (l, t) = (count(w, &col), count(h, &row));
    if l < w && t < h {
        let (r, b) = (count(w, &|i| col(w - 1 - i)), count(h, &|i| row(h - 1 - i)));
        if l + t + r + b > 0 {
            return (l, t, w - l - r, h - t - b);
        }
    }
    // Black bars above and below video stills.
    if w > h && h >= 60 {
        let dark = |y: u32| (0..w).step_by(5).all(|x| img.get_pixel(x, y).0[..3].iter().all(|c| *c < 18));
        let n = count(h / 4, &|i| dark(i) && dark(h - 1 - i));
        if n >= 4 && n < h / 4 {
            return (0, n + 1, w, h - 2 * n - 2);
        }
    }
    (0, 0, w, h)
}

// ---- names ----

fn app_name(id: &str) -> String {
    let packaged = || AppInfo::GetFromAppUserModelId(&HSTRING::from(id)).and_then(|a| a.DisplayInfo()?.DisplayName()).ok().map(|h| h.to_string_lossy());
    let shell = || unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None::<&IBindCtx>).ok()?;
        let p = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    };
    let found = if id.contains('!') { packaged() } else { None }.or_else(shell).filter(|n| !n.trim().is_empty());
    short_name(&found.unwrap_or_else(|| id.to_string()))
}

/// "Google Chrome" to "Chrome", "C:\x\vlc.exe" to "Vlc".
fn short_name(name: &str) -> String {
    if name == "308046B0AF4A39CB" {
        return "Firefox".into();
    }
    let n = name.trim().rsplit(['\\', '/']).next().unwrap_or_default();
    let n = n.split('!').next_back().unwrap_or(n);
    let n = if n.to_lowercase().ends_with(".exe") { &n[..n.len() - 4] } else { n };
    let n = ["Microsoft ", "Google ", "Mozilla "].iter().find_map(|p| n.strip_prefix(p)).unwrap_or(n);
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

// ---- samples ----

/// Placeholder cover: a gradient square with a light spot.
fn sample_art(base: [f32; 3]) -> Image {
    let n = 96u32;
    let mut px = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
            let d = ((u - 0.55).powi(2) + (v - 0.45).powi(2)).sqrt();
            let k = (1.0 - d * 1.5).clamp(0.0, 1.0);
            px.extend(base.map(|c| (c + (245.0 - c) * 0.8 * k) as u8));
            px.push(255);
        }
    }
    Image::from_rgba(n, n, px)
}
pub fn demo_art() -> Image {
    sample_art([70.0, 105.0, 165.0])
}

type Sample = (&'static str, &'static str, &'static str, f64, [f32; 3]);
const SAMPLES: [Sample; 3] = [
    ("DON'T BELIEVE IT", "John Summit, Absolutely", "Single", 188.0, [70.0, 105.0, 165.0]),
    ("Slow Light Over the Northern Harbour (Extended Version)", "The Evening Ferry", "Low Tide", 412.0, [178.0, 92.0, 48.0]),
    ("Paper Lanterns", "Mina Okabe", "Rooms", 201.0, [58.0, 132.0, 96.0]),
];

/// Lets the samples react to next, previous and session changes.
fn demo_skip(m: &mut Media, t: f64, c: &MediaCmd) {
    let n = SAMPLES.len();
    let at = SAMPLES.iter().position(|x| x.0 == m.title).unwrap_or(0);
    let i = match c {
        MediaCmd::Next => (at + 1) % n,
        MediaCmd::Prev => (at + n - 1) % n,
        MediaCmd::Session(i) => i % n,
        _ => return,
    };
    let (title, artist, album, duration, color) = SAMPLES[i];
    let art = sample_art(color);
    (m.title, m.artist, m.album) = (title.into(), artist.into(), album.into());
    (m.position, m.at, m.duration) = (0.0, t, duration);
    m.art_color = Some(art.dominant());
    m.art = Some(art);
}

pub fn demo() -> Media {
    let art = demo_art();
    let (title, artist, album, duration, _) = SAMPLES[0];
    Media {
        active: true,
        playing: true,
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        app_id: "Spotify.exe".into(),
        app_name: "Spotify".into(),
        art_color: Some(art.dominant()),
        art: Some(art),
        position: 33.0,
        at: 0.0,
        duration,
        rate: 1.0,
        shuffle: Some(false),
        repeat: Some(0),
        can_seek: true,
        can_next: true,
        can_prev: true,
        sessions: vec!["Spotify".into(), "Edge".into()],
        current: 0,
        bands: [0.4, 0.9, 0.55, 0.8, 0.35],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(pos: f64, stamp: i64, age: f64) -> Report {
        Report { pos, duration: 200.0, stamp, age }
    }

    #[test]
    fn clock_extrapolates_and_freezes() {
        let mut c = Clock::default();
        c.run(10.0, true, 1.0);
        c.report(10.0, report(30.0, 1, 2.0));
        assert_eq!(c.now(15.0), 37.0);
        c.run(15.0, false, 1.0);
        assert_eq!(c.now(60.0), 37.0);
        // Resuming with the old report still in place must not add the pause.
        c.run(60.0, true, 1.0);
        c.report(60.0, report(30.0, 1, 52.0));
        assert_eq!(c.now(61.0), 38.0);
        c.run(61.0, true, 2.0);
        assert_eq!(c.now(62.0), 40.0);
        assert_eq!(c.now(1e6), 200.0);
    }

    #[test]
    fn clock_ignores_old_reports_after_a_seek() {
        let mut c = Clock::default();
        c.run(0.0, true, 1.0);
        c.report(0.0, report(10.0, 1, 0.0));
        c.seek(5.0, 150.0);
        c.report(5.2, report(15.2, 2, 0.0));
        assert_eq!(c.now(6.0), 151.0);
        c.report(5.5, report(150.4, 3, 0.0));
        assert!(c.seek.is_none());
        assert!((c.now(6.0) - 150.9).abs() < 1e-9);
        c.seek(10.0, 900.0);
        assert_eq!(c.now(10.0), 200.0);
    }

    #[test]
    fn picks_a_session() {
        let c = |id, playing, started| Cand { id, playing, started, player: id == 1 };
        assert_eq!(choose(&[], Some(1), None, None), None);
        // Keeps what is shown while nothing plays.
        assert_eq!(choose(&[c(1, false, 1), c(2, false, 2)], Some(1), None, Some(2)), Some(1));
        // Playing beats paused, the system's choice beats the shown one if both play.
        assert_eq!(choose(&[c(1, false, 1), c(2, true, 2)], Some(1), None, Some(1)), Some(2));
        assert_eq!(choose(&[c(1, true, 1), c(2, true, 2)], Some(1), None, None), Some(1));
        assert_eq!(choose(&[c(1, true, 1), c(2, true, 2)], Some(1), None, Some(2)), Some(2));
        assert_eq!(choose(&[c(1, true, 1), c(2, false, 0)], Some(1), Some(2), Some(1)), Some(2));
        assert_eq!(choose(&[c(1, true, 1)], Some(1), Some(9), None), Some(1));
        // Nothing has played yet: a real player first.
        assert_eq!(choose(&[c(1, false, 0), c(2, false, 0)], Some(2), None, None), Some(1));
    }

    #[test]
    fn position_uses_rate_and_length() {
        let m = Media { playing: true, position: 10.0, at: 100.0, duration: 20.0, rate: 1.5, ..Default::default() };
        assert_eq!(m.pos(104.0), 16.0);
        assert_eq!(m.pos(500.0), 20.0);
        assert_eq!(Media { playing: false, ..m.clone() }.pos(500.0), 10.0);
        assert_eq!(Media { rate: 0.0, duration: 0.0, ..m }.pos(130.0), 40.0);
    }

    #[test]
    fn trims_covers() {
        let mut img = image::RgbaImage::from_pixel(300, 300, image::Rgba([0, 0, 0, 0]));
        for (x, y) in (33..267).flat_map(|x| (0..234).map(move |y| (x, y))) {
            img.put_pixel(x, y, image::Rgba([200, 90, x as u8, 255]));
        }
        assert_eq!(cover_rect(&img), (33, 0, 234, 234));
        // A cover that is plain white is not a frame.
        assert_eq!(cover_rect(&image::RgbaImage::from_pixel(300, 300, image::Rgba([255; 4]))), (0, 0, 300, 300));
        assert_eq!(cover_rect(&image::RgbaImage::from_pixel(9, 9, image::Rgba([0; 4]))), (0, 0, 9, 9));

        let mut img = image::RgbaImage::from_pixel(480, 360, image::Rgba([2, 1, 3, 255]));
        for (x, y) in (0..480).flat_map(|x| (45..315).map(move |y| (x, y))) {
            img.put_pixel(x, y, image::Rgba([90, 120, 60, 255]));
        }
        assert_eq!(cover_rect(&img), (0, 46, 480, 268));
        // An all-dark still is left alone.
        assert_eq!(cover_rect(&image::RgbaImage::from_pixel(480, 360, image::Rgba([0, 0, 0, 255]))), (0, 0, 480, 360));
        assert!(cover(b"not an image").is_none());
    }

    #[test]
    fn names() {
        for (a, b) in [("Google Chrome", "Chrome"), ("Spotify.exe", "Spotify"), (r"C:\Apps\vlc.EXE", "Vlc"), ("308046B0AF4A39CB", "Firefox"), ("A.B_x!App", "App"), ("", "")] {
            assert_eq!(short_name(a), b);
        }
    }

    /// Reads the running system; prints numbers only.
    #[test]
    #[ignore]
    fn live_sessions() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mgr = Manager::RequestAsync().unwrap().join().unwrap();
        let list = |m: &Manager| m.GetSessions().unwrap().into_iter().collect::<Vec<Com>>();
        let (a, b) = (list(&mgr), list(&mgr));
        println!("sessions {}, same objects {}, current {}", a.len(), a == b, mgr.GetCurrentSession().is_ok_and(|c| a.contains(&c)));
        let (tx, _rx) = channel();
        for (i, com) in a.into_iter().enumerate() {
            let id = com.SourceAppUserModelId().unwrap().to_string_lossy();
            let t = Instant::now();
            let name = app_name(&id);
            println!("  {i}: name resolved {} in {:?}", name != short_name(&id), t.elapsed());
            let mut s = Session::new(i as u32, com, id, name, &tx);
            println!("     handlers {:?}", s.tokens.iter().map(|t| t.is_ok()).collect::<Vec<_>>());
            s.read_playback(0.0);
            s.clock.run(0.0, s.play.playing, s.play.rate);
            println!("     status {:?}, {:?}", s.com.GetPlaybackInfo().unwrap().PlaybackStatus(), s.play);
            println!("     timeline {:?}", timeline(&s.com));
            s.read_timeline(0.0);
            println!("     pos {:.1} of {:.1}", s.clock.now(0.0), s.clock.duration);
            let p = s.com.TryGetMediaPropertiesAsync().unwrap().join().unwrap();
            println!("     title {} chars, artist {}, album {}", p.Title().unwrap().len(), p.Artist().unwrap().len(), p.AlbumTitle().unwrap().len());
            let t = Instant::now();
            let bytes = read_thumbnail(&p);
            let raw = bytes.as_ref().and_then(|b| image::load_from_memory(b).ok()).map(|i| (i.width(), i.height()));
            let img = bytes.as_ref().and_then(|b| cover(b)).map(|i| (i.w, i.h));
            println!("     art {:?} bytes, {raw:?} px to {img:?}, {:?}", bytes.map(|b| b.len()), t.elapsed());
        }
    }

    /// Runs the whole service against the system for a while; prints flags and timings only.
    #[test]
    #[ignore]
    fn live_service() {
        let secs = std::env::var("SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(4.0);
        let rx = bus::init();
        let mut s = State::empty(Default::default());
        let t0 = Instant::now();
        start();
        let (mut posts, mut levels) = (0, 0);
        while t0.elapsed().as_secs_f64() < secs {
            want_levels();
            let Ok(f) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
            s.time = t0.elapsed().as_secs_f64();
            let before = s.media.clone();
            f(&mut s);
            let m = &s.media;
            if m.same_track(&before) && m.at == before.at {
                levels += 1;
                continue;
            }
            posts += 1;
            println!(
                "{:6.2}s active {} playing {} pos {:.1}/{:.1} jump {:+.2} title {} art {:?} color {} sessions {} current {} controls {:?}",
                s.time,
                m.active,
                m.playing,
                m.pos(s.time),
                m.duration,
                m.pos(s.time) - before.pos(s.time),
                m.title.len(),
                m.art.as_ref().map(|a| (a.id, a.w, a.h)),
                m.art_color.is_some(),
                m.sessions.len(),
                m.current,
                (m.can_seek, m.can_next, m.can_prev, m.shuffle, m.repeat)
            );
        }
        println!("{posts} posts, {levels} level updates in {secs} s; bands {:.2?}", s.media.bands);
    }
}
