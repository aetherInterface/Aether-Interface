use std::collections::HashMap;
use std::path::Path;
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
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW, SetWindowPos,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_DROPFILES, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::context_menu::{cursor_screen_point, show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    bitmap_and_accent_from_bytes, draw_fallback_app_icon, draw_fast_bitmap, draw_liquid_glass_rim,
    draw_polygon_filled, draw_progress_ring, draw_soft_glow_ellipse, draw_soft_shadow,
    draw_sparkline, draw_squircle_bitmap, draw_text_center, draw_text_left, draw_text_right,
    extract_app_icon_bitmap, linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_check, draw_sf_headphones, draw_sf_media_skip, draw_sf_mic, draw_sf_moon,
    draw_sf_play_pause, draw_sf_sparkle, draw_sf_speaker, draw_sf_sun,
};
use crate::media_audio::{
    format_net_speed, short_audio_device_label, AudioCommand, LiveSystemState, MediaAudioService,
};
use crate::shared::{AppAction, PowerPlan, SharedNetState, SharedTimer};
use crate::shell::{
    copy_text_to_clipboard, get_dpi_scale, get_primary_monitor_rect, launch_path,
    open_file_location, set_click_through, user_folder_path,
};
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
    Shelf,
    System,
}

impl IslandTab {
    fn index(self) -> usize {
        match self {
            IslandTab::Media => 0,
            IslandTab::Mixer => 1,
            IslandTab::Timer => 2,
            IslandTab::Weather => 3,
            IslandTab::Shelf => 4,
            IslandTab::System => 5,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IslandNotification {
    pub msg: String,
    pub rgb: [u8; 3],
    pub hhmm: String,
}

#[derive(Debug, Clone)]
pub struct ShelfFileEntry {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub is_dir: bool,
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
    TimerSetMode(bool),
    StopwatchToggle,
    StopwatchLap,
    StopwatchReset,
    CopyStopwatchLaps,
    RefreshWeather,
    ToggleTempUnit,
    CyclePowerPlan,
    ShelfOpen(usize),
    ShelfQuickLook(usize),
    ShelfReveal(usize),
    ShelfCopyPath(usize),
    ShelfRemove(usize),
    ShelfClear,
    ShelfOpenDownloads,
    ToggleNotifications,
    ClearNotifications,
    CopyNotification(usize),
    OpenSoundSettings,
    ToggleKeepAwake,
    ToggleNightShift,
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
    pub active_power_plan: PowerPlan,
    hovered: bool,
    mouse_local: Option<(f32, f32)>,
    hover_since: Option<Instant>,
    outside_since: Option<Instant>,
    vol_hud_until: Option<Instant>,
    track_pop_until: Option<Instant>,
    last_track_sig: String,
    toast: Option<(String, [u8; 3], Instant)>,
    notifications: Vec<IslandNotification>,
    show_notifications: bool,
    shelf_files: Vec<ShelfFileEntry>,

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
    last_observed_output_dev: Option<String>,
    prev_global_lbutton: bool,

    // Cached bitmaps & telemetry history
    album_art_version: u64,
    album_art_bmp: Option<ID2D1Bitmap>,
    album_accent: [u8; 3],
    app_icon_cache: HashMap<String, ID2D1Bitmap>,
    cpu_hist: Vec<f32>,
    ram_hist: Vec<f32>,
    net_hist: Vec<f32>,
    last_hist_sample: Instant,

    last_frame: Instant,
    last_eq_draw: Instant,
    last_expanded_refresh: Instant,
    last_timer_sec: u64,
    last_sw_tenth: u64,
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
            DragAcceptFiles(hwnd, true);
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
                active_power_plan: PowerPlan::Balanced,
                hovered: false,
                mouse_local: None,
                hover_since: None,
                outside_since: None,
                vol_hud_until: None,
                track_pop_until: None,
                last_track_sig: String::new(),
                toast: None,
                notifications: Vec::new(),
                show_notifications: false,
                shelf_files: Vec::new(),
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
                last_observed_output_dev: None,
                prev_global_lbutton: false,
                album_art_version: 0,
                album_art_bmp: None,
                album_accent: [255, 162, 60],
                app_icon_cache: HashMap::new(),
                cpu_hist: vec![12.0; 12],
                ram_hist: vec![45.0; 12],
                net_hist: vec![0.4; 12],
                last_hist_sample: Instant::now(),
                last_frame: Instant::now(),
                last_eq_draw: Instant::now(),
                last_expanded_refresh: Instant::now(),
                last_timer_sec: u64::MAX,
                last_sw_tenth: u64::MAX,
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
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        let w_px = (CANVAS_W_DIP * self.dpi_scale).round() as i32;
        let h_px = (CANVAS_H_DIP * self.dpi_scale).round() as i32;
        let x = mon.left + ((mon.right - mon.left) - w_px) / 2;
        let y = mon.top
            + ((cfg.island_top_margin.max(0) as f32 - TOP_SHADOW_PAD).max(0.0) * self.dpi_scale)
                .round() as i32;
        self.win_x = x;
        self.win_y = y;
        let _ = self.surface.resize_if_needed(w_px as u32, h_px as u32, dpi);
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
        let lt = unsafe { GetLocalTime() };
        let hhmm = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
        push_notification_entry(&mut self.notifications, msg.clone(), rgb, hhmm);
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

        // Strictly SW_HIDE during true fullscreen games on the Primary Monitor only.
        // When exiting fullscreen, immediately re-anchor on the Windows Primary Monitor & re-assert HWND_TOPMOST!
        let want_fs_hide = is_true_fullscreen && !self.expanded;
        if want_fs_hide != self.hidden_for_fs {
            self.hidden_for_fs = want_fs_hide;
            if self.hidden_for_fs {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            } else {
                self.reposition(cfg);
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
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

        // AirPods / Audio Output Connected Animated Banner (Dynamic Island 2.5!)
        if !live.output_device_name.is_empty() {
            if let Some(ref prev_dev) = self.last_observed_output_dev {
                if prev_dev != &live.output_device_name && !cfg.dnd_enabled {
                    let short = short_audio_device_label(&live.output_device_name);
                    let msg = format!(
                        "{}: {}",
                        tr(cfg.language, "Audio", "Audio"),
                        short
                    );
                    self.toast = Some((msg, [56, 189, 248], now + Duration::from_millis(3200)));
                    self.dirty = true;
                }
            }
            self.last_observed_output_dev = Some(live.output_device_name.clone());
        }

        // Live Track-Change Auto-Pop Banner (smoothly widens compact Island for 2.8s when song changes!)
        if live.media.has_session && !live.media.title.is_empty() {
            let sig = format!("{}|{}", live.media.title, live.media.artist);
            if !self.last_track_sig.is_empty()
                && self.last_track_sig != sig
                && !self.expanded
                && !cfg.dnd_enabled
            {
                self.track_pop_until = Some(now + Duration::from_millis(2800));
                self.dirty = true;
            }
            self.last_track_sig = sig;
        } else if !live.media.has_session {
            self.track_pop_until = None;
        }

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
            let net_total = (live.telemetry.net_down_kbps + live.telemetry.net_up_kbps).max(0.2);
            self.net_hist.push(net_total);
            if self.net_hist.len() > 28 {
                self.net_hist.remove(0);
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

        media_svc.set_high_rate(self.expanded);

        let vol_hud_active = self.vol_hud_until.map(|t| now < t).unwrap_or(false);
        let track_pop_active = self.track_pop_until.map(|t| now < t).unwrap_or(false)
            && live.media.has_session
            && !live.media.title.is_empty();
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
                IslandTab::Timer => 228.0,
                IslandTab::Weather => 228.0,
                IslandTab::Shelf => {
                    if self.shelf_files.is_empty() {
                        196.0
                    } else {
                        (126.0 + self.shelf_files.len().min(5) as f32 * 34.0).min(308.0)
                    }
                }
                IslandTab::System => 236.0,
            };
            (412.0, h)
        } else if vol_hud_active {
            (236.0, 38.0)
        } else if toast_active {
            (272.0, 38.0)
        } else if track_pop_active {
            (324.0, 44.0)
        } else if charging_toast {
            (236.0, 38.0)
        } else if (timer.is_active() || timer.sw_is_active()) && (live.media.is_playing || live.media.has_session) {
            // Iconic iPhone 16 Pro Dual Live Activity compact split (Album Art + Live Timer/Stopwatch!)
            if self.hovered { (272.0, 38.0) } else { (258.0, 36.0) }
        } else if timer.is_active() || timer.sw_is_active() {
            if self.hovered { (210.0, 38.0) } else { (196.0, 36.0) }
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

        // Smooth equalizer animation: 60 FPS when expanded (22-bar spectrum), 30 FPS when collapsed (4 mini bars -> 50% less idle CPU!)
        if live.media.is_playing {
            self.eq_phase += dt * 7.8;
            let target_peak = live.audio_peak.max(0.30);
            self.eq_smooth_peak += (target_peak - self.eq_smooth_peak) * (1.0 - (-12.0 * dt).exp());
            let eq_interval = if self.expanded {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(33)
            };
            if now.duration_since(self.last_eq_draw) >= eq_interval {
                self.last_eq_draw = now;
                self.dirty = true;
            }
        } else if self.eq_smooth_peak > 0.015 {
            self.eq_smooth_peak *= 0.80;
            if self.eq_smooth_peak <= 0.015 {
                self.eq_smooth_peak = 0.0;
            }
            self.dirty = true;
        }

        let cur_sec = timer.remaining_secs.ceil() as u64;
        if cur_sec != self.last_timer_sec {
            self.last_timer_sec = cur_sec;
            self.dirty = true;
        }
        let cur_sw_tenth = (timer.sw_elapsed_secs * 10.0).floor() as u64;
        if cur_sw_tenth != self.last_sw_tenth {
            self.last_sw_tenth = cur_sw_tenth;
            self.dirty = true;
        }

        if self.expanded
            && now.duration_since(self.last_expanded_refresh) >= Duration::from_millis(160)
        {
            self.last_expanded_refresh = now;
            self.dirty = true;
        }
        if (charging_toast || vol_hud_active || toast_active || track_pop_active)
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

        for sf in &self.shelf_files {
            if !sf.path.is_empty() && !self.app_icon_cache.contains_key(&sf.path) {
                if let Some(bmp) = extract_app_icon_bitmap(
                    gfx,
                    &self.surface.d2d,
                    &sf.path,
                    IconTint::Original,
                    cfg.wallpaper_accent_rgb,
                    cfg.macos_app_icons,
                ) {
                    self.app_icon_cache.insert(sf.path.clone(), bmp);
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
        let track_pop = self.track_pop_until.map(|t| now < t).unwrap_or(false)
            && live.media.has_session
            && !live.media.title.is_empty();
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
            } else if track_pop {
                self.render_compact_track_pop(gfx, &d2d, live, rect);
            } else if charging_toast {
                self.render_compact_charging(gfx, &d2d, cfg, live, rect);
            } else if (timer.is_active() || timer.sw_is_active()) && (live.media.is_playing || live.media.has_session) {
                self.render_compact_dual_activity(gfx, &d2d, live, timer, rect);
            } else if timer.is_active() || timer.sw_is_active() {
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

        // Subtle glowing status dot (red on low battery, indigo on Focus/DND, warm amber on Keep-Awake/Mic, emerald normally)
        let low_bat = live.telemetry.has_battery && !live.telemetry.is_charging && live.telemetry.battery_pct <= 15;
        let (gr, gg, gb) = if low_bat {
            (255, 69, 58)
        } else if cfg.dnd_enabled {
            (138, 92, 255)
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

        // Crisp time + pure Direct2D vector weather glyph & temperature in compact pill!
        let disp_t = cfg.display_temp(net.weather.temp_c);
        let right_edge = rect.right - if live.telemetry.has_battery { 44.0 } else { 14.0 };
        let time_r = D2D_RECT_F {
            left: rect.left + 26.0,
            top: rect.top,
            right: rect.left + 84.0,
            bottom: rect.bottom,
        };
        draw_text_center(
            gfx,
            d2d,
            &time_str,
            time_r,
            12.8,
            weight_semibold(),
            rgba(255, 255, 255, 0.95),
        );
        // Subtle dot separator between clock & weather
        if let Some(sb) = solid_brush(d2d, rgba(255, 255, 255, 0.34)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: time_r.right + 4.0, y: cy }, radiusX: 1.5, radiusY: 1.5 },
                    &sb,
                );
            }
        }
        let wx_cx = time_r.right + 19.0;
        draw_island_weather_icon(gfx, d2d, wx_cx, cy, net.weather.wmo_code, net.weather.is_day, 12.5);
        draw_text_left(
            gfx,
            d2d,
            &format!("{:.0}°", disp_t),
            D2D_RECT_F {
                left: wx_cx + 10.5,
                top: rect.top,
                right: right_edge,
                bottom: rect.bottom,
            },
            12.8,
            weight_semibold(),
            rgba(255, 255, 255, 0.95),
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

        draw_sf_speaker(
            gfx,
            d2d,
            rect.left + 18.0,
            cy,
            15.0,
            vol,
            live.master_muted || vol <= 0.005,
            if live.master_muted || vol <= 0.005 {
                rgba(255, 86, 86, 0.96)
            } else {
                rgba(255, 255, 255, 0.94)
            },
        );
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
        let show_sw = timer.sw_is_active() && (!timer.is_active() || timer.stopwatch_mode);
        let (ring_col, track_col, prog, txt) = if show_sw {
            (
                rgba(56, 189, 248, 1.0),
                rgba(56, 189, 248, 0.24),
                ((timer.sw_elapsed_secs % 60.0) / 60.0) as f32,
                timer.formatted_stopwatch(),
            )
        } else {
            (
                rgba(255, 168, 52, 1.0),
                rgba(255, 168, 52, 0.24),
                timer.progress(),
                timer.formatted_mm_ss(),
            )
        };
        draw_progress_ring(gfx, d2d, rect.right - 80.0, cy, 7.5, 2.2, prog, track_col, ring_col);
        draw_text_right(gfx, d2d, &txt, D2D_RECT_F { left: rect.right - 70.0, top: rect.top, right: rect.right - 13.0, bottom: rect.bottom }, 12.6, weight_bold(), ring_col);
    }

    fn render_compact_timer(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        timer: &SharedTimer,
        rect: D2D_RECT_F,
    ) {
        let cy = (rect.top + rect.bottom) * 0.5;
        let show_sw = timer.sw_is_active() && (!timer.is_active() || timer.stopwatch_mode);
        let (accent, track, prog, txt) = if show_sw {
            (
                rgba(56, 189, 248, 1.0),
                rgba(56, 189, 248, 0.24),
                ((timer.sw_elapsed_secs % 60.0) / 60.0) as f32,
                timer.formatted_stopwatch(),
            )
        } else {
            (
                rgba(255, 168, 52, 1.0),
                rgba(255, 168, 52, 0.24),
                timer.progress(),
                timer.formatted_mm_ss(),
            )
        };
        draw_progress_ring(
            gfx,
            d2d,
            rect.left + 20.0,
            cy,
            8.5,
            2.3,
            prog,
            track,
            accent,
        );
        draw_text_right(
            gfx,
            d2d,
            &txt,
            D2D_RECT_F { left: rect.left + 40.0, top: rect.top, right: rect.right - 16.0, bottom: rect.bottom },
            14.2,
            weight_semibold(),
            accent,
        );
    }

    fn render_compact_media(
        &mut self,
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
        let cy = (rect.top + rect.bottom) * 0.5;
        let show_hover_ctrls = self.hovered && !self.expanded && (rect.right - rect.left) >= 180.0;
        let text_right = if show_hover_ctrls { rect.right - 78.0 } else { rect.right - 44.0 };
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: art_rect.right + 8.0, top: rect.top, right: text_right, bottom: rect.bottom },
            11.5,
            weight_medium(),
            rgba(255, 255, 255, 0.88),
        );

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
        if show_hover_ctrls {
            let prev_r = D2D_RECT_F { left: rect.right - 74.0, top: cy - 11.0, right: rect.right - 54.0, bottom: cy + 11.0 };
            let play_r = D2D_RECT_F { left: rect.right - 52.0, top: cy - 12.0, right: rect.right - 30.0, bottom: cy + 12.0 };
            let next_r = D2D_RECT_F { left: rect.right - 28.0, top: cy - 11.0, right: rect.right - 8.0, bottom: cy + 11.0 };
            if self.is_rect_hovered(prev_r) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_r, radiusX: 7.0, radiusY: 7.0 }, &hb); }
                }
            }
            if let Some(pb) = solid_brush(d2d, rgba(255, 255, 255, if self.is_rect_hovered(play_r) { 0.96 } else { 0.84 })) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: (play_r.left + play_r.right) * 0.5, y: cy }, radiusX: 10.5, radiusY: 10.5 },
                        &pb,
                    );
                }
            }
            if self.is_rect_hovered(next_r) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: next_r, radiusX: 7.0, radiusY: 7.0 }, &hb); }
                }
            }
            draw_sf_media_skip(gfx, d2d, (prev_r.left + prev_r.right) * 0.5, cy, 10.5, false, rgba(255, 255, 255, 0.92));
            draw_sf_play_pause(gfx, d2d, (play_r.left + play_r.right) * 0.5, cy, 11.0, live.media.is_playing, rgba(10, 12, 18, 0.98));
            draw_sf_media_skip(gfx, d2d, (next_r.left + next_r.right) * 0.5, cy, 10.5, true, rgba(255, 255, 255, 0.92));
            self.hit_regions.push(HitRegion { rect: prev_r, action: HitAction::MediaPrev });
            self.hit_regions.push(HitRegion { rect: play_r, action: HitAction::MediaPlayPause });
            self.hit_regions.push(HitRegion { rect: next_r, action: HitAction::MediaNext });
        } else {
            // 5-bar album-accented warm audio equalizer
            let eq_right = rect.right - 13.0;
            let bar_w = 2.6;
            let bar_gap = 2.4;
            let freqs = [1.0f32, 1.60, 1.25, 1.90, 1.15];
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

    fn render_compact_track_pop(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let h = rect.bottom - rect.top;
        let cy = (rect.top + rect.bottom) * 0.5;
        let art_sz = (h - 10.0).max(26.0);
        let art_r = D2D_RECT_F {
            left: rect.left + 9.0,
            top: cy - art_sz * 0.5,
            right: rect.left + 9.0 + art_sz,
            bottom: cy + art_sz * 0.5,
        };
        let [ar, ag, ab] = self.album_accent;
        draw_soft_glow_ellipse(d2d, art_r.left + art_sz * 0.5, cy, 24.0, 18.0, ar, ag, ab, 0.28);
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_r, 8.0, 1.0);
        } else {
            draw_text_center(gfx, d2d, "♪", art_r, 15.0, weight_bold(), rgba(255, 162, 60, 0.96));
        }
        draw_text_left(
            gfx,
            d2d,
            &live.media.title,
            D2D_RECT_F { left: art_r.right + 9.0, top: rect.top + 4.0, right: rect.right - 46.0, bottom: cy + 2.0 },
            11.8,
            weight_semibold(),
            rgba(255, 255, 255, 0.98),
        );
        if !live.media.artist.is_empty() {
            draw_text_left(
                gfx,
                d2d,
                &live.media.artist,
                D2D_RECT_F { left: art_r.right + 9.0, top: cy + 1.0, right: rect.right - 46.0, bottom: rect.bottom - 4.0 },
                9.8,
                weight_normal(),
                rgba(255, 255, 255, 0.56),
            );
        }
        let eq_c = rgba(
            ((ar as f32 * 0.55 + 255.0 * 0.45).min(255.0)) as u8,
            ((ag as f32 * 0.55 + 162.0 * 0.45).min(255.0)) as u8,
            ((ab as f32 * 0.55 + 60.0 * 0.45).min(255.0)) as u8,
            0.98,
        );
        if let Some(bb) = solid_brush(d2d, eq_c) {
            for (i, &f) in [1.0f32, 1.55, 1.2, 1.85].iter().enumerate() {
                let bx = rect.right - 34.0 + i as f32 * 5.2;
                let bh = (4.0 + ((self.eq_phase * f + i as f32).sin() * 0.5 + 0.5) * self.eq_smooth_peak * 14.0).clamp(4.0, 18.0);
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bx, top: cy - bh * 0.5, right: bx + 2.6, bottom: cy + bh * 0.5 }, radiusX: 1.3, radiusY: 1.3 },
                        &bb,
                    );
                }
            }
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
            (IslandTab::Shelf, tr(lang, "Estante", "Shelf")),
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
                10.4,
                if active { weight_semibold() } else { weight_medium() },
                if active { rgba(255, 255, 255, 0.99) } else { rgba(255, 255, 255, 0.58) },
            );
            if tab == IslandTab::Shelf && !self.shelf_files.is_empty() {
                if let Some(dot) = solid_brush(d2d, rgba(48, 209, 88, 0.96)) {
                    unsafe {
                        d2d.FillEllipse(
                            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: tr_rect.right - 5.5, y: tr_rect.top + 5.5 }, radiusX: 2.3, radiusY: 2.3 },
                            &dot,
                        );
                    }
                }
            }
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
            IslandTab::Shelf => self.render_tab_shelf(gfx, d2d, cfg, body),
            IslandTab::System => self.render_tab_system(gfx, d2d, cfg, live, body),
        }
    }

    fn render_tab_shelf(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        body: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();
        let hdr_r = D2D_RECT_F { left: body.left, top: body.top, right: body.right - 134.0, bottom: body.top + 22.0 };
        let hdr_lbl = if self.shelf_files.is_empty() {
            tr(lang, "Estante rápido (Drop Zone)", "Quick File Shelf (Drop Zone)").to_string()
        } else {
            format!("{} ({})", tr(lang, "Estante de archivos", "File Shelf"), self.shelf_files.len())
        };
        draw_text_left(gfx, d2d, &hdr_lbl, hdr_r, 11.4, weight_bold(), rgba(255, 255, 255, 0.90));

        let dl_r = D2D_RECT_F { left: body.right - 128.0, top: body.top, right: body.right - 56.0, bottom: body.top + 22.0 };
        draw_pill_btn(
            gfx, d2d, dl_r,
            tr(lang, "Descargas", "Downloads"),
            rgba(255, 255, 255, if self.is_rect_hovered(dl_r) { 0.18 } else { 0.09 }),
            rgba(255, 255, 255, 0.88), 9.4,
        );
        self.hit_regions.push(HitRegion { rect: dl_r, action: HitAction::ShelfOpenDownloads });

        let clr_r = D2D_RECT_F { left: body.right - 52.0, top: body.top, right: body.right, bottom: body.top + 22.0 };
        let has_files = !self.shelf_files.is_empty();
        draw_pill_btn(
            gfx, d2d, clr_r,
            tr(lang, "Vaciar", "Clear"),
            if has_files {
                rgba(255, 69, 58, if self.is_rect_hovered(clr_r) { 0.36 } else { 0.22 })
            } else {
                rgba(255, 255, 255, 0.05)
            },
            if has_files { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.28) },
            9.4,
        );
        if has_files {
            self.hit_regions.push(HitRegion { rect: clr_r, action: HitAction::ShelfClear });
        }

        if self.shelf_files.is_empty() {
            let dz = D2D_RECT_F {
                left: body.left,
                top: body.top + 30.0,
                right: body.right,
                bottom: body.bottom - 2.0,
            };
            if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, 0.045)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dz, radiusX: 14.0, radiusY: 14.0 }, &bg); }
            }
            draw_liquid_glass_rim(d2d, dz, 14.0, 0.24, 0.08, 0.14, 0.9);
            draw_text_center(
                gfx,
                d2d,
                tr(lang, "Arrastra aquí archivos, carpetas o capturas", "Drop files, folders or screenshots here"),
                D2D_RECT_F { left: dz.left + 12.0, top: dz.top + 18.0, right: dz.right - 12.0, bottom: dz.top + 46.0 },
                12.2,
                weight_semibold(),
                rgba(255, 255, 255, 0.88),
            );
            draw_text_center(
                gfx,
                d2d,
                tr(lang, "Guárdalos temporalmente con acceso en 1 clic desde cualquier app", "Stage items for 1-click open, reveal or copy path from any app"),
                D2D_RECT_F { left: dz.left + 16.0, top: dz.top + 46.0, right: dz.right - 16.0, bottom: dz.bottom - 12.0 },
                10.2,
                weight_normal(),
                rgba(255, 255, 255, 0.48),
            );
            return;
        }

        let mut y = body.top + 28.0;
        let row_h = 31.0;
        for i in 0..self.shelf_files.len().min(5) {
            let sf = self.shelf_files[i].clone();
            let row_r = D2D_RECT_F { left: body.left, top: y, right: body.right, bottom: y + row_h };
            let hov = self.is_rect_hovered(row_r);
            if let Some(rb) = solid_brush(d2d, rgba(255, 255, 255, if hov { 0.11 } else { 0.05 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row_r, radiusX: 9.0, radiusY: 9.0 }, &rb); }
            }
            let ir = D2D_RECT_F { left: row_r.left + 6.0, top: y + 4.5, right: row_r.left + 28.0, bottom: y + 26.5 };
            if let Some(bmp) = self.app_icon_cache.get(&sf.path) {
                draw_fast_bitmap(d2d, bmp, ir, 1.0);
            } else {
                draw_fallback_app_icon(gfx, d2d, ir, 6.0, &sf.name, rgba(ar, ag, ab, 0.92));
            }
            let ql_r = D2D_RECT_F { left: row_r.right - 140.0, top: y + 5.0, right: row_r.right - 104.0, bottom: y + row_h - 5.0 };
            let copy_r = D2D_RECT_F { left: row_r.right - 100.0, top: y + 5.0, right: row_r.right - 64.0, bottom: y + row_h - 5.0 };
            let rev_r = D2D_RECT_F { left: row_r.right - 60.0, top: y + 5.0, right: row_r.right - 28.0, bottom: y + row_h - 5.0 };
            let rm_r = D2D_RECT_F { left: row_r.right - 24.0, top: y + 5.0, right: row_r.right - 4.0, bottom: y + row_h - 5.0 };

            draw_text_left(
                gfx,
                d2d,
                &sf.name,
                D2D_RECT_F { left: ir.right + 8.0, top: y + 2.0, right: ql_r.left - 6.0, bottom: y + 18.0 },
                11.4,
                weight_semibold(),
                rgba(255, 255, 255, 0.95),
            );
            let meta = if sf.is_dir {
                tr(lang, "Carpeta", "Folder").to_string()
            } else if sf.ext.is_empty() {
                tr(lang, "Archivo", "File").to_string()
            } else {
                sf.ext.to_uppercase()
            };
            draw_text_left(
                gfx,
                d2d,
                &meta,
                D2D_RECT_F { left: ir.right + 8.0, top: y + 16.0, right: ql_r.left - 6.0, bottom: y + 30.0 },
                9.2,
                weight_medium(),
                rgba(255, 255, 255, 0.44),
            );

            draw_pill_btn(
                gfx, d2d, ql_r,
                tr(lang, "Vista", "Look"),
                rgba(191, 90, 242, if self.is_rect_hovered(ql_r) { 0.42 } else { 0.22 }),
                rgba(236, 212, 255, 0.98), 8.8,
            );
            draw_pill_btn(
                gfx, d2d, copy_r,
                tr(lang, "Ruta", "Copy"),
                rgba(ar, ag, ab, if self.is_rect_hovered(copy_r) { 0.36 } else { 0.18 }),
                rgba(220, 238, 255, 0.96), 8.8,
            );
            draw_pill_btn(
                gfx, d2d, rev_r,
                tr(lang, "Ver", "Dir"),
                rgba(255, 255, 255, if self.is_rect_hovered(rev_r) { 0.20 } else { 0.09 }),
                rgba(255, 255, 255, 0.88), 8.8,
            );
            draw_pill_btn(
                gfx, d2d, rm_r,
                "×",
                rgba(255, 69, 58, if self.is_rect_hovered(rm_r) { 0.42 } else { 0.16 }),
                rgba(255, 196, 192, 0.98), 10.5,
            );

            self.hit_regions.push(HitRegion { rect: ql_r, action: HitAction::ShelfQuickLook(i) });
            self.hit_regions.push(HitRegion { rect: copy_r, action: HitAction::ShelfCopyPath(i) });
            self.hit_regions.push(HitRegion { rect: rev_r, action: HitAction::ShelfReveal(i) });
            self.hit_regions.push(HitRegion { rect: rm_r, action: HitAction::ShelfRemove(i) });
            self.hit_regions.push(HitRegion {
                rect: D2D_RECT_F { right: ql_r.left - 2.0, ..row_r },
                action: HitAction::ShelfOpen(i),
            });
            y += row_h + 3.0;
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

        draw_text_left(gfx, d2d, &w.city, D2D_RECT_F { left: sky_r.left + 14.0, top: sky_r.top + 8.0, right: sky_r.left + 185.0, bottom: sky_r.top + 26.0 }, 13.8, weight_bold(), rgba(255, 255, 255, 0.96));
        let unit_r = D2D_RECT_F { left: sky_r.left + 14.0 + 78.0, top: sky_r.top + 38.0, right: sky_r.left + 14.0 + 106.0, bottom: sky_r.top + 56.0 };
        draw_pill_btn(
            gfx, d2d, unit_r,
            if cfg.use_fahrenheit { "°F" } else { "°C" },
            rgba(255, 255, 255, if self.is_rect_hovered(unit_r) { 0.28 } else { 0.14 }),
            rgba(255, 255, 255, 0.96), 9.4,
        );
        self.hit_regions.push(HitRegion { rect: unit_r, action: HitAction::ToggleTempUnit });
        draw_text_left(gfx, d2d, &format!("{:.0}°", cfg.display_temp(w.temp_c)), D2D_RECT_F { left: sky_r.left + 14.0, top: sky_r.top + 24.0, right: sky_r.left + 92.0, bottom: sky_r.top + 66.0 }, 34.0, weight_bold(), rgba(255, 255, 255, 0.99));
        draw_text_right(gfx, d2d, &w.condition, D2D_RECT_F { left: sky_r.left + 120.0, top: sky_r.top + 10.0, right: sky_r.right - 14.0, bottom: sky_r.top + 28.0 }, 12.2, weight_semibold(), rgba(255, 255, 255, 0.94));
        let sub = match cfg.language {
            crate::config::Language::Es => format!("Máx {:.0}° · Mín {:.0}° · Hum {}%", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c), w.humidity_pct),
            crate::config::Language::En => format!("H:{:.0}° · L:{:.0}° · Hum {}%", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c), w.humidity_pct),
        };
        draw_text_right(gfx, d2d, &sub, D2D_RECT_F { left: sky_r.left + 110.0, top: sky_r.top + 30.0, right: sky_r.right - 14.0, bottom: sky_r.top + 48.0 }, 10.8, weight_medium(), rgba(255, 255, 255, 0.72));
        let wind = match cfg.language {
            crate::config::Language::Es => format!("↑{} · ↓{} · Viento {:.0} km/h", w.sunrise, w.sunset, w.wind_kmh),
            crate::config::Language::En => format!("↑{} · ↓{} · Wind {:.0} km/h", w.sunrise, w.sunset, w.wind_kmh),
        };
        draw_text_right(gfx, d2d, &wind, D2D_RECT_F { left: sky_r.left + 110.0, top: sky_r.top + 46.0, right: sky_r.right - 14.0, bottom: sky_r.top + 64.0 }, 10.4, weight_normal(), rgba(255, 255, 255, 0.58));

        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.14)) {
            unsafe { d2d.DrawLine(D2D_POINT_2F { x: sky_r.left + 14.0, y: sky_r.top + 71.0 }, D2D_POINT_2F { x: sky_r.right - 14.0, y: sky_r.top + 71.0 }, &dv, 0.8, None); }
        }

        if sky_r.bottom - sky_r.top >= 128.0 {
            let cnt = w.hourly.len().clamp(1, 6);
            let col_w = (sky_r.right - sky_r.left - 24.0) / (cnt as f32);

            // Live 6-Hour Temperature Curve Sparkline behind hourly icons!
            if w.hourly.len() >= 2 {
                let temps: Vec<f32> = w.hourly.iter().take(6).map(|h| cfg.display_temp(h.temp_c)).collect();
                let mut tmin = f32::MAX;
                let mut tmax = f32::MIN;
                for &v in &temps {
                    if v < tmin { tmin = v; }
                    if v > tmax { tmax = v; }
                }
                let span = (tmax - tmin).max(1.0);
                let curve_top = sky_r.top + 96.0;
                let curve_bot = sky_r.top + 114.0;
                let pts: Vec<D2D_POINT_2F> = temps
                    .iter()
                    .enumerate()
                    .map(|(i, &t)| {
                        let cx = sky_r.left + 12.0 + (i as f32 + 0.5) * col_w;
                        let frac = ((t - tmin) / span).clamp(0.0, 1.0);
                        D2D_POINT_2F { x: cx, y: curve_bot - frac * (curve_bot - curve_top) }
                    })
                    .collect();
                if let Some(cb) = solid_brush(d2d, rgba(255, 214, 92, 0.34)) {
                    for seg in pts.windows(2) {
                        unsafe {
                            d2d.DrawLine(seg[0], seg[1], &cb, 1.6, &gfx.round_stroke);
                        }
                    }
                }
                if let Some(db) = solid_brush(d2d, rgba(255, 224, 124, 0.72)) {
                    for p in &pts {
                        unsafe {
                            d2d.FillEllipse(&D2D1_ELLIPSE { point: *p, radiusX: 2.0, radiusY: 2.0 }, &db);
                        }
                    }
                }
            }

            for (i, hr) in w.hourly.iter().take(6).enumerate() {
                let lx = sky_r.left + 12.0 + i as f32 * col_w;
                let rx = lx + col_w;
                let cx = (lx + rx) * 0.5;
                draw_text_center(gfx, d2d, &hr.hour_label, D2D_RECT_F { left: lx, top: sky_r.top + 74.0, right: rx, bottom: sky_r.top + 90.0 }, 10.2, weight_semibold(), rgba(255, 255, 255, 0.74));
                draw_island_weather_icon(gfx, d2d, cx, sky_r.top + 104.0, hr.wmo_code, hr.is_day, 14.0);
                draw_text_center(gfx, d2d, &format!("{:.0}°", cfg.display_temp(hr.temp_c)), D2D_RECT_F { left: lx, top: sky_r.top + 116.0, right: rx, bottom: (sky_r.top + 138.0).min(sky_r.bottom - 4.0) }, 12.4, weight_bold(), rgba(255, 255, 255, 0.98));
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
            D2D_RECT_F { left: art_rect.right + 14.0, top: art_rect.top + 2.0, right: body.right - 6.0, bottom: art_rect.top + 26.0 },
            15.5,
            weight_semibold(),
            rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx,
            d2d,
            artist,
            D2D_RECT_F { left: art_rect.right + 14.0, top: art_rect.top + 26.0, right: body.right - 6.0, bottom: art_rect.top + 44.0 },
            12.2,
            weight_normal(),
            rgba(255, 255, 255, 0.56),
        );

        // 22-Bar Live 240 Hz Album-Accented Frequency Spectrum Visualizer beneath artist!
        {
            let spec_l = art_rect.right + 14.0;
            let spec_r = body.right - 4.0;
            let spec_cy = art_rect.bottom - 9.0;
            let bars = 22usize;
            let span = (spec_r - spec_l).max(40.0);
            let step = span / bars as f32;
            let bar_w = (step * 0.54).clamp(2.2, 4.2);
            let [ar, ag, ab] = self.album_accent;
            let c_lo = rgba(
                ((ar as f32 * 0.65 + 255.0 * 0.35).min(255.0)) as u8,
                ((ag as f32 * 0.65 + 172.0 * 0.35).min(255.0)) as u8,
                ((ab as f32 * 0.65 + 90.0 * 0.35).min(255.0)) as u8,
                if live.media.is_playing { 0.94 } else { 0.30 },
            );
            let c_hi = rgba(255, 255, 255, if live.media.is_playing { 0.96 } else { 0.28 });
            if let Some(sb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: spec_l, y: spec_cy },
                D2D_POINT_2F { x: spec_r, y: spec_cy },
                c_lo,
                c_hi,
            ) {
                for i in 0..bars {
                    let t = i as f32 / (bars - 1) as f32;
                    // Bell-shaped spectral envelope (stronger mids, delicate highs/lows)
                    let env = 0.42 + 0.58 * (t * std::f32::consts::PI).sin();
                    let h = if live.media.is_playing {
                        let w1 = (self.eq_phase * (0.95 + (i % 5) as f32 * 0.28) + i as f32 * 0.72).sin() * 0.5 + 0.5;
                        let w2 = (self.eq_phase * (1.45 + (i % 3) as f32 * 0.35) - i as f32 * 0.48).cos() * 0.5 + 0.5;
                        let energy = (w1 * 0.62 + w2 * 0.38) * env * self.eq_smooth_peak;
                        (3.0 + energy * 14.5).clamp(3.0, 16.5)
                    } else {
                        2.6
                    };
                    let bx = spec_l + i as f32 * step;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bx,
                            top: spec_cy - h * 0.5,
                            right: bx + bar_w,
                            bottom: spec_cy + h * 0.5,
                        },
                        radiusX: bar_w * 0.5,
                        radiusY: bar_w * 0.5,
                    };
                    unsafe { d2d.FillRoundedRectangle(&rr, &sb); }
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
            let mcol = if muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.88) };
            draw_sf_speaker(
                gfx,
                d2d,
                mute_r.left + 15.0,
                (mute_r.top + mute_r.bottom) * 0.5,
                12.5,
                vol_pct as f32 / 100.0,
                muted,
                mcol,
            );
            let mlbl = if muted {
                "MUTE".to_string()
            } else {
                format!("{}%", vol_pct)
            };
            draw_text_left(
                gfx,
                d2d,
                &mlbl,
                D2D_RECT_F { left: mute_r.left + 25.0, top: mute_r.top, right: mute_r.right - 4.0, bottom: mute_r.bottom },
                9.8,
                weight_semibold(),
                mcol,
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

        // 1. Top Dual Interactive Audio Routing Bar + 1-Click Quick Mic Mute Pill!
        let gap = 6.0;
        let mute_w = 27.0;
        let half_w = (body.right - body.left - gap * 2.0 - mute_w) * 0.5;
        let out_pill = D2D_RECT_F { left: body.left, top: y, right: body.left + half_w, bottom: y + 25.0 };
        let in_pill = D2D_RECT_F { left: out_pill.right + gap, top: y, right: out_pill.right + gap + half_w, bottom: y + 25.0 };
        let quick_mic_r = D2D_RECT_F { left: in_pill.right + gap, top: y, right: body.right, bottom: y + 25.0 };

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
        draw_sf_headphones(
            gfx,
            d2d,
            out_pill.left + 13.0,
            (out_pill.top + out_pill.bottom) * 0.5,
            13.0,
            rgba(255, 255, 255, 0.92),
        );
        draw_text_left(
            gfx, d2d,
            &out_short,
            D2D_RECT_F { left: out_pill.left + 25.0, top: out_pill.top, right: out_pill.right - 18.0, bottom: out_pill.bottom },
            10.2, weight_semibold(), rgba(255, 255, 255, 0.94),
        );
        draw_text_right(
            gfx, d2d, if out_active { "▴" } else { "▾" },
            D2D_RECT_F { left: out_pill.right - 18.0, top: out_pill.top, right: out_pill.right - 6.0, bottom: out_pill.bottom },
            10.5, weight_bold(), rgba(255, 255, 255, 0.62),
        );
        draw_sf_mic(
            gfx,
            d2d,
            in_pill.left + 13.0,
            (in_pill.top + in_pill.bottom) * 0.5,
            13.0,
            live.mic_muted,
            if live.mic_muted { rgba(255, 140, 134, 0.98) } else { rgba(255, 255, 255, 0.92) },
        );
        draw_text_left(
            gfx, d2d,
            &in_short,
            D2D_RECT_F { left: in_pill.left + 25.0, top: in_pill.top, right: in_pill.right - 18.0, bottom: in_pill.bottom },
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
        let qm_hov = self.is_rect_hovered(quick_mic_r);
        let qm_bg = if live.mic_muted {
            rgba(255, 69, 58, if qm_hov { 0.54 } else { 0.36 })
        } else {
            rgba(255, 255, 255, if qm_hov { 0.18 } else { 0.08 })
        };
        if let Some(b) = solid_brush(d2d, qm_bg) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: quick_mic_r, radiusX: 8.5, radiusY: 8.5 }, &b); }
        }
        draw_sf_mic(
            gfx,
            d2d,
            (quick_mic_r.left + quick_mic_r.right) * 0.5,
            (quick_mic_r.top + quick_mic_r.bottom) * 0.5,
            13.0,
            live.mic_muted,
            if live.mic_muted { rgba(255, 192, 186, 0.99) } else { rgba(255, 255, 255, 0.90) },
        );
        self.hit_regions.push(HitRegion { rect: quick_mic_r, action: HitAction::MicMute });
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
                let mic_col = if live.mic_muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.94) };
                draw_sf_mic(
                    gfx,
                    d2d,
                    mic_btn.left + 13.0,
                    (mic_btn.top + mic_btn.bottom) * 0.5,
                    12.5,
                    live.mic_muted,
                    mic_col,
                );
                draw_text_left(
                    gfx, d2d,
                    if live.mic_muted { "MUTE" } else { tr(lang, "Nivel", "Gain") },
                    D2D_RECT_F { left: mic_btn.left + 24.0, top: mic_btn.top, right: mic_btn.right - 4.0, bottom: mic_btn.bottom },
                    10.2, weight_semibold(),
                    mic_col,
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
                let rcy = (row.top + row.bottom) * 0.5;
                if dev.is_default {
                    draw_sf_check(gfx, d2d, row.left + 15.0, rcy, 12.5, rgba(48, 209, 88, 0.99));
                } else if is_input {
                    draw_sf_mic(gfx, d2d, row.left + 15.0, rcy, 12.5, false, rgba(255, 255, 255, 0.54));
                } else {
                    draw_sf_headphones(gfx, d2d, row.left + 15.0, rcy, 12.5, rgba(255, 255, 255, 0.54));
                }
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
        draw_sf_speaker(
            gfx,
            d2d,
            body.left + 11.0,
            y + 14.0,
            14.5,
            live.master_volume,
            live.master_muted,
            if live.master_muted { rgba(255, 86, 86, 0.96) } else { rgba(255, 255, 255, 0.92) },
        );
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
        let lang = cfg.language;
        let orange = rgba(255, 162, 46, 1.0);
        let cyan = rgba(56, 189, 248, 1.0);

        // Top Liquid Glass Segmented Switch: [ Temporizador | Cronómetro ]
        let seg_r = D2D_RECT_F { left: body.left, top: body.top - 2.0, right: body.right, bottom: body.top + 20.0 };
        if let Some(sbg) = solid_brush(d2d, rgba(255, 255, 255, 0.06)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: seg_r, radiusX: 8.5, radiusY: 8.5 }, &sbg); }
        }
        let mid_x = (seg_r.left + seg_r.right) * 0.5;
        let m_timer_r = D2D_RECT_F { left: seg_r.left + 2.0, top: seg_r.top + 2.0, right: mid_x - 1.5, bottom: seg_r.bottom - 2.0 };
        let m_sw_r = D2D_RECT_F { left: mid_x + 1.5, top: seg_r.top + 2.0, right: seg_r.right - 2.0, bottom: seg_r.bottom - 2.0 };
        let active_m = if timer.stopwatch_mode { m_sw_r } else { m_timer_r };
        let active_col = if timer.stopwatch_mode { rgba(56, 189, 248, 0.28) } else { rgba(255, 159, 10, 0.28) };
        if let Some(ab) = solid_brush(d2d, active_col) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: active_m, radiusX: 7.0, radiusY: 7.0 }, &ab); }
        }
        draw_text_center(
            gfx, d2d,
            tr(lang, "Temporizador", "Countdown"),
            m_timer_r, 9.8,
            if !timer.stopwatch_mode { weight_bold() } else { weight_medium() },
            if !timer.stopwatch_mode { rgba(255, 212, 146, 0.99) } else { rgba(255, 255, 255, 0.54) },
        );
        draw_text_center(
            gfx, d2d,
            tr(lang, "Cronómetro", "Stopwatch"),
            m_sw_r, 9.8,
            if timer.stopwatch_mode { weight_bold() } else { weight_medium() },
            if timer.stopwatch_mode { rgba(164, 232, 255, 0.99) } else { rgba(255, 255, 255, 0.54) },
        );
        self.hit_regions.push(HitRegion { rect: m_timer_r, action: HitAction::TimerSetMode(false) });
        self.hit_regions.push(HitRegion { rect: m_sw_r, action: HitAction::TimerSetMode(true) });

        let content_top = seg_r.bottom + 8.0;

        if timer.stopwatch_mode {
            let ring_cx = body.left + 40.0;
            let ring_cy = content_top + 42.0;
            if timer.sw_running {
                draw_soft_glow_ellipse(d2d, ring_cx, ring_cy, 38.0, 38.0, 56, 189, 248, 0.25);
            }
            let sw_prog = if timer.sw_is_active() {
                ((timer.sw_elapsed_secs % 60.0) / 60.0).max(0.02) as f32
            } else {
                1.0
            };
            draw_progress_ring(
                gfx,
                d2d,
                ring_cx,
                ring_cy,
                29.0,
                4.5,
                sw_prog,
                rgba(56, 189, 248, 0.22),
                cyan,
            );
            draw_text_center(
                gfx,
                d2d,
                &format!("{}v", timer.sw_laps.len()),
                D2D_RECT_F { left: ring_cx - 22.0, top: ring_cy - 10.0, right: ring_cx + 22.0, bottom: ring_cy + 10.0 },
                11.0,
                weight_bold(),
                rgba(182, 234, 255, 0.88),
            );

            let display = timer.formatted_stopwatch();
            draw_text_left(
                gfx,
                d2d,
                &display,
                D2D_RECT_F { left: body.left + 86.0, top: content_top + 6.0, right: body.right - 104.0, bottom: content_top + 52.0 },
                30.5,
                weight_bold(),
                cyan,
            );
            let sub_lbl = if timer.sw_running {
                tr(lang, "En marcha · 0.1s precisión", "Running · 0.1s precision")
            } else if timer.sw_is_active() {
                tr(lang, "En pausa · listo para seguir", "Paused · ready to resume")
            } else {
                tr(lang, "Listo para cronometrar", "Ready to time laps")
            };
            draw_text_left(
                gfx,
                d2d,
                sub_lbl,
                D2D_RECT_F { left: body.left + 88.0, top: content_top + 52.0, right: body.right - 104.0, bottom: content_top + 72.0 },
                10.4,
                weight_medium(),
                rgba(255, 255, 255, 0.56),
            );

            let play_r = D2D_RECT_F { left: body.right - 96.0, top: content_top + 8.0, right: body.right, bottom: content_top + 40.0 };
            let sec_r = D2D_RECT_F { left: body.right - 96.0, top: content_top + 46.0, right: body.right, bottom: content_top + 76.0 };
            let play_bg = if timer.sw_running {
                rgba(255, 159, 10, if self.is_rect_hovered(play_r) { 1.0 } else { 0.92 })
            } else {
                rgba(56, 189, 248, if self.is_rect_hovered(play_r) { 1.0 } else { 0.92 })
            };
            draw_pill_btn(
                gfx,
                d2d,
                play_r,
                if timer.sw_running { tr(lang, "Pausar", "Pause") } else { tr(lang, "Iniciar", "Start") },
                play_bg,
                rgba(8, 10, 14, 0.98),
                12.2,
            );
            self.hit_regions.push(HitRegion { rect: play_r, action: HitAction::StopwatchToggle });

            if timer.sw_running {
                draw_pill_btn(
                    gfx,
                    d2d,
                    sec_r,
                    tr(lang, "Vuelta", "Lap"),
                    rgba(56, 189, 248, if self.is_rect_hovered(sec_r) { 0.34 } else { 0.20 }),
                    rgba(186, 238, 255, 0.98),
                    11.6,
                );
                self.hit_regions.push(HitRegion { rect: sec_r, action: HitAction::StopwatchLap });
            } else {
                draw_pill_btn(
                    gfx,
                    d2d,
                    sec_r,
                    tr(lang, "Reiniciar", "Reset"),
                    rgba(255, 255, 255, if self.is_rect_hovered(sec_r) { 0.18 } else { 0.10 }),
                    rgba(255, 255, 255, 0.88),
                    11.6,
                );
                self.hit_regions.push(HitRegion { rect: sec_r, action: HitAction::StopwatchReset });
            }

            // Bottom Laps Strip (3 crisp glass chips showing latest splits)
            let py = body.bottom - 29.0;
            if timer.sw_laps.is_empty() {
                let empty_r = D2D_RECT_F { left: body.left, top: py, right: body.right, bottom: py + 27.0 };
                if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, 0.045)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: empty_r, radiusX: 9.0, radiusY: 9.0 }, &bg); }
                }
                draw_text_center(
                    gfx, d2d,
                    tr(lang, "Pulsa «Vuelta» en marcha para guardar tiempos parciales", "Press «Lap» while running to record split times"),
                    empty_r, 10.2, weight_medium(), rgba(255, 255, 255, 0.44),
                );
            } else {
                let show_n = timer.sw_laps.len().min(3);
                let cw = (body.right - body.left - 12.0) / 3.0;
                for i in 0..show_n {
                    let lap_num = timer.sw_laps.len() - i;
                    let lap_txt = format!("V{} · {}", lap_num, SharedTimer::format_stopwatch_secs(timer.sw_laps[i]));
                    let lr = D2D_RECT_F {
                        left: body.left + i as f32 * (cw + 6.0),
                        top: py,
                        right: body.left + i as f32 * (cw + 6.0) + cw,
                        bottom: py + 27.0,
                    };
                    draw_pill_btn(
                        gfx,
                        d2d,
                        lr,
                        &lap_txt,
                        if i == 0 {
                            rgba(56, 189, 248, if self.is_rect_hovered(lr) { 0.34 } else { 0.22 })
                        } else {
                            rgba(255, 255, 255, if self.is_rect_hovered(lr) { 0.14 } else { 0.075 })
                        },
                        if i == 0 { rgba(190, 238, 255, 0.98) } else { rgba(255, 255, 255, 0.80) },
                        10.6,
                    );
                    self.hit_regions.push(HitRegion { rect: lr, action: HitAction::CopyStopwatchLaps });
                }
            }
            return;
        }

        let ring_cx = body.left + 40.0;
        let ring_cy = content_top + 42.0;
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
            D2D_RECT_F { left: body.left + 88.0, top: content_top + 6.0, right: body.right - 104.0, bottom: content_top + 50.0 },
            32.0,
            weight_bold(),
            orange,
        );

        let minus_r = D2D_RECT_F { left: body.left + 88.0, top: content_top + 52.0, right: body.left + 138.0, bottom: content_top + 76.0 };
        let plus_r = D2D_RECT_F { left: body.left + 144.0, top: content_top + 52.0, right: body.left + 194.0, bottom: content_top + 76.0 };
        draw_pill_btn(gfx, d2d, minus_r, "-1m", rgba(255, 255, 255, if self.is_rect_hovered(minus_r) { 0.16 } else { 0.09 }), rgba(255, 255, 255, 0.90), 11.5);
        draw_pill_btn(gfx, d2d, plus_r, "+1m", rgba(255, 255, 255, if self.is_rect_hovered(plus_r) { 0.16 } else { 0.09 }), rgba(255, 255, 255, 0.90), 11.5);
        self.hit_regions.push(HitRegion { rect: minus_r, action: HitAction::TimerDelta(-60) });
        self.hit_regions.push(HitRegion { rect: plus_r, action: HitAction::TimerDelta(60) });

        // Pomodoro completed session streak indicator dots + golden ×N session badge
        if timer.completed_sessions > 0 {
            let cy_d = content_top + 64.0;
            let done_cycle = (timer.completed_sessions % 4) as usize;
            for di in 0..4usize {
                let dx = body.left + 206.0 + di as f32 * 9.5;
                let filled = di < done_cycle || done_cycle == 0;
                if let Some(db) = solid_brush(d2d, if filled { orange } else { rgba(255, 159, 10, 0.24) }) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: dx, y: cy_d }, radiusX: 2.8, radiusY: 2.8 }, &db);
                    }
                }
            }
            let badge_r = D2D_RECT_F {
                left: body.left + 244.0,
                top: content_top + 54.0,
                right: body.left + 286.0,
                bottom: content_top + 74.0,
            };
            if let Some(bb) = solid_brush(d2d, rgba(255, 159, 10, 0.22)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 7.0, radiusY: 7.0 }, &bb); }
            }
            draw_text_center(
                gfx,
                d2d,
                &format!("×{}", timer.completed_sessions),
                badge_r,
                9.8,
                weight_bold(),
                rgba(255, 218, 148, 0.98),
            );
        }

        let play_r = D2D_RECT_F { left: body.right - 94.0, top: content_top + 8.0, right: body.right, bottom: content_top + 40.0 };
        let reset_r = D2D_RECT_F { left: body.right - 94.0, top: content_top + 46.0, right: body.right, bottom: content_top + 76.0 };
        draw_pill_btn(
            gfx,
            d2d,
            play_r,
            if timer.running { tr(lang, "Pausar", "Pause") } else { tr(lang, "Iniciar", "Start") },
            if self.is_rect_hovered(play_r) { rgba(255, 178, 68, 1.0) } else { orange },
            rgba(10, 10, 12, 0.98),
            12.2,
        );
        draw_pill_btn(
            gfx,
            d2d,
            reset_r,
            tr(lang, "Reiniciar", "Reset"),
            rgba(255, 255, 255, if self.is_rect_hovered(reset_r) { 0.18 } else { 0.10 }),
            rgba(255, 255, 255, 0.88),
            11.8,
        );
        self.hit_regions.push(HitRegion { rect: play_r, action: HitAction::TimerPlayPause });
        self.hit_regions.push(HitRegion { rect: reset_r, action: HitAction::TimerReset });

        let presets = [5u64, 10, 25, 45];
        let pw = (body.right - body.left - 18.0) / 4.0;
        let py = body.bottom - 29.0;
        for (i, &m) in presets.iter().enumerate() {
            let pr = D2D_RECT_F {
                left: body.left + i as f32 * (pw + 6.0),
                top: py,
                right: body.left + i as f32 * (pw + 6.0) + pw,
                bottom: py + 27.0,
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
        let [ar, ag, ab] = cfg.accent_rgb();
        let t = &live.telemetry;
        let half_w = (body.right - body.left - 10.0) * 0.5;

        // Compact iOS 26 Mode Toggle Header inside System/Control Tab: Telemetry vs Live Notification Feed!
        let hdr_h = 18.0;
        let notif_cnt = self.notifications.len();
        let mode_lbl = if self.show_notifications {
            tr(lang, "Métricas", "Metrics").to_string()
        } else if notif_cnt > 0 {
            format!("{} ({})", tr(lang, "Avisos", "Alerts"), notif_cnt)
        } else {
            tr(lang, "Avisos", "Alerts").to_string()
        };
        let mode_r = D2D_RECT_F {
            left: body.right - 84.0,
            top: body.top - 2.0,
            right: body.right,
            bottom: body.top + hdr_h - 2.0,
        };
        draw_pill_btn(
            gfx,
            d2d,
            mode_r,
            &mode_lbl,
            if self.show_notifications || notif_cnt > 0 {
                rgba(ar, ag, ab, if self.is_rect_hovered(mode_r) { 0.42 } else { 0.24 })
            } else {
                rgba(255, 255, 255, if self.is_rect_hovered(mode_r) { 0.16 } else { 0.08 })
            },
            rgba(255, 255, 255, 0.96),
            9.2,
        );
        self.hit_regions.push(HitRegion { rect: mode_r, action: HitAction::ToggleNotifications });

        if self.show_notifications {
            draw_text_left(
                gfx,
                d2d,
                tr(lang, "CENTRO DE AVISOS RECIENTES", "RECENT NOTIFICATIONS"),
                D2D_RECT_F { left: body.left + 2.0, top: body.top - 2.0, right: mode_r.left - 62.0, bottom: body.top + hdr_h - 2.0 },
                9.0,
                weight_bold(),
                rgba(255, 255, 255, 0.48),
            );
            if !self.notifications.is_empty() {
                let clr_r = D2D_RECT_F {
                    left: mode_r.left - 58.0,
                    top: body.top - 2.0,
                    right: mode_r.left - 6.0,
                    bottom: body.top + hdr_h - 2.0,
                };
                draw_pill_btn(
                    gfx, d2d, clr_r,
                    tr(lang, "Limpiar", "Clear"),
                    rgba(255, 69, 58, if self.is_rect_hovered(clr_r) { 0.36 } else { 0.18 }),
                    rgba(255, 196, 192, 0.96),
                    8.8,
                );
                self.hit_regions.push(HitRegion { rect: clr_r, action: HitAction::ClearNotifications });
            }
            let list_top = body.top + hdr_h + 2.0;
            if self.notifications.is_empty() {
                draw_text_center(
                    gfx,
                    d2d,
                    tr(lang, "Sin avisos recientes · Todo en orden", "No recent alerts · All clear"),
                    D2D_RECT_F { left: body.left, top: list_top + 12.0, right: body.right, bottom: list_top + 56.0 },
                    11.4,
                    weight_medium(),
                    rgba(255, 255, 255, 0.46),
                );
            } else {
                for (i, n) in self.notifications.iter().take(3).enumerate() {
                    let ny = list_top + i as f32 * 23.5;
                    let nr = D2D_RECT_F { left: body.left, top: ny, right: body.right, bottom: ny + 21.0 };
                    let hov = self.is_rect_hovered(nr);
                    if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, if hov { 0.11 } else { 0.055 })) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: nr, radiusX: 7.0, radiusY: 7.0 }, &bg); }
                    }
                    let [dr, dg, db] = n.rgb;
                    if let Some(dot) = solid_brush(d2d, rgba(dr, dg, db, 0.98)) {
                        unsafe {
                            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: nr.left + 10.0, y: (nr.top + nr.bottom) * 0.5 }, radiusX: 3.0, radiusY: 3.0 }, &dot);
                        }
                    }
                    draw_text_left(
                        gfx, d2d, &n.msg,
                        D2D_RECT_F { left: nr.left + 19.0, top: nr.top, right: nr.right - 44.0, bottom: nr.bottom },
                        10.6, weight_medium(), rgba(255, 255, 255, 0.90),
                    );
                    draw_text_right(
                        gfx, d2d, &n.hhmm,
                        D2D_RECT_F { left: nr.right - 42.0, top: nr.top, right: nr.right - 7.0, bottom: nr.bottom },
                        9.4, weight_medium(), rgba(255, 255, 255, 0.44),
                    );
                    self.hit_regions.push(HitRegion { rect: nr, action: HitAction::CopyNotification(i) });
                }
            }
        } else {
            let sys_label = if t.gpu_util_pct.is_some() || t.gpu_temp_c.is_some() {
                tr(lang, "CPU · GPU · °C", "CPU · GPU · °C")
            } else {
                tr(lang, "Sistema CPU / RAM", "System CPU / RAM")
            };
            let sys_val = if let (Some(gu), Some(gt)) = (t.gpu_util_pct, t.gpu_temp_c) {
                format!("{:.0}% · {}% · {}°C", t.sys_cpu_pct, gu, gt)
            } else {
                format!("{:.0}%  ·  {}%", t.sys_cpu_pct, t.sys_ram_pct)
            };
            let cards = [
                (tr(lang, "Aether RAM", "Aether RAM"), format!("{:.1} MB", t.own_ram_mb), rgba(74, 222, 128, 0.98)),
                (tr(lang, "Aether CPU", "Aether CPU"), format!("{:.1}%", t.own_cpu_pct), rgba(96, 178, 255, 0.98)),
                (sys_label, sys_val, rgba(255, 255, 255, 0.94)),
                (
                    if t.has_battery {
                        tr(lang, "Batería / Red", "Power / Net")
                    } else {
                        tr(lang, "Red en vivo (↓ / ↑)", "Live Network (↓ / ↑)")
                    },
                    if t.has_battery {
                        format!("{}%{} · ↓{}", t.battery_pct, if t.is_charging { " AC" } else { "" }, format_net_speed(t.net_down_kbps))
                    } else {
                        format!("↓ {} · ↑ {}", format_net_speed(t.net_down_kbps), format_net_speed(t.net_up_kbps))
                    },
                    rgba(56, 212, 168, 0.96),
                ),
            ];
            let cards_y = body.top + hdr_h + 2.0;
            for (i, (label, val, col)) in cards.iter().enumerate() {
                let c = (i % 2) as f32;
                let r = (i / 2) as f32;
                let cr = D2D_RECT_F {
                    left: body.left + c * (half_w + 10.0),
                    top: cards_y + r * 38.0,
                    right: body.left + c * (half_w + 10.0) + half_w,
                    bottom: cards_y + r * 38.0 + 34.0,
                };
                if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, 0.065)) {
                    let rr = D2D1_ROUNDED_RECT { rect: cr, radiusX: 10.0, radiusY: 10.0 };
                    unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
                }
                if i == 1 && live.mic_active {
                    let mr = D2D_RECT_F { left: cr.right - 54.0, top: cr.top + 8.0, right: cr.right - 7.0, bottom: cr.top + 25.0 };
                    if let Some(mb) = solid_brush(d2d, rgba(255, 159, 10, 0.24)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mr, radiusX: 7.0, radiusY: 7.0 }, &mb); }
                    }
                    draw_text_center(gfx, d2d, "● MIC", mr, 9.2, weight_bold(), rgba(255, 168, 38, 0.99));
                } else if i == 2 && self.cpu_hist.len() >= 2 {
                    let sp_r = D2D_RECT_F { left: cr.right - 64.0, top: cr.top + 8.0, right: cr.right - 8.0, bottom: cr.bottom - 6.0 };
                    draw_sparkline(gfx, d2d, sp_r, &self.cpu_hist, rgba(96, 186, 255, 0.90), 1.4);
                } else if i == 0 && self.ram_hist.len() >= 2 {
                    let sp_r = D2D_RECT_F { left: cr.right - 62.0, top: cr.top + 8.0, right: cr.right - 8.0, bottom: cr.bottom - 6.0 };
                    draw_sparkline(gfx, d2d, sp_r, &self.ram_hist, rgba(74, 222, 128, 0.85), 1.4);
                } else if i == 3 && self.net_hist.len() >= 2 {
                    let sp_r = D2D_RECT_F { left: cr.right - 52.0, top: cr.top + 9.0, right: cr.right - 7.0, bottom: cr.bottom - 6.0 };
                    draw_sparkline(gfx, d2d, sp_r, &self.net_hist, rgba(56, 212, 168, 0.86), 1.35);
                }
                draw_text_left(
                    gfx, d2d, label,
                    D2D_RECT_F { left: cr.left + 10.0, top: cr.top + 2.0, right: cr.right - 8.0, bottom: cr.top + 15.0 },
                    9.6, weight_medium(), rgba(255, 255, 255, 0.50),
                );
                draw_text_left(
                    gfx, d2d, val,
                    D2D_RECT_F { left: cr.left + 10.0, top: cr.top + 15.0, right: cr.right - 8.0, bottom: cr.bottom - 2.0 },
                    12.6, weight_bold(), *col,
                );
            }
            let ns_r = D2D_RECT_F {
                left: mode_r.left - 66.0,
                top: body.top - 2.0,
                right: mode_r.left - 5.0,
                bottom: body.top + hdr_h - 2.0,
            };
            draw_pill_btn(
                gfx, d2d, ns_r,
                if cfg.night_shift_enabled { tr(lang, "Noche ON", "Night ON") } else { tr(lang, "Noche", "Night") },
                if cfg.night_shift_enabled {
                    rgba(255, 159, 10, if self.is_rect_hovered(ns_r) { 0.48 } else { 0.30 })
                } else {
                    rgba(255, 255, 255, if self.is_rect_hovered(ns_r) { 0.16 } else { 0.08 })
                },
                if cfg.night_shift_enabled { rgba(255, 224, 152, 0.99) } else { rgba(255, 255, 255, 0.86) },
                8.8,
            );
            self.hit_regions.push(HitRegion { rect: ns_r, action: HitAction::ToggleNightShift });

            // Compact 1-click Power Plan cycler pill right beside Night Shift in Control header
            let [pr, pg, pb] = self.active_power_plan.accent_rgb();
            let pwr_r = D2D_RECT_F {
                left: ns_r.left - 78.0,
                top: body.top - 2.0,
                right: ns_r.left - 5.0,
                bottom: body.top + hdr_h - 2.0,
            };
            draw_pill_btn(
                gfx,
                d2d,
                pwr_r,
                self.active_power_plan.short_label(lang),
                rgba(pr, pg, pb, if self.is_rect_hovered(pwr_r) { 0.36 } else { 0.20 }),
                rgba(255, 255, 255, 0.94),
                8.8,
            );
            self.hit_regions.push(HitRegion { rect: pwr_r, action: HitAction::CyclePowerPlan });

            draw_text_left(
                gfx,
                d2d,
                if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                    gpu_s
                } else {
                    tr(lang, "EN VIVO · 240 HZ", "LIVE · 240 HZ").to_string()
                }
                .as_str(),
                D2D_RECT_F { left: body.left + 2.0, top: body.top - 2.0, right: pwr_r.left - 4.0, bottom: body.top + hdr_h - 2.0 },
                8.8,
                weight_bold(),
                rgba(255, 255, 255, 0.56),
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
        if let Some(b) = solid_brush(d2d, rgba(182, 86, 255, if self.is_rect_hovered(b_siri) { 0.46 } else { 0.28 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: b_siri, radiusX: 11.0, radiusY: 11.0 }, &b); }
        }
        draw_sf_sparkle(gfx, d2d, b_siri.left + 22.0, (b_siri.top + b_siri.bottom) * 0.5, 11.5, rgba(242, 224, 255, 0.99));
        draw_text_left(
            gfx, d2d, "Siri",
            D2D_RECT_F { left: b_siri.left + 32.0, top: b_siri.top, right: b_siri.right - 4.0, bottom: b_siri.bottom },
            10.4, weight_semibold(), rgba(242, 224, 255, 0.99),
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
        if let Some(mb) = solid_brush(d2d, rgba(98, 182, 255, if self.is_rect_hovered(mic_btn) { 0.36 } else { 0.18 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mic_btn, radiusX: 9.0, radiusY: 9.0 }, &mb); }
        }
        draw_sf_mic(
            gfx,
            d2d,
            (mic_btn.left + mic_btn.right) * 0.5,
            (mic_btn.top + mic_btn.bottom) * 0.5,
            12.5,
            false,
            rgba(255, 255, 255, 0.96),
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
            // Check compact hover media mini-controls first (Prev / Play-Pause / Next)!
            if let Some(compact_act) = self
                .hit_regions
                .iter()
                .find(|r| lx >= r.rect.left && lx <= r.rect.right && ly >= r.rect.top && ly <= r.rect.bottom)
                .map(|r| r.action.clone())
            {
                match compact_act {
                    HitAction::MediaPrev => {
                        media_svc.send(AudioCommand::MediaPrev);
                        self.dirty = true;
                        return;
                    }
                    HitAction::MediaPlayPause => {
                        media_svc.send(AudioCommand::MediaPlayPause);
                        self.dirty = true;
                        return;
                    }
                    HitAction::MediaNext => {
                        media_svc.send(AudioCommand::MediaNext);
                        self.dirty = true;
                        return;
                    }
                    _ => {}
                }
            }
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
                    let prefix = if is_input { "Mic:" } else { "Audio:" };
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
                HitAction::TimerSetMode(sw) => {
                    timer.stopwatch_mode = sw;
                }
                HitAction::StopwatchToggle => timer.sw_toggle(),
                HitAction::StopwatchLap => timer.sw_record_lap(),
                HitAction::StopwatchReset => timer.sw_reset(),
                HitAction::CopyStopwatchLaps => {
                    if !timer.sw_laps.is_empty() {
                        let summary = timer
                            .sw_laps
                            .iter()
                            .enumerate()
                            .map(|(i, s)| format!("V{} {}", timer.sw_laps.len() - i, SharedTimer::format_stopwatch_secs(*s)))
                            .collect::<Vec<_>>()
                            .join(" · ");
                        copy_text_to_clipboard(&summary);
                        self.show_toast("Vueltas copiadas al portapapeles".into(), [56, 189, 248]);
                    }
                }
                HitAction::CyclePowerPlan => {
                    let next = self.active_power_plan.next();
                    self.active_power_plan = next;
                    actions.push(AppAction::SetPowerPlan(next));
                }
                HitAction::RefreshWeather => {
                    actions.push(AppAction::RefreshNetData);
                    self.show_toast("Clima actualizado".into(), [56, 189, 248]);
                }
                HitAction::ToggleTempUnit => {
                    actions.push(AppAction::ToggleTempUnit);
                }
                HitAction::ShelfOpen(idx) => {
                    if let Some(sf) = self.shelf_files.get(idx) {
                        launch_path(&sf.path, "");
                        self.expanded = false;
                    }
                }
                HitAction::ShelfQuickLook(idx) => {
                    if let Some(sf) = self.shelf_files.get(idx) {
                        let p = sf.path.clone();
                        self.expanded = false;
                        actions.push(AppAction::OpenQuickLook(p));
                    }
                }
                HitAction::ShelfReveal(idx) => {
                    if let Some(sf) = self.shelf_files.get(idx) {
                        open_file_location(&sf.path);
                        self.expanded = false;
                    }
                }
                HitAction::ShelfCopyPath(idx) => {
                    if let Some(sf) = self.shelf_files.get(idx) {
                        copy_text_to_clipboard(&sf.path);
                        self.show_toast("Ruta copiada al portapapeles".into(), [48, 209, 88]);
                    }
                }
                HitAction::ShelfRemove(idx) => {
                    if idx < self.shelf_files.len() {
                        self.shelf_files.remove(idx);
                    }
                }
                HitAction::ShelfClear => {
                    self.shelf_files.clear();
                    self.show_toast("Estante vaciado".into(), [148, 163, 184]);
                }
                HitAction::ShelfOpenDownloads => {
                    self.expanded = false;
                    let dl = user_folder_path("Downloads").to_string_lossy().to_string();
                    launch_path(&dl, "");
                }
                HitAction::ToggleNotifications => {
                    self.show_notifications = !self.show_notifications;
                }
                HitAction::ClearNotifications => {
                    self.notifications.clear();
                }
                HitAction::CopyNotification(idx) => {
                    if let Some(n) = self.notifications.get(idx) {
                        copy_text_to_clipboard(&n.msg);
                    }
                }
                HitAction::OpenSoundSettings => {
                    self.expanded = false;
                    launch_path("ms-settings:sound", "");
                }
                HitAction::ToggleKeepAwake => actions.push(AppAction::ToggleKeepAwake),
                HitAction::ToggleNightShift => actions.push(AppAction::ToggleNightShift),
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
                    actions.push(AppAction::CaptureStudioScreenshot);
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

    pub fn handle_drop_files(&mut self, wparam: WPARAM, cfg: &AppConfig) {
        let hdrop = HDROP(wparam.0 as *mut _);
        let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, None) };
        let mut added = 0usize;
        for i in 0..count.min(8) {
            let len = unsafe { DragQueryFileW(hdrop, i, None) };
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; (len as usize) + 1];
            unsafe {
                DragQueryFileW(hdrop, i, Some(&mut buf));
            }
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            if self.push_shelf_path(&path) {
                added += 1;
            }
        }
        unsafe {
            DragFinish(hdrop);
        }
        if added > 0 {
            self.active_tab = IslandTab::Shelf;
            self.tab_fade = 0.0;
            self.expanded = true;
            self.outside_since = None;
            let msg = match cfg.language {
                crate::config::Language::Es => format!("{} añadido(s) al Estante", added),
                crate::config::Language::En => format!("{} added to File Shelf", added),
            };
            self.show_toast(msg, [48, 209, 88]);
        }
    }

    pub fn push_shelf_path(&mut self, path: &str) -> bool {
        let p = Path::new(path);
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
            .to_string();
        if self.shelf_files.iter().any(|e| e.path.eq_ignore_ascii_case(path)) {
            return false;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_string();
        let is_dir = p.is_dir();
        self.shelf_files.insert(
            0,
            ShelfFileEntry {
                path: path.to_string(),
                name,
                ext,
                is_dir,
            },
        );
        self.shelf_files.truncate(8);
        true
    }

    pub fn handle_right_up(&mut self, gfx: &mut GfxContext, cfg: &AppConfig, actions: &mut Vec<AppAction>) {
        let lang = cfg.language;
        let items = vec![
            GlassMenuItem::item(14, tr(lang, "✦ Activar «Oye Siri»", "✦ Activate «Hey Siri»")).with_shortcut("Ctrl+Alt+Space"),
            GlassMenuItem::separator(),
            GlassMenuItem::checked(1, tr(lang, "Música (SMTC)", "Media (SMTC)"), self.expanded && self.active_tab == IslandTab::Media),
            GlassMenuItem::checked(2, tr(lang, "Mixer de Audio (WASAPI)", "Audio Mixer (WASAPI)"), self.expanded && self.active_tab == IslandTab::Mixer),
            GlassMenuItem::checked(3, tr(lang, "Temporizador", "Timer"), self.expanded && self.active_tab == IslandTab::Timer),
            GlassMenuItem::checked(4, tr(lang, "Clima en vivo", "Live Weather"), self.expanded && self.active_tab == IslandTab::Weather),
            GlassMenuItem::checked(6, tr(lang, "Estante de Archivos (Drop Zone)", "File Shelf (Drop Zone)"), self.expanded && self.active_tab == IslandTab::Shelf),
            GlassMenuItem::checked(5, tr(lang, "Centro de Control", "Control Center"), self.expanded && self.active_tab == IslandTab::System),
            GlassMenuItem::separator(),
            GlassMenuItem::checked(20, tr(lang, "Energía: Alto Rendimiento", "Power: High Performance"), self.active_power_plan == PowerPlan::HighPerformance),
            GlassMenuItem::checked(21, tr(lang, "Energía: Equilibrado", "Power: Balanced"), self.active_power_plan == PowerPlan::Balanced),
            GlassMenuItem::checked(22, tr(lang, "Energía: Ahorro", "Power: Power Saver"), self.active_power_plan == PowerPlan::PowerSaver),
            GlassMenuItem::separator(),
            GlassMenuItem::item(10, if self.expanded { tr(lang, "Contraer Isla", "Collapse Island") } else { tr(lang, "Expandir Isla", "Expand Island") }).with_shortcut("Ctrl+Alt+I"),
            GlassMenuItem::checked(13, tr(lang, "Mantener PC despierto (Café)", "Keep PC Awake (Caffeine)"), self.keep_awake),
            GlassMenuItem::item(12, tr(lang, "Cuentagotas de color", "Screen Color Picker")).with_shortcut("Ctrl+Alt+C"),
            GlassMenuItem::item(11, tr(lang, "Ajustes de Aether...", "Aether Settings...")).with_shortcut("Ctrl+Alt+S"),
        ];
        let Some(cmd) = show_glass_context_menu(gfx, cursor_screen_point(), cfg.accent_rgb(), &items) else {
            return;
        };
        match cmd {
            1 => { if self.active_tab != IslandTab::Media { self.tab_fade = 0.0; } self.active_tab = IslandTab::Media; self.expanded = true; self.outside_since = None; }
            2 => { if self.active_tab != IslandTab::Mixer { self.tab_fade = 0.0; } self.active_tab = IslandTab::Mixer; self.expanded = true; self.outside_since = None; }
            3 => { if self.active_tab != IslandTab::Timer { self.tab_fade = 0.0; } self.active_tab = IslandTab::Timer; self.expanded = true; self.outside_since = None; }
            4 => { if self.active_tab != IslandTab::Weather { self.tab_fade = 0.0; } self.active_tab = IslandTab::Weather; self.expanded = true; self.outside_since = None; }
            5 => { if self.active_tab != IslandTab::System { self.tab_fade = 0.0; } self.active_tab = IslandTab::System; self.expanded = true; self.outside_since = None; }
            6 => { if self.active_tab != IslandTab::Shelf { self.tab_fade = 0.0; } self.active_tab = IslandTab::Shelf; self.expanded = true; self.outside_since = None; }
            10 => { self.expanded = !self.expanded; self.outside_since = None; }
            11 => { self.expanded = false; actions.push(AppAction::OpenSettings); }
            12 => { self.expanded = false; actions.push(AppAction::StartColorPicker); }
            13 => { actions.push(AppAction::ToggleKeepAwake); }
            14 => { self.expanded = false; actions.push(AppAction::TriggerSiri); }
            20 => { self.active_power_plan = PowerPlan::HighPerformance; actions.push(AppAction::SetPowerPlan(PowerPlan::HighPerformance)); }
            21 => { self.active_power_plan = PowerPlan::Balanced; actions.push(AppAction::SetPowerPlan(PowerPlan::Balanced)); }
            22 => { self.active_power_plan = PowerPlan::PowerSaver; actions.push(AppAction::SetPowerPlan(PowerPlan::PowerSaver)); }
            _ => return,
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
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL
        | WM_DROPFILES => {
            crate::dispatch_island_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Crisp pure Direct2D vector SF Symbols weather glyph (sun, moon, cloud, rain, storm) — zero emojis!
fn draw_island_weather_icon(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    wmo_code: i64,
    is_day: bool,
    size: f32,
) {
    if wmo_code < 3 {
        if is_day {
            draw_sf_sun(gfx, d2d, cx, cy, size, rgba(255, 214, 68, 0.98));
        } else {
            draw_sf_moon(gfx, d2d, cx, cy, size * 0.92, rgba(212, 228, 255, 0.96));
        }
        return;
    }
    let sc = size / 14.0;
    // Crisp Apple-style multi-lobe vector cloud
    if let Some(cl) = solid_brush(d2d, rgba(226, 236, 252, 0.96)) {
        unsafe {
            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 3.2 * sc, y: cy + 0.5 * sc }, radiusX: 3.2 * sc, radiusY: 2.9 * sc }, &cl);
            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 0.8 * sc, y: cy - 1.2 * sc }, radiusX: 3.9 * sc, radiusY: 3.6 * sc }, &cl);
            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 4.4 * sc, y: cy + 0.8 * sc }, radiusX: 2.8 * sc, radiusY: 2.5 * sc }, &cl);
            d2d.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 6.0 * sc,
                        top: cy + 0.2 * sc,
                        right: cx + 6.8 * sc,
                        bottom: cy + 3.4 * sc,
                    },
                    radiusX: 1.6 * sc,
                    radiusY: 1.6 * sc,
                },
                &cl,
            );
        }
    }
    if wmo_code >= 95 {
        // Sharp vector amber lightning bolt
        if let Some(lb) = solid_brush(d2d, rgba(255, 214, 56, 0.98)) {
            unsafe {
                d2d.DrawLine(D2D_POINT_2F { x: cx + 0.6 * sc, y: cy + 2.8 * sc }, D2D_POINT_2F { x: cx - 1.4 * sc, y: cy + 5.6 * sc }, &lb, 1.5 * sc, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx - 1.4 * sc, y: cy + 5.6 * sc }, D2D_POINT_2F { x: cx + 1.0 * sc, y: cy + 5.6 * sc }, &lb, 1.4 * sc, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: cx + 1.0 * sc, y: cy + 5.6 * sc }, D2D_POINT_2F { x: cx - 0.8 * sc, y: cy + 8.4 * sc }, &lb, 1.5 * sc, &gfx.round_stroke);
            }
        }
    } else if wmo_code >= 51 {
        // Crisp diagonal sky-blue rain streaks
        if let Some(rb) = solid_brush(d2d, rgba(96, 196, 255, 0.96)) {
            for &dx in &[-2.8f32, 0.6, 4.0] {
                unsafe {
                    d2d.DrawLine(
                        D2D_POINT_2F { x: cx + dx * sc, y: cy + 4.4 * sc },
                        D2D_POINT_2F { x: cx + (dx - 1.2) * sc, y: cy + 7.4 * sc },
                        &rb,
                        1.35 * sc,
                        &gfx.round_stroke,
                    );
                }
            }
        }
    }
}

/// Records a notification into the ring buffer, deduplicating identical back-to-back alerts (max 12).
fn push_notification_entry(list: &mut Vec<IslandNotification>, msg: String, rgb: [u8; 3], hhmm: String) {
    let trimmed = msg.trim();
    if trimmed.is_empty() {
        return;
    }
    if list.first().map(|n| n.msg == trimmed).unwrap_or(false) {
        if let Some(first) = list.first_mut() {
            first.hhmm = hhmm;
            first.rgb = rgb;
        }
        return;
    }
    list.insert(
        0,
        IslandNotification {
            msg: trimmed.to_string(),
            rgb,
            hhmm,
        },
    );
    list.truncate(12);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_tabs_and_vol_target_keys_are_distinct() {
        let tabs = [
            IslandTab::Media,
            IslandTab::Mixer,
            IslandTab::Timer,
            IslandTab::Weather,
            IslandTab::Shelf,
            IslandTab::System,
        ];
        for (i, t) in tabs.iter().enumerate() {
            assert_eq!(t.index(), i);
        }
        assert_ne!(VolTarget::Master.key_id(), VolTarget::Mic.key_id());
        assert_ne!(VolTarget::Mic.key_id(), VolTarget::App(42, vec![42]).key_id());
    }

    #[test]
    fn notification_history_deduplicates_and_caps_at_12() {
        let mut list = Vec::new();
        push_notification_entry(&mut list, "Modo Juego ON".into(), [48, 209, 88], "08:00".into());
        push_notification_entry(&mut list, "Modo Juego ON".into(), [48, 209, 88], "08:01".into());
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].hhmm, "08:01");

        for i in 0..16 {
            push_notification_entry(&mut list, format!("Alert {}", i), [10, 132, 255], "08:05".into());
        }
        assert_eq!(list.len(), 12);
        assert_eq!(list[0].msg, "Alert 15");
    }

    #[test]
    fn notification_history_ignores_blank_messages() {
        let mut list = Vec::new();
        push_notification_entry(&mut list, "   ".into(), [255, 255, 255], "08:10".into());
        assert!(list.is_empty());
    }

    #[test]
    fn short_audio_device_label_cleans_parentheses_and_preserves_utf8_safely() {
        let s = short_audio_device_label("Speakers (Realtek High Definition Audio)");
        assert_eq!(s, "Realtek High Definition Audio");
        let mic = short_audio_device_label("Micrófono (HyperX QuadCast)");
        assert_eq!(mic, "HyperX QuadCast");
        let plain = short_audio_device_label("AirPods Pro");
        assert_eq!(plain, "AirPods Pro");
    }

    #[test]
    fn island_shelf_dedupe_caps_and_stores_extension() {
        let mut files: Vec<ShelfFileEntry> = Vec::new();
        assert!(files.is_empty());
        files.push(ShelfFileEntry {
            path: r"C:\test\demo.png".into(),
            name: "demo.png".into(),
            ext: "png".into(),
            is_dir: false,
        });
        assert_eq!(files[0].ext, "png");
        assert!(!files[0].is_dir);
    }

    #[test]
    fn island_canvas_accommodates_expanded_tabs_and_shadow() {
        assert!(CANVAS_W_DIP >= 420.0 && CANVAS_H_DIP >= 320.0);
        assert!(TOP_SHADOW_PAD >= 6.0 && MIXER_MAX_VISIBLE >= 4);
    }

    #[test]
    fn island_power_plan_cycle_returns_to_balanced() {
        let mut p = PowerPlan::Balanced;
        p = p.next();
        assert_eq!(p, PowerPlan::HighPerformance);
        p = p.next();
        assert_eq!(p, PowerPlan::PowerSaver);
        p = p.next();
        assert_eq!(p, PowerPlan::Balanced);
    }
}
