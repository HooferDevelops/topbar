//! Rearranging pills. The list logic is shared by the bar's edit mode and the settings panel.
use crate::config;

/// Starts a new group in `Config::left` and `Config::right`.
pub const SEP: &str = "|";

/// Drops separators that separate nothing.
pub fn tidy(v: &mut Vec<String>) {
    let mut out: Vec<String> = vec![];
    for id in v.drain(..) {
        if id != SEP || out.last().is_some_and(|l| l != SEP) {
            out.push(id);
        }
    }
    if out.last().is_some_and(|l| l == SEP) {
        out.pop();
    }
    *v = out;
}

/// Saves an arrangement if it differs from the current one.
pub fn store(left: Vec<String>, right: Vec<String>) {
    let c = config::get();
    if c.left != left || c.right != right {
        config::update(|c| {
            let shown = |id: &String| left.contains(id) || right.contains(id);
            c.hidden_mods.retain(|id| !shown(id));
            for id in c.left.iter().chain(&c.right) {
                if id.starts_with("mod.") && !shown(id) && !c.hidden_mods.contains(id) {
                    c.hidden_mods.push(id.clone());
                }
            }
            (c.left, c.right) = (left, right);
        });
    }
}
pub fn remove(id: &str) {
    let c = config::get();
    let without = |v: &[String]| {
        let mut v: Vec<_> = v.iter().filter(|x| *x != id).cloned().collect();
        tidy(&mut v);
        v
    };
    store(without(&c.left), without(&c.right));
}
/// Adds a hidden pill at the right end.
pub fn add(id: &str) {
    let c = config::get();
    let mut right = c.right.clone();
    right.push(id.into());
    store(c.left.clone(), right);
}
/// Pills on neither side, in the order of `IDS`.
pub fn hidden<'a>(c: &config::Config, mods: &'a crate::services::mods::Catalog) -> Vec<&'a str> {
    super::IDS.iter().map(|i| i.0).chain(mods.keys().map(String::as_str)).filter(|i| !c.left.iter().chain(&c.right).any(|x| x == i)).collect()
}

/// A pill being dragged along the bar.
pub struct Drag {
    pub id: String,
    /// Pointer position inside the pill.
    pub grab: (f32, f32),
    /// The sides without the dragged pill, inner pill first.
    base: [Vec<String>; 2],
}

impl Drag {
    pub fn new(id: &str, grab: (f32, f32)) -> Drag {
        let c = config::get();
        let without = |v: &mut dyn Iterator<Item = &String>| v.filter(|x| *x != id).cloned().collect::<Vec<_>>();
        Drag { id: id.into(), grab, base: [without(&mut c.left.iter().rev()), without(&mut c.right.iter())] }
    }
    /// Puts the pill where it is held: `d` from the island centre on `side`. `width` gives the
    /// width of a pill, None if it is not showing; pills start at `edge` from the centre.
    pub fn place(&self, side: usize, d: f32, edge: f32, width: impl Fn(&str) -> Option<f32>) {
        let mut v = self.base.clone();
        v[side].insert(slot(&self.base[side], d, edge, width), self.id.clone());
        self.save(v);
    }
    pub fn finish(self) {
        let c = config::get();
        let (mut l, mut r) = (c.left.clone(), c.right.clone());
        tidy(&mut l);
        tidy(&mut r);
        store(l, r);
    }
    fn save(&self, v: [Vec<String>; 2]) {
        let [mut l, r] = v;
        l.reverse();
        store(l, r);
    }
}

/// Index in `ids` (inner first) for something held `d` from the centre.
fn slot(ids: &[String], d: f32, mut edge: f32, width: impl Fn(&str) -> Option<f32>) -> usize {
    let (mut near, mut sep, mut end) = (true, None, 0);
    for (i, id) in ids.iter().enumerate() {
        if id == SEP {
            sep = sep.or(Some(i));
            continue;
        }
        let Some(w) = width(id) else { continue };
        let x = edge + if near || sep.is_some() { super::GROUP_GAP } else { super::GAP };
        if d < x + w * 0.5 {
            // Between two groups the closer one wins.
            return match sep {
                Some(s) if !near && d - edge < x - d => s,
                _ => i,
            };
        }
        (edge, near, sep, end) = (x + w, false, None, i + 1);
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn separators() {
        for (a, b) in [("| a | | b |", "a | b"), ("|", ""), ("", ""), ("a b", "a b"), ("a | b", "a | b"), ("| | a", "a")] {
            let mut x = v(a);
            tidy(&mut x);
            assert_eq!(x, v(b), "{a}");
        }
    }

    #[test]
    fn slots() {
        // Pills are 40 wide. Without gaps of their own: a 115..155, b 163..203, c 218..258.
        let ids = v("a b | c");
        let at = |d| slot(&ids, d, 100.0, |_| Some(40.0));
        assert_eq!([at(0.0), at(134.0), at(140.0), at(184.0)], [0, 0, 1, 2]);
        assert_eq!(at(205.0), 2, "joins the group of b");
        assert_eq!(at(216.0), 3, "joins the group of c");
        assert_eq!([at(240.0), at(900.0)], [4, 4]);
        assert_eq!(slot(&[], 50.0, 0.0, |_| Some(1.0)), 0);
        // Pills that are not showing take no space.
        assert_eq!(slot(&ids, 150.0, 100.0, |i| (i != "a").then_some(40.0)), 2);
        assert_eq!(slot(&v("| a"), 101.0, 100.0, |_| Some(40.0)), 1);
    }
}
