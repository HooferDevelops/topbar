//! Notification-area icons: a few in the pill, the rest in a panel behind the chevron.
use super::{H, Pill, SLIDE};
use crate::config::Edge;
use crate::gfx::{Image, Layer, T, icons};
use crate::island::{Panel, View};
use crate::services::tray::{CMD, Click, Drag, IconPosition, Tray, TrayCmd, TrayIcon};
use crate::state::State;
use crate::ui::*;

const ICON: f32 = 18.0;
const STEP: f32 = 26.0;
const PAD: f32 = 12.0;
const CHEVRON: f32 = 20.0;

#[derive(Default)]
pub struct TrayPill {
    icons: Icons,
    edge: Edge,
    /// Follows the width the bar gives the pill, so the content does not shift when it changes.
    w: Anim,
    /// Where a dragged icon would go.
    gap: usize,
    arrow_x: Anim,
    /// Whether the chevron was on screen in the last frame.
    arrow: bool,
    watched: Vec<u64>,
}

/// Position in the pill under `at`, if it is there.
fn slot(s: &State, at: (f32, f32)) -> Option<usize> {
    if s.tray.collapsed {
        return None;
    }
    let d = s.tray.drag.as_ref()?;
    let edge = s.cfg.edge;
    let r = edge.orient(s.tray.pill);
    let (x, y) = edge.axes(at.0, at.1);
    let arrow = if d.from_pill { CHEVRON + 8.0 } else { 0.0 };
    let (start, end) = if edge.far() { (r.y - 8.0, edge.axes(s.screen.w, s.screen.h).1) } else { (0.0, r.bottom() + 8.0) };
    if !rect(r.x - 6.0, start, r.w + 12.0 - arrow, end - start).contains(x, y) {
        return None;
    }
    let n = s.tray.split().0.iter().filter(|i| i.key != d.key).count();
    Some((((x - r.x - PAD + 4.0) / STEP).max(0.0) as usize).min(n))
}

/// Follows the pointer with a dragged icon and drops it. Called by whichever side it came from.
pub fn drag(ui: &mut Ui, s: &mut State, pill: bool) {
    if s.tray.collapsed {
        s.tray.drag = None;
        return;
    }
    let mouse = ui.input.mouse;
    let Some(d) = s.tray.drag.as_mut().filter(|d| d.from_pill == pill) else { return };
    if let Some(m) = mouse {
        d.at = m;
    }
    if ui.input.down[0] {
        return;
    }
    let d = d.clone();
    let to = slot(s, d.at);
    s.tray.drag = None;
    if to.is_some() || d.from_pill {
        s.tray.place(d.key, to);
    }
    s.tray.landed = Some((d.key, d.at, ui.time));
    ui.repaint();
}

/// The dragged icon under the pointer.
pub fn ghost(ui: &mut Ui, s: &State) {
    let Some(d) = &s.tray.drag else { return };
    let Some(i) = s.tray.icons.iter().find(|i| i.key == d.key) else { return };
    let k = ui.spring_from(("ghost", d.key), 0.0, 1.0, Spring::SNAPPY);
    let r = rect(d.at.0, d.at.1, 0.0, 0.0).center(34.0 * k, 34.0 * k);
    // Beyond the bar there is nothing to draw on unless the panel is open.
    let edge = s.cfg.edge;
    let pill = edge.orient(s.tray.pill);
    let y = edge.axes(d.at.0, d.at.1).1;
    let past = if edge.far() { pill.y - y } else { y - pill.bottom() };
    let o = if s.tray.open { 1.0 } else { 1.0 - ((past + 6.0) / 16.0).clamp(0.0, 1.0) };
    ui.layer(Layer { opacity: o, ..Default::default() }, |ui| {
        ui.fill(r, 11.0, ui.theme.panel_top.mix(white(1.0), 0.14));
        image(ui, i.icon.as_ref(), d.at, 20.0);
    });
}

/// Draws an icon at its own size if that is close to `size`, which keeps small ones sharp.
fn image(ui: &mut Ui, img: Option<&Image>, c: (f32, f32), size: f32) {
    let r = rect(c.0, c.1, 0.0, 0.0).center(size, size);
    let Some(img) = img else { return ui.symbol(r, icons::APP, size, 0.9) };
    let k = ui.scale;
    let (w, h, px) = (img.w as f32, img.h as f32, size * k);
    if w == h && w <= px + 0.5 && w >= px * 0.75 {
        let at = |v: f32| (v * k - w * 0.5).round() / k;
        ui.image_fit(img, rect(at(c.0), at(c.1), w / k, h / k), 1.0);
    } else {
        ui.image_fit(img, r, 1.0);
    }
}

struct Placed {
    icon: TrayIcon,
    x: Anim,
    y: Anim,
    on: Anim,
    gone: bool,
}

/// Icons that move to their places, fade in and out, and react to the pointer.
#[derive(Default)]
pub struct Icons {
    items: Vec<Placed>,
    hover: Hover,
    /// Icon that got a double click; the release that ends it is not another click.
    double: u64,
}

const MOVE: Spring = Spring { response: 0.30, damping: 0.84 };

impl Icons {
    pub fn reset(&mut self) {
        *self = Icons::default();
    }

    /// `want` and `cell` are in row coordinates for the pill, ordinary x/y for the panel.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &mut Ui, s: &mut State, r: Rect, want: &[(TrayIcon, (f32, f32))], cell: (f32, f32), size: f32, sel: Option<u64>, pill: bool) {
        let edge = if pill { s.cfg.edge } else { Edge::Top };
        let cell = edge.axes(cell.0, cell.1);
        let first = self.items.is_empty();
        let dragged = s.tray.drag.as_ref().map_or(0, |d| d.key);
        for i in &mut self.items {
            i.gone = true;
        }
        for (icon, (x, y)) in want {
            let landed = s.tray.landed.filter(|l| l.0 == icon.key && ui.time - l.2 < 0.1).map(|l| l.1);
            if let Some(i) = self.items.iter_mut().find(|i| i.icon.key == icon.key) {
                i.icon.clone_from(icon);
                i.gone = false;
                (i.x.target, i.y.target) = (*x, *y);
            } else {
                self.items.push(Placed { icon: icon.clone(), x: Anim::at(*x), y: Anim::at(*y), on: Anim::at(first as u8 as f32), gone: false });
            }
            if let Some(at) = landed
                && let Some(i) = self.items.iter_mut().find(|i| i.icon.key == icon.key)
            {
                (i.x.v, i.y.v) = edge.axes(at.0 - r.x, at.1 - r.y);
                i.on.jump(1.0);
            }
        }
        let dt = ui.dt;
        self.items.retain_mut(|i| {
            if i.icon.key == dragged {
                i.on.jump(0.0);
            } else {
                i.on.step(!i.gone as u8 as f32, Spring::SNAPPY, dt);
            }
            let (x, y) = (i.x.target, i.y.target);
            i.x.step(x, MOVE, dt);
            i.y.step(y, MOVE, dt);
            if !(i.x.settled() && i.y.settled() && i.on.settled()) {
                ui.repaint();
            }
            !i.gone || i.on.v > 0.01
        });

        let mut over = None;
        let mut items = std::mem::take(&mut self.items);
        for i in &mut items {
            let (x, y) = edge.axes(i.x.v, i.y.v);
            let c = (r.x + x, r.y + y);
            let key = i.icon.key;
            let area = rect(c.0, c.1, 0.0, 0.0).center(cell.0, cell.1);
            let q = if i.gone { Response::default() } else { ui.interact(("icon", key), area) };
            let on = i.on.v.clamp(0.0, 1.0);
            let bg = area.center(cell.0.min(cell.1), cell.0.min(cell.1));
            let lit = ui.toggle_t(("sel", key), sel == Some(key)).max(q.hover_t);
            ui.fill(bg, 9.0, white(0.10 * lit * on));
            if on > 0.0 {
                let z = (0.6 + 0.4 * i.on.v) * (1.0 - 0.10 * q.press_t);
                ui.layer(Layer { opacity: on, blur: (1.0 - on) * 3.0, scale: (z, c.0, c.1), ..Default::default() }, |ui| image(ui, i.icon.icon.as_ref(), c, size));
            }
            let icon = bg.center(size, size);
            if q.hovered && dragged == 0 {
                over = Some((i.icon.clone(), bg, position(s, icon)));
            }
            if sel == Some(key) && !i.gone {
                if ui.key(vk::ENTER) {
                    CMD.send(TrayCmd::Click(key, Click::Left, position(s, icon)));
                }
                if ui.key(vk::MENU) {
                    CMD.send(TrayCmd::Click(key, Click::Right, position(s, icon)));
                }
            }
            self.act(ui, s, &q, &i.icon, icon, pill);
        }
        self.items = items;
        if !ui.input.down[0] {
            self.double = 0;
        }
        self.hover.update(ui, over);
    }

    fn act(&mut self, ui: &mut Ui, s: &mut State, q: &Response, icon: &TrayIcon, at: Rect, pill: bool) {
        let key = icon.key;
        let click = |s: &State, b| CMD.send(TrayCmd::Click(key, b, position(s, at)));
        if q.double_clicked {
            click(s, Click::Double);
            self.double = key;
        }
        if q.clicked && self.double != key && s.tray.drag.is_none() {
            click(s, Click::Left);
        }
        if q.middle_clicked {
            click(s, Click::Middle);
        }
        if q.right_clicked {
            if ui.input.ctrl {
                let pinned = pill || (s.tray.collapsed && s.tray.full_split().0.iter().any(|i| i.key == key));
                let (glyph, label) = if pinned { (icons::UNPIN, "Unpin") } else { (icons::PIN, "Pin") };
                let item = Item::new(glyph, label, move |_, s| s.tray.place(key, (!pinned).then_some(usize::MAX)));
                ui.cmd(Cmd::Popover(at, Menu::new(vec![item])));
            } else {
                click(s, Click::Right);
            }
        }
        if q.held && !s.tray.collapsed && s.tray.drag.is_none() && q.drag.0.hypot(q.drag.1) > 6.0 {
            s.tray.drag = Some(Drag { key, at: ui.input.mouse.unwrap_or_default(), from_pill: pill });
            ui.repaint();
        }
    }
}
/// Programs open their menus on the side of the icon facing the workspace.
fn position(s: &State, r: Rect) -> IconPosition {
    let edge = s.cfg.edge;
    let (dx, dy) = edge.inward(edge.orient(r).h * 0.5);
    let anchor = s.screen.to_px(r.cx() + dx, r.cy() + dy);
    let origin = s.screen.to_px(r.x, r.y);
    let (right, bottom) = s.screen.to_px(r.right(), r.bottom());
    IconPosition { anchor, origin, size: (right - origin.0, bottom - origin.1) }
}

/// Shows the tip of the icon under the pointer after a moment, and at once for the next one.
#[derive(Default)]
struct Hover {
    key: u64,
    since: f64,
    done: bool,
    /// The program was asked to show its own popup, at this position.
    popup: Option<IconPosition>,
    warm: f64,
}

impl Hover {
    fn update(&mut self, ui: &mut Ui, over: Option<(TrayIcon, Rect, IconPosition)>) {
        let key = over.as_ref().map_or(0, |o| o.0.key);
        if key != self.key {
            if let Some(at) = self.popup.take() {
                CMD.send(TrayCmd::Popup(self.key, false, at));
            }
            if self.done {
                self.warm = ui.time + 0.3;
            }
            (self.key, self.since, self.done) = (key, ui.time, false);
            CMD.send(TrayCmd::Point(over.as_ref().map(|(_, _, at)| (key, *at))));
        }
        let Some((icon, r, at)) = over else { return };
        if ui.input.down.contains(&true) || ui.input.released.contains(&true) {
            // Whoever clicks does not need the tip any more.
            (self.done, self.warm) = (true, 0.0);
        }
        if self.done {
            return;
        }
        let left = if ui.time < self.warm { 0.0 } else { self.since + 0.5 - ui.time };
        if left > 0.0 {
            return ui.repaint_after(left);
        }
        self.done = true;
        if icon.popup {
            self.popup = Some(at);
            CMD.send(TrayCmd::Popup(icon.key, true, at));
        } else if !icon.tip.is_empty() {
            ui.cmd(Cmd::Popover(r, Box::new(Tip { key: icon.key, anchor: r, left: None })));
        }
    }
}

struct Tip {
    key: u64,
    anchor: Rect,
    /// When the pointer left the icon.
    left: Option<f64>,
}

const HEAD: T = T::new(12.5).semibold();
const BODY: T = T::new(12.0).medium().dim();
const TIP_W: f32 = 260.0;

fn tip(s: &State, key: u64) -> Option<(String, String)> {
    let t = &s.tray.icons.iter().find(|i| i.key == key)?.tip;
    let (a, b) = t.split_once('\n').unwrap_or((t, ""));
    Some((a.into(), b.trim().into()))
}

impl View for Tip {
    fn passive(&self) -> bool {
        true
    }
    fn inert(&self) -> bool {
        true
    }
    fn size(&mut self, ui: &mut Ui, s: &State) -> (f32, f32) {
        let (a, b) = tip(s, self.key).unwrap_or_default();
        let (w, h) = ui.measure(&a, HEAD.wrap(3), TIP_W);
        let (w2, h2) = if b.is_empty() { (0.0, 0.0) } else { ui.measure(&b, BODY.wrap(6), TIP_W) };
        let gap = if b.is_empty() { 0.0 } else { 2.0 };
        (w.max(w2).ceil() + 24.0, (h + gap + h2).ceil() + 14.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let t = tip(s, self.key);
        let over = ui.input.mouse.is_some_and(|(x, y)| self.anchor.inset(-3.0).contains(x, y));
        if over {
            self.left = None;
        } else if self.left.is_none() {
            self.left = Some(ui.time);
        }
        // A short grace period lets the next icon's tip take over without a flicker.
        let gone = self.left.is_some_and(|t| ui.time - t > 0.12);
        if t.is_none() || gone || ui.input.pressed.contains(&true) {
            ui.cmd(Cmd::ClosePopover);
        } else if self.left.is_some() {
            ui.repaint_after(0.13);
        }
        let Some((a, b)) = t else { return };
        let mut r = r.inset_xy(12.0, 7.0);
        let h = ui.measure(&a, HEAD.wrap(3), TIP_W).1;
        ui.text(r.cut_top(h), &a, HEAD.wrap(3).top());
        r.cut_top(2.0);
        ui.text(r, &b, BODY.wrap(6).top());
    }
}

impl TrayPill {
    /// Measure before collapsing so the next frame starts with the same ideal length.
    fn full_layout(&self, t: &Tray) -> (usize, bool, bool) {
        let (a, b) = t.full_split();
        let d = t.drag.as_ref().filter(|_| !t.collapsed);
        let key = d.map_or(0, |d| d.key);
        let n = a.iter().filter(|i| i.key != key).count();
        // While its icon is carried around the pill keeps its size.
        let gap = d.is_some_and(|d| d.from_pill || self.gap != usize::MAX);
        (n + gap as usize, gap, !b.is_empty() || d.is_some_and(|d| d.from_pill))
    }
}

impl Pill for TrayPill {
    fn visible(&self, s: &State) -> bool {
        s.cfg.tray && !s.tray.icons.is_empty()
    }
    fn width(&mut self, _ui: &mut Ui, s: &State) -> f32 {
        if let Some(d) = &s.tray.drag {
            let at = slot(s, d.at);
            if at.is_some() || !d.from_pill {
                self.gap = at.unwrap_or(usize::MAX);
            } else if self.gap == usize::MAX {
                self.gap = s.tray.full_split().0.iter().position(|i| i.key == d.key).unwrap_or(0);
            }
        } else {
            self.gap = usize::MAX;
        }
        let (n, _, more) = self.full_layout(&s.tray);
        if n == 0 { H } else { PAD * 2.0 - (STEP - ICON) + n as f32 * STEP + more as u8 as f32 * CHEVRON }
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        s.tray.pill = r;
        let q = ui.interact("open", r);
        let edge = s.cfg.edge;
        let r = edge.orient(r);
        if edge != self.edge {
            self.icons.hover.update(ui, None);
            self.icons.reset();
            self.arrow = false;
            self.edge = edge;
            self.w.jump(r.w);
        } else if self.w.v == 0.0 {
            self.w.jump(r.w);
        }
        self.w.step(r.w, SLIDE, ui.dt);
        let (n, gap, more) = if s.tray.collapsed { (0, false, true) } else { self.full_layout(&s.tray) };
        let base = r.offset((r.w - self.w.v) * 0.5, 0.0);

        // Fading out with nothing left: keep the last picture.
        if !s.tray.icons.is_empty() {
            let key = s.tray.drag.as_ref().map_or(0, |d| d.key);
            let (a, b) = s.tray.split();
            let watch: Vec<u64> = a.iter().chain(b.iter().filter(|_| s.tray.open)).map(|i| i.key).collect();
            let mut want: Vec<TrayIcon> = a.into_iter().filter(|i| i.key != key).cloned().collect();
            let hole = if gap { self.gap } else { usize::MAX };
            let want: Vec<_> = want.drain(..).enumerate().map(|(i, t)| (t, (PAD + ICON * 0.5 + (i + (i >= hole) as usize) as f32 * STEP, r.h * 0.5))).collect();
            if watch != self.watched {
                self.watched.clone_from(&watch);
                CMD.send(TrayCmd::Watch(watch));
            }
            self.icons.show(ui, s, edge.orient(base), &want, (STEP, r.h), ICON, None, true);
        }

        let on = ui.toggle_t("more", more);
        let x = if n == 0 { H * 0.5 } else { PAD + n as f32 * STEP + 6.0 };
        if !std::mem::replace(&mut self.arrow, on > 0.01) {
            self.arrow_x.jump(x);
        }
        self.arrow_x.step(x, MOVE, ui.dt);
        if !self.arrow_x.settled() || !self.w.settled() {
            ui.repaint();
        }
        if on > 0.01 {
            let (cx, cy) = (base.x + self.arrow_x.v, r.cy());
            let hit = edge.orient(rect(cx - 13.0, r.y, 13.0 + 17.0, r.h));
            let p = if n == 0 {
                q
            } else if more {
                ui.interact("arrow", hit)
            } else {
                Response::default()
            };
            let aim = s.tray.drag.as_ref().is_some_and(|d| d.from_pill && hit.contains(d.at.0, d.at.1));
            let aim = ui.toggle_t("aim", aim);
            let centre = edge.axes(cx, cy);
            ui.circle(centre.0, centre.1, 11.0, white((0.10 * p.hover_t + 0.06 * p.press_t).max(0.22 * aim) * on));
            let t = ui.spring("flip", s.tray.open as u8 as f32, Spring::SNAPPY);
            let y = lerp(2.0, -2.0, t) * if edge.far() { -1.0 } else { 1.0 };
            let c = white(lerp(0.60, 0.95, p.hover_t.max(aim)) * on);
            ui.line(edge.axes(cx - 4.0, cy - y), edge.axes(cx, cy + y), 1.6, c);
            ui.line(edge.axes(cx, cy + y), edge.axes(cx + 4.0, cy - y), 1.6, c);
            if (p.clicked || q.clicked) && s.tray.drag.is_none() {
                ui.cmd(Cmd::Toggle(Panel::Tray));
            }
        }
        if !s.tray.open {
            ghost(ui, s);
        }
        drag(ui, s, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::state::Screen;

    #[test]
    fn collapsed_tray_measures_full_length_but_never_accepts_drops() {
        let mut s = State::empty(Config::default().into());
        s.tray = crate::services::tray::demo();
        s.tray.pill = rect(100.0, 10.0, H, H);
        let pill = TrayPill::default();
        let full = pill.full_layout(&s.tray);
        assert_eq!(full, (3, false, true));
        s.tray.collapsed = true;
        let at = (117.0, 27.0);
        s.tray.drag = Some(Drag { key: 4, at, from_pill: false });
        assert_eq!(pill.full_layout(&s.tray), full);
        assert_eq!(slot(&s, at), None);
    }

    #[test]
    fn tray_drop_follows_the_row_and_reaches_the_screen_edge() {
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            let mut s = State::empty(Config { edge, ..Default::default() }.into());
            s.screen = Screen { w: 1000.0, h: 800.0, ..Default::default() };
            s.tray = crate::services::tray::demo();
            s.tray.pill = edge.place(s.screen, 100.0, crate::bar::TOP, 114.0, edge.thickness());
            s.tray.drag = Some(Drag { key: 4, at: (0.0, 0.0), from_pill: false });
            let y = if edge.far() { edge.axes(s.screen.w, s.screen.h).1 - 1.0 } else { 0.0 };
            assert_eq!(slot(&s, edge.axes(110.0, y)), Some(0));
            assert_eq!(slot(&s, edge.axes(110.0 + STEP, y)), Some(1));
            assert_eq!(slot(&s, edge.axes(110.0, 400.0)), None);
        }
    }

    #[test]
    fn native_menu_anchors_face_the_workspace() {
        for (edge, point) in [(Edge::Top, (-80, 90)), (Edge::Bottom, (-80, 50)), (Edge::Left, (-60, 70)), (Edge::Right, (-100, 70))] {
            let mut s = State::empty(Config { edge, ..Default::default() }.into());
            s.screen = Screen { origin: (-120, 10), scale: 2.0, ..Default::default() };
            let at = position(&s, rect(10.0, 20.0, 20.0, 20.0));
            assert_eq!(at.anchor, point);
            assert_eq!(at.origin, (-100, 50));
            assert_eq!(at.size, (40, 40));
        }
    }
}
