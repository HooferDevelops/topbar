//! The worker owns discovery and DLL loading. Swap only complete snapshots on the UI thread.
use super::*;
use crate::bus::Chan;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

pub static CMD: Chan<Command> = Chan::new();
pub enum Command {
    Changed,
    Config,
    Browse,
    Docs,
    Install(PathBuf),
    Example(String),
    Reload,
}

#[derive(Default)]
pub(super) struct Manager {
    pub active: Catalog,
    inventory: Inventory,
    cache: native::Cache,
}

fn files(dir: &Path, dll: bool) -> Result<Vec<PathBuf>> {
    let mut files = vec![];
    if !dir.try_exists()? {
        return Ok(files);
    }
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        if !e.file_type()?.is_file() {
            continue;
        }
        if dll {
            if native::id_for_dll(&p).is_ok() {
                files.push(p);
            }
        } else if id_for(&p).is_ok() {
            files.push(p);
        }
    }
    files.sort();
    Ok(files)
}

impl Manager {
    pub(super) fn scan(&mut self, folder: &Path, cfg: &config::Config, force: bool) -> Result<()> {
        let mut active = Catalog::new();
        let mut inventory = Inventory::new();
        let recovery = std::env::var_os("TOPBAR_NO_PLUGINS").is_some();
        let mut paths = files(&folder.join("native"), true)?;
        paths.extend(files(folder, false)?);
        for path in paths {
            let dll = path.extension().is_some_and(|e| e == "dll");
            let id = if dll { native::id_for_dll(&path)? } else { id_for(&path)? };
            let on = enabled(cfg, &id);
            let mut info = self.inventory.get(&id).cloned().unwrap_or_else(|| Info {
                name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
                icon: if dll { "terminal" } else { "apps" }.into(),
                fields: vec![],
                error: None,
            });
            info.error = None;
            if dll && recovery {
                info.error = Some("Recovery mode".into());
            } else if on && active.len() >= LIMIT {
                info.error = Some(format!("Limit of {LIMIT} active widgets"));
            } else if !dll || on {
                let loaded = if dll { self.cache.get(&id, &path, force) } else { load(&path).map(|(_, w)| w) };
                match loaded {
                    Ok(w) => {
                        info = super::info(&w);
                        if on {
                            active.insert(id.clone(), w);
                        }
                    }
                    Err(e) => {
                        let message = format!("{e:#}");
                        if !cfg!(test) && self.inventory.get(&id).and_then(|i| i.error.as_ref()) != Some(&message) {
                            crate::log!("{}: {message}", path.display());
                        }
                        info.error = Some(message);
                        if on && let Some(previous) = self.active.get(&id) {
                            active.insert(id.clone(), previous.clone());
                        }
                    }
                }
            }
            inventory.insert(id, info);
        }
        self.active = active;
        self.inventory = inventory;
        Ok(())
    }

    fn refresh(&mut self, folder: &Path, force: bool) -> Result<()> {
        let before = self.active.clone();
        let entries = self.inventory.clone();
        self.scan(folder, &config::get(), force)?;
        if self.active.keys().any(|id| !before.contains_key(id)) {
            config::update(|c| {
                for (id, w) in &self.active {
                    if !before.contains_key(id) {
                        place(c, id, w);
                    }
                }
            });
        }
        if force || before != self.active || entries != self.inventory {
            let next = self.active.clone();
            let list = self.inventory.clone();
            bus::post(move |s| {
                for (id, w) in &s.mods {
                    if let Some(p) = &w.native
                        && ((force && list.get(id).is_some_and(|i| i.error.is_none())) || !next.get(id).is_some_and(|v| Arc::ptr_eq(v, w)))
                        && let Some(reset) = p.reset
                    {
                        reset();
                    }
                }
                for (id, w) in &next {
                    if let Some(p) = &w.native
                        && (force || !s.mods.contains_key(id))
                    {
                        p.failed.store(false, Ordering::Relaxed);
                    }
                }
                s.mods = next;
                s.mod_list = list;
            });
        }
        Ok(())
    }
}

pub(super) fn notice(ok: bool, message: String) {
    bus::post(move |s| s.mod_notice = Some((s.time, ok, message)));
}

fn watch(folder: &Path) {
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
    // Builds under docs/ can touch thousands of files. Only the two install directories matter.
    let native = folder.join("native");
    let dirs = [folder, &native].map(|p| windows::core::HSTRING::from(p.as_os_str()));
    loop {
        let _ = std::fs::create_dir_all(&native);
        let flags = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
        let handles: Vec<_> = dirs.iter().filter_map(|d| unsafe { FindFirstChangeNotificationW(d, false, flags) }.ok()).collect();
        CMD.send(Command::Changed);
        let changed = handles.len() == dirs.len() && unsafe { WaitForMultipleObjects(&handles, false, INFINITE) }.0 < handles.len() as u32;
        for h in handles {
            let _ = unsafe { FindCloseChangeNotification(h) };
        }
        std::thread::sleep(if changed { Duration::from_millis(160) } else { Duration::from_secs(5) });
    }
}

pub fn start() {
    let rx = CMD.open();
    config::on_change(|| CMD.send(Command::Config));
    crate::services::spawn("mods", move || {
        native::Cache::clean();
        let folder = config::dir().join("mods");
        docs::sync(&folder);
        crate::services::spawn("mods-watch", || watch(&config::dir().join("mods")));
        let mut manager = Manager::default();
        let mut prefs = config::get();
        for cmd in rx {
            let force = matches!(cmd, Command::Reload);
            let result = (|| -> Result<()> {
                let message = match cmd {
                    Command::Browse => {
                        install::browse();
                        return Ok(());
                    }
                    Command::Docs => {
                        docs::sync(&folder);
                        let guide = folder.join("docs/MODS.md");
                        ensure!(guide.is_file(), "Could not prepare the widget guides");
                        crate::platform::shell::reveal(&guide);
                        return Ok(());
                    }
                    Command::Install(path) => {
                        install::from_file(&path, &mut manager.cache)?;
                        Some("Installed")
                    }
                    Command::Example(name) => {
                        install::example(&name)?;
                        Some("Installed")
                    }
                    Command::Config => {
                        let current = config::get();
                        if prefs.widgets == current.widgets {
                            return Ok(());
                        }
                        prefs = current;
                        None
                    }
                    Command::Changed => None,
                    Command::Reload => Some("Reloaded"),
                };
                manager.refresh(&folder, force)?;
                if let Some(msg) = message {
                    let errors = manager.inventory.values().filter(|i| i.error.is_some()).count();
                    if errors == 0 { notice(true, msg.into()) } else { notice(false, format!("{errors} unavailable")) }
                }
                Ok(())
            })();
            if let Err(e) = result {
                notice(false, format!("{e:#}"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabling_keeps_inventory_and_position_and_blocks_native_loading() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("widget-disable-{}", std::process::id()));
        let json = dir.join("tasks.json");
        let dll = dir.join("native").join("test.dll");
        std::fs::create_dir_all(dir.join("native"))?;
        std::fs::write(&json, include_bytes!("../../../examples/mods/tasks.json"))?;
        std::fs::write(&dll, b"invalid dll")?;
        let mut m = Manager::default();
        let mut cfg = config::Config::default();
        let id = "mod.tasks";
        let native = "mod.native.test";
        cfg.widgets.entry(native.into()).or_default().disabled = true;
        m.scan(&dir, &cfg, false)?;
        assert!(m.active.contains_key(id));
        assert!(!m.active.contains_key(native));
        assert!(m.inventory[native].error.is_none() || std::env::var_os("TOPBAR_NO_PLUGINS").is_some());
        place(&mut cfg, id, &m.active[id]);
        let order = (cfg.left.clone(), cfg.right.clone());
        cfg.widgets.entry(id.into()).or_default().disabled = true;
        m.scan(&dir, &cfg, false)?;
        assert!(m.active.is_empty());
        assert_eq!(m.inventory[id].name, "Tasks");
        cfg.widgets.get_mut(id).unwrap().disabled = false;
        m.scan(&dir, &cfg, true)?;
        place(&mut cfg, id, &m.active[id]);
        assert_eq!(order, (cfg.left.clone(), cfg.right.clone()));
        std::fs::write(&json, "{")?;
        m.scan(&dir, &cfg, false)?;
        assert_eq!(m.active[id].name, "Tasks");
        assert!(m.inventory[id].error.is_some());
        std::fs::remove_file(json)?;
        std::fs::remove_file(dll)?;
        std::fs::remove_dir(dir.join("native"))?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}
