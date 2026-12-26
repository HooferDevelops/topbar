use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::services::ai::{Tool, ToolId};
use crate::state::State;
use crate::ui::*;
use chrono::{DateTime, Local, Timelike};

pub struct AiPill;

const VAL: T = T::new(15.0).semibold().tabular();
const STAR: &str = "M5 0C5.500 3.200 6.800 4.500 10 5 6.800 5.500 5.500 6.800 5 10 4.500 6.800 3.200 5.500 0 5 3.200 4.500 4.500 3.200 5 0z";
/// Blocky critter on a 14×14 grid; the eyes are holes drawn on top.
const CRITTER: &str = "M2 2.500h10V5h1.800v2H12v2h-1v2.200H9.600V9H8.700v2.200H7.300V9H6.700v2.200H5.300V9H4.400v2.200H3V9H2V7H.2V5H2z";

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
        ToolId::Claude if r.w > MARK => {
            ui.fill(r, r.w * 0.28, hex(0xE68058));
            let rays = "M11.6 1L13 9L16 2L15 9L21 5L16 11L23 11L16 13L22 17L15 15L18 22L13 16L12 23L11 16L7 22L9 15L2 19L8 13L1 12L8 11L2 6L9 9L6 2L11 9Z";
            ui.svg(rays, 24.0, r.inset(2.5 * k), hex(0x1D0F0B));
        }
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

const PAD: f32 = 12.0;
const MARK: f32 = 14.0;
const RING: f32 = 22.0;
const GAP: f32 = 12.0;
const SIDE_ROW: f32 = 44.0;
pub(super) const COMPACT: f32 = 76.0;

pub fn used(v: f32) -> u8 {
    (v * 100.0).round().clamp(0.0, 100.0) as u8
}

pub fn percent(v: u8, estimated: bool) -> String {
    format!("{}{v}%", if estimated { "~" } else { "" })
}

fn label(t: &Tool) -> String {
    t.main().map_or_else(|| "—".into(), |v| percent(used(v), t.main_estimated()))
}

fn tool_w(ui: &mut Ui, t: &Tool) -> f32 {
    MARK + 6.0 + if t.main().is_some() { RING + 6.0 } else { 0.0 } + ui.text_w(&label(t), VAL)
}

impl Pill for AiPill {
    fn visible(&self, s: &State) -> bool {
        !s.ai.shown(&s.cfg.ai, s.now).is_empty()
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let tools = s.ai.shown(&s.cfg.ai, s.now);
        if s.cfg.edge.vertical() {
            return SIDE_ROW * tools.len() as f32;
        }
        let w: f32 = tools.iter().map(|t| tool_w(ui, t)).sum();
        PAD * 2.0 + w + GAP * tools.len().saturating_sub(1) as f32
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::Ai));
        }
        super::ram::hover(ui, r, q);
        let vertical = s.cfg.edge.vertical();
        let tools = s.ai.shown(&s.cfg.ai, s.now);
        let compact = if vertical { r.h < SIDE_ROW } else { r.w == COMPACT };
        let mut r = if compact {
            r.inset_xy(3.0, 0.0)
        } else if vertical {
            r
        } else {
            r.inset_xy(PAD, 0.0)
        };
        let slot = r.w / tools.len().max(1) as f32;
        for t in tools {
            ui.scope(t.id, |ui| {
                if compact {
                    let cell = r.cut_left(slot);
                    let d = (cell.w - 2.0).min(26.0);
                    if let Some(v) = t.main() {
                        let th = ui.theme;
                        let (color, shown) = level(ui, "outer", v, th.strong);
                        ui.ring(cell.cx(), cell.cy(), d * 0.5 - 1.0, 2.0, shown, color, th.track);
                    }
                    let size = MARK.min(d - 9.0);
                    mark(ui, t.id, cell.center(size, size));
                    return;
                }
                if vertical {
                    let row = r.cut_top(SIDE_ROW);
                    if let Some(v) = t.main() {
                        rings(ui, row.center(36.0, 36.0), &t, v, s.now);
                    }
                    mark(ui, t.id, row.center(MARK, MARK));
                    return;
                }
                let mut c = r.cut_left(tool_w(ui, &t));
                r.cut_left(GAP);
                mark(ui, t.id, c.cut_left(MARK).center(MARK, MARK));
                c.cut_left(6.0);
                if let Some(v) = t.main() {
                    rings(ui, c.cut_left(RING).center(RING, RING), &t, v, s.now);
                    c.cut_left(6.0);
                }
                ui.rolling_text("value", c, &label(&t), if t.main().is_some() { VAL } else { VAL.dim() });
            });
        }
    }
}

/// Shares of the remaining quota. The first and last days may be partial.
#[derive(Clone, Copy)]
struct Budget {
    today: f32,
    day: f32,
}

impl Budget {
    fn new(t: &Tool, now: DateTime<Local>) -> Option<Self> {
        if t.week? >= 1.0 {
            return None;
        }
        let seconds = (t.week_resets?.naive_local() - now.naive_local()).num_seconds();
        if !(1..=32 * 86400).contains(&seconds) {
            return None;
        }
        let midnight = 86400 - now.num_seconds_from_midnight();
        Some(Self { today: (midnight as f32 / seconds as f32).min(1.0), day: 86400.0 / seconds as f32 })
    }

    fn chunks(self) -> impl Iterator<Item = (f32, f32)> {
        (0..=32)
            .map(move |i| {
                let start = if i == 0 { 0.0 } else { self.today + (i - 1) as f32 * self.day };
                (start, (self.today + i as f32 * self.day).min(1.0))
            })
            .take_while(|&(a, b)| a < b)
    }

    fn draw(self, ui: &mut Ui, r: Rect, width: f32, shown: f32, color: Color) -> Day {
        let radius = (r.w - width) * 0.5;
        let gap: f32 = if r.w <= RING { 0.018 } else { 0.009 };
        let segment = |ui: &Ui, start: f32, len: f32, c: Color| {
            let trim = gap.min(len * 0.3);
            ui.arc_segment(r.cx(), r.cy(), radius, width, start + trim * 0.5, len - trim, c, false);
        };
        let th = ui.theme;
        ui.circle_stroke(r.cx(), r.cy(), radius, width, th.panel_bottom.fade(0.7));
        segment(ui, 0.0, shown, color);
        let pointer = ui.input.mouse.filter(|_| r.w > RING && ui.enabled()).and_then(|(x, y)| {
            let (dx, dy) = (x - r.cx(), r.cy() - y);
            let hit = (dx.hypot(dy) - radius).abs() <= width * 0.5 + 1.0;
            hit.then(|| (dx.atan2(dy) / std::f32::consts::TAU).rem_euclid(1.0))
        });
        let hovered = pointer.filter(|&p| p >= shown && shown < 1.0).map(|p| (p - shown) / (1.0 - shown));
        let mut day = Day { index: 0, share: self.today, per_day: self.day };
        let future = th.panel_bottom.mix(th.text, 0.27);
        for (index, (a, z)) in self.chunks().enumerate() {
            let selected = hovered.map_or(index == 0, |p| (a..z).contains(&p));
            if selected {
                day.index = index;
                day.share = z - a;
            }
            let active = ui.toggle_t(("day", index), selected);
            segment(ui, lerp(shown, 1.0, a), (z - a) * (1.0 - shown), future.mix(th.good, active));
        }
        day
    }
}

pub struct Day {
    pub index: usize,
    pub share: f32,
    pub per_day: f32,
}

pub struct Legend {
    pub outer: Color,
    pub inner: Color,
    pub track: Color,
    pub budget: Option<Day>,
}

fn level(ui: &mut Ui, id: &str, v: f32, base: Color) -> (Color, f32) {
    let warn = ui.toggle_t((id, "warn"), v >= 0.80);
    let bad = ui.toggle_t((id, "bad"), v >= 0.95);
    let color = base.mix(ui.theme.warn, warn).mix(ui.theme.bad, bad);
    (color, ui.spring_from(id, 0.0, v, Spring::SMOOTH))
}

pub fn rings(ui: &mut Ui, r: Rect, t: &Tool, main: f32, now: DateTime<Local>) -> Legend {
    let th = ui.theme;
    let track = th.panel_bottom.mix(th.text, 0.16);
    let w = r.w * 0.11;
    let radius = (r.w - w) * 0.5;
    let (outer, shown) = level(ui, "outer", main, th.strong);
    let inner = if t.week.is_some() && t.has_session {
        let (color, session) = level(ui, "inner", t.session, th.accent.mix(th.text, 0.5));
        ui.ring(r.cx(), r.cy(), radius - w * 1.36, w, session, color, track);
        color
    } else {
        outer
    };
    let budget = Budget::new(t, now).map(|b| b.draw(ui, r, w, shown, outer));
    if budget.is_none() {
        ui.ring(r.cx(), r.cy(), radius, w, shown, outer, track);
    }
    Legend { outer, inner, track, budget }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn daily_chunks_end_at_midnight_and_reset() {
        let now = Local.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
        let mut t = Tool { week: Some(0.58), week_resets: Some(now + chrono::Duration::hours(54)), ..Default::default() };
        let b = Budget::new(&t, now).unwrap();
        let shares: Vec<_> = b.chunks().map(|(a, z)| ((z - a) * 54.0).round() as u32).collect();
        assert_eq!(shares, [12, 24, 18]);
        assert_eq!(used(b.today * 0.42), 9);
        assert_eq!(used(b.day * 0.42), 19);
        t.week_resets = Some(now + chrono::Duration::hours(1));
        assert_eq!(Budget::new(&t, now).unwrap().chunks().collect::<Vec<_>>(), [(0.0, 1.0)]);
        t.week_resets = Some(now);
        assert!(Budget::new(&t, now).is_none());
        t.week_resets = None;
        assert!(Budget::new(&t, now).is_none());
    }

    #[test]
    fn pill_only_shows_limits() {
        let mut t = Tool { session_tokens: 7400, ..Default::default() };
        assert_eq!(label(&t), "—");
        (t.has_session, t.session, t.estimated) = (true, 0.34, true);
        assert_eq!(label(&t), "~34%");
        t.week = Some(0.58);
        assert_eq!(label(&t), "58%");
        t.has_session = false;
        assert_eq!(label(&t), "58%");
    }
}
