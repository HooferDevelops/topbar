//! iCalendar feeds (RFC 5545) to a flat list of events.
use super::rrule::{self, Rule, Until};
use super::{Event, zones};
use chrono::{DateTime, Datelike, Days, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use chrono_tz::Tz;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}
impl Line {
    fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|p| p.0 == k).map(|p| p.1.as_str())
    }
    fn parse(s: &str) -> Option<Line> {
        let (mut quoted, mut cuts, mut colon) = (false, vec![], None);
        for (i, c) in s.char_indices() {
            match c {
                '"' => quoted = !quoted,
                ';' if !quoted => cuts.push(i),
                ':' if !quoted => {
                    colon = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let colon = colon?;
        cuts.push(colon);
        let name = s[..cuts[0]].trim().to_ascii_uppercase();
        let params =
            cuts.windows(2).filter_map(|w| s[w[0] + 1..w[1]].split_once('=')).map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_string())).collect();
        Some(Line { name, params, value: s[colon + 1..].to_string() })
    }
}

/// Joins folded lines. Works on bytes because a fold may split a UTF-8 sequence.
fn unfold(b: &[u8]) -> String {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let nl = match b[i] {
            b'\r' if b.get(i + 1) == Some(&b'\n') => 2,
            b'\r' | b'\n' => 1,
            _ => 0,
        };
        if nl == 0 {
            out.push(b[i]);
            i += 1;
        } else if matches!(b.get(i + nl), Some(b' ' | b'\t')) {
            i += nl + 1;
        } else {
            out.push(b'\n');
            i += nl;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}
fn one_line(s: &str, sep: &str) -> String {
    unescape(s).lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(sep)
}

/// "P1DT2H30M", "-PT15M", "P2W".
fn duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let (neg, s) = s.strip_prefix('-').map_or((false, s.trim_start_matches('+')), |r| (true, r));
    let (mut total, mut n) = (0i64, None);
    for c in s.strip_prefix(['P', 'p'])?.chars() {
        let unit = match c.to_ascii_uppercase() {
            'T' => continue,
            c if c.is_ascii_digit() => {
                n = Some(n.unwrap_or(0i64).checked_mul(10)?.checked_add(c as i64 - '0' as i64)?);
                continue;
            }
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.checked_add(n.take()?.checked_mul(unit)?)?;
    }
    Duration::try_seconds(if neg { -total } else { total })
}
fn sane(d: Duration) -> Duration {
    d.clamp(Duration::zero(), Duration::days(3660))
}

#[derive(Clone, Debug, PartialEq)]
enum When {
    Date(NaiveDate),
    /// Wall time in a named zone; "" = floating, "Z" = UTC.
    Time(NaiveDateTime, String),
}
impl When {
    fn parse(v: &str, zone: Option<&str>) -> Option<When> {
        Some(match rrule::until(v)? {
            Until::Date(d) => When::Date(d),
            Until::Wall(t) => When::Time(t, zone.unwrap_or("").to_string()),
            Until::Utc(t) => When::Time(t.naive_utc(), "Z".into()),
        })
    }
    fn wall(&self) -> NaiveDateTime {
        match self {
            When::Date(d) => d.and_time(NaiveTime::MIN),
            When::Time(t, _) => *t,
        }
    }
}

#[derive(Clone, Default)]
struct Item {
    uid: String,
    seq: i64,
    start: Option<When>,
    end: Option<When>,
    dur: Option<Duration>,
    rules: Vec<String>,
    rdates: Vec<When>,
    exdates: Vec<When>,
    /// Which occurrence this one replaces.
    replaces: Option<When>,
    title: String,
    location: String,
    cancelled: bool,
    all_day: bool,
}

/// One STANDARD or DAYLIGHT block of a VTIMEZONE.
#[derive(Clone, Default)]
struct Shift {
    from: Option<NaiveDateTime>,
    before: i32,
    after: i32,
    rule: Option<Rule>,
    dates: Vec<NaiveDateTime>,
}
impl Shift {
    /// Latest time this block took effect, up to `t`.
    fn last(&self, t: NaiveDateTime) -> Option<NaiveDateTime> {
        let from = self.from.filter(|f| *f <= t)?;
        let mut all = self.dates.clone();
        all.push(from);
        if let Some(r) = &self.rule {
            let before = self.before;
            all.extend(r.starts(from, t.date() + Days::new(1), |n| (n - Duration::seconds(before as i64)).and_utc()));
        }
        all.into_iter().filter(|x| *x <= t).max()
    }
}

#[derive(Clone)]
enum Zone {
    Utc,
    Floating,
    Tz(Tz),
    Custom(Rc<Vec<Shift>>),
}
impl Zone {
    fn utc(&self, t: NaiveDateTime) -> DateTime<Utc> {
        match self {
            Zone::Utc => t.and_utc(),
            Zone::Floating => zones::instant(&Local, t),
            Zone::Tz(z) => zones::instant(z, t),
            Zone::Custom(v) => {
                let now = v.iter().filter_map(|s| s.last(t).map(|at| (at, s.after))).max_by_key(|x| x.0).map(|x| x.1);
                let off = now.or_else(|| v.iter().min_by_key(|s| s.from).map(|s| s.before)).unwrap_or(0);
                (t - Duration::seconds(off as i64)).and_utc()
            }
        }
    }
}

fn offset(v: &str) -> i32 {
    let v = v.trim();
    let sign = if v.starts_with('-') { -1 } else { 1 };
    let n = |a: usize| v.trim_start_matches(['+', '-']).get(a..a + 2).and_then(|x| x.parse::<i32>().ok()).unwrap_or(0);
    sign * (n(0) * 3600 + n(2) * 60 + n(4))
}

#[derive(Default)]
pub struct Feed {
    items: Vec<Item>,
    zones: HashMap<String, Zone>,
}

impl Feed {
    /// None when this is not a calendar at all (a login page, for example).
    pub fn parse(bytes: &[u8]) -> Option<Feed> {
        let text = unfold(bytes);
        let mut feed = Feed::default();
        let mut stack: Vec<String> = vec![];
        let mut item = Item::default();
        let (mut tzid, mut alias, mut shifts) = (String::new(), String::new(), vec![]);
        let mut shift = Shift::default();
        let mut seen = false;
        for l in text.lines().filter_map(Line::parse) {
            let v = l.value.trim();
            match l.name.as_str() {
                "BEGIN" => {
                    let v = v.to_ascii_uppercase();
                    match v.as_str() {
                        "VCALENDAR" => seen = true,
                        "VEVENT" => item = Item::default(),
                        "VTIMEZONE" => (tzid, alias, shifts) = (String::new(), String::new(), vec![]),
                        "STANDARD" | "DAYLIGHT" => shift = Shift::default(),
                        _ => {}
                    }
                    stack.push(v);
                    continue;
                }
                "END" => {
                    match stack.pop().as_deref() {
                        Some("VEVENT") if item.start.is_some() => feed.items.push(std::mem::take(&mut item)),
                        Some("STANDARD" | "DAYLIGHT") => shifts.push(std::mem::take(&mut shift)),
                        Some("VTIMEZONE") => {
                            let z = zones::find(&tzid).or_else(|| zones::find(&alias)).map(Zone::Tz);
                            let z = z.or_else(|| (!shifts.is_empty()).then(|| Zone::Custom(Rc::new(std::mem::take(&mut shifts)))));
                            feed.zones.extend(z.map(|z| (std::mem::take(&mut tzid), z)));
                        }
                        _ => {}
                    }
                    continue;
                }
                _ => {}
            }
            let zone = l.param("TZID");
            match stack.last().map(String::as_str) {
                Some("VEVENT") => match l.name.as_str() {
                    "UID" => item.uid = v.into(),
                    "SEQUENCE" => item.seq = v.parse().unwrap_or(0),
                    "SUMMARY" => item.title = one_line(&l.value, " "),
                    "LOCATION" => item.location = one_line(&l.value, ", "),
                    "STATUS" => item.cancelled = v.eq_ignore_ascii_case("CANCELLED"),
                    "DTSTART" => item.start = When::parse(v, zone),
                    "DTEND" => item.end = When::parse(v, zone),
                    "DURATION" => item.dur = duration(v),
                    "RRULE" => item.rules.push(v.into()),
                    "RDATE" => item.rdates.extend(v.split(',').filter_map(|x| When::parse(x.split('/').next()?, zone))),
                    "EXDATE" => item.exdates.extend(v.split(',').filter_map(|x| When::parse(x, zone))),
                    "RECURRENCE-ID" => item.replaces = When::parse(v, zone),
                    "X-MICROSOFT-CDO-ALLDAYEVENT" => item.all_day = v.eq_ignore_ascii_case("TRUE"),
                    _ => {}
                },
                Some("VTIMEZONE") => match l.name.as_str() {
                    "TZID" => tzid = v.into(),
                    "X-LIC-LOCATION" => alias = v.into(),
                    _ => {}
                },
                Some("STANDARD" | "DAYLIGHT") => match l.name.as_str() {
                    "DTSTART" => shift.from = When::parse(v, None).map(|w| w.wall()),
                    "TZOFFSETFROM" => shift.before = offset(v),
                    "TZOFFSETTO" => shift.after = offset(v),
                    "RRULE" => shift.rule = Rule::parse(v),
                    "RDATE" => shift.dates.extend(v.split(',').filter_map(|x| When::parse(x, None)).map(|w| w.wall())),
                    _ => {}
                },
                _ => {}
            }
        }
        seen.then_some(feed)
    }

    fn zone(&self, name: &str) -> Zone {
        match name {
            "" => Zone::Floating,
            "Z" => Zone::Utc,
            n => self.zones.get(n).cloned().or_else(|| zones::find(n).map(Zone::Tz)).unwrap_or(Zone::Floating),
        }
    }
    fn utc(&self, w: &When) -> DateTime<Utc> {
        match w {
            When::Date(d) => zones::midnight(*d).with_timezone(&Utc),
            When::Time(t, z) => self.zone(z).utc(*t),
        }
    }

    /// Events touching [from, to), sorted by start.
    pub fn expand(&self, from: NaiveDate, to: NaiveDate) -> Vec<Event> {
        let mut out = vec![];
        let mut by_uid: HashMap<&str, Vec<&Item>> = HashMap::new();
        for (i, it) in self.items.iter().enumerate() {
            if it.uid.is_empty() {
                self.series(&format!("#{i}"), &[it], from, to, &mut out);
            } else {
                by_uid.entry(&it.uid).or_default().push(it);
            }
        }
        for (uid, items) in by_uid {
            self.series(uid, &items, from, to, &mut out);
        }
        out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
        out
    }

    fn series(&self, uid: &str, items: &[&Item], from: NaiveDate, to: NaiveDate, out: &mut Vec<Event>) {
        let (lo, hi) = (zones::midnight(from), zones::midnight(to));
        let mut push = |it: &Item, at: &When| {
            if it.cancelled {
                return;
            }
            let all_day = matches!(at, When::Date(_)) || (it.all_day && at.wall().time() == NaiveTime::MIN);
            let first = it.start.as_ref().unwrap_or(at);
            let (start, end) = if all_day {
                let days = match (&it.end, it.dur) {
                    (Some(e), _) => (e.wall().date() - first.wall().date()).num_days(),
                    (None, Some(d)) => d.num_days(),
                    _ => 1,
                };
                let d = at.wall().date();
                (zones::midnight(d), zones::midnight(d + Duration::days(days.clamp(1, 3660))))
            } else {
                let len = match (&it.end, it.dur) {
                    (Some(e), _) => self.utc(e) - self.utc(first),
                    (None, Some(d)) => d,
                    _ => Duration::zero(),
                };
                let s = self.utc(at);
                (s.with_timezone(&Local), (s + sane(len)).with_timezone(&Local))
            };
            if start < hi && (end > lo || (start == end && start >= lo)) {
                let title = if it.title.is_empty() { "Busy".into() } else { it.title.clone() };
                out.push(Event { id: format!("{uid}#{}", start.timestamp()), title, start, end, all_day, location: it.location.clone(), remote: true, ..Default::default() });
            }
        };

        let mut masters: Vec<&Item> = items.iter().filter(|i| i.replaces.is_none()).copied().collect();
        masters.sort_by_key(|i| -i.seq);
        let mut changed: HashMap<DateTime<Utc>, &Item> = HashMap::new();
        for it in items.iter().filter(|i| i.replaces.is_some()) {
            let at = self.utc(it.replaces.as_ref().unwrap());
            if changed.get(&at).is_none_or(|o| o.seq <= it.seq) {
                changed.insert(at, it);
            }
        }
        // A date-only override or exception of a timed series applies to that whole day.
        let day_of = |w: &When| if let When::Date(d) = w { Some(*d) } else { None };
        if let Some(m) = masters.first()
            && let Some(start) = &m.start
        {
            let gone: HashSet<DateTime<Utc>> = m.exdates.iter().map(|w| self.utc(w)).chain(changed.keys().copied()).collect();
            let gone_days: HashSet<NaiveDate> = m.exdates.iter().chain(changed.values().filter_map(|i| i.replaces.as_ref())).filter_map(day_of).collect();
            let at = |t: NaiveDateTime| match start {
                When::Date(_) => When::Date(t.date()),
                When::Time(_, z) => When::Time(t, z.clone()),
            };
            let rules: Vec<Rule> = m.rules.iter().filter_map(|r| Rule::parse(r)).collect();
            let mut all: Vec<When> = vec![];
            for r in &rules {
                all.extend(r.starts(start.wall(), to + Days::new(2), |t| self.utc(&at(t))).into_iter().map(at));
            }
            if rules.is_empty() {
                all.push(start.clone());
            }
            all.extend(m.rdates.iter().cloned());
            let span = sane(m.end.as_ref().map(|e| e.wall() - start.wall()).or(m.dur).unwrap_or_default());
            let early = from - Days::new(2);
            let mut seen = HashSet::new();
            for w in all {
                if (w.wall() + span).date() < early || gone_days.contains(&w.wall().date()) {
                    continue;
                }
                let t = self.utc(&w);
                if !gone.contains(&t) && seen.insert(t) {
                    push(m, &w);
                }
            }
        }
        for it in changed.values() {
            if let Some(s) = &it.start {
                push(it, s);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}

/// The window events are expanded for: about 3 months back to 13 months ahead.
pub fn window(today: NaiveDate) -> (NaiveDate, NaiveDate) {
    let first = today.with_day(1).unwrap_or(today);
    let shift = |m: i32| {
        let n = first.year() * 12 + first.month0() as i32 + m;
        NaiveDate::from_ymd_opt(n.div_euclid(12), n.rem_euclid(12) as u32 + 1, 1).unwrap_or(first)
    };
    (shift(-3), shift(14))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    /// Events as "MM-DD HH:MM+len title" in UTC; all-day as "MM-DD Nd title".
    fn show(body: &str, from: NaiveDate, to: NaiveDate) -> Vec<String> {
        let text = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}\r\nEND:VCALENDAR\r\n", body.trim().lines().map(|l| l.trim_start_matches('|')).collect::<Vec<_>>().join("\r\n"));
        let f = Feed::parse(text.as_bytes()).unwrap();
        f.expand(from, to)
            .iter()
            .map(|e| {
                if e.all_day {
                    format!("{} {}d {}", e.start.format("%m-%d"), (e.end.date_naive() - e.start.date_naive()).num_days(), e.title)
                } else {
                    format!("{}+{} {}", e.start.with_timezone(&Utc).format("%m-%d %H:%M"), (e.end - e.start).num_minutes(), e.title)
                }
            })
            .collect()
    }
    fn dec(body: &str) -> Vec<String> {
        show(body, d(2026, 12, 1), d(2027, 1, 1))
    }
    fn ev(body: &str) -> Vec<String> {
        dec(&format!("BEGIN:VEVENT\nUID:a\n{}\nEND:VEVENT", body.trim()))
    }

    #[test]
    fn folding_and_escapes() {
        assert_eq!(unfold(b"\xEF\xBB\xBFA:one\r\n  two\r\nB:x\n\ty\nC:z"), "A:one two\nB:xy\nC:z");
        assert_eq!(unfold(b"S:caf\xC3\r\n \xA9"), "S:caf\u{e9}");
        assert_eq!(one_line(r"Lunch\, then\; coffee\\tea\nroom 2", ", "), r"Lunch, then; coffee\tea, room 2");
        let l = Line::parse(r#"DTSTART;TZID="Odd; Zone: A";VALUE=DATE-TIME:20261201T090000"#).unwrap();
        assert_eq!((l.name.as_str(), l.param("TZID"), l.value.as_str()), ("DTSTART", Some("Odd; Zone: A"), "20261201T090000"));
    }
    #[test]
    fn durations() {
        assert_eq!(duration("P1DT2H30M").unwrap().num_minutes(), 1590);
        assert_eq!(duration("-PT15M").unwrap().num_minutes(), -15);
        assert_eq!(duration("P2W").unwrap().num_days(), 14);
        assert_eq!(duration("1H"), None);
        assert_eq!(duration("PT99999999999999999999H"), None);
    }
    #[test]
    fn single_events() {
        assert_eq!(ev("SUMMARY:Call\nDTSTART:20261201T090000Z\nDTEND:20261201T093000Z"), ["12-01 09:00+30 Call"]);
        assert_eq!(ev("SUMMARY:Call\nDTSTART;TZID=America/New_York:20261201T090000\nDURATION:PT1H"), ["12-01 14:00+60 Call"]);
        assert_eq!(ev("SUMMARY:Call\nDTSTART;TZID=Eastern Standard Time:20261201T090000\nDURATION:PT1H"), ["12-01 14:00+60 Call"]);
        assert_eq!(ev("SUMMARY:Mark\nDTSTART:20261201T090000Z"), ["12-01 09:00+0 Mark"]);
        assert_eq!(ev("DTSTART:20261201T090000Z\nDTEND:20261201T080000Z"), ["12-01 09:00+0 Busy"]);
        assert_eq!(ev("SUMMARY:Off\nSTATUS:CANCELLED\nDTSTART:20261201T090000Z"), [""; 0]);
        assert_eq!(ev("SUMMARY:Long ago\nDTSTART:20201201T090000Z"), [""; 0]);
    }
    #[test]
    fn all_day() {
        assert_eq!(ev("SUMMARY:Trip\nDTSTART;VALUE=DATE:20261204\nDTEND;VALUE=DATE:20261209"), ["12-04 5d Trip"]);
        assert_eq!(ev("SUMMARY:Day\nDTSTART;VALUE=DATE:20261204"), ["12-04 1d Day"]);
        assert_eq!(ev("SUMMARY:Same\nDTSTART;VALUE=DATE:20261204\nDTEND;VALUE=DATE:20261204"), ["12-04 1d Same"]);
        assert_eq!(ev("SUMMARY:Into\nDTSTART;VALUE=DATE:20261128\nDTEND;VALUE=DATE:20261202"), ["11-28 4d Into"]);
        assert_eq!(ev("SUMMARY:Before\nDTSTART;VALUE=DATE:20261128\nDTEND;VALUE=DATE:20261201"), [""; 0]);
        assert_eq!(ev("SUMMARY:Pay\nDTSTART;VALUE=DATE:20250131\nRRULE:FREQ=MONTHLY;BYMONTHDAY=-1"), ["12-31 1d Pay"]);
    }
    #[test]
    fn alarm_fields_do_not_leak() {
        assert_eq!(ev("SUMMARY:Call\nDTSTART:20261201T090000Z\nDURATION:PT30M\nBEGIN:VALARM\nSUMMARY:Beep\nDURATION:PT5M\nTRIGGER:-PT10M\nEND:VALARM"), ["12-01 09:00+30 Call"]);
    }
    #[test]
    fn recurrence_keeps_wall_time_over_dst() {
        let r = show(
            "BEGIN:VEVENT\nUID:a\nSUMMARY:S\nDTSTART;TZID=Europe/London:20261019T093000\nDURATION:PT15M\nRRULE:FREQ=WEEKLY;COUNT=3\nEND:VEVENT",
            d(2026, 10, 1),
            d(2026, 12, 1),
        );
        assert_eq!(r, ["10-19 08:30+15 S", "10-26 09:30+15 S", "11-02 09:30+15 S"]);
    }
    #[test]
    fn exceptions_and_extra_dates() {
        let base = "SUMMARY:S\nDTSTART;TZID=Europe/London:20261201T093000\nDURATION:PT15M\nRRULE:FREQ=DAILY;COUNT=4";
        assert_eq!(ev(&format!("{base}\nEXDATE;TZID=Europe/London:20261202T093000,20261203T093000")), ["12-01 09:30+15 S", "12-04 09:30+15 S"]);
        assert_eq!(ev(&format!("{base}\nEXDATE:20261202T093000Z")).len(), 3);
        assert_eq!(ev(&format!("{base}\nEXDATE;VALUE=DATE:20261202")).len(), 3);
        assert_eq!(ev(&format!("{base}\nRDATE;TZID=Europe/London:20261220T100000")).last().unwrap(), "12-20 10:00+15 S");
    }
    #[test]
    fn until_in_utc_includes_the_last_one() {
        assert_eq!(ev("SUMMARY:S\nDTSTART;TZID=America/New_York:20261201T200000\nDURATION:PT1H\nRRULE:FREQ=DAILY;UNTIL=20261204T010000Z").len(), 3);
    }
    #[test]
    fn overrides() {
        let r = dec("BEGIN:VEVENT
UID:a
SUMMARY:Standup
DTSTART;TZID=Europe/London:20261201T093000
DTEND;TZID=Europe/London:20261201T094500
RRULE:FREQ=DAILY;COUNT=4
END:VEVENT
BEGIN:VEVENT
UID:a
RECURRENCE-ID;TZID=Europe/London:20261202T093000
SUMMARY:Standup late
DTSTART;TZID=Europe/London:20261202T110000
DTEND;TZID=Europe/London:20261202T111500
END:VEVENT
BEGIN:VEVENT
UID:a
RECURRENCE-ID:20261203T093000Z
STATUS:CANCELLED
SUMMARY:Standup
DTSTART;TZID=Europe/London:20261203T093000
END:VEVENT");
        assert_eq!(r, ["12-01 09:30+15 Standup", "12-02 11:00+15 Standup late", "12-04 09:30+15 Standup"]);
    }
    #[test]
    fn orphan_override_stands_alone() {
        assert_eq!(ev("RECURRENCE-ID:20261202T093000Z\nSUMMARY:Only\nDTSTART:20261202T110000Z\nDURATION:PT5M"), ["12-02 11:00+5 Only"]);
    }
    #[test]
    fn custom_time_zone_block() {
        let r = show(
            "BEGIN:VTIMEZONE
TZID:Customized Time Zone
BEGIN:STANDARD
DTSTART:16010101T020000
TZOFFSETFROM:-0400
TZOFFSETTO:-0500
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=1SU;BYMONTH=11
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:16010101T020000
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=2SU;BYMONTH=3
END:DAYLIGHT
END:VTIMEZONE
BEGIN:VEVENT
UID:a
SUMMARY:S
DTSTART;TZID=Customized Time Zone:20261030T090000
DURATION:PT1H
RRULE:FREQ=DAILY;COUNT=3
END:VEVENT",
            d(2026, 10, 1),
            d(2026, 12, 1),
        );
        assert_eq!(r, ["10-30 13:00+60 S", "10-31 13:00+60 S", "11-01 14:00+60 S"]);
    }
    #[test]
    fn newer_sequence_wins() {
        let r = dec(
            "BEGIN:VEVENT\nUID:a\nSEQUENCE:1\nSUMMARY:Old\nDTSTART:20261201T090000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:a\nSEQUENCE:2\nSUMMARY:New\nDTSTART:20261201T100000Z\nEND:VEVENT",
        );
        assert_eq!(r, ["12-01 10:00+0 New"]);
    }
    #[test]
    fn outlook_all_day() {
        assert_eq!(ev("SUMMARY:Off\nDTSTART;TZID=UTC:20261201T000000\nDTEND;TZID=UTC:20261202T000000\nX-MICROSOFT-CDO-ALLDAYEVENT:TRUE"), ["12-01 1d Off"]);
    }
    #[test]
    fn junk_does_not_panic() {
        assert!(Feed::parse(b"<html>Sign in</html>").is_none());
        assert!(Feed::parse(b"").is_none());
        for t in [
            "DTSTART:nope",
            "DTSTART:20261399T000000",
            "DTSTART;TZID=:20261201T090000\nRRULE:FREQ=;X",
            "DTSTART:99991231T235959Z\nDURATION:P9999999W",
            "DTSTART;VALUE=DATE:20261201\nDTEND;VALUE=DATE:99991231",
            "RECURRENCE-ID:00010101T000000\nDTSTART:00010101T000000\nDURATION:PT1H",
        ] {
            ev(t);
        }
        assert!(Feed::parse(b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20261201T090000Z\n").unwrap().items.is_empty());
    }
    #[test]
    fn window_edges() {
        assert_eq!(window(d(2026, 12, 25)), (d(2026, 9, 1), d(2028, 2, 1)));
        assert_eq!(window(d(2026, 1, 31)), (d(2025, 10, 1), d(2027, 3, 1)));
    }
}
