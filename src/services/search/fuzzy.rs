//! Scores how well a typed query matches a name.

/// Lower case without accents, one char per input char.
pub fn fold(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' | 'ș' => 's',
        'ť' | 'ț' | 'ţ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

/// A folded query, split into words.
pub struct Query {
    all: Vec<char>,
    words: Vec<Vec<char>>,
}

impl Query {
    pub fn new(q: &str) -> Query {
        let words: Vec<Vec<char>> = q.split_whitespace().map(|w| w.chars().map(fold).collect()).collect();
        Query { all: words.join(&' '), words }
    }
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    pub fn len(&self) -> usize {
        self.all.len()
    }
}

struct Name {
    c: Vec<char>,
    /// Indices where words start; camel case and digits count.
    starts: Vec<usize>,
    /// Starts after a space or punctuation only.
    hard: Vec<usize>,
}

fn name(s: &str) -> Name {
    let raw: Vec<char> = s.chars().collect();
    let (mut starts, mut hard) = (vec![], vec![]);
    for (i, c) in raw.iter().enumerate() {
        if !c.is_alphanumeric() {
            continue;
        }
        let p = i.checked_sub(1).map(|i| raw[i]);
        let after_gap = p.is_none_or(|p| !p.is_alphanumeric());
        let camel = p.is_some_and(|p| (c.is_uppercase() && p.is_lowercase()) || (c.is_ascii_digit() != p.is_ascii_digit()))
            || (c.is_uppercase() && p.is_some_and(char::is_uppercase) && raw.get(i + 1).is_some_and(|n| n.is_lowercase()));
        if after_gap {
            hard.push(i);
        }
        if after_gap || camel {
            starts.push(i);
        }
    }
    Name { c: raw.iter().copied().map(fold).collect(), starts, hard }
}

fn at(n: &[char], i: usize, q: &[char]) -> bool {
    n.get(i..i + q.len()).is_some_and(|s| s == q)
}
fn find(n: &[char], q: &[char]) -> Option<usize> {
    (0..n.len().checked_sub(q.len())? + 1).find(|i| at(n, *i, q))
}

/// Every query letter continues a run or starts a word: "vscode", "viscode", "gimg".
fn by_words(n: &Name, q: &[char]) -> bool {
    fn go(n: &Name, q: &[char], next: usize, budget: &mut u32) -> bool {
        if q.is_empty() {
            return true;
        }
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        (n.c.get(next) == Some(&q[0]) && go(n, &q[1..], next + 1, budget)) || n.starts.iter().any(|s| *s > next && n.c[*s] == q[0] && go(n, &q[1..], s + 1, budget))
    }
    let mut budget = 400;
    n.starts.iter().any(|s| n.c[*s] == q[0] && go(n, &q[1..], s + 1, &mut budget))
}

/// Edit distance between `q` and the best prefix of `n`; swapped neighbours count once.
fn typo(q: &[char], n: &[char]) -> usize {
    let w = n.len().min(q.len() + 2);
    let mut prev2: Vec<usize> = vec![];
    let mut prev: Vec<usize> = (0..=w).collect();
    for i in 1..=q.len() {
        let mut row = vec![i; w + 1];
        for j in 1..=w {
            let sub = prev[j - 1] + (q[i - 1] != n[j - 1]) as usize;
            row[j] = sub.min(prev[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && q[i - 1] == n[j - 2] && q[i - 2] == n[j - 1] {
                row[j] = row[j].min(prev2[j - 2] + 1);
            }
        }
        prev2 = std::mem::replace(&mut prev, row);
    }
    prev.into_iter().min().unwrap_or(usize::MAX)
}

/// 0..1000, or `None` if the name does not match.
pub fn score(q: &Query, s: &str) -> Option<f32> {
    if q.is_empty() {
        return None;
    }
    let n = name(s);
    // Shorter names win ties.
    let short = (n.c.len() as f32 - q.len() as f32).max(0.0).min(40.0);
    let a = &q.all[..];
    if n.c == a {
        return Some(1000.0);
    }
    if at(&n.c, 0, a) {
        // Whole first word beats part of it.
        let whole = n.c.get(a.len()).is_some_and(|c| !c.is_alphanumeric());
        return Some(if whole { 940.0 } else { 900.0 } - short);
    }
    if n.hard.iter().any(|i| at(&n.c, *i, a)) {
        return Some(820.0 - short);
    }
    if q.words.len() > 1 {
        let hit = |w: &Vec<char>| {
            if n.starts.iter().any(|i| at(&n.c, *i, w)) {
                1.0
            } else if w.len() > 2 && find(&n.c, w).is_some() {
                0.7
            } else if w.len() > 3 && n.hard.iter().any(|i| typo(w, &n.c[*i..]) <= 1) {
                0.6
            } else {
                0.0
            }
        };
        let k: Vec<f32> = q.words.iter().map(hit).collect();
        if k.iter().all(|k| *k > 0.0) {
            return Some(780.0 * k.iter().sum::<f32>() / k.len() as f32 - short);
        }
    }
    let joined: Vec<char> = a.iter().copied().filter(|c| *c != ' ').collect();
    // "wifi" for "Wi-Fi", "7zip" for "7-Zip"
    if n.starts.len() > 1 && joined.len() > 2 && n.c.iter().filter(|c| c.is_alphanumeric()).take(joined.len()).eq(&joined) {
        return Some(850.0 - short);
    }
    if n.starts.iter().any(|i| at(&n.c, *i, &joined)) {
        return Some(760.0 - short);
    }
    if joined.len() > 1 {
        let initials: Vec<char> = n.starts.iter().map(|i| n.c[*i]).collect();
        if at(&initials, 0, &joined) {
            return Some(740.0 - short);
        }
        if by_words(&n, &joined) {
            return Some(660.0 - short);
        }
    }
    if joined.len() > 1
        && let Some(i) = find(&n.c, a)
    {
        return Some(560.0 - short - (i as f32).min(20.0));
    }
    if joined.len() >= 4 {
        let allowed = if joined.len() >= 8 { 2 } else { 1 };
        let d = n.hard.iter().filter(|i| n.c[**i] == a[0] || joined.len() >= 5).map(|i| typo(a, &n.c[*i..])).min().unwrap_or(9);
        if d <= allowed {
            return Some(420.0 - 90.0 * d as f32 - short);
        }
    }
    None
}

/// The higher of two scores.
pub fn best(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    a.into_iter().chain(b).reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPS: &[&str] = &[
        "Visual Studio Code",
        "Visual Studio 2022",
        "Discord",
        "Spotify",
        "Microsoft Edge",
        "Terminal",
        "PowerShell 7 (x64)",
        "OneDrive",
        "Paint",
        "Notepad",
        "Notepad++",
        "Google Chrome",
        "Calculator",
        "Settings",
        "File Explorer",
        "Photos",
        "OBS Studio",
        "Character Map",
        "GitHub Desktop",
        "Word",
        "Excel",
        "PowerPoint",
        "OneNote",
        "Pokémon",
        "VLC media player",
        "7-Zip File Manager",
    ];
    fn top(q: &str) -> &'static str {
        let k = Query::new(q);
        APPS.iter().filter_map(|a| Some((score(&k, a)?, *a))).max_by(|a, b| a.0.total_cmp(&b.0)).map_or("", |a| a.1)
    }

    #[test]
    fn ranking() {
        for (q, want) in [
            ("vsc", "Visual Studio Code"),
            ("vs code", "Visual Studio Code"),
            ("vscode", "Visual Studio Code"),
            ("code", "Visual Studio Code"),
            ("visual studio code", "Visual Studio Code"),
            ("dis", "Discord"),
            ("discrod", "Discord"),
            ("dicsord", "Discord"),
            ("spotfy", "Spotify"),
            ("edge", "Microsoft Edge"),
            ("chrome", "Google Chrome"),
            ("chorme", "Google Chrome"),
            ("crome", "Google Chrome"),
            ("notepad", "Notepad"),
            ("notepad+", "Notepad++"),
            ("ps", "PowerShell 7 (x64)"),
            ("od", "OneDrive"),
            ("drive", "OneDrive"),
            ("word", "Word"),
            ("pokemon", "Pokémon"),
            ("vlc", "VLC media player"),
            ("7zip", "7-Zip File Manager"),
            ("7-zip", "7-Zip File Manager"),
            ("explorer", "File Explorer"),
            ("obs", "OBS Studio"),
            ("ghd", "GitHub Desktop"),
            ("calclator", "Calculator"),
            ("TERM", "Terminal"),
        ] {
            assert_eq!(top(q), want, "{q}");
        }
    }
    #[test]
    fn no_match() {
        for q in ["", " ", "zzz", "qwertyuiop", "xx", "18%", "漢字"] {
            assert_eq!(top(q), "", "{q:?}");
        }
    }
    #[test]
    fn order_of_kinds() {
        let s = |q: &str, n: &str| score(&Query::new(q), n).unwrap_or(0.0);
        assert!(s("pa", "Paint") > s("pa", "Control Panel"));
        assert!(s("pan", "Control Panel") > s("pan", "Companion"));
        assert!(s("cp", "Control Panel") > s("cp", "Recpad"));
        assert!(s("paint", "Paint") > s("paint", "Paint 3D"));
    }
}
