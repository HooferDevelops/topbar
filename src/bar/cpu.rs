use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

pub struct Cpu;

const T1: T = T::new(15.0).semibold().tabular();

impl Pill for Cpu {
    fn width(&mut self, ui: &mut Ui, _s: &State) -> f32 {
        24.0 + ui.text_w("cpu", T1)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        if ui.interact("open", r).clicked {
            ui.cmd(Cmd::Toggle(Panel::System));
        }
        ui.text(r, "cpu", T1.center());
    }
}
