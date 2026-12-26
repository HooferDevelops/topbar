//! Immediate-mode UI on top of the canvas. Views lay out, draw and handle input in one pass.
pub mod anim;
pub mod color;
pub mod geom;
pub mod input;
pub mod menu;
mod textedit;
pub mod theme;
pub mod widgets;

pub use anim::{Anim, Spring};
pub use color::{Color, black, hex, white};
pub use geom::{Rect, lerp, rect};
pub use input::{Input, Key, Pan, vk};
pub use menu::{Item, Menu};
pub use textedit::EditOpts;
pub use theme::Theme;

use crate::gfx::{Gfx, Layer};
use crate::island::{Panel, View};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::{Deref, DerefMut};

/// Requests from UI code to the app, applied after the frame.
pub enum Cmd {
    Open(Panel),
    /// Opens the panel, or closes it if it is already showing.
    Toggle(Panel),
    /// Closes the open panel.
    Close,
    /// Small panel hanging under `anchor` (a bar rect).
    Popover(Rect, Box<dyn View>),
    ClosePopover,
    /// Starts an OLE drag of these files out of the bar.
    DragFiles(Vec<std::path::PathBuf>),
    Restart,
    Quit,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Response {
    pub hovered: bool,
    /// Left button held after pressing here.
    pub held: bool,
    /// Left button went down here this frame.
    pub pressed: bool,
    pub clicked: bool,
    pub double_clicked: bool,
    pub right_clicked: bool,
    pub middle_clicked: bool,
    /// Pointer travel since the press, while held.
    pub drag: (f32, f32),
    /// Animated hover amount 0..1.
    pub hover_t: f32,
    /// Animated press amount 0..1.
    pub press_t: f32,
}

/// Seconds between frames of motion that nobody caused, such as a value changing.
const AMBIENT: f64 = 1.0 / 60.0;

/// Text of a `rolling_text` before and after its last change.
#[derive(Default)]
struct Roll {
    was: String,
    now: String,
    moving: bool,
    frame: u64,
}

#[derive(Default)]
struct Memory {
    hits: Vec<(u64, Rect)>,
    scrolls: Vec<(u64, Rect)>,
    hot: u64,
    hot_scroll: u64,
    pan: Option<(u64, f32)>,
    active: u64,
    press_at: (f32, f32),
    anims: HashMap<u64, (Anim, u64)>,
    edits: HashMap<u64, textedit::EditState>,
    rolls: HashMap<u64, Roll>,
    focus: u64,
    focus_seen: bool,
}

pub struct Ui {
    gfx: Gfx,
    pub input: Input,
    pub theme: Theme,
    /// Seconds since start; deterministic in the simulator.
    pub time: f64,
    pub dt: f32,
    pub cmds: Vec<Cmd>,
    mem: Memory,
    salt: Vec<u64>,
    clips: Vec<Rect>,
    disabled: u32,
    animating: bool,
    /// Who asked for the next frame, for `TOPBAR_TRACE`.
    pub(crate) why: Option<&'static std::panic::Location<'static>>,
    /// Nobody is interacting with the bar, so motion is fine at `AMBIENT` rate.
    pub(crate) ambient: bool,
    repaint_at: f64,
    frame: u64,
    /// Caret rect of the focused text field, for IME placement.
    pub ime: Option<Rect>,
}

impl Deref for Ui {
    type Target = Gfx;
    fn deref(&self) -> &Gfx {
        &self.gfx
    }
}
impl DerefMut for Ui {
    fn deref_mut(&mut self) -> &mut Gfx {
        &mut self.gfx
    }
}

impl Ui {
    pub fn new(gfx: Gfx) -> Ui {
        Ui {
            gfx,
            input: Input::default(),
            theme: Theme::default(),
            time: 0.0,
            dt: 0.0,
            cmds: vec![],
            mem: Memory::default(),
            salt: vec![0],
            clips: vec![],
            disabled: 0,
            animating: false,
            why: None,
            ambient: false,
            repaint_at: f64::INFINITY,
            frame: 0,
            ime: None,
        }
    }
    pub fn replace_gfx(&mut self, gfx: Gfx) {
        self.gfx = gfx;
    }

    pub(crate) fn begin_frame(&mut self, dt: f32) {
        self.dt = dt;
        self.time += dt as f64;
        self.frame += 1;
        self.animating = false;
        self.ambient = false;
        self.repaint_at = f64::INFINITY;
        self.ime = None;
        let m = &mut self.mem;
        let top = |v: &[(u64, Rect)], p: Option<(f32, f32)>| p.and_then(|(x, y)| v.iter().rev().find(|h| h.1.contains(x, y))).map_or(0, |h| h.0);
        m.hot = top(&m.hits, self.input.mouse);
        m.hot_scroll = top(&m.scrolls, self.input.mouse);
        m.pan = self.input.pan.map(|p| (top(&m.scrolls, Some(p.start)), p.dy));
        m.hits.clear();
        m.scrolls.clear();
        m.focus_seen = false;
        if self.input.pressed[0] {
            m.active = m.hot;
            m.press_at = self.input.mouse.unwrap_or_default();
        }
    }

    pub(crate) fn end_frame(&mut self) {
        let f = self.frame;
        if !self.input.down[0] {
            self.mem.active = 0;
        }
        if !self.mem.focus_seen {
            self.mem.focus = 0;
        }
        if f % 600 == 0 {
            self.mem.anims.retain(|_, a| a.1 + 600 > f);
            self.mem.rolls.retain(|_, r| r.frame + 600 > f);
        }
        self.input.end_frame();
    }

    // ---- scheduling ----

    /// Asks for another frame right away.
    #[track_caller]
    pub fn repaint(&mut self) {
        if self.ambient {
            return self.repaint_after(AMBIENT);
        }
        self.why = Some(std::panic::Location::caller());
        self.animating = true;
    }
    /// Asks for a frame in `secs`. Use for clocks, timers and low-rate motion.
    #[track_caller]
    pub fn repaint_after(&mut self, secs: f64) {
        let at = self.time + secs.max(0.0);
        if at < self.repaint_at {
            self.repaint_at = at;
            if !self.animating {
                self.why = Some(std::panic::Location::caller());
            }
        }
    }
    pub(crate) fn wants(&self) -> (bool, f64) {
        (self.animating, self.repaint_at)
    }
    pub fn cmd(&mut self, c: Cmd) {
        self.cmds.push(c);
    }

    // ---- ids & animation ----

    pub fn id(&self, v: impl Hash) -> u64 {
        let mut h = DefaultHasher::new();
        self.salt.last().unwrap().hash(&mut h);
        v.hash(&mut h);
        h.finish() | 1
    }
    /// Namespaces ids used inside.
    pub fn scope<R>(&mut self, v: impl Hash, f: impl FnOnce(&mut Ui) -> R) -> R {
        let s = self.id(v);
        self.salt.push(s);
        let r = f(self);
        self.salt.pop();
        r
    }
    /// Value that springs towards `target`. Starts at `target` the first time it is seen.
    #[track_caller]
    pub fn spring(&mut self, id: impl Hash, target: f32, s: Spring) -> f32 {
        self.spring_from(id, target, target, s)
    }
    /// Like `spring`, but starts at `from` the first time (or after going unused).
    #[track_caller]
    pub fn spring_from(&mut self, id: impl Hash, from: f32, target: f32, s: Spring) -> f32 {
        let id = self.id(("spring", self.id(id)));
        let (f, dt) = (self.frame, self.dt);
        let e = self.mem.anims.entry(id).or_insert((Anim::at(from), f));
        if e.1 + 2 < f && from != target {
            e.0 = Anim::at(from);
        }
        e.1 = f;
        let v = e.0.step(target, s, dt);
        if !e.0.settled() {
            self.repaint();
        }
        v
    }
    /// Animated 0..1 for a boolean.
    #[track_caller]
    pub fn toggle_t(&mut self, id: impl Hash, on: bool) -> f32 {
        self.spring(id, on as u8 as f32, Spring::QUICK).clamp(0.0, 1.0)
    }

    // ---- input ----

    pub fn enabled(&self) -> bool {
        self.disabled == 0
    }
    pub(crate) fn set_disabled(&mut self, d: bool) {
        self.disabled = if d { self.disabled + 1 } else { self.disabled.saturating_sub(1) }
    }
    fn clipped(&self, r: Rect) -> Rect {
        self.clips.last().map_or(r, |c| c.intersect(&r))
    }

    /// Area drawing is limited to, if any.
    pub fn clip_rect(&self) -> Option<Rect> {
        self.clips.last().copied()
    }

    /// Registers an interactive area. Areas registered later win where they overlap.
    pub fn interact(&mut self, id: impl Hash, r: Rect) -> Response {
        let id = self.id(id);
        if !self.enabled() {
            return Response::default();
        }
        let r = self.clipped(r);
        if !r.is_empty() {
            self.mem.hits.push((id, r));
        }
        let m = &self.mem;
        let hot = m.hot == id;
        let held = m.active == id && self.input.down[0];
        let p = self.input.mouse.unwrap_or(m.press_at);
        let hovered = hot && (m.active == 0 || m.active == id);
        let mut out = Response {
            hovered,
            held,
            pressed: self.input.pressed[0] && hot,
            clicked: self.input.released[0] && m.active == id && hot,
            double_clicked: self.input.double && self.input.pressed[0] && hot,
            right_clicked: self.input.released[1] && hot,
            middle_clicked: self.input.released[2] && hot,
            drag: if held { (p.0 - m.press_at.0, p.1 - m.press_at.1) } else { (0.0, 0.0) },
            hover_t: 0.0,
            press_t: 0.0,
        };
        out.hover_t = self.toggle_t(("hover", id), hovered);
        out.press_t = self.toggle_t(("press", id), held && hot);
        out
    }
    /// True once if this key was pressed; consumes it. `vk::*`
    pub fn key(&mut self, vk: u16) -> bool {
        self.key_with(vk, false, false, false)
    }
    pub fn key_with(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
        if !self.enabled() {
            return false;
        }
        match self.input.keys.iter().position(|k| k.vk == vk && k.ctrl == ctrl && k.shift == shift && k.alt == alt) {
            Some(i) => {
                self.input.keys.remove(i);
                true
            }
            None => false,
        }
    }
    pub fn hit_rects(&self) -> impl Iterator<Item = &Rect> {
        self.mem.hits.iter().map(|h| &h.1)
    }
    pub fn has_text_focus(&self) -> bool {
        self.mem.focus != 0
    }
    pub fn clear_focus(&mut self) {
        self.mem.focus = 0;
    }

    // ---- groups ----

    /// Draws `f` with group opacity, blur, clip, fade or transform.
    /// A clip also limits interaction inside.
    pub fn layer<R>(&mut self, l: Layer, f: impl FnOnce(&mut Ui) -> R) -> R {
        if let Some((r, _)) = l.clip {
            let c = self.clipped(r);
            self.clips.push(c);
        }
        self.gfx.begin_layer(l);
        let r = f(self);
        self.gfx.end_layer();
        if l.clip.is_some() {
            self.clips.pop();
        }
        r
    }
    pub fn clip<R>(&mut self, r: Rect, radius: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.layer(Layer { clip: Some((r, radius)), ..Default::default() }, f)
    }

    /// A gesture that began in a scrollable list belongs to that list, even at its limit.
    pub(crate) fn swipe_up(&self) -> Option<(f32, f32)> {
        match (self.input.pan, self.mem.pan) {
            (Some(Pan { start, swipe_up: true, .. }), Some((0, _))) => Some(start),
            _ => None,
        }
    }

    /// Vertical scroll region. `f` receives the content rect, already offset, `content_h` tall.
    pub fn scroll(&mut self, id: impl Hash, r: Rect, content_h: f32, f: impl FnOnce(&mut Ui, Rect)) {
        let id = self.id(id);
        let max = (content_h - r.h).max(0.0);
        let target_id = self.id(("scroll-target", id));
        let frame = self.frame;
        if self.enabled() && max > 0.0 {
            let c = self.clipped(r);
            self.mem.scrolls.push((id, c));
        }
        let wheel = if self.mem.hot_scroll == id { std::mem::take(&mut self.input.wheel) } else { 0.0 };
        let pan = self.mem.pan.filter(|(target, _)| *target == id).map_or(0.0, |(_, dy)| dy);
        let t = {
            let e = self.mem.anims.entry(target_id).or_insert((Anim::at(0.0), frame));
            e.1 = frame;
            e.0.v = (e.0.v - wheel * 64.0 - pan).clamp(0.0, max);
            e.0.target = e.0.v;
            e.0.v
        };
        let y = self.spring(("scroll", id), t, Spring { response: 0.22, damping: 1.0 }).clamp(-20.0, max + 20.0);
        let top = (y / 16.0).clamp(0.0, 1.0) * 14.0;
        let bot = ((max - y) / 16.0).clamp(0.0, 1.0) * 14.0;
        let l = Layer { clip: Some((r, 0.0)), fade_y: (max > 0.0).then_some((r, top, bot)), ..Default::default() };
        self.layer(l, |ui| f(ui, rect(r.x, r.y - y, r.w, content_h.max(r.h))));
    }
    /// Scrolls region `id` so that [y, y+h) in content space is visible.
    pub fn scroll_to(&mut self, id: impl Hash, view_h: f32, y: f32, h: f32) {
        let id = self.id(id);
        let target_id = self.id(("scroll-target", id));
        if let Some(e) = self.mem.anims.get_mut(&target_id) {
            if y < e.0.v {
                e.0.v = y;
            } else if y + h > e.0.v + view_h {
                e.0.v = y + h - view_h;
            }
            e.0.target = e.0.v;
        }
    }
}
