//! Minimal Direct2D + DirectWrite drawing surface for the client.
//! One HwndRenderTarget, solid brushes by color, text through DirectWrite.

use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::Interface;
use windows::core::Result as WinResult;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1DeviceContext, ID2D1Factory,
    ID2D1HwndRenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
};

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_BRUSH_PROPERTIES;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

#[derive(Clone, Copy, Debug, Default)]
pub struct Color(pub f32, pub f32, pub f32, pub f32);

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
    }
    pub fn hex(hex: u32) -> Color {
        Color::rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    }
    pub const fn alpha(self, a: f32) -> Color {
        Color(self.0, self.1, self.2, a)
    }
    pub fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.0,
            g: self.1,
            b: self.2,
            a: self.3,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl Rect {
    pub fn new(l: f32, t: f32, r: f32, b: f32) -> Rect {
        Rect { l, t, r, b }
    }
    pub fn w(&self) -> f32 {
        (self.r - self.l).max(0.0)
    }
    pub fn h(&self) -> f32 {
        (self.b - self.t).max(0.0)
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.l && x <= self.r && y >= self.t && y <= self.b
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.l + dx, self.t + dy, self.r - dx, self.b - dy)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.l,
            top: self.t,
            right: self.r,
            bottom: self.b,
        }
    }
}

pub struct Paint {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    bits: RefCell<HashMap<u64, ID2D1Bitmap>>,
}

impl Paint {
    pub fn new() -> WinResult<Paint> {
        let factory =
            unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Paint {
            factory,
            dwrite,
            target: None,
            bits: RefCell::new(HashMap::new()),
        })
    }

    fn rt(&self) -> Option<&ID2D1HwndRenderTarget> {
        self.target.as_ref()
    }

    pub fn ensure_target(
        &mut self,
        hwnd: windows::Win32::Foundation::HWND,
        w: u32,
        h: u32,
        dpi: f32,
    ) -> bool {
        if self.target.is_some() {
            return true;
        }
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: w.max(1),
                height: h.max(1),
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        match unsafe { self.factory.CreateHwndRenderTarget(&props, &hwnd_props) } {
            Ok(target) => {
                unsafe {
                    // One layout unit is a DIP: set the target to the monitor
                    // DPI so DIPs scale (the UI lays out in DIPs).
                    target.SetDpi(dpi, dpi);
                    target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
                }
                self.target = Some(target);
                true
            }
            Err(_) => false,
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if let Some(target) = &self.target {
            if unsafe {
                target
                    .Resize(&D2D_SIZE_U {
                        width: w.max(1),
                        height: h.max(1),
                    })
                    .is_err()
            } {
                self.drop_target();
            }
        }
    }

    pub fn begin(&self, width: f32, height: f32, background: Color) {
        let Some(t) = self.rt() else { return };
        unsafe {
            t.BeginDraw();
            t.Clear(Some(&background.to_d2d()));
        }
        let _ = (width, height);
    }

    pub fn end(&mut self) {
        if let Some(t) = &self.target {
            if unsafe { t.EndDraw(None, None) }.is_err() {
                // Device lost: drop it, the next frame recreates the target.
                self.drop_target();
            }
        }
    }

    pub fn drop_target(&mut self) {
        self.target = None;
        self.drop_bitmaps();
    }

    /// Free the uploaded bitmaps; the ones still drawn are uploaded again.
    pub fn drop_bitmaps(&self) {
        self.bits.borrow_mut().clear();
    }

    fn brush(&self, color: Color) -> Option<ID2D1Brush> {
        let t = self.rt()?;
        // HwndRenderTarget exposes the base render-target methods through a cast.
        let rt: windows::Win32::Graphics::Direct2D::ID2D1RenderTarget = t.cast().ok()?;
        let brush = unsafe {
            // (the fully-qualified type keeps the import list short)
            rt.CreateSolidColorBrush(
                &color.to_d2d(),
                Some(&D2D1_BRUSH_PROPERTIES {
                    opacity: 1.0,
                    transform: Default::default(),
                }),
            )
        }
        .ok()?;
        brush.cast().ok()
    }

    pub fn fill_rect(&self, rect: Rect, color: Color) {
        let (Some(t), Some(b)) = (self.rt(), self.brush(color)) else {
            return;
        };
        unsafe { t.FillRectangle(&rect.d2d(), &b) };
    }

    pub fn fill_round(&self, rect: Rect, r: f32, color: Color) {
        let (Some(t), Some(b)) = (self.rt(), self.brush(color)) else {
            return;
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: r,
            radiusY: r,
        };
        unsafe { t.FillRoundedRectangle(&rr, &b) };
    }

    pub fn stroke_round(&self, rect: Rect, r: f32, color: Color, width: f32) {
        let (Some(t), Some(b)) = (self.rt(), self.brush(color)) else {
            return;
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: rect.d2d(),
            radiusX: r,
            radiusY: r,
        };
        unsafe { t.DrawRoundedRectangle(&rr, &b, width, None) };
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        let (Some(t), Some(b)) = (self.rt(), self.brush(color)) else {
            return;
        };
        unsafe {
            t.DrawLine(
                D2D_POINT_2F { x: x1, y: y1 },
                D2D_POINT_2F { x: x2, y: y2 },
                &b,
                width,
                None,
            )
        };
    }

    pub fn circle(&self, cx: f32, cy: f32, r: f32, color: Color) {
        let (Some(t), Some(b)) = (self.rt(), self.brush(color)) else {
            return;
        };
        let e = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: r,
            radiusY: r,
        };
        unsafe { t.FillEllipse(&e, &b) };
    }

    pub fn push_clip(&self, rect: Rect) {
        let Some(t) = self.rt() else { return };
        unsafe { t.PushAxisAlignedClip(&rect.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn pop_clip(&self) {
        if let Some(t) = self.rt() {
            unsafe { t.PopAxisAlignedClip() };
        }
    }

    fn format(
        &self,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Option<IDWriteTextFormat> {
        self.format_in(windows::core::w!("Segoe UI"), size, weight, align)
    }

    fn format_in(
        &self,
        family: windows::core::PCWSTR,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Option<IDWriteTextFormat> {
        unsafe {
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    windows::core::w!("ru-RU"),
                )
                .ok()?;
            let _ = fmt.SetTextAlignment(align);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let trim = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(ellipsis) = self.dwrite.CreateEllipsisTrimmingSign(&fmt) {
                let _ = fmt.SetTrimming(&trim, &ellipsis);
            }
            Some(fmt)
        }
    }

    /// Draw one line of text clipped to *rect*; returns its measured width.
    pub fn text(
        &self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        color: Color,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> f32 {
        let (Some(t), Some(b), Some(fmt)) = (
            self.rt(),
            self.brush(color),
            self.format(size, weight, align),
        ) else {
            return 0.0;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut width = rect.w();
        unsafe {
            t.DrawText(
                &wide,
                &fmt,
                &rect.d2d(),
                &b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
            if let Ok(layout) = self
                .dwrite
                .CreateTextLayout(&wide, &fmt, 10_000.0, rect.h())
            {
                let mut metrics = Default::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    width = metrics.widthIncludingTrailingWhitespace;
                }
            }
        }
        let _: Option<IDWriteTextLayout> = None;
        width
    }

    /// Draw wrapped text (several lines inside *rect*), top-aligned.
    pub fn text_wrap(
        &self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        color: Color,
    ) {
        let Some(t) = self.rt() else { return };
        let Some(b) = self.brush(color) else { return };
        let Some(fmt) = self.format_wrap(size, weight) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            t.DrawText(
                &wide,
                &fmt,
                &rect.d2d(),
                &b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn format_wrap(&self, size: f32, weight: DWRITE_FONT_WEIGHT) -> Option<IDWriteTextFormat> {
        unsafe {
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    windows::core::w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    windows::core::w!("ru-RU"),
                )
                .ok()?;
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt.SetParagraphAlignment(
                windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            );
            let _ = fmt
                .SetWordWrapping(windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_WRAP);
            Some(fmt)
        }
    }

    pub fn text_center(
        &self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        color: Color,
    ) {
        self.text(
            text,
            rect,
            size,
            weight,
            color,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );
    }

    /// Draw a glyph of the system icon font (part of Windows 10 and 11).
    pub fn icon(&self, glyph: &str, rect: Rect, size: f32, color: Color) {
        let (Some(t), Some(b), Some(fmt)) = (
            self.rt(),
            self.brush(color),
            self.format_in(
                windows::core::w!("Segoe MDL2 Assets"),
                size,
                windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            ),
        ) else {
            return;
        };
        let wide: Vec<u16> = glyph.encode_utf16().collect();
        unsafe {
            t.DrawText(
                &wide,
                &fmt,
                &rect.d2d(),
                &b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Draw a glyph turned 90 degrees clockwise.
    pub fn icon_turned(&self, glyph: &str, rect: Rect, size: f32, color: Color) {
        let Some(t) = self.rt() else { return };
        let (cx, cy) = ((rect.l + rect.r) / 2.0, (rect.t + rect.b) / 2.0);
        let turned = Matrix3x2 {
            M11: 0.0,
            M12: 1.0,
            M21: -1.0,
            M22: 0.0,
            M31: cx + cy,
            M32: cy - cx,
        };
        unsafe { t.SetTransform(&turned) };
        self.icon(glyph, rect, size, color);
        unsafe { t.SetTransform(&Matrix3x2::identity()) };
    }

    pub fn text_right(
        &self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        color: Color,
    ) {
        self.text(
            text,
            rect,
            size,
            weight,
            color,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        );
    }

    /// Upload RGBA pixels as a bitmap, keyed by the caller's cache id.
    pub fn upload_rgba(&self, key: u64, w: u32, h: u32, rgba: &[u8]) -> bool {
        if self.bits.borrow().contains_key(&key) {
            return true;
        }
        let Some(t) = self.rt() else { return false };
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode:
                    windows::Win32::Graphics::Direct2D::Common::D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let Some(mut bgra) = to_bgra_premultiplied(rgba) else {
            return false;
        };
        // Direct2D wants the row pitch in bytes, not the total buffer size.
        let pitch = w * 4;
        match unsafe {
            t.CreateBitmap(
                D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                Some(bgra.as_mut_ptr() as *const _),
                pitch,
                &props,
            )
        } {
            Ok(bitmap) => {
                self.bits.borrow_mut().insert(key, bitmap);
                true
            }
            Err(_) => false,
        }
    }

    pub fn draw_rgba(&self, key: u64, rect: Rect, (w, h, rgba): (u32, u32, &[u8]), opacity: f32) {
        if !self.upload_rgba(key, w, h, rgba) {
            return;
        }
        let (Some(t), Some(b)) = (self.rt(), self.bits.borrow().get(&key).cloned()) else {
            return;
        };
        // Linear sampling skips source pixels on a strong downscale (jagged
        // edges). The high-quality mode filters them (Windows 8 and later).
        let Ok(dc) = t.cast::<ID2D1DeviceContext>() else {
            return;
        };
        unsafe {
            dc.DrawBitmap(
                &b,
                Some(&rect.d2d()),
                opacity,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            )
        };
    }

    /// Height in DIPs of a text wrapped to *width*, as `text_wrap` draws it.
    pub fn wrapped_height(&self, text: &str, width: f32, size: f32) -> f32 {
        let weight = windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL;
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = Default::default();
        self.format_wrap(size, weight)
            .and_then(|fmt| unsafe {
                let layout = self.dwrite.CreateTextLayout(&wide, &fmt, width, 10_000.0);
                layout.ok()?.GetMetrics(&mut metrics).ok()
            })
            .map_or(size * 1.5, |()| metrics.height)
    }

    /// Text width in DIPs for *text* at *size*/*weight* (same format as `text`).
    pub fn measure_text(&self, text: &str, size: f32, weight: DWRITE_FONT_WEIGHT) -> f32 {
        let Some(fmt) = self.format(size, weight, DWRITE_TEXT_ALIGNMENT_LEADING) else {
            return 0.0;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return 0.0;
        }
        unsafe {
            if let Ok(layout) = self
                .dwrite
                .CreateTextLayout(&wide, &fmt, 10_000.0, size * 2.0)
            {
                let mut metrics = Default::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    return metrics.widthIncludingTrailingWhitespace;
                }
            }
        }
        0.0
    }
}

impl Color {
    /// Linear blend between two colours (t clamped to 0..1).
    pub fn lerp(a: Color, b: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        Color(
            a.0 + (b.0 - a.0) * t,
            a.1 + (b.1 - a.1) * t,
            a.2 + (b.2 - a.2) * t,
            a.3 + (b.3 - a.3) * t,
        )
    }
    pub fn with_alpha(self, a: f32) -> Color {
        Color(self.0, self.1, self.2, a.clamp(0.0, 1.0))
    }
}

/// RGBA -> BGRA with premultiplied alpha (Direct2D expects premultiplied).
fn to_bgra_premultiplied(rgba: &[u8]) -> Option<Vec<u8>> {
    if !rgba.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(rgba.len());
    for pixel in rgba.as_chunks::<4>().0 {
        let (r, g, b, a) = (
            pixel[0] as u32,
            pixel[1] as u32,
            pixel[2] as u32,
            pixel[3] as u32,
        );
        let scale = |c: u32| ((c * a) / 255) as u8;
        out.push(scale(b));
        out.push(scale(g));
        out.push(scale(r));
        out.push(a as u8);
    }
    Some(out)
}
