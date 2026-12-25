use crate::gfx::T;
use crate::services::mods::{glyph, native::Plugin};
use crate::state::State;
use crate::ui::*;
use std::ffi::c_void;
use std::sync::atomic::Ordering;
use topbar_sdk::abi::{Frame, Op, Pair, Str};

struct Canvas<'a> {
    ui: &'a mut Ui,
    bounds: Rect,
    expanded: bool,
}

fn color([r, g, b, a]: topbar_sdk::Color) -> Color {
    Color { r, g, b, a }
}
fn rgba(c: Color) -> topbar_sdk::Color {
    [c.r, c.g, c.b, c.a]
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

pub fn draw(ui: &mut Ui, r: Rect, s: &State, id: &str, plugin: &Plugin, expanded: bool) {
    if plugin.failed.load(Ordering::Relaxed) {
        ui.text(r, "Error", T::new(13.0).center().dim());
        return;
    }
    ui.clip(r, if expanded { crate::island::PANEL_RADIUS.min(r.h * 0.5) } else { r.h * 0.5 }, |ui| {
        let th = ui.theme;
        let mut canvas = Canvas { ui, bounds: r, expanded };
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
        }
    });
}
