//! Headless simulator: runs a script against the real UI and writes PNGs.
//!
//! `topbar sim "open launcher; wait 0.5; type 18% of 240; wait 0.4; shot out.png"`
//! Commands are separated by `;` or newlines; `@file` reads them from a file.
//!
//!   size 1920 1080 | scale 1.5 | bg image.png      (first, before anything else)
//!   mod FILE.json                                 add a local widget to the preview
//!   plugin FILE.dll                               run a trusted native widget in the preview
//!   live                                            real services instead of sample data
//!   wait SECS | rest SECS                         (rest also reports what kept drawing during that time)
//!   move X Y | leave | click X Y | rclick X Y | mclick X Y | dclick X Y
//!   down X Y | up X Y | wheel NOTCHES | pan X Y DY [DX]  (one stroke, positive down/right)
//!   type TEXT | key [ctrl+][shift+][alt+]NAME       (esc enter tab up down left right home end back delete, or a letter)
//!   open PANEL | close
//!   media on|off|pause | note TITLE|BODY | code DIGITS | osd volume|muted|brightness 0..1
//!   timer SECS | ring | focus on|off | battery PCT|off | charging on|off | now HH:MM
//!   cpu 0..1 (next system sample) | apps N | apps flash|open|focus|close|unpin|add ID
//!   ai full|partial|estimate|desktop|signin          sample limits and Claude connections
//!   drag file|image|link|text|off | drop PATH[|PATH] | drop text TEXT
//!   edge top|bottom|left|right | center island|bar|PILL_ID
//!   style glass|solid | tint 0..1
//!   tray COUNT                                      (keep that many sample tray icons)
//!   shot FILE.png [X Y W H] | film PREFIX COUNT FPS | hits
use crate::app::App;
use crate::config::{Edge, Style};
use crate::gfx::backdrop::Backdrop;
use crate::gfx::target::TextureTarget;
use crate::gfx::{Gfx, Image};
use crate::island::Panel;
use crate::services::*;
use crate::state::{Osd, OsdKind, Request, State};
use crate::ui::*;
use anyhow::{Context, Result, bail};
use std::path::Path;

const DT: f32 = 1.0 / 60.0;

struct Sim {
    app: App,
    target: TextureTarget,
    bg: Image,
    scale: f32,
    live: Option<std::sync::mpsc::Receiver<crate::bus::Update>>,
    cfg: std::sync::Arc<crate::config::Config>,
}

fn default_bg() -> Image {
    let (w, h) = (320u32, 180u32);
    let mut px = vec![];
    for y in 0..h {
        for x in 0..w {
            let v = y as f32 / h as f32;
            let n = ((x as f32 * 0.05 + v * 9.0).sin() * (x as f32 * 0.021 - v * 5.0).cos()) * 0.5 + 0.5;
            let c = hex(0x3E5A5E).mix(hex(0x9C2F22), n).mix(hex(0xD8B25A), (v - 0.55).clamp(0.0, 0.4) * 2.0).mix(hex(0x14100C), ((v - 0.78) * 6.0).clamp(0.0, 1.0));
            px.extend([(c.r * 255.0) as u8, (c.g * 255.0) as u8, (c.b * 255.0) as u8, 255]);
        }
    }
    Image::from_rgba(w, h, px)
}

fn panel(name: &str) -> Result<Panel> {
    Panel::ALL.into_iter().find(|p| format!("{p:?}").eq_ignore_ascii_case(name)).with_context(|| format!("no panel {name:?}; have {:?}", Panel::ALL))
}

impl Sim {
    fn step(&mut self) -> Result<()> {
        if let Some(rx) = &self.live {
            while let Ok(f) = rx.try_recv() {
                f(&mut self.app.s);
            }
            self.app.s.now = chrono::Local::now();
            std::thread::sleep(std::time::Duration::from_millis(16));
        } else {
            self.app.s.now += chrono::Duration::microseconds((DT * 1e6) as i64);
            let cfg = crate::config::get();
            if !std::sync::Arc::ptr_eq(&cfg, &self.cfg) {
                self.app.s.cfg = cfg.clone();
                self.cfg = cfg;
            }
        }
        self.app.frame(&self.target.surface, self.scale, DT, Some(&self.bg))?;
        Ok(())
    }
    fn wait(&mut self, secs: f32) -> Result<()> {
        for _ in 0..(secs / DT).round().max(1.0) as u32 {
            self.step()?;
        }
        Ok(())
    }
    fn click(&mut self, x: f32, y: f32, b: usize) -> Result<()> {
        self.app.ui.input.mouse = Some((x, y));
        self.step()?;
        self.press(b, true)?;
        self.press(b, false)
    }
    fn press(&mut self, b: usize, down: bool) -> Result<()> {
        let i = &mut self.app.ui.input;
        i.down[b] = down;
        if down {
            i.pressed[b] = true
        } else {
            i.released[b] = true
        }
        self.step()
    }
    fn key(&mut self, spec: &str) -> Result<()> {
        let mut k = Key { vk: 0, ctrl: false, shift: false, alt: false };
        for part in spec.to_lowercase().split('+') {
            match part {
                "ctrl" => k.ctrl = true,
                "shift" => k.shift = true,
                "alt" => k.alt = true,
                "esc" => k.vk = vk::ESC,
                "enter" => k.vk = vk::ENTER,
                "tab" => k.vk = vk::TAB,
                "up" => k.vk = vk::UP,
                "down" => k.vk = vk::DOWN,
                "left" => k.vk = vk::LEFT,
                "right" => k.vk = vk::RIGHT,
                "home" => k.vk = vk::HOME,
                "end" => k.vk = vk::END,
                "back" => k.vk = vk::BACK,
                "delete" => k.vk = vk::DELETE,
                "space" => k.vk = vk::SPACE,
                c if c.len() == 1 => k.vk = c.to_uppercase().as_bytes()[0] as u16,
                c => bail!("unknown key {c}"),
            }
        }
        self.app.ui.input.shift = k.shift;
        self.app.ui.input.ctrl = k.ctrl;
        self.app.ui.input.keys.push(k);
        self.step()
    }
}

pub fn run(script: &str) -> Result<()> {
    let script = match script.strip_prefix('@') {
        Some(f) => std::fs::read_to_string(f)?,
        None => script.to_string(),
    };
    let (mut size, mut scale, mut bg, mut live) = ((1920.0f32, 1080.0f32), 1.0f32, None, false);
    let mut cmds = vec![];
    let mut widgets = mods::Catalog::new();
    for line in script.split([';', '\n']).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (c, a) = line.split_once(' ').unwrap_or((line, ""));
        let n: Vec<f32> = a.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        match c {
            "size" => size = (n[0], n[1]),
            "scale" => scale = n[0],
            "bg" => bg = Some(Image::open(a, 4096).with_context(|| format!("cannot read {a}"))?),
            "live" => live = true,
            "plugin" => {
                let (id, w) = mods::native::load(Path::new(a))?;
                widgets.insert(id, w);
            }
            "mod" => {
                let (id, w) = mods::load(Path::new(a))?;
                widgets.insert(id, w);
            }
            _ => cmds.push((c.to_string(), a.to_string(), n)),
        }
    }

    let mut cfg = if live { (*crate::config::get()).clone() } else { crate::config::Config::default() };
    if !live {
        cfg.celsius = false;
        cfg.clocks = vec![crate::config::ClockCfg { label: "London".into(), zone: "Europe/London".into() }];
        cfg.github.user = "alex".into();
        for (id, w) in &widgets {
            mods::place(&mut cfg, id, w);
        }
    }
    crate::config::set_for_sim(cfg.clone());
    let cfg = std::sync::Arc::new(cfg);
    let mut gfx = Gfx::new(&cfg.font)?;
    let px = ((size.0 * scale) as u32, (size.1 * scale) as u32);
    let target = TextureTarget::new(&gfx, px)?;
    gfx.backdrop = Some(Backdrop::new(&gfx.d3d, px)?);
    let mut s = if live { State::empty(cfg) } else { State::demo(cfg) };
    s.mod_list = widgets.iter().map(|(id, w)| (id.clone(), mods::info(w))).collect();
    s.mods = widgets;
    s.screen.h = size.1;
    let rx = live.then(crate::bus::init);
    let mut sim = Sim { app: App::new(gfx, s), target, bg: bg.unwrap_or_else(default_bg), scale, live: rx, cfg: crate::config::get() };
    if live {
        start_all();
    }
    sim.wait(0.05)?;

    for (c, a, n) in cmds {
        let on = matches!(a.as_str(), "on" | "");
        let t = sim.app.s.time;
        let now = sim.app.s.now;
        match c.as_str() {
            "wait" => sim.wait(n[0])?,
            "rest" => {
                let mut why = std::collections::BTreeMap::<String, u32>::new();
                for _ in 0..(n[0] / DT) as u32 {
                    sim.step()?;
                    let (on, at) = sim.app.ui.wants();
                    if on || at - sim.app.ui.time < 0.045 {
                        *why.entry(sim.app.ui.why.map_or(String::new(), |w| format!("{}:{}", w.file(), w.line()))).or_default() += 1;
                    }
                }
                println!("rest: {why:?}");
            }
            "move" => {
                sim.app.ui.input.mouse = Some((n[0], n[1]));
                sim.step()?;
            }
            "leave" => {
                sim.app.ui.input.mouse = None;
                sim.step()?;
            }
            "click" => sim.click(n[0], n[1], 0)?,
            "rclick" => sim.click(n[0], n[1], 1)?,
            "mclick" => sim.click(n[0], n[1], 2)?,
            "dclick" => {
                sim.click(n[0], n[1], 0)?;
                sim.app.ui.input.double = true;
                sim.click(n[0], n[1], 0)?;
            }
            "down" | "up" => {
                sim.app.ui.input.mouse = Some((n[0], n[1]));
                sim.step()?;
                sim.press(0, c == "down")?;
            }
            "wheel" => {
                sim.app.ui.input.wheel = n[0];
                sim.step()?;
            }
            "pan" => {
                let s = &sim.app.s;
                sim.app.ui.input.pan = Some(Pan::new(s.cfg.edge, (s.screen.w, s.screen.h), (n[0], n[1]), (n.get(3).copied().unwrap_or_default(), n[2])));
                sim.step()?;
            }
            "type" => {
                for ch in a.chars() {
                    sim.app.ui.input.text.push(ch);
                    sim.step()?;
                    sim.step()?;
                }
            }
            "key" => sim.key(&a)?,
            "open" => {
                sim.app.s.request = Some(Request::Open(panel(&a)?));
                sim.step()?;
            }
            "close" => {
                sim.app.s.request = Some(Request::Close);
                sim.step()?;
            }
            "media" => {
                sim.app.s.media.active = a != "off";
                sim.app.s.media.playing = on;
            }
            "note" => {
                let (title, body) = a.split_once('|').unwrap_or((&a, ""));
                let note = notifications::Note { id: 99, app: "Messages".into(), title: title.trim().into(), body: body.trim().into(), at: Some(now), ..Default::default() };
                sim.app.s.notes.items.insert(0, note.clone());
                sim.app.s.notes.popup = Some((note, t + 5.0));
            }
            "code" => sim.app.s.notes.code = Some(notifications::Code { code: a, from: t, until: t + 30.0 }),
            "apps" => apps::sim(&mut sim.app.s, &a),
            "osd" => {
                let kind = if a.starts_with("br") {
                    OsdKind::Brightness
                } else if a.starts_with("mu") {
                    OsdKind::Muted
                } else {
                    OsdKind::Volume
                };
                sim.app.s.osd = Some(Osd { kind, value: n.first().copied().unwrap_or(0.5), until: t + 1.6 });
            }
            "edge" => {
                let edge = match a.as_str() {
                    "top" => Edge::Top,
                    "bottom" => Edge::Bottom,
                    "left" => Edge::Left,
                    "right" => Edge::Right,
                    _ => bail!("edge top|bottom|left|right"),
                };
                crate::config::update(|c| c.edge = edge);
                sim.step()?;
            }
            "center" => {
                crate::config::update(|c| c.center = a);
                sim.step()?;
            }
            "style" => crate::config::update(|c| c.style = if a == "solid" { Style::Solid } else { Style::Glass }),
            "tint" => crate::config::update(|c| c.tint = n[0]),
            "tray" => {
                let all = tray::demo().icons;
                let more = (0..n[0] as usize).zip(all.iter().cycle());
                sim.app.s.tray.icons = more.map(|(i, t)| tray::TrayIcon { key: i as u64 + 1, promoted: i < 3, ..t.clone() }).collect();
            }
            "timer" => {
                let secs = n[0] as i64;
                sim.app.s.timers.items.push(timer::Timer {
                    id: 1,
                    label: String::new(),
                    total_s: secs as u32,
                    ends: now + chrono::Duration::seconds(secs),
                    paused: None,
                    ringing: false,
                });
            }
            "ring" => sim.app.s.timers.items.push(timer::Timer { id: 2, label: "Tea".into(), total_s: 60, ends: now, paused: None, ringing: true }),
            "focus" => {
                let session = focus::Session { started: now, ends: now + chrono::Duration::minutes(25), on_break: false, round: 1, paused_s: None };
                sim.app.s.focus.session = on.then_some(session);
            }
            "cpu" => system::demo_step(&mut sim.app.s.sys, n[0]),
            "ai" if !live => {
                let mut data = ai::demo();
                crate::config::update(|c| c.ai.claude_desktop = matches!(a.as_str(), "desktop" | "signin"));
                if a == "desktop" {
                    data.desktop = ai::Desktop::Updated(sim.app.s.now);
                } else if matches!(a.as_str(), "partial" | "estimate" | "signin") {
                    if a == "signin" {
                        data.desktop = ai::Desktop::SignIn;
                    }
                    data.connection = ai::Connection::Custom(1);
                    for tool in &mut data.tools {
                        match tool.id {
                            ai::ToolId::Claude => {
                                tool.week = None;
                                tool.week_resets = None;
                                tool.has_session = a == "estimate";
                                tool.estimated = tool.has_session;
                                tool.session_tokens = 7400;
                            }
                            ai::ToolId::Codex => {
                                tool.has_session = false;
                                tool.session_resets = None;
                            }
                        }
                    }
                } else if a != "full" {
                    bail!("ai full|partial|estimate|desktop|signin");
                }
                sim.app.s.ai = data;
            }
            "battery" if a == "off" => sim.app.s.sys.battery = None,
            "drag" => {
                use stash::StashKind::*;
                sim.app.s.stash.over = [("file", File), ("image", Image), ("link", Link), ("text", Text)].into_iter().find(|k| k.0 == a).map(|k| k.1);
            }
            "drop" => {
                sim.app.s.stash.over = None;
                match a.strip_prefix("text ") {
                    Some(t) => stash::drop_text(&mut sim.app.s, t.into()),
                    None => stash::drop_files(&mut sim.app.s, a.split('|').map(|p| p.trim().into()).collect()),
                }
            }
            "battery" => sim.app.s.sys.battery.get_or_insert_default().percent = n[0] as u8,
            "charging" => {
                let b = sim.app.s.sys.battery.get_or_insert_default();
                (b.charging, b.plugged) = (on, on);
            }
            "now" => {
                let (h, m) = a.split_once(':').context("now HH:MM")?;
                sim.app.s.now = now.with_time(chrono::NaiveTime::from_hms_opt(h.parse()?, m.parse()?, 0).unwrap()).unwrap();
            }
            "shot" => {
                sim.step()?;
                let f = a.split_whitespace().next().context("shot FILE")?;
                sim.target.save(&sim.app.ui, Path::new(f))?;
                if n.len() == 4 {
                    let i = ::image::open(f)?;
                    let q = |v: f32| (v * scale) as u32;
                    i.crop_imm(q(n[0]), q(n[1]), q(n[2]), q(n[3])).save(f)?;
                }
                println!("{f}");
            }
            "film" => {
                let p: Vec<&str> = a.split_whitespace().collect();
                let (count, fps): (u32, f32) = (p[1].parse()?, p[2].parse()?);
                for i in 0..count {
                    sim.wait(1.0 / fps)?;
                    sim.target.save(&sim.app.ui, Path::new(&format!("{}{i:03}.png", p[0])))?;
                }
            }
            "hits" => {
                for r in sim.app.ui.hit_rects() {
                    println!("{:.0} {:.0} {:.0} {:.0}", r.x, r.y, r.w, r.h);
                }
            }
            _ => bail!("unknown command {c}"),
        }
    }
    Ok(())
}
