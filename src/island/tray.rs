use super::{PAD, View};
use crate::bar::tray::{Icons, drag, ghost, under};
use crate::gfx::T;
use crate::services::tray::{CMD, Click, TrayCmd, TrayIcon};
use crate::state::State;
use crate::ui::*;

const CELL: f32 = 46.0;
const ICON: f32 = 20.0;
/// Rows before the grid scrolls.
const ROWS: usize = 7;
/// The grid is a little wider than the header, so that its icons line up with it.
const OUT: f32 = 8.0;

/// The icons that are not in the pill.
#[derive(Default)]
pub struct TrayView {
    icons: Icons,
    sel: Option<usize>,
}

fn rest(s: &State) -> Vec<TrayIcon> {
    s.tray.split().1.into_iter().cloned().collect()
}
fn cols(n: usize) -> usize {
    n.clamp(4, 6)
}

impl View for TrayView {
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        self.icons.reset();
        self.sel = None;
        s.tray.open = true;
    }
    fn close(&mut self, s: &mut State) {
        s.tray.open = false;
        s.tray.drag.take_if(|d| !d.from_pill);
    }
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let n = s.tray.split().1.len();
        let rows = n.div_ceil(cols(n)).clamp(1, ROWS);
        ((PAD - OUT) * 2.0 + cols(n) as f32 * CELL, PAD + 42.0 + rows as f32 * CELL + PAD - OUT)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut top = r.inset(PAD);
        super::header(ui, &mut top, "Tray");
        let grid = rect(r.x + PAD - OUT, top.y, r.w - (PAD - OUT) * 2.0, r.bottom() - (PAD - OUT) - top.y);
        let list = rest(s);
        let n = list.len();
        let c = cols(n);

        if n > 0 {
            for (key, d) in [(vk::LEFT, -1), (vk::RIGHT, 1), (vk::UP, -(c as i32)), (vk::DOWN, c as i32)] {
                if ui.key(key) {
                    let i = self.sel.map_or(0, |i| i as i32 + d);
                    if (0..n as i32).contains(&i) {
                        self.sel = Some(i as usize);
                        ui.scroll_to("grid", grid.h, (i as usize / c) as f32 * CELL, CELL);
                    }
                }
            }
        }
        if ui.input.pressed.contains(&true) {
            self.sel = None;
        }
        self.sel = self.sel.filter(|i| *i < n);
        let empty = ui.toggle_t("empty", n == 0);
        let faint = ui.theme.faint.fade(empty);
        ui.text(grid.offset(0.0, -6.0), "Empty", T::new(13.0).medium().color(faint).center());

        let place = |i: usize| ((i % c) as f32 * CELL + CELL * 0.5, (i / c) as f32 * CELL + CELL * 0.5);
        let sel = self.sel.map(|i| list[i].key);
        let want: Vec<_> = list.into_iter().enumerate().map(|(i, t)| (t, place(i))).collect();
        let rows = n.div_ceil(c);
        if rows > ROWS {
            ui.scroll("grid", grid, rows as f32 * CELL, |ui, r| self.icons.show(ui, s, r, &want, (CELL, CELL), ICON, sel, false));
        } else {
            self.icons.show(ui, s, grid, &want, (CELL, CELL), ICON, sel, false);
        }

        if let (Some(key), Some(i)) = (sel, self.sel) {
            let (x, y) = place(i);
            let at = under(s, rect(grid.x + x, grid.y + y, 0.0, 0.0).center(ICON, ICON));
            if ui.key(vk::ENTER) {
                CMD.send(TrayCmd::Click(key, Click::Left, at));
            }
            if ui.key(vk::MENU) {
                CMD.send(TrayCmd::Click(key, Click::Right, at));
            }
        }
        ghost(ui, s);
        drag(ui, s, false);
    }
}
