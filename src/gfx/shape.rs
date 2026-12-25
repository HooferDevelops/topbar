//! SDF pass that draws every pill/panel background, with liquid merging, glow, shadow and glass.
use super::backdrop::Backdrop;
use crate::ui::{Color, Rect};
use anyhow::{Result, anyhow};
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::core::{PCSTR, s};

pub const MAX_SHAPES: usize = 40;

#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
    /// Distance over which this shape melts into shape 0. 0 = never.
    pub merge: f32,
    pub shadow: f32,
    pub opacity: f32,
    pub top: Color,
    pub bottom: Color,
    /// Radial glow; alpha is strength.
    pub glow: Color,
    /// Glow centre as a fraction of the rect.
    pub glow_at: (f32, f32),
    pub glow_radius: f32,
    pub border: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            rect: Rect::default(),
            radius: 17.0,
            merge: 0.0,
            shadow: 0.0,
            opacity: 1.0,
            top: Color::default(),
            bottom: Color::default(),
            glow: Color::default(),
            glow_at: (0.5, 0.5),
            glow_radius: 1.0,
            border: 0.035,
        }
    }
}

pub struct ShapePass {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
}

/// Turns the backgrounds into glass over `back`.
pub struct Glass<'a> {
    pub back: &'a Backdrop,
    /// 0 solid .. 1 glass
    pub on: f32,
    /// How much of the theme's colour is in the glass, 0..1.
    pub tint: f32,
    /// How far, in pixels, everything is drawn below where it appears on the screen.
    pub lift: f32,
}

const CB_FLOATS: usize = 20 + MAX_SHAPES * 24;

pub(super) fn compile(src: &str, entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    unsafe {
        let (mut blob, mut err) = (None, None);
        let r = D3DCompile(src.as_ptr() as _, src.len(), None, None, None, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut blob, Some(&mut err));
        if let Err(e) = r {
            let msg = err.map(|b| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())).into_owned()).unwrap_or_default();
            return Err(anyhow!("shader: {e} {msg}"));
        }
        let b = blob.unwrap();
        Ok(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
    }
}

impl ShapePass {
    pub fn new(dev: &ID3D11Device) -> Result<Self> {
        unsafe {
            let src = include_str!("shape.hlsl");
            let v = compile(src, s!("vs"), s!("vs_4_0"))?;
            let p = compile(src, s!("ps"), s!("ps_4_0"))?;
            let (mut vs, mut ps, mut cb, mut blend, mut raster) = (None, None, None, None, None);
            dev.CreateVertexShader(&v, None, Some(&mut vs))?;
            dev.CreatePixelShader(&p, None, Some(&mut ps))?;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC { ByteWidth: (CB_FLOATS * 4) as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() },
                None,
                Some(&mut cb),
            )?;
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            dev.CreateBlendState(&bd, Some(&mut blend))?;
            dev.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() },
                Some(&mut raster),
            )?;
            Ok(ShapePass { vs: vs.unwrap(), ps: ps.unwrap(), cb: cb.unwrap(), blend: blend.unwrap(), raster: raster.unwrap() })
        }
    }

    /// `shapes` in logical units; `edge` = left/right fade widths, logical.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, ctx: &ID3D11DeviceContext, rtv: &ID3D11RenderTargetView, size: (u32, u32), scale: f32, shapes: &[Shape], edge: (f32, f32), glass: Option<Glass>) {
        let shapes = &shapes[..shapes.len().min(MAX_SHAPES)];
        if shapes.is_empty() {
            return;
        }
        let mut f = Vec::<f32>::with_capacity(CB_FLOATS);
        let mut b = Rect::default();
        for s in shapes {
            let pad = if s.shadow > 0.0 || glass.is_some() { 64.0 } else { 4.0 };
            b = b.union(&s.rect.inset(-pad));
        }
        let (w, h) = (size.0 as f32, size.1 as f32);
        f.extend([w, h, shapes.len() as f32, scale]);
        f.extend([(b.x * scale).max(0.0), (b.y * scale).max(0.0), (b.right() * scale).min(w), (b.bottom() * scale).min(h)]);
        f.extend([edge.0 * scale, edge.1 * scale, 0.0, 0.0]);
        f.extend(glass.as_ref().map_or([0.0; 4], |g| [g.on, g.tint, g.lift, 0.0]));
        f.extend(glass.as_ref().map_or([0.0; 4], |g| [1.0 / g.back.size.0 as f32, 1.0 / g.back.size.1 as f32, 0.0, 0.0]));
        for s in shapes {
            let r = s.rect;
            f.extend([r.x * scale, r.y * scale, r.w * scale, r.h * scale]);
            f.extend([s.radius * scale, s.merge * scale, s.shadow, s.opacity]);
            f.extend([s.top.r, s.top.g, s.top.b, s.top.a]);
            f.extend([s.bottom.r, s.bottom.g, s.bottom.b, s.bottom.a]);
            f.extend([s.glow.r, s.glow.g, s.glow.b, s.glow.a]);
            f.extend([s.glow_at.0, s.glow_at.1, s.glow_radius * scale, s.border]);
        }
        f.resize(CB_FLOATS, 0.0);
        if let Some(g) = &glass {
            g.back.prepare(ctx, (b.bottom() * scale).clamp(0.0, h) as u32);
        }
        unsafe {
            ctx.UpdateSubresource(&self.cb, 0, None, f.as_ptr() as _, 0, 0);
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
            ctx.RSSetState(&self.raster);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w, Height: h, MaxDepth: 1.0, ..Default::default() }]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            if let Some(g) = &glass {
                ctx.PSSetShaderResources(0, Some(&g.back.views()));
                ctx.PSSetSamplers(0, Some(&[Some(g.back.sampler.clone())]));
            }
            ctx.Draw(4, 0);
            ctx.PSSetShaderResources(0, Some(&[None, None, None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
    }
}
