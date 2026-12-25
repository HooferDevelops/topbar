//! CPU-side images. The renderer uploads them on first use, keyed by id.
use crate::ui::Color;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct Image {
    pub id: u64,
    pub w: u32,
    pub h: u32,
    /// Straight-alpha RGBA8.
    pub px: Arc<Vec<u8>>,
}

impl PartialEq for Image {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}

impl Image {
    pub fn from_rgba(w: u32, h: u32, px: Vec<u8>) -> Image {
        assert_eq!(px.len(), (w * h * 4) as usize);
        Image { id: NEXT.fetch_add(1, Ordering::Relaxed), w, h, px: Arc::new(px) }
    }
    /// Decodes png/jpeg/webp/gif/bmp/ico and downsizes so neither side exceeds `max`.
    pub fn decode(bytes: &[u8], max: u32) -> Option<Image> {
        Some(Self::from_dynamic(image::load_from_memory(bytes).ok()?, max))
    }
    pub fn open(path: impl AsRef<std::path::Path>, max: u32) -> Option<Image> {
        Self::decode(&std::fs::read(path).ok()?, max)
    }
    fn from_dynamic(img: image::DynamicImage, max: u32) -> Image {
        let img = if img.width().max(img.height()) > max { img.resize(max, max, image::imageops::FilterType::Triangle) } else { img };
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        Image::from_rgba(w, h, rgba.into_raw())
    }
    /// Most prominent saturated colour (falls back to the mean).
    pub fn dominant(&self) -> Color {
        let mut bins = [(0.0f32, 0.0f32, 0.0f32, 0.0f32); 24];
        let mut mean = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let step = ((self.w * self.h) as usize / 4096).max(1);
        for p in self.px.chunks_exact(4).step_by(step) {
            if p[3] < 128 {
                continue;
            }
            let c = Color::rgb(p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0);
            mean = (mean.0 + c.r, mean.1 + c.g, mean.2 + c.b, mean.3 + 1.0);
            let (l, ch, h) = c.to_oklch();
            let w = ch * (1.0 - (l - 0.6).abs()).max(0.05);
            let i = (((h / std::f32::consts::TAU + 1.0).fract()) * 24.0) as usize % 24;
            let b = &mut bins[i];
            *b = (b.0 + c.r * w, b.1 + c.g * w, b.2 + c.b * w, b.3 + w);
        }
        let best = bins.iter().max_by(|a, b| a.3.total_cmp(&b.3)).unwrap();
        if best.3 > mean.3 * 0.01 {
            Color::rgb(best.0 / best.3, best.1 / best.3, best.2 / best.3)
        } else if mean.3 > 0.0 {
            Color::rgb(mean.0 / mean.3, mean.1 / mean.3, mean.2 / mean.3)
        } else {
            Color::rgb(0.3, 0.3, 0.3)
        }
    }
}
