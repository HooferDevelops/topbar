use super::Pill;
use crate::gfx::T;
use crate::island::Panel;
use crate::services::weather;
use crate::state::State;
use crate::ui::*;

/// Clock (while the island shows something else), weather and battery.
#[derive(Default)]
pub struct Status;

const T1: T = T::new(15.0).semibold().tabular();
const DAY: T = T::new(15.0).medium().dim();

impl Status {
    fn parts(&self, s: &State) -> (String, String, bool, bool) {
        (s.now.format("%-d %a").to_string(), s.clock(s.now, false), s.weather.ready, s.sys.battery.is_some())
    }
}

impl Pill for Status {
    fn visible(&self, s: &State) -> bool {
        s.island_busy || s.weather.ready || s.sys.battery.is_some()
    }
    fn width(&mut self, ui: &mut Ui, s: &State) -> f32 {
        let (d, c, w, b) = self.parts(s);
        let mut x = 12.0;
        if s.island_busy {
            x += ui.text_w(&d, DAY) + 6.0 + ui.text_w(&c, T1) + 12.0;
        }
        if w {
            x += 18.0 + 6.0 + ui.text_w(&s.temp(s.weather.temp_c), T1) + 10.0;
        }
        if let (true, Some(q)) = (b, &s.sys.battery) {
            x += ui.text_w(&q.percent.to_string(), T1) + 6.0 + 28.0 + 8.0;
        } else {
            x += 2.0;
        }
        x
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let (d, c, w, b) = self.parts(s);
        let mut r = r.inset_xy(12.0, 0.0);
        let t = ui.toggle_t("clock", s.island_busy);
        if s.island_busy {
            let cw = ui.text_w(&d, DAY) + 6.0 + ui.text_w(&c, T1) + 12.0;
            let mut q = r.cut_left(cw);
            if ui.interact("clock", q).clicked {
                ui.cmd(Cmd::Toggle(Panel::Dashboard));
            }
            ui.layer(crate::gfx::Layer { opacity: t, blur: (1.0 - t) * 5.0, ..Default::default() }, |ui| {
                q.cut_left(ui.text(q, &d, DAY) + 6.0);
                ui.text(q, &c, T1);
            });
        }
        if w {
            let v = s.temp(s.weather.temp_c);
            let q = r.cut_left(18.0 + 6.0 + ui.text_w(&v, T1) + 10.0);
            if ui.interact("weather", q).clicked {
                ui.cmd(Cmd::Toggle(Panel::Weather));
            }
            ui.text(q, weather::emoji(s.weather.code, s.weather.is_day), T::new(15.0));
            ui.text(Rect { x: q.x + 24.0, ..q }, &v, T1);
        }
        if let (true, Some(q)) = (b, s.sys.battery.clone()) {
            if ui.interact("battery", r).clicked {
                ui.cmd(Cmd::Toggle(Panel::System));
            }
            r.cut_left(ui.text(r, &q.percent.to_string(), T1) + 6.0);
            let b = r.left_center(25.0, 14.0);
            ui.stroke(b, 4.5, 1.2, white(0.45));
            ui.fill(rect(b.right() + 1.0, b.cy() - 2.5, 1.8, 5.0), 0.9, white(0.45));
            let c = if q.charging {
                ui.theme.good
            } else if q.percent <= 20 {
                ui.theme.bad
            } else {
                white(0.95)
            };
            let f = b.inset(2.4);
            ui.fill(Rect { w: (f.w * q.percent as f32 / 100.0).max(2.0), ..f }, 2.4, c);
        }
    }
}
