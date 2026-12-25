use super::*;
use crate::gfx::T;

#[derive(Default, Clone)]
pub(super) struct EditState {
    cur: usize,
    anchor: usize,
    scroll: f32,
    moved: f64,
}

pub struct EditOpts<'a> {
    pub hint: &'a str,
    pub style: T,
    /// Take keyboard focus when nothing else has it.
    pub autofocus: bool,
    pub password: bool,
}

impl Default for EditOpts<'_> {
    fn default() -> Self {
        EditOpts { hint: "", style: T::new(14.0), autofocus: false, password: false }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct EditResponse {
    pub changed: bool,
    /// Enter was pressed while focused.
    pub submitted: bool,
    pub focused: bool,
}

fn prev(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |c| c.0)
}
fn next(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
}
fn prev_word(s: &str, i: usize) -> usize {
    let t = s[..i].trim_end();
    t.char_indices().rev().find(|c| c.1.is_whitespace()).map_or(0, |c| c.0 + c.1.len_utf8())
}
fn next_word(s: &str, i: usize) -> usize {
    let r = &s[i..];
    let a = r.find(char::is_whitespace).unwrap_or(r.len());
    i + a + r[a..].find(|c: char| !c.is_whitespace()).unwrap_or(r.len() - a)
}

impl Ui {
    /// Single-line text field; draws text and caret only, no background.
    pub fn text_edit(&mut self, id: impl Hash, r: Rect, s: &mut String, o: EditOpts) -> EditResponse {
        let id = self.id(id);
        let q = self.interact(("edit", id), r);
        let mut out = EditResponse::default();
        if self.enabled() {
            if (o.autofocus && self.mem.focus == 0) || q.pressed {
                self.mem.focus = id;
            } else if self.input.pressed[0] && self.mem.focus == id && !q.hovered && !o.autofocus {
                self.mem.focus = 0;
            }
        }
        let focused = self.mem.focus == id && self.enabled();
        out.focused = focused;
        let mut st = self.mem.edits.remove(&id).unwrap_or_default();
        let clamp = |s: &str, i: usize| {
            let mut i = i.min(s.len());
            while !s.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        st.cur = clamp(s, st.cur);
        st.anchor = clamp(s, st.anchor);
        let mask = |s: &str| if o.password { "•".repeat(s.chars().count()) } else { s.to_string() };
        let map = |s: &str, i: usize| if o.password { s[..i].chars().count() * '•'.len_utf8() } else { i };

        if focused {
            self.mem.focus_seen = true;
            let before = (st.cur, st.anchor);
            let keys = std::mem::take(&mut self.input.keys);
            for k in keys {
                let (lo, hi) = (st.cur.min(st.anchor), st.cur.max(st.anchor));
                let go = |st: &mut EditState, to: usize| {
                    st.cur = to;
                    if !k.shift {
                        st.anchor = to;
                    }
                };
                match (k.vk, k.ctrl, k.alt) {
                    (vk::LEFT, c, false) => {
                        let to = if lo != hi && !k.shift && !c {
                            lo
                        } else if c {
                            prev_word(s, st.cur)
                        } else {
                            prev(s, st.cur)
                        };
                        go(&mut st, to)
                    }
                    (vk::RIGHT, c, false) => {
                        let to = if lo != hi && !k.shift && !c {
                            hi
                        } else if c {
                            next_word(s, st.cur)
                        } else {
                            next(s, st.cur)
                        };
                        go(&mut st, to)
                    }
                    (vk::HOME, _, _) => go(&mut st, 0),
                    (vk::END, _, _) => go(&mut st, s.len()),
                    (vk::BACK, c, false) => {
                        let a = if lo != hi {
                            lo
                        } else if c {
                            prev_word(s, st.cur)
                        } else {
                            prev(s, st.cur)
                        };
                        if a != hi {
                            s.replace_range(a..hi, "");
                            out.changed = true;
                        }
                        (st.cur, st.anchor) = (a, a);
                    }
                    (vk::DELETE, c, false) => {
                        let b = if lo != hi {
                            hi
                        } else if c {
                            next_word(s, st.cur)
                        } else {
                            next(s, st.cur)
                        };
                        if lo != b {
                            s.replace_range(lo..b, "");
                            out.changed = true;
                        }
                        (st.cur, st.anchor) = (lo, lo);
                    }
                    (vk::ENTER, _, false) => out.submitted = true,
                    (0x41, true, false) => (st.anchor, st.cur) = (0, s.len()),
                    (0x43, true, false) | (0x58, true, false) if lo != hi && !o.password => {
                        crate::platform::clipboard::set_text(&s[lo..hi]);
                        if k.vk == 0x58 {
                            s.replace_range(lo..hi, "");
                            (st.cur, st.anchor) = (lo, lo);
                            out.changed = true;
                        }
                    }
                    (0x56, true, false) => {
                        if let Some(t) = crate::platform::clipboard::get_text() {
                            let t: String = t.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                            s.replace_range(lo..hi, t.trim_end());
                            st.cur = lo + t.trim_end().len();
                            st.anchor = st.cur;
                            out.changed = true;
                        }
                    }
                    _ => self.input.keys.push(k),
                }
            }
            let typed: String = std::mem::take(&mut self.input.text).chars().filter(|c| !c.is_control()).collect();
            if !typed.is_empty() {
                let (lo, hi) = (st.cur.min(st.anchor), st.cur.max(st.anchor));
                s.replace_range(lo..hi, &typed);
                st.cur = lo + typed.len();
                st.anchor = st.cur;
                out.changed = true;
            }
            if out.changed || before != (st.cur, st.anchor) {
                st.moved = self.time;
            }
        }

        let shown = mask(s);
        let style = o.style;
        let dw = self.gfx.dw.clone();
        if q.held
            && let Some((mx, _)) = self.input.mouse
        {
            let i = self.gfx.text.index_at(&dw, &shown, &style, mx - r.x + st.scroll);
            let i = if o.password { s.char_indices().nth(i / '•'.len_utf8()).map_or(s.len(), |c| c.0) } else { i };
            st.cur = i;
            if q.pressed && !self.input.shift {
                st.anchor = i;
            }
            if q.double_clicked {
                st.anchor = prev_word(s, i);
                st.cur = next_word(s, i);
            }
            st.moved = self.time;
        }
        let cx = self.gfx.text.x_of(&dw, &shown, &style, map(s, st.cur));
        let ax = self.gfx.text.x_of(&dw, &shown, &style, map(s, st.anchor));
        let total = self.text_w(&shown, style);
        st.scroll = st.scroll.min(cx).max(cx - r.w + 2.0).min((total - r.w + 2.0).max(0.0)).max(0.0);
        if !focused && !q.held {
            // At rest the text shows from its start.
            st.scroll = 0.0;
        }
        let scroll = st.scroll;
        let caret = self.spring((id, "caret"), cx - scroll, Spring { response: 0.09, damping: 1.0 });
        let on = focused && ((self.time - st.moved) % 1.1 < 0.6);
        if focused {
            let phase = (self.time - st.moved) % 1.1;
            self.repaint_after(if phase < 0.6 { 0.6 - phase } else { 1.1 - phase } + 0.005);
            self.ime = Some(rect(r.x + cx - scroll, r.y, 2.0, r.h));
        }
        let strong = self.theme.strong;
        self.clip(r.inset_xy(-2.0, 0.0), 0.0, |ui| {
            let lh = style.size * 1.35;
            if focused && st.cur != st.anchor {
                ui.fill(rect(r.x + cx.min(ax) - scroll, r.cy() - lh * 0.5, (cx - ax).abs(), lh), 3.0, strong.alpha(0.45));
            }
            if shown.is_empty() {
                ui.text(r, o.hint, T { color: white(0.36), ..style });
            } else {
                ui.text(rect(r.x - scroll, r.y, total + 4.0, r.h), &shown, style.clip());
            }
            if on {
                ui.fill(rect(r.x + caret - 0.5, r.cy() - lh * 0.5, 1.5, lh), 0.75, ui.theme.accent);
            }
        });
        self.mem.edits.insert(id, st);
        out
    }
    /// Moves the caret of a text field to the end (after changing its string in code).
    pub fn edit_caret_end(&mut self, id: impl Hash) {
        let id = self.id(id);
        let e = self.mem.edits.entry(id).or_default();
        (e.cur, e.anchor) = (usize::MAX, usize::MAX);
    }
}
