//! SDF pass that draws every pill/panel background, with liquid merging, glow, shadow and glass.
use super::backdrop::Backdrop;
use crate::ui::{Color, Rect, lerp, rect};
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
    /// Surface origin on the captured monitor, including the slide, in pixels.
    pub origin: (f32, f32),
}

const HEADER: usize = 6;
const STRIDE: usize = 7;
type Constants = [[f32; 4]; HEADER + MAX_SHAPES * STRIDE];

fn surface_rect(r: Rect, scale: f32, origin: (f32, f32)) -> Rect {
    rect(r.x * scale - origin.0, r.y * scale - origin.1, r.w * scale, r.h * scale)
}

fn sample_bounds(bounds: Rect, origin: (f32, f32)) -> [u32; 4] {
    let r = bounds.offset(origin.0, origin.1);
    [r.x as u32, r.y as u32, r.right().ceil() as u32, r.bottom().ceil() as u32]
}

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
                &D3D11_BUFFER_DESC { ByteWidth: size_of::<Constants>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() },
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

    /// Shapes and fade widths are logical. `origin` is the crop in pixels before the slide.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        ctx: &ID3D11DeviceContext,
        rtv: &ID3D11RenderTargetView,
        size: (u32, u32),
        scale: f32,
        shapes: &[Shape],
        edge: (f32, f32),
        glass: Option<Glass>,
        origin: (f32, f32),
        vertical: bool,
    ) {
        let shapes = &shapes[..shapes.len().min(MAX_SHAPES)];
        if shapes.is_empty() {
            return;
        }
        let mut f: Constants = [[0.0; 4]; HEADER + MAX_SHAPES * STRIDE];
        let mut island = Rect::default();
        let mut others = Rect::default();
        let on = glass.as_ref().map_or(0.0, |g| g.on);
        for (i, s) in shapes.iter().enumerate() {
            let r = s.rect;
            let depth = r.w.min(r.h) * 0.5;
            let t = ((depth - 24.0) / 86.0).clamp(0.0, 1.0);
            let wide = lerp(26.0, lerp(18.0, 40.0, t * t * (3.0 - 2.0 * t)), on);
            let strength = lerp(s.shadow, (s.shadow * 0.7).max(0.11), on);
            // Beyond 1.6 widths, even the offset shadow rounds to transparent in BGRA8.
            let pad = (if strength > 0.0 { wide * 1.6 } else { 4.0 }).max(s.merge + 2.0);
            let r = surface_rect(r, scale, origin);
            let padded = r.inset(-pad * scale);
            if i == 0 {
                island = padded;
            } else {
                others = others.union(&padded);
            }
            let j = HEADER + i * STRIDE;
            f[j] = [r.x, r.y, r.w, r.h];
            f[j + 1] = [s.radius * scale, s.merge * scale, strength, s.opacity];
            f[j + 2] = [s.top.r, s.top.g, s.top.b, s.top.a];
            f[j + 3] = [s.bottom.r, s.bottom.g, s.bottom.b, s.bottom.a];
            f[j + 4] = [s.glow.r, s.glow.g, s.glow.b, s.glow.a];
            f[j + 5] = [s.glow_at.0, s.glow_at.1, s.glow_radius * scale, s.border];
            f[j + 6] = [wide * scale, pad * scale, depth * scale, 0.0];
        }
        let (w, h) = (size.0 as f32, size.1 as f32);
        let b = island.union(&others).intersect(&rect(0.0, 0.0, w, h));
        if b.is_empty() {
            return;
        }
        f[0] = [w, h, shapes.len() as f32, scale];
        f[1] = [b.x, b.y, b.right(), b.bottom()];
        f[2] = [edge.0 * scale, edge.1 * scale, vertical as u8 as f32, 0.0];
        f[4] = [0.0, 0.0, origin.0, origin.1];
        f[5] = [others.x, others.y, others.right(), others.bottom()];
        if let Some(g) = &glass {
            f[3] = [g.on, g.tint, g.origin.0, g.origin.1];
            f[4][0] = 1.0 / g.back.size.0 as f32;
            f[4][1] = 1.0 / g.back.size.1 as f32;
            g.back.prepare(ctx, sample_bounds(b, g.origin));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cropped_shapes_sample_their_visible_position_during_slides() {
        let shape = rect(800.0, 500.0, 40.0, 30.0);
        let surface = surface_rect(shape, 1.5, (1140.0, 720.0));
        assert_eq!(surface, rect(60.0, 30.0, 60.0, 45.0));
        assert_eq!(sample_bounds(surface, (1140.0, 720.0)), [1200, 750, 1260, 795]);
        assert_eq!(sample_bounds(surface, (1164.0, 720.0)), [1224, 750, 1284, 795]);
        assert_eq!(sample_bounds(surface, (1140.0, 735.0)), [1200, 765, 1260, 810]);
        assert_eq!(sample_bounds(surface, (-65.5, -35.5)), [0, 0, 55, 40]);
    }
}
