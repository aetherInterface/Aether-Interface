//! Authentic Full-Width Multi-Monitor macOS 26 Tahoe / Studio Liquid Glass Menu Bar!
//! - Seamless edge-to-edge translucent frosted wallpaper glass strip (`30 DIP` tall) on
//!   EVERY connected monitor (Primary + Secondary displays with independent per-monitor DPI &
//!   per-monitor fullscreen auto-hide, so fullscreen Netflix/YouTube/games on Monitor 2 hide
//!   ONLY Monitor 2's bar while Monitor 1 stays crisp!).
//! - Authentic macOS active-monitor focus styling: active monitor renders full brightness,
//!   inactive monitors dim subtly.
//! - Left: Aether Prism menu · Bold Active App · Interactive `File | Edit | View | Go | Window`
//!   dropdowns (including Multi-Monitor Window Teleport `Ctrl+Alt+Shift+←/→`).
//! - Right: Background Tray (`«`) · Live Telemetry Pill (`CPU/RAM/GPU`) · Muted-Mic Alert ·
//!   Live Now Playing Equalizer Pill · Volume Speaker (wheel adjusts) · Spotlight (`🔍`) ·
//!   Control Center (`⊞`) · Live Weather (`☀ 18°`) · Formatted Date & Clock (`Mié 31 Dic  08:25`).

use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_CONTROL,
};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, LoadCursorW, RegisterClassExW,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WM_APP,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, Language};
use crate::context_menu::{show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    draw_text_center, draw_text_left, linear_gradient_brush, rgba, solid_brush, weight_bold,
    weight_medium, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_control_center, draw_sf_mic, draw_sf_moon, draw_sf_play_pause, draw_sf_search,
    draw_sf_sparkle, draw_sf_speaker, draw_sf_sun,
};
use crate::liquid_glass::{map_monitor_backdrop_src, WallpaperGlassCache};
use crate::media_audio::{AudioCommand, LiveSystemState, MediaAudioService};
use crate::shared::{AppAction, PowerPlan, SharedNetState};
use crate::shell::{
    get_active_monitor_rect, get_all_monitor_infos, get_dpi_scale, get_primary_monitor_rect,
    is_monitor_true_fullscreen, launch_path, set_click_through,
};
use crate::spring::{Spring1D, SpringConfig};

const BAR_CLASS: &str = "AetherMenuBarTahoe26Wnd";
const BAR_H_DIP: f32 = 30.0;
const APPBAR_CALLBACK_MSG: u32 = WM_APP + 55;

#[derive(Debug, Clone, Copy)]
enum BarHit {
    AetherMenu,
    FileMenu,
    EditMenu,
    ViewMenu,
    GoMenu,
    WindowMenu,
    TrayChevron,
    TelemetryChip,
    MicMuteBadge,
    VolumeIcon,
    MediaNowPlaying,
    MediaQuick,
    Spotlight,
    ControlCenter,
    WeatherChip,
    ClockDate,
}

struct MonitorBar {
    hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_bmp: Option<ID2D1Bitmap>,
    backdrop_ver: u64,
    backdrop_dims: (f32, f32),
    dpi_scale: f32,
    mon_rect: RECT,
    w_px: u32,
    h_px: u32,
    w_dip: f32,
    is_primary: bool,
    appbar_registered: bool,

    hidden_for_fs: bool,
    slid_hidden: bool,
    z_order_synced: bool,
    hide_progress: f32,
    reveal_until: Option<Instant>,
    last_fs_check: Instant,

    mouse_local: Option<(f32, f32)>,
    last_hover_idx: Option<usize>,
    hover_pill_x: Spring1D,
    hover_pill_w: Spring1D,
    hover_pill_alpha: Spring1D,
    hover_pill_init: bool,
    hits: Vec<(D2D_RECT_F, BarHit)>,
    dirty: bool,
}

impl MonitorBar {
    fn create(mon: RECT, is_primary: bool, visible: bool) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(BAR_CLASS);
            let mw = (mon.right - mon.left).max(640);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left,
                mon.top,
                mw,
                32,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            let h_px = (BAR_H_DIP * dpi).round().max(24.0) as u32;
            let bar = Self {
                hwnd,
                surface: None,
                backdrop_bmp: None,
                backdrop_ver: 0,
                backdrop_dims: (1.0, 1.0),
                dpi_scale: dpi,
                mon_rect: mon,
                w_px: mw as u32,
                h_px,
                w_dip: mw as f32 / dpi,
                is_primary,
                appbar_registered: false,
                hidden_for_fs: false,
                slid_hidden: false,
                z_order_synced: false,
                hide_progress: 0.0,
                reveal_until: None,
                last_fs_check: Instant::now() - Duration::from_secs(1),
                mouse_local: None,
                last_hover_idx: None,
                hover_pill_x: Spring1D::new(10.0),
                hover_pill_w: Spring1D::new(40.0),
                hover_pill_alpha: Spring1D::new(0.0),
                hover_pill_init: false,
                hits: Vec::new(),
                dirty: true,
            };
            let show_flag = if visible {
                SWP_SHOWWINDOW
            } else {
                Default::default()
            };
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                mon.left,
                mon.top,
                mw,
                h_px as i32,
                SWP_NOACTIVATE | show_flag,
            );
            let _ = ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            Ok(bar)
        }
    }

    fn update_geometry(&mut self, mon: RECT, visible: bool) {
        let dpi = get_dpi_scale(self.hwnd);
        self.mon_rect = mon;
        self.dpi_scale = dpi;
        let w_px = (mon.right - mon.left).max(640) as u32;
        let h_px = (BAR_H_DIP * dpi).round().max(24.0) as u32;
        self.w_px = w_px;
        self.h_px = h_px;
        self.w_dip = w_px as f32 / dpi;

        if let Some(s) = self.surface.as_mut() {
            let _ = s.resize_if_needed(w_px, h_px, dpi);
        }
        self.z_order_synced = false;
        let show_flag = if visible && !self.hidden_for_fs {
            SWP_SHOWWINDOW
        } else {
            Default::default()
        };
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                mon.left,
                mon.top,
                w_px as i32,
                h_px as i32,
                SWP_NOACTIVATE | show_flag,
            );
        }
        self.dirty = true;
    }

    fn register_or_update_appbar(&mut self) {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uCallbackMessage: APPBAR_CALLBACK_MSG,
            uEdge: ABE_TOP,
            rc: RECT {
                left: self.mon_rect.left,
                top: self.mon_rect.top,
                right: self.mon_rect.right,
                bottom: self.mon_rect.top + self.h_px as i32,
            },
            lParam: LPARAM(0),
        };
        unsafe {
            if !self.appbar_registered && SHAppBarMessage(ABM_NEW, &mut abd) != 0 {
                self.appbar_registered = true;
            }
            if self.appbar_registered {
                let _ = SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                abd.rc.left = self.mon_rect.left;
                abd.rc.right = self.mon_rect.right;
                abd.rc.top = abd.rc.top.max(self.mon_rect.top);
                abd.rc.bottom = abd.rc.top + self.h_px as i32;
                let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
            }
        }
    }

    fn unregister_appbar(&mut self) {
        if !self.appbar_registered {
            return;
        }
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            ..Default::default()
        };
        unsafe {
            let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
        }
        self.appbar_registered = false;
    }

    fn is_animating(&self, visible: bool) -> bool {
        visible
            && !self.hidden_for_fs
            && ((self.hide_progress > 0.01 && self.hide_progress < 0.99)
                || self.hover_pill_x.is_moving(SpringConfig::PILL_GLIDE)
                || self.hover_pill_w.is_moving(SpringConfig::PILL_GLIDE)
                || self.hover_pill_alpha.is_moving(SpringConfig::SCALAR_FAST))
    }

    fn is_dirty(&self, visible: bool) -> bool {
        visible && !self.hidden_for_fs && !self.slid_hidden && self.dirty
    }
}

struct BarRenderCtx<'a> {
    cfg: &'a AppConfig,
    live: &'a LiveSystemState,
    net: &'a SharedNetState,
    active_app: &'a str,
    is_active_monitor: bool,
    eq_phase: f32,
    lt: windows::Win32::Foundation::SYSTEMTIME,
    wallpaper_glass: &'a WallpaperGlassCache,
}

pub struct MenuBarWindow {
    pub hwnd: HWND,
    bars: Vec<MonitorBar>,

    pub visible: bool,
    last_frame: Instant,
    last_eq_tick: Instant,
    last_active_mon_check: Instant,
    eq_phase: f32,

    active_app: String,
    active_mon: RECT,
    last_minute: u16,
    last_state_key: (u8, bool, bool, bool, u8),
    last_telemetry_key: (u8, u8, Option<u8>, i32, bool),
    last_media_key: (bool, String),
}

impl MenuBarWindow {
    pub fn new(cfg: &AppConfig) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(BAR_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(menu_bar_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }

        let primary_mon = get_primary_monitor_rect();
        let primary_bar = MonitorBar::create(primary_mon, true, cfg.show_menu_bar)?;
        let primary_hwnd = primary_bar.hwnd;
        let now = Instant::now();

        let mut this = Self {
            hwnd: primary_hwnd,
            bars: vec![primary_bar],
            visible: cfg.show_menu_bar,
            last_frame: now,
            last_eq_tick: now,
            last_active_mon_check: now - Duration::from_secs(1),
            eq_phase: 0.0,
            active_app: "Escritorio".to_string(),
            active_mon: primary_mon,
            last_minute: 99,
            last_state_key: (255, false, false, false, 255),
            last_telemetry_key: (255, 255, None, -999, false),
            last_media_key: (false, String::new()),
        };
        this.reposition(cfg);
        Ok(this)
    }

    pub fn is_animating(&self) -> bool {
        self.bars.iter().any(|b| b.is_animating(self.visible))
    }

    pub fn is_dirty(&self) -> bool {
        self.bars.iter().any(|b| b.is_dirty(self.visible))
    }

    pub fn reserved_top_px(&self, cfg: &AppConfig) -> i32 {
        if cfg.show_menu_bar {
            self.bars.first().map(|b| b.h_px as i32).unwrap_or(30)
        } else {
            0
        }
    }

    pub fn bar_height_px(&self) -> i32 {
        self.bars.first().map(|b| b.h_px as i32).unwrap_or(30)
    }

    pub fn mark_dirty(&mut self) {
        for bar in &mut self.bars {
            bar.dirty = true;
        }
    }

    pub fn unregister_appbar(&mut self) {
        for bar in &mut self.bars {
            bar.unregister_appbar();
        }
    }

    /// Re-registers every visible monitor's native Win32 AppBar after `explorer.exe` restarts
    /// (`TaskbarCreated`), since the new shell instance starts with an empty AppBar table.
    pub fn reregister_appbars(&mut self, cfg: &AppConfig) {
        for bar in &mut self.bars {
            bar.appbar_registered = false;
        }
        self.sync_config(cfg);
    }

    fn sync_secondary_bars(&mut self, cfg: &AppConfig) {
        let want_secondary = self.visible && cfg.menu_bar_all_monitors;
        let secondary_mons: Vec<RECT> = if want_secondary {
            get_all_monitor_infos()
                .into_iter()
                .filter(|(_, _, is_primary)| !*is_primary)
                .map(|(m, _, _)| m)
                .collect()
        } else {
            Vec::new()
        };

        // Unregister AppBar & destroy any excess secondary bars no longer needed
        while self.bars.len() > 1 + secondary_mons.len() {
            if let Some(mut removed) = self.bars.pop() {
                removed.unregister_appbar();
                unsafe {
                    let _ = DestroyWindow(removed.hwnd);
                }
            }
        }

        // Update existing secondary bars or create new ones for hot-plugged monitors,
        // registering each bar's own native Win32 AppBar so Explorer reserves 30px cleanly
        // with 0% CPU and zero SPI_SETWORKAREA conflicts!
        for (idx, mon) in secondary_mons.into_iter().enumerate() {
            let slot = idx + 1;
            if let Some(existing) = self.bars.get_mut(slot) {
                existing.update_geometry(mon, self.visible);
                if self.visible {
                    existing.register_or_update_appbar();
                }
            } else if let Ok(mut new_bar) = MonitorBar::create(mon, false, self.visible) {
                if self.visible {
                    new_bar.register_or_update_appbar();
                }
                self.bars.push(new_bar);
            }
        }
    }

    pub fn sync_config(&mut self, cfg: &AppConfig) {
        let want = cfg.show_menu_bar;
        if want != self.visible {
            self.visible = want;
            if !want {
                self.unregister_appbar();
                for bar in &mut self.bars {
                    bar.surface = None;
                    bar.backdrop_bmp = None;
                    unsafe {
                        let _ = ShowWindow(bar.hwnd, SW_HIDE);
                    }
                }
            } else {
                for bar in &mut self.bars {
                    if !bar.hidden_for_fs {
                        unsafe {
                            let _ = ShowWindow(bar.hwnd, SW_SHOWNOACTIVATE);
                        }
                    }
                }
            }
        }
        self.reposition(cfg);
        self.mark_dirty();
    }

    pub fn reposition(&mut self, cfg: &AppConfig) {
        let primary_mon = get_primary_monitor_rect();
        if let Some(primary) = self.bars.first_mut() {
            primary.update_geometry(primary_mon, self.visible);
            if self.visible {
                primary.register_or_update_appbar();
            }
        }
        self.sync_secondary_bars(cfg);
    }

    /// Guarantees the Dynamic Island ALWAYS floats strictly ABOVE the Primary Menu Bar in z-order.
    pub fn keep_below_island(&mut self, island_hwnd: HWND) {
        if island_hwnd.0.is_null() {
            return;
        }
        let Some(primary) = self.bars.first_mut() else {
            return;
        };
        unsafe {
            let _ = SetWindowPos(
                island_hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetWindowPos(
                primary.hwnd,
                island_hwnd,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        primary.z_order_synced = true;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        net: &SharedNetState,
        active_app: &str,
        overlap_top: bool,
        is_true_fullscreen: bool,
        wallpaper_glass: &WallpaperGlassCache,
        island_hwnd: HWND,
        own_pid: u32,
    ) {
        if !self.visible {
            return;
        }

        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.033);
        self.last_frame = now;

        // Global state change detection (broadcasts dirty across all monitor bars)
        let mut global_dirty = false;
        if self.active_app != active_app {
            self.active_app = active_app.to_string();
            global_dirty = true;
        }
        if now.duration_since(self.last_active_mon_check) >= Duration::from_millis(180) {
            self.last_active_mon_check = now;
            let next_active_mon = get_active_monitor_rect(own_pid);
            if next_active_mon != self.active_mon {
                self.active_mon = next_active_mon;
                global_dirty = true;
            }
        }
        let lt = unsafe { GetLocalTime() };
        let flags: u8 = (if cfg.night_shift_enabled { 1 } else { 0 })
            | (if cfg.dnd_enabled { 2 } else { 0 })
            | (if cfg.block_win_key_in_games { 4 } else { 0 })
            | (if cfg.menu_bar_show_live_chips { 8 } else { 0 })
            | (if cfg.menu_bar_show_telemetry { 16 } else { 0 });
        let vol_q = (live.master_volume * 20.0).round() as u8;
        let state_key = (vol_q, live.master_muted, live.mic_muted, live.media.is_playing, flags);
        if lt.wMinute != self.last_minute || state_key != self.last_state_key {
            self.last_minute = lt.wMinute;
            self.last_state_key = state_key;
            global_dirty = true;
        }
        let wx_q = if net.weather.city.is_empty() {
            -999
        } else {
            cfg.display_temp(net.weather.temp_c).round() as i32
        };
        let tel_key = (
            live.telemetry.sys_cpu_pct.round().clamp(0.0, 100.0) as u8,
            live.telemetry.sys_ram_pct.min(100) as u8,
            live.telemetry.gpu_temp_c,
            wx_q,
            live.telemetry.is_charging,
        );
        if tel_key != self.last_telemetry_key {
            self.last_telemetry_key = tel_key;
            global_dirty = true;
        }
        let media_key = (live.media.is_playing, live.media.title.clone());
        if media_key != self.last_media_key {
            self.last_media_key = media_key;
            global_dirty = true;
        }

        // Subtle 10 Hz animation tick for the 3-bar reactive Now Playing mini-equalizer (only when playing!)
        if cfg.menu_bar_show_live_chips
            && live.media.is_playing
            && !live.media.title.is_empty()
            && now.duration_since(self.last_eq_tick) >= Duration::from_millis(100)
        {
            self.eq_phase = (self.eq_phase + 0.42) % (std::f32::consts::TAU * 4.0);
            self.last_eq_tick = now;
            global_dirty = true;
        }

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }

        let mut need_primary_z_sync = false;
        for bar in &mut self.bars {
            if global_dirty || wallpaper_glass.version != bar.backdrop_ver {
                bar.dirty = true;
            }

            // Per-monitor fullscreen check: primary uses main.rs flag, secondary monitors check independently!
            let bar_fs = if bar.is_primary {
                is_true_fullscreen
            } else if now.duration_since(bar.last_fs_check) >= Duration::from_millis(240) {
                bar.last_fs_check = now;
                is_monitor_true_fullscreen(bar.mon_rect, own_pid)
            } else {
                bar.hidden_for_fs
            };

            if bar_fs != bar.hidden_for_fs {
                bar.hidden_for_fs = bar_fs;
                let cmd = if bar.hidden_for_fs { SW_HIDE } else { SW_SHOWNOACTIVATE };
                unsafe {
                    let _ = ShowWindow(bar.hwnd, cmd);
                }
                if !bar.hidden_for_fs {
                    if bar.is_primary {
                        need_primary_z_sync = true;
                    }
                    bar.dirty = true;
                }
            }
            if bar.hidden_for_fs {
                continue;
            }
            if bar.is_primary && !bar.z_order_synced {
                need_primary_z_sync = true;
            }

            let mon = bar.mon_rect;
            let in_bar = pt.x >= mon.left
                && pt.x <= mon.right
                && pt.y >= mon.top
                && pt.y <= mon.top + bar.h_px as i32 + 2;

            let close_btn_safe_x = mon.right - (185.0 * bar.dpi_scale).round() as i32;
            let near_top_safe = pt.y <= mon.top + 3 && pt.x >= mon.left && pt.x < close_btn_safe_x;
            let bar_overlap = if bar.is_primary { overlap_top } else { false };

            if near_top_safe
                || (bar.hide_progress < 0.5 && in_bar && (!bar_overlap || pt.x < close_btn_safe_x))
            {
                bar.reveal_until = Some(now + Duration::from_millis(650));
            }
            let revealed = bar.reveal_until.map(|t| now < t).unwrap_or(false);
            let want_hide = bar_overlap && !revealed;
            let target_h = if want_hide { 1.0f32 } else { 0.0f32 };

            let mut moved = false;
            let diff = target_h - bar.hide_progress;
            if diff.abs() > 0.004 {
                bar.hide_progress += diff * (1.0 - (-24.0 * dt).exp());
                if (target_h - bar.hide_progress).abs() <= 0.004 {
                    bar.hide_progress = target_h;
                }
                moved = true;
            }
            set_click_through(bar.hwnd, bar.hide_progress > 0.65);

            let want_slid_hide = bar.hide_progress >= 0.99;
            if want_slid_hide != bar.slid_hidden {
                bar.slid_hidden = want_slid_hide;
                let cmd = if bar.slid_hidden { SW_HIDE } else { SW_SHOWNOACTIVATE };
                unsafe {
                    let _ = ShowWindow(bar.hwnd, cmd);
                }
                if !bar.slid_hidden {
                    if bar.is_primary {
                        need_primary_z_sync = true;
                    }
                    bar.dirty = true;
                }
            }
            if bar.slid_hidden {
                continue;
            }

            if !in_bar && bar.mouse_local.is_some() {
                bar.mouse_local = None;
                bar.last_hover_idx = None;
                bar.dirty = true;
            }

            // 240 Hz spring-gliding Liquid Glass hover capsule
            let hovered_rect = bar.mouse_local.and_then(|(mx, my)| {
                bar.hits
                    .iter()
                    .find(|(r, _)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
                    .map(|(r, _)| *r)
            });
            if let Some(hr) = hovered_rect {
                let rw = (hr.right - hr.left).max(16.0);
                if !bar.hover_pill_init
                    || bar.hover_pill_alpha.pos < 0.05
                    || (hr.left - bar.hover_pill_x.pos).abs() > 260.0
                {
                    bar.hover_pill_x.snap(hr.left);
                    bar.hover_pill_w.snap(rw);
                    bar.hover_pill_init = true;
                } else {
                    bar.hover_pill_x.set_target(hr.left);
                    bar.hover_pill_w.set_target(rw);
                }
                bar.hover_pill_alpha.set_target(1.0);
            } else {
                bar.hover_pill_alpha.set_target(0.0);
            }
            let hx_m = bar.hover_pill_x.step(dt, SpringConfig::PILL_GLIDE);
            let hw_m = bar.hover_pill_w.step(dt, SpringConfig::PILL_GLIDE);
            let ha_m = bar.hover_pill_alpha.step(dt, SpringConfig::SCALAR_FAST);
            if hx_m || hw_m || ha_m {
                bar.dirty = true;
            }

            let slide_px = (bar.hide_progress * (BAR_H_DIP + 6.0) * bar.dpi_scale).round() as i32;
            let alpha_u8 = ((1.0 - bar.hide_progress).clamp(0.0, 1.0) * 255.0).round() as u8;
            let cur_y = mon.top - slide_px;

            if bar.dirty {
                bar.dirty = false;
                let rctx = BarRenderCtx {
                    cfg,
                    live,
                    net,
                    active_app: &self.active_app,
                    is_active_monitor: bar.mon_rect == self.active_mon,
                    eq_phase: self.eq_phase,
                    lt,
                    wallpaper_glass,
                };
                render_single_bar(bar, gfx, &rctx, cur_y, alpha_u8);
            } else if moved {
                if let Some(s) = bar.surface.as_ref() {
                    s.present_cached_pos_alpha(mon.left, cur_y, alpha_u8);
                }
            }
        }

        if need_primary_z_sync {
            self.keep_below_island(island_hwnd);
        }
    }

    #[allow(clippy::too_many_arguments)]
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
        let Some(bar) = self.bars.iter_mut().find(|b| b.hwnd == hwnd) else {
            return;
        };
        let lx = (lparam.0 & 0xFFFF) as i16 as f32 / bar.dpi_scale;
        let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / bar.dpi_scale;

        match msg {
            WM_MOUSEMOVE => {
                bar.mouse_local = Some((lx, ly));
                let hov = bar.hits.iter().position(|(r, _)| {
                    lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom
                });
                if hov != bar.last_hover_idx {
                    bar.last_hover_idx = hov;
                    bar.dirty = true;
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
                let next = menu_bar_wheel_volume(live.master_volume, delta);
                media_svc.send(AudioCommand::SetMasterVolume(next));
            }
            WM_MBUTTONDOWN => {
                let hit = bar
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| *h);
                if matches!(hit, Some(BarHit::MediaNowPlaying | BarHit::MediaQuick)) {
                    media_svc.send(AudioCommand::MediaNext);
                } else {
                    media_svc.send(AudioCommand::ToggleMasterMute);
                }
            }
            WM_RBUTTONUP => {
                let hit = bar
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| *h);
                match hit {
                    Some(BarHit::MediaNowPlaying | BarHit::MediaQuick) => {
                        actions.push(AppAction::OpenIslandTab(0));
                    }
                    Some(BarHit::VolumeIcon) => actions.push(AppAction::OpenIslandTab(1)),
                    Some(BarHit::WeatherChip) => actions.push(AppAction::OpenIslandTab(3)),
                    Some(BarHit::TelemetryChip) => actions.push(AppAction::OpenIslandTab(5)),
                    _ => {}
                }
            }
            WM_LBUTTONDOWN => {
                let hit = bar
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(r, h)| (*r, *h));
                let Some((hr, act)) = hit else { return };
                let lang = cfg.language;
                let anchor_x = bar.mon_rect.left + (hr.left * bar.dpi_scale).round() as i32;
                let anchor_y = bar.mon_rect.top + bar.h_px as i32 + 2;

                match act {
                    BarHit::AetherMenu => {
                        let items = vec![
                            GlassMenuItem::item(1, tr(lang, "Ajustes de Aether Pro...", "Aether Pro Settings...")).with_shortcut("Ctrl+Alt+S"),
                            GlassMenuItem::item(12, tr(lang, "Apariencia y Liquid Glass...", "Appearance & Liquid Glass...")),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(2, "Mission Control (Exposé)").with_shortcut("Ctrl+Alt+M"),
                            GlassMenuItem::item(3, tr(lang, "Centro de Control", "Control Center")).with_shortcut("Ctrl+Alt+N"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::checked(7, tr(lang, "Luz Nocturna (Night Shift)", "Night Shift"), cfg.night_shift_enabled),
                            GlassMenuItem::checked(8, tr(lang, "No Molestar (Enfoque)", "Do Not Disturb"), cfg.dnd_enabled),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(9, tr(lang, "Energía: Alto Rendimiento", "Power: High Performance")),
                            GlassMenuItem::item(10, tr(lang, "Energía: Equilibrado", "Power: Balanced")),
                            GlassMenuItem::item(11, tr(lang, "Energía: Ahorro", "Power: Power Saver")),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(4, tr(lang, "Bloquear pantalla (iPhone)", "Lock Screen (iPhone)")).with_shortcut("Ctrl+Alt+L"),
                            GlassMenuItem::item(5, tr(lang, "Opciones de Energía...", "Power Options...")),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(6, tr(lang, "Salir y restaurar Windows", "Quit & Restore Windows")).destructive(),
                        ];
                        if let Some(cmd) = show_glass_context_menu(gfx, POINT { x: anchor_x, y: anchor_y }, cfg.accent_rgb(), &items) {
                            match cmd {
                                1 => actions.push(AppAction::OpenSettings),
                                12 => actions.push(AppAction::OpenSettingsTab(1)),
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
                    BarHit::FileMenu => {
                        let items = vec![
                            GlassMenuItem::item(1, tr(lang, "Nueva ventana del Explorador", "New Explorer Window")).with_shortcut("Win+E"),
                            GlassMenuItem::item(2, tr(lang, "Nueva pestaña / ventana", "New Window")).with_shortcut("Ctrl+N"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(3, tr(lang, "Captura Studio (PNG)", "Studio Screenshot")).with_shortcut("Ctrl+Alt+P"),
                            GlassMenuItem::item(4, tr(lang, "Cuentagotas de color", "Color Picker")).with_shortcut("Ctrl+Alt+C"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(5, tr(lang, "Cerrar pestaña activa", "Close Active Tab")).with_shortcut("Ctrl+W"),
                        ];
                        if let Some(cmd) = show_glass_context_menu(gfx, POINT { x: anchor_x, y: anchor_y }, cfg.accent_rgb(), &items) {
                            match cmd {
                                1 => actions.push(AppAction::OpenFinder),
                                2 => send_ctrl_key(b'N'),
                                3 => actions.push(AppAction::CaptureStudioScreenshot),
                                4 => actions.push(AppAction::StartColorPicker),
                                5 => send_ctrl_key(b'W'),
                                _ => {}
                            }
                        }
                    }
                    BarHit::EditMenu => {
                        let items = vec![
                            GlassMenuItem::item(1, tr(lang, "Deshacer", "Undo")).with_shortcut("Ctrl+Z"),
                            GlassMenuItem::item(2, tr(lang, "Rehacer", "Redo")).with_shortcut("Ctrl+Y"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(3, tr(lang, "Cortar", "Cut")).with_shortcut("Ctrl+X"),
                            GlassMenuItem::item(4, tr(lang, "Copiar", "Copy")).with_shortcut("Ctrl+C"),
                            GlassMenuItem::item(5, tr(lang, "Pegar", "Paste")).with_shortcut("Ctrl+V"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(6, tr(lang, "Historial del Portapapeles", "Clipboard History")).with_shortcut("Ctrl+Alt+V"),
                        ];
                        if let Some(cmd) = show_glass_context_menu(gfx, POINT { x: anchor_x, y: anchor_y }, cfg.accent_rgb(), &items) {
                            match cmd {
                                1 => send_ctrl_key(b'Z'),
                                2 => send_ctrl_key(b'Y'),
                                3 => send_ctrl_key(b'X'),
                                4 => send_ctrl_key(b'C'),
                                5 => send_ctrl_key(b'V'),
                                6 => actions.push(AppAction::OpenSpotlightClipboard),
                                _ => {}
                            }
                        }
                    }
                    BarHit::ViewMenu => {
                        let items = vec![
                            GlassMenuItem::checked(1, tr(lang, "Modo Oscuro", "Dark Mode"), !cfg.is_light_mode()),
                            GlassMenuItem::checked(2, tr(lang, "Luz Nocturna", "Night Shift"), cfg.night_shift_enabled),
                            GlassMenuItem::separator(),
                            GlassMenuItem::checked(3, tr(lang, "Mostrar Widgets", "Show Widgets"), cfg.show_widgets).with_shortcut("Ctrl+Alt+W"),
                            GlassMenuItem::checked(4, tr(lang, "Mostrar Fluid Dock", "Show Fluid Dock"), cfg.show_dock),
                            GlassMenuItem::checked(5, tr(lang, "Mostrar Isla Dinámica", "Show Dynamic Island"), cfg.show_island),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(6, tr(lang, "Personalizar Liquid Glass...", "Customize Liquid Glass...")),
                        ];
                        if let Some(cmd) = show_glass_context_menu(gfx, POINT { x: anchor_x, y: anchor_y }, cfg.accent_rgb(), &items) {
                            match cmd {
                                1 => actions.push(AppAction::ToggleSystemDarkMode),
                                2 => actions.push(AppAction::ToggleNightShift),
                                3 => actions.push(AppAction::ToggleWidgets),
                                4 => actions.push(AppAction::ToggleDock),
                                5 => actions.push(AppAction::ToggleIsland),
                                6 => actions.push(AppAction::OpenSettingsTab(1)),
                                _ => {}
                            }
                        }
                    }
                    BarHit::GoMenu => {
                        let items = vec![
                            GlassMenuItem::item(1, tr(lang, "Explorador de archivos", "File Explorer")).with_shortcut("Win+E"),
                            GlassMenuItem::item(2, "Launchpad").with_shortcut("Win"),
                            GlassMenuItem::item(3, "Spotlight").with_shortcut("Alt+Space"),
                            GlassMenuItem::separator(),
                            GlassMenuItem::item(4, tr(lang, "Descargas", "Downloads")),
                            GlassMenuItem::item(5, tr(lang, "Documentos", "Documents")),
                            GlassMenuItem::item(6, tr(lang, "Papelera", "Trash")),
                        ];
                        if let Some(cmd) = show_glass_context_menu(gfx, POINT { x: anchor_x, y: anchor_y }, cfg.accent_rgb(), &items) {
                            match cmd {
                                1 => actions.push(AppAction::OpenFinder),
                                2 => actions.push(AppAction::OpenLaunchpad),
                                3 => actions.push(AppAction::OpenSpotlight),
                                4 => {
                                    if let Ok(u) = std::env::var("USERPROFILE") {
                                        launch_path(&format!("{u}\\Downloads"), "");
                                    }
                                }
                                5 => {
                                    if let Ok(u) = std::env::var("USERPROFILE") {
                                        launch_path(&format!("{u}\\Documents"), "");
                                    }
                                }
                                6 => actions.push(AppAction::OpenTrash),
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
                            GlassMenuItem::item(13, tr(lang, "Mover al monitor siguiente", "Move to Next Monitor")).with_shortcut("Ctrl+Alt+Shift+→"),
                            GlassMenuItem::item(14, tr(lang, "Mover al monitor anterior", "Move to Previous Monitor")).with_shortcut("Ctrl+Alt+Shift+←"),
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
                        if let Some(cmd) = show_glass_context_menu(gfx, POINT { x: anchor_x, y: anchor_y }, cfg.accent_rgb(), &items) {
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
                                13 => actions.push(AppAction::MoveWindowToMonitor(1)),
                                14 => actions.push(AppAction::MoveWindowToMonitor(-1)),
                                _ => {}
                            }
                        }
                    }
                    BarHit::TrayChevron => actions.push(AppAction::ToggleTrayPopover),
                    BarHit::TelemetryChip => actions.push(AppAction::OpenIslandTab(5)),
                    BarHit::MicMuteBadge => actions.push(AppAction::ToggleMicMute),
                    BarHit::VolumeIcon => media_svc.send(AudioCommand::ToggleMasterMute),
                    BarHit::MediaNowPlaying | BarHit::MediaQuick => {
                        media_svc.send(AudioCommand::MediaPlayPause)
                    }
                    BarHit::Spotlight => actions.push(AppAction::OpenSpotlight),
                    BarHit::ControlCenter => actions.push(AppAction::ToggleControlCenter),
                    BarHit::WeatherChip => actions.push(AppAction::OpenIslandTab(3)),
                    BarHit::ClockDate => actions.push(AppAction::ToggleExpandIsland),
                }
            }
            _ => {}
        }
    }
}

fn render_single_bar(
    bar: &mut MonitorBar,
    gfx: &mut GfxContext,
    ctx: &BarRenderCtx<'_>,
    cur_y: i32,
    alpha: u8,
) {
    if bar.surface.is_none() {
        if let Ok(s) = DCompSurface::new(gfx, bar.hwnd, bar.w_px, bar.h_px, bar.dpi_scale) {
            bar.surface = Some(s);
        } else {
            return;
        }
    }

    if bar.backdrop_ver != ctx.wallpaper_glass.version || bar.backdrop_bmp.is_none() {
        if let Some(s) = bar.surface.as_ref() {
            bar.backdrop_bmp = ctx.wallpaper_glass.build_blurred_bitmap(gfx, &s.d2d);
            bar.backdrop_ver = ctx.wallpaper_glass.version;
            bar.backdrop_dims = (
                ctx.wallpaper_glass.width.max(1) as f32,
                ctx.wallpaper_glass.height.max(1) as f32,
            );
        }
    }

    bar.hits.clear();
    let d2d = {
        let s = bar.surface.as_ref().unwrap();
        s.begin_draw();
        s.d2d.clone()
    };

    let cfg = ctx.cfg;
    let live = ctx.live;
    let light = cfg.is_light_mode();
    let glass_op = cfg.glass_opacity.clamp(0.0, 1.0);
    let accent = cfg.accent_rgb();
    let [ar, ag, ab] = accent;
    // Authentic macOS multi-monitor active focus: inactive monitor bars soften text subtly
    let focus_a = if ctx.is_active_monitor { 1.0f32 } else { 0.68f32 };
    let fg = if light {
        rgba(16, 20, 30, 0.94 * focus_a)
    } else {
        rgba(255, 255, 255, 0.95 * focus_a)
    };
    let fg_sub = if light {
        rgba(16, 20, 30, 0.72 * focus_a)
    } else {
        rgba(255, 255, 255, 0.80 * focus_a)
    };

    let full = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: bar.w_dip,
        bottom: BAR_H_DIP,
    };

    // 1. Real blurred wallpaper Liquid Glass edge-to-edge backdrop!
    if let Some(bmp) = bar.backdrop_bmp.as_ref() {
        let src = map_monitor_backdrop_src(
            full,
            bar.mon_rect.left,
            bar.mon_rect.top,
            bar.dpi_scale,
            bar.mon_rect,
            bar.backdrop_dims.0,
            bar.backdrop_dims.1,
        );
        unsafe {
            d2d.DrawBitmap(
                bmp,
                Some(&full),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&src),
            );
        }
    }

    // Translucent optical glass veil controlled by `cfg.glass_opacity`
    let (c_top, c_bot) = if light {
        let a = (0.36 + glass_op * 0.50).min(0.92);
        (rgba(252, 254, 255, a + 0.04), rgba(236, 240, 250, a))
    } else {
        let a = (0.20 + glass_op * 0.62).min(0.88);
        (rgba(22, 26, 38, a), rgba(12, 14, 22, a + 0.08))
    };
    if let Some(bg) = linear_gradient_brush(
        &d2d,
        D2D_POINT_2F { x: 0.0, y: 0.0 },
        D2D_POINT_2F { x: 0.0, y: BAR_H_DIP },
        c_top,
        c_bot,
    ) {
        unsafe {
            d2d.FillRectangle(&full, &bg);
        }
    }
    // Crisp luminous bottom separation hairline (authentic macOS Tahoe edge!)
    if let Some(hl) = solid_brush(
        &d2d,
        if light {
            rgba(0, 0, 0, 0.09)
        } else {
            rgba(255, 255, 255, 0.14)
        },
    ) {
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: 0.0, y: BAR_H_DIP - 0.5 },
                D2D_POINT_2F { x: bar.w_dip, y: BAR_H_DIP - 0.5 },
                &hl,
                0.8,
                None,
            );
        }
    }

    let cy = BAR_H_DIP * 0.5;
    // 240 Hz spring-gliding Liquid Glass hover pill
    let pill_a = bar.hover_pill_alpha.pos.clamp(0.0, 1.0);
    if pill_a > 0.015 {
        let gr = D2D_RECT_F {
            left: bar.hover_pill_x.pos,
            top: 3.0,
            right: bar.hover_pill_x.pos + bar.hover_pill_w.pos,
            bottom: BAR_H_DIP - 3.0,
        };
        let gcol = if light {
            rgba(0, 0, 0, 0.085 * pill_a)
        } else {
            rgba(255, 255, 255, 0.155 * pill_a)
        };
        if let Some(hb) = solid_brush(&d2d, gcol) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: gr, radiusX: 6.5, radiusY: 6.5 },
                    &hb,
                );
            }
        }
    }
    let draw_hov = |r: D2D_RECT_F, mouse: Option<(f32, f32)>| -> bool {
        mouse
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    };

    // ── LEFT SIDE: Aether Logo · Bold Active App · File · Edit · View · Go · Window ──
    let mut x = 10.0f32;
    let logo_r = D2D_RECT_F { left: x, top: 3.0, right: x + 28.0, bottom: BAR_H_DIP - 3.0 };
    let logo_hov = draw_hov(logo_r, bar.mouse_local);
    draw_sf_sparkle(
        gfx,
        &d2d,
        x + 14.0,
        cy,
        13.5,
        if logo_hov { rgba(ar, ag, ab, 1.0) } else { fg },
    );
    bar.hits.push((logo_r, BarHit::AetherMenu));
    x = logo_r.right + 4.0;

    let app_txt = if ctx.active_app.trim().is_empty() {
        tr(cfg.language, "Explorador", "Explorer").to_string()
    } else {
        ctx.active_app.to_string()
    };
    let (app_tw, _) = gfx.measure_text(&app_txt, 12.6, weight_bold());
    let app_w = (app_tw + 14.0).clamp(52.0, 152.0);
    let app_r = D2D_RECT_F { left: x, top: 3.0, right: x + app_w, bottom: BAR_H_DIP - 3.0 };
    draw_text_center(gfx, &d2d, &app_txt, app_r, 12.6, weight_bold(), fg);
    bar.hits.push((app_r, BarHit::AetherMenu));
    x = app_r.right + 4.0;

    let lang = cfg.language;
    let menus: [(&str, BarHit); 5] = [
        (tr(lang, "Archivo", "File"), BarHit::FileMenu),
        (tr(lang, "Edición", "Edit"), BarHit::EditMenu),
        (tr(lang, "Ver", "View"), BarHit::ViewMenu),
        (tr(lang, "Ir", "Go"), BarHit::GoMenu),
        (tr(lang, "Ventana", "Window"), BarHit::WindowMenu),
    ];
    let left_limit = if bar.is_primary {
        (bar.w_dip * 0.5 - 220.0).max(320.0)
    } else {
        (bar.w_dip * 0.5 - 80.0).max(360.0)
    };
    for (lbl, hit) in menus {
        let (mw, _) = gfx.measure_text(lbl, 12.4, weight_medium());
        let item_w = mw + 16.0;
        if x + item_w > left_limit {
            break;
        }
        let mr = D2D_RECT_F { left: x, top: 3.0, right: x + item_w, bottom: BAR_H_DIP - 3.0 };
        draw_text_center(gfx, &d2d, lbl, mr, 12.4, weight_medium(), fg_sub);
        bar.hits.push((mr, hit));
        x = mr.right + 1.0;
    }

    // ── RIGHT SIDE (Right-to-Left layout) ──
    let right_limit = if bar.is_primary {
        (bar.w_dip * 0.5 + 225.0).min(bar.w_dip - 260.0)
    } else {
        (bar.w_dip * 0.5 + 20.0).min(bar.w_dip - 260.0)
    };
    let mut rx = bar.w_dip - 10.0;

    // 1. Formatted macOS Date & Clock
    let date_time = format_menubar_datetime(ctx.lt, lang);
    let (dt_w, _) = gfx.measure_text(&date_time, 12.3, weight_semibold());
    let clk_w = (dt_w + 16.0).max(108.0);
    let clk_r = D2D_RECT_F { left: rx - clk_w, top: 3.0, right: rx, bottom: BAR_H_DIP - 3.0 };
    draw_text_center(gfx, &d2d, &date_time, clk_r, 12.3, weight_semibold(), fg);
    bar.hits.push((clk_r, BarHit::ClockDate));
    rx = clk_r.left - 4.0;

    // 2. Live Weather Pill (e.g. "☀ 18°") when weather is loaded and live chips enabled
    if cfg.menu_bar_show_live_chips && !ctx.net.weather.city.is_empty() {
        let temp_i = cfg.display_temp(ctx.net.weather.temp_c).round() as i32;
        let wx_txt = format!("{}°", temp_i);
        let (wx_tw, _) = gfx.measure_text(&wx_txt, 11.8, weight_semibold());
        let wx_w = wx_tw + 26.0;
        if rx - wx_w > right_limit {
            let wx_r = D2D_RECT_F { left: rx - wx_w, top: 3.0, right: rx, bottom: BAR_H_DIP - 3.0 };
            let ic_col = if ctx.net.weather.is_day {
                rgba(255, 204, 64, 0.96 * focus_a)
            } else {
                rgba(164, 198, 255, 0.94 * focus_a)
            };
            if ctx.net.weather.is_day {
                draw_sf_sun(gfx, &d2d, wx_r.left + 12.5, cy, 12.0, ic_col);
            } else {
                draw_sf_moon(gfx, &d2d, wx_r.left + 12.5, cy, 11.5, ic_col);
            }
            draw_text_left(
                gfx,
                &d2d,
                &wx_txt,
                D2D_RECT_F { left: wx_r.left + 21.5, top: 3.0, right: wx_r.right - 3.0, bottom: BAR_H_DIP - 3.0 },
                11.8,
                weight_semibold(),
                fg,
            );
            bar.hits.push((wx_r, BarHit::WeatherChip));
            rx = wx_r.left - 3.0;
        }
    }

    // 3. Control Center dual-toggle SF icon (with emerald Game Mode dot)
    let cc_r = D2D_RECT_F { left: rx - 28.0, top: 3.0, right: rx, bottom: BAR_H_DIP - 3.0 };
    let cc_hov = draw_hov(cc_r, bar.mouse_local);
    draw_sf_control_center(
        &d2d,
        (cc_r.left + cc_r.right) * 0.5,
        cy,
        14.5,
        if cc_hov { rgba(ar, ag, ab, 1.0) } else { fg },
    );
    if cfg.block_win_key_in_games {
        if let Some(dot) = solid_brush(&d2d, rgba(48, 209, 88, 0.98)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cc_r.right - 4.5, y: cc_r.top + 4.5 },
                        radiusX: 2.3,
                        radiusY: 2.3,
                    },
                    &dot,
                );
            }
        }
    }
    bar.hits.push((cc_r, BarHit::ControlCenter));
    rx = cc_r.left - 3.0;

    // 4. Spotlight Search SF Magnifying Glass
    let sp_r = D2D_RECT_F { left: rx - 28.0, top: 3.0, right: rx, bottom: BAR_H_DIP - 3.0 };
    let sp_hov = draw_hov(sp_r, bar.mouse_local);
    draw_sf_search(
        gfx,
        &d2d,
        (sp_r.left + sp_r.right) * 0.5,
        cy,
        14.0,
        if sp_hov { rgba(ar, ag, ab, 1.0) } else { fg },
    );
    bar.hits.push((sp_r, BarHit::Spotlight));
    rx = sp_r.left - 3.0;

    // 5. Volume Speaker SF Symbol (wheel adjusts volume, click mutes!)
    let vol_r = D2D_RECT_F { left: rx - 28.0, top: 3.0, right: rx, bottom: BAR_H_DIP - 3.0 };
    draw_sf_speaker(
        gfx,
        &d2d,
        (vol_r.left + vol_r.right) * 0.5,
        cy,
        14.5,
        live.master_volume,
        live.master_muted,
        fg,
    );
    bar.hits.push((vol_r, BarHit::VolumeIcon));
    rx = vol_r.left - 3.0;

    // 6. Muted-Microphone Alert Pill (appears automatically when system mic is muted!)
    if cfg.menu_bar_show_live_chips && live.mic_muted && rx - 28.0 > right_limit {
        let mic_r = D2D_RECT_F { left: rx - 26.0, top: 4.0, right: rx, bottom: BAR_H_DIP - 4.0 };
        if let Some(mb) = solid_brush(&d2d, rgba(255, 69, 58, 0.24)) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: mic_r, radiusX: 6.0, radiusY: 6.0 },
                    &mb,
                );
            }
        }
        draw_sf_mic(
            gfx,
            &d2d,
            (mic_r.left + mic_r.right) * 0.5,
            cy,
            13.0,
            true,
            rgba(255, 92, 82, 0.98 * focus_a),
        );
        bar.hits.push((mic_r, BarHit::MicMuteBadge));
        rx = mic_r.left - 4.0;
    }

    // 7. Now Playing: Animated Equalizer Live Pill when playing, or clean Play/Pause circle when paused
    if cfg.menu_bar_show_live_chips && live.media.is_playing && !live.media.title.is_empty() {
        let short_t = truncate_media_chip(&live.media.title, 22);
        let (mtw, _) = gfx.measure_text(&short_t, 11.4, weight_medium());
        let np_w = (mtw + 30.0).clamp(64.0, 178.0);
        if rx - np_w > right_limit {
            let np_r = D2D_RECT_F { left: rx - np_w, top: 4.0, right: rx, bottom: BAR_H_DIP - 4.0 };
            let pill_bg = if light {
                rgba(ar, ag, ab, 0.14)
            } else {
                rgba(ar, ag, ab, 0.20)
            };
            if let Some(nb) = solid_brush(&d2d, pill_bg) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: np_r, radiusX: 7.5, radiusY: 7.5 },
                        &nb,
                    );
                }
            }
            if let Some(rim) = solid_brush(&d2d, rgba(ar, ag, ab, 0.42)) {
                unsafe {
                    d2d.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: np_r, radiusX: 7.5, radiusY: 7.5 },
                        &rim,
                        0.85,
                        None,
                    );
                }
            }
            // 3 reactive miniature equalizer bars
            if let Some(eq_b) = solid_brush(&d2d, rgba(ar, ag, ab, 0.98 * focus_a)) {
                for i in 0..3 {
                    let phase = ctx.eq_phase + (i as f32) * 1.35;
                    let h = 3.5 + ((phase.sin() * 0.5 + 0.5) * 7.5);
                    let bx = np_r.left + 8.0 + (i as f32) * 3.8;
                    let br = D2D_RECT_F {
                        left: bx,
                        top: cy + 5.5 - h,
                        right: bx + 2.2,
                        bottom: cy + 5.5,
                    };
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: br, radiusX: 1.1, radiusY: 1.1 },
                            &eq_b,
                        );
                    }
                }
            }
            draw_text_left(
                gfx,
                &d2d,
                &short_t,
                D2D_RECT_F { left: np_r.left + 23.0, top: 4.0, right: np_r.right - 7.0, bottom: BAR_H_DIP - 4.0 },
                11.4,
                weight_medium(),
                fg,
            );
            bar.hits.push((np_r, BarHit::MediaNowPlaying));
            rx = np_r.left - 4.0;
        }
    } else {
        let mp_r = D2D_RECT_F { left: rx - 28.0, top: 3.0, right: rx, bottom: BAR_H_DIP - 3.0 };
        let mp_hov = draw_hov(mp_r, bar.mouse_local);
        let mpcx = (mp_r.left + mp_r.right) * 0.5;
        let ring_col = if live.media.is_playing {
            rgba(ar, ag, ab, 0.96)
        } else if mp_hov {
            fg
        } else {
            fg_sub
        };
        if let Some(rb) = solid_brush(&d2d, ring_col) {
            unsafe {
                d2d.DrawEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: mpcx, y: cy }, radiusX: 7.4, radiusY: 7.4 },
                    &rb,
                    1.25,
                    None,
                );
            }
        }
        draw_sf_play_pause(
            gfx,
            &d2d,
            mpcx + if live.media.is_playing { 0.0 } else { 0.6 },
            cy,
            8.6,
            live.media.is_playing,
            ring_col,
        );
        bar.hits.push((mp_r, BarHit::MediaQuick));
        rx = mp_r.left - 3.0;
    }

    // 8. Live Hardware Telemetry Pill (`CPU 14% · GPU 48°` or `CPU 14% · RAM 42%`)
    if cfg.menu_bar_show_live_chips && cfg.menu_bar_show_telemetry {
        let tel_txt = format_menubar_telemetry(
            live.telemetry.sys_cpu_pct,
            live.telemetry.sys_ram_pct,
            live.telemetry.gpu_temp_c,
        );
        let (ttw, _) = gfx.measure_text(&tel_txt, 10.8, weight_semibold());
        let tel_w = ttw + 16.0;
        if rx - tel_w > right_limit {
            let tel_r = D2D_RECT_F { left: rx - tel_w, top: 4.5, right: rx, bottom: BAR_H_DIP - 4.5 };
            let tbg = if light {
                rgba(0, 0, 0, 0.055)
            } else {
                rgba(255, 255, 255, 0.075)
            };
            if let Some(tb) = solid_brush(&d2d, tbg) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: tel_r, radiusX: 6.5, radiusY: 6.5 },
                        &tb,
                    );
                }
            }
            draw_text_center(gfx, &d2d, &tel_txt, tel_r, 10.8, weight_semibold(), fg_sub);
            bar.hits.push((tel_r, BarHit::TelemetryChip));
            rx = tel_r.left - 4.0;
        }
    }

    // 9. Tray / Background Processes Chevron (`«`)
    let tr_r = D2D_RECT_F { left: rx - 24.0, top: 3.0, right: rx, bottom: BAR_H_DIP - 3.0 };
    draw_text_center(gfx, &d2d, "«", tr_r, 14.0, weight_semibold(), fg_sub);
    bar.hits.push((tr_r, BarHit::TrayChevron));

    if let Some(s) = bar.surface.as_ref() {
        s.end_draw_and_present_pos_alpha(bar.mon_rect.left, cur_y, alpha);
    }
}

fn truncate_media_chip(title: &str, max_chars: usize) -> String {
    let trimmed = title.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

fn format_menubar_telemetry(cpu_pct: f32, ram_pct: u32, gpu_temp_c: Option<u8>) -> String {
    let cpu = cpu_pct.round().clamp(0.0, 100.0) as u32;
    if let Some(gt) = gpu_temp_c {
        format!("CPU {}% · GPU {}°", cpu, gt)
    } else {
        format!("CPU {}% · RAM {}%", cpu, ram_pct.min(100))
    }
}

fn send_ctrl_key(vk: u8) {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_CONTROL, ..Default::default() } },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk as u16), ..Default::default() } },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk as u16), dwFlags: KEYEVENTF_KEYUP, ..Default::default() } },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_CONTROL, dwFlags: KEYEVENTF_KEYUP, ..Default::default() } },
        },
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn format_menubar_datetime(lt: windows::Win32::Foundation::SYSTEMTIME, lang: Language) -> String {
    let days_es = ["Dom", "Lun", "Mar", "Mié", "Jue", "Vie", "Sáb"];
    let days_en = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let months_es = ["Ene", "Feb", "Mar", "Abr", "May", "Jun", "Jul", "Ago", "Sep", "Oct", "Nov", "Dic"];
    let months_en = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let di = (lt.wDayOfWeek as usize) % 7;
    let mi = (lt.wMonth.saturating_sub(1) as usize) % 12;
    match lang {
        Language::Es => format!("{} {} {}  {:02}:{:02}", days_es[di], lt.wDay, months_es[mi], lt.wHour, lt.wMinute),
        Language::En => format!("{} {} {}  {:02}:{:02}", days_en[di], months_en[mi], lt.wDay, lt.wHour, lt.wMinute),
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
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        msg if msg == APPBAR_CALLBACK_MSG => LRESULT(0),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL | WM_RBUTTONUP => {
            crate::dispatch_menu_bar_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl Drop for MenuBarWindow {
    fn drop(&mut self) {
        self.unregister_appbar();
        while self.bars.len() > 1 {
            if let Some(sec) = self.bars.pop() {
                unsafe {
                    let _ = DestroyWindow(sec.hwnd);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tahoe_menu_bar_height_and_datetime_format_cleanly() {
        const { assert!(BAR_H_DIP >= 28.0 && BAR_H_DIP <= 34.0); }
        let st = windows::Win32::Foundation::SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDayOfWeek: 1,
            wDay: 14,
            wHour: 10,
            wMinute: 8,
            ..Default::default()
        };
        assert_eq!(format_menubar_datetime(st, Language::En), "Mon Dec 14  10:08");
        assert_eq!(format_menubar_datetime(st, Language::Es), "Lun 14 Dic  10:08");
    }

    #[test]
    fn menu_bar_wheel_volume_steps_and_clamps_smoothly() {
        assert!((menu_bar_wheel_volume(0.50, 120) - 0.55).abs() < 1e-6);
        assert!((menu_bar_wheel_volume(0.50, -120) - 0.45).abs() < 1e-6);
        assert!((menu_bar_wheel_volume(0.98, 120) - 1.0).abs() < 1e-6);
        assert!((menu_bar_wheel_volume(0.02, -120) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn menu_bar_live_telemetry_and_media_chip_format_cleanly() {
        assert_eq!(format_menubar_telemetry(14.6, 52, Some(61)), "CPU 15% · GPU 61°");
        assert_eq!(format_menubar_telemetry(9.2, 44, None), "CPU 9% · RAM 44%");
        assert_eq!(truncate_media_chip("Short Track", 22), "Short Track");
        assert_eq!(
            truncate_media_chip("A Very Long Song Title Playing Right Now", 16),
            "A Very Long Son…"
        );
    }
}
