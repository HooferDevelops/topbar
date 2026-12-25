use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct QuickView;

impl View for QuickView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (400.0, 460.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Quick settings");
    }
}

pub struct OsdCompact;

impl super::Compact for OsdCompact {
    fn active(&self, s: &State) -> bool {
        s.osd.as_ref().is_some_and(|o| s.time < o.until)
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        270.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        ui.text(r, "OsdCompact", crate::gfx::T::new(15.0).semibold().center());
    }
}
