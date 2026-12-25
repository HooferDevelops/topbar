//! Drop-in widgets. Only the worker reads files. The UI sees validated snapshots.
mod docs;
mod install;
mod manager;
pub mod native;
use crate::{bus, config, gfx::icons, island::Panel, state::State};
use anyhow::{Context, Result, bail, ensure};
pub use install::install_plugin;
pub use manager::{CMD, Command, start};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub type Catalog = BTreeMap<String, Arc<Widget>>;
type Data = BTreeMap<String, serde_json::Value>;
const LIMIT: usize = 16;
pub const MAX_FIELDS: usize = 12;
pub type Inventory = BTreeMap<String, Info>;

#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub name: String,
    pub icon: String,
    pub fields: Vec<OptionField>,
    pub error: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Toggle,
    Number(u64, u64),
    Template,
    Icon,
}
#[derive(Debug, Clone, PartialEq)]
pub struct OptionField {
    pub key: String,
    pub label: String,
    pub default: String,
    pub kind: Kind,
}
impl OptionField {
    pub fn validate(&self, value: &str) -> Result<()> {
        check_text(value, 128)?;
        match self.kind {
            Kind::Template => {
                ensure!(!value.trim().is_empty(), "Pill text required");
                template(value, |_, _| {})?;
            }
            Kind::Icon => ensure!(value.is_empty() || !glyph(value).is_empty(), "Unknown icon"),
            Kind::Number(lo, hi) => ensure!(value.parse::<u64>().is_ok_and(|n| (lo..=hi).contains(&n)), "{} must be {lo}–{hi}", self.label),
            Kind::Toggle => ensure!(matches!(value, "true" | "false"), "Invalid toggle"),
            Kind::Text => {}
        }
        Ok(())
    }
    pub fn value<'a>(&'a self, prefs: Option<&'a config::WidgetPrefs>) -> &'a str {
        prefs.and_then(|p| p.values.get(&self.key)).map(String::as_str).filter(|v| self.validate(v).is_ok()).unwrap_or(&self.default)
    }
}

pub fn enabled(cfg: &config::Config, id: &str) -> bool {
    !cfg.widgets.get(id).is_some_and(|p| p.disabled)
}

pub fn info(w: &Widget) -> Info {
    let fields = match &w.native {
        Some(native) => native.fields.clone(),
        None => vec![
            OptionField { key: "text".into(), label: "Pill text".into(), default: w.text.clone(), kind: Kind::Template },
            OptionField { key: "icon".into(), label: "Icon".into(), default: w.icon.clone(), kind: Kind::Icon },
        ],
    };
    Info { name: w.name.clone(), icon: w.icon.clone(), fields, error: None }
}

pub fn override_value<'a>(s: &'a State, id: &str, key: &str, default: &'a str) -> &'a str {
    s.cfg.widgets.get(id).and_then(|p| p.values.get(key)).map(String::as_str).unwrap_or(default)
}

pub const EXAMPLES: [(&str, &str, &str, &str); 2] =
    [("vitals", "Vitals", "display", include_str!("../../examples/mods/vitals.json")), ("tasks", "Tasks", "check", include_str!("../../examples/mods/tasks.json"))];

pub fn preview_example(s: &mut State, name: &str) {
    let Some((_, _, _, text)) = EXAMPLES.iter().find(|e| e.0 == name) else { return };
    if let Ok(w) = Widget::parse(text, Data::new()) {
        let id = format!("mod.{name}");
        config::update(|c| place(c, &id, &w));
        s.mod_list.insert(id.clone(), info(&w));
        s.mods.insert(id, Arc::new(w));
    }
}
const BYTES: u64 = 32 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Left,
    #[default]
    Right,
    Hidden,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Widget {
    version: u8,
    pub name: String,
    #[serde(default)]
    side: Side,
    #[serde(default)]
    pub icon: String,
    pub text: String,
    pub meter: Option<String>,
    pub open: Option<String>,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(skip)]
    data: Data,
    #[serde(skip)]
    pub native: Option<native::Plugin>,
}

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub label: String,
    #[serde(default)]
    pub value: String,
    pub meter: Option<String>,
    pub open: Option<String>,
}

pub fn glyph(name: &str) -> &'static str {
    match name {
        "cpu" => icons::CPU,
        "ram" => icons::RAM,
        "clock" => icons::TIMER,
        "calendar" => icons::CALENDAR,
        "check" => icons::CHECK,
        "bell" => icons::BELL,
        "cloud" => icons::CLOUD,
        "focus" => icons::MOON,
        "globe" => icons::GLOBE,
        "music" => icons::MUSIC,
        "volume" => icons::VOLUME,
        "wifi" => icons::WIFI,
        "display" => icons::DISPLAY,
        "terminal" => icons::TERMINAL,
        "power" => icons::POWER,
        "apps" => icons::APPS,
        "settings" => icons::SETTINGS,
        _ => "",
    }
}

pub fn panel(name: &str) -> Option<Panel> {
    Panel::ALL.into_iter().find(|p| format!("{p:?}").eq_ignore_ascii_case(name))
}

fn slug(id: &str) -> bool {
    (1..=48).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn metric(k: &str) -> bool {
    matches!(k, "cpu" | "ram" | "battery" | "volume") || k.strip_prefix("data.").is_some_and(slug)
}

fn template(text: &str, mut field: impl FnMut(&str, &str)) -> Result<()> {
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once('{') {
        ensure!(!before.contains('}'), "unmatched closing brace");
        let (k, after) = tail.split_once('}').context("missing closing brace")?;
        ensure!(metric(k) || matches!(k, "time" | "date" | "weekday" | "uptime" | "ram_gb" | "track" | "artist" | "temp" | "city" | "todos" | "apps"), "unknown field {{{k}}}");
        field(before, k);
        rest = after;
    }
    ensure!(!rest.contains('}'), "unmatched closing brace");
    field(rest, "");
    Ok(())
}

fn check_text(s: &str, max: usize) -> Result<()> {
    ensure!(s.chars().count() <= max && !s.chars().any(char::is_control), "expected a single line of up to {max} characters");
    Ok(())
}

fn check_item(text: &str, meter: &Option<String>, open: &Option<String>) -> Result<()> {
    check_text(text, 128)?;
    template(text, |_, _| {})?;
    if let Some(m) = meter {
        ensure!(metric(m), "unknown meter {m}");
    }
    if let Some(p) = open {
        ensure!(panel(p).is_some(), "unknown panel {p}");
    }
    Ok(())
}

impl Widget {
    fn parse(text: &str, data: Data) -> Result<Self> {
        let mut w: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
        ensure!(w.version == 1, "expected version 1");
        check_text(&w.name, 26)?;
        ensure!(!w.name.trim().is_empty() && !w.text.trim().is_empty(), "name and text are required");
        ensure!(w.icon.is_empty() || !glyph(&w.icon).is_empty(), "unknown icon {}", w.icon);
        check_item(&w.text, &w.meter, &w.open)?;
        ensure!(w.rows.len() <= 8, "at most 8 rows");
        ensure!(w.rows.is_empty() || w.open.is_none(), "choose rows or open");
        for row in &w.rows {
            check_text(&row.label, 32)?;
            ensure!(!row.label.trim().is_empty(), "row needs a label");
            check_item(&row.value, &row.meter, &row.open)?;
        }
        for (k, v) in &data {
            ensure!(slug(k), "invalid data key");
            match v {
                serde_json::Value::String(s) => check_text(s, 128)?,
                serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {}
                _ => bail!("data.{k} must be a string, number or boolean"),
            }
        }
        w.data = data;
        Ok(w)
    }

    pub fn fraction(&self, k: &str, s: &State) -> Option<f32> {
        let v = match k {
            "cpu" => s.sys.cpu,
            "ram" => s.sys.ram,
            "battery" => s.sys.battery.as_ref()?.percent as f32 / 100.0,
            "volume" => {
                if s.audio.muted {
                    0.0
                } else {
                    s.audio.volume
                }
            }
            _ => self.data.get(k.strip_prefix("data.")?)?.as_f64()? as f32 / 100.0,
        };
        Some(v.clamp(0.0, 1.0))
    }

    pub fn render(&self, text: &str, s: &State, out: &mut String) {
        use std::fmt::Write;
        out.clear();
        let _ = template(text, |before, k| {
            out.push_str(before);
            match k {
                "" => {}
                "time" => out.push_str(&s.clock(s.now, true)),
                "date" => {
                    let _ = write!(out, "{}", s.now.format("%b %-d"));
                }
                "weekday" => {
                    let _ = write!(out, "{}", s.now.format("%a"));
                }
                "uptime" => {
                    let _ = write!(out, "{}h {:02}m", s.sys.uptime_s / 3600, s.sys.uptime_s / 60 % 60);
                }
                "ram_gb" => {
                    let _ = write!(out, "{:.1}", s.sys.ram_used_gb);
                }
                "todos" => {
                    let _ = write!(out, "{}", s.todos.left());
                }
                "apps" => {
                    let _ = write!(out, "{}", s.apps.items.iter().filter(|a| !a.windows.is_empty()).count());
                }
                "temp" if s.weather.ready => out.push_str(&s.temp(s.weather.temp_c)),
                "city" if s.weather.ready => out.push_str(&s.weather.place),
                "track" if s.media.active => out.push_str(&s.media.title),
                "artist" if s.media.active => out.push_str(&s.media.artist),
                _ => {
                    if let Some(v) = k.strip_prefix("data.").and_then(|name| self.data.get(name)) {
                        if let Some(t) = v.as_str() {
                            out.push_str(t);
                        } else {
                            let _ = write!(out, "{v}");
                        }
                    } else if let Some(n) = self.fraction(k, s) {
                        let _ = write!(out, "{:.0}", n * 100.0);
                    } else {
                        out.push('–');
                    }
                }
            }
        });
    }
}

fn read(p: &Path) -> Result<String> {
    let mut text = String::new();
    std::fs::File::open(p)?.take(BYTES + 1).read_to_string(&mut text)?;
    ensure!(text.len() as u64 <= BYTES, "file exceeds 32 KiB");
    Ok(text)
}

fn id_for(path: &Path) -> Result<String> {
    let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    ensure!(path.extension().is_some_and(|e| e == "json") && slug(id), "use a filename like my-widget.json");
    Ok(format!("mod.{id}"))
}

pub fn load(path: &Path) -> Result<(String, Arc<Widget>)> {
    let id = id_for(path)?;
    let data = path.with_extension("data.json");
    let data = if data.try_exists()? { serde_json::from_str(read(&data)?.trim_start_matches('\u{feff}')).context("invalid .data.json")? } else { Data::new() };
    Ok((id, Arc::new(Widget::parse(&read(path)?, data)?)))
}

pub fn create(id: &str) -> Result<std::path::PathBuf> {
    ensure!(slug(id), "use 1 to 48 lowercase letters, digits, hyphens or underscores");
    let dir = config::dir().join("mods");
    std::fs::create_dir_all(&dir)?;
    let p = dir.join(format!("{id}.json"));
    std::fs::File::create_new(&p)?.write_all(include_bytes!("../../examples/mods/vitals.json"))?;
    Ok(p)
}

pub fn place(c: &mut config::Config, id: &str, widget: &Widget) {
    if c.left.iter().chain(&c.right).chain(&c.hidden_mods).any(|v| v == id) {
        return;
    }
    match widget.side {
        Side::Left => c.left.insert(0, id.to_owned()),
        Side::Right => c.right.push(id.to_owned()),
        Side::Hidden => {}
    }
}

#[cfg(test)]
fn scan(folder: &Path, old: &Catalog) -> Result<Catalog> {
    let mut manager = manager::Manager::default();
    manager.active = old.clone();
    manager.scan(folder, &config::Config::default(), false)?;
    Ok(manager.active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_use_native_state_and_external_data() {
        let data = serde_json::from_str(include_str!("../../examples/mods/build.data.json")).unwrap();
        let widget = Widget::parse(include_str!("../../examples/mods/build.json"), data).unwrap();
        let mut s = State::demo(Arc::new(config::Config::default()));
        s.sys.cpu = 0.26;
        let mut text = String::new();
        widget.render("{data.stage} {data.progress}% / {cpu}% / {data.missing}", &s, &mut text);
        assert_eq!(text, "Testing 78% / 26% / –");
        assert_eq!(widget.fraction("data.progress", &s), Some(0.78));
        assert_eq!(widget.fraction("cpu", &s), Some(0.26));
    }

    #[test]
    fn install_once_and_respect_placement() {
        let w = Widget::parse(include_str!("../../examples/mods/vitals.json"), Data::new()).unwrap();
        let mut c = config::Config::default();
        let id = "mod.vitals";
        place(&mut c, id, &w);
        place(&mut c, id, &w);
        assert_eq!(c.left.iter().filter(|i| *i == id).count(), 1);
        c.left.retain(|i| i != id);
        c.hidden_mods.push(id.into());
        place(&mut c, id, &w);
        assert!(!c.left.iter().chain(&c.right).any(|i| i == id));
    }

    #[test]
    fn bad_widgets_fail_validation() {
        for k in ["{", "a}b", "{unknown}", "{data.}", "{data.a/b}"] {
            assert!(template(k, |_, _| {}).is_err());
        }
        let valid = include_str!("../../examples/mods/tasks.json");
        assert!(Widget::parse(valid, Data::new()).is_ok());
        for bad in [valid.replace("todo\"", "launch.exe\""), valid.replace("check", "unknown"), valid.replace("version", "unknown"), valid.replace(": 1,", ": 2,")] {
            assert!(Widget::parse(&bad, Data::new()).is_err());
        }
        assert!(id_for(Path::new("build.data.json")).is_err());
        assert!(id_for(Path::new("some-widget.json")).is_ok());
    }

    #[test]
    fn reload_and_recover_from_partial_writes() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("topbar-mod-test-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let path = dir.join("active.json");
        let data = dir.join("active.data.json");
        std::fs::write(&path, include_str!("../../examples/mods/build.json"))?;
        let first = scan(&dir, &Catalog::new())?;
        assert_eq!(first.len(), 1);
        std::fs::write(&data, r#"{"progress":80}"#)?;
        let updated = scan(&dir, &first)?;
        assert_eq!(updated.len(), 1);
        assert_ne!(updated, first);
        std::fs::write(&data, "{")?;
        assert_eq!(scan(&dir, &updated)?, updated);
        std::fs::remove_file(&data)?;
        assert_eq!(scan(&dir, &updated)?, first);
        std::fs::remove_file(&path)?;
        assert!(scan(&dir, &first)?.is_empty());
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}
