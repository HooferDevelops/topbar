//! Windows keeps the old image mapped until the last process using it exits.
use anyhow::{Context, Result, anyhow, ensure};
use ring::rand::{SecureRandom, SystemRandom};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, ERROR_UNABLE_TO_MOVE_REPLACEMENT_2, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HRESULT, PCWSTR};

pub(super) struct App {
    path: PathBuf,
    id: [u32; 3],
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn regular(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0, "expected a regular file");
    Ok(())
}

fn identity(path: &Path) -> Result<[u32; 3]> {
    regular(path)?;
    let file = File::open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info)? };
    ensure!(info.nNumberOfLinks == 1, "linked executable");
    Ok([info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow])
}

impl App {
    pub(super) fn current() -> Result<Self> {
        let mut elevation = TOKEN_ELEVATION::default();
        let mut token = HANDLE::default();
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let result = GetTokenInformation(token, TokenElevation, Some(std::ptr::from_mut(&mut elevation).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut 0);
            let _ = CloseHandle(token);
            result?;
        }
        ensure!(elevation.TokenIsElevated == 0, "running elevated");
        let path = std::env::current_exe()?;
        let root = path.ancestors().last().context("missing drive")?;
        const DRIVE_FIXED: u32 = 3;
        ensure!(unsafe { GetDriveTypeW(PCWSTR(wide(root).as_ptr())) } == DRIVE_FIXED, "use a local drive");
        Ok(Self { id: identity(&path)?, path })
    }

    pub(super) fn replace(&self, bytes: &[u8]) -> Result<()> {
        let mut nonce = [0; 16];
        SystemRandom::new().fill(&mut nonce).map_err(|_| anyhow!("no system randomness"))?;
        let stage = self.path.with_extension(format!("{:032x}.tmp", u128::from_le_bytes(nonce)));
        let mut file = OpenOptions::new().create_new(true).write(true).share_mode(0).open(&stage)?;
        let written = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        let result = written.context("writing update").and_then(|_| self.swap(&stage));
        if result.is_err() {
            let _ = fs::remove_file(stage);
        }
        result
    }

    fn swap(&self, stage: &Path) -> Result<()> {
        let backup = self.path.with_added_extension("previous");
        if backup.symlink_metadata().is_ok() {
            regular(&backup)?;
        }
        ensure!(identity(&self.path)? == self.id, "executable changed since startup");
        let [old, new, bak] = [&self.path, stage, &backup].map(|p| wide(p));
        let result = unsafe { ReplaceFileW(PCWSTR(old.as_ptr()), PCWSTR(new.as_ptr()), PCWSTR(bak.as_ptr()), REPLACE_FILE_FLAGS(0), None, None) };
        // Windows can fail after moving the original to the backup name.
        if let Err(e) = &result
            && e.code() == HRESULT::from_win32(ERROR_UNABLE_TO_MOVE_REPLACEMENT_2.0)
            && !self.path.try_exists()?
            && identity(&backup)? == self.id
        {
            fs::rename(backup, &self.path).context("restoring previous executable")?;
        }
        result.context("replacing executable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_only_the_expected_file_and_keeps_the_previous_version() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("topbar-update-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("Top bar 测试.exe");
        let backup = path.with_added_extension("previous");
        fs::write(&path, b"one")?;
        let app = App { id: identity(&path)?, path: path.clone() };
        fs::create_dir(&backup)?;
        assert!(app.replace(b"blocked").is_err());
        assert_eq!(fs::read(&path)?, b"one");
        fs::remove_dir(&backup)?;
        app.replace(b"two")?;
        assert_eq!(fs::read(&backup)?, b"one");
        assert!(app.replace(b"stale").is_err());
        assert_eq!(fs::read(&path)?, b"two");
        App { id: identity(&path)?, path: path.clone() }.replace(b"three")?;
        assert_eq!(fs::read(&path)?, b"three");
        assert_eq!(fs::read(&backup)?, b"two");
        fs::remove_file(backup)?;
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
