//! Windows notifications and the one-time codes in them.
//!
//! Content comes from Windows' notification store, which costs a few milliseconds and also has
//! the launch arguments. The WinRT listener returns the same list but takes over a second for
//! fifty toasts, so it only grants access and removes, and fills in when the store is unreadable.
mod codes;
mod listener;
mod sender;
mod store;

pub use codes::pretty as split_code;

use crate::bus::{self, Chan};
use crate::config;
use crate::gfx::Image;
use crate::platform::clipboard;
use chrono::{DateTime, Local};
use listener::{Access, Listener};
use sender::Sender;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use store::{Store, Toast};

#[derive(Clone, Debug)]
pub struct Notes {
    /// Newest first.
    pub items: Vec<Note>,
    /// Shown in the island until `State::time` passes the second field.
    pub popup: Option<(Note, f64)>,
    /// Waiting for their turn as `popup`, oldest first.
    pub queue: Vec<Note>,
    pub code: Option<Code>,
    /// When `code` arrived.
    pub code_at: Option<DateTime<Local>>,
    /// `code` is on the clipboard.
    pub copied: bool,
    /// Popups silenced.
    pub dnd: bool,
    /// Windows allows us to read notifications.
    pub allowed: bool,
}
impl Default for Notes {
    fn default() -> Self {
        Notes { items: vec![], popup: None, queue: vec![], code: None, code_at: None, copied: false, dnd: false, allowed: true }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub app_id: String,
    pub icon: Option<Image>,
    pub title: String,
    pub body: String,
    pub at: Option<DateTime<Local>>,
}
/// One-time code found in a notification.
#[derive(Clone, Debug, Default)]
pub struct Code {
    pub code: String,
    pub app: String,
    /// Infinite, like `until`, before the island has shown it.
    pub from: f64,
    pub until: f64,
}

#[derive(Clone, Debug)]
pub enum NoteCmd {
    Dismiss(u32),
    Clear,
    Open(u32),
    Dnd(bool),
    /// Silences or unsilences an app by its display name.
    Mute(String, bool),
    Copy(String),
    /// Windows' notification access page.
    Settings,
}

pub static CMD: Chan<NoteCmd> = Chan::new();

/// How long a code stays in the island.
pub const CODE_SECS: f64 = 30.0;
const SHOWN: usize = 100;
const QUEUED: usize = 5;
const FILE: &str = "notifications.json";

pub fn start() {
    let rx = CMD.open();
    super::spawn("notifications", move || Service::new().run(rx));
}

pub fn is_muted(cfg: &config::Config, app: &str, app_id: &str) -> bool {
    let app = app.to_lowercase();
    cfg.notifications.muted_apps.iter().any(|m| m.to_lowercase() == app || !app_id.is_empty() && m.eq_ignore_ascii_case(app_id))
}

/// A toast that is replaced keeps its id but arrives again.
type Key = (u32, i64);

fn key(t: &Toast) -> Key {
    (t.id, t.at)
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    dnd: bool,
    /// Dismissed here while Windows would not remove them.
    hidden: Vec<Key>,
}

/// Decides what is new and what was dismissed, given the full list each time.
#[derive(Default)]
struct Ledger {
    /// None until the first list; whatever that holds is old news.
    seen: Option<HashSet<Key>>,
    hidden: HashSet<Key>,
}

impl Ledger {
    /// Drops hidden toasts from `list` and returns the new ones, oldest first.
    fn sort_out(&mut self, list: &mut Vec<Toast>, now: i64) -> Vec<Toast> {
        const RECENT: i64 = 120 * 10_000_000;
        let keys: HashSet<Key> = list.iter().map(key).collect();
        self.hidden.retain(|k| keys.contains(k));
        list.retain(|t| !self.hidden.contains(&key(t)));
        match &mut self.seen {
            None => {
                self.seen = Some(keys);
                vec![]
            }
            Some(seen) => {
                let fresh = list.iter().rev().filter(|t| !seen.contains(&key(t)) && now - t.at < RECENT).cloned().collect();
                if seen.len() > 5000 {
                    *seen = keys;
                } else {
                    seen.extend(keys);
                }
                fresh
            }
        }
    }
}

enum Found {
    List(Vec<Toast>),
    Denied,
}

struct Service {
    store: Option<Store>,
    listener: Option<Listener>,
    asked: bool,
    saved: Saved,
    ledger: Ledger,
    senders: HashMap<String, (Sender, Instant)>,
    list: Vec<Toast>,
    /// The latest arrivals, to open even if their app has withdrawn them.
    recent: Vec<Toast>,
    allowed: Option<bool>,
    polled: Instant,
    wait: Duration,
    failed: bool,
}

impl Service {
    fn new() -> Service {
        let saved: Saved = config::load_json(FILE);
        let dnd = saved.dnd;
        bus::post(move |s| s.notes.dnd = dnd);
        Service {
            store: Store::system(),
            listener: Listener::new().map_err(|e| crate::log!("notification listener: {e}")).ok(),
            asked: false,
            ledger: Ledger { seen: None, hidden: saved.hidden.iter().copied().collect() },
            saved,
            senders: HashMap::new(),
            list: vec![],
            recent: vec![],
            allowed: None,
            polled: Instant::now(),
            wait: Duration::ZERO,
            failed: false,
        }
    }

    fn run(mut self, rx: Receiver<NoteCmd>) {
        self.poll();
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(c) => {
                    self.command(c);
                    while let Ok(c) = rx.try_recv() {
                        self.command(c);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let wrote = self.allowed == Some(true) && !self.failed && self.store.as_ref().is_some_and(Store::changed);
            if wrote || self.polled.elapsed() >= self.wait {
                self.poll();
            }
        }
    }

    fn read(&mut self) -> anyhow::Result<Found> {
        let ask = |l: &Option<Listener>| l.as_ref().map_or(Access::Unknown, Listener::access);
        let mut access = ask(&self.listener);
        if access == Access::Unknown && !std::mem::replace(&mut self.asked, true) {
            if let Some(Err(e)) = self.listener.as_ref().map(Listener::request) {
                crate::log!("notification access: {e}");
            }
            access = ask(&self.listener);
        }
        if access == Access::Denied {
            self.wait = Duration::from_secs(3);
            return Ok(Found::Denied);
        }
        if self.store.is_none() {
            self.store = Store::system();
        }
        let why = match self.store.as_mut().map(Store::load) {
            Some(Ok(l)) => {
                self.failed = false;
                self.wait = Duration::from_secs(60);
                return Ok(Found::List(l));
            }
            Some(Err(e)) => e,
            None => anyhow::anyhow!("no notification store"),
        };
        if !std::mem::replace(&mut self.failed, true) {
            crate::log!("{why:#}");
        }
        self.wait = Duration::from_secs(4);
        match (&mut self.listener, access) {
            (Some(l), Access::Allowed) => Ok(Found::List(l.load()?)),
            _ => Err(why),
        }
    }

    fn poll(&mut self) {
        let found = self.read();
        self.polled = Instant::now();
        match found {
            Ok(Found::List(l)) => self.publish(l),
            // Nothing works: the settings page is the only thing left to offer.
            Err(_) if self.allowed.is_some() => {}
            Ok(Found::Denied) | Err(_) => {
                if self.allowed != Some(false) {
                    self.allowed = Some(false);
                    self.ledger.seen = None;
                    self.list.clear();
                    bus::post(|s| {
                        s.notes.allowed = false;
                        s.notes.items.clear();
                        s.notes.queue.clear();
                    });
                }
            }
        }
    }

    fn sender(&mut self, t: &Toast) -> &Sender {
        // Early in a session the shell may not know every app yet.
        let again = self.senders.get(&t.app_id).is_some_and(|(s, at)| s.icon.is_none() && at.elapsed().as_secs() > 300);
        if again {
            self.senders.remove(&t.app_id);
        }
        &self.senders.entry(t.app_id.clone()).or_insert_with(|| (Sender::resolve(&t.app_id, &t.app), Instant::now())).0
    }
    fn note(&mut self, t: &Toast) -> Note {
        let s = self.sender(t);
        Note { id: t.id, app: s.name.clone(), app_id: t.app_id.clone(), icon: s.icon.clone(), title: t.title.clone(), body: t.body.clone(), at: store::local(t.at) }
    }

    fn publish(&mut self, mut list: Vec<Toast>) {
        let fresh = self.ledger.sort_out(&mut list, store::now_ticks());
        if self.saved.hidden.iter().any(|k| !self.ledger.hidden.contains(k)) {
            self.saved.hidden.retain(|k| self.ledger.hidden.contains(k));
            self.save();
        }
        if self.allowed == Some(true) && list == self.list {
            return;
        }
        self.allowed = Some(true);
        let items: Vec<Note> = list.iter().take(SHOWN).map(|t| self.note(t)).collect();
        self.list = list;

        let cfg = config::get();
        let mut code = None;
        let mut popups = vec![];
        for t in &fresh {
            let n = self.note(t);
            if is_muted(&cfg, &n.app, &n.app_id) {
                continue;
            }
            match cfg.notifications.codes.then(|| codes::find(&n.title, &n.body)).flatten() {
                Some(c) => code = Some((Code { code: c, app: n.app, from: f64::INFINITY, until: f64::INFINITY }, n.at)),
                None if cfg.notifications.popups => popups.push(n),
                None => {}
            }
        }
        self.recent.extend(fresh);
        let extra = self.recent.len().saturating_sub(20);
        self.recent.drain(..extra);
        let copied = cfg.notifications.copy_codes && !self.saved.dnd;
        if let (true, Some((c, _))) = (copied, &code) {
            clipboard::set_text(&c.code);
        }
        bus::post(move |s| {
            let focused = s.cfg.focus.mute_notifications && s.focus.session.as_ref().is_some_and(|f| !f.on_break && f.paused_s.is_none());
            let n = &mut s.notes;
            n.allowed = true;
            n.items = items;
            if n.dnd {
                return;
            }
            if let Some((c, at)) = code {
                n.code = Some(c);
                n.code_at = at;
                n.copied = copied;
            }
            // Someone in a focus session still has to type the code they asked for.
            if !focused {
                n.queue.extend(popups);
                let extra = n.queue.len().saturating_sub(QUEUED);
                n.queue.drain(..extra);
            }
        });
    }

    fn save(&self) {
        config::save_json(FILE, &self.saved);
    }

    /// Takes toasts off the list, and out of Windows when it lets us.
    fn hide(&mut self, keys: &[Key], all: bool) {
        let l = self.listener.as_ref().filter(|l| l.access() == Access::Allowed);
        let cleared = all && l.is_some_and(|l| l.clear().is_ok());
        let kept: Vec<Key> = keys.iter().copied().filter(|k| !cleared && !l.is_some_and(|l| l.remove(k.0).is_ok())).collect();
        self.ledger.hidden.extend(keys);
        self.list.retain(|t| !keys.contains(&key(t)));
        let ids: Vec<u32> = keys.iter().map(|k| k.0).collect();
        bus::post(move |s| s.notes.items.retain(|n| !ids.contains(&n.id)));
        if !kept.is_empty() {
            self.saved.hidden.extend(kept);
            self.save();
        }
    }

    fn command(&mut self, c: NoteCmd) {
        match c {
            NoteCmd::Dismiss(id) => {
                let keys: Vec<Key> = self.list.iter().filter(|t| t.id == id).map(key).collect();
                self.hide(&keys, false);
            }
            NoteCmd::Clear => {
                // Anything that arrived in the last moment still gets its popup.
                self.poll();
                let keys: Vec<Key> = self.list.iter().map(key).collect();
                self.hide(&keys, true);
            }
            NoteCmd::Open(id) => {
                let Some(t) = self.list.iter().chain(self.recent.iter().rev()).find(|t| t.id == id).cloned() else { return };
                let s = self.sender(&t).clone();
                let k = key(&t);
                super::spawn("notification-open", move || s.open(&t.app_id, &t.launch));
                self.hide(&[k], false);
            }
            NoteCmd::Dnd(on) => {
                self.saved.dnd = on;
                self.save();
                bus::post(move |s| {
                    s.notes.dnd = on;
                    if on {
                        s.notes.queue.clear();
                    }
                });
            }
            NoteCmd::Mute(app, on) => config::update(|c| {
                let l = &mut c.notifications.muted_apps;
                l.retain(|m| m.to_lowercase() != app.to_lowercase());
                if on {
                    l.push(app);
                }
            }),
            NoteCmd::Copy(t) => clipboard::set_text(&t),
            NoteCmd::Settings => sender::shell_open("ms-settings:privacy-notifications".into()),
        }
    }
}

pub fn demo() -> Notes {
    use chrono::TimeZone;
    let t = |mo, d, h, m| Local.with_ymd_and_hms(2026, mo, d, h, m, 0).single();
    let n = |id, app: &str, c: Option<[u8; 3]>, title: &str, body: &str, at| Note {
        id,
        app: app.into(),
        app_id: app.to_lowercase(),
        icon: c.map(super::apps::demo_icon),
        title: title.into(),
        body: body.into(),
        at,
    };
    let (mail, chat, store) = (Some([54, 120, 230]), Some([88, 101, 242]), Some([30, 160, 120]));
    Notes {
        items: vec![
            n(1, "Mail", mail, "Your train tickets", "Uppsala, 4 December, 08:12", t(12, 1, 11, 48)),
            n(2, "Discord", chat, "Sam", "Sent you the new build", t(12, 1, 10, 5)),
            n(3, "Discord", chat, "Sam", "The blur on the panel still flickers when it opens on the second monitor. Can you take a look before the review?", t(11, 30, 22, 41)),
            n(4, "Discord", chat, "Robin", "Dinner on Friday?", t(11, 30, 21, 17)),
            n(5, "Discord", chat, "Kim", "Thanks!", t(11, 30, 19, 2)),
            n(6, "Discord", chat, "Design", "Kim: New icons are in the folder", t(11, 30, 16, 30)),
            n(7, "Mail", mail, "Invoice for November", "Paid", t(11, 30, 9, 3)),
            n(8, "Photos", None, "3 new memories", "", t(11, 29, 18, 20)),
            n(9, "Store", store, "Update installed", "Terminal", t(11, 28, 13, 0)),
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(id: u32, at: i64) -> Toast {
        Toast { id, at, title: format!("t{id}"), ..Default::default() }
    }

    #[test]
    fn only_new_toasts_pop() {
        const S: i64 = 10_000_000;
        let now = 1000 * S;
        let mut l = Ledger::default();
        let ids = |v: Vec<Toast>| v.iter().map(|t| t.id).collect::<Vec<_>>();
        let first = vec![toast(2, now - S), toast(1, now - 5 * S)];
        assert_eq!(ids(l.sort_out(&mut first.clone(), now)), [0; 0]);
        assert_eq!(ids(l.sort_out(&mut first.clone(), now)), [0; 0]);
        let mut two = vec![toast(4, now), toast(3, now), toast(2, now - S), toast(1, now - 5 * S)];
        assert_eq!(ids(l.sort_out(&mut two, now)), [3, 4]);
        // Replaced in place, vanished and back again, and synced in late.
        assert_eq!(ids(l.sort_out(&mut vec![toast(4, now + S)], now + S)), [4]);
        assert_eq!(ids(l.sort_out(&mut two, now + S)), [0; 0]);
        assert_eq!(ids(l.sort_out(&mut vec![toast(9, now - 900 * S)], now)), [0; 0]);
    }

    #[test]
    fn dismissed_toasts_stay_away() {
        let mut l = Ledger::default();
        l.hidden.insert((1, 10));
        let mut a = vec![toast(2, 20), toast(1, 10)];
        l.sort_out(&mut a, 30);
        assert_eq!(a.len(), 1);
        l.sort_out(&mut vec![toast(2, 20)], 30);
        assert!(l.hidden.is_empty());
        let mut again = vec![toast(1, 40)];
        assert_eq!(l.sort_out(&mut again, 40).len(), 1);
    }

    #[test]
    fn muting_matches_names_and_ids() {
        let mut c = config::Config::default();
        c.notifications.muted_apps = vec!["Överblick".into(), "vendor.app".into()];
        assert!(is_muted(&c, "överblick", ""));
        assert!(is_muted(&c, "App", "Vendor.App"));
        assert!(!is_muted(&c, "Mail", ""));
    }

    /// Runs one real read-and-publish round. Counts and timings only; nothing is changed.
    #[test]
    #[ignore]
    fn live_round() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        // SAFETY: the only test that touches the environment, and it runs alone.
        unsafe { std::env::set_var("TOPBAR_HOME", std::env::temp_dir().join("topbar-test-round")) };
        let rx = bus::init();
        let mut s = crate::state::State::empty(config::get());
        let mut v = Service::new();
        for name in ["first", "second", "without store"] {
            if name == "without store" {
                v.store = Some(Store::new("C:/nowhere/x.db".into()));
            }
            let t = Instant::now();
            v.poll();
            let took = t.elapsed();
            let mut posts = 0;
            while let Ok(f) = rx.try_recv() {
                f(&mut s);
                posts += 1;
            }
            let n = &s.notes;
            println!(
                "{name}: {took:?}, posts {posts}, items {}, apps {}, icons {}, queued {}, code {}",
                n.items.len(),
                n.items.iter().map(|i| &i.app).collect::<HashSet<_>>().len(),
                n.items.iter().filter(|i| i.icon.is_some()).count(),
                n.queue.len(),
                n.code.is_some()
            );
        }
        let codes = v.list.iter().filter(|t| codes::find(&t.title, &t.body).is_some()).count();
        println!("codes found among {} real toasts: {codes}", v.list.len());
    }
}
