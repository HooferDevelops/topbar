//! Settings for installed JSON widgets and trusted native plugins.
use super::{CAPTION, CHIP, LABEL, Page, VALUE};
use crate::bar::edit;
use crate::config::{self, Config};
use crate::gfx::{Layer, T, icons};
use crate::services::mods::{self, CMD, Command, Info, Kind, OptionField};
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub(super) struct Browser {
    editor: Option<Editor>,
    selected: Option<usize>,
}

struct Editor {
    id: String,
    fields: Vec<OptionField>,
    values: Vec<String>,
    side: usize,
    focus: Option<usize>,
    error: Option<String>,
}

fn placement(cfg: &Config, id: &str) -> usize {
    if cfg.left.iter().any(|x| x == id) {
        0
    } else if cfg.right.iter().any(|x| x == id) {
        1
    } else {
        2
    }
}

fn position(cfg: &mut Config, id: &str, side: usize) {
    if placement(cfg, id) == side {
        return;
    }
    for list in [&mut cfg.left, &mut cfg.right] {
        list.retain(|x| x != id);
        edit::tidy(list);
    }
    cfg.hidden_mods.retain(|x| x != id);
    match side {
        0 => cfg.left.insert(0, id.into()),
        1 => cfg.right.push(id.into()),
        _ => cfg.hidden_mods.push(id.into()),
    }
}

fn toggle(ui: &mut Ui, r: Rect, s: &State, id: &str, keyboard: bool) {
    let mut on = mods::enabled(&s.cfg, id);
    if ui.toggle("enabled", r, &mut on) || keyboard {
        let disabled = mods::enabled(&s.cfg, id);
        config::update(|c| c.widgets.entry(id.to_owned()).or_default().disabled = disabled);
        ui.repaint();
    }
}

fn action(ui: &mut Ui, r: Rect, glyph: &str, label: &str, primary: bool) -> bool {
    let q = ui.interact(label, r);
    let th = ui.theme;
    let color = if primary { th.on_strong } else { th.text };
    let base = if primary { th.strong } else { th.card };
    ui.fill(r, 12.0, base.mix(th.text, 0.08 * q.hover_t).fade(1.0 - 0.2 * q.press_t));
    let t = T::new(13.0).semibold().color(color);
    let width = ui.text_w(label, t);
    let mut inner = r.center(width + 22.0, r.h);
    ui.icon(inner.cut_left(15.0), glyph, 14.0, color);
    inner.cut_left(7.0);
    ui.text(inner, label, t);
    q.clicked
}

fn emblem(ui: &mut Ui, r: Rect, icon: &str) {
    ui.fill(r, 10.0, ui.theme.accent.fade(0.11));
    ui.symbol(r, if icon.is_empty() { icons::APP } else { mods::glyph(icon) }, 16.0, 0.96);
}

fn notice(s: &mut State, text: &str) {
    s.mod_notice = Some((s.time, true, text.into()));
}

fn back_to_top(ui: &mut Ui) {
    ui.clear_focus();
    ui.scroll_to(("scroll", Page::Mods), 0., 0., 0.);
    ui.repaint();
}

impl Browser {
    pub(super) fn ui(&mut self, ui: &mut Ui, area: &mut Rect, s: &mut State) {
        if let Some(e) = &mut self.editor {
            if let Some(entry) = s.mod_list.get(&e.id) {
                if entry.fields != e.fields {
                    *e = Editor::new(&e.id, entry, &s.cfg);
                }
                let k = ui.spring_from(("mod-entry", &e.id), 0., 1., Spring::SNAPPY).clamp(0., 1.);
                let done = ui.layer(Layer { opacity: k, offset: ((1. - k) * 10., 0.), ..Default::default() }, |ui| e.ui(ui, area, s, entry));
                if let Some(saved) = done {
                    if saved {
                        notice(s, "Saved");
                    }
                    self.editor = None;
                    back_to_top(ui);
                }
                return;
            }
            self.editor = None;
            back_to_top(ui);
        }
        let buttons = area.cut_top(36.).cols(4, 8.);
        if action(ui, buttons[0], icons::ADD, "Install…", true) && !s.demo {
            CMD.send(Command::Browse);
        }
        if action(ui, buttons[1], icons::REFRESH, "Reload", false) {
            if s.demo {
                notice(s, "Reloaded");
            } else {
                CMD.send(Command::Reload);
            }
            ui.repaint();
        }
        if action(ui, buttons[2], icons::FOLDER, "Folder", false) && !s.demo {
            crate::services::spawn("mods-folder", || crate::platform::shell::open(&config::dir().join("mods").display().to_string()));
        }
        if action(ui, buttons[3], icons::FILE, "Docs", false) && !s.demo {
            CMD.send(Command::Docs);
        }
        area.cut_top(10.);
        let mut head = area.cut_top(34.).inset_xy(4., 0.);
        ui.text(head.cut_left(65.), "Installed", CAPTION);
        ui.rolling_text("count", head.cut_left(30.), &s.mod_list.len().to_string(), CAPTION);
        if let Some((time, ok, text)) = &s.mod_notice {
            let remaining = *time + 3.5 - s.time;
            if remaining > 0. {
                let c = if *ok { ui.theme.good } else { ui.theme.bad };
                ui.text(head, text, VALUE.right().color(c));
                ui.repaint_after(remaining);
            }
        }
        let n = s.mod_list.len();
        if n == 0 {
            let empty = area.cut_top(74.);
            ui.card(empty);
            ui.text(empty, "No widgets", LABEL.center().dim());
            self.selected = None;
        } else {
            if let Some(i) = self.selected {
                self.selected = Some(i.min(n - 1));
            }
            let tab = ui.key(vk::TAB);
            let back = ui.key_with(vk::TAB, false, true, false);
            let down = self.selected.is_some() && ui.key(vk::DOWN);
            let up = self.selected.is_some() && ui.key(vk::UP);
            if tab || down || up || back {
                self.selected = Some(if tab || down { (self.selected.unwrap_or(n - 1) + 1) % n } else { (self.selected.unwrap_or(0) + n - 1) % n });
                if let Some(clip) = ui.clip_rect() {
                    ui.scroll_to(("scroll", Page::Mods), clip.h, 80. + self.selected.unwrap_or(0) as f32 * 56., 56.);
                }
                ui.repaint();
            }
            if self.selected.is_some() && ui.key(vk::ESC) {
                self.selected = None;
                ui.repaint();
            }
            let enter = ui.key(vk::ENTER);
            let space = ui.key(vk::SPACE);
            for (index, (id, item)) in s.mod_list.iter().enumerate() {
                let card = area.cut_top(56.).inset_xy(0., 3.);
                let selected = self.selected == Some(index);
                let clicked = ui.scope(("widget", id), |ui| {
                    let mut r = card.inset_xy(12., 0.);
                    let b = r.cut_right(38.);
                    r.cut_right(12.);
                    let q = ui.interact("configure", rect(card.x, card.y, card.w - 58., card.h));
                    let k = ui.toggle_t("selected", selected).max(q.hover_t);
                    ui.fill(card, 12., ui.theme.card.mix(ui.theme.card_hover, k).fade(1. - 0.18 * q.press_t));
                    toggle(ui, b, s, id, space && selected);
                    ui.symbol(r.cut_right(18.), icons::CHEVRON_RIGHT, 10., 0.48 + 0.38 * k);
                    emblem(ui, r.cut_left(32.).center(32., 32.), &item.icon);
                    r.cut_left(12.);
                    let native = id.starts_with("mod.native.");
                    let problem = item.error.is_some() || s.mods.get(id).and_then(|w| w.native.as_ref()).is_some_and(|p| p.failed.load(std::sync::atomic::Ordering::Relaxed));
                    let tag = if problem {
                        "Error"
                    } else if native {
                        "Rust"
                    } else {
                        "JSON"
                    };
                    let badge = r.cut_right(55.).center(46., 22.);
                    let tint = if problem { ui.theme.bad } else { ui.theme.dim };
                    ui.fill(badge, 7., tint.fade(0.1));
                    ui.text(badge, tag, CHIP.center().color(tint));
                    let t = ui.toggle_t("on", mods::enabled(&s.cfg, id));
                    let c = ui.theme.dim.mix(ui.theme.text, t);
                    ui.text(r, &item.name, LABEL.semibold().color(c));
                    q.clicked || (selected && enter)
                });
                if clicked {
                    self.editor = Some(Editor::new(id, item, &s.cfg));
                    self.selected = Some(index);
                    back_to_top(ui);
                }
            }
        }

        let available = |slug: &str| !s.mod_list.contains_key(&format!("mod.{slug}"));
        if mods::EXAMPLES.iter().any(|e| available(e.0)) {
            area.cut_top(12.);
            ui.text(area.cut_top(30.).inset_xy(4., 0.), "Examples", CAPTION);
            let cells = area.cut_top(52.).cols(2, 8.);
            let mut add = None;
            for (i, (slug, name, icon, _)) in mods::EXAMPLES.into_iter().filter(|e| available(e.0)).enumerate() {
                let q = ui.card_button(("example", slug), cells[i]);
                let mut line = cells[i].inset_xy(12., 0.);
                ui.symbol(line.cut_right(18.), icons::ADD, 13., 0.6 + 0.35 * q.hover_t);
                ui.symbol(line.cut_left(20.), mods::glyph(icon), 16., 0.96);
                line.cut_left(8.);
                ui.text(line, name, LABEL);
                if q.clicked {
                    add = Some(slug);
                }
            }
            if let Some(slug) = add {
                if s.demo {
                    mods::preview_example(s, slug);
                    notice(s, "Installed");
                } else {
                    CMD.send(Command::Example(slug.into()));
                }
                ui.repaint();
            }
        }
        area.cut_top(8.);
    }
}

impl Editor {
    fn new(id: &str, entry: &Info, cfg: &Config) -> Self {
        Self {
            id: id.into(),
            fields: entry.fields.clone(),
            values: entry.fields.iter().map(|f| f.value(cfg.widgets.get(id)).to_string()).collect(),
            side: placement(cfg, id),
            focus: None,
            error: None,
        }
    }

    fn save(&self, cfg: &mut Config) -> anyhow::Result<()> {
        let mut values = std::collections::BTreeMap::new();
        for (field, v) in self.fields.iter().zip(&self.values) {
            field.validate(v)?;
            if v != &field.default {
                values.insert(field.key.clone(), v.clone());
            }
        }
        if !self.fields.is_empty() {
            cfg.widgets.entry(self.id.clone()).or_default().values = values;
        }
        position(cfg, &self.id, self.side);
        Ok(())
    }

    fn ui(&mut self, ui: &mut Ui, a: &mut Rect, s: &State, entry: &Info) -> Option<bool> {
        let mut head = a.cut_top(36.);
        let back = ui.icon_button("mods-back", head.cut_left(32.), icons::CHEVRON_LEFT, 13., ui.theme.text);
        if back.clicked || ui.key(vk::ESC) {
            return Some(false);
        }
        head.cut_left(8.);
        emblem(ui, head.cut_left(32.).center(32., 32.), &entry.icon);
        head.cut_left(10.);
        toggle(ui, head.cut_right(48.), s, &self.id, false);
        ui.text(head, &entry.name, T::new(15.).semibold());
        a.cut_top(14.);
        let mut body = a.cut_top(12. + (self.fields.len() + 1) as f32 * 42.);
        ui.card(body);
        body = body.inset_xy(14., 6.);
        let mut row = body.cut_top(42.);
        let options = row.cut_right(228.).center(228., 29.);
        ui.text(row, "Position", LABEL);
        ui.segmented("placement", options, &super::placement_labels(s.cfg.edge), &mut self.side);

        let mut apply = false;
        let mut tab = None;
        for (i, (field, value)) in self.fields.iter().zip(self.values.iter_mut()).enumerate() {
            let mut row = body.cut_top(42.);
            let b = row.cut_right(236.).center(236., 30.);
            ui.text(row.inset_xy(1., 0.), &field.label, LABEL);
            if field.kind == Kind::Toggle {
                let mut on = value == "true";
                if ui.toggle(("field", i), b, &mut on) {
                    *value = on.to_string();
                }
            } else {
                let key = (&self.id, i);
                let grab = self.focus == Some(i);
                if grab {
                    self.focus = None;
                    ui.clear_focus();
                    ui.edit_caret_end(key);
                }
                ui.fill(b, 9., ui.theme.track.fade(0.65));
                let q = ui.text_edit(key, b.inset_xy(10., 0.), value, EditOpts { hint: &field.default, style: T::new(13.).medium(), autofocus: grab, password: false });
                let t = ui.toggle_t((key, "focus"), q.focused);
                let bad = self.error.is_some() && field.validate(value).is_err();
                ui.stroke(b, 9., 1.2, if bad { ui.theme.bad } else { ui.theme.accent.fade(t * 0.65) });
                if q.focused {
                    apply |= q.submitted;
                    if ui.key(vk::TAB) {
                        tab = Some((i, 1));
                    }
                    if ui.key_with(vk::TAB, false, true, false) {
                        tab = Some((i, self.fields.len() - 1));
                    }
                }
            }
        }
        if !ui.has_text_focus() && ui.key(vk::TAB) {
            tab = Some((self.fields.len().saturating_sub(1), 1));
        }
        if let Some((start, step)) = tab {
            let n = self.fields.len();
            self.focus = (1..=n).map(|i| (start + step * i) % n).find(|&i| self.fields[i].kind != Kind::Toggle);
            ui.repaint();
        }
        if let Some(err) = self.error.as_ref().or(entry.error.as_ref()) {
            let c = ui.theme.bad;
            ui.text(a.cut_top(34.).inset_xy(6., 0.), err, VALUE.color(c));
        }
        a.cut_top(14.);
        let buttons = a.cut_top(36.).cols(2, 10.);
        if ui.button("defaults", buttons[0], "Reset fields", false) {
            self.values = self.fields.iter().map(|f| f.default.clone()).collect();
            self.error = None;
            ui.clear_focus();
            ui.repaint();
        }
        if ui.button("apply", buttons[1], "Apply", true) || apply || ui.key(vk::ENTER) {
            let mut result = Ok(());
            config::update(|c| result = self.save(c));
            match result {
                Ok(()) => return Some(true),
                Err(err) => {
                    self.error = Some(err.to_string());
                    ui.repaint();
                }
            }
        }
        a.cut_top(10.);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overrides_do_not_change_order_and_reset_uses_the_manifest() {
        let id = "mod.tasks";
        let mut cfg = Config::default();
        cfg.left.insert(1, id.into());
        let order = cfg.left.clone();
        let info = Info {
            name: "Tasks".into(),
            icon: "check".into(),
            error: None,
            fields: vec![OptionField { key: "text".into(), label: "Pill text".into(), default: "Tasks".into(), kind: Kind::Template }],
        };
        let mut e = Editor::new(id, &info, &cfg);
        e.values[0] = "{wrong}".into();
        assert!(e.save(&mut cfg).is_err());
        e.values[0] = "{todos} left".into();
        e.save(&mut cfg).unwrap();
        assert_eq!(cfg.left, order);
        assert_eq!(Editor::new(id, &info, &cfg).values[0], "{todos} left");
        e.values[0] = "Tasks".into();
        e.side = 1;
        e.save(&mut cfg).unwrap();
        assert!(cfg.widgets[id].values.is_empty());
        assert!(!cfg.left.contains(&id.to_string()));
        assert_eq!(cfg.right.last().unwrap(), id);
    }
}
