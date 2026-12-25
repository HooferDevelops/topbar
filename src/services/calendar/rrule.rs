//! Recurrence rules (RFC 5545), without the sub-daily frequencies.
use chrono::{DateTime, Datelike, Days, Duration, Months, NaiveDate, NaiveDateTime, NaiveTime, Utc, Weekday};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Until {
    Date(NaiveDate),
    Wall(NaiveDateTime),
    Utc(DateTime<Utc>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub freq: Freq,
    pub interval: u32,
    pub count: Option<u32>,
    pub until: Option<Until>,
    /// Weekday with an ordinal; 0 = every.
    pub by_day: Vec<(i32, Weekday)>,
    pub by_month_day: Vec<i32>,
    pub by_month: Vec<u32>,
    pub by_set_pos: Vec<i32>,
    pub wkst: Weekday,
}

pub const DAYS: [(&str, Weekday); 7] =
    [("MO", Weekday::Mon), ("TU", Weekday::Tue), ("WE", Weekday::Wed), ("TH", Weekday::Thu), ("FR", Weekday::Fri), ("SA", Weekday::Sat), ("SU", Weekday::Sun)];

pub fn code(d: Weekday) -> &'static str {
    DAYS[d.num_days_from_monday() as usize].0
}
fn weekday(s: &str) -> Option<Weekday> {
    DAYS.iter().find(|d| d.0.eq_ignore_ascii_case(s)).map(|d| d.1)
}
fn list<T: std::str::FromStr>(v: &str) -> Vec<T> {
    v.split(',').filter_map(|x| x.trim().trim_start_matches('+').parse().ok()).collect()
}
/// "20261204", "20261204T150000" or "20261204T150000Z".
pub fn until(v: &str) -> Option<Until> {
    let v = v.trim();
    let (z, body) = v.strip_suffix(['Z', 'z']).map_or((false, v), |b| (true, b));
    if let Ok(t) = NaiveDateTime::parse_from_str(body, "%Y%m%dT%H%M%S") {
        return Some(if z { Until::Utc(t.and_utc()) } else { Until::Wall(t) });
    }
    NaiveDate::parse_from_str(body, "%Y%m%d").ok().map(Until::Date)
}

impl Rule {
    pub fn parse(s: &str) -> Option<Rule> {
        let mut r =
            Rule { freq: Freq::Daily, interval: 1, count: None, until: None, by_day: vec![], by_month_day: vec![], by_month: vec![], by_set_pos: vec![], wkst: Weekday::Mon };
        let mut freq = None;
        for part in s.trim().trim_start_matches("RRULE:").split(';') {
            let Some((k, v)) = part.split_once('=') else { continue };
            match k.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    freq = match v.trim().to_ascii_uppercase().as_str() {
                        "DAILY" => Some(Freq::Daily),
                        "WEEKLY" => Some(Freq::Weekly),
                        "MONTHLY" => Some(Freq::Monthly),
                        "YEARLY" => Some(Freq::Yearly),
                        _ => None,
                    }
                }
                "INTERVAL" => r.interval = v.trim().parse().unwrap_or(1).max(1),
                "COUNT" => r.count = v.trim().parse().ok(),
                "UNTIL" => r.until = until(v),
                "BYDAY" => {
                    for d in v.split(',').map(str::trim) {
                        if let Some((n, d)) = d.len().checked_sub(2).and_then(|i| d.split_at_checked(i))
                            && let Some(d) = weekday(d)
                        {
                            r.by_day.push((n.trim_start_matches('+').parse().unwrap_or(0), d));
                        }
                    }
                }
                "BYMONTHDAY" => r.by_month_day = list(v),
                "BYMONTH" => r.by_month = list(v),
                "BYSETPOS" => r.by_set_pos = list(v),
                "WKST" => r.wkst = weekday(v.trim()).unwrap_or(Weekday::Mon),
                _ => {}
            }
        }
        r.freq = freq?;
        Some(r)
    }

    fn matches_day(&self, d: NaiveDate) -> bool {
        self.by_day.is_empty() || self.by_day.iter().any(|b| b.1 == d.weekday())
    }
    /// `by_day` inside [first, last]; ordinals count from either end.
    fn days_in(&self, first: NaiveDate, last: NaiveDate, out: &mut Vec<NaiveDate>) {
        for (n, wd) in &self.by_day {
            let shift = (wd.num_days_from_monday() + 7 - first.weekday().num_days_from_monday()) % 7;
            let all: Vec<NaiveDate> =
                std::iter::successors(first.checked_add_days(Days::new(shift as u64)), |d| d.checked_add_days(Days::new(7))).take_while(|d| *d <= last).collect();
            match n {
                0 => out.extend(all),
                n if *n > 0 => out.extend(all.get(*n as usize - 1)),
                n => out.extend(all.len().checked_sub(n.unsigned_abs() as usize).map(|i| all[i])),
            }
        }
    }
    fn month(&self, first: NaiveDate, day: u32, out: &mut Vec<NaiveDate>) {
        let last = first + Months::new(1) - Days::new(1);
        if !self.by_month_day.is_empty() {
            for n in &self.by_month_day {
                let d = if *n > 0 { first.with_day(*n as u32) } else { (*n >= -31 && *n < 0).then(|| last - Days::new((-n - 1) as u64)) };
                out.extend(d.filter(|d| *d >= first && self.matches_day(*d)));
            }
        } else if !self.by_day.is_empty() {
            self.days_in(first, last, out);
        } else {
            out.extend(first.with_day(day));
        }
    }
    /// Candidate dates of period `n`, and the first day the period covers.
    fn period(&self, start: NaiveDate, n: u32) -> Option<(NaiveDate, Vec<NaiveDate>)> {
        let step = n.checked_mul(self.interval)?;
        let mut out = vec![];
        let from = match self.freq {
            Freq::Daily => {
                let d = start.checked_add_days(Days::new(step as u64))?;
                let last = d.with_day(1)?.checked_add_months(Months::new(1))? - d.with_day(1)?;
                let md = &self.by_month_day;
                if self.matches_day(d) && (md.is_empty() || md.iter().any(|n| *n == d.day() as i32 || *n == d.day() as i32 - last.num_days() as i32 - 1)) {
                    out.push(d);
                }
                d
            }
            Freq::Weekly => {
                let back = (start.weekday().num_days_from_monday() + 7 - self.wkst.num_days_from_monday()) % 7;
                let first = start.checked_sub_days(Days::new(back as u64))?.checked_add_days(Days::new(step as u64 * 7))?;
                for i in 0..7 {
                    let d = first.checked_add_days(Days::new(i))?;
                    if if self.by_day.is_empty() { d.weekday() == start.weekday() } else { self.matches_day(d) } {
                        out.push(d);
                    }
                }
                first
            }
            Freq::Monthly => {
                let first = start.with_day(1)?.checked_add_months(Months::new(step))?;
                self.month(first, start.day(), &mut out);
                first
            }
            Freq::Yearly => {
                let first = NaiveDate::from_ymd_opt(start.year().checked_add(step as i32)?, 1, 1)?;
                let last = NaiveDate::from_ymd_opt(first.year(), 12, 31)?;
                if !self.by_month.is_empty() {
                    for m in &self.by_month {
                        if let Some(f) = first.with_month(*m) {
                            self.month(f, start.day(), &mut out);
                        }
                    }
                } else if !self.by_month_day.is_empty() {
                    for m in 1..=12 {
                        self.month(first.with_month(m)?, start.day(), &mut out);
                    }
                } else if !self.by_day.is_empty() {
                    self.days_in(first, last, &mut out);
                } else {
                    out.extend(NaiveDate::from_ymd_opt(first.year(), start.month(), start.day()));
                }
                first
            }
        };
        if !self.by_month.is_empty() {
            out.retain(|d| self.by_month.contains(&d.month()));
        }
        out.sort();
        out.dedup();
        if !self.by_set_pos.is_empty() {
            let len = out.len() as i32;
            let mut keep: Vec<i32> = self.by_set_pos.iter().map(|p| if *p > 0 { p - 1 } else { len + p }).collect();
            keep.sort();
            keep.dedup();
            out = keep.into_iter().filter_map(|i| usize::try_from(i).ok().and_then(|i| out.get(i).copied())).collect();
        }
        Some((from, out))
    }

    /// Wall-clock starts before `end`, in order. `utc` converts a start for a UTC `UNTIL`.
    pub fn starts(&self, start: NaiveDateTime, end: NaiveDate, utc: impl Fn(NaiveDateTime) -> DateTime<Utc>) -> Vec<NaiveDateTime> {
        let mut out = vec![];
        let mut left = self.count.unwrap_or(u32::MAX);
        for n in 0..200_000 {
            let Some((from, days)) = self.period(start.date(), n) else { break };
            if from >= end || left == 0 {
                break;
            }
            for d in days {
                let t = d.and_time(start.time());
                if t < start {
                    continue;
                }
                let over = match self.until {
                    Some(Until::Date(u)) => d > u,
                    Some(Until::Wall(u)) => t > u,
                    Some(Until::Utc(u)) => utc(t) > u,
                    None => false,
                };
                if over || left == 0 || d >= end {
                    return out;
                }
                left -= 1;
                out.push(t);
            }
        }
        out
    }

    /// First date on or after `d` that fits the rule.
    pub fn first_from(&self, d: NaiveDate) -> NaiveDate {
        self.starts(d.and_time(NaiveTime::MIN), d + Duration::days(3000), |t| t.and_utc()).first().map_or(d, |t| t.date())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    fn run(rule: &str, start: NaiveDate, end: NaiveDate) -> String {
        let r = Rule::parse(rule).unwrap();
        r.starts(start.and_hms_opt(9, 0, 0).unwrap(), end, |t| t.and_utc()).iter().map(|t| t.format("%-m/%-d").to_string()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn daily() {
        assert_eq!(run("FREQ=DAILY;COUNT=3", d(2026, 12, 30), d(2027, 6, 1)), "12/30 12/31 1/1");
        assert_eq!(run("FREQ=DAILY;INTERVAL=10;UNTIL=20261231", d(2026, 12, 1), d(2027, 6, 1)), "12/1 12/11 12/21 12/31");
        assert_eq!(run("FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR;COUNT=4", d(2026, 12, 3), d(2027, 6, 1)), "12/3 12/4 12/7 12/8");
        assert_eq!(run("FREQ=DAILY;BYMONTHDAY=-1;COUNT=2", d(2026, 11, 3), d(2027, 6, 1)), "11/30 12/31");
    }
    #[test]
    fn weekly() {
        assert_eq!(run("FREQ=WEEKLY;COUNT=3", d(2026, 12, 1), d(2027, 6, 1)), "12/1 12/8 12/15");
        assert_eq!(run("FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=5", d(2026, 12, 2), d(2027, 6, 1)), "12/2 12/4 12/7 12/9 12/11");
        assert_eq!(run("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU;WKST=MO;COUNT=4", d(1997, 8, 5), d(1998, 1, 1)), "8/5 8/10 8/19 8/24");
        assert_eq!(run("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU;WKST=SU;COUNT=4", d(1997, 8, 5), d(1998, 1, 1)), "8/5 8/17 8/19 8/31");
        assert_eq!(run("FREQ=WEEKLY;BYDAY=TH", d(2026, 12, 1), d(2026, 12, 20)), "12/3 12/10 12/17");
    }
    #[test]
    fn monthly() {
        assert_eq!(run("FREQ=MONTHLY;COUNT=4", d(2026, 12, 31), d(2028, 1, 1)), "12/31 1/31 3/31 5/31");
        assert_eq!(run("FREQ=MONTHLY;BYDAY=2TU;COUNT=3", d(2026, 12, 8), d(2028, 1, 1)), "12/8 1/12 2/9");
        assert_eq!(run("FREQ=MONTHLY;BYDAY=-1FR;COUNT=3", d(2026, 12, 25), d(2028, 1, 1)), "12/25 1/29 2/26");
        assert_eq!(run("FREQ=MONTHLY;BYMONTHDAY=1,15,-1;COUNT=5", d(2026, 12, 1), d(2028, 1, 1)), "12/1 12/15 12/31 1/1 1/15");
        assert_eq!(run("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3", d(2026, 12, 31), d(2028, 1, 1)), "12/31 1/29 2/26");
        assert_eq!(run("FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13;COUNT=2", d(2026, 1, 1), d(2028, 1, 1)), "2/13 3/13");
        assert_eq!(run("FREQ=MONTHLY;INTERVAL=3;COUNT=3", d(2026, 12, 5), d(2028, 1, 1)), "12/5 3/5 6/5");
    }
    #[test]
    fn yearly() {
        assert_eq!(run("FREQ=YEARLY", d(2025, 12, 4), d(2028, 1, 1)), "12/4 12/4 12/4");
        assert_eq!(run("FREQ=YEARLY", d(2024, 2, 29), d(2033, 1, 1)), "2/29 2/29 2/29");
        assert_eq!(run("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;COUNT=2", d(2026, 11, 26), d(2030, 1, 1)), "11/26 11/25");
        assert_eq!(run("FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU;COUNT=2", d(2026, 3, 1), d(2030, 1, 1)), "3/29 3/28");
        assert_eq!(run("FREQ=YEARLY;BYDAY=20MO;COUNT=2", d(1997, 5, 19), d(2030, 1, 1)), "5/19 5/18");
    }
    #[test]
    fn until_forms() {
        assert_eq!(run("FREQ=DAILY;UNTIL=20261203T085959Z", d(2026, 12, 1), d(2027, 6, 1)), "12/1 12/2");
        assert_eq!(run("FREQ=DAILY;UNTIL=20261203T090000Z", d(2026, 12, 1), d(2027, 6, 1)), "12/1 12/2 12/3");
        assert_eq!(run("FREQ=DAILY;UNTIL=20261203T090000", d(2026, 12, 1), d(2027, 6, 1)), "12/1 12/2 12/3");
    }
    #[test]
    fn junk() {
        assert_eq!(Rule::parse(""), None);
        assert_eq!(Rule::parse("FREQ=HOURLY"), None);
        assert_eq!(run("FREQ=MONTHLY;BYMONTHDAY=0,40,-99", d(2026, 12, 1), d(2027, 6, 1)), "");
        assert_eq!(run("FREQ=DAILY;INTERVAL=0;COUNT=1;BYDAY=é,X,", d(2026, 12, 1), d(2027, 6, 1)), "12/1");
        assert_eq!(run("FREQ=YEARLY;INTERVAL=4294967295", d(2026, 12, 1), d(2027, 6, 1)), "12/1");
    }
}
