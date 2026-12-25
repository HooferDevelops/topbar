//! Keeps a copy of what is on the bar's monitor, for glass. The bar itself is left out of it.
use crate::bus;
use anyhow::{Result, bail};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION_IDENTITY;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowRect, PW_RENDERFULLCONTENT};
use windows::core::Interface;

/// Between copies while something moves behind glass, and while the changes are elsewhere.
const NEAR: Duration = Duration::from_millis(15);
const FAR: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    /// Follows the screen. The bar's window has to be excluded from capture.
    Live,
    /// Only the desktop picture and its icons, taken once.
    Still,
}

#[derive(Default)]
struct Want {
    mode: Mode,
    stop: bool,
    frame: Option<Frame>,
    /// A brief pause and resume still needs a new first frame.
    revision: u32,
    /// Where glass is, in pixels of the monitor.
    glass: Vec<RECT>,
}
impl Want {
    fn current(&self, revision: u32) -> bool {
        !self.stop && self.revision == revision
    }
}
#[derive(Default)]
struct Shared {
    want: Mutex<Want>,
    changed: Condvar,
}
impl Shared {
    fn want(&self) -> MutexGuard<'_, Want> {
        self.want.lock().unwrap_or_else(|e| e.into_inner())
    }
    // Keep the duplication frame acquired until the UI has queued the copy.
    // Only the UI touches the immediate context, so neither a second device nor a GPU fence is needed.
    fn deliver(&self, revision: u32, frame: Frame) {
        let mut w = self.want();
        if !w.current(revision) {
            return;
        }
        w.frame = Some(frame);
        bus::wake();
        drop(self.changed.wait_while(w, |w| w.current(revision) && w.frame.is_some()));
    }
}

enum Frame {
    Live { tex: ID3D11Texture2D, rects: Vec<RECT>, near: bool },
    Still { bytes: Vec<u8>, pitch: u32 },
}

pub struct Capture(Arc<Shared>);

pub struct Target {
    pub dev: ID3D11Device,
    pub monitor: HMONITOR,
    pub rect: RECT,
}
// The device is thread safe. Only the monitor's numeric identity is needed.
unsafe impl Send for Target {}

impl Target {
    fn size(&self) -> (u32, u32) {
        ((self.rect.right - self.rect.left) as u32, (self.rect.bottom - self.rect.top) as u32)
    }
}

impl Capture {
    pub fn new(to: Target) -> Capture {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("capture".into()).spawn(move || run(&to, &s));
        Capture(shared)
    }
    pub fn set(&self, mode: Mode) {
        let mut w = self.0.want();
        if w.mode != mode {
            w.mode = mode;
            w.revision = w.revision.wrapping_add(1);
            w.frame = None;
            self.0.changed.notify_all();
        }
    }
    /// Takes a new still, if that is the mode.
    pub fn again(&self) {
        let mut w = self.0.want();
        if w.mode == Mode::Still {
            w.frame = None;
            w.revision = w.revision.wrapping_add(1);
            self.0.changed.notify_all();
        }
    }
    /// Where glass is now. Changes elsewhere do not wake the bar.
    pub fn watch(&self, rects: impl Iterator<Item = RECT>) {
        let mut w = self.0.want();
        if w.mode == Mode::Live {
            w.glass.clear();
            w.glass.extend(rects);
        }
    }
    /// Some(true) if the new pixels are under visible glass.
    pub fn copy(&self, ctx: &ID3D11DeviceContext, to: &ID3D11Texture2D, size: (u32, u32)) -> Option<bool> {
        let mut w = self.0.want();
        let near = match w.frame.take()? {
            Frame::Still { bytes, pitch } => {
                unsafe { ctx.UpdateSubresource(to, 0, None, bytes.as_ptr() as _, pitch, 0) };
                true
            }
            Frame::Live { tex, rects, near } => {
                for r in rects {
                    let b = D3D11_BOX {
                        left: r.left.max(0) as u32,
                        top: r.top.max(0) as u32,
                        front: 0,
                        right: (r.right.max(0) as u32).min(size.0),
                        bottom: (r.bottom.max(0) as u32).min(size.1),
                        back: 1,
                    };
                    if b.left < b.right && b.top < b.bottom {
                        unsafe { ctx.CopySubresourceRegion(to, 0, b.left, b.top, 0, &tex, 0, Some(&b)) };
                    }
                }
                near
            }
        };
        self.0.changed.notify_one();
        Some(near)
    }
}
impl Drop for Capture {
    /// The thread ends on its own, at the latest when it next looks for a new frame.
    fn drop(&mut self) {
        self.0.want().stop = true;
        self.0.changed.notify_all();
    }
}

fn run(src: &Target, s: &Shared) {
    let mut said = String::new();
    loop {
        let (mode, revision) = {
            let mut w = s.want();
            while w.mode == Mode::Off && !w.stop {
                w = s.changed.wait(w).unwrap_or_else(|e| e.into_inner());
            }
            if w.stop {
                return;
            }
            (w.mode, w.revision)
        };
        let r = if mode == Mode::Still {
            still(src, s, revision)
        } else {
            match open(src) {
                Ok(d) => follow(src, s, &d, revision).map_err(Into::into),
                // Better than nothing.
                Err(e) if s.want().current(revision) => still(src, s, revision).and(Err(e)),
                Err(_) => Ok(()),
            }
        };
        if let Err(e) = r {
            // Lost when the display mode changes or a secure screen comes up; that is nothing to report.
            let lost = e.downcast_ref::<windows::core::Error>().is_some_and(|e| e.code() == DXGI_ERROR_ACCESS_LOST);
            let e = format!("{e:#}");
            if !lost && e != said {
                crate::log!("capture: {e}");
                said = e;
            }
            let delay = Duration::from_millis(if lost { 100 } else { 5000 });
            drop(s.changed.wait_timeout_while(s.want(), delay, |w| w.current(revision)));
        } else if mode == Mode::Still {
            drop(s.changed.wait_while(s.want(), |w| w.current(revision)));
        }
    }
}

/// Copies the desktop window, which is below everything else.
fn still(src: &Target, s: &Shared, revision: u32) -> Result<()> {
    unsafe {
        let h = GetShellWindow();
        let mut r = RECT::default();
        GetWindowRect(h, &mut r)?;
        let (w, h2) = (r.right - r.left, r.bottom - r.top);
        let (x, y) = (src.rect.left - r.left, src.rect.top - r.top);
        let (mw, mh) = src.size();
        if x < 0 || y < 0 || x + mw as i32 > w || y + mh as i32 > h2 {
            bail!("no desktop on this display");
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h2, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let dc = CreateCompatibleDC(None);
        let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let ok = bmp.as_ref().is_ok_and(|b| {
            let old = SelectObject(dc, (*b).into());
            let ok = PrintWindow(h, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool() && GdiFlush().as_bool();
            SelectObject(dc, old);
            ok
        });
        if ok {
            let pitch = w as usize * 4;
            let mut bytes = Vec::with_capacity(mw as usize * mh as usize * 4);
            for row in 0..mh as usize {
                let from = (bits as *const u8).add((y as usize + row) * pitch + x as usize * 4);
                bytes.extend_from_slice(std::slice::from_raw_parts(from, mw as usize * 4));
            }
            s.deliver(revision, Frame::Still { bytes, pitch: mw * 4 });
        }
        if let Ok(b) = bmp {
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteDC(dc);
        if !ok {
            bail!("the desktop cannot be drawn");
        }
    }
    Ok(())
}

fn open(src: &Target) -> Result<IDXGIOutputDuplication> {
    unsafe {
        let adapter = src.dev.cast::<IDXGIDevice>()?.GetAdapter()?;
        let mut i = 0;
        while let Ok(o) = adapter.EnumOutputs(i) {
            i += 1;
            if o.GetDesc()?.Monitor != src.monitor {
                continue;
            }
            let d = o.cast::<IDXGIOutput1>()?.DuplicateOutput(&src.dev)?;
            let g = d.GetDesc();
            if (g.ModeDesc.Width, g.ModeDesc.Height) != src.size() || g.Rotation != DXGI_MODE_ROTATION_IDENTITY {
                bail!("turned display");
            }
            return Ok(d);
        }
        bail!("display belongs to another graphics card")
    }
}

fn follow(src: &Target, s: &Shared, d: &IDXGIOutputDuplication, revision: u32) -> windows::core::Result<()> {
    let mut first = true;
    let mut rects: Vec<RECT> = vec![];
    let size = src.size();
    while s.want().current(revision) {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res = None;
        match unsafe { d.AcquireNextFrame(100, &mut info, &mut res) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
            r => r?,
        }
        if !s.want().current(revision) {
            unsafe { d.ReleaseFrame()? };
            break;
        }
        // Without a present time only the pointer moved.
        let mut near = false;
        if let Some(res) = res.filter(|_| info.LastPresentTime != 0) {
            if first {
                rects = vec![RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 }];
            } else {
                changed(d, info.TotalMetadataBufferSize, &mut rects)?;
            }
            let tex: ID3D11Texture2D = res.cast()?;
            near = std::mem::take(&mut first) || s.want().glass.iter().any(|g| rects.iter().any(|r| meet(g, r)));
            if !rects.is_empty() {
                s.deliver(revision, Frame::Live { tex, rects: std::mem::take(&mut rects), near });
            }
        }
        unsafe { d.ReleaseFrame()? };
        // Changes add up in the meantime.
        drop(s.changed.wait_timeout_while(s.want(), if near || first { NEAR } else { FAR }, |w| w.current(revision)));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn resume_discards_in_flight_frames() {
    let capture = Capture(Arc::default());
    for mode in [Mode::Live, Mode::Still] {
        capture.set(mode);
        let first = capture.0.want().revision;
        let frame = || Frame::Still { bytes: vec![], pitch: 0 };
        capture.0.want().frame = Some(frame());
        capture.set(Mode::Off);
        capture.set(mode);
        capture.0.deliver(first, frame());
        assert!(capture.0.want().frame.is_none());
    }
}

fn meet(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Everything that differs from the frame before, moved parts included.
fn changed(d: &IDXGIOutputDuplication, size: u32, out: &mut Vec<RECT>) -> windows::core::Result<()> {
    out.clear();
    if size == 0 {
        return Ok(());
    }
    unsafe {
        let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT::default(); size as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>() + 1];
        let mut n = 0;
        d.GetFrameMoveRects(size_of_val(&moves[..]) as u32, moves.as_mut_ptr(), &mut n)?;
        moves.truncate(n as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>());
        out.resize(size as usize / size_of::<RECT>() + 1, RECT::default());
        d.GetFrameDirtyRects(size_of_val(&out[..]) as u32, out.as_mut_ptr(), &mut n)?;
        out.truncate(n as usize / size_of::<RECT>());
        out.extend(moves.iter().map(|m| m.DestinationRect));
    }
    Ok(())
}
