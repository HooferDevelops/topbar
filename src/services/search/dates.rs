//! Date maths: "days until 24 dec", "today + 45 days", "3 weeks ago", "24 dec - 1 oct".
use super::calc::Answer;
use chrono::{Datelike, Days, Months, NaiveDate, Weekday};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Span {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug)]
struct Date {
    d: NaiveDate,
    /// Year was given, or the date is relative to today.
    fixed: bool,
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

fn month(w: &str) -> Option<u32> {
    let w = w.trim_end_matches('.');
    (w.len() >= 3).then(|| MONTHS.iter().position(|m| m.starts_with(w) || (w == "sept" && *m == "september"))).flatten().map(|i| i as u32 + 1)
}
fn weekday(w: &str) -> Option<Weekday> {
    (w.len() >= 3)
        .then(|| DAYS.iter().position(|d| d.starts_with(w) || (w == "tues" || w == "thur" || w == "thurs") && d.starts_with(&w[..3])))
        .flatten()
        .and_then(|i| Weekday::try_from(i as u8).ok())
}
fn span(w: &str) -> Option<Span> {
    Some(match w {
        "day" | "days" => Span::Day,
        "week" | "weeks" => Span::Week,
        "month" | "months" => Span::Month,
        "year" | "years" => Span::Year,
        _ => return None,
    })
}
fn day_number(w: &str) -> Option<u32> {
    let n = ["st", "nd", "rd", "th"].iter().find_map(|s| w.strip_suffix(s)).unwrap_or(w);
    n.parse().ok().filter(|n| (1..=31).contains(n) && !w.starts_with('+'))
}
fn year(w: &str) -> Option<i32> {
    (w.len() == 4).then(|| w.parse().ok()).flatten().filter(|y| (1000..=9999).contains(y))
}

/// The date with this month and day in `y`, or the first later year that has it.
fn in_year(y: i32, m: u32, d: u32) -> Option<NaiveDate> {
    (y..y + 9).find_map(|y| NaiveDate::from_ymd_opt(y, m, d))
}

/// Reads a whole phrase as a date.
fn date(w: &[&str], today: NaiveDate, dmy: bool) -> Option<Date> {
    let w: Vec<&str> = w.iter().copied().filter(|w| !matches!(*w, "the" | "of" | "on")).collect();
    let fixed = |d| Some(Date { d, fixed: true });
    let yearless = |m, d| in_year(today.year(), m, d).map(|d| Date { d, fixed: false });
    let next = |wd: Weekday| {
        let n = (wd.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;
        today.checked_add_days(Days::new(if n == 0 { 7 } else { n as u64 }))
    };
    match w[..] {
        ["today" | "now"] => fixed(today),
        ["tomorrow"] => fixed(today.succ_opt()?),
        ["yesterday"] => fixed(today.pred_opt()?),
        ["christmas"] | ["xmas"] | ["christmas", "day"] => yearless(12, 25),
        ["christmas", "eve"] => yearless(12, 24),
        ["halloween"] => yearless(10, 31),
        ["valentines"] | ["valentine's"] | ["valentines", "day"] | ["valentine's", "day"] => yearless(2, 14),
        ["new", "year"] | ["new", "years"] | ["new", "year's"] | ["new", "years", "day"] | ["new", "year's", "day"] => yearless(1, 1),
        ["new", "years", "eve"] | ["new", "year's", "eve"] => yearless(12, 31),
        [a] | ["next" | "this", a] if weekday(a).is_some() => fixed(next(weekday(a)?)?),
        ["last", a] if weekday(a).is_some() => fixed(next(weekday(a)?)?.checked_sub_days(Days::new(if weekday(a)? == today.weekday() { 14 } else { 7 }))?),
        [a] => numeric(a, today, dmy),
        [a, b] => match (day_number(a), month(b), month(a), day_number(b)) {
            (Some(d), Some(m), ..) | (_, _, Some(m), Some(d)) => yearless(m, d),
            _ => fixed(NaiveDate::from_ymd_opt(year(b)?, month(a)?, 1)?),
        },
        [a, b, y] => {
            let (d, m) = day_number(a).zip(month(b)).or_else(|| day_number(b).zip(month(a)))?;
            fixed(NaiveDate::from_ymd_opt(year(y)?, m, d)?)
        }
        _ => None,
    }
}

/// 2026-12-24, 24.12.2026, 24/12/26, 12/24
fn numeric(s: &str, today: NaiveDate, dmy: bool) -> Option<Date> {
    let sep = s.chars().find(|c| matches!(c, '-' | '/' | '.'))?;
    let p: Vec<&str> = s.trim_end_matches('.').split(sep).collect();
    if p.iter().any(|x| x.is_empty() || x.len() > 4 || !x.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let n: Vec<u32> = p.iter().map(|x| x.parse().unwrap_or(0)).collect();
    let order = |a: u32, b: u32| {
        // Dots are always day first.
        if a > 12 || (sep == '.' && b <= 12) || (dmy && b <= 12) { (b, a) } else { (a, b) }
    };
    let (d, fixed) = match n[..] {
        [y, m, d] if p[0].len() == 4 => (NaiveDate::from_ymd_opt(y as i32, m, d)?, true),
        [a, b, y] if p[2].len() == 4 || p[2].len() == 2 => {
            let (m, d) = order(a, b);
            (NaiveDate::from_ymd_opt(if y < 100 { 2000 + y as i32 } else { y as i32 }, m, d)?, true)
        }
        [a, b] if sep == '/' => {
            let (m, d) = order(a, b);
            (in_year(today.year(), m, d)?, false)
        }
        _ => return None,
    };
    Some(Date { d, fixed })
}

fn shift(d: NaiveDate, n: i64, s: Span) -> Option<NaiveDate> {
    let k = n.unsigned_abs();
    let months = |m: u64| Some(Months::new(u32::try_from(m).ok()?));
    match (s, n < 0) {
        (Span::Day, false) => d.checked_add_days(Days::new(k)),
        (Span::Day, true) => d.checked_sub_days(Days::new(k)),
        (Span::Week, _) => shift(d, n.checked_mul(7)?, Span::Day),
        (Span::Month, false) => d.checked_add_months(months(k)?),
        (Span::Month, true) => d.checked_sub_months(months(k)?),
        (Span::Year, _) => shift(d, n.checked_mul(12)?, Span::Month),
    }
    .filter(|d| (1..=9999).contains(&d.year()))
}

fn plural(n: i64, s: &str) -> String {
    let digits = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{}{out} {s}{}", if n < 0 { "-" } else { "" }, if n.abs() == 1 { "" } else { "s" })
}

/// "3 weeks 2 days"
fn between(a: NaiveDate, b: NaiveDate, unit: Span) -> String {
    let (lo, hi, sign) = if a <= b { (a, b, "") } else { (b, a, "-") };
    let days = (hi - lo).num_days();
    let parts = match unit {
        Span::Day => vec![(days, "day")],
        Span::Week => vec![(days / 7, "week"), (days % 7, "day")],
        Span::Month | Span::Year => {
            let mut m = (hi.year() - lo.year()) * 12 + hi.month() as i32 - lo.month() as i32;
            if lo.checked_add_months(Months::new(m as u32)).is_none_or(|d| d > hi) {
                m -= 1;
            }
            let rest = lo.checked_add_months(Months::new(m.max(0) as u32)).map_or(0, |d| (hi - d).num_days());
            let m = m.max(0) as i64;
            if unit == Span::Month { vec![(m, "month"), (rest, "day")] } else { vec![(m / 12, "year"), (m % 12, "month"), (rest, "day")] }
        }
    };
    let main = parts[0].1;
    let s: Vec<String> = parts.iter().filter(|p| p.0 != 0).map(|p| plural(p.0, p.1)).collect();
    if s.is_empty() { plural(0, main) } else { format!("{sign}{}", s.join(" ")) }
}

fn long(d: NaiveDate) -> String {
    d.format("%a %-d %b %Y").to_string()
}
fn day_answer(d: NaiveDate, note: &str) -> Option<Answer> {
    Some(Answer { text: long(d), copy: d.format("%Y-%m-%d").to_string(), note: note.into() })
}
fn span_answer(a: NaiveDate, b: NaiveDate, unit: Span, note: String) -> Option<Answer> {
    let text = between(a, b, unit);
    let copy = if unit == Span::Day { (b - a).num_days().to_string() } else { text.clone() };
    Some(Answer { text, copy, note })
}

pub fn eval(input: &str, today: NaiveDate, dmy: bool) -> Option<Answer> {
    let low = input.trim().trim_end_matches(['?', '=']).to_lowercase().replace(',', " ");
    // "1/2" and "3.5" are sums, not dates.
    if !low.contains(|c: char| c.is_alphabetic()) && low.split(" - ").any(|p| !numeric(p.trim(), today, dmy).is_some_and(|d| d.fixed)) {
        return None;
    }
    let w: Vec<&str> = low.split_whitespace().collect();
    let day = |w: &[&str]| date(w, today, dmy);
    let last_year = |d: Date| if !d.fixed && d.d > today { in_year(today.year() - 1, d.d.month(), d.d.day()).filter(|p| *p <= today).unwrap_or(d.d) } else { d.d };
    let next_year = |d: Date| if !d.fixed && d.d < today { in_year(today.year() + 1, d.d.month(), d.d.day()).unwrap_or(d.d) } else { d.d };

    // how many days until DATE, weeks since DATE, days between DATE and DATE
    let q = w.strip_prefix(&["how", "many"][..]).or(w.strip_prefix(&["how", "long"][..])).unwrap_or(&w);
    let (unit, rest) = match q.first().and_then(|w| span(w)) {
        Some(u) => (Some(u), &q[1..]),
        None => (None, q.strip_prefix(&["time"][..]).unwrap_or(q)),
    };
    let rest = rest.strip_prefix(&["left"][..]).unwrap_or(rest);
    let u = unit.unwrap_or(Span::Day);
    if let ["between" | "from", t @ ..] = rest
        && let Some(k) = t.iter().position(|w| matches!(*w, "and" | "to" | "until"))
        && let (Some(a), Some(b)) = (day(&t[..k]), day(&t[k + 1..]))
    {
        let end = if !b.fixed && b.d < a.d { in_year(a.d.year() + 1, b.d.month(), b.d.day())? } else { b.d };
        return span_answer(a.d, end, u, format!("{} – {}", long(a.d), long(end)));
    }
    match rest {
        ["until" | "till" | "til" | "to" | "before", t @ ..] if unit.is_some() || rest[0] != "to" && rest[0] != "before" => {
            if let Some(d) = day(t).map(next_year) {
                return span_answer(today, d, u, long(d));
            }
        }
        ["since" | "from", t @ ..] if unit.is_some() || rest[0] == "since" => {
            if let Some(d) = day(t).map(last_year) {
                return span_answer(d, today, u, long(d));
            }
        }
        _ => {}
    }

    // 3 weeks ago, 3 weeks from now, in 3 weeks, 3 weeks after DATE
    let amount = |w: &[&str]| -> Option<(i64, Span)> {
        match w {
            ["a" | "an" | "one", s] => Some((1, span(s)?)),
            [n, s] => Some((n.parse::<i64>().ok().filter(|n| (0..=4_000_000).contains(n))?, span(s)?)),
            _ => None,
        }
    };
    let n = w.len();
    if n == 3
        && w[0] == "in"
        && let Some((k, s)) = amount(&w[1..])
    {
        return day_answer(shift(today, k, s)?, input);
    }
    if n >= 3
        && let Some((k, s)) = amount(&w[..2])
    {
        let r = match &w[2..] {
            ["ago"] => Some((today, -k)),
            ["from" | "after", t @ ..] => day(t).map(|d| (d.d, k)),
            ["before", t @ ..] => day(t).map(|d| (d.d, -k)),
            _ => None,
        };
        if let Some((d, k)) = r {
            return day_answer(shift(d, k, s)?, input);
        }
    }

    // DATE + 3 weeks - 2 days, DATE - DATE
    if let Some(k) = w.iter().position(|w| matches!(*w, "+" | "-" | "plus" | "minus"))
        && let Some(a) = day(&w[..k])
    {
        if matches!(w[k], "-" | "minus")
            && let Some(b) = day(&w[k + 1..])
        {
            let from = if !b.fixed && b.d > a.d { in_year(a.d.year() - 1, b.d.month(), b.d.day()).unwrap_or(b.d) } else { b.d };
            return span_answer(from, a.d, Span::Day, format!("{} – {}", long(from), long(a.d)));
        }
        let mut d = a.d;
        let mut t = &w[k..];
        let mut any = false;
        while let [op, x, s, more @ ..] = t {
            let sign = match *op {
                "+" | "plus" => 1,
                "-" | "minus" => -1,
                _ => return None,
            };
            let (k, s) = amount(&[x, s])?;
            d = shift(d, sign * k, s)?;
            any = true;
            t = more;
        }
        return any.then(|| day_answer(d, input)).flatten();
    }

    // what day is DATE, DATE
    let asked = [&["what", "day", "is"][..], &["what", "weekday", "is"], &["day", "of"], &["weekday"]].iter().find_map(|p| w.strip_prefix(*p));
    let d = day(asked.unwrap_or(&w))?;
    // A lone word such as "today" or "friday" is more likely a search.
    if asked.is_none() && (n == 1 && !w[0].starts_with(|c: char| c.is_ascii_digit()) || !low.contains(|c: char| c.is_ascii_digit())) {
        return None;
    }
    let d = if asked.is_some() { d.d } else { next_year(d) };
    Some(Answer { text: d.format("%A").to_string(), copy: d.format("%Y-%m-%d").to_string(), note: d.format("%-d %b %Y").to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str) -> Option<Answer> {
        // A Tuesday.
        eval(s, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), true)
    }
    fn is(s: &str, want: &str) {
        assert_eq!(run(s).map(|a| a.text).as_deref(), Some(want), "{s}");
    }

    #[test]
    fn until_and_since() {
        is("days until 24 dec", "23 days");
        is("days until dec 24", "23 days");
        is("days until 24th december", "23 days");
        is("days till christmas", "24 days");
        is("until christmas", "24 days");
        is("days until 24 dec 2027", "388 days");
        is("how many days until 1 jan?", "31 days");
        is("days until 1 dec", "0 days");
        is("days until 30 nov", "364 days");
        is("days until tomorrow", "1 day");
        is("days until friday", "3 days");
        is("days until 2026-12-24", "23 days");
        is("days until 24/12/2026", "23 days");
        is("days until 12/24/2026", "23 days");
        is("days until 24.12.2026", "23 days");
        is("days until feb 29", "455 days");
        is("weeks until 24 dec", "3 weeks 2 days");
        is("months until 14 feb", "2 months 13 days");
        is("years until 2030-12-01", "4 years");
        is("days since 1 jan", "334 days");
        is("days since 24 dec", "342 days");
        is("days since 1 jan 2020", "2,526 days");
        is("days between 3 mar and 10 apr", "38 days");
        is("days from 20 dec to 5 jan", "16 days");
        assert_eq!(run("days until 24 dec").unwrap().copy, "23");
        assert_eq!(run("days until 24 dec").unwrap().note, "Thu 24 Dec 2026");
    }
    #[test]
    fn shifting() {
        is("today + 45 days", "Fri 15 Jan 2027");
        is("24 dec - 10 days", "Mon 14 Dec 2026");
        is("31 jan 2027 + 1 month", "Sun 28 Feb 2027");
        is("today + 1 year - 1 day", "Tue 30 Nov 2027");
        is("3 weeks ago", "Tue 10 Nov 2026");
        is("3 weeks from now", "Tue 22 Dec 2026");
        is("in 10 days", "Fri 11 Dec 2026");
        is("2 days before christmas", "Wed 23 Dec 2026");
        is("a week from friday", "Fri 11 Dec 2026");
        is("24 dec 2026 - 1 oct 2026", "84 days");
        is("24 dec - 1 oct", "84 days");
        is("10 jan - 20 dec", "21 days");
        assert_eq!(run("today + 45 days").unwrap().copy, "2027-01-15");
    }
    #[test]
    fn weekdays() {
        is("24 dec", "Thursday");
        is("what day is 24 dec 2026", "Thursday");
        is("2026-12-24", "Thursday");
        is("may 5", "Wednesday");
    }
    #[test]
    fn not_dates() {
        for s in [
            "today",
            "friday",
            "may",
            "march",
            "calendar",
            "days",
            "days until",
            "days until x",
            "until",
            "2 days",
            "3 weeks",
            "in",
            "in 3",
            "christmas",
            "1/2",
            "3.5",
            "10-4",
            "12.5",
            "since",
            "to do",
            "now",
            "mon",
            "decimal 3",
            "1.2.3",
        ] {
            assert_eq!(run(s), None, "{s}");
        }
    }
}
