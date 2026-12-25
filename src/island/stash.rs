use super::{Compact, Panel, View, header};
use crate::gfx::{Layer, T, icons};
use crate::platform::dragdrop;
use crate::services::stash::{self, StashItem, StashKind};
use crate::state::State;
use crate::ui::*;
use std::path::PathBuf;

const REVEAL: &str = "\u{E8DA}";
const UNDO: &str = "\u{E7A7}";
const PASTE: &str = "\u{E77F}";
const NOTE: &str = "\u{E70B}";
const WARN: &str = "\u{E7BA}";

fn glyph(k: StashKind) -> &'static str {
    match k {
        StashKind::File => icons::FILE,
        StashKind::Folder => icons::FOLDER,
        StashKind::Image => icons::PICTURE,
        StashKind::Text => NOTE,
        StashKind::Link => icons::LINK,
    }
}

/// Marching dashes along a rounded rectangle.
fn dashes(ui: &mut Ui, r: Rect, radius: f32, width: f32, c: Color, shift: f32) {
    let q = radius.min(r.w * 0.5).min(r.h * 0.5);
    let arc = q * std::f32::consts::FRAC_PI_2;
    let sides = [r.w - 2.0 * q, r.h - 2.0 * q, r.w - 2.0 * q, r.h - 2.0 * q];
    let total = sides.iter().sum::<f32>() + arc * 4.0;
    // Direction of travel and corner centre of each side, clockwise from the top left.
    let at = |d: f32| {
        let mut d = d.rem_euclid(total);
        let mut k = 0;
        while k < 3 && d > sides[k] + arc {
            d -= sides[k] + arc;
            k += 1;
        }
        let (start, dir) = [((r.x + q, r.y), (1.0, 0.0)), ((r.right(), r.y + q), (0.0, 1.0)), ((r.right() - q, r.bottom()), (-1.0, 0.0)), ((r.x, r.bottom() - q), (0.0, -1.0))][k];
        let run = d.min(sides[k]);
        let p = (start.0 + dir.0 * run, start.1 + dir.1 * run);
        if d <= sides[k] || q <= 0.0 {
            return p;
        }
        let a = (d - sides[k]) / q;
        let inward = (-dir.1, dir.0);
        (p.0 + dir.0 * a.sin() * q + inward.0 * (1.0 - a.cos()) * q, p.1 + dir.1 * a.sin() * q + inward.1 * (1.0 - a.cos()) * q)
    };
    let n = (total / 11.0).round().max(1.0);
    let step = total / n;
    ui.layer(Layer { opacity: c.a, ..Default::default() }, |ui| {
        for i in 0..n as usize {
            let d = (i as f32 + shift) * step;
            let p = [0.0, 0.25, 0.5].map(|k| at(d + step * k));
            ui.line(p[0], p[1], width, c.alpha(1.0));
            ui.line(p[1], p[2], width, c.alpha(1.0));
        }
    });
}

/// Picture of an item: its content, its file icon or a glyph.
fn picture(ui: &mut Ui, r: Rect, radius: f32, i: &StashItem) {
    let k = if i.missing { 0.35 } else { 1.0 };
    if let Some(t) = &i.thumb {
        ui.image(t, r, radius, k);
        return;
    }
    let side = r.w.min(r.h);
    if let Some(t) = &i.icon {
        ui.image_fit(t, r.center(side, side).inset(if side > 40.0 { side * 0.13 } else { 1.0 }), k);
        return;
    }
    if side <= 40.0 {
        ui.fill(r, radius, white(0.10));
    }
    let c = if i.kind == StashKind::Link { ui.theme.accent } else { white(0.75) };
    ui.icon(r, glyph(i.kind), side * if side > 40.0 { 0.40 } else { 0.5 }, c.fade(k));
}

// ---- island ----

/// Drop zone while something is dragged over the bar, then a glimpse of what landed.
pub struct DropCompact {
    h: f32,
}
impl Default for DropCompact {
    fn default() -> Self {
        DropCompact { h: 40.0 }
    }
}

const ZONE: (f32, f32) = (290.0, 92.0);
const NAME: T = T::new(15.0).semibold();

impl Compact for DropCompact {
    fn urgent(&self) -> bool {
        true
    }
    fn active(&self, s: &State) -> bool {
        s.stash.dragging(s.time).is_some() || s.stash.landed.is_some_and(|l| s.time < l.until)
    }
    fn badges(&self) -> bool {
        false
    }
    fn target(&self) -> Panel {
        Panel::Stash
    }
    fn height(&self) -> f32 {
        self.h
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let over = s.stash.dragging(s.time).is_some();
        self.h = if over { ZONE.1 } else { 40.0 };
        if over {
            return ZONE.0;
        }
        let name = landed(s).map_or(String::new(), |i| i.name.clone());
        6.0 + 28.0 + 10.0 + ui.text_w(&name, NAME).min(210.0) + 12.0 + 26.0 + 8.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let c = ui.theme.accent;
        if let Some(kind) = s.stash.dragging(s.time) {
            if let Some((x, y)) = ui.input.mouse {
                ui.fill_radial(r, r.h * 0.5, (x, y), 110.0, c.alpha(0.20), c.alpha(0.0));
            }
            let shift = (ui.time * 1.1).fract() as f32;
            dashes(ui, r.inset(7.0), r.h * 0.5 - 7.0, 1.6, c.alpha(0.75), shift);
            let fall = (ui.time % 1.2 / 1.2) as f32;
            let k = anim::ease_in_out((fall * 1.5).min(1.0));
            let fade = (fall * 5.0).min(1.0) * (1.0 - ((fall - 0.55) / 0.2).clamp(0.0, 1.0));
            ui.icon(r.offset(0.0, 9.0), icons::STASH, 26.0, c);
            ui.icon(r.offset(0.0, -22.0 + 20.0 * k), glyph(kind), 17.0 - 5.0 * k, white(0.95 * fade));
            ui.repaint();
            return;
        }
        let Some(l) = s.stash.landed else { return };
        let Some(i) = landed(s).cloned() else { return };
        let mut q = r.inset_xy(6.0, 0.0);
        let a = q.cut_left(28.0).center(28.0, 28.0);
        let k = ui.spring_from(("land", l.id, l.until.to_bits()), 0.0, 1.0, Spring::BOUNCY);
        let drop = Layer { opacity: (k * 2.0).clamp(0.0, 1.0), offset: (0.0, (k - 1.0) * 26.0), scale: (1.35 - 0.35 * k, a.cx(), a.cy()), ..Default::default() };
        ui.layer(drop, |ui| picture(ui, a, 8.0, &i));
        q.cut_left(10.0);
        let end = q.cut_right(28.0).center(24.0, 24.0);
        q.cut_right(8.0);
        let t = ui.spring_from(("check", l.until.to_bits()), 0.0, 1.0, Spring::SNAPPY).clamp(0.0, 1.0);
        let good = ui.theme.good;
        if l.count > 1 {
            ui.circle(end.cx(), end.cy(), 11.0 * t, good.alpha(0.18));
            ui.text(end, &l.count.to_string(), T::new(12.5).bold().color(good.fade(t)).center());
        } else {
            ui.icon(end, icons::CHECK, 14.0 * t, good);
        }
        ui.text(q, &i.name, NAME);
        ui.repaint_after(l.until - s.time + 0.005);
    }
}
fn landed(s: &State) -> Option<&StashItem> {
    let l = s.stash.landed?;
    s.stash.items.iter().find(|i| i.id == l.id)
}

// ---- panel ----

const W: f32 = 440.0;
const COLS: usize = 4;
const GAP: f32 = 8.0;
const TILE: f32 = 98.0;
const MAX_ROWS: f32 = 3.4;
const EMPTY: f32 = 132.0;
/// Pointer travel that turns a press into a drag.
const DRAG: f32 = 6.0;

#[derive(Default)]
pub struct StashView {
    sel: Vec<u64>,
    cur: Option<u64>,
    /// Show the cursor; only once arrow keys are used.
    arrows: bool,
    /// The current press has become a drag.
    dragged: bool,
    looked: f64,
    copied: f64,
}

fn rows(n: usize) -> usize {
    n.div_ceil(COLS)
}
fn content(n: usize) -> f32 {
    rows(n) as f32 * (TILE + GAP) - GAP
}
fn view_h(n: usize) -> f32 {
    if n == 0 { EMPTY } else { content(n).min(MAX_ROWS * (TILE + GAP)) }
}

impl View for StashView {
    fn open(&mut self, ui: &mut Ui, s: &mut State) {
        (self.sel, self.cur, self.dragged, self.arrows) = (vec![], None, false, false);
        (self.looked, self.copied) = (ui.time, -9.0);
        s.stash.landed = None;
        stash::probe(s);
    }
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        (W, super::PAD * 2.0 + 42.0 + view_h(s.stash.items.len()))
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if ui.time - self.looked > 3.0 {
            self.looked = ui.time;
            stash::probe(s);
        }
        ui.repaint_after(3.0);
        self.sel.retain(|id| s.stash.items.iter().any(|i| i.id == *id));

        let mut body = r.inset(super::PAD);
        let head = header(ui, &mut body, "Stash");
        self.actions(ui, head, s);
        self.keys(ui, s);

        let n = s.stash.items.len();
        let drag = s.stash.dragging(s.time).is_some();
        let over = ui.toggle_t("over", drag);
        let c = ui.theme.accent;
        let shift = if drag {
            ui.repaint();
            (ui.time * 1.1).fract() as f32
        } else {
            0.0
        };
        if n == 0 {
            let z = body.center(body.w, EMPTY);
            ui.fill(z, 16.0, c.alpha(0.08 * over));
            dashes(ui, z.inset(1.0), 15.0, 1.4, white(0.16).mix(c.alpha(0.8), over), shift);
            ui.icon(z, icons::STASH, 30.0 + 4.0 * over, white(0.28).mix(c, over));
            return;
        }
        ui.scroll("grid", body, content(n), |ui, c| self.tiles(ui, c, body, s));
        if over > 0.0 {
            ui.fill(r, 28.0, c.alpha(0.06 * over));
            dashes(ui, r.inset(8.0), 20.0, 1.6, c.alpha(0.8 * over), shift);
        }
    }
}

impl StashView {
    fn targets(&self, id: u64) -> Vec<u64> {
        if self.sel.contains(&id) { self.sel.clone() } else { vec![id] }
    }
    fn copy(&mut self, ui: &Ui, s: &State, ids: &[u64]) {
        let p = paths(s, ids);
        if !p.is_empty() {
            self.copied = ui.time;
            if !s.demo {
                dragdrop::copy(p);
            }
        }
    }
    fn paste(&self, s: &State) {
        if !s.demo {
            dragdrop::paste();
        }
    }

    fn actions(&mut self, ui: &mut Ui, head: Rect, s: &mut State) {
        let (n, k) = (s.stash.items.len(), self.sel.len());
        let count = if k > 0 { format!("{k}/{n}") } else { n.to_string() };
        if n > 0 {
            ui.rolling_text("count", head, &count, T::new(14.0).medium().dim());
        }
        let mut q = head;
        let mut button = |ui: &mut Ui, id: &str, glyph: &str, on: bool, c: Color| {
            let t = ui.spring_from((id, "in"), 0.0, on as u8 as f32, Spring::QUICK).clamp(0.0, 1.0);
            if t < 0.01 {
                return false;
            }
            let b = q.cut_right(30.0 * t);
            let b = rect(b.right() - 28.0, b.cy() - 14.0, 28.0, 28.0);
            if on {
                ui.layer(Layer { opacity: t, ..Default::default() }, |ui| ui.icon_button(id, b, glyph, 13.0, c).clicked)
            } else {
                ui.icon(b, glyph, 13.0, c.fade(t));
                false
            }
        };
        let c = white(0.7);
        if button(ui, "remove", icons::TRASH, n > 0, c) {
            let ids = if k > 0 { self.sel.clone() } else { s.stash.items.iter().map(|i| i.id).collect() };
            stash::remove(s, &ids);
        }
        let one = (k == 1).then(|| self.sel[0]).filter(|id| s.stash.items.iter().any(|i| i.id == *id && i.is_file() && !i.missing));
        if button(ui, "reveal", REVEAL, one.is_some(), c)
            && let Some(id) = one
        {
            stash::reveal(s, id);
        }
        let copied = ui.time - self.copied < 1.2;
        if copied {
            ui.repaint_after(1.21 - (ui.time - self.copied));
        }
        let good = ui.theme.good;
        if button(ui, "copy", if copied { icons::CHECK } else { icons::COPY }, k > 0 || copied, if copied { good } else { c }) {
            let ids = self.sel.clone();
            self.copy(ui, s, &ids);
        }
        if button(ui, "paste", PASTE, k == 0, c) {
            self.paste(s);
        }
        let undo = stash::can_undo(s);
        if undo {
            ui.repaint_after(1.0);
        }
        if button(ui, "undo", UNDO, undo, ui.theme.accent) {
            stash::undo(s);
        }
    }

    fn keys(&mut self, ui: &mut Ui, s: &mut State) {
        let ids: Vec<u64> = s.stash.items.iter().map(|i| i.id).collect();
        let ctrl = |ui: &mut Ui, k: u8| ui.key_with(k as u16, true, false, false);
        if ctrl(ui, b'V') {
            self.paste(s);
        }
        if ctrl(ui, b'Z') && stash::can_undo(s) {
            stash::undo(s);
        }
        if ctrl(ui, b'A') {
            self.sel = ids.clone();
        }
        let at = self.cur.and_then(|c| ids.iter().position(|i| *i == c));
        for (k, d) in [(vk::LEFT, -1), (vk::RIGHT, 1), (vk::UP, -(COLS as isize)), (vk::DOWN, COLS as isize)] {
            if ui.key(k) && !ids.is_empty() {
                self.arrows = true;
                let to = at.map_or(0, |a| a as isize + d);
                if (0..ids.len() as isize).contains(&to) {
                    self.cur = Some(ids[to as usize]);
                    let y = (to as usize / COLS) as f32 * (TILE + GAP);
                    ui.scroll_to("grid", view_h(ids.len()), y, TILE);
                }
            }
        }
        let on = if self.sel.is_empty() { self.cur.into_iter().filter(|c| ids.contains(c)).collect() } else { self.sel.clone() };
        if ctrl(ui, b'C') {
            self.copy(ui, s, &on);
        }
        if ui.key(vk::DELETE) || ui.key(vk::BACK) {
            stash::remove(s, &on);
            self.cur = at.and_then(|a| s.stash.items.get(a.min(s.stash.items.len().saturating_sub(1)))).map(|i| i.id);
        }
        if ui.key(vk::ENTER) {
            on.iter().take(10).for_each(|id| stash::open(s, *id));
        }
        if ui.key(vk::SPACE)
            && let Some(c) = self.cur.filter(|c| ids.contains(c))
        {
            toggle(&mut self.sel, c);
        }
        if !self.sel.is_empty() && ui.key(vk::ESC) {
            self.sel.clear();
        }
    }

    fn tiles(&mut self, ui: &mut Ui, c: Rect, view: Rect, s: &mut State) {
        let w = (c.w - GAP * (COLS - 1) as f32) / COLS as f32;
        let ids: Vec<u64> = s.stash.items.iter().map(|i| i.id).collect();
        let (mut open, mut remove) = (None, None);
        if !ui.input.down[0] && !ui.input.released[0] {
            self.dragged = false;
        }
        self.arrows &= !ui.input.pressed[0];
        for (n, i) in s.stash.items.iter().enumerate() {
            let x = ui.spring(("x", i.id), (n % COLS) as f32 * (w + GAP), Spring::SNAPPY);
            let y = ui.spring(("y", i.id), (n / COLS) as f32 * (TILE + GAP), Spring::SNAPPY);
            let k = ui.spring_from(("in", i.id), 0.0, 1.0, Spring::BOUNCY);
            let r = rect(c.x + x, c.y + y, w, TILE);
            if r.bottom() < view.y - 4.0 || r.y > view.bottom() + 4.0 {
                continue;
            }
            let q = ui.interact(("tile", i.id), r);
            let sel = self.sel.contains(&i.id);
            let on = ui.toggle_t(("sel", i.id), sel);
            let cur = ui.toggle_t(("cur", i.id), self.arrows && self.cur == Some(i.id));
            let mark = rect(r.x + 5.0, r.y + 5.0, 20.0, 20.0);
            let kill = rect(r.right() - 25.0, r.y + 5.0, 20.0, 20.0);
            let (m, x) = (ui.interact(("mark", i.id), mark), ui.interact(("kill", i.id), kill));
            let hover = ui.toggle_t(("near", i.id), q.hovered || m.hovered || x.hovered);

            let th = ui.theme;
            let l = Layer { opacity: k.clamp(0.0, 1.0), scale: ((0.8 + 0.2 * k) * (1.0 - 0.03 * q.press_t), r.cx(), r.cy()), ..Default::default() };
            ui.layer(l, |ui| {
                ui.fill(r, 12.0, th.card.mix(th.card_hover, hover).mix(th.strong.alpha(0.20), on));
                let pic = rect(r.x + 6.0, r.y + 6.0, r.w - 12.0, r.h - 32.0);
                if i.kind == StashKind::Text {
                    let t = T::new(9.5).top().wrap(5).color(white(0.62));
                    ui.text(pic.inset_xy(3.0, 2.0), &i.text.chars().take(240).collect::<String>(), t);
                } else if !i.missing || i.thumb.is_some() {
                    picture(ui, pic, 8.0, i);
                }
                if i.missing {
                    ui.icon(pic, WARN, 20.0, th.warn);
                }
                let name = T::new(12.0).medium().center().color(if i.missing { th.faint } else { white(0.85) });
                ui.text(rect(r.x + 7.0, r.bottom() - 25.0, r.w - 14.0, 20.0), &i.name, if i.missing { name.strike() } else { name });
                ui.stroke(r, 12.0, 1.6, th.strong.fade(on.max(cur * 0.7)));

                let t = hover.max(on);
                ui.circle(mark.cx(), mark.cy(), 9.0, black(0.45 * t).mix(th.strong, on));
                ui.circle_stroke(mark.cx(), mark.cy(), 8.4, 1.4, white((0.55 + 0.4 * m.hover_t) * t * (1.0 - on)));
                ui.icon(mark, icons::CHECK, 9.5, th.on_strong.fade(on));
                ui.circle(kill.cx(), kill.cy(), 9.0, black(0.45 * hover).mix(th.bad.alpha(hover), x.hover_t));
                ui.icon(kill, icons::CLOSE, 8.0, white(0.9 * hover));
            });

            if x.clicked {
                remove = Some(i.id);
            }
            if m.clicked {
                toggle(&mut self.sel, i.id);
                self.cur = Some(i.id);
            }
            if q.held && !self.dragged && q.drag.0.hypot(q.drag.1) > DRAG {
                self.dragged = true;
                let p = paths(s, &self.targets(i.id));
                if !p.is_empty() {
                    ui.cmd(Cmd::DragFiles(p));
                }
            }
            if q.clicked && !self.dragged {
                let from = self.cur.and_then(|c| ids.iter().position(|x| *x == c));
                match from {
                    Some(a) if ui.input.shift => self.sel = ids[a.min(n)..=a.max(n)].to_vec(),
                    _ => {
                        if ui.input.ctrl || ui.input.shift || !self.sel.is_empty() {
                            toggle(&mut self.sel, i.id);
                        } else {
                            open = Some(i.id);
                        }
                        self.cur = Some(i.id);
                    }
                }
            }
            if q.right_clicked {
                let at = ui.input.mouse.map_or(r, |(x, y)| rect(x, y, 1.0, 1.0));
                ui.cmd(Cmd::Popover(at, menu(i, self.targets(i.id))));
            }
        }
        if let Some(id) = open {
            stash::open(s, id);
        }
        if let Some(id) = remove {
            stash::remove(s, &[id]);
        }
    }
}
fn toggle(sel: &mut Vec<u64>, id: u64) {
    match sel.iter().position(|x| *x == id) {
        Some(i) => {
            sel.remove(i);
        }
        None => sel.push(id),
    }
}
/// What to copy or drag for these items; missing files are left out.
fn paths(s: &State, ids: &[u64]) -> Vec<PathBuf> {
    let text = |i: &StashItem| if i.is_file() { i.path.clone() } else { i.text.clone().into() };
    s.stash.items.iter().filter(|i| ids.contains(&i.id) && !i.missing).map(text).collect()
}
fn menu(i: &StashItem, ids: Vec<u64>) -> Box<Menu> {
    let (id, many) = (i.id, ids.len() > 1);
    let (copy, gone) = (ids.clone(), ids);
    let mut v = vec![];
    if !many && !i.missing {
        v.push(Item::new(icons::OPEN, "Open", move |_, s| stash::open(s, id)));
    }
    if !i.missing {
        v.push(Item::new(icons::COPY, "Copy", move |_, s| {
            let p = paths(s, &copy);
            if !s.demo && !p.is_empty() {
                dragdrop::copy(p);
            }
        }));
    }
    if !many && i.is_file() && !i.missing {
        v.push(Item::new(REVEAL, "Show in folder", move |_, s| stash::reveal(s, id)));
    }
    if !v.is_empty() {
        v.push(Item::separator());
    }
    v.push(Item::new(icons::TRASH, "Remove", move |_, s| stash::remove(s, &gone)).danger());
    Menu::new(v)
}
