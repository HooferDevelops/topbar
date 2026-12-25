//! Draws the app icon: `cargo run --example icon` writes assets/topbar.ico.
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};

const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// Signed distance to a pill centred at (x, y).
fn pill(p: (f32, f32), x: f32, y: f32, w: f32, h: f32) -> f32 {
    let r = h * 0.5;
    ((p.0 - x).abs() - (w * 0.5 - r)).max(0.0).hypot(p.1 - y) - r
}

/// RGBA, straight alpha. A dark pill with a line of text and an accent dot.
fn draw(n: u32) -> Vec<u8> {
    let px = 1.0 / n as f32;
    let cover = |d: f32| (0.5 - d / px).clamp(0.0, 1.0);
    let mut out = vec![];
    for y in 0..n {
        for x in 0..n {
            let p = ((x as f32 + 0.5) * px, (y as f32 + 0.5) * px);
            // Premultiplied while layers are added.
            let mut c = [0.0f32; 4];
            let mut over = |rgb: u32, a: f32| {
                let s = [16, 8, 0].map(|i| (rgb >> i & 255) as f32 / 255.0);
                c = [0, 1, 2, 3].map(|i| s.get(i).unwrap_or(&1.0) * a + c[i] * (1.0 - a));
            };
            let body = pill(p, 0.5, 0.5, 0.98, 0.56);
            over(0x5A4A46, cover(body));
            over(0x1D1210, cover(body + (0.012f32).max(px * 0.9)));
            over(0xF2EDEB, 0.92 * cover(pill(p, 0.36, 0.5, 0.32, (0.075f32).max(1.6 * px))));
            over(0xF07A5A, cover((p.0 - 0.72).hypot(p.1 - 0.5) - 0.115));
            let a = c[3].max(1e-6);
            out.extend([c[0] / a, c[1] / a, c[2] / a, c[3]].map(|v| (v * 255.0).round() as u8));
        }
    }
    out
}

/// Icon image in the classic bitmap form, which every program understands.
fn bitmap(n: u32, px: &[u8]) -> Vec<u8> {
    let mask = n.div_ceil(32) * 4 * n;
    let mut b = vec![];
    for v in [40, n, n * 2] {
        b.extend(v.to_le_bytes());
    }
    b.extend([1, 0, 32, 0]);
    for v in [0, n * n * 4 + mask, 0, 0, 0, 0] {
        b.extend(v.to_le_bytes());
    }
    for row in px.chunks_exact(n as usize * 4).rev() {
        b.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    b.resize(b.len() + mask as usize, 0);
    b
}

fn main() {
    let images: Vec<Vec<u8>> = SIZES
        .iter()
        .map(|&n| {
            let px = draw(n);
            if n <= 48 {
                return bitmap(n, &px);
            }
            let mut b = vec![];
            PngEncoder::new(&mut b).write_image(&px, n, n, ExtendedColorType::Rgba8).unwrap();
            b
        })
        .collect();
    let mut ico = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    let mut at = 6 + 16 * SIZES.len() as u32;
    for (n, b) in SIZES.iter().zip(&images) {
        ico.extend([*n as u8, *n as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((b.len() as u32).to_le_bytes());
        ico.extend(at.to_le_bytes());
        at += b.len() as u32;
    }
    ico.extend(images.concat());
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/topbar.ico"), ico).unwrap();
}
