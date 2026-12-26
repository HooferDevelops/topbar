#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub vk: u16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pan {
    pub start: (f32, f32),
    /// Vertical travel this frame, in logical units.
    pub dy: f32,
    pub swipe_up: bool,
}

impl Pan {
    /// Only a completed stroke counts. A short swipe can run out of room at the bezel.
    pub fn upward(dx: f32, dy: f32, end_y: f32) -> bool {
        -dy >= dx.abs() && (dy <= -16.0 || (dy <= -8.0 && end_y <= 4.0))
    }
}

/// Input for the current frame, in logical units.
#[derive(Default, Debug)]
pub struct Input {
    pub mouse: Option<(f32, f32)>,
    /// left, right, middle
    pub down: [bool; 3],
    pub pressed: [bool; 3],
    pub released: [bool; 3],
    pub double: bool,
    /// Wheel notches, positive = away from the user.
    pub wheel: f32,
    pub pan: Option<Pan>,
    pub keys: Vec<Key>,
    /// Typed characters.
    pub text: String,
    /// Files currently dragged over the bar.
    pub drag_over: bool,
    pub shift: bool,
    pub ctrl: bool,
}

impl Input {
    pub fn end_frame(&mut self) {
        self.pressed = [false; 3];
        self.released = [false; 3];
        self.double = false;
        self.wheel = 0.0;
        self.pan = None;
        self.keys.clear();
        self.text.clear();
    }
}

pub mod vk {
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const ENTER: u16 = 0x0D;
    pub const ESC: u16 = 0x1B;
    pub const SPACE: u16 = 0x20;
    pub const PAGE_UP: u16 = 0x21;
    pub const PAGE_DOWN: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const DELETE: u16 = 0x2E;
    /// The context-menu key.
    pub const MENU: u16 = 0x5D;
}
