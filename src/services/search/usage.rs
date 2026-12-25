//! How often and how recently things were launched. Kept in launches.json.
use crate::{bus, config};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// Launches fade by half in two weeks.
const HALF_LIFE: f64 = 14.0 * 86400.0;
const FILE: &str = "launches.json";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Use {
    /// Faded launch count at `at`.
    pub n: f64,
    /// Unix seconds.
    pub at: i64,
}
pub type Usage = HashMap<String, Use>;

static CUR: Mutex<Option<Usage>> = Mutex::new(None);

impl Use {
    pub fn value(&self, now: i64) -> f64 {
        self.n * 0.5f64.powf((now - self.at).max(0) as f64 / HALF_LIFE)
    }
    /// Points added to a match score.
    pub fn boost(&self, now: i64) -> f32 {
        ((1.0 + self.value(now)).log2() as f32 * 45.0).min(170.0)
    }
}

fn with<R>(f: impl FnOnce(&mut Usage) -> R) -> R {
    let mut g = CUR.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| config::load_json(FILE)))
}
pub fn snapshot() -> Usage {
    with(|u| u.clone())
}
pub fn record(target: &str) {
    let now = chrono::Local::now().timestamp();
    let all = with(|u| {
        let e = u.entry(target.to_string()).or_default();
        *e = Use { n: e.value(now) + 1.0, at: now };
        u.retain(|_, e| e.value(now) > 0.02);
        u.clone()
    });
    config::save_json(FILE, &all);
    bus::post(move |s| s.search.usage = all);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades() {
        let u = Use { n: 8.0, at: 0 };
        assert!((u.value(14 * 86400) - 4.0).abs() < 1e-9);
        assert!(u.boost(0) > u.boost(30 * 86400));
        assert!(Use { n: 1e9, at: 0 }.boost(0) <= 170.0);
    }
}
