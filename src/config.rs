//! User settings, stored in ~/.topbar/config.toml. Edits made in the file are picked up live.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Pill ids left of the island, outermost first. "|" starts a new group.
    pub left: Vec<String>,
    /// Pill ids right of the island, innermost first.
    pub right: Vec<String>,
    pub font: String,
    /// Extra UI scale on top of the monitor's DPI.
    pub scale: f32,
    pub opacity: f32,
    /// "wallpaper" or a hex colour such as "#b8402a".
    pub accent: String,
    pub time_24h: bool,
    pub celsius: bool,
    /// 0 = Sunday, 1 = Monday.
    pub week_start: u8,
    /// Monitor index, 0 = primary.
    pub monitor: usize,
    /// Reserve screen space so maximised windows sit below the bar.
    pub reserve_space: bool,
    pub hide_taskbar: bool,
    pub hide_in_fullscreen: bool,
    pub autostart: bool,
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
    pub token: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiCfg {
    pub claude: bool,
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
            font: String::new(),
            scale: 1.0,
            opacity: 0.94,
            accent: "wallpaper".into(),
            time_24h: false,
            celsius: true,
            week_start: 0,
            monitor: 0,
            reserve_space: true,
            hide_taskbar: false,
            hide_in_fullscreen: true,
            autostart: false,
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
        AiCfg { claude: true, codex: true, claude_budget: 0 }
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
        FocusCfg { work_min: 25, break_min: 5, mute_notifications: true }
    }
}

static CUR: OnceLock<RwLock<Arc<Config>>> = OnceLock::new();

/// Data folder: $TOPBAR_HOME or ~/.topbar. Created on demand.
pub fn dir() -> PathBuf {
    let d = std::env::var_os("TOPBAR_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".topbar"));
    let _ = std::fs::create_dir_all(&d);
    d
}
fn path() -> PathBuf {
    dir().join("config.toml")
}
fn cell() -> &'static RwLock<Arc<Config>> {
    CUR.get_or_init(|| RwLock::new(Arc::new(read().unwrap_or_default())))
}
fn read() -> Option<Config> {
    toml::from_str(&std::fs::read_to_string(path()).ok()?).map_err(|e| crate::log!("config.toml: {e}")).ok()
}

/// Current settings, from any thread.
pub fn get() -> Arc<Config> {
    cell().read().unwrap().clone()
}
/// Changes settings, saves them and refreshes `State::cfg`.
pub fn update(f: impl FnOnce(&mut Config)) {
    let mut c = (*get()).clone();
    f(&mut c);
    set(c, true);
}
fn set(c: Config, save: bool) {
    if *get() == c {
        return;
    }
    if save && let Ok(s) = toml::to_string_pretty(&c) {
        write_atomic(&path(), s.as_bytes());
    }
    let c = Arc::new(c);
    *cell().write().unwrap() = c.clone();
    crate::bus::post(move |s| s.cfg = c);
    HOOKS.lock().unwrap().iter().for_each(|f| f());
}
static HOOKS: std::sync::Mutex<Vec<Box<dyn Fn() + Send>>> = std::sync::Mutex::new(vec![]);
/// Calls `f` after every settings change, on the thread that made it. Keep it to a channel send.
pub fn on_change(f: impl Fn() + Send + 'static) {
    HOOKS.lock().unwrap().push(Box::new(f));
}
/// In-memory only; used by the simulator.
pub fn set_for_sim(c: Config) {
    *cell().write().unwrap() = Arc::new(c);
}

pub fn write_atomic(p: &std::path::Path, data: &[u8]) {
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, data).is_ok()
        && let Err(e) = std::fs::rename(&tmp, p)
    {
        crate::log!("write {}: {e}", p.display());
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

/// Watches config.toml for edits made in a text editor.
pub fn watch() {
    let _ = std::thread::Builder::new().name("config".into()).spawn(|| {
        let stamp = || std::fs::metadata(path()).and_then(|m| m.modified()).ok();
        let mut last = stamp();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let now = stamp();
            if now != last {
                last = now;
                if let Some(c) = read() {
                    set(c, false);
                }
            }
        }
    });
}
