use super::*;

const US: Style = Style { h24: false, month_first: true };
const EU: Style = Style { h24: true, month_first: false };

/// Tuesday 1 December 2026, 12:12.
fn now() -> DateTime<Local> {
    zones::local(d(12, 1).and_hms_opt(12, 12, 0).unwrap())
}
fn d(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, d).unwrap()
}
/// Events as "title | 12-01 15:00 - 16:00 | rule", to-dos as "title" or "title < 12-04".
fn show(line: &str, day: NaiveDate, style: Style) -> String {
    match parse(line, day, now(), style) {
        Quick::Todo { text, due: None } => text,
        Quick::Todo { text, due: Some(d) } => format!("{text} < {}", d.format("%m-%d")),
        Quick::Event(e) => {
            let (a, b) = (e.start, e.end);
            let mut s = if e.all_day {
                format!("{} | {} {}d", e.title, a.format("%m-%d"), e.days())
            } else if a.date_naive() == b.date_naive() {
                format!("{} | {} - {}", e.title, a.format("%m-%d %H:%M"), b.format("%H:%M"))
            } else {
                format!("{} | {} - {}", e.title, a.format("%m-%d %H:%M"), b.format("%m-%d %H:%M"))
            };
            for x in [&e.repeat.replace("FREQ=", ""), &e.location] {
                if !x.is_empty() {
                    s += &format!(" | {x}");
                }
            }
            s
        }
    }
}
fn check(cases: &[(&str, &str)], style: Style) {
    let bad: Vec<String> =
        cases.iter().map(|(l, want)| (l, want, show(l, d(12, 1), style))).filter(|c| *c.1 != c.2).map(|c| format!("{:?}\n  want {}\n  got  {}", c.0, c.1, c.2)).collect();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn from_the_brief() {
    check(
        &[
            ("Dentist 3pm", "Dentist | 12-01 15:00 - 16:00"),
            ("lunch with Ana tomorrow 12:30-13:30", "lunch with Ana | 12-02 12:30 - 13:30"),
            ("standup 9:30 every weekday", "standup | 12-01 09:30 - 10:30 | WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
            ("gym fri 18:00 for 90m", "gym | 12-04 18:00 - 19:30"),
            ("trip 4 dec to 8 dec", "trip | 12-04 5d"),
            ("call mum next tuesday", "call mum < 12-08"),
            ("buy milk", "buy milk"),
            ("pay rent by friday", "pay rent < 12-04"),
            ("Lunch tomorrow 12-13", "Lunch | 12-02 12:00 - 13:00"),
        ],
        US,
    );
}
#[test]
fn any_order() {
    check(
        &[
            ("3pm Dentist", "Dentist | 12-01 15:00 - 16:00"),
            ("tomorrow 3pm dentist", "dentist | 12-02 15:00 - 16:00"),
            ("tomorrow dentist at 3", "dentist | 12-02 15:00 - 16:00"),
            ("on friday at 6pm dinner with Sam", "dinner with Sam | 12-04 18:00 - 19:00"),
            ("dinner friday with Sam at 7", "dinner with Sam | 12-04 19:00 - 20:00"),
            ("at 3 dentist", "dentist | 12-01 15:00 - 16:00"),
            ("fri: dentist, 3pm", "dentist | 12-04 15:00 - 16:00"),
            ("every weekday 9:30 standup", "standup | 12-01 09:30 - 10:30 | WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
            ("by friday pay rent", "pay rent < 12-04"),
            ("Dentist 3pm on dec 10", "Dentist | 12-10 15:00 - 16:00"),
            ("4 december 15:00 dentist", "dentist | 12-04 15:00 - 16:00"),
        ],
        US,
    );
}
#[test]
fn times() {
    check(
        &[
            ("x 3 pm", "x | 12-01 15:00 - 16:00"),
            ("x 3p.m.", "x | 12-01 15:00 - 16:00"),
            ("x 3:30PM", "x | 12-01 15:30 - 16:30"),
            ("x 3.30pm", "x | 12-01 15:30 - 16:30"),
            ("x 12am", "x | 12-01 00:00 - 01:00"),
            ("x 12pm", "x | 12-01 12:00 - 13:00"),
            ("x at noon", "x | 12-01 12:00 - 13:00"),
            ("x at midnight", "x | 12-02 00:00 - 01:00"),
            ("x 15:00", "x | 12-01 15:00 - 16:00"),
            ("x 02:30", "x | 12-01 02:30 - 03:30"),
            ("x 2:30", "x | 12-01 14:30 - 15:30"),
            ("x 8:15", "x | 12-01 08:15 - 09:15"),
            ("x at 1530", "x | 12-01 15:30 - 16:30"),
            ("x at 15.30", "x | 12-01 15:30 - 16:30"),
            ("x at 9", "x | 12-01 09:00 - 10:00"),
            ("x at 5", "x | 12-01 17:00 - 18:00"),
            ("x at five", "x | 12-01 17:00 - 18:00"),
            ("x @ 3", "x | 12-01 15:00 - 16:00"),
            ("x @3pm", "x | 12-01 15:00 - 16:00"),
            ("x at 7 in the evening", "x | 12-01 19:00 - 20:00"),
            ("x at 3 o'clock", "x | 12-01 15:00 - 16:00"),
            ("x half past 3", "x | 12-01 15:30 - 16:30"),
            ("x at quarter to 1", "x | 12-01 12:45 - 13:45"),
            ("dinner at 8", "dinner | 12-01 20:00 - 21:00"),
            ("breakfast at 6", "breakfast | 12-01 06:00 - 07:00"),
            ("drinks tonight at 9", "drinks | 12-01 21:00 - 22:00"),
            ("x in 20 minutes", "x | 12-01 12:32 - 13:32"),
            ("x in half an hour", "x | 12-01 12:42 - 13:42"),
            ("in 2 hours x for 15 min", "x | 12-01 14:12 - 14:27"),
            ("submit report by 5pm", "submit report | 12-01 17:00 - 18:00"),
        ],
        US,
    );
}
#[test]
fn ranges() {
    check(
        &[
            ("x 3-4pm", "x | 12-01 15:00 - 16:00"),
            ("x 11-1pm", "x | 12-01 11:00 - 13:00"),
            ("x 10-11am", "x | 12-01 10:00 - 11:00"),
            ("x 12-1pm", "x | 12-01 12:00 - 13:00"),
            ("x 9-5", "x | 12-01 09:00 - 17:00"),
            ("x 9am-5", "x | 12-01 09:00 - 17:00"),
            ("x from 3 to 4", "x | 12-01 15:00 - 16:00"),
            ("x from 9 until noon", "x | 12-01 09:00 - 12:00"),
            ("x between 2 and 4", "x | 12-01 14:00 - 16:00"),
            ("x 3pm \u{2013} 4:30pm", "x | 12-01 15:00 - 16:30"),
            ("x 3pm to 5", "x | 12-01 15:00 - 17:00"),
            ("x 3pm until 5pm", "x | 12-01 15:00 - 17:00"),
            ("x 10pm-2am", "x | 12-01 22:00 - 12-02 02:00"),
            ("party 10pm till 2", "party | 12-01 22:00 - 12-02 02:00"),
            ("x 12:30-13:30", "x | 12-01 12:30 - 13:30"),
            ("x 4 dec 15:00 to 6 dec 12:00", "x | 12-04 15:00 - 12-06 12:00"),
            ("dinner 7-9", "dinner | 12-01 19:00 - 21:00"),
        ],
        US,
    );
}
#[test]
fn lengths() {
    check(
        &[
            ("gym 18:00 90m", "gym | 12-01 18:00 - 19:30"),
            ("gym 18:00 for 1h30", "gym | 12-01 18:00 - 19:30"),
            ("gym 18:00 for 1.5 hours", "gym | 12-01 18:00 - 19:30"),
            ("gym 18:00 for an hour and a half", "gym | 12-01 18:00 - 19:30"),
            ("gym 18:00 for half an hour", "gym | 12-01 18:00 - 18:30"),
            ("gym for 45 min at 18:00", "gym | 12-01 18:00 - 18:45"),
            ("gym 18:00 for 1 hour 15 min", "gym | 12-01 18:00 - 19:15"),
            ("table for 4 at 19:00", "table for 4 | 12-01 19:00 - 20:00"),
            ("holiday 4 dec for 3 days", "holiday | 12-04 3d"),
            ("train for 30 minutes", "train for 30 minutes"),
            ("rent car 3pm for 2 days", "rent car | 12-01 15:00 - 12-03 15:00"),
        ],
        US,
    );
}
#[test]
fn dates() {
    check(
        &[
            ("x today", "x < 12-01"),
            ("x tmrw", "x < 12-02"),
            ("x the day after tomorrow", "x < 12-03"),
            ("x tuesday", "x < 12-01"),
            ("x on wed", "x < 12-02"),
            ("x this friday", "x < 12-04"),
            ("x next friday", "x < 12-11"),
            ("x friday next week", "x < 12-11"),
            ("x next monday", "x < 12-07"),
            ("x in 3 days", "x < 12-04"),
            ("x in two weeks", "x < 12-15"),
            ("x in a month", "x < 01-01"),
            ("x next week", "x < 12-07"),
            ("x next month", "x < 01-01"),
            ("x end of month", "x < 12-31"),
            ("x by the end of the week", "x < 12-04"),
            ("x this weekend", "x < 12-05"),
            ("x dec 4th", "x < 12-04"),
            ("x 4th of december", "x < 12-04"),
            ("x december 4, 2027", "x < 12-04"),
            ("x 4 nov", "x < 11-04"),
            ("x on the 4th", "x < 12-04"),
            ("x due 15th", "x < 12-15"),
            ("x 2026-12-24", "x < 12-24"),
            ("x 12/4", "x < 12-04"),
            ("x 24.12.2026", "x < 12-24"),
            ("x tue 11am", "x | 12-08 11:00 - 12:00"),
            ("x tue 11pm", "x | 12-01 23:00 - 12-02 00:00"),
        ],
        US,
    );
    check(&[("x 4/12", "x < 12-04"), ("x 6:30", "x | 12-01 06:30 - 07:30"), ("x at 3", "x | 12-01 15:00 - 16:00"), ("x 9:30-11:00", "x | 12-01 09:30 - 11:00")], EU);
}
#[test]
fn date_ranges() {
    check(
        &[
            ("trip 4-8 dec", "trip | 12-04 5d"),
            ("trip dec 4-8", "trip | 12-04 5d"),
            ("trip from 4 to 8 december", "trip | 12-04 5d"),
            ("trip 28 dec to 3 jan", "trip | 12-28 7d"),
            ("conference mon-fri", "conference | 12-07 5d"),
            ("away tomorrow until friday", "away | 12-02 3d"),
            ("away 4 dec - 8 dec", "away | 12-04 5d"),
        ],
        US,
    );
}
#[test]
fn repeats() {
    check(
        &[
            ("x every day at 8am", "x | 12-01 08:00 - 09:00 | DAILY"),
            ("x every monday 10:00", "x | 12-07 10:00 - 11:00 | WEEKLY;BYDAY=MO"),
            ("x mondays 10:00", "x | 12-07 10:00 - 11:00 | WEEKLY;BYDAY=MO"),
            ("x every mon and wed 18:00", "x | 12-02 18:00 - 19:00 | WEEKLY;BYDAY=MO,WE"),
            ("x every mon, wed, fri 18:00", "x | 12-02 18:00 - 19:00 | WEEKLY;BYDAY=MO,WE,FR"),
            ("x every mon-thu 18:00", "x | 12-01 18:00 - 19:00 | WEEKLY;BYDAY=MO,TU,WE,TH"),
            ("x weekdays at 9", "x | 12-01 09:00 - 10:00 | WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
            ("x every other friday 15:00", "x | 12-04 15:00 - 16:00 | WEEKLY;INTERVAL=2;BYDAY=FR"),
            ("x every 2 weeks on friday 15:00", "x | 12-04 15:00 - 16:00 | WEEKLY;INTERVAL=2;BYDAY=FR"),
            ("x every 3 days 15:00", "x | 12-01 15:00 - 16:00 | DAILY;INTERVAL=3"),
            ("x every month on the 4th 15:00", "x | 12-04 15:00 - 16:00 | MONTHLY"),
            ("rent every 1st of the month", "rent | 12-01 1d | MONTHLY;BYMONTHDAY=1"),
            ("x every last friday 15:00", "x | 12-25 15:00 - 16:00 | MONTHLY;BYDAY=-1FR"),
            ("mum's birthday 4 dec every year", "mum's birthday | 12-04 1d | YEARLY"),
            ("bins every thursday", "bins | 12-03 1d | WEEKLY;BYDAY=TH"),
            ("x every evening at 9", "x | 12-01 21:00 - 22:00 | DAILY"),
            ("x every day 9:00 until 20 dec", "x | 12-01 09:00 - 10:00 | DAILY;UNTIL=20261220"),
            ("x every day 9:00 for 2 weeks", "x | 12-01 09:00 - 10:00 | DAILY;UNTIL=20261214"),
            ("weekly review fri 15:00", "weekly review | 12-04 15:00 - 16:00 | WEEKLY"),
            ("standup 9:30 daily", "standup | 12-01 09:30 - 10:30 | DAILY"),
            ("write daily report", "write daily report"),
            ("check every single page", "check every single page"),
        ],
        US,
    );
}
#[test]
fn words_that_only_look_like_dates() {
    check(
        &[
            ("read pages 12-13", "read pages 12-13"),
            ("buy 2-3 apples", "buy 2-3 apples"),
            ("buy sun cream", "buy sun cream"),
            ("buy 1/2 lemon", "buy 1/2 lemon"),
            ("fix bug 1234", "fix bug 1234"),
            ("meeting room by the river", "meeting room by the river"),
            ("call 555-1234", "call 555-1234"),
            ("e-mail Tom about the plan", "e-mail Tom about the plan"),
            ("may the 4th", "may < 12-04"),
            ("march on", "march on"),
            ("black friday list", "black friday list"),
            ("watch part 2", "watch part 2"),
            ("tomorrow", "tomorrow"),
            ("  ", ""),
            ("pay 3.50 to Sam", "pay 3.50 to Sam"),
            ("ask a@b.com", "ask a@b.com"),
            ("what is it for", "what is it for"),
        ],
        US,
    );
}
#[test]
fn places_and_fillers() {
    check(
        &[
            ("lunch 12:30 @ Cafe Nero", "lunch | 12-01 12:30 - 13:30 | Cafe Nero"),
            ("lunch @Nero tomorrow 12:30", "lunch | 12-02 12:30 - 13:30 | Nero"),
            ("remind me to call Ana at 3pm", "call Ana | 12-01 15:00 - 16:00"),
            ("Remind me to buy milk", "buy milk"),
            ("3pm", "Event | 12-01 15:00 - 16:00"),
            ("lunch at Cafe Nero tomorrow 12:30", "lunch at Cafe Nero | 12-02 12:30 - 13:30"),
        ],
        US,
    );
}
#[test]
fn on_another_day() {
    assert_eq!(show("Dentist 3pm", d(12, 10), US), "Dentist | 12-10 15:00 - 16:00");
    assert_eq!(show("Dentist tomorrow 3pm", d(12, 10), US), "Dentist | 12-02 15:00 - 16:00");
    assert_eq!(show("buy milk", d(12, 10), US), "buy milk < 12-10");
}
#[test]
fn todo_lines() {
    let t = |s: &str| {
        let (t, due) = parse_todo(s, now(), US);
        format!("{t} < {}", due.map_or("-".into(), |d| d.format("%m-%d").to_string()))
    };
    assert_eq!(t("call dentist tomorrow 3pm"), "call dentist 3pm < 12-02");
    assert_eq!(t("pay rent by friday"), "pay rent < 12-04");
    assert_eq!(t("water plants every monday"), "water plants every monday < -");
    assert_eq!(t("buy milk"), "buy milk < -");
    assert_eq!(t("friday"), "friday < -");
}
#[test]
fn fields() {
    let t = |s, y| time_field(s, y).map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
    assert_eq!(
        [t("3pm", US), t("3", US), t("15:00", US), t("1530", US), t("9", US), t("2:00 PM", US), t("", US), t("x", US), t("3pm x", US)],
        ["15:00", "15:00", "15:00", "15:30", "09:00", "14:00", "", "", ""]
    );
    assert_eq!([t("6:30", EU), t("06:30", US), t("6:30", US)], ["06:30", "06:30", "18:30"]);
    let f = |s| date_field(s, d(12, 1), now(), US).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
    assert_eq!(
        [f("4"), f("Tue, Dec 1"), f("fri"), f("tomorrow"), f("Jan 5, 2028"), f("12/24"), f("nope"), f("40")],
        ["2026-12-04", "2026-12-01", "2026-12-04", "2026-12-02", "2028-01-05", "2026-12-24", "", ""]
    );
}
#[test]
fn never_panics() {
    let words = [
        "every",
        "4",
        "dec",
        "-",
        "to",
        "3pm",
        "at",
        "for",
        "mon",
        "next",
        "the",
        "@",
        "until",
        "1h30",
        "é",
        "31",
        "feb",
        "in",
        "week",
        ",",
        "12:30-13:30",
        "9999",
        "of",
        "half",
        "past",
        "2026-02-30",
        "1/1/1",
        "\u{2013}",
        "and",
        "a",
        "hour",
    ];
    let mut x = 7u64;
    for _ in 0..20_000 {
        let mut s = vec![];
        for _ in 0..(x >> 20) % 7 + 1 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.push(words[(x >> 33) as usize % words.len()]);
        }
        let s = s.join(" ");
        for y in [US, EU] {
            parse(&s, d(12, 1), now(), y);
            parse_todo(&s, now(), y);
            time_field(&s, y);
            date_field(&s, d(1, 31), now(), y);
        }
    }
}
