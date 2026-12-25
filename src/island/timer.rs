use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct TimerView;

impl View for TimerView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (400.0, 300.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Timer");
    }
}

pub struct Ringing;

impl super::Compact for Ringing {
    fn active(&self, s: &State) -> bool {
        s.timers.items.iter().any(|t| t.ringing)
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        270.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        ui.text(r, "Ringing", crate::gfx::T::new(15.0).semibold().center());
    }
}

pub struct TimerCompact;

impl super::Compact for TimerCompact {
    fn active(&self, s: &State) -> bool {
        !s.timers.items.is_empty()
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        270.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        ui.text(r, "TimerCompact", crate::gfx::T::new(15.0).semibold().center());
    }
}
