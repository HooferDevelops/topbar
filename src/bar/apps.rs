use super::Pill;
use super::preview::{Link, Preview};
use crate::config::Edge;
use crate::gfx::{Layer, icons};
use crate::island::Panel;
use crate::services::apps::{AppCmd, AppItem, CMD};
use crate::state::State;
use crate::ui::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Windows logo, pinned apps and open windows.
#[derive(Default)]
pub struct AppsPill {
    cells: Vec<Cell>,
    started: bool,
    scroll: Anim,
    view: f32,
    /// Edges of the bar under the focused app, from its centre; they move at different speeds.
    bar: [Anim; 2],
    bar_x: f32,
    bar_on: Anim,
    focused: String,
    drag: Option<Drag>,
    /// The mouse button going up now ends a drag, not a click.
    dropped: bool,
    hover: Hover,
    link: Rc<RefCell<Link>>,
    pins: Vec<String>,
}

/// An app on screen, including while it fades out.
struct Cell {
    item: AppItem,
    /// Centre, from the start of the strip.
    x: Anim,
    on: Anim,
    gone: bool,
    /// Started at; hops until a window shows up.
    bounce: Option<f64>,
    flash: Option<f64>,
}
struct Drag {
    id: String,
    /// Pointer to icon centre.
    off: f32,
    to: usize,
}
#[derive(Default)]
struct Hover {
    id: String,
    since: f64,
    /// The user clicked: no preview until the pointer moves to another app.
    done: bool,
}

const PITCH: f32 = 30.0;
const ICON: f32 = 19.0;
const LOGO: f32 = 16.0;
/// Pill edge to the centre of the first and last icon.
const EDGE: f32 = 20.5;
/// Prefer to show at least five apps before resorting to scrolling.
pub(super) const PREFERRED: f32 = EDGE * 2.0 + PITCH * 5.0;
/// Icons sit slightly above the middle to leave room for the dots.
const ICON_Y: f32 = 16.0;
const DOT_Y: f32 = 29.4;
const HOP: f64 = 0.52;

/// Keep one full app reachable. A cut-off icon at the end shows that there is more.
pub(super) fn fit(ideal: f32, room: f32) -> f32 {
    if ideal <= room {
        return ideal;
    }
    let whole = ((room - EDGE * 2.0 - PITCH * 0.4) / PITCH).floor();
    ideal.min(EDGE * 2.0 + (whole + 0.4).max(1.0) * PITCH)
}

// The strip is laid out along x. Only the final rects and pointer coordinates change axes.
fn icon_rect(edge: Edge, r: Rect, x: f32, size: f32, lift: f32) -> Rect {
    let y = match edge {
        Edge::Left => r.cy() - lift,
        Edge::Right => r.cy() + lift,
        _ => r.y + ICON_Y - lift,
    };
    edge.orient(rect(x, y, 0.0, 0.0).center(size, size))
}

fn marker(edge: Edge, r: Rect, x: f32, w: f32, h: f32) -> Rect {
    let y = match edge {
        Edge::Left => r.cy() + 16.0,
        Edge::Right => r.cy() - 16.0,
        _ => r.y + DOT_Y,
    };
    edge.orient(rect(x, y, 0.0, 0.0).center(w, h))
}

impl AppsPill {
    fn sync(&mut self, ui: &mut Ui, s: &State) {
        let now = s.time;
        for c in &mut self.cells {
            c.gone = true;
        }
        for (i, it) in s.apps.items.iter().enumerate() {
            let at = i as f32 * PITCH;
            let k = match self.cells.iter().position(|c| c.item.id == it.id) {
                Some(k) => k,
                None => {
                    let on = Anim::at(if self.started { 0.0 } else { 1.0 });
                    self.cells.push(Cell { item: AppItem::default(), x: Anim::at(at), on, gone: false, bounce: None, flash: None });
                    self.cells.len() - 1
                }
            };
            let c = &mut self.cells[k];
            c.gone = false;
            if c.item != *it {
                c.item = it.clone();
            }
            c.flash = it.flashing.then(|| c.flash.unwrap_or(now));
            c.x.target = at;
        }
        self.started |= !s.apps.items.is_empty();
        // While dragging, the others make room where the icon would land.
        if let Some(d) = &self.drag {
            let order = reordered(&s.apps.items, &d.id, d.to);
            for c in &mut self.cells {
                if let Some(i) = order.iter().position(|id| *id == c.item.id) {
                    c.x.target = i as f32 * PITCH;
                }
            }
        }
        for c in &mut self.cells {
            if self.drag.as_ref().is_none_or(|d| d.id != c.item.id) {
                c.x.step(c.x.target, Spring::SNAPPY, ui.dt);
            }
            c.on.step(!c.gone as u8 as f32, if c.gone { Spring::QUICK } else { Spring::BOUNCY }, ui.dt);
            if !(c.on.settled() && c.x.settled()) {
                ui.repaint();
            }
        }
        self.cells.retain(|c| !(c.gone && c.on.v < 0.02));

        if self.pins != s.cfg.launcher.pinned {
            self.pins = s.cfg.launcher.pinned.clone();
            CMD.send(AppCmd::Refresh);
        }
    }

    fn logo(&mut self, ui: &mut Ui, r: Rect, edge: Edge) {
        let q = ui.interact("logo", edge.orient(rect(r.x, r.y, EDGE + PITCH * 0.5, r.h)));
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::Launcher));
        }
        let size = LOGO * (1.0 + 0.08 * q.hover_t - 0.12 * q.press_t);
        let l = icon_rect(edge, r, r.x + EDGE, size, q.hover_t);
        let half = (size - 1.0) * 0.5;
        for (x, y) in [(l.x, l.y), (l.x + half + 1.0, l.y), (l.x, l.y + half + 1.0), (l.x + half + 1.0, l.y + half + 1.0)] {
            ui.fill(rect(x, y, half, half), 0.6, ui.theme.text);
        }
    }

    /// Scroll offset, kept in range and towards whatever should be seen.
    fn scroll(&mut self, ui: &mut Ui, strip: Rect, area: Rect, n: usize, edge: Edge) -> f32 {
        let max = (n as f32 * PITCH - strip.w).max(0.0);
        let mut t = self.scroll.target;
        let mouse = ui.input.mouse.map(|(x, y)| edge.axes(x, y));
        if max > 0.0 && ui.enabled() && mouse.is_some_and(|(x, y)| area.contains(x, y)) {
            // Narrow strips must not skip an app with each notch.
            let step = if strip.w < PITCH * 2.0 { PITCH } else { PITCH * 2.0 };
            t -= std::mem::take(&mut ui.input.wheel) * step;
        }
        if edge.vertical()
            && ui.enabled()
            && let Some(pan) = ui.input.pan
            && area.contains(pan.start.1, pan.start.0)
        {
            t -= pan.dy;
        }
        if let (Some(_), Some((x, _))) = (&self.drag, mouse) {
            let out = (x - strip.right() + PITCH * 0.5).max(0.0) - (strip.x + PITCH * 0.5 - x).max(0.0);
            t += out.clamp(-PITCH, PITCH) * 8.0 * ui.dt;
        }
        let f = self.cells.iter().find(|c| c.item.focused && !c.gone);
        if let Some(c) = f
            && (c.item.id != self.focused || strip.w < self.view)
        {
            let x = c.x.target;
            t = if x < t {
                x
            } else if x + PITCH > t + strip.w {
                x + PITCH - strip.w
            } else {
                t
            };
        }
        self.view = strip.w;
        self.scroll.step(t.clamp(0.0, max), Spring { response: 0.22, damping: 1.0 }, ui.dt);
        if !self.scroll.settled() {
            ui.repaint();
        }
        self.scroll.v
    }

    /// Follows a pressed icon and drops it in its new place.
    fn dragging(&mut self, ui: &mut Ui, s: &mut State, x0: f32) {
        let Some(d) = &mut self.drag else { return };
        let Some(c) = self.cells.iter_mut().find(|c| c.item.id == d.id && !c.gone) else {
            self.drag = None;
            return;
        };
        let pins = s.apps.items.iter().filter(|a| a.pinned).count();
        let (lo, hi) = if c.item.pinned { (0, pins.max(1) - 1) } else { (pins, s.apps.items.len().max(1) - 1) };
        if let Some((mx, _)) = ui.input.mouse.map(|(x, y)| s.cfg.edge.axes(x, y)) {
            let (lo, hi) = (lo as f32 * PITCH, hi as f32 * PITCH);
            // Resists being pulled out of its part of the list.
            let x = mx - d.off - x0;
            let over = x - x.clamp(lo, hi);
            c.x.jump(x - over + over.signum() * 8.0 * (1.0 - (-over.abs() / 40.0).exp()));
        }
        d.to = ((c.x.v / PITCH).round().max(0.0) as usize).clamp(lo, hi);
        if ui.input.down[0] {
            return;
        }
        let (id, to) = (d.id.clone(), d.to);
        self.drag = None;
        if let Some(from) = s.apps.items.iter().position(|a| a.id == id)
            && from != to
        {
            let it = s.apps.items.remove(from);
            s.apps.items.insert(to, it);
            CMD.send(AppCmd::Move(id, to));
        }
        ui.repaint();
    }

    fn run(&mut self, ui: &mut Ui, i: usize, now: f64, cmd: AppCmd) {
        if matches!(cmd, AppCmd::NewInstance(_)) || self.cells[i].item.windows.is_empty() {
            self.cells[i].bounce = Some(now);
        }
        CMD.send(cmd);
        self.hover.done = true;
        if self.link.borrow().open {
            ui.cmd(Cmd::ClosePopover);
        }
    }

    fn cell(&mut self, ui: &mut Ui, i: usize, r: Rect, x0: f32, s: &State) {
        let now = s.time;
        let c = &self.cells[i];
        let id = c.item.id.clone();
        let cx = x0 + c.x.v;
        let edge = s.cfg.edge;
        let area = edge.orient(rect(cx - PITCH * 0.5, r.y, PITCH, r.h));
        let q = if c.gone { Response::default() } else { ui.interact(("app", &id), area) };

        let delta = edge.axes(q.drag.0, q.drag.1).0;
        if q.held && self.drag.is_none() && delta.abs() > 6.0 {
            let mx = ui.input.mouse.map_or(cx, |(x, y)| edge.axes(x, y).0);
            self.drag = Some(Drag { id: id.clone(), off: mx - delta - cx, to: i });
            self.hover.done = true;
            if self.link.borrow().open {
                ui.cmd(Cmd::ClosePopover);
            }
        }
        let dragged = self.drag.as_ref().is_some_and(|d| d.id == id);

        if q.clicked && self.drag.is_none() && !self.dropped {
            let n = self.cells[i].item.windows.len();
            if ui.input.shift {
                self.run(ui, i, now, if ui.input.ctrl { AppCmd::RunAsAdmin(id.clone()) } else { AppCmd::NewInstance(id.clone()) });
            } else if n > 1 && !ui.input.ctrl {
                self.hover.done = true;
                let again = self.link.borrow().pressed_open;
                if !again {
                    self.show_preview(ui, &id, area, true);
                }
            } else {
                self.run(ui, i, now, AppCmd::Activate(id.clone()));
            }
        }
        if q.pressed {
            // A press outside closes a clicked-open list; the release must not open it again.
            let mut l = self.link.borrow_mut();
            l.pressed_open = l.open && l.sticky && l.app == id;
        }
        if q.middle_clicked {
            self.run(ui, i, now, AppCmd::NewInstance(id.clone()));
        }
        if q.right_clicked {
            self.hover.done = true;
            ui.cmd(Cmd::Popover(area, menu(&self.cells[i].item)));
        }
        if q.hovered && self.drag.is_none() {
            self.hovering(ui, i, area, now);
        }
        if self.link.borrow().app == id {
            self.link.borrow_mut().anchor = area;
        }

        // ---- drawing ----
        let up = ui.spring(("lift", &id), dragged as u8 as f32, Spring::SNAPPY);
        let c = &mut self.cells[i];
        let hop = c.bounce.map_or(0.0, |t0| {
            let n = (now - t0) / HOP;
            let end = if c.item.windows.is_empty() { 6.0 } else { 1.0 };
            if n >= end && (n >= 6.0 || n.fract() < 0.12) {
                c.bounce = None;
                return 0.0;
            }
            ui.repaint();
            (n.fract() * std::f64::consts::PI).sin() as f32 * (1.0 - 0.10 * n as f32)
        });
        let on = c.on.v.max(0.0);
        let hover = if self.drag.is_some() { 0.0 } else { q.hover_t };
        let k = (1.0 + 0.09 * hover - 0.13 * q.press_t * (1.0 - up) + 0.12 * up) * (0.4 + 0.6 * on);
        let size = ICON * k;
        let at = icon_rect(edge, r, cx, size, 1.2 * hover + 4.2 * hop);
        let alpha = on.min(1.0);
        let pulse = c.flash.map_or(0.0, |t0| {
            let t = (now - t0) as f32;
            if t > 8.0 {
                return 0.75;
            }
            ui.repaint_after(1.0 / 60.0);
            0.6 - 0.4 * (t * 5.2).cos()
        });
        let warn = ui.theme.warn;
        if pulse > 0.0 {
            let (w, h) = edge.axes(PITCH - 3.0, r.h - 6.0);
            ui.fill(area.center(w, h), 9.0, warn.alpha(0.26 * pulse * alpha));
        }
        let t = ui.toggle_t(("icon", &id), c.item.icon.is_some());
        if t < 1.0 {
            ui.symbol(at, icons::APP, size * 0.86, alpha * (1.0 - t));
        }
        if let Some(img) = &c.item.icon {
            ui.image_fit(img, at, alpha * t);
        }
        // The dot gives way to the bar when the app is focused.
        let running = ui.spring(("run", &id), !c.item.windows.is_empty() as u8 as f32, Spring::SNAPPY).clamp(0.0, 1.0);
        let hidden = c.item.windows.iter().all(|w| w.minimized);
        let dim = ui.toggle_t(("dim", &id), hidden);
        let f = ui.toggle_t(("focused", &id), c.item.focused);
        let dot = marker(edge, r, cx, 4.0 * running, 3.0 * running);
        let color = white(lerp(0.62, 0.34, dim)).mix(warn, if pulse > 0.0 { 1.0 } else { 0.0 });
        ui.fill(dot, 1.5, color.fade(alpha * (1.0 - f)));
    }

    /// Opens the preview after a moment; while one is open, moves it along at once.
    fn hovering(&mut self, ui: &mut Ui, i: usize, area: Rect, now: f64) {
        let it = &self.cells[i].item;
        if self.hover.id != it.id {
            self.hover = Hover { id: it.id.clone(), since: now, done: false };
        }
        let (open, sticky, same) = {
            let l = self.link.borrow();
            (l.open, l.sticky, l.app == it.id)
        };
        if self.hover.done || ui.input.down[0] || (open && (sticky || same)) {
            return;
        }
        let wait = if ui.input.drag_over {
            0.5
        } else if open {
            0.07
        } else {
            0.4
        } - (now - self.hover.since);
        if wait > 0.0 {
            return ui.repaint_after(wait);
        }
        self.hover.done = true;
        // Holding a file over an app brings it up, so that the file can be dropped there.
        if ui.input.drag_over {
            match it.windows.as_slice() {
                [] => return,
                [w] => return CMD.send(AppCmd::Focus(w.hwnd)),
                _ => {}
            }
        }
        let id = it.id.clone();
        self.show_preview(ui, &id, area, false);
    }

    fn show_preview(&mut self, ui: &mut Ui, id: &str, anchor: Rect, sticky: bool) {
        let mut l = self.link.borrow_mut();
        l.app = id.into();
        l.anchor = anchor;
        l.sticky = sticky;
        if l.open {
            ui.repaint();
        } else {
            drop(l);
            ui.cmd(Cmd::Popover(anchor, Box::new(Preview::new(self.link.clone()))));
        }
    }

    /// The bar under the focused app slides from one app to the next.
    fn step_focus(&mut self, dt: f32) -> bool {
        let f = self.cells.iter().find(|c| c.item.focused && !c.gone);
        if let Some(c) = f {
            if c.item.id != self.focused {
                self.focused.clone_from(&c.item.id);
                let from = if self.bar_on.v < 0.05 { 0.0 } else { self.bar_x - c.x.v };
                self.bar.iter_mut().for_each(|b| b.v += from);
                if self.bar_on.v < 0.05 {
                    self.bar = [Anim::at(-2.0), Anim::at(2.0)];
                }
            }
            self.bar_x = c.x.v;
            let (fast, slow) = (Spring { response: 0.22, damping: 0.95 }, Spring { response: 0.36, damping: 0.92 });
            let right = self.bar[0].v + self.bar[1].v < 0.0;
            self.bar[0].step(-7.0, if right { slow } else { fast }, dt);
            self.bar[1].step(7.0, if right { fast } else { slow }, dt);
        } else {
            self.focused.clear();
        }
        self.bar_on.step(f.is_some() as u8 as f32, Spring::SNAPPY, dt);
        // The edges stop moving on focus loss. Only the fade needs frames then.
        !self.bar_on.settled() || (f.is_some() && self.bar.iter().any(|b| !b.settled()))
    }

    fn focus_bar(&mut self, ui: &mut Ui, r: Rect, x0: f32, edge: Edge) {
        if self.step_focus(ui.dt) {
            ui.repaint();
        }
        let k = self.bar_on.v.clamp(0.0, 1.0);
        let (a, b) = (self.bar_x + self.bar[0].v, self.bar_x + self.bar[1].v);
        ui.fill(marker(edge, r, x0 + (a + b) * 0.5, (b - a).max(4.0), 3.0), 1.5, white(0.95 * k));
    }
}

/// Ids with `id` moved to position `to`.
fn reordered<'a>(items: &'a [AppItem], id: &str, to: usize) -> Vec<&'a str> {
    let mut v: Vec<&str> = items.iter().map(|a| a.id.as_str()).collect();
    if let Some(i) = v.iter().position(|x| *x == id) {
        let x = v.remove(i);
        v.insert(to.min(v.len()), x);
    }
    v
}

fn menu(a: &AppItem) -> Box<Menu> {
    let send = |f: fn(String) -> AppCmd| {
        let id = a.id.clone();
        move |_: &mut Ui, _: &mut State| CMD.send(f(id.clone()))
    };
    let n = a.windows.len();
    let mut v: Vec<Item> = vec![];
    for w in a.windows.iter().take(10) {
        let h = w.hwnd;
        let title = if w.title.is_empty() { &a.name } else { &w.title };
        v.push(Item::new("", title, move |_, _| CMD.send(AppCmd::Focus(h))).icon(a.icon.clone()));
    }
    if n > 0 {
        v.push(Item::separator());
    }
    v.push(Item::new(if n > 0 { icons::NEW_WINDOW } else { icons::OPEN }, if n > 0 { "New window" } else { "Open" }, send(AppCmd::NewInstance)));
    if a.can_elevate {
        v.push(Item::new(icons::ADMIN, "Run as administrator", send(AppCmd::RunAsAdmin)));
    }
    v.push(if a.pinned { Item::new(icons::UNPIN, "Unpin", send(AppCmd::Unpin)) } else { Item::new(icons::PIN, "Pin", send(AppCmd::Pin)) });
    if n > 0 {
        v.push(Item::separator());
        v.push(Item::new(icons::CLOSE, if n > 1 { "Close all" } else { "Close" }, send(AppCmd::CloseAll)));
        if let Some(cmd) = a.end_task() {
            v.push(Item::new(icons::STOP, "End task", move |_, _| CMD.send(cmd.clone())).danger());
        }
    }
    Menu::new(v)
}

impl Pill for AppsPill {
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        self.sync(ui, s);
        EDGE * 2.0 + s.apps.items.len() as f32 * PITCH
    }

    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let edge = s.cfg.edge;
        let mut r = edge.orient(r);
        // While the pill changes length, stay with its leading edge.
        if let Some(c) = ui.clip_rect() {
            r.x = edge.orient(c).x;
        }
        self.logo(ui, r, edge);
        let n = s.apps.items.len();
        let length = (r.w - EDGE * 2.0).max(0.0);
        let strip = rect(r.x + EDGE + PITCH * 0.5, r.y, length, r.h);
        let scroll = self.scroll(ui, strip, r, n, edge);
        // Centre of the first app.
        let x0 = strip.x + PITCH * 0.5 - scroll;
        self.dropped = self.drag.is_some();
        self.dragging(ui, s, x0);

        let max = (n as f32 * PITCH - strip.w).max(0.0);
        let fade = |v: f32| (v / 12.0).clamp(0.0, 1.0) * 16.0;
        // Room for the last icon to grow, and for the pill's rounded end.
        let view = edge.orient(rect(strip.x - 1.0, r.y - 2.0, strip.w + EDGE - PITCH * 0.5 + 1.0, r.h + 4.0));
        let fade = (view, fade(scroll).min(length * 0.3), (fade(max - scroll) * 1.5).min(length * 0.4));
        let l = Layer {
            clip: (max > 0.0 || scroll > 0.0).then_some((view, 0.0)),
            fade_x: (max > 0.0 && !edge.vertical()).then_some(fade),
            fade_y: (max > 0.0 && edge.vertical()).then_some(fade),
            ..Default::default()
        };
        ui.layer(l, |ui| {
            let top = self.drag.as_ref().map(|d| d.id.clone());
            let mut order: Vec<usize> = (0..self.cells.len()).collect();
            order.sort_by_key(|i| top.as_ref() == Some(&self.cells[*i].item.id));
            for i in order {
                self.cell(ui, i, r, x0, s);
            }
            self.focus_bar(ui, r, x0, edge);
        });
        if !self.cells.iter().any(|c| c.item.id == self.hover.id) {
            self.hover = Hover::default();
        }
        let away = ui.input.mouse.is_none_or(|(x, y)| !edge.orient(strip).contains(x, y));
        if away && self.drag.is_none() {
            self.hover = Hover::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losing_focus_mid_slide_stops_repainting_after_fade() {
        let mut pill = AppsPill::default();
        pill.cells.push(Cell {
            item: AppItem { id: "app".into(), focused: true, ..Default::default() },
            x: Anim::at(0.0),
            on: Anim::at(1.0),
            gone: false,
            bounce: None,
            flash: None,
        });
        let dt = 1.0 / 60.0;
        assert!(pill.step_focus(dt));
        pill.cells.clear();
        assert!(pill.step_focus(dt));
        for _ in 0..60 {
            pill.step_focus(dt);
        }
        assert!(!pill.step_focus(dt));
        assert_eq!(pill.bar_on.v, 0.0);
    }

    #[test]
    fn dragging_moves_one_app() {
        let items: Vec<AppItem> = ["a", "b", "c", "d"].iter().map(|i| AppItem { id: i.to_string(), ..Default::default() }).collect();
        assert_eq!(reordered(&items, "a", 2), ["b", "c", "a", "d"]);
        assert_eq!(reordered(&items, "d", 0), ["d", "a", "b", "c"]);
        assert_eq!(reordered(&items, "b", 9), ["a", "c", "d", "b"]);
        assert_eq!(reordered(&items, "x", 1), ["a", "b", "c", "d"]);
    }

    #[test]
    fn strip_fits_the_current_space_with_a_cut_icon() {
        let length = |n: f32| EDGE * 2.0 + n * PITCH;
        assert_eq!(fit(length(0.0), 0.0), length(0.0));
        assert_eq!(fit(length(30.0), 0.0), length(1.0));
        assert_eq!(fit(length(30.0), length(1.4)), length(1.4));
        assert_eq!(fit(length(10.0), length(10.2)), length(10.0));
        assert_eq!(fit(length(30.0), length(10.2)), length(9.4));
        assert_eq!(fit(length(30.0), length(30.0)), length(30.0));
    }

    #[test]
    fn side_icons_stay_upright_with_the_focus_mark_facing_inward() {
        for edge in [Edge::Left, Edge::Right] {
            let r = edge.orient(rect(10.0, 40.0, 52.0, 100.0));
            let icon = icon_rect(edge, r, 90.0, 20.0, 0.0);
            let bar = marker(edge, r, 90.0, 14.0, 3.0);
            assert_eq!(icon, rect(26.0, 80.0, 20.0, 20.0));
            assert_eq!((bar.w, bar.h, bar.cy()), (3.0, 14.0, 90.0));
            assert_eq!(bar.cx() > icon.cx(), edge == Edge::Left);
        }
    }
}
