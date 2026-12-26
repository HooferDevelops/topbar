mod cities;

use super::{Compact, View};
use crate::bar::H;
use crate::config::{self, ClockCfg};
use crate::gfx::{Layer, T, icons};
use crate::services::calendar::zones;
use crate::state::State;
use crate::ui::*;
use chrono::{DateTime, Offset, TimeZone, Timelike};
use chrono_tz::Tz;
use cities::City;

/// Idle island: "1 Tue  12:12 PM".
pub struct ClockCompact;

const DAY: T = T::new(15.5).medium().dim();
const TIME: T = T::new(16.0).bold().tabular();

impl Compact for ClockCompact {
    fn active(&self, _: &State) -> bool {
        true
    }
    fn height(&self) -> f32 {
        H
    }
    fn side_height(&self) -> Option<f32> {
        Some(64.0)
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        24.0 + ui.text_w(&s.now.format("%-d %a").to_string(), DAY) + 8.0 + ui.text_w(&s.clock(s.now, true), TIME) + 24.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if s.cfg.edge.vertical() {
            let suffix = ui.toggle_t("suffix", !s.cfg.time_24h);
            let small = T::new(11.0).medium().dim().center();
            let line = r.center(r.w - 6.0, 16.0);
            ui.text(line.offset(0.0, -10.0 - 6.0 * suffix), &s.now.format("%a %-d").to_string(), small);
            ui.rolling_text("side-clock", line.offset(0.0, 8.0 * (1.0 - suffix)), &s.clock(s.now, false), T::new(14.0).bold().center());
            if suffix > 0.0 {
                ui.text(line.offset(0.0, 16.0), &s.now.format("%p").to_string(), small.color(small.color.fade(suffix)));
            }
            return;
        }
        let mut r = r.inset_xy(24.0, 0.0);
        r.cut_left(ui.text(r, &s.now.format("%-d %a").to_string(), DAY) + 8.0);
        let t = s.clock(s.now, true);
        ui.rolling_text("t", r, &t, TIME);
    }
}

/// Configured clocks whose zone exists.
pub fn clocks(s: &State) -> Vec<(ClockCfg, Tz)> {
    s.cfg.clocks.iter().filter_map(|c| zones::find(&c.zone).map(|z| (c.clone(), z))).collect()
}

fn store(s: &mut State, f: impl Fn(&mut Vec<ClockCfg>)) {
    let mut c = (*s.cfg).clone();
    f(&mut c.clocks);
    s.cfg = std::sync::Arc::new(c);
    if !s.demo {
        config::update(|c| f(&mut c.clocks));
    }
}

fn offset<Z: TimeZone>(t: &DateTime<Z>) -> i32 {
    t.offset().fix().local_minus_utc()
}
/// "+5h", "−3:30h", "Same".
fn ahead(secs: i32) -> String {
    if secs == 0 {
        return "Same".into();
    }
    let (sign, m) = (if secs < 0 { "\u{2212}" } else { "+" }, secs.abs() / 60);
    if m % 60 == 0 { format!("{sign}{}h", m / 60) } else { format!("{sign}{}:{:02}h", m / 60, m % 60) }
}

/// Clock face: light by day, dark by night, with a warm edge around dawn and dusk.
fn dial(ui: &Ui, r: Rect, h: f32) {
    let (cx, cy, rad) = (r.cx(), r.cy(), r.w * 0.5);
    let day = ((h - 5.5) / 2.0).clamp(0.0, 1.0) * ((20.5 - h) / 2.0).clamp(0.0, 1.0);
    let glow = (1.0 - (day * 2.0 - 1.0).abs()) * 0.8;
    // The face stays dark through most of the change, so the hands stand out.
    let lit = day * day;
    let top = hex(0x1B2145).mix(hex(0xFFFFFF), lit).mix(hex(0xF59B5B), glow * 0.55);
    let bottom = hex(0x343D73).mix(hex(0xDCE6F2), lit).mix(hex(0xE8707A), glow * 0.45);
    ui.fill_gradient(r, rad, (r.x, r.y), (r.x, r.bottom()), &[(0.0, top), (1.0, bottom)]);
    let ink = white(0.95).mix(hex(0x1A1C24), ((day - 0.68) / 0.06).clamp(0.0, 1.0));
    for i in 0..12 {
        let a = i as f32 / 12.0 * std::f32::consts::TAU;
        let q = i % 3 == 0;
        ui.circle(cx + a.sin() * (rad - 3.6), cy - a.cos() * (rad - 3.6), if q { 1.0 } else { 0.6 }, ink.fade(if q { 0.6 } else { 0.35 }));
    }
    let hand = |turn: f32, len: f32, w: f32| {
        let a = turn * std::f32::consts::TAU;
        ui.line((cx, cy), (cx + a.sin() * len, cy - a.cos() * len), w, ink);
    };
    hand(h / 12.0, rad * 0.46, 2.4);
    hand(h.fract(), rad * 0.70, 1.7);
    ui.circle(cx, cy, 1.9, ink);
}

struct Drag {
    i: usize,
    grab: f32,
    /// Where it would land.
    to: usize,
}

#[derive(Default)]
pub struct ClocksView {
    draft: String,
    hits: Vec<City>,
    sel: usize,
    mouse: Option<(f32, f32)>,
    drag: Option<Drag>,
}

const ROW: f32 = 58.0;
const GAP: f32 = 6.0;
const HIT: f32 = 40.0;
const ADD: f32 = 40.0;

impl ClocksView {
    fn typing(&self) -> bool {
        !self.draft.trim().is_empty()
    }
    fn body(&self, s: &State) -> f32 {
        if self.typing() {
            return self.hits.len().max(1) as f32 * (HIT + 2.0) - 2.0;
        }
        (clocks(s).len() + 1) as f32 * (ROW + GAP) - GAP
    }

    fn face(ui: &mut Ui, b: Rect, s: &State, name: &str, sub: &str, t: DateTime<impl TimeZone>, right: f32) {
        let mut c = b.inset_xy(12.0, 0.0);
        let d = c.cut_left(36.0).center(36.0, 36.0);
        let h = t.hour() as f32 + t.minute() as f32 / 60.0;
        dial(ui, d, h);
        c.cut_left(14.0);
        c.cut_right(right);
        let text = s.clock(t.clone(), false);
        let big = T::new(22.0).semibold().tabular();
        if !s.cfg.time_24h {
            let half = T::new(12.5).semibold().color(white(0.50));
            ui.text(rect(c.right() - 24.0, c.y + 4.0, 24.0, c.h), if t.hour() < 12 { "AM" } else { "PM" }, half);
            c.cut_right(28.0);
        }
        let w = ui.text_w(&text, big);
        ui.rolling_text("time", c, &text, big.right());
        c.cut_right(w + 12.0);
        ui.text(rect(c.x, b.y + 10.0, c.w, 20.0), name, T::new(15.0).semibold());
        ui.text(rect(c.x, b.y + 30.0, c.w, 18.0), sub, T::new(12.5).medium().color(white(0.50)));
    }

    fn add(&mut self, s: &mut State, i: usize) {
        if let Some(c) = self.hits.get(i).cloned() {
            let new = ClockCfg { label: c.name, zone: c.zone.name().into() };
            store(s, |v| {
                if !v.iter().any(|x| x.label == new.label && x.zone == new.zone) {
                    v.push(new.clone());
                }
            });
            self.draft.clear();
            self.hits.clear();
        }
    }

    fn results(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if self.hits.is_empty() {
            ui.text(rect(r.x, r.y, r.w, HIT), "None", T::new(14.0).medium().color(white(0.30)).center());
            return;
        }
        let mut pick = None;
        // A resting pointer leaves the choice to the arrow keys.
        let moved = ui.input.mouse != self.mouse;
        self.mouse = ui.input.mouse;
        for (i, c) in self.hits.iter().enumerate() {
            let mut b = rect(r.x, r.y + i as f32 * (HIT + 2.0), r.w, HIT);
            let q = ui.interact(("hit", i), b);
            if q.hovered && moved {
                self.sel = i;
            }
            if q.clicked {
                pick = Some(i);
            }
            let t = ui.toggle_t(("on", i), self.sel == i);
            ui.fill(b, 10.0, white(0.10 * t));
            b = b.inset_xy(12.0, 0.0);
            let at = s.now.with_timezone(&c.zone);
            let st = T::new(13.5).semibold().tabular().color(white(0.60 + 0.3 * t));
            let label = s.clock(at, true);
            let w = ui.text_w(&label, st);
            ui.text(b.cut_right(w), &label, st);
            b.cut_right(12.0);
            b.cut_left(ui.text(b, &c.name, T::new(14.5).semibold()) + 8.0);
            ui.text(b, &c.region, T::new(13.0).color(white(0.40)));
        }
        if let Some(i) = pick {
            self.add(s, i);
        }
    }

    fn list(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let all = clocks(s);
        let total = self.body(s);
        let here = offset(&s.now);
        let th = ui.theme;
        ui.scroll("list", r, total, |ui, c| {
            let top = rect(c.x, c.y, c.w, ROW);
            ui.scope("here", |ui| {
                let off = here / 60;
                let zone =
                    format!("UTC{}{}{}", if off < 0 { "\u{2212}" } else { "+" }, off.abs() / 60, if off % 60 != 0 { format!(":{:02}", off.abs() % 60) } else { String::new() });
                let place = if s.weather.place.is_empty() { "Local".to_string() } else { s.weather.place.clone() };
                Self::face(ui, top, s, &place, &zone, s.now, 0.0);
            });
            if let Some(d) = &self.drag
                && !ui.input.down[0]
            {
                let (from, to) = (d.i, d.to);
                self.drag = None;
                if from != to {
                    let key = all[from].0.clone();
                    let before = all.iter().enumerate().filter(|(i, _)| *i != from).nth(to).map(|x| x.1.0.clone());
                    store(s, |v| {
                        if let Some(i) = v.iter().position(|x| *x == key) {
                            let x = v.remove(i);
                            let at = before.as_ref().and_then(|b| v.iter().position(|x| x == b)).unwrap_or(v.len());
                            v.insert(at, x);
                        }
                    });
                }
                return ui.repaint();
            }
            let my = ui.input.mouse.map_or(0.0, |m| m.1);
            if let Some(d) = &mut self.drag {
                let y = my - d.grab - c.y;
                d.to = ((y / (ROW + GAP)).round() as i32 - 1).clamp(0, all.len() as i32 - 1) as usize;
            }
            let mut order: Vec<usize> = (0..all.len()).collect();
            if let Some(d) = &self.drag {
                order.sort_by_key(|i| *i == d.i);
            }
            let mut gone = None;
            for i in order {
                let (cfg, tz) = &all[i];
                let held = self.drag.as_ref().is_some_and(|d| d.i == i);
                let slot = self.drag.as_ref().map_or(i, |d| if i == d.i { d.to } else { i - (i > d.i) as usize + (i - (i > d.i) as usize >= d.to) as usize });
                ui.scope(("clock", &cfg.label, &cfg.zone), |ui| {
                    let want = if held { my - self.drag.as_ref().map_or(0.0, |d| d.grab) - c.y } else { (slot + 1) as f32 * (ROW + GAP) };
                    let y = ui.spring("y", want, if held { Spring { response: 0.05, damping: 1.0 } } else { Spring::SNAPPY });
                    let k = ui.spring_from("in", 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
                    let b = rect(c.x, c.y + y, c.w, ROW);
                    let q = ui.interact("row", b);
                    let over = ui.input.mouse.is_some_and(|(x, y)| b.contains(x, y)) && self.drag.is_none() && ui.enabled();
                    let hov = ui.toggle_t("over", over);
                    let up = ui.toggle_t("up", held);
                    ui.layer(Layer { opacity: k, blur: (1.0 - k) * 4.0, scale: (0.96 + 0.04 * k, b.cx(), b.cy()), ..Default::default() }, |ui| {
                        if up > 0.0 {
                            ui.fill(rect(b.x - 1.0, b.y + 3.0, b.w + 2.0, b.h + 2.0), 13.0, black(0.35 * up));
                            ui.fill(b, 12.0, th.panel_top.mix(white(1.0), 0.09).alpha(up));
                        }
                        ui.fill(b, 12.0, th.card.mix(th.card_hover, hov * (1.0 - up)));
                        let t = s.now.with_timezone(tz);
                        let diff = (t.date_naive() - s.now.date_naive()).num_days();
                        let day = match diff {
                            0 => "",
                            1 => " \u{b7} Tomorrow",
                            _ => " \u{b7} Yesterday",
                        };
                        Self::face(ui, b, s, &cfg.label, &format!("{}{day}", ahead(offset(&t) - here)), t, 26.0 * hov);
                        if hov > 0.0 {
                            let off = !over;
                            if off {
                                ui.set_disabled(true);
                            }
                            let x = rect(b.right() - 32.0, b.y, 26.0, b.h).center(24.0, 24.0);
                            if ui
                                .layer(Layer { opacity: (hov * 2.0 - 1.0).max(0.0), ..Default::default() }, |ui| ui.icon_button("remove", x, icons::CLOSE, 9.5, white(0.5)).clicked)
                            {
                                gone = Some(cfg.clone());
                            }
                            if off {
                                ui.set_disabled(false);
                            }
                        }
                    });
                    if q.held && q.drag.1.abs() > 4.0 && self.drag.is_none() && all.len() > 1 {
                        self.drag = Some(Drag { i, grab: my - q.drag.1 - b.y, to: i });
                    }
                });
            }
            if let Some(g) = gone {
                store(s, |v| v.retain(|x| *x != g));
                ui.repaint();
            }
        });
    }
}

impl View for ClocksView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        (400.0, super::PAD * 2.0 + 42.0 + ADD + 12.0 + self.body(s).min(560.0))
    }
    fn open(&mut self, _ui: &mut Ui, _s: &mut State) {
        self.draft.clear();
        self.drag = None;
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Clocks");
        let add = r.cut_top(ADD);
        r.cut_top(12.0);
        ui.fill(add, 10.0, white(0.05));
        let mut f = add;
        let typing = ui.toggle_t("typing", self.typing());
        let c = white(0.40).mix(ui.theme.accent, typing);
        ui.icon(f.cut_left(38.0), icons::SEARCH, 12.5, c);
        f.cut_right(12.0);
        if self.typing() && !self.hits.is_empty() {
            let n = self.hits.len();
            self.sel = (self.sel + ui.key(vk::DOWN) as usize + if ui.key(vk::UP) { n - 1 } else { 0 }) % n;
        }
        let o = ui.text_edit("city", f, &mut self.draft, EditOpts { hint: "Add a city", style: T::new(14.5).medium(), autofocus: true, ..Default::default() });
        if o.changed {
            self.mouse = ui.input.mouse;
            self.hits = cities::search(&self.draft, 7);
            self.sel = 0;
        }
        if o.submitted {
            self.add(s, self.sel);
        }
        if self.typing() && ui.key(vk::ESC) {
            self.draft.clear();
        }
        let on = self.typing();
        let k = ui.spring("mode", on as u8 as f32, Spring::SNAPPY).clamp(0.0, 1.0);
        for (now, k) in [(false, 1.0 - k), (true, k)] {
            if k < 0.02 || (now && !on && self.hits.is_empty()) {
                continue;
            }
            let off = now != on;
            if off {
                ui.set_disabled(true);
            }
            ui.layer(Layer { opacity: k, blur: (1.0 - k) * 4.0, offset: (0.0, (1.0 - k) * if now { 10.0 } else { -10.0 }), ..Default::default() }, |ui| {
                if now { self.results(ui, r, s) } else { self.list(ui, r, s) }
            });
            if off {
                ui.set_disabled(false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets() {
        assert_eq!([ahead(0), ahead(5 * 3600), ahead(-3 * 3600 - 1800), ahead(20700)], ["Same", "+5h", "\u{2212}3:30h", "+5:45h"]);
    }
}
