use crate::bus::Chan;
use crate::gfx::Image;
use crate::ui::Color;
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct Wallpaper {
    pub path: PathBuf,
    /// Current wallpaper, small.
    pub thumb: Option<Image>,
    pub color: Option<Color>,
    /// Picker contents.
    pub items: Vec<Item>,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub thumb: Option<Image>,
}

#[derive(Clone, Debug)]
pub enum WallpaperCmd {
    /// Load picker thumbnails.
    List,
    Set(PathBuf),
    Folder(PathBuf),
}

pub static CMD: Chan<WallpaperCmd> = Chan::new();

pub fn start() {}

pub fn demo() -> Wallpaper {
    let img = |a: [f32; 3], b: [f32; 3]| {
        let (w, h) = (160u32, 90u32);
        let mut px = vec![];
        for y in 0..h {
            for x in 0..w {
                let t = (y as f32 / h as f32 + 0.15 * (x as f32 * 0.07).sin()).clamp(0.0, 1.0);
                px.extend((0..3).map(|i| ((a[i] + (b[i] - a[i]) * t) * 255.0) as u8));
                px.push(255);
            }
        }
        Image::from_rgba(w, h, px)
    };
    let main = img([0.55, 0.16, 0.12], [0.86, 0.72, 0.32]);
    Wallpaper {
        path: "C:/Pictures/twilight.jpg".into(),
        color: Some(crate::ui::hex(0xB8402A)),
        items: vec![
            Item { path: "C:/Pictures/twilight.jpg".into(), thumb: Some(main.clone()) },
            Item { path: "C:/Pictures/ocean.jpg".into(), thumb: Some(img([0.05, 0.2, 0.4], [0.3, 0.7, 0.8])) },
            Item { path: "C:/Pictures/forest.jpg".into(), thumb: Some(img([0.05, 0.2, 0.1], [0.5, 0.7, 0.3])) },
            Item { path: "C:/Pictures/dusk.jpg".into(), thumb: Some(img([0.2, 0.1, 0.35], [0.9, 0.5, 0.4])) },
        ],
        thumb: Some(main),
    }
}
