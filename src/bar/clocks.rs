use super::{H, Pill};
use crate::gfx::{Layer, T};
use crate::island::{Panel, clock};
use crate::state::State;
use crate::ui::*;

/// World clocks: side by side while short, otherwise one at a time.
#[derive(Default)]
pub struct Clocks {
    at: usize,
    since: f64,
    wheel: f32,
}

const T1: T = T::new(15.0).semibold().tabular();
const BETWEEN: f32 = 16.0;
/// Longest text that is still shown side by side.
const WIDE: f32 = 270.0;
const TURN: f64 = 6.0;

fn labels(s: &State) -> Vec<(String, String)> {
    clock::clocks(s).into_iter().map(|(c, z)| (c.label, s.clock(s.now.with_timezone(&z), true))).collect()
}
fn name(ui: &mut Ui, s: &str) -> f32 {
    ui.text_w(s, T1).min(150.0)
}
fn width(ui: &mut Ui, l: &(String, String)) -> f32 {
    name(ui, &l.0) + 4.0 + ui.text_w(&l.1, T1)
}

fn globe(ui: &Ui, r: Rect) {
    let (cx, cy, rad) = (r.cx(), r.cy(), r.w * 0.5);
    ui.fill_gradient(r, rad, (r.x, r.y), (r.x + r.w * 0.4, r.bottom()), &[(0.0, hex(0x45D2FF)), (1.0, hex(0x1B6BF2))]);
    let line = white(0.30);
    ui.line((cx, r.y + 0.6), (cx, r.bottom() - 0.6), 0.9, line);
    for (dy, w) in [(-0.40, 0.90), (0.0, 0.99), (0.40, 0.90)] {
        ui.line((cx - rad * w, cy + rad * dy), (cx + rad * w, cy + rad * dy), 0.9, line);
    }
    // Meridians, half as wide as the globe.
    let bend = |k: f32| (0..=8).map(|i| (i as f32 / 8.0 * 2.0 - 1.0) * 0.97).map(|v| (cx + k * rad * 0.52 * (1.0 - v * v).sqrt(), cy + rad * v)).collect::<Vec<_>>();
    for k in [-1.0, 1.0] {
        let p = bend(k);
        for w in p.windows(2) {
            ui.line(w[0], w[1], 0.9, line);
        }
    }
}

impl Pill for Clocks {
    fn visible(&self, s: &State) -> bool {
        !clock::clocks(s).is_empty()
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let w: Vec<f32> = labels(s).iter().map(|l| width(ui, l)).collect();
        let all = w.iter().sum::<f32>() + BETWEEN * w.len().saturating_sub(1) as f32;
        12.0 + 16.0 + 7.0 + if all <= WIDE { all } else { w.iter().copied().fold(0.0, f32::max) } + 12.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::Clocks));
        }
        ui.fill(r, H * 0.5, white(0.05 * q.hover_t));
        let list = labels(s);
        let mut c = r.inset_xy(12.0, 0.0);
        let icon = c.cut_left(16.0).center(16.0, 16.0);
        c.cut_left(7.0);
        let one = |ui: &mut Ui, x: f32, l: &(String, String)| {
            let w = name(ui, &l.0);
            ui.text(rect(x, c.y, w, c.h), &l.0, T1);
            ui.rolling_text(("time", &l.0), rect(x + w + 4.0, c.y, 90.0, c.h), &l.1, T1);
        };
        let w: Vec<f32> = list.iter().map(|l| width(ui, l)).collect();
        if w.iter().sum::<f32>() + BETWEEN * w.len().saturating_sub(1) as f32 <= WIDE {
            globe(ui, icon);
            let mut x = c.x;
            for (l, w) in list.iter().zip(w) {
                one(ui, x, l);
                x += w + BETWEEN;
            }
            return;
        }
        let n = list.len();
        if q.hovered {
            self.since = s.time;
            self.wheel += std::mem::take(&mut ui.input.wheel);
            let k = self.wheel.trunc() as i32;
            self.wheel = self.wheel.fract();
            self.at = (self.at as i32 - k).rem_euclid(n as i32) as usize;
        } else if s.time - self.since >= TURN {
            self.at += 1;
            self.since = s.time;
        }
        self.at %= n;
        ui.repaint_after(TURN - (s.time - self.since) + 0.01);
        // The globe and the text sit in the middle together.
        let pad = ui.spring("pad", (c.w - w[self.at]) * 0.5, Spring::SMOOTH);
        globe(ui, icon.offset(pad, 0.0));
        for (i, l) in list.iter().enumerate() {
            let t = ui.spring(("on", i), (i == self.at) as u8 as f32, Spring::SMOOTH).clamp(0.0, 1.0);
            if t > 0.01 {
                let dy = if i == self.at { 1.0 - t } else { t - 1.0 };
                let x = c.x + (c.w - w[i]) * 0.5;
                ui.layer(Layer { opacity: t, blur: (1.0 - t) * 4.0, offset: (0.0, dy * 12.0), ..Default::default() }, |ui| one(ui, x, l));
            }
        }
    }
}
