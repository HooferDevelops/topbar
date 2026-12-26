//! Calculator for the launcher: arithmetic, percentages, units, number bases and dates.
use super::dates;
use super::units::{self, Dim, Unit};
use chrono::NaiveDate;

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// Formatted result.
    pub text: String,
    /// Plain result for the clipboard.
    pub copy: String,
    /// What was calculated.
    pub note: String,
}

/// `dmy`: day comes before month in all-numeric dates.
pub fn eval(input: &str, today: NaiveDate, dmy: bool) -> Option<Answer> {
    let s = input.trim();
    if s.is_empty() || s.len() > 200 {
        return None;
    }
    dates::eval(s, today, dmy).or_else(|| arithmetic(s))
}

// ---- tokens ----

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num {
        v: f64,
        i: Option<i128>,
        radix: bool,
    },
    /// `glued`: no space before it.
    Word {
        w: String,
        glued: bool,
    },
    Sym(char),
}

const FUNCS: &[&str] = &[
    "sqrt", "cbrt", "sin", "cos", "tan", "asin", "acos", "atan", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "ln", "log", "log2", "log10", "exp", "abs", "round",
    "floor", "ceil", "min", "max", "avg", "sum", "gcd", "lcm",
];
const WORDS: &[&str] =
    &["of", "off", "on", "in", "to", "as", "into", "mod", "xor", "pi", "tau", "hex", "bin", "oct", "dec", "decimal", "binary", "octal", "hexadecimal", "percent"];

fn is_word(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '°' | '′' | '″' | '℃' | '℉' | 'µ')
}

/// Multi-word and symbol-bearing unit names, longest first.
fn long_names() -> &'static [&'static str] {
    static L: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    L.get_or_init(|| {
        let mut v: Vec<_> = units::UNITS.iter().flat_map(|u| u.names()).filter(|n| n.contains([' ', '/', '^', '²', '³'])).collect();
        v.sort_by_key(|n| std::cmp::Reverse(n.len()));
        v
    })
}

/// Reads "1,234.5", "1.234,5", "3,5", "1'000" and the like. Returns the value and its length.
fn number(c: &[char], in_call: bool) -> Option<(f64, Option<i128>, usize)> {
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let mut n = 0;
    while n < c.len() {
        let ok = match c[n] {
            '0'..='9' | '.' => true,
            ',' => !in_call,
            '_' => digit(n + 1),
            '\'' | '’' | '\u{a0}' | '\u{202f}' => n > 0 && digit(n - 1) && digit(n + 1) && digit(n + 2) && digit(n + 3) && !digit(n + 4),
            _ => false,
        };
        if !ok {
            break;
        }
        n += 1;
    }
    let run: String = c[..n].iter().filter(|c| matches!(c, '0'..='9' | '.' | ',')).collect();
    let (dots, commas) = (run.matches('.').count(), run.matches(',').count());
    let groups = |s: &str, sep: char| {
        let mut p = s.split(sep);
        let first = p.next().unwrap_or("");
        (1..=3).contains(&first.len()) && p.all(|g| g.len() == 3)
    };
    let run = run.trim_end_matches([',']);
    let clean = match (dots, commas) {
        (0 | 1, 0) => run.to_string(),
        (_, 0) if groups(run, '.') => run.replace('.', ""),
        (0, 1) if !groups(run, ',') || run.starts_with('0') => run.replace(',', "."),
        (0, _) if groups(run, ',') => run.replace(',', ""),
        (1, _) if run.rfind('.') > run.rfind(',') && groups(run.split('.').next()?, ',') => run.replace(',', ""),
        (_, 1) if run.rfind(',') > run.rfind('.') && groups(run.split(',').next()?, '.') => run.replace('.', "").replace(',', "."),
        _ => return None,
    };
    if !clean.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut text = clean.trim_end_matches('.').to_string();
    // Exponent: 1e5, 2.5e-3
    if c.get(n).is_some_and(|e| matches!(e, 'e' | 'E')) {
        let sign = c.get(n + 1).is_some_and(|s| matches!(s, '+' | '-')) as usize;
        if digit(n + 1 + sign) {
            let end = (n + 1 + sign..).find(|i| !digit(*i))?;
            if !c.get(end).is_some_and(|c| is_word(*c)) {
                text.extend(&c[n..end]);
                n = end;
            }
        }
    }
    let v: f64 = text.parse().ok()?;
    Some((v, text.parse::<i128>().ok(), n))
}

/// Tokens and the character offset where each ends.
fn lex(c: &[char]) -> Option<Vec<(Tok, usize)>> {
    let mut out: Vec<(Tok, usize)> = vec![];
    // Open parentheses; true if they belong to a function call, where commas separate arguments.
    let mut open: Vec<bool> = vec![];
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        let glued = i > 0 && !c[i - 1].is_whitespace();
        let after_num = matches!(out.last(), Some((Tok::Num { .. } | Tok::Sym(')'), _)));
        let next = |k: usize| c.get(i + k).copied().unwrap_or(' ');
        if ch == '0' && matches!(next(1), 'x' | 'X' | 'b' | 'B' | 'o' | 'O') {
            let radix = match next(1) {
                'x' | 'X' => 16,
                'b' | 'B' => 2,
                _ => 8,
            };
            let end = (i + 2..).find(|k| !c.get(*k).is_some_and(|c| c.is_digit(radix) || *c == '_')).unwrap();
            let d: String = c[i + 2..end].iter().filter(|c| **c != '_').collect();
            if !c.get(end).is_some_and(|c| c.is_alphanumeric())
                && let Ok(v) = i128::from_str_radix(&d, radix)
            {
                out.push((Tok::Num { v: v as f64, i: Some(v), radix: true }, end));
                i = end;
                continue;
            }
            return None;
        }
        if ch.is_ascii_digit() || (matches!(ch, '.' | ',') && next(1).is_ascii_digit() && !after_num) {
            let (v, int, n) = number(&c[i..], open.last() == Some(&true))?;
            i += n;
            out.push((Tok::Num { v, i: int, radix: false }, i));
            continue;
        }
        if after_num && matches!(ch, 'x' | 'X') && !is_word(next(1)) {
            i += 1;
            out.push((Tok::Sym('*'), i));
            continue;
        }
        if after_num && matches!(ch, '\'' | '"') {
            i += 1;
            out.push((Tok::Word { w: if ch == '"' { "″" } else { "′" }.into(), glued: true }, i));
            continue;
        }
        if is_word(ch) {
            let low = |k: usize| c.get(k).map(|c| c.to_lowercase().next().unwrap_or(*c));
            let long = long_names().iter().find_map(|n| {
                let mut k = i;
                for x in n.chars() {
                    if low(k)? != x {
                        return None;
                    }
                    k += 1;
                }
                // Plural of the last word.
                if low(k) == Some('s') && !n.ends_with('s') {
                    k += 1;
                }
                (!c.get(k).is_some_and(|c| c.is_alphanumeric())).then(|| (n.to_string(), k))
            });
            let (w, end) = long.unwrap_or_else(|| {
                let mut end = (i..).find(|k| !c.get(*k).is_some_and(|c| is_word(*c))).unwrap();
                // Digits only belong to names such as log2 and m2.
                let word: String = (i..end).filter_map(low).collect();
                let digits = (end..).find(|k| !c.get(*k).is_some_and(char::is_ascii_digit)).unwrap();
                let full: String = word.clone() + &c[end..digits].iter().collect::<String>();
                if digits > end && (FUNCS.contains(&full.as_str()) || units::find(&full).is_some()) {
                    end = digits;
                    return (full, end);
                }
                (word, end)
            });
            i = end;
            let sym = match w.as_str() {
                "plus" => Some('+'),
                "minus" => Some('-'),
                "times" => Some('*'),
                "divided" | "over" => Some('/'),
                "percent" => Some('%'),
                "squared" => Some('²'),
                "cubed" => Some('³'),
                "by" if matches!(out.last(), Some((Tok::Sym('/'), _))) => continue,
                _ => None,
            };
            out.push((sym.map_or(Tok::Word { w, glued }, Tok::Sym), i));
            continue;
        }
        let two = (ch, next(1));
        let (sym, n) = match two {
            ('*', '*') => ('^', 2),
            ('<', '<') => ('«', 2),
            ('>', '>') => ('»', 2),
            ('-', '>') => {
                out.push((Tok::Word { w: "to".into(), glued: false }, i + 2));
                i += 2;
                continue;
            }
            ('×' | '·' | '∙' | '⋅', _) => ('*', 1),
            ('÷' | '∕' | ':', _) => ('/', 1),
            ('−' | '–', _) => ('-', 1),
            ('[' | '{', _) => ('(', 1),
            (']' | '}', _) => (')', 1),
            (';', _) => (',', 1),
            ('√', _) => {
                out.push((Tok::Word { w: "sqrt".into(), glued: false }, i + 1));
                i += 1;
                continue;
            }
            ('+' | '-' | '*' | '/' | '^' | '%' | '(' | ')' | ',' | '!' | '&' | '|' | '=' | '²' | '³', _) => (ch, 1),
            _ => return None,
        };
        match sym {
            '(' => open.push(matches!(out.last(), Some((Tok::Word { w, .. }, _)) if FUNCS.contains(&w.as_str()))),
            ')' => drop(open.pop()),
            _ => {}
        }
        i += n;
        out.push((Tok::Sym(sym), i));
    }
    Some(out)
}

// ---- values ----

#[derive(Clone, Copy, Debug)]
struct Val {
    /// In base units when `dim` is set.
    f: f64,
    /// Exact value while the result is a whole number.
    i: Option<i128>,
    pct: bool,
    dim: Dim,
    unit: Option<&'static Unit>,
    /// Nothing but a number with units so far.
    plain: bool,
}

impl Val {
    fn num(f: f64) -> Val {
        Val { f, i: None, pct: false, dim: Dim::Bare, unit: None, plain: false }
    }
    fn int(i: i128) -> Val {
        Val { i: Some(i), ..Val::num(i as f64) }
    }
    fn dim(f: f64, dim: Dim, unit: Option<&'static Unit>) -> Val {
        Val { dim, unit, ..Val::num(f) }
    }
    fn scalar(self) -> Option<f64> {
        (self.dim == Dim::Bare).then_some(self.f)
    }
}

/// Removes float noise left when two nearly equal numbers cancel out.
fn cancel(r: f64, a: f64, b: f64) -> f64 {
    if r.abs() < a.abs().max(b.abs()) * 1e-14 { 0.0 } else { r }
}

fn squared(u: Option<&'static Unit>, sup: &str) -> Option<&'static Unit> {
    u.and_then(|u| units::by_symbol(&format!("{}{sup}", u.sym)))
}

fn mul(a: Val, b: Val) -> Option<Val> {
    use Dim::*;
    if a.dim == Temp || b.dim == Temp {
        return None;
    }
    let f = a.f * b.f;
    Some(match (a.dim, b.dim) {
        (Bare, Bare) => Val { i: a.i.zip(b.i).and_then(|(a, b)| a.checked_mul(b)), ..Val::num(f) },
        (Bare, _) => Val::dim(f, b.dim, b.unit),
        (_, Bare) => Val::dim(f, a.dim, a.unit),
        (Length, Length) => Val::dim(f, Area, squared(a.unit, "²").or(units::by_symbol("m²"))),
        (Length, Area) => Val::dim(f, Volume, squared(a.unit, "³").or(units::by_symbol("m³"))),
        (Area, Length) => Val::dim(f, Volume, squared(b.unit, "³").or(units::by_symbol("m³"))),
        (Speed, Time) | (Time, Speed) => {
            let s = if a.dim == Speed { a.unit } else { b.unit };
            Val::dim(f, Length, units::by_symbol(if s.is_some_and(|u| u.sym == "mph") { "mi" } else { "km" }))
        }
        _ => return None,
    })
}
fn div(a: Val, b: Val) -> Option<Val> {
    use Dim::*;
    if b.f == 0.0 || a.dim == Temp || b.dim == Temp {
        return None;
    }
    let f = a.f / b.f;
    Some(match (a.dim, b.dim) {
        (Bare, Bare) => Val { i: a.i.zip(b.i).filter(|(a, b)| a % b == 0).map(|(a, b)| a / b), ..Val::num(f) },
        (_, Bare) => Val::dim(f, a.dim, a.unit),
        (x, y) if x == y => Val::num(f),
        (Length, Time) => Val::dim(
            f,
            Speed,
            units::by_symbol(if a.unit.is_some_and(|u| u.sym == "mi") {
                "mph"
            } else if b.unit.is_some_and(|u| u.sym == "s") {
                "m/s"
            } else {
                "km/h"
            }),
        ),
        (Length, Speed) => Val::dim(f, Time, units::by_symbol("h")),
        (Area, Length) => Val::dim(f, Length, b.unit),
        (Volume, Area) => Val::dim(f, Length, units::by_symbol("m")),
        (Volume, Length) => Val::dim(f, Area, units::by_symbol("m²")),
        _ => return None,
    })
}
fn pow(a: Val, b: Val) -> Option<Val> {
    let e = b.scalar()?;
    if a.dim == Dim::Length && (e == 2.0 || e == 3.0) {
        let sq = mul(a, a)?;
        return if e == 2.0 { Some(sq) } else { mul(sq, a) };
    }
    let x = a.scalar()?;
    let i = a.i.zip(b.i).and_then(|(a, b)| a.checked_pow(u32::try_from(b).ok()?));
    // Real odd roots of negative numbers.
    let inv = 1.0 / e;
    let f = if x < 0.0 && e.fract() != 0.0 && (inv - inv.round()).abs() < 1e-9 && inv.round() % 2.0 != 0.0 { -(-x).powf(e) } else { x.powf(e) };
    Some(Val { i, ..Val::num(f) })
}
fn factorial(v: Val) -> Option<Val> {
    let n = v.i.filter(|n| v.dim == Dim::Bare && (0..=170).contains(n))?;
    let exact = (1..=n).try_fold(1i128, |a, b| a.checked_mul(b));
    Some(Val { i: exact, ..Val::num((1..=n).fold(1.0, |a, b| a * b as f64)) })
}
fn gcd(a: i128, b: i128) -> i128 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

fn call(name: &str, a: &[Val]) -> Option<Val> {
    let x = *a.first()?;
    // Trigonometry takes angles as they are and plain numbers as radians.
    let ang = || matches!(x.dim, Dim::Bare | Dim::Angle).then_some(x.f);
    let snap = |v: f64| if v.abs() < 1e-15 { 0.0 } else { v };
    let one = |v: f64| (a.len() == 1 && v.is_finite()).then(|| Val::num(v));
    let nums = || a.iter().map(|v| v.scalar()).collect::<Option<Vec<_>>>();
    let pick = |f: fn(f64, f64) -> bool| {
        let d = x.dim;
        a.iter().all(|v| v.dim == d).then(|| a.iter().copied().reduce(|p, q| if f(q.f, p.f) { q } else { p })).flatten().map(|v| Val { plain: false, pct: false, ..v })
    };
    let step = |f: fn(f64) -> f64| {
        if a.len() == 2 {
            let k = 10f64.powi(a[1].i.filter(|n| (-15..=15).contains(n))? as i32);
            return Some(Val::num(f(x.scalar()? * k) / k));
        }
        match x.unit {
            Some(u) if x.dim != Dim::Bare => Some(Val::dim(u.to_base(f(u.of_base(x.f))), x.dim, x.unit)),
            _ => one(f(x.scalar()?)),
        }
    };
    match name {
        "sqrt" if x.dim == Dim::Area => Some(Val::dim(x.f.sqrt(), Dim::Length, units::by_symbol(x.unit?.sym.trim_end_matches('²')).or(units::by_symbol("m")))),
        "sqrt" => one(x.scalar()?.sqrt()),
        "cbrt" => one(x.scalar()?.cbrt()),
        "sin" => one(snap(ang()?.sin())),
        "cos" => one(snap(ang()?.cos())),
        "tan" => (snap(ang()?.cos()) != 0.0).then(|| one(snap(x.f.tan()))).flatten(),
        "asin" | "arcsin" => one(x.scalar()?.asin()),
        "acos" | "arccos" => one(x.scalar()?.acos()),
        "atan" | "arctan" => one(x.scalar()?.atan()),
        "sinh" => one(x.scalar()?.sinh()),
        "cosh" => one(x.scalar()?.cosh()),
        "tanh" => one(x.scalar()?.tanh()),
        "exp" => one(x.scalar()?.exp()),
        "ln" => one(x.scalar()?.ln()),
        "log2" => one(x.scalar()?.log2()),
        "log" | "log10" if a.len() == 1 => one(x.scalar()?.log10()),
        "log" if a.len() == 2 => {
            let v = x.scalar()?.ln() / a[1].scalar()?.ln();
            v.is_finite().then(|| Val::num(if (v - v.round()).abs() < 1e-12 { v.round() } else { v }))
        }
        "abs" if x.dim != Dim::Temp => (a.len() == 1).then(|| Val { f: x.f.abs(), i: x.i.map(i128::abs), pct: false, plain: false, ..x }),
        "round" => step(f64::round),
        "floor" => step(f64::floor),
        "ceil" => step(f64::ceil),
        "min" => pick(|q, p| q < p),
        "max" => pick(|q, p| q > p),
        "sum" => a
            .iter()
            .copied()
            .reduce(|p, q| if p.dim == q.dim { Val { f: p.f + q.f, i: p.i.zip(q.i).and_then(|(a, b)| a.checked_add(b)), plain: false, ..p } } else { Val::num(f64::NAN) }),
        "avg" => {
            let n = nums()?;
            Some(Val::num(n.iter().sum::<f64>() / n.len() as f64))
        }
        "gcd" | "lcm" => {
            let n = a.iter().map(|v| v.i).collect::<Option<Vec<_>>>()?;
            let v = n.into_iter().reduce(|p, q| if name == "gcd" { gcd(p, q) } else { (p / gcd(p, q).max(1)).checked_mul(q).unwrap_or(0).abs() })?;
            (v != 0).then(|| Val::int(v))
        }
        _ => None,
    }
}

// ---- parser ----

struct Parser<'a> {
    t: &'a [(Tok, usize)],
    at: usize,
    /// Things done beyond reading a number; without any, there is nothing to show.
    ops: u32,
    depth: u32,
    /// Kind of the value before any conversion.
    dim: Dim,
}

fn conversion_word(w: &str) -> bool {
    matches!(w, "in" | "to" | "as" | "into")
}

impl Parser<'_> {
    fn tok(&self, k: usize) -> Option<&Tok> {
        self.t.get(self.at + k).map(|t| &t.0)
    }
    fn sym(&mut self, c: char) -> bool {
        let hit = matches!(self.tok(0), Some(Tok::Sym(s)) if *s == c);
        self.at += hit as usize;
        hit
    }
    fn word(&self, k: usize) -> Option<&str> {
        match self.tok(k) {
            Some(Tok::Word { w, .. }) => Some(w),
            _ => None,
        }
    }
    fn eat(&mut self, w: &str) -> bool {
        let hit = self.word(0) == Some(w);
        self.at += hit as usize;
        hit
    }

    fn bits(&mut self) -> Option<Val> {
        let mut v = self.shift()?;
        loop {
            let op: fn(i128, i128) -> i128 = if self.sym('&') {
                |a, b| a & b
            } else if self.sym('|') {
                |a, b| a | b
            } else if self.eat("xor") {
                |a, b| a ^ b
            } else {
                return Some(v);
            };
            let r = self.shift()?;
            self.ops += 1;
            v = Val::int(op(v.i?, r.i?));
        }
    }
    fn shift(&mut self) -> Option<Val> {
        let mut v = self.sum()?;
        loop {
            let left = self.sym('«');
            if !left && !self.sym('»') {
                return Some(v);
            }
            let r = self.sum()?;
            self.ops += 1;
            let n = u32::try_from(r.i?).ok().filter(|n| *n < 127)?;
            v = Val::int(if left { v.i?.checked_mul(1i128.checked_shl(n)?)? } else { v.i? >> n });
        }
    }
    fn sum(&mut self) -> Option<Val> {
        let mut v = self.product()?;
        loop {
            let sign = if self.sym('+') {
                1.0
            } else if self.sym('-') {
                -1.0
            } else {
                return Some(v);
            };
            let r = self.product()?;
            self.ops += 1;
            v = if r.pct && !v.pct {
                if v.dim == Dim::Temp {
                    return None;
                }
                Val { f: v.f * (1.0 + sign * r.f), i: None, plain: false, ..v }
            } else if v.dim != r.dim || v.dim == Dim::Temp {
                return None;
            } else {
                let f = cancel(v.f + sign * r.f, v.f, r.f);
                let i = v.i.zip(r.i).and_then(|(a, b)| if sign > 0.0 { a.checked_add(b) } else { a.checked_sub(b) });
                Val { f, i, plain: false, ..v }
            };
        }
    }
    /// A number, function, constant or bracket starts here, so what precedes is multiplied by it.
    fn operand_next(&self) -> bool {
        match self.tok(0) {
            Some(Tok::Num { .. } | Tok::Sym('(')) => true,
            Some(Tok::Word { w, .. }) => FUNCS.contains(&w.as_str()) || matches!(w.as_str(), "pi" | "tau" | "e" | "π"),
            _ => false,
        }
    }
    fn product(&mut self) -> Option<Val> {
        let mut v = self.unary()?;
        loop {
            let bracket = self.at > 0 && matches!(self.t[self.at - 1].0, Tok::Sym(')'));
            if self.sym('*') {
                v = mul(v, self.unary()?)?;
            } else if self.sym('/') {
                v = div(v, self.unary()?)?;
            } else if self.sym('%') || self.eat("mod") {
                let r = self.unary()?;
                if r.f == 0.0 || v.dim != r.dim {
                    return None;
                }
                v = Val { f: v.f.rem_euclid(r.f), i: v.i.zip(r.i).map(|(a, b)| a.rem_euclid(b)), pct: false, plain: false, ..v };
            } else if self.eat("of") {
                v = mul(v, self.unary()?)?;
            } else if v.pct && self.eat("off") {
                let r = self.unary()?;
                v = Val { f: r.f * (1.0 - v.f), i: None, plain: false, pct: false, ..r };
            } else if v.pct && self.eat("on") {
                let r = self.unary()?;
                v = Val { f: r.f * (1.0 + v.f), i: None, plain: false, pct: false, ..r };
            } else if self.operand_next() && (bracket || !matches!(self.tok(0), Some(Tok::Num { .. }))) && v.dim == Dim::Bare && !v.pct {
                v = mul(v, self.power()?)?;
            } else {
                return Some(v);
            }
            self.ops += 1;
        }
    }
    fn unary(&mut self) -> Option<Val> {
        self.depth += 1;
        if self.depth > 60 {
            return None;
        }
        let r = if self.sym('-') {
            self.unary().map(|v| match v.unit {
                Some(u) if v.dim == Dim::Temp => Val { f: u.to_base(-u.of_base(v.f)), ..v },
                _ => Val { f: -v.f, i: v.i.map(|i| -i), ..v },
            })
        } else if self.sym('+') {
            self.unary()
        } else {
            self.power()
        };
        self.depth -= 1;
        r
    }
    fn power(&mut self) -> Option<Val> {
        let v = self.postfix()?;
        if self.sym('^') {
            let e = self.unary()?;
            self.ops += 1;
            return pow(v, e);
        }
        Some(v)
    }
    /// Whether the word here is a unit rather than a keyword that is spelled the same.
    fn unit_here(&self) -> Option<&'static Unit> {
        let w = self.word(0)?;
        let u = units::find(w)?;
        if w == "in" {
            let target = match self.tok(1) {
                Some(Tok::Word { w, .. }) => !conversion_word(w) && units::find(w).is_none_or(|u| u.dim != Dim::Length),
                Some(Tok::Sym(c)) => *c == '%',
                _ => false,
            };
            return (!target).then_some(u);
        }
        (!(w == "min" && self.tok(1) == Some(&Tok::Sym('(')))).then_some(u)
    }
    fn postfix(&mut self) -> Option<Val> {
        let mut v = self.primary()?;
        loop {
            if self.sym('!') {
                v = factorial(v)?;
            } else if self.sym('²') {
                v = pow(v, Val::int(2))?;
            } else if self.sym('³') {
                v = pow(v, Val::int(3))?;
            } else if self.tok(0) == Some(&Tok::Sym('%')) && v.dim == Dim::Bare && !v.pct {
                self.at += 1;
                // "10 % 3" is a remainder, "10 %" and "10% of 3" are percentages.
                if self.operand_next() && self.word(0) != Some("e") {
                    self.at -= 1;
                    return Some(v);
                }
                v = Val { pct: true, ..Val::num(v.f / 100.0) };
            } else if v.dim == Dim::Bare && !v.pct && v.plain && matches!(self.tok(0), Some(Tok::Word { w, glued: true }) if w == "k") && !self.word(1).is_some_and(conversion_word)
            {
                self.at += 1;
                v = Val { plain: true, ..mul(v, Val::int(1000))? };
                continue;
            } else if v.dim == Dim::Bare
                && !v.pct
                && let Some(u) = self.unit_here()
            {
                self.at += 1;
                self.ops += 1;
                v = Val { plain: v.plain, ..Val::dim(u.to_base(v.f), u.dim, Some(u)) };
                if v.plain {
                    v = self.compound(v, u)?;
                }
                continue;
            } else {
                return Some(v);
            }
            self.ops += 1;
        }
    }
    /// "5 ft 11 in", "1 h 30 min", 5'11"
    fn compound(&mut self, mut v: Val, mut last: &'static Unit) -> Option<Val> {
        while let Some(&Tok::Num { v: n, .. }) = self.tok(0) {
            self.at += 1;
            let next = match self.unit_here() {
                Some(u) => {
                    self.at += 1;
                    u
                }
                None if last.sym == "ft" && self.tok(0).is_none_or(|t| matches!(t, Tok::Word { w, .. } if conversion_word(w))) => units::by_symbol("in")?,
                None => return None,
            };
            if next.dim != last.dim || next.k >= last.k || next.dim == Dim::Temp {
                return None;
            }
            v = Val { f: v.f + next.to_base(n) * if v.f < 0.0 { -1.0 } else { 1.0 }, unit: Some(next), ..v };
            last = next;
        }
        Some(v)
    }
    fn primary(&mut self) -> Option<Val> {
        let t = self.tok(0)?.clone();
        self.at += 1;
        match t {
            Tok::Num { v, i, radix } => {
                self.ops += radix as u32;
                Some(Val { f: v, i, plain: true, ..Val::num(v) })
            }
            Tok::Sym('(') => {
                let v = self.bits()?;
                if !self.sym(')') && self.tok(0).is_some() {
                    return None;
                }
                Some(Val { plain: false, ..v })
            }
            Tok::Word { w, .. } if FUNCS.contains(&w.as_str()) => {
                let mut args = vec![];
                if self.sym('(') {
                    loop {
                        args.push(self.bits()?);
                        if !self.sym(',') {
                            break;
                        }
                    }
                    if !self.sym(')') && self.tok(0).is_some() {
                        return None;
                    }
                } else {
                    args.push(self.power()?);
                }
                self.ops += 1;
                call(&w, &args)
            }
            Tok::Word { w, .. } => match w.as_str() {
                "pi" | "π" | "tau" => {
                    self.ops += 1;
                    Some(Val::num(if w == "tau" { std::f64::consts::TAU } else { std::f64::consts::PI }))
                }
                "e" => Some(Val::num(std::f64::consts::E)),
                _ => None,
            },
            _ => None,
        }
    }

    fn top(&mut self) -> Option<(String, String)> {
        // "km to mi"
        let one = self.word(0).is_some_and(|w| units::find(w).is_some()) && self.word(1).is_some_and(conversion_word) && self.t.len() > 2;
        let v = if one {
            let u = units::find(self.word(0)?)?;
            self.at += 1;
            Val::dim(u.to_base(1.0), u.dim, Some(u))
        } else {
            self.bits()?
        };
        self.dim = v.dim;
        let keyword = self.word(0).filter(|w| conversion_word(w)).map(str::to_string);
        self.at += keyword.is_some() as usize;
        if let Some(k) = &keyword
            && self.tok(0).is_none()
        {
            // "12 ft in"
            return if k == "in" && v.dim == Dim::Length { quantity(v.f, units::by_symbol("in")?) } else { None };
        }
        if keyword.is_some() && self.sym('%') {
            self.ops += 1;
            let mut f = v.scalar()?;
            if self.eat("of") {
                f /= self.bits()?.scalar().filter(|d| *d != 0.0)?;
            }
            let (t, c) = number_text(f * 100.0, None)?;
            return self.tok(0).is_none().then(|| (t + "%", c));
        }
        if let Some(w) = self.word(0).map(str::to_string) {
            self.at += 1;
            if self.tok(0).is_some() {
                return None;
            }
            self.ops += 1;
            let base = |radix: u32, prefix: &str| {
                let i = v.i.or_else(|| (v.f.fract() == 0.0 && v.f.abs() < 1e15).then_some(v.f as i128)).filter(|_| v.dim == Dim::Bare)?;
                let (mut n, mut d) = (i.unsigned_abs(), vec![]);
                while n > 0 || d.is_empty() {
                    d.push(char::from_digit((n % radix as u128) as u32, radix)?.to_ascii_uppercase());
                    n /= radix as u128;
                }
                let s = format!("{}{prefix}{}", if i < 0 { "-" } else { "" }, d.iter().rev().collect::<String>());
                Some((s.clone(), s))
            };
            return match w.as_str() {
                "hex" | "hexadecimal" if keyword.is_some() => base(16, "0x"),
                "bin" | "binary" if keyword.is_some() => base(2, "0b"),
                "oct" | "octal" if keyword.is_some() => base(8, "0o"),
                "dec" | "decimal" if keyword.is_some() => number_text(v.scalar()?, v.i),
                _ => {
                    let u = units::find(&w)?;
                    // A plain number is taken as radians: "asin(1) in deg".
                    let ok = u.dim == v.dim || (u.dim == Dim::Angle && v.dim == Dim::Bare && !v.plain);
                    let implied = keyword.is_some() || v.unit.is_some_and(|q| q.sym == "in");
                    (ok && implied).then(|| quantity(v.f, u)).flatten()
                }
            };
        }
        if self.tok(0).is_some() || keyword.is_some() {
            return None;
        }
        match v.unit {
            Some(u) if v.plain => quantity(v.f, units::by_symbol(u.alt)?),
            Some(u) => quantity(v.f, u),
            None => number_text(v.f, v.i),
        }
    }
}

fn arithmetic(s: &str) -> Option<Answer> {
    let c: Vec<char> = s.chars().collect();
    let mut t = lex(&c)?;
    while matches!(t.last(), Some((Tok::Sym('='), _))) {
        t.pop();
    }
    if matches!(t.first(), Some((Tok::Sym('='), _))) {
        t.remove(0);
    }
    // "3d", "4k", "7z": more likely a name than a quantity.
    if let [(Tok::Num { .. }, _), (Tok::Word { w, glued: true }, _)] = &t[..]
        && w.chars().count() == 1
        && w.is_ascii()
    {
        return None;
    }
    let mut unfinished = false;
    let mut target: Option<String> = None;
    // While typing, the end of the input may not make sense yet: use as much as does.
    for _ in 0..4 {
        let mut p = Parser { t: &t, at: 0, ops: 0, depth: 0, dim: Dim::Bare };
        if let Some((text, copy)) = p.top() {
            // Nothing to work out, or converting to something that does not fit.
            if p.ops == 0 && !unfinished || target.is_some_and(|w| p.dim != Dim::Bare && !units::UNITS.iter().any(|u| u.dim == p.dim && u.names().any(|n| n.starts_with(&w)))) {
                return None;
            }
            let end = t.last()?.1;
            return Some(Answer { text, copy, note: format!("{} =", c[..end].iter().collect::<String>().trim()) });
        }
        match t.pop()?.0 {
            Tok::Sym(')' | '!') | Tok::Num { .. } => return None,
            Tok::Sym(_) => unfinished = true,
            Tok::Word { w, .. } => {
                let known = |l: &[&str]| l.iter().any(|k| k.starts_with(w.as_str()));
                if !known(FUNCS) && !known(WORDS) && !units::is_prefix(&w) {
                    return None;
                }
                // An unfinished target takes its "in" with it.
                if matches!(t.last(), Some((Tok::Word { w, .. }, _)) if conversion_word(w)) {
                    t.pop();
                    target = Some(w);
                }
            }
        }
    }
    None
}

// ---- formatting ----

fn group(int: &str) -> String {
    let (sign, d) = int.strip_prefix('-').map_or(("", int), |d| ("-", d));
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}")
}

fn superscript(n: i32) -> String {
    n.to_string().chars().map(|c| if c == '-' { '⁻' } else { ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'][c.to_digit(10).unwrap_or(0) as usize] }).collect()
}

/// `digits` significant digits, trailing zeros removed.
fn decimal(v: f64, digits: i32) -> Option<(String, String)> {
    if !v.is_finite() {
        return None;
    }
    let a = v.abs();
    let trim = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if a != 0.0 && !(1e-7..1e15).contains(&a) {
        let e = format!("{:.*e}", (digits - 1).min(9) as usize, v);
        let (m, x) = e.split_once('e')?;
        let m = trim(m.to_string());
        return Some((format!("{m} × 10{}", superscript(x.parse().ok()?)), format!("{m}e{x}")));
    }
    let places = if a == 0.0 { 0 } else { (digits - 1 - a.log10().floor() as i32).clamp(0, 15) };
    let plain = trim(format!("{v:.*}", places as usize));
    let plain = if plain == "-0" { "0".to_string() } else { plain };
    let shown = match plain.split_once('.') {
        Some((i, f)) => format!("{}.{f}", group(i)),
        None => group(&plain),
    };
    Some((shown, plain))
}

fn number_text(f: f64, i: Option<i128>) -> Option<(String, String)> {
    match i {
        Some(i) => {
            let s = i.to_string();
            Some((if s.len() > 27 { decimal(i as f64, 10)?.0 } else { group(&s) }, s))
        }
        None => decimal(f, 12),
    }
}

fn quantity(base: f64, u: &Unit) -> Option<(String, String)> {
    let v = u.of_base(base);
    // Conversions rarely need more; the clipboard gets the rest.
    let whole = v.abs().max(1.0).log10().floor() as i32 + 1;
    let (shown, _) = decimal(v, 6.max(whole + 2))?;
    let (_, copy) = decimal(v, 12)?;
    // Singular for the units that are written out.
    let sym = if shown == "1" && u.sym.len() > 3 && u.dim == Dim::Time { if u.sym == "centuries" { "century" } else { u.sym.trim_end_matches('s') } } else { u.sym };
    let gap = if matches!(sym, "°") { "" } else { " " };
    Some((format!("{shown}{gap}{sym}"), copy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str) -> Option<Answer> {
        eval(s, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), true)
    }
    fn is(s: &str, want: &str) {
        assert_eq!(run(s).map(|a| a.text).as_deref(), Some(want), "{s}");
    }
    fn none(s: &str) {
        assert_eq!(run(s), None, "{s}");
    }

    #[test]
    fn arithmetic() {
        is("1+1", "2");
        is("2+3*4", "14");
        is("(2+3)*4", "20");
        is("2^10", "1,024");
        is("2**3**2", "512");
        is("-2^2", "-4");
        is("2^-1", "0.5");
        is("10/4", "2.5");
        is("7 mod 3", "1");
        is("10 % 3", "1");
        is("-7 % 3", "2");
        is("0.1+0.2", "0.3");
        is("0.3-0.1-0.2", "0");
        is("5!", "120");
        is("2(3+4)", "14");
        is("(1+2)(3)", "9");
        is("1920x1080", "2,073,600");
        is("3 × 4 ÷ 2", "6");
        is("1/3", "0.333333333333");
        is("--5+1", "6");
        is("=2+2", "4");
        is("2+2=", "4");
        is("5k*3", "15,000");
        is("3 squared", "9");
        is("12 divided by 4", "3");
        is("3 plus 4 times 2", "11");
        is("5²", "25");
        is("-8^(1/3)", "-2");
        is("1e3+1", "1,001");
        is("2.5e-3*2", "0.005");
    }
    #[test]
    fn big_and_small() {
        is("2^64", "18,446,744,073,709,551,616");
        is("20!", "2,432,902,008,176,640,000");
        is("2^200", "1.606938044 × 10⁶⁰");
        assert_eq!(run("2^200").unwrap().copy, "1.606938044e60");
        is("1/3e9", "3.333333333 × 10⁻¹⁰");
        is("999999999999+1", "1,000,000,000,000");
        is("123456789*1000", "123,456,789,000");
    }
    #[test]
    fn percentages() {
        is("18% of 240", "43.2");
        is("240 + 18%", "283.2");
        is("240 - 18%", "196.8");
        is("240 * 18%", "43.2");
        is("240 / 50%", "480");
        is("50% + 10%", "0.6");
        is("20% off 80", "64");
        is("20% on 80", "96");
        is("18% of (200+40)", "43.2");
        is("18% of 240 + 1", "44.2");
        is("1/4 in %", "25%");
        is("30 as % of 120", "25%");
        is("240 + 18% + 10", "293.2");
        is("7 percent of 200", "14");
        is("1/2 of 30", "15");
    }
    #[test]
    fn while_typing() {
        none("1");
        none("18");
        is("18%", "0.18");
        is("18% o", "0.18");
        is("18% of", "0.18");
        is("18% of ", "0.18");
        is("18% of 2", "0.36");
        is("18% of 24", "4.32");
        is("240 +", "240");
        is("240 + 1", "241");
        is("(1+2", "3");
        is("2*(3+", "6");
        is("sqrt(1", "1");
        is("sqrt(16", "4");
        is("2+sq", "2");
        is("12 ft in", "144 in");
        is("12 ft in m", "3.6576 m");
        is("12 ft in me", "3.6576 m");
        is("12 ft to c", "3.6576 m");
        assert_eq!(run("18% of").unwrap().note, "18% =");
        assert_eq!(run(" 18% of 240 ").unwrap().note, "18% of 240 =");
    }
    #[test]
    fn functions() {
        is("sqrt(16)", "4");
        is("sqrt 16 + 9", "13");
        is("√2", "1.41421356237");
        is("sin(pi)", "0");
        is("cos(pi/2)", "0");
        is("sin 30 deg", "0.5");
        is("sin(30°)", "0.5");
        is("cos(60 deg)", "0.5");
        is("tan(45°)", "1");
        none("tan(90°)");
        is("ln(e)", "1");
        is("log(1000)", "3");
        is("log(8, 2)", "3");
        is("log(8,2)", "3");
        is("log2(1024)", "10");
        is("log2 8", "3");
        is("max(1, 5, 3)", "5");
        is("min(2,1)", "1");
        is("round(2.567, 2)", "2.57");
        is("abs(-3)", "3");
        is("gcd(12, 18)", "6");
        is("lcm(4,6)", "12");
        is("avg(1,2,6)", "3");
        is("asin(1) in deg", "90°");
        is("pi", "3.14159265359");
        is("2pi", "6.28318530718");
        is("2 π", "6.28318530718");
        none("sqrt(-1)");
        none("1/0");
        none("ln(0)");
    }
    #[test]
    fn number_formats() {
        is("1,234.5+1", "1,235.5");
        is("1,234+1", "1,235");
        is("1,234,567+1", "1,234,568");
        is("1.234,5+1", "1,235.5");
        is("1.234.567+1", "1,234,568");
        is("3,5*2", "7");
        is("0,125*8", "1");
        is("1'000*2", "2,000");
        is("1_000*2", "2,000");
        is(".5+.5", "1");
        is("5.+1", "6");
        none("1,23,4+1");
        assert_eq!(run("1000*1000").unwrap().copy, "1000000");
    }
    #[test]
    fn bases() {
        is("0xff", "255");
        is("0b1010", "10");
        is("0o17", "15");
        is("255 in hex", "0xFF");
        is("255 to bin", "0b11111111");
        is("8 in octal", "0o10");
        is("0xff + 1", "256");
        is("0xff + 1 in hex", "0x100");
        is("0b101 in dec", "5");
        is("1 << 8", "256");
        is("0xf0 & 0x3c", "48");
        is("6 xor 3", "5");
        is("-255 in hex", "-0xFF");
        none("1.5 in hex");
        none("0x");
    }
    #[test]
    fn units() {
        is("12 ft in m", "3.6576 m");
        is("12ft in m", "3.6576 m");
        is("12 ft", "3.6576 m");
        is("10 in", "25.4 cm");
        is("10 in in cm", "25.4 cm");
        is("10 in to mm", "254 mm");
        is("5 ft 11 in in cm", "180.34 cm");
        is("5'11\" in cm", "180.34 cm");
        is("5'11 to cm", "180.34 cm");
        is("5 km + 300 m", "5.3 km");
        is("5 km + 300 m in mi", "3.29327 mi");
        is("1 km in mi", "0.621371 mi");
        is("km to mi", "0.621371 mi");
        is("70 kg in lb", "154.324 lb");
        is("2 lbs to g", "907.185 g");
        is("72 f in c", "22.2222 °C");
        is("72°F", "22.2222 °C");
        is("-40 c in f", "-40 °F");
        is("0 c to k", "273.15 K");
        is("300k to c", "26.85 °C");
        is("100 degrees fahrenheit in celsius", "37.7778 °C");
        is("2 cups in ml", "473.176 mL");
        is("1 gallon in l", "3.78541 L");
        is("100 km/h in mph", "62.1371 mph");
        is("60 miles per hour to kph", "96.5606 km/h");
        is("10 m/s", "36 km/h");
        is("100 sq ft in m2", "9.2903 m²");
        is("1 acre in square meters", "4,046.86 m²");
        is("90 min", "1.5 h");
        is("1 h 30 min in min", "90 min");
        is("3 days in hours", "72 h");
        is("24 h in days", "1 day");
        is("2 weeks in days", "14 days");
        is("1 gb in mb", "1,000 MB");
        is("1 gib in mib", "1,024 MiB");
        is("100 mbit in mb", "12.5 MB");
        is("90° in rad", "1.5708 rad");
        is("5 m * 3 m", "15 m²");
        is("5 ft * 3 ft", "15 ft²");
        is("100 km / 2 h", "50 km/h");
        is("60 mph * 2 h", "120 mi");
        is("10 km / 2 km", "5");
        is("2 * 3 kg", "6 kg");
        is("3 kg + 10%", "3.3 kg");
        is("32 psi in bar", "2.20632 bar");
        is("5 -> hex", "0x5");
        is("5 kg in m", "11.0231 lb");
        none("5 kg in km");
        none("5 kg + 3 m");
        none("20 c + 5 c");
        assert_eq!(run("1 km in mi").unwrap().copy, "0.621371192237");
    }
    #[test]
    fn not_maths() {
        for s in [
            "",
            " ",
            "chrome",
            "vs code",
            "7-zip",
            "7 zip",
            "7z",
            "3d",
            "4k",
            "2048",
            "e",
            "c",
            "c++",
            "in",
            "min",
            "max",
            "notepad++",
            "office 365",
            "half-life 2",
            "1password",
            "f.lux",
            "a+b",
            "3d viewer",
            "left 4 dead",
            "obs",
            "word",
            "9 to 5",
            "24 hour fitness",
            "+",
            "-",
            "(",
            "()",
            ".",
            "%",
            "hex",
            "to",
            "5 5",
            "100 usd in eur",
            "2 point hospital",
            "log",
            "sin",
            "mp3",
        ] {
            none(s);
        }
    }
    #[test]
    fn never_panics() {
        let parts = [
            "1", "2.5", "(", ")", "+", "-", "*", "/", "%", "^", "!", "of", "in", "ft", "m", "sqrt", "0x", ",", "'", "\"", "e", "days", "until", "24", "dec", "pi", "²", "é", "漢",
            "<<", " ",
        ];
        let check = |starts: &[&str]| {
            for a in starts {
                for b in parts {
                    for c in parts {
                        for d in parts {
                            let _ = run(&format!("{a}{b}{c}{d}"));
                        }
                        let _ = run(&format!("{a} {b} {c}"));
                    }
                }
            }
        };
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        std::thread::scope(|scope| {
            for starts in parts.chunks(parts.len().div_ceil(workers)) {
                scope.spawn(move || check(starts));
            }
        });
        let _ = run(&"(".repeat(199));
        let _ = run(&"-".repeat(199));
        let _ = run("99999999999999999999999999999999999999999*2");
        let _ = run("2^99999");
        let _ = run("171!");
    }
}
