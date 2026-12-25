use super::View;
use crate::bar::github::mark;
use crate::gfx::{T, icons};
use crate::platform::shell;
use crate::services::github::{CMD, Day, GithubCmd, profile_url};
use crate::state::State;
use crate::ui::*;
use chrono::Datelike;

#[derive(Default)]
pub struct GithubView {
    opened: f64,
    /// Day under the pointer, kept while its tooltip fades out.
    tip: Option<(Day, Rect)>,
    at: (Anim, Anim),
}

const CELL: f32 = 8.6;
const PITCH: f32 = 11.0;
const MONTHS: f32 = 20.0;
const CARD_PAD: f32 = 14.0;
const STATS: f32 = 58.0;

/// Column of a day when weeks start on `start` (0 = Sunday), relative to the first day's week.
fn place(first: chrono::NaiveDate, d: chrono::NaiveDate, start: u8) -> (usize, usize) {
    let row = |d: chrono::NaiveDate| (d.weekday().num_days_from_sunday() as usize + 7 - start as usize % 7) % 7;
    (((d - first).num_days().max(0) as usize + row(first)) / 7, row(d))
}
fn columns(days: &[Day], start: u8) -> usize {
    match (days.first(), days.last()) {
        (Some(a), Some(b)) => place(a.0, b.0, start).0 + 1,
        _ => 53,
    }
}
fn grouped(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn open_profile(ui: &mut Ui, s: &State) {
    if !s.demo {
        shell::open(&profile_url(&s.github.user));
    }
    ui.cmd(Cmd::Close);
}

impl View for GithubView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        if !s.github.ready {
            return (360.0, 190.0);
        }
        let w = columns(&s.github.days, s.cfg.week_start) as f32 * PITCH - (PITCH - CELL);
        (w + CARD_PAD * 2.0 + super::PAD * 2.0, super::PAD * 2.0 + 42.0 + STATS + 10.0 + CARD_PAD * 2.0 + MONTHS + PITCH * 7.0 - (PITCH - CELL))
    }
    fn open(&mut self, ui: &mut Ui, _s: &mut State) {
        *self = GithubView { opened: ui.time, ..Default::default() };
        CMD.send(GithubCmd::Refresh);
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        let mut h = super::header(ui, &mut r, "GitHub");
        if !s.github.ready {
            let c = r.center(200.0, 70.0);
            mark(ui, rect(c.cx() - 16.0, c.y, 32.0, 32.0), white(0.25));
            let word = if s.github.missing {
                "Not found"
            } else if s.github.user.is_empty() {
                "No account"
            } else {
                "Loading"
            };
            ui.text(rect(c.x, c.y + 42.0, c.w, 20.0), word, T::new(13.0).medium().dim().center());
            return;
        }

        let user = T::new(13.0).semibold();
        let w = (ui.text_w(&s.github.user, user) + 46.0).min(h.w);
        let b = h.cut_right(w).right_center(w, 28.0);
        let q = ui.interact("profile", b);
        ui.fill(b, 14.0, ui.theme.card.mix(ui.theme.card_hover, q.hover_t).fade(1.0 - 0.25 * q.press_t));
        ui.text(rect(b.x + 13.0, b.y, b.w - 44.0, b.h), &s.github.user, user);
        ui.icon(b.right_center(34.0, 28.0), icons::OPEN, 11.0, white(0.55 + 0.35 * q.hover_t));
        if q.clicked {
            open_profile(ui, s);
        }

        let stats = [("Today", s.github.today), ("Streak", s.github.streak), ("Year", s.github.year_total)];
        for (c, (label, n)) in r.cut_top(STATS).cols(3, 10.0).into_iter().zip(stats) {
            ui.card(c);
            let c = c.inset_xy(CARD_PAD, 9.0);
            ui.rolling_text(label, rect(c.x, c.y, c.w, 23.0), &grouped(n), T::new(19.0).semibold());
            ui.text(rect(c.x, c.y + 23.0, c.w, 17.0), label, T::new(12.0).medium().dim());
        }
        r.cut_top(10.0);
        ui.card(r);
        self.map(ui, r.inset(CARD_PAD), s);
    }
}

impl GithubView {
    fn map(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let th = ui.theme;
        let start = s.cfg.week_start;
        let days = &s.github.days;
        let Some(first) = days.first().map(|d| d.0) else { return };
        let grid = rect(r.x, r.y + MONTHS, r.w, PITCH * 7.0);
        let cell = |c: usize, y: usize| rect(grid.x + c as f32 * PITCH, grid.y + y as f32 * PITCH, CELL, CELL);
        let q = ui.interact("map", grid);
        let at = ui.input.mouse.filter(|_| q.hovered).map(|(x, y)| (((x - grid.x) / PITCH) as usize, ((y - grid.y) / PITCH) as usize));

        // The year fills in from the left when the panel opens.
        let age = (ui.time - self.opened) as f32;
        if age < 0.9 {
            ui.repaint();
        }
        let cols = columns(days, start);
        let mut hit = None;
        let mut label_end = 0.0;
        for d in days {
            let (c, y) = place(first, d.0, start);
            let k = anim::ease_out((age - 0.06 - c as f32 * 0.008) / 0.28);
            let b = cell(c, y);
            let color = if d.2 == 0 { white(0.07) } else { th.accent.fade([0.34, 0.56, 0.78, 1.0][(d.2 as usize - 1).min(3)]) };
            ui.fill(b.inset((1.0 - k) * 2.5), 2.2, color.fade(k));
            if at == Some((c, y)) {
                hit = Some((*d, b));
            }
            if d.0.day() == 1 && b.x >= label_end && c + 2 < cols {
                let name = d.0.format("%b").to_string();
                label_end = b.x + ui.text(rect(b.x, r.y - 2.0, 40.0, 14.0), &name, T::new(11.0).medium().color(white(0.45 * k))) + 8.0;
            }
        }
        if q.clicked {
            open_profile(ui, s);
        }

        let on = ui.toggle_t("tip", hit.is_some());
        self.tip = hit.or(self.tip.filter(|_| on > 0.01));
        if let Some((d, b)) = self.tip {
            ui.stroke(b.inset(-1.5), 3.4, 1.4, white(0.9 * on));
            self.tooltip(ui, r, d, b, on);
        }
    }

    fn tooltip(&mut self, ui: &mut Ui, r: Rect, d: Day, b: Rect, on: f32) {
        let (n, date) = (grouped(d.1), d.0.format("%a, %b %-d").to_string());
        let (num, dim) = (T::new(13.0).semibold().tabular(), T::new(12.0).medium().dim());
        let (nw, dw) = (ui.text_w(&n, num), ui.text_w(&date, dim));
        let w = nw + dw + 27.0;
        let (tx, ty) = ((b.cx() - w * 0.5).clamp(r.x - 6.0, r.right() - w + 6.0), b.y - 33.0);
        if on < 0.05 || self.at.0.target == 0.0 {
            self.at = (Anim::at(tx), Anim::at(ty));
        }
        let (x, y) = (self.at.0.step(tx, Spring::QUICK, ui.dt), self.at.1.step(ty, Spring::QUICK, ui.dt));
        if !(self.at.0.settled() && self.at.1.settled()) {
            ui.repaint();
        }
        ui.layer(crate::gfx::Layer { opacity: on, ..Default::default() }, |ui| {
            let c = rect(x, y, w, 26.0);
            ui.fill(c, 9.0, ui.theme.panel_top.mix(white(1.0), 0.13).alpha(1.0));
            ui.stroke(c, 9.0, 1.0, white(0.08));
            ui.text(rect(c.x + 10.0, c.y, nw, c.h), &n, num);
            ui.text(rect(c.x + 17.0 + nw, c.y, dw + 2.0, c.h), &date, dim);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid() {
        let d = |s: &str| s.parse::<chrono::NaiveDate>().unwrap();
        // 2026-01-01 is a Thursday.
        assert_eq!(place(d("2026-01-01"), d("2026-01-01"), 0), (0, 4));
        assert_eq!(place(d("2026-01-01"), d("2026-01-04"), 0), (1, 0));
        assert_eq!(place(d("2026-01-01"), d("2026-01-04"), 1), (0, 6));
        assert_eq!(place(d("2026-01-01"), d("2026-01-05"), 1), (1, 0));
        assert_eq!([0, 999, 1000, 1234567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
    }
}
