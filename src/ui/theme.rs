use super::color::{Color, white};

/// Palette derived from one seed colour (the wallpaper's).
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub pill: Color,
    pub panel_top: Color,
    pub panel_bottom: Color,
    /// Light accent: bars, rings, dots.
    pub accent: Color,
    /// Stronger accent: selected day, primary buttons.
    pub strong: Color,
    /// Text on `strong`.
    pub on_strong: Color,
    pub text: Color,
    pub dim: Color,
    pub faint: Color,
    pub card: Color,
    pub card_hover: Color,
    pub track: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
}

impl Theme {
    pub fn from_seed(seed: Color, opacity: f32) -> Theme {
        let (_, c, h) = seed.to_oklch();
        let k = (c / 0.12).min(1.0);
        Theme {
            pill: Color::from_oklch(0.175, 0.032 * k, h).alpha(opacity),
            panel_top: Color::from_oklch(0.175, 0.032 * k, h).alpha(0.985),
            panel_bottom: Color::from_oklch(0.075, 0.006 * k, h).alpha(0.985),
            accent: Color::from_oklch(0.80, 0.085 * k, h),
            strong: Color::from_oklch(0.70, 0.125 * k, h),
            on_strong: Color::from_oklch(0.20, 0.04 * k, h),
            text: white(0.95),
            dim: white(0.60),
            faint: white(0.38),
            card: white(0.065),
            card_hover: white(0.11),
            track: white(0.13),
            good: Color::from_oklch(0.78, 0.15, 2.55),
            warn: Color::from_oklch(0.80, 0.14, 1.35),
            bad: Color::from_oklch(0.68, 0.18, 0.45),
        }
    }
    /// Blend towards `o`, for crossfades.
    pub fn mix(&self, o: &Theme, t: f32) -> Theme {
        Theme {
            pill: self.pill.mix(o.pill, t),
            panel_top: self.panel_top.mix(o.panel_top, t),
            panel_bottom: self.panel_bottom.mix(o.panel_bottom, t),
            accent: self.accent.mix(o.accent, t),
            strong: self.strong.mix(o.strong, t),
            on_strong: self.on_strong.mix(o.on_strong, t),
            text: self.text.mix(o.text, t),
            dim: self.dim.mix(o.dim, t),
            faint: self.faint.mix(o.faint, t),
            card: self.card.mix(o.card, t),
            card_hover: self.card_hover.mix(o.card_hover, t),
            track: self.track.mix(o.track, t),
            good: self.good.mix(o.good, t),
            warn: self.warn.mix(o.warn, t),
            bad: self.bad.mix(o.bad, t),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme::from_seed(super::hex(0xB8402A), 0.94)
    }
}
