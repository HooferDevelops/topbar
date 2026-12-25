use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

fn destination(path: &Path) -> Result<PathBuf> {
    let mut dir = config::dir().join("mods");
    if path.extension().is_some_and(|e| e == "dll") {
        native::id_for_dll(path)?;
        dir.push("native");
    } else {
        id_for(path)?;
    }
    Ok(dir.join(path.file_name().context("Missing file name")?))
}

// Publish complete files. An explicit replacement is atomic, a new install never overwrites.
pub(super) fn publish(dest: &Path, replace: bool, write: impl FnOnce(&mut std::fs::File) -> Result<()>, check: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let dir = dest.parent().context("Invalid destination")?;
    std::fs::create_dir_all(dir)?;
    ensure!(replace || !dest.try_exists()?, "Already installed");
    let temp = dir.join(format!(".install-{}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&temp)?;
    let result = write(&mut file);
    drop(file);
    let result = result.and_then(|()| check(&temp)).and_then(|()| {
        if replace {
            std::fs::rename(&temp, dest)?
        } else {
            std::fs::hard_link(&temp, dest)?
        }
        Ok(())
    });
    let _ = std::fs::remove_file(temp);
    result
}

pub fn install_plugin(path: &Path, replace: bool) -> Result<PathBuf> {
    native::id_for_dll(path)?;
    let dest = destination(path)?;
    publish(
        &dest,
        replace,
        |f| {
            std::io::copy(&mut std::fs::File::open(path)?, f)?;
            Ok(())
        },
        |_| Ok(()),
    )?;
    Ok(dest)
}

pub(super) fn example(name: &str) -> Result<()> {
    let (_, _, _, text) = EXAMPLES.iter().find(|e| e.0 == name).context("Unknown example")?;
    let dest = config::dir().join("mods").join(format!("{name}.json"));
    publish(&dest, false, |f| Ok(f.write_all(text.as_bytes())?), |_| Ok(()))
}

pub(super) fn from_file(path: &Path, cache: &mut native::Cache) -> Result<()> {
    let dest = destination(path)?;
    if path.extension().is_some_and(|e| e == "dll") {
        ensure!(std::env::var_os("TOPBAR_NO_PLUGINS").is_none(), "Recovery mode");
        let id = native::id_for_dll(path)?;
        let disabled = !enabled(&config::get(), &id);
        publish(
            &dest,
            true,
            |f| {
                std::io::copy(&mut std::fs::File::open(path)?, f)?;
                Ok(())
            },
            |p| {
                if !disabled {
                    cache.stage(&id, p)?;
                }
                Ok(())
            },
        )
    } else {
        let contents = read(path)?;
        let source = path.with_extension("data.json");
        let companion = dest.with_extension("data.json");
        let data = if companion.try_exists()? {
            Some(read(&companion)?)
        } else if source.try_exists()? {
            Some(read(&source)?)
        } else {
            None
        };
        let values = data.as_ref().map(|d| serde_json::from_str(d.trim_start_matches('\u{feff}'))).transpose()?.unwrap_or_default();
        Widget::parse(&contents, values)?;
        if let Some(data) = data
            && !companion.try_exists()?
        {
            publish(&companion, false, |f| Ok(f.write_all(data.as_bytes())?), |_| Ok(()))?;
        }
        publish(&dest, true, |f| Ok(f.write_all(contents.as_bytes())?), |_| Ok(()))
    }
}

fn choose() -> Result<Option<PathBuf>> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetOptions(d.GetOptions()? | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)?;
        d.SetTitle(w!("Install widget"))?;
        d.SetOkButtonLabel(w!("Install"))?;
        d.SetFileTypes(&[Common::COMDLG_FILTERSPEC { pszName: w!("Topbar widgets"), pszSpec: w!("*.json;*.dll") }])?;
        if d.Show(None).is_err() {
            return Ok(None);
        }
        let raw = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0 as _));
        let path = PathBuf::from(path?);
        let dest = destination(&path)?;
        let dll = path.extension().is_some_and(|e| e == "dll");
        let exists = dest.try_exists()?;
        if dll || exists {
            let action = if exists { "Replace" } else { "Install" };
            let trust = if dll { "\n\nNative code runs with your Windows permissions. Only install plugins you trust." } else { "" };
            let msg = HSTRING::from(format!("{action} {}?{trust}", path.display()));
            if MessageBoxW(None, &msg, w!("Topbar"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST) != IDYES {
                return Ok(None);
            }
        }
        Ok(Some(path))
    }
}

pub(super) fn browse() {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let task = std::thread::Builder::new().name("mod-picker".into()).spawn(|| {
        let result = unsafe {
            match CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok() {
                Ok(()) => {
                    let r = choose();
                    CoUninitialize();
                    r
                }
                Err(e) => Err(e.into()),
            }
        };
        OPEN.store(false, Ordering::Release);
        bus::post(|s| {
            s.return_to_mods = true;
            s.request = Some(crate::state::Request::Open(Panel::Settings));
        });
        match result {
            Ok(Some(path)) => CMD.send(Command::Install(path)),
            Ok(None) => {}
            Err(e) => manager::notice(false, format!("{e:#}")),
        }
    });
    if let Err(e) = task {
        OPEN.store(false, Ordering::Release);
        manager::notice(false, e.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_replacements_keep_the_installed_file() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("widget-install-{}", std::process::id()));
        let p = dir.join("test.json");
        let save = |replace: bool, bad: bool| {
            publish(
                &p,
                replace,
                |f| Ok(f.write_all(if replace { b"new" } else { b"old" })?),
                |_| {
                    ensure!(!bad, "Invalid");
                    Ok(())
                },
            )
        };
        save(false, false)?;
        assert!(save(false, false).is_err());
        assert!(save(true, true).is_err());
        assert_eq!(read(&p)?, "old");
        save(true, false)?;
        assert_eq!(read(&p)?, "new");
        std::fs::remove_file(p)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}
