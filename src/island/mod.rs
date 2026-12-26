//! The centre pill. It shows the most important live activity and morphs into panels.
pub mod ai;
pub mod calendar;
pub mod clock;
pub mod dashboard;
pub mod focus;
pub mod github;
pub mod launcher;
pub mod layouts;
pub mod media;
pub mod notifications;
pub mod quick;
pub mod settings;
pub mod stash;
pub mod system;
pub mod timer;
pub mod todo;
pub mod tray;
pub mod wallpaper;
pub mod weather;

use crate::bar::{H, SIDE_W, TOP};
use crate::gfx::{Layer, Shape, T, icons};
use crate::state::State;
use crate::ui::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panel {
    Dashboard,
    Launcher,
    Calendar,
    Todo,
    Notifications,
    Stash,
    Layouts,
    Timer,
    Focus,
    Quick,
    Settings,
    Wallpaper,
    System,
    Weather,
    Github,
    Ai,
    Media,
    Clocks,
    Tray,
    Widget(u64),
}

impl Panel {
    pub const ALL: [Panel; 19] = [
        Panel::Dashboard,
        Panel::Launcher,
        Panel::Calendar,
        Panel::Todo,
        Panel::Notifications,
        Panel::Stash,
        Panel::Layouts,
        Panel::Timer,
        Panel::Focus,
        Panel::Quick,
        Panel::Settings,
        Panel::Wallpaper,
        Panel::System,
        Panel::Weather,
        Panel::Github,
        Panel::Ai,
        Panel::Media,
        Panel::Clocks,
        Panel::Tray,
    ];
    fn make(self, s: &State) -> Box<dyn View> {
        match self {
            Panel::Dashboard => Box::new(dashboard::Dashboard::default()),
            Panel::Launcher => Box::new(launcher::Launcher::default()),
            Panel::Calendar => Box::new(calendar::CalendarView::default()),
            Panel::Todo => Box::new(todo::TodoView::default()),
            Panel::Notifications => Box::new(notifications::NotificationsView::default()),
            Panel::Stash => Box::new(stash::StashView::default()),
            Panel::Layouts => Box::new(layouts::LayoutsView::default()),
            Panel::Timer => Box::new(timer::TimerView::default()),
            Panel::Focus => Box::new(focus::FocusView::default()),
            Panel::Quick => Box::new(quick::QuickView::default()),
            Panel::Settings => Box::new(settings::SettingsView::default()),
            Panel::Wallpaper => Box::new(wallpaper::WallpaperView::default()),
            Panel::System => Box::new(system::SystemView::default()),
            Panel::Weather => Box::new(weather::WeatherView::default()),
            Panel::Github => Box::new(github::GithubView::default()),
            Panel::Ai => Box::new(ai::AiView::default()),
            Panel::Media => Box::new(media::MediaView::default()),
            Panel::Clocks => Box::new(clock::ClocksView::default()),
            Panel::Tray => Box::new(tray::TrayView::default()),
            Panel::Widget(key) => Box::new(crate::bar::widget::Details::new(key, s)),
        }
    }
}

/// Coloured light inside a panel: colour (alpha = strength), centre as a fraction, radius.
pub type Glow = (Color, (f32, f32), f32);

/// A panel or popover.
pub trait View {
    /// Desired size. May change at any time; the panel springs to it.
    fn size(&mut self, ui: &mut Ui, s: &State) -> (f32, f32);
    /// Draws into `r`, which always has the size just returned.
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State);
    /// Called each time the panel opens.
    fn open(&mut self, _ui: &mut Ui, _s: &mut State) {}
    fn close(&mut self, _s: &mut State) {}
    fn glow(&self, _s: &State) -> Option<Glow> {
        None
    }
    /// A popover shown on hover: takes no focus and never replaces one the user opened. When one
    /// passive popover replaces another, it glides over.
    fn passive(&self) -> bool {
        false
    }
    /// A popover that only shows something and lets the mouse through.
    fn inert(&self) -> bool {
        false
    }
    /// Lets a popover move to another anchor while it is open.
    fn anchor(&self) -> Option<Rect> {
        None
    }
}

/// Something the collapsed island can show.
pub trait Compact {
    fn active(&self, s: &State) -> bool;
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32;
    /// Activities with a flexible label can give up space on crowded bars.
    fn min_width(&self) -> Option<f32> {
        None
    }
    /// Height; the clock is as tall as a pill, the rest slightly taller.
    fn height(&self) -> f32 {
        40.0
    }
    /// Persistent activities fit the sidebar. Transient alerts can extend into the desktop.
    fn side_height(&self) -> Option<f32> {
        None
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State);
    /// Draws a round badge at the island's right end while something more important is showing.
    fn badge(&mut self, _ui: &mut Ui, _r: Rect, _s: &State) -> bool {
        false
    }
    /// Brings a hidden bar back.
    fn urgent(&self) -> bool {
        false
    }
    /// Whether other activities may put their badge on this one.
    fn badges(&self) -> bool {
        true
    }
    /// Panel opened by clicking the island (unless `ui` handled the click).
    fn target(&self) -> Panel {
        Panel::Dashboard
    }
}

/// Highest priority first. The clock is always active.
fn activities() -> Vec<Box<dyn Compact>> {
    vec![
        Box::new(settings::EditCompact),
        Box::new(stash::DropCompact::default()),
        Box::new(timer::Ringing),
        Box::new(notifications::CodeCompact::default()),
        Box::new(notifications::NoteCompact::default()),
        Box::new(quick::OsdCompact),
        Box::new(timer::TimerCompact),
        Box::new(focus::FocusCompact),
        Box::new(media::MediaCompact::default()),
        Box::new(clock::ClockCompact),
    ]
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Face {
    Compact(usize),
    Panel(Panel),
}

pub struct Island {
    compact: Vec<Box<dyn Compact>>,
    panels: HashMap<Panel, Box<dyn View>>,
    open: Option<Panel>,
    back: Vec<Panel>,
    face: Face,
    prev: Option<Face>,
    /// Seconds since `face` changed.
    t: f32,
    w: Anim,
    h: Anim,
    radius: Anim,
    /// 0 collapsed .. 1 panel
    wide: Anim,
    target: (f32, f32),
    edge: crate::config::Edge,
    prev_size: (f32, f32),
    popover: Option<Popover>,
}

struct Popover {
    anchor: Rect,
    /// Centre of the anchor, animated.
    x: Anim,
    view: Box<dyn View>,
    on: Anim,
    w: Anim,
    h: Anim,
    target: Rect,
    now: Rect,
    closing: bool,
}

const OUT: f32 = 0.10;
const IN_DELAY: f32 = 0.05;
const IN: f32 = 0.20;

impl Default for Island {
    fn default() -> Self {
        let compact = activities();
        Island {
            face: Face::Compact(compact.len() - 1),
            compact,
            panels: HashMap::new(),
            open: None,
            back: vec![],
            prev: None,
            t: 10.0,
            w: Anim::default(),
            h: Anim::at(H),
            radius: Anim::at(H * 0.5),
            wide: Anim::default(),
            target: (0.0, 0.0),
            edge: Default::default(),
            prev_size: (0.0, 0.0),
            popover: None,
        }
    }
}

impl Island {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
    /// The user opened a popover, such as a menu. It has the keyboard.
    fn has_menu(&self) -> bool {
        self.popover.as_ref().is_some_and(|p| !p.closing && !p.view.passive())
    }
    /// Something is open that should get keys.
    pub fn wants_focus(&self) -> bool {
        self.is_open() || self.has_menu()
    }
    pub fn panel(&self) -> Option<Panel> {
        self.open
    }

    pub fn show(&mut self, p: Panel, nested: bool, ui: &mut Ui, s: &mut State) {
        if self.open == Some(p) {
            return;
        }
        if let Some(old) = self.open {
            if nested {
                self.back.retain(|b| *b != p);
                self.back.push(old);
            }
            if let Some(v) = self.panels.get_mut(&old) {
                v.close(s);
            }
        }
        if !nested {
            self.back.clear();
        }
        self.open = Some(p);
        ui.clear_focus();
        let v = self.panels.entry(p).or_insert_with(|| p.make(s));
        ui.scope(("panel", p), |ui| v.open(ui, s));
        ui.repaint();
    }
    pub fn close(&mut self, ui: &mut Ui, s: &mut State) {
        if let Some(old) = self.open.take()
            && let Some(v) = self.panels.get_mut(&old)
        {
            v.close(s);
        }
        self.back.clear();
        ui.clear_focus();
        ui.repaint();
    }
    /// To the panel this one was opened from, or closes.
    pub fn go_back(&mut self, ui: &mut Ui, s: &mut State) {
        match self.back.pop() {
            Some(p) => {
                let rest = std::mem::take(&mut self.back);
                self.show(p, false, ui, s);
                self.back = rest;
            }
            None => self.close(ui, s),
        }
    }
    pub fn show_popover(&mut self, anchor: Rect, mut view: Box<dyn View>, ui: &mut Ui, s: &mut State) {
        if view.passive() && self.has_menu() {
            return;
        }
        view.open(ui, s);
        let (w, h) = view.size(ui, s);
        let glide = self.popover.take().filter(|p| view.passive() && p.view.passive() && !p.closing);
        let (x, on, w, h) = glide.map_or((Anim::at(s.cfg.edge.orient(anchor).cx()), Anim::at(0.0), Anim::at(w), Anim::at(h)), |p| (p.x, p.on, p.w, p.h));
        self.popover = Some(Popover { anchor, x, view, on, w, h, target: Rect::default(), now: Rect::default(), closing: false });
        ui.repaint();
    }
    pub fn close_popover(&mut self, ui: &mut Ui) {
        if let Some(p) = &mut self.popover {
            p.closing = true;
            ui.repaint();
        }
    }

    /// The island or a popover is changing shape.
    pub fn moving(&self) -> bool {
        self.t < IN_DELAY + IN + 0.02
            || !(self.w.settled() && self.h.settled() && self.radius.settled() && self.wide.settled())
            || self.popover.as_ref().is_some_and(|p| p.closing || !(p.on.settled() && p.w.settled() && p.h.settled() && p.x.settled()))
    }

    /// Something is waiting to be seen or answered.
    pub fn urgent(&self, s: &State) -> bool {
        self.compact.iter().any(|c| c.urgent() && c.active(s))
    }
    pub fn targets(&self, s: &State) -> impl Iterator<Item = (Rect, f32)> {
        let r = self.edge.island(s.screen, s.island_center, self.target);
        [Some((r, self.radius.target)), self.popover.as_ref().filter(|p| !p.closing && !p.view.inert()).map(|p| (p.target, 16.0))].into_iter().flatten()
    }
    fn now(&self, s: &State) -> Rect {
        self.edge.island(s.screen, s.island_center, (self.w.v, self.h.v))
    }
    /// Closed, target, and animated lengths along the bar.
    pub fn measure(&mut self, ui: &mut Ui, s: &mut State, bar: &mut crate::bar::Bar) -> (f32, f32, f32) {
        let top = self.compact.iter().position(|c| c.active(s)).unwrap_or(self.compact.len() - 1);
        s.island_busy = top != self.compact.len() - 1 && self.open != Some(Panel::Dashboard);
        let face = self.open.map_or(Face::Compact(top), Face::Panel);
        if face != self.face {
            self.prev = Some(self.face);
            self.prev_size = self.target;
            self.face = face;
            self.t = 0.0;
        }
        let max_h = (s.screen.h - TOP - 12.0).max(1.0);
        let first = self.target.0 == 0.0 || self.edge != s.cfg.edge;
        if self.edge != s.cfg.edge {
            self.popover = None;
            self.edge = s.cfg.edge;
        }
        let c = &mut self.compact[top];
        let mut compact = if self.edge.vertical()
            && let Some(h) = c.side_height()
        {
            (SIDE_W, h, h.min(SIDE_W) * 0.5)
        } else {
            let w = ui.scope(("compact", top), |ui| c.width(ui, s));
            (w.ceil(), c.height(), c.height() * 0.5)
        };
        let length = self.edge.axes(compact.0, compact.1).0;
        let minimum = if self.edge.vertical() { length } else { c.min_width().unwrap_or(length) };
        let closed = bar.measure(ui, s, length, minimum);
        if !self.edge.vertical() {
            compact.0 = closed;
        }
        let (w, h, radius) = match face {
            Face::Compact(_) => compact,
            Face::Panel(p) => {
                let v = self.panels.entry(p).or_insert_with(|| p.make(s));
                let (w, h) = ui.scope(("panel", p), |ui| v.size(ui, s));
                (w.ceil(), h.ceil().min(max_h), PANEL_RADIUS.min(h * 0.5))
            }
        };
        self.target = (w, h);
        if first {
            self.w.jump(w);
            self.h.jump(h);
            self.radius.jump(radius);
            self.t = 10.0;
        }
        let dt = ui.dt;
        self.t += dt;
        self.w.step(w, Spring::MORPH, dt);
        self.h.step(h, Spring { response: 0.36, damping: 0.84 }, dt);
        self.radius.step(radius, Spring::SNAPPY, dt);
        self.wide.step(matches!(face, Face::Panel(_)) as u8 as f32, Spring::SNAPPY, dt);
        if !(self.w.settled() && self.h.settled() && self.radius.settled() && self.wide.settled()) || self.t < IN_DELAY + IN + 0.02 {
            ui.repaint();
        } else if self.prev.take().is_some() {
            self.panels.retain(|&p, _| !matches!(p, Panel::Widget(_)) || self.open == Some(p) || self.back.contains(&p));
        }
        (closed, self.edge.axes(w, h).0, self.edge.axes(self.w.v, self.h.v).0)
    }

    pub fn layout(&mut self, ui: &mut Ui, s: &mut State, shapes: &mut Vec<Shape>) {
        let k = self.wide.v.clamp(0.0, 1.0);
        let th = ui.theme;
        let glow = match self.face {
            Face::Panel(p) => self.panels.get(&p).and_then(|v| v.glow(s)),
            _ => None,
        };
        let gt = ui.spring("glow", glow.is_some() as u8 as f32, Spring::SMOOTH).clamp(0.0, 1.0);
        let (gc, ga, gr) = glow.unwrap_or((Color::default(), (0.9, 0.45), 300.0));
        shapes.insert(
            0,
            Shape {
                rect: self.now(s),
                radius: self.radius.v,
                shadow: 0.08 + 0.24 * k,
                top: th.pill.mix(th.panel_top, k),
                bottom: th.pill.mix(th.panel_bottom, k),
                glow: gc.fade(gt),
                glow_at: ga,
                glow_radius: gr,
                border: 0.035 + 0.02 * k,
                ..Default::default()
            },
        );
        self.layout_popover(ui, s, shapes);
    }

    fn layout_popover(&mut self, ui: &mut Ui, s: &mut State, shapes: &mut Vec<Shape>) {
        let Some(p) = &mut self.popover else { return };
        let (w, h) = ui.scope("popover", |ui| p.view.size(ui, s));
        p.on.step(!p.closing as u8 as f32, if p.closing { Spring::QUICK } else { Spring::SNAPPY }, ui.dt);
        p.w.step(w, Spring::SNAPPY, ui.dt);
        p.h.step(h, Spring::SNAPPY, ui.dt);
        p.anchor = p.view.anchor().unwrap_or(p.anchor);
        let edge = self.edge;
        let center = edge.orient(p.anchor).cx();
        p.x.step(center, Spring::SNAPPY, ui.dt);
        if !(p.on.settled() && p.w.settled() && p.h.settled() && p.x.settled()) {
            ui.repaint();
        }
        if p.closing && p.on.v < 0.02 {
            self.popover = None;
            return;
        }
        let place = |cx, w, h| edge.popover(s.screen, p.anchor, cx, w, h);
        p.target = place(center, w, h);
        let k = p.on.v;
        let full = place(p.x.v, p.w.v, p.h.v);
        let sc = 0.90 + 0.10 * k;
        let (dx, dy) = edge.inward((k - 1.0) * 8.0);
        p.now = full.center(full.w * sc, full.h * sc).offset(dx, dy);
        let th = ui.theme;
        shapes.push(Shape {
            rect: p.now,
            radius: 16.0,
            shadow: 0.40,
            opacity: k.clamp(0.0, 1.0),
            top: th.panel_top,
            bottom: th.panel_top.mix(th.panel_bottom, 0.6),
            border: 0.06,
            ..Default::default()
        });
    }

    fn draw_face(&mut self, f: Face, ui: &mut Ui, r: Rect, s: &mut State) {
        match f {
            Face::Compact(i) => {
                let live = ui.enabled() && self.open.is_none();
                let q = ui.scope("island", |ui| ui.interact("bg", r));
                let c = &mut self.compact[i];
                let (before, sent) = (ui.cmds.len(), crate::bus::sent());
                ui.scope(("compact", i), |ui| c.ui(ui, r, s));
                if live && q.clicked && ui.cmds.len() == before {
                    let p = c.target();
                    ui.cmd(Cmd::Open(p));
                }
                let hit = ui.input.mouse.is_some_and(|(x, y)| r.contains(x, y));
                if live && hit && ui.input.released[1] && !s.edit_bar && (before, sent) == (ui.cmds.len(), crate::bus::sent()) {
                    ui.cmd(Cmd::Popover(r, settings::menu()));
                }
                let slot = r.right_center(r.h, r.h).center(24.0, 24.0);
                let mut badge = false;
                for j in i + 1..self.compact.len() {
                    if self.compact[j].active(s)
                        && self.compact[i].height() > crate::bar::H
                        && self.compact[i].badges()
                        && !(self.edge.vertical() && self.compact[i].side_height().is_some())
                    {
                        let c = &mut self.compact[j];
                        if ui.scope(("compact", j), |ui| c.badge(ui, slot, s)) {
                            badge = true;
                            break;
                        }
                    }
                }
                if live {
                    s.island_badge = badge;
                }
            }
            Face::Panel(p) => {
                ui.scope("island", |ui| ui.interact("bg", r));
                if let Some(mut v) = self.panels.remove(&p) {
                    ui.scope(("panel", p), |ui| v.ui(ui, r, s));
                    self.panels.insert(p, v);
                }
            }
        }
    }

    pub fn paint(&mut self, ui: &mut Ui, s: &mut State) {
        let now = self.now(s);
        let (edge, screen, center) = (self.edge, s.screen, s.island_center);
        let place = |sz| edge.island(screen, center, sz);
        let moving = self.t < 1.0 || !(self.w.settled() && self.h.settled());
        let clip = moving.then_some((now, self.radius.v));
        if let Some(prev) = self.prev
            && self.t < OUT
        {
            let k = 1.0 - self.t / OUT;
            ui.set_disabled(true);
            ui.layer(Layer { opacity: k, blur: (1.0 - k) * 9.0, clip, ..Default::default() }, |ui| {
                self.draw_face(prev, ui, place(self.prev_size), s);
            });
            ui.set_disabled(false);
        }
        // A menu has the keyboard, not the panel below it.
        let keys = if self.has_menu() { std::mem::take(&mut ui.input.keys) } else { vec![] };
        let k = anim::ease_out((self.t - IN_DELAY) / IN);
        if k > 0.0 {
            let l = Layer { opacity: k, blur: (1.0 - k) * 9.0, clip, offset: edge.inward((1.0 - k) * 6.0), ..Default::default() };
            let (face, r) = (self.face, place(self.target));
            ui.layer(l, |ui| self.draw_face(face, ui, r, s));
        }
        ui.input.keys.extend(keys);
        if let Some(mut p) = self.popover.take() {
            let k = p.on.v.clamp(0.0, 1.0);
            let r = p.now.center(p.target.w, p.target.h);
            let off = p.closing || p.view.inert();
            if off {
                ui.set_disabled(true);
            }
            if self.open.is_some() {
                // The shape pass is underneath the panel's content, so draw the background again.
                let th = ui.theme;
                ui.layer(Layer { opacity: 0.55 * k, blur: 12.0, offset: (0.0, 6.0), ..Default::default() }, |ui| ui.fill(p.now, 16.0, black(1.0)));
                ui.fill(p.now, 16.0, th.panel_top.mix(th.card_hover.alpha(1.0), 0.05).alpha(k));
                ui.stroke(p.now, 16.0, 1.0, white(0.08 * k));
            }
            ui.layer(Layer { opacity: k, blur: (1.0 - k) * 6.0, clip: Some((p.now, 16.0)), ..Default::default() }, |ui| {
                ui.scope("popover", |ui| {
                    ui.interact("bg", r);
                    p.view.ui(ui, r, s);
                });
            });
            if off {
                ui.set_disabled(false);
            }
            if !p.closing && !p.view.passive() && ui.key(vk::ESC) {
                p.closing = true;
                ui.repaint();
            }
            self.popover = Some(p);
        }
        if self.open.is_some() && ui.key(vk::ESC) {
            self.go_back(ui, s);
        }
    }

    /// Closes things when the user presses outside them.
    pub fn press_outside(&mut self, ui: &mut Ui, s: &mut State, on_bar: bool) {
        let Some((x, y)) = ui.input.mouse else { return };
        if let Some(p) = self.popover.as_ref().filter(|p| !p.closing && !p.view.inert()) {
            // A popover can reach past the panel; a press in it is not outside.
            if p.target.contains(x, y) {
                return;
            }
            let passive = p.view.passive();
            // The icon under a hover popover decides itself what a click on it does.
            if !(passive && p.anchor.contains(x, y) && ui.input.pressed[0]) {
                self.close_popover(ui);
            }
            // The press that puts a menu away leaves the panel open.
            if !passive {
                return;
            }
        }
        if self.is_open() && !on_bar && !self.edge.island(s.screen, s.island_center, self.target).contains(x, y) {
            self.close(ui, s);
        }
    }
}

pub const HEADER_HEIGHT: f32 = 30.0 + 12.0;

/// Standard panel header: back button and title. Cuts it from `r` and returns the space
/// right of the title for actions.
pub fn header(ui: &mut Ui, r: &mut Rect, title: &str) -> Rect {
    let mut h = r.cut_top(HEADER_HEIGHT).cut_top(30.0);
    let b = h.cut_left(28.0).center(28.0, 28.0);
    if ui.icon_button("header-back", b.offset(-6.0, 0.0), icons::CHEVRON_LEFT, 12.0, white(0.7)).clicked {
        ui.input.keys.push(Key { vk: vk::ESC, ctrl: false, shift: false, alt: false });
        ui.repaint();
    }
    let w = ui.text(h, title, T::new(17.0).semibold());
    h.cut_left(w + 12.0);
    h
}

pub const PANEL_RADIUS: f32 = 28.0;

/// Padding inside panels.
pub const PAD: f32 = 20.0;
