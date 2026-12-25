use super::Pill;
use crate::gfx::{T, icons};
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

pub struct Ram;

const VAL: T = T::new(15.0).semibold().tabular();
const SUB: T = T::new(14.0).medium().dim().tabular();

/// Hover and press feedback behind a whole pill.
pub fn hover(ui: &Ui, r: Rect, q: Response) {
    ui.fill(r, r.h * 0.5, white(0.07 * q.hover_t + 0.05 * q.press_t));
}

fn label(s: &State) -> (String, String) {
    (format!("{:.0}%", s.sys.ram * 100.0), format!("{:.1} GB", s.sys.ram_used_gb))
}

impl Pill for Ram {
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let (a, b) = label(s);
        12.0 + 16.0 + 8.0 + ui.text_w(&a, VAL) + 7.0 + ui.text_w(&b, SUB) + 7.0 + 34.0 + 12.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::System));
        }
        hover(ui, r, q);
        let (a, b) = label(s);
        let mut r = r.inset_xy(12.0, 0.0);
        let i = r.cut_left(16.0).center(16.0, 16.0);
        ui.symbol(i, icons::RAM, 16.0, 1.0);
        r.cut_left(8.0);
        r.cut_left(ui.rolling_text("value", r, &a, VAL) + 7.0);
        ui.rolling_text("used", r, &b, SUB);
        let v = ui.spring("v", s.sys.ram, Spring::SMOOTH);
        let accent = ui.theme.accent;
        ui.progress(r.right_center(34.0, 5.5), v, accent);
    }
}
