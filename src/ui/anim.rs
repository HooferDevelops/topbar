/// Spring described like SwiftUI: response (s) and damping fraction (1 = no overshoot).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub response: f32,
    pub damping: f32,
}

impl Spring {
    pub const QUICK: Spring = Spring { response: 0.16, damping: 1.0 };
    pub const SNAPPY: Spring = Spring { response: 0.28, damping: 0.86 };
    pub const SMOOTH: Spring = Spring { response: 0.40, damping: 1.0 };
    pub const BOUNCY: Spring = Spring { response: 0.38, damping: 0.72 };
    /// Island morphs.
    pub const MORPH: Spring = Spring { response: 0.34, damping: 0.80 };
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Anim {
    pub v: f32,
    pub vel: f32,
    pub target: f32,
}

impl Anim {
    pub fn at(v: f32) -> Anim {
        Anim { v, vel: 0.0, target: v }
    }
    pub fn jump(&mut self, v: f32) {
        *self = Anim::at(v);
    }
    pub fn settled(&self) -> bool {
        self.v == self.target && self.vel == 0.0
    }
    /// Advances and returns the value.
    pub fn step(&mut self, target: f32, s: Spring, dt: f32) -> f32 {
        self.target = target;
        if self.settled() {
            return self.v;
        }
        let w = std::f32::consts::TAU / s.response.max(0.01);
        let (k, c) = (w * w, 2.0 * s.damping * w);
        let mut left = dt.min(0.1);
        while left > 0.0 {
            let h = left.min(1.0 / 480.0);
            self.vel += (k * (target - self.v) - c * self.vel) * h;
            self.v += self.vel * h;
            left -= h;
        }
        // Large values cannot get closer than an f32 can tell apart.
        let eps = (0.001 * target.abs().clamp(1.0, 20.0)).max(target.abs() * 8.0 * f32::EPSILON);
        if (self.v - target).abs() < eps && self.vel.abs() < eps * 20.0 {
            self.v = target;
            self.vel = 0.0;
        }
        self.v
    }
}

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
