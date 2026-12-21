use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW, SetWindowPos,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, DockMaterial};
use crate::context_menu::{show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    draw_liquid_glass_rim, draw_soft_shadow, draw_text_center, draw_text_left,
    linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium, weight_semibold, wide,
    DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_control_center, draw_sf_moon, draw_sf_search, draw_sf_sparkle, draw_sf_windows_grid,
};
use crate::media_audio::{AudioCommand, LiveSystemState, MediaAudioService};
use crate::shared::{AppAction, PowerPlan};
use crate::shell::{get_dpi_scale, get_primary_monitor_rect, set_click_through};

const LEFT_BAR_CLASS: &str = "AetherMenuBarLeft26Wnd";
const RIGHT_BAR_CLASS: &str = "AetherMenuBarRight26Wnd";
const PILL_H: f32 = 30.0;
const PAD: f32 = 8.0;
const LEFT_W_DIP: f32 = 276.0;
const RIGHT_W_DIP: f32 = 262.0;

#[derive(Debug, Clone, Copy)]
enum BarHit {
    AetherMenu,
    WindowMenu,
    MissionControl,
    Telemetry,
    NightShiftQuick,
    Spotlight,
    ControlCenter,
    Clock,
}

/// Floating macOS 26 Tahoe Dual-Pill Top Menu Bar flanking the centered Dynamic Island!
/// - Left pill: Aether Prism menu · Active App · Window Snap menu · Mission Control button.
/// - Right pill: Live Ping/CPU badge · Spotlight · Control Center · Clock.
/// - Smart Auto-Hide: automatically slides away when ANY window is maximized or overlaps the top strip,
///   and SW_HIDEs completely in fullscreen games so it NEVER blocks tabs, title bars, or gameplay!
pub struct MenuBarWindow {
    pub left_hwnd: HWND,
    pub right_hwnd: HWND,
    left_surface: Option<DCompSurface>,
    right_surface: Option<DCompSurface>,
    dpi_scale: f32,
    left_x: i32,
    right_x: i32,
    base_y: i32,
    lw_px: u32,
    rw_px: u32,
    h_px: u32,

    pub visible: bool,
    hidden_for_fs: bool,
    slid_hidden: bool,
    hide_progress: f32, // 0.0 = shown, 1.0 = tucked above top screen edge
    reveal_until: Option<Instant>,
    last_frame: Instant,

    active_app: String,
    last_minute: u16,
    last_metric_key: (u8, i32, u8),
    left_mouse: Option<(f32, f32)>,
    right_mouse: Option<(f32, f32)>,
    left_hits: Vec<(D2D_RECT_F, BarHit)>,
    right_hits: Vec<(D2D_RECT_F, BarHit)>,
    left_dirty: bool,
    right_dirty: bool,
}

impl MenuBarWindow {
    pub fn new(cfg: &AppConfig) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let lcls = wide(LEFT_BAR_CLASS);
            let wc1 = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(menu_bar_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(lcls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc1);

            let rcls = wide(RIGHT_BAR_CLASS);
            let wc2 = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(menu_bar_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(rcls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc2);

            let mon = get_primary_monitor_rect();
            let left_hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(lcls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left + 8,
                mon.top + 4,
                (LEFT_W_DIP + PAD * 2.0) as i32,
                (PILL_H + PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let right_hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(rcls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.right - 260,
                mon.top + 4,
                (RIGHT_W_DIP + PAD * 2.0) as i32,
                (PILL_H + PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;

            let dpi = get_dpi_scale(left_hwnd);
            let mut this = Self {
                left_hwnd,
                right_hwnd,
                left_surface: None,
                right_surface: None,
                dpi_scale: dpi,
                left_x: mon.left + 8,
                right_x: mon.right - 260,
                base_y: mon.top + 2,
                lw_px: 0,
                rw_px: 0,
                h_px: 0,
                visible: cfg.show_menu_bar,
                hidden_for_fs: false,
                slid_hidden: false,
                hide_progress: 0.0,
                reveal_until: None,
                last_frame: Instant::now(),
                active_app: "Finder".to_string(),
                last_minute: 99,
                last_metric_key: (255, -1, 255),
                left_mouse: None,
                right_mouse: None,
                left_hits: Vec::new(),
                right_hits: Vec::new(),
                left_dirty: true,
                right_dirty: true,
            };
            this.reposition(cfg);
            if cfg.show_menu_bar {
                let _ = ShowWindow(left_hwnd, SW_SHOWNOACTIVATE);
                let _ = ShowWindow(right_hwnd, SW_SHOWNOACTIVATE);
            } else {
                let _ = ShowWindow(left_hwnd, SW_HIDE);
                let _ = ShowWindow(right_hwnd, SW_HIDE);
            }
            Ok(this)
        }
    }

    pub fn is_animating(&self) -> bool {
        self.visible && !self.hidden_for_fs && self.hide_progress > 0.01 && self.hide_progress < 0.99
    }

    pub fn mark_dirty(&mut self) {
        self.left_dirty = true;
        self.right_dirty = true;
    }

    pub fn sync_config(&mut self, cfg: &AppConfig) {
        let want = cfg.show_menu_bar;
        if want != self.visible {
            self.visible = want;
            if !want {
                self.left_surface = None;
                self.right_surface = None;
                unsafe {
                    let _ = ShowWindow(self.left_hwnd, SW_HIDE);
                    let _ = ShowWindow(self.right_hwnd, SW_HIDE);
                }
            } else if !self.hidden_for_fs {
                unsafe {
                    let _ = ShowWindow(self.left_hwnd, SW_SHOWNOACTIVATE);
                    let _ = ShowWindow(self.right_hwnd, SW_SHOWNOACTIVATE);
                }
            }
        }
        self.reposition(cfg);
        self.mark_dirty();
    }

    pub fn reposition(&mut self, cfg: &AppConfig) {
        let mon = get_primary_monitor_rect();
        let dpi = get_dpi_scale(self.left_hwnd);
        self.dpi_scale = dpi;
        let lw_px = ((LEFT_W_DIP + PAD * 2.0) * dpi).round() as u32;
        let rw_px = ((RIGHT_W_DIP + PAD * 2.0) * dpi).round() as u32;
        let h_px = ((PILL_H + PAD * 2.0) * dpi).round() as u32;
        let top_y = mon.top + ((cfg.island_top_margin.max(6) as f32 - PAD + 2.0).max(0.0) * dpi).round() as i32;
        let lx = mon.left + (6.0 * dpi).round() as i32;
        let rx = mon.right - rw_px as i32 - (6.0 * dpi).round() as i32;

        self.left_x = lx;
        self.right_x = rx;
        self.base_y = top_y;
        self.lw_px = lw_px;
        self.rw_px = rw_px;
        self.h_px = h_px;

        if let Some(s) = self.left_surface.as_mut() {
            let _ = s.resize_if_needed(lw_px, h_px, dpi);
        }
        if let Some(s) = self.right_surface.as_mut() {
            let _ = s.resize_if_needed(rw_px, h_px, dpi);
        }
        let show_flag = if self.visible && !self.hidden_for_fs {
            SWP_SHOWWINDOW
        } else {
            Default::default()
        };
        unsafe {
            let _ = SetWindowPos(self.left_hwnd, HWND_TOPMOST, lx, top_y, lw_px as i32, h_px as i32, SWP_NOACTIVATE | show_flag);
            let _ = SetWindowPos(self.right_hwnd, HWND_TOPMOST, rx, top_y, rw_px as i32, h_px as i32, SWP_NOACTIVATE | show_flag);
        }
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        active_app: &str,
        overlap_top: bool,
        is_true_fullscreen: bool,
    ) {
        if !self.visible {
            return;
        }
        if is_true_fullscreen != self.hidden_for_fs {
            self.hidden_for_fs = is_true_fullscreen;
            let cmd = if self.hidden_for_fs { SW_HIDE } else { SW_SHOWNOACTIVATE };
            unsafe {
                let _ = ShowWindow(self.left_hwnd, cmd);
                let _ = ShowWindow(self.right_hwnd, cmd);
            }
            if !self.hidden_for_fs {
                self.mark_dirty();
            }
        }
        if self.hidden_for_fs {
            return;
        }

        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.033);
        self.last_frame = now;

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let mon = get_primary_monitor_rect();
        // Top-left or top-right edge touch reveals auto-hidden menu bar smoothly
        let near_top_flanks = pt.y <= mon.top + 4
            && ((pt.x >= mon.left && pt.x <= mon.left + self.lw_px as i32 + 24)
                || (pt.x >= mon.right - self.rw_px as i32 - 24 && pt.x <= mon.right));
        let in_left = pt.x >= self.left_x
            && pt.x <= self.left_x + self.lw_px as i32
            && pt.y >= self.base_y
            && pt.y <= self.base_y + self.h_px as i32;
        let in_right = pt.x >= self.right_x
            && pt.x <= self.right_x + self.rw_px as i32
            && pt.y >= self.base_y
            && pt.y <= self.base_y + self.h_px as i32;

        if near_top_flanks || (self.hide_progress < 0.5 && (in_left || in_right)) {
            self.reveal_until = Some(now + Duration::from_millis(650));
        }
        let revealed = self.reveal_until.map(|t| now < t).unwrap_or(false);
        let want_hide = overlap_top && !revealed;
        let target_h = if want_hide { 1.0f32 } else { 0.0f32 };

        let mut moved = false;
        let diff = target_h - self.hide_progress;
        if diff.abs() > 0.004 {
            self.hide_progress += diff * (1.0 - (-22.0 * dt).exp());
            if (target_h - self.hide_progress).abs() <= 0.004 {
                self.hide_progress = target_h;
            }
            moved = true;
        }
        let ct = self.hide_progress > 0.65;
        set_click_through(self.left_hwnd, ct);
        set_click_through(self.right_hwnd, ct);

        let want_slid_hide = self.hide_progress >= 0.99;
        if want_slid_hide != self.slid_hidden {
            self.slid_hidden = want_slid_hide;
            let cmd = if self.slid_hidden { SW_HIDE } else { SW_SHOWNOACTIVATE };
            unsafe {
                let _ = ShowWindow(self.left_hwnd, cmd);
                let _ = ShowWindow(self.right_hwnd, cmd);
            }
            if !self.slid_hidden {
                self.mark_dirty();
            }
        }
        if self.slid_hidden {
            return;
        }

        if !in_left && self.left_mouse.is_some() {
            self.left_mouse = None;
            self.left_dirty = true;
        }
        if !in_right && self.right_mouse.is_some() {
            self.right_mouse = None;
            self.right_dirty = true;
        }

        if self.active_app != active_app {
            self.active_app = active_app.to_string();
            self.left_dirty = true;
        }
        let lt = unsafe { GetLocalTime() };
        let flags: u8 = (if cfg.night_shift_enabled { 1 } else { 0 })
            | (if cfg.dnd_enabled { 2 } else { 0 })
            | (if cfg.block_win_key_in_games { 4 } else { 0 });
        let metric_key = (
            live.telemetry.sys_cpu_pct.round() as u8,
            live.telemetry
                .gpu_temp_c
                .map(|t| 1000 + t as i32)
                .unwrap_or_else(|| live.telemetry.net_ping_ms.map(|p| p as i32).unwrap_or(-1)),
            flags,
        );
        if lt.wMinute != self.last_minute || metric_key != self.last_metric_key {
            self.last_minute = lt.wMinute;
            self.last_metric_key = metric_key;
            self.right_dirty = true;
        }

        let slide_px = (self.hide_progress * (PILL_H + PAD * 2.0 + 14.0) * self.dpi_scale).round() as i32;
        let alpha_u8 = ((1.0 - self.hide_progress).clamp(0.0, 1.0) * 255.0).round() as u8;
        let cur_y = self.base_y - slide_px;

        if self.left_dirty {
            self.left_dirty = false;
            self.render_left(gfx, cfg, cur_y, alpha_u8);
        } else if moved {
            if let Some(s) = self.left_surface.as_ref() {
                s.present_cached_pos_alpha(self.left_x, cur_y, alpha_u8);
            }
        }

        if self.right_dirty {
            self.right_dirty = false;
            self.render_right(gfx, cfg, live, lt, cur_y, alpha_u8);
        } else if moved {
            if let Some(s) = self.right_surface.as_ref() {
                s.present_cached_pos_alpha(self.right_x, cur_y, alpha_u8);
            }
        }
    }

    fn draw_pill_shell(
        &self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        pill: D2D_RECT_F,
        cfg: &AppConfig,
    ) -> (
        windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    ) {
        let rad = PILL_H * 0.5;
        let light = cfg.dock_material == DockMaterial::FrostLight;
        draw_soft_shadow(d2d, pill, rad, 6.0, 2.5, 0.40);
        let (c0, c1) = match cfg.dock_material {
            DockMaterial::LiquidGlass => (rgba(20, 24, 38, 0.92), rgba(10, 12, 20, 0.96)),
            DockMaterial::Obsidian => (rgba(12, 13, 18, 0.95), rgba(6, 7, 10, 0.98)),
            DockMaterial::FrostLight => (rgba(246, 248, 255, 0.90), rgba(226, 232, 245, 0.94)),
        };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: pill.left, y: pill.top },
            D2D_POINT_2F { x: pill.left, y: pill.bottom },
            c0,
            c1,
        ) {
            unsafe {
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pill, radiusX: rad, radiusY: rad }, &bg);
            }
        }
        draw_liquid_glass_rim(
            d2d,
            pill,
            rad,
            if light { 0.65 } else { 0.34 },
            if light { 0.25 } else { 0.10 },
            if light { 0.32 } else { 0.18 },
            0.95,
        );
        let fg = if light { rgba(18, 20, 30, 0.94) } else { rgba(255, 255, 255, 0.94) };
        let fg_sub = if light { rgba(18, 20, 30, 0.56) } else { rgba(255, 255, 255, 0.62) };
        (fg, fg_sub)
    }

    fn is_hov(mouse: Option<(f32, f32)>, r: D2D_RECT_F) -> bool {
        mouse
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    fn render_left(&mut self, gfx: &mut GfxContext, cfg: &AppConfig, cur_y: i32, alpha: u8) {
        if self.left_surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.left_hwnd, self.lw_px, self.h_px, self.dpi_scale) {
                self.left_surface = Some(s);
            } else {
                return;
            }
        }
        self.left_hits.clear();
        let d2d = {
            let s = self.left_surface.as_ref().unwrap();
            s.begin_draw();
            s.d2d.clone()
        };

        let pill = D2D_RECT_F { left: PAD, top: PAD, right: PAD + LEFT_W_DIP, bottom: PAD + PILL_H };
        let (fg, fg_sub) = self.draw_pill_shell(&d2d, pill, cfg);
        let [ar, ag, ab] = cfg.accent_rgb();
        let lang = cfg.language;
        let cy = (pill.top + pill.bottom) * 0.5;

        // 1. Aether Prism Logo button (macOS Apple Menu equivalent!)
        let logo_r = D2D_RECT_F { left: pill.left + 5.0, top: pill.top + 3.0, right: pill.left + 33.0, bottom: pill.bottom - 3.0 };
        if Self::is_hov(self.left_mouse, logo_r) {
            if let Some(hb) = solid_brush(&d2d, rgba(ar, ag, ab, 0.28)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: logo_r, radiusX: 11.0, radiusY: 11.0 }, &hb); }
            }
        }
        let lcx = (logo_r.left + logo_r.right) * 0.5;
        if let Some(gb) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: lcx - 7.0, y: cy - 7.0 },
            D2D_POINT_2F { x: lcx + 7.0, y: cy + 7.0 },
            rgba(ar, ag, ab, 1.0),
            rgba(182, 92, 255, 1.0),
        ) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: lcx, y: cy }, radiusX: 8.5, radiusY: 8.5 }, &gb);
            }
        }
        draw_sf_sparkle(gfx, &d2d, lcx, cy, 10.0, rgba(255, 255, 255, 0.98));
        self.left_hits.push((logo_r, BarHit::AetherMenu));

        // 2. Active Foreground App bold title
        let app_r = D2D_RECT_F { left: logo_r.right + 4.0, top: pill.top, right: pill.left + 148.0, bottom: pill.bottom };
        let app_lbl: String = if self.active_app.chars().count() > 14 {
            format!("{}…", self.active_app.chars().take(13).collect::<String>())
        } else {
            self.active_app.clone()
        };
        draw_text_left(gfx, &d2d, &app_lbl, app_r, 11.8, weight_bold(), fg);

        // Subtle vertical glass hairline between active app and Window/Mission Control tools
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: pill.left + 148.5, y: pill.top + 7.5 },
                    D2D_POINT_2F { x: pill.left + 148.5, y: pill.bottom - 7.5 },
                    &dv,
                    0.85,
                    None,
                );
            }
        }

        // 3. `Ventana` quick snap menu button
        let win_r = D2D_RECT_F { left: pill.left + 150.0, top: pill.top + 3.0, right: pill.left + 216.0, bottom: pill.bottom - 3.0 };
        if Self::is_hov(self.left_mouse, win_r) {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.12)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: win_r, radiusX: 10.0, radiusY: 10.0 }, &hb); }
            }
        }
        draw_text_center(gfx, &d2d, tr(lang, "Ventana", "Window"), win_r, 11.2, weight_medium(), fg_sub);
        self.left_hits.push((win_r, BarHit::WindowMenu));

        // 4. Mission Control Exposé button (`draw_sf_windows_grid`!)
        let mc_r = D2D_RECT_F { left: win_r.right + 4.0, top: pill.top + 3.0, right: pill.right - 6.0, bottom: pill.bottom - 3.0 };
        let mc_hov = Self::is_hov(self.left_mouse, mc_r);
        if mc_hov {
            if let Some(hb) = solid_brush(&d2d, rgba(ar, ag, ab, 0.26)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mc_r, radiusX: 10.0, radiusY: 10.0 }, &hb); }
            }
        }
        draw_sf_windows_grid(
            &d2d,
            (mc_r.left + mc_r.right) * 0.5,
            cy,
            14.5,
            if mc_hov { rgba(ar, ag, ab, 1.0) } else { fg },
        );
        self.left_hits.push((mc_r, BarHit::MissionControl));

        if let Some(s) = self.left_surface.as_ref() {
            unsafe { let _ = s.d2d.EndDraw(None, None); }
            s.present_cached_pos_alpha(self.left_x, cur_y, alpha);
        }
    }

    fn render_right(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        lt: windows::Win32::Foundation::SYSTEMTIME,
        cur_y: i32,
        alpha: u8,
    ) {
        if self.right_surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.right_hwnd, self.rw_px, self.h_px, self.dpi_scale) {
                self.right_surface = Some(s);
            } else {
                return;
            }
        }
        self.right_hits.clear();
        let d2d = {
            let s = self.right_surface.as_ref().unwrap();
            s.begin_draw();
            s.d2d.clone()
        };

        let pill = D2D_RECT_F { left: PAD, top: PAD, right: PAD + RIGHT_W_DIP, bottom: PAD + PILL_H };
        let (fg, fg_sub) = self.draw_pill_shell(&d2d, pill, cfg);
        let [ar, ag, ab] = cfg.accent_rgb();
        let cy = (pill.top + pill.bottom) * 0.5;

        // 1. Compact Live GPU °C / Ping / CPU pill
        let tel_r = D2D_RECT_F { left: pill.left + 8.0, top: pill.top + 3.0, right: pill.left + 90.0, bottom: pill.bottom - 3.0 };
        let (tel_txt, tel_col) = if let (Some(u), Some(tc)) = (live.telemetry.gpu_util_pct, live.telemetry.gpu_temp_c) {
            let col = if tc <= 62 {
                rgba(48, 209, 88, 0.96)
            } else if tc <= 78 {
                rgba(255, 159, 10, 0.96)
            } else {
                rgba(255, 69, 58, 0.96)
            };
            (format!("GPU {}% · {}°", u, tc), col)
        } else if let Some(ms) = live.telemetry.net_ping_ms {
            let col = if ms <= 45 {
                rgba(48, 209, 88, 0.96)
            } else if ms <= 95 {
                rgba(255, 159, 10, 0.96)
            } else {
                rgba(255, 69, 58, 0.96)
            };
            (format!("{}ms · {:.0}%", ms, live.telemetry.sys_cpu_pct), col)
        } else {
            (format!("CPU {:.0}%", live.telemetry.sys_cpu_pct), fg_sub)
        };
        draw_text_center(gfx, &d2d, &tel_txt, tel_r, 10.2, weight_semibold(), tel_col);
        self.right_hits.push((tel_r, BarHit::Telemetry));

        // Subtle vertical glass hairline between telemetry and quick action tools
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: tel_r.right + 1.5, y: pill.top + 7.5 },
                    D2D_POINT_2F { x: tel_r.right + 1.5, y: pill.bottom - 7.5 },
                    &dv,
                    0.85,
                    None,
                );
            }
        }

        // 2. Live Mode Quick Icon (Night Shift amber moon / DND violet moon / subtle quick toggle)
        let ns_r = D2D_RECT_F { left: tel_r.right + 4.0, top: pill.top + 3.0, right: tel_r.right + 30.0, bottom: pill.bottom - 3.0 };
        let ns_hov = Self::is_hov(self.right_mouse, ns_r);
        if cfg.night_shift_enabled {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 168, 52, if ns_hov { 0.36 } else { 0.22 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ns_r, radiusX: 9.0, radiusY: 9.0 }, &hb); }
            }
        } else if cfg.dnd_enabled {
            if let Some(hb) = solid_brush(&d2d, rgba(138, 92, 255, if ns_hov { 0.36 } else { 0.22 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ns_r, radiusX: 9.0, radiusY: 9.0 }, &hb); }
            }
        } else if ns_hov {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ns_r, radiusX: 9.0, radiusY: 9.0 }, &hb); }
            }
        }
        let moon_col = if cfg.night_shift_enabled {
            rgba(255, 184, 72, 1.0)
        } else if cfg.dnd_enabled {
            rgba(182, 142, 255, 1.0)
        } else {
            fg_sub
        };
        draw_sf_moon(gfx, &d2d, (ns_r.left + ns_r.right) * 0.5, cy, 13.0, moon_col);
        self.right_hits.push((ns_r, BarHit::NightShiftQuick));

        // 3. Spotlight magnifying glass vector button
        let sp_r = D2D_RECT_F { left: ns_r.right + 3.0, top: pill.top + 3.0, right: ns_r.right + 31.0, bottom: pill.bottom - 3.0 };
        let sp_hov = Self::is_hov(self.right_mouse, sp_r);
        if sp_hov {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sp_r, radiusX: 9.0, radiusY: 9.0 }, &hb); }
            }
        }
        draw_sf_search(gfx, &d2d, (sp_r.left + sp_r.right) * 0.5, cy, 13.5, if sp_hov { rgba(ar, ag, ab, 1.0) } else { fg });
        self.right_hits.push((sp_r, BarHit::Spotlight));

        // 4. Control Center dual-toggle vector button (with subtle emerald dot when Game Mode ON!)
        let cc_r = D2D_RECT_F { left: sp_r.right + 3.0, top: pill.top + 3.0, right: sp_r.right + 31.0, bottom: pill.bottom - 3.0 };
        let cc_hov = Self::is_hov(self.right_mouse, cc_r);
        if cc_hov {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cc_r, radiusX: 9.0, radiusY: 9.0 }, &hb); }
            }
        }
        draw_sf_control_center(&d2d, (cc_r.left + cc_r.right) * 0.5, cy, 14.5, if cc_hov { rgba(ar, ag, ab, 1.0) } else { fg });
        if cfg.block_win_key_in_games {
            if let Some(dot) = solid_brush(&d2d, rgba(48, 209, 88, 0.98)) {
                unsafe {
                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cc_r.right - 4.5, y: cc_r.top + 4.5 }, radiusX: 2.3, radiusY: 2.3 }, &dot);
                }
            }
        }
        self.right_hits.push((cc_r, BarHit::ControlCenter));

        // 4. Crisp Clock pill
        let clk_r = D2D_RECT_F { left: cc_r.right + 4.0, top: pill.top + 3.0, right: pill.right - 8.0, bottom: pill.bottom - 3.0 };
        if Self::is_hov(self.right_mouse, clk_r) {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.10)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: clk_r, radiusX: 10.0, radiusY: 10.0 }, &hb); }
            }
        }
        draw_text_center(
            gfx,
            &d2d,
            &format!("{:02}:{:02}", lt.wHour, lt.wMinute),
            clk_r,
            12.0,
            weight_bold(),
            fg,
        );
        self.right_hits.push((clk_r, BarHit::Clock));

        if let Some(s) = self.right_surface.as_ref() {
            unsafe { let _ = s.d2d.EndDraw(None, None); }
            s.present_cached_pos_alpha(self.right_x, cur_y, alpha);
        }
    }

    pub fn handle_message(
        &mut self,
        gfx: &mut GfxContext,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        cfg: &AppConfig,
        live: &LiveSystemState,
        media_svc: &MediaAudioService,
        actions: &mut Vec<AppAction>,
    ) {
        let is_left = hwnd == self.left_hwnd;
        let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
        let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;

        match msg {
            WM_MOUSEMOVE => {
                if is_left {
                    self.left_mouse = Some((lx, ly));
                    self.left_dirty = true;
                } else {
                    self.right_mouse = Some((lx, ly));
                    self.right_dirty = true;
                }
            }
            WM_MOUSEWHEEL => {
                if !is_left {
                    let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
                    let next = menu_bar_wheel_volume(live.master_volume, delta);
                    media_svc.send(AudioCommand::SetMasterVolume(next));
                }
            }
            WM_MBUTTONDOWN => {
                if !is_left {
                    media_svc.send(AudioCommand::ToggleMasterMute);
                }
            }
            WM_LBUTTONDOWN => {
                let list = if is_left { &self.left_hits } else { &self.right_hits };
                let hit = list
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| *h);
                let Some(act) = hit else { return };
                let lang = cfg.language;
                let anchor_y = self.base_y + self.h_px as i32;
                match act {
                    BarHit::AetherMenu => {
                        let items = vec![
                            GlassMenuItem::item(1, tr(lang, "Ajustes de Aether Pro...", "Aether Pro Settings...")).with_shortcut("Ctrl+Alt+S"),
                            GlassMenuItem::item(2, "Mission Control (Exposé)").with_shortcut("Ctrl+Alt+M"),
                            GlassMenuItem::item(3, tr(lang, "Centro de Control iOS 26", "iOS 26 Control Center")).with_shortcut("Ctrl+Alt+N"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::checked(7, tr(lang, "Luz Nocturna (Night Shift)", "Night Shift (Warm Display)"), cfg.night_shift_enabled),
                            GlassMenuItem::checked(8, tr(lang, "Modo No Molestar (Enfoque)", "Do Not Disturb Focus"), cfg.dnd_enabled),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(9, tr(lang, "Energía: Alto Rendimiento", "Power: High Performance")),
                            GlassMenuItem::item(10, tr(lang, "Energía: Equilibrado", "Power: Balanced")),
                            GlassMenuItem::item(11, tr(lang, "Energía: Ahorro", "Power: Power Saver")),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(4, tr(lang, "Bloquear pantalla (iOS 26)", "Lock Screen (iOS 26)")).with_shortcut("Ctrl+Alt+L"),
                            GlassMenuItem::item(5, tr(lang, "Opciones de Energía...", "Power Options...")),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(6, tr(lang, "Salir y restaurar Windows", "Quit & Restore Windows")).destructive(),
                        ];
                        if let Some(cmd) = show_glass_context_menu(
                            gfx,
                            POINT { x: self.left_x + (PAD * self.dpi_scale) as i32, y: anchor_y },
                            cfg.accent_rgb(),
                            &items,
                        ) {
                            match cmd {
                                1 => actions.push(AppAction::OpenSettings),
                                2 => actions.push(AppAction::ToggleMissionControl),
                                3 => actions.push(AppAction::ToggleControlCenter),
                                4 => actions.push(AppAction::LockPc),
                                5 => actions.push(AppAction::OpenPowerDialog),
                                6 => actions.push(AppAction::QuitAndRestore),
                                7 => actions.push(AppAction::ToggleNightShift),
                                8 => actions.push(AppAction::ToggleDoNotDisturb),
                                9 => actions.push(AppAction::SetPowerPlan(PowerPlan::HighPerformance)),
                                10 => actions.push(AppAction::SetPowerPlan(PowerPlan::Balanced)),
                                11 => actions.push(AppAction::SetPowerPlan(PowerPlan::PowerSaver)),
                                _ => {}
                            }
                        }
                    }
                    BarHit::WindowMenu => {
                        let items = vec![
                            GlassMenuItem::item(1, tr(lang, "Mitad Izquierda", "Tile Left Half")).with_shortcut("Ctrl+Alt+←"),
                            GlassMenuItem::item(2, tr(lang, "Mitad Derecha", "Tile Right Half")).with_shortcut("Ctrl+Alt+→"),
                            GlassMenuItem::item(3, tr(lang, "Maximizar Ventana", "Maximize Window")).with_shortcut("Ctrl+Alt+↑"),
                            GlassMenuItem::item(4, tr(lang, "Centrada Estudio", "Centered Studio")).with_shortcut("Ctrl+Alt+↓"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(6, tr(lang, "Tercio Izquierdo (1/3)", "Left Third (1/3)")),
                            GlassMenuItem::item(7, tr(lang, "Tercio Central (1/3)", "Center Third (1/3)")),
                            GlassMenuItem::item(8, tr(lang, "Tercio Derecho (1/3)", "Right Third (1/3)")),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(9, tr(lang, "Cuarto Sup. Izq. (1/4)", "Top-Left Quarter (1/4)")),
                            GlassMenuItem::item(10, tr(lang, "Cuarto Sup. Der. (1/4)", "Top-Right Quarter (1/4)")),
                            GlassMenuItem::item(11, tr(lang, "Cuarto Inf. Izq. (1/4)", "Bottom-Left Quarter (1/4)")),
                            GlassMenuItem::item(12, tr(lang, "Cuarto Inf. Der. (1/4)", "Bottom-Right Quarter (1/4)")),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(5, "Mission Control (Exposé)").with_shortcut("Ctrl+Alt+M"),
                        ];
                        if let Some(cmd) = show_glass_context_menu(
                            gfx,
                            POINT { x: self.left_x + (152.0 * self.dpi_scale) as i32, y: anchor_y },
                            cfg.accent_rgb(),
                            &items,
                        ) {
                            match cmd {
                                1 => actions.push(AppAction::SnapWindow(0)),
                                2 => actions.push(AppAction::SnapWindow(1)),
                                3 => actions.push(AppAction::SnapWindow(2)),
                                4 => actions.push(AppAction::SnapWindow(3)),
                                5 => actions.push(AppAction::ToggleMissionControl),
                                6 => actions.push(AppAction::SnapWindow(4)),
                                7 => actions.push(AppAction::SnapWindow(5)),
                                8 => actions.push(AppAction::SnapWindow(6)),
                                9 => actions.push(AppAction::SnapWindow(7)),
                                10 => actions.push(AppAction::SnapWindow(8)),
                                11 => actions.push(AppAction::SnapWindow(9)),
                                12 => actions.push(AppAction::SnapWindow(10)),
                                _ => {}
                            }
                        }
                    }
                    BarHit::MissionControl => actions.push(AppAction::ToggleMissionControl),
                    BarHit::Telemetry => actions.push(AppAction::OpenSettingsTab(3)),
                    BarHit::NightShiftQuick => {
                        if cfg.dnd_enabled && !cfg.night_shift_enabled {
                            actions.push(AppAction::ToggleDoNotDisturb);
                        } else {
                            actions.push(AppAction::ToggleNightShift);
                        }
                    }
                    BarHit::Spotlight => actions.push(AppAction::OpenSpotlight),
                    BarHit::ControlCenter => actions.push(AppAction::ToggleControlCenter),
                    BarHit::Clock => actions.push(AppAction::ToggleExpandIsland),
                }
            }
            _ => {}
        }
    }
}

fn menu_bar_wheel_volume(current: f32, wheel_delta: i32) -> f32 {
    let step = if wheel_delta > 0 { 0.05 } else if wheel_delta < 0 { -0.05 } else { 0.0 };
    (current + step).clamp(0.0, 1.0)
}

unsafe extern "system" fn menu_bar_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL => {
            crate::dispatch_menu_bar_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_pills_leave_ample_center_space_for_dynamic_island() {
        // Even on 1280px laptop screens, left + right floating pills must leave >520px
        // in the middle so the expanded Dynamic Island (460px) never overlaps them.
        let total_pills = LEFT_W_DIP + RIGHT_W_DIP + PAD * 4.0 + 16.0;
        assert!(1280.0 - total_pills > 520.0, "Remaining center gap: {}", 1280.0 - total_pills);
        assert!(PILL_H >= 28.0 && PILL_H <= 36.0);
    }

    #[test]
    fn menu_bar_wheel_volume_steps_and_clamps_smoothly() {
        assert!((menu_bar_wheel_volume(0.50, 120) - 0.55).abs() < 1e-6);
        assert!((menu_bar_wheel_volume(0.50, -120) - 0.45).abs() < 1e-6);
        assert!((menu_bar_wheel_volume(0.98, 120) - 1.0).abs() < 1e-6);
        assert!((menu_bar_wheel_volume(0.02, -120) - 0.0).abs() < 1e-6);
    }
}
