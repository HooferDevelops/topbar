use crate::bus::Chan;
use crate::gfx::Image;
use crate::ui::Color;

#[derive(Clone, Debug, Default)]
pub struct Media {
    /// A session exists.
    pub active: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub app_id: String,
    pub app_name: String,
    pub art: Option<Image>,
    pub art_color: Option<Color>,
    /// Seconds, as of `State::time == at`. Use `Media::pos`.
    pub position: f64,
    pub at: f64,
    pub duration: f64,
    pub shuffle: Option<bool>,
    /// 0 none, 1 track, 2 list
    pub repeat: Option<u8>,
    pub can_seek: bool,
    /// Titles of every session (app names), and which one is shown.
    pub sessions: Vec<String>,
    pub current: usize,
    /// Output levels per band, 0..1, for the visualiser.
    pub bands: [f32; 5],
}

impl Media {
    /// Playback position now, given `State::time`.
    pub fn pos(&self, time: f64) -> f64 {
        let p = if self.playing { self.position + (time - self.at) } else { self.position };
        if self.duration > 0.0 { p.clamp(0.0, self.duration) } else { p.max(0.0) }
    }
}

#[derive(Clone, Debug)]
pub enum MediaCmd {
    PlayPause,
    Next,
    Prev,
    Seek(f64),
    Shuffle,
    Repeat,
    Session(usize),
}

pub static CMD: Chan<MediaCmd> = Chan::new();

pub fn start() {}

/// Placeholder cover: a blue/silver gradient square.
pub fn demo_art() -> Image {
    let n = 96u32;
    let mut px = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
            let d = ((u - 0.55).powi(2) + (v - 0.45).powi(2)).sqrt();
            let k = (1.0 - d * 1.5).clamp(0.0, 1.0);
            px.extend([(70.0 + 150.0 * k) as u8, (105.0 + 130.0 * k) as u8, (165.0 + 85.0 * k) as u8, 255]);
        }
    }
    Image::from_rgba(n, n, px)
}

pub fn demo() -> Media {
    let art = demo_art();
    Media {
        active: true,
        playing: true,
        title: "DON'T BELIEVE IT".into(),
        artist: "John Summit, Absolutely".into(),
        album: "Single".into(),
        app_id: "Spotify.exe".into(),
        app_name: "Spotify".into(),
        art_color: Some(art.dominant()),
        art: Some(art),
        position: 33.0,
        at: 0.0,
        duration: 188.0,
        shuffle: Some(false),
        repeat: Some(0),
        can_seek: true,
        sessions: vec!["Spotify".into()],
        current: 0,
        bands: [0.4, 0.9, 0.55, 0.8, 0.35],
    }
}
