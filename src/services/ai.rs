//! Usage limits of AI coding tools, read from local files only.
#[derive(Clone, Debug, Default)]
pub struct Ai {
    pub tools: Vec<Tool>,
}
#[derive(Clone, Debug, Default)]
pub struct Tool {
    pub id: ToolId,
    /// Current 5-hour window, 0..1.
    pub session: f32,
    pub session_resets: Option<chrono::DateTime<chrono::Local>>,
    pub week: Option<f32>,
    pub week_resets: Option<chrono::DateTime<chrono::Local>>,
    pub tokens_today: u64,
    /// The figure is estimated rather than reported by the tool.
    pub estimated: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ToolId {
    #[default]
    Claude,
    Codex,
}

pub fn start() {}

pub fn demo() -> Ai {
    use chrono::TimeZone;
    let t = |h, m| chrono::Local.with_ymd_and_hms(2026, 12, 1, h, m, 0).single();
    Ai {
        tools: vec![
            Tool { id: ToolId::Claude, session: 0.58, session_resets: t(14, 30), week: Some(0.34), week_resets: None, tokens_today: 4_820_000, estimated: false },
            Tool { id: ToolId::Codex, session: 0.61, session_resets: t(15, 10), week: Some(0.22), week_resets: None, tokens_today: 1_310_000, estimated: false },
        ],
    }
}

/// `topbar --claude-status`: Claude Code can run this as its status line; it receives the session
/// JSON on stdin, from which the exact limits are saved for the running bar.
pub fn statusline() -> anyhow::Result<()> {
    Ok(())
}
