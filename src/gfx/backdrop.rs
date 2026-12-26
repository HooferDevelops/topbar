//! What is on the screen behind the bar, sharp and in three blurred sizes, for glass to bend.
use super::shape::compile;
use anyhow::Result;
use std::cell::Cell;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

struct Level {
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    size: (u32, u32),
}

pub struct Backdrop {
    /// The monitor, pixel for pixel.
    pub tex: ID3D11Texture2D,
    pub size: (u32, u32),
    srv: ID3D11ShaderResourceView,
    /// Half, quarter and eighth size, each with a spare to blur through.
    levels: [[Level; 2]; 3],
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    raster: ID3D11RasterizerState,
    pub sampler: ID3D11SamplerState,
    /// Part of the soft copies that is up to date. None until the first capture.
    done: Cell<Option<Region>>,
}

/// Blur of each level, in its own texels.
const SIGMA: [f32; 3] = [0.9, 1.25, 2.3];
/// How far, in pixels, glass reads past its own edge.
const REACH: u32 = 96;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Region {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Region {
    fn new(size: (u32, u32), bounds: [u32; 4]) -> Self {
        let [left, top, right, bottom] = bounds;
        // Keep edge strips narrow. Elsewhere round outwards to reuse a blur during small layout changes.
        let span = |lo: u32, hi: u32, limit: u32| {
            let (lo, hi) = (lo.min(limit), hi.min(limit));
            if lo == 0 || hi == limit {
                (lo.saturating_sub(REACH), (hi + REACH).min(limit))
            } else {
                (lo.saturating_sub(128) / 128 * 128, (hi + 128).next_multiple_of(128).min(limit))
            }
        };
        let (left, right) = span(left, right, size.0);
        let (top, bottom) = span(top, bottom, size.1);
        Self { left, top, right, bottom }
    }
    fn contains(self, r: Self) -> bool {
        self.left <= r.left && self.top <= r.top && self.right >= r.right && self.bottom >= r.bottom
    }
}

// A linear sample at the weighted midpoint evaluates two adjacent Gaussian taps.
fn kernel(sigma: f32) -> [f32; 12] {
    let mut k = [0.0; 12];
    if sigma > 0.0 {
        let weight = |x: f32| (-x * x / (2.0 * sigma * sigma)).exp();
        let mut norm = 1.0;
        for j in 0..4 {
            let x = (2 * j + 1) as f32;
            let a = weight(x);
            let b = if j == 3 { 0.0 } else { weight(x + 1.0) };
            k[4 + j] = x + b / (a + b);
            k[8 + j] = a + b;
            norm += 2.0 * (a + b);
        }
        k[2] = 1.0 / norm;
        for tap in &mut k[8..] {
            *tap /= norm;
        }
    }
    k
}

fn texture(dev: &ID3D11Device, size: (u32, u32), format: DXGI_FORMAT) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    };
    let mut t = None;
    unsafe { dev.CreateTexture2D(&d, None, Some(&mut t))? };
    Ok(t.unwrap())
}

impl Level {
    fn new(dev: &ID3D11Device, size: (u32, u32)) -> Result<Level> {
        // Ten bits, as dark blurs show bands with eight.
        let t = texture(dev, size, DXGI_FORMAT_R10G10B10A2_UNORM)?;
        let (mut rtv, mut srv) = (None, None);
        unsafe {
            dev.CreateRenderTargetView(&t, None, Some(&mut rtv))?;
            dev.CreateShaderResourceView(&t, None, Some(&mut srv))?;
        }
        Ok(Level { rtv: rtv.unwrap(), srv: srv.unwrap(), size })
    }
}

impl Backdrop {
    pub fn new(dev: &ID3D11Device, size: (u32, u32)) -> Result<Backdrop> {
        let src = include_str!("blur.hlsl");
        static CODE: std::sync::OnceLock<(Vec<u8>, Vec<u8>)> = std::sync::OnceLock::new();
        if CODE.get().is_none() {
            let _ = CODE.set((compile(src, s!("vs"), s!("vs_4_0"))?, compile(src, s!("ps"), s!("ps_4_0"))?));
        }
        let (v, p) = CODE.get().expect("shader bytecode initialized");
        let tex = texture(dev, size, DXGI_FORMAT_B8G8R8A8_UNORM)?;
        let level = |k: u32| -> Result<[Level; 2]> {
            let q = (size.0.div_ceil(k), size.1.div_ceil(k));
            Ok([Level::new(dev, q)?, Level::new(dev, q)?])
        };
        let levels = [level(2)?, level(4)?, level(8)?];
        unsafe {
            let (mut srv, mut vs, mut ps, mut cb, mut raster, mut sampler) = (None, None, None, None, None, None);
            dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
            dev.CreateVertexShader(v, None, Some(&mut vs))?;
            dev.CreatePixelShader(p, None, Some(&mut ps))?;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC { ByteWidth: 48, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() },
                None,
                Some(&mut cb),
            )?;
            dev.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ScissorEnable: true.into(), ..Default::default() },
                Some(&mut raster),
            )?;
            dev.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            Ok(Backdrop {
                tex,
                size,
                srv: srv.unwrap(),
                levels,
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                cb: cb.unwrap(),
                raster: raster.unwrap(),
                sampler: sampler.unwrap(),
                done: Cell::new(None),
            })
        }
    }

    /// The picture changed.
    pub fn touch(&self) {
        self.done.set(Some(Region::default()));
    }

    pub fn ready(&self) -> bool {
        self.done.get().is_some()
    }

    /// Blur only the area that glass can sample, especially on ultrawide monitors.
    pub fn prepare(&self, ctx: &ID3D11DeviceContext, bounds: [u32; 4]) {
        let area = Region::new(self.size, bounds);
        if self.done.get().is_none_or(|done| done.contains(area)) {
            return;
        }
        self.done.set(Some(area));
        let texel = |s: (u32, u32)| (1.0 / s.0 as f32, 1.0 / s.1 as f32);
        unsafe {
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.RSSetState(&self.raster);
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            static KERNELS: std::sync::OnceLock<[[f32; 12]; 3]> = std::sync::OnceLock::new();
            let kernels = KERNELS.get_or_init(|| SIGMA.map(kernel));
            let pass = |src: &ID3D11ShaderResourceView, dst: &Level, step: (f32, f32), mut f: [f32; 12]| {
                let (w, h) = dst.size;
                f[0] = step.0;
                f[1] = step.1;
                let left = (area.left * w / self.size.0) as i32;
                let top = (area.top * h / self.size.1) as i32;
                let right = (area.right * w).div_ceil(self.size.0) as i32;
                let bottom = (area.bottom * h).div_ceil(self.size.1) as i32;
                ctx.PSSetShaderResources(0, Some(&[None]));
                ctx.OMSetRenderTargets(Some(&[Some(dst.rtv.clone())]), None);
                ctx.UpdateSubresource(&self.cb, 0, None, f.as_ptr() as _, 0, 0);
                ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
                ctx.RSSetScissorRects(Some(&[RECT { left, top, right, bottom }]));
                ctx.PSSetShaderResources(0, Some(&[Some(src.clone())]));
                ctx.Draw(3, 0);
            };
            let mut from = (&self.srv, texel(self.size));
            for (i, [a, b]) in self.levels.iter().enumerate() {
                pass(from.0, a, (from.1.0 * 0.5, from.1.1 * 0.5), [0.0; 12]);
                let t = texel(a.size);
                pass(&a.srv, b, (t.0, 0.0), kernels[i]);
                pass(&b.srv, a, (0.0, t.1), kernels[i]);
                from = (&a.srv, t);
            }
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
        }
    }

    /// Sharp, then softer and softer.
    pub fn views(&self) -> [Option<ID3D11ShaderResourceView>; 4] {
        let [a, b, c] = &self.levels;
        [Some(self.srv.clone()), Some(a[0].srv.clone()), Some(b[0].srv.clone()), Some(c[0].srv.clone())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ultrawide_blur_tracks_the_pills() {
        let monitor = (5120, 1440);
        let span = Region::new(monitor, [1650, 0, 3470, 80]);
        assert!(span.left <= 1650 - 128 && span.right >= 3470 + 128);
        assert!(span.right - span.left < monitor.0 / 2);
        assert!(span.contains(Region::new(monitor, [1655, 0, 3460, 80])));
        assert!(!span.contains(Region::new(monitor, [1650, 0, 3470, 335])));
        assert!(!span.contains(Region::new(monitor, [520, 0, 3220, 64])));
        assert_eq!(Region::new(monitor, [0, 0, 5120, 1440]), Region { left: 0, top: 0, right: 5120, bottom: 1440 });
    }
    #[test]
    fn bottom_and_side_blurs_stay_near_their_edges() {
        let monitor = (2560, 1440);
        let lower = Region::new(monitor, [800, 1360, 1760, 1440]);
        assert_eq!((lower.top, lower.bottom), (1360 - REACH, 1440));
        assert!(!lower.contains(Region::new(monitor, [800, 1300, 1760, 1440])));
        let left = Region::new(monitor, [0, 400, 80, 1040]);
        let right = Region::new(monitor, [2480, 400, 2630, 1040]);
        assert_eq!((left.left, left.right), (0, 80 + REACH));
        assert_eq!((right.left, right.right), (2480 - REACH, 2560));
        assert_eq!((left.top, left.bottom), (right.top, right.bottom));
        assert!(!left.contains(right));
    }
    #[test]
    fn paired_samples_preserve_gaussian_weights() {
        for sigma in SIGMA {
            let k = kernel(sigma);
            assert!((k[2] + 2.0 * k[8..].iter().sum::<f32>() - 1.0).abs() < 1e-6);
            for i in 1..=7 {
                let j = (i - 1) / 2;
                let v = k[8 + j] * (1.0 - (i as f32 - k[4 + j]).abs());
                assert!((v - k[2] * (-(i as f32).powi(2) / (2.0 * sigma * sigma)).exp()).abs() < 1e-6);
            }
        }
    }
}
