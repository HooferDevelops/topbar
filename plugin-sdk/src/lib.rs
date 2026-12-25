//! Native Topbar widgets. Only fixed-layout data crosses the DLL boundary.
//! Coordinates are local to the pill or the expanded center island, in logical pixels.
pub type Rect = [f32; 4];
pub type Color = [f32; 4];
pub type Wake = extern "C" fn();
pub const MAX_IMAGE_EDGE: u32 = 160;

/// Non-secret, per-widget settings shown by Topbar's Mods page.
pub struct Setting {
    pub key: &'static str,
    pub label: &'static str,
    pub default: &'static str,
    kind: u8,
    min: u64,
    max: u64,
}
impl Setting {
    pub const fn text(key: &'static str, label: &'static str, default: &'static str) -> Self {
        Self { key, label, default, kind: 0, min: 0, max: 0 }
    }
    pub const fn number(key: &'static str, label: &'static str, default: &'static str, min: u64, max: u64) -> Self {
        Self { kind: 1, min, max, ..Self::text(key, label, default) }
    }
    pub const fn toggle(key: &'static str, label: &'static str, default: bool) -> Self {
        Self { kind: 2, ..Self::text(key, label, if default { "true" } else { "false" }) }
    }
}

pub trait Widget: Default + 'static {
    const NAME: &'static str;
    const ICON: &'static str = "apps";
    const LEFT: bool = false;
    const WIDTH: f32;
    /// Size of the expanded center island. Leave at zero for a display-only pill.
    const PANEL: [f32; 2] = Self::POPUP;
    /// Compatibility with widgets written before center panels.
    #[doc(hidden)]
    const POPUP: [f32; 2] = [0.0; 2];
    const SETTINGS: &'static [Setting] = &[];

    fn pill(&mut self, ui: &Ui);
    /// Draw the expanded view. Topbar handles the transition, background and dismissal.
    fn panel(&mut self, ui: &Ui) {
        self.popup(ui);
    }
    #[doc(hidden)]
    fn popup(&mut self, _ui: &Ui) {}
}

#[repr(C)]
pub struct Theme {
    pub text: Color,
    pub dim: Color,
    pub accent: Color,
    pub card: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
}

#[doc(hidden)]
pub mod abi {
    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Str(*const u8, usize);
    impl Str {
        pub fn new(s: &str) -> Self {
            Self(s.as_ptr(), s.len())
        }
        /// # Safety
        /// The UTF-8 buffer must remain valid and immutable for the returned lifetime.
        pub unsafe fn get(&self) -> &str {
            unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.0, self.1)) }
        }
    }

    #[repr(C, u8)]
    pub enum Op {
        Text(Rect, Str, f32, Color),
        Icon(Rect, Str, f32),
        Fill(Rect, f32, Color),
        Line([f32; 2], [f32; 2], f32, Color),
        Progress(Rect, f32, Color),
        Button(u64, Rect, Str, bool),
        Spring(u64, f32),
        Key(u16),
        Repaint(f32),
        Close,
        // Appended in v3. Keep the size and alignment of the v1/v2 payload.
        TextWidth(Str, f32),
        PillWidth(f32),
        Image(Rect, u64, [u32; 2], *const u8, usize, f32),
    }

    #[repr(C)]
    pub struct Frame {
        pub width: f32,
        pub height: f32,
        pub time: f64,
        pub cpu: f32,
        pub ram: f32,
        pub demo: bool,
        pub theme: Theme,
        pub wake: Wake,
        pub context: *mut std::ffi::c_void,
        pub call: unsafe extern "C" fn(*mut std::ffi::c_void, *const Op) -> f32,
        // Version 2 appends fields. The v1 prefix stays binary-compatible.
        pub settings: *const Pair,
        pub count: usize,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Pair {
        pub key: Str,
        pub value: Str,
    }
    #[repr(C)]
    pub struct Field {
        pub key: Str,
        pub label: Str,
        pub default: Str,
        pub kind: u8,
        pub min: u64,
        pub max: u64,
    }
    #[repr(C)]
    pub struct Descriptor2 {
        pub base: Descriptor,
        pub count: usize,
        pub field: extern "C" fn(usize) -> Field,
        pub reset: extern "C" fn(),
    }
    impl Descriptor2 {
        pub fn for_widget<W: Widget>(render: Render, reset: extern "C" fn()) -> Self {
            extern "C" fn field<W: Widget>(i: usize) -> Field {
                let f = &W::SETTINGS[i];
                Field { key: Str::new(f.key), label: Str::new(f.label), default: Str::new(f.default), kind: f.kind, min: f.min, max: f.max }
            }
            Self { base: Descriptor::for_widget::<W>(render), count: W::SETTINGS.len(), field: field::<W>, reset }
        }
    }
    pub type Render = unsafe extern "C" fn(*const Frame, bool) -> bool;
    #[repr(C)]
    pub struct Descriptor {
        pub name: Str,
        pub icon: Str,
        pub left: bool,
        pub width: f32,
        pub popup: [f32; 2],
        pub render: Render,
    }
    impl Descriptor {
        pub fn for_widget<W: Widget>(render: Render) -> Self {
            Self { name: Str::new(W::NAME), icon: Str::new(W::ICON), left: W::LEFT, width: W::WIDTH, popup: W::PANEL, render }
        }
    }
}

use abi::{Frame, Op, Str};

pub struct Ui<'a>(&'a Frame);
impl<'a> Ui<'a> {
    #[doc(hidden)]
    /// # Safety
    /// Only use the live frame passed to this widget by the host.
    pub unsafe fn from_frame(frame: &'a Frame) -> Self {
        Self(frame)
    }
    fn send(&self, op: Op) -> f32 {
        unsafe { (self.0.call)(self.0.context, &op) }
    }
    pub fn width(&self) -> f32 {
        self.0.width
    }
    /// Request the total pill width, including padding. Topbar animates changes.
    /// Call from pill() with the measured target, independent of the current width.
    pub fn set_pill_width(&self, width: f32) {
        self.send(Op::PillWidth(width));
    }
    /// Unclipped width using the same font and weight as text().
    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        self.send(Op::TextWidth(Str::new(text), size))
    }
    pub fn height(&self) -> f32 {
        self.0.height
    }
    pub fn time(&self) -> f64 {
        self.0.time
    }
    pub fn demo(&self) -> bool {
        self.0.demo
    }
    pub fn cpu(&self) -> f32 {
        self.0.cpu
    }
    pub fn ram(&self) -> f32 {
        self.0.ram
    }
    pub fn theme(&self) -> &Theme {
        &self.0.theme
    }
    /// Copy this function pointer into a background worker. Call it after publishing new data.
    pub fn waker(&self) -> Wake {
        self.0.wake
    }
    /// Values are validated by the host and fall back to the declared defaults.
    pub fn setting(&self, key: &str) -> &str {
        let fields = unsafe { std::slice::from_raw_parts(self.0.settings, self.0.count) };
        fields.iter().find(|f| unsafe { f.key.get() == key }).map_or("", |f| unsafe { f.value.get() })
    }
    pub fn text(&self, r: Rect, text: &str, size: f32, color: Color) -> f32 {
        self.send(Op::Text(r, Str::new(text), size, color))
    }
    pub fn icon(&self, r: Rect, name: &str, size: f32) {
        self.send(Op::Icon(r, Str::new(name), size));
    }
    /// Draw a straight-alpha RGBA8 thumbnail. Keep the key stable until the pixels
    /// change. Decode and scale on a worker, to at most MAX_IMAGE_EDGE per side.
    pub fn image_rgba(&self, r: Rect, key: u64, size: [u32; 2], pixels: &[u8], radius: f32) -> bool {
        self.send(Op::Image(r, key, size, pixels.as_ptr(), pixels.len(), radius)) != 0.0
    }
    pub fn fill(&self, r: Rect, radius: f32, color: Color) {
        self.send(Op::Fill(r, radius, color));
    }
    pub fn line(&self, from: [f32; 2], to: [f32; 2], width: f32, color: Color) {
        self.send(Op::Line(from, to, width, color));
    }
    pub fn progress(&self, r: Rect, fraction: f32, color: Color) {
        self.send(Op::Progress(r, fraction, color));
    }
    pub fn button(&self, id: u64, r: Rect, label: &str, primary: bool) -> bool {
        self.send(Op::Button(id, r, Str::new(label), primary)) != 0.0
    }
    pub fn spring(&self, id: u64, target: f32) -> f32 {
        self.send(Op::Spring(id, target))
    }
    pub fn key(&self, virtual_key: u16) -> bool {
        self.send(Op::Key(virtual_key)) != 0.0
    }
    pub fn repaint_after(&self, seconds: f32) {
        self.send(Op::Repaint(seconds));
    }
    pub fn close(&self) {
        self.send(Op::Close);
    }
}

/// Export one widget per cdylib. Topbar drops its UI state on disable and reload.
#[macro_export]
macro_rules! export {
    ($widget:ty) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn topbar_widget_v3() -> $crate::abi::Descriptor2 {
            std::thread_local! {
                static WIDGET: std::cell::RefCell<Option<$widget>> = const { std::cell::RefCell::new(None) };
            }
            extern "C" fn reset() {
                let _ = std::panic::catch_unwind(|| WIDGET.with_borrow_mut(|w| drop(w.take())));
            }
            unsafe extern "C" fn render(frame: *const $crate::abi::Frame, expanded: bool) -> bool {
                std::panic::catch_unwind(|| {
                    let ui = unsafe { $crate::Ui::from_frame(&*frame) };
                    WIDGET.with_borrow_mut(|slot| {
                        let w = slot.get_or_insert_with(Default::default);
                        if expanded {
                            <$widget as $crate::Widget>::panel(w, &ui);
                        } else {
                            <$widget as $crate::Widget>::pill(w, &ui);
                        }
                    });
                })
                .is_ok()
            }
            $crate::abi::Descriptor2::for_widget::<$widget>(render, reset)
        }
    };
}
