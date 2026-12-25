use crate::bus::Chan;

#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub volume: f32,
    pub muted: bool,
    pub devices: Vec<Device>,
    pub mic_muted: bool,
    /// Per-app mixer.
    pub apps: Vec<AppVolume>,
    /// Display brightness 0..1 where the monitor supports it.
    pub brightness: Option<f32>,
}
#[derive(Clone, Debug, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub default: bool,
}
#[derive(Clone, Debug, Default)]
pub struct AppVolume {
    pub pid: u32,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Debug)]
pub enum AudioCmd {
    Volume(f32),
    ToggleMute,
    ToggleMic,
    Device(String),
    AppVolume(u32, f32),
    AppMute(u32),
    Brightness(f32),
}

pub static CMD: Chan<AudioCmd> = Chan::new();

pub fn start() {}

pub fn demo() -> Audio {
    Audio {
        volume: 0.62,
        muted: false,
        devices: vec![Device { id: "a".into(), name: "Headphones".into(), default: true }, Device { id: "b".into(), name: "Speakers".into(), default: false }],
        mic_muted: false,
        apps: vec![AppVolume { pid: 1, name: "Spotify".into(), volume: 0.8, muted: false }, AppVolume { pid: 2, name: "Discord".into(), volume: 1.0, muted: false }],
        brightness: Some(0.7),
    }
}
