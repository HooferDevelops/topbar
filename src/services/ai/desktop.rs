//! Opt-in plan usage via Claude's own runtime. No user messages or access to credential files.
mod runtime;

use super::{AiCmd, CMD, Tool};
use chrono::{DateTime, Local};
use runtime::Runtime;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const REQUEST: &[u8] = br#"{"type":"control_request","request_id":"topbar-usage","request":{"subtype":"get_usage","skip_behaviors":true}}
"#;
const ARGS: &[&str] = &[
    "-p",
    "--safe-mode",
    "--no-session-persistence",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--tools",
    "",
    "--strict-mcp-config",
    "--setting-sources",
    "",
];
const INTERVAL: Duration = Duration::from_secs(300);
const BACKOFF: Duration = Duration::from_secs(900);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Desktop {
    #[default]
    Off,
    Checking,
    SigningIn,
    SignIn,
    WrongAccount,
    Missing,
    Failed,
    Updated(DateTime<Local>),
}

#[derive(Default, Debug, Clone, Deserialize, PartialEq)]
pub struct Report {
    five_hour: Option<Window>,
    seven_day: Option<Window>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
struct Window {
    utilization: f64,
    resets_at: Option<DateTime<Local>>,
}

impl Report {
    fn apply(&self, tool: &mut Tool) {
        if let Some(w) = &self.five_hour {
            tool.has_session = true;
            tool.estimated = false;
            tool.session = (w.utilization / 100.0) as f32;
            tool.session_resets = w.resets_at;
        }
        if let Some(w) = &self.seven_day {
            tool.week = Some((w.utilization / 100.0) as f32);
            tool.week_resets = w.resets_at;
        }
    }
}

fn parse(bytes: &[u8], now: DateTime<Local>) -> Result<Report, Desktop> {
    for line in bytes.split(|b| *b == b'\n') {
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else { continue };
        let r = &msg["response"];
        if msg["type"] != "control_response" || r["request_id"] != "topbar-usage" {
            continue;
        }
        if r["subtype"] != "success" {
            return Err(Desktop::Missing);
        }
        let response = &r["response"];
        if response["rate_limits_available"] != true {
            return Err(Desktop::Failed);
        }
        let window = |name: &str| {
            let w = Window::deserialize(&response["rate_limits"][name]).ok()?;
            ((0.0..=100.0).contains(&w.utilization) && w.resets_at.is_none_or(|r| r > now)).then_some(w)
        };
        let report = Report { five_hour: window("five_hour"), seven_day: window("seven_day") };
        return if report == Report::default() { Err(Desktop::Failed) } else { Ok(report) };
    }
    Err(Desktop::Failed)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    logged_in: bool,
    org_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    last_active_org_uuid: Option<String>,
}

fn check_account(auth: &[u8], desktop: Option<&[u8]>) -> Result<(), Desktop> {
    let account: Account = serde_json::from_slice(auth).map_err(|_| Desktop::Failed)?;
    if !account.logged_in {
        return Err(Desktop::SignIn);
    }
    if let Some(bytes) = desktop {
        let profile: Profile = serde_json::from_slice(bytes).map_err(|_| Desktop::Failed)?;
        if let Some(org) = profile.last_active_org_uuid.filter(|s| !s.is_empty())
            && Some(org) != account.org_id
        {
            return Err(Desktop::WrongAccount);
        }
    }
    Ok(())
}

fn query(login: bool) -> Result<Report, Desktop> {
    let folder = std::env::var_os("APPDATA").filter(|s| !s.is_empty()).map(|p| PathBuf::from(p).join("Claude"));
    let cli = Runtime::find(folder.as_deref()).ok_or(Desktop::Missing)?;
    if login && !cli.login() {
        return Err(Desktop::SignIn);
    }
    let auth = cli.read(&["auth", "status", "--json"], &[]).map_err(|_| Desktop::Failed)?;
    let profile = match folder.map(|p| std::fs::read(p.join("config.json"))) {
        Some(Ok(v)) => Some(v),
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => return Err(Desktop::Failed),
        _ => None,
    };
    check_account(&auth, profile.as_deref())?;
    parse(&cli.read(ARGS, REQUEST).map_err(|_| Desktop::Failed)?, Local::now())
}

#[derive(Default)]
pub(super) struct Poll {
    pub state: Desktop,
    report: Option<Report>,
    last: Option<Instant>,
    running: bool,
}

impl Poll {
    pub fn complete(&mut self, result: Result<Report, Desktop>) {
        self.running = false;
        if self.state == Desktop::Off {
            return;
        }
        self.last = Some(Instant::now());
        self.state = match result {
            Ok(data) => {
                self.report = Some(data);
                Desktop::Updated(Local::now())
            }
            Err(e) => {
                self.report = None;
                e
            }
        };
    }

    pub fn apply(&self, tool: &mut Tool) {
        if let Some(report) = &self.report {
            report.apply(tool);
        }
    }

    fn delay(&self, opened: bool) -> Duration {
        let interval = match self.state {
            Desktop::Updated(_) if opened => Duration::from_secs(60),
            Desktop::SignIn | Desktop::WrongAccount if opened => Duration::from_secs(60),
            Desktop::Updated(_) => INTERVAL,
            _ => BACKOFF,
        };
        self.last.map_or(Duration::ZERO, |last| interval.saturating_sub(last.elapsed()))
    }

    pub fn tick(&mut self, enabled: bool, opened: bool, login: bool, retry: bool) -> Duration {
        if !enabled {
            *self = Self { running: self.running, ..Self::default() };
            return Duration::MAX;
        }
        if self.running {
            return Duration::MAX;
        }
        let login = login && matches!(self.state, Desktop::SignIn | Desktop::WrongAccount);
        if !login && !retry && !self.delay(opened).is_zero() {
            return self.delay(false);
        }
        self.running = true;
        if login {
            self.state = Desktop::SigningIn;
        } else if self.report.is_none() {
            self.state = Desktop::Checking;
        }
        let run = move || CMD.send(AiCmd::DesktopResult(query(login)));
        if std::thread::Builder::new().name("claude-usage".into()).spawn(run).is_err() {
            self.complete(Err(Desktop::Failed));
            return BACKOFF;
        }
        Duration::MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn report(windows: &str) -> Result<Report, Desktop> {
        let response = format!(
            r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"topbar-usage","response":{{"rate_limits_available":true,"rate_limits":{windows}}}}}}}"#
        );
        let lines = format!("noise\n{{\"type\":\"system\"}}\r\n{response}\n");
        parse(lines.as_bytes(), Local.timestamp_opt(1798239000, 0).unwrap())
    }

    #[test]
    fn desktop_only_profile_gets_both_windows() {
        let r = report(
            r#"{"five_hour":{"utilization":0,"resets_at":"2026-12-25T19:00:00-05:00"},"seven_day":{"utilization":1,"utilization_precise":0.4,"resets_at":"2026-12-31T13:00:00Z"}}"#,
        )
        .unwrap();
        let mut t = Tool::default();
        r.apply(&mut t);
        assert_eq!((t.has_session, t.session, t.week, t.main()), (true, 0.0, Some(0.01), Some(0.01)));
        assert_eq!(t.session_resets.unwrap().timestamp(), 1798243200);
        assert_eq!(t.week_resets.unwrap().timestamp(), 1798722000);
        assert!(!t.estimated);
    }

    #[test]
    fn valid_partial_only_and_no_fabricated_resets() {
        let r = report(r#"{"five_hour":{"utilization":0,"resets_at":null},"seven_day":{"utilization":-3}}"#).unwrap();
        assert_eq!(r.five_hour.unwrap().resets_at, None);
        assert!(r.seven_day.is_none());
        assert!(report(r#"{"five_hour":{"utilization":101},"seven_day":{"utilization":42,"resets_at":"2026-12-25T18:00:00+03:00"}}"#).is_err());
        assert!(report(r#"{"seven_day_sonnet":{"utilization":72}}"#).is_err());
        assert!(parse(br#"{"type":"control_response","response":{"request_id":"other","subtype":"success"}}"#, Local::now()).is_err());
    }

    #[test]
    fn cannot_mix_accounts() {
        let desktop = Some(br#"{"lastActiveOrgUuid":"one"}"#.as_slice());
        assert_eq!(check_account(br#"{"loggedIn":false}"#, desktop), Err(Desktop::SignIn));
        assert_eq!(check_account(br#"{"loggedIn":true,"orgId":"two"}"#, desktop), Err(Desktop::WrongAccount));
        assert_eq!(check_account(br#"{"loggedIn":true}"#, desktop), Err(Desktop::WrongAccount));
        assert_eq!(check_account(br#"{"loggedIn":true,"orgId":"one"}"#, desktop), Ok(()));
        assert_eq!(check_account(br#"{"loggedIn":true}"#, None), Ok(()));
    }

    #[test]
    fn refresh_throttling_and_disconnect() {
        let mut poll = Poll { state: Desktop::Checking, running: true, ..Poll::default() };
        let r = report(r#"{"seven_day":{"utilization":55}}"#);
        poll.complete(r.clone());
        assert!(poll.delay(true) > Duration::ZERO);
        poll.last = Some(Instant::now() - Duration::from_secs(61));
        assert_eq!(poll.delay(true), Duration::ZERO);
        assert!(poll.delay(false) > Duration::ZERO);
        poll.last = Some(Instant::now() - INTERVAL);
        assert_eq!(poll.delay(false), Duration::ZERO);
        poll.complete(Err(Desktop::SignIn));
        assert!(poll.report.is_none() && poll.delay(false) > INTERVAL);
        poll.running = true;
        poll.tick(false, true, false, false);
        poll.complete(r);
        assert!(poll.report.is_none() && poll.state == Desktop::Off);
    }

    #[test]
    #[ignore = "uses the signed local Claude runtime to check plan limits"]
    fn live() {
        let rx = CMD.open();
        let mut poll = Poll::default();
        for _ in 0..2 {
            poll.tick(true, false, false, false);
            let AiCmd::DesktopResult(result) = rx.recv_timeout(Duration::from_secs(45)).unwrap() else { panic!("unexpected command") };
            let report = result.expect("Claude usage unavailable");
            println!("Desktop session {:?}, week {:?}", report.five_hour, report.seven_day);
            poll.complete(Ok(report));
            let mut t = Tool::default();
            poll.apply(&mut t);
            assert!(t.main().is_some());
            assert!(matches!(poll.state, Desktop::Updated(_)));
            // Advance the scheduler without keeping a live test running for five minutes.
            poll.last = Some(Instant::now() - INTERVAL);
        }
    }
}
