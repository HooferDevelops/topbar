//! Settings, the bar's own menu, and the island while the bar is being edited.
mod widgets;
use super::{Compact, Panel, View};
use crate::bar::edit::{self, SEP};
use crate::config::{self, Config, Edge, Show, Style};
use crate::gfx::{Layer, T, icons};
use crate::platform::{self, hotkey, shell};
use crate::services::update::{self, Status};
use crate::state::State;
use crate::ui::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Page {
    #[default]
    General,
    Look,
    Bar,
    Mods,
    Accounts,
    Clocks,
    Notifications,
    Focus,
    Launcher,
    About,
}

const PAGES: [(Page, &str, &str); 10] = [
    (Page::General, "General", icons::SETTINGS),
    (Page::Look, "Look", "\u{E790}"),
    (Page::Bar, "Bar", "\u{E90E}"),
    (Page::Mods, "Mods", icons::APPS),
    (Page::Accounts, "Accounts", icons::PERSON),
    (Page::Clocks, "Clocks", icons::GLOBE),
    (Page::Notifications, "Notifications", icons::BELL),
    (Page::Focus, "Focus", icons::MOON),
    (Page::Launcher, "Launcher", icons::SEARCH),
    (Page::About, "About", "\u{E946}"),
];

/// Text fields. Each has one place where its value is stored, `commit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Field {
    Name,
    Colour,
    Font,
    City,
    GithubUser,
    GithubToken,
    Calendar,
    Budget,
    EngineName,
    EngineUrl,
}

const ENGINES: [(&str, &str); 7] = [
    ("Google", "https://www.google.com/search?q=%s"),
    ("Bing", "https://www.bing.com/search?q=%s"),
    ("DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("Brave", "https://search.brave.com/search?q=%s"),
    ("Ecosia", "https://www.ecosia.org/search?q=%s"),
    ("Startpage", "https://www.startpage.com/sp/search?query=%s"),
    ("Kagi", "https://kagi.com/search?q=%s"),
];

const ROW: f32 = 41.0;
const LABEL: T = T::new(13.5).medium();
const VALUE: T = T::new(13.0).medium().dim();
const CAPTION: T = T::new(12.5).semibold().dim();
const CHIP: T = T::new(12.5).medium();
/// Chip that a new group separator is taken from.
const SPARE: &str = "+";
/// Lightness and highest chroma offered by the colour picker.
const PICK: (f32, f32) = (0.70, 0.125);
/// Hue at the left edge of the picker.
const HUE0: f32 = 0.35;

#[derive(Default)]
pub struct SettingsView {
    page: Page,
    mods: widgets::Browser,
    /// Page on its way out, and when it was left.
    prev: Option<(Page, f64)>,
    heights: HashMap<Page, f32>,
    cards: HashMap<&'static str, f32>,
    /// Text of the fields being typed in.
    edits: HashMap<Field, String>,
    /// Field to focus next, or the one next to it.
    want: Option<Field>,
    step: isize,
    /// Fields on the page, for the Tab key.
    order: Vec<Field>,
    /// Field whose value was refused, and when.
    refused: Option<(Field, f64)>,
    recording: bool,
    monitors: usize,
    pick: Option<(f32, f32)>,
    chip: Option<Chip>,
    /// Search engine set to "Custom" by hand.
    custom: Rc<Cell<bool>>,
    fonts: Vec<String>,
    font_sel: usize,
    /// Suggestions as last drawn, and the area they were visible in.
    font_rows: (Rect, Vec<(Rect, String)>),
    chip_rows: [Rect; 3],
}

/// A chip being dragged on the Bar page.
struct Chip {
    id: String,
    grab: (f32, f32),
    w: f32,
    /// Left and right without it.
    base: [Vec<String>; 2],
    /// Where it is now: row and index.
    at: (usize, usize),
}

fn placement_labels(edge: Edge) -> [&'static str; 3] {
    if edge.vertical() { ["Top", "Bottom", "Hidden"] } else { ["Left", "Right", "Hidden"] }
}

pub(crate) fn glyph(id: &str, s: &State) -> &'static str {
    match id {
        "ram" => icons::RAM,
        "cpu" => icons::CPU,
        "ai" => icons::ROBOT,
        "status" => icons::CLOUD,
        "apps" => icons::APPS,
        "wallpaper" => icons::PICTURE,
        "github" => "\u{E943}",
        "clocks" => icons::GLOBE,
        "tray" => icons::CHEVRON_DOWN,
        "quick" => "\u{E9E9}",
        _ => s.mods.get(id).map_or("", |w| if w.icon.is_empty() { icons::APP } else { crate::services::mods::glyph(&w.icon) }),
    }
}
fn name<'a>(id: &str, s: &'a State) -> &'a str {
    if id == SPARE {
        return "Gap";
    }
    if let Some(w) = s.mods.get(id) {
        return &w.name;
    }
    crate::bar::IDS.iter().find(|i| i.0 == id).map_or("", |i| i.1)
}

/// Menu for a right click on the bar itself.
pub fn menu() -> Box<Menu> {
    Menu::new(vec![
        Item::new(icons::SETTINGS, "Settings", |ui, _| ui.cmd(Cmd::Open(Panel::Settings))),
        Item::new(icons::EDIT, "Edit bar", edit_bar),
        Item::separator(),
        Item::new(icons::RESTART, "Restart", |ui, _| ui.cmd(Cmd::Restart)),
        Item::new(icons::POWER, "Quit", |ui, _| ui.cmd(Cmd::Quit)),
    ])
}
fn edit_bar(ui: &mut Ui, s: &mut State) {
    s.edit_bar = true;
    ui.cmd(Cmd::Close);
    ui.repaint();
}

// ---- values ----

/// "b8402a", "#B8402A" or "#b42" to "#b8402a".
fn parse_colour(v: &str) -> Option<String> {
    let v = v.trim().trim_start_matches('#').to_lowercase();
    if !v.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match v.len() {
        6 => Some(format!("#{v}")),
        3 => Some(format!("#{}", v.chars().flat_map(|c| [c, c]).collect::<String>())),
        _ => None,
    }
}
fn to_hex(c: Color) -> String {
    let b = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}
fn from_hex(v: &str) -> Option<Color> {
    u32::from_str_radix(v.strip_prefix('#')?, 16).ok().map(hex)
}

/// "5M", "1.5 m", "200k", "5,000,000"; nothing means automatic.
fn parse_tokens(v: &str) -> Option<u64> {
    let v: String = v.to_lowercase().chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
    if v.is_empty() {
        return Some(0);
    }
    let (n, k) = match v.strip_suffix(['k', 'm']) {
        Some(n) => (n, if v.ends_with('k') { 1e3 } else { 1e6 }),
        None => (v.as_str(), 1.0),
    };
    let n = n.parse::<f64>().ok()? * k;
    (n.is_finite() && (0.0..1e15).contains(&n)).then_some(n as u64)
}
fn show_tokens(n: u64) -> String {
    let short = |k: f64, s: &str| format!("{}{s}", (n as f64 / k * 100.0).round() / 100.0);
    match n {
        0 => String::new(),
        1..1000 => n.to_string(),
        1000..1_000_000 => short(1e3, "k"),
        _ => short(1e6, "M"),
    }
}

/// A calendar feed address, with webcal: turned into https:.
fn parse_link(v: &str) -> Option<String> {
    let v = v.trim();
    let v = v.strip_prefix("webcal://").map_or(v.to_string(), |r| format!("https://{r}"));
    let host = v.strip_prefix("https://").or(v.strip_prefix("http://"))?;
    (host.split('/').next()?.contains('.') && !v.contains(char::is_whitespace)).then_some(v)
}
/// Feeds can carry a secret in their path, so only the host is shown.
fn link_host(v: &str) -> &str {
    v.split("//").nth(1).unwrap_or(v).split('/').next().unwrap_or(v)
}

fn parse_engine(v: &str) -> Option<String> {
    let v = v.trim();
    ((v.starts_with("https://") || v.starts_with("http://")) && v.contains("%s")).then(|| v.to_string())
}

/// Names of a shortcut's keys: "alt+space" to ["Alt", "Space"].
fn key_caps(v: &str) -> Vec<String> {
    let cap = |k: &str| match k {
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        "plus" => "+".into(),
        k => k.chars().take(1).flat_map(char::to_uppercase).chain(k.chars().skip(1)).collect(),
    };
    v.split('+').map(str::trim).filter(|k| !k.is_empty()).map(cap).collect()
}
/// Config name of a virtual key; None for modifiers and keys that cannot be used.
fn key_name(vk: u16) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_ascii_lowercase().to_string(),
        0x70..=0x87 => format!("f{}", vk - 0x6F),
        vk::SPACE => "space".into(),
        vk::TAB => "tab".into(),
        vk::ENTER => "enter".into(),
        vk::BACK => "backspace".into(),
        vk::DELETE => "delete".into(),
        0x2D => "insert".into(),
        vk::HOME => "home".into(),
        vk::END => "end".into(),
        vk::PAGE_UP => "pageup".into(),
        vk::PAGE_DOWN => "pagedown".into(),
        vk::UP => "up".into(),
        vk::DOWN => "down".into(),
        vk::LEFT => "left".into(),
        vk::RIGHT => "right".into(),
        // Punctuation, as the keyboard layout has it.
        0xBA..=0xC0 | 0xDB..=0xDF | 0xE2 => match char::from_u32(unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_CHAR) } & 0xFFFF)? {
            '+' => "plus".into(),
            c if c.is_control() || c.is_whitespace() => return None,
            c => c.to_lowercase().to_string(),
        },
        _ => return None,
    })
}
/// A shortcut from a key press; None unless it is safe to take over everywhere.
fn shortcut(k: &Key, win: bool) -> Option<String> {
    let name = key_name(k.vk)?;
    let function = (0x70..=0x87).contains(&k.vk);
    if !(k.ctrl || k.alt || win || function) {
        return None;
    }
    let mods = [(win, "win"), (k.ctrl, "ctrl"), (k.alt, "alt"), (k.shift, "shift")];
    Some(mods.iter().filter(|m| m.0).map(|m| m.1).chain([name.as_str()]).collect::<Vec<_>>().join("+"))
}

/// Installed font families, listed once in the background.
static FONTS: OnceLock<Vec<String>> = OnceLock::new();

fn load_fonts() {
    if FONTS.get().is_some() {
        return;
    }
    crate::services::spawn("fonts", || {
        let _ = FONTS.set(font_names().unwrap_or_default());
        crate::bus::post(|_| {});
    });
}
fn font_names() -> windows::core::Result<Vec<String>> {
    use windows::Win32::Graphics::DirectWrite::*;
    unsafe {
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut c = None;
        dw.GetSystemFontCollection(&mut c, false)?;
        let c = c.ok_or_else(windows::core::Error::empty)?;
        let mut out = vec![];
        for i in 0..c.GetFontFamilyCount() {
            let Ok(names) = c.GetFontFamily(i).and_then(|f| f.GetFamilyNames()) else { continue };
            let (mut at, mut ok) = (0, false.into());
            let _ = names.FindLocaleName(windows::core::w!("en-us"), &mut at, &mut ok);
            let at = if ok.as_bool() { at } else { 0 };
            let mut b = vec![0u16; names.GetStringLength(at)? as usize + 1];
            if names.GetString(at, &mut b).is_ok() {
                b.pop();
                out.push(String::from_utf16_lossy(&b));
            }
        }
        out.sort_by_key(|n| n.to_lowercase());
        out.dedup();
        Ok(out)
    }
}
fn fonts(demo: bool) -> Vec<String> {
    if demo {
        return ["Arial", "Bahnschrift", "Calibri", "Cascadia Mono", "Consolas", "Figtree", "Georgia", "Segoe UI", "Segoe UI Variable Text", "Tahoma", "Verdana"]
            .map(String::from)
            .to_vec();
    }
    FONTS.get().cloned().unwrap_or_default()
}

// ---- controls ----

fn row(ui: &mut Ui, r: &mut Rect, label: &str) -> Rect {
    let mut q = r.cut_top(ROW);
    q.cut_left(ui.text(q, label, LABEL) + 12.0);
    q
}
fn caption(ui: &mut Ui, r: &mut Rect, glyph: &str, label: &str) -> Rect {
    let mut q = r.cut_top(34.0);
    ui.icon(q.cut_left(14.0), glyph, 12.0, white(0.6));
    q.cut_left(8.0);
    q.cut_left(ui.text(q, label, CAPTION) + 12.0);
    q
}
fn switch(ui: &mut Ui, r: &mut Rect, label: &str, mut on: bool, set: impl FnOnce(&mut Config, bool)) {
    let q = row(ui, r, label);
    if ui.toggle(label, q, &mut on) {
        config::update(|c| set(c, on));
    }
}
fn choice(ui: &mut Ui, r: &mut Rect, label: &str, w: f32, items: &[&str], mut sel: usize, set: impl FnOnce(&mut Config, usize)) {
    let q = row(ui, r, label).right_center(w, 28.0);
    if ui.segmented(label, q, items, &mut sel) {
        config::update(|c| set(c, sel));
    }
}
fn center_options(s: &State) -> Vec<(&str, &str)> {
    let c = &s.cfg;
    let mut out = vec![("island", "Island"), ("bar", "Whole bar")];
    for id in c.left.iter().chain(&c.right).map(String::as_str) {
        let enabled = match id {
            "tray" => c.tray,
            "ai" => c.ai.claude || c.ai.codex,
            SEP | SPARE => false,
            _ => crate::services::mods::enabled(c, id),
        };
        let label = name(id, s);
        if enabled && !label.is_empty() && !out.iter().any(|v| v.0 == id) {
            out.push((id, label));
        }
    }
    out
}
fn center_on(ui: &mut Ui, r: &mut Rect, s: &State) {
    let options = center_options(s);
    let selected = options.iter().find(|v| v.0 == s.cfg.center).copied().unwrap_or(options[0]);
    let q = row(ui, r, "Center on");
    let w = (ui.text_w(selected.1, VALUE) + 44.0).clamp(112.0, 264.0);
    let b = q.right_center(ui.spring("center-width", w, Spring::SNAPPY), 30.0);
    let hit = ui.interact("center", b);
    let th = ui.theme;
    ui.fill(b, 10.0, th.card.mix(th.card_hover, hit.hover_t).fade(1.0 - 0.25 * hit.press_t));
    ui.text(rect(b.x + 12.0, b.y, b.w - 42.0, b.h), selected.1, VALUE.color(th.text));
    ui.icon(b.right_center(30.0, 30.0), icons::CHEVRON_DOWN, 9.0, th.dim);
    if hit.clicked {
        let mut items = Vec::new();
        for (i, (id, label)) in options.into_iter().enumerate() {
            if i == 2 {
                items.push(Item::separator());
            }
            let key = id.to_owned();
            items.push(Item::new(glyph(id, s), label, move |_, _| config::update(|c| c.center = key.clone())).checked(id == selected.0));
        }
        ui.cmd(Cmd::Popover(b, Menu::new(items).anchored(b)));
    }
}
/// Minus, value, plus. Returns -1, 0 or 1.
fn stepper(ui: &mut Ui, r: &mut Rect, label: &str, value: &str, w: f32) -> i32 {
    let q = row(ui, r, label).right_center(w, 28.0);
    ui.fill(q, 14.0, ui.theme.card);
    let less = ui.icon_button((label, "-"), q.left_center(28.0, 28.0), "\u{E738}", 10.0, white(0.75)).clicked;
    let more = ui.icon_button((label, "+"), q.right_center(28.0, 28.0), icons::ADD, 10.0, white(0.75)).clicked;
    ui.rolling_text((label, "v"), q, value, T::new(13.0).semibold().center());
    more as i32 - less as i32
}

impl SettingsView {
    /// A card as tall as what `f` cuts from its rect. The height is known from the last frame.
    fn card(&mut self, ui: &mut Ui, area: &mut Rect, key: &'static str, f: impl FnOnce(&mut Self, &mut Ui, &mut Rect)) {
        let known = self.cards.get(key).copied();
        let h = known.map(|h| ui.spring(("card", key), h, Spring::SNAPPY));
        let mut inner = rect(area.x + 14.0, area.y + 4.0, area.w - 28.0, 1e5);
        let moving = h.zip(known).is_some_and(|(h, k)| h != k);
        if let Some(h) = h {
            ui.card(Rect { h, ..*area });
        }
        if moving {
            let clip = Rect { h: h.unwrap_or(0.0), ..*area };
            ui.clip(clip, 12.0, |ui| f(self, ui, &mut inner));
        } else {
            f(self, ui, &mut inner);
        }
        let want = (inner.y - area.y + 4.0).round();
        if known != Some(want) {
            self.cards.insert(key, want);
            ui.repaint();
        }
        area.cut_top(h.unwrap_or(want) + 10.0);
    }

    /// Text field that stores its value on Enter, Tab or when it loses the focus. Esc reverts.
    fn field(&mut self, ui: &mut Ui, f: Field, r: Rect, value: &str, hint: &str) {
        if !ui.enabled() {
            ui.fill(r, 9.0, white(0.055));
            return;
        }
        self.order.push(f);
        let draft = self.edits.remove(&f);
        let was = draft.is_some();
        let mut text = draft.unwrap_or_else(|| value.to_string());
        let mut done = !was;
        if was && ui.key(vk::ESC) {
            text = value.to_string();
            done = true;
            ui.clear_focus();
        }
        let grab = self.want == Some(f);
        if grab {
            self.want = None;
            ui.clear_focus();
            ui.edit_caret_end(f);
        }
        let on = ui.toggle_t((f, "on"), was);
        let bad = self.refused.map_or(0.0, |(g, t)| if g == f { 1.0 - ((ui.time - t) / 0.9) as f32 } else { 0.0 }).clamp(0.0, 1.0);
        if bad > 0.0 {
            ui.repaint();
        }
        let shake = (bad * 30.0).sin() * 4.0 * bad * bad;
        let r = r.offset(shake, 0.0);
        ui.fill(r, 9.0, white(0.055 + 0.035 * on));
        let ring = ui.theme.accent.fade(0.55 * on).mix(ui.theme.bad, bad);
        ui.stroke(r, 9.0, 1.2, ring);
        let o = EditOpts { hint, style: T::new(13.0).medium(), autofocus: grab, password: f == Field::GithubToken };
        let q = ui.text_edit(f, r.inset_xy(10.0, 0.0), &mut text, o);
        if !q.focused {
            if was && !done {
                self.commit(ui.time, f, &text);
                ui.repaint();
            }
            return;
        }
        let tab = [ui.key(vk::TAB), ui.key_with(vk::TAB, false, true, false)];
        if q.submitted || tab[0] || tab[1] {
            if self.commit(ui.time, f, &text) {
                ui.clear_focus();
                // Links are often added in a row.
                if tab[0] || tab[1] || (f == Field::Calendar && !text.trim().is_empty()) {
                    self.want = Some(f);
                    self.step = tab[0] as isize - tab[1] as isize;
                }
            } else {
                self.edits.insert(f, text);
            }
            ui.repaint();
            return;
        }
        self.edits.insert(f, text);
    }

    /// Stores a field's text. False if it makes no sense.
    fn commit(&mut self, now: f64, f: Field, text: &str) -> bool {
        let v = text.trim();
        let ok = match f {
            Field::Name => {
                config::update(|c| c.name = v.into());
                true
            }
            Field::Colour if v.is_empty() => {
                config::update(|c| c.accent = "wallpaper".into());
                true
            }
            Field::Colour => parse_colour(v).map(|h| config::update(|c| c.accent = h)).is_some(),
            Field::Font if v.is_empty() => {
                config::update(|c| c.font.clear());
                true
            }
            Field::Font => match self.fonts.iter().find(|n| n.eq_ignore_ascii_case(v)) {
                Some(n) => {
                    config::update(|c| c.font = n.clone());
                    true
                }
                None => false,
            },
            Field::City => {
                config::update(|c| {
                    if c.weather.city != v {
                        c.weather = config::WeatherCfg { city: v.into(), ..Default::default() };
                    }
                });
                true
            }
            Field::GithubUser => {
                let user = v.trim_start_matches('@').rsplit('/').next().unwrap_or("");
                config::update(|c| c.github.user = user.into());
                true
            }
            Field::GithubToken => {
                config::update(|c| c.github.token = v.into());
                true
            }
            Field::Calendar if v.is_empty() => true,
            Field::Calendar => match parse_link(v) {
                Some(l) => {
                    config::update(|c| {
                        if !c.calendar.ics.contains(&l) {
                            c.calendar.ics.push(l);
                        }
                    });
                    true
                }
                None => false,
            },
            Field::Budget => parse_tokens(v).map(|n| config::update(|c| c.ai.claude_budget = n)).is_some(),
            Field::EngineName => {
                config::update(|c| c.launcher.search_name = if v.is_empty() { "Web".into() } else { v.into() });
                true
            }
            Field::EngineUrl => parse_engine(v).map(|u| config::update(|c| c.launcher.search_url = u)).is_some(),
        };
        if !ok {
            self.refused = Some((f, now));
        }
        ok
    }
}

impl View for SettingsView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (560.0, (self.heights.get(&self.page).copied().unwrap_or(568.0) + 72.0).clamp(76.0 + PAGES.len() as f32 * 40.0, 640.0))
    }
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        super::ai::check_connection();
        self.monitors = if s.demo {
            2
        } else {
            load_fonts();
            use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};
            unsafe { GetSystemMetrics(SM_CMONITORS) }.max(1) as usize
        };
        self.custom.set(false);
        self.edits.clear();
        self.chip = None;
    }
    fn close(&mut self, s: &mut State) {
        for (f, v) in std::mem::take(&mut self.edits) {
            self.commit(s.time, f, &v);
        }
        self.record(false, s.demo);
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if std::mem::take(&mut s.return_to_mods) {
            self.page = Page::Mods;
            self.mods = Default::default();
        }
        let bottom = r.bottom() - 10.0;
        let mut r = r.inset(super::PAD);
        let at = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        super::header(ui, &mut r, PAGES[at].1);
        r.h = bottom - r.y;

        let rail = r.cut_left(36.0).offset(-2.0, 0.0);
        r.cut_left(16.0);
        let y = ui.spring("rail", at as f32 * 40.0, Spring::SNAPPY);
        ui.fill(rect(rail.x, rail.y + y, 36.0, 36.0), 10.0, white(0.11));
        let mut to = at;
        for (i, (_, _, glyph)) in PAGES.iter().enumerate() {
            let b = rect(rail.x, rail.y + i as f32 * 40.0, 36.0, 36.0);
            let q = ui.interact(("rail", i), b);
            let on = ui.toggle_t(("rail", i, "on"), i == at);
            ui.fill(b, 10.0, white(0.06 * q.hover_t * (1.0 - on)));
            let c = white(0.55 + 0.25 * q.hover_t).mix(ui.theme.accent, on);
            ui.icon(b, glyph, 15.0 * (1.0 - 0.08 * q.press_t), c);
            if q.clicked {
                to = i;
            }
        }

        if let Some((page, left)) = self.prev {
            let k = 1.0 - ((ui.time - left) / 0.09) as f32;
            if k > 0.0 && ui.enabled() {
                ui.set_disabled(true);
                ui.layer(Layer { opacity: k, blur: (1.0 - k) * 5.0, ..Default::default() }, |ui| self.page(page, ui, r, s));
                ui.set_disabled(false);
                ui.repaint();
            } else {
                self.prev = None;
            }
        }
        self.order.clear();
        let k = ui.spring_from(("page", self.page), 0.0, 1.0, Spring { response: 0.30, damping: 1.0 }).clamp(0.0, 1.0);
        ui.layer(Layer { opacity: k, blur: (1.0 - k) * 5.0, offset: (0.0, (1.0 - k) * 8.0), ..Default::default() }, |ui| self.page(self.page, ui, r, s));

        if let (step @ (-1 | 1), Some(f)) = (std::mem::take(&mut self.step), self.want) {
            let n = self.order.len() as isize;
            let i = self.order.iter().position(|o| *o == f).unwrap_or(0) as isize;
            self.want = self.order.get((i + step).rem_euclid(n.max(1)) as usize).copied();
        }
        if !ui.has_text_focus() && self.want.is_none() {
            if ui.key(vk::TAB) {
                self.want = self.order.first().copied();
                ui.repaint();
            }
            if ui.key(vk::DOWN) {
                to = (at + 1).min(PAGES.len() - 1);
            }
            if ui.key(vk::UP) {
                to = at.saturating_sub(1);
            }
        }
        if to != at {
            self.prev = Some((self.page, ui.time));
            self.page = PAGES[to].0;
            ui.scroll_to(("scroll", self.page), 0.0, 0.0, 0.0);
            ui.repaint();
        }
    }
}

/// The island while the bar is being edited: a button to add pills, and Done.
pub struct EditCompact;

impl Compact for EditCompact {
    fn side_height(&self) -> Option<f32> {
        Some(44.0)
    }
    fn active(&self, s: &State) -> bool {
        s.edit_bar
    }
    fn width(&mut self, _ui: &mut Ui, s: &State) -> f32 {
        if edit::hidden(&s.cfg, &s.mods).is_empty() { 80.0 } else { 112.0 }
    }
    fn height(&self) -> f32 {
        crate::bar::H
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        // Keeps clicks beside the buttons from opening a panel.
        ui.interact("edit", r);
        let hidden = edit::hidden(&s.cfg, &s.mods);
        let vertical = s.cfg.edge.vertical();
        let mut q = if vertical { r.center(48.0, 24.0) } else { r.inset(4.0) };
        let done = if vertical {
            let w = ui.spring("done-width", if hidden.is_empty() { 48.0 } else { 24.0 }, Spring::SNAPPY);
            ui.icon_button("done", q.right_center(w, 24.0), icons::CHECK, 13.0, ui.theme.accent).clicked
        } else {
            ui.button("done", q.cut_right(72.0), "Done", true)
        };
        if done {
            s.edit_bar = false;
        }
        if !hidden.is_empty() {
            let b = q.left_center(q.h, q.h);
            if ui.icon_button("add", b, icons::ADD, 12.0, ui.theme.text).clicked {
                let items = hidden
                    .into_iter()
                    .map(|id| {
                        let key = id.to_owned();
                        Item::new(glyph(id, s), name(id, s), move |_, _| edit::add(&key))
                    })
                    .collect();
                ui.cmd(Cmd::Popover(r, Menu::new(items)));
            }
        }
    }
}

// ---- pages ----

impl SettingsView {
    fn page(&mut self, page: Page, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut h = self.heights.get(&page).copied().unwrap_or(0.0);
        ui.scroll(("scroll", page), r, h, |ui, c| {
            let mut a = Rect { h: 1e5, ..c };
            self.draw(page, ui, &mut a, s);
            h = (a.y - c.y).round();
        });
        if self.heights.insert(page, h) != Some(h) {
            ui.repaint();
        }
    }
    fn draw(&mut self, page: Page, ui: &mut Ui, a: &mut Rect, s: &mut State) {
        match page {
            Page::General => self.general(ui, a, s),
            Page::Look => self.look(ui, a, s),
            Page::Bar => self.bar(ui, a, s),
            Page::Mods => self.mods.ui(ui, a, s),
            Page::Accounts => self.accounts(ui, a, s),
            Page::Clocks => self.clocks(ui, a),
            Page::Notifications => self.notifications(ui, a, s),
            Page::Focus => self.focus(ui, a),
            Page::Launcher => self.launcher(ui, a),
            Page::About => self.about(ui, a, s),
        }
    }

    fn general(&mut self, ui: &mut Ui, a: &mut Rect, s: &State) {
        let c = config::get();
        self.card(ui, a, "you", |v, ui, r| {
            let q = row(ui, r, "Name").right_center(200.0, 30.0);
            let hint = s.user.name.clone();
            v.field(ui, Field::Name, q, &c.name, &hint);
            switch(ui, r, "24-hour clock", c.time_24h, |c, on| c.time_24h = on);
            choice(ui, r, "Temperature", 110.0, &["°C", "°F"], !c.celsius as usize, |c, i| c.celsius = i == 0);
            choice(ui, r, "Week starts", 130.0, &["Sun", "Mon"], c.week_start as usize, |c, i| c.week_start = i as u8);
        });
        let monitors = self.monitors.max(c.monitor + 1).min(6);
        self.card(ui, a, "screen", |_, ui, r| {
            if monitors > 1 {
                let n = &["1", "2", "3", "4", "5", "6"][..monitors];
                choice(ui, r, "Monitor", 44.0 * monitors as f32, n, c.monitor, |c, i| c.monitor = i);
            }
            const EDGES: [Edge; 4] = [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right];
            let sel = EDGES.iter().position(|&edge| edge == c.edge).unwrap_or(0);
            choice(ui, r, "Bar position", 264.0, &["Top", "Bottom", "Left", "Right"], sel, |c, i| c.edge = EDGES[i]);
            center_on(ui, r, s);
            let d = stepper(ui, r, "Scale", &format!("{:.0}%", c.scale * 100.0), 124.0);
            if d != 0 {
                let v = ((c.scale * 20.0).round() + d as f32) / 20.0;
                config::update(|c| c.scale = v.clamp(0.7, 2.0));
            }
        });
        self.card(ui, a, "show", |_, ui, r| {
            const SHOW: [Show; 3] = [Show::Auto, Show::Always, Show::Hover];
            let sel = SHOW.iter().position(|s| *s == c.show).unwrap_or(0);
            choice(ui, r, "Show bar", 230.0, &["Auto", "Always", "On hover"], sel, |c, i| c.show = SHOW[i]);
            if c.show == Show::Always {
                switch(ui, r, "Reserve space", c.reserve_space, |c, on| c.reserve_space = on);
                switch(ui, r, "Hide in fullscreen", c.hide_in_fullscreen, |c, on| c.hide_in_fullscreen = on);
            }
            if c.show != Show::Always || c.hide_in_fullscreen {
                switch(ui, r, "Swipe or hold at bar edge", c.touch_reveal, |c, on| c.touch_reveal = on);
            }
        });
        self.card(ui, a, "windows", |_, ui, r| {
            switch(ui, r, "Hide Windows taskbar", c.hide_taskbar, |c, on| c.hide_taskbar = on);
            switch(ui, r, "Windows key opens launcher", c.win_key, |c, on| c.win_key = on);
            switch(ui, r, "Tray icons", c.tray, |c, on| c.tray = on);
            switch(ui, r, "Start with Windows", c.autostart, |c, on| c.autostart = on);
        });
        self.card(ui, a, "keys", |v, ui, r| {
            let q = row(ui, r, "Launcher shortcut");
            v.recorder(ui, q, &c.hotkey, s.demo);
        });
    }

    /// Shows a shortcut as key caps; records a new one after a click.
    fn recorder(&mut self, ui: &mut Ui, r: Rect, value: &str, demo: bool) {
        const CAP: T = T::new(12.5).semibold();
        let caps = key_caps(value);
        let widths: Vec<f32> = caps.iter().map(|k| (ui.text_w(k, CAP) + 16.0).max(26.0)).collect();
        let w = if self.recording {
            150.0
        } else if caps.is_empty() {
            64.0
        } else {
            widths.iter().sum::<f32>() + 5.0 * (caps.len() - 1) as f32 + 10.0
        };
        let w = ui.spring("shortcut-w", w, Spring::SNAPPY);
        let b = r.right_center(w, 32.0);
        let q = ui.interact("shortcut", b);
        let on = ui.toggle_t("recording", self.recording);
        ui.fill(b, 10.0, white(0.055 + 0.04 * q.hover_t));
        ui.stroke(b, 10.0, 1.2, ui.theme.accent.fade(0.55 * on));
        if self.recording {
            let pulse = white(0.45 + 0.25 * (ui.time * 4.0).sin() as f32);
            ui.text(Rect { w: b.w - 28.0, ..b }, "Press keys", CAP.center().color(pulse));
            ui.repaint();
            let clear = ui.icon_button("shortcut-clear", b.right_center(32.0, 28.0).center(24.0, 24.0), icons::CLOSE, 9.0, white(0.7));
            if clear.clicked {
                self.set_shortcut(String::new(), demo);
            } else if ui.input.pressed[0] && !q.hovered && !clear.hovered {
                self.record(false, demo);
            }
            ui.input.text.clear();
            for k in std::mem::take(&mut ui.input.keys) {
                let plain = !(k.ctrl || k.alt || k.shift);
                match k.vk {
                    vk::ESC if plain => self.record(false, demo),
                    vk::BACK | vk::DELETE if plain => self.set_shortcut(String::new(), demo),
                    _ => {
                        let win = !demo && unsafe { [0x5B, 0x5C].iter().any(|k| windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(*k) < 0) };
                        if let Some(v) = shortcut(&k, win) {
                            self.set_shortcut(v, demo);
                        }
                    }
                }
            }
            return;
        }
        if caps.is_empty() {
            ui.text(b, "None", CAP.center().dim());
        } else {
            ui.clip(b, 10.0, |ui| {
                let mut x = b.right() - 5.0 - widths.iter().sum::<f32>() - 5.0 * (caps.len() - 1) as f32;
                for (k, w) in caps.iter().zip(&widths) {
                    let c = rect(x, b.cy() - 11.0, *w, 22.0);
                    ui.fill(c, 6.0, white(0.13));
                    ui.text(c, k, CAP.center());
                    x += w + 5.0;
                }
            });
        }
        if q.clicked {
            ui.clear_focus();
            self.record(true, demo);
            ui.repaint();
        }
    }
    fn set_shortcut(&mut self, v: String, demo: bool) {
        config::update(|c| c.hotkey = v);
        self.record(false, demo);
    }
    /// While recording, the bar's own shortcuts are off so that they can be typed.
    fn record(&mut self, on: bool, demo: bool) {
        if std::mem::replace(&mut self.recording, on) == on || demo {
            return;
        }
        if let Some(h) = platform::main_window() {
            if on { hotkey::stop(h) } else { hotkey::apply(h) }
        }
    }

    fn look(&mut self, ui: &mut Ui, a: &mut Rect, s: &State) {
        let c = config::get();
        if self.fonts.is_empty() {
            self.fonts = fonts(s.demo);
        }
        let auto = c.accent == "wallpaper" || from_hex(&c.accent).is_none();
        let colour = from_hex(&c.accent).or(s.wallpaper.color).unwrap_or(hex(0xB8402A));
        self.card(ui, a, "accent", |v, ui, r| {
            let q = row(ui, r, "Accent");
            let shown = if auto { String::new() } else { c.accent.to_uppercase() };
            v.field(ui, Field::Colour, q.right_center(110.0, 30.0), &shown, "Wallpaper");
            v.swatches(ui, r.cut_top(40.0), &c.accent, auto, s);
            v.picker(ui, r.cut_top(118.0).inset_xy(0.0, 6.0), colour);
            r.cut_top(8.0);
        });
        self.card(ui, a, "surface", |v, ui, r| {
            let glass = c.style == Style::Glass;
            choice(ui, r, "Style", 150.0, &["Glass", "Solid"], !glass as usize, |c, i| c.style = if i == 0 { Style::Glass } else { Style::Solid });
            let (name, value, low) = if glass { ("Tint", c.tint, 0.0) } else { ("Opacity", c.opacity, 0.3) };
            let mut q = row(ui, r, name);
            let n = q.cut_right(44.0);
            ui.text(n, &format!("{:.0}%", value * 100.0), VALUE.tabular().right());
            q.cut_right(6.0);
            let mut o = (value - low) / (1.0 - low);
            if ui.slider(name, q.right_center(230.0, 24.0), &mut o) {
                let o = ((low + (1.0 - low) * o) * 100.0).round() / 100.0;
                config::update(|c| if glass { c.tint = o } else { c.opacity = o });
            }
            if glass {
                switch(ui, r, "Visible in screenshots", c.in_screenshots, |c, on| c.in_screenshots = on);
            }
            v.font(ui, r, &c.font);
        });
    }

    fn swatches(&mut self, ui: &mut Ui, r: Rect, accent: &str, auto: bool, s: &State) {
        let hues = [0.50, 0.95, 1.40, 2.10, 2.70, 3.40, 4.20, 4.85, 5.40, 5.95];
        let colours: Vec<Color> = hues.iter().map(|h| Color::from_oklch(PICK.0, PICK.1, *h)).chain([Color::from_oklch(PICK.0, 0.0, 0.0)]).collect();
        let n = colours.len() + 1;
        let gap = (r.w - 26.0 * n as f32) / (n - 1) as f32;
        for i in 0..n {
            let b = rect(r.x + i as f32 * (26.0 + gap), r.cy() - 13.0, 26.0, 26.0);
            let q = ui.interact(("swatch", i), b);
            let value = if i == 0 { "wallpaper".to_string() } else { to_hex(colours[i - 1]) };
            let t = ui.toggle_t(("swatch", i, "on"), if i == 0 { auto } else { accent.eq_ignore_ascii_case(&value) });
            let d = 22.0 + 2.0 * q.hover_t - 5.0 * t - 1.5 * q.press_t;
            let dot = b.center(d, d);
            if i > 0 {
                ui.circle(b.cx(), b.cy(), d * 0.5, colours[i - 1]);
            } else if let Some(img) = &s.wallpaper.thumb {
                ui.image(img, dot, d * 0.5, 1.0);
            } else {
                ui.circle(b.cx(), b.cy(), d * 0.5, s.wallpaper.color.unwrap_or(white(0.2)));
                ui.icon(b, icons::PICTURE, 10.0, white(0.9));
            }
            ui.circle_stroke(b.cx(), b.cy(), 12.0, 1.6, white(0.92 * t));
            if q.clicked {
                config::update(|c| c.accent = value);
            }
        }
    }

    /// Hue across, colourfulness down.
    fn picker(&mut self, ui: &mut Ui, r: Rect, colour: Color) {
        let tau = std::f32::consts::TAU;
        let q = ui.interact("picker", r);
        if q.held
            && let Some((x, y)) = ui.input.mouse
        {
            let at = (((x - r.x) / r.w).clamp(0.0, 0.999), ((y - r.y) / r.h).clamp(0.0, 1.0));
            if self.pick != Some(at) {
                self.pick = Some(at);
                let h = to_hex(Color::from_oklch(PICK.0, PICK.1 * (1.0 - at.1), HUE0 + at.0 * tau));
                config::update(|c| c.accent = h);
            }
        } else {
            self.pick = None;
        }
        let stops: Vec<_> = (0..=16).map(|i| i as f32 / 16.0).map(|t| (t, Color::from_oklch(PICK.0, PICK.1, HUE0 + t * tau))).collect();
        ui.fill_gradient(r, 10.0, (r.x, 0.0), (r.right(), 0.0), &stops);
        let grey = Color::from_oklch(PICK.0, 0.0, 0.0);
        ui.fill_gradient(r, 10.0, (0.0, r.y), (0.0, r.bottom()), &[(0.0, grey.alpha(0.0)), (1.0, grey)]);
        let (_, ch, h) = colour.to_oklch();
        let (u, v) = self.pick.unwrap_or((((h - HUE0) / tau).rem_euclid(1.0), 1.0 - (ch / PICK.1).min(1.0)));
        let fast = Spring { response: if q.held { 0.05 } else { 0.25 }, damping: 1.0 };
        let (u, v) = (ui.spring("pick-x", u, fast), ui.spring("pick-y", v, fast));
        let (x, y) = (lerp(r.x + 9.0, r.right() - 9.0, u), lerp(r.y + 9.0, r.bottom() - 9.0, v));
        let k = 8.0 + q.hover_t + 1.5 * q.press_t;
        ui.circle(x, y, k + 1.0, black(0.25));
        ui.circle(x, y, k, white(1.0));
        ui.circle(x, y, k - 2.5, Color::from_oklch(PICK.0, PICK.1 * (1.0 - v), HUE0 + u * tau));
    }

    fn font(&mut self, ui: &mut Ui, r: &mut Rect, value: &str) {
        const LINE: f32 = 30.0;
        let typing = self.edits.contains_key(&Field::Font);
        // Taken before the field sees the press and gives up the focus.
        if typing
            && ui.enabled()
            && ui.input.pressed[0]
            && let Some((x, y)) = ui.input.mouse
            && self.font_rows.0.contains(x, y)
            && let Some(n) = self.font_rows.1.iter().find(|f| f.0.contains(x, y)).map(|f| f.1.clone())
        {
            self.edits.remove(&Field::Font);
            ui.clear_focus();
            self.commit(ui.time, Field::Font, &n);
        }
        let draft = self.edits.get(&Field::Font).cloned();
        let found: Vec<String> = match &draft {
            // Everything while the text is still the current font.
            Some(d) if d.trim().is_empty() || d == value => self.fonts.clone(),
            Some(d) => self.fonts.iter().filter(|f| f.to_lowercase().contains(&d.trim().to_lowercase())).cloned().collect(),
            None => vec![],
        };
        let n = found.len();
        if draft.is_some() && ui.enabled() && n > 0 {
            let old = self.font_sel;
            if ui.key(vk::DOWN) {
                self.font_sel = (self.font_sel + 1).min(n);
            }
            if ui.key(vk::UP) {
                self.font_sel = self.font_sel.saturating_sub(1);
            }
            if old != self.font_sel && self.font_sel > 0 {
                ui.scroll_to("fonts", LINE * 6.0, (self.font_sel - 1) as f32 * LINE, LINE);
            }
            // Enter takes the highlighted one, or the only one left.
            let pick = if n == 1 { 1 } else { self.font_sel.min(n) };
            if pick > 0 && ui.key(vk::ENTER) {
                self.edits.insert(Field::Font, found[pick - 1].clone());
                ui.input.keys.push(Key { vk: vk::ENTER, ctrl: false, shift: false, alt: false });
            }
        }
        let before = draft;
        let q = row(ui, r, "Font").right_center(230.0, 30.0);
        let hint = ui.text.family.clone();
        self.field(ui, Field::Font, q, value, &hint);
        if self.edits.get(&Field::Font) != before.as_ref() {
            self.font_sel = 0;
        }
        self.font_rows.1.clear();
        if self.edits.contains_key(&Field::Font) && n > 0 {
            let list = r.cut_top(LINE * n.min(6) as f32);
            r.cut_top(6.0);
            self.font_rows.0 = list;
            let sel = self.font_sel;
            let rows = &mut self.font_rows.1;
            ui.scroll("fonts", list, LINE * n as f32, |ui, c| {
                for (i, name) in found.iter().enumerate() {
                    let l = rect(c.x, c.y + i as f32 * LINE, c.w, LINE);
                    if l.bottom() < list.y || l.y > list.bottom() {
                        continue;
                    }
                    let q = ui.interact(("font", i), l);
                    let t = ui.toggle_t(("font", i, "on"), sel == i + 1).max(q.hover_t * 0.7);
                    ui.fill(l, 8.0, white(0.09 * t));
                    let mut l2 = l.inset_xy(10.0, 0.0);
                    if name == value {
                        let a = ui.theme.accent;
                        ui.icon(l2.cut_right(16.0), icons::CHECK, 11.0, a);
                    }
                    ui.text(l2, name, T::new(13.0).medium());
                    rows.push((l, name.clone()));
                }
            });
        }
    }

    fn bar(&mut self, ui: &mut Ui, a: &mut Rect, s: &mut State) {
        const LINE: f32 = 36.0;
        let width = |ui: &mut Ui, id: &str| if id == SEP { 16.0 } else { 12.0 + 14.0 + 7.0 + ui.text_w(name(id, s), CHIP) + 12.0 };
        // Left to right, wrapping.
        let flow = |ui: &mut Ui, ids: &[String], w: f32| {
            let (mut x, mut y) = (0.0, 0.0);
            ids.iter()
                .map(|id| {
                    let cw = width(ui, id);
                    if x > 0.0 && x + cw > w {
                        (x, y) = (0.0, y + LINE);
                    }
                    x += cw + 6.0;
                    rect(x - cw - 6.0, y + 3.0, cw, 30.0)
                })
                .collect::<Vec<_>>()
        };
        let lines = |f: &[Rect]| f.last().map_or(LINE, |l| l.y - 3.0 + LINE);
        let mouse = ui.input.mouse.unwrap_or_default();
        let live = ui.enabled();

        if let Some(mut d) = self.chip.take() {
            if ui.input.down[0] && live {
                let (cx, cy) = (mouse.0 - d.grab.0 + d.w * 0.5, mouse.1 - d.grab.1 + 15.0);
                let far = |r: &Rect| (r.y - cy).max(cy - r.bottom()).max(0.0);
                let k = (0..3).min_by(|a, b| far(&self.chip_rows[*a]).total_cmp(&far(&self.chip_rows[*b]))).unwrap_or(0);
                let mut sides = d.base.clone();
                let mut i = 0;
                if k < 2 {
                    let o = self.chip_rows[k];
                    let at = flow(ui, &d.base[k], o.w);
                    let line = ((cy - o.y) / LINE).floor().clamp(0.0, lines(&at) / LINE - 1.0) * LINE + 3.0;
                    i = at.iter().position(|c| c.y > line || c.y == line && o.x + c.cx() > cx).unwrap_or(at.len());
                    sides[k].insert(i, d.id.clone());
                }
                let [l, r] = sides;
                edit::store(l, r);
                d.at = (k, i);
                self.chip = Some(d);
            } else {
                let c = config::get();
                let (mut l, mut r) = (c.left.clone(), c.right.clone());
                edit::tidy(&mut l);
                edit::tidy(&mut r);
                edit::store(l, r);
            }
            ui.repaint();
        }
        let c = config::get();
        let known = |v: &[String]| v.iter().filter(|i| *i == SEP || !name(i, s).is_empty()).cloned().collect::<Vec<_>>();
        let mut rows = [known(&c.left), known(&c.right), edit::hidden(&c, &s.mods).into_iter().map(String::from).collect()];
        rows[2].push(SPARE.into());
        if let Some(d) = &mut self.chip
            && d.at.0 == 2
        {
            let id = if d.id == SEP { SPARE } else { &d.id };
            d.at.1 = rows[2].iter().position(|i| i == id).unwrap_or(0);
        }

        let origin = (a.x, a.y);
        let mut places: Vec<(usize, usize, Rect)> = vec![];
        let arrows = if c.edge.vertical() { [icons::CHEVRON_UP, icons::CHEVRON_DOWN] } else { ["\u{E8E4}", "\u{E8E2}"] };
        let glyphs = [arrows[0], arrows[1], "\u{ED1A}"];
        for (k, label) in placement_labels(c.edge).into_iter().enumerate() {
            let f = flow(ui, &rows[k], a.w - 28.0);
            let h = lines(&f);
            let top = a.y;
            self.card(ui, a, ["left", "right", "hidden"][k], |v, ui, r| {
                caption(ui, r, glyphs[k], label);
                v.chip_rows[k] = r.cut_top(h);
                r.cut_top(6.0);
            });
            places.extend(f.iter().enumerate().map(|(i, q)| (k, i, q.offset(14.0, top - origin.1 + 38.0))));
        }
        let mut seps = 0;
        let mut top = None;
        for (k, i, q) in places {
            let up = self.chip.as_ref().is_some_and(|d| d.at == (k, i));
            let id = if up { self.chip.as_ref().map_or_else(String::new, |d| d.id.clone()) } else { rows[k][i].clone() };
            let key = if id != SEP {
                (id.clone(), 0)
            } else if up {
                (id.clone(), usize::MAX)
            } else {
                seps += 1;
                (id.clone(), k * 100 + seps)
            };
            let goal = match &self.chip {
                Some(d) if up => q.offset(mouse.0 - d.grab.0 - origin.0 - q.x, mouse.1 - d.grab.1 - origin.1 - q.y),
                _ => q,
            };
            let sp = if up { Spring { response: 0.06, damping: 1.0 } } else { Spring::SNAPPY };
            let w = self.chip.as_ref().filter(|_| up).map_or(q.w, |d| d.w);
            let r = rect(origin.0 + ui.spring((&key, "x"), goal.x, sp), origin.1 + ui.spring((&key, "y"), goal.y, sp), w, q.h);
            if up {
                ui.fill(q.offset(origin.0, origin.1), 10.0, white(0.04));
                top = Some((id, r));
                continue;
            }
            let g = ui.interact(("chip", &key), r);
            chip(ui, r, &id, g.hover_t, 0.0, k == 2, s);
            if g.held && self.chip.is_none() && g.drag.0.hypot(g.drag.1) > 3.0 {
                let mut base = [c.left.clone(), c.right.clone()];
                if k < 2 {
                    base[k] = rows[k].clone();
                    base[k].remove(i);
                }
                let mut d = Chip { id, grab: (mouse.0 - g.drag.0 - r.x, mouse.1 - g.drag.1 - r.y), w: r.w, base, at: (k, i) };
                if d.id == SPARE {
                    (d.id, d.w, d.grab.0) = (SEP.into(), 16.0, 8.0);
                }
                self.chip = Some(d);
                ui.repaint();
            }
        }
        a.cut_top(2.0);
        let b = a.cut_top(36.0).cols(2, 10.0);
        if ui.button("edit", b[0], "Edit on bar", false) {
            edit_bar(ui, s);
        }
        if ui.button("reset", b[1], "Reset", false) {
            let d = Config::default();
            edit::store(d.left, d.right);
        }
        a.cut_top(10.0);
        let lift = ui.toggle_t("chip-lift", top.is_some());
        if let Some((id, r)) = top {
            chip(ui, r, &id, 1.0, lift, false, s);
        }
    }

    fn accounts(&mut self, ui: &mut Ui, a: &mut Rect, s: &State) {
        let c = config::get();
        self.card(ui, a, "weather", |v, ui, r| {
            caption(ui, r, icons::CLOUD, "Weather");
            let q = row(ui, r, "City").right_center(230.0, 30.0);
            v.field(ui, Field::City, q, &c.weather.city, if s.weather.place.is_empty() { "Automatic" } else { &s.weather.place });
        });
        self.card(ui, a, "github", |v, ui, r| {
            caption(ui, r, "\u{E943}", "GitHub");
            let q = row(ui, r, "User").right_center(230.0, 30.0);
            v.field(ui, Field::GithubUser, q, &c.github.user, "");
            let q = row(ui, r, "Token").right_center(230.0, 30.0);
            v.field(ui, Field::GithubToken, q, &c.github.token, "Optional");
        });
        self.card(ui, a, "calendars", |v, ui, r| {
            caption(ui, r, icons::CALENDAR, "Calendars");
            for (i, l) in c.calendar.ics.iter().enumerate() {
                let q = r.cut_top(36.0);
                if list_row(ui, ("feed", i), q, icons::LINK, link_host(l), "") {
                    let l = l.clone();
                    config::update(move |c| c.calendar.ics.retain(|x| *x != l));
                }
            }
            let q = r.cut_top(ROW);
            v.field(ui, Field::Calendar, q.center(q.w, 30.0), "", "Add iCal link");
        });
        self.card(ui, a, "ai", |v, ui, r| {
            caption(ui, r, icons::ROBOT, "AI usage");
            switch(ui, r, "Claude", c.ai.claude, |c, on| c.ai.claude = on);
            switch(ui, r, "Codex", c.ai.codex, |c, on| c.ai.codex = on);
            if c.ai.claude {
                let mut q = row(ui, r, "Claude Desktop sync");
                let mut enabled = c.ai.claude_desktop;
                if ui.toggle("desktop_sync", q.cut_right(50.0), &mut enabled) {
                    config::update(|c| c.ai.claude_desktop = enabled);
                }
                if enabled {
                    super::ai::desktop_status(ui, q, s);
                }
            }
            let q = row(ui, r, "Claude Code status line");
            super::ai::connection_button(ui, q, s.ai.connection, true);
            let q = row(ui, r, "Claude budget").right_center(110.0, 30.0);
            v.field(ui, Field::Budget, q, &show_tokens(c.ai.claude_budget), "Automatic");
        });
    }

    fn clocks(&mut self, ui: &mut Ui, a: &mut Rect) {
        let c = config::get();
        self.card(ui, a, "clocks", |_, ui, r| {
            r.cut_top(3.0);
            if c.clocks.is_empty() {
                ui.text(r.cut_top(56.0), "None", VALUE.center());
            }
            for (i, k) in c.clocks.iter().enumerate() {
                let q = r.cut_top(38.0);
                if list_row(ui, ("clock", i), q, icons::GLOBE, &k.label, &k.zone.replace('_', " ")) {
                    config::update(|c| {
                        if i < c.clocks.len() {
                            c.clocks.remove(i);
                        }
                    });
                }
            }
            r.cut_top(3.0);
        });
        a.cut_top(2.0);
        if ui.button("clocks", a.cut_top(36.0), "Add", false) {
            ui.cmd(Cmd::Open(Panel::Clocks));
        }
        a.cut_top(10.0);
    }

    fn notifications(&mut self, ui: &mut Ui, a: &mut Rect, s: &State) {
        let c = config::get();
        self.card(ui, a, "notes", |_, ui, r| {
            switch(ui, r, "Popups", c.notifications.popups, |c, on| c.notifications.popups = on);
            switch(ui, r, "Login codes", c.notifications.codes, |c, on| c.notifications.codes = on);
            switch(ui, r, "Copy codes", c.notifications.copy_codes, |c, on| c.notifications.copy_codes = on);
        });
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        // Muted ones, and those that have sent something.
        let mut apps: Vec<(String, Option<crate::gfx::Image>)> = c.notifications.muted_apps.iter().map(|a| (a.clone(), None)).collect();
        for n in &s.notes.items {
            match apps.iter_mut().find(|a| same(&a.0, &n.app)) {
                Some(a) => a.1 = a.1.take().or(n.icon.clone()),
                None if !n.app.is_empty() => apps.push((n.app.clone(), n.icon.clone())),
                None => {}
            }
        }
        apps.sort_by_key(|a| a.0.to_lowercase());
        if apps.is_empty() {
            return;
        }
        self.card(ui, a, "apps", |_, ui, r| {
            caption(ui, r, icons::APPS, "Apps");
            for (app, icon) in &apps {
                let mut q = r.cut_top(38.0);
                let g = q.cut_left(18.0);
                match icon {
                    Some(i) => ui.image_fit(i, g.center(18.0, 18.0), 1.0),
                    None => ui.icon(g, icons::BELL, 13.0, white(0.6)),
                }
                q.cut_left(10.0);
                let mut on = !c.notifications.muted_apps.iter().any(|a| same(a, app));
                ui.text(Rect { w: q.w - 50.0, ..q }, app, LABEL);
                if ui.toggle(("app", app), q, &mut on) {
                    config::update(|c| {
                        c.notifications.muted_apps.retain(|a| !same(a, app));
                        if !on {
                            c.notifications.muted_apps.push(app.clone());
                        }
                    });
                }
            }
        });
    }

    fn focus(&mut self, ui: &mut Ui, a: &mut Rect) {
        let c = config::get();
        self.card(ui, a, "focus", |_, ui, r| {
            let step = |v: u32, d: i32| {
                let by = if v < 10 || (v == 10 && d < 0) { 1 } else { 5 };
                ((v as i32 / by + d) * by).clamp(1, 180) as u32
            };
            let d = stepper(ui, r, "Focus", &format!("{} min", c.focus.work_min), 140.0);
            if d != 0 {
                config::update(|c| c.focus.work_min = step(c.focus.work_min, d));
            }
            let d = stepper(ui, r, "Break", &format!("{} min", c.focus.break_min), 140.0);
            if d != 0 {
                config::update(|c| c.focus.break_min = step(c.focus.break_min, d));
            }
            switch(ui, r, "Mute notifications", c.focus.mute_notifications, |c, on| c.focus.mute_notifications = on);
        });
    }

    fn launcher(&mut self, ui: &mut Ui, a: &mut Rect) {
        let c = config::get();
        let known = ENGINES.iter().position(|e| e.1 == c.launcher.search_url);
        let custom = self.custom.get() || known.is_none();
        self.card(ui, a, "launcher", |v, ui, r| {
            let q = row(ui, r, "Search engine");
            let shown = if custom { "Custom" } else { known.map_or("", |i| ENGINES[i].0) };
            let w = ui.text_w(shown, VALUE) + 44.0;
            let b = q.right_center(w, 30.0);
            let g = ui.interact("engine", b);
            ui.fill(b, 9.0, white(0.055 + 0.045 * g.hover_t));
            ui.text(b.offset(12.0, 0.0), shown, VALUE.color(white(0.9)));
            ui.icon(b.right_center(30.0, 30.0), icons::CHEVRON_DOWN, 9.0, white(0.6));
            if g.clicked {
                let mut items: Vec<Item> = ENGINES
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let flag = v.custom.clone();
                        Item::new("", e.0, move |_, _| {
                            flag.set(false);
                            config::update(|c| (c.launcher.search_name, c.launcher.search_url) = (e.0.into(), e.1.into()));
                        })
                        .checked(!custom && known == Some(i))
                    })
                    .collect();
                items.push(Item::separator());
                let flag = v.custom.clone();
                items.push(Item::new("", "Custom", move |_, _| flag.set(true)).checked(custom));
                ui.cmd(Cmd::Popover(b, Menu::new(items)));
            }
            if custom {
                let q = row(ui, r, "Name").right_center(150.0, 30.0);
                v.field(ui, Field::EngineName, q, &c.launcher.search_name, "");
                let q = row(ui, r, "Address").right_center(300.0, 30.0);
                v.field(ui, Field::EngineUrl, q, &c.launcher.search_url, "https://example.com/?q=%s");
            }
            switch(ui, r, "Search files", c.launcher.files, |c, on| c.launcher.files = on);
        });
    }

    fn about(&mut self, ui: &mut Ui, a: &mut Rect, s: &State) {
        a.cut_top(18.0);
        let q = a.cut_top(76.0).center(120.0, 60.0);
        // The app icon.
        let th = ui.theme;
        ui.fill(q, 30.0, th.panel_bottom.alpha(1.0));
        ui.stroke(q, 30.0, 1.0, white(0.10));
        ui.circle(q.right() - 30.0, q.cy(), 10.0, th.strong);
        ui.fill(rect(q.x + 24.0, q.cy() - 4.0, 40.0, 8.0), 4.0, white(0.85));
        a.cut_top(8.0);
        ui.text(a.cut_top(24.0), "Topbar", T::new(17.0).semibold().center());
        ui.text(a.cut_top(20.0), env!("CARGO_PKG_VERSION"), VALUE.center());
        a.cut_top(20.0);
        let ready = matches!(s.update, Status::Ready(_));
        if s.update != Status::Unavailable {
            self.card(ui, a, "updates", |_, ui, r| {
                let on = s.cfg.auto_update;
                switch(ui, r, "Automatic updates", on, |c, on| c.auto_update = on);
                let mut q = r.cut_top(ROW);
                let check = q.cut_right(96.0).center(96.0, 30.0);
                let status = match &s.update {
                    Status::Ready(version) => format!("{version} ready"),
                    _ if !on => "Off".into(),
                    Status::Checking => "Checking…".into(),
                    Status::Current => "Up to date".into(),
                    Status::Failed => "Update failed".into(),
                    _ => "Updates".into(),
                };
                ui.rolling_text("update-status", q, &status, VALUE);
                let available = on && !ready && s.update != Status::Checking;
                let opacity = ui.toggle_t("can-check", available);
                if opacity > 0.0 {
                    ui.layer(Layer { opacity, ..Default::default() }, |ui| {
                        if ui.button("check", check, "Check now", false) && available {
                            update::CMD.send(update::Command::Check);
                        }
                    });
                }
            });
        }
        let b = a.cut_top(36.0).cols(3, 10.0);
        if ui.button("folder", b[0], "Data folder", false) && !s.demo {
            shell::open(&config::dir().display().to_string());
        }
        if ui.button("restart", b[1], "Restart", ready) {
            ui.cmd(Cmd::Restart);
        }
        if ui.button("quit", b[2], "Quit", false) {
            ui.cmd(Cmd::Quit);
        }
        a.cut_top(10.0);
    }
}

/// Glyph, text, dim text and a button that appears on hover. True when that is clicked.
fn list_row(ui: &mut Ui, id: impl std::hash::Hash, r: Rect, glyph: &str, text: &str, more: &str) -> bool {
    let id = ui.id(id);
    let q = ui.interact((id, "row"), r);
    let b = r.right_center(28.0, 28.0);
    let x = ui.icon_button((id, "x"), b, icons::CLOSE, 9.0, white(0.45));
    let t = q.hover_t.max(x.hover_t);
    ui.fill(r.inset_xy(-6.0, 1.0), 10.0, white(0.04 * t));
    let mut q = r;
    q.cut_right(34.0);
    ui.icon(q.cut_left(18.0), glyph, 13.0, white(0.6));
    q.cut_left(10.0);
    q.cut_left(ui.text(q, text, LABEL) + 10.0);
    ui.text(q, more, VALUE);
    x.clicked
}

fn chip(ui: &mut Ui, r: Rect, id: &str, hover: f32, lift: f32, dim: bool, s: &State) {
    let k = 1.0 + 0.05 * lift;
    if lift > 0.0 {
        ui.layer(Layer { blur: 7.0, opacity: 0.6 * lift, offset: (0.0, 3.0), ..Default::default() }, |ui| ui.fill(r, 10.0, black(0.8)));
    }
    ui.layer(Layer { scale: (k, r.cx(), r.cy()), ..Default::default() }, |ui| {
        let c = white(if dim { 0.55 } else { 0.92 } + 0.2 * hover);
        if id == SEP {
            ui.fill(r, 6.0, white(0.09 * hover));
            ui.fill(r.center(2.0, 16.0), 1.0, c.fade(0.5));
            return;
        }
        let th = ui.theme;
        ui.fill(r, 10.0, th.panel_top.alpha(lift));
        ui.fill(r, 10.0, white(0.075 + 0.05 * hover));
        let mut q = r.inset_xy(12.0, 0.0);
        let g = q.cut_left(14.0);
        if id == SPARE {
            ui.fill(g.center(2.0, 14.0), 1.0, c.fade(0.6));
        }
        ui.icon(g, glyph(id, s), 13.0, c.fade(0.85));
        q.cut_left(7.0);
        ui.text(Rect { w: q.w + 4.0, ..q }, name(id, s), CHIP.color(c));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centering_offers_each_enabled_pill_in_bar_order() {
        let cfg = Config {
            left: vec!["ram".into(), SEP.into(), "apps".into()],
            right: vec!["apps".into(), "missing".into(), "quick".into(), "tray".into()],
            tray: false,
            ..Default::default()
        };
        let s = State::empty(cfg.into());
        assert_eq!(center_options(&s), [("island", "Island"), ("bar", "Whole bar"), ("ram", "Memory"), ("apps", "Apps"), ("quick", "Quick settings")]);
    }

    #[test]
    fn centering_uses_widget_names_and_skips_disabled_widgets() {
        let id = "mod.vitals";
        let mut s = State::empty(Config { left: vec![id.into()], right: vec![], ..Default::default() }.into());
        let widget = serde_json::from_str::<crate::services::mods::Widget>(include_str!("../../examples/mods/vitals.json")).unwrap();
        s.mods.insert(id.into(), widget.into());
        assert_eq!(center_options(&s), [("island", "Island"), ("bar", "Whole bar"), (id, "Vitals")]);
        std::sync::Arc::make_mut(&mut s.cfg).widgets.entry(id.into()).or_default().disabled = true;
        assert_eq!(center_options(&s), [("island", "Island"), ("bar", "Whole bar")]);
    }

    #[test]
    fn colours() {
        for (a, b) in [
            ("b8402a", Some("#b8402a")),
            (" #B8402A ", Some("#b8402a")),
            ("#b42", Some("#bb4422")),
            ("#b84", Some("#bb8844")),
            ("red", None),
            ("#12345", None),
            ("", None),
            ("ééé", None),
        ] {
            assert_eq!(parse_colour(a).as_deref(), b, "{a}");
        }
        assert_eq!(to_hex(hex(0x0A80FF)), "#0a80ff");
        assert_eq!(from_hex("#0a80ff"), Some(hex(0x0A80FF)));
        assert_eq!(from_hex("wallpaper"), None);
        // Picking a colour and reading it back lands on the same spot.
        for i in 0..24 {
            let h = HUE0 + i as f32 / 24.0 * std::f32::consts::TAU;
            let (_, c, back) = Color::from_oklch(PICK.0, PICK.1 * 0.8, h).to_oklch();
            let d = (back - h).rem_euclid(std::f32::consts::TAU);
            assert!(d.min(std::f32::consts::TAU - d) < 0.12, "hue {h} came back as {back}");
            assert!((c - PICK.1 * 0.8).abs() < 0.012, "chroma {c} at {h}");
        }
    }

    #[test]
    fn tokens() {
        for (a, b) in [
            ("", Some(0)),
            ("5M", Some(5_000_000)),
            ("1.5 m", Some(1_500_000)),
            ("200k", Some(200_000)),
            ("5,000,000", Some(5_000_000)),
            ("-1", None),
            ("lots", None),
            ("k", None),
            ("1e40", None),
        ] {
            assert_eq!(parse_tokens(a), b, "{a}");
        }
        for n in [0, 7, 1500, 200_000, 5_000_000, 12_340_000] {
            assert_eq!(parse_tokens(&show_tokens(n)), Some(n));
        }
    }

    #[test]
    fn links() {
        assert_eq!(parse_link(" webcal://a.example/b.ics ").as_deref(), Some("https://a.example/b.ics"));
        assert_eq!(parse_link("https://a.example/b").as_deref(), Some("https://a.example/b"));
        assert_eq!([parse_link("calendar"), parse_link("https://nope"), parse_link("file:///c.ics"), parse_link("https://a.b/c d")], [None, None, None, None]);
        assert_eq!(link_host("https://a.example/secret/b.ics"), "a.example");
        assert!(parse_engine("https://a.example/?q=%s").is_some() && parse_engine("https://a.example/").is_none() && parse_engine("a.example/%s").is_none());
        assert!(ENGINES.iter().all(|e| parse_engine(e.1).is_some()));
    }

    #[test]
    fn shortcuts() {
        let k = |vk, ctrl, shift, alt| Key { vk, ctrl, shift, alt };
        assert_eq!(shortcut(&k(vk::SPACE, false, false, true), false).as_deref(), Some("alt+space"));
        assert_eq!(shortcut(&k(0x4B, true, true, true), true).as_deref(), Some("win+ctrl+alt+shift+k"));
        assert_eq!(shortcut(&k(0x7B, false, false, false), false).as_deref(), Some("f12"));
        // Would be lost for typing, or is only a modifier.
        assert_eq!([shortcut(&k(0x4B, false, true, false), false), shortcut(&k(0x12, false, false, true), false)], [None, None]);
        assert_eq!(key_caps("ctrl+alt+k"), ["Ctrl", "Alt", "K"]);
        assert_eq!(key_caps(" alt + pagedown "), ["Alt", "PgDn"]);
        assert!(key_caps("").is_empty());
    }

    /// Read only.
    #[test]
    #[ignore]
    fn lists_fonts() {
        let t = std::time::Instant::now();
        println!("{} fonts in {:?}", font_names().unwrap().len(), t.elapsed());
    }
}
