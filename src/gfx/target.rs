//! Render targets: a DirectComposition swapchain for the real window, a texture for snapshots.
use super::Gfx;
use anyhow::Result;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::Interface;

pub struct Surface {
    pub rtv: ID3D11RenderTargetView,
    pub bmp: ID2D1Bitmap1,
    pub size: (u32, u32),
}

impl Surface {
    fn new(g: &Gfx, tex: &ID3D11Texture2D, size: (u32, u32)) -> Result<Surface> {
        unsafe {
            let mut rtv = None;
            g.d3d.CreateRenderTargetView(tex, None, Some(&mut rtv))?;
            let surf: IDXGISurface = tex.cast()?;
            let bmp = g.dc().CreateBitmapFromDxgiSurface(
                &surf,
                Some(&D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    ..Default::default()
                }),
            )?;
            Ok(Surface { rtv: rtv.unwrap(), bmp, size })
        }
    }
}

pub struct WindowTarget {
    chain: IDXGISwapChain2,
    wait: HANDLE,
    surface: Option<Surface>,
    size: (u32, u32),
    comp: (IDCompositionDevice, IDCompositionTarget, IDCompositionVisual),
}

const FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

impl WindowTarget {
    pub fn new(g: &Gfx, hwnd: HWND, size: (u32, u32)) -> Result<Self> {
        unsafe {
            let adapter = g.dxgi.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let chain: IDXGISwapChain2 = factory
                .CreateSwapChainForComposition(
                    &g.d3d,
                    &DXGI_SWAP_CHAIN_DESC1 {
                        Width: size.0,
                        Height: size.1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: 2,
                        Scaling: DXGI_SCALING_STRETCH,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                        Flags: FLAGS.0 as u32,
                        ..Default::default()
                    },
                    None,
                )?
                .cast()?;
            chain.SetMaximumFrameLatency(1)?;
            let wait = chain.GetFrameLatencyWaitableObject();
            let comp: IDCompositionDevice = DCompositionCreateDevice(&g.dxgi)?;
            let target = comp.CreateTargetForHwnd(hwnd, true)?;
            let visual = comp.CreateVisual()?;
            visual.SetContent(&chain)?;
            target.SetRoot(&visual)?;
            comp.Commit()?;
            Ok(WindowTarget { chain, wait, surface: None, size, comp: (comp, target, visual) })
        }
    }
    pub fn size(&self) -> (u32, u32) {
        self.size
    }
    pub fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if size != self.size {
            self.surface = None;
            unsafe { self.chain.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, FLAGS)? };
            self.size = size;
        }
        Ok(())
    }
    /// Blocks until the compositor is ready for another frame.
    pub fn wait(&self) -> bool {
        unsafe { WaitForSingleObject(self.wait, 100) == WAIT_OBJECT_0 }
    }
    pub fn surface(&mut self, g: &Gfx) -> Result<&Surface> {
        if self.surface.is_none() {
            let tex: ID3D11Texture2D = unsafe { self.chain.GetBuffer(0)? };
            self.surface = Some(Surface::new(g, &tex, self.size)?);
        }
        Ok(self.surface.as_ref().unwrap())
    }
    /// Position of the surface inside the view window, in pixels.
    pub fn offset(&self, (x, y): (f32, f32)) -> Result<()> {
        unsafe {
            self.comp.2.SetOffsetX2(x)?;
            self.comp.2.SetOffsetY2(y)?;
            self.comp.0.Commit()?;
        }
        Ok(())
    }
    pub fn present(&self) -> Result<()> {
        unsafe { self.chain.Present(1, DXGI_PRESENT(0)).ok()? };
        Ok(())
    }
}

impl Drop for WindowTarget {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.wait);
        }
    }
}

pub struct TextureTarget {
    tex: ID3D11Texture2D,
    staging: ID3D11Texture2D,
    pub surface: Surface,
}

impl TextureTarget {
    pub fn new(g: &Gfx, size: (u32, u32)) -> Result<Self> {
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC {
                Width: size.0,
                Height: size.1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                ..Default::default()
            };
            let (mut tex, mut staging) = (None, None);
            g.d3d.CreateTexture2D(&d, None, Some(&mut tex))?;
            d.Usage = D3D11_USAGE_STAGING;
            d.BindFlags = 0;
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            g.d3d.CreateTexture2D(&d, None, Some(&mut staging))?;
            let tex = tex.unwrap();
            let surface = Surface::new(g, &tex, size)?;
            Ok(TextureTarget { tex, staging: staging.unwrap(), surface })
        }
    }
    pub fn save(&self, g: &Gfx, path: &std::path::Path) -> Result<()> {
        let (w, h) = self.surface.size;
        let mut out = Vec::with_capacity((w * h * 3) as usize);
        unsafe {
            g.imm.CopyResource(&self.staging, &self.tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            g.imm.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), w as usize * 4);
                for p in row.chunks_exact(4) {
                    out.extend([p[2], p[1], p[0]]);
                }
            }
            g.imm.Unmap(&self.staging, 0);
        }
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        ::image::RgbImage::from_raw(w, h, out).unwrap().save(path)?;
        Ok(())
    }
}
