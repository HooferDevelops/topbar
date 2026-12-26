//! User settings, stored in ~/.topbar/config.toml. Edits made in the file are picked up live.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock, RwLock};
use std::time::{Duration, Instant};
use toml_edit::{DocumentMut, Item, TableLike};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetPrefs {
    pub disabled: bool,
    pub values: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Pill ids left of or above the island, outermost first. "|" starts a new group.
    pub left: Vec<String>,
    /// Pill ids right of or below the island, innermost first.
    pub right: Vec<String>,
    /// Explicitly hidden widgets stay hidden across restarts.
    pub hidden_mods: Vec<String>,
    pub widgets: BTreeMap<String, WidgetPrefs>,
    pub font: String,
    /// Extra UI scale on top of the monitor's DPI.
    #[serde(serialize_with = "short")]
    pub scale: f32,
    pub style: Style,
    /// Of the solid style.
    #[serde(serialize_with = "short")]
    pub opacity: f32,
    /// How dark glass is.
    #[serde(serialize_with = "short")]
    pub tint: f32,
    /// Glass over the live screen has to be left out of screenshots and recordings, or it would see
    /// itself. With this on it shows the wallpaper instead.
    pub in_screenshots: bool,
    /// "wallpaper" or a hex colour such as "#b8402a".
    pub accent: String,
    pub time_24h: bool,
    pub celsius: bool,
    /// 0 = Sunday, 1 = Monday.
    pub week_start: u8,
    /// Monitor index, 0 = primary.
    pub monitor: usize,
    pub edge: Edge,
    /// "island", "bar" or the id of a pill to keep at the centre.
    pub center: String,
    pub show: Show,
    /// Swipe inward or hold at the chosen screen edge to show a hidden bar.
    pub touch_reveal: bool,
    /// Keep maximised windows clear of the bar. Only with `Show::Always`.
    pub reserve_space: bool,
    pub hide_taskbar: bool,
    /// Only with `Show::Always`; the other two always do.
    pub hide_in_fullscreen: bool,
    /// Show other programs' notification-area icons.
    pub tray: bool,
    pub autostart: bool,
    pub auto_update: bool,
    /// Open the launcher with the Windows key.
    pub win_key: bool,
    /// Launcher shortcut, e.g. "alt+space".
    pub hotkey: String,
    pub name: String,
    pub weather: WeatherCfg,
    pub github: GithubCfg,
    pub ai: AiCfg,
    pub calendar: CalendarCfg,
    pub clocks: Vec<ClockCfg>,
    pub notifications: NotificationsCfg,
    pub launcher: LauncherCfg,
    pub focus: FocusCfg,
    pub wallpaper: WallpaperCfg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// When the bar is on the screen. A hidden one comes when the pointer touches its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    /// While no window is in its place.
    #[default]
    Auto,
    Always,
    /// Hidden until requested.
    Hover,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    #[default]
    Glass,
    Solid,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherCfg {
    /// City name; empty = use Windows location.
    pub city: String,
    pub lat: f64,
    pub lon: f64,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GithubCfg {
    pub user: String,
    /// Optional; only needed for private contributions.
    #[serde(skip_serializing)]
    pub token: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiCfg {
    pub claude: bool,
    /// Ask the signed Claude runtime for plan limits, independently of the terminal status line.
    pub claude_desktop: bool,
    pub codex: bool,
    /// Tokens per 5-hour window used to estimate Claude usage when no exact figure is available.
    pub claude_budget: u64,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarCfg {
    /// Read-only ICS feeds (Google "secret address", Outlook "publish", ...).
    pub ics: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClockCfg {
    pub label: String,
    /// IANA name, e.g. "Europe/London".
    pub zone: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsCfg {
    pub popups: bool,
    pub codes: bool,
    /// Copy detected codes to the clipboard automatically.
    pub copy_codes: bool,
    pub muted_apps: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherCfg {
    /// AppUserModelIDs or .lnk/.exe paths, shared by the launcher and the app pill.
    pub pinned: Vec<String>,
    /// "%s" is replaced with the query.
    pub search_url: String,
    pub search_name: String,
    pub files: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusCfg {
    pub work_min: u32,
    pub break_min: u32,
    /// Work phases per session.
    pub rounds: u32,
    pub mute_notifications: bool,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperCfg {
    /// Folder shown in the wallpaper picker; empty = Pictures.
    pub folder: String,
}

impl Default for Config {
    fn default() -> Self {
        let v = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        Config {
            left: v("ram cpu ai | status"),
            right: v("apps | wallpaper github clocks | tray quick"),
            hidden_mods: vec![],
            widgets: BTreeMap::new(),
            font: String::new(),
            scale: 1.0,
            style: Style::Glass,
            opacity: 0.94,
            tint: 0.2,
            in_screenshots: false,
            accent: "wallpaper".into(),
            time_24h: false,
            celsius: true,
            week_start: 0,
            monitor: 0,
            edge: Edge::Top,
            center: "island".into(),
            show: Show::Auto,
            touch_reveal: true,
            reserve_space: true,
            hide_taskbar: false,
            hide_in_fullscreen: true,
            tray: true,
            autostart: false,
            auto_update: true,
            win_key: false,
            hotkey: "alt+space".into(),
            name: String::new(),
            weather: Default::default(),
            github: Default::default(),
            ai: Default::default(),
            calendar: Default::default(),
            clocks: vec![],
            notifications: Default::default(),
            launcher: Default::default(),
            focus: Default::default(),
            wallpaper: Default::default(),
        }
    }
}
impl Default for AiCfg {
    fn default() -> Self {
        AiCfg { claude: true, claude_desktop: false, codex: true, claude_budget: 0 }
    }
}
impl Default for NotificationsCfg {
    fn default() -> Self {
        NotificationsCfg { popups: true, codes: true, copy_codes: false, muted_apps: vec![] }
    }
}
impl Default for LauncherCfg {
    fn default() -> Self {
        LauncherCfg { pinned: vec![], search_url: "https://www.google.com/search?q=%s".into(), search_name: "Google".into(), files: true }
    }
}
impl Default for FocusCfg {
    fn default() -> Self {
        FocusCfg { work_min: 25, break_min: 5, rounds: 4, mute_notifications: true }
    }
}

impl Config {
    /// Keeps hand-edited values inside what the bar can cope with.
    fn tidy(&mut self) {
        let fix = |v: &mut f32, lo: f32, hi: f32, or: f32| *v = if v.is_finite() { v.clamp(lo, hi) } else { or };
        fix(&mut self.scale, 0.5, 3.0, 1.0);
        fix(&mut self.opacity, 0.2, 1.0, 0.94);
        fix(&mut self.tint, 0.0, 1.0, 0.2);
        self.week_start = self.week_start.min(1);
        self.focus.work_min = self.focus.work_min.clamp(1, 600);
        self.focus.break_min = self.focus.break_min.clamp(1, 600);
        self.ai.claude_budget = self.ai.claude_budget.min(i64::MAX as u64);
    }
    /// Defaults for a first run, following the Windows region settings.
    fn for_locale() -> Config {
        use windows::Win32::Globalization::*;
        let get = |t: u32| {
            let mut b = [0u16; 96];
            let n = unsafe { GetLocaleInfoEx(None, t, Some(&mut b)) }.max(1) as usize - 1;
            String::from_utf16_lossy(&b[..n])
        };
        let region = get(LOCALE_SISO3166CTRYNAME);
        Config {
            time_24h: get(LOCALE_SSHORTTIME).contains('H'),
            week_start: (get(LOCALE_IFIRSTDAYOFWEEK) == "0") as u8,
            celsius: !["US", "PR", "GU", "VI", "AS", "MP", "UM", "BS", "BZ", "KY", "PW", "FM", "MH", "LR"].contains(&region.as_str()),
            ..Default::default()
        }
    }
}

/// Writes 0.94 rather than 0.9399999976158142.
fn short<S: serde::Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64((*v as f64 * 1000.0).round() / 1000.0)
}

static CUR: OnceLock<RwLock<Arc<Config>>> = OnceLock::new();
/// Held while the settings are being changed, so that no change is lost.
static CHANGE: Mutex<()> = Mutex::new(());
static DISK: Mutex<Disk> = Mutex::new(Disk { text: None, token: String::new(), due: None });
static WAKE: Condvar = Condvar::new();
static FIRST_RUN: AtomicBool = AtomicBool::new(false);
static IN_MEMORY: AtomicBool = AtomicBool::new(false);
const SAVE_DELAY: Duration = Duration::from_millis(400);

/// What is known about the files behind the settings.
struct Disk {
    /// config.toml as last read or written; None if it was missing or damaged.
    text: Option<String>,
    /// GitHub token as last stored.
    token: String,
    /// Unsaved changes, to be written at this time.
    due: Option<Instant>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Data folder: $TOPBAR_HOME or ~/.topbar. Created on demand.
pub fn dir() -> PathBuf {
    let d = std::env::var_os("TOPBAR_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".topbar"));
    let _ = std::fs::create_dir_all(&d);
    d
}
const FILE: &str = "config.toml";
/// The GitHub token is kept here, encrypted, and never in config.toml.
const TOKEN: &str = "github.key";
fn path() -> PathBuf {
    dir().join(FILE)
}
/// The settings have been saved at least once.
pub fn exists() -> bool {
    path().exists()
}
fn cell() -> &'static RwLock<Arc<Config>> {
    CUR.get_or_init(|| RwLock::new(Arc::new(load())))
}

/// First read of the settings. Nothing is written here.
fn load() -> Config {
    let mut d = lock(&DISK);
    d.token = std::fs::read(dir().join(TOKEN)).ok().map_or_else(String::new, |b| match crate::platform::secret::unprotect(&b) {
        Some(t) => String::from_utf8_lossy(&t).into_owned(),
        None => {
            crate::log!("{TOKEN}: cannot be decrypted by this user");
            String::new()
        }
    });
    let bytes = match std::fs::read(path()) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            FIRST_RUN.store(true, Ordering::Relaxed);
            d.due = Some(Instant::now());
            return Config { github: GithubCfg { token: d.token.clone(), ..Default::default() }, ..Config::for_locale() };
        }
        Err(e) => {
            crate::log!("config.toml: {e}");
            return Config::default();
        }
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (mut c, bad) = parse(&text, &Config::default());
    for b in &bad {
        crate::log!("config.toml: ignored {b}");
    }
    d.text = (bad.is_empty()).then_some(text);
    if c.github.token.is_empty() {
        c.github.token = d.token.clone();
    } else {
        d.due = Some(Instant::now());
    }
    c
}

/// Reads as much of a config.toml as possible. Values that make no sense keep those of `keep`.
/// Also returns what had to be ignored; never the values, which may be private.
fn parse(text: &str, keep: &Config) -> (Config, Vec<String>) {
    let mut bad = vec![];
    let mut src = text.trim_start_matches('\u{feff}').to_string();
    let doc = loop {
        let e = match src.parse::<toml::Table>() {
            Ok(t) => break t,
            Err(e) => e,
        };
        // Blanks the line at fault, or the last one before it that says something.
        let mut at = e.span().map_or(src.len(), |s| s.start).min(src.len());
        while !src.is_char_boundary(at) {
            at -= 1;
        }
        let mut end = src[at..].find('\n').map_or(src.len(), |i| at + i);
        let mut start = src[..at].rfind('\n').map_or(0, |i| i + 1);
        while src[start..end].trim().is_empty() && start > 0 {
            end = start - 1;
            start = src[..end].rfind('\n').map_or(0, |i| i + 1);
        }
        if src[start..end].trim().is_empty() {
            break Default::default();
        }
        bad.push(format!("line {}", src[..start].matches('\n').count() + 1));
        src.replace_range(start..end, "");
    };
    let whole = |t: &toml::Table| toml::Value::Table(t.clone()).try_into::<Config>();
    let mut c = whole(&doc).unwrap_or_else(|_| {
        let base = toml::Table::try_from(keep).unwrap_or_default();
        let mut good = toml::Table::new();
        for (k, v) in &doc {
            let old = base.get(k);
            let v = match v {
                toml::Value::Table(sub) => {
                    let mut t = toml::Table::new();
                    for (k2, v2) in sub {
                        let old = old.and_then(|o| o.get(k2));
                        t.extend(
                            pick(&whole, |v| toml::Table::from_iter([(k.clone(), toml::Table::from_iter([(k2.clone(), v)]).into())]), v2, old, &format!("{k}.{k2}"), &mut bad)
                                .map(|v| (k2.clone(), v)),
                        );
                    }
                    Some(t.into())
                }
                v => pick(&whole, |v| toml::Table::from_iter([(k.clone(), v)]), v, old, k, &mut bad),
            };
            good.extend(v.map(|v| (k.clone(), v)));
        }
        whole(&good).unwrap_or_else(|_| keep.clone())
    });
    c.tidy();
    (c, bad)
}
/// `v` if a config holding just that is valid, else `old`.
fn pick(
    whole: &impl Fn(&toml::Table) -> Result<Config, toml::de::Error>,
    wrap: impl Fn(toml::Value) -> toml::Table,
    v: &toml::Value,
    old: Option<&toml::Value>,
    name: &str,
    bad: &mut Vec<String>,
) -> Option<toml::Value> {
    if whole(&wrap(v.clone())).is_ok() {
        return Some(v.clone());
    }
    bad.push(name.to_string());
    old.cloned()
}

/// The text to write: `old` with the settings that changed. Comments and unknown keys stay.
fn render(old: Option<&str>, c: &Config, keep_token: bool) -> Option<String> {
    let new = toml::to_string_pretty(c).inspect_err(|e| crate::log!("config: {e}")).ok()?;
    let Some(mut doc) = old.and_then(|t| t.parse::<DocumentMut>().ok()) else { return Some(new) };
    merge(doc.as_table_mut(), new.parse::<DocumentMut>().ok()?.as_table());
    if !keep_token && let Some(t) = doc.get_mut("github").and_then(Item::as_table_like_mut) {
        t.remove("token");
    }
    Some(doc.to_string())
}
fn merge(dst: &mut dyn TableLike, src: &dyn TableLike) {
    for (k, v) in src.iter() {
        let Some(d) = dst.get_mut(k) else {
            dst.insert(k, v.clone());
            continue;
        };
        // The set of plugin keys is dynamic. A reset must remove old overrides.
        if k == "widgets" {
            *d = v.clone();
        } else if let (Some(d), Some(v)) = (d.as_table_like_mut(), v.as_table_like()) {
            merge(d, v);
        } else if d.to_string().trim() != v.to_string().trim() {
            let decor = d.as_value().map(|v| v.decor().clone());
            *d = v.clone();
            if let (Some(decor), Some(v)) = (decor, d.as_value_mut()) {
                *v.decor_mut() = decor;
            }
        }
    }
}

fn store_token(p: &Path, t: &str) -> bool {
    if t.is_empty() {
        return std::fs::remove_file(p).is_ok() || !p.exists();
    }
    match crate::platform::secret::protect(t.as_bytes()) {
        Some(b) => write_atomic(p, &b),
        None => false,
    }
}

fn save(home: &Path, c: &Config, d: &mut Disk) {
    let p = home.join(FILE);
    let now = match std::fs::read(&p) {
        Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return crate::log!("config.toml: {e}"),
    };
    let token = &c.github.token;
    let stored = d.token == *token || store_token(&home.join(TOKEN), token);
    if stored {
        d.token = token.clone();
    } else {
        crate::log!("{TOKEN}: cannot be stored");
    }
    // A file that was not understood, or changed behind our back, is kept.
    if let Some(t) = &now
        && d.text.as_ref() != Some(t)
    {
        let t = if stored && !token.is_empty() { t.replace(token.as_str(), "") } else { t.clone() };
        write_atomic(&home.join("config.toml.bak"), t.as_bytes());
    }
    let Some(text) = render(now.as_deref(), c, !stored) else { return };
    if now.as_ref() == Some(&text) || write_atomic(&p, text.as_bytes()) {
        d.text = Some(text);
    }
}

/// Writes outstanding changes now. Called before the bar ends.
pub fn flush() {
    if CUR.get().is_none() || IN_MEMORY.load(Ordering::Relaxed) {
        return;
    }
    let mut d = lock(&DISK);
    if d.due.take().is_some() {
        save(&dir(), &get(), &mut d);
    }
}
/// Saves once the settings have stopped changing.
fn save_soon() {
    static START: Once = Once::new();
    if IN_MEMORY.load(Ordering::Relaxed) {
        return;
    }
    lock(&DISK).due = Some(Instant::now() + SAVE_DELAY);
    WAKE.notify_one();
    START.call_once(|| {
        let _ = std::thread::Builder::new().name("config-save".into()).spawn(|| {
            let mut d = lock(&DISK);
            loop {
                let now = Instant::now();
                d = match d.due {
                    None => WAKE.wait(d).unwrap_or_else(|e| e.into_inner()),
                    Some(t) if t > now => WAKE.wait_timeout(d, t - now).map_or_else(|e| e.into_inner().0, |r| r.0),
                    Some(_) => {
                        drop(d);
                        flush();
                        lock(&DISK)
                    }
                };
            }
        });
    });
}

/// Current settings, from any thread.
pub fn get() -> Arc<Config> {
    cell().read().unwrap_or_else(|e| e.into_inner()).clone()
}
/// Changes settings, saves them and refreshes `State::cfg`.
pub fn update(f: impl FnOnce(&mut Config)) {
    let _g = lock(&CHANGE);
    let mut c = (*get()).clone();
    f(&mut c);
    c.tidy();
    if set(c) {
        save_soon();
    }
}
fn set(c: Config) -> bool {
    if *get() == c {
        return false;
    }
    let c = Arc::new(c);
    *cell().write().unwrap_or_else(|e| e.into_inner()) = c.clone();
    crate::bus::post(move |s| s.cfg = c);
    crate::services::calendar::CMD.send(crate::services::calendar::CalCmd::Config);
    HOOKS.lock().unwrap().iter().for_each(|f| f());
    true
}
static HOOKS: std::sync::Mutex<Vec<Box<dyn Fn() + Send>>> = std::sync::Mutex::new(vec![]);
/// Calls `f` after every settings change, on the thread that made it. Keep it to a channel send.
pub fn on_change(f: impl Fn() + Send + 'static) {
    HOOKS.lock().unwrap().push(Box::new(f));
}
/// In-memory only from here on; used by the simulator.
pub fn set_for_sim(c: Config) {
    IN_MEMORY.store(true, Ordering::Relaxed);
    *cell().write().unwrap() = Arc::new(c);
}

pub fn write_atomic(p: &Path, data: &[u8]) -> bool {
    let tmp = p.with_extension("tmp");
    match std::fs::write(&tmp, data).and_then(|_| std::fs::rename(&tmp, p)) {
        Ok(()) => true,
        Err(e) => {
            crate::log!("write {}: {e}", p.file_name().unwrap_or_default().display());
            false
        }
    }
}
/// Loads a JSON document from the data folder.
pub fn load_json<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read(dir().join(name)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
/// Saves a JSON document into the data folder.
pub fn save_json<T: Serialize>(name: &str, v: &T) {
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        write_atomic(&dir().join(name), &b);
    }
}

/// Takes over an edit made outside the bar.
fn reload() {
    let Ok(text) = std::fs::read(path()).map(|b| String::from_utf8_lossy(&b).into_owned()) else { return };
    let _g = lock(&CHANGE);
    let mut d = lock(&DISK);
    if d.text.as_ref() == Some(&text) {
        return;
    }
    if text.parse::<toml::Table>().is_err() {
        // Probably half-way through an edit: keep the settings in use until it reads well again.
        crate::log!("config.toml: does not read as TOML; kept the current settings");
        return;
    }
    let old = get();
    let (mut c, bad) = parse(&text, &old);
    for b in &bad {
        crate::log!("config.toml: ignored {b}");
    }
    let moved = !c.github.token.is_empty();
    if !moved {
        c.github.token = old.github.token.clone();
    }
    d.text = bad.is_empty().then_some(text);
    d.due = None;
    drop(d);
    set(c);
    if moved {
        save_soon();
    }
}

/// Follows edits made to config.toml in a text editor, and opens the settings on the first run.
pub fn watch() {
    get();
    if lock(&DISK).due.is_some() {
        save_soon();
    }
    if FIRST_RUN.swap(false, Ordering::Relaxed) {
        crate::bus::post(|s| s.request = Some(crate::state::Request::Open(crate::island::Panel::Settings)));
    }
    let _ = std::thread::Builder::new().name("config".into()).spawn(|| {
        use windows::Win32::Foundation::WAIT_OBJECT_0;
        use windows::Win32::Storage::FileSystem::*;
        use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
        let stamp = || std::fs::metadata(path()).and_then(|m| Ok((m.modified()?, m.len()))).ok();
        let d = windows::core::HSTRING::from(dir().as_os_str());
        let h = unsafe { FindFirstChangeNotificationW(&d, false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME) }.ok();
        let mut last = stamp();
        loop {
            // Several files share the folder, so most wake-ups end at the comparison.
            let woke = h.is_some_and(|h| unsafe { WaitForSingleObject(h, INFINITE) == WAIT_OBJECT_0 && FindNextChangeNotification(h).is_ok() });
            std::thread::sleep(Duration::from_millis(if woke { 200 } else { 5000 }));
            let now = stamp();
            if now != last {
                last = now;
                reload();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_edge_defaults_to_top_and_survives_bad_edits() {
        let keep = Config { edge: Edge::Right, ..Default::default() };
        assert_eq!(parse("monitor = 1", &keep).0.edge, Edge::Top);
        for (name, edge) in [("top", Edge::Top), ("bottom", Edge::Bottom), ("left", Edge::Left), ("right", Edge::Right)] {
            let (cfg, bad) = parse(&format!("edge = '{name}'"), &keep);
            assert!(bad.is_empty());
            assert_eq!(cfg.edge, edge);
            assert!(render(None, &cfg, false).unwrap().contains(&format!("edge = \"{name}\"\n")));
        }
        let (cfg, bad) = parse("edge = 'other'", &keep);
        assert_eq!(cfg.edge, keep.edge);
        assert_eq!(bad, ["edge"]);
    }

    #[test]
    fn bar_center_defaults_to_the_island_and_keeps_pill_ids() {
        let default = Config::default();
        assert_eq!(parse("scale = 1.25", &default).0.center, "island");
        for id in ["island", "bar", "apps", "mod.native.game_stats"] {
            let (cfg, bad) = parse(&format!("center = '{id}'"), &default);
            assert!(bad.is_empty());
            assert_eq!(cfg.center, id);
            let saved = render(None, &cfg, false).unwrap();
            assert_eq!(parse(&saved, &default).0.center, id);
        }
    }

    #[test]
    fn widget_preferences_can_be_saved_disabled_and_reset() {
        let id = "mod.native.game_stats";
        let mut c = Config::default();
        let initial = render(None, &c, false).unwrap();
        let prefs = c.widgets.entry(id.into()).or_default();
        prefs.disabled = true;
        prefs.values.insert("universe".into(), "42".into());
        let disabled = render(Some(&initial), &c, false).unwrap();
        assert_eq!(parse(&disabled, &Config::default()).0.widgets, c.widgets);
        let prefs = c.widgets.get_mut(id).unwrap();
        prefs.disabled = false;
        prefs.values.clear();
        let reset = render(Some(&disabled), &c, false).unwrap();
        assert_eq!(parse(&reset, &Config::default()).0.widgets, c.widgets);
    }

    fn sample() -> Config {
        let mut c = Config { name: "Ann".into(), opacity: 0.8, ..Default::default() };
        c.clocks = vec![ClockCfg { label: "London".into(), zone: "Europe/London".into() }, ClockCfg { label: "Oslo".into(), zone: "Europe/Oslo".into() }];
        c.calendar.ics = vec!["https://example.com/a.ics".into()];
        c
    }

    #[test]
    fn round_trip() {
        let c = sample();
        let t = render(None, &c, false).unwrap();
        assert!(t.contains("opacity = 0.8\n"), "{t}");
        let (d, bad) = parse(&t, &Config::default());
        assert_eq!((d, bad), (c, vec![]));
    }

    #[test]
    fn keeps_comments_and_unknown_keys() {
        let t = "# mine\nname = \"Bo\" # me\nfuture = 3\nscale = 1\n\n[github]\nuser = \"bo\"\ntoken = \"abc\"\nlater = true\n\n[plugin]\nx = [1, 2]\n";
        let (mut c, bad) = parse(t, &Config::default());
        assert!(bad.is_empty());
        assert_eq!(c.github.token, "abc");
        c.name = "Cy".into();
        c.clocks = sample().clocks;
        let out = render(Some(t), &c, false).unwrap();
        for want in ["# mine\nname = \"Cy\" # me\n", "future = 3", "later = true", "[plugin]\nx = [1, 2]", "user = \"bo\""] {
            assert!(out.contains(want), "{want} missing in\n{out}");
        }
        assert!(!out.contains("token"), "{out}");
        assert!(render(Some(t), &c, true).unwrap().contains("token = \"abc\""));
        c.github.token.clear();
        assert_eq!(parse(&out, &Config::default()), (c.clone(), vec![]));
        // Lists of tables go away and come back.
        c.clocks.clear();
        let none = render(Some(&out), &c, false).unwrap();
        assert_eq!(parse(&none, &Config::default()).0, c);
        c.clocks = sample().clocks;
        let again = render(Some(&none), &c, false).unwrap();
        assert_eq!(parse(&again, &Config::default()).0, c);
        // Nothing changes when nothing changed.
        assert_eq!(render(Some(&again), &c, false).unwrap(), again);
    }

    #[test]
    fn one_bad_value_costs_nothing_else() {
        let t = "name = \"Bo\"\nscale = \"big\"\ntime_24h = true\n[focus]\nwork_min = 50\nbreak_min = \"x\"\n[ai]\nclaude = false\n";
        let keep = Config { scale: 1.2, ..Default::default() };
        let (c, bad) = parse(t, &keep);
        assert_eq!(bad, ["focus.break_min", "scale"]);
        assert_eq!((c.name.as_str(), c.scale, c.time_24h, c.focus.work_min, c.focus.break_min, c.ai.claude), ("Bo", 1.2, true, 50, 5, false));
    }

    #[test]
    fn broken_syntax_keeps_the_rest() {
        let t = "name = \"Bo\"\ntime_24h = \nhotkey = \"alt+q\ncelsius = false\n[github]\nuser = \"bo\"\n[focus\nwork_min = 40\n";
        let (c, bad) = parse(t, &Config::default());
        assert_eq!((c.name.as_str(), c.celsius, c.github.user.as_str()), ("Bo", false, "bo"));
        assert_eq!(bad.len(), 3, "{bad:?}");
        for t in ["", "\n\n", "\u{feff}name = \"Bo\"", "[[[", "= = =", "x = [1,\n2,\n", "é = \"\\q\"\nname=\"Bo\""] {
            parse(t, &Config::default());
        }
    }

    #[test]
    fn out_of_range_values_are_tamed() {
        let (c, _) = parse("scale = 0.0\nopacity = nan\nweek_start = 9\n[focus]\nwork_min = 0\n", &Config::default());
        assert_eq!((c.scale, c.opacity, c.week_start, c.focus.work_min), (0.5, 0.94, 1, 1));
    }

    /// Everything that touches files, in a folder of its own.
    #[test]
    fn files() {
        let home = std::env::temp_dir().join(format!("topbar-test-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let mut d = Disk { text: None, token: String::new(), due: None };
        let read = |n: &str| std::fs::read_to_string(home.join(n)).unwrap_or_default();

        // A token found in the file moves to the encrypted store, and not into the copy either.
        std::fs::write(home.join("config.toml"), "name = \"Bo\"\nwhat even\n[github]\nuser = \"bo\"\ntoken = \"s3cret\"\n").unwrap();
        let (c, bad) = parse(&read("config.toml"), &Config::default());
        assert_eq!(bad, ["line 2"]);
        save(&home, &c, &mut d);
        assert!(!read("config.toml").contains("s3cret") && read("config.toml").contains("name = \"Bo\""));
        assert!(read("config.toml.bak").contains("what even") && !read("config.toml.bak").contains("s3cret"));
        let key = std::fs::read(home.join("github.key")).unwrap();
        assert!(!key.windows(6).any(|w| w == b"s3cret"));
        assert_eq!(crate::platform::secret::unprotect(&key).as_deref(), Some(&b"s3cret"[..]));

        // Our own file is not worth a copy; somebody else's edit is.
        std::fs::remove_file(home.join("config.toml.bak")).unwrap();
        save(&home, &Config { name: "Cy".into(), ..c.clone() }, &mut d);
        assert!(!home.join("config.toml.bak").exists());
        std::fs::write(home.join("config.toml"), "name = \"Dee\"\n").unwrap();
        save(&home, &c, &mut d);
        assert_eq!(read("config.toml.bak"), "name = \"Dee\"\n");

        save(&home, &Config { github: Default::default(), ..c }, &mut d);
        assert!(!home.join("github.key").exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
