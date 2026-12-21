use std::collections::HashMap;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_NOTOPMOST,
    HWND_TOP, HWND_TOPMOST, IDC_ARROW, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
    WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_LAYERED,
    WS_POPUP,
};

use crate::config::{
    tr, AccentTheme, AppConfig, CustomPin, DockMaterial, IconTint, Language, LockClockStyle,
    ReminderItem, WidgetKind, WidgetSize, WidgetStyle,
};
use crate::gfx::{
    accent_contrast_fg, draw_cover_squircle_bitmap, draw_liquid_glass_rim, draw_soft_glow_ellipse,
    draw_soft_shadow, draw_text_aligned, draw_text_center, draw_text_left, draw_text_right,
    linear_gradient_brush, open_file_dialog, rgba, solid_brush, weight_bold, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{draw_sf_gamepad, draw_sf_mic, draw_sf_moon, draw_sf_sparkle, draw_sf_speaker};
use crate::media_audio::LiveSystemState;
use crate::shared::AppAction;
use crate::shell::{
    get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect, launch_path,
    read_clipboard_text,
};
use crate::updater::{UpdateStatus, CURRENT_VERSION, DEFAULT_UPDATE_FEED_URL};
use crate::wallpapers::{load_wallpaper_thumb_bitmap, WALLPAPER_PRESETS};

const SETTINGS_CLASS: &str = "AetherSettingsWnd";
const WIN_W_DIP: f32 = 936.0;
const WIN_H_DIP: f32 = 752.0;
const PAD_SHADOW: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Dock,
    Island,
    Widgets,
    Wallpapers,
    Updates,
}

impl SettingsTab {
    fn index(self) -> usize {
        match self {
            SettingsTab::General => 0,
            SettingsTab::Dock => 1,
            SettingsTab::Island => 2,
            SettingsTab::Widgets => 3,
            SettingsTab::Wallpapers => 4,
            SettingsTab::Updates => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextFieldId {
    WeatherCity,
    StockTickers,
    NewReminder,
    UpdateFeedUrl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    DockIconSize,
    DockMag,
    IslandMargin,
    CursorScale,
    NightShiftStrength,
}

#[derive(Debug, Clone)]
enum ControlAction {
    Close,
    Tab(SettingsTab),
    SetLang(Language),
    ToggleHideTaskbar,
    ToggleMacStartMenu,
    ToggleMacAltTab,
    ToggleAltTabLivePreviews,
    ToggleBlockWinInGames,
    ToggleCustomDesktopMenu,
    ToggleMacDesktopIcons,
    ToggleMacosCursor,
    ToggleStartWithWindows,
    ToggleHotCorners,
    CycleHotCorner(u8),
    ApplyQuickProfile(u8),
    OpenControlCenter,
    SetAccentTheme(AccentTheme),
    OpenSpotlight,
    StartColorPicker,
    OpenConfigFolder,
    ExportConfig,
    ImportConfig,
    ResetAllDefaults,
    CopyDiagnostics,
    QuitAndRestore,

    ToggleShowDock,
    ToggleTrayCapsule,
    ToggleDockHoverPreviews,
    ToggleDodgeWindows,
    ToggleAlwaysAutoHide,
    ToggleSyncPins,
    ToggleDockSpotlight,
    ToggleDockDownloads,
    ToggleDockTrash,
    ToggleMacAppIcons,
    ToggleSnapZones,
    SetDesktopIconScale(f32),
    SetDockMaterial(DockMaterial),
    Slider(SliderKind, D2D_RECT_F),
    SetIconTint(IconTint),
    AddCustomApp,

    ToggleShowIsland,
    ToggleShowMenuBar,
    ToggleShowOsdHud,
    ToggleIslandHover,
    ToggleIslandScrollVol,
    ToggleIslandCharging,
    ToggleSiriEnabled,
    ToggleSiriWakeWord,
    SetSiriSensitivity(u8),
    ToggleSiriVoiceReply,
    TriggerSiriNow,
    StartTimer(u64),

    ToggleShowWidgets,
    ToggleWidgetsLocked,
    ToggleFahrenheit,
    CycleWidgetOpacity,
    SetWidgetStyle(WidgetStyle),
    ToggleWidgetKind(WidgetKind),
    SetWidgetSize(WidgetKind, WidgetSize),
    ApplyWidgetPreset(usize),
    FocusField(TextFieldId),
    SubmitField(TextFieldId),
    ClearDoneReminders,
    ResetWidgets,
    PickPhoto,

    ApplyWallpaper(usize),
    ImportWallpaper,
    ToggleNightShift,
    ToggleIphoneLock,
    SetLockClockStyle(LockClockStyle),
    CycleLockIdle,
    TriggerLockNow,

    ToggleAutoUpdates,
    CheckUpdates,
    InstallUpdate,
    ResetUpdateUrl,
    OpenInstallFolder,
}

struct HitItem {
    rect: D2D_RECT_F,
    action: ControlAction,
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    x_px: i32,
    y_px: i32,
    pub visible: bool,
    pub tab: SettingsTab,

    mouse_local: Option<(f32, f32)>,
    last_hovered_idx: Option<usize>,
    dragging_win: bool,
    drag_off_x: i32,
    drag_off_y: i32,
    dragging_slider: Option<(SliderKind, D2D_RECT_F)>,

    focused_field: Option<TextFieldId>,
    city_buf: String,
    stocks_buf: String,
    reminder_buf: String,
    update_url_buf: String,

    hits: Vec<HitItem>,
    wallpaper_thumbs: HashMap<usize, ID2D1Bitmap>,
    pub dirty: bool,
    fade_alpha: f32,
    slide_y: f32,
    sidebar_pill_idx: f32,
    switch_anim: HashMap<(usize, usize), f32>,
    switch_slot_counter: usize,
    switch_any_moving: bool,
    frame_dt: f32,
    last_anim: Instant,
    reset_confirm_until: Option<Instant>,
}

impl SettingsWindow {
    pub fn new(_gfx: &GfxContext, cfg: &AppConfig) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(SETTINGS_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left + 120,
                mon.top + 80,
                868,
                628,
                None,
                None,
                hinst,
                None,
            )?;

            let dpi = get_dpi_scale(hwnd);
            let w_px = ((WIN_W_DIP + PAD_SHADOW * 2.0) * dpi).round() as i32;
            let h_px = ((WIN_H_DIP + PAD_SHADOW * 2.0) * dpi).round() as i32;
            let x = mon.left + ((mon.right - mon.left) - w_px) / 2;
            let y = mon.top + ((mon.bottom - mon.top) - h_px) / 2;

            let _ = SetWindowPos(hwnd, HWND_TOP, x, y, w_px, h_px, Default::default());
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                dpi_scale: dpi,
                w_px: w_px as u32,
                h_px: h_px as u32,
                x_px: x,
                y_px: y,
                visible: false,
                tab: SettingsTab::General,
                mouse_local: None,
                last_hovered_idx: None,
                dragging_win: false,
                drag_off_x: 0,
                drag_off_y: 0,
                dragging_slider: None,
                focused_field: None,
                city_buf: cfg.weather_city.clone(),
                stocks_buf: cfg.stock_tickers.join(", "),
                reminder_buf: String::new(),
                update_url_buf: cfg.update_feed_url.clone(),
                hits: Vec::new(),
                wallpaper_thumbs: HashMap::new(),
                dirty: true,
                fade_alpha: 1.0,
                slide_y: 0.0,
                sidebar_pill_idx: 0.0,
                switch_anim: HashMap::new(),
                switch_slot_counter: 0,
                switch_any_moving: false,
                frame_dt: 0.016,
                last_anim: Instant::now(),
                reset_confirm_until: None,
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.visible
            && (self.fade_alpha < 0.995
                || self.slide_y.abs() > 0.3
                || (self.tab.index() as f32 - self.sidebar_pill_idx).abs() > 0.005
                || self.switch_any_moving)
    }

    pub fn open(&mut self, cfg: &AppConfig, tab: Option<SettingsTab>) {
        if let Some(t) = tab {
            self.tab = t;
            self.sidebar_pill_idx = t.index() as f32;
        }
        self.city_buf = cfg.weather_city.clone();
        self.stocks_buf = cfg.stock_tickers.join(", ");
        self.update_url_buf = cfg.update_feed_url.clone();
        let was_visible = self.visible;
        self.visible = true;
        if !was_visible {
            let mon = get_cursor_monitor_rect();
            self.x_px = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
            self.y_px = mon.top + ((mon.bottom - mon.top) - self.h_px as i32) / 2;
            self.fade_alpha = 0.08;
            self.slide_y = 14.0;
            self.last_anim = Instant::now();
        }
        self.dirty = true;
        unsafe {
            if !was_visible {
                let sy = self.y_px + (self.slide_y * self.dpi_scale).round() as i32;
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, self.x_px, sy, 0, 0, SWP_NOSIZE | SWP_SHOWWINDOW);
            } else {
                let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            }
            let _ = SetWindowPos(self.hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.focused_field = None;
        self.mouse_local = None;
        self.wallpaper_thumbs.clear(); // Free wallpaper gallery thumbnails -> 0 MB while closed!
        self.surface = None; // 0 MB while closed!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }

    fn is_hovered(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    pub fn render_if_dirty(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        update_status: &UpdateStatus,
    ) {
        if !self.visible {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_anim).as_secs_f32().clamp(0.001, 0.033);
        self.last_anim = now;
        self.frame_dt = dt;
        let mut fade_moved = false;
        let k_win = 1.0 - (-24.0 * dt).exp();
        if self.fade_alpha < 0.995 {
            self.fade_alpha += (1.0 - self.fade_alpha) * k_win;
            if self.fade_alpha >= 0.995 {
                self.fade_alpha = 1.0;
            }
            fade_moved = true;
        }
        if self.slide_y.abs() > 0.25 {
            self.slide_y += (0.0 - self.slide_y) * k_win;
            if self.slide_y.abs() <= 0.25 {
                self.slide_y = 0.0;
            }
            fade_moved = true;
        }
        let target_tab_idx = self.tab.index() as f32;
        if (target_tab_idx - self.sidebar_pill_idx).abs() > 0.005 {
            self.sidebar_pill_idx += (target_tab_idx - self.sidebar_pill_idx) * (1.0 - (-24.0 * dt).exp());
            if (target_tab_idx - self.sidebar_pill_idx).abs() <= 0.005 {
                self.sidebar_pill_idx = target_tab_idx;
            }
            self.dirty = true;
        }
        if self.switch_any_moving {
            self.dirty = true;
        }
        let cur_y = self.y_px + (self.slide_y * self.dpi_scale).round() as i32;
        let alpha_u8 = (self.fade_alpha.clamp(0.06, 1.0) * 255.0).round() as u8;
        if !self.dirty {
            if fade_moved {
                if let Some(s) = self.surface.as_ref() {
                    s.present_cached_pos_alpha(self.x_px, cur_y, alpha_u8);
                }
            }
            return;
        }
        self.dirty = false;
        self.hits.clear();
        self.switch_slot_counter = 0;
        self.switch_any_moving = false;

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }

        let card = D2D_RECT_F {
            left: PAD_SHADOW,
            top: PAD_SHADOW,
            right: PAD_SHADOW + WIN_W_DIP,
            bottom: PAD_SHADOW + WIN_H_DIP,
        };
        let lang = cfg.language;

        let d2d = {
            let s = self.surface.as_ref().unwrap();
            s.begin_draw();
            s.d2d.clone()
        };

        // 1. Main Apple Sequoia Studio Obsidian-Glass Frame
        draw_soft_shadow(&d2d, card, 24.0, 14.0, 7.0, 0.64);
        let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 24.0, radiusY: 24.0 };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left, y: card.top },
            D2D_POINT_2F { x: card.right, y: card.bottom },
            rgba(16, 18, 26, 0.985),
            rgba(9, 10, 15, 0.995),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        // Dual studio ambient light blooms + Liquid Glass specular rim
        let [ar, ag, ab] = cfg.accent_rgb();
        draw_soft_glow_ellipse(&d2d, card.right - 130.0, card.top + 42.0, 220.0, 110.0, ar, ag, ab, 0.14);
        draw_soft_glow_ellipse(&d2d, card.left + 90.0, card.bottom - 50.0, 170.0, 95.0, ar, ag, ab, 0.08);
        draw_liquid_glass_rim(&d2d, card, 24.0, 0.36, 0.12, 0.22, 1.1);
        if let Some(hl) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left + 40.0, y: card.top + 1.0 },
            D2D_POINT_2F { x: card.right - 40.0, y: card.top + 1.0 },
            rgba(255, 255, 255, 0.06),
            rgba(255, 255, 255, 0.32),
        ) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 28.0, y: card.top + 1.0 },
                    D2D_POINT_2F { x: card.right - 28.0, y: card.top + 1.0 },
                    &hl,
                    0.9,
                    None,
                );
            }
        }

        // 2. Left Frosted Studio Navigation Sidebar (226px)
        let side_w = 226.0;
        let side_rect = D2D_RECT_F {
            left: card.left,
            top: card.top,
            right: card.left + side_w,
            bottom: card.bottom,
        };
        if let Some(sbg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: side_rect.left, y: side_rect.top },
            D2D_POINT_2F { x: side_rect.left, y: side_rect.bottom },
            rgba(255, 255, 255, 0.036),
            rgba(255, 255, 255, 0.016),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: side_rect, radiusX: 24.0, radiusY: 24.0 }, &sbg);
                d2d.FillRectangle(
                    &D2D_RECT_F { left: side_rect.right - 24.0, top: side_rect.top, right: side_rect.right, bottom: side_rect.bottom },
                    &sbg,
                );
            }
        }
        if let Some(div) = solid_brush(&d2d, rgba(255, 255, 255, 0.075)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: side_rect.right, y: card.top + 1.0 },
                    D2D_POINT_2F { x: side_rect.right, y: card.bottom - 1.0 },
                    &div,
                    1.0,
                    None,
                );
            }
        }

        // App Brand Identity in Sidebar Header (Luminous Vector Prism Emblem)
        let logo_r = D2D_RECT_F { left: card.left + 18.0, top: card.top + 18.0, right: card.left + 50.0, bottom: card.top + 50.0 };
        draw_soft_glow_ellipse(&d2d, logo_r.left + 16.0, logo_r.top + 16.0, 26.0, 26.0, ar, ag, ab, 0.30);
        if let Some(lbg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: logo_r.left, y: logo_r.top },
            D2D_POINT_2F { x: logo_r.right, y: logo_r.bottom },
            rgba(74, 152, 255, 1.0),
            rgba(162, 68, 248, 1.0),
        ) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: logo_r, radiusX: 10.0, radiusY: 10.0 }, &lbg); }
        }
        draw_liquid_glass_rim(&d2d, logo_r, 10.0, 0.48, 0.16, 0.22, 0.9);
        if let Some(wb) = solid_brush(&d2d, rgba(255, 255, 255, 0.98)) {
            let lcx = (logo_r.left + logo_r.right) * 0.5;
            let lcy = (logo_r.top + logo_r.bottom) * 0.5;
            unsafe {
                d2d.DrawLine(D2D_POINT_2F { x: lcx, y: lcy - 7.5 }, D2D_POINT_2F { x: lcx - 6.5, y: lcy + 6.5 }, &wb, 2.2, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: lcx, y: lcy - 7.5 }, D2D_POINT_2F { x: lcx + 6.5, y: lcy + 6.5 }, &wb, 2.2, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: lcx - 3.6, y: lcy + 2.2 }, D2D_POINT_2F { x: lcx + 3.6, y: lcy + 2.2 }, &wb, 1.9, &gfx.round_stroke);
            }
        }
        draw_text_left(
            gfx,
            &d2d,
            "Aether",
            D2D_RECT_F { left: logo_r.right + 11.0, top: card.top + 16.0, right: side_rect.right - 12.0, bottom: card.top + 35.0 },
            15.5,
            weight_bold(),
            rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx,
            &d2d,
            &format!("v{} · iOS 27 · 240 Hz", CURRENT_VERSION),
            D2D_RECT_F { left: logo_r.right + 11.0, top: card.top + 35.0, right: side_rect.right - 12.0, bottom: card.top + 50.0 },
            10.2,
            weight_medium(),
            rgba(255, 255, 255, 0.50),
        );

        // Top-right crisp Studio Glass Close button (×)
        let close_r = D2D_RECT_F { left: card.right - 44.0, top: card.top + 16.0, right: card.right - 16.0, bottom: card.top + 44.0 };
        let close_hov = self.is_hovered(close_r);
        let c_center = D2D_POINT_2F { x: (close_r.left + close_r.right) * 0.5, y: (close_r.top + close_r.bottom) * 0.5 };
        if let Some(cbg) = solid_brush(
            &d2d,
            if close_hov { rgba(255, 69, 58, 0.92) } else { rgba(255, 255, 255, 0.075) },
        ) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: c_center, radiusX: 13.0, radiusY: 13.0 }, &cbg); }
        }
        if let Some(cbd) = solid_brush(&d2d, rgba(255, 255, 255, if close_hov { 0.35 } else { 0.14 })) {
            unsafe { d2d.DrawEllipse(&D2D1_ELLIPSE { point: c_center, radiusX: 13.0, radiusY: 13.0 }, &cbd, 0.9, None); }
        }
        if let Some(xb) = solid_brush(&d2d, rgba(255, 255, 255, if close_hov { 0.99 } else { 0.72 })) {
            unsafe {
                d2d.DrawLine(D2D_POINT_2F { x: c_center.x - 4.0, y: c_center.y - 4.0 }, D2D_POINT_2F { x: c_center.x + 4.0, y: c_center.y + 4.0 }, &xb, 1.5, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: c_center.x + 4.0, y: c_center.y - 4.0 }, D2D_POINT_2F { x: c_center.x - 4.0, y: c_center.y + 4.0 }, &xb, 1.5, &gfx.round_stroke);
            }
        }
        self.hits.push(HitItem { rect: close_r, action: ControlAction::Close });

        // Subtle macOS Sidebar Section Label
        draw_text_left(
            gfx, &d2d,
            tr(lang, "PREFERENCIAS", "PREFERENCES"),
            D2D_RECT_F { left: card.left + 20.0, top: card.top + 64.0, right: side_rect.right - 14.0, bottom: card.top + 78.0 },
            9.5, weight_bold(), rgba(255, 255, 255, 0.34),
        );

        let [ar, ag, ab] = cfg.accent_rgb();
        // Sidebar Navigation Tabs with Crisp Vector iOS/macOS Icon Badges
        let tabs = [
            (SettingsTab::General, tr(lang, "General", "General"), rgba(132, 146, 174, 1.0), rgba(86, 98, 124, 1.0)),
            (SettingsTab::Dock, "Fluid Dock", rgba(42, 160, 255, 1.0), rgba(10, 106, 232, 1.0)),
            (SettingsTab::Island, tr(lang, "Isla Dinámica", "Dynamic Island"), rgba(255, 182, 46, 1.0), rgba(235, 114, 10, 1.0)),
            (SettingsTab::Widgets, "Widgets (iPhone)", rgba(64, 226, 110, 1.0), rgba(26, 172, 72, 1.0)),
            (SettingsTab::Wallpapers, tr(lang, "Fondos 4K", "4K Wallpapers"), rgba(210, 114, 255, 1.0), rgba(142, 54, 228, 1.0)),
            (SettingsTab::Updates, tr(lang, "Actualizaciones", "Updates"), rgba(58, 214, 248, 1.0), rgba(14, 128, 232, 1.0)),
        ];
        // 240 FPS Gliding Sidebar Active Glass Pill + Luminous Accent Bar
        let nav_top = card.top + 84.0;
        let glide_top = nav_top + self.sidebar_pill_idx * 44.0;
        let glide_r = D2D_RECT_F {
            left: card.left + 12.0,
            top: glide_top,
            right: side_rect.right - 12.0,
            bottom: glide_top + 38.0,
        };
        if let Some(ab_b) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: glide_r.left, y: glide_r.top },
            D2D_POINT_2F { x: glide_r.right, y: glide_r.bottom },
            rgba(ar, ag, ab, 0.28),
            rgba(ar, ag, ab, 0.10),
        ) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: glide_r, radiusX: 11.0, radiusY: 11.0 }, &ab_b); }
        }
        draw_liquid_glass_rim(&d2d, glide_r, 11.0, 0.28, 0.10, 0.14, 0.9);
        if let Some(bar) = solid_brush(&d2d, rgba(ar, ag, ab, 1.0)) {
            let ind = D2D_RECT_F { left: glide_r.left + 2.5, top: glide_r.top + 9.0, right: glide_r.left + 5.5, bottom: glide_r.bottom - 9.0 };
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ind, radiusX: 1.5, radiusY: 1.5 }, &bar); }
        }
        for (i, &(tab, label, c_top, c_bot)) in tabs.iter().enumerate() {
            let r = D2D_RECT_F {
                left: card.left + 12.0,
                top: nav_top + i as f32 * 44.0,
                right: side_rect.right - 12.0,
                bottom: nav_top + 38.0 + i as f32 * 44.0,
            };
            let active = self.tab == tab;
            let hov = self.is_hovered(r);
            if !active && hov {
                if let Some(ab_b) = solid_brush(&d2d, rgba(255, 255, 255, 0.055)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 11.0, radiusY: 11.0 }, &ab_b); }
                }
            }
            let ib = D2D_RECT_F { left: r.left + 10.0, top: r.top + 7.0, right: r.left + 34.0, bottom: r.bottom - 7.0 };
            if let Some(bb) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: ib.left, y: ib.top },
                D2D_POINT_2F { x: ib.left, y: ib.bottom },
                c_top,
                c_bot,
            ) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ib, radiusX: 7.0, radiusY: 7.0 }, &bb); }
            }
            draw_liquid_glass_rim(&d2d, ib, 7.0, 0.34, 0.10, 0.12, 0.75);
            draw_sidebar_tab_icon(gfx, &d2d, tab, ib);

            draw_text_left(
                gfx,
                &d2d,
                label,
                D2D_RECT_F { left: ib.right + 10.0, top: r.top, right: r.right - 22.0, bottom: r.bottom },
                13.0,
                if active { weight_semibold() } else { weight_medium() },
                if active { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.70) },
            );
            if tab == SettingsTab::Updates && matches!(update_status, UpdateStatus::Available(_)) {
                let bx = r.right - 14.0;
                let by = (r.top + r.bottom) * 0.5;
                if let Some(nb) = solid_brush(&d2d, rgba(255, 69, 58, 0.98)) {
                    unsafe {
                        d2d.FillEllipse(
                            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: bx, y: by }, radiusX: 7.5, radiusY: 7.5 },
                            &nb,
                        );
                    }
                }
                draw_text_center(
                    gfx, &d2d, "1",
                    D2D_RECT_F { left: bx - 7.5, top: by - 7.5, right: bx + 7.5, bottom: by + 7.5 },
                    9.6, weight_bold(), rgba(255, 255, 255, 0.99),
                );
            }
            self.hits.push(HitItem { rect: r, action: ControlAction::Tab(tab) });
        }

        // Studio Live Telemetry Card in Bottom-Left Sidebar (Live RAM, CPU & Ping/Modes · Click to copy diagnostics!)
        let perf = D2D_RECT_F {
            left: card.left + 12.0,
            top: card.bottom - 116.0,
            right: side_rect.right - 12.0,
            bottom: card.bottom - 14.0,
        };
        let perf_hov = self.is_hovered(perf);
        if let Some(pbg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: perf.left, y: perf.top },
            D2D_POINT_2F { x: perf.left, y: perf.bottom },
            rgba(255, 255, 255, if perf_hov { 0.085 } else { 0.048 }),
            rgba(255, 255, 255, if perf_hov { 0.048 } else { 0.022 }),
        ) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: perf, radiusX: 14.0, radiusY: 14.0 }, &pbg); }
        }
        if perf_hov {
            if let Some(pbd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.60)) {
                unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: perf, radiusX: 14.0, radiusY: 14.0 }, &pbd, 1.1, None); }
            }
        } else {
            draw_liquid_glass_rim(&d2d, perf, 14.0, 0.18, 0.07, 0.10, 0.9);
        }
        // Pulsing emerald status indicator + Header
        if let Some(dot) = solid_brush(&d2d, rgba(48, 209, 88, 0.96)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: perf.left + 14.0, y: perf.top + 14.5 }, radiusX: 3.2, radiusY: 3.2 },
                    &dot,
                );
            }
        }
        draw_text_left(
            gfx, &d2d,
            if perf_hov {
                tr(lang, "COPIAR DIAGNÓSTICO", "COPY DIAGNOSTICS")
            } else {
                tr(lang, "MOTOR EN VIVO", "LIVE ENGINE")
            },
            D2D_RECT_F { left: perf.left + 22.0, top: perf.top + 7.5, right: perf.right - 10.0, bottom: perf.top + 22.0 },
            9.2, weight_bold(),
            if perf_hov { rgba(ar, ag, ab, 0.98) } else { rgba(255, 255, 255, 0.44) },
        );

        // RAM row + live micro-bar
        draw_text_left(
            gfx, &d2d, "RAM",
            D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 26.0, right: perf.left + 58.0, bottom: perf.top + 40.0 },
            10.2, weight_semibold(), rgba(255, 255, 255, 0.56),
        );
        draw_text_right(
            gfx, &d2d, &format!("{:.1} MB", live.telemetry.own_ram_mb),
            D2D_RECT_F { left: perf.left + 54.0, top: perf.top + 26.0, right: perf.right - 12.0, bottom: perf.top + 40.0 },
            10.6, weight_bold(), rgba(56, 224, 112, 0.98),
        );
        let ram_bar = D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 42.5, right: perf.right - 12.0, bottom: perf.top + 46.0 };
        if let Some(tb) = solid_brush(&d2d, rgba(255, 255, 255, 0.09)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ram_bar, radiusX: 1.8, radiusY: 1.8 }, &tb); }
        }
        let ram_f = (live.telemetry.own_ram_mb / 120.0).clamp(0.08, 1.0);
        if let Some(fb) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: ram_bar.left, y: ram_bar.top },
            D2D_POINT_2F { x: ram_bar.right, y: ram_bar.top },
            rgba(48, 209, 88, 0.95),
            rgba(92, 240, 152, 0.98),
        ) {
            let fw = (ram_bar.right - ram_bar.left) * ram_f;
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: ram_bar.left + fw, ..ram_bar }, radiusX: 1.8, radiusY: 1.8 },
                    &fb,
                );
            }
        }

        // CPU row + live micro-bar
        draw_text_left(
            gfx, &d2d, "CPU · D2D",
            D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 52.0, right: perf.left + 86.0, bottom: perf.top + 66.0 },
            10.2, weight_semibold(), rgba(255, 255, 255, 0.56),
        );
        draw_text_right(
            gfx, &d2d, &format!("{:.1}%", live.telemetry.own_cpu_pct),
            D2D_RECT_F { left: perf.left + 80.0, top: perf.top + 52.0, right: perf.right - 12.0, bottom: perf.top + 66.0 },
            10.6, weight_bold(), rgba(102, 186, 255, 0.96),
        );
        let cpu_bar = D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 68.5, right: perf.right - 12.0, bottom: perf.top + 72.0 };
        if let Some(tb) = solid_brush(&d2d, rgba(255, 255, 255, 0.09)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cpu_bar, radiusX: 1.8, radiusY: 1.8 }, &tb); }
        }
        let cpu_f = (live.telemetry.own_cpu_pct / 12.0).clamp(0.05, 1.0);
        if let Some(fb) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: cpu_bar.left, y: cpu_bar.top },
            D2D_POINT_2F { x: cpu_bar.right, y: cpu_bar.top },
            rgba(56, 152, 255, 0.95),
            rgba(122, 206, 255, 0.98),
        ) {
            let fw = (cpu_bar.right - cpu_bar.left) * cpu_f;
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: cpu_bar.left + fw, ..cpu_bar }, radiusX: 1.8, radiusY: 1.8 },
                    &fb,
                );
            }
        }
        // 3rd Telemetry Row: Live Hardware GPU °C/% or Ping + Active Studio Mode Dots
        let net_txt = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(
            live.telemetry.gpu_util_pct,
            live.telemetry.gpu_temp_c,
        ) {
            gpu_s
        } else if let Some(ms) = live.telemetry.net_ping_ms {
            format!("{} ms · 240 Hz", ms)
        } else {
            "240 Hz · Direct2D".to_string()
        };
        draw_text_left(
            gfx, &d2d, &net_txt,
            D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 78.0, right: perf.right - 46.0, bottom: perf.top + 94.0 },
            9.5, weight_semibold(), rgba(255, 255, 255, 0.62),
        );
        let mut dot_x = perf.right - 16.0;
        for (on, [dr, dg, db]) in [
            (cfg.night_shift_enabled, [255u8, 168, 48]),
            (cfg.dnd_enabled, [168, 118, 255]),
            (cfg.block_win_key_in_games, [48, 209, 88]),
        ] {
            if on {
                if let Some(mb) = solid_brush(&d2d, rgba(dr, dg, db, 0.96)) {
                    unsafe {
                        d2d.FillEllipse(
                            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: dot_x, y: perf.top + 86.0 }, radiusX: 3.2, radiusY: 3.2 },
                            &mb,
                        );
                    }
                }
                dot_x -= 10.0;
            }
        }
        self.hits.push(HitItem { rect: perf, action: ControlAction::CopyDiagnostics });

        // 3. Right Content Canvas
        let content = D2D_RECT_F {
            left: side_rect.right + 28.0,
            top: card.top + 22.0,
            right: card.right - 28.0,
            bottom: card.bottom - 22.0,
        };

        match self.tab {
            SettingsTab::General => self.render_general(gfx, &d2d, cfg, content),
            SettingsTab::Dock => self.render_dock_tab(gfx, &d2d, cfg, content),
            SettingsTab::Island => self.render_island_tab(gfx, &d2d, cfg, content),
            SettingsTab::Widgets => self.render_widgets_tab(gfx, &d2d, cfg, content),
            SettingsTab::Wallpapers => self.render_wallpapers_tab(gfx, &d2d, cfg, content),
            SettingsTab::Updates => self.render_updates_tab(gfx, &d2d, cfg, update_status, content),
        }

        if let Some(s) = self.surface.as_ref() {
            unsafe {
                let _ = s.d2d.EndDraw(None, None);
            }
            s.present_cached_pos_alpha(self.x_px, cur_y, alpha_u8);
        }
    }

    fn draw_header(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        content: D2D_RECT_F,
        title: &str,
        subtitle: &str,
    ) -> f32 {
        draw_text_left(
            gfx,
            d2d,
            title,
            D2D_RECT_F { left: content.left, top: content.top, right: content.right - 44.0, bottom: content.top + 30.0 },
            22.0,
            weight_bold(),
            rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx,
            d2d,
            subtitle,
            D2D_RECT_F { left: content.left, top: content.top + 30.0, right: content.right - 44.0, bottom: content.top + 48.0 },
            12.2,
            weight_normal(),
            rgba(255, 255, 255, 0.50),
        );
        content.top + 64.0
    }

    /// Elevated Apple Sequoia Liquid Glass Settings section card container
    fn draw_group_box(
        &self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let r = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 15.0, radiusY: 15.0 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x, y },
            D2D_POINT_2F { x, y: y + h },
            rgba(255, 255, 255, 0.058),
            rgba(255, 255, 255, 0.026),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(d2d, r, 15.0, 0.20, 0.065, 0.11, 1.0);
    }

    fn draw_row_divider(
        &self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
    ) {
        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.058)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: x + 16.0, y },
                    D2D_POINT_2F { x: x + w - 16.0, y },
                    &dv,
                    0.8,
                    None,
                );
            }
        }
    }

    fn draw_ios_switch(
        &mut self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        right_edge: f32,
        cy: f32,
        checked: bool,
    ) {
        let key = (self.tab.index(), self.switch_slot_counter);
        self.switch_slot_counter += 1;
        let target = if checked { 1.0f32 } else { 0.0f32 };
        let entry = self.switch_anim.entry(key).or_insert(target);
        let diff = target - *entry;
        if diff.abs() > 0.004 {
            let k = 1.0 - (-24.0 * self.frame_dt).exp();
            *entry += diff * k;
            if (target - *entry).abs() <= 0.004 {
                *entry = target;
            } else {
                self.switch_any_moving = true;
            }
        }
        let t = (*entry).clamp(0.0, 1.0);

        let sw = D2D_RECT_F { left: right_edge - 44.0, top: cy - 12.0, right: right_edge, bottom: cy + 12.0 };
        let sw_rr = D2D1_ROUNDED_RECT { rect: sw, radiusX: 12.0, radiusY: 12.0 };
        // Base recessed glass track
        if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.11 * (1.0 - t * 0.6))) {
            unsafe { d2d.FillRoundedRectangle(&sw_rr, &tb); }
        }
        // Smoothly blended emerald active fill + subtle glow
        if t > 0.01 {
            draw_soft_glow_ellipse(d2d, (sw.left + sw.right) * 0.5, cy, 24.0, 12.0, 48, 209, 88, 0.18 * t);
            if let Some(tb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: sw.left, y: sw.top },
                D2D_POINT_2F { x: sw.left, y: sw.bottom },
                rgba(58, 226, 108, t),
                rgba(32, 184, 74, t),
            ) {
                unsafe { d2d.FillRoundedRectangle(&sw_rr, &tb); }
            }
        }
        let bd_col = if t > 0.5 {
            rgba(168, 255, 192, 0.28 * t)
        } else {
            rgba(255, 255, 255, 0.14 * (1.0 - t * 0.5))
        };
        if let Some(bd) = solid_brush(d2d, bd_col) {
            unsafe { d2d.DrawRoundedRectangle(&sw_rr, &bd, 0.85, None); }
        }
        let knob_x = sw.left + 12.0 + t * ((sw.right - 12.0) - (sw.left + 12.0));
        if let Some(sh) = solid_brush(d2d, rgba(0, 0, 0, 0.34)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: knob_x, y: cy + 1.3 }, radiusX: 9.8, radiusY: 9.8 }, &sh);
            }
        }
        if let Some(kb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: knob_x, y: cy - 9.5 },
            D2D_POINT_2F { x: knob_x, y: cy + 9.5 },
            rgba(255, 255, 255, 1.0),
            rgba(226, 232, 242, 1.0),
        ) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: knob_x, y: cy }, radiusX: 9.4, radiusY: 9.4 }, &kb);
            }
        }
    }

    /// Upgraded macOS Studio icon-badged toggle row with optional subtitle badge & keycap pill!
    #[allow(clippy::too_many_arguments)]
    fn draw_studio_toggle_row(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        badge: ([u8; 3], &str),
        label: &str,
        tag_right: &str,
        is_keycap: bool,
        checked: bool,
        action: ControlAction,
        divider_above: bool,
    ) -> f32 {
        let h = 28.5;
        if divider_above {
            self.draw_row_divider(d2d, x + 32.0, y, w - 32.0);
        }
        let row = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        if self.is_hovered(row) {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.04)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 9.5, radiusY: 9.5 }, &hb); }
            }
        }
        // Crisp mini squircle color icon badge
        let [br, bg_, bb] = badge.0;
        let ib = D2D_RECT_F { left: x + 14.0, top: y + 4.0, right: x + 34.0, bottom: y + 24.0 };
        if let Some(bgb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: ib.left, y: ib.top },
            D2D_POINT_2F { x: ib.left, y: ib.bottom },
            rgba(br, bg_, bb, 0.28),
            rgba(br, bg_, bb, 0.14),
        ) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ib, radiusX: 6.5, radiusY: 6.5 }, &bgb); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(br, bg_, bb, 0.42)) {
            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ib, radiusX: 6.5, radiusY: 6.5 }, &bd, 0.85, None); }
        }
        let ic = rgba(br, bg_, bb, 1.0);
        let icx = (ib.left + ib.right) * 0.5;
        let icy = (ib.top + ib.bottom) * 0.5;
        match badge.1 {
            "SF_GAMEPAD" => draw_sf_gamepad(gfx, d2d, icx, icy, 12.0, ic),
            "SF_MIC" => draw_sf_mic(gfx, d2d, icx, icy, 11.5, false, ic),
            "SF_MOON" => draw_sf_moon(gfx, d2d, icx, icy, 11.5, ic),
            "SF_SPK" => draw_sf_speaker(gfx, d2d, icx, icy, 11.5, 0.85, false, ic),
            "SF_SPARKLE" => draw_sf_sparkle(gfx, d2d, icx, icy, 12.0, ic),
            other => draw_text_center(gfx, d2d, other, ib, 11.2, weight_bold(), ic),
        }

        // Optional right-side frosted keycap or muted micro-tag cleanly separated from the switch!
        let right_reserve = if tag_right.is_empty() { 70.0 } else if is_keycap { 164.0 } else { 200.0 };
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: ib.right + 12.0, top: y, right: x + w - right_reserve, bottom: y + h },
            13.0,
            weight_medium(),
            rgba(255, 255, 255, 0.93),
        );

        if !tag_right.is_empty() {
            if is_keycap {
                let kr = D2D_RECT_F { left: x + w - 156.0, top: y + 5.5, right: x + w - 70.0, bottom: y + 25.5 };
                self.draw_keycap(gfx, d2d, kr, tag_right);
            } else {
                draw_text_right(
                    gfx,
                    d2d,
                    tag_right,
                    D2D_RECT_F { left: x + w - 216.0, top: y, right: x + w - 70.0, bottom: y + h },
                    10.8,
                    weight_medium(),
                    rgba(255, 255, 255, 0.40),
                );
            }
        }

        self.draw_ios_switch(d2d, x + w - 14.0, y + h * 0.5, checked);
        self.hits.push(HitItem { rect: row, action });
        y + h
    }

    fn draw_toggle_in_group(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        sub: &str,
        checked: bool,
        action: ControlAction,
        divider_above: bool,
    ) -> f32 {
        let h = if sub.is_empty() { 36.0 } else { 52.0 };
        if divider_above {
            self.draw_row_divider(d2d, x, y, w);
        }
        let row = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        if self.is_hovered(row) {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.038)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 12.0, radiusY: 12.0 }, &hb); }
            }
        }

        if sub.is_empty() {
            draw_text_left(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: x + 16.0, top: y, right: x + w - 72.0, bottom: y + h },
                13.0,
                weight_medium(),
                rgba(255, 255, 255, 0.92),
            );
        } else {
            draw_text_left(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: x + 16.0, top: y + 7.0, right: x + w - 72.0, bottom: y + 27.0 },
                13.0,
                weight_semibold(),
                rgba(255, 255, 255, 0.94),
            );
            draw_text_left(
                gfx,
                d2d,
                sub,
                D2D_RECT_F { left: x + 16.0, top: y + 27.0, right: x + w - 72.0, bottom: y + 45.0 },
                11.0,
                weight_normal(),
                rgba(255, 255, 255, 0.46),
            );
        }

        self.draw_ios_switch(d2d, x + w - 14.0, y + h * 0.5, checked);
        self.hits.push(HitItem { rect: row, action });
        y + h
    }

    /// Tactile 3D Apple Magic Keyboard physical keycap badge
    fn draw_keycap(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        r: D2D_RECT_F,
        text: &str,
    ) {
        let lip = D2D_RECT_F { top: r.top + 1.5, bottom: r.bottom + 1.5, ..r };
        if let Some(lb) = solid_brush(d2d, rgba(0, 0, 0, 0.45)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: lip, radiusX: 6.5, radiusY: 6.5 }, &lb); }
        }
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 6.5, radiusY: 6.5 };
        if let Some(kb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: r.left, y: r.top },
            D2D_POINT_2F { x: r.left, y: r.bottom },
            rgba(255, 255, 255, 0.135),
            rgba(255, 255, 255, 0.065),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &kb); }
        }
        draw_liquid_glass_rim(d2d, r, 6.5, 0.24, 0.08, 0.12, 0.85);
        draw_text_center(gfx, d2d, text, r, 10.2, weight_semibold(), rgba(255, 255, 255, 0.92));
    }

    /// Authentic Apple recessed Segmented Pill Control (used for Language, Material & Card Theme)
    fn draw_segmented_control(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        items: &[(&str, bool, ControlAction)],
        accent: [u8; 3],
    ) {
        let [ar, ag, ab] = accent;
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 10.5, radiusY: 10.5 };
        if let Some(trough) = solid_brush(d2d, rgba(0, 0, 0, 0.34)) {
            unsafe { d2d.FillRoundedRectangle(&rr, &trough); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.09)) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 0.9, None); }
        }
        if items.is_empty() {
            return;
        }
        let pad = 3.0;
        let seg_w = (rect.right - rect.left - pad * 2.0) / items.len() as f32;
        for (i, (lbl, active, act)) in items.iter().enumerate() {
            let sr = D2D_RECT_F {
                left: rect.left + pad + i as f32 * seg_w,
                top: rect.top + pad,
                right: rect.left + pad + (i + 1) as f32 * seg_w,
                bottom: rect.bottom - pad,
            };
            let hov = self.is_hovered(sr);
            let srr = D2D1_ROUNDED_RECT { rect: sr, radiusX: 8.0, radiusY: 8.0 };
            if *active {
                if let Some(abg) = linear_gradient_brush(
                    d2d,
                    D2D_POINT_2F { x: sr.left, y: sr.top },
                    D2D_POINT_2F { x: sr.left, y: sr.bottom },
                    rgba(ar.saturating_add(18), ag.saturating_add(18), ab.saturating_add(18), 0.96),
                    rgba(ar, ag, ab, 0.88),
                ) {
                    unsafe { d2d.FillRoundedRectangle(&srr, &abg); }
                }
                draw_liquid_glass_rim(d2d, sr, 8.0, 0.42, 0.14, 0.16, 0.85);
            } else if hov {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.07)) {
                    unsafe { d2d.FillRoundedRectangle(&srr, &hb); }
                }
            }
            let acc_lum = 0.299 * ar as f32 + 0.587 * ag as f32 + 0.114 * ab as f32;
            let active_fg = if acc_lum > 172.0 {
                rgba(14, 16, 24, 0.96)
            } else {
                rgba(255, 255, 255, 0.99)
            };
            draw_text_center(
                gfx,
                d2d,
                lbl,
                sr,
                12.0,
                if *active { weight_semibold() } else { weight_medium() },
                if *active { active_fg } else { rgba(255, 255, 255, 0.66) },
            );
            self.hits.push(HitItem { rect: sr, action: act.clone() });
        }
    }

    fn draw_slider_in_group(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        value_txt: &str,
        norm: f32,
        kind: SliderKind,
        accent_col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        divider_above: bool,
    ) -> f32 {
        let h = 46.0;
        if divider_above {
            self.draw_row_divider(d2d, x, y, w);
        }
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: x + 16.0, top: y, right: x + 230.0, bottom: y + h },
            13.0,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        let cy = y + h * 0.5;
        let srect = D2D_RECT_F { left: x + 236.0, top: cy - 3.5, right: x + w - 74.0, bottom: cy + 3.5 };
        let hit_r = D2D_RECT_F { top: y, bottom: y + h, ..srect };
        let hov = self.is_hovered(hit_r);

        if let Some(tr_b) = solid_brush(d2d, rgba(255, 255, 255, 0.14)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: srect, radiusX: 3.5, radiusY: 3.5 }, &tr_b); }
        }
        let frac = norm.clamp(0.0, 1.0);
        let fill_w = (srect.right - srect.left) * frac;
        if let Some(fl_b) = solid_brush(d2d, accent_col) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { right: srect.left + fill_w.max(7.0), ..srect },
                        radiusX: 3.5,
                        radiusY: 3.5,
                    },
                    &fl_b,
                );
            }
        }
        // Crisp circular Apple slider thumb knob with subtle shadow & hover halo
        let kx = (srect.left + fill_w).clamp(srect.left + 6.0, srect.right - 6.0);
        let kr = if hov { 8.4 } else { 7.5 };
        if hov {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
                unsafe {
                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy }, radiusX: kr + 4.5, radiusY: kr + 4.5 }, &hb);
                }
            }
        }
        if let Some(sh) = solid_brush(d2d, rgba(0, 0, 0, 0.36)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy + 1.3 }, radiusX: kr + 0.3, radiusY: kr + 0.3 }, &sh);
            }
        }
        if let Some(kb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: kx, y: cy - kr },
            D2D_POINT_2F { x: kx, y: cy + kr },
            rgba(255, 255, 255, 1.0),
            rgba(224, 230, 242, 1.0),
        ) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy }, radiusX: kr, radiusY: kr }, &kb);
            }
        }

        draw_text_right(
            gfx,
            d2d,
            value_txt,
            D2D_RECT_F { left: x + w - 68.0, top: y, right: x + w - 16.0, bottom: y + h },
            12.2,
            weight_semibold(),
            rgba(255, 255, 255, 0.72),
        );
        self.hits.push(HitItem { rect: hit_r, action: ControlAction::Slider(kind, srect) });
        y + h
    }

    fn draw_button(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        label: &str,
        bg_col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        fg_col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        action: ControlAction,
    ) {
        let hov = self.is_hovered(rect);
        let boost = if hov { 1.16 } else { 1.0 };
        let top_col = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: (bg_col.r * boost * 1.12).min(1.0),
            g: (bg_col.g * boost * 1.12).min(1.0),
            b: (bg_col.b * boost * 1.12).min(1.0),
            a: (bg_col.a + if hov { 0.08 } else { 0.03 }).min(1.0),
        };
        let bot_col = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: (bg_col.r * boost * 0.88).min(1.0),
            g: (bg_col.g * boost * 0.88).min(1.0),
            b: (bg_col.b * boost * 0.88).min(1.0),
            a: (bg_col.a + if hov { 0.06 } else { 0.0 }).min(1.0),
        };
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 11.0, radiusY: 11.0 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.left, y: rect.bottom },
            top_col,
            bot_col,
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(d2d, rect, 11.0, if hov { 0.34 } else { 0.22 }, 0.08, 0.12, 0.9);
        draw_text_center(gfx, d2d, label, rect, 12.3, weight_semibold(), fg_col);
        self.hits.push(HitItem { rect, action });
    }

    /// Refined dark frosted-glass utility pill with optional colored accent indicator dot
    fn draw_glass_utility_pill(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        dot_rgb: Option<[u8; 3]>,
        label: &str,
        action: ControlAction,
    ) {
        let hov = self.is_hovered(rect);
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 10.5, radiusY: 10.5 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.left, y: rect.bottom },
            rgba(255, 255, 255, if hov { 0.12 } else { 0.072 }),
            rgba(255, 255, 255, if hov { 0.065 } else { 0.036 }),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(d2d, rect, 10.5, if hov { 0.30 } else { 0.18 }, 0.07, 0.10, 0.9);
        if let Some([dr, dg, db]) = dot_rgb {
            let cy = (rect.top + rect.bottom) * 0.5;
            if let Some(dot) = solid_brush(d2d, rgba(dr, dg, db, 0.96)) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 18.0, y: cy }, radiusX: 4.0, radiusY: 4.0 },
                        &dot,
                    );
                }
            }
            draw_text_center(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: rect.left + 12.0, ..rect },
                12.0,
                weight_semibold(),
                rgba(255, 255, 255, 0.92),
            );
        } else {
            draw_text_center(gfx, d2d, label, rect, 12.0, weight_semibold(), rgba(255, 255, 255, 0.90));
        }
        self.hits.push(HitItem { rect, action });
    }

    /// Refined translucent dark-crimson glass destructive button (replaces flat solid red brick!)
    fn draw_destructive_glass_pill(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        label: &str,
        action: ControlAction,
    ) {
        let hov = self.is_hovered(rect);
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 11.5, radiusY: 11.5 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.left, y: rect.bottom },
            rgba(235, 58, 52, if hov { 0.36 } else { 0.18 }),
            rgba(182, 32, 30, if hov { 0.28 } else { 0.12 }),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(255, 92, 86, if hov { 0.72 } else { 0.42 })) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.0, None); }
        }
        draw_text_center(
            gfx,
            d2d,
            label,
            rect,
            12.2,
            weight_semibold(),
            rgba(255, 148, 144, if hov { 1.0 } else { 0.96 }),
        );
        self.hits.push(HitItem { rect, action });
    }

    fn render_general(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let [ar, ag, ab] = cfg.accent_rgb();
        let mut y = self.draw_header(
            gfx,
            d2d,
            c,
            tr(lang, "General y Sistema · iOS 26", "General & System · iOS 26"),
            tr(lang, "Perfiles 1-clic, integración nativa con Windows, Alt+Tab en vivo y tema Liquid Glass 26", "1-click profiles, native Windows shell integration, Live DWM Alt+Tab & Liquid Glass 26"),
        );

        // 0. 1-Click Quick Profiles Bar (Gaming 0% | macOS 26 Completo | Minimal Zen | Centro de Control)
        y -= 10.0;
        let prof_w = (w - 24.0) / 4.0;
        let profs = [
            (0, Some([48, 209, 88]), tr(lang, "Gaming 0%", "Gaming 0%"), ControlAction::ApplyQuickProfile(0)),
            (1, Some([ar, ag, ab]), tr(lang, "macOS 26 Full", "macOS 26 Full"), ControlAction::ApplyQuickProfile(1)),
            (2, Some([162, 118, 255]), tr(lang, "Minimal Zen", "Minimal Zen"), ControlAction::ApplyQuickProfile(2)),
            (3, Some([56, 189, 248]), tr(lang, "Control Center", "Control Center"), ControlAction::OpenControlCenter),
        ];
        for (i, dot, lbl, act) in profs {
            let px = c.left + i as f32 * (prof_w + 8.0);
            self.draw_glass_utility_pill(
                gfx, d2d,
                D2D_RECT_F { left: px, top: y, right: px + prof_w, bottom: y + 32.0 },
                dot, lbl, act,
            );
        }
        y += 40.0;

        // Group 1: Windows Shell Integration (10 rows x 28.5px = 285px)
        self.draw_group_box(d2d, c.left, y, w, 285.0);
        let mut gy = y;
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([56, 172, 255], "▭"),
            tr(lang, "Ocultar barra de tareas de Windows", "Hide Windows Taskbar"),
            "Ctrl + Alt + T",
            true,
            cfg.hide_taskbar, ControlAction::ToggleHideTaskbar, false,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([94, 152, 255], "❖"),
            tr(lang, "Menú Inicio macOS 26 Launchpad", "macOS 26 Launchpad Start Menu"),
            tr(lang, "Tecla Win", "Win Key"),
            true,
            cfg.macos_start_menu, ControlAction::ToggleMacStartMenu, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([74, 212, 198], "⇄"),
            tr(lang, "Alt + Tab estilo macOS 26 Liquid Glass", "macOS 26 Liquid Glass Alt + Tab"),
            "Alt + Tab",
            true,
            cfg.macos_alt_tab, ControlAction::ToggleMacAltTab, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([112, 178, 255], "▣"),
            tr(lang, "Alt + Tab: Vista previa de ventanas en vivo", "Alt + Tab: Live GPU Window Previews"),
            "DWM GPU",
            false,
            cfg.alttab_live_previews, ControlAction::ToggleAltTabLivePreviews, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([255, 118, 92], "SF_GAMEPAD"),
            tr(lang, "Bloquear tecla Win en juegos (Modo Juego)", "Block Win key in fullscreen games"),
            tr(lang, "Sin salir del juego", "Stay in game"),
            false,
            cfg.block_win_key_in_games, ControlAction::ToggleBlockWinInGames, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([210, 118, 255], "☰"),
            tr(lang, "Clic derecho macOS 26 Liquid Glass", "macOS 26 Liquid Glass Context Menu"),
            tr(lang, "Shift+Clic: Windows", "Shift+Click: Windows"),
            false,
            cfg.custom_desktop_menu, ControlAction::ToggleCustomDesktopMenu, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([180, 120, 255], "⊞"),
            tr(lang, "Iconos de escritorio estilo macOS", "macOS Desktop Icons"),
            tr(lang, "Arrastre · evitan widgets", "Marquee · avoid widgets"),
            false,
            cfg.macos_desktop_icons, ControlAction::ToggleMacDesktopIcons, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([64, 212, 244], "↖"),
            tr(lang, "Cursor macOS Sequoia", "macOS Sequoia Cursor"),
            tr(lang, "Hardware nativo · 0% CPU", "Native hardware · 0% CPU"),
            false,
            cfg.macos_cursor, ControlAction::ToggleMacosCursor, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([52, 214, 108], "▸"),
            tr(lang, "Iniciar automáticamente con Windows", "Start automatically with Windows"),
            "",
            false,
            cfg.start_with_windows, ControlAction::ToggleStartWithWindows, true,
        );
        let _ = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([255, 172, 54], "◰"),
            tr(lang, "Esquinas activas macOS", "macOS Hot Corners"),
            "Hot Corners",
            false,
            cfg.hot_corners_enabled, ControlAction::ToggleHotCorners, true,
        );
        y += 293.0;

        // Group 2: Language + Accent Orbs + Live macOS Cursor Size Slider (120px)
        self.draw_group_box(d2d, c.left, y, w, 120.0);
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Idioma de la interfaz", "Interface Language"),
            D2D_RECT_F { left: c.left + 16.0, top: y, right: c.left + 260.0, bottom: y + 36.0 },
            12.8,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        self.draw_segmented_control(
            gfx,
            d2d,
            D2D_RECT_F { left: c.right - 196.0, top: y + 4.0, right: c.right - 14.0, bottom: y + 32.0 },
            &[
                ("Español", lang == Language::Es, ControlAction::SetLang(Language::Es)),
                ("English", lang == Language::En, ControlAction::SetLang(Language::En)),
            ],
            [ar, ag, ab],
        );
        self.draw_row_divider(d2d, c.left, y + 36.0, w);
        let ay = y + 36.0;
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Color de acento global", "System Accent Color"),
            D2D_RECT_F { left: c.left + 16.0, top: ay, right: c.left + 210.0, bottom: ay + 38.0 },
            12.8,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        let themes = AccentTheme::all();
        let sw_r = 10.6f32;
        for (i, &th) in themes.iter().enumerate() {
            let cx = c.right - 26.0 - (themes.len() - 1 - i) as f32 * 35.0;
            let cy = ay + 19.0;
            let [tr_, tg_, tb_] = th.rgb(cfg.wallpaper_accent_rgb);
            let sr = D2D_RECT_F { left: cx - 14.0, top: cy - 14.0, right: cx + 14.0, bottom: cy + 14.0 };
            let active_th = cfg.accent_theme == th;
            if active_th {
                draw_soft_glow_ellipse(d2d, cx, cy, 17.0, 17.0, tr_, tg_, tb_, 0.36);
            }
            if let Some(sb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: cx - sw_r, y: cy - sw_r },
                D2D_POINT_2F { x: cx + sw_r, y: cy + sw_r },
                rgba(tr_.saturating_add(36), tg_.saturating_add(36), tb_.saturating_add(36), 1.0),
                rgba(tr_, tg_, tb_, 0.98),
            ) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: sw_r, radiusY: sw_r }, &sb); }
            }
            if let Some(sp) = solid_brush(d2d, rgba(255, 255, 255, 0.32)) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 3.4, y: cy - 3.6 }, radiusX: 2.8, radiusY: 1.8 }, &sp); }
            }
            if active_th {
                if let Some(wb) = solid_brush(d2d, rgba(255, 255, 255, 0.98)) {
                    unsafe { d2d.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: sw_r + 3.0, radiusY: sw_r + 3.0 }, &wb, 1.7, None); }
                }
            }
            if th == AccentTheme::MatchWallpaper {
                draw_text_center(gfx, d2d, "A", sr, 9.4, weight_bold(), rgba(255, 255, 255, 0.98));
            }
            self.hits.push(HitItem { rect: sr, action: ControlAction::SetAccentTheme(th) });
        }
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, y + 74.0, w,
            tr(lang, "Tamaño del cursor macOS", "macOS Cursor Size"),
            &format!("{:.0}%", cfg.cursor_scale.clamp(0.60, 1.35) * 100.0),
            (cfg.cursor_scale.clamp(0.60, 1.35) - 0.60) / (1.35 - 0.60),
            SliderKind::CursorScale,
            rgba(ar, ag, ab, 0.96),
            true,
        );
        y += 128.0;

        // Group 3: Global Shortcuts Reference Card (106px)
        self.draw_group_box(d2d, c.left, y, w, 106.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "ATAJOS GLOBALES DE TECLADO", "GLOBAL KEYBOARD SHORTCUTS"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 6.0, right: c.right - 16.0, bottom: y + 19.0 },
            9.2, weight_bold(), rgba(255, 255, 255, 0.42),
        );
        let shortcuts = [
            ("Alt + Space", tr(lang, "Spotlight / «> siri» / :emoji", "Spotlight / «> siri» / :emoji")),
            ("Ctrl + Alt + M", tr(lang, "Mission Control (Exposé GPU)", "Mission Control (GPU Exposé)")),
            ("Ctrl + Alt + N", tr(lang, "Centro de Control iOS 26", "iOS 26 Control Center")),
            ("Ctrl+Alt+Space", tr(lang, "Asistente por voz «Oye Siri»", "«Hey Siri» Voice Assistant")),
            ("Alt + Tab", tr(lang, "Cambiar apps con Vista en Vivo", "Live GPU Preview Switcher")),
            ("Ctrl + Alt + L", tr(lang, "Bloqueo iOS 26 · ←→↑↓ Encajar", "iOS 26 Lock · ←→↑↓ Snap")),
        ];
        let col_w = (w - 32.0) * 0.5;
        for (i, (key, desc)) in shortcuts.iter().enumerate() {
            let sx = c.left + 16.0 + (i % 2) as f32 * col_w;
            let sy = y + 22.0 + (i / 2) as f32 * 26.0;
            let kr = D2D_RECT_F { left: sx, top: sy, right: sx + 106.0, bottom: sy + 19.5 };
            self.draw_keycap(gfx, d2d, kr, key);
            draw_text_left(
                gfx, d2d, desc,
                D2D_RECT_F { left: kr.right + 10.0, top: sy, right: sx + col_w - 6.0, bottom: sy + 19.5 },
                10.6, weight_normal(), rgba(255, 255, 255, 0.68),
            );
        }

        // Studio Utility Strip: 5 Uniform Frosted Glass Pills + Safe 2-Click Factory Reset!
        let uy = c.bottom - 82.0;
        let ugap = 6.0;
        let ubw = (w - ugap * 4.0) / 5.0;
        let reset_armed = self
            .reset_confirm_until
            .map(|t| Instant::now() < t)
            .unwrap_or(false);
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: uy, right: c.left + ubw, bottom: uy + 33.0 },
            None,
            tr(lang, "↗ Exportar", "↗ Export"),
            ControlAction::ExportConfig,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + (ubw + ugap), top: uy, right: c.left + ubw * 2.0 + ugap, bottom: uy + 33.0 },
            None,
            tr(lang, "↙ Importar", "↙ Import"),
            ControlAction::ImportConfig,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + (ubw + ugap) * 2.0, top: uy, right: c.left + ubw * 3.0 + ugap * 2.0, bottom: uy + 33.0 },
            None,
            tr(lang, "⊞ Carpeta", "⊞ Folder"),
            ControlAction::OpenConfigFolder,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + (ubw + ugap) * 3.0, top: uy, right: c.left + ubw * 4.0 + ugap * 3.0, bottom: uy + 33.0 },
            Some([255, 84, 128]),
            tr(lang, "Cuentagotas", "Color Picker"),
            ControlAction::StartColorPicker,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.right - ubw, top: uy, right: c.right, bottom: uy + 33.0 },
            if reset_armed { Some([255, 69, 58]) } else { Some([255, 159, 10]) },
            if reset_armed {
                tr(lang, "¿Confirmar?", "Confirm?")
            } else {
                tr(lang, "↺ Fábrica", "↺ Defaults")
            },
            ControlAction::ResetAllDefaults,
        );

        // Bottom Studio Primary Action Dock: Refined Crimson Destructive Glass | Quick Lock | Accent Spotlight CTA
        let by = c.bottom - 39.0;
        let left_w = 224.0;
        let mid_w = 184.0;
        let right_w = w - left_w - mid_w - 20.0;
        self.draw_destructive_glass_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: by, right: c.left + left_w, bottom: c.bottom },
            tr(lang, "⏻ Salir y restaurar Windows", "⏻ Quit & Restore Windows"),
            ControlAction::QuitAndRestore,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + left_w + 10.0, top: by, right: c.left + left_w + 10.0 + mid_w, bottom: c.bottom },
            Some([ar, ag, ab]),
            tr(lang, "Bloquear PC (L)", "Lock Screen (L)"),
            ControlAction::TriggerLockNow,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - right_w, top: by, right: c.right, bottom: c.bottom },
            tr(lang, "⌘ Spotlight  (Alt+Space)", "⌘ Spotlight  (Alt+Space)"),
            rgba(ar, ag, ab, 0.92),
            accent_contrast_fg([ar, ag, ab]),
            ControlAction::OpenSpotlight,
        );
    }

    fn render_dock_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let mut y = self.draw_header(
            gfx, d2d, c,
            "Fluid Dock",
            tr(lang, "Auto-ocultado inteligente, tamaño, magnificación a 240 FPS y temas de iconos", "Smart window dodging, 240 FPS magnification and icon tint themes"),
        );

        // Group 1: Behavior toggles (10 compact rows * 32.5px = 325px — Dock permanently locked to Windows Primary Monitor)
        self.draw_group_box(d2d, c.left, y, w, 326.0);
        let mut gy = y;
        let rows_dock: [(&str, bool, ControlAction); 10] = [
            (tr(lang, "Mostrar Fluid Dock inferior (pantalla principal)", "Show Bottom Fluid Dock (primary display)"), cfg.show_dock, ControlAction::ToggleShowDock),
            (tr(lang, "Vista previa GPU al pasar el ratón por apps abiertas", "Live GPU Window Previews on Dock icon hover"), cfg.dock_hover_previews, ControlAction::ToggleDockHoverPreviews),
            (tr(lang, "Cápsula inferior derecha (Control Center, ^ procesos y reloj)", "Bottom-right Status Capsule (Control Center, ^ apps & clock)"), cfg.show_tray_capsule, ControlAction::ToggleTrayCapsule),
            (tr(lang, "Ocultar al maximizar o solapar ventanas (no tapa texto)", "Auto-dodge maximized & overlapping windows"), cfg.dock_dodge_windows, ControlAction::ToggleDodgeWindows),
            (tr(lang, "Ocultar siempre (aparece al tocar borde inferior)", "Always auto-hide (reveal on bottom edge)"), cfg.dock_always_auto_hide, ControlAction::ToggleAlwaysAutoHide),
            (tr(lang, "Sincronizar apps fijadas de Windows", "Sync Windows Taskbar pinned apps"), cfg.dock_sync_taskbar_pins, ControlAction::ToggleSyncPins),
            (tr(lang, "Botón Spotlight (Alt+Space) en el Dock", "Show Spotlight Launcher button in Dock"), cfg.dock_show_spotlight, ControlAction::ToggleDockSpotlight),
            (tr(lang, "Stack flotante de Descargas macOS en el Dock", "Show macOS Downloads Stack popup in Dock"), cfg.dock_show_downloads, ControlAction::ToggleDockDownloads),
            (tr(lang, "Papelera macOS en vivo en el Dock", "Show live macOS Trash bin in Dock"), cfg.dock_show_trash, ControlAction::ToggleDockTrash),
            (tr(lang, "Iconos estilo macOS / iOS para TODAS las apps instaladas", "Universal macOS / iOS icons for ALL installed apps"), cfg.macos_app_icons, ControlAction::ToggleMacAppIcons),
        ];
        for (i, (lbl, checked, act)) in rows_dock.into_iter().enumerate() {
            let rh = 32.5;
            if i > 0 {
                self.draw_row_divider(d2d, c.left, gy, w);
            }
            let row = D2D_RECT_F { left: c.left, top: gy, right: c.left + w, bottom: gy + rh };
            if self.is_hovered(row) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.038)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 10.0, radiusY: 10.0 }, &hb); }
                }
            }
            draw_text_left(
                gfx, d2d, lbl,
                D2D_RECT_F { left: c.left + 16.0, top: gy, right: c.left + w - 72.0, bottom: gy + rh },
                12.6, weight_medium(), rgba(255, 255, 255, 0.92),
            );
            self.draw_ios_switch(d2d, c.left + w - 14.0, gy + rh * 0.5, checked);
            self.hits.push(HitItem { rect: row, action: act });
            gy += rh;
        }
        y += 338.0;

        // Group 2: Size & Magnification Sliders (92px)
        self.draw_group_box(d2d, c.left, y, w, 92.0);
        let [ar, ag, ab] = cfg.accent_rgb();
        let acc = rgba(ar, ag, ab, 0.96);
        let mut sy = y;
        sy = self.draw_slider_in_group(
            gfx, d2d, c.left, sy, w,
            tr(lang, "Tamaño de iconos", "Icon size"),
            &format!("{:.0} px", cfg.dock_icon_size),
            (cfg.dock_icon_size - 34.0) / (64.0 - 34.0),
            SliderKind::DockIconSize,
            acc,
            false,
        );
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, sy, w,
            tr(lang, "Magnificación al pasar el ratón", "Hover magnification"),
            &format!("{:.2}×", cfg.dock_magnification),
            (cfg.dock_magnification - 1.0) / (1.75 - 1.0),
            SliderKind::DockMag,
            acc,
            true,
        );
        y += 104.0;

        // Dock Glass Material Segmented Control (3-way Apple recessed pill)
        draw_text_left(
            gfx, d2d,
            tr(lang, "MATERIAL DEL DOCK", "DOCK GLASS MATERIAL"),
            D2D_RECT_F { left: c.left + 4.0, top: y, right: c.left + 170.0, bottom: y + 34.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let [ar, ag, ab] = cfg.accent_rgb();
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 174.0, top: y, right: c.right, bottom: y + 34.0 },
            &[
                ("Liquid Glass", cfg.dock_material == DockMaterial::LiquidGlass, ControlAction::SetDockMaterial(DockMaterial::LiquidGlass)),
                ("Obsidian OLED", cfg.dock_material == DockMaterial::Obsidian, ControlAction::SetDockMaterial(DockMaterial::Obsidian)),
                ("Frost Light", cfg.dock_material == DockMaterial::FrostLight, ControlAction::SetDockMaterial(DockMaterial::FrostLight)),
            ],
            [ar, ag, ab],
        );
        y += 46.0;

        // Icon Tint Swatches
        draw_text_left(
            gfx, d2d,
            tr(lang, "TEMA DE COLOR DE ICONOS", "ICON TINT THEME"),
            D2D_RECT_F { left: c.left + 4.0, top: y, right: c.right, bottom: y + 18.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        y += 24.0;
        let tints = IconTint::all();
        let sw_w = (w - (tints.len() as f32 - 1.0) * 8.0) / tints.len() as f32;
        for (i, &tint) in tints.iter().enumerate() {
            let r = D2D_RECT_F {
                left: c.left + i as f32 * (sw_w + 8.0),
                top: y,
                right: c.left + i as f32 * (sw_w + 8.0) + sw_w,
                bottom: y + 36.0,
            };
            let bg = match tint.tint_rgb(cfg.wallpaper_accent_rgb) {
                None => rgba(255, 255, 255, 0.14),
                Some([rr, gg, bb]) => rgba(rr, gg, bb, 0.94),
            };
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 10.0, radiusY: 10.0 };
            if let Some(b) = solid_brush(d2d, bg) {
                unsafe { d2d.FillRoundedRectangle(&rr, &b); }
            }
            if cfg.icon_tint == tint {
                if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.98)) {
                    unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 2.2, None); }
                }
            }
            let lbl = match tint {
                IconTint::Original => "Orig",
                IconTint::MatchWallpaper => "Auto",
                _ => "",
            };
            if !lbl.is_empty() {
                draw_text_center(gfx, d2d, lbl, r, 11.0, weight_bold(), rgba(255, 255, 255, 0.96));
            }
            self.hits.push(HitItem { rect: r, action: ControlAction::SetIconTint(tint) });
        }

        // Bottom Dock Studio Actions: Pin App | Snap Zones Toggle | Desktop Icon Size (S/M/L)
        let [ar, ag, ab] = cfg.accent_rgb();
        let by = c.bottom - 38.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: by, right: c.left + 224.0, bottom: c.bottom },
            tr(lang, "+ Anclar aplicación (.exe / .lnk)", "+ Pin application (.exe / .lnk)"),
            rgba(ar, ag, ab, 0.90),
            accent_contrast_fg([ar, ag, ab]),
            ControlAction::AddCustomApp,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 234.0, top: by, right: c.left + 448.0, bottom: c.bottom },
            Some(if cfg.snap_zones_enabled { [48, 209, 88] } else { [142, 150, 168] }),
            if cfg.snap_zones_enabled {
                tr(lang, "Zonas Snap Arriba: ON", "Top Snap Zones: ON")
            } else {
                tr(lang, "Zonas Snap Arriba: OFF", "Top Snap Zones: OFF")
            },
            ControlAction::ToggleSnapZones,
        );
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 166.0, top: by + 2.0, right: c.right, bottom: c.bottom - 2.0 },
            &[
                ("S", cfg.desktop_icon_scale < 0.92, ControlAction::SetDesktopIconScale(0.84)),
                ("M", (cfg.desktop_icon_scale - 1.0).abs() <= 0.08, ControlAction::SetDesktopIconScale(1.0)),
                ("L", cfg.desktop_icon_scale > 1.08, ControlAction::SetDesktopIconScale(1.20)),
            ],
            [ar, ag, ab],
        );
    }

    fn render_island_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let mut y = self.draw_header(
            gfx, d2d, c,
            tr(lang, "Isla Dinámica y «Oye Siri»", "Dynamic Island & «Hey Siri»"),
            tr(lang, "Música SMTC, mezclador WASAPI por app, temporizador y asistente local por voz", "SMTC media, per-app WASAPI mixer, timer & offline voice assistant"),
        );

        // Group 1: Island + macOS 26 Top Bar + OSD HUD Toggles + Top Margin Slider (6*30 + 46 = 226px)
        y -= 8.0;
        self.draw_group_box(d2d, c.left, y, w, 226.0);
        let mut gy = y;
        let island_rows: [(&str, bool, ControlAction); 6] = [
            (tr(lang, "Mostrar Isla Dinámica superior (Estante archivos + Mixer)", "Show Top Dynamic Island (File Shelf + Mixer)"), cfg.show_island, ControlAction::ToggleShowIsland),
            (tr(lang, "Barra superior flotante macOS 26 (auto-oculta al maximizar)", "macOS 26 Floating Menu Bar (auto-hides on maximize)"), cfg.show_menu_bar, ControlAction::ToggleShowMenuBar),
            (tr(lang, "OSD Liquid Glass (Bloq Mayús, Modo Juego y Enfoque)", "Liquid Glass OSD HUD (Caps Lock, Game Mode & Focus)"), cfg.show_osd_hud, ControlAction::ToggleShowOsdHud),
            (tr(lang, "Expandir Isla automáticamente al pasar el ratón", "Auto-expand Island on hover"), cfg.island_expand_on_hover, ControlAction::ToggleIslandHover),
            (tr(lang, "Subir / bajar volumen con la rueda sobre la Isla", "Scroll mouse wheel over Island for Master Volume"), cfg.island_scroll_volume, ControlAction::ToggleIslandScrollVol),
            (tr(lang, "Avisos en vivo al conectar / desconectar cargador", "Show live charging / battery status alerts"), cfg.island_show_charging_alerts, ControlAction::ToggleIslandCharging),
        ];
        for (i, (lbl, checked, act)) in island_rows.into_iter().enumerate() {
            let rh = 30.0;
            if i > 0 {
                self.draw_row_divider(d2d, c.left, gy, w);
            }
            let row = D2D_RECT_F { left: c.left, top: gy, right: c.left + w, bottom: gy + rh };
            if self.is_hovered(row) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.038)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 10.0, radiusY: 10.0 }, &hb); }
                }
            }
            draw_text_left(
                gfx, d2d, lbl,
                D2D_RECT_F { left: c.left + 16.0, top: gy, right: c.left + w - 72.0, bottom: gy + rh },
                12.5, weight_medium(), rgba(255, 255, 255, 0.92),
            );
            self.draw_ios_switch(d2d, c.left + w - 14.0, gy + rh * 0.5, checked);
            self.hits.push(HitItem { rect: row, action: act });
            gy += rh;
        }
        let [ar, ag, ab] = cfg.accent_rgb();
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Separación desde el borde superior", "Top screen margin"),
            &format!("{} px", cfg.island_top_margin),
            (cfg.island_top_margin as f32 - 4.0) / 24.0,
            SliderKind::IslandMargin,
            rgba(ar, ag, ab, 0.96),
            true,
        );
        y += 234.0;

        // Group 2: «Oye Siri» V3 Anti-Noise Voice Assistant Card (172px)
        self.draw_group_box(d2d, c.left, y, w, 172.0);
        let mut sy = y;
        sy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, sy, w,
            ([176, 98, 255], "SF_SPARKLE"),
            tr(lang, "Asistente «Oye Siri» (local · sin internet)", "«Hey Siri» Voice Assistant (offline)"),
            "Ctrl+Alt+Space",
            true,
            cfg.siri_enabled,
            ControlAction::ToggleSiriEnabled,
            false,
        );
        sy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, sy, w,
            ([48, 209, 88], "SF_MIC"),
            tr(lang, "Escucha manos libres «Oye Siri» (filtro anti-ruido V3)", "Hands-free «Hey Siri» wake word (anti-noise V3)"),
            tr(lang, "0 falsas alarmas", "0 false wakes"),
            false,
            cfg.siri_wake_word,
            ControlAction::ToggleSiriWakeWord,
            true,
        );
        sy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, sy, w,
            ([56, 198, 248], "SF_SPK"),
            tr(lang, "Responder hablando en voz alta", "Speak replies aloud (Windows TTS)"),
            "Helena / Zira",
            false,
            cfg.siri_voice_reply,
            ControlAction::ToggleSiriVoiceReply,
            true,
        );
        self.draw_row_divider(d2d, c.left, sy, w);
        draw_text_left(
            gfx, d2d,
            tr(lang, "Sensibilidad «Oye Siri»", "Wake Sensitivity"),
            D2D_RECT_F { left: c.left + 16.0, top: sy, right: c.left + 210.0, bottom: sy + 38.0 },
            12.4, weight_medium(), rgba(255, 255, 255, 0.90),
        );
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 314.0, top: sy + 5.0, right: c.right - 14.0, bottom: sy + 33.0 },
            &[
                (tr(lang, "Estricto", "Strict"), cfg.siri_sensitivity == 0, ControlAction::SetSiriSensitivity(0)),
                (tr(lang, "Equilibrado", "Balanced"), cfg.siri_sensitivity == 1, ControlAction::SetSiriSensitivity(1)),
                (tr(lang, "Sensible", "Sensitive"), cfg.siri_sensitivity == 2, ControlAction::SetSiriSensitivity(2)),
            ],
            [ar, ag, ab],
        );
        sy += 38.0;
        self.draw_row_divider(d2d, c.left, sy, w);
        draw_text_left(
            gfx, d2d,
            tr(lang, "Di: «abre Spotify», «baja el volumen de Discord», «siguiente canción»", "Say: «open Spotify», «turn down Discord», «next song»"),
            D2D_RECT_F { left: c.left + 16.0, top: sy, right: c.right - 166.0, bottom: sy + 40.0 },
            10.8, weight_normal(), rgba(255, 255, 255, 0.54),
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 156.0, top: sy + 6.0, right: c.right - 14.0, bottom: sy + 34.0 },
            tr(lang, "✦ Probar Siri", "✦ Test Siri"),
            rgba(164, 86, 255, 0.90),
            rgba(255, 255, 255, 0.99),
            ControlAction::TriggerSiriNow,
        );
        y += 180.0;

        // Group 3: Quick Timer Launcher Card (76px)
        self.draw_group_box(d2d, c.left, y, w, 76.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "LANZAR TEMPORIZADOR RÁPIDO EN LA ISLA", "LAUNCH QUICK TIMER ON ISLAND"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 7.0, right: c.right - 16.0, bottom: y + 22.0 },
            9.6, weight_bold(), rgba(255, 168, 52, 0.90),
        );
        let presets = [5u64, 10, 25, 45];
        let bw = (w - 32.0 - 24.0) / 4.0;
        for (i, &m) in presets.iter().enumerate() {
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F {
                    left: c.left + 16.0 + i as f32 * (bw + 8.0),
                    top: y + 30.0,
                    right: c.left + 16.0 + i as f32 * (bw + 8.0) + bw,
                    bottom: y + 64.0,
                },
                &format!("{} min", m),
                rgba(255, 159, 10, 0.22),
                rgba(255, 184, 76, 0.98),
                ControlAction::StartTimer(m),
            );
        }
        y += 84.0;

        // Group 4: Configurable 4-Corner macOS Hot Corners Studio (136px)
        self.draw_group_box(d2d, c.left, y, w, 136.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "ESQUINAS ACTIVAS macOS (HOT CORNERS) · CLIC PARA CAMBIAR", "macOS HOT CORNERS STUDIO · CLICK TO CYCLE"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 8.0, right: c.right - 120.0, bottom: y + 24.0 },
            9.5, weight_bold(), rgba(255, 255, 255, 0.50),
        );
        let hc_state_r = D2D_RECT_F { left: c.right - 112.0, top: y + 6.0, right: c.right - 14.0, bottom: y + 26.0 };
        self.draw_button(
            gfx, d2d,
            hc_state_r,
            if cfg.hot_corners_enabled { tr(lang, "Activas: ON", "Active: ON") } else { tr(lang, "Activas: OFF", "Active: OFF") },
            if cfg.hot_corners_enabled { rgba(48, 209, 88, 0.28) } else { rgba(255, 255, 255, 0.08) },
            if cfg.hot_corners_enabled { rgba(164, 255, 192, 0.98) } else { rgba(255, 255, 255, 0.65) },
            ControlAction::ToggleHotCorners,
        );
        let corners = [
            (0u8, "↖", tr(lang, "Superior Izquierda", "Top Left"), cfg.hot_corner_tl),
            (1u8, "↗", tr(lang, "Superior Derecha", "Top Right"), cfg.hot_corner_tr),
            (2u8, "↙", tr(lang, "Inferior Izquierda", "Bottom Left"), cfg.hot_corner_bl),
            (3u8, "↘", tr(lang, "Inferior Derecha", "Bottom Right"), cfg.hot_corner_br),
        ];
        let cw = (w - 32.0 - 10.0) * 0.5;
        let ch = 42.0;
        for (idx, (cid, arrow, pos_lbl, act)) in corners.iter().enumerate() {
            let col = (idx % 2) as f32;
            let row = (idx / 2) as f32;
            let cr = D2D_RECT_F {
                left: c.left + 16.0 + col * (cw + 10.0),
                top: y + 34.0 + row * (ch + 8.0),
                right: c.left + 16.0 + col * (cw + 10.0) + cw,
                bottom: y + 34.0 + row * (ch + 8.0) + ch,
            };
            let hov = self.is_hovered(cr);
            let is_on = *act != crate::config::HotCornerAction::None && cfg.hot_corners_enabled;
            let bg_c = if hov {
                rgba(ar, ag, ab, 0.26)
            } else if is_on {
                rgba(255, 255, 255, 0.085)
            } else {
                rgba(255, 255, 255, 0.04)
            };
            let rr = D2D1_ROUNDED_RECT { rect: cr, radiusX: 10.0, radiusY: 10.0 };
            if let Some(bg) = solid_brush(d2d, bg_c) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            if is_on || hov {
                draw_liquid_glass_rim(d2d, cr, 10.0, if hov { 0.34 } else { 0.18 }, 0.08, 0.12, 0.9);
            }
            let badge = D2D_RECT_F { left: cr.left + 8.0, top: cr.top + 9.0, right: cr.left + 32.0, bottom: cr.bottom - 9.0 };
            if let Some(bb) = solid_brush(d2d, if is_on { rgba(ar, ag, ab, 0.30) } else { rgba(255, 255, 255, 0.08) }) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge, radiusX: 7.0, radiusY: 7.0 }, &bb); }
            }
            draw_text_center(gfx, d2d, arrow, badge, 12.0, weight_bold(), if is_on { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.54) });
            draw_text_left(
                gfx, d2d, pos_lbl,
                D2D_RECT_F { left: badge.right + 9.0, top: cr.top + 4.0, right: cr.right - 10.0, bottom: cr.top + 19.0 },
                9.8, weight_medium(), rgba(255, 255, 255, 0.50),
            );
            draw_text_left(
                gfx, d2d, act.label(lang),
                D2D_RECT_F { left: badge.right + 9.0, top: cr.top + 18.0, right: cr.right - 10.0, bottom: cr.bottom - 3.0 },
                12.0, weight_semibold(),
                if is_on { rgba(255, 255, 255, 0.96) } else { rgba(255, 255, 255, 0.58) },
            );
            self.hits.push(HitItem { rect: cr, action: ControlAction::CycleHotCorner(*cid) });
        }
    }

    fn render_widgets_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let mut y = self.draw_header(
            gfx, d2d, c,
            tr(lang, "Widgets estilo iPhone (iOS 26)", "iPhone Desktop Widgets (iOS 26)"),
            tr(lang, "13 widgets S, M y L (incl. Gaming Hub Ping/CPU) · Arrastra libremente entre TODAS tus pantallas", "13 S, M & L widgets (incl. Gaming Hub Ping/CPU) · Drag freely across ALL connected monitors"),
        );

        // Top master toggle + 3-way style segmented control in one sleek group (40 + 48 = 88px)
        self.draw_group_box(d2d, c.left, y, w, 88.0);
        let gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, y, w,
            tr(lang, "Mostrar Widgets en el escritorio  (Ctrl+Alt+W)", "Show Desktop Widgets  (Ctrl+Alt+W)"),
            "",
            cfg.show_widgets,
            ControlAction::ToggleShowWidgets,
            false,
        );
        self.draw_row_divider(d2d, c.left, gy, w);
        draw_text_left(
            gfx, d2d,
            tr(lang, "Apariencia", "Card theme"),
            D2D_RECT_F { left: c.left + 16.0, top: gy, right: c.left + 135.0, bottom: gy + 48.0 },
            13.0, weight_medium(), rgba(255, 255, 255, 0.90),
        );
        // Compact °C / °F + Opacity + Lock Widgets pills right next to theme pills
        let [ar, ag, ab] = cfg.accent_rgb();
        let unit_r = D2D_RECT_F { left: c.left + 106.0, top: gy + 9.0, right: c.left + 150.0, bottom: gy + 39.0 };
        self.draw_button(
            gfx, d2d,
            unit_r,
            if cfg.use_fahrenheit { "°F" } else { "°C" },
            rgba(ar, ag, ab, 0.22),
            rgba(255, 255, 255, 0.96),
            ControlAction::ToggleFahrenheit,
        );
        let op_pct = (cfg.widget_opacity.clamp(0.55, 1.0) * 100.0).round() as u32;
        let op_r = D2D_RECT_F { left: c.left + 156.0, top: gy + 9.0, right: c.left + 236.0, bottom: gy + 39.0 };
        self.draw_button(
            gfx, d2d,
            op_r,
            &format!("{}%", op_pct),
            rgba(255, 255, 255, 0.09),
            rgba(255, 255, 255, 0.94),
            ControlAction::CycleWidgetOpacity,
        );
        let lk_r = D2D_RECT_F { left: c.left + 242.0, top: gy + 9.0, right: c.left + 324.0, bottom: gy + 39.0 };
        self.draw_button(
            gfx, d2d,
            lk_r,
            if cfg.widgets_locked { tr(lang, "Fijos", "Locked") } else { tr(lang, "Libres", "Unlocked") },
            if cfg.widgets_locked { rgba(255, 159, 10, 0.34) } else { rgba(255, 255, 255, 0.08) },
            rgba(255, 255, 255, 0.95),
            ControlAction::ToggleWidgetsLocked,
        );
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 332.0, top: gy + 8.0, right: c.right - 14.0, bottom: gy + 40.0 },
            &[
                ("Clear 26", cfg.widget_style == WidgetStyle::LiquidClear, ControlAction::SetWidgetStyle(WidgetStyle::LiquidClear)),
                ("Glass", cfg.widget_style == WidgetStyle::Glass, ControlAction::SetWidgetStyle(WidgetStyle::Glass)),
                (tr(lang, "Oscuro", "Dark"), cfg.widget_style == WidgetStyle::Dark, ControlAction::SetWidgetStyle(WidgetStyle::Dark)),
                (tr(lang, "Claro", "Light"), cfg.widget_style == WidgetStyle::Light, ControlAction::SetWidgetStyle(WidgetStyle::Light)),
            ],
            [ar, ag, ab],
        );
        y += 100.0;

        // 13 Interactive iPhone iOS 26 Widget Cards (7 rows x 2 cols) with S | M | L Size Picker!
        let kinds = [
            (WidgetKind::Weather, tr(lang, "Clima Dinámico", "Dynamic Weather"), rgba(52, 148, 248, 1.0)),
            (WidgetKind::Calendar, tr(lang, "Calendario", "Calendar"), rgba(255, 69, 58, 1.0)),
            (WidgetKind::Stocks, tr(lang, "Bolsa / Acciones", "Stocks"), rgba(48, 209, 88, 1.0)),
            (WidgetKind::WorldClocks, tr(lang, "Relojes", "World Clocks"), rgba(255, 159, 10, 1.0)),
            (WidgetKind::Notes, tr(lang, "Notas Apple", "Apple Notes"), rgba(246, 192, 34, 1.0)),
            (WidgetKind::Reminders, tr(lang, "Recordatorios", "Reminders"), rgba(10, 132, 255, 1.0)),
            (WidgetKind::Timer, tr(lang, "Temporizador", "Timer"), rgba(255, 149, 0, 1.0)),
            (WidgetKind::Photos, tr(lang, "Fotos", "Photos"), rgba(191, 90, 242, 1.0)),
            (WidgetKind::SystemMonitor, tr(lang, "Monitor PC", "PC Monitor"), rgba(56, 189, 248, 1.0)),
            (WidgetKind::NowPlaying, tr(lang, "Música (Apple)", "Now Playing"), rgba(250, 88, 106, 1.0)),
            (WidgetKind::QuickLaunch, tr(lang, "Accesos Rápidos", "Quick Launch"), rgba(100, 210, 255, 1.0)),
            (WidgetKind::BatteryPower, tr(lang, "Batería / Discos", "Power & Drives"), rgba(52, 211, 126, 1.0)),
            (WidgetKind::GamingHub, tr(lang, "Gaming Hub (Ping)", "Gaming Hub (Ping)"), rgba(48, 209, 88, 1.0)),
        ];
        let col_w = (w - 12.0) * 0.5;
        let row_h = 30.0;
        let row_step = 34.0;
        for (i, &(kind, lbl, dot_c)) in kinds.iter().enumerate() {
            let cx = c.left + (i % 2) as f32 * (col_w + 12.0);
            let cy = y + (i / 2) as f32 * row_step;
            let place = cfg.widget_placement(kind);
            let enabled = place.enabled;
            let cur_sz = place.size;

            let row = D2D_RECT_F { left: cx, top: cy, right: cx + col_w, bottom: cy + row_h };
            let toggle_zone = D2D_RECT_F { left: cx, top: cy, right: cx + col_w - 86.0, bottom: cy + row_h };
            let hov_toggle = self.is_hovered(toggle_zone);

            let bg_c = if enabled {
                rgba(48, 209, 88, if hov_toggle { 0.19 } else { 0.12 })
            } else {
                rgba(255, 255, 255, if hov_toggle { 0.08 } else { 0.042 })
            };
            let rr = D2D1_ROUNDED_RECT { rect: row, radiusX: 10.0, radiusY: 10.0 };
            if let Some(bg) = solid_brush(d2d, bg_c) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            let bd_c = if enabled { rgba(48, 209, 88, 0.24) } else { rgba(255, 255, 255, 0.065) };
            if let Some(bd) = solid_brush(d2d, bd_c) {
                unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 0.9, None); }
            }

            // Status Dot (glowing filled when ON, muted ring when OFF)
            let dot_pt = D2D_POINT_2F { x: cx + 15.0, y: cy + row_h * 0.5 };
            if enabled {
                if let Some(db) = solid_brush(d2d, dot_c) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: dot_pt, radiusX: 4.5, radiusY: 4.5 }, &db);
                    }
                }
            } else if let Some(db) = solid_brush(d2d, rgba(255, 255, 255, 0.30)) {
                unsafe {
                    d2d.DrawEllipse(&D2D1_ELLIPSE { point: dot_pt, radiusX: 4.2, radiusY: 4.2 }, &db, 1.3, None);
                }
            }

            draw_text_left(
                gfx, d2d, lbl,
                D2D_RECT_F { left: cx + 27.0, top: cy, right: cx + col_w - 86.0, bottom: cy + row_h },
                12.2,
                if enabled { weight_semibold() } else { weight_medium() },
                if enabled { rgba(255, 255, 255, 0.96) } else { rgba(255, 255, 255, 0.52) },
            );
            self.hits.push(HitItem { rect: toggle_zone, action: ControlAction::ToggleWidgetKind(kind) });

            // S | M | L Segmented Size Pill Tray on right
            let tray = D2D_RECT_F {
                left: cx + col_w - 80.0,
                top: cy + 5.5,
                right: cx + col_w - 6.0,
                bottom: cy + row_h - 5.5,
            };
            if let Some(tb) = solid_brush(d2d, rgba(0, 0, 0, 0.32)) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tray, radiusX: 7.0, radiusY: 7.0 }, &tb);
                }
            }
            let sizes = [WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large];
            let seg_w = (tray.right - tray.left - 4.0) / 3.0;
            for (si, &sz) in sizes.iter().enumerate() {
                let slbl = sz.short_label();
                let sr = D2D_RECT_F {
                    left: tray.left + 2.0 + si as f32 * seg_w,
                    top: tray.top + 2.0,
                    right: tray.left + 2.0 + (si + 1) as f32 * seg_w,
                    bottom: tray.bottom - 2.0,
                };
                let is_cur = cur_sz == sz;
                let shov = self.is_hovered(sr);
                if is_cur || shov {
                    let scol = if is_cur {
                        if enabled { rgba(ar, ag, ab, 0.94) } else { rgba(255, 255, 255, 0.22) }
                    } else {
                        rgba(255, 255, 255, 0.14)
                    };
                    if let Some(sb) = solid_brush(d2d, scol) {
                        unsafe {
                            d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 5.0, radiusY: 5.0 }, &sb);
                        }
                    }
                }
                draw_text_center(
                    gfx, d2d, slbl, sr, 10.0,
                    if is_cur { weight_bold() } else { weight_semibold() },
                    if is_cur {
                        rgba(255, 255, 255, 0.99)
                    } else {
                        rgba(255, 255, 255, if enabled { 0.56 } else { 0.34 })
                    },
                );
                self.hits.push(HitItem { rect: sr, action: ControlAction::SetWidgetSize(kind, sz) });
            }
        }
        // Right slot of row 7: 1-Click Gaming Esports Widget Layout Pill!
        let g7_r = D2D_RECT_F {
            left: c.left + col_w + 12.0,
            top: y + 6.0 * row_step,
            right: c.right,
            bottom: y + 6.0 * row_step + row_h,
        };
        self.draw_glass_utility_pill(
            gfx, d2d, g7_r, Some([48, 209, 88]),
            tr(lang, "Aplicar Pack Gaming (Ping + Música)", "Apply Gaming Pack (Ping + Music)"),
            ControlAction::ApplyWidgetPreset(4),
        );
        y += 7.0 * row_step + 6.0;

        // Data Inputs Group Card
        self.draw_group_box(d2d, c.left, y, w, 120.0);
        let mut iy = y + 8.0;
        let acc = [ar, ag, ab];
        let city_val = self.city_buf.clone();
        iy = self.draw_input_row(gfx, d2d, c.left + 12.0, iy, w - 24.0, tr(lang, "Ciudad clima:", "Weather city:"), &city_val, TextFieldId::WeatherCity, tr(lang, "Guardar", "Save"), acc);
        let stocks_val = self.stocks_buf.clone();
        iy = self.draw_input_row(gfx, d2d, c.left + 12.0, iy, w - 24.0, tr(lang, "Tickers bolsa:", "Stock tickers:"), &stocks_val, TextFieldId::StockTickers, tr(lang, "Guardar", "Save"), acc);
        let rem_val = self.reminder_buf.clone();
        let _ = self.draw_input_row(gfx, d2d, c.left + 12.0, iy, w - 24.0, tr(lang, "Nuevo aviso:", "Add reminder:"), &rem_val, TextFieldId::NewReminder, "+", acc);

        // 1-Click Curated Desktop Layout Presets Strip (4 studio layouts!)
        let py = y + 128.0;
        draw_text_left(
            gfx, d2d,
            tr(lang, "DISEÑOS 1-CLIC:", "1-CLICK LAYOUTS:"),
            D2D_RECT_F { left: c.left + 2.0, top: py, right: c.left + 112.0, bottom: py + 28.0 },
            10.0, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let presets = [
            (0usize, tr(lang, "Mínimo", "Minimal")),
            (1usize, tr(lang, "Productividad", "Productivity")),
            (3usize, tr(lang, "Música & PC", "Music & PC")),
            (2usize, tr(lang, "Dashboard Pro", "Dashboard Pro")),
        ];
        let pbw = (w - 114.0 - 18.0) / 4.0;
        for (i, &(pid, plbl)) in presets.iter().enumerate() {
            let px = c.left + 114.0 + i as f32 * (pbw + 6.0);
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: px, top: py, right: px + pbw, bottom: py + 28.0 },
                plbl,
                rgba(ar, ag, ab, 0.22), rgba(255, 255, 255, 0.96),
                ControlAction::ApplyWidgetPreset(pid),
            );
        }

        // Bottom Utility Buttons (3 evenly spaced clean columns spanning full width)
        let ubw = (w - 20.0) / 3.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: c.bottom - 34.0, right: c.left + ubw, bottom: c.bottom },
            tr(lang, "Elegir foto widget", "Pick photo image"),
            rgba(255, 255, 255, 0.10), rgba(255, 255, 255, 0.94),
            ControlAction::PickPhoto,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + ubw + 10.0, top: c.bottom - 34.0, right: c.left + ubw * 2.0 + 10.0, bottom: c.bottom },
            tr(lang, "Limpiar completados", "Clear done reminders"),
            rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.86),
            ControlAction::ClearDoneReminders,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - ubw, top: c.bottom - 34.0, right: c.right, bottom: c.bottom },
            tr(lang, "Restablecer orden", "Reset layout"),
            rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.86),
            ControlAction::ResetWidgets,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_input_row(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        value: &str,
        field_id: TextFieldId,
        btn_lbl: &str,
        accent: [u8; 3],
    ) -> f32 {
        let [ar, ag, ab] = accent;
        let focused = self.focused_field == Some(field_id);
        draw_text_left(
            gfx, d2d, label,
            D2D_RECT_F { left: x, top: y, right: x + 114.0, bottom: y + 30.0 },
            12.0, weight_medium(), rgba(255, 255, 255, 0.68),
        );
        let box_r = D2D_RECT_F { left: x + 118.0, top: y, right: x + w - 82.0, bottom: y + 30.0 };
        let rr = D2D1_ROUNDED_RECT { rect: box_r, radiusX: 8.0, radiusY: 8.0 };
        if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, if focused { 0.11 } else { 0.055 })) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if focused {
            if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.94)) {
                unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.3, None); }
            }
        }
        let disp = if focused { format!("{}|", value) } else { value.to_string() };
        draw_text_left(
            gfx, d2d, &disp,
            D2D_RECT_F { left: box_r.left + 10.0, top: box_r.top, right: box_r.right - 8.0, bottom: box_r.bottom },
            12.0, weight_normal(), rgba(255, 255, 255, 0.95),
        );
        self.hits.push(HitItem { rect: box_r, action: ControlAction::FocusField(field_id) });

        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: x + w - 74.0, top: y, right: x + w, bottom: y + 30.0 },
            btn_lbl,
            rgba(ar, ag, ab, 0.88), accent_contrast_fg([ar, ag, ab]),
            ControlAction::SubmitField(field_id),
        );
        y + 36.0
    }

    fn render_wallpapers_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let y0 = self.draw_header(
            gfx, d2d, c,
            tr(lang, "Fondos 4K UHD · Studio Pro", "4K UHD Wallpapers · Studio Pro"),
            tr(lang, "8 diseños 4K nativos (3840×2160) + 8 sedas 4K · sincronizados con Bloqueo iPhone", "8 native 4K UHD artworks (3840×2160) + 8 4K silks · synced with iPhone Lock"),
        );

        // Lazily decode compact 240x135 thumbnails ONLY while this tab is open (freed automatically on close!)
        for (i, preset) in WALLPAPER_PRESETS.iter().enumerate() {
            if let Some(asset_file) = preset.asset_file {
                if !self.wallpaper_thumbs.contains_key(&i) {
                    if let Some(bmp) = load_wallpaper_thumb_bitmap(gfx, d2d, asset_file) {
                        self.wallpaper_thumbs.insert(i, bmp);
                    }
                }
            }
        }

        let cols = 4;
        let gap = 12.0;
        let card_w = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let card_h = 84.0;

        for (i, preset) in WALLPAPER_PRESETS.iter().enumerate() {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            let r = D2D_RECT_F {
                left: c.left + col * (card_w + gap),
                top: y0 + row * (card_h + 26.0),
                right: c.left + col * (card_w + gap) + card_w,
                bottom: y0 + row * (card_h + 26.0) + card_h,
            };
            let hov = self.is_hovered(r);
            let active = cfg.active_wallpaper_preset == i && cfg.custom_wallpaper_path.is_empty();
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 14.0, radiusY: 14.0 };

            if let Some(bmp) = self.wallpaper_thumbs.get(&i) {
                // Real native 4K UHD Studio artwork live preview thumbnail!
                draw_cover_squircle_bitmap(gfx, d2d, bmp, r, 14.0, 1.0);
                let badge_r = D2D_RECT_F { left: r.left + 7.0, top: r.top + 7.0, right: r.left + 58.0, bottom: r.top + 23.0 };
                if let Some(bb) = solid_brush(d2d, rgba(8, 10, 16, 0.74)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 7.0, radiusY: 7.0 }, &bb); }
                }
                draw_liquid_glass_rim(d2d, badge_r, 7.0, 0.30, 0.10, 0.14, 0.75);
                draw_text_center(gfx, d2d, "✦ 4K UHD", badge_r, 8.4, weight_bold(), rgba(255, 255, 255, 0.95));
            } else {
                let c0 = rgba(
                    (preset.base[0] + preset.glow1.0[0] * 0.72).min(255.0) as u8,
                    (preset.base[1] + preset.glow1.0[1] * 0.72).min(255.0) as u8,
                    (preset.base[2] + preset.glow1.0[2] * 0.72).min(255.0) as u8,
                    1.0,
                );
                let c1 = rgba(
                    (preset.base[0] + preset.glow2.0[0] * 0.62).min(255.0) as u8,
                    (preset.base[1] + preset.glow2.0[1] * 0.62).min(255.0) as u8,
                    (preset.base[2] + preset.glow2.0[2] * 0.62).min(255.0) as u8,
                    1.0,
                );
                if let Some(bg) = linear_gradient_brush(
                    d2d,
                    D2D_POINT_2F { x: r.right, y: r.top },
                    D2D_POINT_2F { x: r.left, y: r.bottom },
                    c0,
                    c1,
                ) {
                    unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
                }
                draw_soft_glow_ellipse(
                    d2d,
                    r.left + card_w * 0.52,
                    r.top + card_h * 0.52,
                    card_w * 0.42,
                    card_h * 0.22,
                    preset.ribbon_rgb[0].min(255.0) as u8,
                    preset.ribbon_rgb[1].min(255.0) as u8,
                    preset.ribbon_rgb[2].min(255.0) as u8,
                    0.38,
                );
                if let Some(rb) = solid_brush(
                    d2d,
                    rgba(
                        preset.ribbon_rgb[0].min(255.0) as u8,
                        preset.ribbon_rgb[1].min(255.0) as u8,
                        preset.ribbon_rgb[2].min(255.0) as u8,
                        0.46,
                    ),
                ) {
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: r.left + 12.0, y: r.bottom - 26.0 },
                            D2D_POINT_2F { x: r.right - 12.0, y: r.top + 30.0 },
                            &rb,
                            2.0,
                            &gfx.round_stroke,
                        );
                    }
                }
            }

            let bd_col = if active {
                let [ar, ag, ab] = cfg.accent_rgb();
                rgba(ar, ag, ab, 1.0)
            } else if hov {
                rgba(255, 255, 255, 0.55)
            } else {
                rgba(255, 255, 255, 0.16)
            };
            if let Some(bd) = solid_brush(d2d, bd_col) {
                unsafe { d2d.DrawRoundedRectangle(&rr, &bd, if active { 2.4 } else { 1.0 }, None); }
            }

            // Crisp active checkmark badge in top-right corner
            if active {
                let cx = r.right - 14.0;
                let cy = r.top + 14.0;
                let [ar, ag, ab] = cfg.accent_rgb();
                if let Some(fb) = solid_brush(d2d, rgba(ar, ag, ab, 0.98)) {
                    unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 8.5, radiusY: 8.5 }, &fb); }
                }
                if let Some(cb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
                    unsafe {
                        d2d.DrawLine(D2D_POINT_2F { x: cx - 3.5, y: cy }, D2D_POINT_2F { x: cx - 0.8, y: cy + 2.8 }, &cb, 1.6, &gfx.round_stroke);
                        d2d.DrawLine(D2D_POINT_2F { x: cx - 0.8, y: cy + 2.8 }, D2D_POINT_2F { x: cx + 3.6, y: cy - 2.6 }, &cb, 1.6, &gfx.round_stroke);
                    }
                }
            }

            let name = match lang {
                Language::Es => preset.name_es,
                Language::En => preset.name_en,
            };
            draw_text_center(
                gfx, d2d, name,
                D2D_RECT_F { left: r.left, top: r.bottom + 5.0, right: r.right, bottom: r.bottom + 25.0 },
                11.5, if active { weight_semibold() } else { weight_medium() },
                if active { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.72) },
            );
            self.hits.push(HitItem { rect: r, action: ControlAction::ApplyWallpaper(i) });
        }

        let [ar, ag, ab] = cfg.accent_rgb();
        // Hardware Night Shift (Luz Nocturna) Studio Control Group Box
        let ns_y = y0 + 4.0 * (card_h + 26.0) + 4.0;
        self.draw_group_box(d2d, c.left, ns_y, w, 80.0);
        let ns_next = self.draw_studio_toggle_row(
            gfx, d2d, c.left, ns_y + 3.0, w,
            ([255, 168, 52], "SF_MOON"),
            tr(lang, "Luz Nocturna (Night Shift)", "Night Shift (Warm Display)"),
            tr(lang, "Hardware GPU · 0% CPU", "Hardware GPU · 0% CPU"),
            false,
            cfg.night_shift_enabled,
            ControlAction::ToggleNightShift,
            false,
        );
        let ns_norm = (cfg.night_shift_strength.clamp(0.20, 0.85) - 0.20) / (0.85 - 0.20);
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, ns_next + 1.0, w,
            tr(lang, "Calidez de pantalla", "Display Warmth"),
            &format!("{:.0}%", cfg.night_shift_strength.clamp(0.20, 0.85) * 100.0),
            ns_norm,
            SliderKind::NightShiftStrength,
            rgba(255, 162, 54, 0.96),
            true,
        );

        // iOS 26 Lock Screen Clock Style 4-way Segmented Picker
        let clk_y = c.bottom - 86.0;
        draw_text_left(
            gfx, d2d,
            tr(lang, "RELOJ BLOQUEO iOS 26", "iOS 26 LOCK CLOCK"),
            D2D_RECT_F { left: c.left + 2.0, top: clk_y, right: c.left + 178.0, bottom: clk_y + 34.0 },
            10.0, weight_bold(), rgba(255, 255, 255, 0.50),
        );
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 182.0, top: clk_y, right: c.right, bottom: clk_y + 34.0 },
            &[
                ("Liquid Glass", cfg.lock_clock_style == LockClockStyle::LiquidGlass, ControlAction::SetLockClockStyle(LockClockStyle::LiquidGlass)),
                ("Classic", cfg.lock_clock_style == LockClockStyle::Classic, ControlAction::SetLockClockStyle(LockClockStyle::Classic)),
                ("Rounded", cfg.lock_clock_style == LockClockStyle::Rounded, ControlAction::SetLockClockStyle(LockClockStyle::Rounded)),
                ("Editorial", cfg.lock_clock_style == LockClockStyle::Editorial, ControlAction::SetLockClockStyle(LockClockStyle::Editorial)),
            ],
            [ar, ag, ab],
        );

        let by = c.bottom - 40.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: by, right: c.left + 194.0, bottom: c.bottom },
            tr(lang, "Importar fondo...", "Import wallpaper..."),
            rgba(255, 255, 255, 0.12), rgba(255, 255, 255, 0.98),
            ControlAction::ImportWallpaper,
        );
        let lock_lbl = if cfg.iphone_lock_screen {
            tr(lang, "Bloqueo iOS 26: ON", "iOS 26 Lock: ON")
        } else {
            tr(lang, "Bloqueo iOS 26: OFF", "iOS 26 Lock: OFF")
        };
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 202.0, top: by, right: c.left + 382.0, bottom: c.bottom },
            lock_lbl,
            if cfg.iphone_lock_screen { rgba(48, 209, 88, 0.28) } else { rgba(255, 255, 255, 0.08) },
            rgba(255, 255, 255, 0.96),
            ControlAction::ToggleIphoneLock,
        );
        let idle_lbl = if cfg.lock_idle_minutes == 0 {
            tr(lang, "Auto: Off", "Idle: Off").to_string()
        } else {
            format!("Auto: {}m", cfg.lock_idle_minutes)
        };
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 390.0, top: by, right: c.left + 498.0, bottom: c.bottom },
            &idle_lbl,
            rgba(255, 255, 255, 0.10), rgba(255, 255, 255, 0.92),
            ControlAction::CycleLockIdle,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 506.0, top: by, right: c.right, bottom: c.bottom },
            tr(lang, "Probar (Ctrl+Alt+L)", "Preview (Ctrl+Alt+L)"),
            rgba(ar, ag, ab, 0.88), accent_contrast_fg([ar, ag, ab]),
            ControlAction::TriggerLockNow,
        );
    }

    fn render_updates_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        status: &UpdateStatus,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let [ar, ag, ab] = cfg.accent_rgb();
        let mut y = self.draw_header(
            gfx,
            d2d,
            c,
            tr(lang, "Actualización de Software", "Software Update"),
            tr(
                lang,
                "Actualizaciones automáticas .msi con verificación criptográfica SHA-256",
                "Automatic .msi updates with cryptographic SHA-256 verification",
            ),
        );

        // 1. Hero macOS Software Update Status Card
        let hero_h = 166.0;
        self.draw_group_box(d2d, c.left, y, w, hero_h);

        let logo = D2D_RECT_F {
            left: c.left + 20.0,
            top: y + 22.0,
            right: c.left + 76.0,
            bottom: y + 78.0,
        };
        if let Some(lbg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: logo.left, y: logo.top },
            D2D_POINT_2F { x: logo.right, y: logo.bottom },
            rgba(56, 152, 255, 1.0),
            rgba(132, 68, 245, 1.0),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: logo, radiusX: 15.0, radiusY: 15.0 },
                    &lbg,
                );
            }
        }
        draw_text_center(gfx, d2d, "A", logo, 28.0, weight_bold(), rgba(255, 255, 255, 0.98));

        let tx = logo.right + 18.0;
        draw_text_left(
            gfx, d2d, "Aether Interface Pro",
            D2D_RECT_F { left: tx, top: y + 20.0, right: c.right - 120.0, bottom: y + 44.0 },
            17.5, weight_bold(), rgba(255, 255, 255, 0.98),
        );
        // Installed version pill
        let ver_r = D2D_RECT_F { left: c.right - 104.0, top: y + 22.0, right: c.right - 20.0, bottom: y + 44.0 };
        if let Some(vb) = solid_brush(d2d, rgba(ar, ag, ab, 0.24)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ver_r, radiusX: 8.0, radiusY: 8.0 }, &vb); }
        }
        draw_text_center(gfx, d2d, &format!("v{}", CURRENT_VERSION), ver_r, 11.2, weight_bold(), rgba(255, 255, 255, 0.96));

        let (status_txt, status_col) = match status {
            UpdateStatus::Idle => (
                tr(lang, "Pulsa «Buscar actualizaciones» para comprobar nuevas versiones.", "Click «Check for Updates» to check for new releases.").to_string(),
                rgba(255, 255, 255, 0.64),
            ),
            UpdateStatus::Checking => (
                tr(lang, "Buscando nuevas versiones en el servidor...", "Checking update server for new versions...").to_string(),
                rgba(100, 198, 255, 0.96),
            ),
            UpdateStatus::UpToDate { checked_at } => (
                match lang {
                    Language::Es => format!("✓ Tu versión v{} está actualizada (comprobado a las {})", CURRENT_VERSION, checked_at),
                    Language::En => format!("✓ Aether v{} is up to date (checked at {})", CURRENT_VERSION, checked_at),
                },
                rgba(48, 209, 88, 0.98),
            ),
            UpdateStatus::Available(rel) => (
                match lang {
                    Language::Es => format!("★ ¡Nueva versión v{} disponible! ({})", rel.version, if rel.published_at.is_empty() { "Lista para instalar" } else { &rel.published_at }),
                    Language::En => format!("★ New version v{} available! ({})", rel.version, if rel.published_at.is_empty() { "Ready to install" } else { &rel.published_at }),
                },
                rgba(56, 224, 168, 0.99),
            ),
            UpdateStatus::Downloading { version, progress_pct } => (
                match lang {
                    Language::Es => format!("Descargando AetherInterface-{}-x64.msi... {}%", version, progress_pct),
                    Language::En => format!("Downloading AetherInterface-{}-x64.msi... {}%", version, progress_pct),
                },
                rgba(100, 198, 255, 0.98),
            ),
            UpdateStatus::Installing { version } => (
                match lang {
                    Language::Es => format!("Instalando v{} con Windows Installer (.msi)...", version),
                    Language::En => format!("Installing v{} with Windows Installer (.msi)...", version),
                },
                rgba(48, 209, 88, 0.98),
            ),
            UpdateStatus::Error(err) => (err.clone(), rgba(255, 118, 112, 0.98)),
        };
        draw_text_left(
            gfx, d2d, &status_txt,
            D2D_RECT_F { left: tx, top: y + 48.0, right: c.right - 20.0, bottom: y + 84.0 },
            12.4, weight_medium(), status_col,
        );

        // Progress bar during download OR action buttons!
        if let UpdateStatus::Downloading { progress_pct, .. } = status {
            let pb = D2D_RECT_F { left: c.left + 20.0, top: y + 114.0, right: c.right - 20.0, bottom: y + 124.0 };
            if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pb, radiusX: 5.0, radiusY: 5.0 }, &tb); }
            }
            let fw = ((pb.right - pb.left) * (*progress_pct as f32 / 100.0)).max(12.0);
            if let Some(fb) = solid_brush(d2d, rgba(ar, ag, ab, 0.96)) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: (pb.left + fw).min(pb.right), ..pb }, radiusX: 5.0, radiusY: 5.0 },
                        &fb,
                    );
                }
            }
        } else if let UpdateStatus::Available(rel) = status {
            let install_lbl = match lang {
                Language::Es => format!("Descargar e instalar v{} (.msi)", rel.version),
                Language::En => format!("Download & Install v{} (.msi)", rel.version),
            };
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: c.left + 20.0, top: y + 108.0, right: c.left + 310.0, bottom: y + 144.0 },
                &install_lbl,
                rgba(48, 209, 88, 0.90),
                rgba(255, 255, 255, 0.99),
                ControlAction::InstallUpdate,
            );
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: c.left + 322.0, top: y + 108.0, right: c.left + 492.0, bottom: y + 144.0 },
                tr(lang, "Volver a comprobar", "Check again"),
                rgba(255, 255, 255, 0.10),
                rgba(255, 255, 255, 0.94),
                ControlAction::CheckUpdates,
            );
        } else {
            let busy = matches!(status, UpdateStatus::Checking | UpdateStatus::Installing { .. });
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: c.left + 20.0, top: y + 108.0, right: c.left + 256.0, bottom: y + 144.0 },
                if busy {
                    tr(lang, "Comprobando...", "Checking...")
                } else {
                    tr(lang, "Buscar actualizaciones ahora", "Check for Updates Now")
                },
                rgba(ar, ag, ab, if busy { 0.45 } else { 0.92 }),
                rgba(255, 255, 255, 0.99),
                ControlAction::CheckUpdates,
            );
        }
        y += hero_h + 14.0;

        // 2. Release Notes / Distribution Guide Card
        let notes_h = 114.0;
        self.draw_group_box(d2d, c.left, y, w, notes_h);
        draw_text_left(
            gfx, d2d,
            tr(lang, "NOVEDADES Y PUBLICACIÓN GLOBAL", "RELEASE NOTES & GLOBAL UPDATES"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 10.0, right: c.right - 16.0, bottom: y + 26.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let notes_body = match status {
            UpdateStatus::Available(rel) if !rel.notes.is_empty() => rel.notes.clone(),
            _ => tr(
                lang,
                "Cuando publiques una nueva versión (ejecutando Compilar_Instalador_MSI.bat y subiendo el .msi + version.json a GitHub Releases o a tu servidor), todos los usuarios con Aether instalado recibirán el aviso y actualizarán en 1 clic sin perder sus ajustes.",
                "When you publish a new release (via Compilar_Instalador_MSI.bat and uploading the .msi + version.json to GitHub Releases or your web host), all installed users will automatically receive the update in 1 click without losing settings.",
            )
            .to_string(),
        };
        draw_text_aligned(
            gfx, d2d, &notes_body,
            D2D_RECT_F { left: c.left + 16.0, top: y + 32.0, right: c.right - 16.0, bottom: y + notes_h - 10.0 },
            11.8, weight_normal(), rgba(255, 255, 255, 0.78),
            windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
            true,
        );
        y += notes_h + 14.0;

        // 3. Auto-Check Toggle + Editable Update Feed URL Card
        self.draw_group_box(d2d, c.left, y, w, 122.0);
        let gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, y, w,
            tr(lang, "Buscar actualizaciones automáticamente al iniciar", "Automatically check for updates on startup"),
            "",
            cfg.auto_check_updates,
            ControlAction::ToggleAutoUpdates,
            false,
        );
        self.draw_row_divider(d2d, c.left, gy, w);
        let url_val = self.update_url_buf.clone();
        let _ = self.draw_input_row(
            gfx, d2d, c.left + 12.0, gy + 12.0, w - 24.0,
            tr(lang, "Origen URL:", "Update feed:"),
            &url_val,
            TextFieldId::UpdateFeedUrl,
            tr(lang, "Guardar", "Save"),
            [ar, ag, ab],
        );
        draw_text_left(
            gfx, d2d,
            tr(lang, "Acepta \"github:usuario/repo\", API de GitHub Releases o URL de version.json (Ctrl+V para pegar)", "Supports \"github:owner/repo\", GitHub Releases API, or any version.json URL (Ctrl+V to paste)"),
            D2D_RECT_F { left: c.left + 16.0, top: gy + 48.0, right: c.right - 16.0, bottom: gy + 72.0 },
            10.2, weight_normal(), rgba(255, 255, 255, 0.44),
        );

        // 4. Bottom utility buttons
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: c.bottom - 38.0, right: c.left + 230.0, bottom: c.bottom },
            tr(lang, "Restaurar URL por defecto", "Reset default feed URL"),
            rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.90),
            ControlAction::ResetUpdateUrl,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 242.0, top: c.bottom - 38.0, right: c.left + 470.0, bottom: c.bottom },
            tr(lang, "Abrir carpeta del ejecutable", "Open install folder"),
            rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.90),
            ControlAction::OpenInstallFolder,
        );
    }

    pub fn handle_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        match msg {
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;

                let hit = self
                    .hits
                    .iter()
                    .find(|h| lx >= h.rect.left && lx <= h.rect.right && ly >= h.rect.top && ly <= h.rect.bottom)
                    .map(|h| h.action.clone());

                if let Some(act) = hit {
                    self.focused_field = None;
                    match act {
                        ControlAction::Close => self.close(),
                        ControlAction::Tab(t) => self.tab = t,
                        ControlAction::SetLang(l) => {
                            cfg.language = l;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::RefreshNetData);
                        }
                        ControlAction::ToggleHideTaskbar => actions.push(AppAction::ToggleTaskbar),
                        ControlAction::ToggleMacStartMenu => {
                            cfg.macos_start_menu = !cfg.macos_start_menu;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.macos_start_menu {
                                    tr(cfg.language, "Launchpad macOS (Tecla Win) activado", "macOS Launchpad (Win Key) enabled").into()
                                } else {
                                    tr(cfg.language, "Menú Inicio de Windows restaurado", "Native Windows Start Menu restored").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleMacAltTab => {
                            cfg.macos_alt_tab = !cfg.macos_alt_tab;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.macos_alt_tab {
                                    tr(cfg.language, "Alt + Tab macOS 26 Liquid Glass activado", "macOS 26 Liquid Glass Alt+Tab ON").into()
                                } else {
                                    tr(cfg.language, "Alt + Tab nativo de Windows restaurado", "Native Windows Alt+Tab restored").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleAltTabLivePreviews => {
                            cfg.alttab_live_previews = !cfg.alttab_live_previews;
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.alttab_live_previews {
                                    tr(cfg.language, "Alt+Tab: Vista previa en vivo GPU ON", "Alt+Tab: Live GPU Previews ON").into()
                                } else {
                                    tr(cfg.language, "Alt+Tab: Modo iconos compactos", "Alt+Tab: Compact Icons mode").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ApplyQuickProfile(pid) => {
                            actions.push(AppAction::ApplyQuickProfile(pid));
                        }
                        ControlAction::OpenControlCenter => {
                            self.close();
                            actions.push(AppAction::ToggleControlCenter);
                        }
                        ControlAction::ToggleBlockWinInGames => {
                            cfg.block_win_key_in_games = !cfg.block_win_key_in_games;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.block_win_key_in_games {
                                    tr(cfg.language, "Modo Juego: tecla Win bloqueada en juegos", "Game Mode: Win key blocked in games").into()
                                } else {
                                    tr(cfg.language, "Tecla Win abre Launchpad en juegos", "Win key opens Launchpad in games").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleCustomDesktopMenu => {
                            cfg.custom_desktop_menu = !cfg.custom_desktop_menu;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.custom_desktop_menu {
                                    tr(cfg.language, "Clic derecho macOS Liquid Glass activado", "macOS Liquid Glass context menu ON").into()
                                } else {
                                    tr(cfg.language, "Clic derecho nativo de Windows restaurado", "Native Windows right-click restored").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleMacDesktopIcons => actions.push(AppAction::ToggleMacDesktopIcons),
                        ControlAction::ToggleMacosCursor => actions.push(AppAction::ToggleMacosCursor),
                        ControlAction::ToggleStartWithWindows => {
                            cfg.start_with_windows = !cfg.start_with_windows;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::ToggleHotCorners => {
                            cfg.hot_corners_enabled = !cfg.hot_corners_enabled;
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.hot_corners_enabled {
                                    tr(cfg.language, "Esquinas activas activadas", "Hot Corners enabled").into()
                                } else {
                                    tr(cfg.language, "Esquinas activas desactivadas", "Hot Corners disabled").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::CycleHotCorner(cid) => {
                            let next = match cid {
                                0 => { cfg.hot_corner_tl = cfg.hot_corner_tl.next(); cfg.hot_corner_tl }
                                1 => { cfg.hot_corner_tr = cfg.hot_corner_tr.next(); cfg.hot_corner_tr }
                                2 => { cfg.hot_corner_bl = cfg.hot_corner_bl.next(); cfg.hot_corner_bl }
                                _ => { cfg.hot_corner_br = cfg.hot_corner_br.next(); cfg.hot_corner_br }
                            };
                            cfg.hot_corners_enabled = true;
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                format!("Hot Corner: {}", next.label(cfg.language)),
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::SetAccentTheme(th) => {
                            cfg.accent_theme = th;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::OpenSpotlight => {
                            self.close();
                            actions.push(AppAction::OpenSpotlight);
                        }
                        ControlAction::StartColorPicker => {
                            self.close();
                            actions.push(AppAction::StartColorPicker);
                        }
                        ControlAction::OpenConfigFolder => {
                            actions.push(AppAction::OpenConfigFolder);
                        }
                        ControlAction::ExportConfig => {
                            actions.push(AppAction::ExportConfig);
                        }
                        ControlAction::ImportConfig => {
                            actions.push(AppAction::ImportConfig);
                        }
                        ControlAction::ResetAllDefaults => {
                            let now = Instant::now();
                            if self.reset_confirm_until.map(|t| now < t).unwrap_or(false) {
                                self.reset_confirm_until = None;
                                actions.push(AppAction::ResetAllDefaults);
                            } else {
                                self.reset_confirm_until = Some(now + std::time::Duration::from_secs(4));
                                actions.push(AppAction::ShowIslandToast(
                                    tr(cfg.language, "Pulsa otra vez para restablecer todo", "Click again to reset all defaults").into(),
                                    [255, 159, 10],
                                ));
                            }
                        }
                        ControlAction::CopyDiagnostics => {
                            actions.push(AppAction::CopyDiagnostics);
                        }
                        ControlAction::QuitAndRestore => actions.push(AppAction::QuitAndRestore),

                        ControlAction::ToggleShowDock => actions.push(AppAction::ToggleDock),
                        ControlAction::ToggleTrayCapsule => {
                            cfg.show_tray_capsule = !cfg.show_tray_capsule;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::ToggleDockHoverPreviews => {
                            cfg.dock_hover_previews = !cfg.dock_hover_previews;
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.dock_hover_previews {
                                    tr(cfg.language, "Vista previa GPU en el Dock activada", "Dock live GPU previews ON").into()
                                } else {
                                    tr(cfg.language, "Vista previa GPU en el Dock desactivada", "Dock live GPU previews OFF").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleDodgeWindows => {
                            cfg.dock_dodge_windows = !cfg.dock_dodge_windows;
                            cfg.save();
                        }
                        ControlAction::ToggleAlwaysAutoHide => {
                            cfg.dock_always_auto_hide = !cfg.dock_always_auto_hide;
                            cfg.save();
                        }
                        ControlAction::ToggleSyncPins => {
                            cfg.dock_sync_taskbar_pins = !cfg.dock_sync_taskbar_pins;
                            cfg.save();
                            actions.push(AppAction::RefreshDockIcons);
                        }
                        ControlAction::ToggleDockSpotlight => {
                            cfg.dock_show_spotlight = !cfg.dock_show_spotlight;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::ToggleDockDownloads => {
                            cfg.dock_show_downloads = !cfg.dock_show_downloads;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::ToggleDockTrash => {
                            cfg.dock_show_trash = !cfg.dock_show_trash;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::SetDockMaterial(m) => {
                            cfg.dock_material = m;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::ToggleMacAppIcons => {
                            cfg.macos_app_icons = !cfg.macos_app_icons;
                            cfg.save();
                            actions.push(AppAction::RefreshDockIcons);
                        }
                        ControlAction::ToggleSnapZones => {
                            cfg.snap_zones_enabled = !cfg.snap_zones_enabled;
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.snap_zones_enabled {
                                    tr(cfg.language, "Zonas Snap al arrastrar activadas", "Drag-to-Top Snap Zones ON").into()
                                } else {
                                    tr(cfg.language, "Zonas Snap desactivadas", "Drag-to-Top Snap Zones OFF").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::SetDesktopIconScale(sc) => {
                            actions.push(AppAction::SetDesktopIconScale(sc));
                        }
                        ControlAction::Slider(sk, sr) => {
                            let n = ((lx - sr.left) / (sr.right - sr.left).max(1.0)).clamp(0.0, 1.0);
                            apply_slider_value(cfg, sk, n);
                            cfg.save();
                            self.dragging_slider = Some((sk, sr));
                            unsafe { SetCapture(self.hwnd); }
                            if sk == SliderKind::CursorScale {
                                actions.push(AppAction::ApplyMacosCursorScale);
                            } else if sk == SliderKind::NightShiftStrength {
                                actions.push(AppAction::ApplyNightShiftStrength);
                            } else {
                                actions.push(AppAction::ApplyConfigChanges);
                            }
                        }
                        ControlAction::SetIconTint(t) => {
                            cfg.icon_tint = t;
                            cfg.save();
                            actions.push(AppAction::RefreshDockIcons);
                        }
                        ControlAction::AddCustomApp => {
                            if let Some(path) = open_file_dialog(
                                self.hwnd,
                                "Aplicaciones (*.exe;*.lnk)|*.exe;*.lnk|Todos (*.*)|*.*",
                                tr(cfg.language, "Seleccionar aplicación", "Select application"),
                            ) {
                                let name = std::path::Path::new(&path)
                                    .file_stem()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_else(|| "App".into());
                                cfg.hidden_pin_paths.retain(|p| !p.eq_ignore_ascii_case(&path));
                                cfg.custom_pins.push(CustomPin { name, target_path: path, args: String::new() });
                                cfg.save();
                                actions.push(AppAction::RefreshDockIcons);
                            }
                        }

                        ControlAction::ToggleShowIsland => actions.push(AppAction::ToggleIsland),
                        ControlAction::ToggleShowMenuBar => {
                            cfg.show_menu_bar = !cfg.show_menu_bar;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::ToggleShowOsdHud => {
                            cfg.show_osd_hud = !cfg.show_osd_hud;
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.show_osd_hud {
                                    tr(cfg.language, "OSD Liquid Glass activado", "Liquid Glass OSD HUD ON").into()
                                } else {
                                    tr(cfg.language, "OSD Liquid Glass desactivado", "Liquid Glass OSD HUD OFF").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleIslandHover => {
                            cfg.island_expand_on_hover = !cfg.island_expand_on_hover;
                            cfg.save();
                        }
                        ControlAction::ToggleIslandScrollVol => {
                            cfg.island_scroll_volume = !cfg.island_scroll_volume;
                            cfg.save();
                        }
                        ControlAction::ToggleIslandCharging => {
                            cfg.island_show_charging_alerts = !cfg.island_show_charging_alerts;
                            cfg.save();
                        }
                        ControlAction::ToggleSiriEnabled => {
                            cfg.siri_enabled = !cfg.siri_enabled;
                            cfg.save();
                            actions.push(AppAction::SyncSiriConfig);
                        }
                        ControlAction::ToggleSiriWakeWord => {
                            cfg.siri_wake_word = !cfg.siri_wake_word;
                            cfg.save();
                            actions.push(AppAction::SyncSiriConfig);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.siri_wake_word {
                                    tr(cfg.language, "Escucha «Oye Siri» activada (anti-ruido V3)", "«Hey Siri» wake word ON (anti-noise V3)").into()
                                } else {
                                    tr(cfg.language, "Siri en modo manual (Ctrl+Alt+Space)", "Siri manual mode (Ctrl+Alt+Space)").into()
                                },
                                [176, 98, 255],
                            ));
                        }
                        ControlAction::SetSiriSensitivity(s) => {
                            cfg.siri_sensitivity = s.min(2);
                            cfg.save();
                            actions.push(AppAction::SyncSiriConfig);
                        }
                        ControlAction::ToggleSiriVoiceReply => {
                            cfg.siri_voice_reply = !cfg.siri_voice_reply;
                            cfg.save();
                            actions.push(AppAction::SyncSiriConfig);
                        }
                        ControlAction::TriggerSiriNow => {
                            self.close();
                            actions.push(AppAction::TriggerSiri);
                        }
                        ControlAction::StartTimer(m) => actions.push(AppAction::StartQuickTimer(m)),

                        ControlAction::ToggleShowWidgets => actions.push(AppAction::ToggleWidgets),
                        ControlAction::ToggleWidgetsLocked => {
                            cfg.widgets_locked = !cfg.widgets_locked;
                            cfg.save();
                            actions.push(AppAction::SyncWidgetsVisibility);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.widgets_locked {
                                    tr(cfg.language, "Widgets bloqueados", "Widgets locked").into()
                                } else {
                                    tr(cfg.language, "Widgets desbloqueados", "Widgets unlocked").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleFahrenheit => {
                            cfg.use_fahrenheit = !cfg.use_fahrenheit;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.use_fahrenheit {
                                    tr(cfg.language, "Temperatura: °F", "Temperature: °F").into()
                                } else {
                                    tr(cfg.language, "Temperatura: °C", "Temperature: °C").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::CycleWidgetOpacity => {
                            cfg.widget_opacity = if cfg.widget_opacity >= 0.94 {
                                0.85
                            } else if cfg.widget_opacity >= 0.78 {
                                0.70
                            } else {
                                1.0
                            };
                            cfg.save();
                            actions.push(AppAction::SyncWidgetsVisibility);
                        }
                        ControlAction::SetWidgetStyle(st) => {
                            cfg.widget_style = st;
                            cfg.save();
                            actions.push(AppAction::SyncWidgetsVisibility);
                        }
                        ControlAction::ToggleWidgetKind(k) => {
                            let p = cfg.widget_placement_mut(k);
                            p.enabled = !p.enabled;
                            // Auto-enable master Widgets switch when turning any widget ON so user sees it right away!
                            if p.enabled && !cfg.show_widgets {
                                cfg.show_widgets = true;
                            }
                            cfg.save();
                            actions.push(AppAction::SyncWidgetsVisibility);
                        }
                        ControlAction::SetWidgetSize(k, sz) => {
                            let p = cfg.widget_placement_mut(k);
                            p.size = sz;
                            p.enabled = true;
                            if !cfg.show_widgets {
                                cfg.show_widgets = true;
                            }
                            cfg.save();
                            actions.push(AppAction::SyncWidgetsVisibility);
                        }
                        ControlAction::ApplyWidgetPreset(pid) => {
                            actions.push(AppAction::ApplyWidgetLayoutPreset(pid));
                        }
                        ControlAction::FocusField(fid) => self.focused_field = Some(fid),
                        ControlAction::SubmitField(fid) => self.commit_field(fid, cfg, actions),
                        ControlAction::ClearDoneReminders => {
                            cfg.reminders.retain(|r| !r.done);
                            cfg.save();
                            actions.push(AppAction::SyncWidgetsVisibility);
                        }
                        ControlAction::ResetWidgets => actions.push(AppAction::ResetWidgetPositions),
                        ControlAction::PickPhoto => actions.push(AppAction::PickPhotoWidgetImage),

                        ControlAction::ApplyWallpaper(idx) => actions.push(AppAction::ApplyWallpaperPreset(idx)),
                        ControlAction::ImportWallpaper => actions.push(AppAction::ImportCustomWallpaper),
                        ControlAction::ToggleNightShift => actions.push(AppAction::ToggleNightShift),
                        ControlAction::ToggleIphoneLock => {
                            cfg.iphone_lock_screen = !cfg.iphone_lock_screen;
                            cfg.save();
                        }
                        ControlAction::SetLockClockStyle(st) => {
                            cfg.lock_clock_style = st;
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                tr(cfg.language, "Estilo de reloj iOS 26 guardado", "iOS 26 Lock Clock style saved").into(),
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::CycleLockIdle => {
                            cfg.lock_idle_minutes = match cfg.lock_idle_minutes {
                                0 => 2,
                                2 => 5,
                                5 => 10,
                                _ => 0,
                            };
                            cfg.save();
                        }
                        ControlAction::TriggerLockNow => {
                            self.close();
                            actions.push(AppAction::LockPc);
                        }

                        ControlAction::ToggleAutoUpdates => {
                            cfg.auto_check_updates = !cfg.auto_check_updates;
                            cfg.save();
                        }
                        ControlAction::CheckUpdates => {
                            actions.push(AppAction::CheckForUpdates { silent: false });
                        }
                        ControlAction::InstallUpdate => {
                            actions.push(AppAction::DownloadAndInstallUpdate);
                        }
                        ControlAction::ResetUpdateUrl => {
                            cfg.update_feed_url = DEFAULT_UPDATE_FEED_URL.to_string();
                            self.update_url_buf = cfg.update_feed_url.clone();
                            cfg.save();
                        }
                        ControlAction::OpenInstallFolder => {
                            if let Ok(exe) = std::env::current_exe() {
                                if let Some(parent) = exe.parent() {
                                    launch_path(&parent.to_string_lossy(), "");
                                }
                            }
                        }
                    }
                    self.dirty = true;
                } else {
                    self.focused_field = None;
                    let mut pt = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut pt);
                        SetCapture(self.hwnd);
                    }
                    self.dragging_win = true;
                    self.drag_off_x = pt.x - self.x_px;
                    self.drag_off_y = pt.y - self.y_px;
                    self.dirty = true;
                }
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.mouse_local = Some((lx, ly));

                if let Some((sk, sr)) = self.dragging_slider {
                    let n = ((lx - sr.left) / (sr.right - sr.left).max(1.0)).clamp(0.0, 1.0);
                    apply_slider_value(cfg, sk, n);
                    if sk == SliderKind::NightShiftStrength {
                        actions.push(AppAction::ApplyNightShiftStrength);
                    } else if sk != SliderKind::CursorScale {
                        actions.push(AppAction::ApplyConfigChanges);
                    }
                    self.dirty = true;
                } else if self.dragging_win {
                    let mut pt = POINT::default();
                    unsafe { let _ = GetCursorPos(&mut pt); }
                    self.x_px = pt.x - self.drag_off_x;
                    self.y_px = pt.y - self.drag_off_y;
                    unsafe {
                        let _ = SetWindowPos(
                            self.hwnd, HWND_TOP, self.x_px, self.y_px, 0, 0,
                            SWP_NOSIZE | SWP_SHOWWINDOW,
                        );
                    }
                } else {
                    // Redraw ONLY when hovering over a different control (zero unnecessary CPU!)
                    let hovered_idx = self.hits.iter().position(|h| {
                        lx >= h.rect.left && lx <= h.rect.right && ly >= h.rect.top && ly <= h.rect.bottom
                    });
                    if hovered_idx != self.last_hovered_idx {
                        self.last_hovered_idx = hovered_idx;
                        self.dirty = true;
                    }
                }
            }
            WM_LBUTTONUP => {
                if let Some((sk, _)) = self.dragging_slider {
                    cfg.save();
                    if sk == SliderKind::CursorScale {
                        actions.push(AppAction::ApplyMacosCursorScale);
                    }
                }
                self.dragging_slider = None;
                self.dragging_win = false;
                unsafe { let _ = ReleaseCapture(); }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    if self.focused_field.is_some() {
                        self.focused_field = None;
                        self.dirty = true;
                    } else {
                        self.close();
                    }
                } else if self.focused_field.is_none() {
                    let next_tab = match vk {
                        0x31 => Some(SettingsTab::General),
                        0x32 => Some(SettingsTab::Dock),
                        0x33 => Some(SettingsTab::Island),
                        0x34 => Some(SettingsTab::Widgets),
                        0x35 => Some(SettingsTab::Wallpapers),
                        0x36 => Some(SettingsTab::Updates),
                        _ => None,
                    };
                    if let Some(t) = next_tab {
                        if self.tab != t {
                            self.tab = t;
                            self.dirty = true;
                        }
                    }
                }
            }
            WM_CHAR => {
                if let Some(fid) = self.focused_field {
                    let ch = wparam.0 as u32;
                    let max_len = if fid == TextFieldId::UpdateFeedUrl { 180 } else { 48 };
                    let buf = match fid {
                        TextFieldId::WeatherCity => &mut self.city_buf,
                        TextFieldId::StockTickers => &mut self.stocks_buf,
                        TextFieldId::NewReminder => &mut self.reminder_buf,
                        TextFieldId::UpdateFeedUrl => &mut self.update_url_buf,
                    };
                    if ch == 8 {
                        buf.pop();
                    } else if ch == 22 {
                        // Ctrl+V paste into focused settings input!
                        if let Some(clip) = read_clipboard_text() {
                            for c in clip.chars() {
                                if !c.is_control() && buf.len() < max_len {
                                    buf.push(c);
                                }
                            }
                        }
                    } else if ch == 13 {
                        self.commit_field(fid, cfg, actions);
                    } else if ch == 27 {
                        self.focused_field = None;
                    } else if let Some(c) = char::from_u32(ch) {
                        if !c.is_control() && buf.len() < max_len {
                            buf.push(c);
                        }
                    }
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn commit_field(&mut self, fid: TextFieldId, cfg: &mut AppConfig, actions: &mut Vec<AppAction>) {
        match fid {
            TextFieldId::WeatherCity => {
                let c = self.city_buf.trim().to_string();
                if !c.is_empty() {
                    cfg.weather_city = c;
                    cfg.save();
                    actions.push(AppAction::RefreshNetData);
                }
            }
            TextFieldId::StockTickers => {
                let list: Vec<String> = self
                    .stocks_buf
                    .split(',')
                    .map(|s| s.trim().to_uppercase())
                    .filter(|s| !s.is_empty())
                    .take(3)
                    .collect();
                if !list.is_empty() {
                    cfg.stock_tickers = list;
                    cfg.save();
                    actions.push(AppAction::RefreshNetData);
                }
            }
            TextFieldId::NewReminder => {
                let t = self.reminder_buf.trim().to_string();
                if !t.is_empty() {
                    cfg.reminders.insert(0, ReminderItem { text: t, done: false });
                    self.reminder_buf.clear();
                    cfg.save();
                    actions.push(AppAction::SyncWidgetsVisibility);
                }
            }
            TextFieldId::UpdateFeedUrl => {
                let u = self.update_url_buf.trim().to_string();
                cfg.update_feed_url = if u.is_empty() {
                    DEFAULT_UPDATE_FEED_URL.to_string()
                } else {
                    u
                };
                self.update_url_buf = cfg.update_feed_url.clone();
                cfg.save();
                actions.push(AppAction::CheckForUpdates { silent: false });
            }
        }
        self.focused_field = None;
    }
}

fn draw_sidebar_tab_icon(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    tab: SettingsTab,
    ib: D2D_RECT_F,
) {
    let cx = (ib.left + ib.right) * 0.5;
    let cy = (ib.top + ib.bottom) * 0.5;
    let Some(wb) = solid_brush(d2d, rgba(255, 255, 255, 0.98)) else { return };
    let Some(wdim) = solid_brush(d2d, rgba(255, 255, 255, 0.50)) else { return };
    unsafe {
        match tab {
            SettingsTab::General => {
                // Two sleek horizontal preference sliders with knobs
                d2d.DrawLine(D2D_POINT_2F { x: cx - 6.5, y: cy - 3.2 }, D2D_POINT_2F { x: cx + 6.5, y: cy - 3.2 }, &wdim, 1.5, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx - 6.5, y: cy + 3.2 }, D2D_POINT_2F { x: cx + 6.5, y: cy + 3.2 }, &wdim, 1.5, &gfx.round_stroke);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 2.2, y: cy - 3.2 }, radiusX: 2.4, radiusY: 2.4 }, &wb);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 2.4, y: cy + 3.2 }, radiusX: 2.4, radiusY: 2.4 }, &wb);
            }
            SettingsTab::Dock => {
                // Dock capsule base + 3 mini square app icons
                let tray = D2D_RECT_F { left: cx - 7.5, top: cy + 1.5, right: cx + 7.5, bottom: cy + 6.0 };
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tray, radiusX: 2.2, radiusY: 2.2 }, &wdim);
                for dx in [-4.6f32, 0.0, 4.6] {
                    let sq = D2D_RECT_F { left: cx + dx - 1.7, top: cy - 4.2, right: cx + dx + 1.7, bottom: cy - 0.8 };
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sq, radiusX: 1.0, radiusY: 1.0 }, &wb);
                }
            }
            SettingsTab::Island => {
                // Dynamic Island capsule with glowing camera dot + mini audio bars
                let pill = D2D_RECT_F { left: cx - 7.5, top: cy - 3.6, right: cx + 7.5, bottom: cy + 3.6 };
                if let Some(dk) = solid_brush(d2d, rgba(14, 14, 18, 0.92)) {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pill, radiusX: 3.6, radiusY: 3.6 }, &dk);
                }
                d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pill, radiusX: 3.6, radiusY: 3.6 }, &wb, 1.0, None);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 3.6, y: cy }, radiusX: 1.6, radiusY: 1.6 }, &wb);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 1.2, y: cy - 1.5 }, D2D_POINT_2F { x: cx + 1.2, y: cy + 1.5 }, &wb, 1.2, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 3.8, y: cy - 2.2 }, D2D_POINT_2F { x: cx + 3.8, y: cy + 2.2 }, &wb, 1.2, &gfx.round_stroke);
            }
            SettingsTab::Widgets => {
                // Authentic iPhone iOS multi-size widget grid (2 S squares + 1 M wide rectangle)
                let s1 = D2D_RECT_F { left: cx - 6.5, top: cy - 6.5, right: cx - 1.0, bottom: cy - 1.0 };
                let s2 = D2D_RECT_F { left: cx + 1.0, top: cy - 6.5, right: cx + 6.5, bottom: cy - 1.0 };
                let m1 = D2D_RECT_F { left: cx - 6.5, top: cy + 1.2, right: cx + 6.5, bottom: cy + 6.5 };
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: s1, radiusX: 1.8, radiusY: 1.8 }, &wb);
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: s2, radiusX: 1.8, radiusY: 1.8 }, &wdim);
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: m1, radiusX: 1.8, radiusY: 1.8 }, &wb);
            }
            SettingsTab::Wallpapers => {
                // Mountain silhouette & glowing sun inside clean frame
                let fr = D2D_RECT_F { left: cx - 6.8, top: cy - 5.8, right: cx + 6.8, bottom: cy + 5.8 };
                d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fr, radiusX: 2.2, radiusY: 2.2 }, &wb, 1.25, None);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 3.0, y: cy - 2.2 }, radiusX: 1.5, radiusY: 1.5 }, &wb);
                d2d.DrawLine(D2D_POINT_2F { x: cx - 5.2, y: cy + 4.4 }, D2D_POINT_2F { x: cx - 1.2, y: cy - 0.6 }, &wb, 1.5, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx - 1.2, y: cy - 0.6 }, D2D_POINT_2F { x: cx + 2.4, y: cy + 3.2 }, &wb, 1.5, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 2.4, y: cy + 3.2 }, D2D_POINT_2F { x: cx + 5.0, y: cy + 0.8 }, &wdim, 1.4, &gfx.round_stroke);
            }
            SettingsTab::Updates => {
                // Sleek vector downward update arrow into horizontal tray
                d2d.DrawLine(D2D_POINT_2F { x: cx, y: cy - 5.8 }, D2D_POINT_2F { x: cx, y: cy + 2.2 }, &wb, 1.7, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx - 3.6, y: cy - 1.2 }, D2D_POINT_2F { x: cx, y: cy + 2.5 }, &wb, 1.7, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 3.6, y: cy - 1.2 }, D2D_POINT_2F { x: cx, y: cy + 2.5 }, &wb, 1.7, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx - 5.5, y: cy + 5.6 }, D2D_POINT_2F { x: cx + 5.5, y: cy + 5.6 }, &wdim, 1.8, &gfx.round_stroke);
            }
        }
    }
}

fn apply_slider_value(cfg: &mut AppConfig, kind: SliderKind, n: f32) {
    match kind {
        SliderKind::DockIconSize => cfg.dock_icon_size = (34.0 + n * 30.0).round(),
        SliderKind::DockMag => cfg.dock_magnification = 1.0 + n * 0.75,
        SliderKind::IslandMargin => cfg.island_top_margin = (4.0 + n * 24.0).round() as i32,
        SliderKind::CursorScale => {
            // Quantize cleanly to 5% increments (60%, 65%, ..., 135%) so .cur files stay cached & instant!
            let raw = 0.60 + n * 0.75;
            cfg.cursor_scale = ((raw * 20.0).round() / 20.0).clamp(0.60, 1.35);
        }
        SliderKind::NightShiftStrength => {
            cfg.night_shift_strength = (0.20 + n * 0.65).clamp(0.20, 0.85);
            cfg.night_shift_enabled = true;
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_KEYDOWN | WM_CHAR => {
            crate::dispatch_settings_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_sliders_quantize_and_clamp_accurately() {
        let mut cfg = AppConfig::default();
        apply_slider_value(&mut cfg, SliderKind::DockIconSize, 0.0);
        assert_eq!(cfg.dock_icon_size, 34.0);
        apply_slider_value(&mut cfg, SliderKind::DockIconSize, 1.0);
        assert_eq!(cfg.dock_icon_size, 64.0);

        apply_slider_value(&mut cfg, SliderKind::DockMag, 0.0);
        assert!((cfg.dock_magnification - 1.0).abs() < 1e-4);
        apply_slider_value(&mut cfg, SliderKind::DockMag, 1.0);
        assert!((cfg.dock_magnification - 1.75).abs() < 1e-4);

        apply_slider_value(&mut cfg, SliderKind::IslandMargin, 0.0);
        assert_eq!(cfg.island_top_margin, 4);
        apply_slider_value(&mut cfg, SliderKind::IslandMargin, 1.0);
        assert_eq!(cfg.island_top_margin, 28);
    }

    #[test]
    fn cursor_scale_quantizes_to_5pct_and_night_shift_enables_filter() {
        let mut cfg = AppConfig::default();
        cfg.night_shift_enabled = false;
        apply_slider_value(&mut cfg, SliderKind::CursorScale, 0.33);
        let pct = (cfg.cursor_scale * 100.0).round() as i32;
        assert_eq!(pct % 5, 0);
        assert!(cfg.cursor_scale >= 0.60 && cfg.cursor_scale <= 1.35);

        apply_slider_value(&mut cfg, SliderKind::NightShiftStrength, 0.5);
        assert!(cfg.night_shift_enabled);
        assert!(cfg.night_shift_strength >= 0.20 && cfg.night_shift_strength <= 0.85);
    }

    #[test]
    fn settings_tabs_index_matches_all_six_sections() {
        let tabs = [
            SettingsTab::General,
            SettingsTab::Dock,
            SettingsTab::Island,
            SettingsTab::Widgets,
            SettingsTab::Wallpapers,
            SettingsTab::Updates,
        ];
        for (i, t) in tabs.iter().enumerate() {
            assert_eq!(t.index(), i);
        }
    }
}
