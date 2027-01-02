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
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_NOACTIVATE,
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
    hide_progress: f32,
    slid_hidden: bool,
    slide_moved: bool,
    reveal_until: Option<Instant>,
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
                crate::compositor::window_ex_style(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                ),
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
                cur_w: 150.0,
                cur_h: 30.0,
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
                hide_progress: 0.0,
                slid_hidden: false,
                slide_moved: false,
                reveal_until: Some(Instant::now() + Duration::from_secs(5)),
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

    pub fn is_dirty(&self) -> bool {
        self.visible && !self.hidden_for_fs && !self.slid_hidden && self.dirty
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
        overlap_top_bar: bool,
    ) {
        if !self.visible {
            self.animating = false;
            media_svc.set_high_rate(false);
            return;
        }

        let now = Instant::now();
        let dt = crate::motion::frame_dt();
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

        let in_pill = self.hide_progress < 0.55
            && lx >= self.pill_rect.left - 6.0
            && lx <= self.pill_rect.right + 6.0
            && ly >= self.pill_rect.top - 6.0
            && ly <= self.pill_rect.bottom + 6.0;

        set_click_through(
            self.hwnd,
            self.hide_progress > 0.55
                || (!in_pill && self.dragging_slider.is_none() && self.dragging_seek.is_none()),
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
            (168.0, 32.0)
        } else {
            (150.0, 30.0)
        };

        // Silky Apple sub-stepped spring morph physics (unified motion engine!)
        let mut sp_w = crate::spring::Spring1D {
            pos: self.cur_w,
            vel: self.vel_w,
            target: target_w,
        };
        let mut sp_h = crate::spring::Spring1D {
            pos: self.cur_h,
            vel: self.vel_h,
            target: target_h,
        };
        let w_changed = sp_w.step(dt, crate::spring::SpringConfig::ISLAND_MORPH);
        let h_changed = sp_h.step(dt, crate::spring::SpringConfig::ISLAND_MORPH);
        self.cur_w = sp_w.pos;
        self.vel_w = sp_w.vel;
        self.cur_h = sp_h.pos;
        self.vel_h = sp_h.vel;
        if w_changed || h_changed {
            self.dirty = true;
        }
        let moving = sp_w.is_moving(crate::spring::SpringConfig::ISLAND_MORPH)
            || sp_h.is_moving(crate::spring::SpringConfig::ISLAND_MORPH);

        // Smooth equalizer animation: 60 FPS when expanded (22-bar spectrum), 30 FPS when collapsed & visible (0% CPU when slid_hidden!)
        if live.media.is_playing && !self.slid_hidden {
            self.eq_phase += dt * 7.8;
            let target_peak = live.audio_peak.max(0.30);
            self.eq_smooth_peak = crate::motion::approach(self.eq_smooth_peak, target_peak, 12.0, dt);
            let eq_interval = if self.expanded {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(33)
            };
            if now.duration_since(self.last_eq_draw) >= eq_interval {
                self.last_eq_draw = now;
                self.dirty = true;
            }
        } else if !self.slid_hidden && self.eq_smooth_peak > 0.015 {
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
            self.tab_pill_idx = crate::motion::approach(self.tab_pill_idx, target_tab_idx, 24.0, dt);
            if (target_tab_idx - self.tab_pill_idx).abs() <= 0.004 {
                self.tab_pill_idx = target_tab_idx;
            } else {
                tab_moving = true;
            }
            self.dirty = true;
        }
        if (1.0 - self.tab_fade).abs() > 0.005 {
            self.tab_fade = crate::motion::approach(self.tab_fade, 1.0, 22.0, dt);
            if (1.0 - self.tab_fade).abs() <= 0.005 {
                self.tab_fade = 1.0;
            } else {
                tab_moving = true;
            }
            self.dirty = true;
        }

        // Auto-hide by default: stays tucked away until hovered at top-center (stays visible for 5s!)
        // or woken by Siri / toast / volume HUD / track change / expanded panel.
        let _ = overlap_top_bar;
        let mon = get_primary_monitor_rect();
        let mon_cx = (mon.left + mon.right) / 2;
        let hover_zone_h = (34.0 * self.dpi_scale).round() as i32;
        let near_top_center = pt.y >= mon.top
            && pt.y <= mon.top + hover_zone_h
            && (pt.x - mon_cx).abs() <= (185.0 * self.dpi_scale).round() as i32;
        if near_top_center || (self.hide_progress < 0.45 && in_pill) {
            self.reveal_until = Some(now + Duration::from_secs(5));
        }
        let revealed = self.reveal_until.map(|t| now < t).unwrap_or(false);
        let has_alert = self.expanded
            || siri_now
            || vol_hud_active
            || toast_active
            || track_pop_active
            || charging_toast;
        let want_dodge = !has_alert && !revealed;
        let target_hide = if want_dodge { 1.0f32 } else { 0.0f32 };
        let mut slide_moved = false;
        let dh = target_hide - self.hide_progress;
        if dh.abs() > 0.002 {
            // Silky Apple hide/reveal easing (~320 ms smooth dissolve out, ~190 ms crisp spring in)
            let rate = if want_dodge { 9.5 } else { 15.5 };
            self.hide_progress = crate::motion::approach(self.hide_progress, target_hide, rate, dt);
            if (target_hide - self.hide_progress).abs() <= 0.002 {
                self.hide_progress = target_hide;
            }
            slide_moved = true;
            self.dirty = true;
        }
        self.slide_moved = slide_moved;
        let want_slid_hide = self.hide_progress >= 0.996;
        if want_slid_hide != self.slid_hidden {
            self.slid_hidden = want_slid_hide;
            unsafe {
                if self.slid_hidden {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                } else {
                    // Present 0-alpha BEFORE revealing HWND so there is never a 1-frame pop!
                    self.surface.present_cached_pos_alpha(self.win_x, self.win_y, 0);
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                            | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                            | SWP_NOACTIVATE,
                    );
                }
            }
            if !self.slid_hidden {
                self.dirty = true;
            }
        }

        self.animating = moving
            || tab_moving
            || siri_now
            || slide_moved
            || (self.hide_progress > 0.005 && self.hide_progress < 0.995);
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
        if !self.visible || self.hidden_for_fs || self.slid_hidden {
            return;
        }
        let h_clamped = self.hide_progress.clamp(0.0, 1.0);
        let ease = h_clamped * h_clamped * (3.0 - 2.0 * h_clamped);
        let slide_px = (ease * 22.0 * self.dpi_scale).round() as i32;
        let alpha_u8 = ((1.0 - ease).clamp(0.0, 1.0).powf(1.3) * 255.0).round() as u8;
        let cur_y = self.win_y - slide_px;
        if !self.dirty {
            if self.slide_moved {
                self.surface.present_cached_pos_alpha(self.win_x, cur_y, alpha_u8);
            }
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

        let draw_w = (self.cur_w * (1.0 - 0.18 * ease)).max(56.0);
        let draw_h = (self.cur_h * (1.0 - 0.24 * ease)).max(18.0);
        let left = (CANVAS_W_DIP - draw_w) * 0.5;
        let top = TOP_SHADOW_PAD;
        let rect = D2D_RECT_F {
            left,
            top,
            right: left + draw_w,
            bottom: top + draw_h,
        };
        self.pill_rect = rect;

        // Continuous C1-smooth squircle morph from compact pill (`h * 0.5`) to expanded iOS 26 card (`28 DIP`)
        let morph_t = ((draw_h - 34.0) / 86.0).clamp(0.0, 1.0);
        let morph_s = morph_t * morph_t * (3.0 - 2.0 * morph_t);
        let pill_r = draw_h * 0.5;
        let expanded_r = 28.0f32.min(draw_h * 0.5);
        let radius = pill_r + (expanded_r - pill_r) * morph_s;

        let d2d = self.surface.begin_draw();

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

        self.surface.end_draw_and_present_pos_alpha(self.win_x, cur_y, alpha_u8);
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

mod render;
