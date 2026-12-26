//! Pills on either side of the island. The island pushes them outwards as it grows.
pub mod ai;
pub mod apps;
pub mod clocks;
pub mod cpu;
mod edge;
pub mod edit;
pub mod github;
pub mod preview;
pub mod quick;
pub mod ram;
pub mod status;
pub mod tray;
pub mod wallpaper;
pub(crate) mod widget;

use crate::config::Edge;
use crate::gfx::{Layer, Shape, T, icons};
use crate::state::State;
use crate::ui::*;

pub const TOP: f32 = 10.0;
pub const H: f32 = 34.0;
pub const SIDE_W: f32 = 52.0;
/// Between pills of one group.
const GAP: f32 = 8.0;
/// Between groups, and next to the island.
const GROUP_GAP: f32 = 15.0;
const MARGIN: f32 = 12.0;
/// Slightly slower than the island, so neighbours briefly stick to it when it grows.
const SLIDE: Spring = Spring { response: 0.40, damping: 0.80 };

/// A bar item. Horizontal pills are `H` tall, sidebar pills are `SIDE_W` wide.
/// A right click that leads to no command opens the bar's own menu. After handling one without
/// a command, set `ui.input.released[1] = false`.
pub trait Pill {
    /// Hidden pills animate away and take no space.
    fn visible(&self, _s: &State) -> bool {
        true
    }
    /// Length along the bar, including padding.
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32;
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State);
}

fn make(id: &str) -> Option<Box<dyn Pill>> {
    Some(match id {
        "ram" => Box::new(ram::Ram),
        "cpu" => Box::new(cpu::Cpu),
        "ai" => Box::new(ai::AiPill),
        "status" => Box::new(status::Status),
        "apps" => Box::new(apps::AppsPill::default()),
        "wallpaper" => Box::new(wallpaper::WallpaperPill::default()),
        "github" => Box::new(github::GithubPill),
        "clocks" => Box::new(clocks::Clocks::default()),
        "tray" => Box::new(tray::TrayPill::default()),
        "quick" => Box::new(quick::QuickPill),
        _ if id.starts_with("mod.") => Box::new(widget::WidgetPill::new(id)),
        _ => return None,
    })
}

/// Every pill id, for settings.
pub const IDS: [(&str, &str); 10] = [
    ("ram", "Memory"),
    ("cpu", "Processor"),
    ("ai", "AI usage"),
    ("status", "Weather, battery"),
    ("apps", "Apps"),
    ("wallpaper", "Wallpaper"),
    ("github", "GitHub"),
    ("clocks", "World clocks"),
    ("tray", "Tray"),
    ("quick", "Quick settings"),
];

struct Slot {
    id: String,
    pill: Box<dyn Pill>,
    side: usize,
    new_group: bool,
    /// Distance of the inner edge from the island centre.
    x: Anim,
    w: Anim,
    /// Gap and length at rest, if visible.
    measured: Option<(f32, f32)>,
    depth: f32,
    /// 0 hidden .. 1 shown
    on: Anim,
    target: Rect,
    now: Rect,
    /// 0 in the bar .. 1 held by the pointer
    lift: f32,
}

impl Slot {
    fn new(id: &str, pill: Box<dyn Pill>, side: usize, new_group: bool) -> Slot {
        Slot {
            id: id.into(),
            pill,
            side,
            new_group,
            x: Anim::at(-1.0),
            w: Anim::at(0.0),
            measured: None,
            depth: H,
            on: Anim::at(0.0),
            target: Rect::default(),
            now: Rect::default(),
            lift: 0.0,
        }
    }
    fn shape(&self, th: Theme) -> Shape {
        let (r, k) = (self.now, 1.0 + 0.05 * self.lift);
        Shape {
            rect: r.center(r.w * k, r.h * k),
            radius: radius(r) * k,
            opacity: self.on.v.clamp(0.0, 1.0),
            shadow: 0.4 * self.lift.clamp(0.0, 1.0),
            top: th.pill,
            bottom: th.pill,
            ..Default::default()
        }
    }
    fn paint(&mut self, ui: &mut Ui, s: &mut State, live: bool) {
        let on = self.on.v.clamp(0.0, 1.0);
        if on < 0.01 {
            return;
        }
        let r = self.now;
        // While the width changes, content keeps its place at the edge facing the island.
        let d = (self.w.v - self.w.target) * if self.side == 0 { 0.5 } else { -0.5 };
        let edge = s.cfg.edge;
        let inner = edge.orient(edge.orient(r).center(self.w.target, self.depth).offset(d, 0.0));
        let off = on < 0.5 || !live;
        if off {
            ui.set_disabled(true);
        }
        let l = Layer {
            opacity: on,
            blur: (1.0 - on) * 6.0,
            clip: ((self.w.v - self.w.target).abs() > 0.5 || on < 1.0).then_some((r, radius(r))),
            scale: (1.0 + 0.05 * self.lift, r.cx(), r.cy()),
            ..Default::default()
        };
        ui.layer(l, |ui| {
            if self.lift > 0.01 {
                ui.fill(r, radius(r), ui.theme.pill.alpha(self.lift.clamp(0.0, 1.0)));
            }
            if s.edit_bar && !self.pill.visible(s) {
                if edge.vertical() {
                    ui.symbol(inner, crate::island::settings::glyph(&self.id, s), 16.0, 0.7);
                } else {
                    ui.text(inner, self.name(), NAME.center());
                }
            } else {
                ui.scope(("pill", &self.id), |ui| self.pill.ui(ui, inner, s));
            }
        });
        if off {
            ui.set_disabled(false);
        }
    }
    /// Edit mode: the whole pill can be grabbed, and has a button to remove it.
    fn handles(&self, ui: &mut Ui, s: &State, editing: f32) -> Option<edit::Drag> {
        let r = self.now;
        let mut grabbed = None;
        if s.edit_bar {
            let q = ui.interact(("grab", &self.id), r);
            if q.held && q.drag.0.hypot(q.drag.1) > 3.0 {
                let (x, y) = ui.input.mouse.unwrap_or_default();
                grabbed = Some(edit::Drag::new(&self.id, (x - q.drag.0 - r.x, y - q.drag.1 - r.y)));
            }
        }
        let k = editing * (1.0 - self.lift).clamp(0.0, 1.0) * self.on.v.clamp(0.0, 1.0);
        let b = remove_badge(r);
        let q = if s.edit_bar && k > 0.5 { ui.interact(("remove", &self.id), b) } else { Response::default() };
        ui.circle(b.cx(), b.cy(), 8.0 * k + q.hover_t, white(0.92).mix(ui.theme.bad, q.hover_t).fade(k));
        ui.icon(b, icons::CLOSE, 7.0 * k, black(0.85 * k));
        if q.clicked {
            edit::remove(&self.id);
        }
        grabbed
    }
    /// Stand-in for a pill with nothing to show, while editing.
    fn name(&self) -> &'static str {
        IDS.iter().find(|i| i.0 == self.id).map_or("", |i| i.1)
    }
}

const NAME: T = T::new(13.5).semibold().dim();

pub fn remove_badge(r: Rect) -> Rect {
    rect(r.right() - 14.0, r.y - 4.0, 16.0, 16.0)
}

pub fn radius(r: Rect) -> f32 {
    r.w.min(r.h) * 0.5
}

/// Distance to each end from the selected centre, and the island's offset from it.
#[derive(Clone, Copy)]
struct Span {
    ends: [f32; 2],
    offset: f32,
}

impl Span {
    fn overflow(self, room: f32) -> f32 {
        let [a, b] = self.ends;
        (a - room).max(0.0) + (b - room).max(0.0)
    }

    /// A longer item can grow at either end, or equally at both ends when centred.
    fn available(self, full: Self, room: f32, min: f32, ideal: f32) -> f32 {
        let mut length = ideal;
        for (a, b) in self.ends.into_iter().zip(full.ends) {
            if b > a && b > room {
                length = length.min(min + (room - a) * (ideal - min) / (b - a));
            }
        }
        length.max(min).floor()
    }

    fn center(self, mid: f32, half: f32) -> f32 {
        // If centring an outer pill would cut off the other end, move just enough to fit.
        let room = mid - MARGIN;
        let [a, b] = self.ends;
        let shift = if a + b <= 2.0 * room { (a - room).max(0.0) - (b - room).max(0.0) } else { (a - b) * 0.5 };
        // Keep an expanded panel fully on screen even when an outer pill is the anchor.
        let limit = (room - half).max(0.0);
        mid + (self.offset + shift).clamp(-limit, limit)
    }
}

#[derive(Default)]
pub struct Bar {
    sides: [Vec<Slot>; 2],
    /// Removed pills on their way out.
    leaving: Vec<Slot>,
    drag: Option<edit::Drag>,
    /// 0 normal .. 1 edit mode
    editing: f32,
    built: (Vec<String>, Vec<String>),
    started: bool,
    edge: Edge,
    center: Anim,
    fade: [Anim; 2],
}

impl Bar {
    fn build(&mut self, s: &State) {
        if self.started && self.built.0 == s.cfg.left && self.built.1 == s.cfg.right {
            return;
        }
        let key = (s.cfg.left.clone(), s.cfg.right.clone());
        let mut old: Vec<Slot> = self.sides.iter_mut().flat_map(std::mem::take).chain(std::mem::take(&mut self.leaving)).collect();
        for (i, ids) in [&key.0, &key.1].into_iter().enumerate() {
            let mut group = false;
            let it: Box<dyn Iterator<Item = &String>> = if i == 0 { Box::new(ids.iter().rev()) } else { Box::new(ids.iter()) };
            for id in it {
                if id == "|" {
                    group = true;
                    continue;
                }
                if self.sides.iter().flatten().any(|s| &s.id == id) {
                    continue;
                }
                let held = self.drag.as_ref().is_some_and(|d| &d.id == id);
                let slot = if let Some(p) = old.iter().position(|o| &o.id == id) {
                    let mut o = old.remove(p);
                    if o.side != i && !held {
                        // Fades out where it was and in where it goes.
                        let pill = make(id).map(|p| std::mem::replace(&mut o.pill, p));
                        let Some(pill) = pill else { continue };
                        old.push(o);
                        Slot::new(id, pill, i, group)
                    } else {
                        Slot { side: i, new_group: group, ..o }
                    }
                } else {
                    let Some(pill) = make(id) else { continue };
                    Slot::new(id, pill, i, group)
                };
                self.sides[i].push(slot);
                group = false;
            }
        }
        old.retain(|o| o.on.v > 0.01);
        self.leaving = old;
        self.built = key;
    }

    /// Follows the pointer while a pill is dragged in edit mode.
    fn follow(&mut self, ui: &mut Ui, s: &State, island: f32) -> Option<(String, Rect)> {
        let d = self.drag.as_ref()?;
        let (true, true, Some((mx, my))) = (s.edit_bar, ui.input.down[0], ui.input.mouse) else {
            self.drag.take()?.finish();
            ui.repaint();
            return None;
        };
        let sl = self.sides.iter().flatten().find(|sl| sl.id == d.id)?;
        let edge = s.cfg.edge;
        let (along, across) = edge.axes(mx - d.grab.0, my - d.grab.1);
        let mut r = edge.orient(edge.place(s.screen, along, TOP, sl.w.target, sl.depth));
        let sign = if edge.far() { -1.0 } else { 1.0 };
        r.y += ((across - r.y) * 0.3 * sign).clamp(-6.0, 14.0) * sign;
        let distance = r.cx() - self.center.v;
        d.place((distance >= 0.0) as usize, distance.abs(), island * 0.5, |id| self.sides.iter().flatten().find(|sl| sl.id == id)?.measured.map(|(_, w)| w));
        Some((d.id.clone(), edge.orient(r)))
    }

    fn span(&self, half: f32, chosen: &str) -> Span {
        let mut offset = 0.0;
        let mut ends = [half; 2];
        for (i, side) in self.sides.iter().enumerate() {
            for sl in side {
                if let Some((gap, w)) = sl.measured {
                    ends[i] += gap + w;
                    if sl.id == chosen {
                        let distance = ends[i] - w * 0.5;
                        offset = if i == 0 { distance } else { -distance };
                    }
                }
            }
        }
        if chosen == "bar" {
            offset = (ends[0] - ends[1]) * 0.5;
        }
        Span { ends: [ends[0] - offset, ends[1] + offset], offset }
    }

    fn length(&mut self, id: &str) -> Option<&mut f32> {
        self.sides.iter_mut().flatten().find(|sl| sl.id == id)?.measured.as_mut().map(|(_, w)| w)
    }

    /// Only shorten a pill if it frees space on the crowded side of the anchor.
    fn condense(&mut self, s: &mut State, half: f32, room: f32, chosen: &str) -> Span {
        let mut span = self.span(half, chosen);
        let mut excess = span.overflow(room);
        if excess == 0.0 {
            return span;
        }
        let vertical = s.cfg.edge.vertical();
        let cpu = if vertical { H } else { ram::COMPACT };
        let sizes = [
            ("github", if vertical { H } else { 68.0 }),
            ("clocks", H),
            ("ram", cpu),
            ("cpu", cpu),
            ("ai", if vertical { H } else { ai::COMPACT }),
            ("status", if vertical { status::compact(s).max(H) } else { f32::INFINITY }),
            ("tray", H),
        ];
        for (id, short) in sizes {
            let Some(length) = self.length(id) else { continue };
            if *length <= short {
                continue;
            }
            let old = std::mem::replace(length, short);
            let smaller = self.span(half, chosen);
            let remaining = smaller.overflow(room);
            if remaining >= excess {
                if let Some(w) = self.length(id) {
                    *w = old;
                }
            } else {
                s.tray.collapsed |= id == "tray";
                span = smaller;
                excess = remaining;
                if excess == 0.0 {
                    break;
                }
            }
        }
        span
    }

    /// Fit the pills, the closed island and the scrollable app strip around the selected centre.
    pub fn measure(&mut self, ui: &mut Ui, s: &mut State, ideal: f32, minimum: f32) -> f32 {
        self.build(s);
        let mut half = ideal * 0.5;
        let edge = s.cfg.edge;
        for side in &mut self.sides {
            let mut group = true;
            for sl in side {
                group |= sl.new_group;
                let shown = sl.pill.visible(s);
                sl.measured = None;
                if !shown && (!s.edit_bar || sl.id.starts_with("mod.")) {
                    continue;
                }
                let mut length = if shown {
                    ui.scope(("pill", &sl.id), |ui| sl.pill.width(ui, s)).ceil()
                } else if edge.vertical() {
                    40.0
                } else {
                    24.0 + ui.text_w(sl.name(), NAME)
                };
                sl.depth = edge.thickness();
                // Native widgets supply their own fixed horizontal canvas.
                if edge.vertical() && s.mods.get(&sl.id).is_some_and(|w| w.native.is_some()) {
                    sl.depth = length;
                    length = H;
                }
                let gap = if group { GROUP_GAP } else { GAP };
                group = false;
                sl.measured = Some((gap, length));
            }
        }

        let room = edge.middle(s.screen) - MARGIN;
        let cfg = s.cfg.clone();
        let chosen = cfg.center.as_str();
        let apps = self.length("apps").map(|w| {
            let full = *w;
            *w = full.min(apps::PREFERRED);
            full
        });
        s.tray.collapsed = false;
        let mut span = self.condense(s, half, room, chosen);
        if span.overflow(room) > 0.0
            && let Some(w) = self.length("apps")
        {
            *w = apps::fit(*w, 0.0);
            span = self.span(half, chosen);
        }
        if span.overflow(room) > 0.0 && !s.edit_bar {
            for (gap, _) in self.sides.iter_mut().flatten().filter_map(|sl| sl.measured.as_mut()) {
                *gap = if *gap == GROUP_GAP { GAP } else { GAP * 0.5 };
            }
            span = self.span(half, chosen);
        }
        if minimum < ideal && span.overflow(room) > 0.0 {
            let short = self.span(minimum * 0.5, chosen);
            half = short.available(span, room, minimum, ideal) * 0.5;
            span = self.span(half, chosen);
        }
        // If the anchor must shift, the opposite group may need to give up space too.
        if span.ends[0] + span.ends[1] > 2.0 * room {
            self.condense(s, half, room, "bar");
            span = self.span(half, chosen);
        }
        if let Some(ideal) = apps
            && let Some(length) = self.length("apps")
        {
            let min = std::mem::replace(length, ideal);
            let available = span.available(self.span(half, chosen), room, min, ideal);
            if let Some(length) = self.length("apps") {
                *length = apps::fit(ideal, available);
            }
        }
        half * 2.0
    }

    /// Returns the island's centre along the bar.
    pub fn layout(&mut self, ui: &mut Ui, s: &mut State, (compact, island, island_now): (f32, f32, f32), shapes: &mut Vec<Shape>) -> f32 {
        let edge = s.cfg.edge;
        let first = !self.started || edge != self.edge;
        self.edge = edge;
        self.started = true;
        let span = self.span(compact * 0.5, &s.cfg.center);
        let center = span.center(edge.middle(s.screen), island * 0.5);
        if first {
            self.center.jump(center);
            self.drag = None;
            self.leaving.clear();
        }
        if self.drag.is_none() {
            self.center.step(center, SLIDE, ui.dt);
            if !self.center.settled() {
                ui.repaint();
            }
        }
        let c = self.center.v;
        let held = self.follow(ui, s, island);
        let editing = ui.toggle_t("edit", s.edit_bar);
        self.editing = editing;
        if s.edit_bar {
            ui.repaint();
        }
        let time = ui.time as f32;
        let dt = ui.dt;
        for (i, side) in self.sides.iter_mut().enumerate() {
            let mut distance = island * 0.5;
            let mut near = true;
            for sl in side.iter_mut() {
                let vis = sl.measured.is_some();
                let (gap, w) = sl.measured.unwrap_or((GAP, sl.w.target));
                let x = distance + gap;
                if first || sl.x.v < 0.0 {
                    sl.x.jump(x);
                    sl.w.jump(w);
                    if first {
                        sl.on.jump(vis as u8 as f32);
                    }
                }
                sl.x.step(x, SLIDE, dt);
                if near {
                    sl.x.v = sl.x.v.max(island_now * 0.5 + 3.0);
                }
                sl.w.step(w, SLIDE, dt);
                sl.on.step(vis as u8 as f32, Spring::SNAPPY, dt);
                if !(sl.x.settled() && sl.w.settled() && sl.on.settled()) {
                    ui.repaint();
                }
                let place = |x: f32, w: f32| edge.place(s.screen, if i == 0 { c - x - w } else { c + x }, TOP, w, sl.depth);
                sl.target = if vis { place(x, w) } else { Rect::default() };
                let on = sl.on.v.clamp(0.0, 1.0);
                let k = 0.6 + 0.4 * sl.on.v;
                sl.now = place(sl.x.v + sl.w.v * (1.0 - k) * 0.5, sl.w.v * k);
                if editing > 0.0 {
                    let up = held.as_ref().filter(|h| h.0 == sl.id).map(|h| h.1);
                    if let Some(r) = up {
                        let q = edge.orient(r);
                        sl.x.jump(if i == 0 { c - q.right() } else { q.x - c }.max(0.0));
                        sl.now = r;
                    } else {
                        let phase = sl.id.bytes().map(f32::from).sum::<f32>();
                        let (dx, dy) = edge.axes((time * 13.0 + phase).sin() * 0.9 * editing, 0.0);
                        sl.now = sl.now.offset(dx, dy);
                    }
                    sl.lift = ui.spring(("lift", &sl.id), up.is_some() as u8 as f32, Spring::SNAPPY);
                } else {
                    sl.lift = 0.0;
                }
                if on > 0.001 && sl.lift < 0.01 {
                    shapes.push(Shape { merge: if near { 18.0 } else { 0.0 }, ..sl.shape(ui.theme) });
                }
                if vis {
                    distance = x + w;
                    near = false;
                }
            }
            shapes.extend(side.iter().filter(|sl| sl.lift >= 0.01).map(|sl| sl.shape(ui.theme)));
            let room = if i == 0 { c } else { 2.0 * edge.middle(s.screen) - c };
            let over = !near && distance > room;
            let fade = (room - island_now * 0.5).clamp(0.0, 90.0);
            self.fade[i].step(if over { fade } else { 0.0 }, Spring::SMOOTH, dt);
            if !self.fade[i].settled() {
                ui.repaint();
            }
        }
        for sl in &mut self.leaving {
            sl.on.step(0.0, Spring::SNAPPY, dt);
            sl.w.jump(sl.w.v);
            let k = 0.6 + 0.4 * sl.on.v;
            let (w, h) = edge.axes(sl.w.v * k, sl.depth);
            sl.now = sl.now.center(w, h);
            shapes.push(sl.shape(ui.theme));
            ui.repaint();
        }
        self.leaving.retain(|sl| sl.on.v > 0.01);
        c
    }

    /// Widths of the soft fade at the screen edges, when pills overflow.
    pub fn edge_fade(&self) -> (f32, f32) {
        (self.fade[0].v.max(0.0), self.fade[1].v.max(0.0))
    }

    pub fn paint(&mut self, ui: &mut Ui, s: &mut State) {
        let editing = self.editing > 0.01;
        let (a, b) = self.edge_fade();
        let row = rect(0.0, 0.0, s.screen.w, s.screen.h);
        let fade = (a > 0.5 || b > 0.5).then_some((row, a, b));
        let l = if self.edge.vertical() { Layer { fade_y: fade, ..Default::default() } } else { Layer { fade_x: fade, ..Default::default() } };
        ui.layer(l, |ui| {
            for sl in &mut self.leaving {
                ui.scope("gone", |ui| sl.paint(ui, s, false));
            }
            for sl in self.sides.iter_mut().flatten().filter(|sl| sl.lift < 0.01) {
                let before = (ui.cmds.len(), crate::bus::sent());
                sl.paint(ui, s, !editing);
                let hit = ui.input.mouse.is_some_and(|(x, y)| sl.target.contains(x, y));
                if ui.input.released[1] && hit && !editing && before == (ui.cmds.len(), crate::bus::sent()) {
                    ui.cmd(Cmd::Popover(sl.target, crate::island::settings::menu()));
                }
            }
        });
        if !editing {
            return;
        }
        let mut grabbed = None;
        for sl in self.sides.iter().flatten().filter(|sl| sl.lift < 0.01) {
            grabbed = sl.handles(ui, s, self.editing).or(grabbed);
        }
        for sl in self.sides.iter_mut().flatten().filter(|sl| sl.lift >= 0.01) {
            sl.paint(ui, s, false);
            grabbed = sl.handles(ui, s, self.editing).or(grabbed);
        }
        if self.drag.is_none() {
            self.drag = grabbed;
        }
    }

    /// Resting rects, for mouse input.
    pub fn targets(&self) -> impl Iterator<Item = Rect> + '_ {
        self.sides.iter().flatten().map(|s| s.target).filter(|r| !r.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crowded_bars_fit_and_keep_the_requested_anchor_on_every_edge() -> anyhow::Result<()> {
        let mut ui = Ui::new(crate::gfx::Gfx::new("")?);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            for center in ["island", "bar", "apps", "quick"] {
                let cfg = crate::config::Config { edge, center: center.into(), ..Default::default() };
                let mut s = State::demo(cfg.into());
                s.screen = crate::state::Screen { w: 1280., h: 720., scale: 1., ..Default::default() };
                let mut bar = Bar::default();
                let mut island = crate::island::Island::default();
                ui.begin_frame(1.0 / 60.0);
                let sizes = island.measure(&mut ui, &mut s, &mut bar);
                let c = bar.layout(&mut ui, &mut s, sizes, &mut vec![]);
                let mid = edge.middle(s.screen);
                let mut bounds = rect(c - sizes.0 * 0.5, TOP, sizes.0, H);
                for target in bar.targets() {
                    bounds = bounds.union(&edge.orient(target));
                }
                assert!(bounds.x >= 0. && bounds.right() <= mid * 2., "{edge:?} {center}: {bounds:?}");
                if center == "bar" {
                    assert_eq!(bounds.cx(), mid);
                }
                if center == "apps" {
                    let apps = bar.sides.iter().flatten().find(|sl| sl.id == "apps").unwrap();
                    assert_eq!(edge.orient(apps.target).cx(), mid, "{edge:?}");
                }
                ui.end_frame();
            }
        }
        Ok(())
    }

    #[test]
    fn centers_the_whole_row_or_one_visible_pill() {
        let mut bar = Bar::default();
        let slot = |id, side, measured| Slot { measured, ..Slot::new(id, make(id).unwrap(), side, false) };
        bar.sides[0].push(slot("ram", 0, Some((15., 85.))));
        bar.sides[1].push(slot("apps", 1, Some((15., 220.))));
        bar.sides[1].push(slot("tray", 1, None));
        bar.sides[1].push(slot("quick", 1, Some((8., 257.))));
        let at = |id| bar.span(80., id).center(800., 80.);
        assert_eq!(at("island"), 800.);
        assert_eq!(at("tray"), 800.);
        assert_eq!(at("bar"), 600.);
        assert_eq!(at("apps"), 595.);
        assert_eq!(at("ram"), 937.5);
        assert_eq!(bar.span(80., "quick").center(400., 80.), 192.);
        assert_eq!(bar.span(80., "quick").center(400., 280.), 292.);
    }
}
