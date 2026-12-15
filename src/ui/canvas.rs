//! A small drawing layer over Direct2D and DirectWrite. All coordinates are in device-independent pixels.

use std::cell::RefCell;

use windows::core::{Interface, Result, BOOL, HSTRING};
use windows::Win32::Foundation::{POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows_numerics::{Matrix3x2, Vector2};

/// Straight (not premultiplied) 0xAARRGGBB.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Color(pub u32);

impl Color {
    pub fn with_alpha(self, alpha: f32) -> Color {
        let a = ((self.0 >> 24) as f32 * alpha).round() as u32;
        Color((self.0 & 0x00FF_FFFF) | (a << 24))
    }

    fn to_d2d(self, alpha: f32) -> D2D1_COLOR_F {
        let part = |shift: u32| ((self.0 >> shift) & 0xFF) as f32 / 255.0;
        D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: part(24) * alpha }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn inset(self, by: f32) -> Rect {
        Rect::new(self.x + by, self.y + by, self.w - 2.0 * by, self.h - 2.0 * by)
    }

    pub fn center(self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

/// One step of a path, in absolute coordinates.
#[derive(Clone, Copy)]
pub enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    /// Clockwise arc of a circle: radius, is it more than half a turn, end point.
    Arc(f32, bool, f32, f32),
    Close,
}

#[derive(Clone, Copy)]
pub enum Shape<'a> {
    Ellipse { x: f32, y: f32, rx: f32, ry: f32 },
    Rounded { rect: Rect, rx: f32, ry: f32 },
    Path(&'a [Step]),
}

impl Shape<'_> {
    pub fn circle(x: f32, y: f32, r: f32) -> Self {
        Shape::Ellipse { x, y, rx: r, ry: r }
    }

    pub fn rounded(rect: Rect, r: f32) -> Self {
        Shape::Rounded { rect, rx: r, ry: r }
    }
}

pub type Stop = (f32, Color);

/// Gradient positions are fractions of the rectangle `area`.
#[derive(Clone, Copy)]
pub enum Paint<'a> {
    Solid(Color),
    Linear { area: Rect, from: (f32, f32), to: (f32, f32), stops: &'a [Stop] },
    Radial { area: Rect, center: (f32, f32), origin: (f32, f32), radius: f32, stops: &'a [Stop] },
}

impl From<Color> for Paint<'_> {
    fn from(color: Color) -> Self {
        Paint::Solid(color)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
}

#[derive(Clone, Copy)]
pub struct Text {
    pub size: f32,
    pub semibold: bool,
    pub color: Color,
    pub align: Align,
    /// Wrap onto more lines of this height. Without it the text stays on one line and is cut with an ellipsis.
    pub wrap: Option<f32>,
}

/// Device-independent factories. One per thread.
pub struct Graphics {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    font: HSTRING,
    round_ends: ID2D1StrokeStyle,
}

impl Graphics {
    pub fn new() -> Result<Graphics> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let round_ends = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Graphics { font: ui_font(&dwrite)?, d2d, dwrite, round_ends })
        }
    }

    fn text_layout(&self, text: &str, style: &Text, width: f32) -> Result<IDWriteTextLayout> {
        let weight = if style.semibold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
        let chars: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                &self.font,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                windows::core::w!(""),
            )?;
            format.SetTextAlignment(match style.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            })?;
            match style.wrap {
                Some(line) => format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.8)?,
                None => {
                    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
                    let trimming =
                        DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                    format.SetTrimming(&trimming, &ellipsis)?;
                }
            }
            self.dwrite.CreateTextLayout(&chars, &format, width, 1000.0)
        }
    }
}

/// Segoe UI Variable is the closest thing to Apple's font in Windows 11. Windows 10 has only Segoe UI.
fn ui_font(dwrite: &IDWriteFactory) -> Result<HSTRING> {
    let preferred = HSTRING::from("Segoe UI Variable Display");
    let mut fonts = None;
    let (mut index, mut exists) = (0, BOOL(0));
    unsafe {
        dwrite.GetSystemFontCollection(&mut fonts, false)?;
        if let Some(fonts) = fonts {
            fonts.FindFamilyName(&preferred, &mut index, &mut exists)?;
        }
    }
    Ok(if exists.as_bool() { preferred } else { HSTRING::from("Segoe UI") })
}

/// A bitmap in memory that Direct2D draws into and GDI can hand to a window.
pub struct Surface {
    pub dc: HDC,
    bitmap: HBITMAP,
    bits: *const u8,
    width: i32,
    height: i32,
    target: ID2D1DCRenderTarget,
}

impl Surface {
    pub fn new(graphics: &Graphics) -> Result<Surface> {
        // Software rendering: the card is small, and a GPU device would cost tens of megabytes of memory.
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            ..Default::default()
        };
        unsafe {
            let target = graphics.d2d.CreateDCRenderTarget(&properties)?;
            // ClearType needs an opaque background.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dc = CreateCompatibleDC(None);
            Ok(Surface { dc, bitmap: HBITMAP::default(), bits: std::ptr::null(), width: 0, height: 0, target })
        }
    }

    pub fn size(&self) -> SIZE {
        SIZE { cx: self.width, cy: self.height }
    }

    /// Clears the surface to transparent and draws on it. `width` and `height` are in physical pixels.
    pub fn draw(
        &mut self,
        graphics: &Graphics,
        width: i32,
        height: i32,
        scale: f32,
        paint: impl FnOnce(&mut Canvas),
    ) -> Result<()> {
        self.resize(width, height)?;
        unsafe {
            self.target.BindDC(self.dc, &RECT { left: 0, top: 0, right: width, bottom: height })?;
            self.target.SetDpi(96.0 * scale, 96.0 * scale);
            self.target.BeginDraw();
            self.target.SetTransform(&Matrix3x2::identity());
            self.target.Clear(None);
            let target: ID2D1RenderTarget = self.target.cast()?;
            paint(&mut Canvas { graphics, target: Some(&target), transform: Matrix3x2::identity(), alpha: 1.0, scale });
            self.target.EndDraw(None, None)
        }
    }

    fn resize(&mut self, width: i32, height: i32) -> Result<()> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(self.dc, bitmap.into());
            let _ = DeleteObject(self.bitmap.into());
            (self.bitmap, self.bits) = (bitmap, bits.cast());
        }
        (self.width, self.height) = (width, height);
        Ok(())
    }

    /// Premultiplied BGRA rows from the top.
    pub fn pixels(&self) -> &[u8] {
        if self.bits.is_null() {
            return &[];
        }
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize)
        }
    }

    pub fn bitmap(&self) -> HBITMAP {
        self.bitmap
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

/// Draws, or only measures: without a target nothing is painted, but text still reports its size.
pub struct Canvas<'a> {
    graphics: &'a Graphics,
    target: Option<&'a ID2D1RenderTarget>,
    transform: Matrix3x2,
    alpha: f32,
    scale: f32,
}

impl<'a> Canvas<'a> {
    pub fn measuring(graphics: &'a Graphics, scale: f32) -> Self {
        Canvas { graphics, target: None, transform: Matrix3x2::identity(), alpha: 1.0, scale }
    }

    /// Rounds to a whole physical pixel, so lines and text stay sharp.
    pub fn snap(&self, value: f32) -> f32 {
        (value * self.scale).round() / self.scale
    }

    /// Runs `paint` with an extra transform and opacity.
    pub fn with(&mut self, transform: Matrix3x2, alpha: f32, paint: impl FnOnce(&mut Canvas)) {
        let mut inner = Canvas {
            graphics: self.graphics,
            target: self.target,
            transform: transform * self.transform,
            alpha: self.alpha * alpha,
            scale: self.scale,
        };
        inner.apply_transform();
        paint(&mut inner);
        self.apply_transform();
    }

    fn apply_transform(&self) {
        if let Some(target) = self.target {
            unsafe { target.SetTransform(&self.transform) };
        }
    }

    pub fn fill<'p>(&mut self, shape: Shape, paint: impl Into<Paint<'p>>) {
        let Some(target) = self.target else { return };
        let Some(brush) = self.brush(target, paint.into()) else { return };
        unsafe {
            match shape {
                Shape::Ellipse { x, y, rx, ry } => target.FillEllipse(&ellipse(x, y, rx, ry), &brush),
                Shape::Rounded { rect, rx, ry } => target.FillRoundedRectangle(&rounded(rect, rx, ry), &brush),
                Shape::Path(steps) => {
                    if let Ok(path) = self.path(steps) {
                        target.FillGeometry(&path, &brush, None);
                    }
                }
            }
        }
    }

    pub fn stroke<'p>(&mut self, shape: Shape, paint: impl Into<Paint<'p>>, width: f32) {
        let Some(target) = self.target else { return };
        let Some(brush) = self.brush(target, paint.into()) else { return };
        let ends = &self.graphics.round_ends;
        unsafe {
            match shape {
                Shape::Ellipse { x, y, rx, ry } => target.DrawEllipse(&ellipse(x, y, rx, ry), &brush, width, None),
                Shape::Rounded { rect, rx, ry } => {
                    target.DrawRoundedRectangle(&rounded(rect, rx, ry), &brush, width, None)
                }
                Shape::Path(steps) => {
                    if let Ok(path) = self.path(steps) {
                        target.DrawGeometry(&path, &brush, width, ends);
                    }
                }
            }
        }
    }

    /// Writes text with its top left corner at `x`, `y` in a box `width` wide. Returns the size of the text.
    pub fn text(&mut self, text: &str, x: f32, y: f32, width: f32, style: Text) -> (f32, f32) {
        let Ok(layout) = self.graphics.text_layout(text, &style, width) else { return (0.0, 0.0) };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = layout.GetMetrics(&mut metrics);
            if let Some(target) = self.target {
                if let Some(brush) = self.brush(target, style.color.into()) {
                    target.DrawTextLayout(Vector2::new(x, y), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
            }
        }
        (metrics.width, self.snap(metrics.height))
    }

    pub fn measure(&self, text: &str, style: Text) -> (f32, f32) {
        self.ruler().text(text, 0.0, 0.0, f32::from(u16::MAX), Text { align: Align::Left, ..style })
    }

    /// A copy that only measures.
    pub fn ruler(&self) -> Canvas<'a> {
        Canvas::measuring(self.graphics, self.scale)
    }

    /// Stretches premultiplied BGRA pixels over `rect`. The bitmap is created once and kept in `cache`.
    pub fn image(&mut self, cache: &RefCell<Option<ID2D1Bitmap>>, pixels: &[u8], width: u32, rect: Rect, alpha: f32) {
        let Some(target) = self.target else { return };
        let mut cache = cache.borrow_mut();
        if cache.is_none() {
            let size = D2D_SIZE_U { width, height: pixels.len() as u32 / 4 / width };
            let format =
                D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let properties = D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96.0, dpiY: 96.0 };
            *cache = unsafe { target.CreateBitmap(size, Some(pixels.as_ptr().cast()), width * 4, &properties) }.ok();
        }
        if let Some(bitmap) = cache.as_ref() {
            let mode = D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
            unsafe { target.DrawBitmap(bitmap, Some(&rect.to_d2d()), self.alpha * alpha, mode, None) };
        }
    }

    fn brush(&self, target: &ID2D1RenderTarget, paint: Paint) -> Option<ID2D1Brush> {
        let gradient = |stops: &[Stop]| {
            let stops: Vec<_> = stops
                .iter()
                .map(|(position, color)| D2D1_GRADIENT_STOP { position: *position, color: color.to_d2d(self.alpha) })
                .collect();
            unsafe { target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }.ok()
        };
        let point = |area: Rect, (x, y): (f32, f32)| Vector2::new(area.x + area.w * x, area.y + area.h * y);
        unsafe {
            match paint {
                Paint::Solid(color) => target.CreateSolidColorBrush(&color.to_d2d(self.alpha), None).ok()?.cast().ok(),
                Paint::Linear { area, from, to, stops } => {
                    let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: point(area, from),
                        endPoint: point(area, to),
                    };
                    target.CreateLinearGradientBrush(&line, None, &gradient(stops)?).ok()?.cast().ok()
                }
                Paint::Radial { area, center, origin, radius, stops } => {
                    let (middle, origin) = (point(area, center), point(area, origin));
                    let circle = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: middle,
                        gradientOriginOffset: Vector2::new(origin.X - middle.X, origin.Y - middle.Y),
                        radiusX: area.w * radius,
                        radiusY: area.h * radius,
                    };
                    target.CreateRadialGradientBrush(&circle, None, &gradient(stops)?).ok()?.cast().ok()
                }
            }
        }
    }

    fn path(&self, steps: &[Step]) -> Result<ID2D1PathGeometry> {
        unsafe {
            let path = self.graphics.d2d.CreatePathGeometry()?;
            let sink = path.Open()?;
            let mut open = false;
            for step in steps {
                match *step {
                    Step::Move(x, y) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(Vector2::new(x, y), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Step::Line(x, y) => sink.AddLine(Vector2::new(x, y)),
                    Step::Curve([x1, y1, x2, y2, x3, y3]) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: Vector2::new(x1, y1),
                        point2: Vector2::new(x2, y2),
                        point3: Vector2::new(x3, y3),
                    }),
                    Step::Arc(radius, large, x, y) => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: Vector2::new(x, y),
                        size: D2D_SIZE_F { width: radius, height: radius },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Step::Close => {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(path)
        }
    }
}

fn ellipse(x: f32, y: f32, rx: f32, ry: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE { point: Vector2::new(x, y), radiusX: rx, radiusY: ry }
}

fn rounded(rect: Rect, rx: f32, ry: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rect.to_d2d(), radiusX: rx, radiusY: ry }
}

/// The top left corner, for calls that want a POINT.
pub const ORIGIN: POINT = POINT { x: 0, y: 0 };
