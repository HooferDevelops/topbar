use super::{Compact, Panel, View};
use crate::gfx::{Layer, T, icons};
use crate::services::notifications::{CMD, CODE_SECS, Note, NoteCmd, Notes, is_muted, split_code};
use crate::state::State;
use crate::ui::anim::ease_out;
use crate::ui::*;
use chrono::{DateTime, Local};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const BELL_OFF: &str = "\u{E7ED}";
const KEY: &str = "M13.7 3.3a1 1 0 0 1 1.4 0l.9.9 1.6-1.6a1 1 0 0 1 1.4 1.4l-1.6 1.6 1 1a1 1 0 0 1-1.4 1.4l-1-1-1.2 1.2.6.6a1 1 0 0 1-1.4 1.4l-.6-.6-2.7 2.7a5 5 0 1 1-1.4-1.4zM6.5 13a2 2 0 1 0 0 4 2 2 0 0 0 0-4z";

fn dismiss(s: &mut State, id: u32) {
    s.notes.items.retain(|n| n.id != id);
    s.notes.queue.retain(|n| n.id != id);
    CMD.send(NoteCmd::Dismiss(id));
}
fn activate(s: &mut State, id: u32) {
    s.notes.items.retain(|n| n.id != id);
    CMD.send(NoteCmd::Open(id));
}
fn mute(s: &mut State, app: &str, on: bool) {
    let l = &mut Arc::make_mut(&mut s.cfg).notifications.muted_apps;
    l.retain(|m| m.to_lowercase() != app.to_lowercase());
    if on {
        l.push(app.to_string());
    }
    CMD.send(NoteCmd::Mute(app.to_string(), on));
}

// ---- one-time code ----

#[derive(Default)]
pub struct CodeCompact {
    /// Arrival of the code that was clicked.
    taken: Option<f64>,
}

const DIGITS: T = T::new(21.5).weight(900).tabular();
const TRACK: f32 = 4.4;

impl CodeCompact {
    fn digits(ui: &mut Ui, r: Rect, code: &str, age: f64) {
        let (a, b) = split_code(code);
        let glyphs: Vec<(String, f32)> = a.chars().chain(b.chars()).map(|c| (c.to_string(), ui.measure(&c.to_string(), DIGITS, f32::MAX).0)).collect();
        let gap = if b.is_empty() { 0.0 } else { 8.5 };
        let total = glyphs.iter().map(|g| g.1 + TRACK).sum::<f32>() - TRACK + gap;
        let k = (r.w / total).min(1.0);
        let t = T { size: DIGITS.size * k, ..DIGITS }.clip();
        // Segoe stops at bold; a hair of offset on either side makes it black.
        let bolder: &[f32] = if ui.text.family.starts_with("Segoe") { &[-0.4, 0.4] } else { &[0.0] };
        let digit = |ui: &mut Ui, cell: Rect, g: &str| {
            for d in bolder {
                ui.text(cell.offset(d * k, 0.0), g, t);
            }
        };
        let mut x = r.cx() - total * k * 0.5;
        for (i, (g, w)) in glyphs.iter().enumerate() {
            if i == a.len() {
                x += gap * k;
            }
            let p = ease_out((age - 0.10 - i as f64 * 0.055) as f32 / 0.34);
            let cell = rect(x, r.y, w * k + 3.0, r.h);
            if p >= 1.0 {
                digit(ui, cell, g);
            } else if p > 0.0 {
                let l = Layer { opacity: p, blur: (1.0 - p) * 7.0, offset: (0.0, (1.0 - p) * 9.0), ..Default::default() };
                ui.layer(l, |ui| digit(ui, cell, g));
            }
            x += (w + TRACK) * k;
        }
        if age < 0.5 + glyphs.len() as f64 * 0.055 {
            ui.repaint();
        }
    }
}

fn code_age(n: &Notes, now: DateTime<Local>) -> f64 {
    n.code_at.map_or(0.0, |a| (now - a).num_milliseconds() as f64 / 1000.0).max(0.0)
}

impl Compact for CodeCompact {
    fn urgent(&self) -> bool {
        true
    }
    fn active(&self, s: &State) -> bool {
        s.notes.code.as_ref().is_some_and(|c| if c.until.is_finite() { s.time < c.until } else { code_age(&s.notes, s.now) < CODE_SECS - 2.0 })
    }
    fn width(&mut self, _ui: &mut Ui, s: &State) -> f32 {
        if s.island_badge { 298.0 } else { 270.0 }
    }
    fn height(&self) -> f32 {
        44.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let age = code_age(&s.notes, s.now);
        let Some(c) = &mut s.notes.code else { return };
        if c.from.is_infinite() {
            c.from = s.time;
            c.until = s.time + (CODE_SECS - age).max(2.0);
        }
        let q = ui.interact("code", r);
        if q.clicked && self.taken != Some(c.from) {
            self.taken = Some(c.from);
            s.notes.copied = true;
            c.until = c.until.min(s.time + 1.1);
            CMD.send(NoteCmd::Copy(c.code.clone()));
        }
        if q.right_clicked {
            c.until = s.time;
        }
        ui.fill(r, r.h * 0.5, white(0.045 * q.hover_t));

        let th = ui.theme;
        let b = r.left_center(46.0, 30.0);
        ui.circle(b.cx(), b.cy(), 15.0, th.track);
        ui.svg(KEY, 20.0, b.center(17.0, 17.0), th.text);

        let shift = 28.0 * ui.toggle_t("badge", s.island_badge);
        let text = r.inset_xy(53.0, 0.0);
        CodeCompact::digits(ui, Rect { w: text.w - shift, ..text }, &c.code, s.time - c.from);

        let (cx, cy) = (r.right() - 23.5 - shift, r.cy());
        let left = ((c.until - s.time) / CODE_SECS).clamp(0.0, 1.0) as f32;
        let taken = ui.toggle_t("taken", self.taken == Some(c.from));
        // A click fills the ring; otherwise it runs down.
        let frac = ui.spring("ring", if taken > 0.0 { 1.0 } else { left }, Spring { response: 0.18, damping: 1.0 });
        ui.ring(cx, cy, 9.8, 2.4, frac, th.strong, white(0.10));
        ui.circle(cx, cy, 11.0 * taken, th.strong);
        let done = ui.toggle_t("copied", s.notes.copied);
        if done > 0.0 {
            let size = (9.0 + 3.0 * taken) * (0.5 + 0.5 * done);
            ui.icon(rect(cx - 12.0, cy - 12.0, 24.0, 24.0), icons::CHECK, size, th.strong.mix(th.on_strong, taken).fade(done));
        }
        ui.repaint_after(1.0 / 20.0);
    }
}

// ---- notification ----

const HOLD: f64 = 5.0;
/// Shortest stay while others wait.
const BRIEF: f64 = 2.6;
const SCROLL_AFTER: f64 = 1.4;
const SCROLL_SPEED: f64 = 34.0;
const SENDER: T = T::new(15.0).bold();
const BODY: T = T::new(15.0).dim();

#[derive(Default)]
pub struct NoteCompact {
    now: Option<Note>,
    prev: Option<Note>,
    /// `State::time` when `now` appeared, and when it was last drawn.
    from: f64,
    drawn: f64,
}

fn same(a: &Note, b: &Note) -> bool {
    a.id == b.id && a.at == b.at && a.title == b.title && a.body == b.body
}
/// Not worth a popup after sitting behind an open panel for long.
fn stale(n: &Note, now: DateTime<Local>) -> bool {
    n.at.is_some_and(|a| (now - a).num_seconds() > 90)
}
fn current(s: &State) -> Option<&Note> {
    s.notes.popup.as_ref().filter(|p| s.time < p.1).map(|p| &p.0).or_else(|| s.notes.queue.iter().find(|n| !stale(n, s.now)))
}
/// Bold and dim part: sender and message, or app and message when there is only one line.
fn parts(n: &Note) -> (&str, String) {
    if n.body.is_empty() && !n.app.is_empty() { (&n.app, n.title.clone()) } else { (&n.title, n.body.split_whitespace().collect::<Vec<_>>().join(" ")) }
}

struct Fit {
    title_w: f32,
    body_w: f32,
    /// Room for the body.
    room: f32,
}
const TEXT_X: f32 = 46.0;
const GAP: f32 = 9.0;

fn fit(ui: &mut Ui, n: &Note, w: f32, end: f32) -> Fit {
    let (title, body) = parts(n);
    let body_w = ui.text_w(&body, BODY);
    let max = if body.is_empty() { w - TEXT_X - end } else { 160.0 };
    let title_w = ui.measure(title, SENDER, max).0.ceil();
    Fit { title_w, body_w, room: w - TEXT_X - title_w - GAP - end }
}

impl NoteCompact {
    fn draw(ui: &mut Ui, r: Rect, n: &Note, age: f64, end: f32) {
        let c = r.left_center(44.0, 28.0);
        ui.circle(c.cx(), c.cy(), 14.0, Color::from_oklch(0.29, 0.003, 0.0));
        match &n.icon {
            Some(i) => ui.image_fit(i, c.center(17.0, 17.0), 1.0),
            None => ui.symbol(c, icons::BELL, 16.0, 1.0),
        }
        let f = fit(ui, n, r.w, end);
        let (title, body) = parts(n);
        ui.text(rect(r.x + TEXT_X, r.y, f.title_w + 1.0, r.h), title, SENDER);
        let over = f.body_w - f.room;
        let q = rect(r.x + TEXT_X + f.title_w + GAP, r.y, if over > 0.0 { f.room } else { f.body_w + 2.0 }, r.h);
        if over <= 0.0 {
            ui.text(q, &body, BODY);
            return;
        }
        let x = ((age - SCROLL_AFTER) * SCROLL_SPEED).clamp(0.0, over as f64) as f32;
        if x < over {
            if age > SCROLL_AFTER { ui.repaint() } else { ui.repaint_after(SCROLL_AFTER - age) }
        }
        let l = Layer { clip: Some((q, 0.0)), fade_x: Some((q, x.min(16.0), (over - x).min(24.0))), ..Default::default() };
        ui.layer(l, |ui| {
            ui.text(rect(q.x - x, q.y, f.body_w + 2.0, q.h), &body, BODY);
        });
    }

    /// Moves on to the next note when the current one is done.
    fn advance(&mut self, ui: &mut Ui, r: Rect, s: &mut State, end: f32) {
        let n = &mut s.notes;
        if n.popup.as_ref().is_none_or(|p| s.time >= p.1) {
            let now = s.now;
            n.queue.retain(|q| !stale(q, now));
            if n.queue.is_empty() {
                return;
            }
            n.popup = Some((n.queue.remove(0), s.time + HOLD));
        }
        let Some((p, until)) = &mut n.popup else { return };
        if self.now.as_ref().is_none_or(|n| !same(n, p)) || s.time - self.drawn > 1.0 {
            self.prev = self.now.take().filter(|_| s.time - self.drawn < 0.3);
            self.now = Some(p.clone());
            self.from = s.time;
            let f = fit(ui, p, r.w, end);
            let over = (f.body_w - f.room).max(0.0) as f64;
            if over > 0.0 {
                *until = until.max(s.time + (SCROLL_AFTER + over / SCROLL_SPEED + 1.2).min(14.0));
            }
        }
        if !n.queue.is_empty() {
            *until = until.min((self.from + BRIEF).max(s.time));
        }
    }
}

impl Compact for NoteCompact {
    fn urgent(&self) -> bool {
        true
    }
    fn active(&self, s: &State) -> bool {
        current(s).is_some()
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        376.0
    }
    fn target(&self) -> Panel {
        Panel::Notifications
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let end = if s.island_badge { 47.0 } else { 20.0 };
        if ui.enabled() {
            self.advance(ui, r, s, end);
        }
        let Some(n) = self.now.clone() else { return };
        let q = ui.interact("note", r);
        if ui.enabled()
            && let Some((p, until)) = &mut s.notes.popup
            && same(p, &n)
        {
            if q.hovered {
                *until = until.max(s.time + 1.5);
                ui.repaint_after(0.2);
            }
            ui.repaint_after(*until - s.time + 0.002);
            if q.clicked || q.right_clicked {
                *until = s.time;
                if q.clicked {
                    activate(s, n.id)
                } else {
                    dismiss(s, n.id)
                }
                ui.repaint();
            }
        }
        self.drawn = s.time;
        ui.fill(r, r.h * 0.5, white(0.045 * q.hover_t));

        let age = s.time - self.from;
        let (out, inn) = if self.prev.is_some() { ((age / 0.16) as f32, ((age - 0.08) / 0.26) as f32) } else { (1.0, 1.0) };
        if inn < 1.0 {
            ui.repaint();
        } else {
            self.prev = None;
        }
        if let Some(p) = &self.prev
            && out < 1.0
        {
            let k = 1.0 - out;
            ui.layer(Layer { opacity: k, blur: out * 7.0, offset: (0.0, -10.0 * out), ..Default::default() }, |ui| NoteCompact::draw(ui, r, p, 0.0, end));
        }
        let k = ease_out(inn);
        if k > 0.0 {
            ui.layer(Layer { opacity: k, blur: (1.0 - k) * 7.0, offset: (0.0, 12.0 * (1.0 - k)), ..Default::default() }, |ui| NoteCompact::draw(ui, r, &n, age, end));
        }
    }
    fn badge(&mut self, ui: &mut Ui, r: Rect, _s: &State) -> bool {
        ui.circle(r.cx(), r.cy(), 12.0, Color::from_oklch(0.29, 0.003, 0.0));
        ui.symbol(r, icons::BELL, 13.0, 1.0);
        true
    }
}

// ---- panel ----

#[derive(Default)]
pub struct NotificationsView {
    /// Apps showing all their rows.
    wide: HashSet<String>,
    sel: Option<u32>,
    /// Row being swiped and how far.
    swipe: Option<(u32, f32)>,
    /// Which way dismissed rows leave, and from where.
    leaving: HashMap<u32, f32>,
    /// Apps top to bottom. Fixed while open so that cards never pass through each other.
    order: Vec<String>,
    /// Rows and cards drawn last frame.
    drawn: Vec<(Note, Rect)>,
    cards: Vec<(Note, Rect)>,
    ghosts: Vec<Ghost>,
}

/// A row or card on its way out.
struct Ghost {
    note: Note,
    r: Rect,
    /// None for a card.
    dx: Option<f32>,
    at: f64,
}

struct Group {
    app: String,
    app_id: String,
    notes: Vec<Note>,
    /// How many rows are showing.
    shown: usize,
    heights: Vec<f32>,
    h: f32,
    muted: bool,
}

const W: f32 = 440.0;
const HEAD: f32 = 36.0;
const MORE: f32 = 28.0;
const FEW: usize = 3;
const SPACE: f32 = 8.0;
const TITLE: T = T::new(14.0).semibold();
const TEXT: T = T::new(13.0).dim().wrap(2);
const TIME: f32 = 58.0;
const SWIPE: f32 = 90.0;

fn ago(now: DateTime<Local>, at: DateTime<Local>) -> String {
    let m = (now - at).num_minutes();
    match m {
        ..1 => "now".into(),
        1..60 => format!("{m}m"),
        60..1440 => format!("{}h", m / 60),
        1440..10080 => format!("{}d", m / 1440),
        _ => at.format("%-d %b").to_string(),
    }
}

fn row_height(ui: &mut Ui, n: &Note) -> f32 {
    let body = if n.body.is_empty() { 0.0 } else { 2.0 + ui.measure(&n.body, TEXT, W - super::PAD * 2.0 - 24.0).1 };
    (18.0 + body + 16.0).ceil()
}

/// App icon and name; returns where the name ends.
fn draw_head(ui: &mut Ui, card: Rect, n: &Note, dim: f32) -> f32 {
    let mut r = rect(card.x, card.y, card.w, HEAD).inset_xy(12.0, 0.0);
    let c = ui.theme.dim.fade(dim);
    let icon = r.cut_left(18.0).left_center(16.0, 16.0);
    match &n.icon {
        Some(i) => ui.image_fit(i, icon, dim),
        None => ui.icon(icon, icons::BELL, 14.0, c),
    }
    r.cut_left(8.0);
    r.x + ui.text(Rect { w: r.w - 70.0, ..r }, &n.app, T::new(13.0).semibold().color(c))
}

fn draw_note(ui: &mut Ui, r: Rect, n: &Note, now: DateTime<Local>, dim: f32, time: f32) {
    let th = ui.theme;
    let q = r.inset_xy(12.0, 8.0);
    let top = Rect { h: 18.0, ..q };
    ui.text(Rect { w: top.w - TIME, ..top }, &n.title, TITLE.color(th.text.fade(dim)));
    if let Some(at) = n.at {
        ui.text(top, &ago(now, at), T::new(12.0).color(th.faint.fade(time)).right());
    }
    if !n.body.is_empty() {
        ui.text(Rect { y: q.y + 20.0, h: q.h - 20.0, ..q }, &n.body, TEXT.color(th.dim.fade(dim)).top());
    }
}

impl NotificationsView {
    fn groups(&mut self, ui: &mut Ui, s: &State) -> Vec<Group> {
        let mut out: Vec<Group> = vec![];
        for n in &s.notes.items {
            match out.iter_mut().find(|g| g.app == n.app) {
                Some(g) => g.notes.push(n.clone()),
                None => out.push(Group { app: n.app.clone(), app_id: n.app_id.clone(), notes: vec![n.clone()], shown: 0, heights: vec![], h: 0.0, muted: false }),
            }
        }
        let fresh: Vec<String> = out.iter().filter(|g| !self.order.contains(&g.app)).map(|g| g.app.clone()).collect();
        self.order.splice(0..0, fresh);
        out.sort_by_key(|g| self.order.iter().position(|a| *a == g.app));
        for g in &mut out {
            // Folding away a single row would not save anything.
            let folds = g.notes.len() > FEW + 1;
            g.shown = if folds && !self.wide.contains(&g.app) { FEW } else { g.notes.len() };
            g.heights = g.notes.iter().map(|n| row_height(ui, n)).collect();
            g.h = HEAD + g.heights[..g.shown].iter().sum::<f32>() + if folds { MORE } else { 4.0 };
            g.muted = is_muted(&s.cfg, &g.app, &g.app_id);
        }
        out
    }

    fn header(&mut self, ui: &mut Ui, r: &mut Rect, s: &mut State) {
        let mut h = super::header(ui, r, "Notifications");
        let b = h.cut_right(30.0).right_center(30.0, 30.0);
        let on = ui.toggle_t("dnd-on", s.notes.dnd);
        ui.circle(b.cx(), b.cy(), 15.0 * (0.7 + 0.3 * on), ui.theme.strong.fade(on));
        let c = white(0.7).mix(ui.theme.on_strong, on);
        let q = ui.interact("dnd", b);
        ui.fill(b, 15.0, white(0.10 * q.hover_t));
        ui.icon(b, icons::MOON, 15.0 * (1.0 - 0.1 * q.press_t), c);
        if q.clicked {
            s.notes.dnd = !s.notes.dnd;
            ui.repaint();
            CMD.send(NoteCmd::Dnd(s.notes.dnd));
        }
        let any = ui.toggle_t("any", !s.notes.items.is_empty());
        if any > 0.0 {
            h.cut_right(4.0);
            let b = h.cut_right(30.0).right_center(30.0, 30.0);
            if ui.icon_button("clear", b, icons::TRASH, 15.0, white(0.7 * any)).clicked && !s.notes.items.is_empty() {
                for (i, n) in s.notes.items.iter().enumerate() {
                    self.leaving.insert(n.id, 40.0 + 14.0 * i.min(12) as f32);
                }
                s.notes.items.clear();
                CMD.send(NoteCmd::Clear);
            }
        }
    }

    fn menu(ui: &mut Ui, at: Rect, g: &Group, row: Option<u32>) {
        let (x, y) = ui.input.mouse.unwrap_or((at.cx(), at.cy()));
        let mut items = vec![];
        match row {
            Some(id) => {
                items.push(Item::new(icons::OPEN, "Open", move |ui, s| {
                    activate(s, id);
                    ui.cmd(Cmd::Close);
                }));
                items.push(Item::new(icons::CLOSE, "Dismiss", move |_, s| dismiss(s, id)));
            }
            None => {
                let ids: Vec<u32> = g.notes.iter().map(|n| n.id).collect();
                items.push(Item::new(icons::TRASH, "Clear", move |_, s| ids.iter().for_each(|id| dismiss(s, *id))));
            }
        }
        let (app, on) = (g.app.clone(), !g.muted);
        items.push(Item::separator());
        items.push(Item::new(if on { BELL_OFF } else { icons::BELL }, format!("{} {app}", if on { "Mute" } else { "Unmute" }), move |_, s| mute(s, &app, on)));
        ui.cmd(Cmd::Popover(rect(x, y - 6.0, 0.0, 0.0), Menu::new(items)));
    }

    fn group(&mut self, ui: &mut Ui, card: Rect, g: &Group, s: &mut State) {
        let th = ui.theme;
        let dim = 1.0 - 0.45 * ui.toggle_t("muted", g.muted);
        let hq = ui.interact("head", rect(card.x, card.y, card.w, HEAD));
        let head = rect(card.x, card.y, card.w, HEAD).inset_xy(12.0, 0.0);
        let x = draw_head(ui, card, &g.notes[0], dim);
        if dim < 1.0 {
            ui.icon(rect(x + 6.0, head.y, 14.0, head.h), BELL_OFF, 11.0, th.faint.fade((1.0 - dim) / 0.45));
        }
        let b = head.right_center(24.0, 24.0).offset(5.0, 0.0);
        let bq = ui.interact("head-x", b);
        let t = ui.toggle_t("head-hot", hq.hovered || bq.hovered);
        if g.notes.len() > 1 {
            ui.text(head, &g.notes.len().to_string(), T::new(12.0).tabular().color(th.faint.fade(1.0 - t)).right());
        }
        ui.fill(b, 12.0, white(0.10 * bq.hover_t));
        ui.icon(b, icons::CLOSE, 10.0, white(0.75 * t));
        if bq.clicked || hq.middle_clicked {
            for (i, n) in g.notes.iter().enumerate() {
                self.leaving.insert(n.id, 40.0 + 14.0 * i.min(6) as f32);
                dismiss(s, n.id);
            }
        } else if hq.right_clicked {
            NotificationsView::menu(ui, b, g, None);
        }

        let folds = g.notes.len() > FEW + 1;
        let top = card.y + HEAD;
        let floor = card.bottom() - if folds { MORE } else { 0.0 };
        let l = Layer { clip: folds.then_some((rect(card.x, top, card.w, (floor - top).max(0.0)), 0.0)), ..Default::default() };
        ui.layer(l, |ui| {
            let mut y = top;
            for (i, (n, h)) in g.notes.iter().zip(&g.heights).enumerate() {
                // Rows past the fold only exist while the card is folding.
                if i >= g.shown && y >= floor - 1.0 {
                    break;
                }
                let r = ui.scope(n.id, |ui| {
                    let dy = ui.spring("y", y - card.y, Spring::SNAPPY);
                    self.row(ui, rect(card.x, card.y + dy, card.w, *h), n, g, dim, s)
                });
                self.drawn.push((n.clone(), r));
                y += h;
            }
        });
        if folds {
            let open = g.shown > FEW;
            let m = rect(card.x, card.bottom() - MORE, card.w, MORE);
            let q = ui.interact("more", m);
            let t = ui.toggle_t("open", open);
            let c = th.faint.mix(th.text, q.hover_t * 0.7);
            let label = format!("{} more", g.notes.len() - FEW);
            let w = ui.text(m.inset_xy(12.0, 0.0), &label, T::new(12.5).medium().color(c.fade(1.0 - t)));
            ui.icon(rect(lerp(m.x + 12.0 + w + 4.0, m.cx() - 7.0, t), m.y, 14.0, m.h), if open { icons::CHEVRON_UP } else { icons::CHEVRON_DOWN }, 9.0, c);
            if q.clicked && !self.wide.remove(&g.app) {
                self.wide.insert(g.app.clone());
            }
        }
    }

    /// Returns where the row was drawn.
    fn row(&mut self, ui: &mut Ui, r: Rect, n: &Note, g: &Group, dim: f32, s: &mut State) -> Rect {
        let q = ui.interact("row", r);
        let x = r.right_center(24.0, 24.0).offset(-7.0, 0.0);
        let x = Rect { y: r.y + 5.0, ..x };
        let xq = ui.interact("x", x);
        let swiping = self.swipe.filter(|w| w.0 == n.id).map(|w| w.1);
        let mut dx = swiping.unwrap_or(0.0);
        if q.held && (swiping.is_some() || q.drag.0.abs() > 6.0) {
            dx = q.drag.0;
            self.swipe = Some((n.id, dx));
        } else if swiping.is_some() {
            self.swipe = None;
            if dx.abs() > SWIPE {
                self.leaving.insert(n.id, dx);
                dismiss(s, n.id);
            }
            dx = 0.0;
        }
        let at = ui.spring("dx", dx, if swiping.is_some() { Spring { response: 0.05, damping: 1.0 } } else { Spring::SNAPPY });
        if xq.clicked || q.middle_clicked {
            self.leaving.insert(n.id, 40.0);
            dismiss(s, n.id);
        } else if q.clicked && swiping.is_none() {
            activate(s, n.id);
            ui.cmd(Cmd::Close);
        } else if q.right_clicked {
            NotificationsView::menu(ui, r, g, Some(n.id));
        }
        let hot = ui.toggle_t("hot", q.hovered || xq.hovered);
        let sel = ui.toggle_t("sel", self.sel == Some(n.id));
        let to = r.offset(at, 0.0);
        let l = Layer { opacity: (1.0 - at.abs() / 320.0).clamp(0.15, 1.0), ..Default::default() };
        ui.layer(l, |ui| {
            ui.fill(to.inset_xy(4.0, 0.0), 10.0, white(0.055 * hot.max(sel) * (1.0 - 0.3 * q.press_t)));
            draw_note(ui, to, n, s.now, dim, 1.0 - hot);
            let b = x.offset(at, 0.0);
            ui.fill(b, 12.0, white(0.10 * xq.hover_t));
            ui.icon(b, icons::CLOSE, 10.0, white(0.75 * hot));
        });
        to
    }

    fn keys(&mut self, ui: &mut Ui, groups: &[Group], view_h: f32, s: &mut State) {
        let rows: Vec<&Note> = groups.iter().flat_map(|g| &g.notes[..g.shown]).collect();
        let at = self.sel.and_then(|id| rows.iter().position(|n| n.id == id));
        let mut to = at;
        if ui.key(vk::DOWN) {
            to = Some(at.map_or(0, |i| i + 1));
        }
        if ui.key(vk::UP) {
            to = Some(at.map_or(0, |i| i.saturating_sub(1)));
        }
        if let Some(i) = at {
            if ui.key(vk::ENTER) {
                activate(s, rows[i].id);
                ui.cmd(Cmd::Close);
            } else if ui.key(vk::DELETE) {
                self.leaving.insert(rows[i].id, 40.0);
                dismiss(s, rows[i].id);
                self.sel = rows.get(i + 1).or(i.checked_sub(1).and_then(|i| rows.get(i))).map(|n| n.id);
                return;
            }
        }
        let to = to.map(|i| i.min(rows.len().saturating_sub(1)));
        if to != at
            && let Some(n) = to.and_then(|i| rows.get(i))
        {
            self.sel = Some(n.id);
            let mut y = 0.0;
            for g in groups {
                if let Some(i) = g.notes[..g.shown].iter().position(|m| m.id == n.id) {
                    let top = y + if i == 0 { 0.0 } else { HEAD + g.heights[..i].iter().sum::<f32>() };
                    let end = y + HEAD + g.heights[..=i].iter().sum::<f32>();
                    ui.scroll_to("list", view_h, top, end - top + 6.0);
                    break;
                }
                y += g.h + SPACE;
            }
            ui.repaint();
        }
    }

    fn ghosts(&mut self, ui: &mut Ui, view: Rect, s: &State) {
        let now = s.time;
        self.ghosts.retain(|g| now - g.at < 0.24);
        if self.ghosts.is_empty() {
            return;
        }
        ui.repaint();
        ui.clip(view, 0.0, |ui| {
            for g in &self.ghosts {
                let k = ease_out(((now - g.at) / 0.24) as f32);
                match g.dx {
                    Some(dx) => {
                        let l = Layer { opacity: 1.0 - k, blur: k * 3.0, offset: (dx * k, 0.0), ..Default::default() };
                        ui.layer(l, |ui| draw_note(ui, g.r, &g.note, s.now, 1.0, 1.0));
                    }
                    None => {
                        ui.fill(g.r, 12.0, ui.theme.card.fade(1.0 - k));
                        draw_head(ui, g.r, &g.note, 1.0 - k);
                    }
                }
            }
        });
    }
}

impl View for NotificationsView {
    fn open(&mut self, ui: &mut Ui, _s: &mut State) {
        *self = NotificationsView::default();
        ui.scroll_to("list", 0.0, 0.0, 0.0);
    }
    fn size(&mut self, ui: &mut Ui, s: &State) -> (f32, f32) {
        let list = self.groups(ui, s).iter().map(|g| g.h + SPACE).sum::<f32>() - SPACE;
        let h = if !s.notes.allowed {
            168.0
        } else if s.notes.items.is_empty() {
            148.0
        } else {
            list
        };
        (W, (super::PAD + 42.0 + h + 16.0).min(620.0))
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let th = ui.theme;
        // Seen here, so no popup afterwards.
        s.notes.queue.clear();
        s.notes.popup = None;
        let mut r = r.inset(super::PAD);
        r.h += 4.0;
        self.header(ui, &mut r, s);
        if !s.notes.allowed {
            let mut c = r.center(120.0, 92.0);
            ui.icon(c.cut_top(44.0), BELL_OFF, 28.0, th.faint);
            if ui.button("allow", c.cut_bottom(34.0), "Allow", true) {
                CMD.send(NoteCmd::Settings);
            }
            return;
        }
        let empty = ui.toggle_t("empty", s.notes.items.is_empty());
        if empty > 0.0 {
            ui.icon(rect(r.x, r.y, r.w, 140.0), icons::BELL, 28.0, th.faint.fade(empty * 0.8));
        }
        let groups = self.groups(ui, s);
        self.keys(ui, &groups, r.h, s);
        let before = (std::mem::take(&mut self.drawn), std::mem::take(&mut self.cards));
        let total = groups.iter().map(|g| g.h + SPACE).sum::<f32>() - SPACE;
        ui.scroll("list", r, total, |ui, c| {
            let mut y = 0.0;
            for g in &groups {
                ui.scope(&g.app, |ui| {
                    let gy = ui.spring("y", y, Spring::SNAPPY);
                    let gh = ui.spring("h", g.h, Spring::SNAPPY);
                    let card = rect(c.x, c.y + gy, c.w, gh);
                    if card.y < r.bottom() && card.bottom() > r.y {
                        let k = ui.spring_from("in", 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
                        ui.layer(Layer { opacity: k, clip: Some((card, 12.0)), ..Default::default() }, |ui| {
                            ui.card(card);
                            self.group(ui, card, g, s);
                            self.cards.push((g.notes[0].clone(), card));
                        });
                    }
                });
                y += g.h + SPACE;
            }
        });
        for (n, r) in before.1 {
            if !s.notes.items.iter().any(|i| i.app == n.app) && !self.cards.iter().any(|c| c.0.app == n.app) {
                self.ghosts.push(Ghost { note: n, r, dx: None, at: s.time });
            }
        }
        for (n, r) in before.0 {
            // A row dismissed during this frame was still drawn by it.
            if !s.notes.items.iter().any(|i| i.id == n.id) && !self.drawn.iter().any(|d| d.0.id == n.id) {
                let dx = self.leaving.remove(&n.id).unwrap_or(0.0).clamp(-160.0, 160.0);
                self.ghosts.push(Ghost { note: n, r, dx: Some(dx), at: s.time });
            }
        }
        self.ghosts(ui, r, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn relative_times() {
        let now = Local::now();
        for (d, want) in [(-5, "now"), (30, "now"), (60, "1m"), (59 * 60, "59m"), (3600, "1h"), (86_399, "23h"), (86_400, "1d"), (6 * 86_400, "6d")] {
            assert_eq!(ago(now, now - Duration::seconds(d)), want);
        }
        assert!(ago(now, now - Duration::days(30)).contains(' '));
    }

    #[test]
    fn one_line_notes_lead_with_the_app() {
        let mut n = Note { app: "Photos".into(), title: "3 new memories".into(), ..Default::default() };
        assert_eq!(parts(&n), ("Photos", "3 new memories".to_string()));
        n.body = "From\n last  week".into();
        assert_eq!(parts(&n), ("3 new memories", "From last week".to_string()));
    }

    struct Rig {
        app: crate::app::App,
        target: crate::gfx::target::TextureTarget,
    }
    impl Rig {
        fn new() -> Rig {
            let gfx = crate::gfx::Gfx::new("").unwrap();
            let target = crate::gfx::target::TextureTarget::new(&gfx, (1200, 700)).unwrap();
            let mut s = State::demo(Default::default());
            s.screen.h = 700.0;
            s.media.playing = false;
            let mut r = Rig { app: crate::app::App::new(gfx, s), target };
            r.run(0.1);
            r
        }
        /// Runs frames for `secs` and returns the titles shown, in order.
        fn run(&mut self, secs: f64) -> Vec<String> {
            let mut seen: Vec<String> = vec![];
            let mut left = (secs * 60.0).round() as i64;
            while left > 0 {
                // Draw new input immediately. Between animations, sleep until the next repaint like the window loop.
                let ui = &mut self.app.ui;
                let (animating, at) = ui.wants();
                let ticks = if seen.is_empty() || animating { 1 } else { (((at - ui.time) * 60.0).ceil() as i64).clamp(1, left) };
                left -= ticks;
                ui.time += (ticks - 1) as f64 / 60.0;
                self.app.s.now += Duration::microseconds(16_667 * ticks);
                self.app.frame(&self.target.surface, 1.0, 1.0 / 60.0, None).unwrap();
                let s = &self.app.s;
                let now = s.notes.popup.as_ref().filter(|p| s.island_busy && s.time < p.1).map_or(String::new(), |p| p.0.title.clone());
                if seen.last() != Some(&now) {
                    seen.push(now);
                }
            }
            seen
        }
        fn note(&self, id: u32, secs_ago: i64) -> Note {
            Note { id, title: format!("n{id}"), body: "hello".into(), at: Some(self.app.s.now - Duration::seconds(secs_ago)), ..Default::default() }
        }
        fn button(&mut self, b: usize) {
            self.app.ui.input.mouse = Some((600.0, 30.0));
            self.run(0.1);
            self.app.ui.input.down[b] = true;
            self.app.ui.input.pressed[b] = true;
            self.run(0.02);
            self.app.ui.input.down[b] = false;
            self.app.ui.input.released[b] = true;
            self.run(0.02);
        }
    }

    #[test]
    fn queued_notes_take_turns() {
        let mut r = Rig::new();
        r.app.s.notes.queue = vec![r.note(101, 300), r.note(102, 1), r.note(103, 0), r.note(104, 0)];
        // Nothing while the island opens, the five-minute-old one skipped, and no clock in between.
        assert_eq!(r.run(BRIEF * 2.0 + 1.0), ["", "n102", "n103", "n104"]);
        assert_eq!(r.run(HOLD), ["n104", ""]);
        assert!(!r.app.s.island_busy);
    }

    #[test]
    fn hovering_holds_and_clicking_ends() {
        let mut r = Rig::new();
        r.app.s.notes.queue = vec![r.note(101, 0)];
        r.run(0.5);
        r.app.ui.input.mouse = Some((600.0, 30.0));
        assert_eq!(r.run(12.0), ["n101"]);
        r.app.ui.input.mouse = None;
        assert_eq!(r.run(2.0), ["n101", ""]);

        for (b, id) in [(0, 1), (1, 2)] {
            r.app.s.notes.queue = vec![r.note(id, 0), r.note(110 + id, 0)];
            r.run(0.5);
            assert!(r.app.s.notes.items.iter().any(|n| n.id == id));
            r.button(b);
            r.app.ui.input.mouse = None;
            assert!(!r.app.s.notes.items.iter().any(|n| n.id == id));
            assert_eq!(r.run(0.5), [format!("n{}", 110 + id)]);
            assert!(!r.app.island.is_open());
            r.run(6.0);
        }
    }

    #[test]
    fn codes_run_from_arrival_until_copied() {
        use crate::services::notifications::Code;
        let mut r = Rig::new();
        let code = |r: &mut Rig, ago| {
            r.app.s.notes.code = Some(Code { code: "482913".into(), from: f64::INFINITY, until: f64::INFINITY });
            r.app.s.notes.code_at = Some(r.app.s.now - Duration::seconds(ago));
            r.app.s.notes.copied = false;
            r.run(0.5);
        };
        code(&mut r, 60);
        assert!(!r.app.s.island_busy);
        code(&mut r, 10);
        let left = r.app.s.notes.code.as_ref().unwrap().until - r.app.s.time;
        assert!((left - 19.5).abs() < 0.2, "{left}");
        r.button(0);
        assert!(r.app.s.notes.copied && r.app.s.island_busy);
        r.app.ui.input.mouse = None;
        r.run(1.3);
        assert!(!r.app.s.island_busy && !r.app.island.is_open());
        code(&mut r, 0);
        r.button(1);
        r.run(0.1);
        assert!(!r.app.s.island_busy);
    }

    #[test]
    fn opening_the_panel_drops_popups() {
        let mut r = Rig::new();
        r.app.s.notes.queue = vec![r.note(101, 0), r.note(102, 0)];
        r.run(0.3);
        r.app.s.request = Some(crate::state::Request::Open(Panel::Notifications));
        r.run(0.5);
        r.app.s.request = Some(crate::state::Request::Close);
        assert_eq!(r.run(1.0), [""]);
    }

    /// Writes PNGs of states the simulator script cannot reach.
    #[test]
    #[ignore]
    fn draw_states() {
        let dir = std::path::PathBuf::from(std::env::var("SHOTS").unwrap());
        let mut r = Rig::new();
        let mut n = r.app.s.notes.items[0].clone();
        n.at = Some(r.app.s.now);
        r.app.s.notes.queue = vec![n];
        r.run(1.0);
        r.target.save(&r.app.ui, &dir.join("s1.png")).unwrap();
        r.app.s.notes.allowed = false;
        r.app.s.request = Some(crate::state::Request::Open(Panel::Notifications));
        r.run(1.0);
        r.target.save(&r.app.ui, &dir.join("s2.png")).unwrap();
    }
}
