use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

pub struct Cpu;

const VAL: T = T::new(15.0).semibold().tabular();
/// Samples in the sparkline.
const SPARK: usize = 20;

/// Blue processor with pins on every side.
pub fn icon(ui: &mut Ui, r: Rect) {
    let k = r.w / 16.0;
    let at = |x: f32, y: f32, w: f32, h: f32| rect(r.x + x * k, r.y + y * k, w * k, h * k);
    for p in [4.7, 7.4, 10.1] {
        ui.fill(at(p, 0.4, 1.2, 15.2), 0.5 * k, hex(0x6FB1F7));
        ui.fill(at(0.4, p, 15.2, 1.2), 0.5 * k, hex(0x6FB1F7));
    }
    let b = at(2.5, 2.5, 11.0, 11.0);
    ui.fill_gradient(b, 2.8 * k, (b.x, b.y), (b.right(), b.bottom()), &[(0.0, hex(0x62B4FF)), (1.0, hex(0x2F78EC))]);
    ui.circle(r.cx(), r.cy(), 2.5 * k, hex(0x112C58));
    ui.circle(r.cx(), r.cy(), 1.1 * k, hex(0x5E8FD0));
}

/// Points of a history inside `r`, newest at the right edge, sliding left when `tick` moves on.
/// `vals` are 0..1. Up to one sample lies left of `r`; clip when drawing.
pub fn trace(ui: &mut Ui, id: impl std::hash::Hash, r: Rect, vals: &[f32], step: f32, tick: u32) -> Vec<(f32, f32)> {
    // Kept small: an f32 spring stops settling once the count is large.
    let tick = (tick % 1024) as f32;
    let seen = ui.spring(id, tick, Spring { response: 0.45, damping: 1.0 });
    let slide = (tick - seen).clamp(0.0, 1.0);
    let n = vals.len();
    vals.iter().enumerate().map(|(i, v)| (r.right() - ((n - 1 - i) as f32 - slide) * step, r.bottom() - v.clamp(0.0, 1.0) * r.h)).collect()
}

/// Adds points between samples so that slow curves have no steps. Never overshoots a sample.
pub fn smooth(p: &[(f32, f32)]) -> Vec<(f32, f32)> {
    const N: usize = 4;
    let n = p.len();
    if n < 3 {
        return p.to_vec();
    }
    let d: Vec<f32> = p.windows(2).map(|w| (w[1].1 - w[0].1) / (w[1].0 - w[0].0).max(1e-3)).collect();
    // Tangents of a monotone cubic: zero at peaks, harmonic mean elsewhere.
    let m: Vec<f32> = (0..n)
        .map(|i| match i {
            0 => d[0],
            i if i == n - 1 => d[n - 2],
            i if d[i - 1] * d[i] <= 0.0 => 0.0,
            i => 2.0 * d[i - 1] * d[i] / (d[i - 1] + d[i]),
        })
        .collect();
    let mut out = Vec::with_capacity(n * N);
    for i in 0..n - 1 {
        let (a, b, h) = (p[i], p[i + 1], p[i + 1].0 - p[i].0);
        for k in 0..N {
            let t = k as f32 / N as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * a.1 + (t3 - 2.0 * t2 + t) * h * m[i] + (3.0 * t2 - 2.0 * t3) * b.1 + (t3 - t2) * h * m[i + 1];
            out.push((a.0 + h * t, y));
        }
    }
    out.push(p[n - 1]);
    out
}

impl Pill for Cpu {
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        12.0 + 16.0 + 8.0 + ui.text_w(&format!("{:.0}%", s.sys.cpu * 100.0), VAL) + 7.0 + 30.0 + 13.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::System));
        }
        super::ram::hover(ui, r, q);
        let mut r = r.inset_xy(12.0, 0.0);
        let i = r.cut_left(16.0).center(16.0, 16.0);
        icon(ui, i);
        r.cut_left(8.0);
        r.cut_left(ui.rolling_text("value", r, &format!("{:.0}%", s.sys.cpu * 100.0), VAL) + 7.0);
        let g = r.left_center(30.0, 15.0);
        let h: Vec<f32> = s.sys.cpu_hist.iter().rev().take(SPARK + 1).rev().copied().collect();
        let accent = ui.theme.accent;
        let pts = trace(ui, "spark", g, &h, 30.0 / (SPARK - 1) as f32, s.sys.tick);
        ui.clip(g.inset_xy(-0.5, -2.0), 0.0, |ui| ui.polyline(&smooth(&pts), 1.5, accent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_keeps_samples_and_bounds() {
        let p = [(0.0, 1.0), (2.0, 5.0), (4.0, 5.0), (6.0, 0.0), (8.0, 9.0)];
        let s = smooth(&p);
        assert!(p.iter().all(|a| s.iter().any(|b| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4)));
        for w in p.windows(2) {
            let (lo, hi) = (w[0].1.min(w[1].1) - 1e-3, w[0].1.max(w[1].1) + 1e-3);
            assert!(s.iter().filter(|q| q.0 >= w[0].0 && q.0 <= w[1].0).all(|q| q.1 >= lo && q.1 <= hi));
        }
        assert_eq!(smooth(&p[..2]).len(), 2);
    }
}
