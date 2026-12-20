use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, GetCursorPos,
    LoadCursorW, RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow, TrackPopupMenu,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_TOPALIGN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::gfx::{
    bitmap_and_accent_from_bytes, draw_fallback_app_icon, draw_fast_bitmap, draw_liquid_glass_rim,
    draw_polygon_filled, draw_progress_ring, draw_soft_glow_ellipse, draw_soft_shadow,
    draw_sparkline, draw_squircle_bitmap, draw_text_center, draw_text_left, draw_text_right,
    extract_app_icon_bitmap, linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::media_audio::{
    format_net_speed, short_audio_device_label, AudioCommand, LiveSystemState, MediaAudioService,
};
use crate::shared::{AppAction, SharedNetState, SharedTimer};
use crate::shell::{get_dpi_scale, get_primary_monitor_rect, launch_path, set_click_through};
use crate::siri::{SiriPhase, SiriUiState};

const ISLAND_CLASS: &str = "AetherDynamicIslandWnd";
const CANVAS_W_DIP: f32 = 448.0;
const CANVAS_H_DIP: f32 = 342.0;
const TOP_SHADOW_PAD: f32 = 8.0;
const MIXER_MAX_VISIBLE: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MixerSubView {
    Apps,
    Outputs,
    Inputs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VolTarget {
    Master,
    Mic,
    App(u32, Vec<u32>),
}

impl VolTarget {
    fn key_id(&self) -> u64 {
        match self {
            VolTarget::Master => 0,
            VolTarget::Mic => 1,
            VolTarget::App(pid, _) => 100 + (*pid as u64),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandTab {
    Media,
    Mixer,
    Timer,
    Weather,
    System,
}

impl IslandTab {
    fn index(self) -> usize {
        match self {
            IslandTab::Media => 0,
            IslandTab::Mixer => 1,
            IslandTab::Timer => 2,
            IslandTab::Weather => 3,
            IslandTab::System => 4,
        }
    }
}

#[derive(Debug, Clone)]
enum HitAction {
    Tab(IslandTab),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeek(D2D_RECT_F, f64),
    MediaNextSession,
    AppMute(Vec<u32>),
    AppSlider(u32, Vec<u32>, D2D_RECT_F),
    MasterMute,
    MasterSlider(D2D_RECT_F),
    MicMute,
    MicSlider(D2D_RECT_F),
    MixerView(MixerSubView),
    MixerScroll(i32),
    SelectAudioDevice(String, String, bool),
    TimerPreset(u64),
    TimerDelta(i64),
    TimerPlayPause,
    TimerReset,
    RefreshWeather,
    OpenSoundSettings,
    ToggleKeepAwake,
    ToggleTaskbar,
    ToggleWidgets,
    OpenSettings,
    OpenSpotlight,
    Screenshot,
    LockPc,
    SiriListen,
    SiriCancel,
}

struct HitRegion {
    rect: D2D_RECT_F,
    action: HitAction,
}

pub struct IslandWindow {
    pub hwnd: HWND,
    surface: DCompSurface,
    dpi_scale: f32,
    win_x: i32,
    win_y: i32,

    pub expanded: bool,
    pub active_tab: IslandTab,
    pub keep_awake: bool,
    hovered: bool,
    mouse_local: Option<(f32, f32)>,
    hover_since: Option<Instant>,
    outside_since: Option<Instant>,
    vol_hud_until: Option<Instant>,
    toast: Option<(String, [u8; 3], Instant)>,

    // Spring-animated geometry
    cur_w: f32,
    cur_h: f32,
    vel_w: f32,
    vel_h: f32,
    tab_pill_idx: f32,
    tab_fade: f32,
    pill_rect: D2D_RECT_F,
    eq_phase: f32,
    eq_smooth_peak: f32,
    siri_phase: f32,
    siri_active: bool,

    // Interactive state
    mixer_view: MixerSubView,
    mixer_scroll: usize,
    hit_regions: Vec<HitRegion>,
    dragging_slider: Option<(VolTarget, D2D_RECT_F)>,
    dragging_seek: Option<(D2D_RECT_F, f64)>,
    optimistic_vol: Option<(u64, f32, Instant)>,
    optimistic_seek: Option<(f64, Instant)>,
    last_observed_master_vol: Option<(f32, bool)>,
    prev_global_lbutton: bool,

    // Cached bitmaps & telemetry history
    album_art_version: u64,
    album_art_bmp: Option<ID2D1Bitmap>,
    album_accent: [u8; 3],
    app_icon_cache: HashMap<String, ID2D1Bitmap>,
    cpu_hist: Vec<f32>,
    ram_hist: Vec<f32>,
    last_hist_sample: Instant,

    last_frame: Instant,
    last_eq_draw: Instant,
    last_expanded_refresh: Instant,
    last_timer_sec: u64,
    last_clock_minute: u16,
    dirty: bool,
    animating: bool,
    visible: bool,
    hidden_for_fs: bool,
}

impl IslandWindow {
    pub fn new(gfx: &GfxContext, cfg: &AppConfig) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(ISLAND_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(island_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left,
                mon.top,
                448,
                342,
                None,
                None,
                hinst,
                None,
            )?;

            let dpi = get_dpi_scale(hwnd);
            let w_px = (CANVAS_W_DIP * dpi).round() as i32;
            let h_px = (CANVAS_H_DIP * dpi).round() as i32;
            let x = mon.left + ((mon.right - mon.left) - w_px) / 2;
            let y = mon.top + ((cfg.island_top_margin.max(0) as f32 - TOP_SHADOW_PAD).max(0.0) * dpi).round() as i32;

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                w_px,
                h_px,
                SWP_NOACTIVATE | if cfg.show_island { SWP_SHOWWINDOW } else { Default::default() },
            );

            let surface = DCompSurface::new(gfx, hwnd, w_px as u32, h_px as u32, dpi)?;
            if cfg.show_island {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }

            Ok(Self {
                hwnd,
                surface,
                dpi_scale: dpi,
                win_x: x,
                win_y: y,
                expanded: false,
                active_tab: IslandTab::Media,
                keep_awake: false,
                hovered: false,
                mouse_local: None,
                hover_since: None,
                outside_since: None,
                vol_hud_until: None,
                toast: None,
                cur_w: 152.0,
                cur_h: 34.0,
                vel_w: 0.0,
                vel_h: 0.0,
                tab_pill_idx: 0.0,
                tab_fade: 1.0,
                pill_rect: D2D_RECT_F::default(),
                eq_phase: 0.0,
                eq_smooth_peak: 0.0,
                siri_phase: 0.0,
                siri_active: false,
                mixer_view: MixerSubView::Apps,
                mixer_scroll: 0,
                hit_regions: Vec::new(),
                dragging_slider: None,
                dragging_seek: None,
                optimistic_vol: None,
                optimistic_seek: None,
                last_observed_master_vol: None,
                prev_global_lbutton: false,
                album_art_version: 0,
                album_art_bmp: None,
                album_accent: [255, 162, 60],
                app_icon_cache: HashMap::new(),
                cpu_hist: vec![12.0; 12],
                ram_hist: vec![45.0; 12],
                last_hist_sample: Instant::now(),
                last_frame: Instant::now(),
                last_eq_draw: Instant::now(),
                last_expanded_refresh: Instant::now(),
                last_timer_sec: u64::MAX,
                last_clock_minute: 99,
                dirty: true,
                animating: false,
                visible: cfg.show_island,
                hidden_for_fs: false,
            })
        }
    }

    pub fn set_visible(&mut self, show: bool) {
        self.visible = show;
        unsafe {
            let _ = ShowWindow(
                self.hwnd,
                if show && !self.hidden_for_fs {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
        }
        if show {
            self.dirty = true;
        }
    }

    pub fn reposition(&mut self, cfg: &AppConfig) {
        let mon = get_primary_monitor_rect();
        let w_px = (CANVAS_W_DIP * self.dpi_scale).round() as i32;
        let h_px = (CANVAS_H_DIP * self.dpi_scale).round() as i32;
        let x = mon.left + ((mon.right - mon.left) - w_px) / 2;
        let y = mon.top
            + ((cfg.island_top_margin.max(0) as f32 - TOP_SHADOW_PAD).max(0.0) * self.dpi_scale)
                .round() as i32;
        self.win_x = x;
        self.win_y = y;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                w_px,
                h_px,
                SWP_NOACTIVATE | if self.visible && !self.hidden_for_fs { SWP_SHOWWINDOW } else { Default::default() },
            );
        }
        self.dirty = true;
    }

    pub fn toggle_expanded(&mut self) {
        self.expanded = !self.expanded;
        self.outside_since = None;
        if !self.expanded {
            self.mixer_view = MixerSubView::Apps;
            self.mixer_scroll = 0;
        }
        self.dirty = true;
        self.animating = true;
    }

    pub fn is_animating(&self) -> bool {
        self.animating
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn show_toast(&mut self, msg: String, rgb: [u8; 3]) {
        self.toast = Some((msg, rgb, Instant::now() + Duration::from_millis(2300)));
        self.dirty = true;
        self.animating = true;
    }

    pub fn update_physics(
        &mut self,
        cfg: &AppConfig,
        live: &LiveSystemState,
        timer: &SharedTimer,
        media_svc: &MediaAudioService,
        siri: &SiriUiState,
        is_true_fullscreen: bool,
    ) {
        if !self.visible {
            self.animating = false;
            media_svc.set_high_rate(false);
            return;
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().clamp(0.001, 0.033);
        self.last_frame = now;

        // Strictly SW_HIDE during true fullscreen games (Rocket League, VALORANT, etc.) — no mouse-hover popup flicker!
        // User can still explicitly invoke with Ctrl+Alt+I if desired.
        let want_fs_hide = is_true_fullscreen && !self.expanded;
        if want_fs_hide != self.hidden_for_fs {
            self.hidden_for_fs = want_fs_hide;
            unsafe {
                let _ = ShowWindow(
                    self.hwnd,
                    if self.hidden_for_fs { SW_HIDE } else { SW_SHOWNOACTIVATE },
                );
            }
            if !self.hidden_for_fs {
                self.dirty = true;
            }
        }
        if self.hidden_for_fs {
            self.animating = false;
            self.vol_hud_until = None;
            self.hovered = false;
            self.mouse_local = None;
            return;
        }

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }

        let lt = unsafe { GetLocalTime() };
        if lt.wMinute != self.last_clock_minute {
            self.last_clock_minute = lt.wMinute;
            self.dirty = true;
        }

        let lx = (pt.x - self.win_x) as f32 / self.dpi_scale;
        let ly = (pt.y - self.win_y) as f32 / self.dpi_scale;

        let in_pill = lx >= self.pill_rect.left - 6.0
            && lx <= self.pill_rect.right + 6.0
            && ly >= self.pill_rect.top - 6.0
            && ly <= self.pill_rect.bottom + 6.0;

        set_click_through(
            self.hwnd,
            !in_pill && self.dragging_slider.is_none() && self.dragging_seek.is_none(),
        );

        let next_ml = if in_pill || self.dragging_slider.is_some() || self.dragging_seek.is_some() {
            Some((lx, ly))
        } else {
            None
        };

        // Detect external system/keyboard volume key changes and auto-pop the native Volume HUD!
        let cur_mv = (live.master_volume, live.master_muted);
        if let Some((prev_v, prev_m)) = self.last_observed_master_vol {
            if ((cur_mv.0 - prev_v).abs() > 0.008 || cur_mv.1 != prev_m) && !self.expanded {
                self.vol_hud_until = Some(now + Duration::from_millis(1650));
                self.dirty = true;
            }
        }
        self.last_observed_master_vol = Some(cur_mv);

        // Lightweight ring history for System tab live sparklines (~220 bytes)
        if now.duration_since(self.last_hist_sample) >= Duration::from_millis(900) {
            self.last_hist_sample = now;
            self.cpu_hist.push(live.telemetry.sys_cpu_pct.clamp(1.0, 100.0));
            if self.cpu_hist.len() > 28 {
                self.cpu_hist.remove(0);
            }
            self.ram_hist.push((live.telemetry.sys_ram_pct as f32).clamp(1.0, 100.0));
            if self.ram_hist.len() > 28 {
                self.ram_hist.remove(0);
            }
        }
        if next_ml != self.mouse_local && self.expanded {
            self.dirty = true;
        }
        self.mouse_local = next_ml;

        if in_pill != self.hovered {
            self.hovered = in_pill;
            self.dirty = true;
            if in_pill {
                self.hover_since = Some(now);
                self.outside_since = None;
            } else {
                self.hover_since = None;
                self.outside_since = Some(now);
            }
        }

        if cfg.island_expand_on_hover {
            if self.hovered && !self.expanded {
                if let Some(t) = self.hover_since {
                    if now.duration_since(t) >= Duration::from_millis(220) {
                        self.expanded = true;
                        self.dirty = true;
                    }
                }
            } else if !self.hovered && self.expanded && self.dragging_slider.is_none() && self.dragging_seek.is_none() {
                if let Some(t) = self.outside_since {
                    if now.duration_since(t) >= Duration::from_millis(380) {
                        self.expanded = false;
                        self.mixer_view = MixerSubView::Apps;
                        self.mixer_scroll = 0;
                        self.dirty = true;
                    }
                }
            }
        }

        let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        if lbtn_down
            && !self.prev_global_lbutton
            && self.expanded
            && !in_pill
            && self.dragging_slider.is_none()
            && self.dragging_seek.is_none()
        {
            self.expanded = false;
            self.mixer_view = MixerSubView::Apps;
            self.mixer_scroll = 0;
            self.dirty = true;
        }
        self.prev_global_lbutton = lbtn_down;

        media_svc.set_high_rate(self.expanded || live.media.is_playing);

        let vol_hud_active = self.vol_hud_until.map(|t| now < t).unwrap_or(false);
        let toast_active = self.toast.as_ref().map(|(_, _, until)| now < *until).unwrap_or(false);
        if !toast_active && self.toast.is_some() {
            self.toast = None;
            self.dirty = true;
        }
        let charging_toast = cfg.island_show_charging_alerts
            && live
                .charging_changed_at
                .map(|t| now.duration_since(t) < Duration::from_secs(4))
                .unwrap_or(false);

        let siri_now = siri.phase != SiriPhase::Idle;
        if siri_now != self.siri_active {
            self.siri_active = siri_now;
            if siri_now {
                self.expanded = false;
            }
            self.dirty = true;
        }
        if siri_now {
            let speed = if siri.phase == SiriPhase::Listening {
                3.0 + siri.audio_level * 7.5
            } else {
                1.9
            };
            self.siri_phase += dt * speed;
            if now.duration_since(self.last_eq_draw) >= Duration::from_millis(16) {
                self.last_eq_draw = now;
                self.dirty = true;
            }
        }

        let (target_w, target_h) = if siri_now {
            (412.0, 124.0)
        } else if self.expanded {
            let h = match self.active_tab {
                IslandTab::Media => 222.0,
                IslandTab::Mixer => match self.mixer_view {
                    MixerSubView::Apps => {
                        let rows = live.audio_sessions.len().clamp(1, MIXER_MAX_VISIBLE) as f32;
                        (166.0 + rows * 30.0).min(324.0)
                    }
                    MixerSubView::Outputs => {
                        let rows = live.output_devices.len().clamp(1, MIXER_MAX_VISIBLE) as f32;
                        (134.0 + rows * 30.0).min(298.0)
                    }
                    MixerSubView::Inputs => {
                        let rows = live.input_devices.len().clamp(1, MIXER_MAX_VISIBLE) as f32;
                        (168.0 + rows * 30.0).min(326.0)
                    }
                },
                IslandTab::Timer => 206.0,
                IslandTab::Weather => 228.0,
                IslandTab::System => 236.0,
            };
            (412.0, h)
        } else if vol_hud_active {
            (236.0, 38.0)
        } else if toast_active {
            (272.0, 38.0)
        } else if charging_toast {
            (236.0, 38.0)
        } else if timer.is_active() && (live.media.is_playing || live.media.has_session) {
            // Iconic iPhone 16 Pro Dual Live Activity compact split (Album Art + Live Timer!)
            if self.hovered { (266.0, 38.0) } else { (252.0, 36.0) }
        } else if timer.is_active() {
            if self.hovered { (206.0, 38.0) } else { (192.0, 36.0) }
        } else if live.media.is_playing || live.media.has_session {
            if self.hovered { (240.0, 38.0) } else { (224.0, 36.0) }
        } else if self.hovered {
            (202.0, 36.0)
        } else {
            (182.0, 34.0)
        };

        // Silky Apple critically-damped spring physics (240 Hz!)
        let stiffness = 300.0f32;
        let damping = 30.0f32;
        let aw = stiffness * (target_w - self.cur_w) - damping * self.vel_w;
        let ah = stiffness * (target_h - self.cur_h) - damping * self.vel_h;
        self.vel_w += aw * dt;
        self.vel_h += ah * dt;
        self.cur_w += self.vel_w * dt;
        self.cur_h += self.vel_h * dt;

        let moving = (target_w - self.cur_w).abs() > 0.25
            || (target_h - self.cur_h).abs() > 0.25
            || self.vel_w.abs() > 0.8
            || self.vel_h.abs() > 0.8;

        if !moving {
            self.cur_w = target_w;
            self.cur_h = target_h;
            self.vel_w = 0.0;
            self.vel_h = 0.0;
        } else {
            self.dirty = true;
        }

        // Smooth equalizer animation capped cleanly at 60 FPS
        if live.media.is_playing {
            self.eq_phase += dt * 7.8;
            let target_peak = live.audio_peak.max(0.30);
            self.eq_smooth_peak += (target_peak - self.eq_smooth_peak) * (1.0 - (-12.0 * dt).exp());
            if now.duration_since(self.last_eq_draw) >= Duration::from_millis(16) {
                self.last_eq_draw = now;
                self.dirty = true;
            }
        } else if self.eq_smooth_peak > 0.01 {
            self.eq_smooth_peak *= 0.84;
            self.dirty = true;
        }

        let cur_sec = timer.remaining_secs.ceil() as u64;
        if cur_sec != self.last_timer_sec {
            self.last_timer_sec = cur_sec;
            self.dirty = true;
        }

        if self.expanded
            && now.duration_since(self.last_expanded_refresh) >= Duration::from_millis(160)
        {
            self.last_expanded_refresh = now;
            self.dirty = true;
        }
        if (charging_toast || vol_hud_active || toast_active)
            && now.duration_since(self.last_expanded_refresh) >= Duration::from_millis(200)
        {
            self.last_expanded_refresh = now;
            self.dirty = true;
        }

        // 240 Hz gliding active-tab indicator pill + smooth content settle glide!
        let target_tab_idx = self.active_tab.index() as f32;
        let mut tab_moving = false;
        if (target_tab_idx - self.tab_pill_idx).abs() > 0.004 {
            self.tab_pill_idx += (target_tab_idx - self.tab_pill_idx) * (1.0 - (-24.0 * dt).exp());
            if (target_tab_idx - self.tab_pill_idx).abs() <= 0.004 {
                self.tab_pill_idx = target_tab_idx;
            } else {
                tab_moving = true;
            }
            self.dirty = true;
        }
        if (1.0 - self.tab_fade).abs() > 0.005 {
            self.tab_fade += (1.0 - self.tab_fade) * (1.0 - (-22.0 * dt).exp());
            if (1.0 - self.tab_fade).abs() <= 0.005 {
                self.tab_fade = 1.0;
            } else {
                tab_moving = true;
            }
            self.dirty = true;
        }

        self.animating = moving || tab_moving || siri_now;
    }

    pub fn render_if_dirty(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        net: &SharedNetState,
        timer: &SharedTimer,
        siri: &SiriUiState,
    ) {
        if !self.visible || self.hidden_for_fs || !self.dirty {
            return;
        }
        self.dirty = false;
        self.hit_regions.clear();

        if live.media.art_version != self.album_art_version {
            self.album_art_version = live.media.art_version;
            if let Some((bmp, accent)) =
                bitmap_and_accent_from_bytes(gfx, &self.surface.d2d, &live.media.art_bytes)
            {
                self.album_art_bmp = Some(bmp);
                self.album_accent = accent;
            } else {
                self.album_art_bmp = None;
                self.album_accent = [255, 162, 60];
            }
        }

        for sess in &live.audio_sessions {
            if !sess.exe_path.is_empty() && !self.app_icon_cache.contains_key(&sess.exe_path) {
                if let Some(bmp) = extract_app_icon_bitmap(
                    gfx,
                    &self.surface.d2d,
                    &sess.exe_path,
                    IconTint::Original,
                    cfg.wallpaper_accent_rgb,
                    cfg.macos_app_icons,
                ) {
                    self.app_icon_cache.insert(sess.exe_path.clone(), bmp);
                }
            }
        }

        let left = (CANVAS_W_DIP - self.cur_w) * 0.5;
        let top = TOP_SHADOW_PAD;
        let rect = D2D_RECT_F {
            left,
            top,
            right: left + self.cur_w,
            bottom: top + self.cur_h,
        };
        self.pill_rect = rect;

        let radius = if self.cur_h <= 48.0 {
            self.cur_h * 0.5
        } else {
            (self.cur_h * 0.24).clamp(24.0, 28.0)
        };

        self.surface.begin_draw();
        let d2d = self.surface.d2d.clone();

        // Deep OLED pitch-black Apple Dynamic Island pill + soft ambient shadow + hairline specular rim
        draw_soft_shadow(&d2d, rect, radius, 11.0, 5.0, 0.58);

        let rr = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.left, y: rect.bottom },
            rgba(10, 10, 14, 0.99),
            rgba(3, 3, 5, 0.99),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        // Apple Music dynamic album-art ambient glow inside expanded Media panel!
        if self.expanded && self.active_tab == IslandTab::Media && live.media.has_session && self.cur_h > 130.0 {
            let [ar, ag, ab] = self.album_accent;
            let glow_rect = D2D_RECT_F {
                left: rect.left + 1.0,
                top: rect.top + 1.0,
                right: rect.right - 1.0,
                bottom: rect.top + (rect.bottom - rect.top) * 0.65,
            };
            if let Some(gl) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: glow_rect.left, y: glow_rect.top },
                D2D_POINT_2F { x: glow_rect.left, y: glow_rect.bottom },
                rgba(ar, ag, ab, 0.24),
                rgba(ar, ag, ab, 0.0),
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: glow_rect, radiusX: radius - 1.0, radiusY: radius - 1.0 },
                        &gl,
                    );
                }
            }
        }
        // Subtle curved top optical crystal sheen along OLED pill dome
        let dome_r = D2D_RECT_F {
            left: rect.left + 1.5,
            top: rect.top + 1.0,
            right: rect.right - 1.5,
            bottom: rect.top + (rect.bottom - rect.top).min(38.0) * 0.55,
        };
        if let Some(sh) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: dome_r.left, y: dome_r.top },
            D2D_POINT_2F { x: dome_r.left, y: dome_r.bottom },
            rgba(255, 255, 255, if self.expanded { 0.08 } else { 0.11 }),
            rgba(255, 255, 255, 0.0),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: dome_r, radiusX: (radius - 1.0).max(4.0), radiusY: (radius - 1.0).max(4.0) },
                    &sh,
                );
            }
        }
        let (rt, rm, rb) = if self.hovered || self.expanded || self.siri_active {
            (0.36, 0.16, 0.22)
        } else {
            (0.24, 0.10, 0.15)
        };
        draw_liquid_glass_rim(&d2d, rect, radius, rt, rm, rb, 1.05);

        // Iridescent Apple Intelligence rotating border aura when Siri is active!
        if siri.phase != SiriPhase::Idle {
            let p = self.siri_phase;
            let c1 = rgba(
                (82.0 + 96.0 * (p * 0.9).sin().abs()) as u8,
                (176.0 + 68.0 * (p * 0.7 + 1.1).cos().abs()) as u8,
                255,
                0.86,
            );
            let c2 = rgba(
                (212.0 + 40.0 * (p * 0.8 + 2.0).sin().abs()) as u8,
                (76.0 + 70.0 * (p * 1.1).cos().abs()) as u8,
                (232.0 + 22.0 * (p * 0.6).sin().abs()) as u8,
                0.86,
            );
            if let Some(irid) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: rect.left, y: rect.top },
                D2D_POINT_2F { x: rect.right, y: rect.bottom },
                c1,
                c2,
            ) {
                unsafe {
                    d2d.DrawRoundedRectangle(&rr, &irid, 1.7, None);
                }
            }
        }

        let now = Instant::now();
        let vol_hud = self.vol_hud_until.map(|t| now < t).unwrap_or(false);
        let toast_snap = self.toast.as_ref().filter(|(_, _, u)| now < *u).cloned();
        let charging_toast = cfg.island_show_charging_alerts
            && live
                .charging_changed_at
                .map(|t| now.duration_since(t) < Duration::from_secs(4))
                .unwrap_or(false);

        if siri.phase != SiriPhase::Idle && self.cur_h > 84.0 {
            self.render_siri_panel(gfx, &d2d, cfg, siri, rect);
        } else if self.expanded && self.cur_h > 142.0 {
            self.render_expanded(gfx, &d2d, cfg, live, net, timer, rect);
        } else if !self.expanded && siri.phase == SiriPhase::Idle {
            if vol_hud {
                self.render_compact_volume_hud(gfx, &d2d, live, rect);
            } else if let Some((msg, rgb, _)) = toast_snap {
                self.render_compact_toast(gfx, &d2d, &msg, rgb, rect);
            } else if charging_toast {
                self.render_compact_charging(gfx, &d2d, cfg, live, rect);
            } else if timer.is_active() && (live.media.is_playing || live.media.has_session) {
                self.render_compact_dual_activity(gfx, &d2d, live, timer, rect);
            } else if timer.is_active() {
                self.render_compact_timer(gfx, &d2d, timer, rect);
            } else if live.media.is_playing || live.media.has_session {
                self.render_compact_media(gfx, &d2d, live, rect);
            } else {
                self.render_compact_idle(gfx, &d2d, cfg, live, net, rect);
            }
        }

        self.surface.end_draw_and_present(gfx);
    }

    fn is_rect_hovered(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    fn render_compact_idle(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        net: &SharedNetState,
        rect: D2D_RECT_F,
    ) {
        let lt = unsafe { GetLocalTime() };
        let time_str = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
        let cy = (rect.top + rect.bottom) * 0.5;

        // Subtle glowing status dot (red on low battery, warm amber on Keep-Awake/Mic, emerald normally)
        let low_bat = live.telemetry.has_battery && !live.telemetry.is_charging && live.telemetry.battery_pct <= 15;
        let (gr, gg, gb) = if low_bat {
            (255, 69, 58)
        } else if self.keep_awake || live.mic_active {
            (255, 159, 10)
        } else {
            (52, 211, 126)
        };
        if let Some(glow) = solid_brush(d2d, rgba(gr, gg, gb, 0.28)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 16.0, y: cy }, radiusX: 5.5, radiusY: 5.5 },
                    &glow,
                );
            }
        }
        if let Some(dot) = solid_brush(d2d, rgba(gr, gg, gb, 0.98)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 16.0, y: cy }, radiusX: 2.8, radiusY: 2.8 },
                    &dot,
                );
            }
        }

        // Crisp time + live ambient weather glyph & temperature in compact pill!
        let disp_t = cfg.display_temp(net.weather.temp_c);
        let sky_sym = if net.weather.wmo_code >= 95 {
            "⚡"
        } else if net.weather.wmo_code >= 51 {
            "🌧"
        } else if net.weather.wmo_code >= 3 {
            "☁"
        } else if net.weather.is_day {
            "☀"
        } else {
            "☾"
        };
        let info = if live.telemetry.has_battery {
            format!("{} · {} {:.0}°", time_str, sky_sym, disp_t)
        } else {
            format!("{}  ·  {} {:.0}°", time_str, sky_sym, disp_t)
        };
        draw_text_center(
            gfx,
            d2d,
            &info,
            D2D_RECT_F {
                left: rect.left + 26.0,
                top: rect.top,
                right: rect.right - if live.telemetry.has_battery { 44.0 } else { 14.0 },
                bottom: rect.bottom,
            },
            12.8,
            weight_semibold(),
            rgba(255, 255, 255, 0.94),
        );

        if live.telemetry.has_battery {
            let col = if live.telemetry.is_charging {
                rgba(72, 226, 132, 0.96)
            } else {
                rgba(255, 255, 255, 0.64)
            };
            draw_text_right(
                gfx,
                d2d,
                &format!("{}%", live.telemetry.battery_pct),
                D2D_RECT_F { left: rect.right - 52.0, top: rect.top, right: rect.right - 13.0, bottom: rect.bottom },
                11.2,
                weight_medium(),
                col,
            );
        }
    }

    fn render_compact_volume_hud(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let cy = (rect.top + rect.bottom) * 0.5;
        let vol = self
            .optimistic_vol
            .filter(|(k, _, t)| *k == 0 && t.elapsed() < Duration::from_secs(2))
            .map(|(_, v, _)| v)
            .unwrap_or(live.master_volume);

        draw_vector_speaker(d2d, rect.left + 18.0, cy, live.master_muted || vol <= 0.005);
        let bar = D2D_RECT_F {
            left: rect.left + 36.0,
            top: cy - 3.5,
            right: rect.right - 46.0,
            bottom: cy + 3.5,
        };
        draw_volume_bar(d2d, bar, vol, live.master_muted, rgba(255, 255, 255, 0.96), false);
        let pct_lbl = if live.master_muted {
            "MUTE".to_string()
        } else {
            format!("{}%", (vol * 100.0).round() as u32)
        };
        draw_text_right(
            gfx,
            d2d,
            &pct_lbl,
            D2D_RECT_F { left: rect.right - 48.0, top: rect.top, right: rect.right - 12.0, bottom: rect.bottom },
            11.2,
            weight_semibold(),
            if live.master_muted { rgba(255, 86, 86, 0.96) } else { rgba(255, 255, 255, 0.88) },
        );
    }

    /// iPhone 16 Pro Dual Live Activity: Album art + equalizer on left, glowing countdown ring + MM:SS on right!
    fn render_compact_dual_activity(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        timer: &SharedTimer,
        rect: D2D_RECT_F,
    ) {
        let h = rect.bottom - rect.top;
        let cy = (rect.top + rect.bottom) * 0.5;
        let art_sz = (h - 10.0).max(20.0);
        let art_r = D2D_RECT_F {
            left: rect.left + 8.0,
            top: cy - art_sz * 0.5,
            right: rect.left + 8.0 + art_sz,
            bottom: cy + art_sz * 0.5,
        };
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_r, 6.0, 1.0);
        } else {
            draw_text_center(gfx, d2d, "♪", art_r, 13.0, weight_bold(), rgba(255, 162, 60, 0.96));
        }
        // Subtle 4-bar equalizer next to cover
        let [ar, ag, ab] = self.album_accent;
        let eq_c = rgba(
            ((ar as f32 * 0.55 + 255.0 * 0.45).min(255.0)) as u8,
            ((ag as f32 * 0.55 + 162.0 * 0.45).min(255.0)) as u8,
            ((ab as f32 * 0.55 + 60.0 * 0.45).min(255.0)) as u8,
            0.96,
        );
        if let Some(bb) = solid_brush(d2d, eq_c) {
            for (i, &f) in [1.0f32, 1.6, 1.25, 1.85].iter().enumerate() {
                let bx = art_r.right + 8.0 + i as f32 * 4.8;
                let bh = if live.media.is_playing {
                    (3.5 + ((self.eq_phase * f + i as f32).sin() * 0.5 + 0.5) * self.eq_smooth_peak * 12.0).clamp(3.5, 15.0)
                } else {
                    3.5
                };
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bx, top: cy - bh * 0.5, right: bx + 2.4, bottom: cy + bh * 0.5 }, radiusX: 1.2, radiusY: 1.2 },
                        &bb,
                    );
                }
            }
        }
        // Subtle vertical center divider
        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
            let mx = (rect.left + rect.right) * 0.5 - 6.0;
            unsafe { d2d.DrawLine(D2D_POINT_2F { x: mx, y: rect.top + 8.0 }, D2D_POINT_2F { x: mx, y: rect.bottom - 8.0 }, &dv, 0.9, None); }
        }
        let orange = rgba(255, 168, 52, 1.0);
        draw_progress_ring(gfx, d2d, rect.right - 76.0, cy, 7.5, 2.2, timer.progress(), rgba(255, 168, 52, 0.24), orange);
        draw_text_right(gfx, d2d, &timer.formatted_mm_ss(), D2D_RECT_F { left: rect.right - 66.0, top: rect.top, right: rect.right - 13.0, bottom: rect.bottom }, 13.2, weight_bold(), orange);
    }

    fn render_compact_timer(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        timer: &SharedTimer,
        rect: D2D_RECT_F,
    ) {
        let cy = (rect.top + rect.bottom) * 0.5;
        let orange = rgba(255, 168, 52, 1.0);
        let track = rgba(255, 168, 52, 0.24);
        draw_progress_ring(
            gfx,
            d2d,
            rect.left + 20.0,
            cy,
            8.5,
            2.3,
            timer.progress(),
            track,
            orange,
        );
        draw_text_right(
            gfx,
            d2d,
            &timer.formatted_mm_ss(),
            D2D_RECT_F { left: rect.left + 40.0, top: rect.top, right: rect.right - 16.0, bottom: rect.bottom },
            14.5,
            weight_semibold(),
            orange,
        );
    }

    fn render_compact_media(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let h = rect.bottom - rect.top;
        let art_sz = (h - 10.0).max(20.0);
        let art_rect = D2D_RECT_F {
            left: rect.left + 8.0,
            top: rect.top + (h - art_sz) * 0.5,
            right: rect.left + 8.0 + art_sz,
            bottom: rect.top + (h + art_sz) * 0.5,
        };
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_rect, 6.0, 1.0);
        } else {
            let rr = D2D1_ROUNDED_RECT { rect: art_rect, radiusX: 6.0, radiusY: 6.0 };
            if let Some(bg) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: art_rect.left, y: art_rect.top },
                D2D_POINT_2F { x: art_rect.right, y: art_rect.bottom },
                rgba(255, 118, 72, 1.0),
                rgba(164, 52, 220, 1.0),
            ) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            draw_text_center(gfx, d2d, "♪", art_rect, 13.0, weight_bold(), rgba(255, 255, 255, 0.96));
        }

        let label = if !live.media.title.is_empty() {
            live.media.title.as_str()
        } else {
            "Audio"
        };
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: art_rect.right + 8.0, top: rect.top, right: rect.right - 44.0, bottom: rect.bottom },
            11.5,
            weight_medium(),
            rgba(255, 255, 255, 0.88),
        );

        // 5-bar album-accented warm audio equalizer
        let eq_right = rect.right - 13.0;
        let cy = (rect.top + rect.bottom) * 0.5;
        let bar_w = 2.6;
        let bar_gap = 2.4;
        let freqs = [1.0f32, 1.60, 1.25, 1.90, 1.15];
        let [ar, ag, ab] = self.album_accent;
        let col = if live.media.is_playing {
            // Blend 55% album accent + 45% warm orange so bars always glow vividly on OLED black
            rgba(
                ((ar as f32 * 0.55 + 255.0 * 0.45).min(255.0)) as u8,
                ((ag as f32 * 0.55 + 162.0 * 0.45).min(255.0)) as u8,
                ((ab as f32 * 0.55 + 60.0 * 0.45).min(255.0)) as u8,
                0.98,
            )
        } else {
            rgba(165, 170, 184, 0.55)
        };
        if let Some(bar_brush) = solid_brush(d2d, col) {
            for (i, &f) in freqs.iter().enumerate() {
                let bx = eq_right - (4 - i) as f32 * (bar_w + bar_gap) - bar_w;
                let wave = if live.media.is_playing {
                    let s = ((self.eq_phase * f + i as f32 * 1.15).sin() * 0.5 + 0.5)
                        * self.eq_smooth_peak;
                    (3.5 + s * 14.0).clamp(3.5, 17.5)
                } else {
                    4.0
                };
                let brr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bx,
                        top: cy - wave * 0.5,
                        right: bx + bar_w,
                        bottom: cy + wave * 0.5,
                    },
                    radiusX: 1.3,
                    radiusY: 1.3,
                };
                unsafe { d2d.FillRoundedRectangle(&brr, &bar_brush); }
            }
        }

        // Ultra-sleek album-accented micro-progress hairline along the bottom rim of the compact pill!
        if live.media.duration_secs > 1.0 {
            let eff_pos = self.effective_media_position(live);
            let frac = (eff_pos / live.media.duration_secs).clamp(0.0, 1.0) as f32;
            let bar_l = rect.left + 20.0;
            let bar_r = rect.right - 20.0;
            let bar_w = (bar_r - bar_l).max(1.0);
            if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                let tr_r = D2D_RECT_F { left: bar_l, top: rect.bottom - 3.2, right: bar_r, bottom: rect.bottom - 1.4 };
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tr_r, radiusX: 0.9, radiusY: 0.9 }, &tb); }
            }
            if frac > 0.01 {
                if let Some(fb) = solid_brush(d2d, col) {
                    let fl_r = D2D_RECT_F {
                        left: bar_l,
                        top: rect.bottom - 3.2,
                        right: bar_l + (bar_w * frac).max(3.0),
                        bottom: rect.bottom - 1.4,
                    };
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fl_r, radiusX: 0.9, radiusY: 0.9 }, &fb); }
                }
            }
        }
    }

    fn effective_media_position(&self, live: &LiveSystemState) -> f64 {
        if let Some((pos, at)) = self.optimistic_seek {
            if at.elapsed() < Duration::from_millis(1200) {
                return pos.clamp(0.0, live.media.duration_secs.max(1.0));
            }
        }
        let mut pos = live.media.position_secs;
        if live.media.is_playing {
            if let Some(at) = live.media.position_updated_at {
                pos += at.elapsed().as_secs_f64();
            }
        }
        if live.media.duration_secs > 0.5 {
            pos.clamp(0.0, live.media.duration_secs)
        } else {
            pos.max(0.0)
        }
    }

    fn render_compact_toast(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        msg: &str,
        rgb: [u8; 3],
        rect: D2D_RECT_F,
    ) {
        let cy = (rect.top + rect.bottom) * 0.5;
        let [r, g, b] = rgb;
        draw_soft_glow_ellipse(d2d, rect.left + 18.0, cy, 10.0, 10.0, r, g, b, 0.45);
        if let Some(dot) = solid_brush(d2d, rgba(r, g, b, 1.0)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 18.0, y: cy }, radiusX: 4.0, radiusY: 4.0 },
                    &dot,
                );
            }
        }
        draw_text_left(
            gfx,
            d2d,
            msg,
            D2D_RECT_F { left: rect.left + 32.0, top: rect.top, right: rect.right - 14.0, bottom: rect.bottom },
            12.2,
            weight_semibold(),
            rgba(255, 255, 255, 0.96),
        );
    }

    fn render_compact_charging(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let charging = live.telemetry.is_charging;
        let accent = if charging { rgba(48, 209, 88, 1.0) } else { rgba(255, 184, 68, 1.0) };
        let label = if charging {
            tr(cfg.language, "Cargando", "Charging")
        } else {
            tr(cfg.language, "Con batería", "On Battery")
        };
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: rect.left + 16.0, top: rect.top, right: rect.right - 72.0, bottom: rect.bottom },
            12.5,
            weight_semibold(),
            rgba(255, 255, 255, 0.94),
        );
        draw_text_right(
            gfx,
            d2d,
            &format!("{}%", live.telemetry.battery_pct),
            D2D_RECT_F { left: rect.right - 74.0, top: rect.top, right: rect.right - 16.0, bottom: rect.bottom },
            13.0,
            weight_bold(),
            accent,
        );
    }

    fn render_expanded(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        net: &SharedNetState,
        timer: &SharedTimer,
        rect: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let pad = 16.0;

        let tabs = [
            (IslandTab::Media, tr(lang, "Música", "Media")),
            (IslandTab::Mixer, tr(lang, "Mixer", "Mixer")),
            (IslandTab::Timer, tr(lang, "Timer", "Timer")),
            (IslandTab::Weather, tr(lang, "Clima", "Weather")),
            (IslandTab::System, tr(lang, "Control", "Control")),
        ];
        let bar_rect = D2D_RECT_F {
            left: rect.left + pad,
            top: rect.top + 13.0,
            right: rect.right - pad,
            bottom: rect.top + 41.0,
        };
        if let Some(tbg) = solid_brush(d2d, rgba(255, 255, 255, 0.07)) {
            let rr = D2D1_ROUNDED_RECT { rect: bar_rect, radiusX: 12.0, radiusY: 12.0 };
            unsafe { d2d.FillRoundedRectangle(&rr, &tbg); }
        }
        let tab_w = (bar_rect.right - bar_rect.left) / (tabs.len() as f32);
        // 240 FPS Gliding Liquid-Glass Active Tab Capsule!
        let pill_l = bar_rect.left + self.tab_pill_idx * tab_w + 2.5;
        let active_pill = D2D_RECT_F {
            left: pill_l,
            top: bar_rect.top + 2.5,
            right: pill_l + tab_w - 5.0,
            bottom: bar_rect.bottom - 2.5,
        };
        if let Some(ab) = solid_brush(d2d, rgba(255, 255, 255, 0.18)) {
            let rr = D2D1_ROUNDED_RECT { rect: active_pill, radiusX: 9.5, radiusY: 9.5 };
            unsafe { d2d.FillRoundedRectangle(&rr, &ab); }
        }
        if let Some(abd) = solid_brush(d2d, rgba(255, 255, 255, 0.22)) {
            let rr = D2D1_ROUNDED_RECT { rect: active_pill, radiusX: 9.5, radiusY: 9.5 };
            unsafe { d2d.DrawRoundedRectangle(&rr, &abd, 0.75, None); }
        }
        for (i, &(tab, label)) in tabs.iter().enumerate() {
            let tr_rect = D2D_RECT_F {
                left: bar_rect.left + i as f32 * tab_w + 2.5,
                top: bar_rect.top + 2.5,
                right: bar_rect.left + (i + 1) as f32 * tab_w - 2.5,
                bottom: bar_rect.bottom - 2.5,
            };
            let active = self.active_tab == tab;
            let hov = self.is_rect_hovered(tr_rect);
            if !active && hov {
                if let Some(ab) = solid_brush(d2d, rgba(255, 255, 255, 0.08)) {
                    let rr = D2D1_ROUNDED_RECT { rect: tr_rect, radiusX: 9.5, radiusY: 9.5 };
                    unsafe { d2d.FillRoundedRectangle(&rr, &ab); }
                }
            }
            draw_text_center(
                gfx,
                d2d,
                label,
                tr_rect,
                11.3,
                if active { weight_semibold() } else { weight_medium() },
                if active { rgba(255, 255, 255, 0.99) } else { rgba(255, 255, 255, 0.58) },
            );
            self.hit_regions.push(HitRegion { rect: tr_rect, action: HitAction::Tab(tab) });
        }

        let slide_y = (1.0 - self.tab_fade).clamp(0.0, 1.0) * 6.5;
        let body = D2D_RECT_F {
            left: rect.left + pad,
            top: bar_rect.bottom + 14.0 + slide_y,
            right: rect.right - pad,
            bottom: rect.bottom - 14.0 + slide_y * 0.35,
        };

        match self.active_tab {
            IslandTab::Media => self.render_tab_media(gfx, d2d, cfg, live, body),
            IslandTab::Mixer => self.render_tab_mixer(gfx, d2d, cfg, live, body),
            IslandTab::Timer => self.render_tab_timer(gfx, d2d, cfg, timer, body),
            IslandTab::Weather => self.render_tab_weather(gfx, d2d, cfg, net, body),
            IslandTab::System => self.render_tab_system(gfx, d2d, cfg, live, body),
        }
    }

    fn render_tab_weather(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        net: &SharedNetState,
        body: D2D_RECT_F,
    ) {
        let w = &net.weather;
        let sky_top = if !w.is_day {
            rgba(22, 36, 78, 0.85)
        } else if w.wmo_code >= 51 {
            rgba(48, 72, 108, 0.85)
        } else {
            rgba(36, 118, 224, 0.82)
        };
        let sky_bot = rgba(18, 24, 42, 0.92);
        let sky_r = D2D_RECT_F { left: body.left, top: body.top, right: body.right, bottom: body.bottom };
        let srr = D2D1_ROUNDED_RECT { rect: sky_r, radiusX: 16.0, radiusY: 16.0 };
        if let Some(bg) = linear_gradient_brush(d2d, D2D_POINT_2F { x: sky_r.left, y: sky_r.top }, D2D_POINT_2F { x: sky_r.left, y: sky_r.bottom }, sky_top, sky_bot) {
            unsafe { d2d.FillRoundedRectangle(&srr, &bg); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
            unsafe { d2d.DrawRoundedRectangle(&srr, &bd, 0.9, None); }
        }

        draw_text_left(gfx, d2d, &w.city, D2D_RECT_F { left: sky_r.left + 14.0, top: sky_r.top + 8.0, right: sky_r.left + 210.0, bottom: sky_r.top + 26.0 }, 13.8, weight_bold(), rgba(255, 255, 255, 0.96));
        draw_text_left(gfx, d2d, &format!("{:.0}°", cfg.display_temp(w.temp_c)), D2D_RECT_F { left: sky_r.left + 14.0, top: sky_r.top + 24.0, right: sky_r.left + 110.0, bottom: sky_r.top + 66.0 }, 34.0, weight_bold(), rgba(255, 255, 255, 0.99));
        draw_text_right(gfx, d2d, &w.condition, D2D_RECT_F { left: sky_r.left + 120.0, top: sky_r.top + 10.0, right: sky_r.right - 14.0, bottom: sky_r.top + 28.0 }, 12.2, weight_semibold(), rgba(255, 255, 255, 0.94));
        let sub = match cfg.language {
            crate::config::Language::Es => format!("Máx {:.0}° · Mín {:.0}° · Hum {}%", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c), w.humidity_pct),
            crate::config::Language::En => format!("H:{:.0}° · L:{:.0}° · Hum {}%", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c), w.humidity_pct),
        };
        draw_text_right(gfx, d2d, &sub, D2D_RECT_F { left: sky_r.left + 110.0, top: sky_r.top + 30.0, right: sky_r.right - 14.0, bottom: sky_r.top + 48.0 }, 10.8, weight_medium(), rgba(255, 255, 255, 0.72));
        let wind = match cfg.language {
            crate::config::Language::Es => format!("☀ {} · ☾ {} · Viento {:.0} km/h", w.sunrise, w.sunset, w.wind_kmh),
            crate::config::Language::En => format!("☀ {} · ☾ {} · Wind {:.0} km/h", w.sunrise, w.sunset, w.wind_kmh),
        };
        draw_text_right(gfx, d2d, &wind, D2D_RECT_F { left: sky_r.left + 110.0, top: sky_r.top + 46.0, right: sky_r.right - 14.0, bottom: sky_r.top + 64.0 }, 10.4, weight_normal(), rgba(255, 255, 255, 0.58));

        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.14)) {
            unsafe { d2d.DrawLine(D2D_POINT_2F { x: sky_r.left + 14.0, y: sky_r.top + 71.0 }, D2D_POINT_2F { x: sky_r.right - 14.0, y: sky_r.top + 71.0 }, &dv, 0.8, None); }
        }

        if sky_r.bottom - sky_r.top >= 128.0 {
            let cnt = w.hourly.len().clamp(1, 6);
            let col_w = (sky_r.right - sky_r.left - 24.0) / (cnt as f32);
            for (i, hr) in w.hourly.iter().take(6).enumerate() {
                let lx = sky_r.left + 12.0 + i as f32 * col_w;
                let rx = lx + col_w;
                draw_text_center(gfx, d2d, &hr.hour_label, D2D_RECT_F { left: lx, top: sky_r.top + 76.0, right: rx, bottom: sky_r.top + 93.0 }, 10.6, weight_semibold(), rgba(255, 255, 255, 0.72));
                let sym = if hr.wmo_code >= 95 { "⚡" } else if hr.wmo_code >= 51 { "🌧" } else if hr.wmo_code >= 3 { "☁" } else if hr.is_day { "☀" } else { "☾" };
                draw_text_center(gfx, d2d, sym, D2D_RECT_F { left: lx, top: sky_r.top + 94.0, right: rx, bottom: sky_r.top + 115.0 }, 14.0, weight_normal(), if hr.wmo_code < 3 && hr.is_day { rgba(255, 214, 68, 0.98) } else { rgba(220, 234, 255, 0.94) });
                draw_text_center(gfx, d2d, &format!("{:.0}°", cfg.display_temp(hr.temp_c)), D2D_RECT_F { left: lx, top: sky_r.top + 116.0, right: rx, bottom: (sky_r.top + 138.0).min(sky_r.bottom - 4.0) }, 12.6, weight_bold(), rgba(255, 255, 255, 0.98));
            }
        }
        self.hit_regions.push(HitRegion { rect: sky_r, action: HitAction::RefreshWeather });
    }

    fn render_tab_media(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        body: D2D_RECT_F,
    ) {
        let art_sz = 68.0;
        let art_rect = D2D_RECT_F {
            left: body.left,
            top: body.top,
            right: body.left + art_sz,
            bottom: body.top + art_sz,
        };
        // Ambient Apple Music album glow behind cover art
        if live.media.has_session {
            let [ar, ag, ab] = self.album_accent;
            draw_soft_glow_ellipse(
                d2d,
                (art_rect.left + art_rect.right) * 0.5,
                (art_rect.top + art_rect.bottom) * 0.5,
                46.0,
                42.0,
                ar,
                ag,
                ab,
                0.28,
            );
        }
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_rect, 14.0, 1.0);
        } else {
            let rr = D2D1_ROUNDED_RECT { rect: art_rect, radiusX: 14.0, radiusY: 14.0 };
            if let Some(bg) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: art_rect.left, y: art_rect.top },
                D2D_POINT_2F { x: art_rect.right, y: art_rect.bottom },
                rgba(255, 114, 78, 0.96),
                rgba(132, 62, 224, 0.96),
            ) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            draw_text_center(gfx, d2d, "♪", art_rect, 28.0, weight_bold(), rgba(255, 255, 255, 0.95));
        }
        self.hit_regions.push(HitRegion { rect: art_rect, action: HitAction::MediaPlayPause });

        let title = if live.media.title.is_empty() {
            tr(cfg.language, "Sin reproducción activa", "Nothing Playing")
        } else {
            &live.media.title
        };
        let artist = if live.media.artist.is_empty() {
            tr(cfg.language, "Abre Spotify, YouTube o cualquier reproductor", "Play Spotify, YouTube or any media")
        } else {
            &live.media.artist
        };

        draw_text_left(
            gfx,
            d2d,
            title,
            D2D_RECT_F { left: art_rect.right + 14.0, top: art_rect.top + 8.0, right: body.right - 34.0, bottom: art_rect.top + 32.0 },
            15.5,
            weight_semibold(),
            rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx,
            d2d,
            artist,
            D2D_RECT_F { left: art_rect.right + 14.0, top: art_rect.top + 34.0, right: body.right - 10.0, bottom: art_rect.top + 56.0 },
            12.5,
            weight_normal(),
            rgba(255, 255, 255, 0.56),
        );

        // 7-bar reactive album-accented audio spectrum in top-right of Media card when playing!
        if live.media.is_playing {
            let cy = art_rect.top + 20.0;
            let freqs = [1.0f32, 1.55, 1.20, 1.95, 1.35, 1.75, 1.10];
            let [ar, ag, ab] = self.album_accent;
            let sp_c = rgba(
                ((ar as f32 * 0.55 + 255.0 * 0.45).min(255.0)) as u8,
                ((ag as f32 * 0.55 + 168.0 * 0.45).min(255.0)) as u8,
                ((ab as f32 * 0.55 + 72.0 * 0.45).min(255.0)) as u8,
                0.96,
            );
            if let Some(bb) = solid_brush(d2d, sp_c) {
                for (i, &f) in freqs.iter().enumerate() {
                    let bx = body.right - 34.0 + i as f32 * 4.8;
                    let h = (4.0 + ((self.eq_phase * f + i as f32 * 0.9).sin() * 0.5 + 0.5) * self.eq_smooth_peak * 15.0)
                        .clamp(4.0, 18.0);
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: bx, top: cy - h * 0.5, right: bx + 2.6, bottom: cy + h * 0.5 },
                        radiusX: 1.3,
                        radiusY: 1.3,
                    };
                    unsafe { d2d.FillRoundedRectangle(&rr, &bb); }
                }
            }
        }

        // Real Interactive Seekable SMTC Track Progress Bar (click or drag anywhere to seek!)
        let tl_y = art_rect.bottom + 14.0;
        let has_tl = live.media.duration_secs > 1.0;
        let eff_pos = self.effective_media_position(live);
        let frac = if has_tl {
            (eff_pos / live.media.duration_secs).clamp(0.0, 1.0) as f32
        } else if live.media.is_playing {
            0.35
        } else {
            0.0
        };
        let pos_lbl = if has_tl {
            let p = eff_pos as u64;
            format!("{}:{:02}", p / 60, p % 60)
        } else {
            "0:00".to_string()
        };
        let dur_lbl = if has_tl {
            let d = live.media.duration_secs as u64;
            format!("{}:{:02}", d / 60, d % 60)
        } else {
            "LIVE".to_string()
        };
        draw_text_left(
            gfx, d2d, &pos_lbl,
            D2D_RECT_F { left: body.left, top: tl_y - 6.0, right: body.left + 38.0, bottom: tl_y + 10.0 },
            10.2, weight_medium(), rgba(255, 255, 255, 0.58),
        );
        draw_text_right(
            gfx, d2d, &dur_lbl,
            D2D_RECT_F { left: body.right - 40.0, top: tl_y - 6.0, right: body.right, bottom: tl_y + 10.0 },
            10.2, weight_medium(), rgba(255, 255, 255, 0.58),
        );
        let tl_hit = D2D_RECT_F {
            left: body.left + 40.0,
            top: tl_y - 8.0,
            right: body.right - 42.0,
            bottom: tl_y + 12.0,
        };
        let tl_hov = has_tl && (self.is_rect_hovered(tl_hit) || self.dragging_seek.is_some());
        let bar_h = if tl_hov { 6.0 } else { 4.2 };
        let tl_rect = D2D_RECT_F {
            left: tl_hit.left,
            top: tl_y + 2.0 - bar_h * 0.5,
            right: tl_hit.right,
            bottom: tl_y + 2.0 + bar_h * 0.5,
        };
        if let Some(tr_b) = solid_brush(d2d, rgba(255, 255, 255, if tl_hov { 0.22 } else { 0.14 })) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: tl_rect, radiusX: bar_h * 0.5, radiusY: bar_h * 0.5 },
                    &tr_b,
                );
            }
        }
        let tl_fill_w = (tl_rect.right - tl_rect.left) * frac;
        let [ar, ag, ab] = self.album_accent;
        let bar_col = rgba(
            ((ar as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
            ((ag as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
            ((ab as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
            0.98,
        );
        if tl_fill_w > 2.0 {
            if let Some(fb) = solid_brush(d2d, bar_col) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { right: tl_rect.left + tl_fill_w.max(bar_h), ..tl_rect },
                            radiusX: bar_h * 0.5,
                            radiusY: bar_h * 0.5,
                        },
                        &fb,
                    );
                }
            }
        }
        if tl_hov {
            let kx = (tl_rect.left + tl_fill_w).clamp(tl_rect.left + 4.0, tl_rect.right - 4.0);
            let ky = (tl_rect.top + tl_rect.bottom) * 0.5;
            draw_soft_glow_ellipse(d2d, kx, ky, 10.0, 10.0, ar, ag, ab, 0.45);
            if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
                unsafe {
                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: ky }, radiusX: 5.5, radiusY: 5.5 }, &kb);
                }
            }
        }
        if has_tl {
            self.hit_regions.push(HitRegion {
                rect: tl_hit,
                action: HitAction::MediaSeek(tl_rect, live.media.duration_secs),
            });
        }

        // Crisp Vector Transport Controls (Prev | Play/Pause | Next)
        let cx = (body.left + body.right) * 0.5;
        let btn_cy = body.bottom - 20.0;

        let prev_rect = D2D_RECT_F { left: cx - 94.0, top: btn_cy - 18.0, right: cx - 48.0, bottom: btn_cy + 18.0 };
        let play_rect = D2D_RECT_F { left: cx - 22.0, top: btn_cy - 22.0, right: cx + 22.0, bottom: btn_cy + 22.0 };
        let next_rect = D2D_RECT_F { left: cx + 48.0, top: btn_cy - 18.0, right: cx + 94.0, bottom: btn_cy + 18.0 };

        // Prev hover pill + vector icon
        if self.is_rect_hovered(prev_rect) {
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_rect, radiusX: 14.0, radiusY: 14.0 }, &b); }
            }
        }
        draw_vector_skip(gfx, d2d, (prev_rect.left + prev_rect.right) * 0.5, btn_cy, true, rgba(255, 255, 255, 0.92));

        // Center circular Play/Pause button
        let play_bg = if self.is_rect_hovered(play_rect) {
            rgba(255, 255, 255, 1.0)
        } else {
            rgba(244, 246, 252, 0.95)
        };
        if let Some(pb) = solid_brush(d2d, play_bg) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: btn_cy }, radiusX: 21.0, radiusY: 21.0 },
                    &pb,
                );
            }
        }
        draw_vector_play_pause(gfx, d2d, cx, btn_cy, live.media.is_playing, rgba(10, 10, 14, 0.98));

        // Next hover pill + vector icon
        if self.is_rect_hovered(next_rect) {
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: next_rect, radiusX: 14.0, radiusY: 14.0 }, &b); }
            }
        }
        draw_vector_skip(gfx, d2d, (next_rect.left + next_rect.right) * 0.5, btn_cy, false, rgba(255, 255, 255, 0.92));

        self.hit_regions.push(HitRegion { rect: prev_rect, action: HitAction::MediaPrev });
        self.hit_regions.push(HitRegion { rect: play_rect, action: HitAction::MediaPlayPause });
        self.hit_regions.push(HitRegion { rect: next_rect, action: HitAction::MediaNext });

        // Active SMTC source badge + multi-session player switcher (bottom-left, e.g. "Spotify 1/2 ⇄")
        if !live.media.source_app.is_empty() {
            let src_r = D2D_RECT_F {
                left: body.left,
                top: btn_cy - 12.0,
                right: cx - 100.0,
                bottom: btn_cy + 12.0,
            };
            let multi = live.media.session_count > 1;
            let hov = multi && self.is_rect_hovered(src_r);
            let sbg_a = if hov { 0.22 } else if multi { 0.12 } else { 0.07 };
            if let Some(sb) = solid_brush(d2d, rgba(255, 255, 255, sbg_a)) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: src_r, radiusX: 8.0, radiusY: 8.0 },
                        &sb,
                    );
                }
            }
            let lbl = if multi {
                format!("{} {}/{} ⇄", live.media.source_app, live.media.session_index + 1, live.media.session_count)
            } else {
                live.media.source_app.clone()
            };
            draw_text_center(
                gfx,
                d2d,
                &lbl,
                src_r,
                9.8,
                weight_semibold(),
                rgba(255, 255, 255, if multi { 0.88 } else { 0.58 }),
            );
            if multi {
                self.hit_regions.push(HitRegion { rect: src_r, action: HitAction::MediaNextSession });
            }
        }

        // Quick Master Mute / Volume status pill (bottom-right, symmetric with source badge!)
        {
            let mute_r = D2D_RECT_F {
                left: cx + 102.0,
                top: btn_cy - 12.0,
                right: body.right,
                bottom: btn_cy + 12.0,
            };
            let muted = live.master_muted;
            let hov = self.is_rect_hovered(mute_r);
            let vol_pct = (self
                .optimistic_vol
                .filter(|(k, _, t)| *k == 0 && t.elapsed() < Duration::from_secs(2))
                .map(|(_, v, _)| v)
                .unwrap_or(live.master_volume)
                * 100.0)
                .round() as u32;
            let bg_c = if muted {
                rgba(255, 69, 58, if hov { 0.38 } else { 0.24 })
            } else {
                rgba(255, 255, 255, if hov { 0.20 } else { 0.09 })
            };
            if let Some(mb) = solid_brush(d2d, bg_c) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: mute_r, radiusX: 8.0, radiusY: 8.0 },
                        &mb,
                    );
                }
            }
            let mlbl = if muted {
                "🔇 MUTE".to_string()
            } else {
                format!("🔊 {}%", vol_pct)
            };
            draw_text_center(
                gfx,
                d2d,
                &mlbl,
                mute_r,
                9.8,
                weight_semibold(),
                if muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.84) },
            );
            self.hit_regions.push(HitRegion { rect: mute_r, action: HitAction::MasterMute });
        }
    }

    fn render_tab_mixer(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        body: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();
        let mut y = body.top;

        // 1. Top Dual Interactive Audio Routing Bar: [🔊 Output Speakers ▾] | [🎙 Input Mic ▾]
        let gap = 8.0;
        let half_w = (body.right - body.left - gap) * 0.5;
        let out_pill = D2D_RECT_F { left: body.left, top: y, right: body.left + half_w, bottom: y + 25.0 };
        let in_pill = D2D_RECT_F { left: body.left + half_w + gap, top: y, right: body.right, bottom: y + 25.0 };

        let out_active = self.mixer_view == MixerSubView::Outputs;
        let in_active = self.mixer_view == MixerSubView::Inputs;
        let out_bg = if out_active {
            rgba(ar, ag, ab, 0.34)
        } else if self.is_rect_hovered(out_pill) {
            rgba(255, 255, 255, 0.16)
        } else {
            rgba(255, 255, 255, 0.08)
        };
        let in_bg = if in_active {
            rgba(ar, ag, ab, 0.34)
        } else if live.mic_muted {
            rgba(255, 69, 58, if self.is_rect_hovered(in_pill) { 0.32 } else { 0.20 })
        } else if self.is_rect_hovered(in_pill) {
            rgba(255, 255, 255, 0.16)
        } else {
            rgba(255, 255, 255, 0.08)
        };
        if let Some(b) = solid_brush(d2d, out_bg) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: out_pill, radiusX: 8.5, radiusY: 8.5 }, &b); }
        }
        if let Some(b) = solid_brush(d2d, in_bg) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: in_pill, radiusX: 8.5, radiusY: 8.5 }, &b); }
        }
        if out_active {
            if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.85)) {
                unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: out_pill, radiusX: 8.5, radiusY: 8.5 }, &bd, 1.0, None); }
            }
        }
        if in_active {
            if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.85)) {
                unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: in_pill, radiusX: 8.5, radiusY: 8.5 }, &bd, 1.0, None); }
            }
        }

        let out_short = if live.output_device_name.is_empty() {
            tr(lang, "Altavoces", "Speakers").to_string()
        } else {
            short_audio_device_label(&live.output_device_name)
        };
        let in_short = if live.input_device_name.is_empty() {
            tr(lang, "Micrófono", "Microphone").to_string()
        } else {
            short_audio_device_label(&live.input_device_name)
        };
        draw_text_left(
            gfx, d2d,
            &format!("🔊 {}", out_short),
            D2D_RECT_F { left: out_pill.left + 8.0, top: out_pill.top, right: out_pill.right - 18.0, bottom: out_pill.bottom },
            10.2, weight_semibold(), rgba(255, 255, 255, 0.94),
        );
        draw_text_right(
            gfx, d2d, if out_active { "▴" } else { "▾" },
            D2D_RECT_F { left: out_pill.right - 18.0, top: out_pill.top, right: out_pill.right - 6.0, bottom: out_pill.bottom },
            10.5, weight_bold(), rgba(255, 255, 255, 0.62),
        );
        draw_text_left(
            gfx, d2d,
            &format!("{} {}", if live.mic_muted { "🔇" } else { "🎙" }, in_short),
            D2D_RECT_F { left: in_pill.left + 8.0, top: in_pill.top, right: in_pill.right - 18.0, bottom: in_pill.bottom },
            10.2, weight_semibold(),
            if live.mic_muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.94) },
        );
        draw_text_right(
            gfx, d2d, if in_active { "▴" } else { "▾" },
            D2D_RECT_F { left: in_pill.right - 18.0, top: in_pill.top, right: in_pill.right - 6.0, bottom: in_pill.bottom },
            10.5, weight_bold(), rgba(255, 255, 255, 0.62),
        );
        self.hit_regions.push(HitRegion {
            rect: out_pill,
            action: HitAction::MixerView(if out_active { MixerSubView::Apps } else { MixerSubView::Outputs }),
        });
        self.hit_regions.push(HitRegion {
            rect: in_pill,
            action: HitAction::MixerView(if in_active { MixerSubView::Apps } else { MixerSubView::Inputs }),
        });
        y += 31.0;

        // 2. Sub-views: Output Speakers Switcher OR Input Microphone Switcher + Gain!
        if self.mixer_view == MixerSubView::Outputs || self.mixer_view == MixerSubView::Inputs {
            let is_input = self.mixer_view == MixerSubView::Inputs;
            let devices = if is_input { &live.input_devices } else { &live.output_devices };

            // Header row: "← Volver" | Title | "Windows ↗"
            let back_r = D2D_RECT_F { left: body.left, top: y, right: body.left + 74.0, bottom: y + 20.0 };
            if let Some(bb) = solid_brush(d2d, rgba(255, 255, 255, if self.is_rect_hovered(back_r) { 0.18 } else { 0.09 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: back_r, radiusX: 6.0, radiusY: 6.0 }, &bb); }
            }
            draw_text_center(gfx, d2d, tr(lang, "← Apps", "← Apps"), back_r, 9.8, weight_semibold(), rgba(255, 255, 255, 0.92));
            self.hit_regions.push(HitRegion { rect: back_r, action: HitAction::MixerView(MixerSubView::Apps) });

            let total = devices.len();
            let max_scroll = total.saturating_sub(MIXER_MAX_VISIBLE);
            let start = self.mixer_scroll.min(max_scroll);

            let title_lbl = if is_input {
                tr(lang, "Entrada (Micrófono)", "Input (Microphone)")
            } else {
                tr(lang, "Salida (Altavoces)", "Output (Speakers)")
            };
            let title_right = if total > MIXER_MAX_VISIBLE {
                body.right - 122.0
            } else {
                body.right - 72.0
            };
            draw_text_center(
                gfx, d2d, title_lbl,
                D2D_RECT_F { left: back_r.right + 4.0, top: y, right: title_right, bottom: y + 20.0 },
                10.4, weight_bold(), rgba(255, 255, 255, 0.72),
            );
            if total > MIXER_MAX_VISIBLE {
                let up_r = D2D_RECT_F { left: body.right - 118.0, top: y + 1.0, right: body.right - 96.0, bottom: y + 19.0 };
                let dn_r = D2D_RECT_F { left: body.right - 94.0, top: y + 1.0, right: body.right - 72.0, bottom: y + 19.0 };
                if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start > 0 && self.is_rect_hovered(up_r) { 0.22 } else { 0.08 })) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: up_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
                }
                if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start < max_scroll && self.is_rect_hovered(dn_r) { 0.22 } else { 0.08 })) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dn_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
                }
                draw_text_center(gfx, d2d, "▲", up_r, 8.8, weight_bold(), rgba(255, 255, 255, if start > 0 { 0.92 } else { 0.26 }));
                draw_text_center(gfx, d2d, "▼", dn_r, 8.8, weight_bold(), rgba(255, 255, 255, if start < max_scroll { 0.92 } else { 0.26 }));
                if start > 0 {
                    self.hit_regions.push(HitRegion { rect: up_r, action: HitAction::MixerScroll(-1) });
                }
                if start < max_scroll {
                    self.hit_regions.push(HitRegion { rect: dn_r, action: HitAction::MixerScroll(1) });
                }
            }
            let snd_r = D2D_RECT_F { left: body.right - 68.0, top: y, right: body.right, bottom: y + 20.0 };
            if let Some(sb) = solid_brush(d2d, rgba(255, 255, 255, if self.is_rect_hovered(snd_r) { 0.16 } else { 0.08 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: snd_r, radiusX: 6.0, radiusY: 6.0 }, &sb); }
            }
            draw_text_center(gfx, d2d, "Windows ↗", snd_r, 9.4, weight_semibold(), rgba(132, 198, 255, 0.94));
            self.hit_regions.push(HitRegion { rect: snd_r, action: HitAction::OpenSoundSettings });
            y += 26.0;

            // Dedicated Microphone Gain Slider + Mute toggle right inside Input picker!
            if is_input {
                let row_h = 28.0;
                let mic_btn = D2D_RECT_F { left: body.left, top: y + 2.0, right: body.left + 74.0, bottom: y + row_h - 2.0 };
                let mb_bg = if live.mic_muted {
                    rgba(255, 69, 58, 0.34)
                } else {
                    rgba(255, 255, 255, if self.is_rect_hovered(mic_btn) { 0.18 } else { 0.10 })
                };
                if let Some(mb) = solid_brush(d2d, mb_bg) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mic_btn, radiusX: 7.0, radiusY: 7.0 }, &mb); }
                }
                draw_text_center(
                    gfx, d2d,
                    if live.mic_muted { tr(lang, "🔇 MUTE", "🔇 MUTE") } else { tr(lang, "🎙 Nivel", "🎙 Gain") },
                    mic_btn, 10.2, weight_semibold(),
                    if live.mic_muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.94) },
                );
                self.hit_regions.push(HitRegion { rect: mic_btn, action: HitAction::MicMute });

                let mic_sl = D2D_RECT_F { left: body.left + 84.0, top: y + 10.0, right: body.right - 40.0, bottom: y + 18.0 };
                let mic_v = self
                    .optimistic_vol
                    .filter(|(k, _, t)| *k == 1 && t.elapsed() < Duration::from_millis(600))
                    .map(|(_, v, _)| v)
                    .unwrap_or(live.mic_volume);
                let mh = self.is_rect_hovered(D2D_RECT_F { top: y, bottom: y + row_h, ..mic_sl });
                draw_volume_bar(d2d, mic_sl, mic_v, live.mic_muted, rgba(255, 159, 10, 0.98), mh);
                draw_text_right(
                    gfx, d2d, &format!("{}%", (mic_v * 100.0).round() as u32),
                    D2D_RECT_F { left: body.right - 38.0, top: y, right: body.right, bottom: y + row_h },
                    11.0, weight_semibold(), rgba(255, 255, 255, 0.72),
                );
                self.hit_regions.push(HitRegion {
                    rect: D2D_RECT_F { top: y, bottom: y + row_h, ..mic_sl },
                    action: HitAction::MicSlider(mic_sl),
                });
                y += 34.0;
            }

            if devices.is_empty() {
                draw_text_center(
                    gfx, d2d,
                    if is_input {
                        tr(lang, "No se detectaron micrófonos activos", "No active microphones found")
                    } else {
                        tr(lang, "No se detectaron salidas de audio activas", "No active audio outputs found")
                    },
                    D2D_RECT_F { left: body.left, top: y + 6.0, right: body.right, bottom: y + 32.0 },
                    11.4, weight_normal(), rgba(255, 255, 255, 0.48),
                );
                return;
            }

            for dev in devices.iter().skip(start).take(MIXER_MAX_VISIBLE) {
                if y + 26.0 > body.bottom + 4.0 {
                    break;
                }
                let row = D2D_RECT_F { left: body.left, top: y, right: body.right, bottom: y + 26.0 };
                let hov = self.is_rect_hovered(row);
                let rbg = if dev.is_default {
                    rgba(ar, ag, ab, if hov { 0.34 } else { 0.24 })
                } else if hov {
                    rgba(255, 255, 255, 0.13)
                } else {
                    rgba(255, 255, 255, 0.045)
                };
                if let Some(b) = solid_brush(d2d, rbg) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 8.0, radiusY: 8.0 }, &b); }
                }
                let glyph = if dev.is_default { "✓" } else if is_input { "🎙" } else { "🔊" };
                draw_text_center(
                    gfx, d2d, glyph,
                    D2D_RECT_F { left: row.left + 6.0, top: row.top, right: row.left + 26.0, bottom: row.bottom },
                    11.4, weight_bold(),
                    if dev.is_default { rgba(48, 209, 88, 0.99) } else { rgba(255, 255, 255, 0.54) },
                );
                draw_text_left(
                    gfx, d2d, &dev.name,
                    D2D_RECT_F { left: row.left + 28.0, top: row.top, right: row.right - 10.0, bottom: row.bottom },
                    11.4,
                    if dev.is_default { weight_semibold() } else { weight_medium() },
                    if dev.is_default { rgba(255, 255, 255, 0.99) } else { rgba(255, 255, 255, 0.78) },
                );
                self.hit_regions.push(HitRegion {
                    rect: row,
                    action: HitAction::SelectAudioDevice(dev.id.clone(), dev.name.clone(), is_input),
                });
                y += 30.0;
            }
            return;
        }

        // 3. Main All-Apps Mixer View: Master Volume + Scrollable ALL Open Apps!
        let row_h = 29.0;
        let m_icon_r = D2D_RECT_F { left: body.left, top: y + 2.0, right: body.left + 24.0, bottom: y + 26.0 };
        draw_vector_speaker(d2d, body.left + 11.0, y + 14.0, live.master_muted);
        self.hit_regions.push(HitRegion { rect: m_icon_r, action: HitAction::MasterMute });

        draw_text_left(
            gfx, d2d,
            tr(lang, "General", "Master"),
            D2D_RECT_F { left: body.left + 30.0, top: y, right: body.left + 112.0, bottom: y + row_h },
            12.0, weight_semibold(), rgba(255, 255, 255, 0.96),
        );
        let m_slider = D2D_RECT_F {
            left: body.left + 116.0,
            top: y + 10.5,
            right: body.right - 40.0,
            bottom: y + 18.5,
        };
        let m_vol = self
            .optimistic_vol
            .filter(|(k, _, t)| *k == 0 && t.elapsed() < Duration::from_millis(600))
            .map(|(_, v, _)| v)
            .unwrap_or(live.master_volume);
        let m_hov = self.is_rect_hovered(D2D_RECT_F { top: y, bottom: y + row_h, ..m_slider });
        draw_volume_bar(d2d, m_slider, m_vol, live.master_muted, rgba(ar, ag, ab, 0.98), m_hov);
        if live.audio_peak > 0.01 && !live.master_muted {
            let mw = (m_slider.right - m_slider.left) * (live.audio_peak * m_vol).clamp(0.02, 1.0);
            let mr = D2D_RECT_F { left: m_slider.left, top: m_slider.bottom + 2.0, right: m_slider.left + mw.max(3.0), bottom: m_slider.bottom + 4.2 };
            if let Some(mb) = linear_gradient_brush(d2d, D2D_POINT_2F { x: m_slider.left, y: mr.top }, D2D_POINT_2F { x: m_slider.right, y: mr.top }, rgba(ar, ag, ab, 0.96), rgba(48, 209, 88, 0.96)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mr, radiusX: 1.1, radiusY: 1.1 }, &mb); }
            }
        }
        draw_text_right(
            gfx, d2d,
            &format!("{}%", (m_vol * 100.0).round() as u32),
            D2D_RECT_F { left: body.right - 38.0, top: y, right: body.right, bottom: y + row_h },
            11.0, weight_semibold(), rgba(255, 255, 255, 0.74),
        );
        self.hit_regions.push(HitRegion {
            rect: D2D_RECT_F { top: y, bottom: y + row_h, ..m_slider },
            action: HitAction::MasterSlider(m_slider),
        });
        y += row_h + 6.0;

        // Subtle section header for ALL open apps + pagination/scroll controls when > 5!
        let total_apps = live.audio_sessions.len();
        let max_scroll = total_apps.saturating_sub(MIXER_MAX_VISIBLE);
        let start = self.mixer_scroll.min(max_scroll);
        let end = (start + MIXER_MAX_VISIBLE).min(total_apps);
        let hdr_lbl = if total_apps > MIXER_MAX_VISIBLE {
            match lang {
                crate::config::Language::Es => format!("APPS ABIERTAS ({}–{} DE {}) · RUEDA", start + 1, end, total_apps),
                crate::config::Language::En => format!("OPEN APPS ({}–{} OF {}) · SCROLL", start + 1, end, total_apps),
            }
        } else {
            match lang {
                crate::config::Language::Es => format!("APPS ABIERTAS ({})", total_apps),
                crate::config::Language::En => format!("OPEN APPS ({})", total_apps),
            }
        };
        draw_text_left(
            gfx, d2d, &hdr_lbl,
            D2D_RECT_F { left: body.left + 2.0, top: y, right: body.right - 56.0, bottom: y + 16.0 },
            9.2, weight_bold(), rgba(255, 255, 255, 0.44),
        );
        if total_apps > MIXER_MAX_VISIBLE {
            let up_r = D2D_RECT_F { left: body.right - 48.0, top: y - 1.0, right: body.right - 26.0, bottom: y + 16.0 };
            let dn_r = D2D_RECT_F { left: body.right - 22.0, top: y - 1.0, right: body.right, bottom: y + 16.0 };
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start > 0 && self.is_rect_hovered(up_r) { 0.22 } else { 0.08 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: up_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
            }
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start < max_scroll && self.is_rect_hovered(dn_r) { 0.22 } else { 0.08 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dn_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
            }
            draw_text_center(gfx, d2d, "▲", up_r, 8.8, weight_bold(), rgba(255, 255, 255, if start > 0 { 0.92 } else { 0.26 }));
            draw_text_center(gfx, d2d, "▼", dn_r, 8.8, weight_bold(), rgba(255, 255, 255, if start < max_scroll { 0.92 } else { 0.26 }));
            if start > 0 {
                self.hit_regions.push(HitRegion { rect: up_r, action: HitAction::MixerScroll(-1) });
            }
            if start < max_scroll {
                self.hit_regions.push(HitRegion { rect: dn_r, action: HitAction::MixerScroll(1) });
            }
        }
        y += 20.0;

        if live.audio_sessions.is_empty() {
            draw_text_center(
                gfx, d2d,
                tr(lang, "No hay apps con audio abiertas ahora", "No open apps with audio right now"),
                D2D_RECT_F { left: body.left, top: y + 2.0, right: body.right, bottom: y + 28.0 },
                11.4, weight_normal(), rgba(255, 255, 255, 0.44),
            );
            return;
        }

        for sess in live.audio_sessions.iter().skip(start).take(MIXER_MAX_VISIBLE) {
            if y + row_h > body.bottom + 4.0 {
                break;
            }
            let row_bg_r = D2D_RECT_F { left: body.left - 4.0, top: y, right: body.right + 4.0, bottom: y + row_h };
            if self.is_rect_hovered(row_bg_r) {
                if let Some(rb) = solid_brush(d2d, rgba(255, 255, 255, 0.06)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row_bg_r, radiusX: 8.0, radiusY: 8.0 }, &rb); }
                }
            }
            let icon_r = D2D_RECT_F { left: body.left, top: y + 3.5, right: body.left + 22.0, bottom: y + 25.5 };
            if let Some(bmp) = self.app_icon_cache.get(&sess.exe_path) {
                draw_fast_bitmap(d2d, bmp, icon_r, if sess.muted { 0.38 } else { 1.0 });
            } else {
                draw_fallback_app_icon(gfx, d2d, icon_r, 6.0, &sess.name, rgba(96, 118, 220, 0.9));
            }
            if sess.muted {
                if let Some(rb) = solid_brush(d2d, rgba(255, 82, 82, 0.96)) {
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: icon_r.left + 2.0, y: icon_r.bottom - 2.0 },
                            D2D_POINT_2F { x: icon_r.right - 2.0, y: icon_r.top + 2.0 },
                            &rb,
                            2.0,
                            &gfx.round_stroke,
                        );
                    }
                }
            } else if sess.active {
                if let Some(gb) = solid_brush(d2d, rgba(48, 209, 88, 0.98)) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: icon_r.right - 1.0, y: icon_r.bottom - 1.0 }, radiusX: 3.0, radiusY: 3.0 }, &gb);
                    }
                }
            }
            self.hit_regions.push(HitRegion { rect: icon_r, action: HitAction::AppMute(sess.pids.clone()) });

            draw_text_left(
                gfx, d2d, &sess.name,
                D2D_RECT_F { left: body.left + 30.0, top: y, right: body.left + 112.0, bottom: y + row_h },
                11.8, weight_medium(),
                if sess.muted { rgba(255, 255, 255, 0.40) } else { rgba(255, 255, 255, 0.92) },
            );

            let slider = D2D_RECT_F {
                left: body.left + 116.0,
                top: y + 10.5,
                right: body.right - 40.0,
                bottom: y + 18.5,
            };
            let opt_key = 100 + (sess.pid as u64);
            let disp_vol = self
                .optimistic_vol
                .filter(|(k, _, t)| *k == opt_key && t.elapsed() < Duration::from_millis(600))
                .map(|(_, v, _)| v)
                .unwrap_or(sess.volume);
            let hov = self.is_rect_hovered(D2D_RECT_F { top: y, bottom: y + row_h, ..slider });
            draw_volume_bar(d2d, slider, disp_vol, sess.muted, rgba(255, 255, 255, 0.96), hov);
            if sess.peak > 0.01 && !sess.muted {
                let meter_w = (slider.right - slider.left) * (sess.peak * disp_vol).clamp(0.02, 1.0);
                let mr = D2D_RECT_F {
                    left: slider.left,
                    top: slider.bottom + 2.0,
                    right: slider.left + meter_w.max(3.0),
                    bottom: slider.bottom + 4.2,
                };
                if let Some(mb) = linear_gradient_brush(
                    d2d,
                    D2D_POINT_2F { x: slider.left, y: mr.top },
                    D2D_POINT_2F { x: slider.right, y: mr.top },
                    rgba(48, 209, 88, 0.96),
                    rgba(56, 189, 248, 0.96),
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: mr, radiusX: 1.1, radiusY: 1.1 },
                            &mb,
                        );
                    }
                }
            }
            draw_text_right(
                gfx, d2d,
                &format!("{}%", (disp_vol * 100.0).round() as u32),
                D2D_RECT_F { left: body.right - 38.0, top: y, right: body.right, bottom: y + row_h },
                11.0, weight_medium(), rgba(255, 255, 255, 0.64),
            );
            self.hit_regions.push(HitRegion {
                rect: D2D_RECT_F { top: y, bottom: y + row_h, ..slider },
                action: HitAction::AppSlider(sess.pid, sess.pids.clone(), slider),
            });

            y += row_h + 1.0;
        }
    }

    fn render_tab_timer(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        timer: &SharedTimer,
        body: D2D_RECT_F,
    ) {
        let orange = rgba(255, 162, 46, 1.0);
        let ring_cx = body.left + 40.0;
        let ring_cy = body.top + 42.0;
        if timer.running {
            draw_soft_glow_ellipse(d2d, ring_cx, ring_cy, 38.0, 38.0, 255, 152, 36, 0.24);
        }
        draw_progress_ring(
            gfx,
            d2d,
            ring_cx,
            ring_cy,
            29.0,
            4.5,
            if timer.is_active() { timer.progress() } else { 1.0 },
            rgba(255, 162, 46, 0.22),
            orange,
        );

        let display = if timer.is_active() {
            timer.formatted_mm_ss()
        } else {
            format!("{:02}:00", timer.total_secs / 60)
        };
        draw_text_left(
            gfx,
            d2d,
            &display,
            D2D_RECT_F { left: body.left + 88.0, top: body.top + 8.0, right: body.right - 104.0, bottom: body.top + 52.0 },
            32.0,
            weight_bold(),
            orange,
        );

        let minus_r = D2D_RECT_F { left: body.left + 88.0, top: body.top + 54.0, right: body.left + 138.0, bottom: body.top + 78.0 };
        let plus_r = D2D_RECT_F { left: body.left + 144.0, top: body.top + 54.0, right: body.left + 194.0, bottom: body.top + 78.0 };
        draw_pill_btn(gfx, d2d, minus_r, "-1m", rgba(255, 255, 255, if self.is_rect_hovered(minus_r) { 0.16 } else { 0.09 }), rgba(255, 255, 255, 0.90), 11.5);
        draw_pill_btn(gfx, d2d, plus_r, "+1m", rgba(255, 255, 255, if self.is_rect_hovered(plus_r) { 0.16 } else { 0.09 }), rgba(255, 255, 255, 0.90), 11.5);
        self.hit_regions.push(HitRegion { rect: minus_r, action: HitAction::TimerDelta(-60) });
        self.hit_regions.push(HitRegion { rect: plus_r, action: HitAction::TimerDelta(60) });

        // Pomodoro completed session streak indicator dots
        if timer.completed_sessions > 0 {
            let cy_d = body.top + 66.0;
            let done_cycle = (timer.completed_sessions % 4) as usize;
            for di in 0..4usize {
                let dx = body.left + 208.0 + di as f32 * 10.0;
                let filled = di < done_cycle || done_cycle == 0;
                if let Some(db) = solid_brush(d2d, if filled { orange } else { rgba(255, 159, 10, 0.24) }) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: dx, y: cy_d }, radiusX: 3.0, radiusY: 3.0 }, &db);
                    }
                }
            }
        }

        let play_r = D2D_RECT_F { left: body.right - 94.0, top: body.top + 10.0, right: body.right, bottom: body.top + 42.0 };
        let reset_r = D2D_RECT_F { left: body.right - 94.0, top: body.top + 48.0, right: body.right, bottom: body.top + 78.0 };
        draw_pill_btn(
            gfx,
            d2d,
            play_r,
            if timer.running { tr(cfg.language, "Pausar", "Pause") } else { tr(cfg.language, "Iniciar", "Start") },
            if self.is_rect_hovered(play_r) { rgba(255, 178, 68, 1.0) } else { orange },
            rgba(10, 10, 12, 0.98),
            12.2,
        );
        draw_pill_btn(
            gfx,
            d2d,
            reset_r,
            tr(cfg.language, "Reiniciar", "Reset"),
            rgba(255, 255, 255, if self.is_rect_hovered(reset_r) { 0.18 } else { 0.10 }),
            rgba(255, 255, 255, 0.88),
            11.8,
        );
        self.hit_regions.push(HitRegion { rect: play_r, action: HitAction::TimerPlayPause });
        self.hit_regions.push(HitRegion { rect: reset_r, action: HitAction::TimerReset });

        let presets = [5u64, 10, 25, 45];
        let pw = (body.right - body.left - 18.0) / 4.0;
        let py = body.bottom - 30.0;
        for (i, &m) in presets.iter().enumerate() {
            let pr = D2D_RECT_F {
                left: body.left + i as f32 * (pw + 6.0),
                top: py,
                right: body.left + i as f32 * (pw + 6.0) + pw,
                bottom: py + 28.0,
            };
            draw_pill_btn(
                gfx,
                d2d,
                pr,
                &format!("{} min", m),
                rgba(255, 255, 255, if self.is_rect_hovered(pr) { 0.16 } else { 0.08 }),
                rgba(255, 255, 255, 0.90),
                11.5,
            );
            self.hit_regions.push(HitRegion { rect: pr, action: HitAction::TimerPreset(m) });
        }
    }

    fn render_tab_system(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        body: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let t = &live.telemetry;
        let half_w = (body.right - body.left - 10.0) * 0.5;

        let cards = [
            (tr(lang, "Aether RAM", "Aether RAM"), format!("{:.1} MB", t.own_ram_mb), rgba(74, 222, 128, 0.98)),
            (tr(lang, "Aether CPU", "Aether CPU"), format!("{:.1}%", t.own_cpu_pct), rgba(96, 178, 255, 0.98)),
            (tr(lang, "Sistema CPU / RAM", "System CPU / RAM"), format!("{:.0}%  ·  {}%", t.sys_cpu_pct, t.sys_ram_pct), rgba(255, 255, 255, 0.94)),
            (
                if t.has_battery {
                    tr(lang, "Batería / Red", "Power / Net")
                } else {
                    tr(lang, "Red en vivo (↓ / ↑)", "Live Network (↓ / ↑)")
                },
                if t.has_battery {
                    format!("{}%{} · ↓{}", t.battery_pct, if t.is_charging { "⚡" } else { "" }, format_net_speed(t.net_down_kbps))
                } else {
                    format!("↓ {} · ↑ {}", format_net_speed(t.net_down_kbps), format_net_speed(t.net_up_kbps))
                },
                rgba(56, 212, 168, 0.96),
            ),
        ];

        for (i, (label, val, col)) in cards.iter().enumerate() {
            let c = (i % 2) as f32;
            let r = (i / 2) as f32;
            let cr = D2D_RECT_F {
                left: body.left + c * (half_w + 10.0),
                top: body.top + r * 46.0,
                right: body.left + c * (half_w + 10.0) + half_w,
                bottom: body.top + r * 46.0 + 40.0,
            };
            if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, 0.065)) {
                let rr = D2D1_ROUNDED_RECT { rect: cr, radiusX: 11.0, radiusY: 11.0 };
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            // Live translucent sparkline inside System CPU/RAM card & Mic privacy badge!
            if i == 1 && live.mic_active {
                let mr = D2D_RECT_F { left: cr.right - 56.0, top: cr.top + 11.0, right: cr.right - 8.0, bottom: cr.top + 29.0 };
                if let Some(mb) = solid_brush(d2d, rgba(255, 159, 10, 0.24)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mr, radiusX: 7.0, radiusY: 7.0 }, &mb); }
                }
                draw_text_center(gfx, d2d, "● MIC", mr, 9.6, weight_bold(), rgba(255, 168, 38, 0.99));
            } else if i == 2 && self.cpu_hist.len() >= 2 {
                let sp_r = D2D_RECT_F {
                    left: cr.right - 66.0,
                    top: cr.top + 10.0,
                    right: cr.right - 8.0,
                    bottom: cr.bottom - 8.0,
                };
                draw_sparkline(gfx, d2d, sp_r, &self.cpu_hist, rgba(96, 186, 255, 0.90), 1.4);
            } else if i == 0 && self.ram_hist.len() >= 2 {
                let sp_r = D2D_RECT_F {
                    left: cr.right - 64.0,
                    top: cr.top + 10.0,
                    right: cr.right - 8.0,
                    bottom: cr.bottom - 8.0,
                };
                draw_sparkline(gfx, d2d, sp_r, &self.ram_hist, rgba(74, 222, 128, 0.85), 1.4);
            }
            draw_text_left(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: cr.left + 11.0, top: cr.top + 3.0, right: cr.right - 8.0, bottom: cr.top + 18.0 },
                10.2,
                weight_medium(),
                rgba(255, 255, 255, 0.50),
            );
            draw_text_left(
                gfx,
                d2d,
                val,
                D2D_RECT_F { left: cr.left + 11.0, top: cr.top + 18.0, right: cr.right - 8.0, bottom: cr.bottom - 2.0 },
                13.5,
                weight_bold(),
                *col,
            );
        }

        let bw4 = (body.right - body.left - 18.0) / 4.0;
        let by1 = body.bottom - 62.0;
        let by2 = body.bottom - 28.0;

        let b1 = D2D_RECT_F { left: body.left, top: by1, right: body.left + bw4, bottom: by1 + 27.0 };
        let b2 = D2D_RECT_F { left: b1.right + 6.0, top: by1, right: b1.right + 6.0 + bw4, bottom: by1 + 27.0 };
        let b_siri = D2D_RECT_F { left: b2.right + 6.0, top: by1, right: b2.right + 6.0 + bw4, bottom: by1 + 27.0 };
        let b3 = D2D_RECT_F { left: b_siri.right + 6.0, top: by1, right: body.right, bottom: by1 + 27.0 };

        let b4 = D2D_RECT_F { left: body.left, top: by2, right: body.left + bw4, bottom: by2 + 27.0 };
        let b_awake = D2D_RECT_F { left: b4.right + 6.0, top: by2, right: b4.right + 6.0 + bw4, bottom: by2 + 27.0 };
        let b5 = D2D_RECT_F { left: b_awake.right + 6.0, top: by2, right: b_awake.right + 6.0 + bw4, bottom: by2 + 27.0 };
        let b6 = D2D_RECT_F { left: b5.right + 6.0, top: by2, right: body.right, bottom: by2 + 27.0 };

        draw_pill_btn(
            gfx, d2d, b1,
            if cfg.hide_taskbar { tr(lang, "Barra: No", "Bar: Off") } else { tr(lang, "Barra: Sí", "Bar: On") },
            if cfg.hide_taskbar { rgba(96, 152, 255, if self.is_rect_hovered(b1) { 0.40 } else { 0.28 }) } else { rgba(255, 255, 255, 0.10) },
            rgba(255, 255, 255, 0.94), 10.2,
        );
        draw_pill_btn(
            gfx, d2d, b2,
            if cfg.show_widgets { tr(lang, "Widgets: Sí", "Widgets: On") } else { tr(lang, "Widgets: No", "Widgets: Off") },
            if cfg.show_widgets { rgba(96, 152, 255, if self.is_rect_hovered(b2) { 0.40 } else { 0.28 }) } else { rgba(255, 255, 255, 0.10) },
            rgba(255, 255, 255, 0.94), 10.2,
        );
        draw_pill_btn(
            gfx, d2d, b_siri,
            "✦ Siri",
            rgba(182, 86, 255, if self.is_rect_hovered(b_siri) { 0.46 } else { 0.28 }),
            rgba(242, 224, 255, 0.99), 10.4,
        );
        draw_pill_btn(
            gfx, d2d, b3,
            tr(lang, "Ajustes", "Settings"),
            rgba(255, 255, 255, if self.is_rect_hovered(b3) { 0.22 } else { 0.13 }),
            rgba(255, 255, 255, 0.96), 10.2,
        );

        draw_pill_btn(
            gfx, d2d, b4,
            "Spotlight",
            rgba(56, 148, 255, if self.is_rect_hovered(b4) { 0.36 } else { 0.22 }),
            rgba(164, 212, 255, 0.98), 10.4,
        );
        draw_pill_btn(
            gfx, d2d, b_awake,
            if self.keep_awake { tr(lang, "Café: ON", "Awake: ON") } else { tr(lang, "Café", "Awake") },
            if self.keep_awake {
                rgba(255, 159, 10, if self.is_rect_hovered(b_awake) { 0.48 } else { 0.34 })
            } else {
                rgba(255, 255, 255, if self.is_rect_hovered(b_awake) { 0.20 } else { 0.10 })
            },
            if self.keep_awake { rgba(255, 224, 152, 0.99) } else { rgba(255, 255, 255, 0.90) },
            10.4,
        );
        draw_pill_btn(
            gfx, d2d, b5,
            tr(lang, "Captura", "Snip"),
            rgba(255, 255, 255, if self.is_rect_hovered(b5) { 0.20 } else { 0.10 }),
            rgba(255, 255, 255, 0.92), 10.4,
        );
        draw_pill_btn(
            gfx, d2d, b6,
            tr(lang, "Bloquear", "Lock PC"),
            rgba(255, 69, 58, if self.is_rect_hovered(b6) { 0.36 } else { 0.20 }),
            rgba(255, 168, 162, 0.98), 10.4,
        );

        self.hit_regions.push(HitRegion { rect: b1, action: HitAction::ToggleTaskbar });
        self.hit_regions.push(HitRegion { rect: b2, action: HitAction::ToggleWidgets });
        self.hit_regions.push(HitRegion { rect: b_siri, action: HitAction::SiriListen });
        self.hit_regions.push(HitRegion { rect: b3, action: HitAction::OpenSettings });
        self.hit_regions.push(HitRegion { rect: b4, action: HitAction::OpenSpotlight });
        self.hit_regions.push(HitRegion { rect: b_awake, action: HitAction::ToggleKeepAwake });
        self.hit_regions.push(HitRegion { rect: b5, action: HitAction::Screenshot });
        self.hit_regions.push(HitRegion { rect: b6, action: HitAction::LockPc });
    }

    /// 240 Hz Apple Intelligence / iOS 18 Animated Siri Orb + Live Transcript & Reply Panel
    fn render_siri_panel(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        siri: &SiriUiState,
        rect: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let cx = rect.left + 48.0;
        let cy = (rect.top + rect.bottom) * 0.5;
        let ph = self.siri_phase;
        let amp = siri.audio_level.clamp(0.0, 1.0);
        let base_r = 21.0 + amp * 9.5;

        // Ambient multi-chromatic Apple Intelligence glow inside the OLED pill
        draw_soft_glow_ellipse(d2d, cx, cy, base_r * 2.2, base_r * 1.6, 86, 164, 255, 0.22 + amp * 0.14);
        draw_soft_glow_ellipse(d2d, cx + 10.0, cy - 6.0, base_r * 1.6, base_r * 1.3, 232, 72, 212, 0.20 + amp * 0.12);

        // 4 counter-rotating luminous translucent Siri wave lobes!
        let lobes: [([u8; 3], f32, f32, f32); 4] = [
            ([44, 218, 255], ph * 1.0, 4.5 + amp * 5.0, 0.62),
            ([246, 68, 214], -ph * 1.25 + 1.4, 4.2 + amp * 4.5, 0.58),
            ([76, 126, 255], ph * 0.85 + 2.8, 3.8 + amp * 4.0, 0.60),
            ([176, 92, 255], -ph * 0.95 + 4.3, 3.5 + amp * 4.5, 0.54),
        ];
        for ([r, g, b], ang, off, a) in lobes {
            let ox = cx + ang.cos() * off;
            let oy = cy + ang.sin() * off;
            let rx = base_r * (0.86 + 0.14 * (ang * 1.3).sin().abs());
            let ry = base_r * (0.86 + 0.14 * (ang * 1.3).cos().abs());
            if let Some(lb) = solid_brush(d2d, rgba(r, g, b, a)) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: ox, y: oy }, radiusX: rx, radiusY: ry },
                        &lb,
                    );
                }
            }
        }
        // Luminous pearlescent crystal Siri core + specular highlight
        if let Some(core) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: cx - 12.0, y: cy - 12.0 },
            D2D_POINT_2F { x: cx + 12.0, y: cy + 12.0 },
            rgba(255, 255, 255, 0.95),
            rgba(182, 224, 255, 0.72),
        ) {
            let cr = 11.5 + amp * 3.5;
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: cr, radiusY: cr },
                    &core,
                );
            }
        }
        // Clicking the Siri Orb triggers listening again!
        let orb_hit = D2D_RECT_F { left: cx - 30.0, top: cy - 30.0, right: cx + 30.0, bottom: cy + 30.0 };
        self.hit_regions.push(HitRegion { rect: orb_hit, action: HitAction::SiriListen });

        // Right panel: Header + Live Transcript + Crisp Siri Reply
        let tx = rect.left + 86.0;
        let tr_right = rect.right - 16.0;

        let (status_txt, status_col) = match siri.phase {
            SiriPhase::Listening => (
                tr(lang, "✦ Siri · Escuchando...", "✦ Siri · Listening..."),
                rgba(98, 218, 255, 0.98),
            ),
            SiriPhase::Responding => (
                tr(lang, "✦ Siri · Aether", "✦ Siri · Aether"),
                rgba(216, 152, 255, 0.98),
            ),
            SiriPhase::Error => (
                tr(lang, "✦ Siri · Aviso", "✦ Siri · Notice"),
                rgba(255, 184, 76, 0.98),
            ),
            SiriPhase::Idle => ("✦ Siri", rgba(255, 255, 255, 0.85)),
        };
        draw_text_left(
            gfx, d2d, status_txt,
            D2D_RECT_F { left: tx, top: rect.top + 12.0, right: tr_right - 60.0, bottom: rect.top + 30.0 },
            11.4, weight_bold(), status_col,
        );

        // Quick Listen-Again & Close mini glass pills
        let mic_btn = D2D_RECT_F { left: tr_right - 56.0, top: rect.top + 10.0, right: tr_right - 30.0, bottom: rect.top + 32.0 };
        let close_btn = D2D_RECT_F { left: tr_right - 24.0, top: rect.top + 10.0, right: tr_right, bottom: rect.top + 32.0 };
        draw_pill_btn(
            gfx, d2d, mic_btn, "🎙",
            rgba(98, 182, 255, if self.is_rect_hovered(mic_btn) { 0.36 } else { 0.18 }),
            rgba(255, 255, 255, 0.96), 10.5,
        );
        draw_pill_btn(
            gfx, d2d, close_btn, "×",
            rgba(255, 255, 255, if self.is_rect_hovered(close_btn) { 0.24 } else { 0.10 }),
            rgba(255, 255, 255, 0.88), 11.5,
        );
        self.hit_regions.push(HitRegion { rect: mic_btn, action: HitAction::SiriListen });
        self.hit_regions.push(HitRegion { rect: close_btn, action: HitAction::SiriCancel });

        // Live speech transcript line
        let spoken_line = if !siri.transcript.is_empty() {
            format!("«{}»", siri.transcript)
        } else if siri.phase == SiriPhase::Listening {
            tr(
                lang,
                "Prueba: «abre Spotify», «baja el volumen de Discord»...",
                "Try: «open Spotify», «turn down Discord», «set timer»...",
            )
            .to_string()
        } else {
            String::new()
        };
        if !spoken_line.is_empty() {
            draw_text_left(
                gfx, d2d, &spoken_line,
                D2D_RECT_F { left: tx, top: rect.top + 33.0, right: tr_right, bottom: rect.top + 53.0 },
                11.6, weight_medium(), rgba(255, 255, 255, 0.56),
            );
        }

        // Primary Siri reply / status message
        let reply_top = if spoken_line.is_empty() { rect.top + 40.0 } else { rect.top + 56.0 };
        draw_text_left(
            gfx, d2d, &siri.reply,
            D2D_RECT_F { left: tx, top: reply_top, right: tr_right, bottom: rect.bottom - 12.0 },
            13.6, weight_semibold(), rgba(255, 255, 255, 0.97),
        );
    }

    pub fn handle_wheel(
        &mut self,
        wparam: WPARAM,
        cfg: &AppConfig,
        live: &LiveSystemState,
        media_svc: &MediaAudioService,
    ) {
        let delta = ((wparam.0 >> 16) as u16 as i16) as f32 / 120.0;

        // Scroll through ALL open apps or audio devices smoothly inside expanded Mixer!
        if self.expanded && self.active_tab == IslandTab::Mixer {
            let count = match self.mixer_view {
                MixerSubView::Apps => live.audio_sessions.len(),
                MixerSubView::Outputs => live.output_devices.len(),
                MixerSubView::Inputs => live.input_devices.len(),
            };
            if count > MIXER_MAX_VISIBLE {
                let max_s = count - MIXER_MAX_VISIBLE;
                if delta < 0.0 {
                    self.mixer_scroll = (self.mixer_scroll + 1).min(max_s);
                } else if delta > 0.0 {
                    self.mixer_scroll = self.mixer_scroll.saturating_sub(1);
                }
                self.dirty = true;
                return;
            }
        }

        if !cfg.island_scroll_volume {
            return;
        }
        let base = self
            .optimistic_vol
            .filter(|(k, _, t)| *k == 0 && t.elapsed() < Duration::from_secs(2))
            .map(|(_, v, _)| v)
            .unwrap_or(live.master_volume);
        let next = (base + delta * 0.04).clamp(0.0, 1.0);
        self.optimistic_vol = Some((0, next, Instant::now()));
        self.vol_hud_until = Some(Instant::now() + Duration::from_millis(1600));
        media_svc.send(AudioCommand::SetMasterVolume(next));
        self.dirty = true;
        self.animating = true;
    }

    pub fn handle_left_down(
        &mut self,
        lparam: LPARAM,
        media_svc: &MediaAudioService,
        timer: &mut SharedTimer,
        actions: &mut Vec<AppAction>,
    ) {
        let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
        let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;

        if !self.expanded && !self.siri_active {
            self.expanded = true;
            self.dirty = true;
            self.animating = true;
            return;
        }

        let hit = self
            .hit_regions
            .iter()
            .find(|r| lx >= r.rect.left && lx <= r.rect.right && ly >= r.rect.top && ly <= r.rect.bottom)
            .map(|r| r.action.clone());

        if let Some(act) = hit {
            match act {
                HitAction::Tab(t) => {
                    if self.active_tab != t {
                        self.active_tab = t;
                        self.tab_fade = 0.0;
                        self.mixer_view = MixerSubView::Apps;
                        self.mixer_scroll = 0;
                    }
                }
                HitAction::MediaPrev => media_svc.send(AudioCommand::MediaPrev),
                HitAction::MediaPlayPause => media_svc.send(AudioCommand::MediaPlayPause),
                HitAction::MediaNext => media_svc.send(AudioCommand::MediaNext),
                HitAction::MediaSeek(srect, dur) => {
                    let frac = ((lx - srect.left) / (srect.right - srect.left).max(1.0)).clamp(0.0, 1.0) as f64;
                    let target = frac * dur;
                    media_svc.send(AudioCommand::MediaSeek(target));
                    self.optimistic_seek = Some((target, Instant::now()));
                    self.dragging_seek = Some((srect, dur));
                    unsafe { SetCapture(self.hwnd); }
                }
                HitAction::MediaNextSession => media_svc.send(AudioCommand::MediaNextSession),
                HitAction::AppMute(pids) => media_svc.send(AudioCommand::ToggleAppMute(pids)),
                HitAction::MasterMute => media_svc.send(AudioCommand::ToggleMasterMute),
                HitAction::MicMute => media_svc.send(AudioCommand::ToggleMicMute),
                HitAction::MixerView(v) => {
                    self.mixer_view = v;
                    self.mixer_scroll = 0;
                    media_svc.send(AudioCommand::WakePoll);
                }
                HitAction::MixerScroll(dir) => {
                    if dir < 0 {
                        self.mixer_scroll = self.mixer_scroll.saturating_sub(1);
                    } else {
                        self.mixer_scroll = self.mixer_scroll.saturating_add(1);
                    }
                }
                HitAction::SelectAudioDevice(id, name, is_input) => {
                    media_svc.send(AudioCommand::SetDefaultAudioDevice(id));
                    self.mixer_view = MixerSubView::Apps;
                    self.mixer_scroll = 0;
                    let prefix = if is_input { "🎙" } else { "🔊" };
                    let short: String = name.chars().take(24).collect();
                    self.show_toast(format!("{} {}", prefix, short), [48, 209, 88]);
                }
                HitAction::AppSlider(pid, pids, srect) => {
                    let v = ((lx - srect.left) / (srect.right - srect.left).max(1.0)).clamp(0.0, 1.0);
                    let target = VolTarget::App(pid, pids.clone());
                    media_svc.send(AudioCommand::SetAppVolume(pids, v));
                    self.optimistic_vol = Some((target.key_id(), v, Instant::now()));
                    self.dragging_slider = Some((target, srect));
                    unsafe { SetCapture(self.hwnd); }
                }
                HitAction::MasterSlider(srect) => {
                    let v = ((lx - srect.left) / (srect.right - srect.left).max(1.0)).clamp(0.0, 1.0);
                    media_svc.send(AudioCommand::SetMasterVolume(v));
                    self.optimistic_vol = Some((0, v, Instant::now()));
                    self.dragging_slider = Some((VolTarget::Master, srect));
                    unsafe { SetCapture(self.hwnd); }
                }
                HitAction::MicSlider(srect) => {
                    let v = ((lx - srect.left) / (srect.right - srect.left).max(1.0)).clamp(0.0, 1.0);
                    media_svc.send(AudioCommand::SetMicVolume(v));
                    self.optimistic_vol = Some((1, v, Instant::now()));
                    self.dragging_slider = Some((VolTarget::Mic, srect));
                    unsafe { SetCapture(self.hwnd); }
                }
                HitAction::TimerPreset(m) => timer.start_minutes(m),
                HitAction::TimerDelta(d) => timer.adjust_seconds(d),
                HitAction::TimerPlayPause => timer.toggle_pause(),
                HitAction::TimerReset => timer.reset(),
                HitAction::RefreshWeather => {
                    actions.push(AppAction::RefreshNetData);
                    self.show_toast("Clima actualizado".into(), [56, 189, 248]);
                }
                HitAction::OpenSoundSettings => {
                    self.expanded = false;
                    launch_path("ms-settings:sound", "");
                }
                HitAction::ToggleKeepAwake => actions.push(AppAction::ToggleKeepAwake),
                HitAction::ToggleTaskbar => actions.push(AppAction::ToggleTaskbar),
                HitAction::ToggleWidgets => actions.push(AppAction::ToggleWidgets),
                HitAction::OpenSettings => {
                    self.expanded = false;
                    actions.push(AppAction::OpenSettings);
                }
                HitAction::OpenSpotlight => {
                    self.expanded = false;
                    actions.push(AppAction::OpenSpotlight);
                }
                HitAction::Screenshot => {
                    self.expanded = false;
                    actions.push(AppAction::Screenshot);
                }
                HitAction::LockPc => {
                    self.expanded = false;
                    actions.push(AppAction::LockPc);
                }
                HitAction::SiriListen => {
                    self.expanded = false;
                    actions.push(AppAction::TriggerSiri);
                }
                HitAction::SiriCancel => {
                    actions.push(AppAction::CancelSiri);
                }
            }
            self.dirty = true;
            self.animating = true;
        }
    }

    pub fn handle_mouse_move(&mut self, lparam: LPARAM, media_svc: &MediaAudioService) {
        let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
        if let Some((target, srect)) = self.dragging_slider.clone() {
            let v = ((lx - srect.left) / (srect.right - srect.left).max(1.0)).clamp(0.0, 1.0);
            self.optimistic_vol = Some((target.key_id(), v, Instant::now()));
            match target {
                VolTarget::App(_, pids) => media_svc.send(AudioCommand::SetAppVolume(pids, v)),
                VolTarget::Master => media_svc.send(AudioCommand::SetMasterVolume(v)),
                VolTarget::Mic => media_svc.send(AudioCommand::SetMicVolume(v)),
            }
            self.dirty = true;
        } else if let Some((srect, dur)) = self.dragging_seek {
            let frac = ((lx - srect.left) / (srect.right - srect.left).max(1.0)).clamp(0.0, 1.0) as f64;
            let target = frac * dur;
            self.optimistic_seek = Some((target, Instant::now()));
            media_svc.send(AudioCommand::MediaSeek(target));
            self.dirty = true;
        }
    }

    pub fn handle_left_up(&mut self) {
        if self.dragging_slider.is_some() || self.dragging_seek.is_some() {
            self.dragging_slider = None;
            self.dragging_seek = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }

    pub fn handle_middle_down(&mut self, media_svc: &MediaAudioService) {
        media_svc.send(AudioCommand::MediaPlayPause);
        self.dirty = true;
    }

    pub fn handle_right_up(&mut self, cfg: &AppConfig, actions: &mut Vec<AppAction>) {
        let lang = cfg.language;
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            let Ok(menu) = CreatePopupMenu() else {
                self.expanded = !self.expanded;
                self.dirty = true;
                self.animating = true;
                return;
            };
            let m_siri = wide(tr(lang, "✦ Activar «Oye Siri» (Ctrl+Alt+Space)", "✦ Activate «Hey Siri» (Ctrl+Alt+Space)"));
            let m_media = wide(tr(lang, "Música (SMTC)", "Media (SMTC)"));
            let m_mixer = wide(tr(lang, "Mixer de Audio (WASAPI)", "Audio Mixer (WASAPI)"));
            let m_timer = wide(tr(lang, "Temporizador", "Timer"));
            let m_weather = wide(tr(lang, "Clima en vivo", "Live Weather"));
            let m_sys = wide(tr(lang, "Centro de Control", "Control Center"));
            let m_toggle = wide(if self.expanded {
                tr(lang, "Contraer Isla", "Collapse Island")
            } else {
                tr(lang, "Expandir Isla", "Expand Island")
            });
            let m_pick = wide(tr(lang, "Cuentagotas de color (Ctrl+Alt+C)", "Screen Color Picker (Ctrl+Alt+C)"));
            let m_awake = wide(tr(lang, "Mantener PC despierto (Café)", "Keep PC Awake (Caffeine)"));
            let m_cfg = wide(tr(lang, "Ajustes de Aether...", "Aether Settings..."));

            let _ = AppendMenuW(menu, MF_STRING, 14, PCWSTR(m_siri.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING | if self.expanded && self.active_tab == IslandTab::Media { MF_CHECKED } else { MF_UNCHECKED }, 1, PCWSTR(m_media.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if self.expanded && self.active_tab == IslandTab::Mixer { MF_CHECKED } else { MF_UNCHECKED }, 2, PCWSTR(m_mixer.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if self.expanded && self.active_tab == IslandTab::Timer { MF_CHECKED } else { MF_UNCHECKED }, 3, PCWSTR(m_timer.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if self.expanded && self.active_tab == IslandTab::Weather { MF_CHECKED } else { MF_UNCHECKED }, 4, PCWSTR(m_weather.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if self.expanded && self.active_tab == IslandTab::System { MF_CHECKED } else { MF_UNCHECKED }, 5, PCWSTR(m_sys.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, 10, PCWSTR(m_toggle.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if self.keep_awake { MF_CHECKED } else { MF_UNCHECKED }, 13, PCWSTR(m_awake.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 12, PCWSTR(m_pick.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 11, PCWSTR(m_cfg.as_ptr()));

            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD, pt.x, pt.y, 0, self.hwnd, None);
            let _ = DestroyMenu(menu);

            match cmd.0 {
                1 => { if self.active_tab != IslandTab::Media { self.tab_fade = 0.0; } self.active_tab = IslandTab::Media; self.expanded = true; self.outside_since = None; }
                2 => { if self.active_tab != IslandTab::Mixer { self.tab_fade = 0.0; } self.active_tab = IslandTab::Mixer; self.expanded = true; self.outside_since = None; }
                3 => { if self.active_tab != IslandTab::Timer { self.tab_fade = 0.0; } self.active_tab = IslandTab::Timer; self.expanded = true; self.outside_since = None; }
                4 => { if self.active_tab != IslandTab::Weather { self.tab_fade = 0.0; } self.active_tab = IslandTab::Weather; self.expanded = true; self.outside_since = None; }
                5 => { if self.active_tab != IslandTab::System { self.tab_fade = 0.0; } self.active_tab = IslandTab::System; self.expanded = true; self.outside_since = None; }
                10 => { self.expanded = !self.expanded; self.outside_since = None; }
                11 => { self.expanded = false; actions.push(AppAction::OpenSettings); }
                12 => { self.expanded = false; actions.push(AppAction::StartColorPicker); }
                13 => { actions.push(AppAction::ToggleKeepAwake); }
                14 => { self.expanded = false; actions.push(AppAction::TriggerSiri); }
                _ => return,
            }
        }
        self.dirty = true;
        self.animating = true;
    }
}

fn draw_vector_play_pause(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    is_playing: bool,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    if is_playing {
        if let Some(b) = solid_brush(d2d, color) {
            let l = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx - 5.5, top: cy - 7.5, right: cx - 1.5, bottom: cy + 7.5 },
                radiusX: 1.5,
                radiusY: 1.5,
            };
            let r = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx + 1.5, top: cy - 7.5, right: cx + 5.5, bottom: cy + 7.5 },
                radiusX: 1.5,
                radiusY: 1.5,
            };
            unsafe {
                d2d.FillRoundedRectangle(&l, &b);
                d2d.FillRoundedRectangle(&r, &b);
            }
        }
    } else {
        draw_polygon_filled(
            gfx,
            d2d,
            &[
                D2D_POINT_2F { x: cx - 5.0, y: cy - 7.8 },
                D2D_POINT_2F { x: cx + 7.6, y: cy },
                D2D_POINT_2F { x: cx - 5.0, y: cy + 7.8 },
            ],
            color,
        );
    }
}

fn draw_vector_skip(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    is_prev: bool,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    let dir = if is_prev { -1.0 } else { 1.0 };
    // First triangle
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx - 7.5 * dir, y: cy - 5.5 },
            D2D_POINT_2F { x: cx + 0.5 * dir, y: cy },
            D2D_POINT_2F { x: cx - 7.5 * dir, y: cy + 5.5 },
        ],
        color,
    );
    // Second triangle
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx + 0.5 * dir, y: cy - 5.5 },
            D2D_POINT_2F { x: cx + 8.5 * dir, y: cy },
            D2D_POINT_2F { x: cx + 0.5 * dir, y: cy + 5.5 },
        ],
        color,
    );
    // End bar
    if let Some(b) = solid_brush(d2d, color) {
        let bx = cx + 8.5 * dir;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: bx - 1.2, top: cy - 5.5, right: bx + 1.2, bottom: cy + 5.5 },
            radiusX: 1.0,
            radiusY: 1.0,
        };
        unsafe { d2d.FillRoundedRectangle(&rr, &b); }
    }
}

fn draw_vector_speaker(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    muted: bool,
) {
    let col = if muted { rgba(255, 86, 86, 0.96) } else { rgba(255, 255, 255, 0.92) };
    if let Some(b) = solid_brush(d2d, col) {
        unsafe {
            d2d.FillRectangle(
                &D2D_RECT_F { left: cx - 5.5, top: cy - 2.3, right: cx - 2.0, bottom: cy + 2.3 },
                &b,
            );
            d2d.DrawLine(D2D_POINT_2F { x: cx - 2.0, y: cy - 2.3 }, D2D_POINT_2F { x: cx + 1.6, y: cy - 5.0 }, &b, 1.6, None);
            d2d.DrawLine(D2D_POINT_2F { x: cx - 2.0, y: cy + 2.3 }, D2D_POINT_2F { x: cx + 1.6, y: cy + 5.0 }, &b, 1.6, None);
            d2d.DrawLine(D2D_POINT_2F { x: cx + 1.6, y: cy - 5.0 }, D2D_POINT_2F { x: cx + 1.6, y: cy + 5.0 }, &b, 1.6, None);
            if muted {
                d2d.DrawLine(D2D_POINT_2F { x: cx + 3.6, y: cy - 2.6 }, D2D_POINT_2F { x: cx + 7.6, y: cy + 2.6 }, &b, 1.5, None);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 7.6, y: cy - 2.6 }, D2D_POINT_2F { x: cx + 3.6, y: cy + 2.6 }, &b, 1.5, None);
            } else {
                d2d.DrawLine(D2D_POINT_2F { x: cx + 4.0, y: cy - 2.4 }, D2D_POINT_2F { x: cx + 4.0, y: cy + 2.4 }, &b, 1.4, None);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 6.4, y: cy - 4.2 }, D2D_POINT_2F { x: cx + 6.4, y: cy + 4.2 }, &b, 1.4, None);
            }
        }
    }
}

fn draw_pill_btn(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    label: &str,
    bg: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    fg: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    font_size: f32,
) {
    let h = rect.bottom - rect.top;
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: (h * 0.45).min(12.0),
        radiusY: (h * 0.45).min(12.0),
    };
    if let Some(b) = solid_brush(d2d, bg) {
        unsafe { d2d.FillRoundedRectangle(&rr, &b); }
    }
    draw_text_center(gfx, d2d, label, rect, font_size, weight_semibold(), fg);
}

fn draw_volume_bar(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    vol: f32,
    muted: bool,
    fill_color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    hovered: bool,
) {
    let h = rect.bottom - rect.top;
    let r = h * 0.5;
    if let Some(track) = solid_brush(d2d, rgba(255, 255, 255, if hovered { 0.20 } else { 0.14 })) {
        let trr = D2D1_ROUNDED_RECT { rect, radiusX: r, radiusY: r };
        unsafe { d2d.FillRoundedRectangle(&trr, &track); }
    }
    let frac = if muted { 0.0 } else { vol.clamp(0.0, 1.0) };
    let w = (rect.right - rect.left) * frac;
    if w > 2.0 {
        if let Some(fill) = solid_brush(d2d, fill_color) {
            let frr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { right: rect.left + w.max(h), ..rect },
                radiusX: r,
                radiusY: r,
            };
            unsafe { d2d.FillRoundedRectangle(&frr, &fill); }
        }
    }
    if hovered {
        let kx = (rect.left + w).clamp(rect.left + 4.0, rect.right - 4.0);
        if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: kx, y: (rect.top + rect.bottom) * 0.5 },
                        radiusX: 5.8,
                        radiusY: 5.8,
                    },
                    &kb,
                );
            }
        }
    }
}

unsafe extern "system" fn island_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL => {
            crate::dispatch_island_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
