use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

pub struct GithubPill;

const VAL: T = T::new(15.0).semibold().tabular();
/// GitHub's mark, 16×16.
const MARK: &str = "M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.130.01-2.2 0-.75-.25-1.230-.54-1.480 1.780-.2 3.650-.88 3.650-3.950 0-.88-.31-1.590-.82-2.150.08-.2.36-1.020-.08-2.120 0 0-.67-.22-2.200.82-.64-.18-1.320-.27-2-.27-.68 0-1.360.09-2 .27-1.530-1.030-2.200-.82-2.200-.82-.44 1.100-.16 1.920-.08 2.120-.51.56-.82 1.280-.82 2.150 0 3.060 1.860 3.750 3.640 3.950-.23.2-.44.55-.51 1.070-.46.21-1.610.55-2.330-.66-.15-.24-.6-.83-1.230-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.130.16.45.68 1.310 2.690.94 0 .67.01 1.300.01 1.490 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.420 3.580-8 8-8z";

pub fn mark(ui: &mut Ui, r: Rect, c: Color) {
    ui.svg(MARK, 16.0, r, c);
}

fn shade(th: &Theme, level: u8) -> Color {
    match level {
        0 => th.accent.mix(th.track, 0.6).fade(0.62),
        n => th.accent.fade([0.52, 0.68, 0.84, 1.0][(n as usize - 1).min(3)]),
    }
}

const CELL: f32 = 6.8;
const PITCH: f32 = 9.2;

impl Pill for GithubPill {
    fn visible(&self, s: &State) -> bool {
        s.github.ready && !s.cfg.github.user.trim().is_empty()
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        if s.cfg.edge.vertical() {
            return super::SIDE_W;
        }
        let n = s.github.today.to_string();
        11.5 + 16.0 + 9.0 + ui.text_w(&n, VAL) + ui.text_w(" today", VAL) + 8.0 + PITCH * 6.0 + CELL + 12.5
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::Github));
        }
        super::ram::hover(ui, r, q);
        let th = ui.theme;
        if r.h <= super::H && r.w <= 68.0 {
            let icon = super::ram::inline(ui, r, "today", &s.github.today.to_string(), 14.0);
            mark(ui, icon, th.text);
            return;
        }
        if s.cfg.edge.vertical() {
            mark(ui, r.center(16.0, 16.0).offset(0.0, -9.0).inset(0.6 * q.press_t), th.text);
            ui.rolling_text("today", r.offset(0.0, 9.0), &s.github.today.to_string(), T::new(13.0).semibold().center());
            return;
        }
        let mut c = r;
        c.cut_left(11.5);
        let m = c.cut_left(16.0).center(16.0, 16.0);
        mark(ui, m.inset(0.6 * q.press_t), th.text);
        c.cut_left(9.0);
        let n = s.github.today.to_string();
        let w = ui.text_w(&n, VAL);
        ui.rolling_text("today", c.cut_left(w), &n, VAL);
        ui.text(c, " today", VAL);
        let mut x = r.right() - 12.5 - CELL;
        for (_, _, level) in s.github.days.iter().rev().take(7) {
            ui.fill(rect(x, r.cy() - CELL * 0.5, CELL, CELL), 1.7, shade(&th, *level));
            x -= PITCH;
        }
    }
}
