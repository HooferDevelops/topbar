//! Window tiling.
use crate::bus::Chan;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default)]
pub struct Layouts {
    /// Active preset; None = off.
    pub active: Option<Preset>,
    /// Saved window arrangements.
    pub saved: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Preset {
    Halves,
    Thirds,
    MainStack,
    Centered,
    Grid,
    Columns,
}

impl Preset {
    pub const ALL: [Preset; 6] = [Preset::Halves, Preset::Thirds, Preset::MainStack, Preset::Centered, Preset::Grid, Preset::Columns];
    pub fn name(self) -> &'static str {
        match self {
            Preset::Halves => "Halves",
            Preset::Thirds => "Thirds",
            Preset::MainStack => "Main",
            Preset::Centered => "Centre",
            Preset::Grid => "Grid",
            Preset::Columns => "Columns",
        }
    }
    /// Cells for `n` windows as fractions of the work area.
    pub fn cells(self, n: usize) -> Vec<crate::ui::Rect> {
        let _ = n;
        vec![]
    }
}

#[derive(Clone, Debug)]
pub enum LayoutCmd {
    Set(Option<Preset>),
    Save(String),
    Restore(String),
    Delete(String),
}

pub static CMD: Chan<LayoutCmd> = Chan::new();

pub fn start() {}

pub fn demo() -> Layouts {
    Layouts { active: None, saved: vec!["Work".into()] }
}
