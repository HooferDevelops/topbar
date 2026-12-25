//! Pinned apps: the first import from the Windows taskbar, and edits to the list.
use super::scan::{model, rescan};
use super::shell::{self, Known, Resolver, Source};
use crate::config;
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::core::w;

const MARKER: &str = "pins-imported";

/// Copies the user's taskbar pins into the config, once.
pub fn import() {
    let marker = config::dir().join(MARKER);
    if marker.exists() {
        return;
    }
    if config::get().launcher.pinned.is_empty() {
        let pins = taskbar_pins(&config::dir().join("pins"));
        config::update(|c| {
            if c.launcher.pinned.is_empty() {
                c.launcher.pinned = pins;
            }
        });
    }
    let _ = std::fs::write(marker, b"");
}

fn pinned_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar")
}

/// Entries for `config.launcher.pinned`, in taskbar order. Shortcuts that only work as such are
/// copied to `keep`, because Windows deletes its own when the user unpins there.
pub fn taskbar_pins(keep: &Path) -> Vec<String> {
    let links: Vec<PathBuf> =
        std::fs::read_dir(pinned_folder()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))).collect();
    let names: Vec<String> = links.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
    let resolver = Resolver::new();
    let mut out: Vec<String> = vec![];
    for p in order(&taskband(), &names) {
        let entry = match p {
            Found::App(id) => shell::known_app(&id).map(|_| id),
            Found::Link(i) => shell::shortcut(&resolver, &links[i]).and_then(|k| entry_for(&k, keep)),
        };
        if let Some(e) = entry
            && !out.contains(&e)
        {
            out.push(e);
        }
    }
    out
}

fn entry_for(k: &Known, keep: &Path) -> Option<String> {
    if !k.aumid.is_empty() && shell::known_app(&k.aumid).is_some() {
        return Some(k.aumid.clone());
    }
    if !k.exe.is_empty() {
        return Path::new(&k.exe).exists().then(|| k.exe.clone());
    }
    let Source::File(lnk) = &k.source else { return None };
    let to = keep.join(lnk.file_name()?);
    std::fs::create_dir_all(keep).ok()?;
    std::fs::copy(lnk, &to).ok()?;
    Some(to.to_string_lossy().into_owned())
}

/// Explorer's record of the pinned items. Only names and their order are taken from it.
fn taskband() -> Vec<u8> {
    let (key, val) = (w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband"), w!("Favorites"));
    unsafe {
        let mut n = 0;
        if RegGetValueW(HKEY_CURRENT_USER, key, val, RRF_RT_REG_BINARY, None, None, Some(&mut n)).is_err() {
            return vec![];
        }
        let mut b = vec![0u8; n as usize];
        if RegGetValueW(HKEY_CURRENT_USER, key, val, RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr() as _), Some(&mut n)).is_err() {
            return vec![];
        }
        b.truncate(n as usize);
        b
    }
}

#[derive(Debug, PartialEq)]
enum Found {
    /// Index into the shortcut names.
    Link(usize),
    /// Store app, which has no shortcut in the folder.
    App(String),
}

/// Orders shortcuts by where the record mentions them and adds store apps it lists.
/// Shortcuts it does not mention go last.
fn order(record: &[u8], links: &[String]) -> Vec<Found> {
    let mut at: Vec<(usize, Found)> = vec![];
    for (i, n) in links.iter().enumerate() {
        let pat: Vec<u8> = n.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let pos = record.windows(pat.len().max(1)).position(|w| w == pat).unwrap_or(usize::MAX);
        at.push((pos, Found::Link(i)));
    }
    let re = regex::Regex::new(r"[A-Za-z0-9.\-]{3,50}_[a-hjkmnp-tv-z0-9]{13}![A-Za-z0-9.\-_]{1,64}").unwrap();
    for shift in 0..2 {
        let text: String = record.get(shift..).unwrap_or_default().chunks_exact(2).map(|c| if c[1] == 0 && c[0].is_ascii_graphic() { c[0] as char } else { ' ' }).collect();
        for m in re.find_iter(&text) {
            if !at.iter().any(|a| matches!(&a.1, Found::App(x) if x == m.as_str())) {
                at.push((shift + m.start() * 2, Found::App(m.as_str().into())));
            }
        }
    }
    at.sort_by_key(|a| a.0);
    at.into_iter().map(|a| a.1).collect()
}

// ---- edits ----

/// Moves the entry `pin` so that it ends up at position `to` among the `visible` ones.
fn reorder(all: &mut Vec<String>, visible: &[String], pin: &str, to: usize) {
    let Some(from) = all.iter().position(|p| p == pin) else { return };
    let e = all.remove(from);
    let others: Vec<&String> = visible.iter().filter(|v| *v != pin).collect();
    let i = match (others.get(to), others.last()) {
        (Some(next), _) => all.iter().position(|p| p == *next),
        (None, Some(last)) => all.iter().position(|p| p == *last).map(|i| i + 1),
        _ => None,
    };
    all.insert(i.unwrap_or(from).min(all.len()), e);
}

pub fn pin(id: &str) {
    let entry = model(|m| match m.groups.iter().find(|g| g.id == id) {
        Some(g) if g.pin.is_some() => None,
        Some(g) => Some(match &g.known.source {
            Source::Apps(a) => a.clone(),
            Source::File(p) => p.to_string_lossy().into_owned(),
            Source::Relaunch { .. } => g.known.exe.clone(),
        }),
        None => Some(id.to_string()),
    });
    if let Some(e) = entry.filter(|e| !e.is_empty()) {
        config::update(|c| {
            if !c.launcher.pinned.contains(&e) {
                c.launcher.pinned.push(e);
            }
        });
        rescan();
    }
}
pub fn unpin(id: &str) {
    let entry = model(|m| m.groups.iter().find(|g| g.id == id).and_then(|g| g.pin.clone())).unwrap_or_else(|| id.into());
    config::update(|c| c.launcher.pinned.retain(|p| *p != entry));
    rescan();
}
/// `to` is a position in the whole list, as shown.
pub fn move_to(id: &str, to: usize) {
    let edit = model(|m| {
        let pins: Vec<String> = m.groups.iter().filter_map(|g| g.pin.clone()).collect();
        if let Some(p) = m.groups.iter().find(|g| g.id == id)?.pin.clone() {
            return Some((p, pins));
        }
        m.order.retain(|o| o != id);
        let i = to.saturating_sub(pins.len()).min(m.order.len());
        m.order.insert(i, id.into());
        None
    });
    if let Some((pin, visible)) = edit {
        config::update(|c| reorder(&mut c.launcher.pinned, &visible, &pin, to));
    }
    rescan();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn reorder_counts_visible_entries_only() {
        let all = "a gone b c d";
        for (pin, to, want) in
            [("a", 1, "gone b a c d"), ("a", 0, "a gone b c d"), ("d", 0, "d a gone b c"), ("a", 3, "gone b c d a"), ("b", 9, "a gone c d b"), ("c", 1, "a gone c b d")]
        {
            let mut l = v(all);
            reorder(&mut l, &v("a b c d"), pin, to);
            let shown: Vec<_> = l.iter().filter(|p| *p != "gone").cloned().collect();
            let want: Vec<_> = v(want);
            assert_eq!(shown, want.iter().filter(|p| *p != "gone").cloned().collect::<Vec<_>>(), "{pin} to {to}");
            assert!(l.contains(&"gone".to_string()));
        }
        let mut one = v("a");
        reorder(&mut one, &v("a"), "a", 0);
        assert_eq!(one, v("a"));
        reorder(&mut one, &v("a"), "zzz", 0);
        assert_eq!(one, v("a"));
    }

    #[test]
    fn taskbar_order_comes_from_the_record() {
        let mut rec = vec![1u8, 2, 3];
        let mut put = |s: &str| {
            rec.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
            rec.extend([0, 0, 7]);
        };
        put("Second.lnk");
        put("Contoso.Notes_8wekyb3d8bbwe!App");
        put("First.lnk");
        put("Contoso.Notes_8wekyb3d8bbwe!App");
        let got = order(&rec, &["First.lnk".into(), "Other.lnk".into(), "Second.lnk".into()]);
        assert_eq!(got, [Found::Link(2), Found::App("Contoso.Notes_8wekyb3d8bbwe!App".into()), Found::Link(0), Found::Link(1)]);
        assert_eq!(order(&[], &["A.lnk".into()]), [Found::Link(0)]);
    }

    /// Prints counts only: `cargo test live_pins -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pins() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let links = std::fs::read_dir(pinned_folder()).map_or(0, |d| d.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "lnk")).count());
        let record = taskband();
        println!("shortcuts {links}, record {} bytes, store apps {}", record.len(), order(&record, &[]).len());
        let keep = std::env::temp_dir().join("topbar-test-pins");
        let pins = taskbar_pins(&keep);
        println!(
            "entries {}: {} by id, {} by exe, {} shortcuts",
            pins.len(),
            pins.iter().filter(|p| !p.contains(":\\")).count(),
            pins.iter().filter(|p| p.to_lowercase().ends_with(".exe")).count(),
            pins.iter().filter(|p| p.ends_with(".lnk")).count()
        );
        let _ = std::fs::remove_dir_all(keep);
    }
}
