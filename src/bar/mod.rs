//! Pills on either side of the island. The island pushes them outwards as it grows.
pub mod ai;
pub mod apps;
pub mod clocks;
pub mod cpu;
pub mod github;
pub mod quick;
pub mod ram;
pub mod status;
pub mod tray;
pub mod wallpaper;

use crate::gfx::{Layer, Shape};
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
        "status" => Box::new(status::Status::default()),
        "apps" => Box::new(apps::AppsPill::default()),
        "wallpaper" => Box::new(wallpaper::WallpaperPill),
        "github" => Box::new(github::GithubPill),
        "clocks" => Box::new(clocks::Clocks),
        "tray" => Box::new(tray::TrayPill::default()),
        "quick" => Box::new(quick::QuickPill),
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
    new_group: bool,
    /// Distance of the inner edge from the screen centre.
    x: Anim,
    w: Anim,
    /// 0 hidden .. 1 shown
    on: Anim,
    target: Rect,
    now: Rect,
}

#[derive(Default)]
pub struct Bar {
    sides: [Vec<Slot>; 2],
    built: (Vec<String>, Vec<String>),
    started: bool,
    fade: [Anim; 2],
}

impl Bar {
    fn build(&mut self, s: &State) {
        let key = (s.cfg.left.clone(), s.cfg.right.clone());
        if self.built == key && self.started {
            return;
        }
        let mut old: Vec<Slot> = self.sides.iter_mut().flat_map(std::mem::take).collect();
        for (i, ids) in [&key.0, &key.1].into_iter().enumerate() {
            let mut group = false;
            let it: Box<dyn Iterator<Item = &String>> = if i == 0 { Box::new(ids.iter().rev()) } else { Box::new(ids.iter()) };
            for id in it {
                if id == "|" {
                    group = true;
                    continue;
                }
                let slot = if let Some(p) = old.iter().position(|o| &o.id == id) {
                    Slot { new_group: group, ..old.remove(p) }
                } else {
                    let Some(pill) = make(id) else { continue };
                    Slot { id: id.clone(), pill, new_group: group, x: Anim::at(-1.0), w: Anim::at(0.0), on: Anim::at(0.0), target: Rect::default(), now: Rect::default() }
                };
                self.sides[i].push(slot);
                group = false;
            }
        }
        self.built = key;
    }

    /// Lays pills out around an island with this resting and current width.
    pub fn layout(&mut self, ui: &mut Ui, s: &mut State, island_w: f32, island_now: f32, shapes: &mut Vec<Shape>) {
        self.build(s);
        let c = s.screen.w * 0.5;
        let dt = ui.dt;
        let first = !self.started;
        self.started = true;
        for (i, side) in self.sides.iter_mut().enumerate() {
            let mut edge = island_w * 0.5;
            let mut near = true;
            let mut group = false;
            for sl in side.iter_mut() {
                let vis = sl.pill.visible(s);
                group |= sl.new_group;
                let w = if vis { ui.scope(("pill", &sl.id), |ui| sl.pill.width(ui, s)).ceil() } else { sl.w.target };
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
                if on > 0.001 {
                    shapes.push(Shape {
                        rect: sl.now,
                        radius: H * 0.5,
                        merge: if near { 18.0 } else { 0.0 },
                        opacity: on,
                        top: ui.theme.pill,
                        bottom: ui.theme.pill,
                        ..Default::default()
                    });
                }
                if vis {
                    edge = x + w;
                    near = false;
                    group = false;
                }
            }
            let over = edge > c - MARGIN;
            self.fade[i].step(if over { 90.0 } else { 0.0 }, Spring::SMOOTH, dt);
            if !self.fade[i].settled() {
                ui.repaint();
            }
        }
    }

    /// Widths of the soft fade at the screen edges, when pills overflow.
    pub fn edge_fade(&self) -> (f32, f32) {
        (self.fade[0].v.max(0.0), self.fade[1].v.max(0.0))
    }

    pub fn paint(&mut self, ui: &mut Ui, s: &mut State) {
        let (a, b) = self.edge_fade();
        let row = rect(0.0, 0.0, s.screen.w, TOP + H + 20.0);
        let l = Layer { fade_x: (a > 0.5 || b > 0.5).then_some((row, a, b)), ..Default::default() };
        ui.layer(l, |ui| {
            for (i, sl) in self.sides.iter_mut().enumerate().flat_map(|(i, v)| v.iter_mut().map(move |s| (i, s))) {
                let on = sl.on.v.clamp(0.0, 1.0);
                if on < 0.01 {
                    continue;
                }
                let r = sl.now;
                let inner = Rect { x: if i == 0 { r.right() - sl.w.target } else { r.x }, w: sl.w.target, ..r };
                let off = on < 0.5;
                if off {
                    ui.set_disabled(true);
                }
                ui.layer(
                    Layer { opacity: on, blur: (1.0 - on) * 6.0, clip: ((sl.w.v - sl.w.target).abs() > 0.5 || on < 1.0).then_some((r, H * 0.5)), ..Default::default() },
                    |ui| {
                        ui.scope(("pill", &sl.id), |ui| sl.pill.ui(ui, inner, s));
                    },
                );
                if off {
                    ui.set_disabled(false);
                }
            }
        });
    }

    /// Resting rects, for mouse input.
    pub fn targets(&self) -> impl Iterator<Item = Rect> + '_ {
        self.sides.iter().flatten().map(|s| s.target).filter(|r| !r.is_empty())
    }
}
