use crate::bus;
use crate::config;
use crate::gfx::Image;
use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows::Win32::Security::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcess, OpenProcessToken, WaitForSingleObject};
use windows::core::{BOOL, Interface, PCWSTR, PWSTR};

#[derive(Clone, Debug, Default)]
pub struct User {
    /// First name.
    pub name: String,
    pub avatar: Option<Image>,
}

const PICTURES: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AccountPicture\\Users";

pub fn start() {
    super::spawn("user", || {
        let sid = sid();
        let key = sid.as_ref().map(|s| format!("{PICTURES}\\{s}"));
        let watch = key.as_deref().and_then(Watch::new);
        let mut last: Option<(String, Option<PathBuf>)> = None;
        let account = account_name();
        loop {
            let set = config::get().name.trim().to_string();
            let name = if set.is_empty() { account.clone() } else { set };
            let now = (name, key.as_deref().and_then(picture));
            if last.as_ref() != Some(&now) {
                let same_picture = last.as_ref().is_some_and(|l| l.1 == now.1);
                let avatar = now.1.as_ref().filter(|_| !same_picture).and_then(|p| Image::open(p, 192));
                let name = now.0.clone();
                last = Some(now);
                bus::post(move |s| {
                    s.user.name = name;
                    if !same_picture {
                        s.user.avatar = avatar;
                    }
                });
            }
            // The name comes from the config, which has no event of its own.
            match &watch {
                Some(w) => w.wait(5000),
                None => std::thread::sleep(std::time::Duration::from_secs(5)),
            }
        }
    });
}

/// Change notification on a registry key.
struct Watch {
    key: HKEY,
    event: HANDLE,
}
impl Watch {
    fn new(path: &str) -> Option<Watch> {
        let p = crate::platform::wide(path);
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(p.as_ptr()), None, KEY_NOTIFY, &mut key) != ERROR_SUCCESS {
                return None;
            }
            let Ok(event) = CreateEventW(None, false, false, None) else {
                let _ = RegCloseKey(key);
                return None;
            };
            let w = Watch { key, event };
            w.arm();
            Some(w)
        }
    }
    fn arm(&self) {
        unsafe {
            let _ = RegNotifyChangeKeyValue(self.key, false, REG_NOTIFY_CHANGE_LAST_SET, Some(self.event), true);
        }
    }
    fn wait(&self, ms: u32) {
        if unsafe { WaitForSingleObject(self.event, ms) }.0 == 0 {
            self.arm();
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = CloseHandle(self.event);
        }
    }
}

/// "S-1-5-21-..." of the signed-in user.
fn sid() -> Option<String> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        // Aligned for TOKEN_USER.
        let mut buf = [0u64; 32];
        let mut n = 0;
        let r = GetTokenInformation(t, TokenUser, Some(buf.as_mut_ptr() as _), size_of_val(&buf) as u32, &mut n);
        let _ = CloseHandle(t);
        r.ok()?;
        let sid = (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid;
        if !IsValidSid(sid).as_bool() {
            return None;
        }
        let auth = (*GetSidIdentifierAuthority(sid)).Value.iter().fold(0u64, |a, b| a << 8 | *b as u64);
        let mut s = format!("S-1-{auth}");
        for i in 0..*GetSidSubAuthorityCount(sid) {
            s += &format!("-{}", *GetSidSubAuthority(sid, i as u32));
        }
        Some(s)
    }
}

fn reg_string(path: &str, value: &str) -> Option<String> {
    let (p, v) = (crate::platform::wide(path), crate::platform::wide(value));
    let mut b = [0u16; 520];
    let mut n = size_of_val(&b) as u32;
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(p.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
    (r == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)])).filter(|s| !s.is_empty())
}
/// Account picture file, as large as useful.
fn picture(key: &str) -> Option<PathBuf> {
    ["Image192", "Image240", "Image208", "Image448", "Image96", "Image64", "Image48"].iter().filter_map(|v| reg_string(key, v)).map(PathBuf::from).find(|p| p.is_file())
}

fn first_word(s: &str) -> Option<String> {
    s.split_whitespace().next().map(str::to_string)
}
/// First name of the account, else the user name.
fn account_name() -> String {
    display_name().as_deref().and_then(first_word).or_else(profile_name).unwrap_or_else(|| std::env::var("USERNAME").unwrap_or_default())
}
fn display_name() -> Option<String> {
    const NAME_DISPLAY: i32 = 3;
    windows_core::link!("secur32.dll" "system" fn GetUserNameExW(format: i32, name: PWSTR, len: *mut u32) -> BOOL);
    let mut b = [0u16; 256];
    let mut n = b.len() as u32;
    let ok = unsafe { GetUserNameExW(NAME_DISPLAY, PWSTR(b.as_mut_ptr()), &mut n) }.as_bool();
    ok.then(|| String::from_utf16_lossy(&b[..(n as usize).min(b.len())]).trim_matches('\0').trim().to_string()).filter(|s| !s.is_empty())
}
/// Local and Microsoft accounts often have a name only here.
fn profile_name() -> Option<String> {
    use windows::System::{KnownUserProperties as K, User, UserType};
    let users = User::FindAllAsyncByType(UserType::LocalUser).ok()?.join().ok()?;
    let u = users.GetAt(0).ok()?;
    [K::FirstName(), K::DisplayName()].into_iter().flatten().find_map(|k| {
        let v = u.GetPropertyAsync(&k).ok()?.join().ok()?;
        let s = v.cast::<windows::Foundation::IPropertyValue>().ok()?.GetString().ok()?.to_string();
        first_word(&s)
    })
}

pub fn demo() -> User {
    User { name: "Alex".into(), avatar: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads this machine"]
    fn live_user() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let s = sid();
        let p = s.as_ref().and_then(|s| picture(&format!("{PICTURES}\\{s}")));
        println!(
            "sid {}, display name {}, profile name {}, name {} chars, picture {}, decodes {}",
            s.is_some(),
            display_name().is_some(),
            profile_name().is_some(),
            account_name().chars().count(),
            p.is_some(),
            p.and_then(|p| Image::open(p, 192)).is_some()
        );
    }
}
