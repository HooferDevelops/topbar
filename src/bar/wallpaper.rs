use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

pub struct WallpaperPill;

const T1: T = T::new(15.0).semibold().tabular();

impl Pill for WallpaperPill {
    fn width(&mut self, ui: &mut Ui, _s: &State) -> f32 {
        24.0 + ui.text_w("wallpaper", T1)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        if ui.interact("open", r).clicked {
            ui.cmd(Cmd::Toggle(Panel::Wallpaper));
        }
        ui.text(r, "wallpaper", T1.center());
    }
}
