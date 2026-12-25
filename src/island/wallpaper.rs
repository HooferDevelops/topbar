use super::View;
use crate::gfx::{T, icons};
use crate::services::wallpaper::{CMD, Item, Picker, WallpaperCmd, same_file, seed};
use crate::state::State;
use crate::ui::*;
use std::path::PathBuf;

#[derive(Default)]
pub struct WallpaperView {
    /// Last range reported to the service.
    asked: (u32, usize, usize),
    sel: Option<usize>,
    /// The list still has to scroll to the current picture.
    reveal: bool,
    /// Where the current picture is in the list, for this list and path.
    current: Option<(u32, PathBuf, Option<usize>)>,
}

const COLS: usize = 4;
const TILE: (f32, f32) = (144.0, 81.0);
const GAP: f32 = 10.0;
/// Room for the marker around the current picture.
const EDGE: f32 = 4.0;
const ROW: f32 = TILE.1 + GAP;
const VIEW_H: f32 = ROW * 4.45;

fn content_h(n: usize) -> f32 {
    n.div_ceil(COLS) as f32 * ROW - GAP + EDGE * 2.0
}

fn choose(s: &mut State, it: &Item) {
    let w = &mut s.wallpaper;
    if it.broken || same_file(&it.path, &w.path) {
        return;
    }
    w.path = it.path.clone();
    if let Some(t) = &it.thumb {
        w.color = Some(seed(t));
        w.thumb = Some(t.clone());
    }
    CMD.send(WallpaperCmd::Set(it.path.clone()));
}

impl View for WallpaperView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let w = COLS as f32 * (TILE.0 + GAP) - GAP + super::PAD * 2.0;
        let h = match s.wallpaper.items.len() {
            0 if s.wallpaper.list > 0 => 130.0,
            0 => VIEW_H,
            n => content_h(n).min(VIEW_H),
        };
        (w, super::PAD * 2.0 + 42.0 + h - EDGE)
    }
    fn open(&mut self, _ui: &mut Ui, _s: &mut State) {
        *self = WallpaperView { reveal: true, ..Default::default() };
        CMD.send(WallpaperCmd::List);
    }
    fn close(&mut self, _s: &mut State) {
        CMD.send(WallpaperCmd::Release);
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        let mut h = super::header(ui, &mut r, "Wallpaper");
        if picker_button(ui, &mut h, "file", icons::PICTURE, "Choose file") || ui.key_with(b'O' as u16, true, false, false) {
            CMD.send(WallpaperCmd::Browse(Picker::File));
        }
        h.cut_right(8.0);
        let folder = &s.wallpaper.folder;
        let name = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy();
        if picker_button(ui, &mut h, "folder", icons::FOLDER, &name) {
            CMD.send(WallpaperCmd::Browse(Picker::Folder));
        }

        let n = s.wallpaper.items.len();
        if n == 0 {
            if s.wallpaper.list > 0 {
                ui.icon(r, icons::PICTURE, 30.0, white(0.22));
            }
            return;
        }
        let w = &s.wallpaper;
        if self.current.as_ref().is_none_or(|c| c.0 != w.list || c.1.as_os_str() != w.path.as_os_str()) {
            self.current = Some((w.list, w.path.clone(), w.items.iter().position(|i| same_file(&i.path, &w.path))));
        }
        let current = self.current.as_ref().and_then(|c| c.2);
        self.keys(ui, s, n, current);

        // The marker around a tile may reach past the padding.
        let view = rect(r.x - EDGE, r.y - EDGE, r.w + EDGE * 2.0, r.h + EDGE * 2.0 - 1.0);
        let mut range = (0, 0);
        let mut picked = None;
        let (list, sel) = (s.wallpaper.list, self.sel);
        let items = &s.wallpaper.items;
        ui.scroll("grid", view, content_h(n), |ui, c| {
            let row = |y: f32| ((y - c.y - EDGE) / ROW).max(0.0) as usize;
            range = (row(view.y) * COLS, ((row(view.bottom()) + 1) * COLS).min(n));
            for i in range.0..range.1 {
                let t = rect(c.x + EDGE + (i % COLS) as f32 * (TILE.0 + GAP), c.y + EDGE + (i / COLS) as f32 * ROW, TILE.0, TILE.1);
                if ui.scope((list, i), |ui| tile(ui, t, &items[i], current == Some(i), sel == Some(i))) {
                    picked = Some(i);
                }
            }
        });
        if let Some(i) = picked {
            self.sel = None;
            let it = s.wallpaper.items[i].clone();
            choose(s, &it);
        }
        if std::mem::take(&mut self.reveal) || self.asked.0 != list {
            ui.scroll_to("grid", view.h, (current.unwrap_or(0) / COLS) as f32 * ROW, ROW + EDGE);
            ui.repaint();
        }
        if self.asked != (list, range.0, range.1) {
            self.asked = (list, range.0, range.1);
            CMD.send(WallpaperCmd::Visible(list, range.0, range.1));
        }
    }
}

fn picker_button(ui: &mut Ui, h: &mut Rect, id: &str, icon: &str, name: &str) -> bool {
    let t = T::new(13.0).semibold();
    let w = (ui.text_w(name, t) + if name.is_empty() { 36.0 } else { 48.0 }).min(260.0).min(h.w);
    let w = ui.spring((id, "width"), w, Spring::SNAPPY);
    let b = h.cut_right(w).right_center(w, 28.0);
    let q = ui.interact(id, b);
    ui.fill(b, 14.0, ui.theme.card.mix(ui.theme.card_hover, q.hover_t).fade(1.0 - 0.25 * q.press_t));
    ui.icon(b.left_center(38.0, 28.0), icon, 13.0, white(0.6 + 0.35 * q.hover_t));
    ui.text(rect(b.x + 34.0, b.y, (b.w - 44.0).max(0.0), b.h), name, t);
    q.clicked
}

impl WallpaperView {
    fn keys(&mut self, ui: &mut Ui, s: &mut State, n: usize, current: Option<usize>) {
        let from = self.sel.or(current);
        let page = COLS * 4;
        let moves: [(u16, fn(usize, usize) -> usize, usize); 6] = [
            (vk::RIGHT, usize::saturating_add, 1),
            (vk::LEFT, usize::saturating_sub, 1),
            (vk::DOWN, usize::saturating_add, COLS),
            (vk::UP, usize::saturating_sub, COLS),
            (vk::PAGE_DOWN, usize::saturating_add, page),
            (vk::PAGE_UP, usize::saturating_sub, page),
        ];
        let mut to = None;
        for (k, f, d) in moves {
            if ui.key(k) {
                to = Some(from.map_or(0, |i| {
                    let j = f(i, d);
                    // Up and down keep the column at either end.
                    if d >= COLS && (j >= n || (j == 0 && i % COLS != 0 && i < d)) { if d == COLS { i } else { j.min(n - 1) } } else { j.min(n - 1) }
                }));
            }
        }
        if ui.key(vk::HOME) {
            to = Some(0);
        }
        if ui.key(vk::END) {
            to = Some(n - 1);
        }
        if let Some(i) = to {
            self.sel = Some(i);
            ui.scroll_to("grid", VIEW_H.min(content_h(n)), (i / COLS) as f32 * ROW, ROW + EDGE);
            ui.repaint();
        }
        if ui.key(vk::ENTER)
            && let Some(it) = self.sel.and_then(|i| s.wallpaper.items.get(i)).cloned()
        {
            choose(s, &it);
        }
    }
}

/// Returns true when clicked.
fn tile(ui: &mut Ui, r: Rect, it: &Item, current: bool, selected: bool) -> bool {
    let q = ui.interact("tile", r);
    let on = ui.spring_from("current", 0.0, current as u8 as f32, Spring::SNAPPY).clamp(0.0, 1.2);
    let sel = ui.toggle_t("sel", selected);
    let b = r.inset(1.5 * q.press_t);
    let seen = ui.spring_from("seen", 0.0, it.thumb.is_some() as u8 as f32, Spring { response: 0.35, damping: 1.0 }).clamp(0.0, 1.0);
    if seen < 1.0 {
        ui.fill(b, 10.0, ui.theme.card);
    }
    if let Some(i) = &it.thumb {
        ui.image(i, b, 10.0, seen);
    } else if it.broken {
        ui.icon(b, icons::PICTURE, 18.0, white(0.18));
        return false;
    }
    ui.fill(b, 10.0, white(0.13 * q.hover_t));
    if sel > 0.0 {
        ui.stroke(b.inset(-3.0), 13.0, 1.6, white(0.8 * sel));
    }
    if on > 0.01 {
        let (c, tick) = (ui.theme.accent, ui.theme.on_strong);
        ui.stroke(b.inset(-3.0 * on), 10.0 + 3.0 * on, 2.0, c.fade(on.min(1.0)));
        let d = 20.0 * on;
        let m = rect(b.right() - 6.0 - 10.0 - d * 0.5, b.bottom() - 6.0 - 10.0 - d * 0.5, d, d);
        ui.fill(m, d * 0.5, c.fade(on.min(1.0)));
        ui.icon(m, icons::CHECK, 11.0 * on.min(1.0), tick.fade(on.min(1.0)));
    }
    q.clicked
}
