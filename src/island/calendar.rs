use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct CalendarView;

impl View for CalendarView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (440.0, 560.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Calendar");
    }
}

/// Seven days around the selected one.
pub fn week_strip(ui: &mut Ui, r: Rect, s: &mut State) {
    use chrono::Datelike;
    let today = s.now.date_naive();
    let sel = s.calendar.selected.unwrap_or(today);
    let back = (sel.weekday().num_days_from_sunday() + 7 - s.cfg.week_start as u32) % 7;
    let first = sel - chrono::Duration::days(back as i64);
    let th = ui.theme;
    let cols = r.cols(7, 0.0);
    let x = ui.spring("day-x", cols[back as usize].x, Spring::SNAPPY);
    ui.fill(Rect { x, ..cols[0] }.inset_xy(1.0, 0.0), 12.0, white(0.13));
    for (i, c) in cols.into_iter().enumerate() {
        let d = first + chrono::Duration::days(i as i64);
        if ui.interact(("day", d), c).clicked {
            s.calendar.selected = (d != today).then_some(d);
        }
        ui.text(rect(c.x, c.y, c.w, 20.0), &d.format("%a").to_string(), crate::gfx::T::new(12.5).semibold().dim().center());
        let n = rect(c.x, c.y + 20.0, c.w, 28.0);
        if d == today {
            ui.circle(n.cx(), n.cy(), 14.0, th.strong);
        }
        let col = if d == today { th.on_strong } else { th.text };
        ui.text(n, &d.day().to_string(), crate::gfx::T::new(14.5).bold().color(col).center());
        let k = s.calendar.on(d).len().min(3);
        for j in 0..k {
            ui.circle(c.cx() + (j as f32 - (k - 1) as f32 * 0.5) * 6.0, c.bottom() - 4.5, 1.8, th.accent);
        }
    }
}
/// One event: time and title.
pub fn event_row(ui: &mut Ui, r: Rect, s: &mut State, id: &str) {
    let Some(e) = s.calendar.events.iter().find(|e| e.id == id).cloned() else { return };
    let q = ui.interact(("event", id), r);
    ui.fill(r, 10.0, ui.theme.card.mix(ui.theme.card_hover, q.hover_t));
    let time = if e.all_day { "All day".into() } else { s.clock(e.start, true) };
    ui.text(rect(r.x + 12.0, r.y, 80.0, r.h), &time, crate::gfx::T::new(14.0).semibold().dim());
    ui.text(rect(r.x + 95.0, r.y, r.w - 107.0, r.h), &e.title, crate::gfx::T::new(14.5).bold());
}
/// Field that adds an event or a to-do.
pub fn quick_add(ui: &mut Ui, r: Rect, _s: &mut State) {
    ui.fill(r, 10.0, ui.theme.card);
    let text = "Add to today: Dentist 3pm, or a thing to do";
    ui.text(r.inset_xy(12.0, 0.0), text, crate::gfx::T::new(14.0).medium().color(white(0.36)));
}
