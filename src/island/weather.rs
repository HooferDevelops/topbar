use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct WeatherView;

impl View for WeatherView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (440.0, 400.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Weather");
    }
}
