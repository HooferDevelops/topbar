//! Plain-English input for events and to-dos.
use super::rrule::{self, Rule};
use super::{Event, Quick, zones};
use chrono::{DateTime, Datelike, Days, Duration, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, Weekday};

/// How ambiguous numbers are read.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    /// "6:30" is the morning.
    pub h24: bool,
    /// "4/12" is April 12.
    pub month_first: bool,
}

#[derive(Clone, Debug)]
struct Tok {
    raw: String,
    low: String,
    /// Written without a space before it.
    glued: bool,
    /// Ends with a comma or other break.
    stop: bool,
    used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Clock {
    h: u32,
    m: u32,
    pm: Option<bool>,
    /// Has minutes, am/pm or a name.
    clear: bool,
    /// Written with a leading zero or past 12, so never ambiguous.
    fixed: bool,
}
#[derive(Clone, Copy, Debug, Default)]
struct Point {
    date: Option<NaiveDate>,
    weekday: bool,
    clock: Option<Clock>,
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "mon" | "monday" => Weekday::Mon,
        "tue" | "tues" | "tuesday" => Weekday::Tue,
        "wed" | "weds" | "wednesday" => Weekday::Wed,
        "thu" | "thur" | "thurs" | "thursday" => Weekday::Thu,
        "fri" | "friday" => Weekday::Fri,
        "sat" | "saturday" => Weekday::Sat,
        "sun" | "sunday" => Weekday::Sun,
        _ => return None,
    })
}
fn weekday_plural(s: &str) -> Option<Weekday> {
    s.strip_suffix('s').filter(|s| s.ends_with("day")).and_then(weekday)
}
fn month(s: &str) -> Option<u32> {
    const M: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    let s = if s == "sept" { "sep" } else { s };
    (s.len() >= 3).then(|| M.iter().position(|m| *m == s || (s.len() == 3 && m.starts_with(s)))).flatten().map(|i| i as u32 + 1)
}
fn number(s: &str) -> Option<u32> {
    const W: [&str; 13] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    if !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()) { s.parse().ok() } else { W.iter().position(|w| *w == s).map(|i| i as u32) }
}
/// "4th" -> 4
fn ordinal(s: &str) -> Option<u32> {
    let i = s.find(|c: char| !c.is_ascii_digit())?;
    (matches!(&s[i..], "st" | "nd" | "rd" | "th")).then(|| number(&s[..i])).flatten().filter(|n| (1..=31).contains(n))
}
fn is_sep(s: &str) -> bool {
    matches!(s, "-" | "to" | "until" | "till" | "til" | "through" | "thru")
}
fn is_joint(s: &str) -> bool {
    matches!(
        s,
        "at" | "on"
            | "in"
            | "for"
            | "from"
            | "to"
            | "by"
            | "with"
            | "and"
            | "until"
            | "till"
            | "til"
            | "through"
            | "every"
            | "each"
            | "next"
            | "this"
            | "about"
            | "near"
            | "@"
            | "-"
            | "due"
            | "before"
            | "after"
            | "w/"
            | "&"
            | "+"
    )
}

/// "3", "3pm", "3:30", "3.30pm", "15:00", "15h30"; the am/pm part may be a separate word.
fn clock(w: &str) -> Option<Clock> {
    let named = |h, m| Some(Clock { h, m, pm: None, clear: true, fixed: true });
    match w {
        "noon" | "midday" => return named(12, 0),
        "midnight" => return named(0, 0),
        _ => {}
    }
    let (body, pm) = [("a.m", false), ("p.m", true), ("am", false), ("pm", true), ("a", false), ("p", true)]
        .into_iter()
        .find_map(|(s, p)| w.strip_suffix(s).map(|b| (b, Some(p))))
        .unwrap_or((w, None));
    let (h, m) = match body.split_once([':', '.', 'h']) {
        Some((h, m)) => (h, Some(m)),
        None => (body, None),
    };
    let digits = |s: &str| (!s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    if m.is_some_and(|m| m.len() != 2) || (body.contains('.') && pm.is_none() && w.len() < 4) {
        return None;
    }
    let (hour, min) = (digits(h)?, m.map_or(Some(0), digits)?);
    if min > 59 || hour > 24 || (hour == 24 && min > 0) || (pm.is_some() && !(1..=12).contains(&hour)) {
        return None;
    }
    Some(Clock { h: hour % 24, m: min, pm, clear: m.is_some() || pm.is_some(), fixed: hour > 12 || hour == 0 || (h.len() == 2 && h.starts_with('0')) })
}

fn split(line: &str) -> Vec<Tok> {
    let mut out: Vec<Tok> = vec![];
    let mut push = |raw: &str, glued: bool| {
        let low = raw.to_lowercase();
        let t = low.trim_end_matches([',', ';', '!', '?', ':']);
        let t = if t.ends_with(".m.") || t.len() > 1 { t.trim_end_matches('.') } else { t };
        out.push(Tok { raw: raw.into(), low: t.into(), glued, stop: t.len() < low.len() && !low.ends_with(".m."), used: false });
    };
    for word in line.split_whitespace() {
        let word = &word.replace(['–', '—', '−'], "-");
        let (at, body) = match word.strip_prefix('@').filter(|b| !b.is_empty()) {
            Some(b) => (true, b),
            None => (false, word.as_str()),
        };
        if at {
            push("@", false);
        }
        let end = body.trim_end_matches([',', ';', '.', '!', '?']);
        let piece = |s: &str| {
            let s = s.to_lowercase();
            clock(&s).is_some() || weekday(&s).is_some() || ordinal(&s).is_some() || month(&s).is_some() || number(&s).is_some_and(|n| n <= 31)
        };
        match end.split_once('-') {
            Some((a, b)) if piece(a) && piece(b) => {
                push(a, at);
                push("-", true);
                push(&body[a.len() + 1..], true);
            }
            _ => push(body, at),
        }
    }
    out
}

struct Parser {
    t: Vec<Tok>,
    now: DateTime<Local>,
    style: Style,
    /// Leave times alone.
    dates_only: bool,
}

impl Parser {
    fn low(&self, i: usize) -> &str {
        self.t.get(i).filter(|t| !t.used).map_or("", |t| &t.low)
    }
    fn prev(&self, i: usize) -> &str {
        i.checked_sub(1).map_or("", |i| &self.t[i].low)
    }
    fn stop(&self, i: usize) -> bool {
        self.t.get(i).is_none_or(|t| t.stop)
    }
    fn today(&self) -> NaiveDate {
        self.now.date_naive()
    }
    /// The phrase before `i` ends there: nothing follows, or something that starts a new phrase.
    fn boundary(&self, i: usize) -> bool {
        let w = self.low(i);
        i == 0 || i >= self.t.len() || self.t[i - 1].stop || self.t[i].used || is_joint(w) || clock(w).is_some_and(|c| c.clear) || self.date_word(i)
    }
    fn date_word(&self, i: usize) -> bool {
        let w = self.low(i);
        matches!(w, "today" | "tonight" | "tomorrow" | "tmrw" | "tmr" | "tmw" | "daily" | "weekly" | "monthly" | "yearly" | "weekdays")
            || weekday(w).is_some()
            || (number(w).or(ordinal(w)).is_some() && month(self.low(i + 1)).is_some())
    }

    fn day_in(&self, y: i32, m: u32, d: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(y, m, d)
    }
    /// Day and month in the coming year.
    fn coming(&self, m: u32, d: u32) -> Option<NaiveDate> {
        let y = self.today().year();
        (y..y + 5).filter_map(|y| self.day_in(y, m, d)).find(|x| *x >= self.today())
    }
    fn on_weekday(&self, wd: Weekday, from: NaiveDate) -> NaiveDate {
        from + Days::new(((wd.num_days_from_monday() + 7 - from.weekday().num_days_from_monday()) % 7) as u64)
    }
    fn next_week(&self) -> NaiveDate {
        let t = self.today();
        t + Days::new(7 - t.weekday().num_days_from_monday() as u64)
    }
    fn year(&self, i: usize) -> Option<i32> {
        number(self.low(i)).filter(|y| (1970..2200).contains(y)).map(|y| y as i32)
    }

    /// Date at `i`: value, words used, was it a bare weekday. `lead` = a word such as "on" came before.
    fn date(&self, i: usize, lead: bool) -> Option<(NaiveDate, usize, bool)> {
        let (a, b, c) = (self.low(i), self.low(i + 1), self.low(i + 2));
        let t = self.today();
        let one = |d: NaiveDate, n: usize| Some((d, n, false));
        match a {
            "today" | "tonight" => return one(t, 1),
            "tomorrow" | "tmrw" | "tmr" | "tmw" => return one(t + Days::new(1), 1),
            "yesterday" => return one(t - Days::new(1), 1),
            "day" if b == "after" && c == "tomorrow" => return one(t + Days::new(2), 3),
            "eom" => return one(t.with_day(1)? + Months::new(1) - Days::new(1), 1),
            "end" if b == "of" => {
                let the = (matches!(c, "the" | "this")) as usize;
                return match self.low(i + 2 + the) {
                    "month" => one(t.with_day(1)? + Months::new(1) - Days::new(1), 3 + the),
                    "week" => one(self.on_weekday(Weekday::Fri, t), 3 + the),
                    "year" => one(self.day_in(t.year(), 12, 31)?, 3 + the),
                    _ => None,
                };
            }
            "the" => {
                if let Some(d) = ordinal(b)
                    && month(c).is_none()
                    && c != "of"
                    && self.boundary(i + 2)
                {
                    return one((0..13).filter_map(|m| (t.with_day(1)? + Months::new(m)).with_day(d)).find(|x| *x >= t)?, 2);
                }
                return self.date(i + 1, true).map(|(d, n, w)| (d, n + 1, w));
            }
            "next" | "coming" => {
                match b {
                    "week" => return one(self.next_week(), 2),
                    "month" => return one(t.with_day(1)? + Months::new(1), 2),
                    "year" => return one(self.day_in(t.year() + 1, 1, 1)?, 2),
                    "weekend" => return one(self.next_week() + Days::new(5), 2),
                    _ => {}
                }
                let d = weekday(b)?;
                return one(self.on_weekday(d, if a == "next" { self.next_week() } else { t + Days::new(1) }), 2);
            }
            "this" if b == "weekend" => return one(self.on_weekday(Weekday::Sat, t), 2),
            "this" => return weekday(b).map(|d| (self.on_weekday(d, t), 2, true)),
            "weekend" if lead => return one(self.on_weekday(Weekday::Sat, t), 1),
            "in" if !lead => {
                let (n, k) = match b {
                    "a" | "an" => (1, 1),
                    _ => (number(b)?, 1),
                };
                let n = n as u64;
                let d = match self.low(i + 1 + k) {
                    "day" | "days" => t + Days::new(n),
                    "week" | "weeks" => t + Days::new(n * 7),
                    "month" | "months" => t.checked_add_months(Months::new(n as u32))?,
                    "year" | "years" => t.checked_add_months(Months::new(n as u32 * 12))?,
                    _ => return None,
                };
                return one(d, 2 + k);
            }
            _ => {}
        }
        if let Some(wd) = weekday(a) {
            let sure = !matches!(a, "sun" | "sat" | "wed" | "mon") || lead || self.boundary(i + 1);
            if !sure || (matches!(self.prev(i), "black" | "good") && !lead) {
                return None;
            }
            if b == "next" && c == "week" {
                return one(self.on_weekday(wd, self.next_week()), 3);
            }
            return Some((self.on_weekday(wd, t), 1, true));
        }
        // 4 dec, 4th of december 2026
        if let Some(d) = ordinal(a).or_else(|| number(a)).filter(|d| (1..=31).contains(d)) {
            let of = (b == "of") as usize;
            if let Some(m) = month(self.low(i + 1 + of)) {
                return match self.year(i + 2 + of) {
                    Some(y) => one(self.day_in(y, m, d)?, 3 + of),
                    None => one(self.coming(m, d)?, 2 + of),
                };
            }
            if ordinal(a).is_some() && lead && self.boundary(i + 1) {
                return one((0..13).filter_map(|m| (t.with_day(1)? + Months::new(m)).with_day(d)).find(|x| *x >= t)?, 1);
            }
        }
        // dec 4, december 4th, 2026
        if let Some(m) = month(a)
            && let Some(d) = ordinal(b).or_else(|| number(b).filter(|_| clock(c).is_none_or(|x| x.pm.is_none()) || c.len() > 2)).filter(|d| (1..=31).contains(d))
            && !matches!(c, "am" | "pm" | "a.m" | "p.m")
        {
            return match self.year(i + 2) {
                Some(y) => one(self.day_in(y, m, d)?, 3),
                None => one(self.coming(m, d)?, 2),
            };
        }
        self.numeric(a, lead || self.boundary(i + 1)).map(|d| (d, 1, false))
    }
    /// 2026-12-04, 4/12, 4.12.2026
    fn numeric(&self, w: &str, sure: bool) -> Option<NaiveDate> {
        if let Ok(d) = NaiveDate::parse_from_str(w, "%Y-%m-%d") {
            return Some(d);
        }
        let dot = w.contains('.');
        let p: Vec<&str> = w.split(['/', '.']).collect();
        let n: Vec<u32> = p.iter().filter_map(|x| number(x)).collect();
        if n.len() != p.len() || !p.iter().all(|x| x.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        let (a, b, y) = match n[..] {
            [a, b] if sure && !dot => (a, b, None),
            [a, b, y] if y < 100 => (a, b, Some(2000 + y as i32)),
            [a, b, y] => (a, b, Some(y as i32)),
            _ => return None,
        };
        let (d, m) = if b > 12 || (self.style.month_first && !dot && a <= 12) { (b, a) } else { (a, b) };
        match y {
            Some(y) => self.day_in(y, m, d),
            None => self.coming(m, d),
        }
    }

    /// Time at `i`. A bare number needs `lead`, a word such as "at".
    fn time(&self, i: usize, lead: bool) -> Option<(Clock, usize)> {
        if self.dates_only {
            return None;
        }
        let (a, b, c) = (self.low(i), self.low(i + 1), self.low(i + 2));
        if let ("half" | "quarter", "past" | "to", Some(h)) = (a, b, number(c).filter(|h| (1..=12).contains(h))) {
            let m = if a == "half" { 30 } else { 15 };
            let (h, m) = if b == "to" { ((h + 10) % 12 + 1, 60 - m) } else { (h, m) };
            return Some((Clock { h, m, pm: None, clear: true, fixed: false }, 3));
        }
        let (mut k, mut n) = match clock(a) {
            Some(k) => (k, 1),
            None => {
                let v = number(a).filter(|v| lead && (100..2400).contains(v) && v % 100 < 60 && a.len() >= 3);
                match (v, number(a).filter(|v| lead && *v <= 12)) {
                    (Some(v), _) => (Clock { h: v / 100, m: v % 100, pm: None, clear: true, fixed: v >= 1300 || a.starts_with('0') }, 1),
                    (_, Some(h)) => (Clock { h, m: 0, pm: None, clear: false, fixed: false }, 1),
                    _ => return None,
                }
            }
        };
        if k.pm.is_none() && (1..=12).contains(&k.h) && !(k.fixed && matches!(a, "noon" | "midday")) {
            if let "am" | "pm" | "a.m" | "p.m" = b {
                (k.pm, k.clear, k.fixed, n) = (Some(b.starts_with('p')), true, false, 2);
            } else if matches!(b, "o'clock" | "oclock") {
                (k.clear, n) = (true, 2);
            }
        }
        // "3.30" may be a price, "15h" a length.
        let dotted = a.contains('.') && k.pm.is_none();
        if (!k.clear || dotted) && !lead {
            return None;
        }
        // "at 7 in the evening"
        let (x, y, z) = (self.low(i + n), self.low(i + n + 1), self.low(i + n + 2));
        let part = |w: &str| match w {
            "morning" => Some(false),
            "afternoon" | "evening" => Some(true),
            _ => None,
        };
        if k.pm.is_none() && !k.fixed {
            if x == "in"
                && y == "the"
                && let Some(p) = part(z)
            {
                (k.pm, k.clear, n) = (Some(p), true, n + 3);
            } else if x == "at" && y == "night" {
                (k.pm, k.clear, n) = (Some(k.h != 12 && k.h > 4), true, n + 2);
            }
        }
        if !k.clear {
            let next = self.low(i + n);
            let unit = matches!(
                next,
                "km" | "miles"
                    | "mph"
                    | "%"
                    | "percent"
                    | "degrees"
                    | "people"
                    | "dollars"
                    | "euros"
                    | "usd"
                    | "eur"
                    | "kg"
                    | "min"
                    | "mins"
                    | "minutes"
                    | "hours"
                    | "days"
                    | "weeks"
                    | "x"
                    | "times"
            );
            let street = matches!(self.low(i + n + 1), "st" | "street" | "rd" | "road" | "ave" | "avenue" | "lane" | "ln" | "blvd" | "way" | "drive" | "court" | "place");
            if unit || (street && !self.stop(i + n - 1)) {
                return None;
            }
        }
        Some((k, n))
    }

    /// Date and time in either order.
    fn point(&self, i: usize, lead: bool) -> Option<(Point, usize)> {
        let mut p = Point::default();
        let mut n = 0;
        let mut lead = lead;
        loop {
            let j = i + n;
            if p.date.is_none()
                && let Some((d, k, wd)) = self.date(j, lead)
            {
                (p.date, p.weekday, n) = (Some(d), wd, n + k);
            } else if p.clock.is_none()
                && let Some((c, k)) = self.time(j, lead && (n == 0 || matches!(self.prev(j), "at" | "@" | "from")))
            {
                (p.clock, n) = (Some(c), n + k);
            } else if n > 0 && !lead && matches!(self.low(j), "at" | "on" | "@" | "from" | "in") && self.t.get(j).is_some_and(|t| !t.used) {
                let (d, c) = (self.date(j + 1, true), self.time(j + 1, self.low(j) != "on" && self.low(j) != "in"));
                if (p.date.is_none() && d.is_some() && self.low(j) != "at") || (p.clock.is_none() && c.is_some()) {
                    lead = true;
                    n += 1;
                    continue;
                }
                break;
            } else {
                break;
            }
            lead = false;
            if p.date.is_some() && p.clock.is_some() {
                break;
            }
        }
        if n > 0 && p.date.is_none() && p.clock.is_none() { None } else { (n > 0).then_some((p, n)) }
    }

    /// "4-8 dec", "dec 4 to 8"
    fn day_range(&self, i: usize) -> Option<(NaiveDate, NaiveDate, usize)> {
        let day = |w: &str| ordinal(w).or_else(|| number(w)).filter(|d| (1..=31).contains(d));
        let build = |m: u32, a: u32, b: u32, y: Option<i32>, n: usize| {
            let from = if let Some(y) = y { self.day_in(y, m, a)? } else { self.coming(m, a).filter(|d| self.day_in(d.year(), m, b).is_some())? };
            let from = match self.day_in(self.today().year(), m, a) {
                // Already under way.
                Some(f) if y.is_none() && f < self.today() && self.day_in(f.year(), m, b).is_some_and(|e| e >= self.today()) => f,
                _ => from,
            };
            let to = self.day_in(from.year(), m, b)?;
            (to > from).then_some((from, to, n))
        };
        if let (Some(a), true, Some(b), Some(m)) = (day(self.low(i)), is_sep(self.low(i + 1)), day(self.low(i + 2)), month(self.low(i + 3))) {
            let y = self.year(i + 4);
            return build(m, a, b, y, 4 + y.is_some() as usize);
        }
        if let (Some(m), Some(a), true, Some(b)) = (month(self.low(i)), day(self.low(i + 1)), is_sep(self.low(i + 2)), day(self.low(i + 3)))
            && month(self.low(i + 4)).is_none()
            && !matches!(self.low(i + 4), "am" | "pm")
        {
            let y = self.year(i + 4);
            return build(m, a, b, y, 4 + y.is_some() as usize);
        }
        None
    }

    /// Length at `i` in minutes, whether it was given in days, words used.
    fn length(&self, i: usize) -> Option<(i64, bool, usize)> {
        let unit = |u: &str| match u {
            "m" | "min" | "mins" | "minute" | "minutes" => Some(1),
            "h" | "hr" | "hrs" | "hour" | "hours" => Some(60),
            "d" | "day" | "days" => Some(1440),
            "w" | "week" | "weeks" => Some(10080),
            _ => None,
        };
        let (a, b, c) = (self.low(i), self.low(i + 1), self.low(i + 2));
        match (a, b) {
            ("half", "an" | "a") if c == "hour" => return Some((30, false, 3)),
            ("half", "hour") => return Some((30, false, 2)),
            ("a", "half") if c == "hour" => return Some((30, false, 3)),
            ("a" | "an", b) if unit(b).is_some() && b.len() > 2 => {
                let u = unit(b)?;
                let half = u == 60 && self.low(i + 2) == "and" && self.low(i + 3) == "a" && self.low(i + 4) == "half";
                return Some((u + 30 * half as i64, u >= 1440, 2 + 3 * half as usize));
            }
            _ => {}
        }
        let (mut total, mut n, mut days) = (0.0f64, 0, false);
        loop {
            let w = self.low(i + n);
            if n > 0 && w == "and" && number(self.low(i + n + 1)).is_some() && unit(self.low(i + n + 2)).is_some() {
                n += 1;
                continue;
            }
            let cut = w.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(w.len());
            let v: Option<f64> = w[..cut].parse().ok().or_else(|| number(w).map(|n| n as f64));
            let Some(v) = v.filter(|v| *v < 10_000.0) else { break };
            let rest = if cut == 0 { "" } else { &w[cut..] };
            if rest.is_empty() {
                let Some(u) = unit(self.low(i + n + 1)) else { break };
                total += v * u as f64;
                days |= u >= 1440;
                n += 2;
            } else if let Some(u) = unit(rest) {
                total += v * u as f64;
                days |= u >= 1440;
                n += 1;
            } else {
                // 1h30, 1h30m
                let Some((_, m)) = rest.split_once('h') else { break };
                let Ok(m) = m.trim_end_matches("min").trim_end_matches('m').parse::<f64>() else { break };
                total += v * 60.0 + m;
                n += 1;
            }
        }
        (n > 0 && total >= 1.0).then_some((total.round() as i64, days, n))
    }

    fn weekdays(&self, mut i: usize) -> (Vec<Weekday>, usize) {
        let from = i;
        let day = |w: &str| weekday(w).or_else(|| weekday_plural(w));
        let mut out: Vec<Weekday> = vec![];
        while let Some(d) = day(self.low(i)) {
            i += 1;
            if matches!(self.low(i), "-" | "to" | "through")
                && let Some(e) = day(self.low(i + 1))
            {
                let mut x = d;
                while x != e {
                    out.push(x);
                    x = x.succ();
                }
                out.push(e);
                i += 2;
            } else {
                out.push(d);
            }
            let more = matches!(self.low(i), "and" | "&" | "+") as usize;
            if day(self.low(i + more)).is_none() || !(more > 0 || self.t[i - 1].stop) {
                break;
            }
            i += more;
        }
        out.sort_by_key(|d| d.num_days_from_monday());
        out.dedup();
        (out, i - from)
    }
    /// Recurrence at `i`: rule, words used, half-day hint (true = pm).
    fn repeat(&self, i: usize) -> Option<(String, usize, Option<bool>)> {
        let by = |d: &[Weekday]| d.iter().map(|d| rrule::code(*d)).collect::<Vec<_>>().join(",");
        let week = |d: &[Weekday], n: u32| format!("FREQ=WEEKLY{};BYDAY={}", if n > 1 { format!(";INTERVAL={n}") } else { String::new() }, by(d));
        const WORK: [Weekday; 5] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri];
        const END: [Weekday; 2] = [Weekday::Sat, Weekday::Sun];
        let a = self.low(i);
        let on = matches!(a, "on") as usize;
        match self.low(i + on) {
            "weekdays" | "workdays" => return Some((week(&WORK, 1), 1 + on, None)),
            "weekends" => return Some((week(&END, 1), 1 + on, None)),
            w if weekday_plural(w).is_some() => {
                let (d, n) = self.weekdays(i + on);
                return Some((week(&d, 1), n + on, None));
            }
            _ => {}
        }
        if !matches!(a, "every" | "each") {
            return None;
        }
        let mut j = i + 1;
        let mut n = 1;
        let b = self.low(j);
        let place = match b {
            "first" | "1st" => 1,
            "second" | "2nd" => 2,
            "third" | "3rd" => 3,
            "fourth" | "4th" => 4,
            "last" => -1,
            _ => 0,
        };
        let of_month = |mut j: usize| {
            if matches!(self.low(j), "of" | "in") {
                j += 1;
                j += matches!(self.low(j), "the" | "each" | "every") as usize;
                if self.low(j) == "month" {
                    return Some(j + 1);
                }
            }
            None
        };
        if place != 0
            && let Some(d) = weekday(self.low(j + 1))
        {
            let end = of_month(j + 2);
            if end.is_some() || place != 2 {
                return Some((format!("FREQ=MONTHLY;BYDAY={place}{}", rrule::code(d)), end.unwrap_or(j + 2) - i, None));
            }
        }
        if let Some(d) = ordinal(b).filter(|_| of_month(j + 1).is_some() || (self.boundary(j + 1) && month(self.low(j + 1)).is_none())) {
            return Some((format!("FREQ=MONTHLY;BYMONTHDAY={d}"), of_month(j + 1).unwrap_or(j + 1) - i, None));
        }
        if matches!(b, "other" | "second" | "2nd") {
            n = 2;
            j += 1;
        } else if let Some(k) = number(b).filter(|k| (1..100).contains(k))
            && matches!(self.low(j + 1), "days" | "weeks" | "months" | "years" | "day" | "week" | "month" | "year")
        {
            n = k;
            j += 1;
        }
        let step = if n > 1 { format!(";INTERVAL={n}") } else { String::new() };
        let done = |f: &str, half| Some((format!("FREQ={f}{step}"), j + 1 - i, half));
        match self.low(j) {
            "day" | "days" => return done("DAILY", None),
            "morning" => return done("DAILY", Some(false)),
            "afternoon" | "evening" | "night" => return done("DAILY", Some(true)),
            "month" | "months" => return done("MONTHLY", None),
            "year" | "years" => return done("YEARLY", None),
            "week" | "weeks" => {
                let on = (self.low(j + 1) == "on") as usize;
                let (d, k) = self.weekdays(j + 1 + on);
                return if k > 0 { Some((week(&d, n), j + 1 + on + k - i, None)) } else { done("WEEKLY", None) };
            }
            "weekday" | "workday" => return Some((week(&WORK, 1), j + 1 - i, None)),
            "weekend" => return Some((week(&END, n), j + 1 - i, None)),
            _ => {}
        }
        let (d, k) = self.weekdays(j);
        if k > 0 {
            return Some((week(&d, n), j + k - i, None));
        }
        // every 4 dec
        let (d, k, wd) = self.date(j, true).filter(|x| x.1 >= 2)?;
        (!wd).then(|| (format!("FREQ=YEARLY;BYMONTH={};BYMONTHDAY={}", d.month(), d.day()), j + k - i, None))
    }

    fn use_up(&mut self, i: usize, n: usize) {
        for t in self.t.iter_mut().skip(i).take(n) {
            t.used = true;
        }
    }
    /// What is left, with words that led into a removed phrase dropped.
    fn rest(&mut self) -> String {
        for i in (0..self.t.len()).rev() {
            let next_used = self.t.get(i + 1).map_or(i > 0 && self.t[..i].iter().any(|t| t.used), |t| t.used);
            if next_used && matches!(self.t[i].low.as_str(), "at" | "on" | "from" | "by" | "due" | "starting" | "before" | "-" | "," | "" | "@") {
                self.t[i].used = true;
            }
        }
        let mut out = String::new();
        for t in self.t.iter().filter(|t| !t.used) {
            if !t.glued && !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&t.raw);
        }
        let mut out = out.trim_matches([' ', ',', ';', '-', ':']).to_string();
        let low = out.to_lowercase();
        for lead in ["remind me to ", "remind me about ", "remind me of ", "remind me that ", "remind me ", "todo: ", "to do: ", "add "] {
            if low.starts_with(lead) && out.is_char_boundary(lead.len()) && self.t.iter().any(|t| t.used) | !lead.starts_with("add") {
                out = out[lead.len()..].trim().to_string();
                break;
            }
        }
        out
    }
}

/// 24-hour time of a clock given alone.
fn settle(c: Clock, half: Option<bool>, h24: bool) -> NaiveTime {
    let h = match (c.pm.or(if c.fixed { None } else { half }), c.h) {
        (Some(false), h) => h % 12,
        (Some(true), h) => h % 12 + 12,
        (None, h) if c.fixed || (h24 && c.clear) => h,
        (None, h @ 1..=6) => h + 12,
        (None, h) => h,
    };
    NaiveTime::from_hms_opt(h, c.m, 0).unwrap_or_default()
}
/// Resolves a range; the side without am/pm follows the other.
fn settle_range(a: Clock, b: Clock, half: Option<bool>, h24: bool) -> (NaiveTime, NaiveTime) {
    let mins = |t: NaiveTime| Duration::seconds(chrono::Timelike::num_seconds_from_midnight(&t) as i64);
    let day = Duration::days(1);
    let gap = |from: NaiveTime, to: NaiveTime| {
        let g = mins(to) - mins(from);
        if g <= Duration::zero() { g + day } else { g }
    };
    let open = |c: Clock| c.pm.is_none() && !c.fixed && !(h24 && c.clear);
    let with = |c: Clock, pm: bool| settle(Clock { pm: Some(pm), ..c }, None, h24);
    if open(a) && b.pm.is_some() {
        let e = settle(b, None, h24);
        return (if gap(with(a, true), e) < gap(with(a, false), e) { with(a, true) } else { with(a, false) }, e);
    }
    let s = settle(a, half, h24);
    if open(b) {
        return (s, if gap(s, with(b, true)) < gap(s, with(b, false)) { with(b, true) } else { with(b, false) });
    }
    (s, settle(b, None, h24))
}

const HOUR: i64 = 60;

pub fn parse(line: &str, day: NaiveDate, now: DateTime<Local>, style: Style) -> Quick {
    let mut p = Parser { t: split(line), now, style, dates_only: false };
    let half = {
        let has = |v: &[&str]| p.t.iter().any(|t| v.contains(&t.low.as_str()));
        match (has(&["morning", "breakfast"]), has(&["tonight", "evening", "night", "dinner", "drinks", "party"])) {
            (true, false) => Some(false),
            (false, true) => Some(true),
            _ => None,
        }
    };
    let mut start = Point::default();
    let mut end: Option<Point> = None;
    let mut until = None;
    let mut soon: Option<NaiveDateTime> = None;
    let mut length: Option<(i64, bool, usize, usize)> = None;
    let mut rule: Option<(String, Option<bool>)> = None;
    let mut adverb: Option<(&str, usize)> = None;
    let mut place = None;

    let mut i = 0;
    while i < p.t.len() {
        if p.t[i].used {
            i += 1;
            continue;
        }
        if rule.is_none()
            && let Some((r, n, h)) = p.repeat(i)
        {
            rule = Some((r, h));
            p.use_up(i, n);
            i += n;
            continue;
        }
        let w = p.low(i).to_string();
        let every = match w.as_str() {
            "daily" => "FREQ=DAILY",
            "weekly" => "FREQ=WEEKLY",
            "fortnightly" | "biweekly" => "FREQ=WEEKLY;INTERVAL=2",
            "monthly" => "FREQ=MONTHLY",
            "yearly" | "annually" => "FREQ=YEARLY",
            _ => "",
        };
        if !every.is_empty() && adverb.is_none() {
            adverb = Some((every, i));
            i += 1;
            continue;
        }
        if w == "for"
            && length.is_none()
            && let Some((m, d, n)) = p.length(i + 1)
        {
            length = Some((m, d, i, n + 1));
            i += n + 1;
            continue;
        }
        if w == "in"
            && soon.is_none()
            && start.clock.is_none()
            && let Some((m, false, n)) = p.length(i + 1)
        {
            soon = Some(now.naive_local() + Duration::minutes(m));
            p.use_up(i, n + 1);
            i += n + 1;
            continue;
        }
        let lead = matches!(w.as_str(), "at" | "@" | "from" | "between" | "around" | "on" | "by" | "due" | "before" | "starting" | "until" | "till" | "til");
        let mut j = i + lead as usize;
        if lead && matches!(p.low(j), "on" | "at" | "by" | "from" | "before") {
            j += 1;
        }
        let clocky = matches!(w.as_str(), "at" | "@" | "from" | "between" | "around" | "by" | "before" | "until" | "till" | "til");
        if start.date.is_none()
            && end.is_none()
            && let Some((a, b, n)) = p.day_range(j)
        {
            start.date = Some(a);
            end = Some(Point { date: Some(b), ..Default::default() });
            p.use_up(i, j + n - i);
            i = j + n;
            continue;
        }
        // 12-13, from 3 to 4, 9 to 5pm
        let bare = |k: usize| p.time(k, true);
        let span = bare(j).and_then(|(a, n)| {
            let sep = p.low(j + n);
            if !(is_sep(sep) || (sep == "and" && w == "between")) {
                return None;
            }
            let (b, m) = bare(j + n + 1)?;
            if !b.clear && p.date(j + n + 1, true).is_some_and(|d| d.1 > 1) {
                return None;
            }
            let tight = p.t[j + n].glued;
            let list = matches!(
                p.prev(j),
                "page"
                    | "pages"
                    | "p"
                    | "pp"
                    | "chapter"
                    | "chapters"
                    | "ch"
                    | "vol"
                    | "season"
                    | "episode"
                    | "episodes"
                    | "question"
                    | "questions"
                    | "section"
                    | "sections"
                    | "rows"
                    | "no"
                    | "#"
                    | "level"
                    | "levels"
            );
            let order = b.h > a.h || (a.h >= 7 && a.h <= 12);
            let ok = a.clear || b.clear || clocky || (tight && !list && order && p.boundary(j + n + 1 + m));
            (ok && start.clock.is_none()).then_some((a, b, n + 1 + m))
        });
        if let Some((a, b, n)) = span {
            start.clock = Some(a);
            end = Some(Point { clock: Some(b), ..end.unwrap_or_default() });
            p.use_up(i, j + n - i);
            i = j + n;
            continue;
        }
        if let Some((a, n)) = p.point(j, lead)
            && !(w == "on" && a.date.is_none() && a.clock.is_some_and(|c| !c.clear))
            && !(w == "in" && a.date.is_none())
        {
            let k = j + n;
            let limit = matches!(w.as_str(), "until" | "till" | "til");
            if limit && a.clock.is_none() {
                until = a.date;
            } else if limit && start.clock.is_some() && end.is_none() {
                end = Some(a);
            } else {
                if start.date.is_some() && a.date.is_some() || start.clock.is_some() && a.clock.is_some() {
                    i += 1;
                    continue;
                }
                start = Point { date: start.date.or(a.date), weekday: start.weekday || a.weekday, clock: start.clock.or(a.clock) };
                if end.is_none()
                    && is_sep(p.low(k))
                    && let Some((b, m)) = p.point(k + 1, a.clock.is_some())
                {
                    if b.clock.is_none() && matches!(p.low(k), "until" | "till" | "til") {
                        until = b.date;
                    } else {
                        end = Some(b);
                    }
                    p.use_up(i, k + 1 + m - i);
                    i = k + 1 + m;
                    continue;
                }
            }
            p.use_up(i, k - i);
            i = k;
            // "18:00 90m"
            if a.clock.is_some()
                && length.is_none()
                && let Some((m, false, n)) = p.length(i)
            {
                length = Some((m, false, i, n));
                i += n;
            }
            continue;
        }
        if w == "@" && place.is_none() && i + 1 < p.t.len() {
            place = Some(i);
        }
        i += 1;
    }

    let timed = start.clock.is_some() || soon.is_some();
    if rule.is_none()
        && timed
        && let Some((r, i)) = adverb
    {
        rule = Some((r.into(), None));
        if i > 0 {
            p.use_up(i, 1);
        }
    }
    if rule.is_none()
        && start.date.is_some()
        && let Some(u) = until.take()
    {
        end = Some(Point { date: Some(u), ..end.unwrap_or_default() });
    }
    let spans = start.date.is_some() && (end.is_some_and(|e| e.date.is_some()) || length.is_some_and(|l| l.1));
    if !timed && rule.is_none() && !spans {
        let due = start.date.or(until);
        let text = p.rest();
        let due = due.or((day != now.date_naive()).then_some(day));
        return if text.is_empty() { Quick::Todo { text: line.trim().into(), due: None } } else { Quick::Todo { text, due } };
    }
    let location = place.map_or(String::new(), |i| {
        let mut n = 1;
        while p.t.get(i + n).is_some_and(|t| !t.used && t.low != "@") {
            n += 1;
        }
        let s = p.t[i + 1..i + n].iter().map(|t| t.raw.as_str()).collect::<Vec<_>>().join(" ");
        p.use_up(i, n);
        s.trim_matches([',', ' ']).to_string()
    });
    if let Some((_, _, i, n)) = length {
        p.use_up(i, n);
    }

    let today = now.date_naive();
    let half = rule.as_ref().and_then(|r| r.1).or(half);
    let mut date = start.date.unwrap_or(day);
    let mut repeat = String::new();
    if let Some((r, _)) = rule {
        repeat = r;
        if start.date.is_none() || start.weekday {
            date = Rule::parse(&repeat).map_or(date, |r| r.first_from(date));
        }
        let days = length.filter(|l| l.1).map(|l| date + Duration::days((l.0 / (24 * HOUR)).max(1) - 1));
        if let Some(u) = until.or(days) {
            repeat += &format!(";UNTIL={}", u.format("%Y%m%d"));
        }
        if days.is_some() {
            length = None;
        }
    } else if let Some(u) = until {
        end = Some(Point { date: Some(u), ..end.unwrap_or_default() });
    }
    let mut title = p.rest();
    if title.is_empty() {
        title = if location.is_empty() { "Event".into() } else { location.clone() };
    }
    let id = format!("{:x}", now.timestamp_millis());
    let event = |s: DateTime<Local>, e: DateTime<Local>, all_day| {
        Quick::Event(Event { id: id.clone(), title: title.clone(), start: s, end: e, all_day, location: location.clone(), repeat: repeat.clone(), ..Default::default() })
    };
    let mins = length.map(|l| l.0);

    if !timed {
        let mut last = end.and_then(|e| e.date).unwrap_or(date);
        if last < date {
            last = if end.is_some_and(|e| e.weekday) { last + Days::new(7) } else { last.checked_add_months(Months::new(12)).unwrap_or(date) };
        }
        let days = length.filter(|l| l.1).map_or((last - date).num_days() + 1, |l| l.0 / (24 * HOUR)).clamp(1, 3660);
        return event(zones::midnight(date), zones::midnight(date + Duration::days(days)), true);
    }
    if let (Some(s), None) = (soon, start.clock) {
        let s = zones::local(s.with_second_zero());
        return event(s, s + Duration::minutes(mins.unwrap_or(HOUR)), false);
    }
    let from = start.clock.unwrap();
    let (s, e) = match end.and_then(|e| e.clock) {
        Some(b) if end.is_some_and(|e| e.date.is_some()) => (settle(from, half, style.h24), Some(settle(b, None, style.h24))),
        Some(b) => {
            let (s, e) = settle_range(from, b, half, style.h24);
            (s, Some(e))
        }
        None => (settle(from, half, style.h24), None),
    };
    // "Midnight" with no day is the coming one; a weekday that already passed today is next week's.
    if start.date.is_none() && repeat.is_empty() && from.fixed && s == NaiveTime::MIN && date == today {
        date = date + Days::new(1);
    }
    if start.weekday && repeat.is_empty() && date == today && date.and_time(s) < now.naive_local() {
        date = date + Days::new(7);
    }
    let begin = zones::local(date.and_time(s));
    let stop = match (e, end.and_then(|e| e.date)) {
        (None, None) => begin + Duration::minutes(mins.unwrap_or(HOUR)),
        (Some(e), None) => zones::local((if e <= s { date + Days::new(1) } else { date }).and_time(e)),
        (e, Some(d)) => {
            let d = if d < date { d + Days::new(7) } else { d };
            zones::local(d.and_time(e.unwrap_or(s)))
        }
    };
    event(begin, if stop <= begin { begin + Duration::minutes(HOUR) } else { stop }, false)
}

trait Minute {
    fn with_second_zero(self) -> Self;
}
impl Minute for NaiveDateTime {
    fn with_second_zero(self) -> Self {
        use chrono::Timelike;
        self.with_second(0).and_then(|t| t.with_nanosecond(0)).unwrap_or(self)
    }
}

/// A to-do line: takes out the date, keeps a time in the text.
pub fn parse_todo(line: &str, now: DateTime<Local>, style: Style) -> (String, Option<NaiveDate>) {
    let mut p = Parser { t: split(line), now, style, dates_only: true };
    let mut due = None;
    let mut i = 0;
    while i < p.t.len() && due.is_none() {
        let lead = matches!(p.low(i), "on" | "by" | "due" | "before" | "until" | "till") as usize;
        let j = i + lead + (lead == 1 && matches!(p.low(i + 1), "on" | "by")) as usize;
        if let Some((_, n, _)) = p.repeat(i) {
            i += n;
            continue;
        }
        if let Some((d, n, _)) = p.date(j, lead > 0) {
            due = Some(d);
            p.use_up(i, j + n - i);
        }
        i += 1;
    }
    let text = p.rest();
    if text.is_empty() { (line.trim().into(), None) } else { (text, due) }
}

/// A time typed into a time field.
pub fn time_field(s: &str, style: Style) -> Option<NaiveTime> {
    let p = Parser { t: split(s), now: Local::now(), style, dates_only: false };
    let (c, n) = p.time(0, true)?;
    (n == p.t.len()).then(|| settle(c, None, style.h24))
}
/// A date typed into a date field; a bare number is a day of the month shown now.
pub fn date_field(s: &str, shown: NaiveDate, now: DateTime<Local>, style: Style) -> Option<NaiveDate> {
    let p = Parser { t: split(s), now, style, dates_only: true };
    if p.t.len() == 1
        && let Some(d) = number(&p.t[0].low).or_else(|| ordinal(&p.t[0].low))
    {
        return shown.with_day(d);
    }
    // "Tue, Dec 1", as fields show it
    let skip = (p.t.len() > 2 && weekday(p.low(0)).is_some()) as usize;
    let (d, n, _) = p.date(skip, true)?;
    (n + skip == p.t.len()).then_some(d)
}

#[cfg(test)]
mod tests;
