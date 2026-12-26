use crate::config::Edge;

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
    pub swipe_out: bool,
}

impl Pan {
    /// One complete gesture, as supplied by the simulator.
    pub fn new(edge: Edge, size: (f32, f32), start: (f32, f32), delta: (f32, f32)) -> Self {
        Self { start, dy: delta.1, swipe_out: Self::outward(edge, size, start, delta) }
    }

    /// Motion along the bar and into the display, respectively.
    pub fn motion(edge: Edge, (dx, dy): (f32, f32)) -> (f32, f32) {
        match edge {
            Edge::Top => (dx, dy),
            Edge::Bottom => (dx, -dy),
            Edge::Left => (dy, dx),
            Edge::Right => (dy, -dx),
        }
    }

    /// Only a completed stroke counts. A short swipe can run out of room at the bezel.
    pub fn outward(edge: Edge, (w, h): (f32, f32), (x, y): (f32, f32), delta: (f32, f32)) -> bool {
        let (along, inward) = Self::motion(edge, delta);
        let from = match edge {
            Edge::Top => y,
            Edge::Bottom => h - y,
            Edge::Left => x,
            Edge::Right => w - x,
        };
        -inward >= along.abs() && (inward <= -16.0 || (inward <= -8.0 && from + inward <= 4.0))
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
