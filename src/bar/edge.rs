use crate::config::Edge;
use crate::state::Screen;
use crate::ui::{Rect, rect};

impl Edge {
    /// Switch between screen coordinates and (along the bar, across the bar).
    pub fn axes(self, x: f32, y: f32) -> (f32, f32) {
        if self.vertical() { (y, x) } else { (x, y) }
    }

    pub fn orient(self, r: Rect) -> Rect {
        if self.vertical() { rect(r.y, r.x, r.h, r.w) } else { r }
    }

    pub fn far(self) -> bool {
        matches!(self, Self::Bottom | Self::Right)
    }

    pub fn inward(self, distance: f32) -> (f32, f32) {
        self.axes(0.0, if self.far() { -distance } else { distance })
    }

    pub fn thickness(self) -> f32 {
        if self.vertical() { super::SIDE_W } else { super::H }
    }

    pub fn middle(self, screen: Screen) -> f32 {
        self.axes(screen.w, screen.h).0 * 0.5
    }

    /// Place an upright rectangle at a distance from the selected edge.
    pub fn place(self, screen: Screen, start: f32, inset: f32, length: f32, depth: f32) -> Rect {
        let cross = if self.far() { self.axes(screen.w, screen.h).1 - inset - depth } else { inset };
        self.orient(rect(start, cross, length, depth))
    }

    pub fn island(self, screen: Screen, center: f32, (w, h): (f32, f32)) -> Rect {
        let (length, depth) = self.axes(w, h);
        self.place(screen, center - length * 0.5, super::TOP, length, depth)
    }

    /// A popover grows inward from its anchor. Flip if a control inside a panel is too far in.
    pub fn popover(self, screen: Screen, anchor: Rect, center: f32, w: f32, h: f32) -> Rect {
        let (span, depth) = self.axes(screen.w, screen.h);
        let (len, size) = self.axes(w, h);
        let a = self.orient(anchor);
        let near = if self.far() { depth - a.bottom() } else { a.y };
        let after = (near + a.h).max(super::TOP + self.thickness()) + 8.0;
        let before = near - size - 8.0;
        let limit = depth - size - 8.0;
        let inset = if after <= limit {
            after
        } else if before >= 8.0 {
            before
        } else {
            limit.max(8.0)
        };
        let start = (center - len * 0.5).clamp(8.0, (span - len - 8.0).max(8.0));
        self.place(screen, start, inset, len, size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_are_upright_and_anchored() {
        let s = Screen { w: 1280.0, h: 800.0, ..Default::default() };
        for (edge, x, y) in [(Edge::Top, 440., 10.), (Edge::Bottom, 440., 490.), (Edge::Left, 10., 250.), (Edge::Right, 870., 250.)] {
            assert_eq!(edge.island(s, edge.middle(s), (400., 300.)), rect(x, y, 400., 300.));
        }
    }

    #[test]
    fn menus_stay_on_screen_and_clear_the_bar() {
        let s = Screen { w: 1280.0, h: 800.0, ..Default::default() };
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            let depth = edge.thickness();
            for start in [0.0, edge.middle(s) * 2.0 - 30.0] {
                let anchor = edge.place(s, start, super::super::TOP, 30., depth);
                let menu = edge.popover(s, anchor, start + 15., 180., 220.);
                assert_eq!(menu.intersect(&rect(8., 8., s.w - 16., s.h - 16.)), menu);
                assert!(menu.intersect(&anchor.inset(-8.)).is_empty());
            }
        }
    }
}
