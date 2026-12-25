use super::{Glow, View};
use crate::bar::cpu;
use crate::config;
use crate::gfx::{T, icons};
use crate::services::weather::{self, Hour, Problem, Weather};
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct WeatherView {
    /// City being typed; the field replaces the title.
    edit: Option<String>,
}

const W: f32 = 440.0;
const GAP: f32 = 8.0;
const HEAD: f32 = 42.0;
const NOW: f32 = 84.0;
const HOURS: f32 = 152.0;
const DAY: f32 = 31.0;

const DIM: T = T::new(12.5).medium().dim().tabular();
const VAL: T = T::new(13.0).semibold().tabular();
const SMALL: T = T::new(11.5).medium().dim().tabular();

const CREDIT: T = T::new(11.0).medium();
const SOURCE: &str = "Open-Meteo";

const PIN: &str = "\u{E707}";
const RAIN: Color = hex(0x5AB0FF);
const DROP: &str = "M8 1.500C8 1.500 3.200 6.800 3.200 10a4.800 4.800 0 0 0 9.600 0C12.800 6.800 8 1.500 8 1.500z";
const WIND: &str = "M1.500 6H9.500A2.200 2.200 0 1 0 7.300 3.800M1.500 9H12.300A2.100 2.100 0 1 1 10.200 11.100M1.500 12H6.500A1.600 1.600 0 1 1 4.900 13.600";
const FEELS: &str = "M6 9.200V3.300a2 2 0 0 1 4 0V9.200a3.300 3.300 0 1 1-4 0zM8 6V11.500";
const SUN: &str = "M1.500 12.500H14.500M4.200 12.500a3.800 3.800 0 0 1 7.600 0M8 6V3.500M3.300 7.800L2 6.500M12.700 7.800L14 6.500";

/// WMO conditions, with the same stroke weight as the other status glyphs.
pub fn icon(ui: &mut Ui, r: Rect, code: u8, day: bool) {
    let ink = ui.theme.text;
    let size = r.w.min(r.h);
    match code {
        0 | 1 => ui.icon(r, if day { icons::BRIGHTNESS } else { icons::MOON }, size, ink),
        2 => {
            let sky = if day { "M5 12A4.5 4.5 0 1 1 12 6M8 1V2M1 8H2M3 3L4 4M13 3L12 4" } else { "M6 13A6 6 0 0 1 7 2A6 6 0 0 0 11 7" };
            ui.svg_stroke(sky, 24.0, r, 1.6, ink);
            ui.svg_stroke("M9 20a4 4 0 0 1 0-8a5 5 0 0 1 9.6.7A3.7 3.7 0 0 1 18 20Z", 24.0, r, 1.6, ink);
        }
        45 | 48 => ui.svg_stroke("M3 7H16M8 12H21M3 17H16", 24.0, r, 1.8, ink),
        51..=67 | 71..=77 | 80..=82 | 85 | 86 | 95..=99 => {
            ui.svg_stroke("M6 14a4 4 0 0 1 0-8a6 6 0 0 1 11.5.5A3.8 3.8 0 0 1 18 14Z", 24.0, r, 1.6, ink);
            let fall = match code {
                51..=57 => "M9 17L8.5 18M15 18L14.5 19",
                71..=77 | 85 | 86 => "M6 18v.4M18 18v.4M12 17v5M9.8 18.2l4.4 2.6M9.8 20.8l4.4-2.6",
                95..=99 => "M13 16L10 19H14L11 22",
                _ => "M8 17L6.5 20M13 17L10.5 22M18 17L16.5 20",
            };
            ui.svg_stroke(fall, 24.0, r, 1.7, ink);
        }
        _ => ui.icon(r, icons::CLOUD, size, ink),
    }
}

fn content_h(w: &Weather) -> f32 {
    if !w.ready {
        return 112.0;
    }
    let mut h = NOW;
    if w.hourly.len() > 1 {
        h += GAP + HOURS;
    }
    if !w.daily.is_empty() {
        h += GAP + w.daily.len() as f32 * DAY + 12.0;
    }
    h
}

fn wind(s: &State) -> String {
    let v = s.weather.wind_kmh;
    if s.cfg.celsius { format!("{v:.0} km/h") } else { format!("{:.0} mph", v * 0.621_371) }
}
/// "3 PM" or "15"
fn hour_label(s: &State, h: u8) -> String {
    match h {
        _ if s.cfg.time_24h => format!("{h:02}"),
        0 => "12 AM".into(),
        12 => "12 PM".into(),
        h => format!("{} {}", h % 12, if h < 12 { "AM" } else { "PM" }),
    }
}

/// Position of each value between the lowest and highest, 0..1; flat data sits in the middle.
fn spread(v: impl Iterator<Item = f32> + Clone) -> impl Fn(f32) -> f32 {
    let (lo, hi) = v.fold((f32::MAX, f32::MIN), |a, t| (a.0.min(t), a.1.max(t)));
    // A calm day should not look dramatic.
    let span = (hi - lo).max(4.0);
    let mid = (lo + hi) * 0.5;
    move |t| ((t - mid) / span + 0.5).clamp(0.0, 1.0)
}

fn now(ui: &mut Ui, r: Rect, s: &State) {
    let w = &s.weather;
    let mut q = r;
    let e = q.cut_left(72.0);
    icon(ui, e.center(54.0, 54.0), w.code, w.is_day);
    q.cut_left(12.0);
    let t = s.temp(w.temp_c);
    let big = T::new(44.0).semibold().tabular();
    ui.rolling_text("now", rect(q.x, r.y + 4.0, 150.0, 48.0), &t, big);
    let l = rect(q.x + 1.0, r.y + 54.0, 220.0, 20.0);
    let n = ui.text(l, weather::label(w.code, w.is_day), T::new(14.0).semibold());
    if let Some(d) = w.daily.first() {
        let hl = format!("{} / {}", s.temp(d.max_c), s.temp(d.min_c));
        ui.text(Rect { x: l.x + n + 10.0, ..l }, &hl, DIM);
    }

    let mut stats = vec![(FEELS, s.temp(w.feels_c)), (DROP, format!("{:.0}%", w.humidity * 100.0)), (WIND, wind(s))];
    if let (Some(a), Some(b)) = (w.sunrise, w.sunset) {
        // The next one.
        let next = if s.now.time() > a && s.now.time() < b { b } else { a };
        stats.push((SUN, s.clock(next, true)));
    }
    let lw = stats.iter().map(|(_, v)| ui.text_w(v, VAL)).fold(0.0, f32::max);
    let n = stats.len() as f32;
    let step = 20.0;
    let x = r.right() - lw - 2.0;
    for (i, (icon, v)) in stats.iter().enumerate() {
        let y = r.cy() - n * step * 0.5 + i as f32 * step;
        ui.svg_stroke(icon, 16.0, rect(x - 22.0, y + 3.0, 14.0, 14.0), 1.5, white(0.5));
        ui.text(rect(x, y, lw + 2.0, step), v, VAL);
    }
}

fn hours(ui: &mut Ui, r: Rect, s: &State) {
    let h: &[Hour] = &s.weather.hourly;
    let n = h.len();
    ui.card(r);
    let q = r.inset_xy(12.0, 0.0);
    let col = q.w / n as f32;
    let x = |i: usize| q.x + (i as f32 + 0.5) * col;
    let curve = rect(q.x, r.y + 74.0, q.w, 30.0);
    let base = r.bottom() - 12.0;
    let at = spread(h.iter().map(|h| h.temp_c));
    let y = |i: usize| curve.bottom() - at(h[i].temp_c) * curve.h;
    let th = ui.theme;
    let accent = th.accent;

    let hot = ui.input.mouse.filter(|m| ui.enabled() && r.contains(m.0, m.1)).map(|m| (((m.0 - q.x) / col).max(0.0) as usize).min(n - 1));
    let on = ui.toggle_t("hours", hot.is_some());

    // Rain sits on its own baseline below the temperature curve.
    ui.fill(rect(q.x, base, q.w, 1.0), 0.0, white(0.08));
    for (i, h) in h.iter().enumerate() {
        let v = ui.spring_from(("rain", i), 0.0, h.rain, Spring::SMOOTH).clamp(0.0, 1.0);
        let bh = v * 22.0;
        if bh > 0.6 {
            let c = RAIN.alpha(if hot == Some(i) { 1.0 } else { 0.45 + 0.4 * v });
            ui.fill(rect(x(i) - col * 0.5 + 1.0, base - bh, col - 2.0, bh), 2.0, c);
        }
    }
    let mut pts: Vec<(f32, f32)> = (0..n).map(|i| (x(i), y(i))).collect();
    // Carry the slope on to the edges of the card.
    let on_to = |a: usize, b: usize| (y(a) + (y(a) - y(b)) * (q.x - r.x + col * 0.5) / col).clamp(curve.y - 4.0, curve.bottom() + 4.0);
    pts.insert(0, (r.x, on_to(0, 1)));
    pts.push((r.right(), on_to(n - 1, n - 2)));
    let pts = cpu::smooth(&pts);
    ui.clip(r, 12.0, |ui| {
        ui.area(&pts, curve.bottom() + 14.0, accent.alpha(0.22));
        ui.polyline(&pts, 2.0, accent);
    });

    let every = 3;
    for i in (0..n).step_by(every) {
        let c = |y: f32, h: f32| rect(x(i) - 24.0, r.y + y, 48.0, h);
        let first = i == 0;
        let label = if first { "Now".to_string() } else { hour_label(s, h[i].hour) };
        let style = if first { SMALL.semibold().color(th.text) } else { SMALL };
        ui.text(c(8.0, 16.0), &label, T { color: style.color.fade(1.0 - on), ..style }.center());
        icon(ui, c(26.0, 22.0).center(17.0, 17.0), h[i].code, h[i].is_day);
        let near = hot.is_some_and(|k| k.abs_diff(i) < 2);
        let k = 1.0 - ui.toggle_t(("temp", i), near);
        let t = rect(x(i) - 24.0, y(i) - 21.0, 48.0, 16.0);
        ui.text(t.offset(2.0, 0.0), &s.temp(h[i].temp_c), VAL.color(th.text.fade(k)).center());
    }
    // The wettest hour is labelled if rain is likely at all.
    if let Some((i, m)) = h.iter().enumerate().rev().max_by(|a, b| a.1.rain.total_cmp(&b.1.rain)).filter(|m| m.1.rain >= 0.2) {
        let c = rect((x(i) - 20.0).clamp(q.x, q.right() - 40.0), base - m.rain * 22.0 - 14.0, 40.0, 13.0);
        ui.text(c, &format!("{:.0}%", m.rain * 100.0), T::new(10.5).semibold().tabular().color(RAIN.fade(1.0 - on)).center());
    }

    if let Some(i) = hot {
        let px = ui.spring("hour-x", x(i), Spring { response: 0.12, damping: 1.0 });
        let py = ui.spring("hour-y", y(i), Spring { response: 0.12, damping: 1.0 });
        ui.fill(rect(px - 0.5, r.y + 28.0, 1.0, base - r.y - 28.0), 0.0, white(0.22 * on));
        ui.circle(px, py, 5.5, black(0.55 * on));
        ui.circle(px, py, 3.8, accent.fade(on));
        let (a, b, c) = (if i == 0 { "Now".into() } else { hour_label(s, h[i].hour) }, s.temp(h[i].temp_c), format!("{:.0}%", h[i].rain * 100.0));
        let (wa, wb, wc) = (ui.text_w(&a, SMALL), ui.text_w(&b, VAL), ui.text_w(&c, VAL));
        let total = wa + wb + wc + 7.0 + 9.0 + 14.0;
        let mut t = rect((px - total * 0.5).clamp(q.x, q.right() - total), r.y + 7.0, total + 1.0, 18.0);
        t.cut_left(ui.text(t, &a, SMALL.color(th.dim.fade(on))) + 7.0);
        t.cut_left(ui.text(t, &b, VAL.color(th.text.fade(on))) + 9.0);
        let i = t.cut_left(14.0).left_center(11.0, 11.0);
        ui.svg(DROP, 16.0, i, th.text.fade(on));
        ui.text(t, &c, VAL.color(th.text.fade(on)));
    }
}

fn days(ui: &mut Ui, r: Rect, s: &State) {
    let d = &s.weather.daily;
    ui.card(r);
    let lo = d.iter().map(|d| d.min_c).fold(f32::MAX, f32::min);
    let hi = d.iter().map(|d| d.max_c).fold(f32::MIN, f32::max).max(lo + 1.0);
    let at = |t: f32| ((t - lo) / (hi - lo)).clamp(0.0, 1.0);
    let th = ui.theme;
    let accent = th.accent;
    for (i, (d, row)) in d.iter().zip(r.inset_xy(14.0, 6.0).rows(d.len(), 0.0)).enumerate() {
        let mut q = row;
        let name = if i == 0 { "Today".to_string() } else { d.date.format("%a").to_string() };
        ui.text(q.cut_left(50.0), &name, T::new(13.0).semibold());
        icon(ui, q.cut_left(26.0).center(17.0, 17.0), d.code, true);
        let c = q.cut_left(46.0);
        if d.rain >= 0.1 {
            ui.text(c, &format!("{:.0}%", d.rain * 100.0), T::new(12.0).semibold().tabular().color(RAIN).right());
        }
        q.cut_left(4.0);
        ui.text(q.cut_left(38.0), &s.temp(d.min_c), VAL.color(th.dim).right());
        ui.text(q.cut_right(36.0), &s.temp(d.max_c), VAL.right());
        let bar = q.inset_xy(12.0, 0.0).left_center(q.w - 24.0, 5.0);
        ui.fill(bar, 2.5, ui.theme.track.fade(0.7));
        let k = ui.spring_from(("range", i), 0.0, 1.0, Spring { response: 0.45 + i as f32 * 0.05, damping: 1.0 }).clamp(0.0, 1.0);
        let (a, b) = (at(d.min_c), at(d.max_c));
        let mid = (a + b) * 0.5;
        let (a, b) = (lerp(mid, a, k), lerp(mid, b, k));
        let f = rect(bar.x + a * (bar.w - 5.0), bar.y, (b - a) * (bar.w - 5.0) + 5.0, bar.h);
        // One scale for the week: the same temperature has the same colour in every row.
        ui.fill_gradient(f, 2.5, (bar.x, 0.0), (bar.right(), 0.0), &[(0.0, accent.mix(RAIN, 0.75)), (0.45, accent.mix(RAIN, 0.15)), (1.0, accent)]);
        if i == 0 {
            let x = bar.x + 2.5 + at(s.weather.temp_c.clamp(d.min_c, d.max_c)) * (bar.w - 5.0);
            ui.circle(x, bar.cy(), 5.5, hex(0x1B1210).fade(k));
            ui.circle(x, bar.cy(), 3.5, white(0.97 * k));
        }
    }
}

impl WeatherView {
    fn save(&mut self, s: &mut State) {
        let Some(city) = self.edit.take() else { return };
        let city = city.trim().to_string();
        if s.demo {
            let mut c = (*s.cfg).clone();
            c.weather.city = city;
            s.cfg = std::sync::Arc::new(c);
            return;
        }
        s.weather.problem = None;
        if city != s.cfg.weather.city {
            config::update(|c| c.weather = config::WeatherCfg { city, ..Default::default() });
        }
        weather::CMD.send(());
    }

    /// Text field for the city, with a button that accepts it.
    fn field(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let Some(text) = &mut self.edit else { return };
        ui.fill(r, 10.0, ui.theme.card_hover);
        let mut q = r.inset_xy(10.0, 0.0);
        ui.icon(q.cut_left(16.0), icons::SEARCH, 12.0, white(0.55));
        q.cut_left(8.0);
        let ok = q.cut_right(24.0).center(24.0, 24.0).offset(4.0, 0.0);
        q.cut_right(6.0);
        let e = ui.text_edit("city", q, text, EditOpts { hint: "City", autofocus: true, ..Default::default() });
        let done = ui.icon_button("accept", ok, icons::CHECK, 11.0, white(0.7)).clicked;
        if e.submitted || done {
            self.save(s);
            ui.clear_focus();
            ui.repaint();
        }
    }
}

impl View for WeatherView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        (if s.weather.ready { W } else { 340.0 }, super::PAD * 2.0 + HEAD + content_h(&s.weather))
    }
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        self.edit = (!s.weather.ready && s.weather.problem.is_some()).then(|| s.cfg.weather.city.clone());
    }
    fn close(&mut self, _s: &mut State) {
        self.edit = None;
    }
    fn glow(&self, s: &State) -> Option<Glow> {
        let w = &s.weather;
        let c = match (w.code, w.is_day) {
            _ if !w.ready => return None,
            (0..=2, true) => hex(0xFFB347),
            (0..=2, false) => hex(0x4A5BC8),
            (51..=67 | 80..=82, _) => hex(0x3F7FC4),
            (95..=99, _) => hex(0x7A5CC8),
            (71..=77 | 85 | 86, _) => hex(0x9CC4E8),
            _ => hex(0x7E93AC),
        };
        Some((c.alpha(0.28), (0.12, 0.06), 340.0))
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        let ready = s.weather.ready;
        let editing = self.edit.is_some();
        if editing && ready && ui.key(vk::ESC) {
            self.edit = None;
            ui.clear_focus();
            ui.repaint();
        }
        let mut side = r.cut_right(if ready { 34.0 } else { 0.0 });
        let place = if s.weather.place.is_empty() || !ready { "Weather" } else { &s.weather.place };
        let place = if editing && ready { String::new() } else { place.to_string() };
        let free = super::header(ui, &mut r, &place);
        r.w += side.w;
        // The licence of the data asks for this credit.
        let w = ui.text_w(SOURCE, CREDIT);
        if ready && !editing && free.w > w + 8.0 {
            let c = free.right_center(w, 20.0);
            let q = ui.interact("source", c);
            ui.text(c, SOURCE, CREDIT.color(white(0.28 + 0.4 * q.hover_t)));
            if q.clicked && !s.demo {
                crate::platform::shell::open("https://open-meteo.com/");
            }
        }
        if ready {
            let b = side.cut_top(30.0).right_center(28.0, 28.0).offset(6.0, 0.0);
            let glyph = if self.edit.is_some() { icons::CLOSE } else { icons::EDIT };
            if ui.icon_button("place", b, glyph, 12.0, white(0.55)).clicked {
                self.edit = if self.edit.is_some() { None } else { Some(s.cfg.weather.city.clone()) };
                ui.clear_focus();
                ui.edit_caret_end("city");
                ui.repaint();
            }
            self.field(ui, rect(r.x + 26.0, r.y - HEAD - 1.0, r.w - 62.0, 32.0), s);
        }
        if !ready {
            return self.empty(ui, r, s);
        }
        // Parts scrolled out of sight do not see the pointer.
        let mouse = ui.input.mouse;
        ui.input.mouse = mouse.filter(|m| r.contains(m.0, m.1));
        ui.scroll("body", r, content_h(&s.weather), |ui, r| {
            let mut r = r;
            now(ui, r.cut_top(NOW), s);
            if s.weather.hourly.len() > 1 {
                r.cut_top(GAP);
                hours(ui, r.cut_top(HOURS), s);
            }
            if !s.weather.daily.is_empty() {
                r.cut_top(GAP);
                days(ui, r.cut_top(s.weather.daily.len() as f32 * DAY + 12.0), s);
            }
        });
        ui.input.mouse = mouse;
    }
}

impl WeatherView {
    fn empty(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let word = match s.weather.problem {
            Some(Problem::NoPlace) => "No location",
            Some(Problem::NotFound) => "Not found",
            Some(Problem::Offline) => "Offline",
            None => "",
        };
        if word.is_empty() {
            let c = rect(r.x, r.y, r.w, r.h);
            ui.arc_from(c.cx(), c.cy() - 8.0, 12.0, 2.5, (ui.time * 0.9).fract() as f32, 0.28, ui.theme.accent);
            ui.repaint();
            return;
        }
        if self.edit.is_none() {
            self.edit = Some(s.cfg.weather.city.clone());
        }
        let mut r = r;
        let l = r.cut_top(60.0);
        ui.icon(l.center(30.0, 30.0).offset(0.0, -12.0), PIN, 22.0, white(0.45));
        ui.text(l.center(l.w, 18.0).offset(0.0, 17.0), word, T::new(13.0).medium().dim().center());
        r.cut_top(12.0);
        self.field(ui, r.cut_top(36.0), s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_positions() {
        let v = [0.0, 10.0];
        let f = spread(v.iter().copied());
        assert_eq!((f(0.0), f(5.0), f(10.0)), (0.0, 0.5, 1.0));
        let flat = [7.0, 7.0];
        assert_eq!(spread(flat.iter().copied())(7.0), 0.5);
    }
}
