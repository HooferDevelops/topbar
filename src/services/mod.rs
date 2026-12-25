//! Background data sources. Each module owns its model (stored in `State`), a `demo()` sample
//! used by the simulator, and `start()`, which spawns a thread that reports through `bus::post`.
pub mod ai;
pub mod apps;
pub mod audio;
pub mod calendar;
pub mod focus;
pub mod github;
pub mod layouts;
pub mod media;
pub mod mods;
pub mod network;
pub mod notifications;
pub mod search;
pub mod stash;
pub mod system;
pub mod timer;
pub mod todo;
pub mod tray;
pub mod update;
pub mod user;
pub mod wallpaper;
pub mod weather;

pub fn start_all() {
    mods::start();
    user::start();
    wallpaper::start();
    system::start();
    apps::start();
    media::start();
    audio::start();
    network::start();
    notifications::start();
    calendar::start();
    todo::start();
    timer::start();
    focus::start();
    stash::start();
    layouts::start();
    weather::start();
    github::start();
    ai::start();
    search::start();
    tray::start();
}

/// Spawns a named service thread with COM initialised (MTA).
pub fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        f()
    });
}
