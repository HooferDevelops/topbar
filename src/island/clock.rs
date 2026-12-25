use super::{Compact, View};
use crate::bar::H;
use crate::gfx::T;
use crate::state::State;
use crate::ui::*;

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
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        24.0 + ui.text_w(&s.now.format("%-d %a").to_string(), DAY) + 8.0 + ui.text_w(&s.clock(s.now, true), TIME) + 24.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset_xy(24.0, 0.0);
        r.cut_left(ui.text(r, &s.now.format("%-d %a").to_string(), DAY) + 8.0);
        let t = s.clock(s.now, true);
        ui.rolling_text("t", r, &t, TIME);
    }
}

#[derive(Default)]
pub struct ClocksView;

impl View for ClocksView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (380.0, 240.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Clocks");
    }
}
