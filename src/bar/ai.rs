use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::services::ai::{Tool, ToolId, short};
use crate::state::State;
use crate::ui::*;

pub struct AiPill;

const VAL: T = T::new(15.0).semibold().tabular();
const STAR: &str = "M5 0C5.500 3.200 6.800 4.500 10 5 6.800 5.500 5.500 6.800 5 10 4.500 6.800 3.200 5.500 0 5 3.200 4.500 4.500 3.200 5 0z";
/// Blocky critter on a 14×14 grid; the eyes are holes drawn on top.
const CRITTER: &str = "M2 2.500h10V5h1.800v2H12v2h-1v2.200H9.600V9H8.700v2.200H7.300V9H6.700v2.200H5.300V9H4.400v2.200H3V9H2V7H.2V5H2z";

/// Small robot with sparkles.
pub fn robot(ui: &mut Ui, r: Rect) {
    let k = r.w.min(r.h) / 20.0;
    let r = r.center(20.0 * k, 20.0 * k);
    let q = |x: f32, y: f32, w: f32, h: f32| rect(r.x + x * k, r.y + y * k, w * k, h * k);
    let (head, body) = (hex(0xA986FA), hex(0x8F63F2));
    ui.fill(q(8.3, 0.6, 1.8, 3.4), 0.9 * k, head);
    ui.fill(q(2.6, 2.6, 13.2, 8.8), 3.6 * k, head);
    ui.fill(q(0.6, 12.2, 16.4, 7.0), 3.4 * k, body);
    for x in [5.6, 10.4] {
        ui.fill(q(x, 5.6, 2.4, 2.8), 1.2 * k, white(0.97));
    }
    let back = ui.theme.pill.alpha(1.0);
    ui.svg(STAR, 10.0, q(9.4, 8.0, 10.4, 10.4), back);
    ui.svg(STAR, 10.0, q(10.4, 9.0, 8.4, 8.4), hex(0xF7A23B));
    ui.svg(STAR, 10.0, q(15.6, 15.6, 4.6, 4.6), hex(0xF08A4B));
}

pub fn mark(ui: &mut Ui, id: ToolId, r: Rect) {
    let r = r.center(r.w.min(r.h), r.w.min(r.h));
    let k = r.w / 14.0;
    match id {
        ToolId::Claude => {
            ui.svg(CRITTER, 14.0, r, hex(0xDD7A56));
            for x in [4.3, 8.5] {
                ui.fill(rect(r.x + x * k, r.y + 4.4 * k, 1.2 * k, 1.9 * k), 0.0, hex(0x2A120B));
            }
        }
        ToolId::Codex => {
            ui.fill(r, 3.8 * k, hex(0xF4F6FF));
            let c = r.inset(2.3 * k);
            ui.fill_gradient(c, c.w * 0.44, (c.x, c.y), (c.right(), c.bottom()), &[(0.0, hex(0x86AEFF)), (1.0, hex(0x4B4DE8))]);
            let p = |x: f32, y: f32| (r.x + x * k, r.y + y * k);
            ui.line(p(5.0, 5.4), p(6.7, 7.0), 1.1 * k, white(1.0));
            ui.line(p(6.7, 7.0), p(5.0, 8.6), 1.1 * k, white(1.0));
            ui.line(p(7.9, 8.7), p(9.4, 8.7), 1.1 * k, white(1.0));
        }
    }
}

/// Accent, turning to warning colours near the limit.
pub fn level_color(ui: &mut Ui, id: impl std::hash::Hash + Copy, v: f32) -> Color {
    let (warn, bad) = (ui.toggle_t((id, "warn"), v >= 0.80), ui.toggle_t((id, "bad"), v >= 0.95));
    ui.theme.accent.mix(ui.theme.warn, warn).mix(ui.theme.bad, bad)
}

pub fn percent(v: f32, estimated: bool) -> String {
    format!("{}{:.0}%", if estimated { "~" } else { "" }, v * 100.0)
}

fn label(t: &Tool) -> String {
    match t.main() {
        Some(v) => percent(v, t.estimated && t.has_session),
        None => short(t.session_tokens),
    }
}

const PAD: f32 = 13.0;
const ROBOT: f32 = 17.0;
const MARK: f32 = 13.5;
const RING: f32 = 21.0;

fn tool_w(ui: &mut Ui, t: &Tool) -> f32 {
    MARK + 6.0 + if t.main().is_some() { RING + 6.0 } else { 0.0 } + ui.text_w(&label(t), VAL)
}

impl Pill for AiPill {
    fn visible(&self, s: &State) -> bool {
        !s.ai.shown(&s.cfg.ai, s.now).is_empty()
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let tools = s.ai.shown(&s.cfg.ai, s.now);
        let w: f32 = tools.iter().map(|t| tool_w(ui, t)).sum();
        PAD * 2.0 + ROBOT + 8.0 + w + 11.0 * tools.len().saturating_sub(1) as f32
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::Ai));
        }
        ui.fill(r, r.h * 0.5, white(0.05 * q.hover_t));
        let mut r = r.inset_xy(PAD, 0.0);
        let b = r.cut_left(ROBOT).center(ROBOT, ROBOT);
        robot(ui, b.inset(0.6 * q.press_t));
        r.cut_left(8.0);
        for t in s.ai.shown(&s.cfg.ai, s.now) {
            let w = tool_w(ui, &t);
            let mut c = r.cut_left(w);
            r.cut_left(11.0);
            ui.scope(t.id, |ui| {
                let m = c.cut_left(MARK).center(MARK, MARK);
                mark(ui, t.id, m);
                c.cut_left(6.0);
                if let Some(v) = t.main() {
                    let g = c.cut_left(RING);
                    c.cut_left(6.0);
                    rings(ui, g.center(RING, RING), v, t.week.filter(|_| t.has_session));
                }
                ui.rolling_text("value", c, &label(&t), VAL);
            });
        }
    }
}

/// The main figure around, the longer window inside.
pub fn rings(ui: &mut Ui, r: Rect, v: f32, inner: Option<f32>) {
    let w = r.w * 0.115;
    let track = ui.theme.track;
    let c = level_color(ui, "outer", v);
    let shown = ui.spring_from("outer", 0.0, v, Spring::SMOOTH);
    ui.ring(r.cx(), r.cy(), (r.w - w) * 0.5, w, shown, c, track);
    if let Some(i) = inner {
        let c = level_color(ui, "inner", i).mix(white(0.95), 0.45);
        let shown = ui.spring_from("inner", 0.0, i, Spring::SMOOTH);
        ui.ring(r.cx(), r.cy(), (r.w - w) * 0.5 - w * 1.45, w, shown, c, track);
    }
}
