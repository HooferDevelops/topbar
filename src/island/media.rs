use super::{Compact, Glow, PAD, View, quick};
use crate::gfx::{Image, Layer, T, icons};
use crate::services::media::{self, MediaCmd};
use crate::state::State;
use crate::ui::*;
use std::cell::{Cell, RefCell};

const REWIND: &str = "M2.97 10.9L10.63 5.8Q12.3 4.7 12.3 6.7L12.3 17.3Q12.3 19.3 10.63 18.2L2.97 13.1Q1.3 12 2.97 10.9Z\
    M13.37 10.9L21.03 5.8Q22.7 4.7 22.7 6.7L22.7 17.3Q22.7 19.3 21.03 18.2L13.37 13.1Q11.7 12 13.37 10.9Z";
const FORWARD: &str = "M21.03 10.9L13.37 5.8Q11.7 4.7 11.7 6.7L11.7 17.3Q11.7 19.3 13.37 18.2L21.03 13.1Q22.7 12 21.03 10.9Z\
    M10.63 10.9L2.97 5.8Q1.3 4.7 1.3 6.7L1.3 17.3Q1.3 19.3 2.97 18.2L10.63 13.1Q12.3 12 10.63 10.9Z";
const PLAY: &str = "M6 5.8Q6 3.2 8.22 4.55L18.28 10.65Q20.5 12 18.28 13.35L8.22 19.45Q6 20.8 6 18.2Z";
const PAUSE: &str = "M4 4.25Q4 2.75 5.5 2.75L7.8 2.75Q9.3 2.75 9.3 4.25L9.3 19.75Q9.3 21.25 7.8 21.25L5.5 21.25Q4 21.25 4 19.75Z\
    M14.7 4.25Q14.7 2.75 16.2 2.75L18.5 2.75Q20 2.75 20 4.25L20 19.75Q20 21.25 18.5 21.25L16.2 21.25Q14.7 21.25 14.7 19.75Z";

// ---- track changes ----

const CHANGE: f64 = 0.38;

/// Remembers the previous value for a moment so that the two can cross over.
#[derive(Default)]
struct Swap<T> {
    now: T,
    old: T,
    at: Option<f64>,
}

impl<T: Clone + PartialEq> Swap<T> {
    /// The old value and progress 0..1 while changing. `live` is false if nothing was on screen before.
    fn step(&mut self, v: &T, time: f64, live: bool) -> Option<(T, f32)> {
        if self.now != *v {
            self.old = std::mem::replace(&mut self.now, v.clone());
            self.at = live.then_some(time);
        }
        let t = (time - self.at?) / CHANGE;
        if t >= 1.0 {
            self.at = None;
        }
        (t < 1.0).then(|| (self.old.clone(), t as f32))
    }
}

/// Shared by the island, the dashboard row and the panel, which show the same track.
#[derive(Default)]
struct Look {
    title: Swap<String>,
    artist: Swap<String>,
    art: Swap<Option<Image>>,
    /// Fraction under the pointer while a seek bar is dragged.
    scrub: Option<(u64, f32)>,
}

thread_local! {
    static LOOK: RefCell<Look> = RefCell::default();
}

/// True if this place was already on screen in the last frames.
fn live(ui: &mut Ui) -> bool {
    ui.spring_from("live", 0.0, 1.0, Spring { response: 0.02, damping: 1.0 }) == 1.0
}

fn swap<T: Clone + PartialEq>(ui: &mut Ui, pick: fn(&mut Look) -> &mut Swap<T>, v: &T, live: bool) -> Option<(T, f32)> {
    let r = LOOK.with_borrow_mut(|l| pick(l).step(v, ui.time, live));
    if r.is_some() {
        ui.repaint();
    }
    r
}

/// Fades out at the right edge if it does not fit.
fn fading_text(ui: &mut Ui, r: Rect, s: &str, t: T) {
    if ui.text_w(s, t) <= r.w {
        ui.text(r, s, t);
    } else {
        let t = T { align: crate::gfx::text::Align::Start, clip: true, ..t };
        ui.layer(Layer { fade_x: Some((r, 0.0, 32.0)), ..Default::default() }, |ui| ui.text(r, s, t));
    }
}

fn crossing(ui: &mut Ui, s: &str, change: Option<(String, f32)>, draw: impl Fn(&mut Ui, &str)) {
    let Some((old, k)) = change else { return draw(ui, s) };
    let e = anim::ease_in_out(k);
    let out = Layer { opacity: 1.0 - anim::ease_in_out(k / 0.6), blur: e * 9.0, offset: (-14.0 * e, 0.0), ..Default::default() };
    ui.layer(out, |ui| draw(ui, &old));
    let into = Layer { opacity: anim::ease_in_out((k - 0.2) / 0.8), blur: (1.0 - e) * 9.0, offset: (14.0 * (1.0 - e), 0.0), ..Default::default() };
    ui.layer(into, |ui| draw(ui, s));
}

fn cover(ui: &mut Ui, r: Rect, radius: f32, s: &State, live: bool) {
    let one = |ui: &mut Ui, a: &Option<Image>, o: f32| match a {
        Some(img) => ui.image(img, r, radius, o),
        None => {
            ui.fill(r, radius, ui.theme.track.fade(o));
            ui.icon(r, icons::MUSIC, (r.h * 0.42).min(56.0), white(0.6 * o));
        }
    };
    let art = s.media.art.clone().filter(|_| s.media.active);
    match swap(ui, |l| &mut l.art, &art, live) {
        Some((old, k)) => {
            one(ui, &old, if art.is_some() { 1.0 } else { 1.0 - k });
            one(ui, &art, anim::ease_in_out(k));
        }
        None => one(ui, &art, 1.0),
    }
}

/// The artwork's colour, gliding from track to track.
fn tint(ui: &mut Ui, s: &State) -> Color {
    let c = s.media.art_color.unwrap_or(ui.theme.accent);
    let mut f = |i: u8, v: f32| ui.spring(("tint", i), v, Spring::SMOOTH);
    Color::rgb(f(0, c.r), f(1, c.g), f(2, c.b))
}

// ---- island ----

/// How long paused media keeps the island.
const GRACE: f64 = 6.0;

#[derive(Default)]
pub struct MediaCompact {
    /// When it last played.
    last: Cell<Option<f64>>,
}

const TITLE: T = T::new(15.0).bold();

/// Five level bars, 18 px wide.
pub fn bars(ui: &mut Ui, r: Rect, s: &State, c: Color) {
    let playing = s.media.playing;
    let on = ui.spring("bars-on", playing as u8 as f32, Spring::SMOOTH);
    let n = s.media.bands.len();
    let (l, ch, hue) = c.to_oklch();
    for i in 0..n {
        let v = if s.demo { 0.35 + 0.6 * ((ui.time * (5.0 + i as f64 * 1.3) + i as f64 * 1.9).sin() * 0.5 + 0.5) as f32 } else { s.media.bands[i] };
        let h = 2.5 + (v * on).clamp(0.0, 1.0) * (r.h - 2.5);
        let c = Color::from_oklch(l, ch, hue + i as f32 / (n - 1) as f32 * 0.8 - 0.15);
        ui.fill(rect(r.x + i as f32 * 4.0, r.cy() - h * 0.5, 2.5, h), 1.25, c);
    }
    if playing {
        if s.demo {
            ui.repaint_after(1.0 / 30.0);
        } else {
            // New levels bring their own frames; this keeps them coming after a silence.
            media::want_levels();
            ui.repaint_after(0.4);
        }
    }
}

impl Compact for MediaCompact {
    fn active(&self, s: &State) -> bool {
        if s.media.playing {
            self.last.set(Some(s.time));
        }
        s.media.active && self.last.get().is_some_and(|t| s.time - t < GRACE)
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        346.0
    }
    fn min_width(&self) -> Option<f32> {
        Some(80.0)
    }
    fn side_height(&self) -> Option<f32> {
        Some(72.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let live = live(ui);
        let on = ui.toggle_t("on", s.media.playing);
        let side = s.cfg.edge.vertical();
        let mut q = r.inset_xy(8.0, 0.0);
        let a = if side { r.center(32.0, 32.0).offset(0.0, -11.0) } else { q.cut_left(28.0).center(28.0, 28.0) };
        let radius = if side { 11.0 } else { 8.0 };
        cover(ui, a, radius, s, live);
        let hit = ui.interact("art", a.inset(if side { -3.0 } else { -4.0 }));
        if hit.hover_t > 0.0 {
            ui.fill(a, radius, black(0.55 * hit.hover_t));
            let size = a.w * (0.5 - 0.06 * hit.press_t);
            play_glyph(ui, a.center(size, size), on, white(0.95 * hit.hover_t));
        }
        if hit.clicked {
            media::send(s, MediaCmd::PlayPause);
            ui.repaint();
        }
        if !s.media.playing
            && let Some(t) = self.last.get()
        {
            if ui.enabled() && ui.input.mouse.is_some_and(|(x, y)| r.contains(x, y)) {
                self.last.set(Some(s.time));
            }
            ui.repaint_after(t + GRACE - s.time + 0.01);
        }
        let (_, ch, h) = tint(ui, s).to_oklch();
        let b = if side { r.center(18.5, 15.0).offset(0.0, 20.0) } else { q.cut_right(24.0).left_center(18.5, 15.0) };
        let sound = !s.audio.devices.is_empty();
        if sound {
            let button = if side { b.center(36.0, 24.0) } else { b.center(30.0, 28.0) };
            let hit = ui.interact("levels", button);
            ui.fill(button, 12.0, ui.theme.text.fade(0.10 * hit.hover_t + 0.06 * hit.press_t));
            if hit.clicked {
                let anchor = if side { button.center(r.w, button.h) } else { button.center(button.w, r.h) };
                ui.cmd(Cmd::Popover(anchor, Box::new(Volume)));
            }
            if hit.hovered && ui.input.wheel != 0.0 {
                quick::nudge_volume(ui, s);
            }
        }
        bars(ui, b, s, Color::from_oklch(0.68, ch.clamp(0.05, 0.13), h));
        if side {
            return;
        }
        q.cut_left(10.0);
        q.cut_right(12.0);
        if sound && q.w >= 164.0 {
            quick::volume_control(ui, q.cut_right(100.0), s);
            q.cut_right(14.0);
        }
        if q.w < 32.0 {
            return;
        }
        let change = swap(ui, |l| &mut l.title, &s.media.title, live);
        let t = TITLE.color(white(lerp(0.6, 0.95, on)));
        crossing(ui, &s.media.title, change, |ui, s| fading_text(ui, q, s, t));
    }
    fn badge(&mut self, ui: &mut Ui, r: Rect, s: &State) -> bool {
        let c = s.media.art_color.unwrap_or(ui.theme.strong);
        let (_, ch, h) = c.to_oklch();
        ui.circle(r.cx(), r.cy(), 12.0, Color::from_oklch(0.34, ch.min(0.12), h));
        ui.symbol(r, icons::MUSIC, 11.0, 1.0);
        true
    }
}

// ---- controls ----

struct Volume;

impl View for Volume {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (240.0, 48.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if s.audio.devices.is_empty() {
            ui.cmd(Cmd::ClosePopover);
            return;
        }
        volume_keys(ui, s);
        quick::volume_control(ui, r.inset_xy(16.0, 4.0), s);
    }
}

fn volume_keys(ui: &mut Ui, s: &mut State) {
    if ui.key(b'M' as u16) {
        quick::toggle_mute(s);
    }
    let delta = ui.key(vk::UP) as i8 - ui.key(vk::DOWN) as i8;
    if delta != 0 {
        quick::set_volume(s, quick::step(s.audio.volume, delta as f32));
    }
}

/// Pause turning into play as `playing` goes from 1 to 0.
fn play_glyph(ui: &mut Ui, r: Rect, playing: f32, c: Color) {
    for (d, k) in [(PAUSE, playing), (PLAY, 1.0 - playing)] {
        if k > 0.0 {
            let z = 0.6 + 0.4 * k;
            ui.svg(d, 24.0, r.center(r.w * z, r.h * z), c.fade(k));
        }
    }
}

/// Round button; `draw` gets the glyph box and colour. `push` moves the glyph while pressed.
fn round(ui: &mut Ui, id: &str, r: Rect, size: f32, enabled: bool, push: f32, draw: impl FnOnce(&mut Ui, Rect, Color)) -> bool {
    let q = if enabled { ui.interact(id, r) } else { Response::default() };
    let on = ui.toggle_t((id, "enabled"), enabled);
    ui.fill(r, r.h * 0.5, white(0.10 * q.hover_t));
    let z = size * (1.0 - 0.10 * q.press_t);
    draw(ui, r.center(z, z).offset(push * q.press_t, 0.0), white(lerp(0.28, 0.95, on)));
    q.clicked
}

/// Previous, play and next centred on `c`, `step` apart.
fn transport(ui: &mut Ui, c: (f32, f32), step: f32, hit: f32, size: f32, s: &mut State) {
    let at = |i: f32| rect(c.0 + i * step - hit * 0.5, c.1 - hit * 0.5, hit, hit);
    let m = &s.media;
    let (active, next, prev) = (m.active, m.active && m.can_next, m.active && m.can_prev);
    let on = ui.toggle_t("playing", m.playing);
    let mut cmd = None;
    if round(ui, "prev", at(-1.0), size, prev, -3.0, |ui, r, c| ui.svg(REWIND, 24.0, r, c)) {
        cmd = Some(MediaCmd::Prev);
    }
    if round(ui, "play", at(0.0), size, active, 0.0, |ui, r, c| play_glyph(ui, r, on, c)) {
        cmd = Some(MediaCmd::PlayPause);
    }
    if round(ui, "next", at(1.0), size, next, 3.0, |ui, r, c| ui.svg(FORWARD, 24.0, r, c)) {
        cmd = Some(MediaCmd::Next);
    }
    if let Some(c) = cmd {
        media::send(s, c);
        ui.repaint();
    }
}

/// "3:08", "1:02:07".
fn clock(secs: f64) -> String {
    let t = secs.max(0.0) as u64;
    let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// Elapsed time, seekable bar and length on one line.
fn seek_line(ui: &mut Ui, r: Rect, s: &mut State, t: T, live: bool) {
    let (dur, pos) = (s.media.duration, s.media.pos(s.time));
    if dur <= 0.0 {
        return;
    }
    let id = ui.id("seek");
    let total = clock(dur);
    let tw = ui.text_w(&total, t);
    // Room for the longest time, so the bar does not move as digits come and go.
    let ew = if dur >= 600.0 { tw } else { tw.max(ui.text_w("0:00", t)) };
    let mut q = r;
    let left = q.cut_left(ew);
    let right = q.cut_right(tw);
    let bar = q.inset_xy(8.0, 0.0);
    let hit = if s.media.can_seek { ui.interact("seek", bar.inset_xy(-4.0, (bar.h - 22.0).min(0.0) * 0.5)) } else { Response::default() };
    let under = ui.input.mouse.map(|(x, _)| ((x - bar.x) / bar.w).clamp(0.0, 1.0));

    let mut drag = LOOK.with_borrow(|l| l.scrub).filter(|d| d.0 == id && live).map(|d| d.1);
    if hit.held {
        drag = under.or(drag);
        LOOK.with_borrow_mut(|l| l.scrub = drag.map(|f| (id, f)));
    } else if let Some(f) = drag.take() {
        LOOK.with_borrow_mut(|l| l.scrub = None);
        if ui.enabled() {
            media::send(s, MediaCmd::Seek(f as f64 * dur));
            ui.repaint();
        }
    }

    let real = drag.map_or(s.media.pos(s.time) / dur, |f| f as f64) as f32;
    // Follows playback exactly, but glides over jumps.
    let shown = ui.spring("lag", real, Spring { response: 0.18, damping: 1.0 });
    let shown = if drag.is_some() { real } else { shown };
    let lit = hit.hover_t.max(hit.press_t);
    let line = bar.center(bar.w, 6.0 + 2.0 * lit);
    let round = line.h * 0.5;
    ui.fill(line, round, white(0.22));
    let part = |ui: &mut Ui, x0: f32, x1: f32, c: Color| {
        if x1 > x0 {
            ui.clip(rect(x0, line.y, x1 - x0, line.h), 0.0, |ui| ui.fill(line, round, c));
        }
    };
    let x = line.x + line.w * shown.clamp(0.0, 1.0);
    if hit.hovered
        && drag.is_none()
        && let Some(f) = under
    {
        part(ui, x, line.x + line.w * f, white(0.20 * hit.hover_t));
    }
    part(ui, line.x, x, white(lerp(0.84, 0.96, lit)));

    let ahead = if hit.held { drag } else { under.filter(|_| hit.hovered) };
    let label = clock(ahead.map_or(pos, |f| f as f64 * dur));
    let k = ui.toggle_t("ahead", ahead.is_some());
    ui.text(left, &label, t.color(t.color.mix(white(0.95), k)));
    ui.text(right, &total, t.right());
    if s.media.playing {
        ui.repaint_after(0.1);
    }
}

/// Artwork, title, artist, progress and transport, 64 px tall, centred in `r`.
pub fn row(ui: &mut Ui, r: Rect, s: &mut State) {
    ui.scope("media-row", |ui| {
        let live = live(ui);
        let r = r.left_center(r.w, 64.0);
        let art = r.left_center(64.0, 64.0);
        ui.layer(Layer { blur: 9.0, opacity: 0.45, offset: (0.0, 5.0), ..Default::default() }, |ui| ui.fill(art.inset(3.0), 14.0, black(1.0)));
        cover(ui, art, 14.0, s, live);
        if s.media.active {
            let q = ui.interact("art", art);
            ui.fill(art, 14.0, white(0.12 * q.hover_t));
            if q.clicked {
                ui.cmd(Cmd::Open(super::Panel::Media));
            }
        }
        transport(ui, (r.right() - 67.0, r.cy()), 47.0, 40.0, 25.0, s);
        let col = rect(art.right() + 14.0, r.y, (r.w - 64.0 - 14.0 - 150.0).max(40.0), r.h);
        // Without a timeline the two lines sit in the middle.
        let has_time = s.media.active && s.media.duration > 0.0;
        let drop = ui.spring("drop", if has_time { 0.0 } else { 12.0 }, Spring::SMOOTH);
        let line = |y: f32, h: f32| rect(col.x, col.y + y - h * 0.5, col.w, h);
        let (title, artist) = if s.media.active { (s.media.title.clone(), s.media.artist.clone()) } else { ("No media".into(), String::new()) };
        let alone = artist.is_empty();
        let lone = ui.spring("lone", if alone { 10.0 } else { 0.0 }, Spring::SMOOTH);
        let c = swap(ui, |l| &mut l.title, &title, live);
        let t = T::new(16.0).bold().color(if s.media.active { ui.theme.text } else { ui.theme.faint });
        crossing(ui, &title, c, |ui, s| _ = ui.text(line(9.5 + drop + lone, 22.0), s, t));
        let c = swap(ui, |l| &mut l.artist, &artist, live);
        crossing(ui, &artist, c, |ui, s| _ = ui.text(line(30.0 + drop, 20.0), s, T::new(14.5).dim()));
        let k = ui.toggle_t("time", has_time);
        if has_time {
            ui.layer(Layer { opacity: k, ..Default::default() }, |ui| seek_line(ui, line(56.0, 16.0), s, T::new(13.5).medium().dim().tabular(), live));
        }
    });
}

// ---- panel ----

const ART: f32 = 240.0;
const VOLUME_H: f32 = 36.0;

#[derive(Default)]
pub struct MediaView {
    tint: Option<Color>,
    /// Animated heights of the optional rows.
    artist_h: f32,
    time_h: f32,
    volume_h: f32,
}

impl View for MediaView {
    fn size(&mut self, ui: &mut Ui, s: &State) -> (f32, f32) {
        if !s.media.active {
            self.tint = None;
            return (380.0, 200.0);
        }
        self.tint = Some(tint(ui, s));
        self.artist_h = ui.spring("artist-h", if s.media.artist.is_empty() { 0.0 } else { 22.0 }, Spring::SNAPPY).max(0.0);
        self.time_h = ui.spring("time-h", if s.media.duration > 0.0 { 32.0 } else { 0.0 }, Spring::SNAPPY).max(0.0);
        self.volume_h = VOLUME_H * ui.toggle_t("volume-row", !s.audio.devices.is_empty());
        (380.0, self.height())
    }
    fn glow(&self, _s: &State) -> Option<Glow> {
        self.tint.map(|c| (c.alpha(0.38), (0.5, 0.36), 330.0))
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let live = live(ui);
        let size = (ART + r.h - self.height()).clamp(0.0, ART);
        let mut r = r.inset(PAD);
        let head = super::header(ui, &mut r, "Media");
        if !s.media.active {
            let c = ui.theme.faint;
            ui.icon(r, icons::MUSIC, 34.0, c);
            return;
        }
        sessions(ui, head, s);
        self.keys(ui, s);

        let on = ui.spring("on", s.media.playing as u8 as f32, Spring::SNAPPY);
        let slot = r.cut_top(size).center(size, size);
        let z = lerp(0.92, 1.0, on);
        let art = slot.center(size * z, size * z);
        if let Some(img) = &s.media.art {
            ui.layer(Layer { blur: 26.0, opacity: 0.35 + 0.25 * on.clamp(0.0, 1.0), offset: (0.0, 8.0), ..Default::default() }, |ui| ui.image(img, art, 20.0, 1.0));
        }
        cover(ui, art, 18.0, s, live);

        r.cut_top(18.0);
        let line = r.cut_top(26.0);
        let c = swap(ui, |l| &mut l.title, &s.media.title, live);
        crossing(ui, &s.media.title, c, |ui, s| fading_text(ui, line, s, T::new(19.0).bold().center()));
        let line = Rect { h: 22.0, ..r.cut_top(self.artist_h) };
        let c = swap(ui, |l| &mut l.artist, &s.media.artist, live);
        crossing(ui, &s.media.artist, c, |ui, s| fading_text(ui, line, s, T::new(14.5).dim().center()));

        let line = r.cut_top(self.time_h);
        if s.media.duration > 0.0 {
            let k = (self.time_h / 32.0).clamp(0.0, 1.0);
            let line = rect(line.x, line.bottom() - 20.0, line.w, 20.0);
            ui.layer(Layer { opacity: k, ..Default::default() }, |ui| seek_line(ui, line, s, T::new(13.0).medium().dim().tabular(), live));
        }

        r.cut_top(8.0);
        let line = r.cut_top(56.0);
        transport(ui, (line.cx(), line.cy()), 64.0, 52.0, 30.0, s);
        self.modes(ui, line, s);
        if !s.audio.devices.is_empty() {
            volume_keys(ui, s);
            ui.layer(Layer { opacity: self.volume_h / VOLUME_H, ..Default::default() }, |ui| {
                quick::volume_control(ui, r.cut_top(self.volume_h).inset_xy(10.0, 0.0), s);
            });
        }
    }
}

impl MediaView {
    fn height(&self) -> f32 {
        432.0 + self.artist_h + self.time_h + self.volume_h
    }

    fn keys(&mut self, ui: &mut Ui, s: &mut State) {
        let t = s.media.pos(s.time);
        let cmd = if ui.key(vk::SPACE) {
            Some(MediaCmd::PlayPause)
        } else if s.media.can_seek && ui.key(vk::LEFT) {
            Some(MediaCmd::Seek(t - 5.0))
        } else if s.media.can_seek && ui.key(vk::RIGHT) {
            Some(MediaCmd::Seek(t + 5.0))
        } else if s.media.can_prev && ui.key_with(vk::LEFT, true, false, false) {
            Some(MediaCmd::Prev)
        } else if s.media.can_next && ui.key_with(vk::RIGHT, true, false, false) {
            Some(MediaCmd::Next)
        } else {
            None
        };
        if let Some(c) = cmd {
            media::send(s, c);
            ui.repaint();
        }
    }

    /// Shuffle and repeat, where the player has them.
    fn modes(&mut self, ui: &mut Ui, line: Rect, s: &mut State) {
        let (_, ch, h) = self.tint.unwrap_or(ui.theme.accent).to_oklch();
        let lit = Color::from_oklch(0.80, ch.min(0.13), h);
        let mode = |ui: &mut Ui, id: &str, x: f32, glyph: &str, on: bool| {
            let r = rect(x - 20.0, line.cy() - 20.0, 40.0, 40.0);
            let t = ui.toggle_t((id, "on"), on);
            let hit = round(ui, id, r, 16.0, true, 0.0, |ui, g, _| ui.icon(g, glyph, g.h, white(0.55).mix(lit, t)));
            ui.circle(r.cx(), r.cy() + 14.5, 1.75 * t, lit.fade(t));
            hit
        };
        if let Some(on) = s.media.shuffle
            && mode(ui, "shuffle", line.x + 20.0, icons::SHUFFLE, on)
        {
            media::send(s, MediaCmd::Shuffle);
            ui.repaint();
        }
        if let Some(n) = s.media.repeat
            && mode(ui, "repeat", line.right() - 20.0, if n == 1 { icons::REPEAT_ONE } else { icons::REPEAT }, n > 0)
        {
            media::send(s, MediaCmd::Repeat);
            ui.repaint();
        }
    }
}

/// Switches between players when there are several.
fn sessions(ui: &mut Ui, r: Rect, s: &mut State) {
    let names = s.media.sessions.clone();
    if names.len() < 2 {
        return;
    }
    let widest = names.iter().map(|n| ui.text_w(n, T::new(12.5).semibold())).fold(0.0, f32::max);
    let w = ((widest + 26.0).clamp(56.0, 112.0) * names.len() as f32 + 6.0).min(r.w);
    let items: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut i = s.media.current.min(names.len() - 1);
    if ui.segmented("sessions", r.right_center(w, 28.0), &items, &mut i) {
        media::send(s, MediaCmd::Session(i));
        ui.repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::config::Config;
    use crate::gfx::{Gfx, target::TextureTarget};

    #[test]
    fn compact_volume_drag_wheel_and_mute_leave_playback_alone() -> anyhow::Result<()> {
        let gfx = Gfx::new("")?;
        let target = TextureTarget::new(&gfx, (800, 540))?;
        let cfg = Config { left: vec![], right: vec![], ..Default::default() };
        let mut s = State::demo(cfg.into());
        s.screen.h = 540.0;
        let mut app = App::new(gfx, s);
        let frame = |app: &mut App| app.frame(&target.surface, 1.0, 1.0 / 60.0, None);
        frame(&mut app)?;
        let r = app.island.targets(&app.s).next().unwrap().0;
        let track = *app.ui.hit_rects().find(|q| q.w == 72.0 && q.cy() == r.cy()).unwrap();
        let press = |app: &mut App, x: f32, down: bool| {
            let input = &mut app.ui.input;
            input.mouse = Some((x, r.cy()));
            input.down[0] = down;
            input.pressed[0] = down;
            input.released[0] = !down;
            frame(app)
        };
        press(&mut app, track.cx(), true)?;
        assert_eq!(app.s.audio.volume, 0.5);
        app.ui.input.mouse = Some((track.right() + 40.0, r.cy()));
        frame(&mut app)?;
        assert_eq!(app.s.audio.volume, 1.0);
        press(&mut app, track.cx(), false)?;
        let speaker = track.x - 19.0;
        press(&mut app, speaker, true)?;
        press(&mut app, speaker, false)?;
        assert!(app.s.audio.muted);
        app.ui.input.mouse = Some((track.cx(), r.cy()));
        app.ui.input.wheel = -2.0;
        frame(&mut app)?;
        assert_eq!(app.s.audio.volume, 0.96);
        assert!(!app.s.audio.muted);
        assert!(app.s.media.playing);
        assert!(!app.wants_focus());
        Ok(())
    }
}
