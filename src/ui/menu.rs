//! Context menu for use as a popover: `ui.cmd(Cmd::Popover(anchor, Menu::new(items)))`.
use super::*;
use crate::gfx::{Image, T};
use crate::state::State;

pub struct Item {
    pub label: String,
    pub glyph: &'static str,
    pub icon: Option<Image>,
    pub danger: bool,
    pub checked: bool,
    run: Option<Box<dyn FnMut(&mut Ui, &mut State)>>,
}

impl Item {
    pub fn new(glyph: &'static str, label: impl Into<String>, run: impl FnMut(&mut Ui, &mut State) + 'static) -> Item {
        Item { label: label.into(), glyph, icon: None, danger: false, checked: false, run: Some(Box::new(run)) }
    }
    pub fn separator() -> Item {
        Item { label: String::new(), glyph: "", icon: None, danger: false, checked: false, run: None }
    }
    pub fn danger(self) -> Item {
        Item { danger: true, ..self }
    }
    pub fn checked(self, checked: bool) -> Item {
        Item { checked, ..self }
    }
    pub fn icon(self, icon: Option<Image>) -> Item {
        Item { icon, ..self }
    }
}

pub struct Menu {
    items: Vec<Item>,
    sel: Option<usize>,
}

const ROW: f32 = 32.0;
const SEP: f32 = 9.0;
const LABEL: T = T::new(13.0).medium();

impl Menu {
    pub fn new(items: Vec<Item>) -> Box<Menu> {
        Box::new(Menu { items, sel: None })
    }
}

impl View for Menu {
    fn size(&mut self, ui: &mut Ui, _s: &State) -> (f32, f32) {
        let w = self.items.iter().map(|i| ui.text_w(&i.label, LABEL)).fold(0.0, f32::max);
        let h: f32 = self.items.iter().map(|i| if i.run.is_some() { ROW } else { SEP }).sum();
        ((w + 64.0).clamp(150.0, 340.0), h + 12.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let n = self.items.len();
        for (k, d) in [(vk::DOWN, 1), (vk::UP, n - 1)] {
            if ui.key(k) {
                let mut i = self.sel.map_or(if d == 1 { 0 } else { n - 1 }, |i| (i + d) % n);
                while self.items[i].run.is_none() {
                    i = (i + d) % n;
                }
                self.sel = Some(i);
            }
        }
        let enter = ui.key(vk::ENTER);
        let mut r = r.inset(6.0);
        for (i, it) in self.items.iter_mut().enumerate() {
            let Some(run) = &mut it.run else {
                let l = r.cut_top(SEP);
                ui.fill(rect(l.x + 8.0, l.cy() - 0.5, l.w - 16.0, 1.0), 0.0, white(0.09));
                continue;
            };
            let row = r.cut_top(ROW);
            let q = ui.interact(("item", i), row);
            if q.hovered {
                self.sel = Some(i);
            }
            let on = self.sel == Some(i);
            let t = ui.toggle_t(("on", i), on);
            let c = if it.danger { ui.theme.bad } else { ui.theme.text };
            ui.fill(row, 10.0, white(0.10 * t));
            let g = row.left_center(34.0, 34.0);
            if let Some(img) = &it.icon {
                ui.image_fit(img, g.center(16.0, 16.0), 1.0);
            } else {
                ui.icon(g, if it.checked { crate::gfx::icons::CHECK } else { it.glyph }, 13.0, c.fade(0.8));
            }
            ui.text(rect(row.x + 36.0, row.y, row.w - 44.0, row.h), &it.label, LABEL.color(c));
            if q.clicked || (enter && on) {
                ui.cmd(Cmd::ClosePopover);
                run(ui, s);
                ui.repaint();
            }
        }
    }
}
