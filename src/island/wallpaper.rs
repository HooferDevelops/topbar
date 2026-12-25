use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct WallpaperView;

impl View for WallpaperView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (560.0, 360.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Wallpaper");
    }
}
