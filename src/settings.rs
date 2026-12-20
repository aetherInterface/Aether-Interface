use std::collections::HashMap;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOP, IDC_ARROW,
    SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_LAYERED, WS_POPUP,
};

use crate::config::{
    tr, AccentTheme, AppConfig, CustomPin, DockMaterial, IconTint, Language, ReminderItem,
    WidgetKind, WidgetSize, WidgetStyle,
};
use crate::gfx::{
    draw_cover_squircle_bitmap, draw_liquid_glass_rim, draw_soft_glow_ellipse, draw_soft_shadow,
    draw_text_aligned, draw_text_center, draw_text_left, draw_text_right, linear_gradient_brush,
    open_file_dialog, rgba, solid_brush, weight_bold, weight_medium, weight_normal,
    weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::media_audio::LiveSystemState;
use crate::shared::AppAction;
use crate::shell::{get_dpi_scale, get_primary_monitor_rect, launch_path, read_clipboard_text};
use crate::updater::{UpdateStatus, CURRENT_VERSION, DEFAULT_UPDATE_FEED_URL};
use crate::wallpapers::{load_wallpaper_thumb_bitmap, WALLPAPER_PRESETS};

const SETTINGS_CLASS: &str = "AetherSettingsWnd";
const WIN_W_DIP: f32 = 924.0;
const WIN_H_DIP: f32 = 716.0;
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
}

#[derive(Debug, Clone)]
enum ControlAction {
    Close,
    Tab(SettingsTab),
    SetLang(Language),
    ToggleHideTaskbar,
    ToggleMacDesktopIcons,
    ToggleMacosCursor,
    ToggleHideDesktopIcons,
    ToggleStartWithWindows,
    ToggleHotCorners,
    SetAccentTheme(AccentTheme),
    OpenSpotlight,
    StartColorPicker,
    OpenConfigFolder,
    ExportConfig,
    ImportConfig,
    CopyDiagnostics,
    QuitAndRestore,

    ToggleShowDock,
    ToggleDodgeWindows,
    ToggleAlwaysAutoHide,
    ToggleSyncPins,
    ToggleDockSpotlight,
    ToggleDockDownloads,
    ToggleDockTrash,
    ToggleMacAppIcons,
    SetDockMaterial(DockMaterial),
    Slider(SliderKind, D2D_RECT_F),
    SetIconTint(IconTint),
    AddCustomApp,

    ToggleShowIsland,
    ToggleIslandHover,
    ToggleIslandScrollVol,
    ToggleIslandCharging,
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
    ToggleIphoneLock,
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
    sidebar_pill_idx: f32,
    last_anim: Instant,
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
                sidebar_pill_idx: 0.0,
                last_anim: Instant::now(),
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.visible
            && (self.fade_alpha < 0.995
                || (self.tab.index() as f32 - self.sidebar_pill_idx).abs() > 0.005)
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
            self.fade_alpha = 0.08;
            self.last_anim = Instant::now();
        }
        self.dirty = true;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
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
        let mut fade_moved = false;
        if self.fade_alpha < 0.995 {
            self.fade_alpha += (1.0 - self.fade_alpha) * (1.0 - (-22.0 * dt).exp());
            if self.fade_alpha >= 0.995 {
                self.fade_alpha = 1.0;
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
        if !self.dirty {
            if fade_moved {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.fade_alpha.clamp(0.06, 1.0) * 255.0).round() as u8;
                    s.present_cached_alpha(a);
                }
            }
            return;
        }
        self.dirty = false;
        self.hits.clear();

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

        // 1. Main Pro Dark-Glass Frame
        draw_soft_shadow(&d2d, card, 22.0, 12.0, 6.0, 0.60);
        let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 22.0, radiusY: 22.0 };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left, y: card.top },
            D2D_POINT_2F { x: card.right, y: card.bottom },
            rgba(15, 17, 24, 0.98),
            rgba(10, 11, 16, 0.99),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        // Subtle accent-synced ambient glow in top-right studio header + Liquid Glass 3-stop rim
        let [ar, ag, ab] = cfg.accent_rgb();
        draw_soft_glow_ellipse(&d2d, card.right - 120.0, card.top + 48.0, 190.0, 96.0, ar, ag, ab, 0.16);
        draw_liquid_glass_rim(&d2d, card, 22.0, 0.34, 0.12, 0.20, 1.05);
        // Subtle top glass rim highlight
        if let Some(hl) = solid_brush(&d2d, rgba(255, 255, 255, 0.26)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 26.0, y: card.top + 1.0 },
                    D2D_POINT_2F { x: card.right - 26.0, y: card.top + 1.0 },
                    &hl,
                    0.85,
                    None,
                );
            }
        }

        // 2. Left Navigation Sidebar (222px)
        let side_w = 222.0;
        let side_rect = D2D_RECT_F {
            left: card.left,
            top: card.top,
            right: card.left + side_w,
            bottom: card.bottom,
        };
        if let Some(sbg) = solid_brush(&d2d, rgba(255, 255, 255, 0.028)) {
            unsafe {
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: side_rect, radiusX: 22.0, radiusY: 22.0 }, &sbg);
                d2d.FillRectangle(
                    &D2D_RECT_F { left: side_rect.right - 22.0, top: side_rect.top, right: side_rect.right, bottom: side_rect.bottom },
                    &sbg,
                );
            }
        }
        if let Some(div) = solid_brush(&d2d, rgba(255, 255, 255, 0.08)) {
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

        // App Brand Identity in Sidebar Header (Vector Prism Logo)
        let logo_r = D2D_RECT_F { left: card.left + 18.0, top: card.top + 18.0, right: card.left + 48.0, bottom: card.top + 48.0 };
        if let Some(lbg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: logo_r.left, y: logo_r.top },
            D2D_POINT_2F { x: logo_r.right, y: logo_r.bottom },
            rgba(74, 144, 255, 1.0),
            rgba(168, 72, 248, 1.0),
        ) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: logo_r, radiusX: 9.0, radiusY: 9.0 }, &lbg); }
        }
        // Crisp geometric A-prism emblem inside brand icon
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
            D2D_RECT_F { left: logo_r.right + 10.0, top: card.top + 16.0, right: side_rect.right - 12.0, bottom: card.top + 35.0 },
            15.0,
            weight_bold(),
            rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx,
            &d2d,
            "Interface Pro · 240 Hz",
            D2D_RECT_F { left: logo_r.right + 10.0, top: card.top + 34.0, right: side_rect.right - 12.0, bottom: card.top + 49.0 },
            10.5,
            weight_medium(),
            rgba(255, 255, 255, 0.46),
        );

        // Top-right clean vector Close button (×)
        let close_r = D2D_RECT_F { left: card.right - 44.0, top: card.top + 16.0, right: card.right - 16.0, bottom: card.top + 44.0 };
        let close_hov = self.is_hovered(close_r);
        if let Some(cbg) = solid_brush(
            &d2d,
            if close_hov { rgba(255, 69, 58, 0.90) } else { rgba(255, 255, 255, 0.08) },
        ) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: (close_r.left + close_r.right) * 0.5, y: (close_r.top + close_r.bottom) * 0.5 },
                        radiusX: 13.0,
                        radiusY: 13.0,
                    },
                    &cbg,
                );
            }
        }
        if let Some(xb) = solid_brush(&d2d, rgba(255, 255, 255, if close_hov { 0.99 } else { 0.72 })) {
            let cx = (close_r.left + close_r.right) * 0.5;
            let cy = (close_r.top + close_r.bottom) * 0.5;
            unsafe {
                d2d.DrawLine(D2D_POINT_2F { x: cx - 4.2, y: cy - 4.2 }, D2D_POINT_2F { x: cx + 4.2, y: cy + 4.2 }, &xb, 1.5, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 4.2, y: cy - 4.2 }, D2D_POINT_2F { x: cx - 4.2, y: cy + 4.2 }, &xb, 1.5, &gfx.round_stroke);
            }
        }
        self.hits.push(HitItem { rect: close_r, action: ControlAction::Close });

        let [ar, ag, ab] = cfg.accent_rgb();
        // Sidebar Navigation Tabs with Crisp Vector iOS/macOS Icon Badges
        let tabs = [
            (SettingsTab::General, tr(lang, "General", "General"), rgba(132, 146, 174, 1.0), rgba(92, 104, 130, 1.0)),
            (SettingsTab::Dock, "Fluid Dock", rgba(38, 154, 255, 1.0), rgba(8, 108, 232, 1.0)),
            (SettingsTab::Island, tr(lang, "Isla Dinámica", "Dynamic Island"), rgba(255, 178, 42, 1.0), rgba(235, 118, 10, 1.0)),
            (SettingsTab::Widgets, "Widgets (iPhone)", rgba(62, 224, 108, 1.0), rgba(28, 174, 72, 1.0)),
            (SettingsTab::Wallpapers, tr(lang, "Fondos 4K", "4K Wallpapers"), rgba(208, 112, 255, 1.0), rgba(146, 56, 228, 1.0)),
            (SettingsTab::Updates, tr(lang, "Actualizaciones", "Updates"), rgba(56, 212, 248, 1.0), rgba(14, 132, 232, 1.0)),
        ];
        // 240 FPS Gliding Sidebar Active Pill + Accent Edge Bar!
        let glide_top = card.top + 72.0 + self.sidebar_pill_idx * 45.0;
        let glide_r = D2D_RECT_F {
            left: card.left + 14.0,
            top: glide_top,
            right: side_rect.right - 14.0,
            bottom: glide_top + 39.0,
        };
        if let Some(ab_b) = solid_brush(&d2d, rgba(ar, ag, ab, 0.24)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: glide_r, radiusX: 11.0, radiusY: 11.0 }, &ab_b); }
        }
        if let Some(bar) = solid_brush(&d2d, rgba(ar, ag, ab, 0.98)) {
            let ind = D2D_RECT_F { left: glide_r.left + 2.0, top: glide_r.top + 9.0, right: glide_r.left + 5.0, bottom: glide_r.bottom - 9.0 };
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ind, radiusX: 1.5, radiusY: 1.5 }, &bar); }
        }
        for (i, &(tab, label, c_top, c_bot)) in tabs.iter().enumerate() {
            let r = D2D_RECT_F {
                left: card.left + 14.0,
                top: card.top + 72.0 + i as f32 * 45.0,
                right: side_rect.right - 14.0,
                bottom: card.top + 111.0 + i as f32 * 45.0,
            };
            let active = self.tab == tab;
            let hov = self.is_hovered(r);
            if !active && hov {
                if let Some(ab_b) = solid_brush(&d2d, rgba(255, 255, 255, 0.06)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 11.0, radiusY: 11.0 }, &ab_b); }
                }
            }
            // Gradient iOS square icon badge
            let ib = D2D_RECT_F { left: r.left + 10.0, top: r.top + 7.5, right: r.left + 34.0, bottom: r.bottom - 7.5 };
            if let Some(bb) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: ib.left, y: ib.top },
                D2D_POINT_2F { x: ib.left, y: ib.bottom },
                c_top,
                c_bot,
            ) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ib, radiusX: 6.8, radiusY: 6.8 }, &bb); }
            }
            draw_sidebar_tab_icon(gfx, &d2d, tab, ib);

            draw_text_left(
                gfx,
                &d2d,
                label,
                D2D_RECT_F { left: ib.right + 10.0, top: r.top, right: r.right - 22.0, bottom: r.bottom },
                13.0,
                if active { weight_semibold() } else { weight_medium() },
                if active { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.72) },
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
                    gfx,
                    &d2d,
                    "1",
                    D2D_RECT_F { left: bx - 7.5, top: by - 7.5, right: bx + 7.5, bottom: by + 7.5 },
                    9.6,
                    weight_bold(),
                    rgba(255, 255, 255, 0.99),
                );
            }
            self.hits.push(HitItem { rect: r, action: ControlAction::Tab(tab) });
        }

        // Live Performance Telemetry Card in Bottom-Left Sidebar (Clickable: copies full system diagnostics!)
        let perf = D2D_RECT_F {
            left: card.left + 14.0,
            top: card.bottom - 80.0,
            right: side_rect.right - 14.0,
            bottom: card.bottom - 14.0,
        };
        let perf_hov = self.is_hovered(perf);
        if let Some(pbg) = solid_brush(&d2d, rgba(255, 255, 255, if perf_hov { 0.095 } else { 0.045 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: perf, radiusX: 13.0, radiusY: 13.0 }, &pbg); }
        }
        if let Some(pbd) = solid_brush(&d2d, if perf_hov { rgba(ar, ag, ab, 0.55) } else { rgba(255, 255, 255, 0.08) }) {
            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: perf, radiusX: 13.0, radiusY: 13.0 }, &pbd, 1.0, None); }
        }
        draw_text_left(
            gfx,
            &d2d,
            if perf_hov {
                tr(lang, "CLIC: COPIAR INFO", "CLICK: COPY INFO")
            } else {
                tr(lang, "RENDIMIENTO EN VIVO", "LIVE FOOTPRINT")
            },
            D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 8.0, right: perf.right - 10.0, bottom: perf.top + 22.0 },
            9.5,
            weight_bold(),
            if perf_hov { rgba(ar, ag, ab, 0.98) } else { rgba(255, 255, 255, 0.42) },
        );
        draw_text_left(
            gfx,
            &d2d,
            &format!("RAM: {:.1} MB", live.telemetry.own_ram_mb),
            D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 24.0, right: perf.right - 10.0, bottom: perf.top + 42.0 },
            12.2,
            weight_bold(),
            rgba(48, 209, 88, 0.98),
        );
        draw_text_left(
            gfx,
            &d2d,
            &format!("CPU: {:.1}%  ·  Direct2D", live.telemetry.own_cpu_pct),
            D2D_RECT_F { left: perf.left + 12.0, top: perf.top + 43.0, right: perf.right - 10.0, bottom: perf.bottom - 6.0 },
            10.8,
            weight_medium(),
            rgba(100, 178, 255, 0.90),
        );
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
            let a = (self.fade_alpha.clamp(0.06, 1.0) * 255.0).round() as u8;
            s.end_draw_and_present_alpha(gfx, a);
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
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 14.0, radiusY: 14.0 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x, y },
            D2D_POINT_2F { x, y: y + h },
            rgba(255, 255, 255, 0.056),
            rgba(255, 255, 255, 0.032),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(d2d, r, 14.0, 0.18, 0.07, 0.10, 1.0);
    }

    fn draw_row_divider(
        &self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
    ) {
        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.065)) {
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
        let h = if sub.is_empty() { 40.0 } else { 52.0 };
        if divider_above {
            self.draw_row_divider(d2d, x, y, w);
        }
        let row = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        if self.is_hovered(row) {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.035)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 12.0, radiusY: 12.0 }, &hb); }
            }
        }

        if sub.is_empty() {
            draw_text_left(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: x + 16.0, top: y, right: x + w - 72.0, bottom: y + h },
                13.2,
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

        // Authentic iOS / macOS Pill Toggle Switch
        let cy = y + h * 0.5;
        let sw = D2D_RECT_F { left: x + w - 58.0, top: cy - 12.0, right: x + w - 14.0, bottom: cy + 12.0 };
        let track_col = if checked { rgba(48, 209, 88, 0.96) } else { rgba(255, 255, 255, 0.16) };
        if let Some(tb) = solid_brush(d2d, track_col) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sw, radiusX: 12.0, radiusY: 12.0 }, &tb); }
        }
        let knob_x = if checked { sw.right - 12.0 } else { sw.left + 12.0 };
        if let Some(sh) = solid_brush(d2d, rgba(0, 0, 0, 0.28)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: knob_x, y: cy + 1.2 }, radiusX: 9.8, radiusY: 9.8 }, &sh);
            }
        }
        if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: knob_x, y: cy }, radiusX: 9.5, radiusY: 9.5 }, &kb);
            }
        }
        self.hits.push(HitItem { rect: row, action });
        y + h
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
        // Crisp circular Apple slider thumb knob
        let kx = (srect.left + fill_w).clamp(srect.left + 6.0, srect.right - 6.0);
        let kr = if hov { 8.2 } else { 7.4 };
        if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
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
        let col = if hov {
            windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                r: (bg_col.r * 1.12).min(1.0),
                g: (bg_col.g * 1.12).min(1.0),
                b: (bg_col.b * 1.12).min(1.0),
                a: (bg_col.a + 0.08).min(1.0),
            }
        } else {
            bg_col
        };
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 10.0, radiusY: 10.0 };
        if let Some(bg) = solid_brush(d2d, col) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_text_center(gfx, d2d, label, rect, 12.5, weight_semibold(), fg_col);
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
        let mut y = self.draw_header(
            gfx,
            d2d,
            c,
            tr(lang, "General y Sistema", "General & System"),
            tr(lang, "Controla la ocultación de Windows, idioma y atajos rápidos", "Control Windows UI hiding, language and global hotkeys"),
        );

        // Group 1: Windows Shell Integration + macOS Icons + Zero-CPU macOS Cursor + Hot Corners (6 rows x 40px = 240px)
        self.draw_group_box(d2d, c.left, y, w, 240.0);
        let mut gy = y;
        gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Ocultar barra de tareas de Windows  (Ctrl+Alt+T)", "Hide Windows Taskbar  (Ctrl+Alt+T)"),
            "",
            cfg.hide_taskbar, ControlAction::ToggleHideTaskbar, false,
        );
        gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Iconos de escritorio estilo macOS (selección y arrastre, evitan widgets)", "macOS Desktop Icons (marquee drag selection, avoid widgets)"),
            "",
            cfg.macos_desktop_icons, ControlAction::ToggleMacDesktopIcons, true,
        );
        gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Cursor estilo macOS Sequoia (nativo hardware · 0% CPU)", "macOS Sequoia Cursor (native hardware · 0% CPU)"),
            "",
            cfg.macos_cursor, ControlAction::ToggleMacosCursor, true,
        );
        gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Ocultar todos los iconos del escritorio (modo Zen)", "Hide all desktop icons (Zen clean mode)"),
            "",
            cfg.hide_desktop_icons, ControlAction::ToggleHideDesktopIcons, true,
        );
        gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Iniciar automáticamente con Windows", "Start automatically with Windows"),
            "",
            cfg.start_with_windows, ControlAction::ToggleStartWithWindows, true,
        );
        let _ = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Esquinas activas macOS (Hot Corners)", "macOS Hot Corners (TL/TR/BR/BL)"),
            "",
            cfg.hot_corners_enabled, ControlAction::ToggleHotCorners, true,
        );
        y += 248.0;

        // Group 2: Language + Global System Accent Theme in one compact 2-row card (96px)
        let [ar, ag, ab] = cfg.accent_rgb();
        self.draw_group_box(d2d, c.left, y, w, 96.0);
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Idioma de la interfaz", "Interface Language"),
            D2D_RECT_F { left: c.left + 16.0, top: y, right: c.left + 260.0, bottom: y + 46.0 },
            13.0,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 184.0, top: y + 8.0, right: c.right - 100.0, bottom: y + 38.0 },
            "Español",
            if lang == Language::Es { rgba(ar, ag, ab, 0.92) } else { rgba(255, 255, 255, 0.09) },
            rgba(255, 255, 255, 0.98),
            ControlAction::SetLang(Language::Es),
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 92.0, top: y + 8.0, right: c.right - 12.0, bottom: y + 38.0 },
            "English",
            if lang == Language::En { rgba(ar, ag, ab, 0.92) } else { rgba(255, 255, 255, 0.09) },
            rgba(255, 255, 255, 0.98),
            ControlAction::SetLang(Language::En),
        );
        self.draw_row_divider(d2d, c.left, y + 46.0, w);
        let ay = y + 46.0;
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Color de acento global", "System Accent Color"),
            D2D_RECT_F { left: c.left + 16.0, top: ay, right: c.left + 210.0, bottom: ay + 50.0 },
            13.0,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        let themes = AccentTheme::all();
        let sw_r = 12.0f32;
        for (i, &th) in themes.iter().enumerate() {
            let cx = c.right - 26.0 - (themes.len() - 1 - i) as f32 * 36.0;
            let cy = ay + 25.0;
            let [tr_, tg_, tb_] = th.rgb(cfg.wallpaper_accent_rgb);
            let sr = D2D_RECT_F { left: cx - 15.0, top: cy - 15.0, right: cx + 15.0, bottom: cy + 15.0 };
            if let Some(sb) = solid_brush(d2d, rgba(tr_, tg_, tb_, 0.98)) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: sw_r, radiusY: sw_r }, &sb); }
            }
            if cfg.accent_theme == th {
                if let Some(wb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
                    unsafe { d2d.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: sw_r + 3.0, radiusY: sw_r + 3.0 }, &wb, 1.8, None); }
                }
            }
            if th == AccentTheme::MatchWallpaper {
                draw_text_center(gfx, d2d, "A", sr, 9.5, weight_bold(), rgba(255, 255, 255, 0.98));
            }
            self.hits.push(HitItem { rect: sr, action: ControlAction::SetAccentTheme(th) });
        }
        y += 104.0;

        // Group 3: Global Shortcuts Reference Card (8 shortcuts in crisp 4x2 grid = 148px)
        self.draw_group_box(d2d, c.left, y, w, 148.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "ATAJOS GLOBALES DE TECLADO", "GLOBAL KEYBOARD SHORTCUTS"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 9.0, right: c.right - 16.0, bottom: y + 25.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.44),
        );
        let shortcuts = [
            ("Alt + Space", tr(lang, "Spotlight / Archivos / Calc", "Spotlight / Files / Calc")),
            ("Ctrl + Alt + V", tr(lang, "Historial del Portapapeles", "Clipboard History")),
            ("Ctrl + Alt + C", tr(lang, "Cuentagotas de Color (Lupa)", "Screen Color Picker Loupe")),
            ("Ctrl+Alt+←→↑↓", tr(lang, "Encajar ventanas (Tiling)", "Snap / Tile Active Window")),
            ("Ctrl + Alt + S", tr(lang, "Abrir Ajustes (tabs 1-6)", "Open Settings (tabs 1-6)")),
            ("Ctrl + Alt + T", tr(lang, "Barra tareas Windows", "Toggle Windows Taskbar")),
            ("Ctrl + Alt + W", tr(lang, "Mostrar / Ocultar Widgets", "Toggle Desktop Widgets")),
            ("Ctrl + Alt + I", tr(lang, "Expandir Isla · L: Bloqueo iPhone", "Island · Ctrl+Alt+L: iPhone Lock")),
        ];
        let col_w = (w - 32.0) * 0.5;
        for (i, (key, desc)) in shortcuts.iter().enumerate() {
            let sx = c.left + 16.0 + (i % 2) as f32 * col_w;
            let sy = y + 31.0 + (i / 2) as f32 * 29.0;
            let kr = D2D_RECT_F { left: sx, top: sy, right: sx + 96.0, bottom: sy + 22.0 };
            if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 0.10)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: kr, radiusX: 6.0, radiusY: 6.0 }, &kb); }
            }
            draw_text_center(gfx, d2d, key, kr, 10.4, weight_bold(), rgba(255, 255, 255, 0.94));
            draw_text_left(
                gfx, d2d, desc,
                D2D_RECT_F { left: kr.right + 10.0, top: sy, right: sx + col_w - 8.0, bottom: sy + 22.0 },
                11.0, weight_normal(), rgba(255, 255, 255, 0.64),
            );
        }

        // Studio Utility Strip: Backup Export | Backup Import | Config Folder | Color Picker
        let uy = c.bottom - 82.0;
        let ubw = (w - 24.0) / 4.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: uy, right: c.left + ubw, bottom: uy + 32.0 },
            tr(lang, "Exportar JSON", "Export JSON"),
            rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.92),
            ControlAction::ExportConfig,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + ubw + 8.0, top: uy, right: c.left + ubw * 2.0 + 8.0, bottom: uy + 32.0 },
            tr(lang, "Importar JSON", "Import JSON"),
            rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.92),
            ControlAction::ImportConfig,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + (ubw + 8.0) * 2.0, top: uy, right: c.left + ubw * 3.0 + 16.0, bottom: uy + 32.0 },
            tr(lang, "Carpeta config", "Config folder"),
            rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.92),
            ControlAction::OpenConfigFolder,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - ubw, top: uy, right: c.right, bottom: uy + 32.0 },
            tr(lang, "Cuentagotas", "Color Picker"),
            rgba(255, 55, 95, 0.24), rgba(255, 168, 188, 0.98),
            ControlAction::StartColorPicker,
        );

        // Bottom Actions: Safe Exit + Quick Spotlight Launch
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: c.bottom - 38.0, right: c.left + 290.0, bottom: c.bottom },
            tr(lang, "Salir y restaurar Windows", "Quit & Restore Windows"),
            rgba(240, 66, 62, 0.86),
            rgba(255, 255, 255, 0.99),
            ControlAction::QuitAndRestore,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 290.0, top: c.bottom - 38.0, right: c.right, bottom: c.bottom },
            tr(lang, "Abrir Spotlight (Alt+Space)", "Launch Spotlight (Alt+Space)"),
            rgba(ar, ag, ab, 0.88),
            rgba(255, 255, 255, 0.99),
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

        // Group 1: Behavior toggles (8 compact rows * 40px = 320px)
        self.draw_group_box(d2d, c.left, y, w, 320.0);
        let mut gy = y;
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Mostrar Fluid Dock inferior", "Show Bottom Fluid Dock"), "", cfg.show_dock, ControlAction::ToggleShowDock, false);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Ocultar al maximizar o solapar ventanas (no tapa texto)", "Auto-dodge maximized & overlapping windows"), "", cfg.dock_dodge_windows, ControlAction::ToggleDodgeWindows, true);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Ocultar siempre (aparece al tocar borde inferior)", "Always auto-hide (reveal on bottom edge)"), "", cfg.dock_always_auto_hide, ControlAction::ToggleAlwaysAutoHide, true);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Sincronizar apps fijadas de Windows", "Sync Windows Taskbar pinned apps"), "", cfg.dock_sync_taskbar_pins, ControlAction::ToggleSyncPins, true);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Botón Spotlight (Alt+Space) en el Dock", "Show Spotlight Launcher button in Dock"), "", cfg.dock_show_spotlight, ControlAction::ToggleDockSpotlight, true);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Stack flotante de Descargas macOS en el Dock", "Show macOS Downloads Stack popup in Dock"), "", cfg.dock_show_downloads, ControlAction::ToggleDockDownloads, true);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Papelera macOS en vivo en el Dock", "Show live macOS Trash bin in Dock"), "", cfg.dock_show_trash, ControlAction::ToggleDockTrash, true);
        let _ = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Iconos estilo macOS (Finder, Notas, Terminal, Calc)", "macOS-style icons (Finder, Notes, Terminal, Calc)"), "", cfg.macos_app_icons, ControlAction::ToggleMacAppIcons, true);
        y += 330.0;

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

        // Dock Glass Material Selector (3-way)
        draw_text_left(
            gfx, d2d,
            tr(lang, "MATERIAL DEL DOCK", "DOCK GLASS MATERIAL"),
            D2D_RECT_F { left: c.left + 4.0, top: y, right: c.left + 170.0, bottom: y + 32.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let mats = [
            (DockMaterial::LiquidGlass, "Liquid Glass"),
            (DockMaterial::Obsidian, "Obsidian OLED"),
            (DockMaterial::FrostLight, "Frost Light"),
        ];
        let mbw = (w - 178.0 - 16.0) / 3.0;
        for (i, &(mat, lbl)) in mats.iter().enumerate() {
            let mx = c.left + 178.0 + i as f32 * (mbw + 8.0);
            let [ar, ag, ab] = cfg.accent_rgb();
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: mx, top: y, right: mx + mbw, bottom: y + 32.0 },
                lbl,
                if cfg.dock_material == mat { rgba(ar, ag, ab, 0.92) } else { rgba(255, 255, 255, 0.08) },
                rgba(255, 255, 255, 0.96),
                ControlAction::SetDockMaterial(mat),
            );
        }
        y += 44.0;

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

        // Bottom Add App CTA
        let [ar, ag, ab] = cfg.accent_rgb();
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: c.bottom - 38.0, right: c.left + 230.0, bottom: c.bottom },
            tr(lang, "+ Anclar aplicación (.exe / .lnk)", "+ Pin application (.exe / .lnk)"),
            rgba(ar, ag, ab, 0.90),
            rgba(255, 255, 255, 0.99),
            ControlAction::AddCustomApp,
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
            tr(lang, "Isla Dinámica", "Dynamic Island"),
            tr(lang, "Música SMTC, mezclador WASAPI por aplicación, rueda de volumen y temporizador", "SMTC media, per-app WASAPI mixer, scroll volume HUD & timer"),
        );

        // Group 1: Island Toggles + Top Margin Slider (4*40 + 46 = 206px)
        self.draw_group_box(d2d, c.left, y, w, 206.0);
        let mut gy = y;
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Mostrar Isla Dinámica superior", "Show Top Dynamic Island"), "", cfg.show_island, ControlAction::ToggleShowIsland, false);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Expandir automáticamente al pasar el ratón", "Auto-expand on hover"), "", cfg.island_expand_on_hover, ControlAction::ToggleIslandHover, true);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Subir / bajar volumen con la rueda del ratón sobre la Isla", "Scroll mouse wheel over Island to adjust Master Volume"), "", cfg.island_scroll_volume, ControlAction::ToggleIslandScrollVol, true);
        gy = self.draw_toggle_in_group(gfx, d2d, c.left, gy, w, tr(lang, "Avisos en vivo al conectar / desconectar cargador", "Show live charging / battery status alerts"), "", cfg.island_show_charging_alerts, ControlAction::ToggleIslandCharging, true);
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
        y += 240.0;

        // Group 2: Quick Timer Launcher Card
        self.draw_group_box(d2d, c.left, y, w, 96.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "LANZAR TEMPORIZADOR RÁPIDO EN LA ISLA", "LAUNCH QUICK TIMER ON ISLAND"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 12.0, right: c.right - 16.0, bottom: y + 28.0 },
            10.2, weight_bold(), rgba(255, 168, 52, 0.90),
        );
        let presets = [5u64, 10, 25, 45];
        let bw = (w - 32.0 - 24.0) / 4.0;
        for (i, &m) in presets.iter().enumerate() {
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F {
                    left: c.left + 16.0 + i as f32 * (bw + 8.0),
                    top: y + 40.0,
                    right: c.left + 16.0 + i as f32 * (bw + 8.0) + bw,
                    bottom: y + 78.0,
                },
                &format!("{} min", m),
                rgba(255, 159, 10, 0.22),
                rgba(255, 184, 76, 0.98),
                ControlAction::StartTimer(m),
            );
        }
        y += 112.0;

        // Group 3: Dynamic Island Gestures & Live Capabilities Card
        self.draw_group_box(d2d, c.left, y, w, 166.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "GESTOS Y FUNCIONES EN VIVO", "GESTURES & LIVE CAPABILITIES"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 10.0, right: c.right - 16.0, bottom: y + 26.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let tips = [
            (tr(lang, "Clic central", "Middle click"), tr(lang, "Reproducir / Pausar música al instante", "Instant Play / Pause active media")),
            (tr(lang, "Rueda ratón", "Mouse wheel"), tr(lang, "HUD de volumen OLED con vúmetro WASAPI", "OLED Volume HUD with live WASAPI meter")),
            (tr(lang, "Clic derecho", "Right click"), tr(lang, "Salto directo de pestaña, Café y Cuentagotas", "Quick tab jump, Caffeine & Color Picker")),
            (tr(lang, "Punto naranja", "Orange dot"), tr(lang, "Indicador de privacidad cuando se usa el micrófono", "iOS privacy indicator whenever mic is active")),
            (tr(lang, "Multi-sesión", "Multi-session"), tr(lang, "Cambia entre Spotify, navegador y reproductores", "Switch between Spotify, browser & players")),
        ];
        for (i, (k, desc)) in tips.iter().enumerate() {
            let ty = y + 32.0 + i as f32 * 25.0;
            let kr = D2D_RECT_F { left: c.left + 16.0, top: ty, right: c.left + 114.0, bottom: ty + 20.0 };
            if let Some(kb) = solid_brush(d2d, rgba(ar, ag, ab, 0.20)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: kr, radiusX: 6.0, radiusY: 6.0 }, &kb); }
            }
            draw_text_center(gfx, d2d, k, kr, 10.0, weight_bold(), rgba(255, 255, 255, 0.94));
            draw_text_left(
                gfx, d2d, desc,
                D2D_RECT_F { left: kr.right + 12.0, top: ty, right: c.right - 16.0, bottom: ty + 20.0 },
                11.4, weight_normal(), rgba(255, 255, 255, 0.72),
            );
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
            tr(lang, "Widgets estilo iPhone (iOS 18)", "iPhone Desktop Widgets (iOS 18)"),
            tr(lang, "Tamaños S (1×1), M (2×1) y L (2×2) · Arrastra libremente o clic derecho en cada widget", "Sizes S (1×1), M (2×1) & L (2×2) · Drag freely or right-click any widget"),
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
        let styles = [
            (WidgetStyle::Glass, "Glass"),
            (WidgetStyle::Dark, tr(lang, "Oscuro", "Dark")),
            (WidgetStyle::Light, tr(lang, "Claro", "Light")),
        ];
        let sbw = 86.0;
        for (i, &(st, lbl)) in styles.iter().enumerate() {
            let sx = c.right - 14.0 - (3 - i) as f32 * (sbw + 6.0) + 6.0;
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: sx, top: gy + 9.0, right: sx + sbw, bottom: gy + 39.0 },
                lbl,
                if cfg.widget_style == st { rgba(ar, ag, ab, 0.92) } else { rgba(255, 255, 255, 0.08) },
                rgba(255, 255, 255, 0.96),
                ControlAction::SetWidgetStyle(st),
            );
        }
        y += 100.0;

        // 2x6 Interactive iPhone Widget Cards (All 12 Widgets with S | M | L Size Picker!)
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
        ];
        let col_w = (w - 12.0) * 0.5;
        let row_h = 33.0;
        let row_step = 37.5;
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
        y += 6.0 * row_step + 8.0;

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
            rgba(ar, ag, ab, 0.88), rgba(255, 255, 255, 0.98),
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
            tr(lang, "Fondos de Pantalla · Nano Banana 3", "4K Wallpapers · Nano Banana 3"),
            tr(lang, "8 diseños exclusivos Nano Banana 3 + 8 sedas 4K · clic para aplicar al instante", "8 exclusive Nano Banana 3 artworks + 8 procedural 4K silks · 1-click apply"),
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
        let card_h = 96.0;

        for (i, preset) in WALLPAPER_PRESETS.iter().enumerate() {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            let r = D2D_RECT_F {
                left: c.left + col * (card_w + gap),
                top: y0 + row * (card_h + 30.0),
                right: c.left + col * (card_w + gap) + card_w,
                bottom: y0 + row * (card_h + 30.0) + card_h,
            };
            let hov = self.is_hovered(r);
            let active = cfg.active_wallpaper_preset == i && cfg.custom_wallpaper_path.is_empty();
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 14.0, radiusY: 14.0 };

            if let Some(bmp) = self.wallpaper_thumbs.get(&i) {
                // Real Nano Banana 3 artwork live preview thumbnail!
                draw_cover_squircle_bitmap(gfx, d2d, bmp, r, 14.0, 1.0);
                // Sleek frosted "✦ NB3" badge in top-left corner
                let badge_r = D2D_RECT_F { left: r.left + 7.0, top: r.top + 7.0, right: r.left + 53.0, bottom: r.top + 23.0 };
                if let Some(bb) = solid_brush(d2d, rgba(8, 10, 16, 0.72)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 7.0, radiusY: 7.0 }, &bb); }
                }
                draw_text_center(gfx, d2d, "✦ NB3", badge_r, 8.8, weight_bold(), rgba(255, 255, 255, 0.92));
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
        let by = c.bottom - 40.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: by, right: c.left + 194.0, bottom: c.bottom },
            tr(lang, "Importar fondo...", "Import wallpaper..."),
            rgba(255, 255, 255, 0.12), rgba(255, 255, 255, 0.98),
            ControlAction::ImportWallpaper,
        );
        let lock_lbl = if cfg.iphone_lock_screen {
            tr(lang, "🔒 Bloqueo iPhone: ON", "🔒 iPhone Lock: ON")
        } else {
            tr(lang, "🔒 Bloqueo iPhone: OFF", "🔒 iPhone Lock: OFF")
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
            rgba(ar, ag, ab, 0.88), rgba(255, 255, 255, 0.99),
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
                        ControlAction::ToggleMacDesktopIcons => actions.push(AppAction::ToggleMacDesktopIcons),
                        ControlAction::ToggleMacosCursor => actions.push(AppAction::ToggleMacosCursor),
                        ControlAction::ToggleHideDesktopIcons => actions.push(AppAction::ToggleDesktopIcons),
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
                        ControlAction::CopyDiagnostics => {
                            actions.push(AppAction::CopyDiagnostics);
                        }
                        ControlAction::QuitAndRestore => actions.push(AppAction::QuitAndRestore),

                        ControlAction::ToggleShowDock => actions.push(AppAction::ToggleDock),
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
                        ControlAction::Slider(sk, sr) => {
                            let n = ((lx - sr.left) / (sr.right - sr.left).max(1.0)).clamp(0.0, 1.0);
                            apply_slider_value(cfg, sk, n);
                            cfg.save();
                            self.dragging_slider = Some((sk, sr));
                            unsafe { SetCapture(self.hwnd); }
                            actions.push(AppAction::ApplyConfigChanges);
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
                    actions.push(AppAction::ApplyConfigChanges);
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
                if self.dragging_slider.is_some() {
                    cfg.save();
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
