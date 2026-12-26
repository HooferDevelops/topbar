use super::{PAD, View, header};
use crate::gfx::{Layer, T, icons};
use crate::services::layouts::{self, CMD, LayoutCmd, Preset};
use crate::state::State;
use crate::ui::*;
use std::hash::Hash;

/// Switches a preset on, or off if it is already on.
pub fn choose(s: &mut State, p: Option<Preset>) {
    let p = p.filter(|p| s.layouts.active != Some(*p));
    s.layouts.active = p;
    CMD.send(LayoutCmd::Set(p));
}

/// Largest rect of this aspect ratio inside w*h.
pub fn fit(w: f32, h: f32, aspect: f32) -> (f32, f32) {
    if w / h > aspect { ((h * aspect).round(), h) } else { (w, (w / aspect).round()) }
}
/// Aspect ratio of the area windows are arranged in.
pub fn work_aspect(s: &State) -> f32 {
    let cfg = &s.cfg;
    let gap = layouts::GAP / cfg.scale;
    let inner = if cfg.show == crate::config::Show::Always && cfg.reserve_space { gap.max(8.0) } else { gap };
    let (dx, dy) = cfg.edge.axes(2.0 * gap, crate::bar::TOP + cfg.edge.thickness() + gap + inner);
    (s.screen.w - dx).max(1.0) / (s.screen.h - dy).max(1.0)
}

/// Draws window cells (fractions) inside a miniature screen. Cells slide when they change.
pub fn mini(ui: &mut Ui, id: impl Hash, r: Rect, cells: &[Rect], gap: f32, c: Color) {
    let id = ui.id(id);
    for (i, q) in cells.iter().enumerate() {
        let mut v = [q.x, q.y, q.w, q.h];
        for (k, v) in v.iter_mut().enumerate() {
            *v = ui.spring((id, i, k), *v, Spring::SNAPPY);
        }
        let a = ui.spring_from((id, i, "on"), 0.0, 1.0, Spring::QUICK).clamp(0.0, 1.0);
        let q = rect(r.x + v[0] * (r.w + gap), r.y + v[1] * (r.h + gap), v[2] * (r.w + gap) - gap, v[3] * (r.h + gap) - gap);
        ui.fill(q, (q.w.min(q.h) * 0.3).clamp(1.0, 3.0), c.fade(a));
    }
}
/// Icon-sized picture of a preset, about 24*16.
pub fn glyph(ui: &Ui, r: Rect, p: Preset, portrait: bool, c: Color) {
    let n = match p {
        Preset::Halves => 2,
        Preset::Grid | Preset::Columns => 4,
        _ => 3,
    };
    let (r, a) = if portrait { (r.center(15.0, 20.0), 0.5625) } else { (r.center(24.0, 16.0), 1.78) };
    for q in p.cells(n, a) {
        ui.fill(rect(r.x + q.x * (r.w + 1.5), r.y + q.y * (r.h + 1.5), q.w * (r.w + 1.5) - 1.5, q.h * (r.h + 1.5) - 1.5), 1.5, c);
    }
}

#[derive(Default)]
pub struct LayoutsView {
    name: String,
    /// Keyboard position: 0..6 presets, then saved arrangements.
    sel: Option<usize>,
    /// Arrangement whose delete button was pressed once, until when.
    armed: Option<(String, f64)>,
    /// Shrinking away before it is deleted.
    leaving: Option<String>,
    /// Arrangements that appeared while the panel is open.
    known: Vec<String>,
    asked: f64,
}

const W: f32 = 440.0;
const GAP: f32 = 8.0;
const ROW: f32 = 46.0;
const FIELD: f32 = 42.0;

/// Columns of tiles, tile size, miniature size.
fn tiles(s: &State, w: f32) -> (usize, (f32, f32), (f32, f32)) {
    let a = work_aspect(s);
    let n = if a > 2.6 { 2 } else { 3 };
    let tw = (w - GAP * (n - 1) as f32) / n as f32;
    let m = fit(tw - 24.0, if a < 1.0 { 84.0 } else { 62.0 }, a);
    (n, (tw, m.1 + 46.0), m)
}

/// Height of everything but the saved rows.
fn rest_h(s: &State) -> f32 {
    let (n, (_, h), _) = tiles(s, W - PAD * 2.0);
    PAD + 42.0 + (6 / n) as f32 * (h + GAP) + 6.0 + FIELD + PAD
}
/// Space for saved rows before the list scrolls: five, or fewer on a small screen.
fn list_max(s: &State) -> f32 {
    (s.screen.h - crate::bar::TOP - 12.0 - rest_h(s)).clamp(ROW + 6.0, 5.0 * (ROW + 6.0))
}

impl LayoutsView {
    fn restore(&mut self, s: &mut State, i: usize) {
        if let Some(n) = s.layouts.saved.get(i).cloned() {
            s.layouts.active = None;
            CMD.send(LayoutCmd::Restore(n));
        }
    }
    fn delete(&mut self, ui: &mut Ui, s: &State, i: usize) {
        let Some(n) = s.layouts.saved.get(i) else { return };
        if self.armed.take().is_some_and(|(a, until)| a == *n && s.time < until) {
            self.leaving = Some(n.clone());
        } else {
            self.armed = Some((n.clone(), s.time + 2.5));
            ui.repaint_after(2.5);
        }
    }
    fn save(&mut self, s: &mut State) {
        let name = std::mem::take(&mut self.name).trim().to_string();
        if name.is_empty() {
            return;
        }
        if s.demo && !s.layouts.saved.contains(&name) {
            let cells = s.layouts.active.unwrap_or(Preset::MainStack).cells(s.layouts.count.max(1), work_aspect(s));
            s.layouts.saved.push(name.clone());
            s.layouts.shapes.push(cells);
        }
        CMD.send(LayoutCmd::Save(name));
    }

    fn keys(&mut self, ui: &mut Ui, s: &mut State, cols: usize) {
        if ui.has_text_focus() {
            return;
        }
        let n = 6 + s.layouts.saved.len();
        for (k, dx, dy) in [(vk::LEFT, -1, 0), (vk::RIGHT, 1, 0), (vk::UP, 0, -1i32), (vk::DOWN, 0, 1i32)] {
            if ui.key(k) {
                let Some(i) = self.sel else {
                    self.sel = Some(s.layouts.active.and_then(|a| Preset::ALL.iter().position(|p| *p == a)).unwrap_or(0));
                    continue;
                };
                let step = if i < 6 { cols as i32 } else { 1 };
                let to = match i as i32 + dx + dy * step {
                    // From the first saved row back up into the tiles, and the other way.
                    t if i >= 6 && t < 6 => 6 - cols as i32,
                    t if i < 6 && t >= 6 && dy > 0 => 6,
                    t => t,
                };
                if (0..n as i32).contains(&to) {
                    self.sel = Some(to as usize);
                }
            }
        }
        if ui.key(vk::ENTER)
            && let Some(i) = self.sel
        {
            if i < 6 { choose(s, Some(Preset::ALL[i])) } else { self.restore(s, i - 6) }
        }
        if ui.key(vk::DELETE)
            && let Some(i) = self.sel.filter(|i| *i >= 6)
        {
            self.delete(ui, s, i - 6);
        }
        for c in std::mem::take(&mut ui.input.text).chars() {
            match c.to_digit(10) {
                Some(0) => choose(s, None),
                Some(d @ 1..=6) => choose(s, Some(Preset::ALL[d as usize - 1])),
                _ => {}
            }
        }
    }

    fn tile(&mut self, ui: &mut Ui, r: Rect, m: (f32, f32), i: usize, s: &mut State) {
        let p = Preset::ALL[i];
        let q = ui.interact(("tile", i), r);
        if q.clicked {
            self.sel = None;
            choose(s, Some(p));
        }
        let th = ui.theme;
        let on = ui.toggle_t(("on", i), s.layouts.active == Some(p));
        let sel = ui.toggle_t(("sel", i), self.sel == Some(i));
        ui.fill(r, 12.0, th.card.mix(th.card_hover, q.hover_t).mix(th.strong.alpha(0.16), on).fade(1.0 - 0.25 * q.press_t));
        ui.stroke(r, 12.0, 1.5, th.strong.fade(on).mix(white(0.5 * sel), if on > 0.5 { 0.0 } else { sel }));
        let screen = rect(r.cx() - m.0 * 0.5, r.y + 12.0, m.0, m.1);
        ui.fill(screen, 5.0, black(0.28));
        let cells = p.cells(s.layouts.count.max(2), work_aspect(s));
        mini(ui, ("cells", i), screen.inset(3.0), &cells, 2.0, white(0.24 + 0.14 * q.hover_t).mix(th.strong, on));
        ui.text(rect(r.x, screen.bottom() + 9.0, r.w, 16.0), p.name(), T::new(12.5).semibold().color(white(0.62 + 0.33 * on.max(q.hover_t))).center());
    }

    fn row(&mut self, ui: &mut Ui, r: Rect, i: usize, s: &mut State) {
        let name = s.layouts.saved[i].clone();
        let th = ui.theme;
        let q = ui.interact(("row", &name), r);
        let over = ui.enabled() && ui.input.mouse.is_some_and(|(x, y)| r.contains(x, y));
        let h = ui.toggle_t(("over", &name), over || self.sel == Some(6 + i));
        ui.fill(r, 10.0, th.card.mix(th.card_hover, h).fade(1.0 - 0.25 * q.press_t));
        let a = work_aspect(s);
        let m = fit(52.0, 28.0, a);
        let screen = r.left_center(68.0, r.h).center(m.0, m.1);
        ui.fill(screen, 3.0, black(0.28));
        let inner = screen.inset(1.5);
        for c in s.layouts.shapes.get(i).into_iter().flatten() {
            let c = rect(inner.x + c.x * inner.w, inner.y + c.y * inner.h, c.w * inner.w, c.h * inner.h).intersect(&inner);
            ui.fill(c.inset(0.5), 1.5, white(0.30 + 0.12 * h));
        }
        ui.text(rect(r.x + 70.0, r.y, r.w - 118.0, r.h), &name, T::new(14.0).semibold());
        let armed = self.armed.as_ref().is_some_and(|(n, until)| *n == name && s.time < *until);
        let red = ui.toggle_t(("armed", &name), armed);
        let b = r.right_center(r.h, r.h).center(30.0, 30.0);
        ui.circle(b.cx(), b.cy(), 15.0, th.bad.alpha(0.22 * red));
        let del = ui.icon_button(("delete", &name), b, icons::TRASH, 13.0, white(0.6 * h.max(red)).mix(th.bad, red));
        if del.clicked {
            self.delete(ui, s, i);
        } else if q.clicked {
            self.sel = None;
            self.restore(s, i);
        }
        if self.armed.is_some() && !over && self.sel != Some(6 + i) && armed {
            self.armed = None;
        }
    }
}

impl View for LayoutsView {
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        *self = LayoutsView { known: s.layouts.saved.clone(), asked: s.time, ..Default::default() };
        CMD.send(LayoutCmd::Count);
    }
    fn close(&mut self, s: &mut State) {
        if let Some(n) = self.leaving.take() {
            forget(s, &n);
        }
    }
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let rows = s.layouts.saved.iter().filter(|n| self.leaving.as_ref() != Some(n)).count() as f32;
        (W, rest_h(s) + (rows * (ROW + 6.0)).min(list_max(s)))
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        // Windows come and go while nothing is arranged, too.
        if s.time - self.asked > 2.0 {
            self.asked = s.time;
            CMD.send(LayoutCmd::Count);
        }
        ui.repaint_after(2.1);

        let mut r = r.inset(PAD);
        let right = header(ui, &mut r, "Layouts");
        let (n, (tw, th_), m) = tiles(s, r.w);
        self.keys(ui, s, n);

        let th = ui.theme;
        let b = right.right_center(52.0, 28.0);
        let q = ui.interact("off", b);
        let on = ui.toggle_t("is-off", s.layouts.active.is_none());
        ui.fill(b, 14.0, th.card.mix(th.card_hover, q.hover_t).mix(th.strong, on).fade(1.0 - 0.2 * q.press_t));
        ui.text(b, "Off", T::new(13.0).semibold().color(th.text.mix(th.on_strong, on)).center());
        if q.clicked && s.layouts.active.is_some() {
            choose(s, None);
        }

        for i in 0..6 {
            let at = rect(r.x + (i % n) as f32 * (tw + GAP), r.y + (i / n) as f32 * (th_ + GAP), tw, th_);
            self.tile(ui, at, m, i, s);
        }
        r.cut_top((6 / n) as f32 * (th_ + GAP) + 6.0);

        // Each row takes the space its own spring gives it.
        let names = s.layouts.saved.clone();
        let mut shown = vec![];
        for name in &names {
            let from = if self.known.contains(name) { 1.0 } else { 0.0 };
            let k = ui.spring_from(("row-on", name), from, if self.leaving.as_ref() == Some(name) { 0.0 } else { 1.0 }, Spring::SNAPPY);
            if k > 0.98 && from == 0.0 {
                self.known.push(name.clone());
            }
            shown.push(k);
        }
        let total: f32 = shown.iter().map(|k| k.max(0.0) * (ROW + 6.0)).sum();
        // `r` is as tall as the panel will be, which is too short while rows are leaving.
        let list = Rect { h: total.min(list_max(s)), ..r };
        let sel = self.sel.filter(|i| *i >= 6).map(|i| (i - 6) as f32 * (ROW + 6.0));
        if ui.input.wheel == 0.0
            && let Some(y) = sel
        {
            ui.scroll_to("saved", list.h, y, ROW + 6.0);
        }
        ui.scroll("saved", list, total, |ui, c| {
            let mut y = c.y;
            for (i, k) in shown.iter().enumerate() {
                let k = k.clamp(0.0, 1.0);
                let at = rect(c.x, y - (1.0 - k) * 10.0, c.w, ROW);
                ui.layer(Layer { opacity: k, blur: (1.0 - k) * 5.0, ..Default::default() }, |ui| self.row(ui, at, i, s));
                y += shown[i].max(0.0) * (ROW + 6.0);
            }
        });
        if let Some(n) = self.leaving.clone()
            && names.iter().position(|x| *x == n).is_none_or(|i| shown[i] < 0.03)
        {
            self.leaving = None;
            forget(s, &n);
            self.sel = self.sel.map(|i| i.min(5 + names.len() - 1));
        }

        let mut f = rect(r.x, list.bottom(), r.w, FIELD);
        ui.fill(f, 10.0, th.card);
        ui.icon(f.cut_left(40.0), icons::ADD, 12.0, white(0.5));
        let ready = !self.name.trim().is_empty();
        let t = ui.toggle_t("ready", ready);
        let go = f.cut_right(42.0).center(30.0, 30.0);
        let e = ui.text_edit("name", f, &mut self.name, EditOpts { hint: "Save as", style: T::new(14.0).medium(), ..Default::default() });
        ui.circle(go.cx(), go.cy(), 15.0 * (0.8 + 0.2 * t), th.strong.fade(t));
        ui.icon(go, icons::CHECK, 12.0, th.on_strong.fade(t));
        if ready && (e.submitted || ui.interact("save", go).clicked) {
            self.save(s);
            ui.repaint();
        }
    }
}

/// Removes a saved arrangement here and on disk.
fn forget(s: &mut State, name: &str) {
    if let Some(i) = s.layouts.saved.iter().position(|n| n == name) {
        s.layouts.saved.remove(i);
        if i < s.layouts.shapes.len() {
            s.layouts.shapes.remove(i);
        }
    }
    CMD.send(LayoutCmd::Delete(name.into()));
}
