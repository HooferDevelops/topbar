use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct FocusView;

impl View for FocusView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (400.0, 300.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Focus");
    }
}

pub struct FocusCompact;

impl super::Compact for FocusCompact {
    fn active(&self, s: &State) -> bool {
        s.focus.session.is_some()
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        270.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        ui.text(r, "FocusCompact", crate::gfx::T::new(15.0).semibold().center());
    }
}
