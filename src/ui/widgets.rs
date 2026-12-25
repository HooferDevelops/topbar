use super::*;
use crate::gfx::T;

impl Ui {
    /// Static card background.
    pub fn card(&self, r: Rect) {
        self.fill(r, 12.0, self.theme.card);
    }
    /// Card that reacts to hover and clicks.
    pub fn card_button(&mut self, id: impl Hash, r: Rect) -> Response {
        let q = self.interact(id, r);
        let c = self.theme.card.mix(self.theme.card_hover, q.hover_t).fade(1.0 - 0.25 * q.press_t);
        self.fill(r, 12.0, c);
        q
    }
    /// Glyph button with a round hover background. `size` is the glyph em size.
    pub fn icon_button(&mut self, id: impl Hash, r: Rect, glyph: &str, size: f32, c: Color) -> Response {
        let q = self.interact(id, r);
        self.fill(r, r.h * 0.5, white(0.10 * q.hover_t));
        self.icon(r, glyph, size * (1.0 - 0.10 * q.press_t), c.mix(white(c.a.max(0.95)), q.hover_t * 0.6));
        q
    }
    /// Text button. `primary` fills with the accent.
    pub fn button(&mut self, id: impl Hash, r: Rect, label: &str, primary: bool) -> bool {
        let q = self.interact(id, r);
        let th = self.theme;
        let (bg, fg) = if primary { (th.strong.mix(white(1.0), 0.12 * q.hover_t), th.on_strong) } else { (th.card.mix(th.card_hover, q.hover_t), th.text) };
        self.fill(r, (r.h * 0.5).min(12.0), bg.fade(1.0 - 0.2 * q.press_t));
        self.text(r, label, T::new(13.0).semibold().color(fg).center());
        q.clicked
    }
    pub fn toggle(&mut self, id: impl Hash, r: Rect, on: &mut bool) -> bool {
        let r = r.right_center(38.0, 22.0);
        let q = self.interact(&id, r);
        if q.clicked {
            *on = !*on;
        }
        let t = self.spring((id, "on"), *on as u8 as f32, Spring::SNAPPY);
        let th = self.theme;
        self.fill(r, 11.0, th.track.mix(th.strong, t.clamp(0.0, 1.0)));
        let k = 8.0 + q.press_t;
        self.circle(lerp(r.x + 11.0, r.right() - 11.0, t), r.cy(), k, white(0.96));
        q.clicked
    }
    /// Horizontal slider over 0..1. Returns true while the user changes it.
    pub fn slider(&mut self, id: impl Hash, r: Rect, v: &mut f32) -> bool {
        let q = self.interact(&id, r);
        let mut changed = false;
        if q.held
            && let Some((x, _)) = self.input.mouse
        {
            let n = ((x - r.x) / r.w).clamp(0.0, 1.0);
            changed = n != *v;
            *v = n;
        } else if q.hovered && self.input.wheel != 0.0 {
            let n = (*v + std::mem::take(&mut self.input.wheel) * 0.02).clamp(0.0, 1.0);
            changed = n != *v;
            *v = n;
        }
        let h = 6.0 + 2.0 * q.hover_t.max(q.press_t);
        let bar = r.left_center(r.w, h);
        let shown = self.spring((id, "v"), *v, Spring { response: 0.12, damping: 1.0 });
        self.fill(bar, h * 0.5, self.theme.track);
        self.fill(Rect { w: (r.w * shown).max(h), ..bar }, h * 0.5, white(0.92));
        changed
    }
    /// Thin progress bar.
    pub fn progress(&self, r: Rect, v: f32, c: Color) {
        self.fill(r, r.h * 0.5, self.theme.track);
        self.fill(Rect { w: (r.w * v.clamp(0.0, 1.0)).max(r.h), ..r }, r.h * 0.5, c);
    }
    /// Segmented control; returns true when the selection changes.
    pub fn segmented(&mut self, id: impl Hash, r: Rect, items: &[&str], sel: &mut usize) -> bool {
        let id = self.id(id);
        self.fill(r, r.h * 0.5, self.theme.card);
        let cells = r.inset(3.0).cols(items.len(), 2.0);
        let x = self.spring((id, "x"), cells[(*sel).min(items.len() - 1)].x, Spring::SNAPPY);
        let c0 = cells[0];
        self.fill(Rect { x, ..c0 }, c0.h * 0.5, white(0.16));
        let mut changed = false;
        for (i, c) in cells.iter().enumerate() {
            let q = self.interact((id, i), *c);
            if q.clicked && *sel != i {
                *sel = i;
                changed = true;
            }
            let t = self.toggle_t((id, i, "sel"), *sel == i);
            self.text(*c, items[i], T::new(12.5).semibold().color(white(0.55 + 0.4 * t.max(q.hover_t * 0.5))).center());
        }
        changed
    }
    /// Digits that roll/blur when the text changes, one glyph at a time. Returns the width.
    pub fn rolling_text(&mut self, id: impl Hash, r: Rect, s: &str, t: T) -> f32 {
        let id = self.id(id);
        let t = t.tabular();
        let total = self.text_w(s, t);
        let mut x = r.x + (r.w - total) * t.align.factor();
        let st = T { align: crate::gfx::text::Align::Start, clip: true, ..t };
        for (i, ch) in s.chars().enumerate() {
            let g = ch.to_string();
            let w = self.measure(&g, st, f32::MAX).0;
            let p = self.spring_from((id, i, ch), 0.0, 1.0, Spring { response: 0.30 + i as f32 * 0.05, damping: 0.9 });
            let cell = rect(x, r.y, w + 4.0, r.h);
            if p > 0.995 {
                self.text(cell, &g, st);
            } else {
                let k = p.clamp(0.0, 1.0);
                self.layer(Layer { opacity: k, blur: (1.0 - k) * 4.0, offset: (0.0, (1.0 - p) * 8.0), ..Default::default() }, |ui| {
                    ui.text(cell, &g, st);
                });
            }
            x += w;
        }
        total
    }
}
