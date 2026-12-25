use super::View;
use crate::bar::ai::{level_color, mark, percent, robot};
use crate::gfx::{T, icons};
use crate::services::ai::{AiCmd, CMD, Tool, ToolId, short};
use crate::state::State;
use crate::ui::*;
use chrono::{DateTime, Local};

#[derive(Default)]
pub struct AiView;

const ROW: f32 = 30.0;
const HEAD: f32 = 26.0;
const CARD_PAD: f32 = 14.0;
const GAP: f32 = 10.0;

fn rows(t: &Tool) -> usize {
    1.max(t.has_session as usize + t.week.is_some() as usize)
}
fn card_h(t: &Tool) -> f32 {
    CARD_PAD * 2.0 - 4.0 + HEAD + 6.0 + ROW * rows(t) as f32
}

impl View for AiView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let tools = s.ai.shown(&s.cfg.ai, s.now);
        let h: f32 = tools.iter().map(|t| card_h(t) + GAP).sum();
        (424.0, super::PAD * 2.0 + 42.0 + if tools.is_empty() { 110.0 } else { h - GAP })
    }
    fn open(&mut self, _ui: &mut Ui, _s: &mut State) {
        CMD.send(AiCmd::Refresh);
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "AI usage");
        let tools = s.ai.shown(&s.cfg.ai, s.now);
        if tools.is_empty() {
            ui.layer(crate::gfx::Layer { opacity: 0.35, ..Default::default() }, |ui| robot(ui, r.center(40.0, 40.0)));
        }
        for t in tools {
            let c = r.cut_top(card_h(&t));
            r.cut_top(GAP);
            ui.scope(t.id, |ui| card(ui, c, &t, s));
        }
    }
}

fn card(ui: &mut Ui, r: Rect, t: &Tool, s: &State) {
    ui.card(r);
    let mut r = r.inset_xy(CARD_PAD, CARD_PAD - 2.0);
    let mut h = r.cut_top(HEAD);
    mark(ui, t.id, h.cut_left(20.0).center(20.0, 20.0));
    h.cut_left(10.0);
    let name = match t.id {
        ToolId::Claude => "Claude Code",
        ToolId::Codex => "Codex",
    };
    let w = ui.text(h, name, T::new(15.0).semibold());
    let mut h2 = h;
    h2.cut_left(w + 8.0);
    if t.estimated {
        let label = T::new(11.0).semibold().dim();
        let c = h2.left_center(ui.text_w("Estimate", label) + 14.0, 18.0);
        ui.fill(c, 9.0, ui.theme.track);
        ui.text(c, "Estimate", label.center());
    }
    let small = T::new(12.5).medium().dim();
    let w = ui.text_w("today", small);
    ui.text(h2.cut_right(w), "today", small);
    h2.cut_right(5.0);
    let num = T::new(13.5).semibold().tabular();
    let total = short(t.tokens_today);
    let w = ui.text_w(&total, num);
    ui.rolling_text("today", h2.cut_right(w), &total, num);
    r.cut_top(6.0);

    if t.has_session {
        let c = r.cut_top(ROW);
        bar(ui, c, "Session", t.session, t.estimated, t.session_resets, s);
    } else if t.week.is_none() {
        let mut c = r.cut_top(ROW);
        ui.text(c.cut_left(64.0), "Session", small);
        ui.rolling_text("tokens", c, &short(t.session_tokens), num);
        resets(ui, c, t.session_resets, s);
    }
    if let Some(v) = t.week {
        let c = r.cut_top(ROW);
        bar(ui, c, if t.monthly { "Month" } else { "Week" }, v, false, t.week_resets, s);
    }
}

fn bar(ui: &mut Ui, mut r: Rect, label: &str, v: f32, estimated: bool, at: Option<DateTime<Local>>, s: &State) {
    ui.scope(label, |ui| {
        ui.text(r.cut_left(64.0), label, T::new(12.5).medium().dim());
        resets(ui, r.cut_right(100.0), at, s);
        ui.rolling_text("value", r.cut_right(48.0), &percent(v, estimated), T::new(13.5).semibold().right());
        r.cut_right(8.0);
        let c = level_color(ui, "bar", v);
        let shown = ui.spring_from("bar", 0.0, v, Spring::SMOOTH);
        let b = r.left_center(r.w, 6.0);
        if v > 0.0 || shown > 0.005 { ui.progress(b, shown, c) } else { ui.fill(b, 3.0, ui.theme.track) }
    });
}

/// When a window starts over: a time, with the day once it is not today.
fn resets(ui: &mut Ui, mut r: Rect, at: Option<DateTime<Local>>, s: &State) {
    let Some(at) = at else { return };
    let day = if at.date_naive() == s.now.date_naive() {
        String::new()
    } else if (at - s.now).num_days() < 6 {
        at.format("%a ").to_string()
    } else {
        at.format("%b %-d ").to_string()
    };
    let text = if at.date_naive() == s.now.date_naive() || !day.contains(|c: char| c.is_ascii_digit()) { day + &s.clock(at, true) } else { day.trim().to_string() };
    let t = T::new(12.0).medium().faint().tabular();
    let w = ui.text_w(&text, t);
    ui.text(r.cut_right(w), &text, t);
    r.cut_right(5.0);
    let c = ui.theme.faint;
    ui.icon(r.cut_right(11.0), icons::REFRESH, 9.5, c);
}
