use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct AiView;

impl View for AiView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (400.0, 240.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "AI usage");
    }
}
