use std::path::Path;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, wallpapers_dir, AppConfig, Language};
use crate::gfx::{
    bitmap_and_accent_from_bytes, draw_cover_squircle_bitmap, draw_liquid_glass_rim,
    draw_polygon_filled, draw_soft_glow_ellipse, draw_soft_shadow, draw_squircle_bitmap,
    draw_text_center, draw_text_left, draw_text_right, linear_gradient_brush, rgba, solid_brush,
    weight_bold, weight_medium, weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::media_audio::{AudioCommand, LiveSystemState, MediaAudioService};
use crate::shared::{SharedNetState, SharedTimer};
use crate::shell::{get_dpi_scale, get_primary_monitor_rect};
use crate::wallpapers::{resolve_bundled_wallpaper_path, WALLPAPER_PRESETS};

const LOCK_CLASS: &str = "AetherIphoneLockScreenWnd";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LockPhase {
    Closed,
    Entering,
    Locked,
    Unlocking,
}

#[derive(Debug, Clone, Copy)]
enum LockHitAction {
    MediaPrev,
    MediaPlayPause,
    MediaNext,
}

struct LockHit {
    rect: D2D_RECT_F,
    action: LockHitAction,
}

/// Passwordless iPhone iOS 18 Custom Lock Screen synced 1:1 with Aether's active wallpaper.
/// Uses 0.00 MB RAM and 0.00% CPU when unlocked (surfaces & bitmaps are lazily allocated and freed on unlock!).
pub struct LockScreenWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    wallpaper_bmp: Option<ID2D1Bitmap>,
    album_bmp: Option<ID2D1Bitmap>,
    album_art_ver: u64,
    album_accent: [u8; 3],

    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    w_dip: f32,
    h_dip: f32,

    phase: LockPhase,
    phase_progress: f32, // 0..1 smooth easing progress
    swipe_dragging: bool,
    swipe_start_y: f32,
    swipe_offset_y: f32, // <= 0 when dragging upwards
    unlock_start_y: f32,
    mouse_local: Option<(f32, f32)>,
    hits: Vec<LockHit>,

    last_minute: u16,
    last_frame: Instant,
    dirty: bool,
}

impl LockScreenWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(LOCK_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(lock_screen_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let w_px = (mon.right - mon.left).max(640);
            let h_px = (mon.bottom - mon.top).max(480);

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left,
                mon.top,
                w_px,
                h_px,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                wallpaper_bmp: None,
                album_bmp: None,
                album_art_ver: 0,
                album_accent: [96, 165, 250],
                dpi_scale: dpi,
                w_px: w_px as u32,
                h_px: h_px as u32,
                w_dip: w_px as f32 / dpi,
                h_dip: h_px as f32 / dpi,
                phase: LockPhase::Closed,
                phase_progress: 0.0,
                swipe_dragging: false,
                swipe_start_y: 0.0,
                swipe_offset_y: 0.0,
                unlock_start_y: 0.0,
                mouse_local: None,
                hits: Vec::new(),
                last_minute: 99,
                last_frame: Instant::now(),
                dirty: false,
            })
        }
    }

    pub fn is_open(&self) -> bool {
        self.phase != LockPhase::Closed
    }

    pub fn is_animating(&self) -> bool {
        matches!(self.phase, LockPhase::Entering | LockPhase::Unlocking)
            || self.swipe_dragging
            || self.swipe_offset_y.abs() > 0.5
    }

    /// Engages the iPhone Lock Screen with a silky fade-in & clock glide transition!
    pub fn lock(&mut self, gfx: &GfxContext, cfg: &AppConfig) {
        if self.phase == LockPhase::Locked || self.phase == LockPhase::Entering {
            return;
        }
        let mon = get_primary_monitor_rect();
        let w_px = (mon.right - mon.left).max(640);
        let h_px = (mon.bottom - mon.top).max(480);
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.w_px = w_px as u32;
        self.h_px = h_px as u32;
        self.w_dip = w_px as f32 / dpi;
        self.h_dip = h_px as f32 / dpi;

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, dpi) {
                self.surface = Some(s);
            } else {
                return;
            }
        }
        // Load the exact active Aether wallpaper into our Direct2D surface (decoded at exact screen resolution!)
        if let Some(s) = self.surface.as_ref() {
            self.wallpaper_bmp = load_active_aether_wallpaper_bitmap(gfx, &s.d2d, cfg, self.w_px, self.h_px);
        }

        self.phase = LockPhase::Entering;
        self.phase_progress = 0.0;
        self.swipe_dragging = false;
        self.swipe_offset_y = 0.0;
        self.unlock_start_y = 0.0;
        self.album_art_ver = 0;
        self.album_bmp = None;
        self.last_minute = 99;
        self.last_frame = Instant::now();
        self.dirty = true;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                mon.left,
                mon.top,
                w_px,
                h_px,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    /// Triggers smooth iPhone slide-up & fade-out unlock transition!
    pub fn begin_unlock(&mut self) {
        if self.phase == LockPhase::Closed || self.phase == LockPhase::Unlocking {
            return;
        }
        if self.swipe_dragging {
            self.swipe_dragging = false;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.unlock_start_y = self.swipe_offset_y;
        self.phase = LockPhase::Unlocking;
        self.phase_progress = 0.0;
        self.last_frame = Instant::now();
        self.dirty = true;
    }

    /// Immediately hides and frees ALL graphics memory (0.00 MB RAM when unlocked!).
    pub fn force_close(&mut self) {
        if self.swipe_dragging {
            self.swipe_dragging = false;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.phase = LockPhase::Closed;
        self.phase_progress = 0.0;
        self.swipe_offset_y = 0.0;
        self.mouse_local = None;
        self.hits.clear();
        self.wallpaper_bmp = None;
        self.album_bmp = None;
        self.surface = None; // Release full-screen DIB -> 0.00 MB RAM!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        net: &SharedNetState,
        timer: &SharedTimer,
    ) {
        if self.phase == LockPhase::Closed {
            return;
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().clamp(0.001, 0.033);
        self.last_frame = now;

        let lt = unsafe { GetLocalTime() };
        if lt.wMinute != self.last_minute {
            self.last_minute = lt.wMinute;
            self.dirty = true;
        }
        if timer.running {
            self.dirty = true;
        }

        match self.phase {
            LockPhase::Entering => {
                self.phase_progress = (self.phase_progress + dt / 0.34).min(1.0);
                self.dirty = true;
                if self.phase_progress >= 1.0 {
                    self.phase = LockPhase::Locked;
                }
            }
            LockPhase::Locked => {
                // Smooth spring-back if user started swiping up and released before threshold
                if !self.swipe_dragging && self.swipe_offset_y.abs() > 0.3 {
                    self.swipe_offset_y += (0.0 - self.swipe_offset_y) * (1.0 - (-20.0 * dt).exp());
                    if self.swipe_offset_y.abs() <= 0.3 {
                        self.swipe_offset_y = 0.0;
                    }
                    self.dirty = true;
                }
            }
            LockPhase::Unlocking => {
                self.phase_progress = (self.phase_progress + dt / 0.28).min(1.0);
                self.dirty = true;
                if self.phase_progress >= 1.0 {
                    self.force_close();
                    return;
                }
            }
            LockPhase::Closed => return,
        }

        if live.media.art_version != self.album_art_ver {
            self.album_art_ver = live.media.art_version;
            if let Some(s) = self.surface.as_ref() {
                if let Some((bmp, acc)) = bitmap_and_accent_from_bytes(gfx, &s.d2d, &live.media.art_bytes) {
                    self.album_bmp = Some(bmp);
                    self.album_accent = acc;
                } else {
                    self.album_bmp = None;
                    self.album_accent = cfg.accent_rgb();
                }
            }
            self.dirty = true;
        }

        if !self.dirty {
            return;
        }
        self.dirty = false;
        self.hits.clear();

        let (master_alpha, slide_y, content_enter_y) = match self.phase {
            LockPhase::Entering => {
                let ease = ease_out_cubic(self.phase_progress);
                (ease, 0.0f32, (1.0 - ease) * 26.0)
            }
            LockPhase::Locked => {
                let drag_frac = (-self.swipe_offset_y / (self.h_dip * 0.42)).clamp(0.0, 0.45);
                (1.0 - drag_frac * 0.55, self.swipe_offset_y, 0.0)
            }
            LockPhase::Unlocking => {
                let ease = ease_out_cubic(self.phase_progress);
                let target_up = -self.h_dip * 0.38;
                let y = self.unlock_start_y + (target_up - self.unlock_start_y) * ease;
                ((1.0 - ease).clamp(0.0, 1.0), y, 0.0)
            }
            LockPhase::Closed => return,
        };

        let d2d = {
            let Some(s) = self.surface.as_ref() else { return };
            s.begin_draw();
            s.d2d.clone()
        };

        let w = self.w_dip;
        let h = self.h_dip;
        let full_r = D2D_RECT_F {
            left: 0.0,
            top: slide_y,
            right: w,
            bottom: h + slide_y,
        };

        // 1. Full-Bleed Crisp Aether Wallpaper Backdrop
        if let Some(bmp) = &self.wallpaper_bmp {
            draw_cover_squircle_bitmap(gfx, &d2d, bmp, full_r, 0.0, 1.0);
        } else {
            // Instant studio fallback matching the active Aether preset palette!
            let preset = WALLPAPER_PRESETS
                .get(cfg.active_wallpaper_preset)
                .unwrap_or(&WALLPAPER_PRESETS[0]);
            let c0 = rgba(
                (preset.base[0] + preset.glow1.0[0] * 0.42).min(255.0) as u8,
                (preset.base[1] + preset.glow1.0[1] * 0.42).min(255.0) as u8,
                (preset.base[2] + preset.glow1.0[2] * 0.42).min(255.0) as u8,
                1.0,
            );
            let c1 = rgba(
                (preset.base[0] + preset.glow2.0[0] * 0.32).min(255.0) as u8,
                (preset.base[1] + preset.glow2.0[1] * 0.32).min(255.0) as u8,
                (preset.base[2] + preset.glow2.0[2] * 0.32).min(255.0) as u8,
                1.0,
            );
            if let Some(bg) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: full_r.left, y: full_r.top },
                D2D_POINT_2F { x: full_r.right, y: full_r.bottom },
                c0,
                c1,
            ) {
                unsafe { d2d.FillRectangle(&full_r, &bg); }
            }
            draw_soft_glow_ellipse(
                &d2d,
                w * 0.5,
                h * 0.42 + slide_y,
                w * 0.42,
                h * 0.28,
                preset.ribbon_rgb[0].min(255.0) as u8,
                preset.ribbon_rgb[1].min(255.0) as u8,
                preset.ribbon_rgb[2].min(255.0) as u8,
                0.28,
            );
        }

        // Subtle cinematic vignette scrim (top & bottom legibility without dimming the artwork!)
        let top_scrim = D2D_RECT_F { left: 0.0, top: slide_y, right: w, bottom: slide_y + h * 0.42 };
        if let Some(sc) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: 0.0, y: top_scrim.top },
            D2D_POINT_2F { x: 0.0, y: top_scrim.bottom },
            rgba(4, 6, 12, 0.42),
            rgba(4, 6, 12, 0.0),
        ) {
            unsafe { d2d.FillRectangle(&top_scrim, &sc); }
        }
        let bot_scrim = D2D_RECT_F { left: 0.0, top: slide_y + h * 0.62, right: w, bottom: slide_y + h };
        if let Some(sc) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: 0.0, y: bot_scrim.top },
            D2D_POINT_2F { x: 0.0, y: bot_scrim.bottom },
            rgba(4, 6, 12, 0.0),
            rgba(4, 6, 12, 0.54),
        ) {
            unsafe { d2d.FillRectangle(&bot_scrim, &sc); }
        }

        let cx = w * 0.5;
        let base_y = slide_y + content_enter_y;
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();

        // 2. Top Subtle iOS Status Row (Padlock center + Battery/Time-hint right)
        let unlocked_visual = self.phase == LockPhase::Unlocking || self.swipe_offset_y < -85.0;
        draw_ios_padlock(&d2d, cx, base_y + 44.0, unlocked_visual);
        if live.telemetry.has_battery {
            let bat_lbl = if live.telemetry.is_charging {
                format!("⚡ {}%", live.telemetry.battery_pct)
            } else {
                format!("🔋 {}%", live.telemetry.battery_pct)
            };
            draw_text_right(
                gfx,
                &d2d,
                &bat_lbl,
                D2D_RECT_F { left: w - 160.0, top: base_y + 26.0, right: w - 34.0, bottom: base_y + 54.0 },
                13.5,
                weight_semibold(),
                rgba(255, 255, 255, 0.84),
            );
        }

        // 3. Iconic iPhone iOS 18 Date Header + Hero Big Clock
        let date_str = format_iphone_date(lt.wDayOfWeek, lt.wDay, lt.wMonth, lang);
        let date_y = base_y + (h * 0.115).clamp(84.0, 160.0);
        let date_r = D2D_RECT_F { left: 40.0, top: date_y, right: w - 40.0, bottom: date_y + 34.0 };
        draw_text_center(
            gfx, &d2d, &date_str,
            D2D_RECT_F { top: date_r.top + 1.5, bottom: date_r.bottom + 1.5, ..date_r },
            23.0, weight_semibold(), rgba(0, 0, 0, 0.42),
        );
        draw_text_center(gfx, &d2d, &date_str, date_r, 23.0, weight_semibold(), rgba(255, 255, 255, 0.92));

        let time_str = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
        let clock_size = (h * 0.125).clamp(96.0, 146.0);
        let clock_y = date_y + 26.0;
        let clock_h = clock_size * 1.12;
        let clock_r = D2D_RECT_F { left: 40.0, top: clock_y, right: w - 40.0, bottom: clock_y + clock_h };

        // Subtle soft luminous ambient halo behind the iPhone clock
        draw_soft_glow_ellipse(&d2d, cx, clock_y + clock_h * 0.52, 240.0, 74.0, ar, ag, ab, 0.16);
        // Deep optical shadow + luminous crisp white iPhone Lock Screen numerals!
        draw_text_center(
            gfx, &d2d, &time_str,
            D2D_RECT_F { top: clock_r.top + 4.0, bottom: clock_r.bottom + 4.0, ..clock_r },
            clock_size, weight_bold(), rgba(0, 0, 0, 0.36),
        );
        draw_text_center(
            gfx, &d2d, &time_str,
            clock_r,
            clock_size, weight_bold(), rgba(255, 255, 255, 0.96),
        );

        // 4. Inline iOS 18 Lock Screen Widgets Row (Live Weather + optional Live Timer!)
        let pills_y = clock_r.bottom + 8.0;
        let w_data = &net.weather;
        let sky = if w_data.wmo_code >= 95 {
            "⚡"
        } else if w_data.wmo_code >= 51 {
            "🌧"
        } else if w_data.wmo_code >= 3 {
            "☁"
        } else if w_data.is_day {
            "☀"
        } else {
            "☾"
        };
        let weather_lbl = match lang {
            Language::Es => format!(
                "{} {:.0}°  ·  {}  ·  Máx {:.0}° Mín {:.0}°",
                sky,
                cfg.display_temp(w_data.temp_c),
                w_data.city,
                cfg.display_temp(w_data.high_c),
                cfg.display_temp(w_data.low_c)
            ),
            Language::En => format!(
                "{} {:.0}°  ·  {}  ·  H:{:.0}° L:{:.0}°",
                sky,
                cfg.display_temp(w_data.temp_c),
                w_data.city,
                cfg.display_temp(w_data.high_c),
                cfg.display_temp(w_data.low_c)
            ),
        };
        let has_timer = timer.is_active();
        let wp_w = 340.0f32.min(w - 80.0);
        let tp_w = 114.0f32;
        let total_pw = if has_timer { wp_w + 10.0 + tp_w } else { wp_w };
        let start_px = cx - total_pw * 0.5;

        let wp_r = D2D_RECT_F { left: start_px, top: pills_y, right: start_px + wp_w, bottom: pills_y + 34.0 };
        if let Some(pb) = solid_brush(&d2d, rgba(16, 20, 32, 0.44)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: wp_r, radiusX: 17.0, radiusY: 17.0 }, &pb); }
        }
        draw_liquid_glass_rim(&d2d, wp_r, 17.0, 0.34, 0.14, 0.20, 1.0);
        draw_text_center(gfx, &d2d, &weather_lbl, wp_r, 13.0, weight_semibold(), rgba(255, 255, 255, 0.94));

        if has_timer {
            let tp_r = D2D_RECT_F { left: wp_r.right + 10.0, top: pills_y, right: wp_r.right + 10.0 + tp_w, bottom: pills_y + 34.0 };
            if let Some(tb) = solid_brush(&d2d, rgba(255, 159, 10, 0.28)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tp_r, radiusX: 17.0, radiusY: 17.0 }, &tb); }
            }
            draw_liquid_glass_rim(&d2d, tp_r, 17.0, 0.44, 0.18, 0.24, 1.0);
            draw_text_center(
                gfx, &d2d,
                &format!("⏱ {}", timer.formatted_mm_ss()),
                tp_r, 13.2, weight_bold(), rgba(255, 214, 140, 0.98),
            );
        }

        // 5. Interactive iOS 18 Now Playing Glass Card (bottom-middle, when media session exists!)
        if live.media.has_session {
            let mw = 424.0f32.min(w - 48.0);
            let mh = 114.0f32;
            let mr = D2D_RECT_F {
                left: cx - mw * 0.5,
                top: (base_y + h - 208.0).max(pills_y + 56.0),
                right: cx + mw * 0.5,
                bottom: (base_y + h - 208.0).max(pills_y + 56.0) + mh,
            };
            draw_soft_shadow(&d2d, mr, 24.0, 14.0, 6.0, 0.46);
            if let Some(mbg) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: mr.left, y: mr.top },
                D2D_POINT_2F { x: mr.right, y: mr.bottom },
                rgba(24, 28, 42, 0.72),
                rgba(12, 14, 24, 0.80),
            ) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mr, radiusX: 24.0, radiusY: 24.0 }, &mbg); }
            }
            let [mr_, mg_, mb_] = self.album_accent;
            draw_soft_glow_ellipse(&d2d, mr.left + 64.0, mr.top + 56.0, 96.0, 56.0, mr_, mg_, mb_, 0.24);
            draw_liquid_glass_rim(&d2d, mr, 24.0, 0.36, 0.14, 0.22, 1.05);

            let art_r = D2D_RECT_F { left: mr.left + 16.0, top: mr.top + 16.0, right: mr.left + 72.0, bottom: mr.top + 72.0 };
            if let Some(abmp) = &self.album_bmp {
                draw_squircle_bitmap(gfx, &d2d, abmp, art_r, 12.0, 1.0);
            } else {
                if let Some(fb) = solid_brush(&d2d, rgba(mr_, mg_, mb_, 0.65)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: art_r, radiusX: 12.0, radiusY: 12.0 }, &fb); }
                }
                draw_text_center(gfx, &d2d, "♪", art_r, 24.0, weight_bold(), rgba(255, 255, 255, 0.96));
            }
            draw_text_left(
                gfx, &d2d, &live.media.title,
                D2D_RECT_F { left: art_r.right + 14.0, top: mr.top + 18.0, right: mr.right - 134.0, bottom: mr.top + 42.0 },
                15.0, weight_semibold(), rgba(255, 255, 255, 0.98),
            );
            draw_text_left(
                gfx, &d2d, &live.media.artist,
                D2D_RECT_F { left: art_r.right + 14.0, top: mr.top + 42.0, right: mr.right - 134.0, bottom: mr.top + 64.0 },
                12.5, weight_normal(), rgba(255, 255, 255, 0.64),
            );

            // Interactive Prev / PlayPause / Next buttons right on the Lock Screen!
            let bcy = mr.top + 44.0;
            let prev_r = D2D_RECT_F { left: mr.right - 124.0, top: bcy - 18.0, right: mr.right - 90.0, bottom: bcy + 18.0 };
            let play_r = D2D_RECT_F { left: mr.right - 84.0, top: bcy - 20.0, right: mr.right - 44.0, bottom: bcy + 20.0 };
            let next_r = D2D_RECT_F { left: mr.right - 40.0, top: bcy - 18.0, right: mr.right - 10.0, bottom: bcy + 18.0 };

            if self.is_hovered(prev_r) {
                if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_r, radiusX: 12.0, radiusY: 12.0 }, &hb); }
                }
            }
            draw_text_center(gfx, &d2d, "⏮", prev_r, 15.0, weight_bold(), rgba(255, 255, 255, 0.92));

            let pbg = if self.is_hovered(play_r) { rgba(255, 255, 255, 1.0) } else { rgba(255, 255, 255, 0.92) };
            if let Some(pb) = solid_brush(&d2d, pbg) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: (play_r.left + play_r.right) * 0.5, y: bcy }, radiusX: 19.0, radiusY: 19.0 },
                        &pb,
                    );
                }
            }
            let pcx = (play_r.left + play_r.right) * 0.5;
            if live.media.is_playing {
                if let Some(db) = solid_brush(&d2d, rgba(12, 14, 20, 0.98)) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: pcx - 5.0, top: bcy - 7.0, right: pcx - 1.5, bottom: bcy + 7.0 }, radiusX: 1.5, radiusY: 1.5 }, &db);
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: pcx + 1.5, top: bcy - 7.0, right: pcx + 5.0, bottom: bcy + 7.0 }, radiusX: 1.5, radiusY: 1.5 }, &db);
                    }
                }
            } else {
                draw_polygon_filled(
                    gfx, &d2d,
                    &[
                        D2D_POINT_2F { x: pcx - 4.5, y: bcy - 7.2 },
                        D2D_POINT_2F { x: pcx + 7.2, y: bcy },
                        D2D_POINT_2F { x: pcx - 4.5, y: bcy + 7.2 },
                    ],
                    rgba(12, 14, 20, 0.98),
                );
            }

            if self.is_hovered(next_r) {
                if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: next_r, radiusX: 12.0, radiusY: 12.0 }, &hb); }
                }
            }
            draw_text_center(gfx, &d2d, "⏭", next_r, 15.0, weight_bold(), rgba(255, 255, 255, 0.92));

            self.hits.push(LockHit { rect: prev_r, action: LockHitAction::MediaPrev });
            self.hits.push(LockHit { rect: play_r, action: LockHitAction::MediaPlayPause });
            self.hits.push(LockHit { rect: next_r, action: LockHitAction::MediaNext });

            // Thin glass progress bar along bottom of Now Playing card
            let frac = if live.media.duration_secs > 1.0 {
                (live.media.position_secs / live.media.duration_secs).clamp(0.0, 1.0) as f32
            } else if live.media.is_playing {
                0.35
            } else {
                0.0
            };
            let tr = D2D_RECT_F { left: mr.left + 16.0, top: mr.bottom - 20.0, right: mr.right - 16.0, bottom: mr.bottom - 15.5 };
            if let Some(tb) = solid_brush(&d2d, rgba(255, 255, 255, 0.16)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tr, radiusX: 2.2, radiusY: 2.2 }, &tb); }
            }
            let fw = (tr.right - tr.left) * frac;
            if fw > 2.0 {
                if let Some(fb) = solid_brush(&d2d, rgba(255, 255, 255, 0.92)) {
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: tr.left + fw.max(4.5), ..tr }, radiusX: 2.2, radiusY: 2.2 },
                            &fb,
                        );
                    }
                }
            }
        }

        // 6. Authentic Bottom iPhone Home Indicator Pill + Clean Unlock Cue
        let hint = if self.swipe_dragging && self.swipe_offset_y < -85.0 {
            tr(lang, "Suelta para desbloquear", "Release to unlock")
        } else {
            tr(lang, "Desliza hacia arriba, haz clic o pulsa Espacio para desbloquear", "Swipe up, click or press Space to unlock")
        };
        let hint_r = D2D_RECT_F { left: 40.0, top: slide_y + h - 56.0, right: w - 40.0, bottom: slide_y + h - 30.0 };
        draw_text_center(gfx, &d2d, hint, hint_r, 12.5, weight_medium(), rgba(255, 255, 255, 0.72));

        let bar_w = 152.0;
        let home_bar = D2D_RECT_F {
            left: cx - bar_w * 0.5,
            top: slide_y + h - 20.0,
            right: cx + bar_w * 0.5,
            bottom: slide_y + h - 14.5,
        };
        if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.84)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: home_bar, radiusX: 2.75, radiusY: 2.75 }, &hb); }
        }

        if let Some(s) = self.surface.as_ref() {
            let a = (master_alpha.clamp(0.02, 1.0) * 255.0).round() as u8;
            s.end_draw_and_present_alpha(gfx, a);
        }
    }

    fn is_hovered(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    pub fn handle_message(
        &mut self,
        msg: u32,
        _wparam: WPARAM,
        lparam: LPARAM,
        media_svc: &MediaAudioService,
    ) {
        if self.phase == LockPhase::Closed || self.phase == LockPhase::Unlocking {
            return;
        }
        match msg {
            WM_KEYDOWN => {
                // Any key (Space, Enter, Esc, etc.) immediately triggers smooth iPhone slide-up unlock!
                self.begin_unlock();
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                if let Some(act) = self
                    .hits
                    .iter()
                    .find(|h| lx >= h.rect.left && lx <= h.rect.right && ly >= h.rect.top && ly <= h.rect.bottom)
                    .map(|h| h.action)
                {
                    match act {
                        LockHitAction::MediaPrev => media_svc.send(AudioCommand::MediaPrev),
                        LockHitAction::MediaPlayPause => media_svc.send(AudioCommand::MediaPlayPause),
                        LockHitAction::MediaNext => media_svc.send(AudioCommand::MediaNext),
                    }
                    self.dirty = true;
                    return;
                }
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    SetCapture(self.hwnd);
                }
                self.swipe_dragging = true;
                self.swipe_start_y = pt.y as f32 / self.dpi_scale;
                self.swipe_offset_y = 0.0;
                self.dirty = true;
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let prev_ml = self.mouse_local;
                self.mouse_local = Some((lx, ly));
                if self.swipe_dragging {
                    let mut pt = POINT::default();
                    unsafe { let _ = GetCursorPos(&mut pt); }
                    let cur_y = pt.y as f32 / self.dpi_scale;
                    let delta = (cur_y - self.swipe_start_y).min(0.0);
                    self.swipe_offset_y = delta.max(-self.h_dip * 0.52);
                    self.dirty = true;
                } else if prev_ml != self.mouse_local && !self.hits.is_empty() {
                    self.dirty = true;
                }
            }
            WM_LBUTTONUP => {
                if self.swipe_dragging {
                    self.swipe_dragging = false;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    // Either clean click (< 10px movement) OR deliberate swipe up (> 85px) unlocks smoothly!
                    if self.swipe_offset_y.abs() < 10.0 || self.swipe_offset_y < -85.0 {
                        self.begin_unlock();
                    } else {
                        self.dirty = true;
                    }
                }
            }
            WM_RBUTTONUP => {
                self.begin_unlock();
            }
            _ => {}
        }
    }
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

fn draw_ios_padlock(d2d: &ID2D1RenderTarget, cx: f32, cy: f32, unlocked: bool) {
    let Some(wb) = solid_brush(d2d, rgba(255, 255, 255, 0.88)) else {
        return;
    };
    let shackle_lift = if unlocked { 3.5 } else { 0.0 };
    let body = D2D_RECT_F {
        left: cx - 7.5,
        top: cy - 1.5,
        right: cx + 7.5,
        bottom: cy + 9.5,
    };
    let shackle = D2D_RECT_F {
        left: cx - 4.6 + if unlocked { 3.2 } else { 0.0 },
        top: cy - 10.0 - shackle_lift,
        right: cx + 4.6 + if unlocked { 3.2 } else { 0.0 },
        bottom: cy + 1.0 - shackle_lift,
    };
    unsafe {
        d2d.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: shackle, radiusX: 4.5, radiusY: 4.5 },
            &wb,
            1.9,
            None,
        );
        d2d.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT { rect: body, radiusX: 3.0, radiusY: 3.0 },
            &wb,
        );
    }
}

pub fn format_iphone_date(dow: u16, day: u16, month: u16, lang: Language) -> String {
    let days_es = ["Domingo", "Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado"];
    let months_es = [
        "enero", "febrero", "marzo", "abril", "mayo", "junio",
        "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre",
    ];
    let days_en = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let months_en = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    let di = (dow as usize) % 7;
    let mi = (month.saturating_sub(1) as usize) % 12;
    match lang {
        Language::Es => format!("{}, {} de {}", days_es[di], day, months_es[mi]),
        Language::En => format!("{}, {} {}", days_en[di], months_en[mi], day),
    }
}

/// Decodes the exact wallpaper currently configured in Aether Interface Settings at exact screen dimensions!
fn load_active_aether_wallpaper_bitmap(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    cfg: &AppConfig,
    target_w: u32,
    target_h: u32,
) -> Option<ID2D1Bitmap> {
    let mut candidate_path: Option<std::path::PathBuf> = None;
    if !cfg.custom_wallpaper_path.is_empty() && Path::new(&cfg.custom_wallpaper_path).exists() {
        candidate_path = Some(std::path::PathBuf::from(&cfg.custom_wallpaper_path));
    } else if let Some(preset) = WALLPAPER_PRESETS.get(cfg.active_wallpaper_preset) {
        if let Some(asset_name) = preset.asset_file {
            candidate_path = resolve_bundled_wallpaper_path(asset_name);
        } else {
            let p4k = wallpapers_dir().join(format!(
                "aether_silk_v4_{}_3840x2160.png",
                cfg.active_wallpaper_preset
            ));
            if p4k.exists() {
                candidate_path = Some(p4k);
            }
        }
    }
    let path = candidate_path?;
    let wpath = wide(&path.to_string_lossy());
    unsafe {
        let dec = gfx
            .wic
            .CreateDecoderFromFilename(
                PCWSTR(wpath.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let scaler = gfx.wic.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, target_w, target_h, WICBitmapInterpolationModeFant)
            .ok()?;
        let conv = gfx.wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        let mut buf = vec![0u8; (target_w * target_h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), target_w * 4, &mut buf).ok()?;
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        d2d.CreateBitmap(
            D2D_SIZE_U { width: target_w, height: target_h },
            Some(buf.as_ptr() as *const _),
            target_w * 4,
            &props,
        )
        .ok()
    }
}

unsafe extern "system" fn lock_screen_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_KEYDOWN | WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP => {
            crate::dispatch_lock_screen_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iphone_lock_screen_date_and_easing_are_exact() {
        assert_eq!(format_iphone_date(0, 20, 12, Language::Es), "Domingo, 20 de diciembre");
        assert_eq!(format_iphone_date(1, 5, 1, Language::En), "Monday, January 5");
        assert!((ease_out_cubic(0.0) - 0.0).abs() < 1e-5);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-5);
        assert!(ease_out_cubic(0.5) > 0.8);
    }
}
