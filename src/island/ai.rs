use super::View;
use crate::bar::ai::{mark, percent, rings, robot, used};
use crate::gfx::{Layer, T, icons};
use crate::services::ai::{AiCmd, CMD, Connection, Desktop, Tool, ToolId, WINDOW_MIN, short};
use crate::state::State;
use crate::ui::*;
use chrono::{DateTime, Local};

#[derive(Default)]
pub struct AiView;

const HEAD: f32 = 32.0;
const GAUGE: f32 = 92.0;
const GAP: f32 = 24.0;
const ROW: f32 = 29.0;
const TEXT: T = T::new(14.0).semibold();
const DETAIL: T = T::new(13.0).medium().dim().right();

fn height(t: &Tool) -> f32 {
    HEAD + 12.0 + if t.main().is_some() { GAUGE } else { ROW * 2.0 }
}

impl View for AiView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let tools = s.ai.shown(&s.cfg.ai, s.now);
        let h: f32 = tools.iter().map(|t| height(t) + GAP).sum();
        (456.0, super::PAD * 2.0 + 42.0 + if tools.is_empty() { 110.0 } else { h - GAP })
    }
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        if s.cfg.ai.claude { check_connection() } else { CMD.send(AiCmd::Refresh) }
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        let h = super::header(ui, &mut r, "AI limits");
        if s.demo {
            badge(ui, h, "Sample data");
        }
        let tools = s.ai.shown(&s.cfg.ai, s.now);
        if tools.is_empty() {
            ui.layer(Layer { opacity: 0.35, ..Default::default() }, |ui| robot(ui, r.center(40.0, 40.0)));
        }
        for t in tools {
            let c = r.cut_top(height(&t));
            r.cut_top(GAP);
            ui.scope(t.id, |ui| provider(ui, c, &t, s));
        }
    }
}

pub(super) fn check_connection() {
    CMD.send(AiCmd::StatusLine(None));
}

pub(super) fn desktop_status(ui: &mut Ui, mut r: Rect, s: &State) {
    let (status, action) = match s.ai.desktop {
        Desktop::Off | Desktop::Checking => ("Checking…", None),
        Desktop::SigningIn => ("Signing in…", None),
        Desktop::SignIn => ("", Some(("Sign in", AiCmd::DesktopLogin))),
        Desktop::WrongAccount => ("Other account", Some(("Sign in", AiCmd::DesktopLogin))),
        Desktop::Missing => ("Update Claude", Some(("Retry", AiCmd::DesktopRetry))),
        Desktop::Failed => ("Unavailable", Some(("Retry", AiCmd::DesktopRetry))),
        Desktop::Updated(at) => {
            ui.rolling_text("synced", r, &format!("Synced {}", s.clock(at, true)), DETAIL);
            return;
        }
    };
    if let Some((label, command)) = action {
        if ui.button("desktop", r.cut_right(84.0).right_center(76.0, 28.0), label, false) {
            CMD.send(command);
        }
    }
    ui.text(r, status, DETAIL);
}

pub(super) fn connection_button(ui: &mut Ui, r: Rect, connection: Connection, settings: bool) {
    let (label, action) = match connection {
        Connection::Available => ("Connect", "Use Topbar as Claude status line"),
        Connection::Custom(_) => ("Connect", "Replace existing Claude status line"),
        Connection::Managed { restore, .. } if settings => ("Disconnect", if restore { "Restore previous Claude status line" } else { "Remove Topbar status line" }),
        Connection::Failed => ("Retry", ""),
        _ if settings => {
            let status = match connection {
                Connection::Unknown => "Checking…",
                Connection::Missing => "Not installed",
                _ => "Connected",
            };
            ui.text(r, status, DETAIL);
            return;
        }
        _ => ("Connect", ""),
    };
    let b = r.right_center(104.0, 28.0);
    if ui.button("connect", b, label, false) {
        if connection == Connection::Failed {
            check_connection();
            return;
        }
        let mut items = vec![];
        if !settings {
            items.push(Item::new(icons::REFRESH, "Sync Claude Desktop", |_, _| crate::config::update(|c| c.ai.claude_desktop = true)));
        }
        if !action.is_empty() {
            items.push(Item::new(icons::LINK, action, move |_, _| CMD.send(AiCmd::StatusLine(Some(connection)))));
        }
        items.push(Item::new(icons::CLOSE, "Cancel", |_, _| {}));
        ui.cmd(Cmd::Popover(b, Menu::new(items)));
    }
}

fn badge(ui: &mut Ui, r: Rect, label: &str) {
    let style = T::new(12.0).semibold().color(ui.theme.dim.mix(ui.theme.text, 0.48));
    let b = r.left_center(ui.text_w(label, style) + 16.0, 22.0);
    ui.fill(b, 8.0, ui.theme.card_hover);
    ui.text(b, label, style.center());
}

fn provider(ui: &mut Ui, mut r: Rect, t: &Tool, s: &State) {
    let mut head = r.cut_top(HEAD);
    mark(ui, t.id, head.cut_left(42.0).left_center(HEAD, HEAD));
    let name = match t.id {
        ToolId::Claude => "Claude",
        ToolId::Codex => "Codex",
    };
    head.cut_left(ui.text(head, name, T::new(16.0).semibold()) + 10.0);
    if let Some(tag) = t.tag {
        badge(ui, head, tag);
    }
    if t.id == ToolId::Claude && s.cfg.ai.claude_desktop {
        desktop_status(ui, head, s);
    } else if t.id == ToolId::Claude && t.week.is_none() && (!t.has_session || t.estimated) {
        connection_button(ui, head, s.ai.connection, false);
    } else if t.main().is_none() {
        ui.text(head, "Limits unavailable", DETAIL);
    }
    r.cut_top(12.0);
    let Some(v) = t.main() else {
        tokens(ui, r, t, s);
        return;
    };
    let face = r.cut_left(GAUGE + 8.0).center(GAUGE, GAUGE);
    let legend_colors = rings(ui, face, t, v, s.now);
    let left = 100 - used(v);
    let n = percent(left, t.main_estimated());
    let size = if n.len() > 3 { 15.0 } else { 17.0 };
    ui.rolling_text("center", face.offset(0.0, -7.0), &n, T::new(size).bold().center());
    ui.text(face.offset(0.0, 10.0), "LEFT", T::new(9.5).semibold().dim().center());

    r.cut_left(20.0);
    let rows = if t.week.is_some() && t.has_session { 3.0 } else { 2.0 };
    let mut rows = r.center(r.w, ROW * rows);
    if let Some(week) = t.week {
        let label = if t.monthly { "Monthly" } else { "Weekly" };
        let row = legend(ui, rows.cut_top(ROW), legend_colors.outer, label, &percent(used(week), false), TEXT);
        if let Some(at) = t.week_resets {
            ui.rolling_text("reset", row, &reset_date(s, at), DETAIL);
        }
    }
    if t.has_session {
        let label = if t.id == ToolId::Codex && t.session_minutes.unwrap_or(WINDOW_MIN) == WINDOW_MIN { "5-hour" } else { "Session" };
        let row = legend(ui, rows.cut_top(ROW), legend_colors.inner, label, &percent(used(t.session), t.estimated), TEXT);
        if let Some(at) = t.session_resets {
            let seconds = (at - s.now).num_seconds();
            if let Some(eta) = exhaustion(t, seconds) {
                ui.rolling_text("session", row, &format!("~{} at this pace", duration(eta)), DETAIL.color(ui.theme.warn));
            } else {
                ui.rolling_text("session", row, &format!("Resets in {}", duration(seconds)), DETAIL);
            }
        }
    }
    if let Some(b) = legend_colors.budget {
        let date = s.now.date_naive() + chrono::Days::new(b.index as u64);
        let day = if b.index == 0 { "today".into() } else { date.format("%a %-d").to_string() };
        let amount = format!("{} {day}", allowance((1.0 - v) * b.share));
        let row = legend(ui, rows.cut_top(ROW), ui.theme.good, "Budget", &amount, TEXT);
        if b.per_day < 1.0 {
            let daily = format!("{} per day", allowance((1.0 - v) * b.per_day));
            ui.rolling_text("daily", row, &daily, DETAIL);
        }
    } else {
        legend(ui, rows.cut_top(ROW), legend_colors.track, "Left", &n, TEXT.dim());
    }
}

fn legend(ui: &mut Ui, mut r: Rect, color: Color, label: &str, value: &str, style: T) -> Rect {
    ui.circle(r.x + 5.0, r.cy(), 4.8, color);
    r.cut_left(18.0);
    ui.text(r.cut_left(68.0), label, style);
    r.cut_left(ui.rolling_text(label, r, value, style) + 8.0);
    r
}

fn tokens(ui: &mut Ui, mut r: Rect, t: &Tool, s: &State) {
    r.cut_left(42.0);
    for (label, n) in [("Session", t.session_tokens), ("Today", t.tokens_today)] {
        let mut row = r.cut_top(ROW);
        ui.text(row.cut_left(80.0), label, TEXT.dim());
        let count = if (1000..1_000_000).contains(&n) { format!("{},{:03}", n / 1000, n % 1000) } else { short(n) };
        ui.rolling_text(label, row, &format!("{count} tokens"), TEXT);
        if label == "Session"
            && let Some(at) = t.session_resets
        {
            let time = s.clock(at, true);
            let w = ui.text_w(&time, DETAIL.tabular());
            ui.rolling_text("end", row.cut_right(w), &time, DETAIL);
            ui.symbol(row.cut_right(20.0), icons::REFRESH, 11.0, 0.6);
        }
    }
}

fn reset_date(s: &State, at: DateTime<Local>) -> String {
    if at.date_naive() == s.now.date_naive() {
        format!("Resets {}", s.clock(at, true))
    } else if (at - s.now).num_days() < 7 {
        format!("Resets {} {}", at.format("%a"), s.clock(at, true))
    } else {
        format!("Resets {}", at.format("%b %-d"))
    }
}

fn duration(seconds: i64) -> String {
    let m = (seconds.max(1) + 59) / 60;
    match (m / 60, m % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

fn allowance(share: f32) -> String {
    let tenths = (share * 1000.0 + 0.0001).floor() as u32;
    if tenths == 0 { "<0.1%".into() } else { format!("{}%", tenths as f32 / 10.0) }
}

/// Project the average rate since the window opened, once there's a useful sample.
fn exhaustion(t: &Tool, remaining: i64) -> Option<i64> {
    let elapsed = t.session_minutes.unwrap_or(WINDOW_MIN) * 60 - remaining;
    if elapsed < 15 * 60 || t.estimated || !(0.05..1.0).contains(&t.session) {
        return None;
    }
    let seconds = (elapsed as f64 * (1.0 - t.session as f64) / t.session as f64).round() as i64;
    (seconds < remaining).then_some(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacing() {
        assert_eq!(allowance(0.42 / 2.21), "19%");
        assert_eq!(allowance(0.0003), "<0.1%");
        assert_eq!(allowance(0.03999), "3.9%");
        let mut t = Tool { session: 0.46, has_session: true, ..Default::default() };
        assert_eq!(exhaustion(&t, 204 * 60).map(duration).as_deref(), Some("1h 53m"));
        assert_eq!(exhaustion(&t, 290 * 60), None);
        assert_eq!(exhaustion(&t, 120 * 60), None);
        t.estimated = true;
        assert_eq!(exhaustion(&t, 204 * 60), None);
    }
}
