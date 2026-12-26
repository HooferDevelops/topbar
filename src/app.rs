//! One frame of the bar, independent of where it is drawn (window or simulator).
use crate::bar::{self, Bar};
use crate::config::Style;
use crate::gfx::shape::Glass;
use crate::gfx::target::Surface;
use crate::gfx::{Gfx, Image, Shape};
use crate::island::{self, Island};
use crate::state::{Request, State};
use crate::ui::*;
use anyhow::Result;
use chrono::Timelike;

pub struct App {
    pub ui: Ui,
    pub s: State,
    bar: Bar,
    pub island: Island,
    /// How far, in pixels, the frame is drawn below where it appears.
    pub lift: f32,
    shapes: Vec<Shape>,
    theme_key: (Option<Color>, String, f32),
    font: String,
    /// Running palette crossfade: from, to, progress.
    theme_fade: Option<(Theme, Theme, f32)>,
}

/// Requests the platform layer has to carry out.
pub enum Outside {
    DragFiles(Vec<std::path::PathBuf>),
    Dismiss,
    Restart,
    Quit,
}

impl App {
    pub fn new(gfx: Gfx, s: State) -> App {
        let font = s.cfg.font.clone();
        App { ui: Ui::new(gfx), s, bar: Bar::default(), island: Island::default(), lift: 0.0, shapes: vec![], theme_key: (None, String::new(), -1.0), font, theme_fade: None }
    }

    fn refresh_theme(&mut self) {
        let c = &self.s.cfg;
        if c.font != self.font {
            self.font = c.font.clone();
            self.ui.set_font(&self.font);
        }
        if self.s.wallpaper.color == self.theme_key.0 && c.accent == self.theme_key.1 && c.opacity == self.theme_key.2 {
            if let Some((a, b, t)) = &mut self.theme_fade {
                *t += self.ui.dt / 0.7;
                self.ui.theme = a.mix(b, anim::ease_in_out(*t));
                if *t >= 1.0 {
                    self.theme_fade = None;
                }
                self.ui.repaint();
            }
            return;
        }
        let key = (self.s.wallpaper.color, c.accent.clone(), c.opacity);
        let fixed = c.accent.strip_prefix('#').and_then(|h| u32::from_str_radix(h, 16).ok()).map(hex);
        let seed = fixed.or(self.s.wallpaper.color);
        let new = seed.map_or_else(Theme::default, |k| Theme::from_seed(k, c.opacity));
        let recolour = self.theme_key.2 >= 0.0 && (&key.0, &key.1) != (&self.theme_key.0, &self.theme_key.1);
        self.theme_fade = recolour.then_some((self.ui.theme, new, 0.0));
        if recolour {
            self.ui.repaint();
        } else {
            self.ui.theme = new;
        }
        self.theme_key = key;
    }

    /// Draws a frame. `bg` is only used by the simulator.
    pub fn frame(&mut self, sf: &Surface, scale: f32, dt: f32, bg: Option<&Image>) -> Result<Vec<Outside>> {
        self.layout(sf.size.0, scale, dt);
        self.paint(sf, bg)
    }

    /// Measure before sizing the window surface so even the first frame fits.
    pub fn layout(&mut self, width: u32, scale: f32, dt: f32) {
        self.ui.begin_frame(dt);
        self.refresh_theme();
        let (ui, s) = (&mut self.ui, &mut self.s);
        s.time = ui.time;
        s.screen.scale = scale;
        s.screen.w = width as f32 / scale;
        crate::services::timer::tick(s);
        crate::services::focus::tick(s);

        match s.request.take() {
            Some(Request::Open(p)) => self.island.show(p, false, ui, s),
            Some(Request::Toggle(p)) if self.island.panel() == Some(p) => self.island.close(ui, s),
            Some(Request::Toggle(p)) => self.island.show(p, false, ui, s),
            Some(Request::Close) => {
                self.island.close(ui, s);
                s.edit_bar = false;
            }
            None => {}
        }
        s.edit_bar &= !self.island.is_open();
        if ui.input.pressed.iter().any(|p| *p) {
            let on_bar = ui.input.mouse.is_some_and(|(x, y)| self.bar.targets().any(|r| r.contains(x, y)));
            self.island.press_outside(ui, s, on_bar);
        }

        self.shapes.clear();
        self.island.layout(ui, s, &mut self.shapes);
        ui.ambient = ui.input.mouse.is_none() && !self.island.moving();
        self.bar.layout(ui, s, self.island.target_w(), self.island.now_w(), &mut self.shapes);
    }

    pub fn paint(&mut self, sf: &Surface, bg: Option<&Image>) -> Result<Vec<Outside>> {
        let (ui, s) = (&mut self.ui, &mut self.s);
        let scale = s.screen.scale;
        unsafe { ui.imm.ClearRenderTargetView(&sf.rtv, &[0.0; 4]) };
        if let Some(bg) = bg {
            ui.begin(&sf.bmp, scale);
            let r = rect(0.0, 0.0, s.screen.w, s.screen.h);
            ui.image(bg, r, 0.0, 1.0);
            ui.end()?;
            if let Some(b) = &ui.backdrop {
                unsafe { ui.imm.CopyResource(&b.tex, &sf.rtv.GetResource()?) };
                b.touch();
            }
        }
        // Draw immediately with the solid palette until a current picture is available.
        let ready = ui.backdrop.as_ref().is_some_and(|b| b.ready());
        let glass = s.cfg.style == Style::Glass && ready;
        let on = ui.spring("glass-style", glass as u8 as f32, Spring::SMOOTH).clamp(0.0, 1.0);
        let tint = ui.spring("glass-tint", s.cfg.tint, Spring::QUICK).clamp(0.0, 1.0);
        let glass = ui.backdrop.as_ref().filter(|_| ready && on > 0.0).map(|back| Glass { back, on, tint, lift: self.lift });
        ui.shapes.draw(&ui.imm, &sf.rtv, sf.size, scale, &self.shapes, self.bar.edge_fade(), glass);
        if !s.demo && bg.is_none() && s.cfg.style != Style::Glass && on == 0.0 {
            ui.backdrop = None;
        }
        ui.begin(&sf.bmp, scale);
        self.bar.paint(ui, s);
        self.island.paint(ui, s);
        if s.edit_bar && ui.key(vk::ESC) {
            s.edit_bar = false;
        }
        ui.end()?;

        let mut out = vec![];
        let mut cmds = std::mem::take(&mut ui.cmds);
        // So that an old popover on its way out cannot close the one that replaces it.
        cmds.sort_by_key(|c| !matches!(c, Cmd::ClosePopover));
        for c in cmds {
            match c {
                Cmd::Open(p) => {
                    let nested = self.island.is_open();
                    self.island.show(p, nested, ui, s)
                }
                Cmd::Toggle(p) => {
                    self.island.close_popover(ui);
                    if self.island.panel() == Some(p) { self.island.close(ui, s) } else { self.island.show(p, false, ui, s) }
                }
                Cmd::Close => self.island.close(ui, s),
                Cmd::Popover(r, v) => self.island.show_popover(r, v, ui, s),
                Cmd::ClosePopover => self.island.close_popover(ui),
                Cmd::DragFiles(f) => out.push(Outside::DragFiles(f)),
                Cmd::Restart => out.push(Outside::Restart),
                Cmd::Quit => out.push(Outside::Quit),
            }
        }
        if let Some((x, y)) = ui.swipe_up()
            && !ui.input.drag_over
            && (self.bar.targets().any(|r| r.contains(x, y)) || self.island.targets(s).any(|(r, _)| r.contains(x, y) && y < r.y + island::PAD + island::HEADER_HEIGHT))
        {
            self.island.close_popover(ui);
            self.island.close(ui, s);
            s.edit_bar = false;
            out.push(Outside::Dismiss);
        }
        ui.end_frame();
        let secs = s.now.second() as f64 + s.now.nanosecond().min(999_999_999) as f64 / 1e9;
        ui.repaint_after(60.0 - secs + 0.01);
        Ok(out)
    }

    /// Something is open that should get keys and close when focus is lost.
    pub fn wants_focus(&self) -> bool {
        self.island.wants_focus() || self.s.edit_bar
    }
    /// The strip of screen the closed bar takes up.
    pub fn place(&self) -> Rect {
        let half = self.bar.reach().max(100.0).min(self.s.screen.w * 0.5);
        rect(self.s.screen.w * 0.5 - half, 0.0, half * 2.0, bar::TOP + bar::H)
    }
    pub fn urgent(&self) -> bool {
        self.island.urgent(&self.s)
    }
    /// Backgrounds drawn in the last frame.
    pub fn shapes(&self) -> impl Iterator<Item = Rect> + '_ {
        self.shapes.iter().map(|s| s.rect)
    }
    /// Resting clickable areas (rect, radius).
    pub fn regions(&self) -> Vec<(Rect, f32)> {
        self.bar.targets().map(|r| (r, bar::H * 0.5)).chain(self.island.targets(&self.s)).collect()
    }
}
