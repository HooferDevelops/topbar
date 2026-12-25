//! HICON to `Image`.
use crate::gfx::Image;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO};

/// Reads an icon at its own size, with its transparency: the alpha channel if it has one, else
/// its mask. The caller keeps ownership. Works for icons of other programs too.
pub fn icon_to_image(icon: HICON) -> Option<Image> {
    let (w, h, px) = pixels(icon)?;
    Some(Image::from_rgba(w, h, px))
}

/// Straight-alpha RGBA.
pub fn pixels(icon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut i = ICONINFO::default();
        GetIconInfo(icon, &mut i).ok()?;
        let dc = CreateCompatibleDC(None);
        let out = (|| {
            let mut b = BITMAP::default();
            let bmp = if i.hbmColor.is_invalid() { i.hbmMask } else { i.hbmColor };
            if GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _)) == 0 {
                return None;
            }
            // Without a colour bitmap the mask holds two images, one above the other.
            let (w, h) = (b.bmWidth, if i.hbmColor.is_invalid() { b.bmHeight / 2 } else { b.bmHeight });
            if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
                return None;
            }
            let px = if i.hbmColor.is_invalid() {
                let both = bits(dc, i.hbmMask, w, h * 2)?;
                let (and, xor) = both.split_at(both.len() / 2);
                masked(xor, and)
            } else {
                let c = bits(dc, i.hbmColor, w, h)?;
                if b.bmBitsPixel == 32 && c.chunks_exact(4).any(|p| p[3] != 0) {
                    c.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
                } else {
                    masked(&c, &bits(dc, i.hbmMask, w, h)?)
                }
            };
            Some((w as u32, h as u32, px))
        })();
        let _ = DeleteDC(dc);
        let _ = DeleteObject(i.hbmColor.into());
        let _ = DeleteObject(i.hbmMask.into());
        out
    }
}

/// Top-down BGRA, whatever the bitmap's format.
unsafe fn bits(dc: HDC, bmp: HBITMAP, w: i32, h: i32) -> Option<Vec<u8>> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let n = unsafe { GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS) };
    (n == h).then_some(px)
}

/// Pixels that are masked out but still have a colour mean "invert what is behind"; on a dark
/// bar that is the colour itself.
fn masked(color: &[u8], mask: &[u8]) -> Vec<u8> {
    let one = |(c, m): (&[u8], &[u8])| {
        let shown = m[0] == 0 || c[..3] != [0, 0, 0];
        [c[2], c[1], c[0], if shown { 255 } else { 0 }]
    };
    color.chunks_exact(4).zip(mask.chunks_exact(4)).flat_map(one).collect()
}

/// Programs that follow a light Windows theme hand out black glyphs. Turns those white; icons
/// with any colour or light part are left alone.
pub fn for_dark(px: &mut [u8]) {
    let mut seen = false;
    for p in px.chunks_exact(4).filter(|p| p[3] > 40) {
        let (hi, lo) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        if hi > 90 || hi - lo > 24 {
            return;
        }
        seen = true;
    }
    if seen {
        for p in px.chunks_exact_mut(4) {
            for c in &mut p[..3] {
                *c = 255 - *c;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Builds an icon from BGRA pixels (or none, for a two-colour icon) and mask rows.
    fn make(w: i32, h: i32, color: Option<&[u8]>, mask: &[u8]) -> HICON {
        unsafe {
            let rows = if color.is_some() { h } else { h * 2 };
            let m = CreateBitmap(w, rows, 1, 1, Some(mask.as_ptr() as _));
            let mut c = HBITMAP::default();
            if let Some(px) = color {
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                    ..Default::default()
                };
                let mut p = std::ptr::null_mut();
                c = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut p, None, 0).unwrap();
                std::ptr::copy_nonoverlapping(px.as_ptr(), p as *mut u8, px.len());
            }
            let i = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: m, hbmColor: c, ..Default::default() }).unwrap();
            let _ = DeleteObject(m.into());
            let _ = DeleteObject(c.into());
            i
        }
    }

    #[test]
    fn alpha_icon() {
        let bgra = [10, 20, 30, 255, 200, 100, 50, 128, 0, 0, 0, 0, 1, 2, 3, 4].repeat(4);
        let i = make(4, 4, Some(&bgra), &[0; 8]);
        let (w, h, px) = pixels(i).unwrap();
        assert_eq!((w, h), (4, 4));
        assert_eq!(px[..8], [30, 20, 10, 255, 50, 100, 200, 128]);
        assert_eq!(px[11], 0);
        unsafe { DestroyIcon(i).unwrap() };
    }

    #[test]
    fn masked_icon() {
        // No alpha anywhere: the mask decides. Rows are 16-bit aligned, high bit first.
        let bgra = [9, 8, 7, 0].repeat(16);
        let mask = [0b0100_0000, 0, 0, 0, 0, 0, 0, 0];
        let mut black = bgra.clone();
        black[4..7].fill(0);
        let i = make(4, 4, Some(&black), &mask);
        let (_, _, px) = pixels(i).unwrap();
        assert_eq!(px[..8], [7, 8, 9, 255, 0, 0, 0, 0]);
        unsafe { DestroyIcon(i).unwrap() };
    }

    #[test]
    fn two_colour_icon() {
        // Top half hides, bottom half paints: black, white, clear, inverted.
        let mask = [0b0011_0000, 0, 0b0101_0000, 0];
        let i = make(4, 1, None, &mask);
        let (w, h, px) = pixels(i).unwrap();
        assert_eq!((w, h), (4, 1));
        assert_eq!(px, [0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255]);
        unsafe { DestroyIcon(i).unwrap() };
    }

    #[test]
    fn system_icon_has_straight_alpha() {
        let i = unsafe { LoadIconW(None, IDI_WARNING) }.unwrap();
        let img = icon_to_image(i).unwrap();
        assert!(img.w >= 16 && img.w == img.h);
        // Soft edges brighter than their alpha can only be straight, not premultiplied.
        assert!(img.px.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 250 && p[0] > p[3]));
        assert!(icon_to_image(HICON::default()).is_none());
    }

    #[test]
    fn black_glyphs_turn_white() {
        let mut a = vec![0, 0, 0, 255, 20, 20, 20, 120, 0, 0, 0, 0];
        for_dark(&mut a);
        assert_eq!(a[..8], [255, 255, 255, 255, 235, 235, 235, 120]);
        let mut b = vec![0, 0, 0, 255, 200, 200, 200, 255];
        let keep = b.clone();
        for_dark(&mut b);
        assert_eq!(b, keep);
    }
}
