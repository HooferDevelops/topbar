//! Pills and center island panels shared by drop-in widgets.
mod native;
use super::Pill;
use crate::gfx::{T, icons};
use crate::island::{self, PAD, Panel, View};
use crate::services::mods::{self, Widget};
use crate::state::State;
use crate::ui::*;
use std::hash::{DefaultHasher, Hash, Hasher};

const TEXT: T = T::new(14.0).semibold().tabular();
const ROW: f32 = 38.0;

fn panel_key(id: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    hash.finish()
}

fn has_details(w: &Widget) -> bool {
    !w.rows.is_empty() || w.native.as_ref().is_some_and(|p| p.panel[0] > 0.0)
}

pub struct WidgetPill {
    id: String,
    text: String,
    resources: native::Resources,
}

impl WidgetPill {
    pub fn new(id: &str) -> Self {
        Self { id: id.to_owned(), text: String::new(), resources: native::Resources::default() }
    }
}

fn meter(ui: &mut Ui, r: Rect, w: &Widget, field: &str, s: &State) {
    let v = ui.spring("meter", w.fraction(field, s).unwrap_or_default(), Spring::SMOOTH);
    ui.progress(r, v, ui.theme.accent);
}

fn value(ui: &mut Ui, r: Rect, text: &str, style: T) {
    if text.len() <= 24 && text.bytes().any(|b| b.is_ascii_digit()) && ui.text_w(text, style) <= r.w {
        ui.rolling_text("value", r, text, style);
    } else {
        ui.text(r, text, style);
    }
}

impl Pill for WidgetPill {
    fn visible(&self, s: &State) -> bool {
        s.mods.contains_key(&self.id) && mods::enabled(&s.cfg, &self.id)
    }

    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let Some(w) = s.mods.get(&self.id) else { return 0.0 };
        if let Some(plugin) = &w.native {
            return self.resources.width(plugin);
        }
        w.render(mods::override_value(s, &self.id, "text", &w.text), s, &mut self.text);
        if s.cfg.edge.vertical() {
            return super::SIDE_W + if w.meter.is_some() { 8.0 } else { 0.0 };
        }
        let icon = if mods::override_value(s, &self.id, "icon", &w.icon).is_empty() { 0.0 } else { 23.0 };
        let bar = if w.meter.is_some() { 44.0 } else { 0.0 };
        24.0 + icon + bar + ui.text_w(&self.text, TEXT).clamp(8.0, 208.0)
    }

    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let Some(w) = s.mods.get(&self.id).filter(|_| mods::enabled(&s.cfg, &self.id)) else { return };
        if has_details(w) || w.open.is_some() {
            let q = ui.interact("widget", r);
            super::ram::hover(ui, r, q);
            if q.clicked {
                let panel = w.open.as_deref().and_then(mods::panel).unwrap_or_else(|| Panel::Widget(panel_key(&self.id)));
                ui.cmd(Cmd::Toggle(panel));
            }
        }
        if let Some(p) = &w.native {
            return native::draw(ui, r, s, &self.id, p, false, &mut self.resources);
        }
        let mut content = r.inset_xy(12.0, 0.0);
        let icon = mods::override_value(s, &self.id, "icon", &w.icon);
        if s.cfg.edge.vertical() {
            let mut c = r.inset_xy(5., 8.);
            if let Some(m) = &w.meter {
                meter(ui, c.cut_bottom(8.).center(30., 4.), w, m, s);
            }
            if !icon.is_empty() {
                let h = if self.text.is_empty() { c.h } else { 18. };
                ui.symbol(c.cut_top(h), mods::glyph(icon), 16., 1.);
            }
            value(ui, c, &self.text, T::new(12.).semibold().center());
            return;
        }
        if !icon.is_empty() {
            ui.symbol(content.cut_left(23.0).left_center(16.0, 16.0), mods::glyph(icon), 16.0, 1.0);
        }
        if let Some(m) = &w.meter {
            meter(ui, content.cut_right(44.0).right_center(36.0, 5.0), w, m, s);
        }
        value(ui, content, &self.text, TEXT);
    }
}

pub(crate) struct Details {
    id: String,
    selected: Option<usize>,
    text: String,
    resources: native::Resources,
}

impl Details {
    pub(crate) fn new(key: u64, s: &State) -> Self {
        // Keep only the filename key so hot reloads replace the data and DLL in place.
        let id = s.mods.keys().find(|id| panel_key(id) == key).cloned().unwrap_or_default();
        Self { id, selected: None, text: String::new(), resources: native::Resources::default() }
    }
}

impl View for Details {
    fn open(&mut self, _: &mut Ui, _: &mut State) {
        self.selected = None;
    }

    fn size(&mut self, _: &mut Ui, s: &State) -> (f32, f32) {
        if let Some(plugin) = s.mods.get(&self.id).and_then(|w| w.native.as_ref()) {
            return plugin.panel.into();
        }
        let rows = s.mods.get(&self.id).map_or(0, |w| w.rows.len());
        (340.0, PAD * 2.0 + 42.0 + rows as f32 * ROW)
    }

    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let Some(w) = s.mods.get(&self.id).filter(|w| mods::enabled(&s.cfg, &self.id) && has_details(w)) else {
            if ui.enabled() {
                ui.cmd(Cmd::Close);
            }
            return;
        };
        if let Some(p) = &w.native {
            return native::draw(ui, r, s, &self.id, p, true, &mut self.resources);
        }
        let mut body = r.inset(PAD);
        island::header(ui, &mut body, &w.name);
        let n = w.rows.len();
        for (key, delta) in [(vk::DOWN, 1), (vk::UP, n - 1)] {
            if ui.key(key) {
                let start = self.selected.unwrap_or(if key == vk::DOWN { n - 1 } else { 0 });
                self.selected = (1..=n).map(|i| (start + delta * i) % n).find(|&i| w.rows[i].open.is_some());
            }
        }
        let enter = ui.key(vk::ENTER);
        for (i, row) in w.rows.iter().enumerate() {
            let r = body.cut_top(ROW).inset_xy(0.0, 1.0);
            ui.scope((&self.id, i), |ui| {
                let mut line = r.inset_xy(10.0, 0.0);
                if let Some(action) = &row.open {
                    let q = ui.interact("row", r);
                    if q.hovered {
                        self.selected = Some(i);
                    }
                    let selected = self.selected == Some(i);
                    let t = ui.toggle_t("selected", selected);
                    ui.fill(r, 10.0, white(0.09 * t + 0.04 * q.press_t));
                    ui.symbol(line.cut_right(18.0).right_center(10.0, 10.0), icons::CHEVRON_RIGHT, 10.0, 0.55);
                    if (q.clicked || (enter && selected))
                        && let Some(p) = mods::panel(action)
                    {
                        ui.cmd(Cmd::Open(p));
                    }
                }
                if let Some(m) = &row.meter {
                    meter(ui, line.cut_right(56.0).right_center(46.0, 5.0), w, m, s);
                }
                let label = line.cut_left(if row.value.is_empty() { line.w } else { line.w * 0.48 });
                ui.text(label, &row.label, T::new(13.0).medium().dim());
                w.render(&row.value, s, &mut self.text);
                value(ui, line, &self.text, TEXT.right());
            });
        }
    }
}
