//! Trusted Rust DLLs. Loaded on the mods worker and pinned until process exit, since
//! a widget can have outstanding threads or callbacks even after leaving the bar.
use super::*;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use topbar_sdk::abi::{Descriptor, Descriptor2, Render};
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::*;
use windows::core::{HSTRING, s};

#[derive(Debug)]
pub struct Plugin {
    pub width: f32,
    pub panel: [f32; 2],
    pub render: Render,
    pub fields: Vec<OptionField>,
    pub reset: Option<extern "C" fn()>,
    pub failed: AtomicBool,
}
impl PartialEq for Plugin {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.render, other.render) && self.width == other.width && self.panel == other.panel
    }
}

pub(super) fn id_for_dll(path: &Path) -> Result<String> {
    let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    ensure!(path.extension().is_some_and(|ext| ext == "dll") && slug(name), "expected a name like game_stats.dll");
    Ok(format!("mod.native.{name}"))
}

fn validate(width: f32, panel: [f32; 2]) -> Result<()> {
    ensure!((32.0..=512.0).contains(&width), "invalid pill width");
    ensure!(panel == [0.0; 2] || ((120.0..=680.0).contains(&panel[0]) && (48.0..=720.0).contains(&panel[1])), "invalid center panel size");
    Ok(())
}

pub fn load(path: &Path) -> Result<(String, Arc<Widget>)> {
    let id = id_for_dll(path)?;
    let mut signature = [0u8; 2];
    std::fs::File::open(path)?.read_exact(&mut signature)?;
    ensure!(signature == *b"MZ", "Invalid DLL");
    let path = HSTRING::from(path.canonicalize()?.as_os_str());
    let module = unsafe { LoadLibraryExW(&path, None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)? };
    let result = unsafe {
        if let Some(entry) = GetProcAddress(module, s!("topbar_widget_v3")).or_else(|| GetProcAddress(module, s!("topbar_widget_v2"))) {
            let entry: extern "C" fn() -> Descriptor2 = std::mem::transmute(entry);
            let d = entry();
            fields(&d).and_then(|options| widget(d.base, options, Some(d.reset)))
        } else if let Some(entry) = GetProcAddress(module, s!("topbar_widget_v1")) {
            let entry: extern "C" fn() -> Descriptor = std::mem::transmute(entry);
            widget(entry(), vec![], None)
        } else {
            Err(anyhow::anyhow!("Not a Topbar plugin"))
        }
    };
    match result {
        Ok(w) => Ok((id, Arc::new(w))),
        Err(e) => {
            let _ = unsafe { FreeLibrary(module) };
            Err(e)
        }
    }
}

fn fields(d: &Descriptor2) -> Result<Vec<OptionField>> {
    ensure!(d.count <= MAX_FIELDS, "Too many settings");
    let mut list = Vec::<OptionField>::new();
    for i in 0..d.count {
        let f = (d.field)(i);
        let key = unsafe { f.key.get() };
        let label = unsafe { f.label.get() };
        check_text(label, 28)?;
        ensure!(slug(key) && !label.trim().is_empty() && !list.iter().any(|k| k.key == key), "Invalid setting");
        let kind = match f.kind {
            0 => Kind::Text,
            1 if f.min <= f.max => Kind::Number(f.min, f.max),
            2 => Kind::Toggle,
            _ => bail!("Invalid setting type"),
        };
        let opt = OptionField { key: key.into(), label: label.into(), default: unsafe { f.default.get() }.into(), kind };
        opt.validate(&opt.default)?;
        list.push(opt);
    }
    Ok(list)
}

fn widget(d: Descriptor, fields: Vec<OptionField>, reset: Option<extern "C" fn()>) -> Result<Widget> {
    validate(d.width, d.popup)?;
    let name = unsafe { d.name.get() };
    let icon = unsafe { d.icon.get() };
    check_text(name, 26)?;
    ensure!(!name.trim().is_empty() && !glyph(icon).is_empty(), "invalid widget name or icon");
    let w = Widget {
        version: 1,
        name: name.into(),
        side: if d.left { Side::Left } else { Side::Right },
        icon: icon.into(),
        text: String::new(),
        meter: None,
        open: None,
        rows: vec![],
        data: Data::new(),
        native: Some(Plugin { width: d.width, panel: d.popup, render: d.render, fields, reset, failed: AtomicBool::new(false) }),
    };
    Ok(w)
}

// Windows locks a mapped DLL. Run a private copy and only load each distinct build once per widget.
#[derive(Default)]
pub(super) struct Cache {
    current: BTreeMap<String, (std::time::SystemTime, u64, Arc<Widget>)>,
    versions: BTreeMap<(String, u64), Arc<Widget>>,
}

impl Cache {
    fn folder() -> PathBuf {
        config::dir().join("plugin-cache")
    }
    pub(super) fn clean() {
        if let Ok(entries) = std::fs::read_dir(Self::folder()) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|s| s == "dll") && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.starts_with("topbar-")) {
                    // Other running instances keep their files locked.
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }
    pub(super) fn get(&mut self, id: &str, path: &Path, force: bool) -> Result<Arc<Widget>> {
        let m = path.metadata()?;
        let stamp = m.modified()?;
        if !force
            && let Some((t, len, w)) = self.current.get(id)
            && (*t, *len) == (stamp, m.len())
        {
            return Ok(w.clone());
        }
        let w = self.stage(id, path)?;
        self.current.insert(id.into(), (stamp, m.len(), w.clone()));
        Ok(w)
    }
    pub(super) fn stage(&mut self, id: &str, path: &Path) -> Result<Arc<Widget>> {
        use std::hash::{DefaultHasher, Hasher};
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = Self::folder();
        std::fs::create_dir_all(&folder)?;
        let copy = folder.join(format!("topbar-{}-{}.dll", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let result = (|| {
            let mut input = std::fs::File::open(path)?;
            let mut output = std::fs::File::create_new(&copy)?;
            let mut hash = DefaultHasher::new();
            let mut buf = [0u8; 65536];
            loop {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                output.write_all(&buf[..n])?;
                hash.write(&buf[..n]);
            }
            drop(output);
            let key = (id.to_owned(), hash.finish());
            if let Some(w) = self.versions.get(&key) {
                return Ok(w.clone());
            }
            let (_, w) = load(&copy)?;
            self.versions.insert(key, w.clone());
            Ok(w)
        })();
        // An active mapping stays until process exit. Remove unused or invalid candidates now.
        let _ = std::fs::remove_file(copy);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_dll_names_and_sizes() {
        assert_eq!(id_for_dll(Path::new("game_stats.dll")).unwrap(), "mod.native.game_stats");
        assert!(id_for_dll(Path::new("not.a.dll")).is_err());
        assert!(id_for_dll(Path::new("widget.json")).is_err());
        assert!(validate(138.0, [248.0, 120.0]).is_ok());
        assert!(validate(72.0, [0.0; 2]).is_ok());
        assert!(validate(f32::NAN, [0.0; 2]).is_err());
        assert!(validate(72.0, [0.0, 120.0]).is_err());
    }
}
