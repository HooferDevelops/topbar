//! Popover with live pictures of an app's windows.
use super::TOP;
use crate::config::Edge;
use crate::gfx::{Image, Layer, T, icons};
use crate::island::View;
use crate::services::apps::{AppCmd, AppItem, CMD, WATCHING, Win};
use crate::state::{Screen, State};
use crate::ui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// Shared by the pill and the preview it opened.
#[derive(Default)]
pub struct Link {
    pub app: String,
    /// The app's icon in the bar.
    pub anchor: Rect,
    /// Opened by a click: stays until dismissed and takes the keyboard.
    pub sticky: bool,
    pub open: bool,
    /// Was open and sticky for the same app when the mouse button went down.
    pub pressed_open: bool,
}

pub struct Preview {
    link: Rc<RefCell<Link>>,
    item: AppItem,
    /// Follows the popover's own fade.
    on: Anim,
    /// Pointer was last seen here or on the icon.
    seen: f64,
    sel: Option<usize>,
    mouse: Option<(f32, f32)>,
    /// Cards on screen, including closed windows while they fade out.
    cards: Vec<Card>,
    held: Option<(isize, f64)>,
    tint: HashMap<u64, Color>,
    live: Thumbnails,
}

struct Card {
    win: Win,
    x: Anim,
    on: Anim,
}

const PAD: f32 = 8.0;
const CARD: (f32, f32) = (204.0, 146.0);
const GAP: f32 = 4.0;
const ROW: f32 = 34.0;
const LIST_W: f32 = 330.0;
const ROWS: usize = 10;
const TITLE: T = T::new(12.5).medium();
const NAME: T = T::new(13.0).medium();
/// How long the pointer may be away from the bar and preview.
const GRACE: f64 = 0.28;

/// Keep the preview open while the pointer crosses the gap from its icon.
fn bridge(edge: Edge, anchor: Rect, preview: Rect) -> Rect {
    let a = edge.orient(anchor);
    let p = edge.orient(preview);
    let start = a.y.min(p.bottom());
    edge.orient(rect(a.x, start, a.w, a.bottom().max(p.y) - start))
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Nothing open: just the app's name.
    Name,
    Cards,
    List,
}

impl Preview {
    pub fn new(link: Rc<RefCell<Link>>) -> Preview {
        link.borrow_mut().open = true;
        WATCHING.store(true, Ordering::Relaxed);
        Preview {
            link,
            item: AppItem::default(),
            on: Anim::at(0.0),
            seen: f64::INFINITY,
            sel: None,
            mouse: None,
            cards: vec![],
            held: None,
            tint: HashMap::new(),
            live: Thumbnails::default(),
        }
    }

    fn mode(&self, s: &State) -> Mode {
        let edge = s.cfg.edge;
        let length = edge.axes(s.screen.w, s.screen.h).0;
        let fit = ((length - 40.0) / (edge.axes(CARD.0, CARD.1).0 + GAP)).floor().clamp(1.0, 7.0) as usize;
        match self.item.windows.len() {
            0 => Mode::Name,
            n if n <= fit => Mode::Cards,
            _ => Mode::List,
        }
    }

    fn go(&mut self, ui: &mut Ui, w: isize) {
        CMD.send(AppCmd::Focus(w));
        ui.cmd(Cmd::ClosePopover);
    }

    /// Files held over a window bring it to the front.
    fn drag_over(&mut self, ui: &mut Ui, s: &State, w: isize) {
        match self.held {
            Some((h, t)) if h == w => {
                if s.time - t > 0.5 {
                    self.held = None;
                    self.go(ui, w);
                }
            }
            _ => self.held = Some((w, s.time)),
        }
        ui.repaint_after(0.1);
    }

    fn close_button(&mut self, ui: &mut Ui, r: Rect, w: isize, t: f32) -> bool {
        let q = ui.interact(("close", w), r);
        ui.fill(r, r.h * 0.5, ui.theme.bad.alpha(0.85 * q.hover_t));
        ui.icon(r, icons::CLOSE, 9.5 * (1.0 - 0.1 * q.press_t), white(lerp(0.6, 1.0, q.hover_t) * t.max(q.hover_t)));
        if q.clicked {
            CMD.send(AppCmd::Close(w));
        }
        q.hovered || q.clicked
    }

    fn title<'a>(&'a self, w: &'a Win) -> &'a str {
        if w.title.is_empty() { &self.item.name } else { &w.title }
    }

    fn picture(&mut self, ui: &mut Ui, r: Rect, w: &Win, s: &State, alpha: f32) {
        if !w.minimized && !s.demo && self.live.show(w.hwnd, r, ui.clip_rect().unwrap_or(r), s, alpha) {
            return;
        }
        let Some(img) = self.item.icon.clone() else {
            ui.fill(r, 5.0, white(0.05));
            return ui.symbol(r, icons::APP, 28.0, 0.62);
        };
        let c = self.tint(&img);
        let k = if w.minimized { 0.45 } else { 1.0 };
        ui.fill_gradient(r, 5.0, (r.x, r.y), (r.right(), r.bottom()), &[(0.0, c.alpha(0.34 * k)), (1.0, c.alpha(0.12 * k))]);
        ui.image_fit(&img, r.center(36.0, 36.0), if w.minimized { 0.55 } else { 1.0 });
    }
    fn tint(&mut self, i: &Image) -> Color {
        *self.tint.entry(i.id).or_insert_with(|| i.dominant())
    }

    fn cards(&mut self, ui: &mut Ui, r: Rect, s: &State, show: f32) {
        let wins = &self.item.windows;
        let n = wins.len() as f32;
        let edge = s.cfg.edge;
        let (w, h) = edge.axes(CARD.0, CARD.1);
        let r = edge.orient(r);
        // Relative to the centre, which moves smoothly while the popover changes size.
        let x = |i: usize| (i as f32 - n * 0.5) * (w + GAP) + GAP * 0.5;
        let first = self.cards.is_empty();
        for (i, w) in wins.iter().enumerate() {
            match self.cards.iter_mut().find(|c| c.win.hwnd == w.hwnd) {
                Some(c) => c.win = w.clone(),
                None => self.cards.push(Card { win: w.clone(), x: Anim::at(x(i)), on: Anim::at(first as u8 as f32) }),
            }
        }
        for c in &mut self.cards {
            let i = wins.iter().position(|w| w.hwnd == c.win.hwnd);
            c.x.step(i.map_or(c.x.target, x), Spring::SNAPPY, ui.dt);
            c.on.step(i.is_some() as u8 as f32, Spring::QUICK, ui.dt);
            if !(c.x.settled() && c.on.settled()) {
                ui.repaint();
            }
        }
        self.cards.retain(|c| c.on.target > 0.0 || c.on.v > 0.02);
        let sel = self.sel.and_then(|i| self.item.windows.get(i)).map(|w| w.hwnd);
        // Closed windows go underneath the ones that take their place.
        self.cards.sort_by_key(|c| c.on.target > 0.0);
        for i in 0..self.cards.len() {
            let c = &self.cards[i];
            let at = edge.orient(rect(r.cx() + c.x.v, r.y + PAD, w, h));
            let (w, on) = (c.win.clone(), c.on.v.clamp(0.0, 1.0));
            let gone = c.on.target == 0.0;
            if gone {
                ui.set_disabled(true);
            }
            ui.layer(Layer { opacity: on, ..Default::default() }, |ui| self.card(ui, at, &w, sel == Some(w.hwnd), s, if gone { 0.0 } else { show * on }));
            if gone {
                ui.set_disabled(false);
            }
        }
    }

    fn card(&mut self, ui: &mut Ui, c: Rect, w: &Win, sel: bool, s: &State, show: f32) {
        let q = ui.interact(("window", w.hwnd), c);
        let over = ui.input.mouse.is_some_and(|(x, y)| c.contains(x, y)) && ui.enabled();
        let t = ui.toggle_t(("over", w.hwnd), over || sel);
        ui.fill(c, 10.0, white(0.09 * t * (1.0 - 0.3 * q.press_t)));
        let on_close = self.close_button(ui, rect(c.right() - 27.0, c.y + 5.0, 20.0, 20.0), w.hwnd, t);
        let title = rect(c.x + 9.0, c.y + 4.0, lerp(CARD.0 - 18.0, CARD.0 - 40.0, t), 22.0);
        ui.text(title, self.title(w), TITLE.color(white(if w.minimized { 0.55 } else { 0.92 })));
        self.picture(ui, rect(c.x + 8.0, c.y + 30.0, CARD.0 - 16.0, CARD.1 - 38.0), w, s, show);
        self.clicks(ui, q, on_close, w.hwnd, s);
    }

    fn clicks(&mut self, ui: &mut Ui, q: Response, on_close: bool, w: isize, s: &State) {
        if q.middle_clicked {
            CMD.send(AppCmd::Close(w));
        } else if q.clicked && !on_close {
            self.go(ui, w);
        } else if q.hovered && ui.input.drag_over {
            self.drag_over(ui, s, w);
        }
    }

    fn list(&mut self, ui: &mut Ui, r: Rect, s: &State) {
        let wins = self.item.windows.clone();
        let icon = self.item.icon.clone();
        ui.scroll("list", r.inset(PAD), wins.len() as f32 * ROW, |ui, mut r| {
            for (i, w) in wins.iter().enumerate() {
                let c = r.cut_top(ROW);
                let q = ui.interact(("window", w.hwnd), c);
                let over = ui.input.mouse.is_some_and(|(x, y)| c.contains(x, y)) && ui.enabled();
                let t = ui.toggle_t(("over", w.hwnd), over || self.sel == Some(i));
                ui.fill(c, 10.0, white(0.10 * t));
                let at = c.left_center(34.0, 34.0).center(16.0, 16.0);
                let alpha = if w.minimized { 0.5 } else { 1.0 };
                if let Some(img) = &icon {
                    ui.image_fit(img, at, alpha);
                } else {
                    ui.symbol(at, icons::APP, 14.0, alpha);
                }
                let on_close = self.close_button(ui, c.right_center(34.0, 34.0).center(20.0, 20.0), w.hwnd, t);
                ui.text(rect(c.x + 34.0, c.y, c.w - lerp(44.0, 66.0, t), c.h), self.title(w), TITLE.color(white(if w.minimized { 0.55 } else { 0.92 })));
                self.clicks(ui, q, on_close, w.hwnd, s);
            }
        });
    }

    fn keys(&mut self, ui: &mut Ui, mode: Mode) {
        let n = self.item.windows.len();
        if n == 0 {
            return;
        }
        let mut step = 0;
        for (k, d) in [(vk::RIGHT, 1), (vk::DOWN, 1), (vk::TAB, 1), (vk::LEFT, n - 1), (vk::UP, n - 1)] {
            if ui.key(k) {
                step = d;
            }
        }
        if step != 0 {
            let i = self.sel.map_or(if step == 1 { 0 } else { n - 1 }, |i| (i + step) % n);
            self.sel = Some(i);
            if mode == Mode::List {
                ui.scroll_to("list", ROWS as f32 * ROW, i as f32 * ROW, ROW);
            }
        }
        if let Some(w) = self.sel.and_then(|i| self.item.windows.get(i)).map(|w| w.hwnd) {
            if ui.key(vk::ENTER) {
                self.go(ui, w);
            } else if ui.key(vk::DELETE) {
                CMD.send(AppCmd::Close(w));
            }
        }
    }
}

impl View for Preview {
    fn size(&mut self, ui: &mut Ui, s: &State) -> (f32, f32) {
        let l = self.link.borrow();
        let found = s.apps.items.iter().find(|a| a.id == l.app);
        if let Some(a) = found
            && *a != self.item
        {
            if a.id != self.item.id {
                self.cards.clear();
                self.sel = None;
            }
            self.item = a.clone();
        }
        if ui.enabled() && self.on.v > 0.0 && (found.is_none() || l.sticky && self.item.windows.is_empty()) {
            ui.cmd(Cmd::ClosePopover);
        }
        drop(l);
        let n = self.item.windows.len();
        match self.mode(s) {
            Mode::Name => (ui.text_w(&self.item.name, NAME) + 28.0, 32.0),
            Mode::Cards => {
                let (w, h) = s.cfg.edge.axes(CARD.0, CARD.1);
                s.cfg.edge.axes(n as f32 * (w + GAP) - GAP + PAD * 2.0, h + PAD * 2.0)
            }
            Mode::List => (LIST_W, n.min(ROWS) as f32 * ROW + PAD * 2.0),
        }
    }
    fn passive(&self) -> bool {
        !self.link.borrow().sticky
    }
    fn anchor(&self) -> Option<Rect> {
        Some(self.link.borrow().anchor)
    }

    fn ui(&mut self, ui: &mut Ui, r: Rect, s: &mut State) {
        let open = ui.enabled();
        self.link.borrow_mut().open = open;
        self.on.step(open as u8 as f32, if open { Spring::SNAPPY } else { Spring::QUICK }, ui.dt);
        let (anchor, sticky) = (self.link.borrow().anchor, self.link.borrow().sticky);

        if open && !sticky {
            let path = bridge(s.cfg.edge, anchor, r);
            if ui.input.mouse.is_some_and(|(x, y)| r.contains(x, y) || path.contains(x, y)) || self.seen == f64::INFINITY {
                self.seen = s.time;
            }
            let left = GRACE - (s.time - self.seen);
            if left <= 0.0 {
                ui.cmd(Cmd::ClosePopover);
            } else if s.time > self.seen {
                ui.repaint_after(left);
            }
        }

        let mode = self.mode(s);
        if ui.input.mouse != self.mouse {
            self.mouse = ui.input.mouse;
            self.sel = None;
        }
        if open && sticky {
            self.keys(ui, mode);
        }
        self.live.begin();
        let show = ui.spring_from(("app", &self.item.id, mode as u8), 0.0, 1.0, Spring { response: 0.22, damping: 1.0 }).clamp(0.0, 1.0);
        ui.layer(Layer { opacity: show, ..Default::default() }, |ui| match mode {
            Mode::Name => {
                ui.text(r, &self.item.name, NAME.center());
            }
            Mode::Cards => {
                // Pictures lie above the popover, so they come in once it has nearly arrived.
                let k = ((self.on.v.min(1.0) - 0.4) / 0.6).max(0.0) * show;
                self.cards(ui, r, s, k)
            }
            Mode::List => self.list(ui, r, s),
        });
        self.live.end();
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.link.borrow_mut().open = false;
        WATCHING.store(false, Ordering::Relaxed);
    }
}

// ---- live pictures ----

/// Window pictures drawn by the compositor. They need an ordinary window to live in, so a clear,
/// click-through one lies over the bar's drawing surface while a preview is open.
#[derive(Default)]
struct Thumbnails {
    host: Option<HWND>,
    /// The bar has no window (simulator), or the host could not be made.
    failed: bool,
    area: (i32, i32, i32, i32),
    all: HashMap<isize, Thumb>,
}
struct Thumb {
    id: isize,
    used: bool,
    last: Option<(RECT, RECT, u8)>,
}

/// Largest rect with the proportions of `size` inside `r`, never enlarged beyond `size`.
fn contain(r: Rect, size: (f32, f32)) -> Rect {
    let k = (r.w / size.0.max(1.0)).min(r.h / size.1.max(1.0)).min(1.0);
    r.center(size.0 * k, size.1 * k)
}
/// The visible part of `to`, and the part of a `size` picture that belongs there.
fn cropped(to: Rect, clip: Rect, size: (f32, f32)) -> Option<(Rect, Rect)> {
    let v = to.intersect(&clip);
    if v.w < 1.0 || v.h < 1.0 {
        return None;
    }
    let (kx, ky) = (size.0 / to.w, size.1 / to.h);
    Some((v, rect((v.x - to.x) * kx, (v.y - to.y) * ky, v.w * kx, v.h * ky)))
}
fn px(r: Rect) -> RECT {
    RECT { left: r.x.round() as i32, top: r.y.round() as i32, right: r.right().round() as i32, bottom: r.bottom().round() as i32 }
}

/// Keep the compositor window only as deep as a row or column of previews.
fn host_area(sc: &Screen, edge: Edge) -> (i32, i32, i32, i32) {
    let (span, available) = edge.axes(sc.w, sc.h);
    let depth = TOP + edge.thickness() + edge.axes(CARD.0, CARD.1).1 + 16.0 + PAD * 2.0;
    let r = edge.place(*sc, 0.0, 0.0, span, depth.min(available));
    let k = |v: f32| (v * sc.scale).round() as i32;
    (sc.origin.0 + k(r.x), sc.origin.1 + k(r.y), k(r.right()) - k(r.x), k(r.bottom()) - k(r.y))
}

impl Thumbnails {
    fn begin(&mut self) {
        self.all.values_mut().for_each(|t| t.used = false);
    }

    /// Shows window `w` in `r` (logical units). False if there is no picture of it.
    fn show(&mut self, w: isize, r: Rect, clip: Rect, s: &State, alpha: f32) -> bool {
        let sc = &s.screen;
        let Some(host) = self.host(host_area(sc, s.cfg.edge)) else { return false };
        unsafe {
            if let std::collections::hash_map::Entry::Vacant(e) = self.all.entry(w) {
                let Ok(id) = DwmRegisterThumbnail(host, HWND(w as _)) else { return false };
                e.insert(Thumb { id, used: true, last: None });
            }
            let t = self.all.get_mut(&w).unwrap();
            let size = DwmQueryThumbnailSourceSize(t.id).unwrap_or_default();
            if size.cx <= 0 || size.cy <= 0 {
                return false;
            }
            t.used = true;
            let size = (size.cx as f32, size.cy as f32);
            let (ox, oy) = ((sc.origin.0 - self.area.0) as f32, (sc.origin.1 - self.area.1) as f32);
            let k = |r: Rect| rect(r.x * sc.scale + ox, r.y * sc.scale + oy, r.w * sc.scale, r.h * sc.scale);
            let part = cropped(contain(k(r), size), k(clip), size);
            let now = part.map_or((RECT::default(), RECT::default(), 0), |(to, from)| (px(to), px(from), (alpha.clamp(0.0, 1.0) * 255.0) as u8));
            if t.last != Some(now) {
                t.last = Some(now);
                let p = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
                    rcDestination: now.0,
                    rcSource: now.1,
                    opacity: now.2,
                    fVisible: (now.2 > 0).into(),
                    ..Default::default()
                };
                return DwmUpdateThumbnailProperties(t.id, &p).is_ok();
            }
            true
        }
    }

    fn end(&mut self) {
        self.all.retain(|_, t| {
            if !t.used {
                let _ = unsafe { DwmUnregisterThumbnail(t.id) };
            }
            t.used
        });
    }

    fn host(&mut self, area: (i32, i32, i32, i32)) -> Option<HWND> {
        if self.failed {
            return None;
        }
        if self.host.is_none() {
            self.host = unsafe { create_host() };
        }
        if let Some(h) = self.host
            && area != self.area
        {
            self.area = area;
            if !unsafe { clear_window(h, area) } {
                self.failed = true;
            }
        }
        self.failed |= self.host.is_none();
        self.host.filter(|_| !self.failed)
    }
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        unsafe {
            for t in self.all.values() {
                let _ = DwmUnregisterThumbnail(t.id);
            }
            if let Some(h) = self.host {
                let _ = DestroyWindow(h);
            }
        }
    }
}

unsafe extern "system" fn host_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
            // The bar stops drawing when a full-screen app hides it; go with it.
            WM_TIMER => {
                let shown = GetWindow(h, GW_OWNER).is_ok_and(|o| IsWindowVisible(o).as_bool());
                let _ = ShowWindow(h, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE });
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

unsafe fn create_host() -> Option<HWND> {
    unsafe {
        let view = FindWindowW(w!("TopbarView"), None).ok()?;
        if GetWindowThreadProcessId(view, None) != GetCurrentThreadId() {
            return None;
        }
        let inst = GetModuleHandleW(None).ok()?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(host_proc), hInstance: inst.into(), lpszClassName: w!("TopbarPreview"), ..Default::default() });
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        // Owned by the drawing surface, which keeps it right above that.
        let h = CreateWindowExW(ex, w!("TopbarPreview"), w!(""), WS_POPUP, 0, 0, 1, 1, Some(view), None, Some(inst.into()), None).ok()?;
        SetTimer(Some(h), 1, 200, None);
        Some(h)
    }
}

/// Gives a layered window its place and fully clear content.
unsafe fn clear_window(h: HWND, (x, y, w, ht): (i32, i32, i32, i32)) -> bool {
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -ht,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // New bitmaps of this kind are all zero, which is what clear means here.
        let Ok(bmp) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else { return false };
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bmp.into());
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let ok =
            UpdateLayeredWindow(h, None, Some(&POINT { x, y }), Some(&SIZE { cx: w, cy: ht }), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA).is_ok();
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bmp.into());
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gap_from_icon_to_preview_is_hoverable_on_every_edge() {
        let sc = Screen { w: 1280.0, h: 800.0, ..Default::default() };
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            let a = edge.place(sc, 180.0, TOP, 30.0, edge.thickness());
            let p = edge.popover(sc, a, 195.0, CARD.0, CARD.1);
            let path = bridge(edge, a, p);
            assert!(path.contains(a.cx(), a.cy()));
            let (dx, dy) = edge.inward(edge.thickness() * 0.5 + 4.0);
            assert!(path.contains(a.cx() + dx, a.cy() + dy));
            assert!(path.intersect(&p).is_empty());
        }
    }

    #[test]
    fn thumbnail_host_tracks_the_monitor_at_fractional_dpi() {
        let sc = Screen { w: 1280.0, h: 800.0, scale: 1.25, origin: (-1600, -200) };
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            let (x, y, w, h) = host_area(&sc, edge);
            assert_eq!(x, if edge == Edge::Right { -w } else { -1600 });
            assert_eq!(y, if edge == Edge::Bottom { 800 - h } else { -200 });
            if edge.vertical() {
                assert!(h == 1000 && (275..500).contains(&w));
            } else {
                assert!(w == 1600 && (200..400).contains(&h));
            }
        }
    }

    #[test]
    fn pictures_keep_their_proportions() {
        let r = rect(10.0, 10.0, 200.0, 100.0);
        let wide = contain(r, (1600.0, 900.0));
        assert!((wide.w / wide.h - 16.0 / 9.0).abs() < 1e-3 && (wide.h - 100.0).abs() < 1e-3 && (wide.cx() - r.cx()).abs() < 1e-3);
        assert_eq!(contain(r, (100.0, 50.0)), rect(60.0, 35.0, 100.0, 50.0));
        assert!(contain(r, (100.0, 4000.0)).h <= 100.0);
    }

    #[test]
    fn cropping_matches_source_to_target() {
        let to = rect(0.0, 0.0, 100.0, 50.0);
        assert_eq!(cropped(to, to, (1000.0, 500.0)), Some((to, rect(0.0, 0.0, 1000.0, 500.0))));
        assert_eq!(cropped(to, rect(50.0, 0.0, 100.0, 50.0), (1000.0, 500.0)), Some((rect(50.0, 0.0, 50.0, 50.0), rect(500.0, 0.0, 500.0, 500.0))));
        assert_eq!(cropped(to, rect(200.0, 0.0, 10.0, 10.0), (1000.0, 500.0)), None);
    }
}
