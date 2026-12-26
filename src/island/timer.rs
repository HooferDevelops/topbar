use super::{Compact, Panel, View, header};
use crate::gfx::{Layer, T, icons};
use crate::services::timer::{self, SNOOZE_S, clock, human};
use crate::state::State;
use crate::ui::*;
use std::hash::Hash;

const FLAG: &str = "\u{E7C1}";
const RESET: &str = "\u{E777}";

/// Countdown ring around a glyph; the glyph turns into pause or play on hover.
pub fn ring(ui: &mut Ui, id: impl Hash, r: Rect, frac: f32, glyph: &str, paused: bool, c: Color) -> Response {
    let id = ui.id(id);
    let q = ui.interact((id, "ring"), r);
    let w = (r.w * 0.11).max(2.6);
    let rad = r.w * 0.5 - w * 0.5 - 1.0;
    let off = ui.toggle_t((id, "off"), paused);
    let v = ui.spring((id, "frac"), frac, Spring::SMOOTH);
    let track = ui.theme.track;
    ui.circle(r.cx(), r.cy(), r.w * 0.5 - 1.0, white(0.08 * q.hover_t));
    ui.ring(r.cx(), r.cy(), rad, w, v, c.fade(1.0 - 0.45 * off), track);
    let k = q.hover_t.max(off);
    let size = r.w * 0.36 * (1.0 - 0.12 * q.press_t);
    ui.icon(r, glyph, size, white(0.75 * (1.0 - k)));
    let act = if paused { icons::PLAY } else { icons::PAUSE };
    ui.icon(r.offset(if paused { r.w * 0.02 } else { 0.0 }, 0.0), act, size, white(0.92 * k));
    q
}
/// Seconds until a countdown shows its next digit.
pub fn next_digit(left: f32) -> f64 {
    let f = left.fract();
    (if f <= 0.0 { 1.0 } else { f }) as f64 + 0.004
}
/// Space a compact keeps free on the right for a badge.
pub fn badge_room(s: &State, focus: bool) -> f32 {
    if (focus && s.focus.session.is_some()) || (s.media.active && s.media.playing) { 38.0 } else { 16.0 }
}
/// Pill button with a short label.
fn chip(ui: &mut Ui, id: impl Hash, r: Rect, label: &str) -> bool {
    let q = ui.interact(id, r);
    let th = ui.theme;
    ui.fill(r, r.h * 0.5, th.card.mix(white(0.18), q.hover_t).fade(1.0 - 0.3 * q.press_t));
    ui.text(r, label, T::new(12.5).semibold().tabular().color(white(0.72 + 0.23 * q.hover_t)).center());
    q.clicked
}
fn stop_button(ui: &mut Ui, id: impl Hash, r: Rect) -> bool {
    let q = ui.interact(id, r);
    let th = ui.theme;
    ui.fill(r, r.h * 0.5, th.strong.mix(white(1.0), 0.15 * q.hover_t).fade(1.0 - 0.2 * q.press_t));
    let k = 9.0 * (1.0 - 0.1 * q.press_t);
    ui.fill(r.center(k, k), 2.0, th.on_strong);
    q.clicked
}

// ---- island ----

const TIME: T = T::new(16.0).bold().tabular();
const NAME: T = T::new(14.5).medium().dim();

/// Ring button and remaining space, shared by the timer and focus session.
pub(super) fn compact_parts(r: Rect, side: bool) -> (Rect, Rect) {
    if side {
        let mut q = r.inset_xy(0.0, 8.0);
        let b = q.cut_top(30.0).center(30.0, 30.0);
        (b, q)
    } else {
        let mut q = r.inset_xy(7.0, 0.0);
        let b = q.cut_left(26.0).center(26.0, 26.0);
        q.cut_left(10.0);
        (b, q)
    }
}

/// Keep the hours visible on long countdowns.
pub(super) fn side_time(ui: &mut Ui, r: Rect, value: &str, dim: f32) {
    let t = T::new(14.0).bold().tabular().center().color(white(0.95 - 0.35 * dim));
    let size = t.size * ((r.w - 6.0) / ui.text_w(value, t).max(1.0)).min(1.0);
    ui.rolling_text("side-time", r, value, T { size, ..t });
}

pub struct Ringing;

impl Compact for Ringing {
    fn urgent(&self) -> bool {
        true
    }
    fn badges(&self) -> bool {
        false
    }
    fn active(&self, s: &State) -> bool {
        s.timers.items.iter().any(|t| t.ringing)
    }
    fn target(&self) -> Panel {
        Panel::Timer
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let Some(t) = s.timers.front(s.now) else { return 240.0 };
        7.0 + 28.0 + 10.0 + ui.text_w(&t.name(), TIME).min(200.0) + 22.0 + 46.0 + 6.0 + 46.0 + 7.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let now = s.now;
        let Some((id, name)) = s.timers.front(now).map(|t| (t.id, t.name())) else { return };
        let c = ui.theme.strong;
        let beat = (ui.time % 1.3 / 1.3) as f32;
        ui.fill(r, r.h * 0.5, c.alpha(0.05 + 0.13 * (1.0 - beat).powi(2)));
        let mut q = r.inset_xy(7.0, 0.0);
        let b = q.cut_left(28.0).center(28.0, 28.0);
        ui.clip(r, r.h * 0.5, |ui| {
            for k in [beat, (beat + 0.5).fract()] {
                ui.circle(b.cx(), b.cy(), 13.0 + 26.0 * anim::ease_out(k), c.alpha(0.17 * (1.0 - k)));
            }
        });
        ui.circle(b.cx(), b.cy(), 14.0, c);
        let shake = (beat * 46.0).sin() * 1.6 * (1.0 - beat * 1.6).max(0.0);
        let on = ui.theme.on_strong;
        ui.icon(b.offset(shake, 0.0), icons::BELL, 14.0, on);
        q.cut_left(10.0);
        let stop = q.cut_right(46.0).center(46.0, 26.0);
        q.cut_right(6.0);
        let more = q.cut_right(46.0).center(46.0, 26.0);
        q.cut_right(8.0);
        ui.text(q, &name, TIME);
        if chip(ui, "snooze", more, &format!("+{}", SNOOZE_S / 60))
            && let Some(t) = s.timers.get(id)
        {
            t.snooze(SNOOZE_S, now);
        }
        if stop_button(ui, "stop", stop) {
            s.timers.remove(id);
        }
        ui.repaint();
    }
}

pub struct TimerCompact;

/// What the compact shows: ring fraction, time, name, how many more, paused, seconds to the next digit.
struct Front {
    frac: f32,
    time: String,
    name: String,
    more: usize,
    paused: bool,
    next: f64,
}
/// A paused stopwatch stays a little, so that it can be resumed from the island.
const WATCH_STAYS: i64 = 30;

fn watch_shown(s: &State) -> bool {
    let w = &s.timers.watch;
    w.running() || w.stopped.is_some_and(|t| (0..WATCH_STAYS).contains(&(s.now - t).num_seconds()))
}
fn front(s: &State) -> Option<Front> {
    let Some(t) = s.timers.front(s.now) else {
        let ms = s.timers.watch.ms(s.now);
        return watch_shown(s).then(|| Front {
            frac: (ms % 60_000) as f32 / 60_000.0,
            time: clock((ms / 1000) as f32),
            name: String::new(),
            more: 0,
            paused: !s.timers.watch.running(),
            next: (1000 - ms % 1000) as f64 / 1000.0 + 0.004,
        });
    };
    let left = t.left(s.now);
    // "1:30" next to a running clock reads as a second countdown.
    let name = if t.label.is_empty() && t.total_s > 60 && t.total_s % 60 != 0 { String::new() } else { t.name() };
    Some(Front { frac: t.frac(s.now), time: clock(left), name, more: s.timers.items.len() - 1, paused: t.paused.is_some(), next: next_digit(left) })
}

impl Compact for TimerCompact {
    fn active(&self, s: &State) -> bool {
        !s.timers.items.is_empty() || watch_shown(s)
    }
    fn side_height(&self) -> Option<f32> {
        Some(80.0)
    }
    fn target(&self) -> Panel {
        Panel::Timer
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let Some(f) = front(s) else { return 160.0 };
        let mut w = 7.0 + 26.0 + 10.0 + ui.text_w(&f.time, TIME) + badge_room(s, true);
        if !f.name.is_empty() {
            w += 9.0 + ui.text_w(&f.name, NAME).min(150.0);
        }
        if f.more > 0 {
            w += 9.0 + ui.text_w(&format!("+{}", f.more), NAME);
        }
        w.max(132.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let Some(f) = front(s) else { return };
        let side = s.cfg.edge.vertical();
        let (b, mut q) = compact_parts(r, side);
        let c = ui.theme.accent;
        if ring(ui, "ring", b, f.frac, "", f.paused, c).clicked {
            let now = s.now;
            match s.timers.front(now).map(|t| t.id).and_then(|id| s.timers.get(id)) {
                Some(t) => t.toggle_pause(now),
                None => s.timers.watch.toggle(now),
            }
        }
        let dim = ui.toggle_t("dim", f.paused);
        ui.repaint_after(if f.paused { 5.0 } else { f.next });
        if side {
            let label = if f.more > 0 { format!("+{}", f.more) } else { f.name };
            let time = if label.is_empty() { q } else { q.cut_top(19.0) };
            side_time(ui, time, &f.time, dim);
            ui.text(q.inset_xy(6.0, 0.0), &label, T::new(10.5).medium().dim().center());
            return;
        }
        q.cut_right(badge_room(s, true) - 7.0);
        q.cut_left(ui.rolling_text("time", q, &f.time, TIME.color(white(0.95 - 0.35 * dim))) + 9.0);
        if f.more > 0 {
            let more = format!("+{}", f.more);
            let w = ui.text_w(&more, NAME);
            ui.text(q.cut_right(w), &more, NAME.faint());
            q.cut_right(9.0);
        }
        ui.text(q, &f.name, NAME);
    }
    fn badge(&mut self, ui: &mut Ui, r: Rect, s: &State) -> bool {
        let Some(f) = front(s) else { return false };
        let (c, track) = (ui.theme.accent, ui.theme.track);
        let v = ui.spring("badge", f.frac, Spring::SMOOTH);
        ui.ring(r.cx(), r.cy(), 9.5, 2.6, v, c.fade(if f.paused { 0.5 } else { 1.0 }), track);
        if !f.paused {
            ui.repaint_after(f.next);
        }
        true
    }
}

// ---- panel ----

const W: f32 = 380.0;
const BIG: T = T::new(54.0).semibold().tabular();
const PRESETS: [u32; 7] = [60, 180, 300, 600, 900, 1800, 3600];
const ROW: f32 = 52.0;
const GAP: f32 = 6.0;
const LAP: f32 = 30.0;
/// Rows shown before the lists scroll.
const MAX_ROWS: usize = 4;
const MAX_LAPS: usize = 6;

pub struct TimerView {
    watch: bool,
    time: String,
    label: String,
    label_focus: bool,
    last: u32,
    /// Time of the last rejected Enter.
    shake: f64,
}
impl Default for TimerView {
    fn default() -> Self {
        TimerView { watch: false, time: String::new(), label: String::new(), label_focus: false, last: 600, shake: -9.0 }
    }
}

impl View for TimerView {
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        self.time.clear();
        self.label.clear();
        self.label_focus = false;
        self.watch = s.timers.items.is_empty() && !s.timers.watch.idle();
    }
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let list = |n: usize, max: usize, row: f32, gap: f32| if n == 0 { 0.0 } else { 14.0 + n.min(max) as f32 * (row + gap) - gap };
        let body = if self.watch {
            76.0 + 18.0 + 56.0 + list(s.timers.watch.laps.len(), MAX_LAPS, LAP, 0.0)
        } else {
            96.0 + 14.0 + 40.0 + 10.0 + 32.0 + list(s.timers.items.len(), MAX_ROWS, ROW, GAP)
        };
        (W, super::PAD * 2.0 + 42.0 + body)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        let top = r;
        header(ui, &mut r, "");
        let mut sel = self.watch as usize;
        if ui.segmented("mode", rect(top.cx() - 104.0, top.y, 208.0, 30.0), &["Timer", "Stopwatch"], &mut sel) {
            self.watch = sel == 1;
            ui.clear_focus();
        }
        let k = ui.spring_from(("in", self.watch), 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
        let dx = (1.0 - k) * if self.watch { 18.0 } else { -18.0 };
        ui.layer(Layer { opacity: k, offset: (dx, 0.0), ..Default::default() }, |ui| if self.watch { stopwatch(ui, r, s) } else { self.timer(ui, r, s) });
    }
}

impl TimerView {
    fn timer(&mut self, ui: &mut Ui, mut r: Rect, s: &mut State) {
        let secs = if self.time.is_empty() { Some(self.last) } else { timer::parse(&self.time) };

        let since = (ui.time - self.shake) as f32;
        let shake = if since < 0.4 { (since * 48.0).sin() * 7.0 * (1.0 - since / 0.4) } else { 0.0 };
        if shake != 0.0 {
            ui.repaint();
        }
        let big = r.cut_top(68.0).offset(shake, 0.0);
        let hint = clock(self.last as f32);
        let shown = if self.time.is_empty() { &hint } else { &self.time };
        let fit = ((r.w - 16.0) / ui.text_w(shown, BIG).max(1.0)).clamp(0.4, 1.0);
        let k = ui.spring("fit", fit, Spring::SNAPPY).min(fit);
        let font = T { size: (BIG.size * k * 2.0).round() / 2.0, ..BIG };
        let w = ui.text_w(shown, font).clamp(20.0, r.w - 8.0) + 6.0;
        let bad = ui.toggle_t("bad", secs.is_none());
        let style = font.color(white(0.95).mix(ui.theme.bad, bad));
        if ui.enabled() && ui.input.wheel != 0.0 && ui.input.mouse.is_some_and(|(x, y)| big.contains(x, y)) {
            let up = std::mem::take(&mut ui.input.wheel) > 0.0;
            self.nudge(ui, secs, up);
        }
        let e = ui.text_edit("time", big.center(w, 68.0), &mut self.time, EditOpts { hint: &hint, style, autofocus: !self.label_focus, ..Default::default() });
        for (k, up) in [(vk::UP, true), (vk::DOWN, false)] {
            if ui.key(k) {
                self.nudge(ui, secs, up);
            }
        }

        let sub = r.cut_top(28.0);
        let ends = secs.map(|v| s.clock(s.now + chrono::Duration::seconds(v as i64), true)).unwrap_or_default();
        let t = T::new(13.5).medium().dim().tabular();
        let w = ui.text_w(&ends, t);
        let on = ui.toggle_t("ends", secs.is_some());
        ui.layer(Layer { opacity: on, ..Default::default() }, |ui| {
            let q = sub.center(w + 19.0, 20.0);
            ui.icon(q.left_center(13.0, 13.0), icons::BELL, 12.0, white(0.5));
            ui.rolling_text("ends", rect(q.x + 19.0, q.y, w, q.h), &ends, t);
        });

        r.cut_top(14.0);
        let mut row = r.cut_top(40.0);
        let go = row.cut_right(56.0);
        row.cut_right(8.0);
        ui.card(row);
        let l = ui.text_edit("label", row.inset_xy(14.0, 0.0), &mut self.label, EditOpts { hint: "Label", style: T::new(14.0), autofocus: self.label_focus, ..Default::default() });
        self.label_focus = l.focused;
        if ui.key(vk::TAB) || ui.key_with(vk::TAB, false, true, false) {
            self.label_focus = !l.focused;
            ui.clear_focus();
        }
        let q = ui.interact("go", go);
        let th = ui.theme;
        ui.fill(go, 12.0, th.strong.mix(white(1.0), 0.12 * q.hover_t).fade((1.0 - 0.2 * q.press_t) * (0.35 + 0.65 * on)));
        ui.icon(go.offset(1.0, 0.0), icons::PLAY, 15.0 * (1.0 - 0.1 * q.press_t), th.on_strong);
        if q.clicked || e.submitted || l.submitted {
            match secs {
                Some(v) => self.start(ui, s, v),
                None => self.shake = ui.time,
            }
        }

        r.cut_top(10.0);
        for (i, c) in r.cut_top(32.0).cols(PRESETS.len(), 6.0).into_iter().enumerate() {
            let v = PRESETS[i];
            if chip(ui, ("preset", i), c, &if v < 3600 { format!("{}m", v / 60) } else { format!("{}h", v / 3600) }) {
                self.start(ui, s, v);
            }
        }

        let n = s.timers.items.len();
        if n > 0 {
            r.cut_top(14.0);
            let h = n as f32 * (ROW + GAP) - GAP;
            ui.scroll("list", r, h, |ui, c| rows(ui, c, s));
        }
    }
    fn start(&mut self, ui: &mut Ui, s: &mut State, secs: u32) {
        s.timers.start(secs, &self.label, s.now);
        if !self.time.is_empty() {
            self.last = secs;
        }
        self.time.clear();
        self.label.clear();
        self.label_focus = false;
        ui.clear_focus();
        ui.repaint();
    }
    /// Steps the time by a minute, landing on whole minutes.
    fn nudge(&mut self, ui: &mut Ui, secs: Option<u32>, up: bool) {
        let v = secs.unwrap_or(0);
        let v = if up { v / 60 * 60 + 60 } else { (v.saturating_sub(1) / 60 * 60).max(60) };
        self.time = clock(v.min(timer::MAX_S / 60 * 60) as f32);
        ui.edit_caret_end("time");
        ui.repaint();
    }
}

fn rows(ui: &mut Ui, c: Rect, s: &mut State) {
    let now = s.now;
    let mut order: Vec<usize> = (0..s.timers.items.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&s.timers.items[a], &s.timers.items[b]);
        b.ringing.cmp(&a.ringing).then(a.left(now).total_cmp(&b.left(now))).then(a.id.cmp(&b.id))
    });
    let mut remove = None;
    for (at, i) in order.into_iter().enumerate() {
        let t = &mut s.timers.items[i];
        let y = ui.spring(("y", t.id), at as f32 * (ROW + GAP), Spring::SNAPPY);
        let k = ui.spring_from(("row", t.id), 0.0, 1.0, Spring::SNAPPY);
        let row = rect(c.x, c.y + y, c.w, ROW);
        let l = Layer { opacity: k.clamp(0.0, 1.0), scale: (0.94 + 0.06 * k, row.cx(), row.cy()), ..Default::default() };
        ui.layer(l, |ui| {
            ui.scope(("timer", t.id), |ui| {
                ui.card(row);
                let th = ui.theme;
                if t.ringing {
                    let beat = (ui.time % 1.3 / 1.3) as f32;
                    ui.fill(row, 12.0, th.strong.alpha(0.06 + 0.16 * (1.0 - beat).powi(2)));
                    ui.repaint();
                }
                let mut q = row.inset_xy(11.0, 0.0);
                let b = q.cut_left(30.0).center(30.0, 30.0);
                if t.ringing {
                    ui.circle(b.cx(), b.cy(), 15.0, th.strong);
                    ui.icon(b, icons::BELL, 14.0, th.on_strong);
                } else if ring(ui, "ring", b, t.frac(now), icons::PAUSE, t.paused.is_some(), th.accent).clicked {
                    t.toggle_pause(now);
                }
                q.cut_left(12.0);
                if t.ringing {
                    if stop_button(ui, "stop", q.cut_right(44.0).center(44.0, 28.0)) {
                        remove = Some(t.id);
                    }
                } else if ui.icon_button("cancel", q.cut_right(28.0).center(28.0, 28.0), icons::CLOSE, 11.0, white(0.6)).clicked {
                    remove = Some(t.id);
                }
                q.cut_right(6.0);
                let more = if t.ringing { SNOOZE_S } else { 60 };
                if chip(ui, "more", q.cut_right(40.0).center(40.0, 28.0), &format!("+{}", more / 60)) {
                    t.add(more, now);
                }
                q.cut_right(8.0);
                let left = t.left(now);
                let time = clock(left);
                let big = T::new(18.0).semibold().tabular();
                let w = ui.text_w(&time, big);
                let w = ui.spring("w", w, Spring::SNAPPY);
                let dim = ui.toggle_t("dim", t.paused.is_some());
                ui.rolling_text("time", q, &time, big.color(white(0.95 - 0.35 * dim)));
                q.cut_left(w + 10.0);
                ui.text(q, &if t.label.is_empty() { human(t.total_s) } else { t.label.clone() }, T::new(13.5).medium().dim());
                if t.paused.is_none() && !t.ringing {
                    ui.repaint_after(next_digit(left));
                }
            });
        });
    }
    if let Some(id) = remove {
        s.timers.remove(id);
        ui.repaint();
    }
}

fn split(ms: i64) -> (String, String) {
    (clock((ms / 1000) as f32), format!(".{:02}", ms % 1000 / 10))
}

fn stopwatch(ui: &mut Ui, mut r: Rect, s: &mut State) {
    let now = s.now;
    let w = &mut s.timers.watch;
    let ms = w.ms(now);
    let small = T::new(27.0).semibold().tabular().dim();
    let (a, b) = split(ms);
    let big = r.cut_top(76.0);
    let (wa, wb) = (ui.text_w(&a, BIG), ui.text_w(&b, small));
    let x = big.cx() - (wa + wb) * 0.5;
    ui.text(rect(x, big.y, wa + 2.0, big.h), &a, BIG);
    ui.text(rect(x + wa + 1.0, big.y + 10.5, wb + 2.0, big.h), &b, small);

    r.cut_top(18.0);
    let row = r.cut_top(56.0);
    let (run, idle) = (w.running(), w.idle());
    let th = ui.theme;
    let main = row.center(56.0, 56.0);
    let q = ui.interact("run", main);
    let t = ui.toggle_t("run-t", run);
    ui.circle(main.cx(), main.cy(), 28.0 * (1.0 - 0.05 * q.press_t), th.strong.mix(white(1.0), 0.12 * q.hover_t));
    ui.icon(main.offset(1.5, 0.0), icons::PLAY, 20.0, th.on_strong.fade(1.0 - t));
    ui.icon(main, icons::PAUSE, 20.0, th.on_strong.fade(t));
    if q.clicked || ui.key(vk::SPACE) || ui.key(vk::ENTER) {
        w.toggle(now);
    }
    if round(ui, "reset", row.center(44.0, 44.0).offset(-76.0, 0.0), RESET, !idle) && !idle {
        *w = Default::default();
    }
    if round(ui, "lap", row.center(44.0, 44.0).offset(76.0, 0.0), FLAG, run) || (run && ui.key(b'L' as u16)) {
        w.lap(now);
    }

    let n = w.laps.len();
    if n > 0 {
        r.cut_top(14.0);
        let splits: Vec<i64> = (0..n).map(|i| w.split(i)).collect();
        let (lo, hi) = (splits.iter().min().copied().unwrap_or(0), splits.iter().max().copied().unwrap_or(0));
        ui.scroll("laps", r, n as f32 * LAP, |ui, c| {
            for i in (0..n).rev() {
                let y = ui.spring_from(("lap", i), (n - 1 - i) as f32 * LAP - 10.0, (n - 1 - i) as f32 * LAP, Spring::SNAPPY);
                let k = ui.spring_from(("lap-in", i), 0.0, 1.0, Spring::SMOOTH);
                let row = rect(c.x + 10.0, c.y + y, c.w - 20.0, LAP);
                let c = match splits[i] {
                    v if n > 2 && lo < hi && v == lo => th.good,
                    v if n > 2 && lo < hi && v == hi => th.bad,
                    _ => th.text,
                };
                let t = T::new(14.0).medium().tabular();
                let show = |ms: i64| {
                    let (a, b) = split(ms);
                    a + &b
                };
                ui.text(row, &format!("{}", i + 1), t.color(th.dim.fade(k)));
                ui.text(rect(row.x, row.y, row.w * 0.62, row.h), &show(splits[i]), t.color(c.fade(k)).right());
                ui.text(row, &show(w.laps[i]), t.color(th.dim.fade(k)).right());
            }
        });
    }
    if w.running() {
        ui.repaint_after(1.0 / 40.0);
    }
}

/// Round secondary button.
pub fn round(ui: &mut Ui, id: impl Hash, r: Rect, glyph: &str, on: bool) -> bool {
    let id = ui.id(id);
    let t = ui.toggle_t((id, "on"), on);
    let q = if on { ui.interact(id, r) } else { Response::default() };
    let th = ui.theme;
    ui.circle(r.cx(), r.cy(), r.w * 0.5 * (1.0 - 0.05 * q.press_t), th.card.mix(white(0.16), q.hover_t));
    ui.icon(r, glyph, r.w * 0.36, white(0.25 + 0.65 * t));
    q.clicked
}
