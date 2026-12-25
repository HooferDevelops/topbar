//! Locate an Anthropic-signed native runtime without searching the current directory or PATH.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::Win32::Foundation::{HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows::Win32::Security::WinTrust::*;
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, WaitForSingleObject};
use windows::core::{HSTRING, PCWSTR};

fn version(name: &str) -> Option<[u32; 3]> {
    let mut parts = name.split('.');
    let mut result = [0; 3];
    for part in &mut result {
        *part = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

fn candidates(root: &Path) -> Vec<PathBuf> {
    let mut paths = vec![];
    for dir in fs::read_dir(root).into_iter().flatten().flatten() {
        let Some(v) = version(&dir.file_name().to_string_lossy()) else { continue };
        for build in fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            let p = build.path().join("claude.exe");
            if p.is_file() {
                paths.push((v, p));
            }
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    paths.into_iter().map(|(_, p)| p).collect()
}

fn anthropic(state: HANDLE) -> Option<bool> {
    unsafe {
        let data = WTHelperProvDataFromStateData(state);
        if data.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(data, 0, false, 0);
        if signer.is_null() {
            return None;
        }
        let cert = WTHelperGetProvCertFromChain(signer, 0).as_ref()?.pCert;
        if cert.is_null() {
            return None;
        }
        let mut buf = [0u16; 128];
        let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf)) as usize;
        Some(String::from_utf16_lossy(buf.get(..n.checked_sub(1)?)?) == "Anthropic, PBC")
    }
}

// Hold the file open without sharing writes or deletion from verification through launch.
fn verify(path: &Path) -> Option<File> {
    let file = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(path).ok()?;
    let name = HSTRING::from(path);
    let mut info =
        WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: PCWSTR(name.as_ptr()), hFile: HANDLE(file.as_raw_handle()), ..Default::default() };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    unsafe {
        let valid = WinVerifyTrustEx(HWND::default(), &mut policy, &mut data) == 0 && anthropic(data.hWVTStateData) == Some(true);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrustEx(HWND::default(), &mut policy, &mut data);
        valid.then_some(file)
    }
}

pub(super) struct Runtime {
    path: PathBuf,
    home: PathBuf,
    _file: File,
}

impl Runtime {
    pub(super) fn find(desktop: Option<&Path>) -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
        let mut paths = desktop.map(|p| candidates(&p.join("claude-code"))).unwrap_or_default();
        paths.push(home.join(r".local\bin\claude.exe"));
        for path in paths {
            if let Ok(path) = path.canonicalize()
                && path.is_absolute()
                && let Some(file) = verify(&path)
            {
                return Some(Self { path, home, _file: file });
            }
        }
        None
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.path);
        cmd.current_dir(&self.home).env("CLAUDE_CODE_SAFE_MODE", "1").env("DISABLE_AUTOUPDATER", "1").env("DISABLE_TELEMETRY", "1");
        cmd
    }

    // Only a click on Sign in can open an interactive process.
    pub(super) fn login(&self) -> bool {
        self.command().args(["auth", "login", "--claudeai"]).creation_flags(CREATE_NEW_CONSOLE.0).status().is_ok_and(|s| s.success())
    }

    pub(super) fn read(&self, args: &[&str], input: &[u8]) -> io::Result<Vec<u8>> {
        let mut child = self.command().args(args).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let mut out = vec![];
        let result = std::thread::scope(|scope| {
            let stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
            let reader = std::thread::Builder::new().name("claude-response".into()).spawn_scoped(scope, || stdout.take(1 << 20).read_to_end(&mut out))?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(input);
            }
            if unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 15_000) } != WAIT_OBJECT_0 {
                let _ = child.kill();
                return Err(io::ErrorKind::TimedOut.into());
            }
            reader.join().map_err(|_| io::ErrorKind::BrokenPipe)?
        });
        if result.is_err() {
            let _ = child.kill();
        }
        let _ = child.wait();
        result.map(|_| out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::ai::tests::Dir;

    #[test]
    fn native_builds_newest_first_and_unsigned_rejected() {
        let root = Dir::new("Claude test profile");
        for v in ["2.1.99", "2.1.358", "unknown", "3.0", "2.1.359.tmp"] {
            let dir = root.0.join(v).join("aabbcc");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("claude.exe"), b"unsigned").unwrap();
        }
        let paths = candidates(&root.0);
        assert_eq!(paths.len(), 2);
        assert!(paths[0].starts_with(root.0.join("2.1.358")));
        assert!(verify(&paths[0]).is_none());
    }
}
