//! Keeps a copy of what is on the bar's monitor, for glass. The bar itself is left out of it.
use crate::bus;
use anyhow::{Result, bail};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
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
    /// Counts requests for a new still.
    again: u32,
    /// Where glass is, in pixels of the monitor.
    glass: Vec<RECT>,
}
#[derive(Default)]
struct Shared {
    want: Mutex<Want>,
    changed: Condvar,
    fresh: AtomicBool,
    ready: AtomicBool,
}
impl Shared {
    fn want(&self) -> MutexGuard<'_, Want> {
        self.want.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn arrived(&self) {
        self.ready.store(true, Ordering::Release);
        self.fresh.store(true, Ordering::Release);
        bus::post(|_| {});
    }
}

pub struct Capture(Arc<Shared>);

/// Where to capture from and to.
pub struct Target {
    pub adapter: IDXGIAdapter,
    pub monitor: HMONITOR,
    pub rect: RECT,
    /// A shared texture as large as the monitor.
    pub to: HANDLE,
}
// Adapters may be used from any thread, and the handles are just numbers.
unsafe impl Send for Target {}

/// A graphics device of its own: capturing and drawing on the same one block each other.
struct Source {
    dev: ID3D11Device,
    imm: ID3D11DeviceContext,
    to: ID3D11Texture2D,
    done: ID3D11Query,
    monitor: HMONITOR,
    rect: RECT,
}

impl Source {
    fn new(t: &Target) -> Result<Source> {
        unsafe {
            let (mut dev, mut imm, mut to, mut done) = (None, None, None, None);
            D3D11CreateDevice(
                &t.adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut imm),
            )?;
            let (Some(dev), Some(imm)) = (dev, imm) else { bail!("no device") };
            dev.OpenSharedResource::<ID3D11Texture2D>(t.to, &mut to)?;
            dev.CreateQuery(&D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 }, Some(&mut done))?;
            let (Some(to), Some(done)) = (to, done) else { bail!("no texture") };
            Ok(Source { dev, imm, to, done, monitor: t.monitor, rect: t.rect })
        }
    }
    /// Waits until the copies have arrived, so that the bar cannot draw the picture before them.
    fn finish(&self) {
        unsafe {
            self.imm.End(&self.done);
            self.imm.Flush();
            for _ in 0..50 {
                let mut ok = 0u32;
                if self.imm.GetData(&self.done, Some(&mut ok as *mut _ as _), 4, 0).is_err() || ok != 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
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
            self.0.changed.notify_all();
        }
    }
    /// Takes a new still, if that is the mode.
    pub fn again(&self) {
        self.0.want().again += 1;
        self.0.changed.notify_all();
    }
    /// Where glass is now. Changes elsewhere do not wake the bar.
    pub fn watch(&self, r: &[RECT]) {
        let mut w = self.0.want();
        if w.glass != r {
            w.glass = r.to_vec();
        }
    }
    /// The picture changed behind the glass since the last call.
    pub fn fresh(&self) -> bool {
        self.0.fresh.swap(false, Ordering::AcqRel)
    }
    /// There is a picture that belongs to the current mode.
    pub fn ready(&self) -> bool {
        self.0.ready.load(Ordering::Acquire)
    }
}
impl Drop for Capture {
    /// The thread ends on its own, at the latest when it next looks for a new frame.
    fn drop(&mut self) {
        self.0.want().stop = true;
        self.0.changed.notify_all();
    }
}

fn run(to: &Target, s: &Shared) {
    let mut said = String::new();
    let mut src = None;
    loop {
        let (mode, again) = {
            let mut w = s.want();
            while w.mode == Mode::Off && !w.stop {
                w = s.changed.wait(w).unwrap_or_else(|e| e.into_inner());
            }
            if w.stop {
                return;
            }
            (w.mode, w.again)
        };
        let r = (|| {
            if src.is_none() {
                src = Some(Source::new(to)?);
            }
            let Some(src) = &src else { return Ok(()) };
            if mode == Mode::Still {
                return still(src, s);
            }
            match open(src) {
                Ok(d) => follow(src, s, &d).map_err(Into::into),
                // Better than nothing.
                Err(e) => still(src, s).and(Err(e)),
            }
        })();
        if let Err(e) = r {
            // Lost when the display mode changes or a secure screen comes up; that is nothing to report.
            let lost = e.downcast_ref::<windows::core::Error>().is_some_and(|e| e.code() == DXGI_ERROR_ACCESS_LOST);
            let e = format!("{e:#}");
            if !lost && e != said {
                crate::log!("capture: {e}");
                said = e;
            }
            drop(s.changed.wait_timeout(s.want(), Duration::from_millis(if lost { 100 } else { 5000 })));
        } else if mode == Mode::Still {
            let w = s.want();
            drop(s.changed.wait_while(w, |w| w.mode == mode && w.again == again && !w.stop));
        }
        s.ready.store(false, Ordering::Release);
    }
}

/// Copies the desktop window, which is below everything else.
fn still(src: &Source, s: &Shared) -> Result<()> {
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
            let from = (bits as *const u8).add(y as usize * pitch + x as usize * 4);
            src.imm.UpdateSubresource(&src.to, 0, None, from as _, pitch as u32, 0);
            src.finish();
        }
        if let Ok(b) = bmp {
            let _ = DeleteObject(b.into());
        }
        let _ = DeleteDC(dc);
        if !ok {
            bail!("the desktop cannot be drawn");
        }
    }
    s.arrived();
    Ok(())
}

fn open(src: &Source) -> Result<IDXGIOutputDuplication> {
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

fn follow(src: &Source, s: &Shared, d: &IDXGIOutputDuplication) -> windows::core::Result<()> {
    let mut first = true;
    let mut rects: Vec<RECT> = vec![];
    let size = src.size();
    let on = || Some(s.want()).is_some_and(|w| w.mode == Mode::Live && !w.stop);
    while on() {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res = None;
        match unsafe { d.AcquireNextFrame(100, &mut info, &mut res) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
            r => r?,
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
            for r in &rects {
                let b = D3D11_BOX {
                    left: r.left.max(0) as u32,
                    top: r.top.max(0) as u32,
                    front: 0,
                    right: (r.right.max(0) as u32).min(size.0),
                    bottom: (r.bottom.max(0) as u32).min(size.1),
                    back: 1,
                };
                if b.left < b.right && b.top < b.bottom {
                    unsafe { src.imm.CopySubresourceRegion(&src.to, 0, b.left, b.top, 0, &tex, 0, Some(&b)) };
                }
            }
            src.finish();
            near = std::mem::take(&mut first) || s.want().glass.iter().any(|g| rects.iter().any(|r| meet(g, r)));
        }
        unsafe { d.ReleaseFrame()? };
        if near {
            s.arrived();
        }
        // Changes add up in the meantime.
        std::thread::sleep(if near || first { NEAR } else { FAR });
    }
    Ok(())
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
