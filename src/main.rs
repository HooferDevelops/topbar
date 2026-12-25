#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bar;
mod bus;
mod config;
mod gfx;
mod island;
mod platform;
mod services;
mod sim;
mod state;
mod ui;

use std::io::Write;

/// Appends a line to ~/.topbar/topbar.log (and stderr in debug builds).
#[macro_export]
macro_rules! log {
    ($($a:tt)*) => { $crate::log_line(&format!($($a)*)) };
}

pub fn log_line(s: &str) {
    let line = format!("{} {s}\n", chrono::Local::now().format("%F %T"));
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    let p = config::dir().join("topbar.log");
    let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > 1_000_000);
    let f = std::fs::OpenOptions::new().create(true).append(!big).write(true).truncate(big).open(p);
    if let Ok(mut f) = f {
        let _ = f.write_all(line.as_bytes());
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let r = match args.first().map(String::as_str) {
        Some("sim") => {
            platform::attach_console();
            if std::env::var_os("TOPBAR_HOME").is_none() {
                unsafe { std::env::set_var("TOPBAR_HOME", std::env::temp_dir().join("topbar-sim")) };
            }
            sim::run(&args[1..].join(" "))
        }
        Some("--new-mod" | "--check-mod" | "--install-plugin" | "--update-plugin") => {
            platform::attach_console();
            let arg = args.get(1).map_or("", String::as_str);
            let result = if matches!(args[0].as_str(), "--install-plugin" | "--update-plugin") {
                services::mods::install_plugin(std::path::Path::new(arg), args[0] == "--update-plugin").map(|p| p.display().to_string())
            } else if args[0] == "--new-mod" {
                services::mods::create(arg).map(|p| p.display().to_string())
            } else {
                services::mods::load(std::path::Path::new(arg)).map(|(id, w)| format!("OK  {id}  {}", w.name))
            };
            match result {
                Ok(message) => println!("{message}"),
                Err(e) => {
                    eprintln!("{e:#}");
                    std::process::exit(1);
                }
            }
            Ok(())
        }
        Some("--open") => platform::open_running(args.get(1).map_or("", |s| s)),
        Some("--quit") => platform::quit_running(),
        Some("--restore") => {
            platform::taskbar::restore();
            Ok(())
        }
        Some("--watchdog") => platform::taskbar::watchdog(args.get(1).and_then(|p| p.parse().ok()).unwrap_or(0)),
        Some("--claude-status") => services::ai::statusline(),
        Some("--after") => {
            platform::wait_exit(args.get(1).and_then(|p| p.parse().ok()).unwrap_or(0));
            platform::run()
        }
        _ => platform::run(),
    };
    if let Err(e) = r {
        log!("fatal: {e:#}");
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}
