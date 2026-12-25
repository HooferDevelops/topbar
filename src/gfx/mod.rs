//! Direct2D/DirectWrite canvas. All coordinates are logical units; `scale` maps to pixels.
pub mod backdrop;
pub mod icons;
pub mod image;
pub mod shape;
mod svg;
pub mod target;
pub mod text;

pub use image::Image;
pub use shape::Shape;
pub use text::{Font, T};

use crate::ui::{Color, Rect};
use anyhow::Result;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;
use windows_numerics::{Matrix3x2, Vector2};

pub(crate) fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn cf(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}
fn rf(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}
fn rrf(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    let q = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
    D2D1_ROUNDED_RECT { rect: rf(r), radiusX: q, radiusY: q }
}

/// Group effects for `Ui::layer`.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub opacity: f32,
    /// Gaussian blur sigma, logical units.
    pub blur: f32,
    pub clip: Option<(Rect, f32)>,
    /// Soft fade at the left/right edges of a rect: (rect, left width, right width).
    pub fade_x: Option<(Rect, f32, f32)>,
    /// Soft fade at the top/bottom edges of a rect.
    pub fade_y: Option<(Rect, f32, f32)>,
    /// (scale, origin x, origin y)
    pub scale: (f32, f32, f32),
    pub offset: (f32, f32),
}

impl Default for Layer {
    fn default() -> Self {
        Layer { opacity: 1.0, blur: 0.0, clip: None, fade_x: None, fade_y: None, scale: (1.0, 0.0, 0.0), offset: (0.0, 0.0) }
    }
}

struct LayerRec {
    pushed: usize,
    list: Option<(ID2D1DeviceContext, ID2D1CommandList)>,
    blur: f32,
}

struct Cached<V> {
    v: V,
    used: u64,
}

pub struct Gfx {
    pub d3d: ID3D11Device,
    pub imm: ID3D11DeviceContext,
    pub dxgi: IDXGIDevice1,
    pub factory: ID2D1Factory1,
    pub d2d: ID2D1Device,
    pub dw: IDWriteFactory2,
    /// Active contexts; the last one receives drawing.
    dcs: Vec<ID2D1DeviceContext>,
    pool: Vec<ID2D1DeviceContext>,
    xf: Vec<Matrix3x2>,
    layers: Vec<LayerRec>,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle1,
    pub shapes: shape::ShapePass,
    /// What glass is laid over. Glass is only possible with one.
    pub backdrop: Option<backdrop::Backdrop>,
    pub(crate) text: text::TextCache,
    images: HashMap<u64, Cached<ID2D1Bitmap1>>,
    gradients: std::cell::RefCell<HashMap<Vec<u32>, Cached<ID2D1GradientStopCollection>>>,
    /// Scaled images by image, scale and position within a pixel; `None` until they stay put.
    sprites: HashMap<(u64, [u32; 3]), Cached<Option<ID2D1Bitmap1>>>,
    paths: HashMap<(usize, usize, bool), ID2D1PathGeometry1>,
    pub scale: f32,
    frame: u64,
}

fn mul(a: &Matrix3x2, b: &Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}
fn mat(sx: f32, sy: f32, dx: f32, dy: f32) -> Matrix3x2 {
    Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: dx, M32: dy }
}

impl Gfx {
    pub fn new(font: &str) -> Result<Gfx> {
        unsafe {
            let (mut dev, mut imm) = (None, None);
            for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                let r = D3D11CreateDevice(
                    None,
                    driver,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]),
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    Some(&mut imm),
                );
                if r.is_ok() {
                    break;
                }
            }
            let d3d: ID3D11Device = dev.ok_or_else(|| anyhow::anyhow!("no D3D11 device"))?;
            // Desktop duplication can use the immediate context internally on the capture thread.
            let imm = imm.ok_or_else(|| anyhow::anyhow!("no immediate context"))?;
            let _ = imm.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice1 = d3d.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = factory.CreateDevice(&dxgi)?;
            d2d.SetMaximumTextureMemory(16 * 1024 * 1024);
            let dc = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let brush = dc.CreateSolidColorBrush(&cf(Color::rgb(1.0, 1.0, 1.0)), None)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    ..Default::default()
                },
                None,
            )?;
            let dw: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Gfx {
                shapes: shape::ShapePass::new(&d3d)?,
                backdrop: None,
                text: text::TextCache::new(&dw, font)?,
                imm,
                d3d,
                dxgi,
                factory,
                d2d,
                dw,
                dcs: vec![dc],
                pool: vec![],
                xf: vec![mat(1.0, 1.0, 0.0, 0.0)],
                layers: vec![],
                brush,
                round,
                images: HashMap::new(),
                gradients: Default::default(),
                sprites: HashMap::new(),
                paths: HashMap::new(),
                scale: 1.0,
                frame: 0,
            })
        }
    }

    /// Switches the text font; a name that is not installed selects the default.
    pub fn set_font(&mut self, family: &str) {
        if let Ok(t) = text::TextCache::new(&self.dw, family) {
            self.text = t;
        }
    }

    pub fn dc(&self) -> &ID2D1DeviceContext {
        self.dcs.last().unwrap()
    }

    fn setup_dc(&self, dc: &ID2D1DeviceContext) {
        unsafe {
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetTransform(self.xf.last().unwrap());
        }
    }

    /// Starts D2D drawing onto a bitmap target.
    pub fn begin(&mut self, target: &ID2D1Bitmap1, scale: f32) {
        self.frame += 1;
        self.scale = scale;
        self.xf = vec![mat(scale, scale, 0.0, 0.0)];
        let dc = self.dc().clone();
        unsafe {
            dc.SetTarget(target);
            dc.BeginDraw();
        }
        self.setup_dc(&dc);
    }

    pub fn end(&mut self) -> Result<()> {
        debug_assert!(self.layers.is_empty(), "unbalanced layers");
        let r = unsafe {
            let r = self.dc().EndDraw(None, None);
            self.dc().SetTarget(None);
            r
        };
        let f = self.frame;
        if f % 240 == 0 {
            self.images.retain(|_, c| c.used + 240 > f);
            self.gradients.borrow_mut().retain(|_, c| c.used + 240 > f);
            self.sprites.retain(|_, c| c.used + 240 > f);
            self.text.trim();
        }
        Ok(r?)
    }

    /// Drop panel caches and driver scratch resources while the window is hidden.
    pub fn suspend(&mut self) {
        self.pool.clear();
        self.images.retain(|_, c| c.used == self.frame);
        self.sprites.retain(|_, c| c.used == self.frame);
        self.gradients.borrow_mut().retain(|_, c| c.used == self.frame);
        self.text.trim();
        unsafe {
            self.d2d.ClearResources(0);
            if let Ok(device) = self.dxgi.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }

    // ---- transforms & layers ----

    fn push_xf(&mut self, m: Matrix3x2) {
        let n = mul(&m, self.xf.last().unwrap());
        self.xf.push(n);
        unsafe { self.dc().SetTransform(&n) };
    }
    fn pop_xf(&mut self) {
        self.xf.pop();
        unsafe { self.dc().SetTransform(self.xf.last().unwrap()) };
    }

    fn push_d2d_layer(&mut self, opacity: f32, clip: Option<(Rect, f32)>, brush: Option<ID2D1Brush>) {
        unsafe {
            let geo: Option<ID2D1Geometry> = clip.filter(|c| c.1 > 0.0).and_then(|(r, q)| self.factory.CreateRoundedRectangleGeometry(&rrf(r, q)).ok()).and_then(|g| g.cast().ok());
            let inf = D2D_RECT_F { left: -1e6, top: -1e6, right: 1e6, bottom: 1e6 };
            let mut p = D2D1_LAYER_PARAMETERS1 {
                contentBounds: clip.map(|c| rf(c.0)).unwrap_or(inf),
                geometricMask: ManuallyDrop::new(geo),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: mat(1.0, 1.0, 0.0, 0.0),
                opacity,
                opacityBrush: ManuallyDrop::new(brush),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc().PushLayer(&p, None);
            ManuallyDrop::drop(&mut p.geometricMask);
            ManuallyDrop::drop(&mut p.opacityBrush);
        }
    }

    pub fn begin_layer(&mut self, l: Layer) {
        let mut pushed = 0;
        if let Some((r, a, b)) = l.fade_x {
            let br = self.fade_brush(r, a, b, true);
            self.push_d2d_layer(1.0, None, br);
            pushed += 1;
        }
        if let Some((r, a, b)) = l.fade_y {
            let br = self.fade_brush(r, a, b, false);
            self.push_d2d_layer(1.0, None, br);
            pushed += 1;
        }
        if l.clip.is_some() || l.opacity < 0.999 {
            self.push_d2d_layer(l.opacity.clamp(0.0, 1.0), l.clip, None);
            pushed += 1;
        }
        let mut list = None;
        if l.blur > 0.05 {
            unsafe {
                let dc = self.pool.pop().or_else(|| self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).ok());
                if let Some(dc) = dc
                    && let Ok(cl) = dc.CreateCommandList()
                {
                    dc.SetTarget(&cl);
                    dc.BeginDraw();
                    self.setup_dc(&dc);
                    self.dcs.push(dc.clone());
                    list = Some((dc, cl));
                }
            }
        }
        let (s, ox, oy) = l.scale;
        self.push_xf(mat(s, s, ox * (1.0 - s) + l.offset.0, oy * (1.0 - s) + l.offset.1));
        self.layers.push(LayerRec { pushed, list, blur: l.blur });
    }

    pub fn end_layer(&mut self) {
        let Some(rec) = self.layers.pop() else { return };
        self.pop_xf();
        if let Some((dc, cl)) = rec.list {
            self.dcs.pop();
            unsafe {
                let _ = dc.EndDraw(None, None);
                dc.SetTarget(None);
                let _ = cl.Close();
                self.pool.push(dc);
                let out = self.dc();
                if let Ok(fx) = out.CreateEffect(&CLSID_D2D1GaussianBlur) {
                    fx.SetInput(0, &cl, true);
                    let sigma = rec.blur * self.scale;
                    let _ = fx.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &sigma.to_ne_bytes());
                    if let Ok(img) = fx.GetOutput() {
                        out.SetTransform(&mat(1.0, 1.0, 0.0, 0.0));
                        out.DrawImage(&img, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                        out.SetTransform(self.xf.last().unwrap());
                    }
                }
            }
        }
        for _ in 0..rec.pushed {
            unsafe { self.dc().PopLayer() };
        }
    }

    fn fade_brush(&self, r: Rect, a: f32, b: f32, horizontal: bool) -> Option<ID2D1Brush> {
        let len = if horizontal { r.w } else { r.h }.max(1.0);
        let (w0, w1) = (white_a(0.0), white_a(1.0));
        let stops = [(0.0, if a > 0.0 { w0 } else { w1 }), ((a / len).min(1.0), w1), ((1.0 - b / len).max(0.0), w1), (1.0, if b > 0.0 { w0 } else { w1 })];
        let (p0, p1) = if horizontal { ((r.x, 0.0), (r.right(), 0.0)) } else { ((0.0, r.y), (0.0, r.bottom())) };
        self.gradient(p0, p1, &stops)
    }

    /// Each collection is a texture of its own, so they are kept from frame to frame.
    fn stops(&self, stops: &[(f32, Color)]) -> Option<ID2D1GradientStopCollection> {
        let key: Vec<u32> = stops.iter().flat_map(|(p, c)| [*p, c.r, c.g, c.b, c.a].map(f32::to_bits)).collect();
        if let Some(c) = self.gradients.borrow_mut().get_mut(&key) {
            c.used = self.frame;
            return Some(c.v.clone());
        }
        let s: Vec<_> = stops.iter().map(|(p, c)| D2D1_GRADIENT_STOP { position: *p, color: cf(*c) }).collect();
        let rt: ID2D1RenderTarget = self.dc().cast().ok()?;
        let v = unsafe { rt.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok() }?;
        self.gradients.borrow_mut().insert(key, Cached { v: v.clone(), used: self.frame });
        Some(v)
    }

    fn gradient(&self, a: (f32, f32), b: (f32, f32), stops: &[(f32, Color)]) -> Option<ID2D1Brush> {
        let sc = self.stops(stops)?;
        unsafe { self.dc().CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v2(a.0, a.1), endPoint: v2(b.0, b.1) }, None, &sc).ok()?.cast().ok() }
    }

    fn solid(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&cf(c)) };
        &self.brush
    }

    // ---- primitives ----

    pub fn fill(&self, r: Rect, radius: f32, c: Color) {
        if r.is_empty() || c.a <= 0.0 {
            return;
        }
        unsafe {
            if radius <= 0.0 {
                self.dc().FillRectangle(&rf(r), self.solid(c));
            } else {
                self.dc().FillRoundedRectangle(&rrf(r, radius), self.solid(c));
            }
        }
    }
    pub fn stroke(&self, r: Rect, radius: f32, width: f32, c: Color) {
        unsafe { self.dc().DrawRoundedRectangle(&rrf(r.inset(width * 0.5), radius - width * 0.5), self.solid(c), width, None) };
    }
    pub fn fill_gradient(&self, r: Rect, radius: f32, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) {
        if let Some(b) = self.gradient(from, to, stops) {
            unsafe { self.dc().FillRoundedRectangle(&rrf(r, radius), &b) };
        }
    }
    /// Radial glow filling `r`, clipped to its rounded rect.
    pub fn fill_radial(&self, r: Rect, radius: f32, centre: (f32, f32), glow_r: f32, inner: Color, outer: Color) {
        unsafe {
            let Some(sc) = self.stops(&[(0.0, inner), (1.0, outer)]) else { return };
            if let Ok(b) = self.dc().CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: v2(centre.0, centre.1), gradientOriginOffset: v2(0.0, 0.0), radiusX: glow_r, radiusY: glow_r },
                None,
                &sc,
            ) {
                self.dc().FillRoundedRectangle(&rrf(r, radius), &b);
            }
        }
    }
    pub fn circle(&self, cx: f32, cy: f32, r: f32, c: Color) {
        unsafe { self.dc().FillEllipse(&D2D1_ELLIPSE { point: v2(cx, cy), radiusX: r, radiusY: r }, self.solid(c)) };
    }
    pub fn circle_stroke(&self, cx: f32, cy: f32, r: f32, width: f32, c: Color) {
        unsafe { self.dc().DrawEllipse(&D2D1_ELLIPSE { point: v2(cx, cy), radiusX: r, radiusY: r }, self.solid(c), width, None) };
    }
    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
        unsafe { self.dc().DrawLine(v2(a.0, a.1), v2(b.0, b.1), self.solid(c), width, &self.round) };
    }
    /// Clockwise arc from 12 o'clock covering `frac` of the circle, round caps.
    pub fn arc(&self, cx: f32, cy: f32, r: f32, width: f32, frac: f32, c: Color) {
        self.arc_from(cx, cy, r, width, 0.0, frac, c);
    }
    /// `start` and `frac` are fractions of a turn, clockwise from 12 o'clock.
    pub fn arc_from(&self, cx: f32, cy: f32, r: f32, width: f32, start: f32, frac: f32, c: Color) {
        self.arc_segment(cx, cy, r, width, start, frac, c, true);
    }
    /// Flat ends allow narrow gaps between adjacent segments, even on thick rings.
    pub fn arc_segment(&self, cx: f32, cy: f32, r: f32, width: f32, start: f32, frac: f32, c: Color, rounded: bool) {
        let frac = frac.clamp(0.0, 1.0);
        if frac <= 0.001 {
            return;
        }
        if frac >= 0.999 {
            return self.circle_stroke(cx, cy, r, width, c);
        }
        let pt = |t: f32| {
            let a = t * std::f32::consts::TAU;
            v2(cx + a.sin() * r, cy - a.cos() * r)
        };
        unsafe {
            let Ok(g) = self.factory.CreatePathGeometry() else { return };
            let Ok(s) = g.Open() else { return };
            s.BeginFigure(pt(start), D2D1_FIGURE_BEGIN_HOLLOW);
            s.AddArc(&D2D1_ARC_SEGMENT {
                point: pt(start + frac),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if frac > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            s.EndFigure(D2D1_FIGURE_END_OPEN);
            if s.Close().is_ok() {
                self.dc().DrawGeometry(&g, self.solid(c), width, rounded.then_some(&*self.round));
            }
        }
    }
    /// Track plus arc.
    pub fn ring(&self, cx: f32, cy: f32, r: f32, width: f32, frac: f32, c: Color, track: Color) {
        self.circle_stroke(cx, cy, r, width, track);
        self.arc(cx, cy, r, width, frac, c);
    }
    /// Smooth polyline.
    pub fn polyline(&self, pts: &[(f32, f32)], width: f32, c: Color) {
        self.curve(pts, None, |g| unsafe { self.dc().DrawGeometry(g, self.solid(c), width, &self.round) });
    }
    /// Area under a smooth polyline down to `base_y`, fading out downwards.
    pub fn area(&self, pts: &[(f32, f32)], base_y: f32, c: Color) {
        let top = pts.iter().fold(base_y, |a, p| a.min(p.1));
        let Some(b) = self.gradient((0.0, top), (0.0, base_y), &[(0.0, c), (1.0, c.alpha(0.0))]) else { return };
        self.curve(pts, Some(base_y), |g| unsafe { self.dc().FillGeometry(g, &b, None) });
    }
    fn curve(&self, pts: &[(f32, f32)], base: Option<f32>, f: impl FnOnce(&ID2D1PathGeometry1)) {
        if pts.len() < 2 {
            return;
        }
        unsafe {
            let Ok(g) = self.factory.CreatePathGeometry() else { return };
            let Ok(s) = g.Open() else { return };
            let begin = if base.is_some() { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
            s.BeginFigure(v2(pts[0].0, pts[0].1), begin);
            for w in pts.windows(2) {
                let mx = (w[0].0 + w[1].0) * 0.5;
                s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v2(mx, w[0].1), point2: v2(mx, w[1].1), point3: v2(w[1].0, w[1].1) });
            }
            if let Some(y) = base {
                s.AddLine(v2(pts[pts.len() - 1].0, y));
                s.AddLine(v2(pts[0].0, y));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            } else {
                s.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            if s.Close().is_ok() {
                f(&g);
            }
        }
    }

    fn path(&mut self, d: &'static str, filled: bool) -> Option<ID2D1PathGeometry1> {
        let key = (d.as_ptr() as usize, d.len(), filled);
        if let Some(g) = self.paths.get(&key) {
            return Some(g.clone());
        }
        let g = svg::parse(&self.factory, d, filled).ok()?;
        self.paths.insert(key, g.clone());
        Some(g)
    }
    /// Fills SVG path data drawn in a `vb`×`vb` view box, fitted to `r`.
    pub fn svg(&mut self, d: &'static str, vb: f32, r: Rect, c: Color) {
        let Some(g) = self.path(d, true) else { return };
        let k = r.w.min(r.h) / vb;
        self.push_xf(mat(k, k, r.cx() - vb * k * 0.5, r.cy() - vb * k * 0.5));
        unsafe { self.dc().FillGeometry(&g, self.solid(c), None) };
        self.pop_xf();
    }
    /// Strokes SVG path data; `width` is in view-box units.
    pub fn svg_stroke(&mut self, d: &'static str, vb: f32, r: Rect, width: f32, c: Color) {
        let Some(g) = self.path(d, false) else { return };
        let k = r.w.min(r.h) / vb;
        self.push_xf(mat(k, k, r.cx() - vb * k * 0.5, r.cy() - vb * k * 0.5));
        unsafe { self.dc().DrawGeometry(&g, self.solid(c), width, &self.round) };
        self.pop_xf();
    }

    fn bitmap(&mut self, img: &Image) -> Option<ID2D1Bitmap1> {
        let f = self.frame;
        if let Some(c) = self.images.get_mut(&img.id) {
            c.used = f;
            return Some(c.v.clone());
        }
        let mut px = Vec::with_capacity(img.px.len());
        for p in img.px.chunks_exact(4) {
            let a = p[3] as u32;
            let m = |c: u8| ((c as u32 * a + 127) / 255) as u8;
            px.extend([m(p[2]), m(p[1]), m(p[0]), p[3]]);
        }
        let bmp = unsafe {
            self.dc()
                .CreateBitmap(
                    D2D_SIZE_U { width: img.w, height: img.h },
                    Some(px.as_ptr() as _),
                    img.w * 4,
                    &D2D1_BITMAP_PROPERTIES1 {
                        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                        dpiX: 96.0,
                        dpiY: 96.0,
                        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                        ..Default::default()
                    },
                )
                .ok()?
        };
        self.images.insert(img.id, Cached { v: bmp.clone(), used: f });
        Some(bmp)
    }

    fn bitmap_brush(dc: &ID2D1DeviceContext, b: &ID2D1Bitmap1, mode: D2D1_INTERPOLATION_MODE, opacity: f32, transform: Matrix3x2) -> Option<ID2D1BitmapBrush1> {
        let p = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: mode };
        unsafe { dc.CreateBitmapBrush(b, Some(&p), Some(&D2D1_BRUSH_PROPERTIES { opacity, transform })).ok() }
    }

    /// Good scaling takes several passes on the graphics card. An image that stays where it is gets
    /// scaled once; the copy is then drawn pixel for pixel. Returns it with its top left pixel.
    fn sprite(&mut self, img: &Image, b: &ID2D1Bitmap1, k: f32, x: f32, y: f32) -> Option<(ID2D1Bitmap1, f32, f32)> {
        let (w, h) = ((img.w as f32 * k).ceil() as u32 + 3, (img.h as f32 * k).ceil() as u32 + 3);
        if w.max(h) > 420 {
            return None;
        }
        let (x0, y0) = (x.floor() - 1.0, y.floor() - 1.0);
        let f = self.frame;
        let e = self.sprites.entry((img.id, [k, x - x0, y - y0].map(f32::to_bits))).or_insert(Cached { v: None, used: 0 });
        let still = e.used + 1 >= f;
        e.used = f;
        if e.v.is_none() && still {
            let p = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                ..Default::default()
            };
            unsafe {
                let dc = self.pool.pop().or_else(|| self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).ok())?;
                let out = dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &p).ok()?;
                let br = Self::bitmap_brush(&dc, b, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, 1.0, mat(k, k, x - x0, y - y0))?;
                dc.SetTarget(&out);
                dc.BeginDraw();
                dc.SetDpi(96.0, 96.0);
                dc.SetTransform(&mat(1.0, 1.0, 0.0, 0.0));
                dc.Clear(None);
                dc.FillRectangle(&rf(crate::ui::rect(0.0, 0.0, w as f32, h as f32)), &br);
                let ok = dc.EndDraw(None, None).is_ok();
                dc.SetTarget(None);
                self.pool.push(dc);
                e.v = ok.then_some(out);
            }
        }
        e.v.clone().map(|v| (v, x0, y0))
    }

    fn image_at(&mut self, img: &Image, r: Rect, radius: f32, opacity: f32, k: f32) {
        let Some(b) = self.bitmap(img) else { return };
        let (w, h) = (img.w as f32 * k, img.h as f32 * k);
        let (x, y) = (r.cx() - w * 0.5, r.cy() - h * 0.5);
        let m = *self.xf.last().unwrap();
        let br = match self.sprite(img, &b, k * m.M11, x * m.M11 + m.M31, y * m.M22 + m.M32) {
            Some((b, x0, y0)) => {
                let back = mat(1.0 / m.M11, 1.0 / m.M22, (x0 - m.M31) / m.M11, (y0 - m.M32) / m.M22);
                Self::bitmap_brush(self.dc(), &b, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, opacity, back)
            }
            None => Self::bitmap_brush(self.dc(), &b, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, opacity, mat(k, k, x, y)),
        };
        if let Some(br) = br {
            unsafe { self.dc().FillRoundedRectangle(&rrf(r, radius), &br) };
        }
    }
    /// Cover-fit image with rounded corners.
    pub fn image(&mut self, img: &Image, r: Rect, radius: f32, opacity: f32) {
        self.image_at(img, r, radius, opacity, (r.w / img.w as f32).max(r.h / img.h as f32));
    }
    /// Contain-fit image, no cropping. Use for icons.
    pub fn image_fit(&mut self, img: &Image, r: Rect, opacity: f32) {
        let k = (r.w / img.w as f32).min(r.h / img.h as f32);
        let q = r.center(img.w as f32 * k, img.h as f32 * k);
        self.image_at(img, q, 0.0, opacity, k);
    }

    // ---- text ----

    /// Size of text laid out within `max_w`.
    pub fn measure(&mut self, s: &str, t: T, max_w: f32) -> (f32, f32) {
        match self.text.layout(&self.dw, s, &t, max_w) {
            Some(l) => (l.w, l.h),
            None => (0.0, 0.0),
        }
    }
    pub fn text_w(&mut self, s: &str, t: T) -> f32 {
        self.measure(s, t, f32::MAX).0.ceil()
    }
    /// Draws text aligned in `r`; ellipsised unless `t` wraps. Returns the drawn width.
    pub fn text(&mut self, r: Rect, s: &str, t: T) -> f32 {
        if s.is_empty() || t.color.a <= 0.0 {
            return 0.0;
        }
        let Some(l) = self.text.layout(&self.dw, s, &t, r.w) else { return 0.0 };
        let (layout, w, h) = (l.layout.clone(), l.w, l.h);
        let x = r.x + (r.w - w) * t.align.factor() - l.dx;
        let lift = if t.font == Font::Text && t.valign == text::Align::Mid { t.size * self.text.lift } else { 0.0 };
        let y = r.y + (r.h - h) * t.valign.factor() - lift;
        let opt = if t.wrap || t.clip { D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP } else { D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT };
        unsafe { self.dc().DrawTextLayout(v2(x, y), &layout, self.solid(t.color), opt) };
        w
    }
    /// Segoe Fluent glyph (see `icons`) centred in `r`, `size` = em size.
    pub fn icon(&mut self, r: Rect, glyph: &str, size: f32, c: Color) {
        self.text(r, glyph, T::new(size).font(Font::Icon).color(c).center());
    }
}

fn white_a(a: f32) -> Color {
    crate::ui::white(a)
}
