use crate::ui::{Color, white};
use anyhow::Result;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Interface, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Font {
    Text,
    Mono,
    Icon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Start,
    Mid,
    End,
}

impl Align {
    pub fn factor(self) -> f32 {
        match self {
            Align::Start => 0.0,
            Align::Mid => 0.5,
            Align::End => 1.0,
        }
    }
}

/// Text style. `T::new(13.0).semibold().dim()`; vertically centred by default.
#[derive(Clone, Copy, Debug)]
pub struct T {
    pub size: f32,
    pub weight: u16,
    pub color: Color,
    pub align: Align,
    pub valign: Align,
    pub font: Font,
    pub wrap: bool,
    /// Hard clip instead of an ellipsis.
    pub clip: bool,
    pub max_lines: u32,
    pub tracking: f32,
    pub tabular: bool,
    pub strike: bool,
}

impl T {
    pub const fn new(size: f32) -> T {
        T {
            size,
            weight: 400,
            color: white(0.95),
            align: Align::Start,
            valign: Align::Mid,
            font: Font::Text,
            wrap: false,
            clip: false,
            max_lines: 0,
            tracking: 0.0,
            tabular: false,
            strike: false,
        }
    }
    pub const fn weight(self, weight: u16) -> T {
        T { weight, ..self }
    }
    pub const fn medium(self) -> T {
        self.weight(500)
    }
    pub const fn semibold(self) -> T {
        self.weight(600)
    }
    pub const fn bold(self) -> T {
        self.weight(700)
    }
    pub const fn color(self, color: Color) -> T {
        T { color, ..self }
    }
    pub const fn dim(self) -> T {
        self.color(white(0.60))
    }
    pub const fn faint(self) -> T {
        self.color(white(0.38))
    }
    pub const fn center(self) -> T {
        T { align: Align::Mid, ..self }
    }
    pub const fn right(self) -> T {
        T { align: Align::End, ..self }
    }
    pub const fn top(self) -> T {
        T { valign: Align::Start, ..self }
    }
    pub const fn bottom(self) -> T {
        T { valign: Align::End, ..self }
    }
    pub const fn font(self, font: Font) -> T {
        T { font, ..self }
    }
    /// Wraps, at most `max_lines` lines (0 = unlimited).
    pub const fn wrap(self, max_lines: u32) -> T {
        T { wrap: true, max_lines, ..self }
    }
    pub const fn clip(self) -> T {
        T { clip: true, ..self }
    }
    pub const fn tracking(self, tracking: f32) -> T {
        T { tracking, ..self }
    }
    /// Fixed-width digits.
    pub const fn tabular(self) -> T {
        T { tabular: true, ..self }
    }
    pub const fn strike(self) -> T {
        T { strike: true, ..self }
    }
}

pub(crate) struct Laid {
    pub layout: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
    pub dx: f32,
    used: u64,
}

pub(crate) struct TextCache {
    map: HashMap<u64, Laid>,
    tick: u64,
    display: HSTRING,
    text: HSTRING,
    pub family: String,
    /// Optical correction for centred text, as a fraction of the size.
    pub lift: f32,
}

fn has_family(dw: &IDWriteFactory2, name: &str) -> bool {
    unsafe {
        let mut c = None;
        let (mut i, mut ok) = (0, false.into());
        dw.GetSystemFontCollection(&mut c, false).is_ok() && c.is_some_and(|c| c.FindFamilyName(&HSTRING::from(name), &mut i, &mut ok).is_ok() && ok.as_bool())
    }
}

impl TextCache {
    pub fn new(dw: &IDWriteFactory2, family: &str) -> Result<Self> {
        let (text, display) = if !family.is_empty() && has_family(dw, family) {
            (family, family)
        } else if has_family(dw, "Figtree") {
            ("Figtree", "Figtree")
        } else if has_family(dw, "Segoe UI Variable Text") {
            ("Segoe UI Variable Text", "Segoe UI Variable Display")
        } else {
            ("Segoe UI", "Segoe UI")
        };
        Ok(TextCache { map: HashMap::new(), tick: 0, display: display.into(), text: text.into(), lift: if text.starts_with("Segoe") { 0.055 } else { 0.0 }, family: text.into() })
    }

    pub fn trim(&mut self) {
        let t = self.tick;
        self.map.retain(|_, l| l.used + 4000 > t);
    }

    pub fn layout(&mut self, dw: &IDWriteFactory2, s: &str, t: &T, max_w: f32) -> Option<&Laid> {
        self.tick += 1;
        let tick = self.tick;
        let max_w = if t.wrap || max_w < 1e5 { (max_w.max(1.0) * 4.0).round() / 4.0 } else { 1e5 };
        let mut h = DefaultHasher::new();
        s.hash(&mut h);
        (t.size.to_bits(), t.weight, t.font, t.wrap, t.clip, t.max_lines, t.tracking.to_bits(), t.tabular, t.strike, max_w.to_bits()).hash(&mut h);
        let key = h.finish();
        if !self.map.contains_key(&key) {
            let l = self.make(dw, s, t, max_w).ok()?;
            self.map.insert(key, l);
        }
        let l = self.map.get_mut(&key)?;
        l.used = tick;
        Some(l)
    }

    fn make(&self, dw: &IDWriteFactory2, s: &str, t: &T, max_w: f32) -> Result<Laid> {
        unsafe {
            let family = match t.font {
                Font::Text if t.size >= 20.0 => self.display.clone(),
                Font::Text => self.text.clone(),
                Font::Mono => HSTRING::from("Cascadia Mono"),
                Font::Icon => HSTRING::from("Segoe Fluent Icons"),
            };
            let f = dw.CreateTextFormat(&family, None, DWRITE_FONT_WEIGHT(t.weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, t.size, w!("en-us"))?;
            f.SetWordWrapping(if t.wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            let u: Vec<u16> = s.encode_utf16().collect();
            let mut layout = dw.CreateTextLayout(&u, &f, max_w, 1e5)?;
            let all = DWRITE_TEXT_RANGE { startPosition: 0, length: u.len() as u32 };
            if t.tracking != 0.0 {
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, t.tracking, 0.0, all)?;
            }
            if t.tabular {
                let ty = dw.CreateTypography()?;
                ty.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
                layout.SetTypography(&ty, all)?;
            }
            if t.strike {
                layout.SetStrikethrough(true, all)?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            if !t.clip && t.font != Font::Icon {
                let too_tall = t.wrap && t.max_lines > 0 && m.lineCount > t.max_lines;
                let too_wide = !t.wrap && m.widthIncludingTrailingWhitespace > max_w + 0.5;
                if too_tall || too_wide {
                    if too_tall {
                        let line = m.height / m.lineCount as f32;
                        layout = dw.CreateTextLayout(&u, &f, max_w, line * t.max_lines as f32 + 0.5)?;
                    }
                    let sign = dw.CreateEllipsisTrimmingSign(&f)?;
                    layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &sign)?;
                    layout.GetMetrics(&mut m)?;
                    if too_tall {
                        m.height = m.height.min(m.layoutHeight);
                    }
                }
            }
            Ok(Laid { w: m.widthIncludingTrailingWhitespace.min(max_w), h: m.height, dx: m.left, layout, used: self.tick })
        }
    }
}

/// Caret geometry helpers for text editing.
impl TextCache {
    pub fn x_of(&mut self, dw: &IDWriteFactory2, s: &str, t: &T, byte: usize) -> f32 {
        let pos = s[..byte].encode_utf16().count() as u32;
        let Some(l) = self.layout(dw, s, t, f32::MAX) else { return 0.0 };
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        unsafe {
            let _ = l.layout.HitTestTextPosition(pos, false, &mut x, &mut y, &mut m);
        }
        x
    }
    pub fn index_at(&mut self, dw: &IDWriteFactory2, s: &str, t: &T, x: f32) -> usize {
        let Some(l) = self.layout(dw, s, t, f32::MAX) else { return 0 };
        let (mut trail, mut inside, mut m) = (false.into(), false.into(), DWRITE_HIT_TEST_METRICS::default());
        unsafe {
            let _ = l.layout.HitTestPoint(x, 1.0, &mut trail, &mut inside, &mut m);
        }
        let pos = m.textPosition + if trail.as_bool() { m.length } else { 0 };
        let mut n = 0;
        for (i, c) in s.char_indices() {
            if n >= pos {
                return i;
            }
            n += c.len_utf16() as u32;
        }
        s.len()
    }
}
