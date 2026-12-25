use crate::gfx::{Image, T};
use crate::services::mods::{glyph, native::Plugin};
use crate::state::State;
use crate::ui::*;
use std::ffi::c_void;
use std::sync::atomic::Ordering;
use topbar_sdk::abi::{Frame, Op, Pair, Render, Str};

#[derive(Default)]
pub(super) struct Resources {
    render: Option<Render>,
    width: Option<f32>,
    images: Vec<(u64, Image)>,
}

impl Resources {
    pub(super) fn width(&mut self, plugin: &Plugin) -> f32 {
        if !self.render.is_some_and(|old| std::ptr::fn_addr_eq(old, plugin.render)) {
            *self = Self { render: Some(plugin.render), ..Self::default() };
        }
        self.width.unwrap_or(plugin.width)
    }

    fn image(&mut self, key: u64, [w, h]: [u32; 2], pixels: &[u8]) -> Option<&Image> {
        if !(1..=topbar_sdk::MAX_IMAGE_EDGE).contains(&w) || !(1..=topbar_sdk::MAX_IMAGE_EDGE).contains(&h) || pixels.len() != (w * h * 4) as usize {
            return None;
        }
        if let Some(i) = self.images.iter().position(|(k, image)| *k == key && image.w == w && image.h == h) {
            return Some(&self.images[i].1);
        }
        if self.images.len() == 4 {
            self.images.remove(0);
        }
        self.images.push((key, Image::from_rgba(w, h, pixels.to_vec())));
        self.images.last().map(|(_, img)| img)
    }
}

struct Canvas<'a> {
    ui: &'a mut Ui,
    bounds: Rect,
    expanded: bool,
    resources: &'a mut Resources,
}

fn color([r, g, b, a]: topbar_sdk::Color) -> Color {
    Color { r, g, b, a }
}
fn rgba(c: Color) -> topbar_sdk::Color {
    [c.r, c.g, c.b, c.a]
}

fn target_width(width: f32) -> Option<f32> {
    width.is_finite().then(|| width.clamp(32.0, 512.0).ceil())
}

extern "C" fn wake() {
    crate::bus::post(|_| {});
}

// Called synchronously inside render. No Rust references, allocations or trait
// objects are exchanged with the DLL.
unsafe extern "C" fn call(context: *mut c_void, op: *const Op) -> f32 {
    let canvas = unsafe { &mut *context.cast::<Canvas>() };
    let ui = &mut *canvas.ui;
    let bounds = canvas.bounds;
    let area = |[x, y, w, h]: topbar_sdk::Rect| rect(bounds.x + x, bounds.y + y, w.max(0.0), h.max(0.0));
    let point = |[x, y]: [f32; 2]| (bounds.x + x, bounds.y + y);
    match unsafe { &*op } {
        Op::Text(r, s, size, c) => return ui.text(area(*r), unsafe { s.get() }, T::new(size.clamp(6.0, 96.0)).semibold().color(color(*c))),
        Op::TextWidth(s, size) if size.is_finite() => return ui.text_w(unsafe { s.get() }, T::new(size.clamp(6.0, 96.0)).semibold()),
        Op::PillWidth(w) if !canvas.expanded => {
            if let Some(width) = target_width(*w) {
                canvas.resources.width = Some(width);
            }
        }
        Op::Image(r, key, size, data, len, radius) if !data.is_null() && *len <= (topbar_sdk::MAX_IMAGE_EDGE.pow(2) * 4) as usize => {
            let pixels = unsafe { std::slice::from_raw_parts(*data, *len) };
            if let Some(img) = canvas.resources.image(*key, *size, pixels) {
                ui.image(img, area(*r), radius.max(0.0), 1.0);
                return 1.0;
            }
        }
        Op::Icon(r, s, size) => ui.symbol(area(*r), glyph(unsafe { s.get() }), size.clamp(6.0, 96.0), 1.0),
        Op::Fill(r, radius, c) => ui.fill(area(*r), radius.max(0.0), color(*c)),
        Op::Line(a, b, width, c) => ui.line(point(*a), point(*b), width.clamp(0.1, 64.0), color(*c)),
        Op::Progress(r, v, c) => ui.progress(area(*r), v.clamp(0.0, 1.0), color(*c)),
        Op::Button(id, r, label, primary) => return ui.button(*id, area(*r), unsafe { label.get() }, *primary) as u8 as f32,
        Op::Spring(id, v) if v.is_finite() => return ui.spring(*id, *v, Spring::SMOOTH),
        Op::Key(key) if canvas.expanded => return ui.key(*key) as u8 as f32,
        Op::Repaint(seconds) if seconds.is_finite() => ui.repaint_after(seconds.clamp(1.0 / 120.0, 86400.0) as f64),
        Op::Close if canvas.expanded && ui.enabled() => ui.cmd(Cmd::Close),
        _ => {}
    }
    0.0
}

pub(super) fn draw(ui: &mut Ui, r: Rect, s: &State, id: &str, plugin: &Plugin, expanded: bool, resources: &mut Resources) {
    if plugin.failed.load(Ordering::Relaxed) {
        ui.text(r, "Error", T::new(13.0).center().dim());
        return;
    }
    ui.clip(r, if expanded { crate::island::PANEL_RADIUS.min(r.h * 0.5) } else { r.h * 0.5 }, |ui| {
        let th = ui.theme;
        let before = resources.width(plugin);
        let mut canvas = Canvas { ui, bounds: r, expanded, resources };
        let empty = Str::new("");
        let mut settings = [Pair { key: empty, value: empty }; crate::services::mods::MAX_FIELDS];
        let prefs = s.cfg.widgets.get(id);
        for (pair, f) in settings.iter_mut().zip(&plugin.fields) {
            *pair = Pair { key: Str::new(&f.key), value: Str::new(f.value(prefs)) };
        }
        let frame = Frame {
            width: r.w,
            height: r.h,
            time: canvas.ui.time,
            cpu: s.sys.cpu,
            ram: s.sys.ram,
            demo: s.demo,
            theme: topbar_sdk::Theme {
                text: rgba(th.text),
                dim: rgba(th.dim),
                accent: rgba(th.accent),
                card: rgba(th.card),
                good: rgba(th.good),
                warn: rgba(th.warn),
                bad: rgba(th.bad),
            },
            wake,
            context: std::ptr::from_mut(&mut canvas).cast(),
            call,
            settings: settings.as_ptr(),
            count: plugin.fields.len(),
        };
        if !unsafe { (plugin.render)(&frame, expanded) } {
            plugin.failed.store(true, Ordering::Relaxed);
            canvas.ui.repaint();
        } else if canvas.resources.width.is_some_and(|w| w != before) {
            canvas.ui.repaint();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_width_is_bounded_and_stable_on_fractional_measurements() {
        assert_eq!(target_width(f32::NAN), None);
        assert_eq!(target_width(f32::INFINITY), None);
        assert_eq!(target_width(-3.0), Some(32.0));
        assert_eq!(target_width(105.01), Some(106.0));
        assert_eq!(target_width(105.9), Some(106.0));
        assert_eq!(target_width(999.0), Some(512.0));
    }

    #[test]
    fn thumbnails_are_validated_reused_and_bounded() {
        let mut cache = Resources::default();
        assert!(cache.image(1, [u32::MAX, 1], &[]).is_none());
        assert!(cache.image(1, [0, 0], &[]).is_none());
        assert!(cache.image(1, [1, 1], &[0; 3]).is_none());
        let first = cache.image(1, [1, 1], &[0; 4]).unwrap().id;
        assert_eq!(first, cache.image(1, [1, 1], &[0; 4]).unwrap().id);
        for key in 2..8 {
            assert!(cache.image(key, [1, 1], &[0; 4]).is_some());
        }
        assert_eq!(cache.images.len(), 4);
        assert_ne!(first, cache.image(1, [1, 1], &[0; 4]).unwrap().id);
    }
}
