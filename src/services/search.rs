//! Launcher index: installed apps, files, settings pages, calculator and actions.
use crate::bus::Chan;
use crate::gfx::Image;

#[derive(Clone, Debug, Default)]
pub struct Search {
    /// Every installed app, sorted by name.
    pub apps: Vec<Entry>,
    /// Query these results belong to.
    pub query: String,
    pub results: Vec<Entry>,
    /// Voice input is listening.
    pub listening: bool,
    /// Text recognised by voice input, to be moved into the query box.
    pub heard: Option<String>,
}
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub title: String,
    pub sub: String,
    pub icon: Option<Image>,
    /// Fluent glyph when there is no icon.
    pub glyph: &'static str,
    pub kind: Kind,
    /// App id, path, URL, settings URI or value to copy, depending on `kind`.
    pub target: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    App,
    File,
    Folder,
    Setting,
    /// `title` is the answer, `sub` the expression.
    Calc,
    Web,
    Action,
}

#[derive(Clone, Debug)]
pub enum SearchCmd {
    Query(String),
    Run(Entry),
    RunAsAdmin(Entry),
    Reveal(Entry),
    Listen(bool),
    Power(Power),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    SignOut,
}

pub static CMD: Chan<SearchCmd> = Chan::new();

pub fn start() {}

/// Synchronous results (calculator, apps, web) so the launcher answers in the same frame.
pub fn instant(_s: &crate::state::State, _query: &str) -> Vec<Entry> {
    vec![]
}

pub fn demo() -> Search {
    Search {
        apps: super::apps::demo().items.into_iter().map(|a| Entry { title: a.name, icon: a.icon, kind: Kind::App, target: a.id, ..Default::default() }).collect(),
        ..Default::default()
    }
}
