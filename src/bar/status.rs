use super::Pill;
use crate::gfx::{Layer, T};
use crate::island::Panel;
use crate::island::weather;
use crate::services::system::Battery;
use crate::state::State;
use crate::ui::*;

/// Clock (while the island shows something else), weather and battery.
pub struct Status;

const T1: T = T::new(15.0).semibold().tabular();
const DAY: T = T::new(15.0).medium().dim();
const GAP: f32 = 11.0;
const PAD: f32 = 13.0;
const SIDE_ROW: f32 = 44.0;
const COMPACT_ROW: f32 = 28.0;
const SIDE_PAD: f32 = 4.0;
const SIDE_VALUE: T = T::new(13.0).semibold().center();
/// Battery body, terminal included.
const CELL: f32 = 29.0;
const BOLT: &str = "M6.2 .4L1.600 5.700a.4.4 0 0 0 .3.65H4.500L3.700 9.500a.25.25 0 0 0 .45.2L8.500 4.500a.4.4 0 0 0-.3-.65H5.700L6.650.7A.27.27 0 0 0 6.200.4z";

/// Widths of the clock, weather and battery parts, without gaps.
struct Parts {
    day: f32,
    clock: f32,
    weather: f32,
    battery: f32,
}

fn day(s: &State) -> String {
    s.now.format("%-d %a").to_string()
}

fn height(s: &State, row: f32) -> f32 {
    let rows = s.island_busy as u8 + s.weather.ready as u8 + s.sys.battery.is_some() as u8;
    SIDE_PAD * 2.0 + row * rows as f32
}

pub(super) fn compact(s: &State) -> f32 {
    height(s, COMPACT_ROW)
}

fn parts(ui: &mut Ui, s: &State) -> Parts {
    let day = ui.text_w(&day(s), DAY) + 8.0;
    Parts {
        day,
        clock: day + ui.text_w(&s.clock(s.now, false), T1),
        weather: 16.0 + 7.0 + ui.text_w(&s.temp(s.weather.temp_c), T1),
        battery: s.sys.battery.as_ref().map_or(0.0, |b| ui.text_w(&b.percent.to_string(), T1) + 6.0 + CELL),
    }
}

/// Battery drawn at the left of `r`, 29×13 units.
pub fn battery(ui: &mut Ui, r: Rect, q: &Battery) {
    let b = r.left_center(27.0, 13.0);
    let line = white(0.5);
    ui.stroke(b, 4.5, 1.1, line);
    ui.fill(rect(b.right() + 0.8, b.cy() - 2.6, 1.6, 5.2), 0.8, line);
    let th = ui.theme;
    let c = if q.plugged {
        th.good
    } else if q.percent <= 20 {
        th.bad
    } else if q.saver {
        th.warn
    } else {
        white(0.97)
    };
    let f = b.inset(2.0);
    let v = ui.spring("battery-level", q.percent as f32 / 100.0, Spring::SMOOTH).clamp(0.0, 1.0);
    let w = (f.w * v).max(3.0);
    ui.fill(Rect { w, ..f }, 2.8, c);
    let t = ui.toggle_t("battery-bolt", q.plugged);
    if t > 0.0 {
        let i = b.center(10.5, 10.5);
        ui.layer(Layer { opacity: t, scale: (0.6 + 0.4 * t, i.cx(), i.cy()), ..Default::default() }, |ui| {
            ui.svg_stroke(BOLT, 10.0, i, 2.6, black(0.75));
            ui.svg(BOLT, 10.0, i, white(1.0));
        });
    }
}

impl Status {
    fn action(ui: &mut Ui, hit: Rect, bg: Rect, id: &str, p: Panel) {
        let q = ui.interact(id, hit);
        ui.fill(bg, super::radius(bg), white(0.08 * q.hover_t + 0.05 * q.press_t));
        if q.clicked {
            ui.cmd(Cmd::Toggle(p));
        }
    }

    fn part(ui: &mut Ui, r: Rect, x: f32, w: f32, id: &str, p: Panel) {
        let hit = rect(x - GAP * 0.5, r.y, w + GAP, r.h);
        Self::action(ui, hit, rect(x - 6.0, r.y + 5.0, w + 12.0, r.h - 10.0), id, p);
    }

    fn fade(t: f32) -> Layer {
        Layer { opacity: t, blur: (1.0 - t) * 4.0, ..Default::default() }
    }

    fn sidebar(ui: &mut Ui, r: Rect, s: &State, clock: f32, sky: f32) {
        let tight = r.h <= compact(s);
        let h = if tight { COMPACT_ROW } else { SIDE_ROW };
        let y = if r.cy() < s.island_center { r.bottom() - SIDE_PAD - (1.0 + sky + s.sys.battery.is_some() as u8 as f32) * h } else { r.y + SIDE_PAD + (clock - 1.0) * h };
        let time = rect(r.x, y, r.w, h);
        let weather = time.offset(0.0, h);
        let cell = weather.offset(0.0, sky * h);
        let icon = |row: Rect| row.center(18.0, 18.0).offset(0.0, -8.0);
        let value = |row: Rect| row.center(row.w, 16.0).offset(0.0, 9.0);
        if clock > 0.0 {
            if s.island_busy {
                Self::action(ui, time, time.inset_xy(SIDE_PAD, 0.0), "clock", Panel::Dashboard);
            }
            ui.layer(Self::fade(clock), |ui| {
                if !tight {
                    ui.text(time.offset(0.0, -8.0), &day(s), T::new(11.5).medium().dim().center());
                }
                ui.rolling_text("time", if tight { time } else { value(time) }, &s.clock(s.now, false), SIDE_VALUE);
            });
        }
        if sky > 0.0 {
            if s.weather.ready {
                Self::action(ui, weather, weather.inset_xy(SIDE_PAD, 0.0), "weather", Panel::Weather);
            }
            ui.layer(Self::fade(sky), |ui| {
                let temp = s.temp(s.weather.temp_c);
                let i = if tight {
                    super::ram::inline(ui, weather, "temp", &temp, 14.0)
                } else {
                    ui.rolling_text("temp", value(weather), &temp, SIDE_VALUE);
                    icon(weather)
                };
                weather::icon(ui, i, s.weather.code, s.weather.is_day);
            });
        }
        if let Some(q) = &s.sys.battery {
            Self::action(ui, cell, cell.inset_xy(SIDE_PAD, 0.0), "battery", Panel::System);
            if tight {
                let i = super::ram::inline(ui, cell, "percent", &q.percent.to_string(), 20.0);
                ui.layer(Layer { scale: (i.w / CELL, i.cx(), i.cy()), ..Default::default() }, |ui| battery(ui, i.center(CELL, 13.0), q));
            } else {
                battery(ui, icon(cell).center(CELL, 13.0), q);
                ui.rolling_text("percent", value(cell), &format!("{}%", q.percent), SIDE_VALUE);
            }
        }
    }
}

impl Pill for Status {
    fn visible(&self, s: &State) -> bool {
        s.island_busy || s.weather.ready || s.sys.battery.is_some()
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        if s.cfg.edge.vertical() {
            return height(s, SIDE_ROW);
        }
        let p = parts(ui, s);
        let on = [(s.island_busy, p.clock), (s.weather.ready, p.weather), (s.sys.battery.is_some(), p.battery)];
        let w: f32 = on.iter().filter(|o| o.0).map(|o| o.1 + GAP).sum();
        w - GAP + 2.0 * PAD - if s.sys.battery.is_some() { 5.0 } else { 0.0 }
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let part = |ui: &mut Ui, id, on: bool| ui.spring((id, "on"), on as u8 as f32, Spring { response: 0.28, damping: 1.0 }).clamp(0.0, 1.0);
        let clock = part(ui, "clock", s.island_busy);
        let sky = part(ui, "weather", s.weather.ready);
        if s.cfg.edge.vertical() {
            return Self::sidebar(ui, r, s, clock, sky);
        }
        let p = parts(ui, s);
        let cell = s.sys.battery.clone();
        // The bar holds the edge next to the island still, so parts are placed from there and the
        // clock comes into view at the other end.
        let left = r.cx() < s.island_center;
        let (xc, xw, xb);
        if left {
            xb = r.right() - PAD + if cell.is_some() { 5.0 } else { 0.0 } - p.battery;
            xw = if cell.is_some() { xb - GAP } else { xb } - p.weather;
            xc = xw + (1.0 - sky) * (p.weather + GAP) - GAP - p.clock;
        } else {
            xw = r.x + PAD + clock * (p.clock + GAP);
            xc = xw - p.clock - GAP;
            xb = xw + sky * (p.weather + GAP);
        }
        if clock > 0.0 {
            let now = s.clock(s.now, false);
            if s.island_busy {
                Self::part(ui, r, xc, p.clock, "clock", Panel::Dashboard);
            }
            ui.layer(Self::fade(clock), |ui| {
                ui.text(rect(xc, r.y, p.day, r.h), &day(s), DAY);
                ui.rolling_text("time", rect(xc + p.day, r.y, p.clock, r.h), &now, T1);
            });
        }
        if sky > 0.0 {
            if s.weather.ready {
                Self::part(ui, r, xw, p.weather, "weather", Panel::Weather);
            }
            ui.layer(Self::fade(sky), |ui| {
                weather::icon(ui, rect(xw - 1.0, r.cy() - 9.0, 18.0, 18.0), s.weather.code, s.weather.is_day);
                ui.rolling_text("temp", rect(xw + 23.0, r.y, p.weather - 23.0, r.h), &s.temp(s.weather.temp_c), T1);
            });
        }
        if let Some(q) = cell {
            Self::part(ui, r, xb, p.battery - 2.0, "battery", Panel::System);
            let w = ui.rolling_text("percent", rect(xb, r.y, 40.0, r.h), &q.percent.to_string(), T1);
            battery(ui, rect(xb + w + 6.0, r.y, CELL, r.h), &q);
        }
    }
}
