//! Launcher index: installed apps, files, settings pages, calculator and actions.
mod apps;
mod calc;
mod dates;
mod files;
mod fuzzy;
mod icon;
mod pages;
mod power;
mod units;
mod usage;
mod voice;

pub use apps::ICON;
pub use fuzzy::fold;

use crate::bus::{self, Chan};
use crate::gfx::{Image, icons};
use crate::island::Panel;
use crate::platform::{clipboard, shell, wide};
use crate::state::State;
use std::path::Path;
use std::sync::OnceLock;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{PCWSTR, w};

#[derive(Clone, Debug, Default)]
pub struct Search {
    /// Every installed app, sorted by name.
    pub apps: Vec<Entry>,
    /// Query these results belong to.
    pub query: String,
    pub results: Vec<Entry>,
    /// Voice input is listening.
    pub listening: bool,
    /// Text recognised by voice input, to be moved into the query box.
    pub heard: Option<String>,
    /// Launch counts by `Entry::target`.
    pub usage: usage::Usage,
}
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub title: String,
    pub sub: String,
    pub icon: Option<Image>,
    /// Fluent glyph when there is no icon.
    pub glyph: &'static str,
    pub kind: Kind,
    /// App id, path, URL, settings URI or value to copy, depending on `kind`.
    pub target: String,
    /// File on disk behind it, if known.
    pub path: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    App,
    File,
    Folder,
    Setting,
    /// `title` is the answer, `sub` the expression.
    Calc,
    Web,
    Action,
}

#[derive(Clone, Debug)]
pub enum SearchCmd {
    Query(String),
    Closed,
    Run(Entry),
    RunAsAdmin(Entry),
    Reveal(Entry),
    Copy(String),
    Listen(bool),
    Power(Power),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    SignOut,
}

impl Power {
    pub const ALL: [(Power, &'static str, &'static str, &'static str); 5] = [
        (Power::Lock, "Lock", icons::LOCK, "power:lock"),
        (Power::Sleep, "Sleep", icons::MOON, "power:sleep"),
        (Power::Restart, "Restart", icons::RESTART, "power:restart"),
        (Power::Shutdown, "Shut down", icons::POWER, "power:shutdown"),
        (Power::SignOut, "Sign out", icons::SIGN_OUT, "power:signout"),
    ];
    /// Closes everything, so it takes a second click.
    pub fn risky(self) -> bool {
        !matches!(self, Power::Lock | Power::Sleep)
    }
    pub fn label(self) -> &'static str {
        Power::ALL.iter().find(|p| p.0 == self).map_or("", |p| p.1)
    }
    pub fn glyph(self) -> &'static str {
        Power::ALL.iter().find(|p| p.0 == self).map_or("", |p| p.2)
    }
}

/// What an `Action` row does.
pub enum Act {
    Power(Power),
    Panel(Panel),
}

impl Entry {
    pub fn act(&self) -> Option<Act> {
        if let Some(p) = Power::ALL.iter().find(|p| p.3 == self.target) {
            return Some(Act::Power(p.0));
        }
        let name = self.target.strip_prefix("panel:")?;
        Panel::ALL.into_iter().find(|p| format!("{p:?}") == name).map(Act::Panel)
    }
    /// Identity across result lists.
    pub fn key(&self) -> (u8, &str) {
        match self.kind {
            // One calculator and one web row, whatever they say.
            Kind::Calc => (1, ""),
            Kind::Web if !self.sub.is_empty() => (2, ""),
            _ => (0, &self.target),
        }
    }
    pub fn can_elevate(&self) -> bool {
        match self.kind {
            Kind::App => !self.target.contains('!') || self.target.starts_with("Microsoft.WindowsTerminal") || self.target.starts_with("Microsoft.PowerShell"),
            Kind::Setting => !self.target.contains(':'),
            Kind::File => Path::new(&self.path).extension().is_some_and(|e| ["exe", "bat", "cmd", "msi", "msc", "lnk"].iter().any(|x| e.eq_ignore_ascii_case(x))),
            _ => false,
        }
    }
}

pub static CMD: Chan<SearchCmd> = Chan::new();

pub fn start() {
    let rx = CMD.open();
    let u = usage::snapshot();
    bus::post(move |s| s.search.usage = u);
    installed_tools();
    day_first();
    apps::start();
    files::start();
    super::spawn("search", move || {
        for c in rx {
            match c {
                SearchCmd::Query(q) => files::query(Some(&q)),
                SearchCmd::Closed => files::query(None),
                SearchCmd::Run(e) => run(e, false),
                SearchCmd::RunAsAdmin(e) => run(e, true),
                SearchCmd::Reveal(e) => reveal(&e),
                SearchCmd::Copy(t) => clipboard::set_text(&t),
                SearchCmd::Listen(true) => voice::listen(),
                SearchCmd::Listen(false) => voice::stop(),
                SearchCmd::Power(p) => power::run(p),
            }
        }
    });
}

// ---- running things ----

/// Runs an entry from the UI. Called while the bar still has the focus, so that it can pass it on.
pub fn launch(s: &State, e: &Entry, admin: bool) {
    if s.demo {
        return;
    }
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    CMD.send(if admin { SearchCmd::RunAsAdmin(e.clone()) } else { SearchCmd::Run(e.clone()) });
}

/// Splits "control.exe /name X" into program and arguments.
fn command(target: &str) -> (&str, &str) {
    if target.contains(':') { (target, "") } else { target.split_once(' ').unwrap_or((target, "")) }
}

fn run(e: Entry, admin: bool) {
    let (file, args) = match e.kind {
        Kind::Calc => return clipboard::set_text(&e.target),
        Kind::Action => {
            if let Some(Act::Power(p)) = e.act() {
                power::run(p);
            }
            return;
        }
        Kind::App if Path::new(&e.target).is_absolute() => (e.target.clone(), String::new()),
        Kind::App => (format!("shell:AppsFolder\\{}", e.target), String::new()),
        Kind::Setting => {
            let (f, a) = command(&e.target);
            (f.to_string(), a.to_string())
        }
        Kind::Web if !e.target.starts_with("https://") && !e.target.starts_with("http://") => return,
        _ => (e.target.clone(), String::new()),
    };
    if matches!(e.kind, Kind::App | Kind::Setting) {
        usage::record(&e.target);
    }
    // Shell extensions expect an apartment of their own; elevation prompts can take a while.
    let _ = std::thread::Builder::new().name("launch".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let (f, a) = (wide(&file), wide(&args));
        let dir = wide(&std::env::var("USERPROFILE").unwrap_or_default());
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: if admin { w!("runas") } else { PCWSTR::null() },
            lpFile: PCWSTR(f.as_ptr()),
            lpParameters: if args.is_empty() { PCWSTR::null() } else { PCWSTR(a.as_ptr()) },
            lpDirectory: PCWSTR(dir.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if let Err(e) = ShellExecuteExW(&mut i) {
            // The user said no to the elevation prompt.
            const CANCELLED: i32 = 0x800704C7_u32 as i32;
            if e.code().0 != CANCELLED {
                crate::log!("launch failed: {:x}", e.code().0);
            }
        }
        CoUninitialize();
    });
}

fn reveal(e: &Entry) {
    let p = Path::new(&e.path);
    if e.path.is_empty() || !p.exists() {
        return;
    }
    // Packaged apps have a folder instead of a file.
    if e.kind == Kind::App && p.is_dir() { shell::open(&e.path) } else { shell::reveal(p) }
}

// ---- instant results ----

/// Which `PAGES` exist on this machine.
fn installed_tools() -> &'static [bool] {
    static OK: OnceLock<Vec<bool>> = OnceLock::new();
    OK.get_or_init(|| {
        let sys = std::env::var("SystemRoot").map(|r| Path::new(&r).join("System32")).unwrap_or_default();
        pages::PAGES.iter().map(|p| p.target.contains(':') || sys.join(command(p.target).0).exists()).collect()
    })
}
/// Whether the day comes before the month in the user's short dates.
fn day_first() -> bool {
    static D: OnceLock<bool> = OnceLock::new();
    *D.get_or_init(|| {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
        let mut b = [0u16; 64];
        let mut n = size_of_val(&b) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Control Panel\\International"), w!("sShortDate"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
        let f = String::from_utf16_lossy(&b);
        r.is_ok() && f.find('d') < f.find('M')
    })
}

fn encode(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b => out += &format!("%{b:02X}"),
        }
    }
    out
}

/// "github.com/x" or "https://..." as a full address.
fn address(q: &str) -> Option<String> {
    if q.contains(char::is_whitespace) {
        return None;
    }
    let low = q.to_lowercase();
    if let Some(r) = low.strip_prefix("https://").or(low.strip_prefix("http://")) {
        return (r.len() > 2).then(|| q.to_string());
    }
    let host = low.split(['/', '?', '#']).next()?;
    let (name, port) = host.split_once(':').map_or((host, None), |(h, p)| (h, Some(p)));
    if port.is_some_and(|p| p.is_empty() || p.parse::<u16>().is_err()) {
        return None;
    }
    if name == "localhost" && (port.is_some() || low.contains('/')) {
        return Some(format!("http://{q}"));
    }
    const TLDS: &[&str] = &[
        "com", "org", "net", "io", "dev", "ai", "app", "co", "uk", "de", "fr", "es", "it", "nl", "eu", "us", "ca", "au", "jp", "in", "br", "ch", "se", "no", "dk", "fi", "pl",
        "pt", "at", "be", "ie", "nz", "gg", "tv", "gov", "edu", "xyz", "info", "biz", "cloud", "online", "site", "tech", "store", "shop", "blog", "news", "wiki", "design", "sh",
        "to", "ly", "fm", "gl",
    ];
    let (rest, tld) = name.rsplit_once('.')?;
    let ok = rest.split('.').all(|p| !p.is_empty() && !p.starts_with('-') && p.chars().all(|c| c.is_alphanumeric() || c == '-')) && rest.contains(char::is_alphabetic);
    (ok && (TLDS.contains(&tld) || name.starts_with("www."))).then(|| format!("https://{q}"))
}

/// Rows for actions: power and the bar's own panels.
fn actions() -> impl Iterator<Item = (&'static str, &'static str, &'static str, String)> {
    let words = |p: Power| match p {
        Power::Lock => "lock screen",
        Power::Sleep => "suspend standby",
        Power::Restart => "reboot",
        Power::Shutdown => "shutdown turn off power off",
        Power::SignOut => "log off logout signout",
    };
    let panels = [
        ("Calendar", icons::CALENDAR, "events month agenda", Panel::Calendar),
        ("To-do", icons::CHECK, "tasks list todo", Panel::Todo),
        ("Notifications", icons::BELL, "alerts", Panel::Notifications),
        ("Stash", icons::STASH, "shelf files clipboard", Panel::Stash),
        ("Layouts", icons::LAYOUT, "windows arrange snap", Panel::Layouts),
        ("Timer", icons::TIMER, "countdown stopwatch alarm", Panel::Timer),
        ("Focus", icons::MOON, "pomodoro session", Panel::Focus),
        ("Quick settings", icons::VOLUME, "volume brightness wifi", Panel::Quick),
        ("Wallpaper", icons::PICTURE, "background picture", Panel::Wallpaper),
        ("System", icons::CPU, "cpu memory ram disk usage", Panel::System),
        ("Weather", icons::GLOBE, "forecast temperature rain", Panel::Weather),
        ("Clocks", icons::GLOBE, "world time zones", Panel::Clocks),
        ("Topbar settings", icons::SETTINGS, "preferences options bar", Panel::Settings),
    ];
    Power::ALL.into_iter().map(move |(p, t, g, id)| (t, g, words(p), id.to_string())).chain(panels.into_iter().map(|(t, g, w, p)| (t, g, w, format!("panel:{p:?}"))))
}

/// Synchronous results (calculator, apps, web) so the launcher answers in the same frame.
pub fn instant(s: &State, query: &str) -> Vec<Entry> {
    let q = query.trim();
    let mut out = vec![];
    if q.is_empty() {
        return out;
    }
    if let Some(a) = calc::eval(q, s.now.date_naive(), !s.demo && day_first()) {
        out.push(Entry { title: a.text, sub: a.note, glyph: icons::CALCULATOR, kind: Kind::Calc, target: a.copy, ..Default::default() });
    }
    if let Some(url) = address(q) {
        out.push(Entry { title: q.into(), glyph: icons::GLOBE, kind: Kind::Web, target: url, ..Default::default() });
    }

    let k = fuzzy::Query::new(q);
    let now = s.now.timestamp();
    let boost = |t: &str| s.search.usage.get(t).map_or(0.0, |u| u.boost(now));
    let mut hits: Vec<(f32, Entry)> = vec![];
    for a in &s.search.apps {
        let stem = Path::new(&a.path).file_stem().map(|f| f.to_string_lossy()).unwrap_or_default();
        let by_file = fuzzy::score(&k, &stem).filter(|p| *p > 700.0 && !stem.contains(' ')).map(|p| p * 0.82);
        if let Some(p) = fuzzy::best(fuzzy::score(&k, &a.title), by_file) {
            hits.push((p + 25.0 + boost(&a.target), a.clone()));
        }
    }
    let words = |title: &str, words: &str| {
        // Keywords only count from their start.
        let w = if q.contains(' ') { fuzzy::score(&k, words) } else { words.split(' ').filter_map(|w| fuzzy::score(&k, w)).max_by(f32::total_cmp) };
        fuzzy::best(fuzzy::score(&k, title), w.filter(|p| k.len() > 1 && *p > 700.0).map(|p| p * 0.78))
    };
    for (i, p) in pages::PAGES.iter().enumerate() {
        if (s.demo || installed_tools()[i])
            && let Some(v) = words(p.title, p.words)
            && !s.search.apps.iter().any(|a| a.title == p.title)
        {
            let sub = if pages::is_settings(p.target) { "Settings" } else { "Windows" };
            hits.push((
                v * 0.95 + boost(p.target),
                Entry { title: p.title.into(), sub: sub.into(), glyph: p.glyph, kind: Kind::Setting, target: p.target.into(), ..Default::default() },
            ));
        }
    }
    for (t, g, w, id) in actions() {
        if let Some(v) = words(t, w) {
            let sub = if id.starts_with("panel:") { "Topbar" } else { "" };
            hits.push((v * 0.94, Entry { title: t.into(), sub: sub.into(), glyph: g, kind: Kind::Action, target: id, ..Default::default() }));
        }
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.title.len().cmp(&b.1.title.len())));
    let floor = hits.first().map_or(0.0, |h| h.0 * 0.5);
    out.extend(hits.into_iter().filter(|h| h.0 >= floor).take(7).map(|h| h.1));

    // Files found for what was typed before stay as long as they still match.
    if s.cfg.launcher.files {
        out.extend(s.search.results.iter().filter(|e| fuzzy::score(&k, &e.title).is_some_and(|p| p > 500.0)).take(files::MAX).cloned());
    }
    let c = &s.cfg.launcher;
    out.push(Entry { title: q.into(), sub: c.search_name.clone(), glyph: icons::SEARCH, kind: Kind::Web, target: c.search_url.replace("%s", &encode(q)), ..Default::default() });
    out
}

/// The app with this id, or a file path standing in for one.
pub fn app(s: &State, id: &str) -> Option<Entry> {
    s.search.apps.iter().find(|a| a.target.eq_ignore_ascii_case(id) || (!a.path.is_empty() && a.path.eq_ignore_ascii_case(id))).cloned()
}

pub fn demo() -> Search {
    let app = |name: &str, c: [u8; 3]| Entry {
        title: name.into(),
        icon: Some(super::apps::demo_icon(c)),
        target: name.to_lowercase().replace(' ', "-"),
        path: format!("C:\\Apps\\{name}.exe"),
        ..Default::default()
    };
    let mut apps: Vec<Entry> = super::apps::demo()
        .items
        .into_iter()
        .map(|a| Entry { title: a.name, icon: a.icon, kind: Kind::App, path: a.exe.replace('/', "\\"), target: a.id, ..Default::default() })
        .collect();
    apps.extend([
        app("7-Zip", [40, 40, 44]),
        app("Blender", [232, 125, 13]),
        app("Calculator", [70, 78, 96]),
        app("Camera", [90, 100, 120]),
        app("Clock", [58, 110, 190]),
        app("Figma", [162, 89, 255]),
        app("File Explorer", [246, 196, 70]),
        app("Firefox", [255, 120, 50]),
        app("Git Bash", [222, 76, 54]),
        app("Notepad", [90, 170, 220]),
        app("OBS Studio", [48, 46, 49]),
        app("Outlook", [15, 108, 189]),
        app("Paint", [220, 90, 120]),
        app("Photos", [40, 130, 210]),
        app("PowerShell", [40, 86, 145]),
        app("Slack", [97, 31, 105]),
        app("Snipping Tool", [205, 70, 90]),
        app("Steam", [27, 60, 100]),
        app("Visual Studio 2022", [140, 90, 200]),
        app("Zoom", [45, 140, 255]),
    ]);
    apps.sort_by_key(|a| (!a.title.starts_with(|c: char| c.is_ascii_digit()), a.title.to_lowercase()));
    let file = |name: &str, dir: &str, kind: Kind, glyph| Entry {
        title: name.into(),
        sub: dir.into(),
        kind,
        glyph,
        target: format!("{dir}\\{name}"),
        path: format!("{dir}\\{name}"),
        ..Default::default()
    };
    Search {
        apps,
        results: vec![
            file("Budget 2026.xlsx", "~\\Documents\\Finance", Kind::File, icons::FILE),
            file("Budget notes.md", "~\\Documents", Kind::File, icons::FILE),
            file("Photos", "~\\Pictures", Kind::Folder, icons::FOLDER),
            file("Visual identity.pdf", "~\\Documents\\Design\\Brand guidelines and assets\\Final versions for print and web", Kind::File, icons::FILE),
            file("Dashboard mockup.png", "~\\Downloads", Kind::File, icons::PICTURE),
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State::demo(Default::default())
    }
    fn titles(q: &str) -> Vec<String> {
        instant(&state(), q).into_iter().map(|e| e.title).collect()
    }

    #[test]
    fn rows() {
        assert!(titles("").is_empty());
        assert_eq!(titles("18% of 240"), ["43.2", "18% of 240"]);
        assert_eq!(titles("vsc")[0], "Visual Studio Code");
        assert_eq!(titles("msedge")[0], "Microsoft Edge");
        assert_eq!(titles("wifi")[0], "Wi-Fi");
        assert_eq!(titles("blue")[0], "Bluetooth & devices");
        assert_eq!(titles("reboot")[0], "Restart");
        assert_eq!(titles("budget")[0], "Budget 2026.xlsx");
        assert_eq!(titles("zzzz"), ["zzzz"]);
        assert_eq!(titles("github.com"), ["github.com", "github.com"]);
    }
    #[test]
    fn usage_lifts_apps() {
        let mut s = state();
        let first = |s: &State| instant(s, "vis")[0].title.clone();
        let before = first(&s);
        let other = if before == "Visual Studio Code" { "visual-studio-2022" } else { "code" };
        s.search.usage.insert(other.into(), usage::Use { n: 20.0, at: s.now.timestamp() });
        assert_ne!(first(&s), before);
    }
    #[test]
    fn addresses() {
        for (q, want) in [
            ("github.com", Some("https://github.com")),
            ("docs.rs", None),
            ("main.rs", None),
            ("https://docs.rs/x", Some("https://docs.rs/x")),
            ("www.example.zz", Some("https://www.example.zz")),
            ("localhost:3000", Some("http://localhost:3000")),
            ("localhost", None),
            ("example.co.uk/a?b=c", Some("https://example.co.uk/a?b=c")),
            ("3.14", None),
            ("a b.com", None),
            (".com", None),
            ("https://", None),
        ] {
            assert_eq!(address(q).as_deref(), want, "{q}");
        }
    }
    #[test]
    fn web_query_is_escaped() {
        let e = instant(&state(), "c++ & rust é").pop().unwrap();
        assert_eq!(e.target, "https://www.google.com/search?q=c%2B%2B%20%26%20rust%20%C3%A9");
    }
    #[test]
    fn commands() {
        assert_eq!(command("control.exe /name Microsoft.X"), ("control.exe", "/name Microsoft.X"));
        assert_eq!(command("ms-settings:display"), ("ms-settings:display", ""));
        assert_eq!(command("appwiz.cpl"), ("appwiz.cpl", ""));
    }
    #[test]
    fn actions_resolve() {
        for (_, _, _, id) in actions() {
            assert!(Entry { target: id, kind: Kind::Action, ..Default::default() }.act().is_some());
        }
    }
    #[test]
    fn fast_enough() {
        let mut s = state();
        let base = s.search.apps.clone();
        while s.search.apps.len() < 400 {
            s.search.apps.extend(base.iter().cloned());
        }
        let t = std::time::Instant::now();
        for q in ["v", "vs", "vsc", "visual studio", "18% of 240", "spotfy", "days until 24 dec"] {
            instant(&s, q);
        }
        let each = t.elapsed() / 7;
        println!("{each:?} per query");
        assert!(each.as_millis() < 30);
    }
}
