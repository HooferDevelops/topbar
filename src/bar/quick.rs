use super::Pill;
use crate::gfx::{Layer, T};
use crate::island::Panel;
use crate::island::quick::{BELL_OFF, MIC_OFF, network_icon, nudge_volume, toggle_mute, volume_icon};
use crate::state::State;
use crate::ui::*;
use std::cell::Cell;

pub struct QuickPill;

const ICON: f32 = 16.0;
const CELL: f32 = 18.0;
const LEVEL: f32 = 29.0;

thread_local! {
    /// Until when the level is written out after a turn of the wheel. It shows here and not in the
    /// island, whose change of width would move the pill away from the pointer.
    static LEVEL_UNTIL: Cell<f64> = const { Cell::new(0.0) };
}

impl Pill for QuickPill {
    fn width(&mut self, _ui: &mut Ui, s: &State) -> f32 {
        let flags = s.audio.mic_muted as u8 + s.notes.dnd as u8;
        let level = if s.time < LEVEL_UNTIL.get() { LEVEL } else { 0.0 };
        12.0 + CELL + 9.0 + CELL + level + flags as f32 * (7.0 + CELL) + 12.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::Quick));
        }
        if q.middle_clicked {
            toggle_mute(s);
        }
        if q.hovered && ui.input.wheel != 0.0 {
            nudge_volume(ui, s);
            if !s.audio.devices.is_empty() {
                LEVEL_UNTIL.set(s.time + 1.6);
            }
        }
        ui.fill(r, r.h * 0.5, white(0.06 * q.hover_t));

        let mut r = r.inset_xy(12.0, 0.0);
        let c = ui.theme.text;
        let i = r.cut_left(CELL);
        network_icon(ui, "net", i, ICON, &s.net, c);
        r.cut_left(9.0);
        let i = r.cut_left(CELL);
        let live = if s.audio.devices.is_empty() { 0.4 } else { 1.0 };
        volume_icon(ui, "vol", i, ICON, s.audio.volume, s.audio.muted, c.fade(live));
        let left = LEVEL_UNTIL.get() - s.time;
        let t = ui.toggle_t("level", left > 0.0);
        if left > 0.0 {
            ui.repaint_after(left + 0.01);
            let i = r.cut_left(LEVEL);
            let v = ui.spring("v", s.audio.volume, Spring { response: 0.18, damping: 1.0 });
            let t = T::new(14.0).semibold().tabular().right().color(c.fade(if s.audio.muted { 0.4 } else { 1.0 } * t));
            ui.text(i, &format!("{:.0}", v * 100.0), t);
        } else {
            ui.spring("v", s.audio.volume, Spring::QUICK);
        }
        for (id, on, glyph, c) in [("mic", s.audio.mic_muted, MIC_OFF, ui.theme.text), ("dnd", s.notes.dnd, BELL_OFF, ui.theme.dim)] {
            let t = ui.toggle_t(id, on);
            if on {
                r.cut_left(7.0);
                let i = r.cut_left(CELL);
                ui.layer(Layer { opacity: t, blur: (1.0 - t) * 4.0, ..Default::default() }, |ui| ui.icon(i, glyph, 14.0, c));
            }
        }
    }
}
