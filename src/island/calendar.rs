use super::View;
use super::todo::check;
use crate::gfx::{Layer, T, icons};
use crate::island::Panel;
use crate::services::calendar::rrule::{Freq, Rule};
use crate::services::calendar::{self, CalCmd, Edit, Event, Quick, day_label, parse_quick, quick, style, zones};
use crate::state::State;
use crate::ui::*;
use chrono::{DateTime, Datelike, Days, Duration, Local, NaiveDate, NaiveTime, Timelike};

const WEEKDAY: T = T::new(12.0).medium();
const NUMBER: T = T::new(15.0).bold();
const REPEAT: &str = icons::REPEAT;
const WARNING: &str = "\u{E7BA}";
/// Map pin, 24×24.
const PIN: &str = "M12 2.500a7 7 0 0 0-7 7c0 5 7 12 7 12s7-7 7-12a7 7 0 0 0-7-7z M12 7.200a2.300 2.300 0 1 0 0 4.600a2.300 2.300 0 1 0 0-4.600z";
const PAGE: Spring = Spring { response: 0.36, damping: 0.92 };

fn today(s: &State) -> NaiveDate {
    s.now.date_naive()
}
fn selected(s: &State) -> NaiveDate {
    s.calendar.selected.unwrap_or(today(s))
}
fn select(s: &mut State, d: NaiveDate) {
    s.calendar.selected = (d != today(s)).then_some(d);
}
fn add_days(d: NaiveDate, n: i64) -> NaiveDate {
    d.checked_add_signed(Duration::days(n)).unwrap_or(d)
}
fn week_start(d: NaiveDate, first: u8) -> NaiveDate {
    let i = (d.weekday().num_days_from_sunday() + 7 - (first % 7) as u32) % 7;
    d.checked_sub_days(Days::new(i as u64)).unwrap_or(d)
}
/// Months since year 0.
fn month_no(d: NaiveDate) -> i32 {
    d.year() * 12 + d.month0() as i32
}
fn month_first(m: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1).unwrap_or_default()
}

/// Slides between numbered pages; `off` is how far the view still is from its page.
#[derive(Clone, Debug, Default)]
struct Pager {
    off: Anim,
    drag: f32,
    wheel: f32,
}
impl Pager {
    fn turn(&mut self, n: i32) {
        self.off.v = (self.off.v - n as f32).clamp(-1.0, 1.0);
    }
    /// Handles wheel and drag over `r`. Returns pages to turn, and whether the pointer is
    /// dragging (so a release is not a click).
    fn input(&mut self, ui: &mut Ui, q: &Response, w: f32) -> (i32, bool) {
        let mut n = 0;
        if q.hovered && ui.input.wheel != 0.0 {
            self.wheel += std::mem::take(&mut ui.input.wheel);
            n = -self.wheel.trunc() as i32;
            self.wheel = self.wheel.fract();
        }
        let dragged = self.drag.abs() > 5.0;
        if q.held {
            self.drag = q.drag.0;
        } else if self.drag != 0.0 {
            let d = std::mem::take(&mut self.drag) / w;
            self.off.v -= d;
            if d.abs() > 0.12 {
                n -= d.signum() as i32;
            }
        }
        (n, dragged)
    }
    fn step(&mut self, ui: &mut Ui) {
        self.off.step(0.0, PAGE, ui.dt);
        if !self.off.settled() {
            ui.repaint();
        }
    }
    /// Draws the one or two pages in view: `f(ui, page offset, x offset)`.
    fn pages(&self, ui: &mut Ui, r: Rect, mut f: impl FnMut(&mut Ui, i32, f32)) {
        let pos = self.off.v - if self.drag.abs() > 5.0 { self.drag / r.w } else { 0.0 };
        let near = (pos - pos.round()).abs();
        if near < 0.001 {
            return f(ui, pos.round() as i32, 0.0);
        }
        let k = (near * 10.0).min(1.0) * 22.0;
        ui.layer(Layer { clip: Some((r, 0.0)), fade_x: Some((r, k, k)), ..Default::default() }, |ui| {
            for p in [pos.floor(), pos.ceil()] {
                f(ui, p as i32, (p - pos) * r.w);
            }
        });
    }
}

fn dots(ui: &Ui, cx: f32, cy: f32, n: u8, c: Color) {
    let n = n.min(3) as i32;
    for i in 0..n {
        ui.circle(cx + (i as f32 - (n - 1) as f32 * 0.5) * 5.8, cy, 1.75, c);
    }
}

thread_local! {
    static STRIP: std::cell::RefCell<Pager> = Default::default();
}
fn turn_week(s: &mut State, n: i32) {
    if n != 0 {
        s.calendar.ui.week.0 = (s.calendar.ui.week.0 + n).clamp(-5000, 5000);
        STRIP.with_borrow_mut(|p| p.turn(n));
    }
}

/// Seven days with event dots. Click selects, wheel or drag changes the week.
pub fn week_strip(ui: &mut Ui, r: Rect, s: &mut State) {
    ui.scope("week-strip", |ui| {
        let (now, sel) = (today(s), selected(s));
        let base = week_start(now, s.cfg.week_start);
        if s.calendar.ui.week.1 != Some(sel) {
            let w = ((week_start(sel, s.cfg.week_start) - base).num_days() / 7) as i32;
            let first = s.calendar.ui.week.1.is_none();
            let n = w - s.calendar.ui.week.0;
            if first {
                s.calendar.ui.week.0 = w
            } else {
                turn_week(s, n)
            }
            s.calendar.ui.week.1 = Some(sel);
        }
        let q = ui.interact("strip", r);
        let (n, dragged) = STRIP.with_borrow_mut(|p| p.input(ui, &q, r.w));
        turn_week(s, n);
        let shown = add_days(base, s.calendar.ui.week.0 as i64 * 7);
        let cell = r.w / 7.0;
        let over = ui.input.mouse.filter(|_| q.hovered && !dragged).map(|(x, _)| add_days(shown, ((x - r.x) / cell).clamp(0.0, 6.0) as i64));
        if let Some(d) = over.filter(|_| q.clicked) {
            select(s, d);
            s.calendar.ui.week.1 = Some(d);
        }
        let sel = selected(s);
        let pager = STRIP.with_borrow_mut(|p| {
            p.step(ui);
            p.clone()
        });
        let th = ui.theme;
        let k = r.h / 56.0;
        pager.pages(ui, r, |ui, page, dx| {
            let first = add_days(shown, page as i64 * 7);
            let counts = s.calendar.counts(first, 7);
            for i in 0..7usize {
                let d = add_days(first, i as i64);
                let c = rect(r.x + dx + i as f32 * cell, r.y, cell, r.h);
                let on = ui.toggle_t(("sel", d), d == sel);
                let hov = ui.toggle_t(("hov", d), over == Some(d));
                let box_ = c.center((cell - 1.5).min(52.0) * (0.92 + 0.08 * on.max(hov)), r.h * (0.92 + 0.08 * on.max(hov)));
                ui.fill(box_, 12.0, white((0.12 * on).max(0.06 * hov)));
                ui.text(rect(c.x, r.y + 2.0 * k, c.w, 16.0 * k), &d.format("%a").to_string(), WEEKDAY.color(white(0.60 + 0.12 * on)).center());
                let n = rect(c.x, r.y + 23.0 * k, c.w, 20.0 * k);
                if d == now {
                    ui.circle(n.cx(), n.cy(), 13.8 * k, th.strong);
                }
                ui.text(n, &d.day().to_string(), NUMBER.color(if d == now { th.on_strong } else { th.text }).center());
                dots(ui, c.cx(), r.y + 51.5 * k, counts[i], th.accent);
            }
        });
    });
}

/// Start of an event as seen from `day`.
fn time_label(s: &State, e: &Event, day: NaiveDate) -> String {
    let (a, b) = (e.start.date_naive(), e.end.date_naive());
    if e.all_day || (a < day && b > day) {
        "All day".into()
    } else if a < day {
        format!("\u{2013} {}", s.clock(e.end, true))
    } else {
        s.clock(e.start, true)
    }
}
/// "2:00 – 2:45 PM", with days where they matter.
fn span_label(s: &State, e: &Event) -> String {
    let day = |d| day_label(d, today(s));
    let (a, b) = (e.start.date_naive(), e.end.date_naive());
    if e.all_day {
        let last = add_days(b, -1);
        return if last <= a { day(a) } else { format!("{} \u{2013} {}", day(a), day(last)) };
    }
    if a != b && !(e.end - e.start <= Duration::hours(12)) {
        return format!("{} {} \u{2013} {} {}", day(a), s.clock(e.start, true), day(b), s.clock(e.end, true));
    }
    let same = (e.start.hour() < 12) == (e.end.hour() < 12);
    if e.start == e.end { s.clock(e.start, true) } else { format!("{} \u{2013} {}", s.clock(e.start, !same), s.clock(e.end, true)) }
}

/// Time and title, as in the dashboard.
fn event_line(ui: &mut Ui, r: Rect, s: &State, e: &Event, day: NaiveDate) {
    let live = !e.all_day && e.start <= s.now && s.now < e.end;
    let t = ui.toggle_t("live", live);
    if t > 0.0 {
        let c = ui.theme.accent.fade(t);
        ui.fill(rect(r.x + 4.0, r.y + 10.0, 3.0, r.h - 20.0), 1.5, c);
    }
    ui.text(rect(r.x + 12.0, r.y, 78.0, r.h), &time_label(s, e, day), T::new(14.0).medium().color(white(0.58)).tabular());
    let x = if s.cfg.time_24h && !e.all_day { 70.0 } else { 95.0 };
    let mut q = rect(r.x + x, r.y, r.w - x - 12.0, r.h);
    if !e.repeat.is_empty() {
        let i = q.cut_right(18.0);
        ui.icon(i.right_center(12.0, 12.0), REPEAT, 10.5, white(0.32));
    }
    if !e.location.is_empty() && r.w > 380.0 {
        let st = T::new(13.0).color(white(0.40));
        let w = ui.text_w(&e.title, T::new(14.5).semibold());
        let l = ui.text_w(&e.location, st).min(q.w - w - 16.0).min(q.w * 0.45);
        if l > 30.0 {
            let l = q.cut_right(l);
            q.cut_right(10.0);
            ui.text(l, &e.location, st.right());
        }
    }
    ui.text(q, &e.title, T::new(14.5).semibold());
}

/// One event of the selected day; a click opens it in the Calendar panel.
pub fn event_row(ui: &mut Ui, r: Rect, s: &mut State, id: &str) {
    let Some(e) = s.calendar.get(id).cloned() else { return };
    let day = selected(s);
    ui.scope(("event-row", id), |ui| {
        let q = ui.interact("row", r);
        let th = ui.theme;
        ui.fill(r, 10.0, th.card.mix(th.card_hover, q.hover_t).fade(1.0 - 0.25 * q.press_t));
        event_line(ui, r, s, &e, day);
        if q.clicked {
            s.calendar.ui.reveal = Some(id.into());
            ui.cmd(Cmd::Open(Panel::Calendar));
        }
    });
}

/// Short form of what a quick-add line will create.
fn meaning(s: &State, q: &Quick, day: NaiveDate) -> (&'static str, String) {
    match q {
        Quick::Event(e) if e.all_day => (icons::CALENDAR, span_label(s, e)),
        Quick::Event(e) => {
            let d = e.start.date_naive();
            let time = if e.end - e.start == Duration::hours(1) { s.clock(e.start, true) } else { span_label(s, e) };
            (icons::CALENDAR, if d == day { time } else { format!("{} {time}", day_label(d, today(s))) })
        }
        Quick::Todo { due, .. } => (icons::CHECK, due.map_or(String::new(), |d| day_label(d, today(s)))),
    }
}

/// Glyph and label at the right end of an add field. Cuts its space from `r`.
pub(super) fn meaning_chip(ui: &mut Ui, r: &mut Rect, m: Option<(&'static str, String)>, repeats: bool) {
    let t = ui.toggle_t("chip", m.is_some());
    let Some((glyph, label)) = m else { return };
    let st = T::new(12.5).semibold();
    let w = ui.text_w(&label, st);
    let full = 18.0 + if label.is_empty() { 0.0 } else { w + 4.0 } + if repeats { 16.0 } else { 0.0 };
    let mut c = r.cut_right(full);
    r.cut_right(10.0);
    let a = ui.theme.accent;
    ui.layer(Layer { opacity: t, blur: (1.0 - t) * 4.0, offset: ((1.0 - t) * 8.0, 0.0), ..Default::default() }, |ui| {
        ui.text(c.cut_right(if label.is_empty() { 0.0 } else { w }), &label, st.color(a));
        if repeats {
            ui.icon(c.cut_right(16.0), REPEAT, 10.5, a);
        }
        ui.icon(c.cut_right(18.0), glyph, 12.0, a);
    });
}

/// Check mark drawn up to `t`.
pub(super) fn tick(ui: &Ui, cx: f32, cy: f32, k: f32, t: f32, w: f32, c: Color) {
    let p = [(-3.9, 0.2), (-1.1, 3.0), (4.1, -2.9)].map(|(x, y)| (cx + x * k, cy + y * k));
    let part = |a: (f32, f32), b: (f32, f32), t: f32| (lerp(a.0, b.0, t), lerp(a.1, b.1, t));
    let (a, b) = ((t / 0.35).clamp(0.0, 1.0), ((t - 0.35) / 0.65).clamp(0.0, 1.0));
    if a > 0.0 {
        ui.line(p[0], part(p[0], p[1], a), w, c);
    }
    if b > 0.0 {
        ui.line(p[1], part(p[1], p[2], b), w, c);
    }
}

/// Field that adds an event or a to-do to the selected day.
pub fn quick_add(ui: &mut Ui, r: Rect, s: &mut State) {
    const SHOWN: f64 = 1.9;
    ui.scope("quick-add", |ui| {
        let day = selected(s);
        let name = if day == today(s) { "today".to_string() } else { day.format("%a %-d").to_string() };
        let mut text = std::mem::take(&mut s.calendar.ui.draft);
        let meant = (!text.trim().is_empty()).then(|| parse_quick(&text, day, s.now));
        let age = s.calendar.ui.added.as_ref().map_or(f64::MAX, |a| s.time - a.2);
        let showing = ui.toggle_t("showing", age < SHOWN && text.is_empty());

        let th = ui.theme;
        let flash = (1.0 - age as f32 / 0.7).clamp(0.0, 1.0);
        ui.fill(r, 10.0, white(0.05).mix(th.strong.alpha(0.34), flash * flash));
        let mut inner = r.inset_xy(12.0, 0.0);
        let repeats = matches!(&meant, Some(Quick::Event(e)) if !e.repeat.is_empty());
        let chip = meant.as_ref().map(|q| meaning(s, q, day));
        meaning_chip(ui, &mut inner, chip, repeats);
        let hint = format!("Add to {name}: Dentist 3pm, or a thing to do");
        let wake = !ui.has_text_focus() && !ui.input.text.trim().is_empty();
        let o = ui.layer(Layer { opacity: 1.0 - showing, ..Default::default() }, |ui| {
            ui.text_edit("field", inner, &mut text, EditOpts { hint: &hint, style: T::new(14.0), autofocus: wake, ..Default::default() })
        });
        let t = ui.toggle_t("focus", o.focused);
        ui.stroke(r, 10.0, 1.0, th.accent.alpha(0.45 * t));
        if o.focused && !text.is_empty() && ui.key(vk::ESC) {
            text.clear();
        }
        if o.submitted && !text.trim().is_empty() {
            let q = parse_quick(&text, day, s.now);
            let (_, when) = meaning(s, &q, day);
            let label = match &q {
                Quick::Event(e) => format!("{}  {when}", e.title),
                Quick::Todo { text, .. } if when.is_empty() => text.clone(),
                Quick::Todo { text, .. } => format!("{text}  {when}"),
            };
            let event = matches!(q, Quick::Event(_));
            match q {
                Quick::Event(e) => {
                    s.calendar.add(e);
                }
                Quick::Todo { text, due } => s.todos.add(&text, due),
            }
            s.calendar.ui.added = Some((label, event, s.time));
            text.clear();
            ui.repaint();
        }
        s.calendar.ui.draft = text;

        if let Some((label, event, _)) = s.calendar.ui.added.clone().filter(|_| showing > 0.0) {
            let a = age as f32;
            let pop = ui.spring_from(("pop", (s.time - age).to_bits()), 0.0, 1.0, Spring { response: 0.34, damping: 0.62 });
            ui.layer(Layer { opacity: showing, blur: (1.0 - showing) * 5.0, offset: (0.0, (1.0 - showing) * 6.0), ..Default::default() }, |ui| {
                let (cx, cy) = (r.x + 21.0, r.cy());
                let ring = anim::ease_out(a / 0.55);
                ui.circle_stroke(cx, cy, 8.0 + 11.0 * ring, 2.0 * (1.0 - ring), th.strong.alpha(0.7 * (1.0 - ring)));
                ui.circle(cx, cy, 9.0 * pop.max(0.0), th.strong);
                tick(ui, cx, cy, 0.95, ((a - 0.08) / 0.26).clamp(0.0, 1.0), 1.8, th.on_strong);
                let slide = (1.0 - anim::ease_out(a / 0.3)) * 10.0;
                let q = rect(r.x + 38.0 + slide, r.y, r.w - 74.0, r.h);
                ui.text(q, &label, T::new(14.0).semibold().color(white(0.85)));
                ui.icon(r.right_center(34.0, r.h), if event { icons::CALENDAR } else { icons::CHECK }, 12.0, white(0.35));
            });
        }
        if age < SHOWN {
            if age < 0.8 { ui.repaint() } else { ui.repaint_after(SHOWN - age + 0.01) }
        }
    });
}

// ---- month grid ----

struct Month<'a> {
    first_day: u8,
    today: NaiveDate,
    selected: Option<NaiveDate>,
    counts: Option<&'a dyn Fn(NaiveDate) -> Vec<u8>>,
}

const LABELS: f32 = 22.0;

/// Six weeks of month `m`. Returns the day clicked; turns `m` on wheel, drag and clicks on
/// days of the neighbouring months.
fn month_grid(ui: &mut Ui, r: Rect, m: &mut i32, pager: &mut Pager, o: Month) -> Option<NaiveDate> {
    let mut g = r;
    let head = g.cut_top(LABELS);
    let (cw, ch) = (g.w / 7.0, g.h / 6.0);
    let monday = week_start(o.today, o.first_day);
    for i in 0..7 {
        let d = add_days(monday, i);
        let on = if o.selected.is_some_and(|s| s.weekday() == d.weekday()) { 0.62 } else { 0.40 };
        ui.text(rect(head.x + i as f32 * cw, head.y, cw, head.h - 4.0), &d.format("%a").to_string(), T::new(11.5).medium().color(white(on)).center());
    }
    let q = ui.interact("grid", g);
    let (n, dragged) = pager.input(ui, &q, g.w);
    if n != 0 {
        *m += n;
        pager.turn(n);
    }
    let first = week_start(month_first(*m), o.first_day);
    let over = ui.input.mouse.filter(|_| q.hovered && !dragged).map(|(x, y)| {
        let (c, w) = (((x - g.x) / cw).clamp(0.0, 6.0) as i64, ((y - g.y) / ch).clamp(0.0, 5.0) as i64);
        add_days(first, w * 7 + c)
    });
    let hit = over.filter(|_| q.clicked);
    if let Some(d) = hit {
        let n = month_no(d) - *m;
        *m += n;
        pager.turn(n);
    }
    pager.step(ui);
    let th = ui.theme;
    let big = ch > 34.0;
    pager.pages(ui, g, |ui, page, dx| {
        let no = *m + page;
        let first = week_start(month_first(no), o.first_day);
        let counts = o.counts.map(|f| f(first));
        for i in 0..42usize {
            let d = add_days(first, i as i64);
            let c = rect(g.x + dx + (i % 7) as f32 * cw, g.y + (i / 7) as f32 * ch, cw, ch);
            let inside = month_no(d) == no;
            let on = ui.toggle_t(("sel", no, d), o.selected == Some(d));
            let hov = ui.toggle_t(("hov", no, d), over == Some(d));
            let k = on.max(hov);
            ui.fill(c.center((cw - 4.0).min(48.0) * (0.86 + 0.14 * k), (ch - 2.0) * (0.86 + 0.14 * k)), 10.0, white((0.13 * on).max(0.07 * hov)));
            let n = rect(c.x, c.y, c.w, if big { c.h - 7.0 } else { c.h });
            let a = if inside { 1.0 } else { 0.30 };
            if d == o.today {
                ui.circle(n.cx(), n.cy(), if big { 12.8 } else { 11.8 }, th.strong.fade(a));
            }
            let st = T::new(if big { 14.0 } else { 12.5 }).semibold().center();
            ui.text(n, &d.day().to_string(), st.color(if d == o.today { th.on_strong.fade(a.max(0.6)) } else { th.text.fade(a) }));
            if let Some(v) = &counts {
                dots(ui, c.cx(), c.bottom() - 6.5, v[i], th.accent.fade(a));
            }
        }
    });
    hit
}

/// Month name that slides with the pages.
fn month_title(ui: &mut Ui, r: Rect, m: i32, off: f32, st: T) {
    let near = (off - off.round()).abs();
    for p in [off.floor(), off.floor() + 1.0] {
        let d = p - off;
        let k = 1.0 - d.abs();
        if k <= 0.01 {
            continue;
        }
        let label = month_first(m + p as i32).format("%B %Y").to_string();
        let l = Layer { opacity: k, blur: if near < 0.001 { 0.0 } else { (1.0 - k) * 5.0 }, offset: (d * 26.0, 0.0), ..Default::default() };
        ui.layer(l, |ui| {
            ui.text(r, &label, st);
        });
    }
}

type Pick = Box<dyn FnMut(&mut State, Option<NaiveDate>)>;

/// Small month calendar for use as a popover.
pub struct DatePicker {
    day: Option<NaiveDate>,
    month: Option<i32>,
    pager: Pager,
    clear: bool,
    pick: Pick,
}
impl DatePicker {
    /// `clear` offers removing the date.
    pub fn new(day: Option<NaiveDate>, clear: bool, pick: impl FnMut(&mut State, Option<NaiveDate>) + 'static) -> Box<DatePicker> {
        Box::new(DatePicker { day, month: None, pager: Pager::default(), clear, pick: Box::new(pick) })
    }
}
impl View for DatePicker {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (256.0, 250.0 + if self.clear { 38.0 } else { 0.0 })
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let now = today(s);
        let mut m = self.month.unwrap_or_else(|| month_no(self.day.unwrap_or(now)));
        let mut r = r.inset(12.0);
        let mut h = r.cut_top(28.0);
        for (id, g, n) in [("next", icons::CHEVRON_RIGHT, 1), ("prev", icons::CHEVRON_LEFT, -1)] {
            if ui.icon_button(id, h.cut_right(28.0), g, 11.0, white(0.7)).clicked {
                m += n;
                self.pager.turn(n);
            }
        }
        month_title(ui, h.offset(6.0, 0.0), m, self.pager.off.v, T::new(14.0).semibold());
        let mut picked = None;
        if self.clear {
            let b = r.cut_bottom(30.0).cols(3, 6.0);
            r.cut_bottom(8.0);
            for (i, (l, d)) in [("Today", Some(now)), ("Tomorrow", Some(add_days(now, 1))), ("None", None)].into_iter().enumerate() {
                if ui.button(("jump", i), b[i], l, false) {
                    picked = Some(d);
                }
            }
        }
        r.cut_top(2.0);
        let hit = month_grid(ui, r, &mut m, &mut self.pager, Month { first_day: s.cfg.week_start, today: now, selected: self.day, counts: None });
        self.month = Some(m);
        if let Some(d) = picked.or(hit.map(Some)) {
            self.day = d;
            (self.pick)(s, d);
            ui.cmd(Cmd::ClosePopover);
        }
    }
}

// ---- panel ----

#[derive(Default)]
pub struct CalendarView {
    month: Option<i32>,
    pager: Pager,
    /// Selection the month was turned to.
    seen: Option<NaiveDate>,
    /// Shows one week instead of the month.
    week: bool,
    /// Event the editor was last drawn for.
    editing: Option<Option<String>>,
    /// When it was opened.
    opened: f64,
    /// Trash was pressed once.
    armed: bool,
}

#[derive(Clone, PartialEq)]
enum Row {
    New,
    Event(String),
    Todo(u64),
}

const GRID: f32 = LABELS + 6.0 * 38.0;
const STRIP_H: f32 = 56.0;
const ROW: f32 = 40.0;
const GAP: f32 = 6.0;
const EDIT: f32 = 206.0;
const DAY_HEAD: f32 = 30.0;
const ADD: f32 = 38.0;

fn rows(s: &State) -> Vec<Row> {
    let day = selected(s);
    let edit = s.calendar.ui.edit.as_ref();
    let mut out = vec![];
    if edit.is_some_and(|e| e.id.is_none()) {
        out.push(Row::New);
    }
    out.extend(s.calendar.on(day).iter().map(|e| Row::Event(e.id.clone())));
    out.extend(s.todos.items.iter().filter(|t| t.due == Some(day)).map(|t| Row::Todo(t.id)));
    out
}
fn row_h(s: &State, r: &Row) -> f32 {
    let open = s.calendar.ui.edit.as_ref();
    match r {
        Row::New => EDIT,
        Row::Event(id) if open.is_some_and(|e| e.id.as_ref() == Some(id)) => {
            let e = &open.unwrap().event;
            if e.remote { 78.0 + if e.location.is_empty() { 0.0 } else { 22.0 } } else { EDIT }
        }
        _ => ROW,
    }
}
fn list_h(s: &State) -> f32 {
    let v = rows(s);
    if v.is_empty() { 44.0 } else { v.iter().map(|r| row_h(s, r) + GAP).sum::<f32>() - GAP }
}

fn fields(s: &State, e: &Event) -> [String; 4] {
    let now = today(s);
    let last = if e.all_day { add_days(e.end.date_naive(), -1) } else { e.end.date_naive() };
    let day = |d: NaiveDate| if (d - now).num_days().abs() < 180 { d.format("%a, %b %-d").to_string() } else { d.format("%b %-d, %Y").to_string() };
    [day(e.start.date_naive()), s.clock(e.start, true), s.clock(e.end, true), day(last)]
}

fn open_edit(s: &mut State, id: Option<&str>) {
    let e = match id {
        Some(id) => match s.calendar.get(id) {
            Some(e) => e.clone(),
            None => return,
        },
        None => {
            let day = selected(s);
            let h = if day == today(s) { (s.now.hour() + 1).min(23) } else { 9 };
            let start = zones::local(day.and_hms_opt(h, 0, 0).unwrap_or_default());
            Event { id: format!("{:x}", s.now.timestamp_millis()), start, end: start + Duration::hours(1), ..Default::default() }
        }
    };
    let fields = fields(s, &e);
    let base = (e.start, e.end);
    s.calendar.ui.edit = Some(Edit { id: id.map(String::from), event: e, all: false, fields, base, field: 0, times: None });
}

/// Stores the open edit if it is complete. Returns false when it needs a title.
fn commit(s: &mut State) -> bool {
    let Some(ed) = &s.calendar.ui.edit else { return true };
    let mut e = ed.event.clone();
    e.title = e.title.trim().to_string();
    e.location = e.location.trim().to_string();
    if e.title.is_empty() {
        return false;
    }
    let ed = s.calendar.ui.edit.take().unwrap();
    let day = e.start.date_naive();
    match ed.id {
        None => {
            s.calendar.add(e);
        }
        Some(id) => {
            if s.calendar.get(&id).is_none_or(|old| e.remote || *old == e) {
                return true;
            }
            s.calendar.update(&id, e, ed.all);
        }
    }
    let shown = selected(s);
    if !s.calendar.on(shown).iter().any(|e| e.start.date_naive() == day) || day > shown {
        select(s, day);
    }
    true
}

/// Applies the text of field `i` to the event, starting from what it was when the field
/// got focus. Returns false if the text makes no sense.
fn apply(ed: &mut Edit, i: usize, now: DateTime<Local>) -> bool {
    let (a, b) = ed.base;
    let st = style();
    let text = &ed.fields[i];
    let e = &mut ed.event;
    match i {
        0 => {
            let Some(d) = quick::date_field(text, a.date_naive(), now, st) else { return false };
            set_start_day(e, (a, b), d);
        }
        1 => {
            let Some(t) = quick::time_field(text, st) else { return false };
            e.start = zones::local(a.date_naive().and_time(t));
            e.end = e.start + (b - a);
        }
        2 => {
            let Some(t) = quick::time_field(text, st) else { return false };
            let d = b.date_naive();
            let end = zones::local(d.and_time(t));
            e.end = if end <= a { zones::local(add_days(a.date_naive(), (t <= a.time()) as i64).and_time(t)) } else { end };
        }
        _ => {
            let Some(d) = quick::date_field(text, b.date_naive(), now, st) else { return false };
            set_end_day(e, (a, b), d);
        }
    }
    true
}
fn set_start_day(e: &mut Event, (a, b): (DateTime<Local>, DateTime<Local>), d: NaiveDate) {
    e.start = zones::local(d.and_time(a.time()));
    e.end = if e.all_day { zones::midnight(add_days(d, (b.date_naive() - a.date_naive()).num_days())) } else { e.start + (b - a) };
}
fn set_end_day(e: &mut Event, (a, b): (DateTime<Local>, DateTime<Local>), d: NaiveDate) {
    let d = d.max(a.date_naive());
    (e.start, e.end) = if e.all_day {
        (a, zones::midnight(add_days(d, 1)))
    } else {
        let end = zones::local(d.and_time(b.time()));
        (a, if end <= a { a + Duration::hours(1) } else { end })
    };
}
fn set_all_day(ed: &mut Edit, on: bool) {
    let e = &mut ed.event;
    let (a, b) = (e.start.date_naive(), e.end.date_naive());
    if on {
        ed.times = Some((e.start.time(), e.end.time()));
        let last = if e.end.time() == NaiveTime::MIN && b > a { add_days(b, -1) } else { b };
        (e.start, e.end) = (zones::midnight(a), zones::midnight(add_days(last, 1)));
    } else {
        let nine = NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default();
        let (t0, t1) = ed.times.unwrap_or((nine, nine + Duration::hours(1)));
        e.start = zones::local(a.and_time(t0));
        let end = zones::local(add_days(b, -1).and_time(t1));
        e.end = if end <= e.start { e.start + Duration::hours(1) } else { end };
    }
    e.all_day = on;
    ed.base = (e.start, e.end);
}

const REPEATS: [(&str, &str); 7] = [
    ("Never", ""),
    ("Daily", "FREQ=DAILY"),
    ("Weekdays", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
    ("Weekly", "FREQ=WEEKLY"),
    ("2 weeks", "FREQ=WEEKLY;INTERVAL=2"),
    ("Monthly", "FREQ=MONTHLY"),
    ("Yearly", "FREQ=YEARLY"),
];
fn repeat_label(rule: &str, start: NaiveDate) -> String {
    if let Some(r) = REPEATS.iter().find(|r| r.1 == rule) {
        return r.0.into();
    }
    let Some(r) = Rule::parse(rule) else { return "Never".into() };
    let days = r.by_day.iter().map(|d| d.1.to_string()).collect::<Vec<_>>().join(", ");
    let one = |unit: &str, name: &str| if r.interval > 1 { format!("{} {unit}", r.interval) } else { name.to_string() };
    let mut l = match r.freq {
        Freq::Daily => one("days", "Daily"),
        Freq::Weekly if r.by_day.len() == 5 => one("weeks", "Weekdays"),
        Freq::Weekly if r.interval == 1 && !r.by_day.is_empty() && !(r.by_day.len() == 1 && r.by_day[0].1 == start.weekday()) => days,
        Freq::Weekly => one("weeks", "Weekly"),
        Freq::Monthly => one("months", "Monthly"),
        Freq::Yearly => one("years", "Yearly"),
    };
    if let Some(crate::services::calendar::rrule::Until::Date(d)) = r.until {
        l += &format!(" \u{2013} {}", d.format("%b %-d"));
    }
    l
}

impl CalendarView {
    fn grid_h(&self) -> f32 {
        if self.week { STRIP_H } else { GRID }
    }
    fn fixed(&self) -> f32 {
        super::PAD * 2.0 + 42.0 + self.grid_h() + 18.0 + DAY_HEAD + 10.0 + ADD
    }
    fn go(&mut self, s: &mut State, d: NaiveDate) {
        select(s, d);
    }

    fn header(&mut self, ui: &mut Ui, r: &mut Rect, s: &mut State, m: &mut i32) {
        let mut h = super::header(ui, r, "");
        h = rect(h.x - 12.0, h.y, h.w + 12.0, h.h);
        let mut turn = 0;
        for (id, g, n) in [("next", icons::CHEVRON_RIGHT, 1), ("prev", icons::CHEVRON_LEFT, -1)] {
            if ui.icon_button(id, h.cut_right(30.0).center(28.0, 28.0), g, 12.0, white(0.75)).clicked {
                turn = n;
            }
        }
        if ui.icon_button("clocks", h.cut_right(32.0).center(28.0, 28.0), icons::GLOBE, 13.5, white(0.6)).clicked {
            ui.cmd(Cmd::Open(Panel::Clocks));
        }
        if s.calendar.failed > 0 {
            let c = ui.theme.warn;
            if ui.icon_button("failed", h.cut_right(30.0).center(28.0, 28.0), WARNING, 13.0, c).clicked {
                calendar::CMD.send(CalCmd::Refresh);
            }
        }
        let now = today(s);
        let away = s.calendar.selected.is_some() || if self.week { s.calendar.ui.week.0 != 0 } else { *m != month_no(now) };
        let t = ui.toggle_t("away", away);
        if t > 0.01 {
            let b = h.cut_right(62.0).center(58.0, 26.0);
            let off = !away;
            if off {
                ui.set_disabled(true);
            }
            let hit = ui.layer(Layer { opacity: t, scale: (0.9 + 0.1 * t, b.cx(), b.cy()), ..Default::default() }, |ui| ui.button("today", b, "Today", false));
            if off {
                ui.set_disabled(false);
            }
            if hit {
                self.go(s, now);
                self.seen = None;
                if self.week {
                    turn_week(s, -s.calendar.ui.week.0);
                }
            }
        }
        if turn != 0 {
            if self.week {
                turn_week(s, turn);
            } else {
                *m += turn;
                self.pager.turn(turn);
            }
        }
        let st = T::new(17.0).semibold();
        let d = add_days(week_start(now, s.cfg.week_start), s.calendar.ui.week.0 as i64 * 7 + 3);
        let k = ui.spring_from(("title", month_no(d)), 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
        if self.week {
            let label = d.format("%B %Y").to_string();
            ui.layer(Layer { opacity: k, blur: (1.0 - k) * 5.0, ..Default::default() }, |ui| {
                ui.text(h, &label, st);
            });
        } else {
            month_title(ui, h, *m, self.pager.off.v, st);
        }
    }

    fn editor(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let Some(mut ed) = s.calendar.ui.edit.take() else { return };
        let th = ui.theme;
        let mut q = r.inset(12.0);
        let mut save = false;
        let mut close = false;
        let mut remove = false;
        if self.editing.as_ref() != Some(&ed.id) {
            self.editing = Some(ed.id.clone());
            ui.edit_caret_end(("f", 0usize));
        }

        if ui.key(vk::TAB) {
            let n = if ed.event.all_day { [1, 4, 0, 0, 5, 0] } else { [1, 2, 3, 4, 5, 0] };
            ed.field = n.get(ed.field).copied().unwrap_or(0);
            ui.clear_focus();
            ui.edit_caret_end(("f", ed.field));
        } else if ui.key_with(vk::TAB, false, true, false) {
            let n = if ed.event.all_day { [5, 0, 0, 0, 1, 4] } else { [5, 0, 1, 2, 3, 4] };
            ed.field = n.get(ed.field).copied().unwrap_or(0);
            ui.clear_focus();
            ui.edit_caret_end(("f", ed.field));
        }
        let mut field = |ui: &mut Ui, ed: &mut Edit, i: usize, r: Rect, hint: &str, st: T| {
            let auto = ed.field == i;
            let text = match i {
                0 => &mut ed.event.title,
                5 => &mut ed.event.location,
                i => &mut ed.fields[i - 1],
            };
            let o = ui.text_edit(("f", i), r, text, EditOpts { hint, style: st, autofocus: auto, ..Default::default() });
            if o.focused && ed.field != i {
                ed.field = i;
                ed.base = (ed.event.start, ed.event.end);
            }
            save |= o.submitted;
            o
        };

        let mut top = q.cut_top(30.0);
        if ui.icon_button("close", top.cut_right(26.0).center(26.0, 26.0), icons::CLOSE, 10.5, white(0.55)).clicked {
            close = true;
        }
        field(ui, &mut ed, 0, top.inset_xy(2.0, 0.0), "Title", T::new(16.0).semibold());

        q.cut_top(6.0);
        let line = q.cut_top(32.0);
        let all = ui.spring("all-day", ed.event.all_day as u8 as f32, Spring::SNAPPY).clamp(0.0, 1.0);
        let (dw, tw) = (99.0, 74.0);
        let mid = 18.0;
        let boxes = [
            rect(line.x, line.y, dw, line.h),
            rect(line.x + dw + 6.0, line.y, tw, line.h),
            rect(line.x + dw + 6.0 + tw + mid, line.y, tw, line.h),
            rect(line.x + lerp(dw + 12.0 + tw * 2.0 + mid, dw + mid, all), line.y, dw, line.h),
        ];
        let dash = lerp(boxes[1].right(), boxes[0].right(), all) + mid * 0.5;
        ui.fill(rect(dash - 4.0, line.cy() - 0.75, 8.0, 1.5), 0.75, white(0.35));
        for (i, b) in boxes.into_iter().enumerate() {
            let time = i == 1 || i == 2;
            let k = if time { 1.0 - all } else { 1.0 };
            if k < 0.02 {
                continue;
            }
            let id = i + 1;
            let hot = ed.field == id;
            let good = !hot || apply(&mut ed.clone(), i, s.now);
            let t = ui.toggle_t(("box", i), hot);
            let off = time && ed.event.all_day;
            if off {
                ui.set_disabled(true);
            }
            ui.layer(Layer { opacity: k, scale: (0.92 + 0.08 * k, b.cx(), b.cy()), ..Default::default() }, |ui| {
                ui.fill(b, 9.0, white(0.075 + 0.04 * t));
                ui.stroke(b, 9.0, 1.0, if good { th.accent } else { th.bad }.alpha(0.6 * t));
                let st = T::new(13.0).medium().tabular().color(if good { white(0.9) } else { th.bad });
                let o = field(ui, &mut ed, id, b.inset_xy(9.0, 0.0), "", st);
                let over = ui.input.mouse.is_some_and(|(x, y)| b.contains(x, y));
                let mut step = if over { std::mem::take(&mut ui.input.wheel).round() as i64 } else { 0 };
                if o.focused {
                    step += ui.key(vk::UP) as i64 - ui.key(vk::DOWN) as i64;
                }
                if step != 0 && ui.enabled() {
                    let e = &mut ed.event;
                    let by = Duration::minutes(15 * step);
                    match i {
                        0 => {
                            let base = (e.start, e.end);
                            set_start_day(e, base, add_days(base.0.date_naive(), step))
                        }
                        1 => (e.start, e.end) = (e.start + by, e.end + by),
                        2 => e.end = (e.end + by).max(e.start + Duration::minutes(5)),
                        _ => {
                            let base = (e.start, e.end);
                            let last = add_days(base.1.date_naive(), step - e.all_day as i64);
                            set_end_day(e, base, last)
                        }
                    }
                    ed.base = (ed.event.start, ed.event.end);
                    ed.fields = fields(s, &ed.event);
                    ui.edit_caret_end(("f", id));
                } else if o.changed {
                    apply(&mut ed, i, s.now);
                    for (j, f) in fields(s, &ed.event).into_iter().enumerate() {
                        if j != i {
                            ed.fields[j] = f;
                        }
                    }
                } else if !o.focused {
                    ed.fields[i] = fields(s, &ed.event)[i].clone();
                }
                // A click also offers a calendar.
                if o.focused && ui.input.pressed[0] && !time && over {
                    let day = if i == 0 { ed.event.start.date_naive() } else { add_days(ed.event.end.date_naive(), -(ed.event.all_day as i64)) };
                    let pick = move |s: &mut State, d: Option<NaiveDate>| {
                        let (Some(d), Some(mut ed)) = (d, s.calendar.ui.edit.take()) else { return };
                        let base = (ed.event.start, ed.event.end);
                        if i == 0 {
                            set_start_day(&mut ed.event, base, d)
                        } else {
                            set_end_day(&mut ed.event, base, d)
                        }
                        ed.base = (ed.event.start, ed.event.end);
                        ed.fields = fields(s, &ed.event);
                        s.calendar.ui.edit = Some(ed);
                    };
                    ui.cmd(Cmd::Popover(b, DatePicker::new(Some(day), false, pick)));
                }
            });
            if off {
                ui.set_disabled(false);
            }
        }

        q.cut_top(6.0);
        let mut l = q.cut_top(32.0);
        ui.svg_stroke(PIN, 24.0, l.cut_left(24.0).center(15.0, 15.0), 1.9, white(0.45));
        field(ui, &mut ed, 5, l, "Location", T::new(13.5));

        q.cut_top(4.0);
        let mut l = q.cut_top(32.0);
        let glyph = l.cut_left(24.0);
        let mut on = ed.event.all_day;
        if ui.toggle("all", l.cut_right(40.0), &mut on) {
            set_all_day(&mut ed, on);
            ed.fields = fields(s, &ed.event);
            if (2..=3).contains(&ed.field) {
                ed.field = 1;
                ui.clear_focus();
            }
        }
        l.cut_right(8.0);
        ui.text(l.cut_right(60.0), "All day", T::new(13.0).medium().dim().right());
        let label = repeat_label(&ed.event.repeat, ed.event.start.date_naive());
        let st = T::new(13.5).color(white(if ed.event.repeat.is_empty() { 0.5 } else { 0.9 }));
        let w = ui.text_w(&label, st).min(l.w - 30.0);
        let b = rect(glyph.x - 2.0, l.cy() - 14.0, w + 48.0, 28.0);
        let hit = ui.interact("repeat", b);
        ui.fill(b, 9.0, white(0.09 * hit.hover_t));
        ui.icon(glyph, REPEAT, 12.5, white(0.45));
        ui.text(rect(l.x, b.y, w + 1.0, b.h), &label, st);
        ui.icon(rect(l.x + w + 4.0, b.y + 0.5, 12.0, b.h), icons::CHEVRON_DOWN, 8.5, white(0.45));
        if hit.clicked {
            let now = ed.event.repeat.clone();
            let items = REPEATS
                .into_iter()
                .map(|(name, rule)| {
                    let same = rule == now;
                    Item::new("", name, move |_, s: &mut State| {
                        if let Some(e) = &mut s.calendar.ui.edit {
                            (e.event.repeat, e.all) = (rule.into(), true);
                        }
                    })
                    .checked(same)
                })
                .collect();
            ed.field = usize::MAX;
            ui.clear_focus();
            ui.cmd(Cmd::Popover(b, Menu::new(items)));
        }

        q.cut_top(8.0);
        let mut l = q.cut_top(32.0);
        let ready = !ed.event.title.trim().is_empty();
        let t = ui.toggle_t("ready", ready);
        let b = l.cut_right(76.0);
        let off = !ready;
        if off {
            ui.set_disabled(true);
        }
        save |= ui.layer(Layer { opacity: 0.4 + 0.6 * t, ..Default::default() }, |ui| ui.button("save", b, if ed.id.is_some() { "Save" } else { "Add" }, true));
        if off {
            ui.set_disabled(false);
        }
        if let Some(id) = &ed.id {
            let k = ui.spring("armed", self.armed as u8 as f32, Spring::SNAPPY).clamp(0.0, 1.0);
            let b = l.cut_left(lerp(32.0, 82.0, k));
            let h = ui.interact("trash", b);
            ui.fill(b, 12.0, white(0.10 * h.hover_t).mix(th.bad.alpha(0.85 + 0.15 * h.hover_t), k));
            if k < 1.0 {
                ui.icon(b.left_center(32.0, 32.0), icons::TRASH, 13.0, white(0.6).mix(th.bad, h.hover_t).fade(1.0 - k));
            }
            if k > 0.3 {
                ui.text(b, "Delete", T::new(13.0).semibold().center().color(black(0.85 * k)));
            }
            if h.clicked {
                remove = self.armed;
                self.armed = !self.armed;
            } else if self.armed && ui.input.pressed[0] && !h.hovered {
                self.armed = false;
            }
            if !s.calendar.get(id).is_none_or(|e| e.repeat.is_empty()) {
                l.cut_left(8.0);
                let mut i = ed.all as usize;
                if ui.segmented("which", l.left_center(108.0, 30.0), &["This", "All"], &mut i) {
                    ed.all = i == 1;
                }
            }
        }

        if ui.key(vk::ESC) {
            close = true;
        }
        let (id, all) = (ed.id.clone(), ed.all);
        s.calendar.ui.edit = Some(ed);
        if remove && let Some(id) = id {
            if all {
                s.calendar.remove_all(&id)
            } else {
                s.calendar.remove(&id)
            }
            close = true;
        } else if save {
            commit(s);
            ui.repaint();
        }
        if close {
            s.calendar.ui.edit = None;
            ui.repaint();
        }
        if s.calendar.ui.edit.is_none() {
            self.armed = false;
            self.editing = None;
            ui.clear_focus();
        }
    }

    fn details(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let Some(ed) = &s.calendar.ui.edit else { return };
        let e = ed.event.clone();
        let mut q = r.inset_xy(14.0, 12.0);
        let mut top = q.cut_top(26.0);
        let mut close = ui.icon_button("close", top.cut_right(26.0).center(26.0, 26.0), icons::CLOSE, 10.5, white(0.55)).clicked;
        ui.icon(top.cut_right(22.0), icons::LINK, 12.0, white(0.35));
        ui.text(top, &e.title, T::new(16.0).semibold());
        q.cut_top(4.0);
        ui.text(q.cut_top(22.0), &span_label(s, &e), T::new(13.5).medium().dim());
        if !e.location.is_empty() {
            let mut l = q.cut_top(22.0);
            ui.svg_stroke(PIN, 24.0, l.cut_left(19.0).left_center(14.0, 14.0), 1.9, white(0.45));
            ui.text(l, &e.location, T::new(13.5).dim());
        }
        close |= ui.key(vk::ESC);
        if close {
            s.calendar.ui.edit = None;
        }
    }

    fn agenda(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let day = selected(s);
        let list = rows(s);
        let th = ui.theme;
        if list.is_empty() {
            let k = ui.spring_from(("free", day), 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
            ui.text(rect(r.x, r.y, r.w, 44.0), "Free", T::new(14.0).medium().color(white(0.30 * k)).center());
            return;
        }
        let h = list_h(s);
        // Brings what was just opened into view while the panel grows.
        if let Some(ed) = &s.calendar.ui.edit {
            if self.editing.as_ref() != Some(&ed.id) {
                self.opened = s.time;
            }
            if s.time - self.opened < 0.4 {
                let i = list.iter().position(|x| row_h(s, x) != ROW).unwrap_or(0);
                let y = list[..i].iter().map(|x| row_h(s, x) + GAP).sum::<f32>();
                ui.scroll_to(("agenda", day), r.h, y, row_h(s, &list[i]));
            }
        }
        ui.scroll(("agenda", day), r, h, |ui, c| {
            let mut y = 0.0;
            for (i, row) in list.iter().enumerate() {
                let key = match row {
                    Row::New => ("new".to_string(), 0),
                    Row::Event(id) => (id.clone(), 0),
                    Row::Todo(id) => (String::new(), *id),
                };
                let h = row_h(s, row);
                ui.scope(("row", day, &key), |ui| {
                    let k = ui.spring_from("in", 0.0, 1.0, Spring { response: 0.30 + 0.05 * i.min(8) as f32, damping: 1.0 }).clamp(0.0, 1.0);
                    let top = ui.spring("y", y, Spring::SNAPPY);
                    let shown = ui.spring_from("h", ROW, h, Spring::SNAPPY).max(ROW);
                    let b = rect(c.x, c.y + top, c.w, shown);
                    let open = h != ROW;
                    let l = Layer { opacity: k, blur: (1.0 - k) * 4.0, offset: (0.0, (1.0 - k) * 8.0), clip: ((shown - h).abs() > 0.5).then_some((b, 10.0)), ..Default::default() };
                    ui.layer(l, |ui| match row {
                        Row::Todo(id) => {
                            let Some((text, done)) = s.todos.items.iter().find(|t| t.id == *id).map(|t| (t.text.clone(), t.done)) else { return };
                            let q = ui.interact("todo", b);
                            ui.fill(b, 10.0, th.card.mix(th.card_hover, q.hover_t));
                            let hit = check(ui, "check", rect(b.x + 12.0, b.cy() - 9.0, 18.0, 18.0), done);
                            if hit {
                                s.todos.toggle(*id);
                            } else if q.clicked {
                                ui.cmd(Cmd::Open(Panel::Todo));
                            }
                            super::todo::struck(ui, rect(b.x + 42.0, b.y, b.w - 54.0, b.h), &text, done, T::new(14.5).semibold());
                        }
                        _ => {
                            let o = ui.toggle_t("open", open);
                            let id = if let Row::Event(id) = row { id.as_str() } else { "" };
                            let q = if open { Response::default() } else { ui.interact("ev", rect(b.x, b.y, b.w, ROW)) };
                            ui.fill(b, 10.0 + 2.0 * o, th.card.mix(th.card_hover, q.hover_t * 0.8).fade(1.0 - 0.25 * q.press_t));
                            if o < 1.0
                                && let Some(e) = s.calendar.get(id).cloned()
                            {
                                ui.layer(Layer { opacity: 1.0 - o, ..Default::default() }, |ui| event_line(ui, rect(b.x, b.y, b.w, ROW), s, &e, day));
                            }
                            if open {
                                let e = rect(b.x, b.y, b.w, h);
                                ui.layer(Layer { opacity: o, blur: (1.0 - o) * 4.0, ..Default::default() }, |ui| {
                                    if s.calendar.ui.edit.as_ref().is_some_and(|e| e.event.remote) { self.details(ui, e, s) } else { self.editor(ui, e, s) }
                                });
                            }
                            if q.clicked && commit(s) {
                                open_edit(s, Some(id));
                                ui.clear_focus();
                                ui.repaint();
                            }
                        }
                    });
                });
                y += h + GAP;
            }
        });
    }
}

impl View for CalendarView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let list = list_h(s).clamp(ROW * 3.0 + GAP * 2.0, 420.0);
        (440.0, self.fixed() + list)
    }
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        self.month = None;
        self.seen = None;
        self.pager = Pager::default();
        s.calendar.ui.edit = None;
    }
    fn close(&mut self, s: &mut State) {
        commit(s);
        s.calendar.ui.edit = None;
        self.armed = false;
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if let Some(id) = s.calendar.ui.reveal.take() {
            let day = s.calendar.get(&id).map(|e| (e.start.date_naive(), e.end.date_naive()));
            if let Some((a, b)) = day {
                if !(a..=b).contains(&selected(s)) {
                    select(s, a);
                }
                open_edit(s, Some(&id));
            }
        }
        let mut sel = selected(s);
        let mut m = self.month.unwrap_or_else(|| month_no(sel));
        if s.calendar.ui.edit.is_none() {
            self.editing = None;
            let step = [(vk::LEFT, -1), (vk::RIGHT, 1), (vk::UP, -7), (vk::DOWN, 7)].into_iter().filter(|(k, _)| ui.key(*k)).map(|x| x.1).sum::<i64>();
            if step != 0 {
                sel = add_days(sel, step);
                select(s, sel);
            }
            for (k, n) in [(vk::PAGE_UP, -1), (vk::PAGE_DOWN, 1)] {
                if ui.key(k) {
                    let f = month_first(month_no(sel) + n);
                    sel = f.with_day(sel.day()).unwrap_or_else(|| add_days(month_first(month_no(f) + 1), -1));
                    select(s, sel);
                }
            }
            if ui.key(vk::HOME) {
                sel = today(s);
                select(s, sel);
            }
        }
        if self.seen != Some(sel) {
            let n = month_no(sel) - m;
            m += n;
            if self.seen.is_some() || n != 0 {
                self.pager.turn(n);
            }
            self.seen = Some(sel);
        }

        let mut r = r.inset(super::PAD);
        self.header(ui, &mut r, s, &mut m);

        let k = ui.spring("week", self.week as u8 as f32, Spring::SNAPPY).clamp(0.0, 1.0);
        let top = r.cut_top(lerp(GRID, STRIP_H, k));
        if k < 1.0 {
            let off = self.week;
            if off {
                ui.set_disabled(true);
            }
            let g = rect(top.x, top.y, top.w, GRID);
            let row = ((sel - week_start(month_first(m), s.cfg.week_start)).num_days() / 7).clamp(0, 5) as f32;
            let l = Layer { opacity: (1.0 - k * 1.6).max(0.0), clip: (k > 0.0).then_some((top, 0.0)), offset: (0.0, -k * row * 38.0), ..Default::default() };
            let hit = ui.layer(l, |ui| {
                let cal = &s.calendar;
                let counts = |d: NaiveDate| cal.counts(d, 42);
                month_grid(ui, g, &mut m, &mut self.pager, Month { first_day: s.cfg.week_start, today: today(s), selected: Some(sel), counts: Some(&counts) })
            });
            if off {
                ui.set_disabled(false);
            }
            if let Some(d) = hit
                && commit(s)
            {
                s.calendar.ui.edit = None;
                self.go(s, d);
                self.seen = Some(d);
            }
        }
        if k > 0.0 {
            let off = !self.week;
            if off {
                ui.set_disabled(true);
            }
            ui.layer(Layer { opacity: (k * 1.6 - 0.6).max(0.0), offset: (0.0, (1.0 - k) * 24.0), ..Default::default() }, |ui| {
                week_strip(ui, rect(top.x, top.y, top.w, STRIP_H), s)
            });
            if off {
                ui.set_disabled(false);
            }
        }
        self.month = Some(m);

        let grab = r.cut_top(18.0);
        let q = ui.interact("grab", grab.center(80.0, 18.0));
        ui.fill(grab.center(32.0 + 8.0 * q.hover_t, 4.0), 2.0, white(0.14 + 0.18 * q.hover_t));
        if q.clicked {
            self.week = !self.week;
            self.seen = None;
            s.calendar.ui.week.1 = None;
        }

        let day = selected(s);
        let mut head = r.cut_top(DAY_HEAD);
        if ui.icon_button("add", head.cut_right(28.0).center(26.0, 26.0), icons::ADD, 13.0, white(0.75)).clicked && commit(s) {
            open_edit(s, None);
            ui.clear_focus();
        }
        let near = day_label(day, today(s));
        let full = day.format("%A, %B %-d").to_string();
        let t = ui.spring_from(("day", day), 0.0, 1.0, Spring::SMOOTH).clamp(0.0, 1.0);
        ui.layer(Layer { opacity: t, blur: (1.0 - t) * 4.0, ..Default::default() }, |ui| {
            let st = T::new(14.0).semibold();
            let w = ui.text(head, if near.contains("day") || near == "Tomorrow" { &near } else { &full }, st);
            if near.contains("day") || near == "Tomorrow" {
                ui.text(rect(head.x + w + 8.0, head.y, head.w - w - 8.0, head.h), &full, T::new(13.0).medium().color(white(0.42)));
            }
        });
        let add = r.cut_bottom(ADD);
        r.cut_bottom(10.0);
        self.agenda(ui, r, s);
        quick_add(ui, add, s);
    }
}
