use std::collections::HashMap;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_NOTOPMOST,
    HWND_TOP, HWND_TOPMOST, IDC_ARROW, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
    WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSEXW,
    WS_POPUP,
};

use crate::config::{
    tr, AccentTheme, AppearanceMode, AppConfig, CustomPin, DockMaterial, IconStyle, IconTint,
    Language, ReminderItem, WidgetKind, WidgetSize, WidgetStyle,
};
use crate::gfx::{
    accent_contrast_fg, draw_cover_squircle_bitmap, draw_liquid_glass_rim, draw_soft_glow_ellipse,
    draw_soft_shadow, draw_text_aligned, draw_text_center, draw_text_left, draw_text_right,
    linear_gradient_brush, open_file_dialog, rgba, solid_brush, weight_bold, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_gamepad, draw_sf_mic, draw_sf_moon, draw_sf_search, draw_sf_sparkle, draw_sf_speaker,
};
use crate::liquid_glass::{draw_liquid_glass_capsule, WallpaperGlassCache};
use crate::media_audio::LiveSystemState;
use crate::shared::AppAction;
use crate::shell::{
    get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect, launch_path,
    read_clipboard_text,
};
use crate::spring::{Spring1D, SpringConfig};
use crate::updater::{UpdateStatus, CURRENT_VERSION, DEFAULT_UPDATE_FEED_URL};
use crate::wallpapers::{load_wallpaper_thumb_bitmap, WALLPAPER_PRESETS};

const SETTINGS_CLASS: &str = "AetherSettingsWnd";
const WIN_W_DIP: f32 = 936.0;
const WIN_H_DIP: f32 = 752.0;
const PAD_SHADOW: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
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
            SettingsTab::Appearance => 1,
            SettingsTab::Dock => 2,
            SettingsTab::Island => 3,
            SettingsTab::Widgets => 4,
            SettingsTab::Wallpapers => 5,
            SettingsTab::Updates => 6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextFieldId {
    SidebarSearch,
    WeatherCity,
    StockTickers,
    NewReminder,
    UpdateFeedUrl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    GlassBlur,
    GlassOpacity,
    DockIconSize,
    DockMag,
    IslandMargin,
    CursorScale,
    NightShiftStrength,
}

#[derive(Debug, Clone)]
enum ControlAction {
    Close,
    Minimize,
    NavBack,
    NavForward,
    Tab(SettingsTab),
    SetAppearanceMode(AppearanceMode),
    SetIconStyle(IconStyle),
    ToggleDockLaunchpad,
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
    ToggleClipboardHistory,
    ToggleHotCorners,
    CycleHotCorner(u8),
    ApplyQuickProfile(u8),
    OpenControlCenter,
    SetAccentTheme(AccentTheme),
    OpenSpotlight,
    StartColorPicker,
    ExportConfig,
    ImportConfig,
    ResetAllDefaults,
    CopyDiagnostics,
    QuitAndRestore,

    ToggleShowDock,
    ToggleDockFollowCursor,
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
    ToggleIslandDodge,
    ToggleShowMenuBar,
    ToggleMenuBarAllMonitors,
    ToggleMenuBarLiveChips,
    ToggleShowOsdHud,
    ToggleIslandHover,
    ToggleIslandScrollVol,
    ToggleIslandCharging,
    ResetLiquidGlass,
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
    CycleLockIdle,
    TriggerLockNow,

    ToggleAutoUpdates,
    ToggleReduceMotion,
    ToggleGpuCompositor,
    TogglePerfHud,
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
    closing: bool,
    pub tab: SettingsTab,

    mouse_local: Option<(f32, f32)>,
    last_hovered_idx: Option<usize>,
    dragging_win: bool,
    drag_off_x: i32,
    drag_off_y: i32,
    dragging_slider: Option<(SliderKind, D2D_RECT_F)>,

    focused_field: Option<TextFieldId>,
    search_buf: String,
    nav_back: Vec<SettingsTab>,
    nav_forward: Vec<SettingsTab>,
    city_buf: String,
    stocks_buf: String,
    reminder_buf: String,
    update_url_buf: String,

    hits: Vec<HitItem>,
    wallpaper_thumbs: HashMap<usize, ID2D1Bitmap>,
    warm_wp_cursor: usize,
    preview_sharp_bmp: Option<ID2D1Bitmap>,
    preview_blur_bmp: Option<ID2D1Bitmap>,
    preview_glass_ver: u64,
    pub dirty: bool,
    alpha_spring: Spring1D,
    slide_spring: Spring1D,
    sidebar_pill_spring: Spring1D,
    tab_slide_spring: Spring1D,
    switch_anim: HashMap<(usize, usize), f32>,
    switch_slot_counter: usize,
    switch_any_moving: bool,
    frame_dt: f32,
    pub avg_frame_ms: f32,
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
                crate::compositor::window_ex_style(Default::default()),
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
                closing: false,
                tab: SettingsTab::General,
                mouse_local: None,
                last_hovered_idx: None,
                dragging_win: false,
                drag_off_x: 0,
                drag_off_y: 0,
                dragging_slider: None,
                focused_field: None,
                search_buf: String::new(),
                nav_back: Vec::new(),
                nav_forward: Vec::new(),
                city_buf: cfg.weather_city.clone(),
                stocks_buf: cfg.stock_tickers.join(", "),
                reminder_buf: String::new(),
                update_url_buf: cfg.update_feed_url.clone(),
                hits: Vec::new(),
                wallpaper_thumbs: HashMap::new(),
                warm_wp_cursor: 0,
                preview_sharp_bmp: None,
                preview_blur_bmp: None,
                preview_glass_ver: 0,
                dirty: true,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(16.0),
                sidebar_pill_spring: Spring1D::new(0.0),
                tab_slide_spring: Spring1D::new(0.0),
                switch_anim: HashMap::new(),
                switch_slot_counter: 0,
                switch_any_moving: false,
                frame_dt: 0.016,
                avg_frame_ms: 0.38,
                last_anim: Instant::now(),
                reset_confirm_until: None,
            })
        }
    }

    pub fn prewarm(&mut self, gfx: &GfxContext) {
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            }
        }
    }

    /// V5.1 Progressive 4K Wallpaper Thumbnail Warmer: decodes 2 preset thumbnails per idle tick
    /// into RAM so opening the `Fondos 4K` tab is 100% instant (0.0 ms disk decode stall)!
    pub fn prewarm_next_wallpaper(&mut self, gfx: &GfxContext) -> bool {
        self.prewarm(gfx);
        let Some(s) = self.surface.as_ref() else {
            return true;
        };
        let total = WALLPAPER_PRESETS.len();
        let mut loaded = 0usize;
        while self.warm_wp_cursor < total && loaded < 2 {
            let idx = self.warm_wp_cursor;
            self.warm_wp_cursor += 1;
            if let Some(asset_file) = WALLPAPER_PRESETS[idx].asset_file {
                if let std::collections::hash_map::Entry::Vacant(e) = self.wallpaper_thumbs.entry(idx) {
                    if let Some(bmp) = load_wallpaper_thumb_bitmap(gfx, &s.d2d, asset_file) {
                        e.insert(bmp);
                    }
                    loaded += 1;
                }
            }
        }
        self.warm_wp_cursor >= total
    }

    pub fn is_animating(&self) -> bool {
        if !self.visible {
            return false;
        }
        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        self.closing
            || self.alpha_spring.is_moving(SpringConfig::SCALAR_FAST)
            || self.slide_spring.is_moving(slide_cfg)
            || self.sidebar_pill_spring.is_moving(SpringConfig::SCALAR_FAST)
            || self.tab_slide_spring.is_moving(SpringConfig::PILL_GLIDE)
            || self.switch_any_moving
    }

    pub fn is_dirty(&self) -> bool {
        self.visible && !self.closing && self.dirty
    }

    pub fn open(&mut self, cfg: &AppConfig, tab: Option<SettingsTab>) {
        if let Some(t) = tab {
            self.tab = t;
            self.sidebar_pill_spring.snap(t.index() as f32);
        }
        self.city_buf = cfg.weather_city.clone();
        self.stocks_buf = cfg.stock_tickers.join(", ");
        self.update_url_buf = cfg.update_feed_url.clone();
        let was_open_active = self.visible && !self.closing;
        let was_closing = self.visible && self.closing;
        self.visible = true;
        self.closing = false;
        if !was_open_active {
            if !was_closing {
                let mon = get_cursor_monitor_rect();
                self.x_px = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
                self.y_px = mon.top + ((mon.bottom - mon.top) - self.h_px as i32) / 2;
                self.alpha_spring.snap(0.06);
                self.slide_spring.snap(16.0);
                if let Some(s) = self.surface.as_ref() {
                    s.start_compositor_scale_spring(0.96, 1.0);
                }
            }
            self.alpha_spring.set_target(1.0);
            self.slide_spring.set_target(0.0);
            self.last_anim = Instant::now();
            self.last_hovered_idx = None;
            self.switch_anim.clear();
            self.switch_any_moving = false;
        }
        self.dirty = true;
        unsafe {
            if !was_open_active {
                let sy = self.y_px + (self.slide_spring.pos * self.dpi_scale).round() as i32;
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
        if !self.visible || self.closing {
            return;
        }
        self.focused_field = None;
        self.mouse_local = None;
        self.last_hovered_idx = None;
        if let Some(s) = self.surface.as_ref() {
            s.start_compositor_scale_spring(1.0, 0.97);
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.slide_spring.set_target(14.0);
            self.last_anim = Instant::now();
        } else {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.visible = false;
        self.closing = false;
        // V5 Velocity: keep DCompSurface + 4K wallpaper_thumbs cached in RAM for instant 0 ms reopen!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn switch_tab(&mut self, next: SettingsTab) {
        if self.tab != next {
            let dir = if next.index() > self.tab.index() { 10.0 } else { -10.0 };
            self.nav_back.push(self.tab);
            if self.nav_back.len() > 24 {
                self.nav_back.remove(0);
            }
            self.nav_forward.clear();
            self.tab = next;
            self.tab_slide_spring.snap(dir);
            self.tab_slide_spring.set_target(0.0);
            self.dirty = true;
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
        wallpaper_glass: &WallpaperGlassCache,
    ) {
        if !self.visible {
            return;
        }
        let dt = crate::motion::frame_dt();
        self.last_anim = Instant::now();
        self.frame_dt = dt;
        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        let a_moved = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_moved = self.slide_spring.step(dt, slide_cfg);
        let fade_moved = a_moved || y_moved;

        if self.closing {
            let cur_y = self.y_px + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            let alpha_u8 = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            if alpha_u8 <= 4 || (!a_moved && !y_moved) {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.x_px, cur_y, alpha_u8);
            }
            return;
        }

        self.sidebar_pill_spring.set_target(self.tab.index() as f32);
        if self.sidebar_pill_spring.step(dt, SpringConfig::SCALAR_FAST) {
            self.dirty = true;
        }
        if self.tab_slide_spring.step(dt, SpringConfig::PILL_GLIDE) {
            self.dirty = true;
        }
        if self.switch_any_moving {
            self.dirty = true;
        }
        let cur_y = self.y_px + (self.slide_spring.pos * self.dpi_scale).round() as i32;
        let alpha_u8 = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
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
        // Lazily upload Live Glass preview wallpaper bitmaps ONLY on the Appearance tab!
        if self.tab == SettingsTab::Appearance
            && (self.preview_glass_ver != wallpaper_glass.version
                || self.preview_sharp_bmp.is_none()
                || self.preview_blur_bmp.is_none())
        {
            if let Some(s) = self.surface.as_ref() {
                self.preview_sharp_bmp = wallpaper_glass.build_sharp_bitmap(gfx, &s.d2d);
                self.preview_blur_bmp = wallpaper_glass.build_blurred_bitmap(gfx, &s.d2d);
                self.preview_glass_ver = wallpaper_glass.version;
            }
        }

        let card = D2D_RECT_F {
            left: PAD_SHADOW,
            top: PAD_SHADOW,
            right: PAD_SHADOW + WIN_W_DIP,
            bottom: PAD_SHADOW + WIN_H_DIP,
        };
        let lang = cfg.language;

        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 24.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        // 1. Main Apple Sequoia Studio Obsidian-Glass Frame (translucent over live HostBackdropBrush when GPU active!)
        draw_soft_shadow(&d2d, card, 24.0, 14.0, 7.0, 0.64);
        let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 24.0, radiusY: 24.0 };
        let (a_top, a_bot) = if live_bg { (0.80, 0.88) } else { (0.985, 0.995) };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left, y: card.top },
            D2D_POINT_2F { x: card.right, y: card.bottom },
            rgba(16, 18, 26, a_top),
            rgba(9, 10, 15, a_bot),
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

        // Authentic macOS Tahoe Traffic Lights (● ● ●) top-left of sidebar
        let tl_y = card.top + 22.0;
        for (tx, col, act) in [
            (card.left + 22.0, rgba(255, 95, 87, 0.98), Some(ControlAction::Close)),
            (card.left + 42.0, rgba(254, 188, 46, 0.98), Some(ControlAction::Minimize)),
            (card.left + 62.0, rgba(40, 200, 64, 0.96), None),
        ] {
            let hr = D2D_RECT_F { left: tx - 8.0, top: tl_y - 8.0, right: tx + 8.0, bottom: tl_y + 8.0 };
            let r = if self.is_hovered(hr) { 6.8 } else { 6.0 };
            if let Some(tb) = solid_brush(&d2d, col) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: tx, y: tl_y }, radiusX: r, radiusY: r }, &tb); }
            }
            if let Some(a) = act {
                self.hits.push(HitItem { rect: hr, action: a });
            }
        }
        draw_text_right(
            gfx,
            &d2d,
            &format!("Aether v{}", CURRENT_VERSION),
            D2D_RECT_F { left: card.left + 78.0, top: card.top + 12.0, right: side_rect.right - 14.0, bottom: card.top + 32.0 },
            11.0,
            weight_semibold(),
            rgba(255, 255, 255, 0.56),
        );

        // macOS Tahoe Sidebar Search Input Pill (live tab search!)
        let srch_r = D2D_RECT_F {
            left: card.left + 14.0,
            top: card.top + 44.0,
            right: side_rect.right - 14.0,
            bottom: card.top + 74.0,
        };
        let srch_focused = self.focused_field == Some(TextFieldId::SidebarSearch);
        if let Some(sb) = solid_brush(&d2d, rgba(255, 255, 255, if srch_focused { 0.11 } else { 0.065 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: srch_r, radiusX: 15.0, radiusY: 15.0 }, &sb); }
        }
        if srch_focused {
            if let Some(bd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.85)) {
                unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: srch_r, radiusX: 15.0, radiusY: 15.0 }, &bd, 1.15, None); }
            }
        } else {
            draw_liquid_glass_rim(&d2d, srch_r, 15.0, 0.22, 0.08, 0.12, 0.8);
        }
        draw_sf_search(gfx, &d2d, srch_r.left + 15.0, (srch_r.top + srch_r.bottom) * 0.5, 12.0, rgba(255, 255, 255, 0.52));
        let srch_txt = if self.search_buf.is_empty() {
            if srch_focused { "|".to_string() } else { tr(lang, "Buscar", "Search").to_string() }
        } else if srch_focused {
            format!("{}|", self.search_buf)
        } else {
            self.search_buf.clone()
        };
        draw_text_left(
            gfx,
            &d2d,
            &srch_txt,
            D2D_RECT_F { left: srch_r.left + 28.0, top: srch_r.top, right: srch_r.right - 10.0, bottom: srch_r.bottom },
            12.2,
            weight_normal(),
            if self.search_buf.is_empty() && !srch_focused { rgba(255, 255, 255, 0.44) } else { rgba(255, 255, 255, 0.94) },
        );
        self.hits.push(HitItem { rect: srch_r, action: ControlAction::FocusField(TextFieldId::SidebarSearch) });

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

        let [ar, ag, ab] = cfg.accent_rgb();
        // Sidebar Navigation Tabs (including new Yadokari Appearance Studio!)
        let all_tabs = [
            (SettingsTab::General, tr(lang, "General", "General"), rgba(132, 146, 174, 1.0), rgba(86, 98, 124, 1.0)),
            (SettingsTab::Appearance, tr(lang, "Apariencia", "Appearance"), rgba(84, 152, 255, 1.0), rgba(154, 78, 255, 1.0)),
            (SettingsTab::Dock, "Fluid Dock", rgba(42, 160, 255, 1.0), rgba(10, 106, 232, 1.0)),
            (SettingsTab::Island, tr(lang, "Isla Dinámica", "Dynamic Island"), rgba(255, 182, 46, 1.0), rgba(235, 114, 10, 1.0)),
            (SettingsTab::Widgets, "Widgets (iPhone)", rgba(64, 226, 110, 1.0), rgba(26, 172, 72, 1.0)),
            (SettingsTab::Wallpapers, tr(lang, "Fondos 4K", "4K Wallpapers"), rgba(210, 114, 255, 1.0), rgba(142, 54, 228, 1.0)),
            (SettingsTab::Updates, tr(lang, "Actualizaciones", "Updates"), rgba(58, 214, 248, 1.0), rgba(14, 128, 232, 1.0)),
        ];
        let q_low = self.search_buf.trim().to_lowercase();
        let nav_top = card.top + 88.0;
        let row_step = 42.0;
        if q_low.is_empty() {
            let glide_top = nav_top + self.sidebar_pill_spring.pos * row_step;
            let glide_r = D2D_RECT_F {
                left: card.left + 12.0,
                top: glide_top,
                right: side_rect.right - 12.0,
                bottom: glide_top + 36.0,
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
                let ind = D2D_RECT_F { left: glide_r.left + 2.5, top: glide_r.top + 8.0, right: glide_r.left + 5.5, bottom: glide_r.bottom - 8.0 };
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ind, radiusX: 1.5, radiusY: 1.5 }, &bar); }
            }
        }
        let mut slot_i = 0usize;
        for &(tab, label, c_top, c_bot) in &all_tabs {
            if !q_low.is_empty() && !label.to_lowercase().contains(&q_low) {
                continue;
            }
            let r = D2D_RECT_F {
                left: card.left + 12.0,
                top: nav_top + slot_i as f32 * row_step,
                right: side_rect.right - 12.0,
                bottom: nav_top + 36.0 + slot_i as f32 * row_step,
            };
            slot_i += 1;
            let active = self.tab == tab;
            let hov = self.is_hovered(r);
            if (active && !q_low.is_empty()) || (!active && hov) {
                if let Some(ab_b) = solid_brush(&d2d, if active { rgba(ar, ag, ab, 0.28) } else { rgba(255, 255, 255, 0.055) }) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 11.0, radiusY: 11.0 }, &ab_b); }
                }
            }
            let ib = D2D_RECT_F { left: r.left + 10.0, top: r.top + 6.0, right: r.left + 34.0, bottom: r.bottom - 6.0 };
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
        let engine_hdr = if perf_hov {
            tr(lang, "COPIAR DIAGNÓSTICO", "COPY DIAGNOSTICS").to_string()
        } else if gfx.has_gpu_compositor() {
            format!("V7 WINRT GPU · {:.0} HZ", crate::motion::refresh_hz())
        } else {
            format!("V7 DIB · {:.0} HZ", crate::motion::refresh_hz())
        };
        draw_text_left(
            gfx, &d2d,
            &engine_hdr,
            D2D_RECT_F { left: perf.left + 22.0, top: perf.top + 7.5, right: perf.right - 10.0, bottom: perf.top + 22.0 },
            9.2, weight_bold(),
            if perf_hov { rgba(ar, ag, ab, 0.98) } else { rgba(255, 255, 255, 0.52) },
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
        let ram_f = (live.telemetry.own_ram_mb / 180.0).clamp(0.08, 1.0);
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
        // 3rd Telemetry Row: Live Hardware GPU °C/% or V5.2 Quantum Frame-Time & RAM Cache Stats + Mode Dots
        let net_txt = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(
            live.telemetry.gpu_util_pct,
            live.telemetry.gpu_temp_c,
        ) {
            gpu_s
        } else {
            format!(
                "{:.2} ms · {} ico · {} txt",
                self.avg_frame_ms.clamp(0.05, 9.99),
                crate::gfx::cached_icon_pixel_count(),
                gfx.cached_layout_count()
            )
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

        // 3. Right Content Canvas with macOS `< | >` Back/Forward History Pill!
        let nav_pill = D2D_RECT_F {
            left: side_rect.right + 28.0,
            top: card.top + 17.0,
            right: side_rect.right + 86.0,
            bottom: card.top + 43.0,
        };
        if let Some(np) = solid_brush(&d2d, rgba(255, 255, 255, 0.065)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: nav_pill, radiusX: 13.0, radiusY: 13.0 }, &np); }
        }
        draw_liquid_glass_rim(&d2d, nav_pill, 13.0, 0.24, 0.08, 0.14, 0.85);
        let back_r = D2D_RECT_F { right: nav_pill.left + 29.0, ..nav_pill };
        let fwd_r = D2D_RECT_F { left: nav_pill.left + 29.0, ..nav_pill };
        draw_text_center(gfx, &d2d, "‹", back_r, 16.5, weight_semibold(), rgba(255, 255, 255, if self.nav_back.is_empty() { 0.28 } else { 0.90 }));
        draw_text_center(gfx, &d2d, "›", fwd_r, 16.5, weight_semibold(), rgba(255, 255, 255, if self.nav_forward.is_empty() { 0.28 } else { 0.90 }));
        if !self.nav_back.is_empty() {
            self.hits.push(HitItem { rect: back_r, action: ControlAction::NavBack });
        }
        if !self.nav_forward.is_empty() {
            self.hits.push(HitItem { rect: fwd_r, action: ControlAction::NavForward });
        }

        let tab_dy = self.tab_slide_spring.pos;
        let content = D2D_RECT_F {
            left: side_rect.right + 28.0,
            top: card.top + 20.0 + tab_dy,
            right: card.right - 28.0,
            bottom: card.bottom - 22.0 + tab_dy,
        };

        match self.tab {
            SettingsTab::General => self.render_general(gfx, &d2d, cfg, content),
            SettingsTab::Appearance => self.render_appearance_tab(gfx, &d2d, cfg, content),
            SettingsTab::Dock => self.render_dock_tab(gfx, &d2d, cfg, content),
            SettingsTab::Island => self.render_island_tab(gfx, &d2d, cfg, content),
            SettingsTab::Widgets => self.render_widgets_tab(gfx, &d2d, cfg, content),
            SettingsTab::Wallpapers => self.render_wallpapers_tab(gfx, &d2d, cfg, content),
            SettingsTab::Updates => self.render_updates_tab(gfx, &d2d, cfg, update_status, content),
        }

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present_pos_alpha(self.x_px, cur_y, alpha_u8);
        }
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
                        ControlAction::Minimize => unsafe {
                            let _ = ShowWindow(self.hwnd, windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE);
                        },
                        ControlAction::NavBack => {
                            if let Some(prev) = self.nav_back.pop() {
                                self.nav_forward.push(self.tab);
                                self.tab = prev;
                            }
                        }
                        ControlAction::NavForward => {
                            if let Some(next) = self.nav_forward.pop() {
                                self.nav_back.push(self.tab);
                                self.tab = next;
                            }
                        }
                        ControlAction::Tab(t) => self.switch_tab(t),
                        ControlAction::SetAppearanceMode(m) => {
                            actions.push(AppAction::SetAppearanceMode(m));
                        }
                        ControlAction::SetIconStyle(st) => {
                            cfg.icon_style = st;
                            cfg.save();
                            actions.push(AppAction::RefreshDockIcons);
                        }
                        ControlAction::ToggleDockLaunchpad => {
                            cfg.dock_show_launchpad = !cfg.dock_show_launchpad;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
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
                        ControlAction::ToggleClipboardHistory => {
                            cfg.clipboard_history_enabled = !cfg.clipboard_history_enabled;
                            cfg.save();
                        }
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
                        ControlAction::ToggleDockFollowCursor => {
                            cfg.dock_follow_cursor = !cfg.dock_follow_cursor;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.dock_follow_cursor {
                                    tr(cfg.language, "Dock multimonitor activado (toca el borde inferior)", "Multi-monitor Dock follow ON (touch bottom edge)").into()
                                } else {
                                    tr(cfg.language, "Dock fijado en el monitor principal", "Dock locked to primary monitor").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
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
                            } else if sk == SliderKind::GlassBlur || sk == SliderKind::GlassOpacity {
                                actions.push(AppAction::ApplyLiquidGlassStyle);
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
                        ControlAction::ToggleIslandDodge => {
                            cfg.island_dodge_windows = !cfg.island_dodge_windows;
                            cfg.save();
                        }
                        ControlAction::ResetLiquidGlass => {
                            cfg.glass_blur = 0.62;
                            cfg.glass_opacity = 0.22;
                            cfg.save();
                            actions.push(AppAction::ApplyLiquidGlassStyle);
                        }
                        ControlAction::ToggleShowMenuBar => {
                            cfg.show_menu_bar = !cfg.show_menu_bar;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                        }
                        ControlAction::ToggleMenuBarAllMonitors => {
                            cfg.menu_bar_all_monitors = !cfg.menu_bar_all_monitors;
                            cfg.save();
                            actions.push(AppAction::ApplyConfigChanges);
                            actions.push(AppAction::ShowIslandToast(
                                if cfg.menu_bar_all_monitors {
                                    tr(cfg.language, "Barra superior en TODOS los monitores", "Menu Bar enabled on ALL monitors").into()
                                } else {
                                    tr(cfg.language, "Barra superior solo en monitor principal", "Menu Bar on primary monitor only").into()
                                },
                                cfg.accent_rgb(),
                            ));
                        }
                        ControlAction::ToggleMenuBarLiveChips => {
                            cfg.menu_bar_show_live_chips = !cfg.menu_bar_show_live_chips;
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
                        ControlAction::ToggleReduceMotion => {
                            actions.push(AppAction::ToggleReduceMotion);
                        }
                        ControlAction::ToggleGpuCompositor => {
                            actions.push(AppAction::ToggleGpuCompositor);
                        }
                        ControlAction::TogglePerfHud => {
                            actions.push(AppAction::TogglePerfHud);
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
                    } else if sk == SliderKind::GlassBlur || sk == SliderKind::GlassOpacity {
                        actions.push(AppAction::ApplyLiquidGlassStyle);
                    } else if sk == SliderKind::IslandMargin {
                        actions.push(AppAction::PreviewIslandLayout);
                    } else if sk != SliderKind::CursorScale {
                        actions.push(AppAction::PreviewDockLayout);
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
                    } else if sk == SliderKind::GlassBlur || sk == SliderKind::GlassOpacity {
                        actions.push(AppAction::ApplyLiquidGlassStyle);
                    } else if sk != SliderKind::NightShiftStrength {
                        actions.push(AppAction::ApplyConfigChanges);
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
                        0x32 => Some(SettingsTab::Appearance),
                        0x33 => Some(SettingsTab::Dock),
                        0x34 => Some(SettingsTab::Island),
                        0x35 => Some(SettingsTab::Widgets),
                        0x36 => Some(SettingsTab::Wallpapers),
                        0x37 => Some(SettingsTab::Updates),
                        _ => None,
                    };
                    if let Some(t) = next_tab {
                        self.switch_tab(t);
                    }
                }
            }
            WM_CHAR => {
                if let Some(fid) = self.focused_field {
                    let ch = wparam.0 as u32;
                    let max_len = if fid == TextFieldId::UpdateFeedUrl { 180 } else { 48 };
                    let buf = match fid {
                        TextFieldId::SidebarSearch => &mut self.search_buf,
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
            TextFieldId::SidebarSearch => {
                // Keep search active until user clears it
            }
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
            SettingsTab::Appearance => {
                // Overlapping macOS Liquid Glass circles emblem
                d2d.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 2.6, y: cy }, radiusX: 4.5, radiusY: 4.5 }, &wdim, 1.4, None);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 2.6, y: cy }, radiusX: 4.2, radiusY: 4.2 }, &wb);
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
        SliderKind::GlassBlur => cfg.glass_blur = n.clamp(0.0, 1.0),
        SliderKind::GlassOpacity => cfg.glass_opacity = n.clamp(0.0, 1.0),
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
    fn settings_tabs_index_matches_all_seven_sections() {
        let tabs = [
            SettingsTab::General,
            SettingsTab::Appearance,
            SettingsTab::Dock,
            SettingsTab::Island,
            SettingsTab::Widgets,
            SettingsTab::Wallpapers,
            SettingsTab::Updates,
        ];
        for (i, t) in tabs.iter().enumerate() {
            assert_eq!(t.index(), i);
        }
        let mut cfg = AppConfig::default();
        apply_slider_value(&mut cfg, SliderKind::GlassBlur, 0.75);
        apply_slider_value(&mut cfg, SliderKind::GlassOpacity, 0.25);
        assert!((cfg.glass_blur - 0.75).abs() < 1e-4);
        assert!((cfg.glass_opacity - 0.25).abs() < 1e-4);
    }
}

mod render;
