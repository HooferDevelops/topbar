use super::Pill;
use crate::gfx::{T, icons};
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

pub struct Ram;

const VAL: T = T::new(15.0).semibold().tabular();
const SUB: T = T::new(14.0).medium().dim().tabular();
pub(super) const COMPACT: f32 = 72.0;

/// Hover and press feedback behind a whole pill.
pub fn hover(ui: &Ui, r: Rect, q: Response) {
    ui.fill(r, super::radius(r), white(0.07 * q.hover_t + 0.05 * q.press_t));
}

/// Centre an icon and a rolling value as a pair. Returns the icon slot.
pub(super) fn inline(ui: &mut Ui, r: Rect, id: &str, value: &str, icon: f32) -> Rect {
    let (gap, size) = if r.w <= super::SIDE_W { (3.0, 11.5) } else { (5.0, 14.0) };
    let t = T::new(size).semibold().tabular().center();
    let w = ui.rolling_text(id, r.offset((icon + gap) * 0.5, 0.0), value, t);
    let w = ui.spring((id, "width"), w, Spring::QUICK);
    r.center(icon, icon).offset(-(w + gap) * 0.5, 0.0)
}

pub(super) fn compact(ui: &mut Ui, r: Rect, glyph: &str, usage: f32) {
    let value = format!("{:.0}%", usage * 100.0);
    if r.h <= super::H {
        let i = inline(ui, r, "value", &value, if r.w <= super::SIDE_W { 12.0 } else { 15.0 });
        ui.symbol(i, glyph, i.w, 1.0);
    } else {
        ui.symbol(r.center(16.0, 16.0).offset(0.0, -9.0), glyph, 16.0, 1.0);
        ui.rolling_text("value", r.center(r.w, 16.0).offset(0.0, 9.0), &value, T::new(13.0).semibold().center());
    }
}

fn label(s: &State) -> (String, String) {
    (format!("{:.0}%", s.sys.ram * 100.0), format!("{:.1} GB", s.sys.ram_used_gb))
}

impl Pill for Ram {
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        if s.cfg.edge.vertical() {
            return super::SIDE_W;
        }
        let (a, b) = label(s);
        12.0 + 16.0 + 8.0 + ui.text_w(&a, VAL) + 7.0 + ui.text_w(&b, SUB) + 7.0 + 34.0 + 12.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::System));
        }
        hover(ui, r, q);
        if r.w <= COMPACT {
            return compact(ui, r, icons::RAM, s.sys.ram);
        }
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
