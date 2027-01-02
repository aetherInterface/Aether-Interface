use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, MAX_PATH, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory, ID2D1Factory1,
    ID2D1LinearGradientBrush, ID2D1RadialGradientBrush, ID2D1RenderTarget, ID2D1SolidColorBrush,
    ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_LINE_JOIN_ROUND, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_LIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ, HPALETTE,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapDecoder,
    IWICFormatConverter, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapIgnoreAlpha,
    WICBitmapPaletteTypeCustom, WICBitmapUseAlpha, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    ExtractIconExW, IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW,
    SHGetImageList, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE,
    SHIL_JUMBO, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetWindowLongW, UpdateLayeredWindow, GWL_EXSTYLE, HICON, ULW_ALPHA,
    WS_EX_NOREDIRECTIONBITMAP,
};

use crate::compositor::{self, WinRtCompositor, WinRtGpuSurface};
use crate::config::{IconStyle, IconTint, WidgetStyle};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

#[derive(Hash, Eq, PartialEq, Clone)]
struct TextLayoutCacheKey {
    text: String,
    size_tenths: u32,
    weight: i32,
    wrap: bool,
    h_align: i32,
    v_center: bool,
    max_w_q: u32,
    max_h_q: u32,
}

/// Hybrid GPU (`Windows.UI.Composition` WinRT + D3D11 + Direct2D 1.1) & DirectWrite + WIC context,
/// with seamless automatic fallback to Legacy DIB rendering on unsupported adapters or Remote Desktop.
pub struct GfxContext {
    pub d2d_factory: ID2D1Factory,
    pub d2d_factory1: Option<ID2D1Factory1>,
    pub compositor: Option<WinRtCompositor>,
    pub dwrite: IDWriteFactory,
    pub wic: IWICImagingFactory,
    pub round_stroke: ID2D1StrokeStyle,
    font_cache: HashMap<(u32, i32, bool), IDWriteTextFormat>,
    measure_cache: HashMap<(String, u32, i32), (f32, f32)>,
    layout_cache: HashMap<TextLayoutCacheKey, IDWriteTextLayout>,
}

impl GfxContext {
    pub fn new_with_gpu(enable_gpu_compositor: bool) -> windows::core::Result<Self> {
        unsafe {
            let d2d_factory1: Option<ID2D1Factory1> =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok();
            let d2d_factory: ID2D1Factory = if let Some(f1) = d2d_factory1.as_ref() {
                f1.cast()?
            } else {
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?
            };
            let compositor = if enable_gpu_compositor {
                d2d_factory1
                    .as_ref()
                    .and_then(|f1| WinRtCompositor::new(f1).ok())
            } else {
                None
            };
            compositor::set_gpu_compositor_active(compositor.is_some());

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;

            let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let round_stroke = d2d_factory.CreateStrokeStyle(&stroke_props, None)?;

            Ok(Self {
                d2d_factory,
                d2d_factory1,
                compositor,
                dwrite,
                wic,
                round_stroke,
                font_cache: HashMap::with_capacity(64),
                measure_cache: HashMap::with_capacity(256),
                layout_cache: HashMap::with_capacity(512),
            })
        }
    }

    #[allow(dead_code)]
    pub fn new() -> windows::core::Result<Self> {
        Self::new_with_gpu(true)
    }

    pub fn has_gpu_compositor(&self) -> bool {
        self.compositor.is_some()
    }

    pub fn has_live_blur(&self) -> bool {
        self.compositor.as_ref().is_some_and(|c| c.has_live_blur())
    }

    pub fn recover_gpu_if_lost(&mut self) -> bool {
        if let (Some(comp), Some(f1)) = (self.compositor.as_mut(), self.d2d_factory1.as_ref()) {
            return comp.recover_device_if_needed(f1);
        }
        false
    }

    pub fn cached_layout_count(&self) -> usize {
        self.layout_cache.len()
    }

    pub fn text_format(
        &mut self,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        wrap: bool,
    ) -> IDWriteTextFormat {
        let key = ((size * 10.0) as u32, weight.0, wrap);
        if let Some(fmt) = self.font_cache.get(&key) {
            return fmt.clone();
        }
        unsafe {
            let family = wide("Segoe UI Variable Text");
            let locale = wide("es-ES");
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    PCWSTR(family.as_ptr()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    PCWSTR(locale.as_ptr()),
                )
                .unwrap_or_else(|_| {
                    let fallback = wide("Segoe UI");
                    self.dwrite
                        .CreateTextFormat(
                            PCWSTR(fallback.as_ptr()),
                            None,
                            weight,
                            DWRITE_FONT_STYLE_NORMAL,
                            DWRITE_FONT_STRETCH_NORMAL,
                            size,
                            PCWSTR(locale.as_ptr()),
                        )
                        .expect("CreateTextFormat fallback failed")
                });
            let _ = fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            if !wrap {
                if let Ok(ellipsis) = self.dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let _ = fmt.SetTrimming(&trimming, &ellipsis);
                }
            }
            self.font_cache.insert(key, fmt.clone());
            fmt
        }
    }

    pub fn measure_text(&mut self, text: &str, size: f32, weight: DWRITE_FONT_WEIGHT) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, size * 1.2);
        }
        let sz_key = (size * 10.0).round() as u32;
        if text.len() <= 96 {
            let mkey = (text.to_string(), sz_key, weight.0);
            if let Some(&cached) = self.measure_cache.get(&mkey) {
                return cached;
            }
            let fmt = self.text_format(size, weight, false);
            let wtext: Vec<u16> = text.encode_utf16().collect();
            let measured = unsafe {
                self.dwrite
                    .CreateTextLayout(&wtext, &fmt, 2000.0, 200.0)
                    .ok()
                    .and_then(|layout| {
                        let mut metrics = Default::default();
                        layout
                            .GetMetrics(&mut metrics)
                            .ok()
                            .map(|_| (metrics.width, metrics.height))
                    })
                    .unwrap_or((text.len() as f32 * size * 0.55, size * 1.2))
            };
            if self.measure_cache.len() > 1536 {
                self.measure_cache.clear();
            }
            self.measure_cache.insert(mkey, measured);
            return measured;
        }
        let fmt = self.text_format(size, weight, false);
        let wtext: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(&wtext, &fmt, 2000.0, 200.0) {
                let mut metrics = Default::default();
                if layout.GetMetrics(&mut metrics).is_ok() {
                    return (metrics.width, metrics.height);
                }
            }
        }
        (text.len() as f32 * size * 0.55, size * 1.2)
    }
}

struct LegacyDibSurface {
    hwnd: HWND,
    mem_dc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    dc_rt: ID2D1DCRenderTarget,
    d2d: ID2D1RenderTarget,
    width_px: u32,
    height_px: u32,
    dpi_scale: f32,
}

impl LegacyDibSurface {
    fn new(
        gfx: &GfxContext,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi_scale: f32,
    ) -> windows::core::Result<Self> {
        let w = width_px.max(2);
        let h = height_px.max(2);
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0 * dpi_scale,
                dpiY: 96.0 * dpi_scale,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let dc_rt = gfx.d2d_factory.CreateDCRenderTarget(&props)?;
            let d2d: ID2D1RenderTarget = dc_rt.clone().into();
            d2d.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            d2d.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let mem_dc = CreateCompatibleDC(HDC::default());
            let (hbmp, old_obj) = alloc_dib(mem_dc, w, h);

            let surface = Self {
                hwnd,
                mem_dc,
                hbmp,
                old_obj,
                dc_rt,
                d2d,
                width_px: w,
                height_px: h,
                dpi_scale,
            };
            surface.bind_dc()?;
            Ok(surface)
        }
    }

    fn bind_dc(&self) -> windows::core::Result<()> {
        let rc = RECT {
            left: 0,
            top: 0,
            right: self.width_px as i32,
            bottom: self.height_px as i32,
        };
        unsafe {
            self.dc_rt.BindDC(self.mem_dc, &rc)?;
            self.d2d
                .SetDpi(96.0 * self.dpi_scale, 96.0 * self.dpi_scale);
        }
        Ok(())
    }

    fn resize_if_needed(
        &mut self,
        width_px: u32,
        height_px: u32,
        dpi_scale: f32,
    ) -> windows::core::Result<()> {
        let w = width_px.max(2);
        let h = height_px.max(2);
        if w == self.width_px && h == self.height_px && (dpi_scale - self.dpi_scale).abs() < 0.01 {
            return Ok(());
        }
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            let _ = DeleteObject(self.hbmp);
            let (hbmp, old_obj) = alloc_dib(self.mem_dc, w, h);
            self.hbmp = hbmp;
            self.old_obj = old_obj;
            self.width_px = w;
            self.height_px = h;
            self.dpi_scale = dpi_scale;
        }
        self.bind_dc()
    }
}

impl Drop for LegacyDibSurface {
    fn drop(&mut self) {
        evict_brushes_for_target(&self.d2d);
        unsafe {
            if !self.mem_dc.is_invalid() {
                SelectObject(self.mem_dc, self.old_obj);
                if !self.hbmp.is_invalid() {
                    let _ = DeleteObject(self.hbmp);
                }
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

enum SurfaceBackend {
    WinRtGpu(Box<WinRtGpuSurface>),
    LegacyDib(LegacyDibSurface),
}

/// Dual-backend composited surface:
/// - **Option A (`Windows.UI.Composition` WinRT GPU)**: Hardware D3D11 + Direct2D 1.1
///   `CompositionDrawingSurface` + live `HostBackdropBrush` Gaussian blur + zero-upload GPU
///   opacity/offset/scale transforms & compositor-driven springs (used automatically for
///   `WS_EX_NOREDIRECTIONBITMAP` windows when GPU compositor is active).
/// - **Automatic Legacy DIB Fallback**: 32-bit DIB + `UpdateLayeredWindow` for `WS_EX_LAYERED`
///   windows, Remote Desktop, or adapters without D3D11 hardware support.
pub struct DCompSurface {
    backend: SurfaceBackend,
    /// Persistent Direct2D target for resource/bitmap loading outside `begin_draw()`
    /// (on GPU surfaces this points to the shared `ID2D1DeviceContext` on `ID2D1Device`,
    /// so every created `ID2D1Bitmap` is natively valid during `begin_draw()`!).
    pub d2d: ID2D1RenderTarget,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi_scale: f32,
}

impl DCompSurface {
    pub fn new(
        gfx: &GfxContext,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi_scale: f32,
    ) -> windows::core::Result<Self> {
        let w = width_px.max(2);
        let h = height_px.max(2);
        let is_noredir = unsafe {
            (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0) != 0
        };
        if is_noredir {
            if let Some(comp) = gfx.compositor.as_ref() {
                if let Ok(gpu) = WinRtGpuSurface::new(comp, hwnd, w, h, dpi_scale) {
                    let res_rt: ID2D1RenderTarget = comp.resource_dc.clone().into();
                    return Ok(Self {
                        backend: SurfaceBackend::WinRtGpu(Box::new(gpu)),
                        d2d: res_rt,
                        width_px: w,
                        height_px: h,
                        dpi_scale,
                    });
                }
            }
        }
        let dib = LegacyDibSurface::new(gfx, hwnd, w, h, dpi_scale)?;
        let rt = dib.d2d.clone();
        Ok(Self {
            backend: SurfaceBackend::LegacyDib(dib),
            d2d: rt,
            width_px: w,
            height_px: h,
            dpi_scale,
        })
    }

    pub fn is_gpu(&self) -> bool {
        matches!(self.backend, SurfaceBackend::WinRtGpu(_))
    }

    pub fn has_live_backdrop(&self) -> bool {
        match &self.backend {
            SurfaceBackend::WinRtGpu(gpu) => gpu.has_live_backdrop(),
            SurfaceBackend::LegacyDib(_) => false,
        }
    }

    /// Positions the live `HostBackdropBrush` Gaussian-blur rounded visual behind this surface's
    /// Direct2D UI layer (DIP coordinates). Safe no-op on Legacy DIB surfaces.
    pub fn set_live_backdrop(&self, rect: D2D_RECT_F, radius_dip: f32, visible: bool) {
        if let SurfaceBackend::WinRtGpu(gpu) = &self.backend {
            gpu.set_live_backdrop_rect(
                rect.left,
                rect.top,
                (rect.right - rect.left).max(0.0),
                (rect.bottom - rect.top).max(0.0),
                radius_dip,
                visible,
            );
        }
    }

    #[allow(dead_code)]
    pub fn set_gpu_transform(&self, offset_x_px: f32, offset_y_px: f32, scale: f32, alpha: f32) {
        if let SurfaceBackend::WinRtGpu(gpu) = &self.backend {
            gpu.set_gpu_transform(offset_x_px, offset_y_px, scale, alpha);
        }
    }

    #[allow(dead_code)]
    pub fn start_compositor_open_spring(&self, from_y_px: f32, from_scale: f32) {
        if let SurfaceBackend::WinRtGpu(gpu) = &self.backend {
            gpu.start_compositor_open_spring(from_y_px, from_scale);
        }
    }

    /// Fires a hardware `dwm.exe` 240 Hz scale spring (`from_scale -> to_scale`) centered on this
    /// surface. Safe no-op on Legacy DIB surfaces and snaps cleanly when Reduce Motion is enabled.
    pub fn start_compositor_scale_spring(&self, from_scale: f32, to_scale: f32) {
        if let SurfaceBackend::WinRtGpu(gpu) = &self.backend {
            gpu.start_compositor_scale_spring(from_scale, to_scale);
        }
    }

    pub fn resize_if_needed(
        &mut self,
        width_px: u32,
        height_px: u32,
        dpi_scale: f32,
    ) -> windows::core::Result<()> {
        let w = width_px.max(2);
        let h = height_px.max(2);
        match &mut self.backend {
            SurfaceBackend::WinRtGpu(gpu) => gpu.resize_if_needed(w, h, dpi_scale)?,
            SurfaceBackend::LegacyDib(dib) => dib.resize_if_needed(w, h, dpi_scale)?,
        }
        self.width_px = w;
        self.height_px = h;
        self.dpi_scale = dpi_scale;
        Ok(())
    }

    /// Starts a draw frame and returns the active `ID2D1RenderTarget` to draw onto
    /// (on GPU surfaces, this is the live `CompositionDrawingSurface` hardware `ID2D1DeviceContext`!).
    pub fn begin_draw(&self) -> ID2D1RenderTarget {
        match &self.backend {
            SurfaceBackend::WinRtGpu(gpu) => gpu.begin_draw().unwrap_or_else(|_| self.d2d.clone()),
            SurfaceBackend::LegacyDib(dib) => {
                unsafe {
                    dib.d2d.BeginDraw();
                    dib.d2d.Clear(Some(&D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    }));
                }
                dib.d2d.clone()
            }
        }
    }

    pub fn end_draw_and_present(&self, gfx: &GfxContext) {
        self.end_draw_and_present_alpha(gfx, 255);
    }

    pub fn end_draw_and_present_alpha(&self, _gfx: &GfxContext, alpha: u8) {
        match &self.backend {
            SurfaceBackend::WinRtGpu(gpu) => {
                gpu.end_draw();
                gpu.present_alpha(alpha);
            }
            SurfaceBackend::LegacyDib(dib) => {
                unsafe {
                    let _ = dib.d2d.EndDraw(None, None);
                }
                self.present_cached_alpha(alpha);
            }
        }
    }

    /// Re-presents the already-rendered surface at a new opacity (0.005 ms pure GPU on WinRT!).
    pub fn present_cached_alpha(&self, alpha: u8) {
        match &self.backend {
            SurfaceBackend::WinRtGpu(gpu) => gpu.present_alpha(alpha),
            SurfaceBackend::LegacyDib(dib) => unsafe {
                let size = SIZE {
                    cx: dib.width_px as i32,
                    cy: dib.height_px as i32,
                };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    dib.hwnd,
                    HDC::default(),
                    None,
                    Some(&size),
                    dib.mem_dc,
                    Some(&src_pt),
                    windows::Win32::Foundation::COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            },
        }
    }

    /// Commits freshly drawn pixels AND sets screen position + opacity in one call.
    pub fn end_draw_and_present_pos_alpha(&self, dst_x: i32, dst_y: i32, alpha: u8) {
        match &self.backend {
            SurfaceBackend::WinRtGpu(gpu) => {
                gpu.end_draw();
                gpu.present_pos_alpha(dst_x, dst_y, alpha);
            }
            SurfaceBackend::LegacyDib(dib) => {
                unsafe {
                    let _ = dib.d2d.EndDraw(None, None);
                }
                self.present_dib_pos_alpha(dst_x, dst_y, alpha);
            }
        }
    }

    /// Uploads DIB pixels (or presents GPU surface) at position + opacity.
    pub fn present_dib_pos_alpha(&self, dst_x: i32, dst_y: i32, alpha: u8) {
        match &self.backend {
            SurfaceBackend::WinRtGpu(gpu) => gpu.present_pos_alpha(dst_x, dst_y, alpha),
            SurfaceBackend::LegacyDib(dib) => unsafe {
                let dst_pt = POINT { x: dst_x, y: dst_y };
                let size = SIZE {
                    cx: dib.width_px as i32,
                    cy: dib.height_px as i32,
                };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    dib.hwnd,
                    HDC::default(),
                    Some(&dst_pt),
                    Some(&size),
                    dib.mem_dc,
                    Some(&src_pt),
                    windows::Win32::Foundation::COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            },
        }
    }

    /// Re-presents the already-uploaded surface at a new screen position AND opacity with ZERO
    /// pixel re-upload -> ~0.005 ms pure GPU on Windows.UI.Composition!
    pub fn present_cached_pos_alpha(&self, dst_x: i32, dst_y: i32, alpha: u8) {
        match &self.backend {
            SurfaceBackend::WinRtGpu(gpu) => gpu.present_pos_alpha(dst_x, dst_y, alpha),
            SurfaceBackend::LegacyDib(dib) => unsafe {
                let dst_pt = POINT { x: dst_x, y: dst_y };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    dib.hwnd,
                    HDC::default(),
                    Some(&dst_pt),
                    None,
                    HDC::default(),
                    None,
                    windows::Win32::Foundation::COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            },
        }
    }
}

unsafe fn alloc_dib(mem_dc: HDC, w: u32, h: u32) -> (HBITMAP, HGDIOBJ) {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        .unwrap_or_default();
    let old = SelectObject(mem_dc, hbmp);
    (hbmp, old)
}

#[derive(Hash, Eq, PartialEq, Clone)]
struct IconPixelCacheKey {
    path_low: String,
    icon_index: i32,
    icon_style: IconStyle,
    tint: IconTint,
    accent_rgb: [u8; 3],
    macos_icons: bool,
}

struct CachedIconPixels {
    w: u32,
    h: u32,
    pixels: Vec<u8>,
}

thread_local! {
    /// V5.1 Velocity Brush Pools: reuse COM solid, 2-stop linear, 4-stop glass rim, and radial glow
    /// brushes per RenderTarget -> 0 COM brush allocations per 240 Hz frame!
    static BRUSH_POOL: RefCell<HashMap<(usize, u32), ID2D1SolidColorBrush>> =
        RefCell::new(HashMap::with_capacity(256));

    static LINEAR_BRUSH_POOL: RefCell<HashMap<(usize, u32, u32), ID2D1LinearGradientBrush>> =
        RefCell::new(HashMap::with_capacity(192));

    static RIM_BRUSH_POOL: RefCell<HashMap<(usize, u8, u8, u8), ID2D1LinearGradientBrush>> =
        RefCell::new(HashMap::with_capacity(96));

    static GLOW_BRUSH_POOL: RefCell<HashMap<(usize, u8, u8, u8, u8), ID2D1RadialGradientBrush>> =
        RefCell::new(HashMap::with_capacity(96));

    /// V5 Global Shared Icon Pixel Cache: stores pre-rendered `128×128` macOS squircle PBGRA pixels
    /// across ALL windows (Dock, Launchpad, Spotlight, Alt+Tab, Mission Control, Desktop, Island),
    /// trading ~6–18 MB RAM for 500× faster icon loading (`0.01 ms` vs `5–25 ms` disk/Shell COM I/O)!
    static ICON_PIXEL_CACHE: RefCell<HashMap<IconPixelCacheKey, CachedIconPixels>> =
        RefCell::new(HashMap::with_capacity(256));

    static ICON_CAPTURE_ACTIVE: RefCell<bool> = const { RefCell::new(false) };
    static ICON_CAPTURED_PIXELS: RefCell<Option<CachedIconPixels>> = const { RefCell::new(None) };
}

pub fn cached_icon_pixel_count() -> usize {
    ICON_PIXEL_CACHE
        .try_with(|c| c.try_borrow().map(|m| m.len()).unwrap_or(0))
        .unwrap_or(0)
}

pub fn evict_brushes_for_target(d2d: &ID2D1RenderTarget) {
    let ptr = d2d.as_raw() as usize;
    let _ = BRUSH_POOL.try_with(|pool| {
        if let Ok(mut map) = pool.try_borrow_mut() {
            map.retain(|&(k_ptr, _), _| k_ptr != ptr);
        }
    });
    let _ = LINEAR_BRUSH_POOL.try_with(|pool| {
        if let Ok(mut map) = pool.try_borrow_mut() {
            map.retain(|&(k_ptr, _, _), _| k_ptr != ptr);
        }
    });
    let _ = RIM_BRUSH_POOL.try_with(|pool| {
        if let Ok(mut map) = pool.try_borrow_mut() {
            map.retain(|&(k_ptr, _, _, _), _| k_ptr != ptr);
        }
    });
    let _ = GLOW_BRUSH_POOL.try_with(|pool| {
        if let Ok(mut map) = pool.try_borrow_mut() {
            map.retain(|&(k_ptr, _, _, _, _), _| k_ptr != ptr);
        }
    });
}

#[inline]
fn pack_color_rgba8(c: D2D1_COLOR_F) -> u32 {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u32;
    let a = (c.a.clamp(0.0, 1.0) * 255.0).round() as u32;
    (r << 24) | (g << 16) | (b << 8) | a
}

pub fn solid_brush(d2d: &ID2D1RenderTarget, color: D2D1_COLOR_F) -> Option<ID2D1SolidColorBrush> {
    let ptr = d2d.as_raw() as usize;
    let key = (ptr, pack_color_rgba8(color));
    if let Ok(Some(cached)) = BRUSH_POOL.try_with(|pool| {
        pool.try_borrow().ok().and_then(|m| m.get(&key).cloned())
    }) {
        return Some(cached);
    }
    let created = unsafe { d2d.CreateSolidColorBrush(&color, None).ok()? };
    let _ = BRUSH_POOL.try_with(|pool| {
        if let Ok(mut map) = pool.try_borrow_mut() {
            if map.len() > 2048 {
                map.clear();
            }
            map.insert(key, created.clone());
        }
    });
    Some(created)
}

pub fn linear_gradient_brush(
    d2d: &ID2D1RenderTarget,
    start: D2D_POINT_2F,
    end: D2D_POINT_2F,
    c0: D2D1_COLOR_F,
    c1: D2D1_COLOR_F,
) -> Option<ID2D1LinearGradientBrush> {
    let ptr = d2d.as_raw() as usize;
    let key = (ptr, pack_color_rgba8(c0), pack_color_rgba8(c1));
    if let Ok(Some(cached)) = LINEAR_BRUSH_POOL.try_with(|pool| {
        pool.try_borrow().ok().and_then(|m| m.get(&key).cloned())
    }) {
        unsafe {
            cached.SetStartPoint(start);
            cached.SetEndPoint(end);
        }
        return Some(cached);
    }
    unsafe {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: c0 },
            D2D1_GRADIENT_STOP { position: 1.0, color: c1 },
        ];
        let coll = d2d
            .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            .ok()?;
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: start,
            endPoint: end,
        };
        let created = d2d.CreateLinearGradientBrush(&props, None, &coll).ok()?;
        let _ = LINEAR_BRUSH_POOL.try_with(|pool| {
            if let Ok(mut map) = pool.try_borrow_mut() {
                if map.len() > 1024 {
                    map.clear();
                }
                map.insert(key, created.clone());
            }
        });
        Some(created)
    }
}

pub fn draw_soft_shadow(
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    spread: f32,
    offset_y: f32,
    max_alpha: f32,
) {
    // Adaptive quadratic-falloff ambient occlusion shadow (4 silky steps for cards/pills, 2 crisp steps for small icons -> zero 240 Hz overhead!)
    let steps = if spread >= 8.0 { 4 } else { 2 };
    let norm = if steps == 4 { 1.75 } else { 1.18 };
    for i in (0..steps).rev() {
        let t = (i as f32 + 1.0) / (steps as f32);
        let pad = spread * t;
        let falloff = (1.0 - t * 0.74).powi(2);
        let alpha = (max_alpha * falloff / norm).clamp(0.0, 0.45);
        if alpha <= 0.003 {
            continue;
        }
        if let Some(brush) = solid_brush(d2d, rgba(0, 0, 0, alpha)) {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.left - pad,
                    top: rect.top - pad * 0.35 + offset_y,
                    right: rect.right + pad,
                    bottom: rect.bottom + pad + offset_y,
                },
                radiusX: radius + pad * 0.58,
                radiusY: radius + pad * 0.58,
            };
            unsafe {
                d2d.FillRoundedRectangle(&rr, &brush);
            }
        }
    }
}

/// Renders an authentic Apple iOS 26 / macOS 26 Liquid Glass prismatic optical specular bezel
/// (crystalline ice-white top refraction, subtle transparent waist, soft chromatic lavender-sky bottom bounce).
pub fn draw_liquid_glass_rim(
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    top_alpha: f32,
    mid_alpha: f32,
    bot_alpha: f32,
    stroke_w: f32,
) {
    let ptr = d2d.as_raw() as usize;
    let qa = |a: f32| (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    let key = (ptr, qa(top_alpha), qa(mid_alpha), qa(bot_alpha));
    let start_pt = D2D_POINT_2F { x: rect.left, y: rect.top };
    let end_pt = D2D_POINT_2F { x: rect.right * 0.25 + rect.left * 0.75, y: rect.bottom };
    let brr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rect.left + 0.5,
            top: rect.top + 0.5,
            right: rect.right - 0.5,
            bottom: rect.bottom - 0.5,
        },
        radiusX: radius,
        radiusY: radius,
    };

    if let Ok(Some(cached)) = RIM_BRUSH_POOL.try_with(|pool| {
        pool.try_borrow().ok().and_then(|m| m.get(&key).cloned())
    }) {
        unsafe {
            cached.SetStartPoint(start_pt);
            cached.SetEndPoint(end_pt);
            d2d.DrawRoundedRectangle(&brr, &cached, stroke_w, None);
        }
        return;
    }

    unsafe {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(232, 248, 255, top_alpha.min(1.0)) },
            D2D1_GRADIENT_STOP { position: 0.24, color: rgba(255, 255, 255, (mid_alpha * 1.15).min(1.0)) },
            D2D1_GRADIENT_STOP { position: 0.62, color: rgba(235, 240, 255, (mid_alpha * 0.85).min(1.0)) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(214, 226, 255, bot_alpha.min(1.0)) },
        ];
        let Ok(coll) = d2d.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else {
            return;
        };
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: start_pt,
            endPoint: end_pt,
        };
        if let Ok(brush) = d2d.CreateLinearGradientBrush(&props, None, &coll) {
            d2d.DrawRoundedRectangle(&brr, &brush, stroke_w, None);
            let _ = RIM_BRUSH_POOL.try_with(|pool| {
                if let Ok(mut map) = pool.try_borrow_mut() {
                    if map.len() > 512 {
                        map.clear();
                    }
                    map.insert(key, brush);
                }
            });
        }
    }
}

/// Returns crisp foreground color (pure white or deep obsidian) adapting to any wallpaper/accent luminance.
#[inline]
pub fn accent_contrast_fg(rgb: [u8; 3]) -> D2D1_COLOR_F {
    let lum = 0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32;
    if lum > 172.0 {
        rgba(14, 16, 24, 0.96)
    } else {
        rgba(255, 255, 255, 0.98)
    }
}

/// Renders a full iOS 26 / macOS 26 Tahoe Liquid Glass optical panel:
/// multi-step ambient shadow + translucent optical glass body + upper liquid-glass lens sheen +
/// subtle ambient chromatic accent bounce + dark separation hairline + prismatic specular rim!
pub fn draw_ios26_liquid_glass_panel(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    accent_rgb: [u8; 3],
    light_mode: bool,
) {
    draw_soft_shadow(d2d, rect, radius, 14.0, 6.0, if light_mode { 0.34 } else { 0.62 });

    let (c_top, c_bot) = if light_mode {
        (rgba(250, 252, 255, 0.91), rgba(228, 235, 248, 0.94))
    } else {
        (rgba(24, 28, 43, 0.92), rgba(11, 13, 22, 0.965))
    };
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
    if let Some(bg) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: rect.left, y: rect.top },
        D2D_POINT_2F { x: rect.right, y: rect.bottom },
        c_top,
        c_bot,
    ) {
        unsafe {
            d2d.FillRoundedRectangle(&rr, &bg);
        }
    }

    // Clipped optical interior: upper liquid-glass dome highlight + subtle chromatic caustic glow
    with_rounded_clip(gfx, d2d, rect, radius, || {
        let [ar, ag, ab] = accent_rgb;
        let w = (rect.right - rect.left).max(1.0);
        let h = (rect.bottom - rect.top).max(1.0);
        draw_soft_glow_ellipse(
            d2d,
            rect.left + w * 0.22,
            rect.top + h * 0.08,
            w * 0.45,
            h * 0.28,
            ar,
            ag,
            ab,
            if light_mode { 0.10 } else { 0.15 },
        );
        draw_soft_glow_ellipse(
            d2d,
            rect.right - w * 0.16,
            rect.bottom - h * 0.10,
            w * 0.34,
            h * 0.22,
            162,
            214,
            255,
            if light_mode { 0.14 } else { 0.075 },
        );
        let dome_r = D2D_RECT_F {
            left: rect.left + 1.0,
            top: rect.top + 1.0,
            right: rect.right - 1.0,
            bottom: rect.top + (h * 0.34).clamp(24.0, 92.0),
        };
        if let Some(dome) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: dome_r.left, y: dome_r.top },
            D2D_POINT_2F { x: dome_r.left, y: dome_r.bottom },
            rgba(255, 255, 255, if light_mode { 0.50 } else { 0.13 }),
            rgba(255, 255, 255, 0.0),
        ) {
            unsafe {
                d2d.FillRectangle(&dome_r, &dome);
            }
        }
    });

    // Outer ultra-subtle dark separation hairline for crispness over any 4K wallpaper
    if let Some(dark_rim) = solid_brush(d2d, rgba(0, 0, 0, if light_mode { 0.16 } else { 0.36 })) {
        let drr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left - 0.5,
                top: rect.top - 0.5,
                right: rect.right + 0.5,
                bottom: rect.bottom + 0.5,
            },
            radiusX: radius + 0.5,
            radiusY: radius + 0.5,
        };
        unsafe {
            d2d.DrawRoundedRectangle(&drr, &dark_rim, 0.9, None);
        }
    }

    // Prismatic iOS 26 optical specular bevel
    draw_liquid_glass_rim(
        d2d,
        rect,
        radius,
        if light_mode { 0.88 } else { 0.46 },
        if light_mode { 0.36 } else { 0.14 },
        if light_mode { 0.50 } else { 0.26 },
        1.15,
    );

    // Delicate top-center optical catch-light highlight line
    let inset = (radius * 0.82).max(16.0);
    if rect.right - rect.left > inset * 2.0 + 16.0 {
        if let Some(hl) = solid_brush(d2d, rgba(242, 250, 255, if light_mode { 0.92 } else { 0.36 })) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: rect.left + inset, y: rect.top + 1.0 },
                    D2D_POINT_2F { x: rect.right - inset, y: rect.top + 1.0 },
                    &hl,
                    0.95,
                    None,
                );
            }
        }
    }
}

/// Renders an authentic iOS 26 Control Center chunky Liquid Glass tactile pill slider.
#[allow(dead_code)]
pub fn draw_ios26_glass_slider(
    gfx: &mut GfxContext,
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    fraction: f32,
    icon_glyph: &str,
    label_right: &str,
    accent_rgb: [u8; 3],
    hovered: bool,
) {
    let h = (rect.bottom - rect.top).max(18.0);
    let rad = h * 0.5;
    let frac = fraction.clamp(0.0, 1.0);
    let [ar, ag, ab] = accent_rgb;

    // Recessed dark glass track well
    if let Some(track) = solid_brush(d2d, rgba(255, 255, 255, if hovered { 0.12 } else { 0.085 })) {
        unsafe {
            d2d.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect, radiusX: rad, radiusY: rad },
                &track,
            );
        }
    }

    // Crisp luminous liquid-glass fill clipped cleanly to the pill track!
    let w = (rect.right - rect.left).max(1.0);
    let fill_w = (w * frac).max(if frac > 0.005 { h * 0.72 } else { 0.0 });
    if fill_w > 1.0 {
        with_rounded_clip(gfx, d2d, rect, rad, || {
            let fill_r = D2D_RECT_F {
                left: rect.left,
                top: rect.top,
                right: (rect.left + fill_w).min(rect.right),
                bottom: rect.bottom,
            };
            if let Some(fg) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: fill_r.left, y: fill_r.top },
                D2D_POINT_2F { x: fill_r.right, y: fill_r.bottom },
                rgba(255, 255, 255, 0.94),
                rgba(
                    224 + ar / 8,
                    236 + ag / 12,
                    252 + ab / 40,
                    0.90,
                ),
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: fill_r, radiusX: rad, radiusY: rad },
                        &fg,
                    );
                }
            }
        });
    }

    draw_liquid_glass_rim(d2d, rect, rad, if hovered { 0.42 } else { 0.28 }, 0.10, 0.16, 0.95);

    // Left icon adapts contrast automatically whether the luminous fill covers it or not!
    let left_filled = frac > 0.14;
    let icon_col = if left_filled {
        rgba(18, 22, 34, 0.92)
    } else {
        rgba(255, 255, 255, 0.88)
    };
    let cx = rect.left + h * 0.54;
    let cy = (rect.top + rect.bottom) * 0.5;
    match icon_glyph {
        "SUN" => {
            crate::icons_vec::draw_sf_sun(gfx, d2d, cx, cy, 17.0, icon_col);
        }
        "VOL_MUTE" => {
            crate::icons_vec::draw_sf_speaker(gfx, d2d, cx, cy, 16.5, 0.0, true, icon_col);
        }
        "VOL_LOW" => {
            crate::icons_vec::draw_sf_speaker(gfx, d2d, cx, cy, 16.5, 0.28, false, icon_col);
        }
        "VOL_HIGH" => {
            crate::icons_vec::draw_sf_speaker(gfx, d2d, cx, cy, 16.5, 0.85, false, icon_col);
        }
        _ => {
            draw_text_center(
                gfx,
                d2d,
                icon_glyph,
                D2D_RECT_F { left: rect.left + 6.0, top: rect.top, right: rect.left + h + 2.0, bottom: rect.bottom },
                13.5,
                weight_semibold(),
                icon_col,
            );
        }
    }

    let right_filled = frac > 0.82;
    let pct_col = if right_filled {
        rgba(18, 22, 34, 0.88)
    } else {
        rgba(255, 255, 255, 0.78)
    };
    draw_text_right(
        gfx,
        d2d,
        label_right,
        D2D_RECT_F { left: rect.left + h, top: rect.top, right: rect.right - 12.0, bottom: rect.bottom },
        11.2,
        weight_semibold(),
        pct_col,
    );
}

/// True continuous Direct2D radial gradient glow (zero stepped concentric rings!).
pub fn draw_soft_glow_ellipse(
    d2d: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    r: u8,
    g: u8,
    b: u8,
    max_alpha: f32,
) {
    let a0 = max_alpha.clamp(0.0, 1.0);
    if a0 <= 0.002 || rx <= 0.5 || ry <= 0.5 {
        return;
    }
    let ptr = d2d.as_raw() as usize;
    let key = (ptr, r, g, b, (a0 * 255.0).round() as u8);
    let center = D2D_POINT_2F { x: cx, y: cy };
    let ellipse = D2D1_ELLIPSE { point: center, radiusX: rx, radiusY: ry };

    if let Ok(Some(cached)) = GLOW_BRUSH_POOL.try_with(|pool| {
        pool.try_borrow().ok().and_then(|m| m.get(&key).cloned())
    }) {
        unsafe {
            cached.SetCenter(center);
            cached.SetRadiusX(rx);
            cached.SetRadiusY(ry);
            d2d.FillEllipse(&ellipse, &cached);
        }
        return;
    }

    unsafe {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: rgba(r, g, b, a0) },
            D2D1_GRADIENT_STOP { position: 0.45, color: rgba(r, g, b, a0 * 0.42) },
            D2D1_GRADIENT_STOP { position: 0.80, color: rgba(r, g, b, a0 * 0.10) },
            D2D1_GRADIENT_STOP { position: 1.0, color: rgba(r, g, b, 0.0) },
        ];
        let Ok(coll) = d2d.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else {
            return;
        };
        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center,
            gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
            radiusX: rx,
            radiusY: ry,
        };
        if let Ok(brush) = d2d.CreateRadialGradientBrush(&props, None, &coll) {
            let brush: ID2D1RadialGradientBrush = brush;
            d2d.FillEllipse(&ellipse, &brush);
            let _ = GLOW_BRUSH_POOL.try_with(|pool| {
                if let Ok(mut map) = pool.try_borrow_mut() {
                    if map.len() > 512 {
                        map.clear();
                    }
                    map.insert(key, brush);
                }
            });
        }
    }
}

/// Clips all drawing performed inside `draw_fn` strictly to a smooth rounded rectangle geometry.
/// Guarantees atmospheric glows, stars, rain streaks, and accents NEVER bleed outside card corners!
pub fn with_rounded_clip<F: FnOnce()>(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    draw_fn: F,
) {
    unsafe {
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
        if let Ok(geo) = gfx.d2d_factory.CreateRoundedRectangleGeometry(&rr) {
            let layer_params = D2D1_LAYER_PARAMETERS {
                contentBounds: rect,
                geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows_numerics_identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            d2d.PushLayer(&layer_params, None);
            draw_fn();
            d2d.PopLayer();
            let mut mask = layer_params.geometricMask;
            std::mem::ManuallyDrop::drop(&mut mask);
        } else {
            draw_fn();
        }
    }
}

pub fn draw_glass_card(
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    style: WidgetStyle,
    weather_blue: bool,
) {
    // Soft ambient shadow + crisp contact drop shadow
    draw_soft_shadow(d2d, rect, radius, 9.0, 4.5, 0.42);

    let (top_c, bot_c, border_c, spec_c, rim_c) = if weather_blue {
        (
            rgba(74, 128, 206, 0.92),
            rgba(44, 82, 148, 0.90),
            rgba(255, 255, 255, 0.28),
            rgba(255, 255, 255, 0.16),
            rgba(255, 255, 255, 0.36),
        )
    } else {
        match style {
            WidgetStyle::LiquidClear => (
                rgba(36, 44, 68, 0.34),
                rgba(14, 18, 30, 0.44),
                rgba(240, 250, 255, 0.46),
                rgba(255, 255, 255, 0.13),
                rgba(240, 250, 255, 0.54),
            ),
            WidgetStyle::Glass => (
                rgba(28, 32, 46, 0.78),
                rgba(14, 16, 26, 0.87),
                rgba(255, 255, 255, 0.19),
                rgba(255, 255, 255, 0.07),
                rgba(255, 255, 255, 0.26),
            ),
            WidgetStyle::Dark => (
                rgba(16, 17, 23, 0.96),
                rgba(9, 10, 14, 0.98),
                rgba(255, 255, 255, 0.13),
                rgba(255, 255, 255, 0.04),
                rgba(255, 255, 255, 0.16),
            ),
            WidgetStyle::Light => (
                rgba(248, 250, 254, 0.90),
                rgba(228, 233, 244, 0.92),
                rgba(255, 255, 255, 0.82),
                rgba(255, 255, 255, 0.32),
                rgba(255, 255, 255, 0.88),
            ),
        }
    };

    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    if let Some(bg) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: rect.left, y: rect.top },
        D2D_POINT_2F { x: rect.right * 0.28 + rect.left * 0.72, y: rect.bottom },
        top_c,
        bot_c,
    ) {
        unsafe {
            d2d.FillRoundedRectangle(&rr, &bg);
        }
    }

    // Continuous top-edge ambient optical wash over the exact card geometry (zero visible inner seam!)
    let card_h = (rect.bottom - rect.top).max(1.0);
    if let Some(sheen) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: rect.left, y: rect.top },
        D2D_POINT_2F { x: rect.left, y: rect.top + (card_h * 0.42).min(68.0) },
        spec_c,
        rgba(255, 255, 255, 0.0),
    ) {
        unsafe {
            d2d.FillRoundedRectangle(&rr, &sheen);
        }
    }

    // Outer ultra-subtle dark separation hairline for crispness over any wallpaper
    if let Some(dark_rim) = solid_brush(d2d, rgba(0, 0, 0, 0.32)) {
        let drr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left - 0.5,
                top: rect.top - 0.5,
                right: rect.right + 0.5,
                bottom: rect.bottom + 0.5,
            },
            radiusX: radius + 0.5,
            radiusY: radius + 0.5,
        };
        unsafe {
            d2d.DrawRoundedRectangle(&drr, &dark_rim, 0.9, None);
        }
    }

    // Authentic Apple Liquid Glass 3-stop optical specular bezel (bright top refraction -> soft bottom bounce)
    let (rim_t, rim_m, rim_b) = if style == WidgetStyle::Light && !weather_blue {
        (0.95, 0.68, 0.78)
    } else if weather_blue {
        (0.46, 0.22, 0.28)
    } else if style == WidgetStyle::Dark {
        (0.24, 0.09, 0.14)
    } else {
        (0.38, 0.14, 0.22)
    };
    let _ = border_c;
    draw_liquid_glass_rim(d2d, rect, radius, rim_t, rim_m, rim_b, 1.05);

    // Top specular glass catch-light highlight line
    if let Some(rim) = solid_brush(d2d, rim_c) {
        let inset = (radius * 0.72).max(12.0);
        if rect.right - rect.left > inset * 2.0 + 8.0 {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: rect.left + inset, y: rect.top + 1.0 },
                    D2D_POINT_2F { x: rect.right - inset, y: rect.top + 1.0 },
                    &rim,
                    0.9,
                    None,
                );
            }
        }
    }
}

pub fn draw_text_aligned(
    gfx: &mut GfxContext,
    d2d: &ID2D1RenderTarget,
    text: &str,
    rect: D2D_RECT_F,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    color: D2D1_COLOR_F,
    h_align: DWRITE_TEXT_ALIGNMENT,
    v_center: bool,
    wrap: bool,
) {
    if text.is_empty() {
        return;
    }
    let Some(brush) = solid_brush(d2d, color) else {
        return;
    };
    let max_w = (rect.right - rect.left).max(1.0);
    let max_h = (rect.bottom - rect.top).max(1.0);

    // V5.1 Velocity DirectWrite TextLayout Cache: eliminates UTF-16 Vec alloc + OpenType shaping on 95%+ of draws!
    if text.len() <= 128 {
        let key = TextLayoutCacheKey {
            text: text.to_string(),
            size_tenths: (size * 10.0).round() as u32,
            weight: weight.0,
            wrap,
            h_align: h_align.0,
            v_center,
            max_w_q: (max_w * 2.0).round() as u32,
            max_h_q: (max_h * 2.0).round() as u32,
        };
        if let Some(cached) = gfx.layout_cache.get(&key) {
            unsafe {
                d2d.DrawTextLayout(
                    D2D_POINT_2F { x: rect.left, y: rect.top },
                    cached,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            return;
        }
        let fmt = gfx.text_format(size, weight, wrap);
        let wtext: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = gfx.dwrite.CreateTextLayout(&wtext, &fmt, max_w, max_h) {
                let _ = layout.SetTextAlignment(h_align);
                let _ = layout.SetParagraphAlignment(if v_center {
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER
                } else {
                    DWRITE_PARAGRAPH_ALIGNMENT_NEAR
                });
                d2d.DrawTextLayout(
                    D2D_POINT_2F { x: rect.left, y: rect.top },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
                if gfx.layout_cache.len() > 2048 {
                    gfx.layout_cache.clear();
                }
                gfx.layout_cache.insert(key, layout);
            }
        }
        return;
    }

    let fmt = gfx.text_format(size, weight, wrap);
    let wtext: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        if let Ok(layout) = gfx.dwrite.CreateTextLayout(&wtext, &fmt, max_w, max_h) {
            let _ = layout.SetTextAlignment(h_align);
            let _ = layout.SetParagraphAlignment(if v_center {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            });
            d2d.DrawTextLayout(
                D2D_POINT_2F { x: rect.left, y: rect.top },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }
}

pub fn draw_text_left(
    gfx: &mut GfxContext,
    d2d: &ID2D1RenderTarget,
    text: &str,
    rect: D2D_RECT_F,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    color: D2D1_COLOR_F,
) {
    draw_text_aligned(
        gfx,
        d2d,
        text,
        rect,
        size,
        weight,
        color,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        true,
        false,
    );
}

pub fn draw_text_center(
    gfx: &mut GfxContext,
    d2d: &ID2D1RenderTarget,
    text: &str,
    rect: D2D_RECT_F,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    color: D2D1_COLOR_F,
) {
    draw_text_aligned(
        gfx,
        d2d,
        text,
        rect,
        size,
        weight,
        color,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        true,
        false,
    );
}

pub fn draw_text_right(
    gfx: &mut GfxContext,
    d2d: &ID2D1RenderTarget,
    text: &str,
    rect: D2D_RECT_F,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    color: D2D1_COLOR_F,
) {
    draw_text_aligned(
        gfx,
        d2d,
        text,
        rect,
        size,
        weight,
        color,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        true,
        false,
    );
}

/// Fast zero-layer draw for icons whose squircle mask is already pre-baked into alpha!
pub fn draw_fast_bitmap(
    d2d: &ID2D1RenderTarget,
    bmp: &ID2D1Bitmap,
    rect: D2D_RECT_F,
    opacity: f32,
) {
    unsafe {
        d2d.DrawBitmap(
            bmp,
            Some(&rect),
            opacity,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
    }
}

/// Draws a bitmap clipped to a rounded squircle using aspect-ratio-preserving center-crop (`cover`).
/// Ensures Photos widgets look crisp at Small (1:1), Medium (2:1), and Large (1:1) without distortion!
pub fn draw_cover_squircle_bitmap(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    bmp: &ID2D1Bitmap,
    rect: D2D_RECT_F,
    radius: f32,
    opacity: f32,
) {
    let sz = unsafe { bmp.GetSize() };
    let dst_w = (rect.right - rect.left).max(1.0);
    let dst_h = (rect.bottom - rect.top).max(1.0);
    let src_rect = if sz.width > 1.0 && sz.height > 1.0 {
        let src_aspect = sz.width / sz.height;
        let dst_aspect = dst_w / dst_h;
        if src_aspect > dst_aspect {
            let crop_w = sz.height * dst_aspect;
            let off_x = (sz.width - crop_w) * 0.5;
            D2D_RECT_F { left: off_x, top: 0.0, right: off_x + crop_w, bottom: sz.height }
        } else {
            let crop_h = sz.width / dst_aspect;
            let off_y = (sz.height - crop_h) * 0.5;
            D2D_RECT_F { left: 0.0, top: off_y, right: sz.width, bottom: off_y + crop_h }
        }
    } else {
        D2D_RECT_F { left: 0.0, top: 0.0, right: sz.width.max(1.0), bottom: sz.height.max(1.0) }
    };

    unsafe {
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
        if let Ok(geo) = gfx.d2d_factory.CreateRoundedRectangleGeometry(&rr) {
            let layer_params = D2D1_LAYER_PARAMETERS {
                contentBounds: rect,
                geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows_numerics_identity(),
                opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            d2d.PushLayer(&layer_params, None);
            d2d.DrawBitmap(
                bmp,
                Some(&rect),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&src_rect),
            );
            d2d.PopLayer();
            let mut mask = layer_params.geometricMask;
            std::mem::ManuallyDrop::drop(&mut mask);
        } else {
            d2d.DrawBitmap(
                bmp,
                Some(&rect),
                opacity,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&src_rect),
            );
        }
    }
}

pub fn draw_squircle_bitmap(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    bmp: &ID2D1Bitmap,
    rect: D2D_RECT_F,
    radius: f32,
    opacity: f32,
) {
    unsafe {
        let rr = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        if let Ok(geo) = gfx.d2d_factory.CreateRoundedRectangleGeometry(&rr) {
            let layer_params = D2D1_LAYER_PARAMETERS {
                contentBounds: rect,
                geometricMask: std::mem::ManuallyDrop::new(Some(geo.into())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows_numerics_identity(),
                opacity,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            d2d.PushLayer(&layer_params, None);
            d2d.DrawBitmap(
                bmp,
                Some(&rect),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            d2d.PopLayer();
            let mut mask = layer_params.geometricMask;
            std::mem::ManuallyDrop::drop(&mut mask);
        } else {
            d2d.DrawBitmap(
                bmp,
                Some(&rect),
                opacity,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

pub fn windows_numerics_identity() -> windows::Foundation::Numerics::Matrix3x2 {
    windows::Foundation::Numerics::Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: 0.0,
        M32: 0.0,
    }
}

pub fn draw_progress_ring(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_w: f32,
    progress: f32,
    track_color: D2D1_COLOR_F,
    fg_color: D2D1_COLOR_F,
) {
    unsafe {
        let ellipse = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: radius,
            radiusY: radius,
        };
        if let Some(tb) = solid_brush(d2d, track_color) {
            d2d.DrawEllipse(&ellipse, &tb, stroke_w, None);
        }
        let p = progress.clamp(0.0, 1.0);
        if p <= 0.002 {
            return;
        }
        if let Some(fb) = solid_brush(d2d, fg_color) {
            if p >= 0.998 {
                d2d.DrawEllipse(&ellipse, &fb, stroke_w, None);
                return;
            }
            if let Ok(path) = gfx.d2d_factory.CreatePathGeometry() {
                if let Ok(sink) = path.Open() {
                    let start_angle = -std::f32::consts::FRAC_PI_2;
                    let end_angle = start_angle + p * std::f32::consts::TAU;
                    let start = D2D_POINT_2F {
                        x: cx + radius * start_angle.cos(),
                        y: cy + radius * start_angle.sin(),
                    };
                    let end = D2D_POINT_2F {
                        x: cx + radius * end_angle.cos(),
                        y: cy + radius * end_angle.sin(),
                    };
                    sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: end,
                        size: D2D_SIZE_F {
                            width: radius,
                            height: radius,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: if p > 0.5 {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    if sink.Close().is_ok() {
                        d2d.DrawGeometry(&path, &fb, stroke_w, &gfx.round_stroke);
                    }
                }
            }
        }
    }
}

pub fn draw_polygon_filled(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    pts: &[D2D_POINT_2F],
    color: D2D1_COLOR_F,
) {
    if pts.len() < 3 {
        return;
    }
    unsafe {
        if let Ok(path) = gfx.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = path.Open() {
                sink.BeginFigure(pts[0], D2D1_FIGURE_BEGIN_FILLED);
                for &pt in &pts[1..] {
                    sink.AddLine(pt);
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    if let Some(b) = solid_brush(d2d, color) {
                        d2d.FillGeometry(&path, &b, None);
                    }
                }
            }
        }
    }
}

/// Draws an authentic iOS Stocks sparkline with soft translucent vertical gradient area fill underneath!
pub fn draw_sparkline(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    points: &[f32],
    color: D2D1_COLOR_F,
    stroke_w: f32,
) {
    if points.len() < 2 {
        return;
    }
    let mut min_v = f32::MAX;
    let mut max_v = f32::MIN;
    for &v in points {
        if v < min_v { min_v = v; }
        if v > max_v { max_v = v; }
    }
    let span = (max_v - min_v).max(0.0001);
    let w = (rect.right - rect.left).max(1.0);
    let h = (rect.bottom - rect.top).max(1.0);
    let coords: Vec<D2D_POINT_2F> = points
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left + (i as f32 / (points.len() - 1) as f32) * w;
            let norm = (v - min_v) / span;
            let y = rect.bottom - norm * h;
            D2D_POINT_2F { x, y }
        })
        .collect();

    unsafe {
        // 1. Soft translucent area gradient beneath the sparkline
        if let Ok(area) = gfx.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = area.Open() {
                sink.BeginFigure(
                    D2D_POINT_2F { x: coords[0].x, y: rect.bottom + 2.0 },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                for &pt in &coords {
                    sink.AddLine(pt);
                }
                if let Some(last) = coords.last() {
                    sink.AddLine(D2D_POINT_2F {
                        x: last.x,
                        y: rect.bottom + 2.0,
                    });
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                if sink.Close().is_ok() {
                    let top_fill = D2D1_COLOR_F { a: 0.28, ..color };
                    let bot_fill = D2D1_COLOR_F { a: 0.0, ..color };
                    if let Some(grad) = linear_gradient_brush(
                        d2d,
                        D2D_POINT_2F { x: rect.left, y: rect.top },
                        D2D_POINT_2F { x: rect.left, y: rect.bottom + 2.0 },
                        top_fill,
                        bot_fill,
                    ) {
                        d2d.FillGeometry(&area, &grad, None);
                    }
                }
            }
        }

        // 2. Crisp vector stroke line on top
        if let Ok(path) = gfx.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = path.Open() {
                sink.BeginFigure(coords[0], D2D1_FIGURE_BEGIN_HOLLOW);
                for &pt in &coords[1..] {
                    sink.AddLine(pt);
                }
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                if sink.Close().is_ok() {
                    if let Some(brush) = solid_brush(d2d, color) {
                        d2d.DrawGeometry(&path, &brush, stroke_w, &gfx.round_stroke);
                    }
                }
            }
        }
    }
}

/// Decodes encoded image bytes into an ID2D1Bitmap AND extracts its vibrant dominant RGB color
/// (used for the Dynamic Island's Apple Music ambient album-art glow!).
pub fn bitmap_and_accent_from_bytes(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    bytes: &[u8],
) -> Option<(ID2D1Bitmap, [u8; 3])> {
    if bytes.is_empty() {
        return None;
    }
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        let _ = GlobalUnlock(hglobal);

        let stream = CreateStreamOnHGlobal(hglobal, true).ok()?;
        let decoder: IWICBitmapDecoder = gfx
            .wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converter: IWICFormatConverter = gfx.wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        // Sample dominant vibrant color cheaply from a sparse grid
        let mut accent = [255u8, 152, 68];
        let (mut w, mut h) = (0u32, 0u32);
        if converter.GetSize(&mut w, &mut h).is_ok() && w > 0 && h > 0 && w <= 1024 && h <= 1024 {
            let mut buf = vec![0u8; (w * h * 4) as usize];
            if converter.CopyPixels(std::ptr::null(), w * 4, &mut buf).is_ok() {
                let (mut sr, mut sg, mut sb, mut weight_sum) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
                let step_x = (w / 16).max(1);
                let step_y = (h / 16).max(1);
                let mut y = 0;
                while y < h {
                    let mut x = 0;
                    while x < w {
                        let i = ((y * w + x) * 4) as usize;
                        let b = buf[i] as f64;
                        let g = buf[i + 1] as f64;
                        let r = buf[i + 2] as f64;
                        let maxc = r.max(g).max(b);
                        let minc = r.min(g).min(b);
                        let sat = if maxc > 1.0 { (maxc - minc) / maxc } else { 0.0 };
                        // Prefer vibrant, non-black pixels
                        let weight = (sat * sat + 0.08) * (maxc / 255.0);
                        sr += r * weight;
                        sg += g * weight;
                        sb += b * weight;
                        weight_sum += weight;
                        x += step_x;
                    }
                    y += step_y;
                }
                if weight_sum > 0.01 {
                    accent = [
                        (sr / weight_sum).clamp(40.0, 255.0) as u8,
                        (sg / weight_sum).clamp(40.0, 255.0) as u8,
                        (sb / weight_sum).clamp(40.0, 255.0) as u8,
                    ];
                }
            }
        }

        let bmp = d2d.CreateBitmapFromWicBitmap(&converter, None).ok()?;
        Some((bmp, accent))
    }
}

pub fn bitmap_from_bytes(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    bytes: &[u8],
) -> Option<ID2D1Bitmap> {
    if bytes.is_empty() {
        return None;
    }
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        let _ = GlobalUnlock(hglobal);

        let stream = CreateStreamOnHGlobal(hglobal, true).ok()?;
        let decoder: IWICBitmapDecoder = gfx
            .wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converter: IWICFormatConverter = gfx.wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
        d2d.CreateBitmapFromWicBitmap(&converter, None).ok()
    }
}

pub fn bitmap_from_file(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    path: &str,
) -> Option<ID2D1Bitmap> {
    if path.is_empty() || !Path::new(path).exists() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    bitmap_from_bytes(gfx, d2d, &bytes)
}

/// Creates an ID2D1Bitmap from raw PBGRA32 pixels via WIC -> CreateBitmapFromWicBitmap.
/// Avoids the MinGW/GNU `D2D_SIZE_U` struct-by-value ABI issue in `ID2D1RenderTarget::CreateBitmap`!
pub(crate) fn d2d_bitmap_from_pbgra(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    w: u32,
    h: u32,
    pixels: &[u8],
) -> Option<ID2D1Bitmap> {
    if w == 0 || h == 0 || pixels.len() < (w * h * 4) as usize {
        return None;
    }
    // Capture final rendered squircle pixels into V5 Global Icon Cache when invoked by extract_app_icon_styled.
    let should_cap = ICON_CAPTURE_ACTIVE
        .try_with(|c| c.try_borrow().map(|g| *g).unwrap_or(false))
        .unwrap_or(false);
    if should_cap {
        let len = (w * h * 4) as usize;
        let _ = ICON_CAPTURED_PIXELS.try_with(|c| {
            if let Ok(mut g) = c.try_borrow_mut() {
                *g = Some(CachedIconPixels {
                    w,
                    h,
                    pixels: pixels[..len].to_vec(),
                });
            }
        });
    }
    unsafe {
        let wic_bmp = gfx
            .wic
            .CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, pixels)
            .ok()?;
        d2d.CreateBitmapFromWicBitmap(&wic_bmp, None).ok()
    }
}

pub fn extract_app_icon_bitmap(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    file_path: &str,
    tint: IconTint,
    wallpaper_accent: [u8; 3],
    macos_icons: bool,
) -> Option<ID2D1Bitmap> {
    extract_app_icon_styled(
        gfx,
        d2d,
        file_path,
        0,
        IconStyle::Default,
        tint,
        wallpaper_accent,
        macos_icons,
    )
}

/// Extracts and renders an app icon using macOS 26 Tahoe / Yadokari 4-style pipeline:
/// `Default` (full color), `Dark` (deep obsidian glass tile), `Transparent` (crystal clear frosted monochrome glass!),
/// or `Tinted` (accent-tinted translucent monochrome glass).
#[allow(clippy::too_many_arguments)]
pub fn extract_app_icon_styled(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    file_path: &str,
    icon_index: i32,
    icon_style: IconStyle,
    tint: IconTint,
    accent_rgb: [u8; 3],
    macos_icons: bool,
) -> Option<ID2D1Bitmap> {
    if file_path.is_empty() {
        return None;
    }
    let tint_rgb = match icon_style {
        IconStyle::Tinted => Some(accent_rgb),
        _ => tint.tint_rgb(accent_rgb),
    };
    let low_path = file_path.to_lowercase();
    let cache_key = IconPixelCacheKey {
        path_low: low_path.clone(),
        icon_index,
        icon_style,
        tint,
        accent_rgb: tint_rgb.unwrap_or([0, 0, 0]),
        macos_icons,
    };

    // Fast path (~0.01 ms): upload pre-rendered squircle icon pixels directly from V5 RAM cache!
    let cached_hit = ICON_PIXEL_CACHE
        .try_with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|m| m.get(&cache_key).map(|e| (e.w, e.h, e.pixels.clone())))
        })
        .ok()
        .flatten();
    if let Some((cw, ch, px)) = cached_hit {
        return d2d_bitmap_from_pbgra(gfx, d2d, cw, ch, &px);
    }

    // Cache miss: run icon extraction once and capture its final PBGRA buffer for every other window!
    let _ = ICON_CAPTURED_PIXELS.try_with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = None;
        }
    });
    let _ = ICON_CAPTURE_ACTIVE.try_with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = true;
        }
    });

    let bmp = extract_app_icon_styled_uncached(
        gfx,
        d2d,
        file_path,
        &low_path,
        icon_index,
        icon_style,
        tint_rgb,
        macos_icons,
    );

    let _ = ICON_CAPTURE_ACTIVE.try_with(|c| {
        if let Ok(mut g) = c.try_borrow_mut() {
            *g = false;
        }
    });
    if let Ok(Some(captured)) = ICON_CAPTURED_PIXELS.try_with(|c| {
        c.try_borrow_mut().ok().and_then(|mut g| g.take())
    }) {
        let _ = ICON_PIXEL_CACHE.try_with(|c| {
            if let Ok(mut map) = c.try_borrow_mut() {
                if map.len() > 640 {
                    map.clear();
                }
                map.insert(cache_key, captured);
            }
        });
    }
    bmp
}

#[allow(clippy::too_many_arguments)]
fn extract_app_icon_styled_uncached(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    file_path: &str,
    low_path: &str,
    icon_index: i32,
    icon_style: IconStyle,
    tint_rgb: Option<[u8; 3]>,
    macos_icons: bool,
) -> Option<ID2D1Bitmap> {
    if low_path.starts_with("shell:") {
        if macos_icons {
            if let Some(custom) = build_macos_app_icon(gfx, d2d, file_path, tint_rgb, icon_style) {
                return Some(custom);
            }
        }
        if let Some(bmp) =
            bitmap_from_shell_item_image(gfx, d2d, file_path, tint_rgb, macos_icons, icon_style)
        {
            return Some(bmp);
        }
    }
    if macos_icons {
        if Path::new(file_path).is_dir() {
            return build_macos_folder_icon_styled(gfx, d2d, tint_rgb, icon_style);
        }
        if let Some(custom) = build_macos_app_icon(gfx, d2d, file_path, tint_rgb, icon_style) {
            return Some(custom);
        }
    }
    let hicon = extract_best_hicon(file_path, icon_index)?;
    let bmp = bitmap_from_hicon(gfx, d2d, hicon, tint_rgb, macos_icons, icon_style);
    unsafe {
        let _ = DestroyIcon(hicon);
    }
    bmp
}

/// Procedural macOS 26 Tahoe / Yadokari 4-style (`Default`, `Dark`, `Transparent`, `Tinted`) Desktop Folder Icon!
pub fn build_macos_folder_icon_styled(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    tint_rgb: Option<[u8; 3]>,
    icon_style: IconStyle,
) -> Option<ID2D1Bitmap> {
    let sz: u32 = 128;
    let mut pixels = vec![0u8; (sz * sz * 4) as usize];
    let inv = 1.0 / (sz as f32);

    for y in 0..sz {
        let v = y as f32 * inv;
        for x in 0..sz {
            let u = x as f32 * inv;
            // Back folder flap + rounded top-left tab
            let in_tab = (0.08..=0.44).contains(&u) && (0.14..=0.30).contains(&v);
            let in_back = (0.08..=0.92).contains(&u) && (0.22..=0.86).contains(&v);
            let in_front = (0.08..=0.92).contains(&u) && (0.30..=0.86).contains(&v);
            if !in_tab && !in_back {
                continue;
            }
            // Smooth rounded outer silhouette for folder body & tab
            let mut alpha = 1.0f32;
            let corner_check = |px: f32, py: f32, cx: f32, cy: f32, rad: f32| -> f32 {
                let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - rad;
                if d > 0.012 { 0.0 } else if d > -0.012 { (0.012 - d) / 0.024 } else { 1.0 }
            };
            if u < 0.16 && v < 0.22 {
                alpha = corner_check(u, v, 0.16, 0.22, 0.08);
            } else if u > 0.38 && u <= 0.44 && v < 0.22 {
                alpha = corner_check(u, v, 0.38, 0.22, 0.06);
            } else if u > 0.84 && v < 0.30 {
                alpha = corner_check(u, v, 0.84, 0.30, 0.08);
            } else if u < 0.16 && v > 0.78 {
                alpha = corner_check(u, v, 0.16, 0.78, 0.08);
            } else if u > 0.84 && v > 0.78 {
                alpha = corner_check(u, v, 0.84, 0.78, 0.08);
            }
            if alpha <= 0.01 {
                continue;
            }

            let (mut r, mut g, mut b) = if in_front {
                // Luminous macOS Sonoma/Sequoia sky-blue front body gradient
                let t = ((v - 0.30) / 0.56).clamp(0.0, 1.0);
                let mut fr = 94.0 * (1.0 - t) + 38.0 * t;
                let mut fg = 198.0 * (1.0 - t) + 136.0 * t;
                let mut fb = 255.0 * (1.0 - t) + 236.0 * t;
                // Crisp top highlight ridge along front flap
                if v < 0.33 {
                    let h = 1.0 - (v - 0.30) / 0.03;
                    fr = (fr + 42.0 * h).min(255.0);
                    fg = (fg + 36.0 * h).min(255.0);
                    fb = (fb + 18.0 * h).min(255.0);
                }
                // Subtle embossed bottom crease lines
                if (v - 0.81).abs() < 0.008 || (v - 0.78).abs() < 0.006 {
                    fr *= 0.88;
                    fg *= 0.90;
                    fb *= 0.94;
                }
                (fr, fg, fb)
            } else {
                // Slightly deeper back tab behind front pocket
                (52.0, 150.0, 232.0)
            };

            if icon_style == IconStyle::Default {
                if let Some([tr, tg, tb]) = tint_rgb {
                    let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
                    let f = 0.28 + 0.82 * lum;
                    r = (tr as f32 * f).min(255.0);
                    g = (tg as f32 * f).min(255.0);
                    b = (tb as f32 * f).min(255.0);
                }
            }

            let i = ((y * sz + x) * 4) as usize;
            pixels[i] = (b * alpha).round().clamp(0.0, 255.0) as u8;
            pixels[i + 1] = (g * alpha).round().clamp(0.0, 255.0) as u8;
            pixels[i + 2] = (r * alpha).round().clamp(0.0, 255.0) as u8;
            pixels[i + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    match icon_style {
        IconStyle::Dark => {
            let (fw, fh, mut dark_px) = stylize_dark_glass_icon(&pixels, sz, sz);
            bake_squircle_mask(&mut dark_px, fw, fh);
            d2d_bitmap_from_pbgra(gfx, d2d, fw, fh, &dark_px)
        }
        IconStyle::Transparent => {
            let (fw, fh, mut glass) = stylize_transparent_glass_icon(&pixels, sz, sz, None);
            bake_squircle_mask(&mut glass, fw, fh);
            d2d_bitmap_from_pbgra(gfx, d2d, fw, fh, &glass)
        }
        IconStyle::Tinted => {
            let (fw, fh, mut tinted) = stylize_transparent_glass_icon(&pixels, sz, sz, tint_rgb);
            bake_squircle_mask(&mut tinted, fw, fh);
            d2d_bitmap_from_pbgra(gfx, d2d, fw, fh, &tinted)
        }
        IconStyle::Default => d2d_bitmap_from_pbgra(gfx, d2d, sz, sz, &pixels),
    }
}

/// Procedural macOS 26 Tahoe / Yadokari 4-style (`Default`, `Dark`, `Transparent`, `Tinted`) Trash Icon!
pub fn build_macos_trash_icon_styled(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    has_items: bool,
    tint_rgb: Option<[u8; 3]>,
    icon_style: IconStyle,
) -> Option<ID2D1Bitmap> {
    let sz: u32 = 128;
    let mut pixels = vec![0u8; (sz * sz * 4) as usize];
    let inv = 1.0 / (sz as f32);

    for y in 0..sz {
        let v = y as f32 * inv;
        for x in 0..sz {
            let u = x as f32 * inv;
            // Sleek dark-titanium squircle base with sculpted translucent glass bin inside!
            let mut r = 46.0 + (1.0 - v) * 28.0;
            let mut g = 52.0 + (1.0 - v) * 32.0;
            let mut b = 66.0 + (1.0 - v) * 38.0;

            // Tapered glass bin trapezoid inside [0.22..0.78] x [0.24..0.84]
            let t = ((v - 0.24) / 0.60).clamp(0.0, 1.0);
            let half_w = 0.28 * (1.0 - t) + 0.21 * t;
            let in_bin = (0.24..=0.84).contains(&v) && (u - 0.50).abs() <= half_w;
            let on_rim = (v - 0.24).abs() < 0.025 && (u - 0.50).abs() <= 0.30;

            if has_items && (0.16..=0.34).contains(&v) {
                // Crumpled paper tufts peeking out when Trash is full!
                let d1 = ((u - 0.42).powi(2) + (v - 0.24).powi(2)).sqrt();
                let d2 = ((u - 0.57).powi(2) + (v - 0.22).powi(2)).sqrt();
                if d1 < 0.085 || d2 < 0.095 {
                    r = 236.0;
                    g = 240.0;
                    b = 248.0;
                }
            }
            if in_bin {
                // Frosted metallic mesh basket with crisp vertical glass ribs
                let rib = ((u - 0.50) * 18.0).cos().abs();
                let shine = 1.0 - ((u - 0.36).abs() * 2.4).min(1.0);
                r = 166.0 + rib * 26.0 + shine * 34.0 - t * 24.0;
                g = 178.0 + rib * 28.0 + shine * 34.0 - t * 22.0;
                b = 198.0 + rib * 28.0 + shine * 30.0 - t * 18.0;
            }
            if on_rim {
                r = 236.0;
                g = 242.0;
                b = 252.0;
            }
            if v < 0.42 {
                let sheen = (1.0 - v / 0.42) * 14.0;
                r = (r + sheen).min(255.0);
                g = (g + sheen).min(255.0);
                b = (b + sheen).min(255.0);
            }
            if icon_style == IconStyle::Default {
                if let Some([tr, tg, tb]) = tint_rgb {
                    let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
                    let f = 0.25 + 0.85 * lum;
                    r = (tr as f32 * f).min(255.0);
                    g = (tg as f32 * f).min(255.0);
                    b = (tb as f32 * f).min(255.0);
                }
            }
            let i = ((y * sz + x) * 4) as usize;
            pixels[i] = b.clamp(0.0, 255.0) as u8;
            pixels[i + 1] = g.clamp(0.0, 255.0) as u8;
            pixels[i + 2] = r.clamp(0.0, 255.0) as u8;
            pixels[i + 3] = 255;
        }
    }
    match icon_style {
        IconStyle::Dark => {
            let (_, _, dark_px) = stylize_dark_glass_icon(&pixels, sz, sz);
            pixels = dark_px;
        }
        IconStyle::Transparent => {
            let (_, _, glass) = stylize_transparent_glass_icon(&pixels, sz, sz, None);
            pixels = glass;
        }
        IconStyle::Tinted => {
            let (_, _, tinted) = stylize_transparent_glass_icon(&pixels, sz, sz, tint_rgb);
            pixels = tinted;
        }
        IconStyle::Default => {}
    }
    bake_squircle_mask(&mut pixels, sz, sz);
    d2d_bitmap_from_pbgra(gfx, d2d, sz, sz, &pixels)
}

/// Applies a smooth anti-aliased macOS squircle rounded-corner mask directly into PBGRA pixels ONCE on load!
fn bake_squircle_mask(pixels: &mut [u8], w: u32, h: u32) {
    let wf = w as f32;
    let hf = h as f32;
    let r = (wf.min(hf) * 0.23).max(4.0);
    let half_w = wf * 0.5;
    let half_h = hf * 0.5;
    let inner_x = half_w - r;
    let inner_y = half_h - r;

    for y in 0..h {
        let py = (y as f32 + 0.5 - half_h).abs() - inner_y;
        for x in 0..w {
            let px = (x as f32 + 0.5 - half_w).abs() - inner_x;
            if px > 0.0 && py > 0.0 {
                let dist = (px * px + py * py).sqrt() - r;
                if dist > 0.75 {
                    let i = ((y * w + x) * 4) as usize;
                    pixels[i] = 0;
                    pixels[i + 1] = 0;
                    pixels[i + 2] = 0;
                    pixels[i + 3] = 0;
                } else if dist > -0.75 {
                    let cov = ((0.75 - dist) / 1.5).clamp(0.0, 1.0);
                    let i = ((y * w + x) * 4) as usize;
                    pixels[i] = (pixels[i] as f32 * cov).round() as u8;
                    pixels[i + 1] = (pixels[i + 1] as f32 * cov).round() as u8;
                    pixels[i + 2] = (pixels[i + 2] as f32 * cov).round() as u8;
                    pixels[i + 3] = (pixels[i + 3] as f32 * cov).round() as u8;
                }
            }
        }
    }
}

/// Procedural high-res macOS-styled icons for core Windows apps (Explorer -> Finder, Notepad -> Notes, Terminal).
fn build_macos_app_icon(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    file_path: &str,
    tint_rgb: Option<[u8; 3]>,
    icon_style: IconStyle,
) -> Option<ID2D1Bitmap> {
    let low_full = file_path.to_lowercase();
    let stem = Path::new(file_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    let kind = if low_full.contains("microsoft.windowscalculator") {
        4
    } else if low_full.contains("microsoft.windowsnotepad") {
        2
    } else if low_full.contains("microsoft.windowsterminal") {
        3
    } else if low_full.contains("microsoft.screensketch") {
        7
    } else if low_full.contains("microsoft.windows.photos") {
        6
    } else {
        match stem.as_str() {
            "explorer" => 1, // macOS Finder style
            "notepad" => 2,  // macOS Notes style
            "wt" | "windowsterminal" | "cmd" | "powershell" | "pwsh" => 3, // macOS Terminal style
            "calc" | "calculator" | "calculatorapp" => 4, // macOS Calculator style
            "taskmgr" | "perfmon" => 5, // macOS Activity Monitor style
            "mspaint" | "photos" | "photosapp" => 6, // Apple Photos 8-petal rainbow flower
            "snippingtool" | "screenclippinghost" => 7, // macOS Screenshot viewfinder
            "aether-interface" => 8, // Aether Interface Pro studio macOS squircle logo
            _ => return None,
        }
    };

    let sz: u32 = 128;
    let mut pixels = vec![0u8; (sz * sz * 4) as usize];
    let inv = 1.0 / (sz as f32);

    for y in 0..sz {
        let v = y as f32 * inv;
        for x in 0..sz {
            let u = x as f32 * inv;
            let (mut r, mut g, mut b): (f32, f32, f32) = match kind {
                1 => {
                    // Sleek Windows 11 / Tahoe Glass File Explorer Folder (golden-amber 3D folder + sky-blue front clasp)
                    let mut br = 28.0 + (1.0 - v) * 18.0;
                    let mut bg = 34.0 + (1.0 - v) * 20.0;
                    let mut bb = 48.0 + (1.0 - v) * 26.0;

                    // Back folder tab & upper rear lip (rich warm amber-gold)
                    let in_tab = u >= 0.14 && u <= 0.46 && v >= 0.21 && v <= 0.36;
                    let in_back = u >= 0.14 && u <= 0.86 && v >= 0.28 && v <= 0.78;
                    if in_tab || in_back {
                        br = 236.0 - v * 28.0;
                        bg = 166.0 - v * 34.0;
                        bb = 34.0;
                    }
                    // Crisp white inner document sheet peeking above front pocket
                    if u >= 0.20 && u <= 0.80 && v >= 0.31 && v <= 0.42 {
                        br = 246.0;
                        bg = 250.0;
                        bb = 255.0;
                    }
                    // Front folder body (luminous golden-yellow gradient)
                    if u >= 0.13 && u <= 0.87 && v >= 0.37 && v <= 0.80 {
                        let t = ((v - 0.37) / 0.43).clamp(0.0, 1.0);
                        br = 255.0 - t * 14.0;
                        bg = 212.0 - t * 38.0;
                        bb = 72.0 - t * 28.0;
                        if (v - 0.37) < 0.022 {
                            br = 255.0;
                            bg = 238.0;
                            bb = 152.0;
                        }
                    }
                    // Signature Windows 11 File Explorer vibrant sky-blue bottom clasp clip!
                    if u >= 0.33 && u <= 0.67 && v >= 0.56 && v <= 0.80 {
                        let bt = ((v - 0.56) / 0.24).clamp(0.0, 1.0);
                        br = 38.0 - bt * 16.0;
                        bg = 162.0 - bt * 38.0;
                        bb = 252.0 - bt * 20.0;
                    }
                    (br, bg, bb)
                }
                2 => {
                    // macOS Notes: warm golden-yellow header + crisp ruled white paper
                    if v < 0.28 {
                        (246.0, 194.0 - v * 70.0, 42.0)
                    } else if v < 0.30 {
                        (212.0, 162.0, 36.0)
                    } else {
                        let line = ((v * 11.0).fract() < 0.06) && u > 0.12 && u < 0.88;
                        if line { (205.0, 210.0, 222.0) } else { (248.0, 249.0, 252.0) }
                    }
                }
                4 => {
                    // macOS Calculator: sleek dark graphite body + orange bottom-right "=" accent & subtle key grid
                    if v < 0.34 {
                        (34.0 + (1.0 - v) * 14.0, 36.0 + (1.0 - v) * 14.0, 44.0 + (1.0 - v) * 16.0)
                    } else {
                        let gx = ((u - 0.12) / 0.76 * 3.0).floor();
                        let _gy = ((v - 0.38) / 0.50 * 3.0).floor();
                        let fx = ((u - 0.12) / 0.76 * 3.0).fract();
                        let fy = ((v - 0.38) / 0.50 * 3.0).fract();
                        let in_btn = u > 0.12 && u < 0.88 && v > 0.38 && v < 0.88 && fx > 0.12 && fx < 0.88 && fy > 0.12 && fy < 0.88;
                        if in_btn {
                            if gx as i32 == 2 {
                                (252.0, 152.0, 20.0) // Apple orange operator column
                            } else {
                                (82.0, 86.0, 98.0)
                            }
                        } else {
                            (24.0, 26.0, 34.0)
                        }
                    }
                }
                5 => {
                    // macOS Activity Monitor: obsidian screen + glowing emerald ECG heartbeat pulse
                    let border = u < 0.06 || u > 0.94 || v < 0.06 || v > 0.94;
                    if border {
                        (68.0, 74.0, 88.0)
                    } else {
                        let pulse = if u > 0.28 && u < 0.42 {
                            0.55 - ((u - 0.28) / 0.14) * 0.32
                        } else if (0.42..0.54).contains(&u) {
                            0.23 + ((u - 0.42) / 0.12) * 0.54
                        } else if (0.54..0.66).contains(&u) {
                            0.77 - ((u - 0.54) / 0.12) * 0.22
                        } else {
                            0.55
                        };
                        let dist = (v - pulse).abs();
                        if dist < 0.032 {
                            (58.0, 242.0, 132.0)
                        } else if dist < 0.085 {
                            let gl = 1.0 - (dist - 0.032) / 0.053;
                            (18.0 + 30.0 * gl, 24.0 + 110.0 * gl, 26.0 + 55.0 * gl)
                        } else {
                            (14.0, 20.0, 24.0)
                        }
                    }
                }
                6 => {
                    // Iconic Apple Photos: glossy pure-white squircle + 8 translucent vibrant rainbow petals!
                    let dx = u - 0.50;
                    let dy = v - 0.50;
                    let mut pr = 250.0f32;
                    let mut pg = 251.0f32;
                    let mut pb = 254.0f32;
                    let petals: &[(f32, f32, [f32; 3])] = &[
                        (0.0, -0.22, [255.0, 149.0, 0.0]),   // top orange
                        (0.16, -0.16, [255.0, 204.0, 0.0]),  // top-right yellow
                        (0.22, 0.0, [52.0, 199.0, 89.0]),    // right green
                        (0.16, 0.16, [48.0, 176.0, 199.0]),  // bot-right teal
                        (0.0, 0.22, [0.0, 122.0, 255.0]),    // bottom blue
                        (-0.16, 0.16, [88.0, 86.0, 214.0]),  // bot-left indigo
                        (-0.22, 0.0, [175.0, 82.0, 222.0]),  // left purple
                        (-0.16, -0.16, [255.0, 45.0, 85.0]), // top-left rose
                    ];
                    for &(px, py, col) in petals {
                        let ang = py.atan2(px);
                        let ca = ang.cos();
                        let sa = ang.sin();
                        let rx = (dx - px) * ca + (dy - py) * sa;
                        let ry = -(dx - px) * sa + (dy - py) * ca;
                        let d = (rx / 0.155).powi(2) + (ry / 0.088).powi(2);
                        if d < 1.0 {
                            let a = 0.62 * (1.0 - d * 0.28);
                            pr = pr * (1.0 - a) + col[0] * a;
                            pg = pg * (1.0 - a) + col[1] * a;
                            pb = pb * (1.0 - a) + col[2] * a;
                        }
                    }
                    (pr, pg, pb)
                }
                7 => {
                    // macOS Screenshot Studio: deep sea-teal glass + white viewfinder corners + glowing shutter lens
                    let dx = u - 0.50;
                    let dy = v - 0.50;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let in_corner = ((u > 0.16 && u < 0.34) || (u > 0.66 && u < 0.84))
                        && ((v > 0.16 && v < 0.21) || (v > 0.79 && v < 0.84))
                        || ((v > 0.16 && v < 0.34) || (v > 0.66 && v < 0.84))
                            && ((u > 0.16 && u < 0.21) || (u > 0.79 && u < 0.84));
                    if dist < 0.14 {
                        (255.0, 72.0, 86.0)
                    } else if dist < 0.19 {
                        (245.0, 248.0, 255.0)
                    } else if in_corner {
                        (246.0, 250.0, 255.0)
                    } else {
                        (22.0 + (1.0 - v) * 26.0, 128.0 + (1.0 - v) * 62.0, 168.0 + (1.0 - v) * 58.0)
                    }
                }
                8 => {
                    // Aether Interface Pro studio macOS squircle logo (indigo-to-cyan gradient + luminous "A" mark)
                    let mut ar = 48.0 * (1.0 - v) + 124.0 * v + (1.0 - u) * 18.0;
                    let mut ag = 132.0 * (1.0 - v) + 64.0 * v + (1.0 - u) * 28.0;
                    let mut ab = 252.0;
                    // Crisp geometric "A" legs + crossbar
                    let dy = v - 0.22;
                    let leg_l = (0.0..=0.54).contains(&dy) && ((u - (0.50 - dy * 0.48)).abs() < 0.052);
                    let leg_r = (0.0..=0.54).contains(&dy) && ((u - (0.50 + dy * 0.48)).abs() < 0.052);
                    let bar = (v - 0.58).abs() < 0.042 && (u - 0.50).abs() < 0.16;
                    if leg_l || leg_r || bar {
                        ar = 250.0;
                        ag = 252.0;
                        ab = 255.0;
                    }
                    (ar, ag, ab)
                }
                _ => {
                    // macOS Terminal: metallic border + deep obsidian glass + crisp ">_"
                    let border = u < 0.06 || u > 0.94 || v < 0.06 || v > 0.94;
                    if border {
                        (182.0 - v * 48.0, 188.0 - v * 48.0, 200.0 - v * 42.0)
                    } else {
                        let mut cr = 20.0 + (1.0 - v) * 12.0;
                        let mut cg = 22.0 + (1.0 - v) * 12.0;
                        let mut cb = 28.0 + (1.0 - v) * 14.0;
                        // ">" chevron
                        let gt_top = (v - (0.31 + (u - 0.22) * 0.85)).abs() < 0.032 && u > 0.22 && u < 0.40;
                        let gt_bot = (v - (0.61 - (u - 0.22) * 0.85)).abs() < 0.032 && u > 0.22 && u < 0.40;
                        // "_" cursor bar
                        let under = v > 0.58 && v < 0.64 && u > 0.44 && u < 0.68;
                        if gt_top || gt_bot || under {
                            cr = 242.0;
                            cg = 246.0;
                            cb = 255.0;
                        }
                        (cr, cg, cb)
                    }
                }
            };

            // Subtle Apple top glass sheen
            if v < 0.45 {
                let sheen = (1.0 - v / 0.45) * 18.0;
                r = (r + sheen).min(255.0);
                g = (g + sheen).min(255.0);
                b = (b + sheen).min(255.0);
            }

            let i = ((y * sz + x) * 4) as usize;
            pixels[i] = b.clamp(0.0, 255.0) as u8;
            pixels[i + 1] = g.clamp(0.0, 255.0) as u8;
            pixels[i + 2] = r.clamp(0.0, 255.0) as u8;
            pixels[i + 3] = 255;
        }
    }

    if icon_style == IconStyle::Transparent {
        if kind == 1 {
            // Crystal-clear frosted glass File Explorer Folder glyph!
            let squircle_inward = |u: f32, v: f32| -> f32 {
                let nx = ((u - 0.5) * 2.0).abs();
                let ny = ((v - 0.5) * 2.0).abs();
                1.0 - (nx.powf(4.6) + ny.powf(4.6)).powf(1.0 / 4.6)
            };
            for y in 0..sz {
                let v = (y as f32 + 0.5) * inv;
                for x in 0..sz {
                    let u = (x as f32 + 0.5) * inv;
                    let mut r = 42.0 + (1.0 - v) * 34.0;
                    let mut g = 50.0 + (1.0 - v) * 38.0;
                    let mut b = 66.0 + (1.0 - v) * 46.0;
                    let mut a = 0.36 + (1.0 - v) * 0.08;

                    let in_tab = u >= 0.18 && u <= 0.46 && v >= 0.24 && v <= 0.38;
                    let in_back = u >= 0.18 && u <= 0.82 && v >= 0.31 && v <= 0.76;
                    let in_front = u >= 0.17 && u <= 0.83 && v >= 0.40 && v <= 0.77;
                    if in_front {
                        r = 248.0; g = 251.0; b = 255.0; a = 0.90;
                    } else if in_tab || in_back {
                        r = 216.0; g = 228.0; b = 248.0; a = 0.66;
                    }
                    if u >= 0.36 && u <= 0.64 && v >= 0.57 && v <= 0.77 {
                        r = 148.0; g = 206.0; b = 255.0; a = 0.95;
                    }

                    let d_in = squircle_inward(u, v);
                    if d_in > 0.0 && d_in < 0.062 {
                        let rim = (1.0 - d_in / 0.062).powf(1.4);
                        r = r * (1.0 - rim * 0.72) + 255.0 * (rim * 0.72);
                        g = g * (1.0 - rim * 0.72) + 255.0 * (rim * 0.72);
                        b = b * (1.0 - rim * 0.72) + 255.0 * (rim * 0.72);
                        a = (a + rim * 0.44).min(0.95);
                    }
                    let af = a.clamp(0.0, 1.0);
                    let i = ((y * sz + x) * 4) as usize;
                    pixels[i] = (b.clamp(0.0, 255.0) * af).round() as u8;
                    pixels[i + 1] = (g.clamp(0.0, 255.0) * af).round() as u8;
                    pixels[i + 2] = (r.clamp(0.0, 255.0) * af).round() as u8;
                    pixels[i + 3] = (af * 255.0).round() as u8;
                }
            }
        } else {
            let (_, _, glass) = stylize_transparent_glass_icon(&pixels, sz, sz, None);
            pixels = glass;
        }
    } else if icon_style == IconStyle::Dark {
        let (_, _, dark_px) = stylize_dark_glass_icon(&pixels, sz, sz);
        pixels = dark_px;
    } else if icon_style == IconStyle::Tinted {
        let (_, _, tinted) = stylize_transparent_glass_icon(&pixels, sz, sz, tint_rgb);
        pixels = tinted;
    } else if let Some([tr, tg, tb]) = tint_rgb {
        for chunk in pixels.as_chunks_mut::<4>().0 {
            let b = chunk[0] as f32 / 255.0;
            let g = chunk[1] as f32 / 255.0;
            let r = chunk[2] as f32 / 255.0;
            let lum = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);
            let f = 0.25 + 0.85 * lum;
            chunk[2] = ((tr as f32 * f).min(255.0)) as u8;
            chunk[1] = ((tg as f32 * f).min(255.0)) as u8;
            chunk[0] = ((tb as f32 * f).min(255.0)) as u8;
        }
    }

    bake_squircle_mask(&mut pixels, sz, sz);
    d2d_bitmap_from_pbgra(gfx, d2d, sz, sz, &pixels)
}

fn extract_best_hicon(file_path: &str, icon_index: i32) -> Option<HICON> {
    let wpath = wide(file_path);
    unsafe {
        if icon_index > 0 {
            let mut large_icon = HICON::default();
            let count = ExtractIconExW(PCWSTR(wpath.as_ptr()), icon_index, Some(&mut large_icon), None, 1);
            if count > 0 && !large_icon.is_invalid() {
                return Some(large_icon);
            }
        }
        let mut sfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wpath.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if res != 0 {
            // Try SHIL_JUMBO (256x256 Retina!) FIRST so magnified Dock & Desktop icons stay razor-sharp!
            for &il_id in &[SHIL_JUMBO, SHIL_EXTRALARGE] {
                if let Ok(iml) = SHGetImageList::<IImageList>(il_id as i32) {
                    if let Ok(hicon) = iml.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0) {
                        if !hicon.is_invalid() {
                            return Some(hicon);
                        }
                    }
                }
            }
        }

        let mut large_icon = HICON::default();
        let count = ExtractIconExW(PCWSTR(wpath.as_ptr()), icon_index.max(0), Some(&mut large_icon), None, 1);
        if count > 0 && !large_icon.is_invalid() {
            return Some(large_icon);
        }

        let mut sfi2 = SHFILEINFOW::default();
        let res2 = SHGetFileInfoW(
            PCWSTR(wpath.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi2),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res2 != 0 && !sfi2.hIcon.is_invalid() {
            return Some(sfi2.hIcon);
        }
    }
    None
}

/// Bilinearly samples a premultiplied BGRA buffer at normalized `(u, v)` in `[0, 1]`.
fn sample_pbgra_bilinear(src: &[u8], w: u32, h: u32, u: f32, v: f32) -> [f32; 4] {
    let fx = (u * (w as f32 - 1.0)).clamp(0.0, (w - 1) as f32);
    let fy = (v * (h as f32 - 1.0)).clamp(0.0, (h - 1) as f32);
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let get = |x: u32, y: u32| -> [f32; 4] {
        let i = ((y * w + x) * 4) as usize;
        [src[i] as f32, src[i + 1] as f32, src[i + 2] as f32, src[i + 3] as f32]
    };
    let c00 = get(x0, y0);
    let c10 = get(x1, y0);
    let c01 = get(x0, y1);
    let c11 = get(x1, y1);
    let mut out = [0.0f32; 4];
    for ch in 0..4 {
        let top = c00[ch] * (1.0 - tx) + c10[ch] * tx;
        let bot = c01[ch] * (1.0 - tx) + c11[ch] * tx;
        out[ch] = top * (1.0 - ty) + bot * ty;
    }
    out
}

/// Frames irregular/transparent-edge Windows app logos (Brave, Discord, Steam, Spotify, Valorant, etc.)
/// onto authentic macOS Sequoia rounded-squircle glass icon tiles with adaptive contrast & specular bevel!
fn frame_as_macos_squircle_tile(src: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    // 1. Check whether the icon already fills its squircle corners (sampling outer corner 0.06..0.14 catches circles too!).
    let mut corner_total = 0u32;
    let mut corner_opaque = 0u32;
    let c0 = (w as f32 * 0.06) as u32;
    let c1 = (w as f32 * 0.15) as u32;
    for &(ox, oy) in &[
        (c0, c0),
        (w.saturating_sub(c1), c0),
        (c0, h.saturating_sub(c1)),
        (w.saturating_sub(c1), h.saturating_sub(c1)),
    ] {
        for dy in 0..(c1.saturating_sub(c0).max(1)) {
            for dx in 0..(c1.saturating_sub(c0).max(1)) {
                let x = (ox + dx).min(w - 1);
                let y = (oy + dy).min(h - 1);
                let a = src[((y * w + x) * 4 + 3) as usize];
                corner_total += 1;
                if a > 200 {
                    corner_opaque += 1;
                }
            }
        }
    }
    let corner_ratio = corner_opaque as f32 / corner_total.max(1) as f32;

    let sz: u32 = 128;
    let mut dst = vec![0u8; (sz * sz * 4) as usize];
    let inv = 1.0 / (sz as f32);

    // Helper: signed superellipse distance (0 at squircle edge, >0 inside) for authentic curved Apple glass rim!
    let squircle_inward = |u: f32, v: f32| -> f32 {
        let nx = ((u - 0.5) * 2.0).abs();
        let ny = ((v - 0.5) * 2.0).abs();
        1.0 - (nx.powf(4.6) + ny.powf(4.6)).powf(1.0 / 4.6)
    };

    if corner_ratio >= 0.78 {
        // Already full-bleed square icon: transform into crisp iOS 18 / macOS Sequoia glass squircle with curved rim!
        for y in 0..sz {
            let v = (y as f32 + 0.5) * inv;
            for x in 0..sz {
                let u = (x as f32 + 0.5) * inv;
                let p = sample_pbgra_bilinear(src, w, h, u, v);
                let mut b = p[0];
                let mut g = p[1];
                let mut r = p[2];
                let a = (p[3] / 255.0).clamp(0.0, 1.0);
                // Top curved Apple glossy glass sheen
                if v < 0.42 && a > 0.4 {
                    let sheen = (1.0 - v / 0.42).powi(2) * 22.0 * a;
                    r = (r + sheen).min(255.0);
                    g = (g + sheen).min(255.0);
                    b = (b + sheen).min(255.0);
                }
                // Curved 2px specular squircle inner bevel rim
                let d_in = squircle_inward(u, v);
                if d_in > 0.0 && d_in < 0.045 && a > 0.4 {
                    let rim_k = (1.0 - d_in / 0.045) * if v < 0.52 { 44.0 } else { 18.0 } * a;
                    r = (r + rim_k).min(255.0);
                    g = (g + rim_k).min(255.0);
                    b = (b + rim_k).min(255.0);
                }
                let i = ((y * sz + x) * 4) as usize;
                dst[i] = b.clamp(0.0, 255.0) as u8;
                dst[i + 1] = g.clamp(0.0, 255.0) as u8;
                dst[i + 2] = r.clamp(0.0, 255.0) as u8;
                dst[i + 3] = p[3].clamp(0.0, 255.0) as u8;
            }
        }
        return (sz, sz, dst);
    }

    // 2. Analyze logo luminance & dominant vibrant color for EVERY installed app!
    let mut lum_sum = 0.0f64;
    let mut count = 0.0f64;
    let mut dom_r = 0.0f64;
    let mut dom_g = 0.0f64;
    let mut dom_b = 0.0f64;
    let mut sat_w = 0.0f64;
    for chunk in src.as_chunks::<4>().0 {
        let a = chunk[3] as f64 / 255.0;
        if a > 0.35 {
            let b = (chunk[0] as f64 / 255.0) / a;
            let g = (chunk[1] as f64 / 255.0) / a;
            let r = (chunk[2] as f64 / 255.0) / a;
            let lum = 0.299 * r + 0.587 * g + 0.114 * b;
            lum_sum += lum * a;
            count += a;
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = (max_c - min_c) * a;
            if sat > 0.10 {
                dom_r += r * sat;
                dom_g += g * sat;
                dom_b += b * sat;
                sat_w += sat;
            }
        }
    }
    let avg_lum = if count > 1.0 { (lum_sum / count) as f32 } else { 0.5 };
    let (dr, dg, db) = if sat_w > 0.4 {
        ((dom_r / sat_w) as f32 * 255.0, (dom_g / sat_w) as f32 * 255.0, (dom_b / sat_w) as f32 * 255.0)
    } else {
        (74.0, 144.0, 255.0)
    };
    let use_light_plate = avg_lum < 0.24;

    // 3. Render uniform authentic iOS 18 / macOS Sequoia Glass Squircle Tile + 3D shadow + centered 70% logo!
    let pad = 0.145f32;
    let span = 1.0 - pad * 2.0;
    for y in 0..sz {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..sz {
            let u = (x as f32 + 0.5) * inv;
            let (mut br, mut bg, mut bb) = if use_light_plate {
                // Authentic macOS Sequoia Pearl-Frost squircle plate for dark/black logos (GitHub, Steam dark, Epic, etc.)
                let t = v;
                (
                    250.0 * (1.0 - t) + 218.0 * t,
                    252.0 * (1.0 - t) + 224.0 * t,
                    255.0 * (1.0 - t) + 236.0 * t,
                )
            } else {
                // Authentic iOS 18 Dark-Glass + Brand-Aura squircle plate (Spotify, Discord, Brave, Chrome, Valorant, etc.)
                let t = v;
                let top_r = (32.0 + dr * 0.34).min(132.0);
                let top_g = (34.0 + dg * 0.34).min(134.0);
                let top_b = (46.0 + db * 0.34).min(148.0);
                let bot_r = (14.0 + dr * 0.14).min(64.0);
                let bot_g = (16.0 + dg * 0.14).min(66.0);
                let bot_b = (22.0 + db * 0.14).min(78.0);
                let rad_glow = (-((u - 0.5).powi(2) + (v - 0.28).powi(2)) / 0.24).exp();
                (
                    (top_r * (1.0 - t) + bot_r * t + dr * 0.16 * rad_glow).min(255.0),
                    (top_g * (1.0 - t) + bot_g * t + dg * 0.16 * rad_glow).min(255.0),
                    (top_b * (1.0 - t) + bot_b * t + db * 0.16 * rad_glow).min(255.0),
                )
            };

            // Upper optical glass dome sheen
            if v < 0.46 {
                let sheen = (1.0 - v / 0.46).powi(2) * if use_light_plate { 12.0 } else { 24.0 };
                br = (br + sheen).min(255.0);
                bg = (bg + sheen).min(255.0);
                bb = (bb + sheen).min(255.0);
            }

            // Curved superellipse 2px Liquid Glass specular rim bevel
            let d_in = squircle_inward(u, v);
            if d_in > 0.0 && d_in < 0.048 {
                let rim = (1.0 - d_in / 0.048) * if v < 0.50 { 48.0 } else { 18.0 };
                br = (br + rim).min(255.0);
                bg = (bg + rim).min(255.0);
                bb = (bb + rim).min(255.0);
            }

            // Soft 3D contact shadow directly underneath centered app glyph
            let su_sh = (u - pad) / span;
            let sv_sh = (v - 0.026 - pad) / span;
            if (0.0..=1.0).contains(&su_sh) && (0.0..=1.0).contains(&sv_sh) {
                let sh = sample_pbgra_bilinear(src, w, h, su_sh, sv_sh);
                let sa = (sh[3] / 255.0) * if use_light_plate { 0.20 } else { 0.42 };
                br *= 1.0 - sa;
                bg *= 1.0 - sa;
                bb *= 1.0 - sa;
            }

            // Composite crisp centered app emblem
            let su = (u - pad) / span;
            let sv = (v - pad) / span;
            if (0.0..=1.0).contains(&su) && (0.0..=1.0).contains(&sv) {
                let fg = sample_pbgra_bilinear(src, w, h, su, sv);
                let fa = (fg[3] / 255.0).clamp(0.0, 1.0);
                bb = fg[0] + bb * (1.0 - fa);
                bg = fg[1] + bg * (1.0 - fa);
                br = fg[2] + br * (1.0 - fa);
            }

            let i = ((y * sz + x) * 4) as usize;
            dst[i] = bb.clamp(0.0, 255.0) as u8;
            dst[i + 1] = bg.clamp(0.0, 255.0) as u8;
            dst[i + 2] = br.clamp(0.0, 255.0) as u8;
            dst[i + 3] = 255;
        }
    }
    (sz, sz, dst)
}

/// Transforms ANY app icon into an authentic **macOS 26 Tahoe / Yadokari Transparent Clear Glass Icon**:
/// crystal-clear frosted squircle tile with prismatic curved specular bevel rim + luminous pearl-white
/// (or accent-tinted) monochrome silhouette glyph!
fn stylize_transparent_glass_icon(
    src: &[u8],
    w: u32,
    h: u32,
    tint_rgb: Option<[u8; 3]>,
) -> (u32, u32, Vec<u8>) {
    let sz: u32 = 128;
    let mut dst = vec![0u8; (sz * sz * 4) as usize];
    let inv = 1.0 / (sz as f32);

    // Detect if source icon has transparent corners or is a full-bleed square plate
    let mut corner_total = 0u32;
    let mut corner_opaque = 0u32;
    let mut bg_r = 0.0f32;
    let mut bg_g = 0.0f32;
    let mut bg_b = 0.0f32;
    let c0 = (w as f32 * 0.08) as u32;
    let c1 = (w as f32 * 0.16) as u32;
    for &(ox, oy) in &[
        (c0, c0),
        (w.saturating_sub(c1), c0),
        (c0, h.saturating_sub(c1)),
        (w.saturating_sub(c1), h.saturating_sub(c1)),
    ] {
        for dy in 0..(c1.saturating_sub(c0).max(1)) {
            for dx in 0..(c1.saturating_sub(c0).max(1)) {
                let x = (ox + dx).min(w - 1);
                let y = (oy + dy).min(h - 1);
                let i = ((y * w + x) * 4) as usize;
                let a = src[i + 3];
                corner_total += 1;
                if a > 190 {
                    corner_opaque += 1;
                    let af = (a as f32 / 255.0).max(0.01);
                    bg_b += (src[i] as f32 / af).min(255.0);
                    bg_g += (src[i + 1] as f32 / af).min(255.0);
                    bg_r += (src[i + 2] as f32 / af).min(255.0);
                }
            }
        }
    }
    let full_bleed = (corner_opaque as f32 / corner_total.max(1) as f32) >= 0.72;
    if corner_opaque > 0 {
        let inv_c = 1.0 / corner_opaque as f32;
        bg_r *= inv_c;
        bg_g *= inv_c;
        bg_b *= inv_c;
    }

    let (gr_tint, gg_tint, gb_tint) = if let Some([tr, tg, tb]) = tint_rgb {
        (
            (tr as f32 * 0.65 + 255.0 * 0.35).min(255.0),
            (tg as f32 * 0.65 + 255.0 * 0.35).min(255.0),
            (tb as f32 * 0.65 + 255.0 * 0.35).min(255.0),
        )
    } else {
        (246.0, 250.0, 255.0)
    };
    let (plate_r, plate_g, plate_b) = if let Some([tr, tg, tb]) = tint_rgb {
        (tr as f32 * 0.35 + 24.0, tg as f32 * 0.35 + 28.0, tb as f32 * 0.35 + 38.0)
    } else {
        (36.0, 44.0, 58.0)
    };

    let squircle_inward = |u: f32, v: f32| -> f32 {
        let nx = ((u - 0.5) * 2.0).abs();
        let ny = ((v - 0.5) * 2.0).abs();
        1.0 - (nx.powf(4.6) + ny.powf(4.6)).powf(1.0 / 4.6)
    };

    let pad = if full_bleed { 0.08 } else { 0.16 };
    let span = 1.0 - pad * 2.0;

    let sample_glyph_strength = |su: f32, sv: f32| -> (f32, f32) {
        if !(0.0..=1.0).contains(&su) || !(0.0..=1.0).contains(&sv) {
            return (0.0, 0.0);
        }
        let p = sample_pbgra_bilinear(src, w, h, su, sv);
        let a = (p[3] / 255.0).clamp(0.0, 1.0);
        if a < 0.04 {
            return (0.0, 0.0);
        }
        let b = (p[0] / a).clamp(0.0, 255.0);
        let g = (p[1] / a).clamp(0.0, 255.0);
        let r = (p[2] / a).clamp(0.0, 255.0);
        let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
        if full_bleed {
            // Measure color distance from the plate's corner background so the foreground emblem shines crisp white!
            let dr = (r - bg_r).abs();
            let dg = (g - bg_g).abs();
            let db = (b - bg_b).abs();
            let dist = ((dr * dr + dg * dg + db * db).sqrt() / 220.0).clamp(0.0, 1.0);
            // Smoothly fade near outer border so glass rim stays pristine
            let edge = su.min(1.0 - su).min(sv).min(1.0 - sv);
            let edge_mask = ((edge - 0.03) / 0.09).clamp(0.0, 1.0);
            let mask = ((dist - 0.14) / 0.34).clamp(0.0, 1.0) * edge_mask * a;
            let tone = (0.72 + lum * 0.28).clamp(0.60, 1.0);
            (mask, tone)
        } else {
            // Transparent-edge logo: keep crisp silhouette with internal luminance carving (eyes, waves, details!)
            let tone = (0.58 + lum * 0.42).clamp(0.48, 1.0);
            (a, tone)
        }
    };

    for y in 0..sz {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..sz {
            let u = (x as f32 + 0.5) * inv;

            // 1. Frosted crystal-clear glass squircle base (alpha ~0.34..0.48 so live blurred dock shines right through!)
            let mut a = 0.34 + (1.0 - v) * 0.08;
            let mut r = plate_r + (1.0 - v) * 34.0;
            let mut g = plate_g + (1.0 - v) * 38.0;
            let mut b = plate_b + (1.0 - v) * 46.0;

            // Upper optical glass dome sheen
            if v < 0.48 {
                let sh = (1.0 - v / 0.48).powi(2);
                r += sh * 72.0;
                g += sh * 78.0;
                b += sh * 88.0;
                a += sh * 0.14;
            }

            // Curved superellipse prismatic Liquid Glass specular bevel rim (brighter top-left & bottom-right!)
            let d_in = squircle_inward(u, v);
            if d_in > 0.0 && d_in < 0.062 {
                let rim = (1.0 - d_in / 0.062).powf(1.4);
                let diag = (1.0 - ((u + v - 1.0).abs() * 0.85)).clamp(0.35, 1.0);
                let corner_boost = if (u < 0.45 && v < 0.45) || (u > 0.55 && v > 0.55) {
                    1.0
                } else {
                    0.52
                };
                let k = rim * diag * corner_boost;
                r = r * (1.0 - k * 0.78) + 255.0 * (k * 0.78);
                g = g * (1.0 - k * 0.78) + 255.0 * (k * 0.78);
                b = b * (1.0 - k * 0.78) + 255.0 * (k * 0.78);
                a = (a + k * 0.46).min(0.94);
            }

            // 2. Soft drop shadow underneath the monochrome glyph for floating optical depth
            let su_sh = (u - pad) / span;
            let sv_sh = (v - 0.028 - pad) / span;
            let (sh_m, _) = sample_glyph_strength(su_sh, sv_sh);
            if sh_m > 0.02 {
                let sa = sh_m * 0.36;
                r *= 1.0 - sa;
                g *= 1.0 - sa;
                b *= 1.0 - sa;
                a = (a + sa * 0.28).min(0.96);
            }

            // 3. Crisp luminous pearl-white / tinted glass glyph centered inside!
            let su = (u - pad) / span;
            let sv = (v - pad) / span;
            let (gm, tone) = sample_glyph_strength(su, sv);
            if gm > 0.01 {
                let ga = (gm * 0.94).clamp(0.0, 0.96);
                let nr = gr_tint * tone;
                let ng = gg_tint * tone;
                let nb = gb_tint * tone;
                // Porter-Duff source-over in straight space then premultiply
                let out_a = ga + a * (1.0 - ga);
                if out_a > 0.001 {
                    r = (nr * ga + r * a * (1.0 - ga)) / out_a;
                    g = (ng * ga + g * a * (1.0 - ga)) / out_a;
                    b = (nb * ga + b * a * (1.0 - ga)) / out_a;
                    a = out_a;
                }
            }

            let af = a.clamp(0.0, 1.0);
            let i = ((y * sz + x) * 4) as usize;
            dst[i] = (b.clamp(0.0, 255.0) * af).round() as u8;
            dst[i + 1] = (g.clamp(0.0, 255.0) * af).round() as u8;
            dst[i + 2] = (r.clamp(0.0, 255.0) * af).round() as u8;
            dst[i + 3] = (af * 255.0).round() as u8;
        }
    }
    (sz, sz, dst)
}

/// Transforms an icon into an authentic **macOS 26 Dark Mode Glass Icon** (deep obsidian tile + vivid emblem).
fn stylize_dark_glass_icon(src: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let sz: u32 = 128;
    let mut dst = vec![0u8; (sz * sz * 4) as usize];
    let inv = 1.0 / (sz as f32);
    let squircle_inward = |u: f32, v: f32| -> f32 {
        let nx = ((u - 0.5) * 2.0).abs();
        let ny = ((v - 0.5) * 2.0).abs();
        1.0 - (nx.powf(4.6) + ny.powf(4.6)).powf(1.0 / 4.6)
    };
    let pad = 0.14f32;
    let span = 1.0 - pad * 2.0;

    for y in 0..sz {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..sz {
            let u = (x as f32 + 0.5) * inv;
            let mut r = 28.0 * (1.0 - v) + 12.0 * v;
            let mut g = 30.0 * (1.0 - v) + 14.0 * v;
            let mut b = 38.0 * (1.0 - v) + 20.0 * v;
            let d_in = squircle_inward(u, v);
            if d_in > 0.0 && d_in < 0.048 {
                let rim = (1.0 - d_in / 0.048) * if v < 0.5 { 54.0 } else { 22.0 };
                r = (r + rim).min(255.0);
                g = (g + rim).min(255.0);
                b = (b + rim).min(255.0);
            }
            let su = (u - pad) / span;
            let sv = (v - pad) / span;
            if (0.0..=1.0).contains(&su) && (0.0..=1.0).contains(&sv) {
                let fg = sample_pbgra_bilinear(src, w, h, su, sv);
                let fa = (fg[3] / 255.0).clamp(0.0, 1.0);
                // Slightly boost bright colors so dark icons pop vibrantly
                let fr = (fg[2] * 1.08).min(255.0 * fa);
                let fg_c = (fg[1] * 1.08).min(255.0 * fa);
                let fb = (fg[0] * 1.08).min(255.0 * fa);
                r = fr + r * (1.0 - fa);
                g = fg_c + g * (1.0 - fa);
                b = fb + b * (1.0 - fa);
            }
            let i = ((y * sz + x) * 4) as usize;
            dst[i] = b.clamp(0.0, 255.0) as u8;
            dst[i + 1] = g.clamp(0.0, 255.0) as u8;
            dst[i + 2] = r.clamp(0.0, 255.0) as u8;
            dst[i + 3] = 255;
        }
    }
    (sz, sz, dst)
}

/// Extracts a crisp 128×128 icon directly from Windows `IShellItemImageFactory` for any
/// `shell:AppsFolder\<AUMID>` UWP/MSIX/Microsoft Store/NVIDIA Control Panel app and frames it in macOS 26 style!
fn bitmap_from_shell_item_image(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    parsing_path: &str,
    tint_rgb: Option<[u8; 3]>,
    macos_icons: bool,
    icon_style: IconStyle,
) -> Option<ID2D1Bitmap> {
    let wpath = wide(parsing_path);
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wpath.as_ptr()), None).ok()?;
        let sz = SIZE { cx: 128, cy: 128 };
        let hbmp = factory
            .GetImage(sz, SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(sz, SIIGBF_BIGGERSIZEOK | SIIGBF_ICONONLY))
            .ok()?;
        if hbmp.is_invalid() {
            return None;
        }
        let decode_with = |alpha_opt| -> Option<(u32, u32, Vec<u8>)> {
            let wic_bmp = gfx
                .wic
                .CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), alpha_opt)
                .ok()?;
            let converter: IWICFormatConverter = gfx.wic.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &wic_bmp,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let (mut w, mut h) = (0u32, 0u32);
            converter.GetSize(&mut w, &mut h).ok()?;
            if w == 0 || h == 0 {
                return None;
            }
            let stride = w * 4;
            let mut pixels = vec![0u8; (stride * h) as usize];
            converter.CopyPixels(std::ptr::null(), stride, &mut pixels).ok()?;
            Some((w, h, pixels))
        };

        let decoded = decode_with(WICBitmapUseAlpha).and_then(|(w, h, px)| {
            let has_alpha = px.as_chunks::<4>().0.iter().any(|c| c[3] > 8);
            if has_alpha {
                Some((w, h, px))
            } else {
                decode_with(WICBitmapIgnoreAlpha)
            }
        });
        let _ = DeleteObject(hbmp);
        let (w, h, pixels) = decoded?;
        finalize_icon_pixels(gfx, d2d, w, h, pixels, tint_rgb, macos_icons, icon_style)
    }
}

fn bitmap_from_hicon(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    hicon: HICON,
    tint_rgb: Option<[u8; 3]>,
    macos_icons: bool,
    icon_style: IconStyle,
) -> Option<ID2D1Bitmap> {
    unsafe {
        let wic_bmp = gfx.wic.CreateBitmapFromHICON(hicon).ok()?;
        let converter: IWICFormatConverter = gfx.wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &wic_bmp,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let mut w = 0u32;
        let mut h = 0u32;
        converter.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let stride = w * 4;
        let mut pixels = vec![0u8; (stride * h) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .ok()?;
        finalize_icon_pixels(gfx, d2d, w, h, pixels, tint_rgb, macos_icons, icon_style)
    }
}

#[allow(clippy::too_many_arguments)]
fn finalize_icon_pixels(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    w: u32,
    h: u32,
    pixels: Vec<u8>,
    tint_rgb: Option<[u8; 3]>,
    macos_icons: bool,
    icon_style: IconStyle,
) -> Option<ID2D1Bitmap> {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
    for y in 0..h {
        for x in 0..w {
            let a = pixels[((y * w + x) * 4 + 3) as usize];
            if a > 8 {
                if x < min_x { min_x = x; }
                if y < min_y { min_y = y; }
                if x > max_x { max_x = x; }
                if y > max_y { max_y = y; }
            }
        }
    }

    let (mut out_w, mut out_h, mut out_pixels) = if max_x >= min_x && max_y >= min_y {
        let bw = max_x - min_x + 1;
        let bh = max_y - min_y + 1;
        if (bw < (w * 86) / 100 || bh < (h * 86) / 100) && bw >= 12 && bh >= 12 {
            let side = bw.max(bh);
            let pad = (side / 20).max(1);
            let dst_side = side + pad * 2;
            let mut cropped = vec![0u8; (dst_side * dst_side * 4) as usize];
            let off_x = (dst_side - bw) / 2;
            let off_y = (dst_side - bh) / 2;
            for sy in 0..bh {
                for sx in 0..bw {
                    let src_i = (((min_y + sy) * w + (min_x + sx)) * 4) as usize;
                    let dst_i = (((off_y + sy) * dst_side + (off_x + sx)) * 4) as usize;
                    cropped[dst_i..dst_i + 4].copy_from_slice(&pixels[src_i..src_i + 4]);
                }
            }
            (dst_side, dst_side, cropped)
        } else {
            (w, h, pixels)
        }
    } else {
        return None;
    };

    match icon_style {
        IconStyle::Transparent => {
            let (fw, fh, glass) = stylize_transparent_glass_icon(&out_pixels, out_w, out_h, None);
            out_w = fw;
            out_h = fh;
            out_pixels = glass;
        }
        IconStyle::Tinted => {
            let (fw, fh, tinted) = stylize_transparent_glass_icon(&out_pixels, out_w, out_h, tint_rgb);
            out_w = fw;
            out_h = fh;
            out_pixels = tinted;
        }
        IconStyle::Dark => {
            let (fw, fh, dark_px) = stylize_dark_glass_icon(&out_pixels, out_w, out_h);
            out_w = fw;
            out_h = fh;
            out_pixels = dark_px;
        }
        IconStyle::Default => {
            if macos_icons {
                let (fw, fh, framed) = frame_as_macos_squircle_tile(&out_pixels, out_w, out_h);
                out_w = fw;
                out_h = fh;
                out_pixels = framed;
            }
            if let Some([tr, tg, tb]) = tint_rgb {
                for chunk in out_pixels.as_chunks_mut::<4>().0 {
                    let a = chunk[3] as f32 / 255.0;
                    if a > 0.004 {
                        let b = (chunk[0] as f32 / 255.0) / a;
                        let g = (chunk[1] as f32 / 255.0) / a;
                        let r = (chunk[2] as f32 / 255.0) / a;
                        let lum = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);
                        let factor = 0.25 + 0.85 * lum;
                        let nr = ((tr as f32 / 255.0) * factor).min(1.0);
                        let ng = ((tg as f32 / 255.0) * factor).min(1.0);
                        let nb = ((tb as f32 / 255.0) * factor).min(1.0);
                        chunk[2] = ((nr * a) * 255.0).round() as u8;
                        chunk[1] = ((ng * a) * 255.0).round() as u8;
                        chunk[0] = ((nb * a) * 255.0).round() as u8;
                    }
                }
            }
        }
    }

    // Pre-bake smooth macOS squircle corners directly into the icon bitmap ONCE!
    bake_squircle_mask(&mut out_pixels, out_w, out_h);
    d2d_bitmap_from_pbgra(gfx, d2d, out_w, out_h, &out_pixels)
}

pub fn draw_fallback_app_icon(
    gfx: &mut GfxContext,
    d2d: &ID2D1RenderTarget,
    rect: D2D_RECT_F,
    radius: f32,
    name: &str,
    accent: D2D1_COLOR_F,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    if let Some(bg) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: rect.left, y: rect.top },
        D2D_POINT_2F { x: rect.right, y: rect.bottom },
        accent,
        rgba(24, 28, 42, 0.96),
    ) {
        unsafe {
            d2d.FillRoundedRectangle(&rr, &bg);
        }
    }
    let ch = name
        .chars()
        .next()
        .unwrap_or('A')
        .to_uppercase()
        .to_string();
    let h = rect.bottom - rect.top;
    draw_text_center(
        gfx,
        d2d,
        &ch,
        rect,
        (h * 0.48).max(12.0),
        DWRITE_FONT_WEIGHT_BOLD,
        rgba(255, 255, 255, 0.96),
    );
}

pub fn weight_light() -> DWRITE_FONT_WEIGHT { DWRITE_FONT_WEIGHT_LIGHT }
pub fn weight_normal() -> DWRITE_FONT_WEIGHT { DWRITE_FONT_WEIGHT_NORMAL }
pub fn weight_medium() -> DWRITE_FONT_WEIGHT { DWRITE_FONT_WEIGHT_MEDIUM }
pub fn weight_semibold() -> DWRITE_FONT_WEIGHT { DWRITE_FONT_WEIGHT_SEMI_BOLD }
pub fn weight_bold() -> DWRITE_FONT_WEIGHT { DWRITE_FONT_WEIGHT_BOLD }

pub fn open_file_dialog(owner: HWND, filter: &str, title: &str) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut buf = vec![0u16; MAX_PATH as usize * 4];
    let mut filter_w: Vec<u16> = filter
        .encode_utf16()
        .map(|c| if c == b'|' as u16 { 0 } else { c })
        .collect();
    filter_w.push(0);
    filter_w.push(0);
    let title_w = wide(title);

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter_w.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..len]);
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn save_file_dialog(
    owner: HWND,
    filter: &str,
    title: &str,
    default_name: &str,
) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OPENFILENAMEW,
    };
    let mut buf = vec![0u16; MAX_PATH as usize * 4];
    let def_w = wide(default_name);
    let n = def_w.len().min(buf.len());
    buf[..n].copy_from_slice(&def_w[..n]);

    let mut filter_w: Vec<u16> = filter
        .encode_utf16()
        .map(|c| if c == b'|' as u16 { 0 } else { c })
        .collect();
    filter_w.push(0);
    filter_w.push(0);
    let title_w = wide(title);
    let ext_w = wide("json");

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter_w.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        lpstrDefExt: PCWSTR(ext_w.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    unsafe {
        if GetSaveFileNameW(&mut ofn).as_bool() {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..len]);
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_normalizes_byte_channels_and_preserves_alpha() {
        let c = rgba(255, 128, 0, 0.75);
        assert!((c.r - 1.0).abs() < 0.001);
        assert!((c.g - (128.0 / 255.0)).abs() < 0.002);
        assert!(c.b.abs() < 0.001);
        assert!((c.a - 0.75).abs() < 0.001);
    }

    #[test]
    fn wide_encodes_utf16_with_single_null_terminator() {
        let w = wide("Aether ✨");
        assert_eq!(*w.last().unwrap(), 0u16);
        assert_eq!(String::from_utf16_lossy(&w[..w.len() - 1]), "Aether ✨");
    }

    #[test]
    fn sample_pbgra_bilinear_interpolates_midpoint_cleanly() {
        let img = [
            0u8, 0, 0, 0, 200, 100, 50, 200,
            0, 0, 0, 0, 200, 100, 50, 200,
        ];
        let mid = sample_pbgra_bilinear(&img, 2, 2, 0.5, 0.5);
        assert!((mid[0] - 100.0).abs() < 1.0);
        assert!((mid[1] - 50.0).abs() < 1.0);
        assert!((mid[2] - 25.0).abs() < 1.0);
        assert!((mid[3] - 100.0).abs() < 1.0);
    }
}
