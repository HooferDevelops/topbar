use super::View;
use crate::bar::{cpu, ram, status};
use crate::gfx::{T, icons};
use crate::services::system::{self, DETAIL, HISTORY, Proc, STEP, SysCmd};
use crate::state::State;
use crate::ui::*;
use std::sync::atomic::Ordering;

#[derive(Default)]
pub struct SystemView {
    /// What the list shows. Its order holds still while the pointer or keyboard is on it.
    rows: Vec<Proc>,
    sel: Option<usize>,
    /// Row asking whether to end its process.
    ask: Option<u32>,
    /// Told to end, and when.
    ending: Option<(u32, f64)>,
    mouse: Option<(f32, f32)>,
}

const W: f32 = 440.0;
const GAP: f32 = 8.0;
const HEAD: f32 = 42.0;
const GRAPH: f32 = 100.0;
const DISK: f32 = 50.0;
const ROW: f32 = 32.0;
const ROWS: usize = 7;
const LIST: f32 = ROW * ROWS as f32 + 12.0;

const NAME: T = T::new(13.0).semibold().dim();
const VAL: T = T::new(16.0).semibold().tabular();
const SUB: T = T::new(12.5).medium().dim().tabular();

const AGO: T = T::new(11.0).medium().tabular();

const DISK_ICON: &str = "\u{EDA2}";
const UPTIME: &str = "\u{E823}";
const GPU: Color = hex(0x3FBF8F);

fn disk_rows(s: &State) -> usize {
    s.sys.disks.len().min(8).div_ceil(2)
}
fn content_h(s: &State) -> f32 {
    let n = disk_rows(s) as f32;
    2.0 * (GRAPH + GAP) + n * (DISK + GAP) + LIST
}

/// "2.4 MB/s"
pub fn rate(bytes: f64) -> String {
    let k = bytes / 1000.0;
    match k {
        k if k < 999.5 => format!("{k:.0} KB/s"),
        k if k < 99_950.0 => format!("{:.1} MB/s", k / 1000.0),
        k if k < 999_500.0 => format!("{:.0} MB/s", k / 1000.0),
        k => format!("{:.1} GB/s", k / 1e6),
    }
}
/// "611 / 953 GB"
fn space(used: f32, total: f32) -> String {
    if total >= 1000.0 { format!("{:.1} / {:.1} TB", used / 1024.0, total / 1024.0) } else { format!("{used:.0} / {total:.0} GB") }
}
fn memory(mb: f32) -> String {
    if mb >= 1000.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}
/// "3d 4h", "2h 5m", "7m"
fn span(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h"),
    }
}
/// Percentage that stays readable for idle processes.
fn share(v: f32) -> String {
    let p = v * 100.0;
    if p < 9.95 { format!("{p:.1}%") } else { format!("{p:.0}%") }
}

struct Line<'a> {
    vals: &'a [f32],
    color: Color,
    area: bool,
}

/// Graphs along the bottom of card `r`. Returns the sample under the pointer, counted from the
/// newest.
fn graph(ui: &mut Ui, r: Rect, lines: &[Line], tick: u32) -> Option<usize> {
    let mut g = r;
    g.cut_top(40.0);
    let g = rect(r.x, g.y, r.w, g.h - 6.0);
    let step = r.w / (HISTORY - 2) as f32;
    let n = lines[0].vals.len();
    let back = ui.input.mouse.filter(|m| ui.enabled() && r.contains(m.0, m.1)).map(|m| ((r.right() - m.0) / step).round() as usize).filter(|b| *b < n);
    let on = ui.toggle_t("scrub", back.is_some());
    ui.clip(r, 12.0, |ui| {
        for k in [0.0, 0.5] {
            ui.fill(rect(r.x, g.y + g.h * k, r.w, 1.0), 0.0, white(0.035));
        }
        for (i, l) in lines.iter().enumerate() {
            let p = cpu::trace(ui, ("trace", i), g, l.vals, step, tick);
            let fine = cpu::smooth(&p);
            if l.area {
                ui.area(&fine, r.bottom(), l.color.alpha(0.30));
            }
            ui.polyline(&fine, 1.6, l.color);
            if let Some(b) = back {
                let (x, y) = p[n - 1 - b];
                if i == 0 {
                    ui.fill(rect(x - 0.5, r.y + 36.0, 1.0, r.h), 0.0, white(0.22 * on));
                    let t = ago(b);
                    let w = ui.text_w(&t, AGO) + 8.0;
                    let left = x + w + 2.0 > r.right();
                    let c = rect(if left { x - w - 2.0 } else { x + 2.0 }, r.y + 35.0, w, 15.0);
                    ui.fill(c, 5.0, hex(0x140C0A).alpha(0.7 * on));
                    ui.text(c, &t, AGO.color(white(0.75 * on)).center());
                }
                ui.circle(x, y, 4.5, black(0.55 * on));
                ui.circle(x, y, 3.0, l.color.fade(on));
            }
        }
    });
    back
}

/// How long ago a sample was taken.
fn ago(back: usize) -> String {
    let s = (back as f32 * STEP) as u32;
    if s == 0 {
        "now".into()
    } else if s < 60 {
        format!("-{s}s")
    } else {
        format!("-{}:{:02}", s / 60, s % 60)
    }
}

struct Card<'a> {
    id: &'a str,
    name: &'a str,
    icon: fn(&mut Ui, Rect),
    vals: &'a [f32],
    tick: u32,
    extra: String,
}

/// Card with one percentage over time.
fn percent_card(ui: &mut Ui, r: Rect, c: Card) {
    ui.scope(c.id, |ui| {
        ui.card(r);
        let color = ui.theme.accent;
        let back = graph(ui, r, &[Line { vals: c.vals, color, area: true }], c.tick);
        let mut h = rect(r.x + 12.0, r.y + 8.0, r.w - 24.0, 24.0);
        (c.icon)(ui, h.cut_left(16.0).center(16.0, 16.0));
        h.cut_left(8.0);
        ui.text(h, c.name, NAME);
        let shown = |v: f32| format!("{:.0}%", v * 100.0);
        let v = c.vals.len().checked_sub(1 + back.unwrap_or(0)).map(|i| shown(c.vals[i])).unwrap_or_default();
        let w = ui.text_w(&v, VAL);
        if back.is_some() {
            ui.text(h, &v, VAL.right());
        } else {
            ui.rolling_text("value", h, &v, VAL.right());
        }
        h.cut_right(w + 7.0);
        // The amount belongs to the current sample.
        let faded = ui.theme.dim.fade(1.0 - ui.toggle_t("scrubbing", back.is_some()));
        ui.rolling_text("extra", h, &c.extra, SUB.color(faded).right());
    });
}

fn gpu_icon(ui: &mut Ui, r: Rect) {
    ui.fill(rect(r.x + 1.0, r.y + 3.0, 14.0, 9.0), 2.0, GPU);
    ui.fill(rect(r.x + 1.0, r.y + 2.0, 1.6, 13.0), 0.6, GPU.mix(white(1.0), 0.35));
    ui.fill(rect(r.x + 5.0, r.y + 12.0, 7.0, 1.8), 0.4, GPU.mix(white(1.0), 0.35));
    for x in [6.2, 11.2] {
        ui.circle(r.x + x, r.y + 7.5, 2.4, hex(0x0F4632));
        ui.circle(r.x + x, r.y + 7.5, 0.9, hex(0x9BE8CB));
    }
}

fn network_card(ui: &mut Ui, r: Rect, s: &State) {
    ui.scope("net", |ui| {
        ui.card(r);
        let q = &s.sys;
        let peak = q.net_hist.iter().chain(&q.net_up_hist).fold(100_000.0, |a: f64, b| a.max(*b)) as f32;
        let peak = ui.spring("peak", peak.ln(), Spring::SMOOTH).exp() * 1.08;
        let norm = |h: &std::collections::VecDeque<f64>| h.iter().map(|v| *v as f32 / peak).collect::<Vec<_>>();
        let (down, up) = (norm(&q.net_hist), norm(&q.net_up_hist));
        let (cd, cu) = (ui.theme.accent, white(0.62));
        let n = down.len();
        let mut back = None;
        if n > 0 && up.len() == n {
            back = graph(ui, r, &[Line { vals: &down, color: cd, area: true }, Line { vals: &up, color: cu, area: false }], q.detail_tick);
        }
        let mut h = rect(r.x + 12.0, r.y + 8.0, r.w - 24.0, 24.0);
        let (d, u) = back.map_or((q.net_down, q.net_up), |b| (q.net_hist[n - 1 - b], q.net_up_hist[n - 1 - b]));
        const V: T = T::new(13.0).semibold().tabular();
        for (id, c, v, glyph) in [("up", cu, u, "\u{E74A}"), ("down", cd, d, "\u{E74B}")] {
            let t = rate(v);
            let c2 = h.cut_right(ui.text_w(&t, V));
            if back.is_some() {
                ui.text(c2, &t, V);
            } else {
                ui.rolling_text(id, c2, &t, V);
            }
            let i = h.cut_right(16.0);
            ui.icon(i.offset(-1.0, 0.0), glyph, 10.0, c);
            h.cut_right(7.0);
        }
        let i = h.cut_left(16.0).center(16.0, 16.0);
        ui.icon(i, icons::GLOBE, 14.0, hex(0x5AB0FF));
        h.cut_left(8.0);
        if h.w > 60.0 {
            ui.text(h, "Network", NAME);
        }
    });
}

impl SystemView {
    fn end(&mut self, ui: &Ui, s: &mut State, pid: u32) {
        self.ask = None;
        self.ending = Some((pid, ui.time));
        if s.demo {
            s.sys.top.retain(|p| p.pid != pid);
        } else {
            system::CMD.send(SysCmd::End(pid));
        }
    }

    /// Takes over new figures, and the new order unless the user is on the list.
    fn refresh(&mut self, s: &State, hold: bool) {
        let top = &s.sys.top;
        if hold && !self.rows.is_empty() {
            for r in &mut self.rows {
                match top.iter().find(|p| p.pid == r.pid) {
                    Some(p) => *r = p.clone(),
                    None => r.cpu = 0.0,
                }
            }
            let gone = self.ending.map(|e| e.0);
            self.rows.retain(|r| Some(r.pid) != gone || top.iter().any(|p| p.pid == r.pid));
            let more: Vec<Proc> = top.iter().filter(|p| self.rows.iter().all(|r| r.pid != p.pid)).take(ROWS - self.rows.len().min(ROWS)).cloned().collect();
            self.rows.extend(more);
        } else {
            self.rows = top.iter().take(ROWS).cloned().collect();
        }
    }

    fn list(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        ui.card(r);
        let inner = r.inset(6.0);
        let over = ui.enabled() && ui.input.mouse.is_some_and(|m| r.contains(m.0, m.1));
        if ui.input.mouse != self.mouse {
            self.mouse = ui.input.mouse;
            self.sel = None;
        }
        self.refresh(s, over || self.sel.is_some() || self.ask.is_some());
        if self.ending.is_some_and(|e| ui.time - e.1 > 4.0) {
            self.ending = None;
        }
        self.keys(ui, s);

        let th = ui.theme;
        let mut end = None;
        for (i, p) in self.rows.iter().enumerate() {
            let y = ui.spring_from(("y", p.pid), i as f32 * ROW, i as f32 * ROW, Spring::SNAPPY);
            let fresh = ui.spring_from(("in", p.pid), 0.0, 1.0, Spring { response: 0.35, damping: 1.0 }).clamp(0.0, 1.0);
            let row = rect(inner.x, inner.y + y, inner.w, ROW);
            // Rows changing places pass through each other quietly.
            let still = 1.0 - 0.8 * ((y - i as f32 * ROW).abs() / ROW).min(1.0);
            let ending = self.ending.is_some_and(|e| e.0 == p.pid);
            let asking = self.ask == Some(p.pid);
            let hot = over && ui.input.mouse.is_some_and(|m| row.contains(m.0, m.1));
            let on = ui.toggle_t(("on", p.pid), hot || self.sel == Some(i));
            let ask = ui.spring(("ask", p.pid), asking as u8 as f32, Spring::SNAPPY).clamp(0.0, 1.0);
            let dim = 1.0 - 0.6 * ui.toggle_t(("ending", p.pid), ending);
            ui.layer(crate::gfx::Layer { opacity: fresh * dim * still, ..Default::default() }, |ui| {
                ui.fill(row, 10.0, white(0.07 * on * (1.0 - ask)));
                ui.fill(row, 10.0, th.bad.alpha(0.20 * ask));
                let mut q = row.inset_xy(8.0, 0.0);
                let i = q.cut_left(18.0).center(18.0, 18.0);
                match &p.icon {
                    Some(img) => ui.image_fit(img, i, 1.0),
                    None => {
                        ui.fill(i, 5.0, th.track);
                        ui.icon(i, icons::APPS, 9.0, th.dim);
                    }
                }
                q.cut_left(10.0);
                let full = q;
                // Room for the button that ends the process.
                let b = p.can_end && !ending;
                let open = if b { on.max(ask) } else { 0.0 };
                q.cut_right(28.0 * open);
                let figures = (1.0 - ask * 1.6).clamp(0.0, 1.0);
                ui.text(q.cut_right(46.0), &share(p.cpu), SUB.color(th.text.fade(figures)).semibold().right());
                ui.text(q.cut_right(64.0), &memory(p.mem_mb), SUB.color(th.dim.fade(figures)).right());
                q.cut_right(8.0);
                let count = if p.count > 1 { p.count.to_string() } else { String::new() };
                let cw = ui.text_w(&count, SUB);
                let nw = ui.text(Rect { w: q.w - cw - 8.0, ..q }, &p.name, T::new(13.5).medium());
                ui.text(Rect { x: q.x + nw + 7.0, w: cw + 1.0, ..q }, &count, SUB.color(th.faint.fade(figures)));
                if b && open > 0.02 && !asking {
                    let c = full.right_center(24.0, 24.0).offset(4.0 + (1.0 - open) * 8.0, 0.0);
                    ui.layer(crate::gfx::Layer { opacity: open * (1.0 - ask), ..Default::default() }, |ui| {
                        if ui.icon_button(("close", p.pid), c, icons::CLOSE, 10.0, white(0.6)).clicked {
                            self.ask = Some(p.pid);
                        }
                    });
                }
                if ask > 0.02 {
                    ui.layer(crate::gfx::Layer { opacity: ask, offset: ((1.0 - ask) * 14.0, 0.0), ..Default::default() }, |ui| {
                        let mut a = full;
                        let x = a.cut_right(24.0).center(24.0, 24.0).offset(4.0, 0.0);
                        let e = a.cut_right(54.0).left_center(50.0, 24.0);
                        let q = ui.interact(("end", p.pid), e);
                        ui.fill(e, 12.0, th.bad.mix(white(1.0), 0.15 * q.hover_t).fade(1.0 - 0.2 * q.press_t));
                        ui.text(e, "End", T::new(12.5).semibold().color(hex(0x2A0808)).center());
                        if q.clicked && asking {
                            end = Some(p.pid);
                        }
                        if ui.icon_button(("keep", p.pid), x, icons::CLOSE, 10.0, white(0.7)).clicked && asking {
                            self.ask = None;
                        }
                    });
                }
            });
        }
        if self.ask.is_some() && ui.input.pressed[0] && !over {
            self.ask = None;
        }
        if let Some(pid) = end {
            self.end(ui, s, pid);
        }
    }

    fn keys(&mut self, ui: &mut Ui, s: &mut State) {
        let n = self.rows.len();
        if n == 0 {
            return;
        }
        if let Some(pid) = self.ask {
            if ui.key(vk::ENTER) {
                self.end(ui, s, pid);
            } else if ui.key(vk::ESC) {
                self.ask = None;
                ui.repaint();
            }
            return;
        }
        for (k, d) in [(vk::DOWN, 1), (vk::UP, n - 1)] {
            if ui.key(k) {
                self.sel = Some(self.sel.map_or(if d == 1 { 0 } else { n - 1 }, |i| (i + d) % n));
                ui.repaint();
            }
        }
        if let Some(p) = self.sel.and_then(|i| self.rows.get(i))
            && p.can_end
            && ui.key(vk::DELETE)
        {
            self.ask = Some(p.pid);
            ui.repaint();
        }
    }
}

fn disk_card(ui: &mut Ui, r: Rect, s: &State, i: usize) {
    let d = &s.sys.disks[i];
    let v = d.used_gb / d.total_gb.max(1.0);
    let q = ui.card_button(("disk", i), r);
    if q.clicked && !s.demo {
        crate::platform::shell::open(&format!("{}\\", d.name));
    }
    let mut c = r.inset_xy(12.0, 0.0);
    let mut line = rect(c.x, r.y + 8.0, c.w, 20.0);
    let g = line.cut_left(16.0);
    ui.icon(g, DISK_ICON, 14.0, white(0.6));
    line.cut_left(8.0);
    ui.text(line, d.name.trim_end_matches(':'), NAME);
    ui.text(line, &space(d.used_gb, d.total_gb), SUB.right());
    let th = ui.theme;
    let col = if v >= 0.95 {
        th.bad
    } else if v >= 0.9 {
        th.warn
    } else {
        th.accent
    };
    let shown = ui.spring_from(("disk-level", i), 0.0, v, Spring::SMOOTH);
    ui.progress(c.cut_bottom(17.0).left_center(c.w, 5.0).offset(0.0, -1.0), shown, col);
}

impl View for SystemView {
    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        (W, super::PAD * 2.0 + HEAD + content_h(s))
    }
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        *self = SystemView::default();
        if !s.demo {
            // Rates from an earlier visit do not connect to new ones.
            s.sys.gpu_hist.clear();
            s.sys.net_hist.clear();
            s.sys.net_up_hist.clear();
            (s.sys.net_down, s.sys.net_up) = (0.0, 0.0);
            DETAIL.store(true, Ordering::Release);
            system::CMD.send(SysCmd::Wake);
        }
    }
    fn close(&mut self, s: &mut State) {
        self.ask = None;
        if !s.demo {
            DETAIL.store(false, Ordering::Release);
            system::CMD.send(SysCmd::Wake);
        }
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut r = r.inset(super::PAD);
        let mut h = super::header(ui, &mut r, "System");
        let up = span(s.sys.uptime_s);
        let w = ui.text_w(&up, SUB);
        ui.text(h.cut_right(w), &up, SUB);
        ui.icon(h.cut_right(22.0), UPTIME, 13.0, white(0.45));
        if let Some(b) = s.sys.battery.clone() {
            h.cut_right(12.0);
            status::battery(ui, h.cut_right(29.0), &b);
            h.cut_right(6.0);
            let left = b.secs_left.map_or(String::new(), |t| span(t as u64));
            let t = format!("{}%", b.percent);
            let style = SUB.color(ui.theme.text).semibold();
            let w = ui.text_w(&t, style);
            ui.text(h.cut_right(w), &t, style);
            h.cut_right(6.0);
            ui.text(h, &left, SUB.right());
        }
        // Parts scrolled out of sight do not see the pointer.
        let mouse = ui.input.mouse;
        ui.input.mouse = mouse.filter(|m| r.contains(m.0, m.1));
        ui.scroll("body", r, content_h(s), |ui, r| {
            let mut r = r;
            let vals = |h: &std::collections::VecDeque<f32>| h.iter().copied().collect::<Vec<_>>();
            let a = r.cut_top(GRAPH).cols(2, GAP);
            r.cut_top(GAP);
            percent_card(ui, a[0], Card { id: "cpu", name: "CPU", icon: cpu::icon, vals: &vals(&s.sys.cpu_hist), tick: s.sys.tick, extra: String::new() });
            let used = format!("{:.1} GB", s.sys.ram_used_gb);
            percent_card(ui, a[1], Card { id: "ram", name: "RAM", icon: ram::icon, vals: &vals(&s.sys.ram_hist), tick: s.sys.tick, extra: used });
            let b = r.cut_top(GRAPH);
            r.cut_top(GAP);
            let c = b.cols(2, GAP);
            // Without a GPU counter the network card takes the whole row.
            let t = ui.spring("gpu", s.sys.gpu.is_some() as u8 as f32, Spring::SNAPPY);
            if t > 0.01 {
                let g = c[0].offset((t - 1.0) * 24.0, 0.0);
                ui.layer(crate::gfx::Layer { opacity: t.clamp(0.0, 1.0), ..Default::default() }, |ui| {
                    percent_card(ui, g, Card { id: "gpu", name: "GPU", icon: gpu_icon, vals: &vals(&s.sys.gpu_hist), tick: s.sys.detail_tick, extra: String::new() });
                });
            }
            network_card(ui, b.lerp(&c[1], t), s);

            let n = s.sys.disks.len().min(8);
            for i in (0..n).step_by(2) {
                let d = r.cut_top(DISK);
                r.cut_top(GAP);
                if i + 1 == n {
                    disk_card(ui, d, s, i);
                } else {
                    let d = d.cols(2, GAP);
                    disk_card(ui, d[0], s, i);
                    disk_card(ui, d[1], s, i + 1);
                }
            }
            self.list(ui, r.cut_top(LIST), s);
        });
        ui.input.mouse = mouse;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!([0.0, 310e3, 999.6e3, 2.4e6, 99.96e6, 1.25e9].map(rate), ["0 KB/s", "310 KB/s", "1.0 MB/s", "2.4 MB/s", "100 MB/s", "1.2 GB/s"]);
        assert_eq!([420, 7500, 93_600, 266_400].map(span), ["7m", "2h 5m", "1d 2h", "3d 2h"]);
        assert_eq!([0.0, 0.0811, 0.0999, 1.0].map(share), ["0.0%", "8.1%", "10%", "100%"]);
        assert_eq!((space(611.0, 953.0), space(1712.0, 1863.0)), ("611 / 953 GB".into(), "1.7 / 1.8 TB".into()));
        assert_eq!((memory(720.4), memory(1840.0)), ("720 MB".into(), "1.8 GB".into()));
    }
}
