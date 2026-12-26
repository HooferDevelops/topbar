//! Hosts other programs' notification-area icons while Explorer keeps running.
//!
//! `Shell_NotifyIcon` finds the window of class "Shell_TrayWnd" that is first in z-order and sends
//! it `WM_COPYDATA`. `host` puts a hidden window of that class above Explorer's, reads what comes
//! in, passes everything on and returns Explorer's answer. One "TaskbarCreated" message makes
//! running programs add their icons again.
//!
//! Why this way: UI Automation only sees icons while Explorer's overflow flyout is open, has no
//! images for them, and can only invoke, not right-click. Reading Explorer's memory or loading a
//! DLL into it breaks with Windows updates. This uses nothing but the messages the shell API
//! itself sends, Explorer's own tray stays complete, and when the window goes away (also in a
//! crash) programs reach Explorer directly again.
mod host;
mod icon;
mod table;
mod wire;

use crate::bus::Chan;
use crate::gfx::Image;
use crate::ui::Rect;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use table::{Event, Table};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, CopyIcon, DestroyIcon, HICON, SendNotifyMessageW};

#[derive(Clone, Debug, Default)]
pub struct Tray {
    pub icons: Vec<TrayIcon>,
    pub saved: Saved,
    /// The panel is showing.
    pub open: bool,
    /// The bar only has room for the chevron.
    pub collapsed: bool,
    /// Icon being dragged between the pill and the panel.
    pub drag: Option<Drag>,
    /// Icon that was just dropped, where, and when; it moves to its place from there.
    pub landed: Option<(u64, (f32, f32), f64)>,
    /// Where the pill is.
    pub pill: Rect,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayIcon {
    pub key: u64,
    pub tip: String,
    pub icon: Option<Image>,
    /// Program id, stable between runs.
    pub id: String,
    /// Kept in the taskbar by the user's Windows settings.
    pub promoted: bool,
    /// The program shows its own popup in place of the tip.
    pub popup: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub key: u64,
    pub at: (f32, f32),
    pub from_pill: bool,
}
/// The user's choice, by program id. Programs in neither list follow Windows' setting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// In the pill, in order.
    pub inline: Vec<String>,
    /// In the panel.
    pub hidden: Vec<String>,
}

/// Most icons the pill shows.
const MAX: usize = 6;
/// How many it takes by itself until the user arranges them.
const AUTO: usize = 3;

impl Tray {
    /// Icons for the pill and for the panel.
    pub fn split(&self) -> (Vec<&TrayIcon>, Vec<&TrayIcon>) {
        let (mut inline, hidden) = self.full_split();
        if self.collapsed {
            inline.extend(hidden);
            (vec![], inline)
        } else {
            (inline, hidden)
        }
    }

    /// The user's arrangement before fitting the bar to the screen.
    pub fn full_split(&self) -> (Vec<&TrayIcon>, Vec<&TrayIcon>) {
        let s = &self.saved;
        let known = |i: &TrayIcon| s.inline.contains(&i.id) || s.hidden.contains(&i.id);
        let mut a: Vec<&TrayIcon> = s.inline.iter().filter_map(|id| self.icons.iter().find(|i| i.id == *id)).take(MAX).collect();
        let mut more: Vec<&TrayIcon> = self.icons.iter().filter(|i| i.promoted && !known(i)).collect();
        let mut max = MAX;
        if s.inline.is_empty() && s.hidden.is_empty() {
            max = AUTO.max(more.len()).min(MAX);
            more.extend(self.icons.iter().filter(|i| !i.promoted));
        }
        a.extend(more.into_iter().take(max.saturating_sub(a.len())));
        let b = self.icons.iter().filter(|i| a.iter().all(|x| x.key != i.key)).collect();
        (a, b)
    }

    /// Moves an icon to a position in the pill, or to the panel. Everything else stays where it
    /// is showing now.
    pub fn place(&mut self, key: u64, to: Option<usize>) {
        let Some(id) = self.icons.iter().find(|i| i.key == key).map(|i| i.id.clone()) else { return };
        let (a, b) = self.full_split();
        let a: Vec<String> = a.iter().map(|i| i.id.clone()).filter(|i| *i != id).collect();
        let b: Vec<String> = b.iter().map(|i| i.id.clone()).filter(|i| *i != id).collect();
        let s = &mut self.saved;
        s.inline.retain(|i| *i != id && !b.contains(i));
        s.hidden.retain(|i| *i != id);
        for i in &a {
            if !s.inline.contains(i) {
                s.inline.push(i.clone());
            }
        }
        for i in b {
            if !s.hidden.contains(&i) {
                s.hidden.push(i);
            }
        }
        match to {
            Some(n) => {
                // Programs that are not running keep their place in the list.
                let at = a.get(n).and_then(|next| s.inline.iter().position(|i| i == next)).unwrap_or(s.inline.len());
                s.inline.insert(at, id);
            }
            None => s.hidden.push(id),
        }
        CMD.send(TrayCmd::Save(self.saved.clone()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    Right,
    Middle,
    Double,
}

/// Screen pixels for the callback and for the program's icon rectangle queries.
#[derive(Clone, Copy, Debug)]
pub struct IconPosition {
    pub anchor: (i32, i32),
    pub origin: (i32, i32),
    pub size: (i32, i32),
}

#[derive(Clone, Debug)]
pub enum TrayCmd {
    /// (icon key, button, screen position in pixels)
    Click(u64, Click, IconPosition),
    /// The pointer is on this icon, or on none.
    Point(Option<(u64, IconPosition)>),
    /// Opens or closes the program's own popup.
    Popup(u64, bool, IconPosition),
    /// These icons are on screen; the others need no redraw when their image changes.
    Watch(Vec<u64>),
    Save(Saved),
}

pub static CMD: Chan<TrayCmd> = Chan::new();

const FILE: &str = "tray.json";

pub fn start() {
    // Taking part in the tray concerns every running program; the simulator must not.
    if std::env::args().nth(1).as_deref() == Some("sim") {
        return;
    }
    super::spawn("tray-commands", || {
        let rx = CMD.open();
        let saved: Saved = crate::config::load_json(FILE);
        crate::bus::post(move |s| s.tray.saved = saved);
        for c in rx {
            command(c);
        }
    });
    super::spawn("tray", host::run);
}

fn command(c: TrayCmd) {
    match c {
        TrayCmd::Click(key, b, at) => tell(key, Event::Click(b), at),
        TrayCmd::Popup(key, on, at) => tell(key, Event::Popup(on), at),
        TrayCmd::Point(p) => {
            {
                let mut c = core();
                c.pointed = p.map_or(0, |p| p.0);
                c.publish();
            }
            if let Some((key, at)) = p {
                tell(key, Event::Move, at);
            }
        }
        TrayCmd::Watch(keys) => {
            let mut c = core();
            c.watched = Some(keys);
            c.publish();
        }
        TrayCmd::Save(s) => crate::config::save_json(FILE, &s),
    }
}

/// Sends the program its callback message.
fn tell(key: u64, e: Event, at: IconPosition) {
    let (hwnd, pid, callback, messages) = {
        let mut c = core();
        let Some(i) = c.table.get(key) else { return };
        i.touched = Some((Instant::now(), at));
        i.ours |= matches!(e, Event::Click(_));
        (HWND(i.hwnd as _), i.pid, i.callback, i.messages(e, at.anchor))
    };
    if callback == 0 {
        return;
    }
    unsafe {
        if matches!(e, Event::Click(_)) {
            // Its menu only closes properly if the program can come to the foreground.
            let _ = AllowSetForegroundWindow(pid);
        }
        for (w, l) in messages {
            let _ = SendNotifyMessageW(hwnd, callback, WPARAM(w), LPARAM(l));
        }
    }
}

/// Shortest time between two images of one icon.
const FRAME: Duration = Duration::from_millis(125);

struct Owned(HICON);
unsafe impl Send for Owned {}
impl Drop for Owned {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// Image history of one icon.
#[derive(Default)]
struct Art {
    last: Option<Instant>,
    /// Newest image that came too soon; `Some(None)` is a blank one.
    pending: Option<Option<Owned>>,
    /// Recent frames, so an animation is uploaded once and not over and over.
    frames: Vec<(u64, Image)>,
}

#[derive(Default)]
struct Core {
    table: Table,
    art: HashMap<u64, Art>,
    pointed: u64,
    watched: Option<Vec<u64>>,
    shown: Vec<TrayIcon>,
}

static CORE: Mutex<Option<Core>> = Mutex::new(None);

struct Guard(MutexGuard<'static, Option<Core>>);
impl std::ops::Deref for Guard {
    type Target = Core;
    fn deref(&self) -> &Core {
        self.0.as_ref().unwrap()
    }
}
impl std::ops::DerefMut for Guard {
    fn deref_mut(&mut self) -> &mut Core {
        self.0.as_mut().unwrap()
    }
}
/// Never hold this across a call that sends a message.
fn core() -> Guard {
    let mut g = CORE.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_default();
    Guard(g)
}

impl Core {
    /// Takes over a new image (0 = blank). The handle is only valid during this call.
    /// Returns true if it has to wait for `flush`.
    fn image(&mut self, key: u64, icon: isize) -> bool {
        let h = HICON(icon as _);
        let a = self.art.entry(key).or_default();
        if a.last.is_some_and(|t| t.elapsed() < FRAME) {
            a.pending = if icon == 0 { Some(None) } else { unsafe { CopyIcon(h) }.ok().map(|i| Some(Owned(i))) };
            return a.pending.is_some();
        }
        a.pending = None;
        self.paint(key, (icon != 0).then_some(h));
        false
    }

    fn paint(&mut self, key: u64, icon: Option<HICON>) {
        let a = self.art.entry(key).or_default();
        a.last = Some(Instant::now());
        let img = match icon {
            None => None,
            Some(i) => {
                let Some((w, h, mut px)) = icon::pixels(i) else { return };
                icon::for_dark(&mut px);
                let mut hash = DefaultHasher::new();
                (w, h, &px).hash(&mut hash);
                let hash = hash.finish();
                let at = a.frames.iter().position(|f| f.0 == hash).unwrap_or_else(|| {
                    if a.frames.len() >= 24 {
                        a.frames.remove(0);
                    }
                    a.frames.push((hash, Image::from_rgba(w, h, px)));
                    a.frames.len() - 1
                });
                Some(a.frames[at].1.clone())
            }
        };
        if let Some(e) = self.table.get(key) {
            e.image = img;
        }
    }

    /// Shows images that had to wait. Returns true if some still do.
    fn flush(&mut self) -> bool {
        let due: Vec<u64> = self.art.iter().filter(|(_, a)| a.pending.is_some() && a.last.is_none_or(|t| t.elapsed() >= FRAME)).map(|(k, _)| *k).collect();
        for k in due {
            if let Some(p) = self.art.get_mut(&k).and_then(|a| a.pending.take()) {
                self.paint(k, p.as_ref().map(|o| o.0));
            }
        }
        self.publish();
        self.art.values().any(|a| a.pending.is_some())
    }

    fn sweep(&mut self, alive: impl Fn(isize, u32) -> bool) {
        self.table.sweep(alive);
        self.publish();
    }

    fn clear(&mut self) {
        self.table.items.clear();
        self.publish();
    }

    /// Updates the UI if something it shows is different. Tips change often and matter only
    /// while the pointer is there.
    fn publish(&mut self) {
        let items = &self.table.items;
        self.art.retain(|k, _| items.iter().any(|e| e.key == *k));
        let now: Vec<TrayIcon> = items
            .iter()
            .filter(|e| e.visible())
            .map(|e| TrayIcon { key: e.key, tip: e.tip.clone(), icon: e.image.clone(), id: e.id.clone(), promoted: e.promoted, popup: e.popup() })
            .collect();
        let watched = |k: &u64| self.watched.as_ref().is_none_or(|w| w.contains(k));
        let same = |(a, b): (&TrayIcon, &TrayIcon)| {
            (a.key, a.popup, a.promoted) == (b.key, b.popup, b.promoted) && (a.icon == b.icon || !watched(&b.key)) && (a.tip == b.tip || self.pointed != b.key)
        };
        if now.len() == self.shown.len() && self.shown.iter().zip(&now).all(same) {
            return;
        }
        self.shown.clone_from(&now);
        crate::bus::post(move |s| s.tray.icons = now);
    }
}

pub fn demo() -> Tray {
    let i = |key, id: &str, tip: &str, icon, promoted| TrayIcon { key, tip: tip.into(), icon: Some(icon), id: id.into(), promoted, popup: false };
    let (w, dark) = ([240, 240, 240], [38, 50, 72]);
    Tray {
        icons: vec![
            i(1, "steam", "Steam", demo_icon(32, dark, 0.5, 0.30, [205, 220, 235]), true),
            i(2, "backup", "Backup\nUp to date", demo_icon(32, [70, 170, 115], 0.28, 0.18, w), true),
            i(3, "vpn", "VPN", demo_icon(16, [230, 150, 60], 0.5, 0.0, w), true),
            i(4, "notes", "Notes", demo_icon(24, [250, 205, 80], 0.2, 0.0, w), false),
            i(5, "graphics", "Graphics settings", demo_icon(32, [120, 190, 40], 0.12, 0.26, [20, 30, 10]), false),
            i(6, "sync", "Cloud drive\n2 of 148 files remaining (1.2 GB)\nQuarterly planning recording, final version.mp4", demo_icon(16, w, 0.5, 0.36, [0, 0, 0]), false),
            i(7, "mouse", "Mouse: 82%", demo_icon(32, [40, 40, 44], 0.3, 0.22, [90, 220, 210]), false),
            i(8, "chat", "Chat", demo_icon(32, [105, 95, 235], 0.4, 0.2, w), false),
            i(9, "scan", "Protected", demo_icon(20, [60, 130, 230], 0.35, 0.0, w), false),
        ],
        ..Default::default()
    }
}

/// Rounded shape with a dot in it. Radius and dot are fractions of the size.
fn demo_icon(n: u32, c: [u8; 3], radius: f32, dot: f32, inner: [u8; 3]) -> Image {
    let (s, r) = (n as f32, radius * n as f32);
    let half = s * 0.5 - 0.5;
    let mut px = vec![];
    for i in 0..n * n {
        let (x, y) = ((i % n) as f32 + 0.5 - s * 0.5, (i / n) as f32 + 0.5 - s * 0.5);
        let q = |v: f32| (v.abs() - (half - r)).max(0.0);
        let edge = (0.5 - (q(x).hypot(q(y)) - r)).clamp(0.0, 1.0);
        let k = (0.5 - (x.hypot(y) - dot * s)).clamp(0.0, 1.0);
        let cut = inner == [0, 0, 0];
        px.extend((0..3).map(|j| if cut { c[j] } else { (c[j] as f32 + (inner[j] as f32 - c[j] as f32) * k) as u8 }));
        px.push((edge * if cut { 1.0 - k } else { 1.0 } * 255.0) as u8);
    }
    Image::from_rgba(n, n, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tray(n: u64, promoted: &[u64]) -> Tray {
        let icons = (1..=n).map(|k| TrayIcon { key: k, id: format!("p{k}"), promoted: promoted.contains(&k), ..Default::default() }).collect();
        Tray { icons, ..Default::default() }
    }
    fn keys(t: &Tray) -> (Vec<u64>, Vec<u64>) {
        let (a, b) = t.split();
        (a.iter().map(|i| i.key).collect(), b.iter().map(|i| i.key).collect())
    }

    #[test]
    fn fills_the_pill_until_arranged() {
        assert_eq!(keys(&tray(2, &[])), (vec![1, 2], vec![]));
        assert_eq!(keys(&tray(5, &[4])), (vec![4, 1, 2], vec![3, 5]));
        assert_eq!(keys(&tray(9, &[2, 3, 4, 5])), (vec![2, 3, 4, 5], vec![1, 6, 7, 8, 9]));
        assert_eq!(keys(&tray(9, &[1, 2, 3, 4, 5, 6, 7, 8])).0.len(), MAX);
    }

    #[test]
    fn collapsing_keeps_the_display_order_and_does_not_change_pins() {
        let mut t = tray(5, &[4]);
        t.place(5, Some(0));
        let normal = keys(&t);
        let saved = t.saved.clone();
        t.collapsed = true;
        assert_eq!(keys(&t), (vec![], vec![5, 4, 1, 2, 3]));
        assert_eq!(t.full_split().0.len(), normal.0.len());
        assert_eq!(t.saved, saved);
        t.collapsed = false;
        assert_eq!(keys(&t), normal);
    }

    #[test]
    fn pinning_in_a_collapsed_panel_preserves_the_other_pins() {
        let mut t = tray(5, &[]);
        t.collapsed = true;
        t.place(5, Some(usize::MAX));
        t.collapsed = false;
        assert_eq!(keys(&t), (vec![1, 2, 3, 5], vec![4]));
    }

    #[test]
    fn arranging_keeps_the_rest() {
        let mut t = tray(5, &[]);
        t.place(2, None);
        assert_eq!(keys(&t), (vec![1, 3], vec![2, 4, 5]));
        t.place(5, Some(0));
        assert_eq!(keys(&t), (vec![5, 1, 3], vec![2, 4]));
        t.place(5, Some(2));
        assert_eq!(keys(&t), (vec![1, 3, 5], vec![2, 4]));
        // New programs go to the panel, unless Windows shows them.
        t.icons.push(TrayIcon { key: 6, id: "p6".into(), ..Default::default() });
        t.icons.push(TrayIcon { key: 7, id: "p7".into(), promoted: true, ..Default::default() });
        assert_eq!(keys(&t), (vec![1, 3, 5, 7], vec![2, 4, 6]));
        t.place(7, None);
        assert_eq!(keys(&t), (vec![1, 3, 5], vec![2, 4, 6, 7]));
        t.place(99, None);
    }

    #[test]
    fn closed_programs_keep_their_place() {
        let mut t = tray(4, &[]);
        t.place(4, Some(3));
        assert_eq!(keys(&t).0, [1, 2, 3, 4]);
        let gone = t.icons.remove(1);
        t.place(4, Some(1));
        assert_eq!(keys(&t).0, [1, 4, 3]);
        t.icons.push(gone);
        assert_eq!(keys(&t).0, [1, 2, 4, 3]);
        t.place(1, None);
        t.place(2, None);
        t.place(3, None);
        t.place(4, None);
        assert_eq!(keys(&t).0.len(), 0);
    }

    #[test]
    fn a_full_pill_overflows() {
        let mut t = tray(8, &[]);
        for k in 1..=8 {
            t.place(k, Some(0));
        }
        assert_eq!(keys(&t), (vec![8, 7, 6, 5, 4, 3], vec![1, 2]));
    }
}
