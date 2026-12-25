//! Contribution calendar of one GitHub user: the GraphQL API with a token, the public page without.
use crate::bus::Chan;
use crate::config;
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Days, Local, NaiveDate};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Github {
    pub ready: bool,
    pub user: String,
    pub today: u32,
    pub year_total: u32,
    pub streak: u32,
    /// Oldest first, ending today. (count, level 0..=4)
    pub days: Vec<Day>,
    /// The configured user does not exist.
    pub missing: bool,
}
pub type Day = (NaiveDate, u32, u8);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GithubCmd {
    /// Fetch now, unless that just happened.
    Refresh,
    Config,
}

pub static CMD: Chan<GithubCmd> = Chan::new();

const EVERY: Duration = Duration::from_secs(600);
const FILE: &str = "github.json";

/// Last good answer, kept on disk for offline starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Cache {
    user: String,
    etag: String,
    at: Option<DateTime<Local>>,
    total: u32,
    days: Vec<Day>,
}

enum Fetched {
    New(Cache),
    Same,
    Missing,
}

/// Account name out of whatever was typed: "name", "@name" or a profile URL.
pub fn login(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('/');
    let s = s.rsplit('/').next()?.trim_start_matches('@');
    (!s.is_empty() && s.len() <= 39 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).then(|| s.to_string())
}
pub fn profile_url(user: &str) -> String {
    format!("https://github.com/{user}")
}

pub fn start() {
    super::spawn("github", run);
}

fn run() {
    let rx = CMD.open();
    config::on_change(|| CMD.send(GithubCmd::Config));
    let mut cache: Cache = config::load_json(FILE);
    let mut posted = Github::default();
    let mut seen = None;
    let mut missing = false;
    let (mut fails, mut due) = (0u32, Local::now());
    loop {
        let cfg = config::get().github.clone();
        let user = login(&cfg.user);
        let now = Local::now();
        if seen.as_ref() != Some(&cfg) {
            (fails, missing) = (0, false);
            if user.as_ref() != Some(&cache.user) {
                cache = Cache { user: user.clone().unwrap_or_default(), ..Default::default() };
            }
            let age = cache.at.map_or(EVERY, |t| (now - t).to_std().unwrap_or(EVERY));
            // A changed name may still be being typed.
            due = now + if seen.is_none() { EVERY.saturating_sub(age) } else { Duration::from_millis(1500) };
            seen = Some(cfg.clone());
        }
        let Some(user) = user else {
            publish(Github::default(), &mut posted);
            if rx.recv().is_err() {
                return;
            }
            continue;
        };
        publish(model(&cache, &user, missing, now.date_naive()), &mut posted);
        if now >= due {
            let mut retry = None;
            match fetch(&user, cfg.token.trim(), &cache, &mut retry) {
                Ok(f) => {
                    fails = 0;
                    missing = matches!(f, Fetched::Missing);
                    match f {
                        Fetched::New(c) => {
                            let changed = (c.total, &c.days) != (cache.total, &cache.days);
                            cache = c;
                            if changed {
                                config::save_json(FILE, &cache);
                            }
                        }
                        Fetched::Same => cache.at = Some(now),
                        Fetched::Missing => cache = Cache { user: user.clone(), ..Default::default() },
                    }
                }
                Err(e) => {
                    if fails == 0 {
                        crate::log!("github: {e:#}");
                    }
                    fails += 1;
                }
            }
            let wait = if fails == 0 { EVERY } else { retry.unwrap_or(Duration::from_secs(60 << (fails - 1).min(4))) };
            due = Local::now() + wait;
            publish(model(&cache, &user, missing, Local::now().date_naive()), &mut posted);
        }

        let now = Local::now();
        let midnight = (now.date_naive() + Days::new(1)).and_hms_opt(0, 0, 2).and_then(|t| t.and_local_timezone(Local).earliest());
        let next = midnight.map_or(due, |m| m.min(due));
        let wait = (next - now).to_std().unwrap_or_default().max(Duration::from_millis(200));
        if rx.recv_timeout(wait) == Ok(GithubCmd::Refresh) && fails == 0 && cache.at.is_none_or(|t| (Local::now() - t).num_seconds() > 60) {
            due = now;
        }
    }
}

fn publish(g: Github, posted: &mut Github) {
    if g != *posted {
        *posted = g.clone();
        crate::bus::post(move |s| s.github = g);
    }
}

fn model(c: &Cache, user: &str, missing: bool, today: NaiveDate) -> Github {
    let mut days = c.days.clone();
    // The calendar follows UTC, which can be a day ahead or behind.
    while days.last().is_some_and(|d| d.0 > today && d.1 == 0) {
        days.pop();
    }
    while let Some(d) = days.last().map(|d| d.0).filter(|d| *d < today) {
        days.push((d + Days::new(1), 0, 0));
    }
    let n = days.len().saturating_sub(371);
    days.drain(..n);
    Github { ready: !days.is_empty(), user: user.into(), today: days.last().map_or(0, |d| d.1), year_total: c.total, streak: streak(&days), days, missing }
}

/// Days in a row with contributions. Today only counts once it has one.
fn streak(days: &[Day]) -> u32 {
    let mut it = days.iter().rev().peekable();
    if it.peek().is_some_and(|d| d.1 == 0) {
        it.next();
    }
    it.take_while(|d| d.1 > 0).count() as u32
}

fn agent() -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(25)))
        .http_status_as_error(false)
        .user_agent("topbar")
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
        .build()
        .into()
}

fn fetch(user: &str, token: &str, old: &Cache, retry: &mut Option<Duration>) -> Result<Fetched> {
    let agent = agent();
    if !token.is_empty() {
        let q = "query($u:String!){user(login:$u){contributionsCollection{contributionCalendar{totalContributions weeks{contributionDays{date contributionCount contributionLevel}}}}}}";
        let mut r = agent
            .post("https://api.github.com/graphql")
            .header("Authorization", format!("bearer {token}"))
            .send_json(serde_json::json!({ "query": q, "variables": { "u": user } }))?;
        match r.status().as_u16() {
            200 => {
                return Ok(match parse_api(&r.body_mut().read_to_string()?)? {
                    Some((total, days)) => Fetched::New(Cache { user: user.into(), etag: String::new(), at: Some(Local::now()), total, days }),
                    None => Fetched::Missing,
                });
            }
            401 => crate::log!("github: token rejected, using the public page"),
            c => {
                *retry = retry_after(&r);
                bail!("api status {c}")
            }
        }
    }
    let mut q = agent.get(format!("https://github.com/users/{user}/contributions"));
    if !old.etag.is_empty() && !old.days.is_empty() {
        q = q.header("If-None-Match", &old.etag);
    }
    let mut r = q.call()?;
    match r.status().as_u16() {
        200 => {
            let etag = r.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
            let (total, days) = parse_page(&r.body_mut().read_to_string()?).context("no calendar in the page")?;
            Ok(Fetched::New(Cache { user: user.into(), etag, at: Some(Local::now()), total, days }))
        }
        304 => Ok(Fetched::Same),
        404 => Ok(Fetched::Missing),
        c => {
            *retry = retry_after(&r);
            bail!("page status {c}")
        }
    }
}

fn retry_after(r: &ureq::http::Response<ureq::Body>) -> Option<Duration> {
    let s: u64 = r.headers().get("retry-after")?.to_str().ok()?.trim().parse().ok()?;
    Some(Duration::from_secs(s.clamp(60, 6 * 3600)))
}

/// `None` when the user does not exist.
fn parse_api(body: &str) -> Result<Option<(u32, Vec<Day>)>> {
    #[derive(Deserialize)]
    struct Reply {
        data: Option<Data>,
        #[serde(default)]
        errors: Vec<Fault>,
    }
    #[derive(Deserialize)]
    struct Fault {
        #[serde(default, rename = "type")]
        kind: String,
        #[serde(default)]
        message: String,
    }
    #[derive(Deserialize)]
    struct Data {
        user: Option<User>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct User {
        contributions_collection: Collection,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Collection {
        contribution_calendar: Calendar,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Calendar {
        total_contributions: u32,
        weeks: Vec<Week>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Week {
        contribution_days: Vec<ApiDay>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ApiDay {
        date: NaiveDate,
        contribution_count: u32,
        contribution_level: String,
    }
    let r: Reply = serde_json::from_str(body)?;
    if let Some(u) = r.data.and_then(|d| d.user) {
        let c = u.contributions_collection.contribution_calendar;
        let level = |s: &str| ["NONE", "FIRST_QUARTILE", "SECOND_QUARTILE", "THIRD_QUARTILE", "FOURTH_QUARTILE"].iter().position(|l| *l == s).unwrap_or(0) as u8;
        let days = c.weeks.into_iter().flat_map(|w| w.contribution_days).map(|d| (d.date, d.contribution_count, level(&d.contribution_level))).collect();
        return Ok(Some((c.total_contributions, days)));
    }
    match r.errors.first() {
        Some(e) if e.kind == "NOT_FOUND" => Ok(None),
        Some(e) => bail!("api: {}", e.message),
        None => bail!("api: empty reply"),
    }
}

/// Day cells carry the date and level; the count is only in the tooltip that points at the cell.
fn parse_page(html: &str) -> Option<(u32, Vec<Day>)> {
    let cell = Regex::new(r"<td\b[^>]*\bdata-date=[^>]*>").ok()?;
    let tip = Regex::new(r#"<tool-tip\b[^>]*\bfor="([^"]+)"[^>]*>\s*([\d,.]+|No)\b"#).ok()?;
    let sum = Regex::new(r"([\d,.]+)\s+contributions?\s+in the last year").ok()?;
    let attr = |tag: &str, name: &str| -> Option<String> {
        let i = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        Some(tag[i..].split('"').next()?.to_string())
    };
    let num = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u32>().unwrap_or(0);
    let counts: HashMap<&str, u32> = tip.captures_iter(html).filter_map(|c| Some((c.get(1)?.as_str(), num(c.get(2)?.as_str())))).collect();
    let mut days = BTreeMap::new();
    for m in cell.find_iter(html) {
        let tag = m.as_str();
        let Some(date) = attr(tag, "data-date").and_then(|d| d.parse::<NaiveDate>().ok()) else { continue };
        let level = attr(tag, "data-level").and_then(|l| l.parse::<u8>().ok()).unwrap_or(0).min(4);
        let count = attr(tag, "id").and_then(|id| counts.get(id.as_str()).copied()).unwrap_or(level as u32);
        days.insert(date, (count, level));
    }
    if days.is_empty() {
        return None;
    }
    let days: Vec<Day> = days.into_iter().map(|(d, (n, l))| (d, n, l)).collect();
    let total = sum.captures(html).map(|c| num(&c[1])).unwrap_or_else(|| days.iter().map(|d| d.1).sum());
    Some((total, days))
}

pub fn demo() -> Github {
    let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let days: Vec<_> = (0..371u64)
        .rev()
        .map(|i| {
            let n = [0u32, 3, 7, 1, 12, 5, 0, 9, 2][(i as usize * 7 + i as usize / 9) % 9];
            let quiet = matches!((i / 7) % 13, 3 | 4 | 9) || i % 7 > 4 || i % 5 == 2;
            let n = match i {
                0 => 13,
                1..=3 => n.max(2),
                4 => 0,
                _ if quiet => n / 6,
                _ => n,
            };
            (today - Days::new(i), n, (n as f32 / 3.0).ceil().min(4.0) as u8)
        })
        .collect();
    Github { ready: true, user: "alex".into(), today: 13, year_total: days.iter().map(|d| d.1).sum(), streak: streak(&days), days, missing: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn names() {
        assert_eq!(login(" @some-user "), Some("some-user".into()));
        assert_eq!(login("https://github.com/some-user/"), Some("some-user".into()));
        assert_eq!(login(""), None);
        assert_eq!(login("a b"), None);
        assert_eq!(login("x?y=z"), None);
    }

    #[test]
    fn page() {
        let html = r#"<h2 class="f4"> 1,234
            contributions
            in the last year </h2>
            <td tabindex="0" data-ix="1" data-date="2026-01-04" id="contribution-day-component-0-1" data-level="4" class="ContributionCalendar-day"></td>
            <td tabindex="0" data-ix="0" style="width: 10px" data-date="2026-01-03" id="contribution-day-component-6-0" data-level="0" class="ContributionCalendar-day"></td>
            <tool-tip id="tooltip-1" for="contribution-day-component-6-0" class="sr-only">No contributions on January 3rd.</tool-tip>
            <tool-tip id="tooltip-2" for="contribution-day-component-0-1" class="sr-only">1,026 contributions on January 4th.</tool-tip>"#;
        assert_eq!(parse_page(html), Some((1234, vec![(d("2026-01-03"), 0, 0), (d("2026-01-04"), 1026, 4)])));
        assert_eq!(parse_page("<html>Sign in</html>"), None);
    }

    #[test]
    fn api() {
        let ok = r#"{"data":{"user":{"contributionsCollection":{"contributionCalendar":{"totalContributions":5,"weeks":[{"contributionDays":[
            {"date":"2026-01-03","contributionCount":0,"contributionLevel":"NONE"},{"date":"2026-01-04","contributionCount":5,"contributionLevel":"THIRD_QUARTILE"}]}]}}}}}"#;
        assert_eq!(parse_api(ok).unwrap(), Some((5, vec![(d("2026-01-03"), 0, 0), (d("2026-01-04"), 5, 3)])));
        assert_eq!(parse_api(r#"{"data":{"user":null},"errors":[{"type":"NOT_FOUND","message":"x"}]}"#).unwrap(), None);
        assert!(parse_api(r#"{"errors":[{"message":"rate limited"}]}"#).is_err());
    }

    #[test]
    fn day_rollover_and_streak() {
        let c = Cache { days: vec![(d("2026-01-01"), 0, 0), (d("2026-01-02"), 2, 1), (d("2026-01-03"), 4, 2), (d("2026-01-04"), 0, 0)], total: 6, ..Default::default() };
        let g = model(&c, "u", false, d("2026-01-03"));
        assert_eq!((g.today, g.streak, g.days.len()), (4, 2, 3));
        let g = model(&c, "u", false, d("2026-01-04"));
        assert_eq!((g.today, g.streak), (0, 2));
        let g = model(&c, "u", false, d("2026-01-06"));
        assert_eq!((g.today, g.streak, g.days.last().unwrap().0), (0, 0, d("2026-01-06")));
        assert!(!model(&Cache::default(), "u", false, d("2026-01-06")).ready);
    }

    /// TOPBAR_PAGE=file.html cargo test saved_page -- --ignored --nocapture
    #[test]
    #[ignore]
    fn saved_page() {
        let html = std::fs::read_to_string(std::env::var("TOPBAR_PAGE").unwrap()).unwrap();
        let (total, days) = parse_page(&html).unwrap();
        let sum: u32 = days.iter().map(|d| d.1).sum();
        println!("total {total}, sum {sum}, {} days {}..{}, streak {}", days.len(), days[0].0, days.last().unwrap().0, streak(&days));
        assert!(days.windows(2).all(|w| w[1].0 == w[0].0 + Days::new(1)));
        assert!(days.iter().all(|d| (d.1 == 0) == (d.2 == 0)));
    }

    #[test]
    #[ignore]
    fn public_page() {
        let t = std::time::Instant::now();
        let Ok(Fetched::New(c)) = fetch("torvalds", "", &Cache::default(), &mut None) else { panic!("no answer") };
        println!("{} days, total {}, {} ms", c.days.len(), c.total, t.elapsed().as_millis());
        assert!(c.days.len() > 360);
    }
}
