use super::timer::{badge_room, compact_parts, next_digit, ring, round, side_time};
use super::{Compact, Glow, Panel, View, header};
use crate::config::{self, FocusCfg};
use crate::gfx::{Layer, T, icons};
use crate::services::timer::clock;
use crate::state::State;
use crate::ui::*;

const CUP: &str = "\u{EC32}";
const MINUS: &str = "\u{E738}";

fn phase(ui: &Ui, on_break: bool) -> (Color, &'static str, &'static str) {
    if on_break { (ui.theme.good, CUP, "Break") } else { (ui.theme.strong, icons::MOON, "Focus") }
}
/// "1h 40m", "40m".
fn hm(min: u32) -> String {
    match (min / 60, min % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// One dot per round: done, current, to come. Returns the width.
fn pips(ui: &mut Ui, x: f32, cy: f32, round: u32, on_break: bool, rounds: u32, c: Color) -> f32 {
    let (d, step) = (6.0, 11.0);
    for i in 1..=rounds {
        let full = i < round || (i == round && on_break);
        let on = ui.toggle_t(("pip", i), full);
        let cur = ui.toggle_t(("pip-cur", i), i == round);
        let at = x + (i - 1) as f32 * step + d * 0.5;
        ui.circle(at, cy, d * 0.5, white(0.16).mix(c.fade(0.55), cur).mix(c, on));
    }
    rounds as f32 * step - (step - d)
}
const MAX_PIPS: u32 = 8;

// ---- island ----

const TIME: T = T::new(16.0).bold().tabular();
/// The phase name shows this long after a phase starts.
const INTRO: f32 = 2.6;
/// How long the end of a session shows.
const DONE: f32 = 4.0;

pub struct FocusCompact;

fn since_done(s: &State) -> Option<f32> {
    let d = (s.now - s.focus.done?).num_milliseconds() as f32 / 1000.0;
    (s.focus.session.is_none() && (0.0..DONE).contains(&d)).then_some(d)
}
fn intro_left(s: &State) -> f32 {
    let Some(q) = s.focus.session.as_ref().filter(|q| q.paused_s.is_none()) else { return 0.0 };
    let age = q.total() - q.left(s.now);
    if age < INTRO { INTRO - age } else { 0.0 }
}
/// Round dots, or "3/12" when there are many.
fn rounds_w(ui: &mut Ui, s: &State) -> f32 {
    let n = s.cfg.focus.rounds.max(1);
    if n > MAX_PIPS { ui.text_w(&format!("{n}/{n}"), TIME) } else { n as f32 * 11.0 - 5.0 }
}

impl Compact for FocusCompact {
    fn active(&self, s: &State) -> bool {
        s.focus.session.is_some() || since_done(s).is_some()
    }
    fn side_height(&self) -> Option<f32> {
        Some(80.0)
    }
    fn target(&self) -> Panel {
        Panel::Focus
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let end = badge_room(s, false);
        let Some(q) = &s.focus.session else {
            return 7.0 + 26.0 + 10.0 + ui.text_w(&hm(s.focus.minutes(s.now.date_naive(), s.now)), TIME) + 30.0 + end;
        };
        let w = 7.0 + 26.0 + 10.0 + ui.text_w(&clock(q.left(s.now)), TIME) + 12.0 + end;
        let name = phase(ui, q.on_break).2;
        w + if intro_left(s) > 0.0 { ui.text_w(name, TIME) + 46.0 } else { rounds_w(ui, s) + 4.0 }
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let now = s.now;
        let side = s.cfg.edge.vertical();
        let (b, mut q) = compact_parts(r, side);
        let Some(ses) = s.focus.session.clone() else {
            let Some(age) = since_done(s) else { return };
            let c = ui.theme.good;
            wash(ui, r, c, age / 1.6);
            let k = ui.spring_from("done", 0.2, 1.0, Spring::BOUNCY);
            ui.circle(b.cx(), b.cy(), 13.0 * k, c);
            ui.icon(b, icons::CHECK, 13.0 * k, black(0.75));
            let today = hm(s.focus.minutes(now.date_naive(), now));
            if side {
                side_time(ui, q, &today, 0.0);
            } else {
                ui.rolling_text("today", q, &today, TIME);
            }
            ui.repaint_after((DONE - age) as f64 + 0.01);
            return;
        };
        let (c, glyph, name) = phase(ui, ses.on_break);
        let intro = intro_left(s);
        if intro > 0.0 {
            wash(ui, r, c, (INTRO - intro) / 1.6);
            ui.repaint_after(intro as f64 + 0.01);
        }
        let paused = ses.paused_s.is_some();
        if ring(ui, "ring", b, ses.frac(now), glyph, paused, c).clicked {
            s.focus.toggle_pause(now);
        }
        let left = ses.left(now);
        let dim = ui.toggle_t("dim", paused);
        if side {
            side_time(ui, q.cut_top(19.0), &clock(left), dim);
        } else {
            let w = ui.rolling_text("time", q, &clock(left), TIME.color(white(0.95 - 0.35 * dim)));
            q.cut_left(w + 12.0);
            q.cut_right(badge_room(s, false) - 7.0);
        }
        let t = ui.toggle_t("intro", intro > 0.0);
        let rounds = s.cfg.focus.rounds.max(1);
        let label = if side { T::new(11.0).semibold().center() } else { TIME };
        ui.layer(Layer { opacity: 1.0 - t, blur: t * 4.0, ..Default::default() }, |ui| {
            if rounds > MAX_PIPS || (side && rounds > 4) {
                ui.text(q, &format!("{}/{rounds}", ses.round), label.weight(500).dim());
            } else {
                let x = if side { q.cx() - rounds_w(ui, s) * 0.5 } else { q.x + 2.0 };
                pips(ui, x, q.cy(), ses.round, ses.on_break, rounds, c);
            }
        });
        ui.layer(Layer { opacity: t, blur: (1.0 - t) * 4.0, ..Default::default() }, |ui| {
            ui.text(q, name, label.color(c));
        });
        if !paused {
            ui.repaint_after(next_digit(left));
        }
    }
    fn badge(&mut self, ui: &mut Ui, r: Rect, s: &State) -> bool {
        let Some(q) = &s.focus.session else { return false };
        let (c, glyph, _) = phase(ui, q.on_break);
        let track = ui.theme.track;
        let v = ui.spring("badge", q.frac(s.now), Spring::SMOOTH);
        ui.ring(r.cx(), r.cy(), 10.0, 2.4, v, c.fade(if q.paused_s.is_some() { 0.5 } else { 1.0 }), track);
        ui.icon(r, glyph, 9.0, white(0.75));
        if q.paused_s.is_none() {
            ui.repaint_after(1.0);
        }
        true
    }
}
/// A wave of colour across the island; `t` runs 0..1.
fn wash(ui: &mut Ui, r: Rect, c: Color, t: f32) {
    if t < 1.0 {
        let k = anim::ease_out(t);
        let center = if r.h > r.w { (r.cx(), r.y + 23.0) } else { (r.x + 20.0, r.cy()) };
        ui.fill_radial(r, r.h.min(r.w) * 0.5, center, 30.0 + r.w.max(r.h) * 1.2 * k, c.alpha(0.42 * (1.0 - t)), c.alpha(0.0));
        ui.repaint();
    }
}

// ---- panel ----

const W: f32 = 380.0;
const RING: f32 = 168.0;

#[derive(Default)]
pub struct FocusView {
    /// Colour of the running phase.
    tint: Option<Color>,
}

fn edit(s: &mut State, f: impl FnOnce(&mut FocusCfg)) {
    if s.demo {
        f(&mut std::sync::Arc::make_mut(&mut s.cfg).focus);
    } else {
        config::update(|c| f(&mut c.focus));
    }
}

impl View for FocusView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (W, super::PAD * 2.0 + 42.0 + RING + 16.0 + 56.0 + 18.0 + 58.0 + 8.0 + 124.0)
    }
    fn glow(&self, _s: &State) -> Option<Glow> {
        Some((self.tint?.alpha(0.17), (0.5, 0.25), 260.0))
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let now = s.now;
        let mut r = r.inset(super::PAD);
        header(ui, &mut r, "Focus");
        let cfg = s.cfg.focus.clone();
        let ses = s.focus.session.clone();
        let on = ses.is_some();
        let paused = ses.as_ref().is_some_and(|q| q.paused_s.is_some());
        let on_break = ses.as_ref().is_some_and(|q| q.on_break);
        let (c, glyph, _) = phase(ui, on_break);
        self.tint = (on && !paused).then_some(c);

        let a = r.cut_top(RING).center(RING, RING);
        let left = ses.as_ref().map_or(cfg.work_min as f32 * 60.0, |q| q.left(now));
        let v = ui.spring("frac", ses.as_ref().map_or(0.0, |q| q.frac(now)), Spring::SMOOTH);
        let off = ui.toggle_t("paused", paused);
        let track = ui.theme.track;
        ui.ring(a.cx(), a.cy(), RING * 0.5 - 6.0, 8.0, v, c.fade(1.0 - 0.45 * off), track.fade(0.75));
        ui.icon(a.center(24.0, 24.0).offset(0.0, -42.0), glyph, 17.0, if on { c } else { white(0.5) });
        ui.rolling_text("time", a, &clock(left), T::new(42.0).semibold().center().color(white(0.95 - 0.35 * off)));
        let n = cfg.rounds.max(1);
        if n <= MAX_PIPS {
            let w = n as f32 * 11.0 - 5.0;
            let (at, brk) = ses.as_ref().map_or((0, false), |q| (q.round, q.on_break));
            pips(ui, a.cx() - w * 0.5, a.cy() + 40.0, at, brk, n, c);
        } else {
            let at = ses.as_ref().map_or(0, |q| q.round);
            ui.text(a.center(60.0, 20.0).offset(0.0, 40.0), &format!("{at}/{n}"), T::new(13.0).medium().dim().center());
        }
        if on && !paused {
            ui.repaint_after(next_digit(left));
        }

        r.cut_top(16.0);
        let row = r.cut_top(56.0);
        let main = row.center(56.0, 56.0);
        let q = ui.interact("run", main);
        let run = ui.toggle_t("run-t", on && !paused);
        let th = ui.theme;
        let fg = if on_break { black(0.75) } else { th.on_strong };
        ui.circle(main.cx(), main.cy(), 28.0 * (1.0 - 0.05 * q.press_t), c.mix(white(1.0), 0.12 * q.hover_t));
        ui.icon(main.offset(1.5, 0.0), icons::PLAY, 20.0, fg.fade(1.0 - run));
        ui.icon(main, icons::PAUSE, 20.0, fg.fade(run));
        if q.clicked || ui.key(vk::SPACE) || ui.key(vk::ENTER) {
            if on {
                s.focus.toggle_pause(now)
            } else {
                s.focus.begin(now, &cfg)
            }
            ui.repaint();
        }
        if round(ui, "finish", row.center(44.0, 44.0).offset(-76.0, 0.0), icons::CHECK, on) {
            s.focus.finish(now);
        }
        if round(ui, "skip", row.center(44.0, 44.0).offset(76.0, 0.0), icons::NEXT, on) {
            s.focus.skip(now, &cfg);
        }

        r.cut_top(18.0);
        let cards = r.cut_top(58.0).cols(3, 8.0);
        if let Some(v) = stepper(ui, "work", cards[0], icons::MOON, cfg.work_min, 180, true) {
            edit(s, |c| c.work_min = v);
        }
        if let Some(v) = stepper(ui, "break", cards[1], CUP, cfg.break_min, 60, false) {
            edit(s, |c| c.break_min = v);
        }
        if let Some(v) = stepper(ui, "rounds", cards[2], icons::REPEAT, cfg.rounds, 12, false) {
            edit(s, |c| c.rounds = v);
        }
        r.cut_top(8.0);
        week(ui, r, s);
    }
}

/// Value with − and +; fives when `coarse`. Returns the new value.
fn stepper(ui: &mut Ui, id: &str, r: Rect, glyph: &str, v: u32, max: u32, coarse: bool) -> Option<u32> {
    ui.scope(id, |ui| {
        let q = ui.interact("card", r);
        ui.card(r);
        ui.fill(r, 12.0, white(0.03 * q.hover_t));
        let up = if coarse && v >= 5 { v / 5 * 5 + 5 } else { v + 1 }.min(max);
        let down = if coarse && v > 5 { (v - 1) / 5 * 5 } else { v.saturating_sub(1) }.max(1);
        let mut out = None;
        if q.hovered && ui.input.wheel != 0.0 {
            out = Some(if std::mem::take(&mut ui.input.wheel) > 0.0 { up } else { down });
        }
        let edge = |x: f32| rect(x, r.cy() - 14.0, 28.0, 28.0);
        for (id, x, g, to) in [("less", r.x + 6.0, MINUS, down), ("more", r.right() - 34.0, icons::ADD, up)] {
            if ui.icon_button(id, edge(x), g, 11.0, white(if to == v { 0.2 } else { 0.6 })).clicked {
                out = Some(to);
            }
        }
        let c = r.center(44.0, 24.0);
        ui.icon(c.offset(0.0, -11.0), glyph, 11.0, white(0.45));
        ui.rolling_text("v", c.offset(0.0, 9.0), &v.to_string(), T::new(17.0).semibold().center());
        out.filter(|n| *n != v)
    })
}

/// The last seven days as bars.
fn week(ui: &mut Ui, r: Rect, s: &State) {
    let (now, today) = (s.now, s.now.date_naive());
    ui.card(r);
    let mut r = r.inset_xy(14.0, 11.0);
    let mut head = r.cut_top(20.0);
    let days: Vec<_> = (0..7).rev().filter_map(|i| today.checked_sub_days(chrono::Days::new(i))).collect();
    let mins: Vec<u32> = days.iter().map(|d| s.focus.minutes(*d, now)).collect();
    let top = mins.iter().copied().max().unwrap_or(0).max(60) as f32;
    let cols = r.cols(days.len(), 0.0);
    let mut shown = days.len() - 1;
    let mut hits = vec![];
    for (i, c) in cols.iter().enumerate() {
        let q = ui.interact(("day", i), *c);
        if q.hovered {
            shown = i;
        }
        hits.push(q.hover_t);
    }
    let (c, base) = (ui.theme.strong, white(0.20));
    for (i, col) in cols.iter().enumerate() {
        let sel = ui.toggle_t(("sel", i), i == shown);
        let area = rect(col.x, col.y + 6.0, col.w, col.h - 24.0);
        let v = ui.spring(("bar", i), mins[i] as f32 / top, Spring::SMOOTH);
        let h = (area.h * v).max(3.0);
        let c = if i + 1 == days.len() { c } else { base.mix(white(0.42), hits[i]) };
        ui.fill(rect(area.cx() - 9.0, area.bottom() - h, 18.0, h), 5.0, c);
        let name = days[i].format("%a").to_string();
        ui.text(rect(col.x, col.bottom() - 14.0, col.w, 14.0), &name, T::new(11.5).medium().center().color(white(0.40 + 0.45 * sel)));
    }
    let total = T::new(13.0).medium().dim();
    let sum = hm(mins.iter().sum());
    let w = ui.text_w(&sum, total);
    ui.text(head.cut_right(w), &sum, total);
    ui.rolling_text("shown", head, &hm(mins[shown]), T::new(14.0).semibold());
}
