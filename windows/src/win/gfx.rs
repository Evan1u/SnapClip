//! Thin drawing layer over Direct2D and DirectWrite.

use crate::core::editor::{Annotation, Color, Font, Kind, MosaicMode, Shape};
use crate::core::geom::*;
use crate::core::image::Image;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows_numerics::{Matrix3x2, Vector2};

/// Rounds off a freehand line: curves from the middle of one segment to the
/// middle of the next, cut into short straight pieces.
fn smooth(pts: &[P]) -> Vec<P> {
    let mid = |a: P, b: P| p((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let mut out = vec![pts[0]];
    for w in pts.windows(3) {
        let (a, c, b) = (mid(w[0], w[1]), w[1], mid(w[1], w[2]));
        let n = ((a.dist(c) + c.dist(b)) / 3.0).clamp(1.0, 24.0) as usize;
        out.push(a);
        out.extend((1..n).map(|i| {
            let t = i as f32 / n as f32;
            a.lerp(c, t).lerp(c.lerp(b, t), t)
        }));
    }
    if let [.., a, b] = pts {
        out.extend([mid(*a, *b), *b]);
    }
    out
}

/// Rectangle with elliptical corners of the given radii.
type Oval = (R, f32, f32);

pub const WHITE: u32 = 0xFFFFFF;
pub const ACCENT: u32 = 0xE96548;

pub fn rgba(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a,
    }
}

fn rf(b: R) -> D2D_RECT_F {
    D2D_RECT_F { left: b.x, top: b.y, right: b.right(), bottom: b.bottom() }
}

fn v(q: P) -> Vector2 {
    Vector2 { X: q.x, Y: q.y }
}

pub fn scale_offset(s: f32, x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: x, M32: y }
}

/// Process-wide device-independent resources.
pub struct Gfx {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    round: ID2D1StrokeStyle,
    dash: ID2D1StrokeStyle,
    icons: RefCell<HashMap<&'static str, ID2D1PathGeometry>>,
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub struct Type {
    pub size: f32,
    pub bold: bool,
    pub font: Font,
    pub align: Align,
    pub wrap: bool,
}

pub const fn ty(size: f32) -> Type {
    Type { size, bold: false, font: Font::System, align: Align::Left, wrap: false }
}

impl Type {
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    pub const fn center(mut self) -> Self {
        self.align = Align::Center;
        self
    }
    pub const fn right(mut self) -> Self {
        self.align = Align::Right;
        self
    }
    pub const fn font(mut self, f: Font) -> Self {
        self.font = f;
        self
    }
    pub const fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }
}

fn family(f: Font) -> PCWSTR {
    match f {
        Font::System => w!("Microsoft YaHei UI"),
        Font::Serif => w!("SimSun"),
        Font::Rounded => w!("YouYuan"),
        Font::Mono => w!("Consolas"),
    }
}

/// Line height of annotation text relative to its font size.
const LINE: f32 = 1.35;

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let style = |cap, join, dashes: Option<&[f32]>| {
                d2d.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: cap,
                        endCap: cap,
                        dashCap: D2D1_CAP_STYLE_FLAT,
                        lineJoin: join,
                        miterLimit: 2.0,
                        dashStyle: if dashes.is_some() { D2D1_DASH_STYLE_CUSTOM } else { D2D1_DASH_STYLE_SOLID },
                        dashOffset: 0.0,
                    },
                    dashes,
                )
            };
            Ok(Gfx {
                round: style(D2D1_CAP_STYLE_ROUND, D2D1_LINE_JOIN_ROUND, None)?,
                dash: style(D2D1_CAP_STYLE_FLAT, D2D1_LINE_JOIN_MITER, Some(&[4.0, 2.7]))?,
                d2d,
                dw,
                icons: RefCell::default(),
            })
        }
    }

    /// Small, rarely painted windows use the software rasterizer so that the
    /// idle tray process never has to load the GPU driver.
    pub fn window_target(&self, hwnd: HWND, w: u32, h: u32, dpi: f32, gpu: bool) -> Result<ID2D1HwndRenderTarget> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: if gpu { D2D1_RENDER_TARGET_TYPE_DEFAULT } else { D2D1_RENDER_TARGET_TYPE_SOFTWARE },
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        let win = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width: w.max(1), height: h.max(1) },
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        unsafe { self.d2d.CreateHwndRenderTarget(&props, &win) }
    }

    fn layout(&self, text: &str, t: Type, w: f32, h: f32) -> Result<IDWriteTextLayout> {
        unsafe {
            let weight = if t.bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
            let f = self.dw.CreateTextFormat(
                family(t.font),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                t.size,
                w!("zh-cn"),
            )?;
            f.SetTextAlignment(match t.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            f.SetWordWrapping(if t.wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            let utf16: Vec<u16> = text.encode_utf16().collect();
            self.dw.CreateTextLayout(&utf16, &f, w, h)
        }
    }

    pub fn text_width(&self, text: &str, t: Type) -> f32 {
        self.measure(text, t, 1e5).0
    }

    pub fn measure(&self, text: &str, t: Type, max_w: f32) -> (f32, f32) {
        let mut m = DWRITE_TEXT_METRICS::default();
        if let Ok(l) = self.layout(text, t, max_w, 1e5) {
            let _ = unsafe { l.GetMetrics(&mut m) };
        }
        (m.widthIncludingTrailingWhitespace, m.height)
    }

    /// Annotation text uses a fixed line height so that editing, preview and
    /// export agree whatever fallback fonts are involved.
    fn note(&self, text: &str, font: Font, size: f32) -> Result<IDWriteTextLayout> {
        let l = self.layout(text, ty(size).font(font), 1e5, 1e5)?;
        unsafe { l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * LINE, size * 1.05)? };
        Ok(l)
    }

    pub fn note_line_height(size: f32) -> f32 {
        size * LINE
    }

    pub fn measure_note(&self, text: &str, font: Font, size: f32) -> (f32, f32) {
        let w = text
            .split('\n')
            .map(|l| self.text_width(l, ty(size).font(font)))
            .fold(0.0, f32::max);
        (w.ceil().max(1.0), (text.split('\n').count() as f32 * size * LINE).ceil())
    }

    fn polyline(&self, pts: &[P], closed: bool) -> Result<ID2D1PathGeometry> {
        unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let s = g.Open()?;
            s.BeginFigure(v(pts[0]), if closed { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            for q in &pts[1..] {
                s.AddLine(v(*q));
            }
            s.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            s.Close()?;
            Ok(g)
        }
    }

    /// Rounded rectangles in one path. Where two of them overlap is outside.
    fn ovals(&self, shapes: &[Oval]) -> Result<ID2D1PathGeometry> {
        // Distance of the control points from the corner, for a quarter circle.
        const C: f32 = 1.0 - 0.552_285;
        unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let s = g.Open()?;
            for &(b, rx, ry) in shapes {
                let (x0, y0, x1, y1) = (b.x, b.y, b.right(), b.bottom());
                let turn = |a: P, c: P, e: P| {
                    let near = |q: P| v(p(c.x + (q.x - c.x) * C, c.y + (q.y - c.y) * C));
                    s.AddLine(v(a));
                    s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: near(a), point2: near(e), point3: v(e) });
                };
                s.BeginFigure(v(p(x0 + rx, y0)), D2D1_FIGURE_BEGIN_FILLED);
                turn(p(x1 - rx, y0), p(x1, y0), p(x1, y0 + ry));
                turn(p(x1, y1 - ry), p(x1, y1), p(x1 - rx, y1));
                turn(p(x0 + rx, y1), p(x0, y1), p(x0, y1 - ry));
                turn(p(x0, y0 + ry), p(x0, y0), p(x0 + rx, y0));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            s.Close()?;
            Ok(g)
        }
    }

    /// Everything in `all` that lies in none of the holes.
    fn around(&self, all: R, holes: &[Oval]) -> Result<ID2D1PathGeometry> {
        let outer = (all, 0.0, 0.0);
        let apart = |(i, a): (usize, &Oval)| holes[..i].iter().all(|b| a.0.intersect(b.0).is_none());
        if holes.iter().enumerate().all(apart) {
            return self.ovals(&[&[outer], holes].concat());
        }
        let mut rest = self.ovals(&[outer])?;
        for hole in holes {
            let hole = self.ovals(&[*hole])?;
            unsafe {
                let next = self.d2d.CreatePathGeometry()?;
                let sink = next.Open()?;
                rest.CombineWithGeometry(&hole, D2D1_COMBINE_MODE_EXCLUDE, None, 0.1, &sink)?;
                sink.Close()?;
                rest = next;
            }
        }
        Ok(rest)
    }

    /// Exactly the area an axis-aligned square of half size `h` passes over,
    /// so a stroke covers what the square cursor showed, in any direction.
    fn square_sweep(&self, pts: &[P], h: f32) -> Result<ID2D1PathGeometry> {
        unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let s = g.Open()?;
            s.SetFillMode(D2D1_FILL_MODE_WINDING);
            for i in 0..pts.len().max(2) - 1 {
                let (mut a, mut b) = (pts[i], pts[(i + 1).min(pts.len() - 1)]);
                if a.x > b.x || a.x == b.x && a.y > b.y {
                    std::mem::swap(&mut a, &mut b);
                }
                let sq = |c: P| r(c.x - h, c.y - h, 2.0 * h, 2.0 * h).corners();
                let ([a0, a1, a2, a3], [b0, b1, b2, b3]) = (sq(a), sq(b));
                // Convex hull of both squares, always clockwise.
                let hull = if a.y <= b.y { [a0, a1, b1, b2, b3, a3] } else { [a0, b0, b1, b2, a2, a3] };
                s.BeginFigure(v(hull[0]), D2D1_FIGURE_BEGIN_FILLED);
                hull[1..].iter().for_each(|q| s.AddLine(v(*q)));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            s.Close()?;
            Ok(g)
        }
    }

    /// Icons are drawn on a 24 unit grid. Commands: M x y, L x y,
    /// C x1 y1 x2 y2 x y, Z.
    fn icon(&self, path: &'static str) -> Result<ID2D1PathGeometry> {
        if let Some(g) = self.icons.borrow().get(path) {
            return Ok(g.clone());
        }
        let g = unsafe {
            let g = self.d2d.CreatePathGeometry()?;
            let s = g.Open()?;
            let mut open = false;
            let mut it = path.split_whitespace();
            while let Some(cmd) = it.next() {
                let mut n = || it.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                match cmd {
                    "M" => {
                        if open {
                            s.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        s.BeginFigure(Vector2 { X: n(), Y: n() }, D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    "L" => s.AddLine(Vector2 { X: n(), Y: n() }),
                    "C" => s.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: Vector2 { X: n(), Y: n() },
                        point2: Vector2 { X: n(), Y: n() },
                        point3: Vector2 { X: n(), Y: n() },
                    }),
                    _ => {
                        s.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
            if open {
                s.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            s.Close()?;
            g
        };
        self.icons.borrow_mut().insert(path, g.clone());
        Ok(g)
    }

    /// Composites annotations onto the cropped source at full resolution.
    pub fn export(&self, src: &Image, crop: R, notes: &[Annotation]) -> Result<Image> {
        if notes.is_empty() {
            return Ok(src.crop(crop.x as u32, crop.y as u32, crop.w as u32, crop.h as u32));
        }
        if crop.h <= TILE as f32 {
            return self.export_band(src, crop, notes);
        }
        // Render targets are limited in size, long screenshots are not.
        let mut px = Vec::with_capacity((crop.w * crop.h) as usize * 4);
        let mut y = 0.0;
        while y < crop.h {
            let band = r(crop.x, crop.y + y, crop.w, (crop.h - y).min(TILE as f32));
            px.extend_from_slice(&self.export_band(src, band, notes)?.bgra);
            y += band.h;
        }
        Ok(Image::from_vec(crop.w as u32, crop.h as u32, px))
    }

    fn export_band(&self, src: &Image, crop: R, notes: &[Annotation]) -> Result<Image> {
        let out = src.crop(crop.x as u32, crop.y as u32, crop.w as u32, crop.h as u32);
        self.render(out.w, out.h, |p| {
            // Same size, so this is an exact copy.
            let all = r(0.0, 0.0, crop.w, crop.h);
            p.bitmap(&upload(p.rt, &out, true)?, all, Some(all));
            p.transform(scale_offset(1.0, -crop.x, -crop.y));
            p.annotations(notes.iter(), src, &mut Pixelated::default());
            Ok(())
        })
    }

    /// Draws into a transparent image with premultiplied alpha.
    pub fn render(&self, w: u32, h: u32, draw: impl FnOnce(&Painter) -> Result<()>) -> Result<Image> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let rt = self.d2d.CreateWicBitmapRenderTarget(
                &bmp,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )?;
            rt.BeginDraw();
            rt.Clear(None);
            draw(&Painter::new(self, &rt)?)?;
            rt.EndDraw(None, None)?;
            let mut px = vec![0u8; w as usize * h as usize * 4];
            bmp.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(Image::from_vec(w, h, px))
        }
    }
}

pub fn upload(rt: &ID2D1RenderTarget, img: &Image, opaque: bool) -> Result<ID2D1Bitmap> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: if opaque { D2D1_ALPHA_MODE_IGNORE } else { D2D1_ALPHA_MODE_PREMULTIPLIED },
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe {
        rt.CreateBitmap(
            D2D_SIZE_U { width: img.w, height: img.h },
            Some(img.bgra.as_ptr() as *const _),
            img.stride() as u32,
            &props,
        )
    }
}

/// Rows per bitmap. Direct2D refuses bitmaps taller than 8192 or 16384 pixels.
const TILE: u32 = 4096;

/// An image of any height on the render target.
pub struct Tiles(Vec<(R, ID2D1Bitmap)>);

impl Tiles {
    pub fn new(rt: &ID2D1RenderTarget, img: &Image) -> Result<Tiles> {
        if img.h <= TILE {
            let b = r(0.0, 0.0, img.w as f32, img.h as f32);
            return Ok(Tiles(vec![(b, upload(rt, img, true)?)]));
        }
        (0..img.h)
            .step_by(TILE as usize)
            .map(|y| {
                let h = TILE.min(img.h - y);
                Ok((r(0.0, y as f32, img.w as f32, h as f32), upload(rt, &img.crop(0, y, img.w, h), true)?))
            })
            .collect::<Result<_>>()
            .map(Tiles)
    }
}

/// Pixelated copies of the source, one brush per block size.
#[derive(Default)]
pub struct Pixelated(HashMap<u32, ID2D1BitmapBrush>);

pub struct Painter<'a> {
    pub g: &'a Gfx,
    rt: &'a ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
}

impl<'a> Painter<'a> {
    pub fn new(g: &'a Gfx, rt: &'a ID2D1RenderTarget) -> Result<Self> {
        unsafe {
            // ClearType fringes would end up in exported images.
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&rgba(0, 1.0), None)?;
            Ok(Painter { g, rt, brush })
        }
    }

    fn ink(&self, rgb: u32, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&rgba(rgb, a)) };
        &self.brush
    }

    pub fn transform(&self, m: Matrix3x2) {
        unsafe { self.rt.SetTransform(&m) };
    }

    pub fn clear(&self, rgb: u32) {
        unsafe { self.rt.Clear(Some(&rgba(rgb, 1.0))) };
    }

    pub fn clip(&self, b: R, f: impl FnOnce()) {
        unsafe { self.rt.PushAxisAlignedClip(&rf(b), D2D1_ANTIALIAS_MODE_ALIASED) };
        f();
        unsafe { self.rt.PopAxisAlignedClip() };
    }

    pub fn rect(&self, b: R, rgb: u32, a: f32) {
        unsafe { self.rt.FillRectangle(&rf(b), self.ink(rgb, a)) };
    }

    pub fn frame(&self, b: R, rgb: u32, a: f32, width: f32) {
        unsafe { self.rt.DrawRectangle(&rf(b), self.ink(rgb, a), width, None) };
    }

    pub fn dashed(&self, b: R, rgb: u32, a: f32, width: f32) {
        unsafe { self.rt.DrawRectangle(&rf(b), self.ink(rgb, a), width, &self.g.dash) };
    }

    pub fn round(&self, b: R, radius: f32, rgb: u32, a: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rf(b), radiusX: radius, radiusY: radius };
        unsafe { self.rt.FillRoundedRectangle(&rr, self.ink(rgb, a)) };
    }

    pub fn round_frame(&self, b: R, radius: f32, rgb: u32, a: f32, width: f32) {
        let rr = D2D1_ROUNDED_RECT { rect: rf(b.inset(width / 2.0)), radiusX: radius, radiusY: radius };
        unsafe { self.rt.DrawRoundedRectangle(&rr, self.ink(rgb, a), width, None) };
    }

    pub fn shadow(&self, b: R, radius: f32, strength: f32) {
        for i in (1..=4).rev() {
            let d = i as f32 * 1.5;
            self.round(b.inset(-d).offset(0.0, 1.5), radius + d, 0, strength / 4.0);
        }
    }

    pub fn disc(&self, c: P, radius: f32, rgb: u32, a: f32) {
        let e = D2D1_ELLIPSE { point: v(c), radiusX: radius, radiusY: radius };
        unsafe { self.rt.FillEllipse(&e, self.ink(rgb, a)) };
    }

    pub fn ring(&self, c: P, radius: f32, rgb: u32, a: f32, width: f32) {
        let e = D2D1_ELLIPSE { point: v(c), radiusX: radius, radiusY: radius };
        unsafe { self.rt.DrawEllipse(&e, self.ink(rgb, a), width, None) };
    }

    pub fn line(&self, a: P, b: P, rgb: u32, alpha: f32, width: f32) {
        unsafe { self.rt.DrawLine(v(a), v(b), self.ink(rgb, alpha), width, None) };
    }

    pub fn polygon(&self, pts: &[P], rgb: u32, fill: f32, stroke: f32) {
        if let Ok(g) = self.g.polyline(pts, true) {
            unsafe {
                self.rt.FillGeometry(&g, self.ink(rgb, fill), None);
                self.rt.DrawGeometry(&g, self.ink(rgb, 1.0), stroke, &self.g.round);
            }
        }
    }

    pub fn bitmap(&self, bmp: &ID2D1Bitmap, to: R, from: Option<R>) {
        let (to, from) = (rf(to), from.map(rf));
        let same = from.is_some_and(|f| f.right - f.left == to.right - to.left);
        let mode = if same { D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_BITMAP_INTERPOLATION_MODE_LINEAR };
        unsafe {
            self.rt.DrawBitmap(bmp, Some(&to), 1.0, mode, from.as_ref().map(|f| f as *const _));
        }
    }

    /// Draws part of a tiled image. `from` must lie inside it.
    pub fn tiles(&self, t: &Tiles, to: R, from: R) {
        let (kx, ky) = (to.w / from.w, to.h / from.h);
        // Soft edges would show up as seams between tiles.
        let old = unsafe { self.rt.GetAntialiasMode() };
        if t.0.len() > 1 {
            unsafe { self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED) };
        }
        for (b, bmp) in &t.0 {
            if let Some(c) = b.intersect(from) {
                let dst = r(to.x + (c.x - from.x) * kx, to.y + (c.y - from.y) * ky, c.w * kx, c.h * ky);
                self.bitmap(bmp, dst, Some(c.offset(-b.x, -b.y)));
            }
        }
        unsafe { self.rt.SetAntialiasMode(old) };
    }

    pub fn image(&self, img: &Image, to: R, from: Option<R>, opaque: bool) {
        if let Ok(b) = upload(self.rt, img, opaque) {
            self.bitmap(&b, to, from);
        }
    }

    /// Draws text vertically centred in the box (or from the top when wrapping).
    pub fn text(&self, s: &str, b: R, t: Type, rgb: u32, a: f32) {
        let Ok(l) = self.g.layout(s, t, b.w.max(1.0), b.h.max(1.0)) else { return };
        unsafe {
            let _ = l.SetParagraphAlignment(if t.wrap {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            });
            if !t.wrap {
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                if let Ok(sign) = self.g.dw.CreateEllipsisTrimmingSign(&l) {
                    let _ = l.SetTrimming(&trim, &sign);
                }
            }
            self.rt.DrawTextLayout(v(p(b.x, b.y)), &l, self.ink(rgb, a), D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }

    pub fn icon(&self, path: &'static str, b: R, rgb: u32, a: f32, width: f32) {
        let Ok(g) = self.g.icon(path) else { return };
        unsafe {
            let mut old = Matrix3x2::identity();
            self.rt.GetTransform(&mut old);
            self.rt.SetTransform(&(scale_offset(b.w / 24.0, b.x, b.y) * old));
            self.rt.DrawGeometry(&g, self.ink(rgb, a), width * 24.0 / b.w, &self.g.round);
            self.rt.SetTransform(&old);
        }
    }

    pub fn icon_filled(&self, path: &'static str, b: R, rgb: u32, a: f32) {
        self.icon(path, b, rgb, a, 1.0);
        let Ok(g) = self.g.icon(path) else { return };
        unsafe {
            let mut old = Matrix3x2::identity();
            self.rt.GetTransform(&mut old);
            self.rt.SetTransform(&(scale_offset(b.w / 24.0, b.x, b.y) * old));
            self.rt.FillGeometry(&g, self.ink(rgb, a), None);
            self.rt.SetTransform(&old);
        }
    }

    // MARK: annotations (source pixel coordinates)

    /// From the bottom: redactions, the veil around highlights, and the rest,
    /// which therefore stays bright. As in the macOS version.
    pub fn annotations<'n>(&self, notes: impl Iterator<Item = &'n Annotation> + Clone, src: &Image, pix: &mut Pixelated) {
        let mosaic = |a: &&Annotation| matches!(a.kind, Kind::Mosaic { .. });
        for a in notes.clone().filter(mosaic) {
            self.annotation(a, src, pix);
        }
        self.veil(notes.clone(), r(0.0, 0.0, src.w as f32, src.h as f32));
        for a in notes.filter(|a| !mosaic(a)) {
            self.annotation(a, src, pix);
        }
    }

    /// Darkens the picture except for the union of all highlights.
    fn veil<'n>(&self, notes: impl Iterator<Item = &'n Annotation>, all: R) {
        let mut holes: Vec<Oval> = Vec::new();
        let mut veil = None;
        for a in notes {
            let Kind::Spot { area, shape, dim } = a.kind else { continue };
            let (rx, ry) = match shape {
                Shape::Rect => (0.0, 0.0),
                Shape::Rounded => {
                    let radius = a.width.min(area.w.min(area.h) / 4.0);
                    (radius, radius)
                }
                Shape::Ellipse => (area.w / 2.0, area.h / 2.0),
            };
            holes.push((area, rx, ry));
            veil = Some(dim);
        }
        let Some(dim) = veil else { return };
        if let Ok(g) = self.g.around(all, &holes) {
            unsafe { self.rt.FillGeometry(&g, self.ink(0, dim), None) };
        }
    }

    pub fn annotation(&self, a: &Annotation, src: &Image, pix: &mut Pixelated) {
        let w = a.width;
        match &a.kind {
            Kind::Rect(b) => self.frame(*b, a.color.0, 1.0, w),
            Kind::Ellipse(b) => unsafe {
                let e = D2D1_ELLIPSE { point: v(b.center()), radiusX: b.w / 2.0, radiusY: b.h / 2.0 };
                self.rt.DrawEllipse(&e, self.ink(a.color.0, 1.0), w, None);
            },
            Kind::Line(s, e) => unsafe {
                self.rt.DrawLine(v(*s), v(*e), self.ink(a.color.0, 1.0), w, &self.g.round);
            },
            Kind::Arrow(s, e) => self.arrow(*s, *e, a.color, w),
            Kind::Pen(points) => match points.as_slice() {
                [one] => self.disc(*one, w / 2.0, a.color.0, 1.0),
                many => {
                    if let Ok(g) = self.g.polyline(&smooth(many), false) {
                        unsafe { self.rt.DrawGeometry(&g, self.ink(a.color.0, 1.0), w, &self.g.round) };
                    }
                }
            },
            Kind::Step { number, at, radius, tip } => {
                if let Some(t) = tip {
                    // From the rim, which the disc then covers.
                    let f = (radius - w / 2.0) / at.dist(*t).max(*radius);
                    self.arrow(p(at.x + (t.x - at.x) * f, at.y + (t.y - at.y) * f), *t, a.color, w);
                }
                self.disc(*at, *radius, a.color.0, 1.0);
                self.number(*number, *at, *radius, if a.color.is_dark() { 0xFFFFFF } else { 0x262625 });
            }
            // Part of the veil.
            Kind::Spot { .. } => {}
            Kind::Text { text, frame, font, size, angle } => {
                self.note(text, *frame, *font, *size, *angle, a.color)
            }
            Kind::Mosaic { points, mode } => {
                let brush: ID2D1Brush = match mode {
                    MosaicMode::Blackout => self.ink(0, 1.0).clone().into(),
                    MosaicMode::Pixelate => match self.pixel_brush(src, (w / 2.0).round().max(2.0) as u32, pix) {
                        Ok(b) => b.into(),
                        // Never leave content visible because a bitmap failed.
                        Err(_) => self.ink(0, 1.0).clone().into(),
                    },
                };
                self.stroke_brush(points, w, *mode, &brush);
            }
        }
    }

    /// Centres the ink rather than the line, which has room for accents.
    fn number(&self, n: u32, at: P, radius: f32, rgb: u32) {
        if n == 0 {
            return;
        }
        let size = radius * [1.2, 1.05, 0.8][n.ilog10().min(2) as usize];
        let Ok(l) = self.g.layout(&n.to_string(), ty(size).bold().center(), 4.0 * radius, 4.0 * radius) else { return };
        unsafe {
            let o = l.GetOverhangMetrics().unwrap_or_default();
            let corner = p(
                at.x - 2.0 * radius - (o.right - o.left) / 2.0,
                at.y - 2.0 * radius - (o.bottom - o.top) / 2.0,
            );
            self.rt.DrawTextLayout(v(corner), &l, self.ink(rgb, 1.0), D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }

    fn stroke_brush(&self, pts: &[P], w: f32, mode: MosaicMode, brush: &ID2D1Brush) {
        unsafe {
            if mode == MosaicMode::Blackout {
                if let Ok(g) = self.g.square_sweep(pts, w / 2.0) {
                    self.rt.FillGeometry(&g, brush, None);
                }
            } else if pts.iter().all(|q| *q == pts[0]) {
                let e = D2D1_ELLIPSE { point: v(pts[0]), radiusX: w / 2.0, radiusY: w / 2.0 };
                self.rt.FillEllipse(&e, brush);
            } else if let Ok(g) = self.g.polyline(pts, false) {
                self.rt.DrawGeometry(&g, brush, w, &self.g.round);
            }
        }
    }

    fn pixel_brush(&self, src: &Image, block: u32, pix: &mut Pixelated) -> Result<ID2D1BitmapBrush> {
        if let Some(b) = pix.0.get(&block) {
            return Ok(b.clone());
        }
        let bmp = upload(self.rt, &src.blocks(block), true)?;
        let look = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        let place = D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: scale_offset(block as f32, 0.0, 0.0) };
        let b = unsafe { self.rt.CreateBitmapBrush(&bmp, Some(&look), Some(&place))? };
        pix.0.insert(block, b.clone());
        Ok(b)
    }

    fn arrow(&self, s: P, e: P, color: Color, w: f32) {
        let len = s.dist(e);
        if len <= 0.0 {
            return;
        }
        let (ux, uy) = ((e.x - s.x) / len, (e.y - s.y) / len);
        // Short arrows keep a visible shaft.
        let head = (w * 7.0).max(20.0).min(len * 0.6);
        let half = (w * 1.1).max(head * 0.22).min(head * 0.6);
        let base = p(e.x - ux * head, e.y - uy * head);
        self.line(s, base.offset(ux, uy), color.0, 1.0, w);
        let tri = [e, base.offset(-uy * half, ux * half), base.offset(uy * half, -ux * half)];
        if let Ok(g) = self.g.polyline(&tri, true) {
            unsafe { self.rt.FillGeometry(&g, self.ink(color.0, 1.0), None) };
        }
    }

    pub fn note(&self, text: &str, frame: R, font: Font, size: f32, angle: f32, color: Color) {
        let Ok(l) = self.g.note(text, font, size) else { return };
        unsafe {
            let mut old = Matrix3x2::identity();
            self.rt.GetTransform(&mut old);
            if angle != 0.0 {
                let c = frame.center();
                let (sin, cos) = angle.to_radians().sin_cos();
                let m = Matrix3x2 {
                    M11: cos,
                    M12: sin,
                    M21: -sin,
                    M22: cos,
                    M31: c.x - c.x * cos + c.y * sin,
                    M32: c.y - c.x * sin - c.y * cos,
                };
                self.rt.SetTransform(&(m * old));
            }
            self.rt.DrawTextLayout(v(p(frame.x, frame.y)), &l, self.ink(color.0, 1.0), D2D1_DRAW_TEXT_OPTIONS_NONE);
            self.rt.SetTransform(&old);
        }
    }
}
