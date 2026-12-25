//! Local AI usage logs and optional Claude plan sync.
//!
//! Read usage, limits, model/plan names, timestamps and message ids from session logs.
mod connection;
mod desktop;
pub use connection::Connection;
pub use desktop::Desktop;

use crate::bus::Chan;
use crate::config;
use chrono::{DateTime, Local, TimeZone, Utc};
use regex::bytes::Regex;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ai {
    pub tools: Vec<Tool>,
    pub connection: Connection,
    pub desktop: Desktop,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tool {
    pub id: ToolId,
    /// Last Claude model family or reported Codex plan.
    pub tag: Option<&'static str>,
    /// Current short window, 0..1. Meaningless unless `has_session`.
    pub session: f32,
    pub session_minutes: Option<i64>,
    pub session_resets: Option<DateTime<Local>>,
    pub week: Option<f32>,
    pub week_resets: Option<DateTime<Local>>,
    pub tokens_today: u64,
    /// Only the short window can be estimated from a local budget.
    pub estimated: bool,
    /// False when the plan has no 5-hour limit, or its fill level is unknown.
    pub has_session: bool,
    /// Tokens in the current 5-hour window.
    pub session_tokens: u64,
    /// The long window is a month instead of a week.
    pub monthly: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToolId {
    #[default]
    Claude,
    Codex,
}

impl Tool {
    /// The same figures at `now`: windows that have reset since are empty.
    pub fn at(&self, now: DateTime<Local>) -> Tool {
        let mut t = self.clone();
        if t.session_resets.is_some_and(|r| now >= r) {
            (t.session, t.session_tokens, t.session_resets) = (0.0, 0, None);
        }
        if t.week_resets.is_some_and(|r| now >= r) {
            (t.week, t.week_resets) = (t.week.map(|_| 0.0), None);
        }
        t
    }
    /// The pill, outer ring and remaining percentage all use the same window.
    pub fn main(&self) -> Option<f32> {
        self.week.or(self.has_session.then_some(self.session))
    }
    pub fn main_estimated(&self) -> bool {
        self.week.is_none() && self.estimated
    }
}

impl Ai {
    /// Tools to show with these settings.
    pub fn shown(&self, c: &config::AiCfg, now: DateTime<Local>) -> Vec<Tool> {
        self.tools.iter().filter(|t| if t.id == ToolId::Claude { c.claude } else { c.codex }).map(|t| t.at(now)).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AiCmd {
    /// Settings or the exact limits changed.
    Refresh,
    /// None checks the current status line. Some changes it after confirmation.
    StatusLine(Option<Connection>),
    DesktopLogin,
    DesktopRetry,
    DesktopResult(Result<desktop::Report, Desktop>),
    Changed(PathBuf),
    /// Change events were lost, or a log folder appeared.
    Rescan,
}

pub static CMD: Chan<AiCmd> = Chan::new();

const LIMITS: &str = "claude-limits.json";
/// Enough for "today" on the longest day of the year.
const KEEP_MIN: i64 = 26 * 60;
pub const WINDOW_MIN: i64 = 5 * 60;

pub fn start() {
    super::spawn("ai", run);
}

fn run() {
    let rx = CMD.open();
    config::on_change(|| CMD.send(AiCmd::Refresh));
    watch(config::dir(), false, |p| (p.file_name()? == LIMITS).then_some(AiCmd::Refresh));
    let mut logs = [Log::new(ToolId::Claude), Log::new(ToolId::Codex)];
    let mut posted = Ai::default();
    let mut connection = Connection::Unknown;
    let mut desktop = desktop::Poll::default();
    let (mut opened, mut login, mut retry) = (false, false, false);
    let mut rescan = true;
    let mut changed: HashSet<PathBuf> = HashSet::new();
    loop {
        let cfg = config::get().ai.clone();
        let sync = cfg.claude && cfg.claude_desktop;
        let next_sync = desktop.tick(sync, opened, login, retry);
        (opened, login, retry) = (false, false, false);
        let wanted = |t: ToolId| if t == ToolId::Claude { cfg.claude } else { cfg.codex };
        for l in logs.iter_mut().filter(|l| wanted(l.id)) {
            if rescan || !l.ready {
                l.scan();
            }
            for p in &changed {
                if p.starts_with(&l.root) {
                    l.read(p);
                }
            }
            l.poll();
        }
        (rescan, changed) = (false, HashSet::new());

        let now = Local::now();
        let exact = if sync { Limits::default() } else { config::load_json::<Limits>(LIMITS) };
        let reported = sync || exact.five_hour.iter().chain(&exact.seven_day).any(|l| l.resets_at > now.timestamp());
        let tools = logs.iter_mut().filter(|l| wanted(l.id) && (l.installed || (l.id == ToolId::Claude && reported)));
        let tools = tools
            .map(|l| {
                let mut t = l.tool(now, &exact, cfg.claude_budget);
                if l.id == ToolId::Claude {
                    desktop.apply(&mut t);
                }
                t
            })
            .collect();
        let ai = Ai { tools, connection, desktop: desktop.state };
        if ai != posted {
            posted = ai.clone();
            crate::bus::post(move |s| s.ai = ai);
        }

        // Writers may hold a log open without its folder entry changing, so busy logs are polled.
        let busy = logs.iter().any(|l| wanted(l.id) && !l.busy.is_empty());
        let midnight = (now.date_naive() + chrono::Days::new(1)).and_hms_opt(0, 0, 1).and_then(|t| t.and_local_timezone(Local).earliest());
        let day = midnight.and_then(|m| (m - now).to_std().ok()).unwrap_or(Duration::MAX);
        let mut next = rx.recv_timeout(Duration::from_secs(if busy { 60 } else { 900 }).min(day).min(next_sync)).ok();
        if matches!(next, Some(AiCmd::Changed(_))) {
            std::thread::sleep(Duration::from_secs(3));
        }
        while let Some(c) = next {
            match c {
                AiCmd::Changed(p) => drop(changed.insert(p)),
                AiCmd::Rescan => rescan = true,
                AiCmd::StatusLine(change) => {
                    opened = true;
                    connection = connection::update(change);
                }
                AiCmd::DesktopLogin => login = true,
                AiCmd::DesktopRetry => retry = true,
                AiCmd::DesktopResult(result) => {
                    let before = desktop.state;
                    desktop.complete(result);
                    if std::mem::discriminant(&before) != std::mem::discriminant(&desktop.state) {
                        match desktop.state {
                            Desktop::Off => {}
                            Desktop::Updated(_) => crate::log!("Claude Desktop: synced"),
                            status => crate::log!("Claude Desktop: {status:?}"),
                        }
                    }
                }
                AiCmd::Refresh => {}
            }
            next = rx.try_recv().ok();
        }
    }
}

/// Everything read so far from one tool's logs.
struct Log {
    id: ToolId,
    root: PathBuf,
    /// Lines without this are skipped undecoded.
    marker: Regex,
    ready: bool,
    /// Set while change events arrive.
    watched: Arc<AtomicBool>,
    installed: bool,
    files: HashMap<PathBuf, Pos>,
    /// Logs that grew lately.
    busy: HashMap<PathBuf, Instant>,
    /// Tokens by minute since the epoch.
    minutes: BTreeMap<i64, u64>,
    /// Claude repeats a message's usage on every line of it: id -> (minute, tokens).
    messages: HashMap<u64, (i64, u64)>,
    model: Option<(DateTime<Utc>, &'static str)>,
    /// Codex's latest report.
    limits: Option<(DateTime<Utc>, CodexLimits)>,
}

#[derive(Clone, Copy, Default)]
struct Pos {
    at: u64,
    /// Codex: running total of the session.
    total: Option<u64>,
}

#[derive(Deserialize)]
struct ClaudeLine<'a> {
    #[serde(rename = "type")]
    kind: Cow<'a, str>,
    timestamp: Option<DateTime<Utc>>,
    #[serde(rename = "requestId", borrow)]
    request: Option<Cow<'a, str>>,
    #[serde(borrow)]
    message: Option<ClaudeMessage<'a>>,
}
#[derive(Deserialize)]
struct ClaudeMessage<'a> {
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    usage: Option<ClaudeUsage>,
}
/// Cache reads are left out everywhere: they cost next to nothing and would drown the rest.
#[derive(Default, Deserialize)]
#[serde(default)]
struct ClaudeUsage {
    input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct CodexLine {
    timestamp: Option<DateTime<Utc>>,
    payload: Option<CodexEvent>,
}
#[derive(Deserialize)]
struct CodexEvent {
    #[serde(rename = "type")]
    kind: Option<String>,
    info: Option<CodexInfo>,
    rate_limits: Option<CodexLimits>,
}
#[derive(Deserialize)]
struct CodexInfo {
    total_token_usage: Option<CodexUsage>,
    last_token_usage: Option<CodexUsage>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct CodexUsage {
    input_tokens: u64,
    cached_input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CodexLimits {
    limit_id: Option<String>,
    plan_type: Option<String>,
    primary: Option<CodexWindow>,
    secondary: Option<CodexWindow>,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CodexWindow {
    used_percent: Option<f64>,
    window_minutes: Option<i64>,
    resets_at: Option<i64>,
    /// Older versions: relative to the event.
    resets_in_seconds: Option<i64>,
}

fn home(var: &str, name: &str) -> PathBuf {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(name))
}

impl Log {
    fn new(id: ToolId) -> Log {
        let (root, marker) = match id {
            ToolId::Claude => (home("CLAUDE_CONFIG_DIR", ".claude").join("projects"), r#""output_tokens""#),
            ToolId::Codex => (home("CODEX_HOME", ".codex").join("sessions"), r#""token_count""#),
        };
        Log::at(id, root, marker)
    }
    fn at(id: ToolId, root: PathBuf, marker: &str) -> Log {
        Log {
            id,
            root,
            marker: Regex::new(marker).unwrap(),
            ready: false,
            watched: Default::default(),
            installed: false,
            files: HashMap::new(),
            busy: HashMap::new(),
            minutes: BTreeMap::new(),
            messages: HashMap::new(),
            model: None,
            limits: None,
        }
    }

    /// Finds logs written since yesterday and catches up on them.
    fn scan(&mut self) {
        if !self.root.is_dir() {
            (self.ready, self.installed) = (false, false);
            return;
        }
        if !self.watched.load(Ordering::Acquire) {
            self.watched = watch(self.root.clone(), true, |p| p.extension().is_some_and(|e| e == "jsonl").then(|| AiCmd::Changed(p.to_path_buf())));
        }
        let mut found = vec![];
        walk(&self.root, 0, &mut found);
        self.installed = !found.is_empty();
        self.ready = true;
        found.sort_by(|a, b| b.1.cmp(&a.1));
        let from = std::time::SystemTime::now() - Duration::from_secs(KEEP_MIN as u64 * 60);
        for (p, _) in found.iter().take_while(|f| f.1 >= from) {
            self.read(p);
        }
        if self.id == ToolId::Codex && self.limits.is_none() {
            for (p, _) in found.iter().take(12) {
                self.limits = last_limits(p, &self.marker);
                if self.limits.is_some() {
                    break;
                }
            }
        }
    }

    /// Reads what was appended to a log since last time.
    fn read(&mut self, path: &Path) {
        let from = Utc::now() - chrono::Duration::minutes(KEEP_MIN);
        let mut pos = match self.files.get(path) {
            Some(p) => *p,
            None => Pos { at: start_at(path, from), total: None },
        };
        let before = pos.at;
        let id = self.id;
        let marker = self.marker.clone();
        let mut at = pos.at;
        let r = read_new(path, &mut at, &marker, |line| match id {
            ToolId::Claude => self.claude_line(line),
            ToolId::Codex => self.codex_line(line, &mut pos.total),
        });
        if r.is_err() {
            self.files.remove(path);
            self.busy.remove(path);
            return;
        }
        pos.at = at;
        self.installed = true;
        self.files.insert(path.to_path_buf(), pos);
        if at != before {
            self.busy.insert(path.to_path_buf(), Instant::now());
        }
    }

    fn poll(&mut self) {
        self.busy.retain(|_, t| t.elapsed() < Duration::from_secs(1200));
        for p in self.busy.keys().cloned().collect::<Vec<_>>() {
            self.read(&p);
        }
    }

    fn claude_line(&mut self, line: &[u8]) {
        let Ok(l) = serde_json::from_slice::<ClaudeLine>(line) else { return };
        let (Some(at), Some(m)) = (l.timestamp, l.message) else { return };
        let Some(u) = m.usage.filter(|_| l.kind == "assistant") else { return };
        let n = u.input_tokens.unwrap_or(0) + u.cache_creation_input_tokens.unwrap_or(0) + u.output_tokens.unwrap_or(0);
        let min = at.timestamp().div_euclid(60);
        if n == 0 || min < oldest() {
            return;
        }
        if self.model.is_none_or(|(prev, _)| at >= prev)
            && let Some(model) = m.model.as_deref().and_then(|id| {
                id.split('-').find_map(|part| match part {
                    "opus" => Some("Opus"),
                    "sonnet" => Some("Sonnet"),
                    "haiku" => Some("Haiku"),
                    _ => None,
                })
            })
        {
            self.model = Some((at, model));
        }
        let mut h = DefaultHasher::new();
        match m.id {
            Some(id) => (id, l.request).hash(&mut h),
            None => (min, n).hash(&mut h),
        }
        // Later lines of a message carry the larger count; resumed sessions repeat old ones.
        let e = self.messages.entry(h.finish()).or_insert((min, 0));
        if n > e.1 {
            *self.minutes.entry(e.0).or_default() += n - e.1;
            e.1 = n;
        }
    }

    fn codex_line(&mut self, line: &[u8], total: &mut Option<u64>) {
        let Ok(l) = serde_json::from_slice::<CodexLine>(line) else { return };
        let (Some(at), Some(e)) = (l.timestamp, l.payload) else { return };
        if e.kind.as_deref() != Some("token_count") {
            return;
        }
        if let Some(CodexInfo { total_token_usage: Some(sum), last_token_usage: Some(last) }) = e.info {
            let min = at.timestamp().div_euclid(60);
            // The event repeats without new usage when only the limits changed.
            if *total != Some(sum.total_tokens) && min >= oldest() {
                *self.minutes.entry(min).or_default() += last.input_tokens.saturating_sub(last.cached_input_tokens) + last.output_tokens;
            }
            *total = Some(sum.total_tokens);
        }
        if let Some(r) = e.rate_limits.filter(CodexLimits::usable)
            && self.limits.as_ref().is_none_or(|o| at >= o.0)
        {
            self.limits = Some((at, r));
        }
    }

    fn tool(&mut self, now: DateTime<Local>, exact: &Limits, budget: u64) -> Tool {
        let old = oldest();
        self.minutes = self.minutes.split_off(&old);
        self.messages.retain(|_, m| m.0 >= old);
        let midnight = now.date_naive().and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(Local).earliest()).unwrap_or(now);
        let since = |t: i64| self.minutes.range(t.div_euclid(60)..).map(|m| m.1).sum::<u64>();
        let base = Tool { id: self.id, tokens_today: since(midnight.timestamp()), ..Default::default() };
        match self.id {
            ToolId::Claude => claude_tool(Tool { tag: self.model.map(|(_, name)| name), ..base }, &self.minutes, now, exact, budget),
            ToolId::Codex => match &self.limits {
                Some((at, l)) => codex_tool(Tool { session_tokens: since(now.timestamp() - WINDOW_MIN * 60), ..base }, *at, l).at(now),
                None => Tool { session_tokens: since(now.timestamp() - WINDOW_MIN * 60), ..base },
            },
        }
    }
}

fn oldest() -> i64 {
    Utc::now().timestamp().div_euclid(60) - KEEP_MIN
}
fn local(secs: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(secs, 0).single()
}

impl CodexLimits {
    /// Some models report a separate allowance under another id.
    fn usable(&self) -> bool {
        self.limit_id.as_deref().is_none_or(|i| i == "codex") && self.primary.iter().chain(&self.secondary).any(|w| w.used_percent.is_some())
    }
}

fn codex_tool(mut t: Tool, at: DateTime<Utc>, l: &CodexLimits) -> Tool {
    t.tag = l.plan_type.as_deref().and_then(|plan| ["Free", "Go", "Plus", "Pro", "Team", "Business", "Enterprise", "Edu"].into_iter().find(|name| name.eq_ignore_ascii_case(plan)));
    for (i, w) in [&l.primary, &l.secondary].into_iter().enumerate().filter_map(|(i, w)| Some((i, w.as_ref()?))) {
        let Some(pct) = w.used_percent else { continue };
        let used = (pct / 100.0).clamp(0.0, 1.0) as f32;
        let resets = w.resets_at.or_else(|| at.timestamp().checked_add(w.resets_in_seconds?)).and_then(local);
        let minutes = w.window_minutes.filter(|m| *m > 0).unwrap_or(if i == 0 { WINDOW_MIN } else { 7 * 1440 });
        if minutes <= 1440 {
            t.session_minutes = Some(minutes);
            (t.session, t.session_resets, t.has_session) = (used, resets, true);
        } else {
            (t.week, t.week_resets, t.monthly) = (Some(used), resets, minutes > 14 * 1440);
        }
    }
    t
}

fn claude_tool(mut t: Tool, minutes: &BTreeMap<i64, u64>, now: DateTime<Local>, exact: &Limits, budget: u64) -> Tool {
    let secs = now.timestamp();
    // Once a reported window is over it is known to be empty only while nothing was used since.
    let idle_since = |r: i64| r.div_euclid(60) >= oldest_of(now) && minutes.range(r.div_euclid(60)..).next().is_none();
    let window = session_window(minutes, secs.div_euclid(60), exact.five_hour.as_ref().map(|l| l.resets_at));
    t.session_tokens = window.map_or(0, |w| w.1);
    match &exact.five_hour {
        Some(l) if secs < l.resets_at => (t.session, t.session_resets, t.has_session) = (l.share(), local(l.resets_at), true),
        Some(l) if idle_since(l.resets_at) => t.has_session = true,
        _ => {
            t.session_resets = window.and_then(|w| local(w.0));
            if budget > 0 {
                (t.session, t.has_session, t.estimated) = ((t.session_tokens as f64 / budget as f64).min(1.0) as f32, true, true);
            }
        }
    }
    match &exact.seven_day {
        Some(l) if secs < l.resets_at => (t.week, t.week_resets) = (Some(l.share()), local(l.resets_at)),
        Some(l) if idle_since(l.resets_at) => t.week = Some(0.0),
        _ => {}
    }
    t
}
fn oldest_of(now: DateTime<Local>) -> i64 {
    now.timestamp().div_euclid(60) - KEEP_MIN
}

/// End (epoch seconds) and tokens of the 5-hour window running at minute `now`. A window opens at
/// the full hour of the first message after the previous one ended; `known` is a reported end.
fn session_window(minutes: &BTreeMap<i64, u64>, now: i64, known: Option<i64>) -> Option<(i64, u64)> {
    let known = known.map(|k| k.div_euclid(60)).filter(|k| *k <= now + WINDOW_MIN);
    let mut cur: Option<(i64, u64)> = known.map(|k| (k - WINDOW_MIN, 0));
    for (&m, &n) in minutes.range(known.map_or(i64::MIN, |k| k - WINDOW_MIN)..=now) {
        match &mut cur {
            Some((start, sum)) if m < *start + WINDOW_MIN => *sum += n,
            _ => {
                let end = cur.map_or(i64::MIN, |c| c.0 + WINDOW_MIN);
                cur = Some(((m - m.rem_euclid(60)).max(end), n));
            }
        }
    }
    cur.filter(|c| now < c.0 + WINDOW_MIN).map(|c| ((c.0 + WINDOW_MIN) * 60, c.1))
}

/// (path, last write), without following links.
fn walk(dir: &Path, depth: u32, out: &mut Vec<(PathBuf, std::time::SystemTime)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < 8 {
            walk(&e.path(), depth + 1, out);
        } else if t.is_file()
            && e.path().extension().is_some_and(|x| x == "jsonl")
            && let Ok(m) = e.metadata().and_then(|m| m.modified())
        {
            out.push((e.path(), m));
        }
    }
}

const CHUNK: usize = 1 << 20;
const MAX_LINE: usize = 64 << 20;

/// Passes each complete line after `pos` that contains `marker` to `f` and moves `pos` past it.
fn read_new(path: &Path, pos: &mut u64, marker: &Regex, mut f: impl FnMut(&[u8])) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len < *pos {
        *pos = 0;
    }
    if len == *pos {
        return Ok(());
    }
    file.seek(SeekFrom::Start(*pos))?;
    let mut buf = vec![];
    loop {
        let old = buf.len();
        buf.resize(old + CHUNK, 0);
        let n = file.read(&mut buf[old..])?;
        buf.truncate(old + n);
        if n == 0 {
            return Ok(());
        }
        let Some(end) = buf[old..].iter().rposition(|b| *b == b'\n').map(|i| old + i + 1) else {
            if buf.len() > MAX_LINE {
                *pos += buf.len() as u64;
                buf.clear();
            }
            continue;
        };
        let mut i = 0;
        while let Some(m) = marker.find_at(&buf[..end], i) {
            let a = buf[i..m.start()].iter().rposition(|b| *b == b'\n').map_or(i, |k| i + k + 1);
            let b = buf[m.end()..end].iter().position(|b| *b == b'\n').map_or(end, |k| m.end() + k);
            f(&buf[a..b]);
            i = (b + 1).min(end);
        }
        *pos += end as u64;
        buf.drain(..end);
    }
}

/// Offset in a log before which everything is older than `from`, found by bisecting timestamps.
fn start_at(path: &Path, from: DateTime<Utc>) -> u64 {
    let Ok(mut f) = File::open(path) else { return 0 };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return 0 };
    let stamp = Regex::new(r#""timestamp":"(\d{4}-\d\d-\d\dT[\d:.]+Z)""#).unwrap();
    let (mut lo, mut hi) = (0, len);
    while hi - lo > 2 * CHUNK as u64 {
        let mid = lo + (hi - lo) / 2;
        let before = first_stamp(&mut f, mid, hi, &stamp).is_some_and(|t| t < from);
        if before { lo = mid } else { hi = mid }
    }
    lo
}
fn first_stamp(f: &mut File, at: u64, end: u64, stamp: &Regex) -> Option<DateTime<Utc>> {
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = vec![];
    let mut size = 64 << 10;
    while at + (buf.len() as u64) < end && buf.len() < 8 << 20 {
        f.by_ref().take(size).read_to_end(&mut buf).ok().filter(|n| *n > 0)?;
        if let Some(c) = stamp.captures(&buf) {
            return std::str::from_utf8(&c[1]).ok()?.parse().ok();
        }
        size *= 4;
    }
    None
}

/// The newest limits in a log too old to be read in full.
fn last_limits(path: &Path, marker: &Regex) -> Option<(DateTime<Utc>, CodexLimits)> {
    let len = std::fs::metadata(path).ok()?.len();
    for tail in [256 << 10, 8 << 20] {
        let mut best = None;
        let mut pos = len.saturating_sub(tail);
        let _ = read_new(path, &mut pos, marker, |line| {
            if let Ok(CodexLine { timestamp: Some(at), payload: Some(CodexEvent { rate_limits: Some(r), .. }) }) = serde_json::from_slice(line)
                && r.usable()
            {
                best = Some((at, r));
            }
        });
        if best.is_some() || tail >= len {
            return best;
        }
    }
    None
}

/// Sends `f(path)` to the service for every change below `dir`, until `dir` goes away. The result
/// is set for as long as that works.
fn watch(dir: PathBuf, deep: bool, f: impl Fn(&Path) -> Option<AiCmd> + Send + 'static) -> Arc<AtomicBool> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::*;
    use windows::core::HSTRING;
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let Ok(h) = (unsafe { CreateFileW(&HSTRING::from(dir.as_path()), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) }) else {
        return Default::default();
    };
    let h = h.0 as isize;
    let alive = Arc::new(AtomicBool::new(true));
    let flag = alive.clone();
    let t = std::thread::Builder::new().name("ai-watch".into()).stack_size(128 << 10).spawn(move || {
        let h = HANDLE(h as _);
        let mut buf = vec![0u32; 8 << 10];
        loop {
            let mut n = 0u32;
            let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
            let r = unsafe { ReadDirectoryChangesW(h, buf.as_mut_ptr() as _, (buf.len() * 4) as u32, deep, what, Some(&mut n), None, None) };
            if r.is_err() {
                break;
            }
            if n == 0 {
                CMD.send(AiCmd::Rescan);
                continue;
            }
            let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, (n as usize).min(buf.len() * 4)) };
            let mut sent = HashSet::new();
            for name in changes(bytes) {
                if sent.insert(name.clone())
                    && let Some(c) = f(&dir.join(name))
                {
                    CMD.send(c);
                }
            }
        }
        unsafe {
            let _ = CloseHandle(h);
        }
        std::thread::sleep(Duration::from_secs(60));
        flag.store(false, Ordering::Release);
        CMD.send(AiCmd::Rescan);
    });
    alive.store(t.is_ok(), Ordering::Release);
    alive
}
/// Names in a FILE_NOTIFY_INFORMATION chain.
fn changes(b: &[u8]) -> Vec<String> {
    let int = |i: usize| b.get(i..i + 4).map(|x| u32::from_ne_bytes([x[0], x[1], x[2], x[3]]) as usize);
    let (mut out, mut at) = (vec![], 0);
    while let (Some(next), Some(len)) = (int(at), int(at + 8)) {
        let Some(name) = b.get(at + 12..at + 12 + len) else { break };
        out.push(String::from_utf16_lossy(&name.chunks_exact(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).collect::<Vec<_>>()));
        if next == 0 {
            break;
        }
        at += next;
    }
    out
}

/// Exact figures handed to `statusline` by Claude Code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Limits {
    five_hour: Option<Limit>,
    seven_day: Option<Limit>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Limit {
    used_percentage: f64,
    /// Epoch seconds.
    resets_at: i64,
}

impl Limit {
    fn share(&self) -> f32 {
        (self.used_percentage / 100.0).clamp(0.0, 1.0) as f32
    }
    /// Several sessions report on their own schedule, so an idle one may repeat an old figure:
    /// a later window wins, and within a window usage only grows.
    fn merge(old: Option<Limit>, new: Option<Limit>) -> Option<Limit> {
        let (Some(o), Some(n)) = (&old, &new) else { return new.or(old) };
        let same = (o.resets_at - n.resets_at).abs() < 600;
        if (same && n.used_percentage >= o.used_percentage) || (!same && n.resets_at > o.resets_at) { new } else { old }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Status {
    model: Option<StatusModel>,
    context_window: Option<StatusContext>,
    rate_limits: Option<StatusLimits>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct StatusModel {
    display_name: Option<String>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct StatusContext {
    used_percentage: Option<f64>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct StatusLimits {
    five_hour: Option<StatusLimit>,
    seven_day: Option<StatusLimit>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct StatusLimit {
    used_percentage: Option<f64>,
    resets_at: Option<f64>,
}

impl StatusLimit {
    fn take(l: Option<StatusLimit>) -> Option<Limit> {
        let l = l?;
        Some(Limit { used_percentage: l.used_percentage?, resets_at: l.resets_at? as i64 })
    }
}

/// `topbar --claude-status`: Claude Code can run this as its status line; it receives the session
/// JSON on stdin, from which the exact limits are saved for the running bar.
pub fn statusline() -> anyhow::Result<()> {
    println!("{}", report(std::io::stdin()));
    Ok(())
}
fn report(input: impl Read) -> String {
    let mut b = vec![];
    let _ = input.take(16 << 20).read_to_end(&mut b);
    let (line, limits) = status(&b, config::load_json(LIMITS));
    if let Some(l) = limits {
        // Sessions may run this at the same time, hence not the shared temporary file.
        let to = config::dir().join(LIMITS);
        let tmp = to.with_extension(format!("{}.tmp", std::process::id()));
        if serde_json::to_vec(&l).is_ok_and(|b| std::fs::write(&tmp, b).is_ok()) && std::fs::rename(&tmp, &to).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    line
}
/// The line to print, and the limits to save if they changed.
fn status(json: &[u8], old: Limits) -> (String, Option<Limits>) {
    let s: Status = serde_json::from_slice(json).unwrap_or_default();
    let r = s.rate_limits.unwrap_or_default();
    let (five, week) = (StatusLimit::take(r.five_hour), StatusLimit::take(r.seven_day));
    let mut parts = vec![];
    parts.extend(s.model.and_then(|m| m.display_name));
    parts.extend(s.context_window.and_then(|c| c.used_percentage).map(|p| format!("ctx {p:.0}%")));
    parts.extend(five.as_ref().map(|l| format!("5h {:.0}%", l.used_percentage)));
    parts.extend(week.as_ref().map(|l| format!("7d {:.0}%", l.used_percentage)));
    let new = Limits { five_hour: Limit::merge(old.five_hour.clone(), five), seven_day: Limit::merge(old.seven_day.clone(), week) };
    (parts.join(" \u{B7} "), (new != old).then_some(new))
}

/// "4.8M", "820K", "640".
pub fn short(n: u64) -> String {
    let f = |v: f64, u: &str| if v < 9.95 { format!("{v:.1}{u}") } else { format!("{v:.0}{u}") };
    match n {
        0..1000 => n.to_string(),
        1000..999_500 => f(n as f64 / 1e3, "K"),
        999_500..999_500_000 => f(n as f64 / 1e6, "M"),
        _ => f(n as f64 / 1e9, "B"),
    }
}

pub fn demo() -> Ai {
    let t = |d, h, m| Local.with_ymd_and_hms(2026, 12, d, h, m, 0).single();
    Ai {
        connection: Connection::Managed { restore: true, revision: 0 },
        desktop: Desktop::Off,
        tools: vec![
            Tool {
                id: ToolId::Claude,
                tag: Some("Opus"),
                session: 0.34,
                session_resets: t(1, 14, 25),
                week: Some(0.58),
                week_resets: t(3, 17, 13),
                tokens_today: 4_820_000,
                has_session: true,
                session_tokens: 2_310_000,
                ..Default::default()
            },
            Tool {
                id: ToolId::Codex,
                tag: Some("Plus"),
                session: 0.46,
                session_resets: t(1, 15, 36),
                week: Some(0.61),
                week_resets: t(3, 17, 13),
                tokens_today: 1_310_000,
                has_session: true,
                session_tokens: 940_000,
                ..Default::default()
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) struct Dir(pub(super) PathBuf);
    impl Dir {
        pub(super) fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("topbar-test-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn stamp(min_ago: i64) -> String {
        (Utc::now() - chrono::Duration::minutes(min_ago)).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
    }
    fn claude(min_ago: i64, id: &str, out: u64) -> String {
        format!(
            r#"{{"message":{{"model":"m","id":"{id}","content":[{{"text":"quote \"output_tokens\" here"}}],"usage":{{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":90000,"output_tokens":{out},"iterations":[{{"output_tokens":{out}}}]}}}},"requestId":"r","type":"assistant","timestamp":"{}"}}"#,
            stamp(min_ago)
        ) + "\n"
    }
    fn codex(min_ago: i64, total: u64, limits: &str) -> String {
        format!(
            r#"{{"timestamp":"{}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{total}}},"last_token_usage":{{"input_tokens":1000,"cached_input_tokens":900,"output_tokens":50,"total_tokens":1050}}}},"rate_limits":{limits}}}}}"#,
            stamp(min_ago)
        ) + "\n"
    }

    #[test]
    fn claude_messages_count_once() {
        let d = Dir::new("claude");
        let p = d.0.join("a.jsonl");
        let mut l = Log::new(ToolId::Claude);
        l.root = d.0.clone();
        let half = claude(5, "m2", 30);
        std::fs::write(&p, claude(10, "m1", 10) + &claude(10, "m1", 40) + "{\"type\":\"user\"}\n" + &half[..50]).unwrap();
        l.read(&p);
        assert_eq!(l.minutes.values().sum::<u64>(), 142);
        // The unfinished line is picked up once complete; another file repeating m1 adds nothing.
        std::fs::write(&p, claude(10, "m1", 10) + &claude(10, "m1", 40) + "{\"type\":\"user\"}\n" + &half).unwrap();
        l.read(&p);
        std::fs::write(d.0.join("b.jsonl"), claude(10, "m1", 40)).unwrap();
        l.read(&d.0.join("b.jsonl"));
        assert_eq!(l.minutes.values().sum::<u64>(), 142 + 132);
        assert!(l.read_only_usage());
    }

    impl Log {
        fn read_only_usage(&self) -> bool {
            self.files.len() == 2 && self.messages.len() == 2
        }
    }

    #[test]
    fn provider_labels_and_missing_percentages() {
        let mut l = Log::new(ToolId::Claude);
        l.claude_line(claude(1, "a", 15).replace(r#""model":"m""#, r#""model":"claude-opus-4""#).as_bytes());
        l.claude_line(claude(3, "b", 25).replace(r#""model":"m""#, r#""model":"claude-sonnet-4""#).as_bytes());
        assert_eq!(l.tool(Local::now(), &Limits::default(), 0).tag, Some("Opus"));
        let limits: CodexLimits = serde_json::from_str(r#"{"plan_type":"plus","primary":{},"secondary":{"used_percent":44}}"#).unwrap();
        let t = codex_tool(Tool::default(), Utc::now(), &limits);
        assert_eq!((t.tag, t.main(), t.has_session), (Some("Plus"), Some(0.44), false));
        assert!(!serde_json::from_str::<CodexLimits>(r#"{"primary":{}}"#).unwrap().usable());
    }

    #[test]
    fn codex_events() {
        let d = Dir::new("codex");
        let p = d.0.join("rollout-1.jsonl");
        let mut l = Log::new(ToolId::Codex);
        l.root = d.0.clone();
        let reset = Utc::now().timestamp() + 3600;
        let five = format!(
            r#"{{"limit_id":"codex","primary":{{"used_percent":39.0,"window_minutes":300,"resets_at":{reset}}},"secondary":{{"used_percent":8,"window_minutes":10080,"resets_at":{reset}}}}}"#
        );
        let other = r#"{"limit_id":"codex_other","primary":{"used_percent":99.0,"window_minutes":300}}"#;
        std::fs::write(&p, codex(9, 1050, "null") + &codex(8, 2100, &five) + &codex(8, 2100, &five) + &codex(7, 3150, other)).unwrap();
        l.read(&p);
        let t = l.tool(Local::now(), &Limits::default(), 0);
        assert_eq!((t.has_session, t.session, t.week, t.session_tokens), (true, 0.39, Some(0.08), 450));
        let week = format!(r#"{{"primary":{{"used_percent":41.0,"window_minutes":10080,"resets_at":{reset}}},"secondary":null}}"#);
        std::fs::write(&p, std::fs::read_to_string(&p).unwrap() + &codex(6, 4200, &week)).unwrap();
        l.read(&p);
        let t = l.tool(Local::now(), &Limits::default(), 0);
        assert_eq!((t.has_session, t.week, t.main()), (false, Some(0.41), Some(0.41)));
        assert_eq!(t.at(Local::now() + chrono::Duration::hours(2)).week, Some(0.0));
        assert_eq!(last_limits(&p, &l.marker).unwrap().1.primary.unwrap().used_percent, Some(41.0));
    }

    #[test]
    fn bisects_long_logs() {
        let d = Dir::new("bisect");
        let p = d.0.join("a.jsonl");
        let pad = "x".repeat(40_000);
        let text: String = (0..400).map(|i| format!("{{\"timestamp\":\"{}\",\"pad\":\"{pad}\"}}\n", stamp(4000 - i * 10))).collect();
        std::fs::write(&p, &text).unwrap();
        let from = Utc::now() - chrono::Duration::minutes(1000);
        let at = start_at(&p, from) as usize;
        let exact = 300 * text.len() / 400;
        assert!(at <= exact && exact - at < 3 * CHUNK, "{at} vs {exact}");
    }

    #[test]
    fn windows_chain() {
        let m = |v: &[(i64, u64)]| v.iter().copied().collect::<BTreeMap<_, _>>();
        // 10:20 opens 10:00-15:00; 15:30 opens the next one at 15:00.
        let b = m(&[(620, 5), (890, 7), (930, 11)]);
        assert_eq!(session_window(&b, 899, None), Some((900 * 60, 12)));
        assert_eq!(session_window(&b, 940, None), Some((1200 * 60, 11)));
        assert_eq!(session_window(&b, 1300, None), None);
        // A reported end at 15:10 moves the following window.
        assert_eq!(session_window(&b, 940, Some(910 * 60)), Some((1210 * 60, 11)));
        assert_eq!(session_window(&b, 899, Some(910 * 60)), Some((910 * 60, 12)));
    }

    #[test]
    fn claude_sources() {
        let now = Local::now();
        let (s, min) = (now.timestamp(), now.timestamp().div_euclid(60));
        let used: BTreeMap<i64, u64> = [(min - 3, 500)].into();
        let lim = |u: f64, r: i64| Some(Limit { used_percentage: u, resets_at: r });
        let tool = |l: &Limits, m: &BTreeMap<i64, u64>, budget| claude_tool(Tool::default(), m, now, l, budget);

        let live = Limits { five_hour: lim(37.5, s + 600), seven_day: lim(12.0, s + 9000) };
        let t = tool(&live, &used, 1000);
        assert_eq!((t.session, t.week, t.estimated, t.has_session), (0.375, Some(0.12), false, true));
        // The reported window is over: empty while idle, estimated after new use.
        let over = Limits { five_hour: lim(90.0, s - 600), seven_day: None };
        let t = tool(&over, &BTreeMap::new(), 1000);
        assert_eq!((t.session, t.has_session, t.estimated), (0.0, true, false));
        let t = tool(&over, &used, 1000);
        assert_eq!((t.session, t.has_session, t.estimated), (0.5, true, true));
        // No budget: tokens only.
        let t = tool(&Limits::default(), &used, 0);
        assert_eq!((t.has_session, t.session_tokens, t.main()), (false, 500, None));
    }

    #[test]
    fn status_line() {
        let json = br#"{"model":{"id":"x","display_name":"Opus"},"context_window":{"used_percentage":8},"workspace":{"current_dir":"C:/x"},
            "rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600},"seven_day":{"used_percentage":41.2,"resets_at":1738857600}}}"#;
        let (line, l) = status(json, Limits::default());
        assert_eq!(line, "Opus \u{B7} ctx 8% \u{B7} 5h 24% \u{B7} 7d 41%");
        let l = l.unwrap();
        assert_eq!(l.five_hour, Some(Limit { used_percentage: 23.5, resets_at: 1738425600 }));
        assert_eq!(status(json, l.clone()).1, None);
        // An idle session repeating an older figure changes nothing; a new window does.
        let set = |u: u32, r: i64| format!(r#"{{"rate_limits":{{"five_hour":{{"used_percentage":{u},"resets_at":{r}}}}}}}"#);
        assert_eq!(status(set(20, 1738425600).as_bytes(), l.clone()).1, None);
        assert_eq!(status(set(20, 1738400000).as_bytes(), l.clone()).1, None);
        assert_eq!(status(set(1, 1738443600).as_bytes(), l.clone()).1.unwrap().five_hour.unwrap().used_percentage, 1.0);
        assert_eq!(status(b"", l.clone()), (String::new(), None));
        assert_eq!(status(br#"{"model":{"display_name":"Opus"},"rate_limits":null}"#, l), ("Opus".into(), None));
    }

    #[test]
    fn notify_chain() {
        let mut b = vec![];
        for (next, s) in [(20u32, "ab"), (0, "c.x")] {
            let n: Vec<u8> = s.encode_utf16().flat_map(u16::to_ne_bytes).collect();
            b.extend(next.to_ne_bytes());
            b.extend(1u32.to_ne_bytes());
            b.extend((n.len() as u32).to_ne_bytes());
            b.extend(n);
            if next > 0 {
                b.resize(20, 0);
            }
        }
        assert_eq!(changes(&b), ["ab", "c.x"]);
        assert!(changes(&b[..10]).is_empty());
    }

    #[test]
    fn shortened() {
        assert_eq!([0, 999, 1500, 820_000, 999_700, 4_820_000, 48_200_000].map(short), ["0", "999", "1.5K", "820K", "1.0M", "4.8M", "48M"]);
    }

    /// Reads the real logs; prints counts and timings only.
    #[test]
    #[ignore]
    fn live() {
        for id in [ToolId::Claude, ToolId::Codex] {
            let mut l = Log::new(id);
            l.watched = Arc::new(AtomicBool::new(true));
            let t = Instant::now();
            l.scan();
            let first = t.elapsed();
            let t = Instant::now();
            l.poll();
            let v = l.tool(Local::now(), &Limits::default(), 0);
            println!(
                "{id:?}: installed {}, {} logs in {first:?}, again {:?}, {} minutes, {} messages, {} tokens; session {} week {} tokens {}",
                l.installed,
                l.files.len(),
                t.elapsed(),
                l.minutes.len(),
                l.messages.len(),
                l.minutes.values().sum::<u64>(),
                v.has_session,
                v.week.is_some(),
                v.tokens_today > 0
            );
        }
    }
}
