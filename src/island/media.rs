use super::{Compact, Glow, View};
use crate::gfx::{T, icons};
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct MediaCompact;

const TITLE: T = T::new(15.0).bold();

/// Five level bars, 18 px wide.
pub fn bars(ui: &mut Ui, r: Rect, s: &State, c: Color) {
    let n = s.media.bands.len();
    for i in 0..n {
        let v = if s.media.playing { s.media.bands[i] } else { 0.0 };
        let v = if s.demo && s.media.playing { 0.35 + 0.6 * ((ui.time * (5.0 + i as f64 * 1.3) + i as f64 * 1.9).sin() * 0.5 + 0.5) as f32 } else { v };
        let v = ui.spring(("bar", i), v, Spring { response: 0.12, damping: 1.0 }).clamp(0.0, 1.0);
        let h = 2.5 + v * (r.h - 2.5);
        ui.fill(rect(r.x + i as f32 * 4.0, r.cy() - h * 0.5, 2.5, h), 1.25, c);
    }
    if s.media.playing {
        ui.repaint_after(1.0 / 30.0);
    }
}

impl Compact for MediaCompact {
    fn active(&self, s: &State) -> bool {
        s.media.active && s.media.playing
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        346.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut q = r.inset_xy(8.0, 0.0);
        let a = q.cut_left(28.0).center(28.0, 28.0);
        if let Some(art) = &s.media.art {
            ui.image(art, a, 8.0, 1.0);
        } else {
            ui.fill(a, 8.0, ui.theme.track);
            ui.icon(a, icons::MUSIC, 13.0, white(0.7));
        }
        q.cut_left(10.0);
        let c = s.media.art_color.unwrap_or(ui.theme.accent);
        let (_, ch, h) = c.to_oklch();
        let b = q.cut_right(30.0).left_center(18.0, 15.0);
        bars(ui, b, s, Color::from_oklch(0.68, ch.clamp(0.05, 0.13), h));
        ui.text(q, &s.media.title, TITLE);
    }
    fn badge(&mut self, ui: &mut Ui, r: Rect, s: &State) -> bool {
        let c = s.media.art_color.unwrap_or(ui.theme.strong);
        let (_, ch, h) = c.to_oklch();
        ui.circle(r.cx(), r.cy(), 12.0, Color::from_oklch(0.34, ch.min(0.12), h));
        ui.icon(r, icons::MUSIC, 11.0, Color::from_oklch(0.78, ch.min(0.12), h));
        true
    }
}

#[derive(Default)]
pub struct MediaView;

impl View for MediaView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (440.0, 200.0)
    }
    fn glow(&self, s: &State) -> Option<Glow> {
        s.media.art_color.map(|c| (c.alpha(0.35), (0.9, 0.4), 320.0))
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Media");
    }
}
