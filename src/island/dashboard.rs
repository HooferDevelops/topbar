use super::{Panel, View, calendar, layouts, media};
use crate::gfx::{Image, Layer, T, icons};
use crate::services::layouts::Preset;
use crate::services::media::Media;
use crate::state::State;
use crate::ui::*;
use chrono::{NaiveDate, Timelike};

const W: f32 = 438.0;
const SIDE: f32 = 18.0;
/// Height of the greeting.
const HEAD: f32 = 75.0;
/// Media row plus the space under it.
const MEDIA: f32 = 82.0;
const MEDIA_H: f32 = 65.0;
const CARD: f32 = 69.0;
const GAP: f32 = 9.0;
const BOTTOM: f32 = 14.0;
/// Event rows: height and distance.
const ROW: f32 = 34.0;
const PITCH: f32 = 39.0;
const ROWS_AT: f32 = 105.0;
const MORE: f32 = 35.0;
const EVENTS: usize = 3;
/// Same feel as the panel's own height, so both move together.
const RESIZE: Spring = Spring { response: 0.36, damping: 0.9 };

const LABEL: T = T::new(13.0).semibold().dim();
const SIDE_LABEL: T = T::new(13.0).medium().faint();
const VALUE: T = T::new(15.5).bold();
const NONE: T = T::new(15.5).medium().faint();

/// Card icons, 16*16.
const TIMER: &str =
    "M8 3.4a5.6 5.6 0 1 1 0 11.2a5.6 5.6 0 1 1 0-11.2z M7.35 5.9L7.35 9.5 9.5 11.5 10.4 10.55 8.65 8.95 8.65 5.9z M6.4 1.2h3.2a.6.6 0 0 1 0 1.3h-3.2a.6.6 0 0 1 0-1.3z";
const MOON: &str = "M14 8.8A6.1 6.1 0 1 1 7.2 2 4.9 4.9 0 0 0 14 8.8z";
const LAYERS: &str = "M8 1.4L14.8 4.9 8 8.4 1.2 4.9z M1.2 8L2.9 7.1 8 9.75 13.1 7.1 14.8 8 8 11.5z M1.2 11.1L2.9 10.2 8 12.85 13.1 10.2 14.8 11.1 8 14.6z";
const TILES: &str = "M3 2h3a1.3 1.3 0 0 1 1.3 1.3v9.4a1.3 1.3 0 0 1-1.3 1.3h-3a1.3 1.3 0 0 1-1.3-1.3v-9.4a1.3 1.3 0 0 1 1.3-1.3z M10 2h3a1.3 1.3 0 0 1 1.3 1.3v2.4a1.3 1.3 0 0 1-1.3 1.3h-3a1.3 1.3 0 0 1-1.3-1.3v-2.4a1.3 1.3 0 0 1 1.3-1.3z M10 8.4h3a1.3 1.3 0 0 1 1.3 1.3v3a1.3 1.3 0 0 1-1.3 1.3h-3a1.3 1.3 0 0 1-1.3-1.3v-3a1.3 1.3 0 0 1 1.3-1.3z";
const BELL: &str = "M8 1.4a4.7 4.7 0 0 0-4.7 4.7v2.7l-1.3 2.4a.6.6 0 0 0 .55.9h10.9a.6.6 0 0 0 .55-.9l-1.3-2.4v-2.7a4.7 4.7 0 0 0-4.7-4.7z M6.2 13a1.9 1.9 0 0 0 3.6 0z";

#[derive(Default)]
pub struct Dashboard {
    /// What the media row showed last, so it can fade out with its content.
    media: Media,
    light: Light,
    /// Day shown in the calendar card, and the one it replaced.
    day: Option<NaiveDate>,
    old_day: Option<NaiveDate>,
    closed: Option<f64>,
}

fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

/// "1:02:03" or "4:05"; whole seconds, rounded up.
fn countdown(secs: f32) -> String {
    let s = secs.max(0.0).ceil() as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// First of the rows to show for a day with `n` events: from the start, but once some are over
/// keep only the latest of those. `over[i]` = event i has ended.
fn first_row(over: &[bool]) -> usize {
    let n = over.len();
    let next = over.iter().position(|o| !o).unwrap_or(n);
    next.saturating_sub(1).min(n.saturating_sub(EVENTS))
}

/// Ids of the events to show on `d`, and how many more there are.
fn agenda(s: &State, d: NaiveDate) -> (Vec<String>, usize) {
    let all = s.calendar.on(d);
    let over: Vec<bool> = all.iter().map(|e| d == s.now.date_naive() && !e.all_day && e.end <= s.now).collect();
    let ids: Vec<String> = all.iter().skip(first_row(&over)).take(EVENTS).map(|e| e.id.clone()).collect();
    let more = all.len() - ids.len();
    (ids, more)
}
fn today_h(rows: usize, more: usize) -> f32 {
    ROWS_AT + rows as f32 * PITCH + if more > 0 { MORE } else { 0.0 } + ROW + 12.0
}

/// Text that fades in when it changes.
fn fresh_text(ui: &mut Ui, id: &str, r: Rect, text: &str, t: T) -> f32 {
    let k = ui.spring_from((id, text), 0.0, 1.0, Spring { response: 0.28, damping: 1.0 }).clamp(0.0, 1.0);
    if k > 0.995 {
        return ui.text(r, text, t);
    }
    ui.layer(Layer { opacity: k, blur: (1.0 - k) * 4.0, offset: (0.0, (1.0 - k) * 4.0), ..Default::default() }, |ui| ui.text(r, text, t))
}

/// Card with an icon (a tick if None) and label on top. Returns the response and the line for the value.
fn card(ui: &mut Ui, id: &str, r: Rect, icon: Option<&'static str>, label: &str) -> (Response, Rect) {
    let q = ui.interact(id, r);
    back(ui, r, q.hover_t, q.press_t);
    let at = rect(r.x + 14.5, r.y + 11.5, 15.0, 15.0);
    match icon {
        Some(d) => ui.svg(d, 16.0, at, white(0.66)),
        None => ui.icon(at, icons::CHECK, 13.0, white(0.66)),
    }
    ui.text(rect(r.x + 36.0, r.y + 9.0, r.w - 50.0, 20.0), label, LABEL);
    (q, rect(r.x + 14.0, r.y + 34.5, r.w - 28.0, 24.0))
}
fn back(ui: &Ui, r: Rect, hover: f32, press: f32) {
    let th = ui.theme;
    ui.fill(r, 14.0, th.card.fade(1.1).mix(th.card_hover, hover).fade(1.0 - 0.25 * press));
}
fn aside(ui: &mut Ui, r: Rect, text: &str, fade: f32) {
    let c = ui.theme.faint.fade(fade);
    ui.text(rect(r.x + 14.0, r.y + 9.0, r.w - 28.0, 20.0), text, SIDE_LABEL.right().color(c));
}

/// Time left and a bar behind it. `frac` = share left.
fn running(ui: &mut Ui, id: &str, v: Rect, left: f32, frac: f32, total: f32, paused: bool) {
    let text = countdown(left);
    let c = if paused { ui.theme.dim } else { ui.theme.text };
    let w = ui.rolling_text((id, "left"), v, &text, VALUE.color(c));
    let bar = rect(v.x + w + 12.0, v.cy() - 2.5, v.w - w - 12.0, 5.0);
    let f = ui.spring((id, "bar"), frac, Spring::SMOOTH);
    let accent = ui.theme.accent;
    ui.progress(bar, f, accent.fade(if paused { 0.5 } else { 1.0 }));
    if !paused && left > 0.0 {
        let next = (left.fract() as f64).max(0.02);
        ui.repaint_after(next.min((total / bar.w.max(1.0)).clamp(0.05, 1.0) as f64));
    }
}

impl Dashboard {
    fn head(&self, ui: &mut Ui, r: Rect, s: &State) {
        let hm = s.clock(s.now, false);
        let suffix = if s.cfg.time_24h { "" } else { ["AM", "PM"][(s.now.hour() >= 12) as usize] };
        const BIG: T = T::new(26.0).bold().tabular();
        const SMALL: T = T::new(14.0).semibold().dim();
        let right = r.right() - 20.5;
        let sw = if suffix.is_empty() { 0.0 } else { ui.text_w(suffix, SMALL) + 5.0 };
        let cw = ui.text_w(&hm, BIG);
        ui.rolling_text("clock", rect(right - sw - cw, r.y + 20.0, cw, 32.0), &hm, BIG);
        ui.text(rect(right - sw + 5.0, r.y + 30.5, sw, 20.0), suffix, SMALL);

        let x = r.x + 21.0;
        let w = right - sw - cw - 16.0 - x;
        let name = if s.cfg.name.trim().is_empty() { s.user.name.trim() } else { s.cfg.name.trim() };
        let hi = greeting(s.now.hour());
        let hi = if name.is_empty() { hi.to_string() } else { format!("{hi}, {name}") };
        fresh_text(ui, "greeting", rect(x, r.y + 16.0, w, 26.0), &hi, T::new(19.0).bold());

        const SUB: T = T::new(14.0).medium().dim();
        let mut line = rect(x, r.y + 40.0, w, 20.0);
        let date = s.now.format("%a, %b %-d").to_string();
        let Some(e) = s.calendar.next(s.now) else {
            ui.text(line, &date, SUB);
            return;
        };
        // A long title gives way, never the time.
        let (date, at) = (format!("{date} · "), format!(" at {}", s.clock(e.start, true)));
        let (dw, aw) = (ui.text_w(&date, SUB), ui.text_w(&at, SUB));
        ui.text(line.cut_left(dw), &date, SUB);
        let tw = ui.text_w(&e.title, SUB).min((line.w - aw).max(0.0));
        let tw = ui.text(Rect { w: tw, ..line }, &e.title, SUB);
        line.cut_left(tw);
        ui.text(line, &at, SUB);
    }

    fn timer(ui: &mut Ui, r: Rect, s: &State) {
        let (q, v) = card(ui, "timer", r, Some(TIMER), "Timer");
        if q.clicked {
            ui.cmd(Cmd::Open(Panel::Timer));
        }
        let Some(t) = s.timers.front(s.now) else {
            fresh_text(ui, "timer-v", v, "Start one", NONE);
            return;
        };
        let side = match s.timers.items.len() {
            1 if t.ringing => String::new(),
            1 => t.label.clone(),
            n => n.to_string(),
        };
        let side_w = r.w - 100.0;
        ui.text(rect(r.right() - 14.0 - side_w, r.y + 9.0, side_w, 20.0), &side, SIDE_LABEL.right());
        if t.ringing {
            let k = 0.5 + 0.5 * ((s.time * 6.0).sin() as f32 * 0.5 + 0.5);
            ui.repaint_after(1.0 / 30.0);
            let c = ui.theme.strong;
            ui.svg(BELL, 16.0, v.left_center(16.0, 16.0), c.fade(k));
            let label = if t.label.is_empty() { "Done" } else { &t.label };
            ui.text(rect(v.x + 24.0, v.y, v.w - 24.0, v.h), label, VALUE);
        } else {
            let left = t.left(s.now);
            running(ui, "timer-v", v, left, left / t.total_s.max(1) as f32, t.total_s as f32, t.paused.is_some());
        }
    }

    fn focus(ui: &mut Ui, r: Rect, s: &State) {
        let (q, v) = card(ui, "focus", r, Some(MOON), "Focus");
        if q.clicked {
            ui.cmd(Cmd::Open(Panel::Focus));
        }
        let Some(f) = &s.focus.session else {
            fresh_text(ui, "focus-v", v, "Start a session", NONE);
            return;
        };
        let secs = |d: chrono::Duration| (d.num_milliseconds() as f32 / 1000.0).max(0.0);
        let left = f.paused_s.map_or_else(|| secs(f.ends - s.now), |p| p as f32);
        // Pausing moves the end, so the configured length is the better guess at the total.
        let set = 60.0 * if f.on_break { s.cfg.focus.break_min } else { s.cfg.focus.work_min } as f32;
        let total = if left <= set { set } else { secs(f.ends - f.started) }.max(1.0);
        if f.on_break {
            aside(ui, r, "Break", 1.0);
        } else if f.round > 1 {
            aside(ui, r, &format!("Round {}", f.round), 1.0);
        }
        running(ui, "focus-v", v, left, left / total, total, f.paused_s.is_some());
    }

    fn stash(ui: &mut Ui, r: Rect, s: &State) {
        let (q, mut v) = card(ui, "stash", r, Some(LAYERS), "Stash");
        if q.clicked {
            ui.cmd(Cmd::Open(Panel::Stash));
        }
        let Some(i) = s.stash.items.first() else {
            fresh_text(ui, "stash-v", v, "Empty", NONE);
            return;
        };
        aside(ui, r, &plural(s.stash.items.len(), "item", "items"), 1.0);
        if let Some(t) = &i.thumb {
            let k = ui.spring_from(("thumb", i.id), 0.0, 1.0, Spring::QUICK).clamp(0.0, 1.0);
            ui.image(t, v.cut_left(24.0).left_center(24.0, 24.0), 6.0, k);
            v.cut_left(9.0);
        }
        let name = if i.name.trim().is_empty() { i.text.lines().next().unwrap_or("") } else { &i.name };
        fresh_text(ui, "stash-v", v, name.trim(), VALUE);
    }

    fn layouts(ui: &mut Ui, r: Rect, s: &mut State) {
        let (q, v) = card(ui, "layouts", r, Some(TILES), "Layouts");
        let over = ui.enabled() && ui.input.mouse.is_some_and(|(x, y)| r.contains(x, y));
        let t = ui.toggle_t("layouts-over", over);
        if t > 0.0 {
            // Stays lit while the pointer is on one of the pictures.
            let th = ui.theme;
            ui.fill(r, 14.0, white((th.card_hover.a - th.card.a) * (t - q.hover_t).max(0.0)));
        }
        let active = s.layouts.active;
        if active.is_some() && s.layouts.count > 0 {
            aside(ui, r, &plural(s.layouts.count, "window", "windows"), 1.0 - t);
        }
        let portrait = s.screen.w < s.screen.h;
        let cell = 38.0;
        let strip = r.right_center(cell * 6.0 + 8.0, 36.0);
        let mut named = active;
        for (i, p) in Preset::ALL.into_iter().enumerate() {
            let k = ((t * 1.6 - i as f32 * 0.12).clamp(0.0, 1.0)).powi(2);
            if k <= 0.0 {
                continue;
            }
            let c = rect(strip.x + i as f32 * cell, strip.y, cell, strip.h);
            let q = if t > 0.4 { ui.interact(("preset", i), c) } else { Response::default() };
            if q.hovered {
                named = Some(p);
            }
            if q.clicked {
                layouts::choose(s, Some(p));
            }
            let on = ui.toggle_t(("preset-on", i), active == Some(p));
            let th = ui.theme;
            let c = c.offset((1.0 - k) * 10.0, 0.0);
            ui.fill(c.center(36.0, 30.0), 8.0, white(0.10 * q.hover_t * k));
            layouts::glyph(ui, c, p, portrait, white(0.42 + 0.4 * q.hover_t).mix(th.strong, on).fade(k * (1.0 - 0.25 * q.press_t)));
        }
        if q.clicked {
            ui.cmd(Cmd::Open(Panel::Layouts));
        }
        let (text, st) = match named {
            Some(p) => (p.name(), if named == active { VALUE } else { VALUE.color(white(0.7)) }),
            None => ("Off", NONE),
        };
        fresh_text(ui, "layouts-v", Rect { w: r.w - strip.w - 24.0, ..v }, text, st);
    }

    fn todo(ui: &mut Ui, r: Rect, s: &State) {
        let (q, v) = card(ui, "todo", r, None, "To do");
        if q.clicked {
            ui.cmd(Cmd::Open(Panel::Todo));
        }
        match s.todos.first() {
            Some(t) => {
                aside(ui, r, &format!("{} left", s.todos.left()), 1.0);
                fresh_text(ui, "todo-v", v, &t.text, VALUE)
            }
            None => fresh_text(ui, "todo-v", v, if s.todos.items.is_empty() { "Empty" } else { "Done" }, NONE),
        };
    }

    fn notes(ui: &mut Ui, r: Rect, s: &State) {
        let (q, v) = card(ui, "notes", r, Some(if s.notes.dnd { MOON } else { BELL }), "Notifications");
        if q.clicked {
            ui.cmd(Cmd::Open(Panel::Notifications));
        }
        let today = s.now.date_naive();
        let n = s.notes.items.iter().filter(|n| n.at.is_some_and(|t| t.date_naive() == today)).count();
        if n > 0 {
            aside(ui, r, &format!("{n} today"), 1.0);
        }
        match s.notes.items.first() {
            Some(n) => {
                let what = [&n.title, &n.body].into_iter().map(|t| t.trim()).find(|t| !t.is_empty()).unwrap_or("");
                let text = match (n.app.trim(), what) {
                    ("", t) | (t, "") => t.to_string(),
                    (a, t) if a == t => t.to_string(),
                    (a, t) => format!("{a}: {t}"),
                };
                fresh_text(ui, "notes-v", v, &text, VALUE)
            }
            None => fresh_text(ui, "notes-v", v, if s.notes.allowed { "None" } else { "Off" }, NONE),
        };
    }

    /// The calendar card; `r` has the height it is animating through.
    fn today(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        back(ui, r, 0.0, 0.0);
        let today = s.now.date_naive();
        let day = s.calendar.selected.unwrap_or(today);
        if self.day != Some(day) {
            self.old_day = self.day.replace(day);
        }

        let label = match (day - today).num_days() {
            0 => "Today".to_string(),
            1 => "Tomorrow".to_string(),
            -1 => "Yesterday".to_string(),
            _ => day.format("%a, %b %-d").to_string(),
        };
        let head = rect(r.x + 8.0, r.y + 8.0, 46.0 + ui.text_w(&label, LABEL), 26.0);
        let q = ui.interact("today", head);
        ui.fill(head, 8.0, white(0.06 * q.hover_t));
        calendar_icon(ui, rect(r.x + 16.0, r.y + 15.0, 12.0, 12.0));
        fresh_text(ui, "day", rect(r.x + 36.0, r.y + 11.0, 160.0, 20.0), &label, LABEL.color(white(0.6 + 0.3 * q.hover_t)));
        let b = ui.icon_button("expand", rect(r.right() - 38.0, r.y + 6.0, 30.0, 30.0), icons::EXPAND, 12.0, white(0.72));
        if b.clicked || (q.clicked && day == today) {
            ui.cmd(Cmd::Open(Panel::Calendar));
        } else if q.clicked {
            s.calendar.selected = None;
        }

        let inner = r.inset_xy(14.0, 0.0);
        ui.scope("week", |ui| calendar::week_strip(ui, rect(inner.x, r.y + 40.0, inner.w, 56.0), s));

        let field = rect(inner.x, r.bottom() - 12.0 - ROW, inner.w, ROW);
        let area = rect(inner.x, r.y + ROWS_AT, inner.w, field.y - r.y - ROWS_AT);
        // Days cross-fade; rows within a day slide.
        let k = ui.spring_from(("agenda", day), if self.old_day.is_some() { 0.0 } else { 1.0 }, 1.0, Spring { response: 0.26, damping: 1.0 }).clamp(0.0, 1.0);
        if k >= 1.0 {
            self.old_day = None;
        }
        ui.clip(area, 0.0, |ui| {
            if let Some(d) = self.old_day {
                ui.set_disabled(true);
                ui.layer(Layer { opacity: 1.0 - k, ..Default::default() }, |ui| Self::events(ui, area, d, s));
                ui.set_disabled(false);
            }
            ui.layer(Layer { opacity: k, ..Default::default() }, |ui| Self::events(ui, area, day, s));
        });
        ui.scope("add", |ui| calendar::quick_add(ui, field, s));
    }

    fn events(ui: &mut Ui, r: Rect, day: NaiveDate, s: &mut State) {
        let (ids, more) = agenda(s, day);
        ui.scope(day, |ui| {
            for (i, id) in ids.iter().enumerate() {
                let y = ui.spring(("y", id), i as f32 * PITCH, Spring::SNAPPY);
                let k = ui.spring_from(("on", id), 0.0, 1.0, Spring::QUICK).clamp(0.0, 1.0);
                ui.layer(Layer { opacity: k, ..Default::default() }, |ui| calendar::event_row(ui, rect(r.x, r.y + y, r.w, ROW), s, id));
            }
            if more > 0 {
                let y = ui.spring("more-y", ids.len() as f32 * PITCH, Spring::SNAPPY);
                let text = format!("{more} more");
                let at = rect(r.x, r.y + y + 1.0, ui.text_w(&text, LABEL) + 20.0, 27.0);
                let q = ui.interact("more", at);
                ui.fill(at, 9.0, white(0.06 * q.hover_t));
                ui.text(at.inset_xy(10.0, 0.0), &text, LABEL.color(white(0.6 + 0.3 * q.hover_t)));
                if q.clicked {
                    ui.cmd(Cmd::Open(Panel::Calendar));
                }
            }
        });
    }
}

fn calendar_icon(ui: &Ui, r: Rect) {
    ui.fill(r, 3.0, hex(0x2F80F5));
    ui.fill(rect(r.x, r.y + 3.4, r.w, r.h - 3.4), 2.6, hex(0xD5E6FF));
    for (i, j) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1)] {
        ui.fill(rect(r.x + 2.3 + i as f32 * 2.9, r.y + 5.2 + j as f32 * 3.0, 1.7, 1.7), 0.4, hex(0x3D78D8));
    }
}

impl View for Dashboard {
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        // Coming back from another panel keeps the day; a fresh look starts at today.
        if self.closed.is_none_or(|t| s.time - t > 30.0) {
            s.calendar.selected = None;
        }
        (self.day, self.old_day) = (None, None);
    }
    fn close(&mut self, s: &mut State) {
        self.closed = Some(s.time);
    }
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let (rows, more) = agenda(s, s.calendar.selected.unwrap_or(s.now.date_naive()));
        let media = if s.media.active { MEDIA } else { 0.0 };
        (W, HEAD + media + 4.0 * (CARD + GAP) + today_h(rows.len(), more) + BOTTOM)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let (rows, more) = agenda(s, s.calendar.selected.unwrap_or(s.now.date_naive()));
        let end = today_h(rows.len(), more);
        let open = s.media.active;
        let media_k = ui.spring("media", open as u8 as f32, RESIZE).max(0.0);
        let today = ui.spring("today-h", end, RESIZE);
        let fixed = HEAD + 4.0 * (CARD + GAP) + BOTTOM;
        let now = fixed + media_k * MEDIA + today;
        let fits = fixed + if open { MEDIA } else { 0.0 } + end <= r.h + 1.0;
        // `r` is where the panel is going. While shrinking there is still more to show.
        let r = if fits { Rect { h: r.h.max(now), ..r } } else { r };

        self.light.draw(ui, r, s);
        self.head(ui, r, s);

        let mut body = r;
        body.cut_top(HEAD);
        let content = if fits { body.h } else { now - HEAD };
        ui.scroll("body", body, content, |ui, c| {
            let mut c = rect(c.x + SIDE, c.y, c.w - SIDE * 2.0, now - HEAD);
            if open {
                self.media = s.media.clone();
            }
            if media_k > 0.35 {
                // Gone by the time the cards slide over it.
                let k = ((media_k - 0.35) / 0.65).clamp(0.0, 1.0);
                let at = rect(c.x, c.y, c.w, MEDIA_H);
                let l = Layer { opacity: k, blur: (1.0 - k) * 8.0, scale: (0.96 + 0.04 * k, at.cx(), at.y), ..Default::default() };
                // The service may have cleared its state already.
                if !open {
                    ui.set_disabled(true);
                    std::mem::swap(&mut self.media, &mut s.media);
                }
                ui.layer(l, |ui| ui.scope("media", |ui| media::row(ui, at, s)));
                if !open {
                    std::mem::swap(&mut self.media, &mut s.media);
                    ui.set_disabled(false);
                }
            }
            c.cut_top(media_k * MEDIA);
            let mut line = || {
                let l = c.cut_top(CARD);
                c.cut_top(GAP);
                l
            };
            let (a, b, l, d) = (line(), line(), line(), line());
            let half = a.cols(2, GAP);
            Self::timer(ui, half[0], s);
            Self::focus(ui, half[1], s);
            Self::stash(ui, b, s);
            Self::layouts(ui, l, s);
            let half = d.cols(2, GAP);
            Self::todo(ui, half[0], s);
            Self::notes(ui, half[1], s);
            self.today(ui, rect(c.x, c.y, c.w, today), s);
        });
    }
}

/// Soft light behind the panel, painted from the cover: its blurred shades across the body and
/// its main colour glowing from the right.
#[derive(Default)]
struct Light {
    /// Cover id, or its colour if there is no picture.
    key: Option<(u64, [u32; 3])>,
    now: Option<Image>,
    old: Option<Image>,
    count: u32,
}

impl Light {
    fn draw(&mut self, ui: &mut Ui, r: Rect, s: &State) {
        let m = &s.media;
        if m.active && (m.art.is_some() || m.art_color.is_some()) {
            let c = m.art_color.unwrap_or_else(|| m.art.as_ref().map_or(Color::default(), |a| a.dominant()));
            let key = Some((m.art.as_ref().map_or(0, |a| a.id), [c.r.to_bits(), c.g.to_bits(), c.b.to_bits()]));
            if key != self.key {
                self.key = key;
                self.old = self.now.replace(paint_light(m.art.as_ref(), c));
                self.count += 1;
            }
        }
        // Glass has its own light; the cover only adds a hint of colour.
        let full = if s.cfg.style == crate::config::Style::Glass { 0.22 } else { 1.0 };
        let on = ui.spring("light", if m.active { full } else { 0.0 }, Spring::SMOOTH).clamp(0.0, 1.0);
        let k = ui.spring_from(("light", self.count), if self.old.is_some() { 0.0 } else { 1.0 }, 1.0, Spring { response: 0.7, damping: 1.0 }).clamp(0.0, 1.0);
        if k >= 1.0 {
            self.old = None;
        }
        // Painted for the full panel and cut off below, so a shorter one keeps its proportions.
        let full = Rect { h: r.h.max(786.0), ..r };
        let l = |opacity| Layer { opacity, clip: Some((r.inset(1.0), 27.0)), fade_y: Some((r, 0.0, 56.0)), ..Default::default() };
        if let Some(i) = self.old.as_ref().filter(|_| on > 0.0) {
            ui.layer(l(on), |ui| ui.image(i, full, 0.0, 1.0));
        }
        if let Some(i) = self.now.as_ref().filter(|_| on > 0.0) {
            ui.layer(l(on * k), |ui| ui.image(i, full, 0.0, 1.0));
        }
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    anim::ease_in_out((x - a) / (b - a))
}

fn paint_light(art: Option<&Image>, main: Color) -> Image {
    const N: usize = 8;
    let lab = |c: Color| {
        let (l, ch, h) = c.to_oklch();
        [l, ch * h.cos(), ch * h.sin()]
    };
    let mut grid = [[lab(main); N]; N];
    if let Some(a) = art.filter(|a| a.w > 0 && a.h > 0) {
        for (j, row) in grid.iter_mut().enumerate() {
            for (i, cell) in row.iter_mut().enumerate() {
                let span = |k: usize, n: u32| (k * n as usize / N, ((k + 1) * n as usize / N).max(k * n as usize / N + 1).min(n as usize));
                let ((x0, x1), (y0, y1)) = (span(i, a.w), span(j, a.h));
                let step = ((x1 - x0) / 12).max(1);
                let (mut c, mut n) = ([0f32; 3], 0f32);
                for y in (y0..y1).step_by(step) {
                    for x in (x0..x1).step_by(step) {
                        let p = &a.px[(y * a.w as usize + x) * 4..][..4];
                        let w = p[3] as f32 / 255.0;
                        c.iter_mut().zip(p).for_each(|(c, p)| *c += *p as f32 / 255.0 * w);
                        n += w;
                    }
                }
                if n > 0.0 {
                    *cell = lab(Color::rgb(c[0] / n, c[1] / n, c[2] / n));
                }
            }
        }
    }
    let (w, h) = (73u32, 131u32);
    let near = |at: f32| -> [f32; N] {
        let mut v = std::array::from_fn(|i| (-((i as f32 + 0.5) / N as f32 - at).powi(2) / (2.0 * 0.13 * 0.13)).exp());
        let sum: f32 = v.iter().sum();
        v.iter_mut().for_each(|x| *x /= sum);
        v
    };
    let (_, mc, mh) = main.to_oklch();
    let mc = (mc * 0.75).min(0.05);
    let glow = [0.35, mc * mh.cos(), mc * mh.sin()];
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let wy = near(v);
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let wx = near(u);
            let mut c = [0f32; 3];
            for (j, row) in grid.iter().enumerate() {
                for (i, g) in row.iter().enumerate() {
                    (0..3).for_each(|k| c[k] += g[k] * wx[i] * wy[j]);
                }
            }
            // The cover's shades, close to neutral.
            let ch = (c[1] * c[1] + c[2] * c[2]).sqrt();
            let q = if ch > 1e-4 { (ch * 0.2).min(0.009) / ch } else { 0.0 };
            let blob = |cx: f32, cy: f32, rx: f32, ry: f32| (-((u - cx) / rx).powi(2) - ((v - cy) / ry).powi(2)).exp();
            let shade = 0.05 * blob(0.25, 0.58, 0.40, 0.10);
            c = [(0.28 + 0.12 * (c[0] - 0.6)).clamp(0.22, 0.32) - shade, c[1] * q, c[2] * q];
            let g = (blob(0.85, 0.47, 0.42, 0.15) + 0.9 * blob(0.28, 0.24, 0.40, 0.11)).min(1.0);
            (0..3).for_each(|k| c[k] += (glow[k] - c[k]) * g);
            // Nothing in the top right corner; darker towards the bottom left.
            let a = smooth(0.0, 0.25, v + (1.0 - u) * 0.25) * (1.0 - smooth(0.74, 1.0, v) * (1.0 - 0.85 * u));
            let c = Color::from_oklch(c[0], (c[1] * c[1] + c[2] * c[2]).sqrt(), c[2].atan2(c[1]));
            // Dithered, or the gradients band.
            let n = ((x * 7 + y * 13) % 5) as f32 / 5.0 - 0.4;
            px.extend([c.r, c.g, c.b, 0.94 * a].map(|v| (v * 255.0 + 0.5 + n * 0.5).clamp(0.0, 255.0) as u8));
        }
    }
    Image::from_rgba(w, h, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!([4, 5, 11, 12, 17, 18, 23, 0].map(greeting), {
            let (m, a, e) = ("Good morning", "Good afternoon", "Good evening");
            [e, m, m, a, a, e, e, e]
        });
        assert_eq!([0.0, 0.2, 59.6, 272.0, 3600.0, 3723.4].map(countdown), ["0:00", "0:01", "1:00", "4:32", "1:00:00", "1:02:04"]);
        assert_eq!((plural(1, "item", "items"), plural(0, "item", "items")), ("1 item".into(), "0 items".into()));
    }

    #[test]
    fn past_events_make_room() {
        let f = |done: usize, n: usize| first_row(&(0..n).map(|i| i < done).collect::<Vec<_>>());
        assert_eq!([f(0, 0), f(0, 5), f(1, 5), f(2, 5), f(3, 5), f(5, 5)], [0, 0, 0, 1, 2, 2]);
        assert_eq!([f(3, 3), f(2, 2), f(4, 4)], [0, 0, 1]);
    }

    #[test]
    fn light_is_dark_enough_for_text() {
        for c in [white(1.0), hex(0xFF0000), hex(0x00FF66), black(1.0), hex(0x3366FF)] {
            let art = Image::from_rgba(4, 4, [c.r, c.g, c.b, 1.0].map(|v| (v * 255.0) as u8).repeat(16));
            for i in [paint_light(Some(&art), c), paint_light(None, c)] {
                assert!(i.px.chunks_exact(4).all(|p| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * (p[2] as f32) < 90.0));
            }
        }
    }
}
