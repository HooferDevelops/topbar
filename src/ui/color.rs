use serde::{Deserialize, Serialize};

/// Straight-alpha sRGB, components 0..1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// `hex(0xRRGGBB)`
pub const fn hex(v: u32) -> Color {
    Color { r: ((v >> 16) & 255) as f32 / 255.0, g: ((v >> 8) & 255) as f32 / 255.0, b: (v & 255) as f32 / 255.0, a: 1.0 }
}

pub const fn white(a: f32) -> Color {
    Color { r: 1.0, g: 1.0, b: 1.0, a }
}
pub const fn black(a: f32) -> Color {
    Color { r: 0.0, g: 0.0, b: 0.0, a }
}

fn to_lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

impl Color {
    pub const fn rgb(r: f32, g: f32, b: f32) -> Color {
        Color { r, g, b, a: 1.0 }
    }
    /// Replaces alpha.
    pub const fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    /// Multiplies alpha.
    pub fn fade(self, k: f32) -> Color {
        Color { a: self.a * k, ..self }
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Color { r: l(self.r, o.r), g: l(self.g, o.g), b: l(self.b, o.b), a: l(self.a, o.a) }
    }
    pub fn luma(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
    /// OKLCH: lightness 0..1, chroma ~0..0.37, hue radians.
    pub fn to_oklch(self) -> (f32, f32, f32) {
        let (r, g, b) = (to_lin(self.r), to_lin(self.g), to_lin(self.b));
        let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
        let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
        let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
        let ll = 0.21045426 * l + 0.7936178 * m - 0.004072047 * s;
        let a = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s;
        let bb = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s;
        (ll, (a * a + bb * bb).sqrt(), bb.atan2(a))
    }
    pub fn from_oklch(l: f32, c: f32, h: f32) -> Color {
        let (a, b) = (c * h.cos(), c * h.sin());
        let l_ = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
        let m_ = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
        let s_ = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
        Color::rgb(
            to_srgb(4.0767417 * l_ - 3.3077116 * m_ + 0.23096994 * s_),
            to_srgb(-1.268438 * l_ + 2.6097574 * m_ - 0.34131938 * s_),
            to_srgb(-0.0041960863 * l_ - 0.7034186 * m_ + 1.7076147 * s_),
        )
    }
}
