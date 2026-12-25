use super::{PAD, View};
use crate::gfx::{Layer, T, icons};
use crate::services::apps::{self, AppCmd};
use crate::services::search::{self, Act, CMD, Entry, Kind, Power, SearchCmd};
use crate::state::State;
use crate::ui::*;
use std::cell::Cell;
use std::rc::Rc;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

const W: f32 = 650.0;
/// Space around rows and cells inside the panel; their content starts at `PAD`.
const EDGE: f32 = 10.0;
/// Where the content under the search field starts.
const TOP: f32 = 60.0;
const COLS: usize = 6;
const CELL: f32 = 84.0;
const CARD: f32 = 52.0;
const ROW: f32 = 54.0;
const CALC: f32 = 60.0;
const APP_ROW: f32 = 44.0;
const LETTER: f32 = 32.0;
/// Seconds a restart or shut down stays armed.
const ARMED: f64 = 4.0;

const ORANGE: Color = hex(0xFF9F0A);
const MIC_SOLID: &str = "\u{EC71}";
const RETURN: &str = "\u{E751}";
const ADMIN: &str = "\u{E7EF}";
const APPS_KEY: u16 = 0x5D;
const F10: u16 = 0x79;

const QUERY: T = T::new(19.0).medium();
const LABEL: T = T::new(13.0).semibold().color(white(0.55));
const TITLE: T = T::new(15.0).semibold();

#[derive(Clone, Copy, Debug, Default, PartialEq, Hash)]
enum Mode {
    #[default]
    Home,
    All,
    Results,
}

#[derive(Default)]
pub struct Launcher {
    q: String,
    rows: Vec<Entry>,
    /// Query and number of apps `rows` were made from.
    made: Option<(String, usize)>,
    sel: Option<usize>,
    all: bool,
    mode: Mode,
    prev: Mode,
    /// Seconds since `mode` changed.
    t: f32,
    /// Power action waiting for its second click, and until when.
    armed: Option<(Power, f64)>,
    /// Enter was let go since, so holding it down does not confirm.
    released: bool,
    /// The pointer is on what is armed.
    on_armed: bool,
    /// Something was copied; close at this time.
    copied: Option<f64>,
    /// A context menu is open and has the keyboard.
    menu: Rc<Cell<bool>>,
    /// Power action chosen in a menu.
    chosen: Rc<Cell<Option<Power>>>,
    mouse: Option<(f32, f32)>,
    /// The pointer moved last, so it selects; otherwise the keyboard does.
    pointing: bool,
    /// Bring the selection into view.
    reveal: bool,
    /// Where the selection was drawn, for menus opened from the keyboard.
    sel_rect: Rect,
}

/// A menu that tells the launcher when it is gone.
struct Tracked {
    menu: Box<Menu>,
    open: Rc<Cell<bool>>,
}
impl View for Tracked {
    fn size(&mut self, ui: &mut Ui, s: &State) -> (f32, f32) {
        self.menu.size(ui, s)
    }
    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        self.open.set(ui.enabled());
        // Lies on top of the panel, so it needs a surface of its own.
        let th = ui.theme;
        ui.fill_gradient(r, 16.0, (r.x, r.y), (r.x, r.bottom()), &[(0.0, th.panel_top.mix(white(1.0), 0.05).alpha(1.0)), (1.0, th.panel_bottom.mix(white(1.0), 0.05).alpha(1.0))]);
        ui.stroke(r.inset(0.5), 15.5, 1.0, white(0.09));
        self.menu.ui(ui, r, s);
    }
}
impl Drop for Tracked {
    fn drop(&mut self) {
        self.open.set(false);
    }
}

/// Apps for the home grid: pinned, or the most used while nothing is.
fn home(s: &State) -> (Vec<Entry>, bool) {
    let mut v: Vec<Entry> = s
        .apps
        .items
        .iter()
        .filter(|a| a.pinned)
        .map(|a| {
            let known = search::app(s, &a.id);
            Entry {
                title: a.name.clone(),
                icon: a.icon.clone().or_else(|| known.as_ref().and_then(|k| k.icon.clone())),
                kind: Kind::App,
                path: known.map(|k| k.path).filter(|p| !p.is_empty()).unwrap_or_else(|| a.exe.clone()),
                target: a.id.clone(),
                ..Default::default()
            }
        })
        .collect();
    if v.is_empty() {
        v = s.cfg.launcher.pinned.iter().filter_map(|id| search::app(s, id)).collect();
    }
    if !v.is_empty() {
        return (v, true);
    }
    let now = s.now.timestamp();
    let mut used: Vec<_> = s.search.usage.iter().filter_map(|(id, u)| Some((u.value(now), search::app(s, id)?))).collect();
    used.sort_by(|a, b| b.0.total_cmp(&a.0));
    (used.into_iter().take(COLS * 2).map(|u| u.1).collect(), false)
}

fn letter(name: &str) -> char {
    let c = name.chars().next().map_or('#', search::fold);
    if c.is_alphabetic() { c.to_uppercase().next().unwrap_or(c) } else { '#' }
}

/// Rows of the alphabetical list with their offsets: `Err` is a section letter.
fn sections(list: &[Entry]) -> (Vec<(f32, Result<usize, char>)>, f32) {
    let (mut out, mut y, mut last) = (vec![], 0.0, None);
    for (i, a) in list.iter().enumerate() {
        let l = letter(&a.title);
        if last != Some(l) {
            out.push((y, Err(l)));
            y += LETTER;
            last = Some(l);
        }
        out.push((y, Ok(i)));
        y += APP_ROW;
    }
    (out, y)
}

fn row_h(e: &Entry) -> f32 {
    if e.kind == Kind::Calc { CALC } else { ROW }
}

impl Launcher {
    fn now(&self) -> Mode {
        if !self.q.trim().is_empty() {
            Mode::Results
        } else if self.all {
            Mode::All
        } else {
            Mode::Home
        }
    }

    /// Brings `rows` up to date with the query and with what services found since.
    fn sync(&mut self, s: &State) {
        let q = self.q.trim();
        if q.is_empty() {
            self.made = None;
            return;
        }
        let made = (q.to_string(), s.search.apps.len());
        if self.made.as_ref() != Some(&made) {
            let same = self.made.as_ref().is_some_and(|m| m.0 == made.0);
            let old = self.sel.filter(|_| same).and_then(|i| self.rows.get(i)).cloned();
            self.rows = search::instant(s, q);
            self.sel = old.and_then(|o| self.rows.iter().position(|r| r.key() == o.key())).or(Some(0));
            if !same {
                CMD.send(SearchCmd::Query(made.0.clone()));
                self.reveal = true;
                self.pointing = false;
                self.armed = None;
            }
            self.made = Some(made);
        }
        // Files arrive later: below everything else, so nothing moves.
        if s.search.query == q {
            for e in &s.search.results {
                match self.rows.iter_mut().find(|r| r.key() == e.key()) {
                    Some(r) => r.icon = e.icon.clone().or(r.icon.take()),
                    None => self.rows.push(e.clone()),
                }
            }
        }
        for r in self.rows.iter_mut().filter(|r| r.kind == Kind::App && r.icon.is_none()) {
            r.icon = s.search.apps.iter().find(|a| a.target == r.target).and_then(|a| a.icon.clone());
        }
    }

    fn arm(&mut self, ui: &mut Ui, p: Power) {
        if !p.risky() {
            CMD.send(SearchCmd::Power(p));
            ui.cmd(Cmd::Close);
        } else if self.armed.is_some_and(|a| a.0 == p) {
            self.armed = None;
            CMD.send(SearchCmd::Power(p));
            ui.cmd(Cmd::Close);
        } else {
            self.armed = Some((p, ui.time + ARMED));
            self.released = false;
        }
    }

    fn run(&mut self, ui: &mut Ui, s: &State, e: &Entry, admin: bool) {
        match (e.kind, e.act()) {
            (Kind::Calc, _) => {
                CMD.send(SearchCmd::Copy(e.target.clone()));
                self.copied.get_or_insert(ui.time + 0.45);
            }
            (Kind::Action, Some(Act::Power(p))) => self.arm(ui, p),
            (Kind::Action, Some(Act::Panel(p))) => ui.cmd(Cmd::Open(p)),
            _ => {
                search::launch(s, e, admin && e.can_elevate());
                ui.cmd(Cmd::Close);
            }
        }
    }

    fn context_menu(&mut self, ui: &mut Ui, s: &State, e: &Entry, at: Rect) {
        let mut items = vec![];
        let cmd = |c: SearchCmd| {
            move |ui: &mut Ui, _: &mut State| {
                CMD.send(c.clone());
                ui.cmd(Cmd::Close);
            }
        };
        let copy = |t: &str| {
            let t = t.to_string();
            move |_: &mut Ui, _: &mut State| CMD.send(SearchCmd::Copy(t.clone()))
        };
        if e.kind == Kind::App {
            // The bar may know the app by its file instead.
            let same = |id: &str| id.eq_ignore_ascii_case(&e.target) || (!e.path.is_empty() && id.eq_ignore_ascii_case(&e.path));
            let ids = s.apps.items.iter().filter(|a| a.pinned).map(|a| &a.id).chain(&s.cfg.launcher.pinned);
            let found = ids.into_iter().find(|id| same(id)).cloned();
            let pinned = found.is_some();
            let id = found.unwrap_or_else(|| e.target.clone());
            let (glyph, label) = if pinned { (icons::UNPIN, "Unpin") } else { (icons::PIN, "Pin to bar") };
            items.push(Item::new(glyph, label, move |_, _| apps::CMD.send(if pinned { AppCmd::Unpin(id.clone()) } else { AppCmd::Pin(id.clone()) })));
        }
        if e.can_elevate() {
            let e = e.clone();
            items.push(Item::new(ADMIN, "Run as admin", move |ui, s| {
                search::launch(s, &e, true);
                ui.cmd(Cmd::Close);
            }));
        }
        if !e.path.is_empty() {
            items.push(Item::new(icons::FOLDER, "Open location", cmd(SearchCmd::Reveal(e.clone()))));
            items.push(Item::new(icons::COPY, "Copy path", copy(&e.path)));
        }
        if matches!(e.kind, Kind::Calc | Kind::Web) {
            items.push(Item::new(icons::COPY, if e.kind == Kind::Web { "Copy link" } else { "Copy" }, copy(&e.target)));
        }
        self.show_menu(ui, items, at);
    }
    fn power_menu(&mut self, ui: &mut Ui, at: Rect, account: bool) {
        let mut items = vec![];
        if account {
            let e = Entry { kind: Kind::Setting, target: "ms-settings:yourinfo".into(), ..Default::default() };
            items.push(Item::new(icons::PERSON, "Account", move |ui, s| {
                search::launch(s, &e, false);
                ui.cmd(Cmd::Close);
            }));
        }
        for (p, label, glyph, _) in Power::ALL {
            if account && !matches!(p, Power::Lock | Power::SignOut) {
                continue;
            }
            let chosen = self.chosen.clone();
            items.push(Item::new(glyph, label, move |_, _| chosen.set(Some(p))));
        }
        self.show_menu(ui, items, at);
    }
    fn show_menu(&mut self, ui: &mut Ui, items: Vec<Item>, at: Rect) {
        if items.is_empty() {
            return;
        }
        self.menu.set(true);
        ui.clear_focus();
        ui.cmd(Cmd::Popover(at, Box::new(Tracked { menu: Menu::new(items), open: self.menu.clone() })));
    }
    /// Where the menu for a right-clicked item hangs.
    fn pointer(&self, ui: &Ui, or: Rect) -> Rect {
        ui.input.mouse.map_or(or, |(x, y)| rect(x, y - 4.0, 0.0, 0.0))
    }

    /// Moves the selection and runs it.
    fn keys(&mut self, ui: &mut Ui, s: &State, list_h: f32) {
        let (n, step) = match self.mode {
            Mode::Home => (home(s).0.len() as isize, COLS as isize),
            Mode::All => (s.search.apps.len() as isize, 1),
            Mode::Results => (self.rows.len() as isize, 1),
        };
        let last = n - 1;
        let page = ((list_h / APP_ROW) as isize - 1).max(1);
        let at = self.sel.map_or(-1, |v| v as isize);
        let mut to = None;
        // Lists wrap around, the grid does not.
        if ui.key(vk::DOWN) {
            to = Some(match at {
                -1 => 0,
                _ if step == 1 && at == last => 0,
                _ if step > 1 && at / step == last / step => at,
                _ => at + step,
            });
        }
        if ui.key(vk::UP) {
            to = Some(if at <= 0 && step == 1 {
                last
            } else if at < step {
                at.max(0)
            } else {
                at - step
            });
        }
        if ui.key(vk::TAB) {
            to = Some(if at == last { 0 } else { at + 1 });
        }
        if ui.key_with(vk::TAB, false, true, false) {
            to = Some(if at <= 0 { last } else { at - 1 });
        }
        if ui.key(vk::PAGE_DOWN) {
            to = Some(at.max(0) + page * step);
        }
        if ui.key(vk::PAGE_UP) {
            to = Some(at.max(0) - page * step);
        }
        if self.mode == Mode::Home {
            if ui.key(vk::LEFT) {
                to = Some((at - 1).max(0));
            }
            if ui.key(vk::RIGHT) {
                to = Some(at + 1);
            }
        }
        if let Some(v) = to {
            self.sel = (n > 0).then(|| v.clamp(0, last) as usize);
            self.reveal = true;
            self.pointing = false;
            self.armed = None;
        }
        if self.mode == Mode::All && ui.key(vk::ESC) {
            self.all = false;
        }
        let admin = ui.key_with(vk::ENTER, true, false, false) || ui.key_with(vk::ENTER, true, true, false);
        let menu = ui.key(APPS_KEY) || ui.key_with(F10, false, true, false);
        let copy = ui.key_with(b'C' as u16, true, false, false);
        let run = ui.key(vk::ENTER) || admin;
        let Some(e) = self.selected(s).filter(|_| run || menu || copy) else { return };
        if run {
            if self.armed.is_none() || self.released {
                self.run(ui, s, &e, admin);
            }
        } else if menu {
            let r = self.sel_rect;
            self.context_menu(ui, s, &e, rect(r.x + 60.0, r.y, 0.0, r.h - 12.0));
        } else if e.kind == Kind::Calc {
            self.run(ui, s, &e, false);
        } else if !e.path.is_empty() {
            CMD.send(SearchCmd::Copy(e.path));
        }
    }
    fn selected(&self, s: &State) -> Option<Entry> {
        let i = self.sel?;
        match self.mode {
            Mode::Home => home(s).0.get(i).cloned(),
            Mode::All => s.search.apps.get(i).cloned(),
            Mode::Results => self.rows.get(i).cloned(),
        }
    }
}

impl Launcher {
    fn field(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let mut f = rect(r.x + PAD, r.y + 17.0, r.w - PAD * 2.0, 36.0);
        ui.icon(f.cut_left(37.0).left_center(28.0, 28.0), icons::SEARCH, 17.0, white(0.75));

        let cap = f.cut_right(36.0).center(36.0, 23.0);
        let q = ui.interact("esc", cap);
        ui.fill(cap, 7.0, white(0.11 + 0.08 * q.hover_t));
        ui.text(cap, "esc", T::new(12.5).semibold().color(white(0.62 + 0.3 * q.hover_t)).center());
        if q.clicked {
            ui.cmd(Cmd::Close);
        }

        let m = f.cut_right(44.0).center(32.0, 32.0).offset(-2.0, 0.0);
        let on = s.search.listening;
        let t = ui.toggle_t("listening", on);
        let a = ui.theme.accent;
        if on {
            for k in 0..2 {
                let p = ((ui.time / 1.6 + k as f64 * 0.5) % 1.0) as f32;
                ui.circle(m.cx(), m.cy(), 9.0 + 12.0 * anim::ease_out(p), a.alpha(0.30 * (1.0 - p) * t));
            }
            ui.repaint();
        }
        if ui.icon_button("mic", m, MIC_SOLID, 16.0, white(0.62).mix(a, t)).clicked {
            CMD.send(SearchCmd::Listen(!on));
            if s.demo {
                s.search.listening = !on;
            }
        }
        f.cut_right(6.0);

        let menu = self.menu.get();
        let hint = if on { "Listening" } else { "Search apps, files and settings" };
        ui.text_edit("q", f, &mut self.q, EditOpts { hint, style: QUERY, autofocus: !menu, ..Default::default() });
    }

    fn user_row(&mut self, ui: &mut Ui, r: Rect, s: &State) {
        ui.card(r);
        // Menus hang from the edge of the panel.
        let below = r.bottom() + PAD;
        let mut q = r.inset_xy(12.0, 0.0);
        let name = &s.user.name;
        let who = Rect { w: 8.0 + 28.0 + 13.0 + ui.text_w(name, TITLE) + 14.0, ..r.inset_xy(6.0, 6.0) };
        let h = ui.interact("user", who);
        ui.fill(who, 10.0, white(0.08 * h.hover_t));
        if h.clicked || h.right_clicked {
            self.power_menu(ui, Rect { h: below - who.y, ..who }, true);
        }
        let a = q.cut_left(28.0).center(28.0, 28.0);
        if let Some(img) = &s.user.avatar {
            ui.image(img, a, 14.0, 1.0);
        } else {
            ui.circle(a.cx(), a.cy(), 14.0, ui.theme.strong);
            let c = ui.theme.on_strong;
            match name.chars().next() {
                Some(l) => {
                    ui.text(a, &l.to_uppercase().to_string(), T::new(13.0).bold().color(c).center());
                }
                None => ui.icon(a, icons::PERSON, 13.0, c),
            }
        }
        q.cut_left(13.0);
        ui.text(Rect { w: 240.0, ..q }, name, TITLE);

        // Right to left; signing out has no button of its own and appears while it is armed.
        let mut b = r.inset_xy(10.0, 0.0);
        for (p, id) in [(Power::Shutdown, "off"), (Power::Restart, "restart"), (Power::Sleep, "sleep"), (Power::Lock, "lock"), (Power::SignOut, "out")] {
            let armed = self.armed.is_some_and(|a| a.0 == p);
            let t = ui.spring((id, "armed"), armed as u8 as f32, Spring::SNAPPY).max(0.0);
            let fixed = p != Power::SignOut;
            if !fixed && t < 0.01 {
                continue;
            }
            let label = p.label();
            let tw = ui.text_w(label, TITLE);
            let w = if fixed { 38.0 } else { 38.0 * t } + (tw + 10.0) * t;
            let c = b.cut_right(w).center(w - 4.0, 34.0);
            let h = ui.interact(id, c);
            let bad = ui.theme.bad;
            let k = t.min(1.0);
            ui.fill(c, 17.0, white(0.10 * h.hover_t * (1.0 - k)));
            ui.fill(c, 17.0, bad.alpha((0.20 + 0.10 * h.hover_t) * k));
            let col = white(0.88 + 0.12 * h.hover_t).mix(bad.mix(white(1.0), 0.25), k);
            let mut inner = c;
            symbol(ui, p, inner.cut_left(34.0f32.min(c.w)), 14.0 * (1.0 - 0.1 * h.press_t), col);
            if t > 0.02 {
                ui.layer(Layer { opacity: k, clip: Some((c, 17.0)), ..Default::default() }, |ui| {
                    ui.text(Rect { w: tw + 2.0, ..inner }, label, TITLE.color(col).clip());
                });
            }
            self.on_armed |= armed && h.hovered;
            if h.clicked {
                self.arm(ui, p);
            }
            if h.right_clicked {
                self.power_menu(ui, Rect { h: below - c.y, ..c }, false);
            }
        }
    }

    /// Label on the left and a switch to the other view on the right.
    fn heading(&mut self, ui: &mut Ui, r: Rect, label: &str, other: &str) {
        let h = rect(r.x + PAD + 14.0, r.y + 68.0, r.w - (PAD + 14.0) * 2.0, 24.0);
        ui.text(h, label, LABEL);
        let w = ui.text_w(other, LABEL);
        let b = rect(h.right() - w - 10.0, h.y, w + 20.0, h.h);
        let q = ui.interact("switch", b);
        ui.fill(b, 12.0, white(0.09 * q.hover_t));
        ui.text(b, other, LABEL.color(white(0.55 + 0.35 * q.hover_t)).center());
        if q.clicked {
            self.all = !self.all;
        }
    }

    fn grid(&mut self, ui: &mut Ui, r: Rect, s: &State, live: bool) {
        let (apps, pinned) = home(s);
        self.heading(
            ui,
            r,
            if pinned {
                "Pinned"
            } else if apps.is_empty() {
                ""
            } else {
                "Frequent"
            },
            "All apps",
        );
        let area = rect(r.x + PAD, r.y + 96.0, r.w - PAD * 2.0, (r.h - 96.0 - 14.0 - CARD - PAD).max(0.0));
        if apps.is_empty() {
            ui.icon(area, icons::PIN, 24.0, white(0.22));
            return;
        }
        let rows = apps.len().div_ceil(COLS);
        let cw = area.w / COLS as f32;
        if let Some(i) = self.sel.filter(|_| live && self.reveal) {
            ui.scroll_to("grid", area.h, (i / COLS) as f32 * CELL, CELL);
        }
        ui.scroll("grid", area, rows as f32 * CELL, |ui, c| {
            for (i, e) in apps.iter().enumerate() {
                let cell = rect(c.x + (i % COLS) as f32 * cw, c.y + (i / COLS) as f32 * CELL, cw, CELL);
                if cell.bottom() < area.y || cell.y > area.bottom() {
                    continue;
                }
                let q = ui.interact(("pin", &e.target), cell);
                self.hover(q, i);
                let on = live && self.sel == Some(i);
                if on {
                    self.sel_rect = cell;
                }
                let t = ui.toggle_t(("on", &e.target), on);
                ui.fill(cell.inset_xy(3.0, 1.0), 14.0, white(0.075 * t));
                let k = 40.0 * (1.0 + 0.05 * t - 0.09 * q.press_t);
                let at = rect(cell.x, cell.y + 10.0, cell.w, 40.0).center(k, k);
                icon(ui, e, at, 1.0);
                ui.text(rect(cell.x + 7.0, cell.y + 54.0, cell.w - 14.0, 20.0), &e.title, T::new(13.0).medium().center());
                self.clicks(ui, s, e, q, cell);
            }
        });
    }

    fn hover(&mut self, q: Response, i: usize) {
        if q.hovered && self.pointing && !self.menu.get() {
            self.sel = Some(i);
        }
    }
    fn clicks(&mut self, ui: &mut Ui, s: &State, e: &Entry, q: Response, r: Rect) {
        if q.clicked {
            let admin = ui.input.ctrl && ui.input.shift;
            self.run(ui, s, e, admin);
        }
        if q.right_clicked {
            let at = self.pointer(ui, r);
            self.context_menu(ui, s, e, at);
        }
    }

    /// Highlight that slides to the selected row.
    fn highlight(&mut self, ui: &mut Ui, c: Rect, row: Option<Rect>, id: &str) {
        let t = ui.toggle_t((id, "hl"), row.is_some());
        let q = row.map_or(self.sel_rect.offset(0.0, 0.0), |r| r);
        let to = q.y - c.y;
        let y = ui.spring_from((id, "hl-y"), to - 0.01, to, Spring { response: 0.16, damping: 0.95 });
        let h = ui.spring_from((id, "hl-h"), q.h - 0.01, q.h, Spring::QUICK);
        ui.fill(rect(q.x, c.y + y + 1.0, q.w, h - 2.0), 14.0, white(0.075 * t));
        if row.is_some() {
            self.sel_rect = q;
        }
    }

    fn all_apps(&mut self, ui: &mut Ui, r: Rect, s: &State, live: bool) {
        self.heading(ui, r, "All apps", "Pinned");
        let area = rect(r.x + EDGE, r.y + 96.0, r.w - EDGE * 2.0, (r.h - 96.0 - 14.0 - CARD - PAD).max(0.0));
        let list = &s.search.apps;
        if list.is_empty() {
            ui.icon(area, icons::APPS, 24.0, white(0.22));
            return;
        }
        let (rows, total) = sections(list);
        if let Some(i) = self.sel.filter(|_| live && self.reveal)
            && let Some(k) = rows.iter().position(|r| r.1 == Ok(i))
        {
            // The letter above comes along.
            let top = if k > 0 && rows[k - 1].1.is_err() { rows[k - 1].0 } else { rows[k].0 };
            ui.scroll_to("all", area.h, top, rows[k].0 + APP_ROW - top);
        }
        ui.scroll("all", area, total, |ui, c| {
            let place = |y: f32| rect(c.x, c.y + y, c.w, APP_ROW);
            let sel = self.sel.filter(|_| live).and_then(|i| rows.iter().find(|r| r.1 == Ok(i))).map(|r| place(r.0));
            self.highlight(ui, c, sel, "all");
            for (y, what) in &rows {
                let row = place(*y);
                if row.bottom() < area.y || row.y > area.bottom() {
                    continue;
                }
                let i = match what {
                    Ok(i) => *i,
                    Err(l) => {
                        ui.text(rect(row.x + EDGE + 14.0, row.y, 60.0, LETTER), &l.to_string(), LABEL.bottom());
                        continue;
                    }
                };
                let e = &list[i];
                let q = ui.interact(("app", &e.target, i), row);
                self.hover(q, i);
                let k = 28.0 * (1.0 - 0.08 * q.press_t);
                icon(ui, e, rect(row.x + EDGE + 4.0, row.y, 30.0, row.h).center(k, k), 1.0);
                ui.text(rect(row.x + EDGE + 51.0, row.y, row.w - EDGE * 2.0 - 51.0, row.h), &e.title, T::new(14.0).medium());
                self.clicks(ui, s, e, q, row);
            }
        });
    }

    fn results(&mut self, ui: &mut Ui, r: Rect, s: &State, live: bool) {
        let area = rect(r.x + EDGE, r.y + TOP, r.w - EDGE * 2.0, (r.h - TOP - EDGE).max(0.0));
        let rows = std::mem::take(&mut self.rows);
        let (mut tops, mut y) = (vec![], 0.0);
        for e in &rows {
            tops.push(y);
            y += row_h(e);
        }
        if let Some(i) = self.sel.filter(|i| live && self.reveal && *i < rows.len()) {
            ui.scroll_to("results", area.h, tops[i], row_h(&rows[i]));
        }
        ui.scroll("results", area, y, |ui, c| {
            let place = |i: usize| rect(c.x, c.y + tops[i], c.w, row_h(&rows[i]));
            self.highlight(ui, c, self.sel.filter(|i| live && *i < rows.len()).map(place), "results");
            for (i, e) in rows.iter().enumerate() {
                let row = place(i);
                let q = ui.interact(("row", e.key()), row);
                self.hover(q, i);
                // New rows rise in, others slide to their new place.
                let a = ui.spring_from(("in", e.key()), 0.0, 1.0, Spring { response: 0.24, damping: 1.0 }).clamp(0.0, 1.0);
                let ry = ui.spring_from(("y", e.key()), tops[i] + 8.0, tops[i], Spring::SNAPPY);
                let at = rect(row.x, c.y + ry, row.w, row.h);
                if at.bottom() < area.y || at.y > area.bottom() {
                    continue;
                }
                let on = live && self.sel == Some(i);
                if a > 0.99 {
                    self.result(ui, at, e, on, q);
                } else {
                    ui.layer(Layer { opacity: a, ..Default::default() }, |ui| self.result(ui, at, e, on, q));
                }
                self.clicks(ui, s, e, q, row);
            }
        });
        self.rows = rows;
    }

    fn result(&mut self, ui: &mut Ui, row: Rect, e: &Entry, on: bool, q: Response) {
        let mut r = row.inset_xy(EDGE, 0.0);
        let tile = r.cut_left(37.0).center(37.0, 37.0);
        r.cut_left(14.0);
        r.cut_right(4.0);
        let th = ui.theme;
        let armed = matches!(e.act(), Some(Act::Power(p)) if self.armed.is_some_and(|a| a.0 == p));
        self.on_armed |= armed && q.hovered;
        let bad = ui.toggle_t(("armed", e.key()), armed);
        let press = 1.0 - 0.07 * q.press_t;
        if e.kind == Kind::Calc {
            ui.fill(tile.center(37.0 * press, 37.0 * press), 10.0, ORANGE.alpha(0.30));
            for d in [-2.6, 2.6] {
                ui.fill(rect(tile.cx() - 6.0, tile.cy() + d - 0.9, 12.0, 1.8), 0.9, ORANGE);
            }
        } else if e.icon.is_some() {
            let k = if e.kind == Kind::App { 34.0 } else { 30.0 } * press;
            icon(ui, e, tile.center(k, k), 1.0);
        } else {
            ui.fill(tile.center(37.0 * press, 37.0 * press), 10.0, white(0.13).mix(th.bad.alpha(0.24), bad));
            ui.icon(tile, e.glyph, 16.0, white(0.85).mix(th.bad, bad));
        }

        let t = ui.toggle_t(("sel", e.key()), on);
        let done = e.kind == Kind::Calc && self.copied.is_some();
        let d = ui.toggle_t(("done", e.key()), done);
        let c = white(0.55).mix(th.bad, bad).mix(th.good, d);
        let key = r.cut_right(18.0);
        ui.icon(key, RETURN, 11.0, c.fade(t * (1.0 - d)));
        ui.icon(key, icons::CHECK, 13.0, c.fade(d));
        if e.kind == Kind::Calc {
            let w = ui.text_w("Copy", LABEL);
            ui.text(r.cut_right(w + 5.0), "Copy", LABEL.color(c.fade(t)));
        }
        r.cut_right(12.0);

        let title = TITLE.color(th.text.mix(th.bad, bad));
        if e.kind == Kind::Calc {
            let big = T::new(22.0).bold().color(ORANGE);
            let l = rect(r.x, row.cy() - 24.0, r.w, 29.0);
            if ui.text_w(&e.title, big) > r.w {
                ui.text(l, &e.title, T { size: 17.0, ..big });
            } else {
                ui.rolling_text("answer", l, &e.title, big);
            }
            ui.text(rect(r.x, row.cy() + 4.0, r.w, 18.0), &e.sub, T::new(13.0).color(white(0.52)));
        } else if e.sub.is_empty() {
            ui.text(r, &e.title, title);
        } else {
            ui.text(rect(r.x, row.cy() - 19.0, r.w, 20.0), &e.title, title);
            ui.text(rect(r.x, row.cy() + 1.0, r.w, 17.0), &e.sub, T::new(13.0).color(white(0.52)));
        }
    }

    fn content(&mut self, ui: &mut Ui, r: Rect, s: &State, m: Mode, live: bool) {
        ui.scope(m, |ui| match m {
            Mode::Home => self.grid(ui, r, s, live),
            Mode::All => self.all_apps(ui, r, s, live),
            Mode::Results => self.results(ui, r, s, live),
        });
    }
}

fn symbol(ui: &mut Ui, p: Power, r: Rect, size: f32, c: Color) {
    let r = r.center(size, size);
    match p {
        Power::Lock => {
            ui.svg("M4.6 6.8h6.8a2.1 2.1 0 0 1 2.1 2.1v4.2a2.1 2.1 0 0 1-2.1 2.1h-6.8a2.1 2.1 0 0 1-2.1-2.1v-4.2a2.1 2.1 0 0 1 2.1-2.1z", 16.0, r, c);
            ui.svg_stroke("M4.9 7v-2.3a3.1 3.1 0 0 1 6.2 0v2.3", 16.0, r, 1.9, c);
        }
        Power::Sleep => ui.svg("M6.3 1.3a7.1 7.1 0 1 0 8.6 9.1a6 6 0 0 1-8.6-9.1z", 16.0, r, c),
        Power::Restart => {
            ui.svg_stroke("M13.7 8.4a5.8 5.8 0 1 1-2-4.8", 16.0, r, 1.9, c);
            ui.svg("M15 0.9v5.4h-5.4z", 16.0, r, c);
        }
        Power::Shutdown => ui.svg_stroke("M8 1.4v6.2M4.3 3.6a5.9 5.9 0 1 0 7.4 0", 16.0, r, 1.9, c),
        Power::SignOut => ui.icon(r, icons::SIGN_OUT, size + 2.0, c),
    }
}

/// App or file icon; a plain tile until it is loaded.
fn icon(ui: &mut Ui, e: &Entry, r: Rect, opacity: f32) {
    let t = ui.toggle_t(("icon", e.key()), e.icon.is_some());
    if t < 1.0 {
        ui.fill(r.inset(2.0), r.w * 0.24, white(0.10 * (1.0 - t) * opacity));
    }
    if let Some(i) = &e.icon {
        ui.image_fit(i, r, opacity * t);
    }
}

impl View for Launcher {
    fn open(&mut self, _ui: &mut Ui, s: &mut State) {
        *self = Launcher { t: 10.0, ..Default::default() };
        s.search.heard = None;
        // Connects to the search index while the user reaches for the keys.
        CMD.send(SearchCmd::Query(String::new()));
    }
    fn close(&mut self, s: &mut State) {
        if s.search.listening {
            s.search.listening = false;
            CMD.send(SearchCmd::Listen(false));
        }
        CMD.send(SearchCmd::Query(String::new()));
    }

    fn size(&mut self, _ui: &mut Ui, s: &State) -> (f32, f32) {
        let below = 14.0 + CARD + PAD;
        let h = match self.now() {
            Mode::Home => 96.0 + home(s).0.len().div_ceil(COLS).clamp(1, 3) as f32 * CELL + below,
            Mode::All => 96.0 + sections(&s.search.apps).1.clamp(CELL, 9.0 * APP_ROW) + below,
            Mode::Results => TOP + self.rows.iter().map(row_h).sum::<f32>().min(CALC + 7.0 * ROW) + EDGE,
        };
        (W, h)
    }

    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        if let Some(p) = self.chosen.take() {
            self.arm(ui, p);
        }
        self.on_armed = false;
        if let Some((_, until)) = self.armed {
            if ui.time >= until {
                self.armed = None;
            } else {
                ui.repaint_after(until - ui.time);
                self.released |= s.demo || unsafe { GetAsyncKeyState(vk::ENTER as i32) } >= 0;
                if !self.released {
                    ui.repaint();
                }
            }
        }
        if let Some(t) = self.copied {
            if ui.time >= t { ui.cmd(Cmd::Close) } else { ui.repaint_after(t - ui.time) }
        }
        if let Some(t) = s.search.heard.take() {
            self.q = t;
            ui.edit_caret_end("q");
        }
        if ui.input.mouse != self.mouse || ui.input.wheel != 0.0 {
            // Appearing under a resting pointer does not count as pointing.
            self.pointing = self.mouse.is_some() && ui.input.mouse.is_some();
            self.mouse = ui.input.mouse;
        }

        // Typing comes first, so that Enter in the same frame acts on the new results.
        let grid = self.mode == Mode::Home && ui.input.text.is_empty();
        let menu = self.menu.get();
        let (mine, rest) = std::mem::take(&mut ui.input.keys)
            .into_iter()
            .partition(|k| !menu && (matches!(k.vk, vk::ENTER | vk::UP | vk::DOWN | vk::TAB) || (grid && self.q.is_empty() && matches!(k.vk, vk::LEFT | vk::RIGHT))));
        ui.input.keys = rest;
        self.field(ui, r, s);
        ui.input.keys.extend::<Vec<Key>>(mine);

        let mode = self.now();
        if mode != self.mode {
            self.prev = self.mode;
            self.mode = mode;
            self.t = 0.0;
            self.sel = None;
            self.armed = None;
        }
        self.sync(s);
        if !menu {
            self.keys(ui, s, r.h - 180.0);
        }

        self.t += ui.dt;
        let out = 1.0 - self.t / 0.09;
        if out > 0.0 && self.prev != self.mode {
            ui.set_disabled(true);
            ui.layer(Layer { opacity: out, blur: (1.0 - out) * 5.0, ..Default::default() }, |ui| self.content(ui, r, s, self.prev, false));
            ui.set_disabled(false);
        }
        let k = anim::ease_out((self.t - 0.03) / 0.18);
        if k < 1.0 {
            ui.repaint();
            ui.layer(Layer { opacity: k, blur: (1.0 - k) * 5.0, ..Default::default() }, |ui| self.content(ui, r, s, self.mode, true));
        } else {
            self.content(ui, r, s, self.mode, true);
        }
        self.reveal = false;
        let shown = ui.toggle_t("user-row", self.mode != Mode::Results);
        if shown > 0.0 {
            let to = r.h - PAD - CARD;
            let y = ui.spring_from("user-y", to - 0.01, to, Spring { response: 0.36, damping: 0.84 });
            let card = rect(r.x + PAD, r.y + y, r.w - PAD * 2.0, CARD);
            ui.layer(Layer { opacity: shown, ..Default::default() }, |ui| self.user_row(ui, card, s));
        }
        if ui.input.pressed[0] && !self.on_armed {
            self.armed = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters() {
        let l: Vec<Entry> = ["7-Zip", "Ábaco", "Atom", "blender"].iter().map(|t| Entry { title: t.to_string(), ..Default::default() }).collect();
        let (rows, h) = sections(&l);
        let heads: Vec<char> = rows.iter().filter_map(|r| r.1.err()).collect();
        assert_eq!(heads, ['#', 'A', 'B']);
        assert_eq!(h, 3.0 * LETTER + 4.0 * APP_ROW);
        assert_eq!(sections(&[]).1, 0.0);
    }
    #[test]
    fn late_files_go_last() {
        let mut s = State::demo(Default::default());
        s.search.results.clear();
        let mut l = Launcher { q: "disc".into(), ..Default::default() };
        l.sync(&s);
        let before: Vec<_> = l.rows.iter().map(|r| r.target.clone()).collect();
        l.sel = Some(1);
        s.search.query = "disc".into();
        s.search.results = vec![Entry { title: "Disc.txt".into(), kind: Kind::File, target: "C:\\Disc.txt".into(), ..Default::default() }];
        l.sync(&s);
        l.sync(&s);
        assert_eq!(l.rows.len(), before.len() + 1);
        assert!(l.rows.iter().zip(&before).all(|(r, b)| r.target == *b));
        assert_eq!(l.sel, Some(1));
        // Typing on keeps them if they still match.
        l.q = "disc.".into();
        l.sync(&s);
        assert!(l.rows.iter().any(|r| r.kind == Kind::File));
        assert_eq!(l.sel, Some(0));
    }
}
