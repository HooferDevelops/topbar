//! What is on the screen behind the bar, sharp and in three blurred sizes, for glass to bend.
use super::shape::compile;
use anyhow::Result;
use std::cell::Cell;
use windows::Win32::Foundation::{HANDLE, RECT};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIResource;
use windows::core::{Interface, s};

struct Level {
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    size: (u32, u32),
}

pub struct Backdrop {
    /// The monitor, pixel for pixel.
    pub tex: ID3D11Texture2D,
    /// For other devices to write to it.
    pub shared: HANDLE,
    pub size: (u32, u32),
    srv: ID3D11ShaderResourceView,
    /// Half, quarter and eighth size, each with a spare to blur through.
    levels: [[Level; 2]; 3],
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    raster: ID3D11RasterizerState,
    pub sampler: ID3D11SamplerState,
    /// Rows of the soft copies that are up to date.
    done: Cell<u32>,
}

/// Blur of each level, in its own texels.
const SIGMA: [f32; 3] = [0.9, 1.25, 2.3];
/// How far, in pixels, glass reads past its own edge.
const REACH: u32 = 96;

fn texture(dev: &ID3D11Device, size: (u32, u32), format: DXGI_FORMAT, shared: bool) -> Result<ID3D11Texture2D> {
    let d = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: if shared { D3D11_RESOURCE_MISC_SHARED.0 as u32 } else { 0 },
        ..Default::default()
    };
    let mut t = None;
    unsafe { dev.CreateTexture2D(&d, None, Some(&mut t))? };
    Ok(t.unwrap())
}

impl Level {
    fn new(dev: &ID3D11Device, size: (u32, u32)) -> Result<Level> {
        // Ten bits, as dark blurs show bands with eight.
        let t = texture(dev, size, DXGI_FORMAT_R10G10B10A2_UNORM, false)?;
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
        let (v, p) = (compile(src, s!("vs"), s!("vs_4_0"))?, compile(src, s!("ps"), s!("ps_4_0"))?);
        let tex = texture(dev, size, DXGI_FORMAT_B8G8R8A8_UNORM, true)?;
        let level = |k: u32| -> Result<[Level; 2]> {
            let q = (size.0.div_ceil(k), size.1.div_ceil(k));
            Ok([Level::new(dev, q)?, Level::new(dev, q)?])
        };
        let levels = [level(2)?, level(4)?, level(8)?];
        unsafe {
            let (mut srv, mut vs, mut ps, mut cb, mut raster, mut sampler) = (None, None, None, None, None, None);
            dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
            dev.CreateVertexShader(&v, None, Some(&mut vs))?;
            dev.CreatePixelShader(&p, None, Some(&mut ps))?;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() },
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
                shared: tex.cast::<IDXGIResource>()?.GetSharedHandle()?,
                tex,
                size,
                srv: srv.unwrap(),
                levels,
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                cb: cb.unwrap(),
                raster: raster.unwrap(),
                sampler: sampler.unwrap(),
                done: Cell::new(0),
            })
        }
    }

    /// The picture changed.
    pub fn touch(&self) {
        self.done.set(0);
    }

    /// Brings the soft copies up to date for glass in the top `rows` pixels.
    pub fn prepare(&self, ctx: &ID3D11DeviceContext, rows: u32) {
        let rows = (rows + REACH).min(self.size.1);
        if rows <= self.done.get() {
            return;
        }
        self.done.set(rows);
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
            let pass = |src: &ID3D11ShaderResourceView, dst: &Level, step: (f32, f32), sigma: f32| {
                let (w, h) = dst.size;
                let f = [step.0, step.1, sigma, 0.0f32];
                let bottom = (rows * h).div_ceil(self.size.1) as i32;
                ctx.PSSetShaderResources(0, Some(&[None]));
                ctx.OMSetRenderTargets(Some(&[Some(dst.rtv.clone())]), None);
                ctx.UpdateSubresource(&self.cb, 0, None, f.as_ptr() as _, 0, 0);
                ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
                ctx.RSSetScissorRects(Some(&[RECT { left: 0, top: 0, right: w as i32, bottom }]));
                ctx.PSSetShaderResources(0, Some(&[Some(src.clone())]));
                ctx.Draw(3, 0);
            };
            let mut from = (&self.srv, texel(self.size));
            for (i, [a, b]) in self.levels.iter().enumerate() {
                pass(from.0, a, (from.1.0 * 0.5, from.1.1 * 0.5), 0.0);
                let t = texel(a.size);
                pass(&a.srv, b, (t.0, 0.0), SIGMA[i]);
                pass(&b.srv, a, (0.0, t.1), SIGMA[i]);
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
