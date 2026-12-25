//! Shell icons and thumbnails as images.
use super::apps::{PACKAGE_PATH, take};
use crate::gfx::Image;
use crate::platform::wide;
use std::path::Path;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, Interface, PCWSTR};

/// Copies a 32-bit bitmap with premultiplied alpha.
fn from_bitmap(h: HBITMAP) -> Option<Image> {
    unsafe {
        let mut b = BITMAP::default();
        if GetObjectW(h.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _)) == 0 {
            return None;
        }
        let (w, h2) = (b.bmWidth, b.bmHeight.abs());
        if !(1..=1024).contains(&w) || !(1..=1024).contains(&h2) {
            return None;
        }
        let mut px = vec![0u8; (w * h2 * 4) as usize];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h2,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = GetDC(None);
        let n = GetDIBits(dc, h, 0, h2 as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return None;
        }
        let opaque = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            let a = p[3] as u32;
            if opaque {
                p[3] = 255;
            } else if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Some(Image::from_rgba(w as u32, h2 as u32, px))
    }
}

/// Cuts a wide transparent margin, so icons on a padded canvas are as large as the others.
fn trim(img: Image) -> Image {
    let (w, h) = (img.w as usize, img.h as usize);
    let solid = |x: usize, y: usize| img.px[(y * w + x) * 4 + 3] > 24;
    let edge = (0..w.min(h) / 2).take_while(|m| {
        let (r, b) = (w - 1 - m, h - 1 - m);
        !(*m..=r).any(|x| solid(x, *m) || solid(x, b)) && !(*m..=b).any(|y| solid(*m, y) || solid(r, y))
    });
    let m = edge.count();
    if w != h || m * 8 < w || m * 2 + 8 > w {
        return img;
    }
    let n = w - m * 2;
    let px = (0..n).flat_map(|y| {
        let a = ((y + m) * w + m) * 4;
        img.px[a..a + n * 4].iter().copied()
    });
    Image::from_rgba(n as u32, n as u32, px.collect())
}

fn image(item: &IShellItem, size: i32, flags: SIIGBF) -> Option<Image> {
    unsafe {
        let f: IShellItemImageFactory = item.cast().ok()?;
        let h = f.GetImage(SIZE { cx: size, cy: size }, flags).ok()?;
        let img = from_bitmap(h);
        let _ = DeleteObject(h.into());
        img
    }
}

/// Icon size that stays sharp at the system scale.
pub fn size() -> i32 {
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() };
    match dpi {
        0..=115 => 48,
        116..=155 => 64,
        _ => 96,
    }
}

fn item(path: &str) -> Option<IShellItem> {
    let w = wide(path);
    unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok() }
}
/// Icon of an app in the Applications folder.
pub fn app(id: &str) -> Option<Image> {
    let i = item(&format!("shell:AppsFolder\\{id}"))?;
    let own = id.contains('!').then(|| logo(&i)).flatten();
    own.or_else(|| image(&i, size(), SIIGBF_ICONONLY)).map(trim)
}

/// Logo file of a packaged app. The shell would put it on a coloured tile.
fn logo(i: &IShellItem) -> Option<Image> {
    const LOGO: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x86d40b4d_9069_443c_819a_2a54090dccec), pid: 2 };
    let i: IShellItem2 = i.cast().ok()?;
    let text = |k| unsafe { take(i.GetString(k)) }.filter(|s| !s.is_empty());
    let file = Path::new(&text(&PACKAGE_PATH)?).join(text(&LOGO)?);
    let stem = file.file_stem()?.to_str()?.to_lowercase();
    let names = std::fs::read_dir(file.parent()?).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok());
    let best = names.filter_map(|n| Some((variant(&n, &stem, size() as u32)?, n))).min()?;
    Image::open(file.with_file_name(best.1), 96)
}
/// How well "stem.targetsize-48_altform-unplated.png" suits `want` pixels; lower is better.
fn variant(name: &str, stem: &str, want: u32) -> Option<(u32, u32)> {
    let n = name.to_lowercase();
    let q = n.strip_suffix(".png")?.strip_prefix(stem)?;
    if !(q.is_empty() || q.starts_with('.')) || ["contrast-", "lightunplated", "layoutdir-", "theme-light"].iter().any(|x| q.contains(x)) {
        return None;
    }
    let number = |k: &str| q.split(['.', '_']).find_map(|p| p.strip_prefix(k)?.parse::<u32>().ok());
    // Small logos are 44 units wide.
    let (class, px) = match number("targetsize-") {
        Some(s) => (if q.contains("altform-unplated") { 0 } else { 1 }, s),
        None => (2, 44 * number("scale-").unwrap_or(100) / 100),
    };
    // Sharpness first: anything smaller than wanted loses to everything large enough.
    Some(if px >= want { (class, px - want) } else { (10 + class, want - px) })
}
pub fn path(path: &str) -> Option<Image> {
    image(&item(path)?, size(), SIIGBF_ICONONLY)
}
/// Preview of a picture, video or document, if there is one.
pub fn thumbnail(path: &str) -> Option<Image> {
    image(&item(path)?, size(), SIIGBF_THUMBNAILONLY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_variants() {
        let pick = |names: &[&'static str], want| names.iter().filter_map(|n| Some((variant(n, "applist", want)?, *n))).min().map(|v| v.1);
        let all = [
            "AppList.png",
            "AppList.scale-200.png",
            "AppList.targetsize-16_altform-unplated.png",
            "AppList.targetsize-48.png",
            "AppList.targetsize-48_altform-unplated.png",
            "AppList.targetsize-48_altform-lightunplated.png",
            "AppList.targetsize-48_altform-unplated_contrast-white.png",
            "AppList.targetsize-256_altform-unplated.png",
            "AppListWide.targetsize-48.png",
        ];
        assert_eq!(pick(&all, 48), Some("AppList.targetsize-48_altform-unplated.png"));
        assert_eq!(pick(&all, 64), Some("AppList.targetsize-256_altform-unplated.png"));
        assert_eq!(pick(&all[..3], 48), Some("AppList.scale-200.png"));
        assert_eq!(pick(&all[..1], 48), Some("AppList.png"));
        assert_eq!(pick(&all[8..], 48), None);
    }
}
