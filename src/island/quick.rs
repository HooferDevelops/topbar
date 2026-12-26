//! Quick settings, and the read-out shown when volume or brightness change.
use super::{Compact, PAD, Panel, View};
use crate::gfx::{Layer, T, icons};
use crate::platform::shell;
use crate::services::audio::{self, AudioCmd};
use crate::services::network::{self, Net, NetCmd, NetKind};
use crate::services::notifications::{self, NoteCmd};
use crate::services::search::{self, Power, SearchCmd};
use crate::state::{OsdKind, State};
use crate::ui::*;
use std::hash::Hash;

pub const MIC_OFF: &str = "\u{F781}";
pub const BELL_OFF: &str = "\u{E7ED}";
const CONTRAST: &str = "\u{E793}";
const NO_NETWORK: &str = "\u{F384}";
const WARNING: &str = "\u{E7BA}";
const SPEAKER: [&str; 4] = ["\u{E992}", "\u{E993}", "\u{E994}", "\u{E995}"];
const WIFI: [&str; 4] = ["\u{E872}", "\u{E873}", "\u{E874}", "\u{E701}"];

// ---- shared with the pill ----

pub fn set_volume(s: &mut State, v: f32) {
    s.audio.volume = v;
    s.audio.muted &= v <= 0.0;
    audio::CMD.send(AudioCmd::Volume(v));
}
pub fn toggle_mute(s: &mut State) {
    if s.audio.devices.is_empty() {
        return;
    }
    s.audio.muted = !s.audio.muted;
    audio::CMD.send(AudioCmd::ToggleMute);
    follow(s);
}
/// Takes the wheel and moves the volume, two percent a notch.
pub fn nudge_volume(ui: &mut Ui, s: &mut State) {
    let w = std::mem::take(&mut ui.input.wheel);
    if s.audio.devices.is_empty() {
        return;
    }
    set_volume(s, step(s.audio.volume, w));
    follow(s);
}
/// Keeps a read-out that is already up in step with a change made here.
fn follow(s: &mut State) {
    if s.osd.as_ref().is_some_and(|o| s.time < o.until && o.kind != OsdKind::Brightness) {
        audio::show_osd(s, if s.audio.muted { OsdKind::Muted } else { OsdKind::Volume }, s.audio.volume);
    }
}
/// Whole notches land on whole percents; touchpads send fractions.
pub(super) fn step(v: f32, wheel: f32) -> f32 {
    let v = if wheel.abs() >= 1.0 { (v * 100.0).round() / 100.0 } else { v };
    (v + wheel * 0.02).clamp(0.0, 1.0)
}

/// Draws the first `n` of three waves over a faint full set.
fn waves(ui: &mut Ui, id: u64, r: Rect, size: f32, set: [&str; 4], n: usize, c: Color) {
    if c.a < 0.004 {
        return;
    }
    let t: Vec<f32> = (0..4).map(|k| if k == 0 { 1.0 } else { ui.toggle_t((id, k), n >= k) }).collect();
    if t[3] < 1.0 {
        ui.icon(r, set[3], size, c.fade(0.26));
    }
    for k in 0..4 {
        // A larger glyph contains the smaller ones.
        if t[k] > 0.0 && t.get(k + 1).is_none_or(|x| *x < 1.0) {
            ui.icon(r, set[k], size, c.fade(t[k]));
        }
    }
}
pub fn volume_icon(ui: &mut Ui, id: impl Hash, r: Rect, size: f32, v: f32, muted: bool, c: Color) {
    let id = ui.id(id);
    let m = ui.toggle_t((id, "muted"), muted);
    if m > 0.0 {
        ui.icon(r, icons::VOLUME_MUTE, size, c.fade(m));
    }
    let n = if v < 0.005 { 0 } else { 1 + (v >= 0.34) as usize + (v >= 0.67) as usize };
    waves(ui, id, r, size, SPEAKER, n, c.fade(1.0 - m));
}
fn signal_icon(ui: &mut Ui, id: impl Hash, r: Rect, size: f32, signal: f32, c: Color) {
    let id = ui.id(id);
    waves(ui, id, r, size, WIFI, [0.2, 0.45, 0.7].iter().filter(|x| signal >= **x).count(), c);
}
pub fn network_icon(ui: &mut Ui, id: impl Hash, r: Rect, size: f32, n: &Net, c: Color) {
    let id = ui.id(id);
    let wifi = ui.toggle_t((id, "wifi"), n.kind == NetKind::Wifi);
    let wired = ui.toggle_t((id, "wired"), n.kind == NetKind::Ethernet);
    let off = ui.toggle_t((id, "off"), n.kind == NetKind::Offline);
    signal_icon(ui, (id, "signal"), r, size, n.signal, c.fade(wifi));
    if wired > 0.0 {
        ui.icon(r, icons::ETHERNET, size, c.fade(wired));
    }
    if off > 0.0 {
        ui.icon(r, NO_NETWORK, size, c.fade(0.55 * off));
    }
    let limited = ui.toggle_t((id, "limited"), n.kind != NetKind::Offline && !n.internet);
    if limited > 0.0 {
        let k = size / 16.0;
        ui.circle(r.cx() + 7.0 * k, r.cy() + 6.0 * k, 2.6 * k * limited, ui.theme.warn);
    }
}

fn spinner(ui: &mut Ui, r: Rect, radius: f32, c: Color) {
    ui.arc_from(r.cx(), r.cy(), radius, 1.8, (ui.time * 1.1).fract() as f32, 0.28, c);
    ui.repaint_after(1.0 / 60.0);
}
/// Points down at `t` 0 and up at 1.
fn chevron(ui: &Ui, r: Rect, t: f32, c: Color) {
    let (x, y, d) = (r.cx(), r.cy(), 2.2 * (1.0 - 2.0 * t));
    ui.line((x - 4.4, y - d), (x, y + d), 1.5, c);
    ui.line((x, y + d), (x + 4.4, y - d), 1.5, c);
}
/// Text that fades in when it changes.
fn swap_text(ui: &mut Ui, id: impl Hash, r: Rect, s: &str, t: T) {
    let k = ui.spring_from((id, s), 0.0, 1.0, Spring::SNAPPY).clamp(0.0, 1.0);
    if k > 0.995 {
        ui.text(r, s, t);
    } else {
        ui.layer(Layer { opacity: k, blur: (1.0 - k) * 4.0, offset: (0.0, (1.0 - k) * 5.0), ..Default::default() }, |ui| ui.text(r, s, t));
    }
}

// ---- panel ----

const W: f32 = 420.0;
const HEADER: f32 = 42.0;
const GAP: f32 = 8.0;
const TILE: f32 = 60.0;
const SWITCH: f32 = 74.0;
const SLIDER: f32 = 46.0;
const ROW: f32 = 36.0;
const LIST_HEAD: f32 = 36.0;
/// Rows a list shows before it scrolls; the half row tells there is more.
const LIST_MAX: f32 = 5.5;
/// Edge of a card to the rows inside it.
const IN: f32 = 8.0;
/// The island's own height spring, so blocks travel with the panel's edge.
const GROW: Spring = Spring { response: 0.36, damping: 0.84 };

const LABEL: T = T::new(12.5).medium().dim();
const VALUE: T = T::new(14.5).semibold();
const NAME: T = T::new(13.5).semibold();
const NUM: T = T::new(13.0).semibold().tabular().right();

const POWER: [(Power, &str, &str); 5] = [
    (Power::Lock, icons::LOCK, "Lock"),
    (Power::Sleep, icons::MOON, "Sleep"),
    (Power::SignOut, icons::SIGN_OUT, "Sign out"),
    (Power::Restart, icons::RESTART, "Restart"),
    (Power::Shutdown, icons::POWER, "Shut down"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Section {
    #[default]
    None,
    Power,
    Wifi,
    Bluetooth,
    Output,
}

/// Target heights of the parts that open and close; 0 = hidden.
#[derive(Clone, Copy, Debug)]
struct Plan {
    power: f32,
    wifi: f32,
    bluetooth: f32,
    brightness: f32,
    /// Volume and output device.
    sound: f32,
    outputs: f32,
    mixer: f32,
}

/// Animated height of one part.
#[derive(Clone, Copy, Default)]
struct Block {
    h: Anim,
    /// Height of its content, kept while it closes.
    full: f32,
}
impl Block {
    fn h(&self) -> f32 {
        self.h.v.max(0.0)
    }
    /// 0 closed .. 1 open
    fn t(&self) -> f32 {
        if self.full > 0.0 { (self.h.v / self.full).clamp(0.0, 1.0) } else { 0.0 }
    }
    /// Draws the content into `r`, fading and clipped while it moves.
    fn show(&self, ui: &mut Ui, r: Rect, f: impl FnOnce(&mut Ui, Rect)) {
        if r.h < 0.5 {
            return;
        }
        if self.h.settled() {
            f(ui, r);
        } else {
            let t = self.t();
            ui.layer(Layer { opacity: t * t, clip: Some((r, 12.0)), ..Default::default() }, |ui| f(ui, r));
        }
    }
}
/// The parts in `Plan`'s order.
type Blocks = [Block; 7];

#[derive(Default)]
pub struct QuickView {
    section: Section,
    /// None until the first frame after opening, which starts settled.
    blocks: Option<Blocks>,
    /// Height drawn last frame, without the header.
    drawn: f32,
    scan_at: f64,
    /// Row chosen with the arrow keys.
    sel: Option<usize>,
    /// Scroll the output list to the current device once it is up.
    reveal: bool,
    /// Power button waiting for a second click, and until when.
    armed: Option<(usize, f64)>,
}

fn list_h(rows: usize) -> f32 {
    LIST_HEAD + (rows as f32).min(LIST_MAX).max(1.3) * ROW + IN
}

impl Plan {
    fn new(section: Section, s: &State) -> Plan {
        let on = |c: bool, h: f32| if c { h } else { 0.0 };
        let (a, n) = (&s.audio, &s.net);
        Plan {
            power: on(section == Section::Power, SWITCH),
            wifi: on(section == Section::Wifi && n.wifi_on, list_h(n.networks.len() + (n.kind == NetKind::Ethernet) as usize)),
            bluetooth: on(section == Section::Bluetooth && n.bluetooth == Some(true), list_h(n.bt_devices.len())),
            brightness: on(a.brightness.is_some(), SLIDER),
            sound: on(!a.devices.is_empty(), SLIDER + ROW + IN),
            outputs: on(section == Section::Output, (a.devices.len() as f32).min(LIST_MAX) * ROW + 4.0),
            mixer: on(!a.apps.is_empty(), (a.apps.len() as f32).min(LIST_MAX) * ROW + 9.0),
        }
    }
    fn list(&self) -> [f32; 7] {
        [self.power, self.wifi, self.bluetooth, self.brightness, self.sound, self.outputs, self.mixer]
    }
    fn total(&self) -> f32 {
        let sound = if self.sound > 0.0 { self.sound + self.outputs + self.mixer } else { 0.0 };
        TILE + GAP + SWITCH + [self.power, self.wifi, self.bluetooth, self.brightness, sound].iter().filter(|h| **h > 0.0).map(|h| h + GAP).sum::<f32>()
    }
}

impl View for QuickView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        (W, PAD * 2.0 + HEADER + Plan::new(self.section, s).total())
    }

    fn open(&mut self, _ui: &mut Ui, _s: &mut State) {
        *self = QuickView::default();
        network::CMD.send(NetCmd::Watch(true));
        audio::CMD.send(AudioCmd::Refresh);
    }
    fn close(&mut self, _s: &mut State) {
        network::CMD.send(NetCmd::Watch(false));
    }

    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        // A radio that went off takes its list with it.
        if self.section == Section::Wifi && !s.net.wifi_on || self.section == Section::Bluetooth && s.net.bluetooth != Some(true) {
            self.section = Section::None;
        }
        let p = Plan::new(self.section, s);
        if self.section != Section::None && ui.key(vk::ESC) {
            self.expand(self.section);
        }
        let mut q = r.inset(PAD);
        let mut head = super::header(ui, &mut q, "Quick settings");
        let lit = ui.toggle_t("power-open", self.section == Section::Power);
        let b = head.cut_right(30.0).center(30.0, 30.0).offset(6.0, 0.0);
        ui.circle(b.cx(), b.cy(), 15.0, white(0.10 * lit));
        if ui.icon_button("power", b, icons::POWER, 15.0, white(0.7)).clicked {
            self.expand(Section::Power);
        }
        if ui.icon_button("settings", head.cut_right(34.0).center(30.0, 30.0).offset(6.0, 0.0), icons::SETTINGS, 15.0, white(0.7)).clicked {
            ui.cmd(Cmd::Open(Panel::Settings));
        }

        // The view follows the shrinking content, so nothing is cut off while a list closes.
        let fit = r.bottom() - q.y;
        let extra = (self.drawn + PAD - fit).max(0.0).min((self.drawn - p.total()).max(0.0));
        let view = rect(r.x, q.y, r.w, fit + extra);
        ui.scroll("body", view, p.total() + PAD + extra, |ui, c| {
            let end = self.body(ui, rect(c.x + PAD, c.y, c.w - PAD * 2.0, c.h), &p, s);
            self.drawn = end - c.y;
        });

        if self.section == Section::None && !s.audio.devices.is_empty() {
            for (k, d) in [(vk::LEFT, -1.0), (vk::RIGHT, 1.0)] {
                if ui.key(k) {
                    set_volume(s, step(s.audio.volume, d));
                }
            }
        }
    }
}

impl QuickView {
    /// Opens a section, or closes it if it is open. One at a time.
    fn expand(&mut self, to: Section) {
        self.section = if self.section == to { Section::None } else { to };
        self.sel = None;
        self.armed = None;
        self.scan_at = 0.0;
        self.reveal = true;
    }

    /// Returns the bottom edge.
    fn body(&mut self, ui: &mut Ui, r: Rect, p: &Plan, s: &mut State) -> f32 {
        let blocks = self.blocks.get_or_insert_with(|| p.list().map(|h| Block { h: Anim::at(h), full: h }));
        for (b, target) in blocks.iter_mut().zip(p.list()) {
            if target > 0.0 {
                b.full = target;
            }
            b.h.step(target, GROW, ui.dt);
            if !b.h.settled() {
                ui.repaint();
            }
        }
        let [power, wifi, bluetooth, brightness, sound, outputs, mixer] = *blocks;

        let mut y = r.y;
        let mut next = |b: &Block, h: f32| {
            let q = rect(r.x, y, r.w, h);
            y += h + GAP * b.t();
            q
        };
        let q = next(&power, power.h());
        power.show(ui, q, |ui, r| self.power(ui, Rect { h: SWITCH, ..r }, s));
        let fixed = Block { h: Anim::at(1.0), full: 1.0 };
        self.connections(ui, next(&fixed, TILE), s);
        let q = next(&wifi, wifi.h());
        wifi.show(ui, q, |ui, r| self.networks(ui, r, wifi.full, s));
        let q = next(&bluetooth, bluetooth.h());
        bluetooth.show(ui, q, |ui, r| paired(ui, r, bluetooth.full, s));
        switches(ui, next(&fixed, SWITCH), s);
        let q = next(&brightness, brightness.h());
        brightness.show(ui, q, |ui, r| bright(ui, r, s));
        let q = next(&sound, sound.h() + (outputs.h() + mixer.h()) * sound.t());
        sound.show(ui, q, |ui, r| self.sound(ui, r, &outputs, &mixer, s));
        y - GAP
    }

    fn connections(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let n = &s.net;
        let mut cells = r.cols(1 + n.bluetooth.is_some() as usize, GAP).into_iter();
        let Some(c) = cells.next() else { return };
        let ink = |t: f32, th: Theme| white(0.80).mix(th.on_strong, t);
        if n.wifi_available {
            let value = match () {
                _ if !n.wifi_on => "Off",
                _ if !n.joining.is_empty() => &n.joining,
                _ if n.kind == NetKind::Wifi => &n.name,
                _ => n.networks.iter().find(|w| w.connected).map_or("On", |w| &w.ssid),
            };
            let signal = if n.kind == NetKind::Wifi { n.signal } else { 1.0 };
            let (toggle, more) = tile(ui, "wifi", c, n.wifi_on, "Wi-Fi", value, Some(self.section == Section::Wifi), |ui, i, t| {
                let c = ink(t, ui.theme);
                signal_icon(ui, "tile", i, 16.0, signal, c);
            });
            if toggle {
                let on = !n.wifi_on;
                s.net.wifi_on = on;
                network::CMD.send(NetCmd::Wifi(on));
            }
            if more {
                self.expand(Section::Wifi);
            }
        } else {
            let (label, glyph, name) = match n.kind {
                NetKind::Offline => ("Network", NO_NETWORK, "Offline"),
                _ if n.name.is_empty() => ("Ethernet", icons::ETHERNET, "On"),
                _ => ("Ethernet", icons::ETHERNET, n.name.as_str()),
            };
            let (open, _) = tile(ui, "wired", c, n.kind != NetKind::Offline, label, name, None, |ui, i, t| {
                let c = ink(t, ui.theme);
                ui.icon(i, glyph, 16.0, c)
            });
            if open {
                settings_page(s, "ms-settings:network");
            }
        }
        let (Some(c), Some(on)) = (cells.next(), s.net.bluetooth) else { return };
        let live: Vec<&str> = s.net.bt_devices.iter().filter(|d| d.connected).map(|d| d.name.as_str()).collect();
        let value = match live[..] {
            _ if !on => "Off".to_string(),
            [] => "On".to_string(),
            [d] => d.to_string(),
            [d, ..] => format!("{d} +{}", live.len() - 1),
        };
        let (toggle, more) = tile(ui, "bluetooth", c, on, "Bluetooth", &value, Some(self.section == Section::Bluetooth), |ui, i, t| {
            let c = ink(t, ui.theme);
            ui.icon(i, icons::BLUETOOTH, 16.0, c)
        });
        if toggle {
            s.net.bluetooth = Some(!on);
            network::CMD.send(NetCmd::Bluetooth(!on));
        }
        if more {
            self.expand(Section::Bluetooth);
        }
    }

    fn networks(&mut self, ui: &mut Ui, r: Rect, full: f32, s: &mut State) {
        if self.section == Section::Wifi && s.time >= self.scan_at {
            self.scan_at = s.time + 12.0;
            network::CMD.send(NetCmd::Scan);
        }
        if self.section == Section::Wifi {
            ui.repaint_after(self.scan_at - s.time);
        }
        let mut r = list_card(ui, "wifi-settings", r, full, "Networks", s.net.scanning, s, "ms-settings:network-wifi");
        if s.net.kind == NetKind::Ethernet {
            let mut q = r.cut_top(ROW).inset_xy(10.0, 0.0);
            let (c, accent) = (ui.theme.text, ui.theme.accent);
            ui.icon(q.cut_left(18.0), icons::ETHERNET, 15.0, c);
            q.cut_left(10.0);
            ui.icon(q.cut_right(18.0), icons::CHECK, 13.0, accent);
            ui.text(q, &s.net.name, NAME);
        }
        let n = &s.net;
        if n.networks.is_empty() {
            if n.kind != NetKind::Ethernet && !n.scanning {
                ui.icon(r, icons::WIFI, 20.0, white(0.25));
            }
            return;
        }
        let pick = self.keys(ui, Section::Wifi, "networks", n.networks.len(), r.h);
        let (mut join, mut leave) = (None, false);
        ui.scroll("networks", r, n.networks.len() as f32 * ROW, |ui, c| {
            for (i, w) in n.networks.iter().enumerate() {
                let (row, q) = list_row(ui, ("net", &w.ssid), c, i, self.sel == Some(i), !w.connected);
                let mut q2 = row.inset_xy(10.0, 0.0);
                let known = w.connected || w.known;
                let c = ui.theme.text.fade(if known { 1.0 } else { 0.72 });
                signal_icon(ui, ("bars", &w.ssid), q2.cut_left(18.0), 15.0, w.signal, c);
                q2.cut_left(10.0);
                let end = q2.cut_right(18.0);
                if n.joining == w.ssid {
                    let c = ui.theme.accent;
                    spinner(ui, end, 6.5, c);
                } else if w.connected {
                    let h = ui.interact(("over", &w.ssid), row);
                    let over = end.center(28.0, 28.0);
                    let b = ui.interact(("leave", &w.ssid), over);
                    let t = h.hover_t.max(b.hover_t);
                    let accent = ui.theme.accent;
                    ui.circle(over.cx(), over.cy(), 13.0, white(0.12 * b.hover_t));
                    ui.icon(end, icons::CHECK, 13.0, accent.fade(1.0 - t));
                    ui.icon(end, icons::CLOSE, 11.0 * (1.0 - 0.1 * b.press_t), white(0.75 * t));
                    leave |= b.clicked;
                } else if n.failed == w.ssid {
                    let c = ui.theme.warn;
                    ui.icon(end, WARNING, 13.0, c);
                } else if w.secure && !w.known {
                    ui.icon(end, icons::LOCK, 12.0, white(0.38));
                }
                ui.text(q2, &w.ssid, NAME.color(c));
                if (q.clicked || pick == Some(i)) && !w.connected && n.joining.is_empty() {
                    join = Some(w.ssid.clone());
                }
            }
        });
        if leave {
            network::CMD.send(NetCmd::Disconnect);
            for w in &mut s.net.networks {
                w.connected = false;
            }
        }
        if let Some(ssid) = join {
            network::CMD.send(NetCmd::Connect(ssid));
        }
    }

    fn sound(&mut self, ui: &mut Ui, card: Rect, outputs: &Block, mix: &Block, s: &mut State) {
        ui.card(card);
        volume_control(ui, rect(card.x, card.y, card.w, SLIDER).inset_xy(14.0, 0.0), s);

        let mut y = card.y + SLIDER;
        let r = card.inset_xy(IN, 0.0);
        let row = rect(r.x, y, r.w, ROW);
        y += ROW;
        let q = ui.interact("output", row);
        ui.fill(row, 10.0, white(0.05 + 0.05 * q.hover_t - 0.02 * q.press_t));
        let (t, now) = (ui.toggle_t("outputs-open", self.section == Section::Output), s.audio.devices.iter().find(|d| d.default));
        let mut inner = row.inset_xy(10.0, 0.0);
        chevron(ui, inner.cut_right(18.0), t, white(0.6));
        inner.cut_right(8.0);
        // The open list shows the device itself.
        if let Some(d) = now
            && t < 0.5
        {
            device(ui, inner, d, 1.0 - 2.0 * t);
        }
        ui.text(inner, "Output", LABEL.color(white(0.60 * (2.0 * t - 1.0).max(0.0))));
        if q.clicked {
            self.expand(Section::Output);
        }

        outputs.show(ui, rect(r.x, y, r.w, outputs.h()), |ui, r| self.outputs(ui, Rect { y: r.y + 4.0, h: outputs.full - 4.0, ..r }, s));
        y += outputs.h();
        mix.show(ui, rect(r.x, y, r.w, mix.h()), |ui, r| {
            ui.fill(rect(r.x + 6.0, r.y + 5.0, r.w - 12.0, 1.0), 0.0, white(0.07));
            mixer(ui, Rect { y: r.y + 9.0, h: mix.full - 9.0, ..r }, s);
        });
    }

    fn outputs(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let n = s.audio.devices.len();
        let mut pick = self.keys(ui, Section::Output, "outputs", n, r.h);
        ui.scroll("outputs", r, n as f32 * ROW, |ui, c| {
            for (i, d) in s.audio.devices.iter().enumerate() {
                let (row, q) = list_row(ui, ("out", &d.id), c, i, self.sel == Some(i), true);
                let t = ui.toggle_t(("cur", &d.id), d.default);
                let mut inner = row.inset_xy(10.0, 0.0);
                let accent = ui.theme.accent;
                ui.icon(inner.cut_right(18.0), icons::CHECK, 13.0, accent.fade(t));
                inner.cut_right(8.0);
                device(ui, inner, d, 0.75 + 0.25 * t.max(q.hover_t));
                if q.clicked {
                    pick = Some(i);
                }
            }
        });
        if std::mem::take(&mut self.reveal)
            && let Some(i) = s.audio.devices.iter().position(|d| d.default)
        {
            ui.scroll_to("outputs", r.h, i as f32 * ROW, ROW * 1.5);
        }
        if let Some(i) = pick
            && !s.audio.devices[i].default
        {
            for (j, d) in s.audio.devices.iter_mut().enumerate() {
                d.default = i == j;
            }
            audio::CMD.send(AudioCmd::Device(s.audio.devices[i].id.clone()));
        }
    }

    fn power(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if self.armed.is_some_and(|a| s.time > a.1) {
            self.armed = None;
        }
        if let Some((_, until)) = self.armed {
            ui.repaint_after(until - s.time + 0.02);
        }
        for (i, (c, (what, glyph, label))) in r.cols(POWER.len(), GAP).into_iter().zip(POWER).enumerate() {
            let q = ui.card_button(("power", i), c);
            let sure = self.armed.is_some_and(|a| a.0 == i);
            let t = ui.toggle_t(("armed", i), sure);
            let bad = ui.theme.bad;
            ui.fill(c, 12.0, bad.fade(0.85 * t));
            ui.icon(rect(c.x, c.y + 13.0, c.w, 24.0), glyph, 17.0, white(0.92));
            let l = rect(c.x, c.bottom() - 30.0, c.w, 18.0);
            swap_text(ui, ("power-label", i), l, if sure { "Confirm" } else { label }, T::new(12.0).medium().color(white(0.70 + 0.25 * t)).center());
            if q.clicked {
                // Nothing open is lost by locking or sleeping; the rest asks once more.
                if sure || matches!(what, Power::Lock | Power::Sleep) {
                    self.armed = None;
                    ui.cmd(Cmd::Close);
                    search::CMD.send(SearchCmd::Power(what));
                } else {
                    self.armed = Some((i, s.time + 3.0));
                }
            }
        }
    }

    /// Arrow keys and Enter in an open list. Returns the row to act on.
    fn keys(&mut self, ui: &mut Ui, of: Section, list: &str, n: usize, view_h: f32) -> Option<usize> {
        if n == 0 || self.section != of {
            return None;
        }
        let (down, up) = (ui.key(vk::DOWN), ui.key(vk::UP));
        if down || up {
            let i = match self.sel {
                None => {
                    if down {
                        0
                    } else {
                        n - 1
                    }
                }
                Some(i) => (i + if down { 1 } else { n - 1 }) % n,
            };
            self.sel = Some(i);
            ui.scroll_to(list, view_h, i as f32 * ROW, ROW);
        }
        self.sel.filter(|i| *i < n && ui.key(vk::ENTER))
    }
}

fn settings_page(s: &State, uri: &str) {
    if !s.demo {
        shell::open(uri);
    }
}

/// Wide tile: round switch, label over value, and a chevron when it opens a list.
/// Returns (clicked, chevron clicked).
#[allow(clippy::too_many_arguments)]
fn tile(ui: &mut Ui, id: &str, r: Rect, on: bool, label: &str, value: &str, open: Option<bool>, icon: impl FnOnce(&mut Ui, Rect, f32)) -> (bool, bool) {
    ui.scope(("tile", id), |ui| {
        let q = ui.card_button("tile", r);
        let t = ui.toggle_t("on", on);
        let th = ui.theme;
        let mut inner = r.inset_xy(12.0, 0.0);
        let i = inner.cut_left(34.0).center(34.0, 34.0);
        ui.circle(i.cx(), i.cy(), 17.0 * (1.0 - 0.06 * q.press_t), th.track.mix(th.strong, t));
        icon(ui, i, t);
        inner.cut_left(10.0);
        let mut more = false;
        if let Some(open) = open {
            let c = inner.cut_right(22.0);
            let v = ui.toggle_t("more", on);
            if on {
                let hit = rect(c.x - 6.0, r.y, r.right() - c.x + 6.0, r.h);
                let m = ui.interact("chevron", hit);
                ui.circle(c.cx() + 2.0, c.cy(), 14.0, white(0.10 * m.hover_t));
                more = m.clicked;
            }
            let k = ui.toggle_t("open", open && on);
            chevron(ui, c.offset(2.0, 0.0), k, white(0.65 * v));
        }
        ui.text(rect(inner.x, r.y + 10.0, inner.w, 18.0), label, LABEL);
        swap_text(ui, "value", rect(inner.x, r.y + 28.0, inner.w, 21.0), value, VALUE.color(white(0.60 + 0.35 * t)));
        (q.clicked, more)
    })
}

fn switches(ui: &mut Ui, r: Rect, s: &mut State) {
    let th = ui.theme;
    let mut cells = r.cols(2 + s.audio.mic as usize, GAP).into_iter();
    let mut switch = |ui: &mut Ui, on: bool, glyph: [&str; 2], label: &str, lit: Color, ink: Color| {
        let Some(c) = cells.next() else { return false };
        let q = ui.card_button(("switch", label), c);
        let t = ui.toggle_t(("switch-on", label), on);
        let i = rect(c.x, c.y + 11.0, c.w, 32.0);
        ui.circle(i.cx(), i.cy(), 16.0 * (1.0 - 0.06 * q.press_t), th.track.mix(lit, t));
        ui.icon(i, glyph[0], 15.0, white(0.80 * (1.0 - t)));
        ui.icon(i, glyph[1], 15.0, ink.fade(t));
        ui.text(rect(c.x, c.y + 48.0, c.w, 18.0), label, T::new(12.0).medium().color(white(0.62 + 0.30 * t)).center());
        q.clicked
    };
    if switch(ui, s.notes.dnd, [icons::BELL, BELL_OFF], "Do not disturb", th.strong, th.on_strong) {
        s.notes.dnd = !s.notes.dnd;
        notifications::CMD.send(NoteCmd::Dnd(s.notes.dnd));
    }
    if switch(ui, s.audio.dark, [CONTRAST, CONTRAST], "Dark mode", th.strong, th.on_strong) {
        s.audio.dark = !s.audio.dark;
        audio::CMD.send(AudioCmd::Dark(s.audio.dark));
    }
    if s.audio.mic && switch(ui, s.audio.mic_muted, [icons::MIC, MIC_OFF], "Microphone", th.bad, white(0.95)) {
        s.audio.mic_muted = !s.audio.mic_muted;
        audio::CMD.send(AudioCmd::ToggleMic);
    }
}

/// Default output, shared by Quick settings and the media player.
pub(super) fn volume_control(ui: &mut Ui, mut r: Rect, s: &mut State) {
    let compact = r.w < 160.0;
    let b = r.cut_left(18.0);
    let q = ui.interact("mute", b.center(30.0, 30.0));
    ui.circle(b.cx(), b.cy(), 15.0, ui.theme.text.fade(0.10 * q.hover_t));
    let size = if compact { 14.0 } else { 16.0 };
    volume_icon(ui, "vol", b, size * (1.0 - 0.1 * q.press_t), s.audio.volume, s.audio.muted, ui.theme.text);
    if q.clicked {
        toggle_mute(s);
    }
    let mut v = s.audio.volume;
    let live = 1.0 - 0.6 * ui.toggle_t("silent", s.audio.muted);
    let changed = if compact {
        r.cut_left(10.0);
        dim(ui, live, |ui| ui.slider("volume", r, &mut v))
    } else {
        level(ui, "volume", r, &mut v, live)
    };
    if changed && !s.audio.devices.is_empty() {
        set_volume(s, v);
    }
}

/// Slider with its percentage. `live` dims the bar.
fn level(ui: &mut Ui, id: &str, mut r: Rect, v: &mut f32, live: f32) -> bool {
    let num = r.cut_right(34.0);
    r.cut_left(14.0);
    r.cut_right(6.0);
    ui.text(num, &format!("{:.0}", *v * 100.0), NUM.color(white(0.35 + 0.35 * live)));
    dim(ui, live, |ui| ui.slider(id, r, v))
}
fn dim<R>(ui: &mut Ui, k: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
    if k > 0.995 { f(ui) } else { ui.layer(Layer { opacity: k, ..Default::default() }, f) }
}

fn paired(ui: &mut Ui, r: Rect, full: f32, s: &mut State) {
    let r = list_card(ui, "bt-settings", r, full, "Devices", false, s, "ms-settings:bluetooth");
    let all = &s.net.bt_devices;
    if all.is_empty() {
        return ui.icon(r, icons::BLUETOOTH, 20.0, white(0.25));
    }
    ui.scroll("paired", r, all.len() as f32 * ROW, |ui, c| {
        for (i, d) in all.iter().enumerate() {
            let y = ui.spring(("dev-y", &d.name), i as f32 * ROW, Spring::SNAPPY);
            let t = ui.toggle_t(("dev-on", &d.name), d.connected);
            let mut q = rect(c.x, c.y + y, c.w, ROW).inset_xy(10.0, 0.0);
            let ink = white(0.55).mix(ui.theme.text, t);
            ui.icon(q.cut_left(18.0), d.glyph, 15.0, ink);
            q.cut_left(10.0);
            let accent = ui.theme.accent;
            ui.icon(q.cut_right(18.0), icons::CHECK, 13.0, accent.fade(t));
            ui.text(q, &d.name, NAME.color(ink));
        }
    });
}

fn bright(ui: &mut Ui, r: Rect, s: &mut State) {
    ui.card(r);
    let mut r = Rect { h: SLIDER, ..r }.inset_xy(14.0, 0.0);
    let c = ui.theme.text;
    ui.icon(r.cut_left(18.0), icons::BRIGHTNESS, 16.0, c);
    let mut v = s.audio.brightness.unwrap_or(0.0);
    if level(ui, "brightness", r, &mut v, 1.0) {
        s.audio.brightness = Some(v);
        audio::CMD.send(AudioCmd::Brightness(v));
    }
}

fn device(ui: &mut Ui, mut r: Rect, d: &audio::Device, k: f32) {
    ui.icon(r.cut_left(18.0), d.glyph, 15.0, white(0.92 * k));
    r.cut_left(10.0);
    let w = ui.text(r, &d.name, NAME.color(white(0.95 * k)));
    r.cut_left(w + 7.0);
    if r.w > 30.0 {
        ui.text(r, &d.detail, T::new(13.0).medium().color(white(0.45 * k)));
    }
}

fn mixer(ui: &mut Ui, r: Rect, s: &mut State) {
    let n = s.audio.apps.len();
    ui.scroll("mixer", r, n as f32 * ROW, |ui, c| {
        for (i, a) in s.audio.apps.iter_mut().enumerate() {
            let y = ui.spring(("app-y", a.pid), i as f32 * ROW, Spring::SNAPPY);
            let live = 1.0 - 0.6 * ui.toggle_t(("app-silent", a.pid), a.muted);
            let mut q = rect(c.x, c.y + y, c.w, ROW).inset_xy(6.0, 0.0);
            let i = q.cut_left(18.0);
            match &a.icon {
                Some(img) => ui.image_fit(img, i.center(18.0, 18.0), live),
                None => ui.symbol(i, if a.pid == 0 { icons::BELL } else { icons::APP }, 15.0, 0.8 * live),
            }
            q.cut_left(10.0);
            ui.text(q.cut_left(104.0), &a.name, T::new(13.0).medium().color(white(0.35 + 0.55 * live)));
            let b = q.cut_right(28.0).center(28.0, 28.0);
            let m = ui.interact(("app-mute", a.pid), b);
            ui.circle(b.cx(), b.cy(), 14.0, white(0.10 * m.hover_t));
            volume_icon(ui, ("app-vol", a.pid), b, 14.0 * (1.0 - 0.1 * m.press_t), a.volume, a.muted, white(0.62 + 0.3 * m.hover_t));
            if m.clicked {
                a.muted = !a.muted;
                audio::CMD.send(AudioCmd::AppMute(a.pid));
            }
            q.cut_left(12.0);
            q.cut_right(10.0);
            if dim(ui, live, |ui| ui.slider(("app", a.pid), q, &mut a.volume)) {
                a.muted &= a.volume <= 0.0;
                audio::CMD.send(AudioCmd::AppVolume(a.pid, a.volume));
            }
        }
    });
}

/// Card with a title and a button to the matching Windows page. Returns the space for rows.
fn list_card(ui: &mut Ui, id: &str, r: Rect, full: f32, title: &str, busy: bool, s: &State, page: &str) -> Rect {
    ui.card(r);
    let mut r = Rect { h: full, ..r }.inset_xy(IN, 0.0);
    let mut h = r.cut_top(LIST_HEAD);
    r.h -= IN;
    let b = h.cut_right(30.0).center(26.0, 26.0);
    if ui.icon_button(id, b, icons::OPEN, 12.5, white(0.55)).clicked {
        settings_page(s, page);
    }
    h.cut_left(10.0);
    let w = ui.text(h, title, LABEL);
    let t = ui.toggle_t((id, "busy"), busy);
    if t > 0.0 {
        spinner(ui, rect(h.x + w + 8.0, h.y, 12.0, h.h), 4.5, white(0.5 * t));
    }
    r
}
/// Row `i` of a list, sliding to its place. The response is empty unless it is `active`.
fn list_row(ui: &mut Ui, id: impl Hash, list: Rect, i: usize, selected: bool, active: bool) -> (Rect, Response) {
    let id = ui.id(id);
    let y = ui.spring((id, "y"), i as f32 * ROW, Spring::SNAPPY);
    let r = rect(list.x, list.y + y, list.w, ROW);
    let q = if active { ui.interact(id, r) } else { Response::default() };
    let t = ui.toggle_t((id, "sel"), selected).max(q.hover_t);
    ui.fill(r, 10.0, white((0.08 - 0.02 * q.press_t) * t));
    (r, q)
}

// ---- read-out ----

pub struct OsdCompact;

impl Compact for OsdCompact {
    fn active(&self, s: &State) -> bool {
        s.osd.as_ref().is_some_and(|o| s.time < o.until)
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        270.0
    }
    fn target(&self) -> Panel {
        Panel::Quick
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let Some(mut o) = s.osd.clone() else { return };
        let q = ui.interact("osd", r);
        if q.clicked {
            ui.cmd(Cmd::Open(Panel::Quick));
        }
        let bright = o.kind == OsdKind::Brightness;
        if q.hovered {
            if ui.input.wheel != 0.0 {
                if !bright {
                    nudge_volume(ui, s);
                } else if let Some(b) = s.audio.brightness {
                    let v = step(b, std::mem::take(&mut ui.input.wheel));
                    s.audio.brightness = Some(v);
                    audio::CMD.send(AudioCmd::Brightness(v));
                    audio::show_osd(s, OsdKind::Brightness, v);
                }
            }
            // Stays while the pointer is on it.
            if let Some(o) = &mut s.osd {
                o.until = o.until.max(s.time + 0.8);
            }
            o = s.osd.clone().unwrap_or(o);
        }
        ui.repaint_after(o.until - s.time + 0.01);

        let muted = o.kind == OsdKind::Muted;
        let mut r = r.inset_xy(14.0, 0.0);
        // A badge for whatever is underneath sits at the right end.
        if s.media.active && s.media.playing || s.focus.session.is_some() || !s.timers.items.is_empty() {
            r.cut_right(24.0);
        }
        let i = r.cut_left(20.0);
        let c = ui.theme.text;
        let t = ui.toggle_t("bright", bright);
        if t > 0.0 {
            ui.icon(i, icons::BRIGHTNESS, 17.0, c.fade(t));
        }
        if t < 1.0 {
            volume_icon(ui, "vol", i, 17.0, o.value, muted, c.fade(1.0 - t));
        }
        let live = 1.0 - 0.65 * ui.toggle_t("muted", muted);
        let v = ui.spring("v", o.value, Spring { response: 0.18, damping: 1.0 }).clamp(0.0, 1.0);
        let num = r.cut_right(34.0);
        ui.text(num, &format!("{:.0}", v * 100.0), T::new(15.0).semibold().tabular().right().color(white(0.95 * live)));
        r.cut_left(12.0);
        r.cut_right(4.0);
        ui.progress(r.left_center(r.w, 6.0), v, white(0.92 * live));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_steps() {
        assert!((step(0.62, 1.0) - 0.64).abs() < 1e-6);
        assert!((step(0.6149, 1.0) - 0.63).abs() < 1e-6);
        assert!((step(0.50, 0.25) - 0.505).abs() < 1e-6);
        assert_eq!(step(0.99, 3.0), 1.0);
        assert_eq!(step(0.01, -2.0), 0.0);
    }

    #[test]
    fn plan_counts_only_what_shows() {
        let mut s = State::demo(Default::default());
        let base = Plan::new(Section::None, &s).total();
        assert!(Plan::new(Section::Wifi, &s).total() > base);
        s.net.wifi_on = false;
        assert_eq!(Plan::new(Section::Wifi, &s).total(), base);
        s.audio.brightness = None;
        assert_eq!(Plan::new(Section::None, &s).total(), base - SLIDER - GAP);
        s.audio.devices.clear();
        assert_eq!(Plan::new(Section::Output, &s).total(), TILE + GAP + SWITCH);
    }
}
