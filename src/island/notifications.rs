use super::View;
use crate::state::State;
use crate::ui::*;

#[derive(Default)]
pub struct NotificationsView;

impl View for NotificationsView {
    fn size(&mut self, _ui: &mut Ui, _s: &State) -> (f32, f32) {
        (440.0, 420.0)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        let mut r = r.inset(super::PAD);
        super::header(ui, &mut r, "Notifications");
    }
}

pub struct CodeCompact;

impl super::Compact for CodeCompact {
    fn active(&self, s: &State) -> bool {
        s.notes.code.as_ref().is_some_and(|c| s.time < c.until)
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        270.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        ui.text(r, "CodeCompact", crate::gfx::T::new(15.0).semibold().center());
    }
}

#[derive(Default)]
pub struct NoteCompact;

impl super::Compact for NoteCompact {
    fn active(&self, s: &State) -> bool {
        s.notes.popup.as_ref().is_some_and(|p| s.time < p.1)
    }
    fn width(&mut self, _ui: &mut Ui, _s: &State) -> f32 {
        270.0
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, _s: &mut State) {
        ui.text(r, "NoteCompact", crate::gfx::T::new(15.0).semibold().center());
    }
}
