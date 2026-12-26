use super::Pill;
use crate::gfx::Image;
use crate::island::Panel;
use crate::state::State;
use crate::ui::*;

/// The current wallpaper, nothing else.
#[derive(Default)]
pub struct WallpaperPill {
    shown: Option<Image>,
    /// Fades out over `shown`.
    old: Option<(Image, Anim)>,
}

impl Pill for WallpaperPill {
    fn visible(&self, s: &State) -> bool {
        s.wallpaper.thumb.is_some()
    }
    fn width(&mut self, _ui: &mut Ui, s: &State) -> f32 {
        if s.cfg.edge.vertical() { super::H } else { 52.0 }
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let q = ui.interact("open", r);
        if q.clicked {
            ui.cmd(Cmd::Toggle(Panel::Wallpaper));
        } else if q.hovered && std::mem::take(&mut ui.input.wheel) != 0.0 {
            ui.cmd(Cmd::Open(Panel::Wallpaper));
        }
        if self.shown != s.wallpaper.thumb {
            self.old = self.shown.take().map(|i| (i, Anim::at(1.0)));
            self.shown = s.wallpaper.thumb.clone();
        }
        let r = r.inset(3.0 + 0.8 * q.press_t);
        if let Some(i) = &self.shown {
            ui.image(i, r, r.h * 0.5, 1.0);
        }
        if let Some((i, a)) = &mut self.old {
            let o = a.step(0.0, Spring::SMOOTH, ui.dt).clamp(0.0, 1.0);
            ui.image(i, r, r.h * 0.5, o);
            ui.repaint();
            if o < 0.01 {
                self.old = None;
            }
        }
        ui.fill(r, r.h * 0.5, white(0.14 * q.hover_t));
        ui.stroke(r, r.h * 0.5, 1.0, white(0.06 + 0.10 * q.hover_t));
    }
}
