//! The WinRT listener. It works without package identity apart from its change event.
use super::store::{Launch, Toast, lines, split};
use std::collections::HashMap;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus as Status};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::core::Result;

/// `join` with a time limit, so a stuck push service cannot hang the thread.
macro_rules! wait {
    ($op:expr) => {{
        let op = $op;
        let start = std::time::Instant::now();
        loop {
            if op.Status()?.0 != 0 {
                break op.GetResults();
            }
            if start.elapsed().as_secs() >= 6 {
                let _ = op.Cancel();
                break Err(windows::Win32::Foundation::E_ABORT.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }};
}
pub(super) use wait;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    Allowed,
    /// Switched off by the user in Windows' privacy settings.
    Denied,
    Unknown,
}

pub struct Listener(UserNotificationListener, HashMap<(u32, i64), Toast>);

impl Listener {
    pub fn new() -> Result<Listener> {
        Ok(Listener(UserNotificationListener::Current()?, HashMap::new()))
    }
    pub fn access(&self) -> Access {
        match self.0.GetAccessStatus() {
            Ok(Status::Allowed) => Access::Allowed,
            Ok(Status::Denied) => Access::Denied,
            _ => Access::Unknown,
        }
    }
    pub fn request(&self) -> Result<()> {
        wait!(self.0.RequestAccessAsync()?).map(|_| ())
    }
    /// Newest first. Without launch arguments, which only the store has.
    pub fn load(&mut self) -> Result<Vec<Toast>> {
        let list = wait!(self.0.GetNotificationsAsync(NotificationKinds::Toast)?)?;
        // Every property is a call into another process, so each toast is read once.
        let mut old = std::mem::take(&mut self.1);
        for i in 0..list.Size()? {
            let mut one = || -> Result<Toast> {
                let n = list.GetAt(i)?;
                let key = (n.Id()?, n.CreationTime()?.UniversalTime);
                old.remove(&key).map_or_else(|| read(&n, key), Ok)
            };
            if let Ok(t) = one() {
                self.1.insert((t.id, t.at), t);
            }
        }
        let mut out: Vec<Toast> = self.1.values().filter(|t| !t.title.is_empty()).cloned().collect();
        out.sort_by_key(|t| std::cmp::Reverse((t.at, t.id)));
        Ok(out)
    }
    pub fn remove(&self, id: u32) -> Result<()> {
        self.0.RemoveNotification(id)
    }
    pub fn clear(&self) -> Result<()> {
        self.0.ClearNotifications()
    }
}

fn read(n: &UserNotification, (id, at): (u32, i64)) -> Result<Toast> {
    let (mut app_id, mut app) = Default::default();
    if let Ok(i) = n.AppInfo() {
        app_id = i.AppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
        app = i.DisplayInfo().and_then(|d| d.DisplayName()).map(|s| s.to_string_lossy()).unwrap_or_default();
    }
    let texts = || -> Result<Vec<String>> {
        let v = n.Notification()?.Visual()?;
        let b = v.GetBinding(&KnownNotificationBindings::ToastGeneric()?).or_else(|_| v.Bindings()?.GetAt(0))?;
        let t = b.GetTextElements()?;
        (0..t.Size()?).map(|i| Ok(t.GetAt(i)?.Text()?.to_string_lossy())).collect()
    };
    let (title, body) = split(lines(texts().unwrap_or_default()));
    Ok(Toast { id, app_id, app, title, body, launch: Launch::default(), at })
}

#[cfg(test)]
mod tests {
    use super::super::store::Store;
    use super::*;

    /// Counts, status codes and timings only.
    #[test]
    #[ignore]
    fn live_listener() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let mut l = Listener::new().expect("no listener");
        println!("access {:?} raw {:?}", l.access(), l.0.GetAccessStatus().map(|s| s.0));
        if l.access() != Access::Allowed {
            return;
        }
        println!("request {:?}", l.request());
        let mut t = std::time::Instant::now();
        let a = l.load().unwrap();
        println!("first load {:?}", t.elapsed());
        t = std::time::Instant::now();
        for _ in 0..10 {
            l.load().unwrap();
        }
        println!("later loads {:?}", t.elapsed() / 10);
        t = std::time::Instant::now();
        let raw = || -> Result<u32> { wait!(l.0.GetNotificationsAsync(NotificationKinds::Toast)?)?.Size() };
        println!("list alone {:?} in {:?}", raw(), t.elapsed());
        t = std::time::Instant::now();
        println!("one by id {} in {:?}", l.0.GetNotification(a[0].id).is_ok(), t.elapsed());
        println!("missing id {:?}", l.0.GetNotification(u32::MAX - 7).map(|_| ()).map_err(|e| e.code()));
        println!(
            "listener {}: with app id {}, name {}, title {}, body {}",
            a.len(),
            n(&a, |t| !t.app_id.is_empty()),
            n(&a, |t| !t.app.is_empty()),
            n(&a, |t| !t.title.is_empty()),
            n(&a, |t| !t.body.is_empty())
        );
        let b = Store::system().unwrap().load().unwrap();
        let pair = |t: &Toast| b.iter().find(|o| o.id == t.id);
        println!(
            "store {}: ids in both {}, same time {}, same app id {}, same title {}, same body {}",
            b.len(),
            n(&a, |t| pair(t).is_some()),
            n(&a, |t| pair(t).is_some_and(|o| (o.at - t.at).abs() < 20_000_000)),
            n(&a, |t| pair(t).is_some_and(|o| o.app_id == t.app_id)),
            n(&a, |t| pair(t).is_some_and(|o| o.title == t.title)),
            n(&a, |t| pair(t).is_some_and(|o| o.body == t.body)),
        );
        let r = l.0.NotificationChanged(&windows::Foundation::TypedEventHandler::new(|_, _| Ok(())));
        println!("change event {:?}", r.map(|_| ()).map_err(|e| e.code()));
    }
    /// Watches for ten minutes how soon each source sees a new toast.
    #[test]
    #[ignore]
    fn live_latency() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let (l, mut s) = (Listener::new().unwrap(), Store::system().unwrap());
        let mut known: std::collections::HashSet<u32> = s.load().unwrap().iter().map(|t| t.id).collect();
        let start = std::time::Instant::now();
        let mut writes = 0;
        while start.elapsed().as_secs() < 600 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if !s.changed() {
                continue;
            }
            writes += 1;
            let list = s.load().unwrap();
            let now = super::super::store::now_ticks();
            for t in list.iter().filter(|t| !known.contains(&t.id)) {
                println!("new after {} ms, listener has it: {}", (now - t.at) / 10_000, l.0.GetNotification(t.id).is_ok());
            }
            let ids: std::collections::HashSet<u32> = list.iter().map(|t| t.id).collect();
            for id in known.difference(&ids) {
                println!("gone, listener has it: {}", l.0.GetNotification(*id).is_ok());
            }
            known = ids;
        }
        println!("store writes in ten minutes: {writes}");
    }
    fn n(l: &[Toast], f: impl Fn(&Toast) -> bool) -> usize {
        l.iter().filter(|t| f(t)).count()
    }
}
