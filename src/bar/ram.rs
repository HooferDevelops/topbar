use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

pub struct Ram;

const VAL: T = T::new(15.0).semibold().tabular();
const SUB: T = T::new(14.0).medium().dim().tabular();
/// Memory-chip glyph, 20×20.
const ICON: &str = "M3.5 3h13A1.5 1.5 0 0 1 18 4.5V7a1 1 0 0 0 0 2v4.5a1.5 1.5 0 0 1-1.5 1.5H15v1.6a.8.8 0 0 1-1.6 0V15h-1.2v1.6a.8.8 0 0 1-1.6 0V15H9.4v1.6a.8.8 0 0 1-1.6 0V15H6.6v1.6a.8.8 0 0 1-1.6 0V15H3.5A1.5 1.5 0 0 1 2 13.500V9a1 1 0 0 0 0-2V4.500A1.500 1.500 0 0 1 3.500 3z";

fn label(s: &State) -> (String, String) {
    (format!("{:.0}%", s.sys.ram * 100.0), format!("{:.1} GB", s.sys.ram_used_gb))
}

impl Pill for Ram {
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let (a, b) = label(s);
        12.0 + 16.0 + 8.0 + ui.text_w(&a, VAL) + 7.0 + ui.text_w(&b, SUB) + 7.0 + 34.0 + 12.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if ui.interact("open", r).clicked {
            ui.cmd(Cmd::Toggle(Panel::System));
        }
        let (a, b) = label(s);
        let mut r = r.inset_xy(12.0, 0.0);
        let i = r.cut_left(16.0).center(16.0, 16.0);
        ui.svg(ICON, 20.0, i, hex(0xA78BFA));
        ui.fill(rect(i.x + 4.4, i.y + 4.6, 2.0, 4.6), 0.6, black(0.45));
        ui.fill(rect(i.x + 7.2, i.y + 4.6, 2.0, 4.6), 0.6, black(0.45));
        ui.fill(rect(i.x + 10.0, i.y + 4.6, 2.0, 4.6), 0.6, black(0.45));
        r.cut_left(8.0);
        r.cut_left(ui.text(r, &a, VAL) + 7.0);
        ui.text(r, &b, SUB);
        let v = ui.spring("v", s.sys.ram, Spring::SMOOTH);
        let accent = ui.theme.accent;
        ui.progress(r.right_center(34.0, 5.5), v, accent);
    }
}
