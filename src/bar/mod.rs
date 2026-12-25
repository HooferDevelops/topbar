//! Pills on either side of the island. The island pushes them outwards as it grows.
pub mod ai;
pub mod apps;
pub mod clocks;
pub mod cpu;
pub mod edit;
pub mod github;
pub mod preview;
pub mod quick;
pub mod ram;
pub mod status;
pub mod tray;
pub mod wallpaper;
pub(crate) mod widget;

use crate::gfx::{Layer, Shape, T, icons};
use crate::state::State;
use crate::ui::*;

pub const TOP: f32 = 10.0;
pub const H: f32 = 34.0;
/// Between pills of one group.
const GAP: f32 = 8.0;
/// Between groups, and next to the island.
const GROUP_GAP: f32 = 15.0;
const MARGIN: f32 = 12.0;
/// Slightly slower than the island, so neighbours briefly stick to it when it grows.
const SLIDE: Spring = Spring { response: 0.40, damping: 0.80 };

/// A bar item. Content is drawn over a background the bar provides; `r` is `H` tall.
/// A right click that leads to no command opens the bar's own menu. After handling one without
/// a command, set `ui.input.released[1] = false`.
pub trait Pill {
    /// Hidden pills animate away and take no space.
    fn visible(&self, _s: &State) -> bool {
        true
    }
    /// Full width including the ~12 px side padding.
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
    /// Distance of the inner edge from the screen centre.
    x: Anim,
    w: Anim,
    /// 0 hidden .. 1 shown
    on: Anim,
    target: Rect,
    now: Rect,
    /// 0 in the bar .. 1 held by the pointer
    lift: f32,
}

impl Slot {
    fn new(id: &str, pill: Box<dyn Pill>, side: usize, new_group: bool) -> Slot {
        Slot { id: id.into(), pill, side, new_group, x: Anim::at(-1.0), w: Anim::at(0.0), on: Anim::at(0.0), target: Rect::default(), now: Rect::default(), lift: 0.0 }
    }
    fn shape(&self, th: Theme) -> Shape {
        let (r, k) = (self.now, 1.0 + 0.05 * self.lift);
        Shape {
            rect: r.center(r.w * k, r.h * k),
            radius: H * 0.5 * k,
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
        let inner = r.center(self.w.target, H).offset(d, 0.0);
        let off = on < 0.5 || !live;
        if off {
            ui.set_disabled(true);
        }
        let l = Layer {
            opacity: on,
            blur: (1.0 - on) * 6.0,
            clip: ((self.w.v - self.w.target).abs() > 0.5 || on < 1.0).then_some((r, H * 0.5)),
            scale: (1.0 + 0.05 * self.lift, r.cx(), r.cy()),
            ..Default::default()
        };
        ui.layer(l, |ui| {
            if self.lift > 0.01 {
                ui.fill(r, H * 0.5, ui.theme.pill.alpha(self.lift.clamp(0.0, 1.0)));
            }
            if s.edit_bar && !self.pill.visible(s) {
                ui.text(inner, self.name(), NAME.center());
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
        let b = rect(r.right() - 14.0, r.y - 4.0, 16.0, 16.0);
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
    fn follow(&mut self, ui: &mut Ui, s: &State, island_w: f32) -> Option<(String, Rect)> {
        let d = self.drag.as_ref()?;
        let (true, true, Some((mx, my))) = (s.edit_bar, ui.input.down[0], ui.input.mouse) else {
            self.drag.take()?.finish();
            ui.repaint();
            return None;
        };
        let w = self.sides.iter().flatten().find(|sl| sl.id == d.id)?.w.target;
        let y = TOP + ((my - d.grab.1 - TOP) * 0.3).clamp(-6.0, 14.0);
        let r = rect(mx - d.grab.0, y, w, H);
        let c = s.screen.w * 0.5;
        let side = (r.cx() >= c) as usize;
        d.place(side, (r.cx() - c).abs(), island_w * 0.5, |id| self.sides.iter().flatten().find(|sl| sl.id == id && !sl.target.is_empty()).map(|sl| sl.w.target));
        Some((d.id.clone(), r))
    }

    /// Lays pills out around an island with this resting and current width.
    pub fn layout(&mut self, ui: &mut Ui, s: &mut State, island_w: f32, island_now: f32, shapes: &mut Vec<Shape>) {
        self.build(s);
        let held = self.follow(ui, s, island_w);
        let editing = ui.toggle_t("edit", s.edit_bar);
        self.editing = editing;
        if s.edit_bar {
            ui.repaint();
        }
        let time = ui.time as f32;
        let c = s.screen.w * 0.5;
        let dt = ui.dt;
        let first = !self.started;
        self.started = true;
        for (i, side) in self.sides.iter_mut().enumerate() {
            let mut edge = island_w * 0.5;
            let mut near = true;
            let mut group = false;
            for sl in side.iter_mut() {
                let shown = sl.pill.visible(s);
                let vis = shown || (s.edit_bar && !sl.id.starts_with("mod."));
                group |= sl.new_group;
                let w = if !shown && vis {
                    24.0 + ui.text_w(sl.name(), NAME)
                } else if vis {
                    ui.scope(("pill", &sl.id), |ui| sl.pill.width(ui, s)).ceil()
                } else {
                    sl.w.target
                };
                let gap = if near || group { GROUP_GAP } else { GAP };
                let x = edge + gap;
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
                let place = |x: f32, w: f32| rect(if i == 0 { c - x - w } else { c + x }, TOP, w, H);
                sl.target = if vis { place(x, w) } else { Rect::default() };
                let on = sl.on.v.clamp(0.0, 1.0);
                let k = 0.6 + 0.4 * sl.on.v;
                sl.now = place(sl.x.v + sl.w.v * (1.0 - k) * 0.5, sl.w.v * k);
                if editing > 0.0 {
                    let up = held.as_ref().filter(|h| h.0 == sl.id).map(|h| h.1);
                    if let Some(r) = up {
                        // It springs back from here when it is let go.
                        sl.x.jump(if i == 0 { c - r.right() } else { r.x - c }.max(0.0));
                        sl.now = r;
                    } else {
                        let phase = sl.id.bytes().map(f32::from).sum::<f32>();
                        sl.now.x += (time * 13.0 + phase).sin() * 0.9 * editing;
                    }
                    sl.lift = ui.spring(("lift", &sl.id), up.is_some() as u8 as f32, Spring::SNAPPY);
                } else {
                    sl.lift = 0.0;
                }
                if on > 0.001 && sl.lift < 0.01 {
                    shapes.push(Shape { merge: if near { 18.0 } else { 0.0 }, ..sl.shape(ui.theme) });
                }
                if vis {
                    edge = x + w;
                    near = false;
                    group = false;
                }
            }
            // Lifted pills go on top.
            shapes.extend(side.iter().filter(|sl| sl.lift >= 0.01).map(|sl| sl.shape(ui.theme)));
            if let Some(apps) = side.iter().find(|sl| sl.id == "apps") {
                apps::fit(c - MARGIN - (edge - island_w * 0.5) + apps.target.w);
            }
            let over = edge > c - MARGIN;
            self.fade[i].step(if over { 90.0 } else { 0.0 }, Spring::SMOOTH, dt);
            if !self.fade[i].settled() {
                ui.repaint();
            }
        }
        for sl in &mut self.leaving {
            sl.on.step(0.0, Spring::SNAPPY, dt);
            sl.w.jump(sl.w.v);
            let k = 0.6 + 0.4 * sl.on.v;
            sl.now = sl.now.center(sl.w.v * k, H);
            shapes.push(sl.shape(ui.theme));
            ui.repaint();
        }
        self.leaving.retain(|sl| sl.on.v > 0.01);
    }

    /// Widths of the soft fade at the screen edges, when pills overflow.
    pub fn edge_fade(&self) -> (f32, f32) {
        (self.fade[0].v.max(0.0), self.fade[1].v.max(0.0))
    }

    pub fn paint(&mut self, ui: &mut Ui, s: &mut State) {
        let editing = self.editing > 0.01;
        let (a, b) = self.edge_fade();
        let row = rect(0.0, 0.0, s.screen.w, TOP + H + 20.0);
        let l = Layer { fade_x: (a > 0.5 || b > 0.5).then_some((row, a, b)), ..Default::default() };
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

    /// From the outermost pill to the island, on either side.
    pub fn reach(&self) -> f32 {
        self.sides.iter().flatten().filter(|s| !s.target.is_empty()).map(|s| s.x.target + s.w.target).fold(0.0, f32::max)
    }
    /// Resting rects, for mouse input.
    pub fn targets(&self) -> impl Iterator<Item = Rect> + '_ {
        self.sides.iter().flatten().map(|s| s.target).filter(|r| !r.is_empty())
    }
}
