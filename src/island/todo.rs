use super::View;
use super::calendar::{DatePicker, meaning_chip, tick};
use crate::gfx::{Layer, T, icons};
use crate::services::calendar::{day_label, quick, style};
use crate::services::todo::Todo;
use crate::state::State;
use crate::ui::*;
use std::collections::HashMap;

const TEXT: T = T::new(14.5).medium();
const DUE: T = T::new(12.5).semibold();
const ROW: f32 = 40.0;
const GAP: f32 = 6.0;
const ADD: f32 = 40.0;
/// How long a finished item stays put before it sinks.
const SETTLE: f64 = 0.75;

/// Round check box that fills, ticks and sends out a ring when switched on.
pub(super) fn check(ui: &mut Ui, id: impl std::hash::Hash, r: Rect, on: bool) -> bool {
    let id = ui.id(id);
    let q = ui.interact(id, rect(r.x - 9.0, r.y - 9.0, r.w + 18.0, r.h + 18.0));
    let fill = ui.spring((id, "fill"), on as u8 as f32, if on { Spring { response: 0.36, damping: 0.58 } } else { Spring::QUICK }).max(0.0);
    let line = ui.spring((id, "tick"), on as u8 as f32, Spring { response: 0.42, damping: 1.0 }).clamp(0.0, 1.0);
    let ring = ui.spring((id, "ring"), on as u8 as f32, Spring { response: if on { 0.80 } else { 0.10 }, damping: 1.0 }).clamp(0.0, 1.0);
    let th = ui.theme;
    let (cx, cy, rad) = (r.cx(), r.cy(), r.w * 0.5);
    ui.circle_stroke(cx, cy, rad - 0.8 - 0.6 * q.press_t, 1.6, white(0.34 + 0.36 * q.hover_t));
    ui.circle(cx, cy, rad * 0.5 * q.hover_t * (1.0 - line), white(0.12));
    ui.circle(cx, cy, rad * fill, th.strong);
    tick(ui, cx, cy, rad / 9.0, line, 1.8, th.on_strong);
    if on && ring > 0.0 && ring < 0.99 {
        let k = 1.0 - ring;
        ui.circle_stroke(cx, cy, rad + 9.0 * ring, 2.2 * k, th.strong.alpha(0.8 * k));
        for i in 0..6 {
            let a = i as f32 / 6.0 * std::f32::consts::TAU + 0.5;
            let d = rad + 4.0 + 9.0 * ring;
            ui.circle(cx + a.cos() * d, cy + a.sin() * d, 1.5 * k, th.accent.alpha(k));
        }
    }
    q.clicked
}

/// Text that a line runs through, left to right, as it is done.
pub(super) fn struck(ui: &mut Ui, r: Rect, text: &str, done: bool, st: T) {
    let t = ui.spring("struck", done as u8 as f32, Spring { response: 0.45, damping: 1.0 }).clamp(0.0, 1.0);
    let off = T { color: white(0.36), strike: true, ..st };
    if t <= 0.0 {
        ui.text(r, text, st);
    } else if t >= 1.0 {
        ui.text(r, text, off);
    } else {
        let w = ui.measure(text, st, r.w).0;
        let x = r.x - 1.0 + (w + 2.0) * t;
        let part = |a: f32, b: f32| Layer { clip: Some((rect(a, r.y - 4.0, (b - a).max(0.1), r.h + 8.0), 0.0)), ..Default::default() };
        ui.layer(part(r.x - 2.0, x), |ui| ui.text(r, text, off));
        ui.layer(part(x, r.right() + 2.0), |ui| ui.text(r, text, st));
    }
}

struct Drag {
    id: u64,
    /// Pointer position inside the row.
    grab: f32,
}

#[derive(Default)]
pub struct TodoView {
    draft: String,
    edit: Option<(u64, String)>,
    drag: Option<Drag>,
    /// The current press was a drag, so its release is no click.
    dragged: bool,
    /// Items checked off recently, and until when they keep their place.
    settling: HashMap<u64, f64>,
    /// Removed items fading out: text, place in the list, when.
    leaving: Vec<(Todo, Rect, f64)>,
    keys: Option<u64>,
    /// Row heights from the last layout.
    heights: HashMap<u64, f32>,
    w: f32,
    /// How far the list is scrolled.
    scroll: f32,
}

impl TodoView {
    fn sunk(&self, s: &State, t: &Todo) -> bool {
        t.done && self.settling.get(&t.id).is_none_or(|u| *u <= s.time)
    }
    fn order(&self, s: &State) -> Vec<Todo> {
        let (mut a, b): (Vec<_>, Vec<_>) = s.todos.items.iter().cloned().partition(|t| !self.sunk(s, t));
        a.extend(b);
        a
    }
    /// Width of the due date and the buttons at the right end.
    fn side(ui: &mut Ui, s: &State, t: &Todo) -> f32 {
        t.due.map_or(26.0, |d| ui.text_w(&day_label(d, s.now.date_naive()), DUE) + 14.0) + 30.0
    }
    fn height(ui: &mut Ui, s: &State, t: &Todo, w: f32) -> f32 {
        let w = w - 42.0 - Self::side(ui, s, t);
        (ui.measure(&t.text, TEXT.wrap(4), w).1 + 21.0).max(ROW).round()
    }
    /// Top of every row, and the height of the list.
    fn places(&self, s: &State, list: &[Todo]) -> (Vec<f32>, f32) {
        let mut y = 0.0;
        let mut out = vec![];
        let mut last: Option<bool> = None;
        for t in list {
            let sunk = self.sunk(s, t);
            if last == Some(false) && sunk {
                y += 8.0;
            }
            last = Some(sunk);
            out.push(y);
            y += self.heights.get(&t.id).copied().unwrap_or(ROW) + if sunk { 0.0 } else { GAP };
        }
        (out, (y - if last == Some(false) { GAP } else { 0.0 }).max(0.0))
    }
    fn toggle(&mut self, s: &mut State, id: u64) {
        s.todos.toggle(id);
        if s.todos.items.iter().any(|t| t.id == id && t.done) {
            self.settling.insert(id, s.time + SETTLE);
        } else {
            self.settling.remove(&id);
        }
    }
    fn finish_edit(&mut self, s: &mut State) {
        if let Some((id, text)) = self.edit.take() {
            let text = text.trim().to_string();
            if !text.is_empty() && s.todos.items.iter().any(|t| t.id == id && t.text != text) {
                s.todos.edit(id, |t| t.text = text);
            }
        }
    }
    fn remove(&mut self, s: &mut State, id: u64, at: Rect) {
        if let Some(t) = s.todos.items.iter().find(|t| t.id == id) {
            self.leaving.push((t.clone(), at, s.time));
        }
        s.todos.remove(id);
        self.settling.remove(&id);
    }

    fn row(&mut self, ui: &mut Ui, b: Rect, at: Rect, s: &mut State, t: &Todo) {
        let th = ui.theme;
        let (id, sunk) = (t.id, self.sunk(s, t));
        let held = self.drag.as_ref().is_some_and(|d| d.id == id);
        let editing = self.edit.as_ref().is_some_and(|e| e.0 == id);
        let q = ui.interact("row", b);
        let over = ui.input.mouse.is_some_and(|(x, y)| b.contains(x, y)) && ui.enabled() && self.drag.is_none();
        let hov = ui.toggle_t("over", over || self.keys == Some(id));
        let up = ui.toggle_t("up", held);
        let bg = ui.toggle_t("bg", !sunk);
        if up > 0.0 {
            ui.fill(rect(b.x - 1.0, b.y + 3.0, b.w + 2.0, b.h + 2.0), 12.0, black(0.35 * up));
            ui.fill(b, 10.0, th.panel_top.mix(white(1.0), 0.09).alpha(up));
        }
        ui.fill(b, 10.0, th.card.fade(bg).mix(th.card_hover, hov * (1.0 - up)));
        let focus = ui.toggle_t("focus", editing);
        ui.stroke(b, 10.0, 1.0, th.accent.alpha(0.45 * focus));

        let mut c = b;
        let box_ = c.cut_left(42.0);
        let mid = box_.y + ROW * 0.5;
        if check(ui, "check", rect(box_.x + 12.0, mid - 9.0, 18.0, 18.0), t.done) {
            self.finish_edit(s);
            self.toggle(s, id);
        }
        let mut side = c.cut_right(Self::side(ui, s, t));
        side.h = ROW;
        let x = side.cut_right(30.0);
        let k = hov * (1.0 - up);
        if k > 0.0 {
            let off = !over;
            if off {
                ui.set_disabled(true);
            }
            let hit =
                ui.layer(Layer { opacity: k, ..Default::default() }, |ui| ui.icon_button("remove", x.center(24.0, 24.0).offset(-2.0, 0.0), icons::CLOSE, 9.5, white(0.5)).clicked);
            if off {
                ui.set_disabled(false);
            }
            if hit {
                self.edit = None;
                self.remove(s, id, at);
                return;
            }
        }
        let now = s.now.date_naive();
        let chip = if let Some(d) = t.due {
            // Slides over to make room for the remove button.
            let c = side.center(side.w - 2.0, 24.0).offset(24.0 * (1.0 - hov * (1.0 - up)), 0.0);
            let dq = ui.interact("due", c);
            let col = if t.done {
                white(0.30)
            } else if d < now {
                th.bad
            } else if d == now {
                th.accent
            } else {
                white(0.52)
            };
            ui.fill(c, 8.0, white(0.09 * dq.hover_t));
            ui.text(c, &day_label(d, now), DUE.color(col).center());
            dq.clicked.then_some(c)
        } else if k > 0.0 && !t.done {
            let c = side.center(24.0, 24.0);
            let off = !over;
            if off {
                ui.set_disabled(true);
            }
            let hit = ui.layer(Layer { opacity: k, ..Default::default() }, |ui| ui.icon_button("due", c, icons::CALENDAR, 12.0, white(0.5)).clicked);
            if off {
                ui.set_disabled(false);
            }
            hit.then_some(c)
        } else {
            None
        };
        if let Some(c) = chip {
            self.finish_edit(s);
            ui.cmd(Cmd::Popover(c, DatePicker::new(t.due, true, move |s, d| s.todos.edit(id, |t| t.due = d))));
        }

        if editing {
            let mut text = self.edit.take().map_or(String::new(), |e| e.1);
            let o = ui.text_edit("edit", rect(c.x, b.y, c.w - 6.0, ROW), &mut text, EditOpts { style: TEXT, autofocus: true, ..Default::default() });
            if ui.key(vk::ESC) {
                ui.clear_focus();
                return;
            }
            self.edit = Some((id, text));
            let away = ui.input.pressed[0] && !ui.input.mouse.is_some_and(|(x, y)| b.contains(x, y));
            if o.submitted || away {
                self.finish_edit(s);
                ui.clear_focus();
            }
            return;
        }
        struck(ui, rect(c.x, b.y, c.w - 4.0, b.h), &t.text, t.done, TEXT.wrap(4));
        if ui.input.pressed[0] {
            self.dragged = false;
        }
        if q.held && q.drag.1.abs() > 4.0 && !t.done && self.drag.is_none() {
            let y = ui.input.mouse.map_or(0.0, |m| m.1);
            self.finish_edit(s);
            self.keys = None;
            self.drag = Some(Drag { id, grab: y - q.drag.1 - b.y });
            self.dragged = true;
        } else if q.clicked && !self.dragged && !t.done {
            self.finish_edit(s);
            self.edit = Some((id, t.text.clone()));
            ui.clear_focus();
            ui.edit_caret_end("edit");
            ui.repaint();
        }
    }
}

impl View for TodoView {
    fn size(&mut self, ui: &mut Ui, s: &State) -> (f32, f32) {
        let w = 440.0 - super::PAD * 2.0;
        self.w = w;
        let editing = self.edit.as_ref().map(|e| e.0);
        self.heights = s.todos.items.iter().map(|t| (t.id, if editing == Some(t.id) { ROW } else { Self::height(ui, s, t, w) })).collect();
        let list = self.order(s);
        let h = if list.is_empty() { 96.0 } else { self.places(s, &list).1.clamp(ROW * 2.0, 520.0) };
        (440.0, super::PAD * 2.0 + 42.0 + ADD + 12.0 + h)
    }
    fn open(&mut self, _ui: &mut Ui, _s: &mut State) {
        self.settling.clear();
        self.leaving.clear();
        (self.edit, self.drag, self.keys) = (None, None, None);
    }
    fn close(&mut self, s: &mut State) {
        self.finish_edit(s);
        if self.drag.take().is_some() {
            s.todos.save();
        }
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        let mut head = super::header(ui, &mut r, "To do");
        let left = s.todos.left();
        if left > 0 {
            let w = ui.text_w(&left.to_string(), T::new(15.0).semibold().tabular()) + 8.0;
            ui.rolling_text("left", rect(head.x - 4.0, head.y, w, head.h), &left.to_string(), T::new(15.0).semibold().color(white(0.40)));
        }
        let any = s.todos.items.iter().any(|t| t.done);
        let t = ui.toggle_t("clear", any);
        if t > 0.01 {
            let b = head.cut_right(60.0).center(58.0, 26.0).offset(1.0, 0.0);
            let off = !any;
            if off {
                ui.set_disabled(true);
            }
            let hit = ui.layer(Layer { opacity: t, scale: (0.9 + 0.1 * t, b.cx(), b.cy()), ..Default::default() }, |ui| ui.button("clear-done", b, "Clear", false));
            if off {
                ui.set_disabled(false);
            }
            if hit {
                let list = self.order(s);
                let (ys, _) = self.places(s, &list);
                for (t, y) in list.iter().zip(ys).filter(|(t, _)| t.done) {
                    self.leaving.push((t.clone(), rect(0.0, y, self.w, self.heights.get(&t.id).copied().unwrap_or(ROW)), s.time));
                }
                s.todos.clear_done();
            }
        }

        let list = self.order(s);
        // The arrow keys pick an item while the field is empty; enter or space checks it.
        if self.edit.is_none() {
            let i = self.keys.and_then(|k| list.iter().position(|t| t.id == k));
            let mut to = i;
            if ui.key(vk::DOWN) {
                to = Some(i.map_or(0, |i| (i + 1).min(list.len().saturating_sub(1))));
            }
            if ui.key(vk::UP) {
                to = i.and_then(|i| i.checked_sub(1));
            }
            self.keys = to.and_then(|i| list.get(i)).map(|t| t.id);
            if to != i
                && let Some(i) = to
                && let Some(y) = self.places(s, &list).0.get(i)
            {
                ui.scroll_to("list", r.h - ADD - 12.0, *y, ROW + GAP);
            }
            if let Some(id) = self.keys.filter(|_| self.draft.is_empty()) {
                let space = ui.input.text == " ";
                if space {
                    ui.input.text.clear();
                }
                if space || ui.key(vk::ENTER) {
                    self.toggle(s, id);
                } else if ui.key(vk::DELETE) {
                    let y = i.and_then(|i| self.places(s, &list).0.get(i).copied()).unwrap_or(0.0);
                    self.keys = i.and_then(|i| list.get(i + 1).or(i.checked_sub(1).and_then(|i| list.get(i)))).map(|t| t.id);
                    self.remove(s, id, rect(0.0, y, self.w, ROW));
                }
            }
        }

        let add = r.cut_top(ADD);
        r.cut_top(12.0);
        let th = ui.theme;
        ui.fill(add, 10.0, white(0.05));
        let mut f = add;
        let plus = f.cut_left(42.0);
        let t = ui.toggle_t("draft", !self.draft.trim().is_empty());
        ui.icon(plus, icons::ADD, 12.5, white(0.40).mix(th.accent, t));
        f.cut_right(12.0);
        let (text, due) = quick::parse_todo(&self.draft, s.now, style());
        let chip = due.map(|d| (icons::CALENDAR, day_label(d, s.now.date_naive())));
        meaning_chip(ui, &mut f, chip, false);
        let o = ui.text_edit("add", f, &mut self.draft, EditOpts { hint: "Add", style: TEXT, autofocus: self.edit.is_none(), ..Default::default() });
        if o.changed {
            self.keys = None;
        }
        if o.focused && !self.draft.is_empty() && ui.key(vk::ESC) {
            self.draft.clear();
        }
        if o.submitted && !text.is_empty() {
            s.todos.add(&text, due);
            self.draft.clear();
            ui.repaint();
        }

        if let Some(next) = self.settling.values().copied().filter(|t| *t > s.time).min_by(f64::total_cmp) {
            ui.repaint_after(next - s.time + 0.005);
        }
        self.settling.retain(|_, t| *t > s.time);
        self.leaving.retain(|l| s.time - l.2 < 0.25);

        let list = self.order(s);
        if list.is_empty() && self.leaving.is_empty() {
            let k = ui.spring_from("none", 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
            let (cx, cy) = (r.cx(), r.cy() - 2.0);
            ui.circle_stroke(cx, cy, 19.0, 2.2, white(0.20 * k));
            tick(ui, cx, cy, 2.0, k, 2.6, white(0.30 * k));
            return;
        }
        for t in &list {
            if !self.heights.contains_key(&t.id) {
                let h = Self::height(ui, s, t, self.w);
                self.heights.insert(t.id, h);
            }
        }
        if self.drag.is_some() {
            // Scrolls while an item is held at the edge.
            let y = ui.input.mouse.map_or(r.cy(), |m| m.1);
            let push = ((r.y + 24.0 - y) / 24.0).clamp(0.0, 1.0) - ((y - r.bottom() + 24.0) / 24.0).clamp(0.0, 1.0);
            if push != 0.0 {
                let lead = self.scroll - push * 45.0;
                ui.scroll_to("list", r.h, if push > 0.0 { lead } else { lead + r.h }, 0.0);
                ui.repaint();
            }
        }
        let (ys, total) = self.places(s, &list);
        ui.scroll("list", r, total, |ui, c| {
            let mut moved = None;
            self.scroll = r.y - c.y;
            if let Some(d) = &self.drag {
                if !ui.input.down[0] {
                    s.todos.save();
                    self.drag = None;
                } else if let Some((_, my)) = ui.input.mouse {
                    let h = self.heights.get(&d.id).copied().unwrap_or(ROW);
                    let y = (my - d.grab - c.y).clamp(self.scroll - 6.0, (self.scroll + r.h - h + 6.0).max(self.scroll));
                    moved = Some((d.id, y));
                    // Slots are the tops the other open items have without it; the nearest one wins.
                    let i = list.iter().position(|t| t.id == d.id).unwrap_or(0);
                    let others = list.iter().zip(&ys).enumerate().filter(|(_, (t, _))| t.id != d.id && !self.sunk(s, t));
                    let mut slots: Vec<(f32, Option<u64>)> = others.map(|(j, (t, y))| (y - if j > i { h + GAP } else { 0.0 }, Some(t.id))).collect();
                    let end = slots.last().map_or(0.0, |l| l.0 + l.1.and_then(|id| self.heights.get(&id)).copied().unwrap_or(ROW) + GAP);
                    slots.push((end, None));
                    let target = slots.iter().min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs())).and_then(|x| x.1);
                    let first_done = list.iter().find(|t| self.sunk(s, t)).map(|t| t.id);
                    s.todos.move_before(d.id, target.or(first_done));
                }
            }
            let mut draw = |ui: &mut Ui, view: &mut Self, t: &Todo, y: f32| {
                let h = view.heights.get(&t.id).copied().unwrap_or(ROW);
                ui.scope(("todo", t.id), |ui| {
                    let k = ui.spring_from("in", 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
                    let held = moved.filter(|m| m.0 == t.id).map(|m| m.1);
                    let top = ui.spring("y", held.unwrap_or(y), if held.is_some() { Spring { response: 0.05, damping: 1.0 } } else { Spring::SNAPPY });
                    let tall = ui.spring("h", h, Spring::SNAPPY);
                    let b = rect(c.x, c.y + top, c.w, tall);
                    ui.layer(Layer { opacity: k, blur: (1.0 - k) * 4.0, scale: (0.96 + 0.04 * k, b.cx(), b.cy()), ..Default::default() }, |ui| {
                        view.row(ui, b, rect(0.0, top, c.w, h), s, t);
                    });
                });
            };
            for (t, y) in list.iter().zip(&ys).filter(|(t, _)| moved.is_none_or(|m| m.0 != t.id)) {
                draw(ui, self, t, *y);
            }
            for (t, y) in list.iter().zip(&ys).filter(|(t, _)| moved.is_some_and(|m| m.0 == t.id)) {
                draw(ui, self, t, *y);
            }
            for (t, at, when) in &self.leaving {
                let k = 1.0 - ((s.time - when) / 0.25) as f32;
                let b = at.offset(c.x, c.y);
                ui.layer(Layer { opacity: k, blur: (1.0 - k) * 5.0, scale: (0.94 + 0.06 * k, b.cx(), b.cy()), ..Default::default() }, |ui| {
                    let st = if t.done { T { color: white(0.36), strike: true, ..TEXT.wrap(4) } } else { TEXT.wrap(4) };
                    ui.text(rect(b.x + 42.0, b.y, b.w - 110.0, b.h), &t.text, st);
                });
                ui.repaint();
            }
        });
    }
}
