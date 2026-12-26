//! The icons programs have asked for, and what to tell them when they are clicked. No system calls.
use super::wire::{Nid, Op};
use super::{Click, IconPosition};
use crate::gfx::Image;
use std::time::{Duration, Instant};
use windows::core::GUID;

const HIDDEN: u32 = 1;

const MOUSE_MOVE: u32 = 0x200;
const L_DOWN: u32 = 0x201;
const L_UP: u32 = 0x202;
const L_DOUBLE: u32 = 0x203;
const R_DOWN: u32 = 0x204;
const R_UP: u32 = 0x205;
const M_DOWN: u32 = 0x207;
const M_UP: u32 = 0x208;
const CONTEXT_MENU: u32 = 0x7B;
const NIN_SELECT: u32 = 0x400;
const NIN_POPUP_OPEN: u32 = 0x406;
const NIN_POPUP_CLOSE: u32 = 0x407;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Click(Click),
    Move,
    Popup(bool),
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub key: u64,
    /// Program id, stable between runs.
    pub id: String,
    pub hwnd: isize,
    pub uid: u32,
    pub guid: Option<GUID>,
    pub pid: u32,
    pub callback: u32,
    pub version: u32,
    pub tip: String,
    pub image: Option<Image>,
    pub promoted: bool,
    show_tip: bool,
    state: u32,
    /// Has had an image at some point. Programs that blink swap it for nothing.
    drawn: bool,
    /// Last contact in the bar and where the icon was.
    pub touched: Option<(Instant, IconPosition)>,
    /// The program was last used from the bar, not from Explorer.
    pub ours: bool,
}

impl Entry {
    pub fn visible(&self) -> bool {
        self.drawn && self.state & HIDDEN == 0
    }
    /// The program shows something of its own in place of a tooltip.
    pub fn popup(&self) -> bool {
        self.version >= 4 && !self.show_tip
    }
    /// The (wParam, lParam) pairs of the program's callback message for something that
    /// happened at screen position `at`.
    pub fn messages(&self, e: Event, at: (i32, i32)) -> Vec<(usize, isize)> {
        let v3 = self.version >= 3;
        let list: &[u32] = match e {
            Event::Click(Click::Left) if v3 => &[L_DOWN, L_UP, NIN_SELECT],
            Event::Click(Click::Left) => &[L_DOWN, L_UP],
            Event::Click(Click::Double) if v3 => &[L_DOUBLE, L_UP, NIN_SELECT],
            Event::Click(Click::Double) => &[L_DOUBLE, L_UP],
            Event::Click(Click::Right) if v3 => &[R_DOWN, R_UP, CONTEXT_MENU],
            Event::Click(Click::Right) => &[R_DOWN, R_UP],
            Event::Click(Click::Middle) => &[M_DOWN, M_UP],
            Event::Move => &[MOUSE_MOVE],
            Event::Popup(on) if self.popup() => {
                if on {
                    &[NIN_POPUP_OPEN]
                } else {
                    &[NIN_POPUP_CLOSE]
                }
            }
            Event::Popup(_) => &[],
        };
        let one = |m: &u32| {
            if self.version >= 4 { (pack(at.0, at.1) as usize, (m | (self.uid & 0xFFFF) << 16) as isize) } else { (self.uid as usize, *m as isize) }
        };
        list.iter().map(one).collect()
    }
}

/// Two 16-bit numbers in one, as in MAKELONG.
pub fn pack(x: i32, y: i32) -> u32 {
    (x as u16 as u32) | (y as u16 as u32) << 16
}

/// What a message did to the table.
#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    pub key: u64,
    pub changed: bool,
    /// First time this icon is seen.
    pub new: bool,
    /// New image handle; 0 means blank.
    pub icon: Option<isize>,
}

#[derive(Default)]
pub struct Table {
    next: u64,
    pub items: Vec<Entry>,
}

/// Volume, network and power: Windows' own, and the bar has them already.
fn system_icon(g: &GUID) -> bool {
    matches!(g.data1, 0x7820_AE73..=0x7820_AE75) && g.data2 == 0x23E3
}

impl Table {
    pub fn find(&self, hwnd: isize, uid: u32, guid: Option<GUID>) -> Option<usize> {
        let same = |e: &Entry| e.hwnd == hwnd && e.uid == uid;
        match guid {
            Some(_) => self.items.iter().position(|e| e.guid == guid).or_else(|| self.items.iter().position(|e| e.guid.is_none() && same(e))),
            None => self.items.iter().position(same),
        }
    }
    pub fn get(&mut self, key: u64) -> Option<&mut Entry> {
        self.items.iter_mut().find(|e| e.key == key)
    }

    /// Carries out a message. `accepted` is whether Explorer agreed to it; `owner` gives the
    /// process id (0 if the window is gone) and file name of the program behind the icon.
    pub fn apply(&mut self, op: Op, n: &Nid, accepted: bool, owner: impl FnOnce() -> (u32, String)) -> Option<Applied> {
        if n.guid.as_ref().is_some_and(system_icon) {
            return None;
        }
        let at = self.find(n.hwnd, n.uid, n.guid);
        match (op, at) {
            (Op::SetFocus, _) => None,
            (Op::Delete, at) => {
                let e = self.items.remove(at?);
                Some(Applied { key: e.key, changed: e.visible(), ..Default::default() })
            }
            (Op::SetVersion, at) => {
                let e = &mut self.items[at?];
                if matches!(n.version, 0 | 3 | 4) {
                    let was = e.popup();
                    e.version = n.version;
                    return Some(Applied { key: e.key, changed: was != e.popup(), ..Default::default() });
                }
                None
            }
            (Op::Add, _) if !accepted => None,
            (Op::Modify, None) if !accepted => None,
            (Op::Add | Op::Modify, None) => {
                let (pid, exe) = owner();
                if pid == 0 {
                    return None;
                }
                self.next += 1;
                let id = self.program_id(if n.exe.is_empty() { &exe } else { &n.exe }, n.guid);
                self.items.push(Entry { key: self.next, id, hwnd: n.hwnd, uid: n.uid, guid: n.guid, pid, show_tip: true, ..Default::default() });
                let i = self.items.len() - 1;
                Some(Applied { new: true, ..self.merge(i, n) })
            }
            (Op::Add | Op::Modify, Some(i)) => {
                let e = &mut self.items[i];
                // An icon with a GUID can come back from another window or a new run of the program.
                if op == Op::Add && (e.hwnd != n.hwnd || e.uid != n.uid) {
                    let (pid, _) = owner();
                    if pid != 0 {
                        (e.hwnd, e.uid, e.pid) = (n.hwnd, n.uid, pid);
                    }
                }
                Some(self.merge(i, n))
            }
        }
    }

    fn merge(&mut self, i: usize, n: &Nid) -> Applied {
        let e = &mut self.items[i];
        let before = (e.visible(), e.popup());
        let mut changed = false;
        if let Some(c) = n.callback {
            e.callback = c;
        }
        if let Some(t) = &n.tip {
            changed |= *t != e.tip;
            e.tip.clone_from(t);
            e.show_tip = n.show_tip;
        }
        if let Some((bits, mask)) = n.state {
            e.state = e.state & !mask | bits & mask;
        }
        if let Some(h) = n.icon {
            e.drawn |= h != 0;
        }
        Applied { key: e.key, changed: changed || before != (e.visible(), e.popup()), new: false, icon: n.icon }
    }

    /// The file name, with a suffix if the program already has an icon.
    fn program_id(&self, exe: &str, guid: Option<GUID>) -> String {
        let taken = |id: &str| self.items.iter().any(|e| e.id == id);
        if let Some(g) = guid
            && (exe == "explorer.exe" || taken(exe))
        {
            return format!("{exe}:{g:?}");
        }
        if !taken(exe) {
            return exe.into();
        }
        (2..).map(|n| format!("{exe}#{n}")).find(|id| !taken(id)).unwrap_or_default()
    }

    /// Drops icons whose window is gone. Returns their keys.
    pub fn sweep(&mut self, alive: impl Fn(isize, u32) -> bool) -> Vec<u64> {
        let dead: Vec<u64> = self.items.iter().filter(|e| !alive(e.hwnd, e.pid)).map(|e| e.key).collect();
        self.items.retain(|e| !dead.contains(&e.key));
        dead
    }

    /// Answers a position query for an icon that is being used from the bar; otherwise
    /// Explorer knows better.
    pub fn place(&self, q: &super::wire::Query, now: Instant) -> Option<u32> {
        let e = &self.items[self.find(q.hwnd, q.uid, q.guid)?];
        let (when, at) = e.touched?;
        if now.saturating_duration_since(when) > Duration::from_secs(10) {
            return None;
        }
        let (a, b) = if q.size { at.size } else { at.origin };
        Some(pack(a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::super::wire::{Query, notify, tests::Raw};
    use super::*;

    const ICON: u32 = 0x1 | 0x2 | 0x4;

    fn send(t: &mut Table, r: Raw, ok: bool) -> Option<Applied> {
        let (op, n) = notify(&r.bytes()).unwrap();
        t.apply(op, &n, ok, || (42, "app.exe".into()))
    }
    fn add(uid: u32) -> Raw {
        Raw { uid, flags: ICON, callback: 0x8000, icon: 0x99, tip: "App", ..Default::default() }
    }

    #[test]
    fn add_modify_delete() {
        let mut t = Table::default();
        let a = send(&mut t, add(1), true).unwrap();
        assert_eq!((a.new, a.changed, a.icon), (true, true, Some(0x99)));
        let e = &t.items[0];
        assert_eq!((e.id.as_str(), e.pid, e.callback, e.tip.as_str(), e.visible(), e.popup()), ("app.exe", 42, 0x8000, "App", true, false));

        // A tip-only change keeps the rest.
        let m = send(&mut t, Raw { op: 1, uid: 1, flags: 0x4, tip: "Busy", ..Default::default() }, true).unwrap();
        assert_eq!((m.key, m.new, m.changed, m.icon), (a.key, false, true, None));
        assert_eq!((t.items[0].tip.as_str(), t.items[0].callback), ("Busy", 0x8000));
        let same = send(&mut t, Raw { op: 1, uid: 1, flags: 0x4, tip: "Busy", ..Default::default() }, true).unwrap();
        assert!(!same.changed);

        // Other icons are not touched.
        assert!(send(&mut t, Raw { op: 2, uid: 2, ..Default::default() }, false).is_none());
        assert!(send(&mut t, Raw { op: 2, uid: 1, ..Default::default() }, true).unwrap().changed);
        assert!(t.items.is_empty());
    }

    #[test]
    fn follows_explorers_answer() {
        let mut t = Table::default();
        assert!(send(&mut t, add(1), false).is_none());
        // Known to Explorer but not to us: the program missed the announcement.
        assert!(send(&mut t, Raw { op: 1, ..add(1) }, true).unwrap().new);
        // Known to us but not to Explorer, which may have restarted.
        assert!(send(&mut t, Raw { op: 1, tip: "Still", ..add(1) }, false).unwrap().changed);
        assert_eq!(t.items.len(), 1);
        // Adding again updates.
        assert!(!send(&mut t, add(1), true).unwrap().new);
        assert_eq!(t.items.len(), 1);
    }

    #[test]
    fn hidden_state() {
        let mut t = Table::default();
        send(&mut t, Raw { flags: ICON | 0x8, state: (1, 1), ..add(1) }, true);
        assert!(!t.items[0].visible());
        // Bits outside the mask do not count.
        send(&mut t, Raw { op: 1, uid: 1, flags: 0x8, state: (0, 2), ..Default::default() }, true);
        assert!(!t.items[0].visible());
        assert!(send(&mut t, Raw { op: 1, uid: 1, flags: 0x8, state: (0, 1), ..Default::default() }, true).unwrap().changed);
        assert!(t.items[0].visible());
    }

    #[test]
    fn needs_an_image_once() {
        let mut t = Table::default();
        send(&mut t, Raw { flags: 0x1 | 0x4, ..add(1) }, true);
        assert!(!t.items[0].visible());
        send(&mut t, Raw { op: 1, ..add(1) }, true);
        assert!(t.items[0].visible());
        // Blinking icons keep their place.
        let a = send(&mut t, Raw { op: 1, icon: 0, ..add(1) }, true).unwrap();
        assert_eq!((a.changed, a.icon), (false, Some(0)));
        assert!(t.items[0].visible());
    }

    #[test]
    fn balloons_change_nothing() {
        let mut t = Table::default();
        send(&mut t, add(1), true);
        let a = send(&mut t, Raw { op: 1, uid: 1, flags: 0x10, info: "Done", ..Default::default() }, true).unwrap();
        assert_eq!((a.changed, a.icon), (false, None));
        assert_eq!(t.items[0].tip, "App");
    }

    #[test]
    fn guid_icons() {
        let mut t = Table::default();
        let g = |b: u8, hwnd, uid| Raw { flags: ICON | 0x20, guid: [b; 16], hwnd, ..add(uid) };
        send(&mut t, g(1, 0x10, 0), true);
        send(&mut t, g(2, 0x10, 0), true);
        assert_eq!(t.items.len(), 2);
        assert_ne!(t.items[0].id, t.items[1].id);
        // The program restarted and its window changed.
        assert!(!send(&mut t, g(1, 0x20, 5), true).unwrap().new);
        assert_eq!((t.items[0].hwnd, t.items[0].uid), (0x20, 5));
        // Later messages may identify it by window and id alone.
        send(&mut t, Raw { op: 1, hwnd: 0x20, uid: 5, flags: 0x4, tip: "Hi", ..Default::default() }, true);
        assert_eq!(t.items[0].tip, "Hi");
        send(&mut t, Raw { op: 2, flags: 0x20, guid: [2; 16], ..Default::default() }, true);
        assert_eq!(t.items.len(), 1);
        // Windows' volume icon.
        let mut v = [0u8; 16];
        v[..6].copy_from_slice(&[0x73, 0xAE, 0x20, 0x78, 0xE3, 0x23]);
        assert!(send(&mut t, Raw { guid: v, ..g(0, 0x30, 1) }, true).is_none());
    }

    #[test]
    fn callbacks_by_version() {
        let mut t = Table::default();
        send(&mut t, add(0x1_0007), true);
        let v = |t: &mut Table, v| send(t, Raw { op: 4, uid: 0x1_0007, version: v, ..Default::default() }, true);
        let left = Event::Click(Click::Left);
        let right = Event::Click(Click::Right);
        let at = (-5, 300);
        assert_eq!(t.items[0].messages(left, at), [(0x1_0007, 0x201), (0x1_0007, 0x202)]);
        assert_eq!(t.items[0].messages(right, at), [(0x1_0007, 0x204), (0x1_0007, 0x205)]);
        assert_eq!(t.items[0].messages(Event::Click(Click::Double), at)[0].1, 0x203);
        v(&mut t, 3);
        assert_eq!(t.items[0].messages(left, at)[2], (0x1_0007, 0x400));
        assert_eq!(t.items[0].messages(right, at)[2], (0x1_0007, 0x7B));
        assert!(t.items[0].messages(Event::Popup(true), at).is_empty());
        assert!(v(&mut t, 4).unwrap().changed);
        let w = 0x012C_FFFB;
        assert_eq!(t.items[0].messages(left, at), [(w, 0x7_0201), (w, 0x7_0202), (w, 0x7_0400)]);
        assert_eq!(t.items[0].messages(right, at)[2], (w, 0x7_007B));
        assert_eq!(t.items[0].messages(Event::Popup(true), at), [(w, 0x7_0406)]);
        // Unknown versions are refused.
        assert!(v(&mut t, 9).is_none());
        assert_eq!(t.items[0].version, 4);
        // Asking for the standard tip turns the program's own popup off.
        send(&mut t, Raw { op: 1, flags: 0x84, tip: "T", ..add(0x1_0007) }, true);
        assert!(!t.items[0].popup());
    }

    #[test]
    fn dead_owners() {
        let mut t = Table::default();
        send(&mut t, add(1), true);
        send(&mut t, Raw { hwnd: 0x5678, ..add(1) }, true);
        assert_eq!(t.items.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["app.exe", "app.exe#2"]);
        assert_eq!(t.sweep(|h, _| h == 0x5678).len(), 1);
        assert_eq!(t.items[0].hwnd, 0x5678);
        // A window that is already gone never gets in.
        let (op, n) = notify(&add(3).bytes()).unwrap();
        assert!(t.apply(op, &n, true, || (0, String::new())).is_none());
        // The freed name is used again.
        send(&mut t, add(4), true);
        assert_eq!(t.items[1].id, "app.exe");
    }

    #[test]
    fn position() {
        let mut t = Table::default();
        send(&mut t, add(1), true);
        let now = Instant::now();
        let q = |size| Query { size, hwnd: 0x1234, uid: 1, guid: None };
        assert_eq!(t.place(&q(true), now), None);
        t.items[0].touched = Some((now, IconPosition { anchor: (-300, 180), origin: (-300, 162), size: (36, 36) }));
        assert_eq!(t.place(&q(false), now), Some(pack(-300, 162)));
        assert_eq!(t.place(&q(true), now), Some(pack(36, 36)));
        assert_eq!(t.place(&q(true), now + Duration::from_secs(11)), None);
    }
}
