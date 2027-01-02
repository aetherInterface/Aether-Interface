use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_BOTTOM,
    HWND_NOTOPMOST, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WINDOWPOS, WM_CHAR, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP,
    WM_WINDOWPOSCHANGING, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::config::{tr, AppConfig, Language, ReminderItem, WidgetKind, WidgetSize, WidgetStyle};
use crate::context_menu::{cursor_screen_point, show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    bitmap_and_accent_from_bytes, bitmap_from_file, draw_cover_squircle_bitmap, draw_glass_card,
    draw_liquid_glass_rim, draw_polygon_filled, draw_progress_ring, draw_soft_glow_ellipse,
    draw_soft_shadow, draw_sparkline, draw_squircle_bitmap, draw_text_aligned, draw_text_center,
    draw_text_left, draw_text_right, linear_gradient_brush, rgba, solid_brush, weight_bold,
    weight_light, weight_medium, weight_normal, weight_semibold, wide, with_rounded_clip,
    DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_capture, draw_sf_control_center, draw_sf_gamepad, draw_sf_gear, draw_sf_moon,
    draw_sf_search,
};
use crate::media_audio::{format_net_speed, AudioCommand, LiveSystemState, MediaAudioService};
use crate::shared::{AppAction, PowerPlan, SharedNetState, SharedTimer};
use crate::shell::{
    anchor_widget_above_desktop, copy_text_to_clipboard, downloads_dir_path, get_all_monitor_rects,
    get_dpi_scale, get_monitor_rect_for_point, get_system_uptime_secs, launch_path,
    list_local_drives, query_disk_c_usage, read_clipboard_text, DriveUsage,
};
use crate::spring::{Spring1D, SpringConfig};

const WIDGET_CLASS: &str = "AetherDesktopWidgetWnd";
const SHADOW_PAD: f32 = 12.0;
const CARD_RADIUS: f32 = 24.0;

struct SingleWidget {
    kind: WidgetKind,
    size_variant: WidgetSize,
    hwnd: HWND,
    surface: DCompSurface,
    backdrop_bmp: Option<ID2D1Bitmap>,
    backdrop_ver: u64,
    dpi_scale: f32,
    w_dip: f32,
    h_dip: f32,
    x_px: i32,
    y_px: i32,
    dragging: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    drag_moved: bool,
    snapped: bool,
    hovered: bool,
    hover_spring: Spring1D,
    last_anim: Instant,
    hover_local: Option<(f32, f32)>,
    dirty: bool,
}

pub struct WidgetManager {
    class_registered: bool,
    widgets: HashMap<WidgetKind, SingleWidget>,
    hwnd_to_kind: HashMap<isize, WidgetKind>,
    editing_notes: bool,
    adding_reminder: bool,
    reminder_draft: String,
    photo_bmp: Option<ID2D1Bitmap>,
    cached_photo_path: String,
    media_art_version: u64,
    media_art_bmp: Option<ID2D1Bitmap>,
    media_accent: [u8; 3],
    last_media_key: String,
    last_media_duration: f64,
    cpu_hist: Vec<f32>,
    ram_hist: Vec<f32>,
    ping_hist: Vec<f32>,
    disk_used_gb: f32,
    disk_total_gb: f32,
    drives: Vec<DriveUsage>,
    last_sys_poll: Instant,
    last_disk_poll: Instant,
    calendar_month_offset: i32,
    calendar_selected_day: Option<(i32, i32, i32)>,
    last_minute: u16,
    last_second: u16,
    last_timer_sec: u64,
    active_power_plan: PowerPlan,
}

impl WidgetManager {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            class_registered: false,
            widgets: HashMap::new(),
            hwnd_to_kind: HashMap::new(),
            editing_notes: false,
            adding_reminder: false,
            reminder_draft: String::new(),
            photo_bmp: None,
            cached_photo_path: String::new(),
            media_art_version: 0,
            media_art_bmp: None,
            media_accent: [250, 88, 106],
            last_media_key: String::new(),
            last_media_duration: 0.0,
            cpu_hist: vec![10.0; 14],
            ram_hist: vec![42.0; 14],
            ping_hist: vec![22.0; 14],
            disk_used_gb: 0.0,
            disk_total_gb: 1.0,
            drives: Vec::new(),
            last_sys_poll: now - Duration::from_secs(5),
            last_disk_poll: now - Duration::from_secs(30),
            calendar_month_offset: 0,
            calendar_selected_day: None,
            last_minute: 99,
            last_second: 99,
            last_timer_sec: u64::MAX,
            active_power_plan: PowerPlan::Balanced,
        }
    }

    pub fn set_active_power_plan(&mut self, plan: PowerPlan) {
        if self.active_power_plan != plan {
            self.active_power_plan = plan;
            self.mark_dirty(WidgetKind::BatteryPower);
        }
    }

    fn ensure_class(&mut self) {
        if self.class_registered {
            return;
        }
        unsafe {
            if let Ok(hinst) = GetModuleHandleW(None) {
                let cls = wide(WIDGET_CLASS);
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(widget_wnd_proc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(cls.as_ptr()),
                    ..Default::default()
                };
                RegisterClassExW(&wc);
                self.class_registered = true;
            }
        }
    }

    pub fn sync_with_config(&mut self, gfx: &GfxContext, cfg: &AppConfig) {
        self.ensure_class();

        for &kind in WidgetKind::all() {
            let placement = cfg.widget_placement(kind);
            let should_exist = cfg.show_widgets && placement.enabled;

            if should_exist {
                if let Some(w) = self.widgets.get_mut(&kind) {
                    let size_changed = w.size_variant != placement.size;
                    if size_changed {
                        let (cw, ch) = placement.size.dimensions();
                        w.size_variant = placement.size;
                        w.w_dip = cw + SHADOW_PAD * 2.0;
                        w.h_dip = ch + SHADOW_PAD * 2.0;
                        let w_px = (w.w_dip * w.dpi_scale).round() as i32;
                        let h_px = (w.h_dip * w.dpi_scale).round() as i32;
                        let _ = w.surface.resize_if_needed(w_px as u32, h_px as u32, w.dpi_scale);
                        unsafe {
                            let _ = SetWindowPos(
                                w.hwnd,
                                HWND_NOTOPMOST,
                                w.x_px,
                                w.y_px,
                                w_px,
                                h_px,
                                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                        }
                    } else if !w.dragging && (w.x_px != placement.x || w.y_px != placement.y) {
                        w.x_px = placement.x;
                        w.y_px = placement.y;
                        unsafe {
                            let _ = SetWindowPos(
                                w.hwnd,
                                HWND_NOTOPMOST,
                                w.x_px,
                                w.y_px,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                        }
                    }
                    unsafe {
                        let _ = ShowWindow(w.hwnd, SW_SHOWNOACTIVATE);
                    }
                    anchor_widget_above_desktop(w.hwnd);
                    w.dirty = true;
                } else if let Ok(sw) =
                    self.create_widget(gfx, kind, placement.size, placement.x, placement.y)
                {
                    self.hwnd_to_kind.insert(sw.hwnd.0 as isize, kind);
                    self.widgets.insert(kind, sw);
                }
            } else if let Some(sw) = self.widgets.remove(&kind) {
                self.hwnd_to_kind.remove(&(sw.hwnd.0 as isize));
                unsafe {
                    let _ = ShowWindow(sw.hwnd, SW_HIDE);
                    let _ = DestroyWindow(sw.hwnd);
                }
            }
        }
    }

    fn create_widget(
        &self,
        gfx: &GfxContext,
        kind: WidgetKind,
        size: WidgetSize,
        x_px: i32,
        y_px: i32,
    ) -> windows::core::Result<SingleWidget> {
        let (card_w, card_h) = size.dimensions();
        let total_w = card_w + SHADOW_PAD * 2.0;
        let total_h = card_h + SHADOW_PAD * 2.0;

        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(WIDGET_CLASS);
            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                x_px,
                y_px,
                total_w as i32,
                total_h as i32,
                None,
                None,
                hinst,
                None,
            )?;

            let dpi = get_dpi_scale(hwnd);
            let w_px = (total_w * dpi).round() as i32;
            let h_px = (total_h * dpi).round() as i32;
            let _ = SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                x_px,
                y_px,
                w_px,
                h_px,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let surface = DCompSurface::new(gfx, hwnd, w_px as u32, h_px as u32, dpi)?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            anchor_widget_above_desktop(hwnd);

            Ok(SingleWidget {
                kind,
                size_variant: size,
                hwnd,
                surface,
                backdrop_bmp: None,
                backdrop_ver: 0,
                dpi_scale: dpi,
                w_dip: total_w,
                h_dip: total_h,
                x_px,
                y_px,
                dragging: false,
                drag_offset_x: 0,
                drag_offset_y: 0,
                drag_moved: false,
                snapped: false,
                hovered: false,
                hover_spring: Spring1D::new(0.0),
                last_anim: Instant::now(),
                hover_local: None,
                dirty: true,
            })
        }
    }

    pub fn mark_all_dirty(&mut self) {
        for w in self.widgets.values_mut() {
            w.dirty = true;
        }
    }

    pub fn mark_dirty(&mut self, kind: WidgetKind) {
        if let Some(w) = self.widgets.get_mut(&kind) {
            w.dirty = true;
        }
    }

    /// Re-clamps all desktop widgets cleanly to their nearest connected monitor (supports multi-monitor!).
    pub fn clamp_all_to_monitor(&mut self, cfg: &mut AppConfig) {
        let mons: Vec<RECT> = get_all_monitor_rects().into_iter().map(|(r, _)| r).collect();
        let mut changed = false;
        for (&kind, sw) in self.widgets.iter_mut() {
            let w_px = (sw.w_dip * sw.dpi_scale).round() as i32;
            let h_px = (sw.h_dip * sw.dpi_scale).round() as i32;
            let (nx, ny) = clamp_rect_to_nearest_monitor(sw.x_px, sw.y_px, w_px, h_px, &mons);
            if nx != sw.x_px || ny != sw.y_px {
                sw.x_px = nx;
                sw.y_px = ny;
                let p = cfg.widget_placement_mut(kind);
                p.x = nx;
                p.y = ny;
                changed = true;
            }
            unsafe {
                let _ = SetWindowPos(
                    sw.hwnd,
                    HWND_NOTOPMOST,
                    sw.x_px,
                    sw.y_px,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            anchor_widget_above_desktop(sw.hwnd);
            sw.dirty = true;
        }
        if changed {
            cfg.save();
        }
    }

    /// Re-anchors all desktop widgets cleanly above `Progman` (e.g. after `explorer.exe` restarts).
    pub fn reanchor_all(&self) {
        for sw in self.widgets.values() {
            anchor_widget_above_desktop(sw.hwnd);
        }
    }

    pub fn active_count(&self) -> usize {
        self.widgets.len()
    }

    pub fn is_animating(&self) -> bool {
        self.widgets
            .values()
            .any(|sw| sw.dragging || sw.hover_spring.is_moving(SpringConfig::SCALAR_FAST))
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        net: &SharedNetState,
        live: &LiveSystemState,
        timer: &SharedTimer,
        wallpaper_glass: &crate::liquid_glass::WallpaperGlassCache,
    ) {
        if !cfg.show_widgets || self.widgets.is_empty() {
            return;
        }
        let use_wp_refraction = matches!(cfg.widget_style, WidgetStyle::LiquidClear | WidgetStyle::Glass)
            && wallpaper_glass.version > 0
            && !crate::shell::is_live_wallpaper_running();
        if use_wp_refraction {
            for sw in self.widgets.values_mut() {
                if sw.backdrop_ver != wallpaper_glass.version || sw.backdrop_bmp.is_none() {
                    sw.backdrop_bmp = wallpaper_glass.build_blurred_bitmap(gfx, &sw.surface.d2d);
                    sw.backdrop_ver = wallpaper_glass.version;
                    sw.dirty = true;
                }
            }
        }

        let now = Instant::now();
        let lt = unsafe { GetLocalTime() };
        if lt.wMinute != self.last_minute {
            self.last_minute = lt.wMinute;
            self.mark_dirty(WidgetKind::Calendar);
            self.mark_dirty(WidgetKind::WorldClocks);
        }
        if lt.wSecond != self.last_second {
            self.last_second = lt.wSecond;
            if self.widgets.contains_key(&WidgetKind::WorldClocks) {
                self.mark_dirty(WidgetKind::WorldClocks);
            }
            if self.widgets.contains_key(&WidgetKind::NowPlaying) && live.media.is_playing {
                self.mark_dirty(WidgetKind::NowPlaying);
            }
        }
        let tsec = ((timer.remaining_secs.ceil() as u64) << 24)
            ^ (((timer.sw_elapsed_secs * 10.0).floor() as u64) << 2)
            ^ if timer.stopwatch_mode { 2 } else { 0 }
            ^ if timer.sw_running || timer.running { 1 } else { 0 };
        if tsec != self.last_timer_sec {
            self.last_timer_sec = tsec;
            self.mark_dirty(WidgetKind::Timer);
        }

        // SystemMonitor, BatteryPower & GamingHub live telemetry updates (ONLY while enabled!)
        let want_sys = self.widgets.contains_key(&WidgetKind::SystemMonitor)
            || self.widgets.contains_key(&WidgetKind::BatteryPower)
            || self.widgets.contains_key(&WidgetKind::GamingHub);
        if want_sys {
            if now.duration_since(self.last_sys_poll) >= Duration::from_millis(1200) {
                self.last_sys_poll = now;
                self.cpu_hist.push(live.telemetry.sys_cpu_pct.clamp(1.0, 100.0));
                if self.cpu_hist.len() > 24 {
                    self.cpu_hist.remove(0);
                }
                self.ram_hist.push((live.telemetry.sys_ram_pct as f32).clamp(1.0, 100.0));
                if self.ram_hist.len() > 24 {
                    self.ram_hist.remove(0);
                }
                if let Some(ms) = live.telemetry.net_ping_ms {
                    self.ping_hist.push((ms as f32).clamp(1.0, 250.0));
                    if self.ping_hist.len() > 24 {
                        self.ping_hist.remove(0);
                    }
                }
                self.mark_dirty(WidgetKind::SystemMonitor);
                self.mark_dirty(WidgetKind::BatteryPower);
                self.mark_dirty(WidgetKind::GamingHub);
            }
            if now.duration_since(self.last_disk_poll) >= Duration::from_secs(10) {
                self.last_disk_poll = now;
                let (u, t) = query_disk_c_usage();
                self.disk_used_gb = u;
                self.disk_total_gb = t;
                self.drives = list_local_drives();
            }
        }

        // NowPlaying album art + track change sync (ONLY while NowPlaying widget is enabled!)
        self.last_media_duration = live.media.duration_secs;
        if let Some(nw) = self.widgets.get(&WidgetKind::NowPlaying) {
            let mkey = format!("{}|{}|{}", live.media.title, live.media.is_playing, live.media.art_version);
            if mkey != self.last_media_key {
                self.last_media_key = mkey;
                if live.media.art_version != self.media_art_version || self.media_art_bmp.is_none() {
                    self.media_art_version = live.media.art_version;
                    if let Some((bmp, acc)) =
                        bitmap_and_accent_from_bytes(gfx, &nw.surface.d2d, &live.media.art_bytes)
                    {
                        self.media_art_bmp = Some(bmp);
                        self.media_accent = acc;
                    } else {
                        self.media_art_bmp = None;
                        self.media_accent = [250, 88, 106];
                    }
                }
                self.mark_dirty(WidgetKind::NowPlaying);
            }
        } else if self.media_art_bmp.is_some() {
            self.media_art_bmp = None;
        }

        // Smooth lightweight cursor hover check so S/M/L quick-resize pill appears only on hover!
        let mut cursor = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cursor);
        }
        for sw in self.widgets.values_mut() {
            let lx = (cursor.x - sw.x_px) as f32 / sw.dpi_scale;
            let ly = (cursor.y - sw.y_px) as f32 / sw.dpi_scale;
            let inside = !sw.dragging
                && lx >= SHADOW_PAD
                && lx <= sw.w_dip - SHADOW_PAD
                && ly >= SHADOW_PAD
                && ly <= sw.h_dip - SHADOW_PAD;
            let next_hl = if inside { Some((lx, ly)) } else { None };
            let pill_changed = if inside && sw.hovered {
                // Only redraw on hover movement inside interactive zones (S/M/L pill, QuickLaunch, Reminders ×, NowPlaying seekbar)
                let card_r = sw.w_dip - SHADOW_PAD;
                let in_pill_now = lx >= card_r - 82.0 && ly <= SHADOW_PAD + 34.0;
                let in_pill_prev = sw
                    .hover_local
                    .map(|(px, py)| px >= card_r - 82.0 && py <= SHADOW_PAD + 34.0)
                    .unwrap_or(false);
                let moved = sw
                    .hover_local
                    .map(|(px, py)| (px - lx).abs() > 2.5 || (py - ly).abs() > 2.5)
                    .unwrap_or(false);
                let interactive_hover = moved
                    && matches!(
                        sw.kind,
                        WidgetKind::QuickLaunch | WidgetKind::Reminders | WidgetKind::NowPlaying
                    );
                in_pill_now || in_pill_prev || interactive_hover
            } else {
                false
            };
            if inside != sw.hovered || pill_changed {
                if inside != sw.hovered {
                    sw.last_anim = now;
                }
                sw.hovered = inside;
                sw.dirty = true;
            }
            sw.hover_local = next_hl;
            sw.hover_spring.set_target(if sw.hovered && !sw.dragging { 1.0 } else { 0.0 });
            if sw.hover_spring.is_moving(SpringConfig::SCALAR_FAST) {
                let dt = crate::motion::frame_dt();
                sw.last_anim = now;
                if sw.hover_spring.step(dt, SpringConfig::SCALAR_FAST) {
                    sw.dirty = true;
                }
            } else {
                sw.last_anim = now;
            }
        }

        if cfg.photo_path != self.cached_photo_path {
            self.cached_photo_path = cfg.photo_path.clone();
            if let Some(pw) = self.widgets.get(&WidgetKind::Photos) {
                self.photo_bmp = bitmap_from_file(gfx, &pw.surface.d2d, &cfg.photo_path);
            } else {
                self.photo_bmp = None;
            }
            self.mark_dirty(WidgetKind::Photos);
        } else if !cfg.photo_path.is_empty() && self.photo_bmp.is_none() {
            if let Some(pw) = self.widgets.get(&WidgetKind::Photos) {
                self.photo_bmp = bitmap_from_file(gfx, &pw.surface.d2d, &cfg.photo_path);
            }
        }

        let editing_notes = self.editing_notes;
        let adding_reminder = self.adding_reminder;
        let reminder_draft = self.reminder_draft.clone();
        let photo_bmp = self.photo_bmp.clone();
        let media_bmp = self.media_art_bmp.clone();
        let media_acc = self.media_accent;
        let cpu_hist = self.cpu_hist.clone();
        let ram_hist = self.ram_hist.clone();
        let ping_hist = self.ping_hist.clone();
        let disk_used = self.disk_used_gb;
        let disk_total = self.disk_total_gb;
        let drives = self.drives.clone();
        let cal_offset = self.calendar_month_offset;
        let cal_selected = self.calendar_selected_day;
        let power_plan = self.active_power_plan;

        for sw in self.widgets.values_mut() {
            if !sw.dirty {
                continue;
            }
            sw.dirty = false;

            let card = D2D_RECT_F {
                left: SHADOW_PAD,
                top: SHADOW_PAD,
                right: sw.w_dip - SHADOW_PAD,
                bottom: sw.h_dip - SHADOW_PAD,
            };

            let d2d = sw.surface.begin_draw();

            if use_wp_refraction && !matches!(sw.kind, WidgetKind::Weather | WidgetKind::Photos) {
                if let Some(bmp) = sw.backdrop_bmp.as_ref() {
                    let sz = unsafe { bmp.GetSize() };
                    let mon = get_monitor_rect_for_point(POINT {
                        x: sw.x_px + 24,
                        y: sw.y_px + 24,
                    });
                    let src = crate::liquid_glass::map_monitor_backdrop_src(
                        card,
                        sw.x_px,
                        sw.y_px,
                        sw.dpi_scale,
                        mon,
                        sz.width,
                        sz.height,
                    );
                    let refract_a = if cfg.widget_style == WidgetStyle::LiquidClear { 0.72 } else { 0.48 };
                    with_rounded_clip(gfx, &d2d, card, CARD_RADIUS, || unsafe {
                        d2d.DrawBitmap(
                            bmp,
                            Some(&card),
                            refract_a,
                            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            Some(&src),
                        );
                    });
                }
            }

            match sw.kind {
                WidgetKind::Weather => render_ios_weather(gfx, &d2d, card, sw.size_variant, cfg, net),
                WidgetKind::Calendar => render_ios_calendar(
                    gfx, &d2d, card, sw.size_variant, cfg, cal_offset, cal_selected,
                ),
                WidgetKind::Stocks => render_ios_stocks(gfx, &d2d, card, sw.size_variant, cfg, net),
                WidgetKind::WorldClocks => render_ios_world_clocks(gfx, &d2d, card, sw.size_variant, cfg),
                WidgetKind::Notes => render_ios_notes(gfx, &d2d, card, sw.size_variant, cfg, editing_notes),
                WidgetKind::Reminders => render_ios_reminders(
                    gfx, &d2d, card, sw.size_variant, cfg, adding_reminder, &reminder_draft, sw.hover_local,
                ),
                WidgetKind::Timer => render_ios_timer(gfx, &d2d, card, sw.size_variant, cfg, timer),
                WidgetKind::Photos => render_ios_photos(gfx, &d2d, card, cfg, photo_bmp.as_ref(), sw.hovered),
                WidgetKind::SystemMonitor => render_ios_system_monitor(
                    gfx, &d2d, card, sw.size_variant, cfg, live, &cpu_hist, &ram_hist, disk_used, disk_total,
                ),
                WidgetKind::NowPlaying => render_ios_now_playing(
                    gfx, &d2d, card, sw.size_variant, cfg, live, media_bmp.as_ref(), media_acc, sw.hover_local,
                ),
                WidgetKind::QuickLaunch => render_ios_quick_launch(gfx, &d2d, card, sw.size_variant, cfg, sw.hover_local),
                WidgetKind::BatteryPower => render_ios_battery_power(
                    gfx, &d2d, card, sw.size_variant, cfg, live, disk_used, disk_total, &drives, power_plan, sw.hover_local,
                ),
                WidgetKind::GamingHub => render_ios_gaming_hub(
                    gfx, &d2d, card, sw.size_variant, cfg, live, &cpu_hist, &ram_hist, &ping_hist,
                ),
            }

            // Sleek 240 Hz macOS Liquid Glass hover rim + spring-gliding S · M · L quick-resize pill!
            let hov_t = sw.hover_spring.pos.clamp(0.0, 1.0);
            if sw.dragging && sw.snapped {
                // Tactile glowing magnetic snap outline when aligned to edge or sibling widget!
                let [ar, ag, ab] = cfg.accent_rgb();
                if let Some(sb) = solid_brush(&d2d, rgba(ar, ag, ab, 0.92)) {
                    let srr = D2D1_ROUNDED_RECT { rect: card, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS };
                    unsafe { d2d.DrawRoundedRectangle(&srr, &sb, 2.0, None); }
                }
            } else if hov_t > 0.015 && !sw.dragging {
                draw_liquid_glass_rim(
                    &d2d,
                    card,
                    CARD_RADIUS,
                    0.34 * hov_t,
                    0.12 * hov_t,
                    0.22 * hov_t,
                    1.15,
                );
                draw_hover_size_pill(
                    gfx,
                    &d2d,
                    card,
                    sw.size_variant,
                    sw.hover_local,
                    cfg.accent_rgb(),
                    hov_t,
                );
            }

            let alpha_u8 = (cfg.widget_opacity.clamp(0.55, 1.0) * 255.0).round() as u8;
            sw.surface.end_draw_and_present_alpha(gfx, alpha_u8);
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
        cfg: &mut AppConfig,
        timer: &mut SharedTimer,
        media_svc: &MediaAudioService,
        actions: &mut Vec<AppAction>,
    ) -> Option<LRESULT> {
        let Some(&kind) = self.hwnd_to_kind.get(&(hwnd.0 as isize)) else {
            return None;
        };

        match msg {
            WM_MOUSEACTIVATE => {
                if kind == WidgetKind::Notes || (kind == WidgetKind::Reminders && self.adding_reminder) {
                    return None;
                }
                return Some(LRESULT(MA_NOACTIVATE as isize));
            }
            WM_LBUTTONDOWN => {
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    SetCapture(hwnd);
                }
                if let Some(sw) = self.widgets.get_mut(&kind) {
                    sw.dragging = !cfg.widgets_locked;
                    sw.drag_moved = false;
                    sw.drag_offset_x = pt.x - sw.x_px;
                    sw.drag_offset_y = pt.y - sw.y_px;
                }
                if kind == WidgetKind::Notes {
                    self.editing_notes = true;
                    self.adding_reminder = false;
                    unsafe {
                        let _ = SetForegroundWindow(hwnd);
                        let _ = SetFocus(hwnd);
                    }
                    self.mark_dirty(WidgetKind::Notes);
                    self.mark_dirty(WidgetKind::Reminders);
                } else {
                    if self.editing_notes {
                        self.editing_notes = false;
                        self.mark_dirty(WidgetKind::Notes);
                    }
                    if kind != WidgetKind::Reminders && self.adding_reminder {
                        self.adding_reminder = false;
                        self.reminder_draft.clear();
                        self.mark_dirty(WidgetKind::Reminders);
                    }
                }
                return Some(LRESULT(0));
            }
            WM_MOUSEMOVE => {
                let is_dragging = self.widgets.get(&kind).map(|w| w.dragging).unwrap_or(false);
                if is_dragging {
                    let mut pt = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut pt);
                    }
                    let (raw_x, raw_y, w_px, h_px) = {
                        let sw = &self.widgets[&kind];
                        (
                            pt.x - sw.drag_offset_x,
                            pt.y - sw.drag_offset_y,
                            (sw.w_dip * sw.dpi_scale).round() as i32,
                            (sw.h_dip * sw.dpi_scale).round() as i32,
                        )
                    };
                    let (nx, ny, did_snap) = self.snap_position(kind, raw_x, raw_y, w_px, h_px, Some(pt));
                    if let Some(sw) = self.widgets.get_mut(&kind) {
                        if (nx - sw.x_px).abs() > 2 || (ny - sw.y_px).abs() > 2 {
                            sw.drag_moved = true;
                        }
                        if sw.snapped != did_snap {
                            sw.snapped = did_snap;
                            sw.dirty = true;
                        }
                        sw.x_px = nx;
                        sw.y_px = ny;
                        unsafe {
                            let _ = SetWindowPos(
                                sw.hwnd,
                                HWND_NOTOPMOST,
                                nx,
                                ny,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                    }
                }
                return Some(LRESULT(0));
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                anchor_widget_above_desktop(hwnd);
                let (was_moved, lx, ly, w_dip, h_dip, sz_var) = {
                    let lx = (lparam.0 & 0xFFFF) as i16 as f32;
                    let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    if let Some(sw) = self.widgets.get_mut(&kind) {
                        sw.dragging = false;
                        if sw.snapped {
                            sw.snapped = false;
                            sw.dirty = true;
                        }
                        let moved = sw.drag_moved;
                        let (x, y) = (sw.x_px, sw.y_px);
                        let dpi = sw.dpi_scale;
                        let (wd, hd, sv) = (sw.w_dip, sw.h_dip, sw.size_variant);
                        if moved {
                            // Settle cleanly inside whichever connected monitor the widget was dropped onto!
                            let mons: Vec<RECT> = get_all_monitor_rects().into_iter().map(|(r, _)| r).collect();
                            let w_px = (wd * dpi).round() as i32;
                            let h_px = (hd * dpi).round() as i32;
                            let (fx, fy) = clamp_rect_to_nearest_monitor(x, y, w_px, h_px, &mons);
                            sw.x_px = fx;
                            sw.y_px = fy;
                            if fx != x || fy != y {
                                unsafe {
                                    let _ = SetWindowPos(
                                        sw.hwnd,
                                        HWND_NOTOPMOST,
                                        fx,
                                        fy,
                                        0,
                                        0,
                                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                    );
                                }
                            }
                            let p = cfg.widget_placement_mut(kind);
                            p.x = fx;
                            p.y = fy;
                            cfg.save();
                            actions.push(AppAction::SyncDesktopIcons);
                        }
                        (moved, lx / dpi, ly / dpi, wd, hd, sv)
                    } else {
                        (false, 0.0, 0.0, 200.0, 200.0, WidgetSize::Small)
                    }
                };

                if !was_moved {
                    // Check 1-click hover floating S · M · L quick-resize pill in top-right corner!
                    let card_r = w_dip - SHADOW_PAD;
                    let pill = hover_size_pill_rect(card_r);
                    if lx >= pill.left && lx <= pill.right && ly >= pill.top && ly <= pill.bottom {
                        let seg_w = (pill.right - pill.left - 4.0) / 3.0;
                        let idx = (((lx - (pill.left + 2.0)) / seg_w).floor() as i32).clamp(0, 2) as usize;
                        let new_sz = [WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large][idx];
                        if new_sz != sz_var {
                            cfg.widget_placement_mut(kind).size = new_sz;
                            cfg.save();
                            actions.push(AppAction::SyncWidgetsVisibility);
                        }
                        return Some(LRESULT(0));
                    }

                    match kind {
                        WidgetKind::Weather => actions.push(AppAction::RefreshNetData),
                        WidgetKind::Calendar => {
                            let pending_indices: Vec<usize> = cfg
                                .reminders
                                .iter()
                                .enumerate()
                                .filter(|(_, r)| !r.done)
                                .map(|(idx, _)| idx)
                                .collect();
                            let mut checked_idx: Option<usize> = None;

                            if sz_var == WidgetSize::Small {
                                if ly >= SHADOW_PAD + 92.0 {
                                    let row = ((ly - (SHADOW_PAD + 92.0)) / 34.0) as usize;
                                    if row < 2 {
                                        checked_idx = pending_indices.get(row).copied();
                                    }
                                }
                            } else if sz_var == WidgetSize::Medium {
                                if lx >= SHADOW_PAD + 152.0 && ly >= SHADOW_PAD + 36.0 {
                                    let row = ((ly - (SHADOW_PAD + 36.0)) / 31.0) as usize;
                                    if row < 4 {
                                        checked_idx = pending_indices.get(row).copied();
                                    }
                                }
                            } else if sz_var == WidgetSize::Large {
                                let card_r = w_dip - SHADOW_PAD;
                                let lt = unsafe { GetLocalTime() };
                                let total_m = (lt.wYear as i32) * 12 + (lt.wMonth as i32 - 1) + self.calendar_month_offset;
                                let disp_y = total_m.div_euclid(12);
                                let disp_m = total_m.rem_euclid(12) + 1;
                                if (SHADOW_PAD + 8.0..=SHADOW_PAD + 38.0).contains(&ly) {
                                    // Interactive month browser buttons in top-right of Large Calendar header
                                    if lx >= card_r - 122.0 && lx < card_r - 82.0 && (self.calendar_month_offset != 0 || self.calendar_selected_day.is_some()) {
                                        self.calendar_month_offset = 0;
                                        self.calendar_selected_day = None;
                                        self.mark_dirty(WidgetKind::Calendar);
                                    } else if lx >= card_r - 78.0 && lx < card_r - 44.0 {
                                        self.calendar_month_offset = (self.calendar_month_offset - 1).clamp(-60, 60);
                                        self.mark_dirty(WidgetKind::Calendar);
                                    } else if lx >= card_r - 44.0 && lx <= card_r - 10.0 {
                                        self.calendar_month_offset = (self.calendar_month_offset + 1).clamp(-60, 60);
                                        self.mark_dirty(WidgetKind::Calendar);
                                    }
                                } else if (SHADOW_PAD + 60.0..=SHADOW_PAD + 216.0).contains(&ly) {
                                    // Click any day in the month grid to select/inspect it!
                                    let pad = 16.0;
                                    let grid_w = (w_dip - SHADOW_PAD * 2.0 - pad * 2.0).max(70.0);
                                    let cell_w = grid_w / 7.0;
                                    let col = ((lx - (SHADOW_PAD + pad)) / cell_w).floor() as i32;
                                    let row = ((ly - (SHADOW_PAD + 60.0)) / 26.0).floor() as i32;
                                    if (0..7).contains(&col) && (0..6).contains(&row) {
                                        let first_col = weekday_monday_zero(disp_y, disp_m, 1);
                                        let total_days = days_in_month(disp_y, disp_m);
                                        let d = row * 7 + col - first_col + 1;
                                        if (1..=total_days).contains(&d) {
                                            let picked = (disp_y, disp_m, d);
                                            if self.calendar_selected_day == Some(picked) {
                                                self.calendar_selected_day = None;
                                            } else {
                                                self.calendar_selected_day = Some(picked);
                                            }
                                            self.mark_dirty(WidgetKind::Calendar);
                                        }
                                    }
                                } else if ly >= SHADOW_PAD + 254.0 {
                                    let row = ((ly - (SHADOW_PAD + 254.0)) / 33.0) as usize;
                                    if row < 3 {
                                        checked_idx = pending_indices.get(row).copied();
                                    }
                                }
                            }

                            if let Some(ri) = checked_idx {
                                if let Some(rem) = cfg.reminders.get_mut(ri) {
                                    rem.done = true;
                                    cfg.save();
                                    self.mark_dirty(WidgetKind::Calendar);
                                    self.mark_dirty(WidgetKind::Reminders);
                                    actions.push(AppAction::ShowIslandToast(
                                        tr(cfg.language, "Recordatorio completado", "Reminder completed").into(),
                                        [48, 209, 88],
                                    ));
                                }
                            }
                        }
                        WidgetKind::Stocks => {
                            // Clicking a row in Medium/Large promotes that stock to #1 Hero chart!
                            if cfg.stock_tickers.len() > 1 {
                                let list_top = if sz_var == WidgetSize::Large { SHADOW_PAD + 188.0 } else { SHADOW_PAD + 24.0 };
                                let list_h = (h_dip - SHADOW_PAD - list_top - 8.0).max(30.0);
                                if ly >= list_top {
                                    let row_h = list_h / (cfg.stock_tickers.len().clamp(1, 3) as f32);
                                    let idx = ((ly - list_top) / row_h) as usize;
                                    if idx > 0 && idx < cfg.stock_tickers.len() {
                                        let picked = cfg.stock_tickers.remove(idx);
                                        cfg.stock_tickers.insert(0, picked);
                                        cfg.save();
                                        actions.push(AppAction::RefreshNetData);
                                    }
                                }
                            }
                        }
                        WidgetKind::QuickLaunch => {
                            let (cols, rows) = match sz_var {
                                WidgetSize::Small => (2usize, 2usize),
                                WidgetSize::Medium => (4, 2),
                                WidgetSize::Large => (4, 2),
                            };
                            let top_pad = if sz_var == WidgetSize::Large { 44.0 } else { 14.0 };
                            let grid_l = SHADOW_PAD + 14.0;
                            let grid_t = SHADOW_PAD + top_pad;
                            let grid_w = (w_dip - SHADOW_PAD * 2.0 - 28.0).max(40.0);
                            let grid_h = (h_dip - SHADOW_PAD * 2.0 - top_pad - 14.0).max(40.0);
                            if lx >= grid_l && ly >= grid_t {
                                let c = (((lx - grid_l) / (grid_w / cols as f32)) as usize).min(cols - 1);
                                let r = (((ly - grid_t) / (grid_h / rows as f32)) as usize).min(rows - 1);
                                let idx = r * cols + c;
                                match idx {
                                    0 => launch_path(r"C:\Windows\explorer.exe", ""),
                                    1 => launch_path(r"C:\Windows\System32\cmd.exe", ""),
                                    2 => actions.push(AppAction::OpenSpotlight),
                                    3 => actions.push(AppAction::OpenSettings),
                                    4 => launch_path(&downloads_dir_path().to_string_lossy(), ""),
                                    5 => actions.push(AppAction::OpenTrash),
                                    6 => actions.push(AppAction::Screenshot),
                                    7 => launch_path(r"C:\Windows\System32\calc.exe", ""),
                                    _ => {}
                                }
                            }
                        }
                        WidgetKind::Reminders => {
                            // Header 1-click "Limpiar (N)" pill when completed items exist in Medium/Large
                            let done_cnt = cfg.reminders.iter().filter(|r| r.done).count();
                            let clear_hit = sz_var != WidgetSize::Small
                                && done_cnt > 0
                                && lx >= w_dip - SHADOW_PAD - 134.0
                                && lx <= w_dip - SHADOW_PAD - 52.0
                                && (SHADOW_PAD + 12.0..=SHADOW_PAD + 36.0).contains(&ly);
                            // Floating iOS "+" add button at bottom-right corner
                            let fab_cx = w_dip - SHADOW_PAD - 24.0;
                            let fab_cy = h_dip - SHADOW_PAD - 24.0;
                            let dx = lx - fab_cx;
                            let dy = ly - fab_cy;
                            if clear_hit {
                                cfg.reminders.retain(|r| !r.done);
                                cfg.save();
                                self.mark_dirty(WidgetKind::Reminders);
                                self.mark_dirty(WidgetKind::Calendar);
                                actions.push(AppAction::ShowIslandToast(
                                    tr(cfg.language, "Completados limpiados", "Cleared completed").into(),
                                    [48, 209, 88],
                                ));
                            } else if dx * dx + dy * dy <= 16.0 * 16.0 {
                                self.adding_reminder = !self.adding_reminder;
                                self.reminder_draft.clear();
                                if self.adding_reminder {
                                    unsafe {
                                        let _ = SetForegroundWindow(hwnd);
                                        let _ = SetFocus(hwnd);
                                    }
                                }
                                self.mark_dirty(WidgetKind::Reminders);
                            } else {
                                let header_h = if sz_var == WidgetSize::Large { 58.0 } else { 46.0 }
                                    + if self.adding_reminder { 34.0 } else { 0.0 };
                                let row_h = if sz_var == WidgetSize::Small { 34.0 } else { 32.0 };
                                let rel_y = ly - (SHADOW_PAD + header_h);
                                if rel_y >= 0.0 {
                                    let idx = (rel_y / row_h) as usize;
                                    if idx < cfg.reminders.len() {
                                        // Right-edge hover "×" button removes that single reminder cleanly!
                                        if lx >= w_dip - SHADOW_PAD - 34.0 {
                                            cfg.reminders.remove(idx);
                                        } else {
                                            cfg.reminders[idx].done = !cfg.reminders[idx].done;
                                        }
                                        cfg.save();
                                        self.mark_dirty(WidgetKind::Reminders);
                                        self.mark_dirty(WidgetKind::Calendar);
                                    }
                                }
                            }
                        }
                        WidgetKind::Timer => {
                            let card_r = w_dip - SHADOW_PAD;
                            let card_b = h_dip - SHADOW_PAD;
                            if timer.stopwatch_mode {
                                match sz_var {
                                    WidgetSize::Small => {
                                        if ly > card_b - 48.0 && lx > w_dip * 0.54 {
                                            if timer.sw_running { timer.sw_record_lap(); } else { timer.sw_reset(); }
                                        } else {
                                            timer.sw_toggle();
                                        }
                                    }
                                    WidgetSize::Medium => {
                                        let right_x = SHADOW_PAD + 172.0;
                                        if lx >= right_x && ly < SHADOW_PAD + 84.0 {
                                            if lx < right_x + 112.0 {
                                                timer.sw_toggle();
                                            } else if timer.sw_running {
                                                timer.sw_record_lap();
                                            } else {
                                                timer.sw_reset();
                                            }
                                        } else if lx >= right_x && ly >= SHADOW_PAD + 84.0 {
                                            timer.stopwatch_mode = false;
                                        } else {
                                            timer.sw_toggle();
                                        }
                                    }
                                    WidgetSize::Large => {
                                        if ly >= card_b - 48.0 {
                                            timer.stopwatch_mode = false;
                                        } else if ly >= card_b - 96.0 {
                                            if lx < w_dip * 0.55 {
                                                timer.sw_toggle();
                                            } else if timer.sw_running {
                                                timer.sw_record_lap();
                                            } else {
                                                timer.sw_reset();
                                            }
                                        } else {
                                            timer.sw_toggle();
                                        }
                                    }
                                }
                            } else {
                                match sz_var {
                                    WidgetSize::Small => {
                                        if ly > card_b - 48.0 && lx > w_dip * 0.54 {
                                            timer.reset();
                                        } else {
                                            timer.toggle_pause();
                                        }
                                    }
                                    WidgetSize::Medium => {
                                        let right_x = SHADOW_PAD + 172.0;
                                        if lx >= right_x {
                                            if ly < SHADOW_PAD + 84.0 {
                                                if lx < right_x + 112.0 {
                                                    timer.toggle_pause();
                                                } else {
                                                    timer.reset();
                                                }
                                            } else {
                                                // 2x2 quick presets (5, 10, 25, 45)
                                                let col = if lx < right_x + (card_r - right_x) * 0.5 { 0 } else { 1 };
                                                let row = if ly < SHADOW_PAD + 124.0 { 0 } else { 1 };
                                                let mins = [5u64, 10, 25, 45][row * 2 + col];
                                                timer.start_minutes(mins);
                                            }
                                        } else {
                                            timer.toggle_pause();
                                        }
                                    }
                                    WidgetSize::Large => {
                                        if ly >= card_b - 48.0 {
                                            // 4 bottom preset pills
                                            let rel = ((lx - SHADOW_PAD - 16.0) / ((card_r - SHADOW_PAD - 32.0) / 4.0)) as usize;
                                            let mins = [5u64, 10, 25, 45][rel.min(3)];
                                            timer.start_minutes(mins);
                                        } else if ly >= card_b - 96.0 {
                                            if lx < w_dip * 0.55 {
                                                timer.toggle_pause();
                                            } else {
                                                timer.reset();
                                            }
                                        } else {
                                            timer.toggle_pause();
                                        }
                                    }
                                }
                            }
                            self.mark_dirty(WidgetKind::Timer);
                        }
                        WidgetKind::Photos => {
                            if cfg.photo_path.is_empty() {
                                actions.push(AppAction::PickPhotoWidgetImage);
                            } else {
                                // iOS 18 Featured Photos Slideshow: click left/right edge to browse sibling photos in same folder!
                                let dir = if lx < w_dip * 0.42 { -1isize } else { 1isize };
                                if let Some(next_p) = cycle_sibling_photo(&cfg.photo_path, dir) {
                                    cfg.photo_path = next_p;
                                    cfg.save();
                                    self.mark_dirty(WidgetKind::Photos);
                                }
                            }
                        }
                        WidgetKind::NowPlaying => {
                            let card_l = SHADOW_PAD;
                            let card_r = w_dip - SHADOW_PAD;
                            let card_b = h_dip - SHADOW_PAD;
                            match sz_var {
                                WidgetSize::Small => media_svc.send(AudioCommand::MediaPlayPause),
                                WidgetSize::Medium => {
                                    let ctrl_l = card_l + 150.0;
                                    let ctrl_w = (card_r - ctrl_l - 12.0).max(60.0);
                                    let bar_l = card_l + 160.0;
                                    let bar_r = card_r - 16.0;
                                    if self.last_media_duration > 1.0
                                        && lx >= bar_l - 4.0
                                        && lx <= bar_r + 4.0
                                        && (SHADOW_PAD + 88.0..=SHADOW_PAD + 116.0).contains(&ly)
                                    {
                                        let frac = ((lx - bar_l) / (bar_r - bar_l).max(1.0)).clamp(0.0, 1.0) as f64;
                                        media_svc.send(AudioCommand::MediaSeek(frac * self.last_media_duration));
                                    } else if lx >= ctrl_l && ly >= card_b - 58.0 {
                                        let rel = (lx - ctrl_l) / ctrl_w;
                                        if rel < 0.33 {
                                            media_svc.send(AudioCommand::MediaPrev);
                                        } else if rel > 0.67 {
                                            media_svc.send(AudioCommand::MediaNext);
                                        } else {
                                            media_svc.send(AudioCommand::MediaPlayPause);
                                        }
                                    } else {
                                        media_svc.send(AudioCommand::MediaPlayPause);
                                    }
                                }
                                WidgetSize::Large => {
                                    let bar_l = card_l + 20.0;
                                    let bar_r = card_r - 20.0;
                                    if self.last_media_duration > 1.0
                                        && lx >= bar_l - 4.0
                                        && lx <= bar_r + 4.0
                                        && (SHADOW_PAD + 264.0..=SHADOW_PAD + 292.0).contains(&ly)
                                    {
                                        let frac = ((lx - bar_l) / (bar_r - bar_l).max(1.0)).clamp(0.0, 1.0) as f64;
                                        media_svc.send(AudioCommand::MediaSeek(frac * self.last_media_duration));
                                    } else if ly >= card_b - 68.0 {
                                        let cx = (card_l + card_r) * 0.5;
                                        if lx < cx - 34.0 {
                                            media_svc.send(AudioCommand::MediaPrev);
                                        } else if lx > cx + 34.0 {
                                            media_svc.send(AudioCommand::MediaNext);
                                        } else {
                                            media_svc.send(AudioCommand::MediaPlayPause);
                                        }
                                    } else {
                                        media_svc.send(AudioCommand::MediaPlayPause);
                                    }
                                }
                            }
                            self.mark_dirty(WidgetKind::NowPlaying);
                        }
                        WidgetKind::SystemMonitor => {
                            launch_path("taskmgr.exe", "");
                        }
                        WidgetKind::BatteryPower => {
                            let card_l = SHADOW_PAD;
                            let card_r = w_dip - SHADOW_PAD;
                            let card_b = h_dip - SHADOW_PAD;
                            if sz_var == WidgetSize::Medium && ly >= card_b - 34.0 {
                                let next = self.active_power_plan.next();
                                self.active_power_plan = next;
                                self.mark_dirty(WidgetKind::BatteryPower);
                                actions.push(AppAction::SetPowerPlan(next));
                            } else if sz_var == WidgetSize::Large {
                                // Bottom 3-segment Windows Power Plan Switcher (Ahorro | Equilibrado | Alto Rend.)
                                if ly >= card_b - 44.0 {
                                    let inner_w = (card_r - card_l - 32.0).max(60.0);
                                    let rel = ((lx - (card_l + 16.0)) / inner_w).clamp(0.0, 0.999);
                                    let picked = match (rel * 3.0) as usize {
                                        0 => PowerPlan::PowerSaver,
                                        1 => PowerPlan::Balanced,
                                        _ => PowerPlan::HighPerformance,
                                    };
                                    self.active_power_plan = picked;
                                    self.mark_dirty(WidgetKind::BatteryPower);
                                    actions.push(AppAction::SetPowerPlan(picked));
                                } else {
                                    // Clicking a drive row in Large BatteryPower opens that drive in Explorer!
                                    let list_top = SHADOW_PAD + 148.0 + 32.0;
                                    if ly >= list_top && ly < card_b - 48.0 {
                                        let idx = ((ly - list_top) / 36.0) as usize;
                                        let drv_letter = if self.drives.is_empty() && idx == 0 {
                                            Some("C:".to_string())
                                        } else {
                                            self.drives.get(idx).map(|d| d.letter.clone())
                                        };
                                        if let Some(letter) = drv_letter {
                                            launch_path(&format!("{}\\", letter), "");
                                        }
                                    }
                                }
                            }
                        }
                        WidgetKind::Notes => {
                            let hdr_h = if sz_var == WidgetSize::Small { 36.0 } else { 40.0 };
                            if !self.editing_notes
                                && !cfg.note_text.trim().is_empty()
                                && ly <= SHADOW_PAD + hdr_h
                                && lx >= w_dip - SHADOW_PAD - 68.0
                            {
                                copy_text_to_clipboard(&cfg.note_text);
                                actions.push(AppAction::ShowIslandToast(
                                    tr(cfg.language, "Nota copiada al portapapeles", "Note copied to clipboard").into(),
                                    [246, 192, 34],
                                ));
                            }
                        }
                        WidgetKind::GamingHub => {
                            // Clicking the bottom action bar toggles Game Mode, Night Shift, or Control Center!
                            let card_b = h_dip - SHADOW_PAD;
                            if sz_var == WidgetSize::Large && ly >= card_b - 52.0 {
                                let inner_w = (w_dip - SHADOW_PAD * 2.0).max(1.0);
                                let rel_x = ((lx - SHADOW_PAD) / inner_w).clamp(0.0, 1.0);
                                if rel_x < 0.34 {
                                    actions.push(AppAction::ToggleGameModeWinLock);
                                } else if rel_x < 0.67 {
                                    actions.push(AppAction::ToggleNightShift);
                                } else {
                                    actions.push(AppAction::ToggleControlCenter);
                                }
                            } else {
                                actions.push(AppAction::ToggleGameModeWinLock);
                            }
                            self.mark_dirty(WidgetKind::GamingHub);
                        }
                        _ => {}
                    }
                }
                return Some(LRESULT(0));
            }
            WM_LBUTTONDBLCLK => {
                if kind == WidgetKind::Photos {
                    actions.push(AppAction::PickPhotoWidgetImage);
                    return Some(LRESULT(0));
                } else if kind == WidgetKind::SystemMonitor {
                    launch_path(r"C:\Windows\System32\Taskmgr.exe", "");
                    actions.push(AppAction::ShowIslandToast(
                        tr(cfg.language, "Administrador de tareas", "Task Manager").into(),
                        [56, 189, 248],
                    ));
                    return Some(LRESULT(0));
                }
            }
            WM_RBUTTONUP => {
                self.show_widget_context_menu(gfx, kind, cfg, actions);
                return Some(LRESULT(0));
            }
            WM_MOUSEWHEEL => {
                if kind == WidgetKind::Timer {
                    let delta = ((wparam.0 >> 16) as u16 as i16) as i64;
                    timer.adjust_seconds(if delta > 0 { 60 } else { -60 });
                    self.mark_dirty(WidgetKind::Timer);
                    return Some(LRESULT(0));
                }
            }
            WM_CHAR => {
                if kind == WidgetKind::Notes && self.editing_notes {
                    let ch = wparam.0 as u32;
                    if ch == 8 {
                        cfg.note_text.pop();
                    } else if ch == 3 {
                        // Ctrl+C copies entire note to clipboard
                        if !cfg.note_text.is_empty() {
                            copy_text_to_clipboard(&cfg.note_text);
                            actions.push(AppAction::ShowIslandToast(
                                tr(cfg.language, "Nota copiada", "Note copied").into(),
                                [246, 192, 34],
                            ));
                        }
                        return Some(LRESULT(0));
                    } else if ch == 22 {
                        // Ctrl+V pastes clipboard text into note
                        if let Some(clip) = read_clipboard_text() {
                            let clean = clip.replace('\r', "");
                            let room = 900usize.saturating_sub(cfg.note_text.len());
                            let take: String = clean.chars().take(room).collect();
                            cfg.note_text.push_str(&take);
                        }
                    } else if ch == 13 {
                        cfg.note_text.push('\n');
                    } else if ch == 27 {
                        self.editing_notes = false;
                    } else if let Some(c) = char::from_u32(ch) {
                        if !c.is_control() && cfg.note_text.len() < 900 {
                            cfg.note_text.push(c);
                        }
                    }
                    cfg.save();
                    self.mark_dirty(WidgetKind::Notes);
                    return Some(LRESULT(0));
                } else if kind == WidgetKind::Reminders && self.adding_reminder {
                    let ch = wparam.0 as u32;
                    if ch == 8 {
                        self.reminder_draft.pop();
                    } else if ch == 13 {
                        let txt = self.reminder_draft.trim().to_string();
                        if !txt.is_empty() {
                            cfg.reminders.insert(0, ReminderItem { text: txt, done: false });
                            cfg.save();
                            actions.push(AppAction::ShowIslandToast(
                                tr(cfg.language, "Recordatorio añadido", "Reminder added").into(),
                                [10, 132, 255],
                            ));
                            self.mark_dirty(WidgetKind::Calendar);
                        }
                        self.reminder_draft.clear();
                        self.adding_reminder = false;
                    } else if ch == 27 {
                        self.reminder_draft.clear();
                        self.adding_reminder = false;
                    } else if let Some(c) = char::from_u32(ch) {
                        if !c.is_control() && self.reminder_draft.len() < 48 {
                            self.reminder_draft.push(c);
                        }
                    }
                    self.mark_dirty(WidgetKind::Reminders);
                    return Some(LRESULT(0));
                }
            }
            _ => {}
        }
        None
    }

    /// Authentic Apple Liquid Glass right-click menu: S / M / L resize + Glass/Dark/Light theme + Configure/Remove!
    fn show_widget_context_menu(
        &mut self,
        gfx: &mut GfxContext,
        kind: WidgetKind,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        let lang = cfg.language;
        let cur_sz = cfg.widget_placement(kind).size;
        let mut items = vec![
            GlassMenuItem::checked(10, tr(lang, "Tamaño: Pequeño (1×1)", "Size: Small (1×1)"), cur_sz == WidgetSize::Small),
            GlassMenuItem::checked(11, tr(lang, "Tamaño: Mediano (2×1)", "Size: Medium (2×1)"), cur_sz == WidgetSize::Medium),
            GlassMenuItem::checked(12, tr(lang, "Tamaño: Grande (2×2)", "Size: Large (2×2)"), cur_sz == WidgetSize::Large),
            GlassMenuItem::separator(),
        ];
        if kind == WidgetKind::Weather {
            items.push(GlassMenuItem::item(
                15,
                if cfg.use_fahrenheit {
                    tr(lang, "Cambiar a Celsius (°C)", "Switch to Celsius (°C)")
                } else {
                    tr(lang, "Cambiar a Fahrenheit (°F)", "Switch to Fahrenheit (°F)")
                },
            ));
            items.push(GlassMenuItem::separator());
        } else if kind == WidgetKind::Notes {
            items.push(GlassMenuItem::item(16, tr(lang, "Copiar nota al portapapeles", "Copy note to clipboard")));
            items.push(GlassMenuItem::item(17, tr(lang, "Limpiar nota", "Clear note")).destructive());
            items.push(GlassMenuItem::separator());
        } else if kind == WidgetKind::Photos {
            items.push(GlassMenuItem::item(18, tr(lang, "Cambiar foto...", "Change photo...")));
            items.push(GlassMenuItem::separator());
        } else if kind == WidgetKind::Reminders {
            items.push(GlassMenuItem::item(19, tr(lang, "Limpiar completados", "Clear completed")));
            items.push(GlassMenuItem::separator());
        }
        items.extend([
            GlassMenuItem::checked(6, "Estilo: Liquid Clear (iOS 26)", cfg.widget_style == WidgetStyle::LiquidClear),
            GlassMenuItem::checked(1, "Estilo: Glass (iOS)", cfg.widget_style == WidgetStyle::Glass),
            GlassMenuItem::checked(2, tr(lang, "Estilo: Oscuro", "Style: Dark"), cfg.widget_style == WidgetStyle::Dark),
            GlassMenuItem::checked(3, tr(lang, "Estilo: Claro", "Style: Light"), cfg.widget_style == WidgetStyle::Light),
            GlassMenuItem::separator(),
            GlassMenuItem::checked(20, tr(lang, "Opacidad: 100% (Nítido)", "Opacity: 100% (Crisp)"), cfg.widget_opacity >= 0.94),
            GlassMenuItem::checked(21, tr(lang, "Opacidad: 85% (Cristal)", "Opacity: 85% (Glass)"), cfg.widget_opacity >= 0.78 && cfg.widget_opacity < 0.94),
            GlassMenuItem::checked(22, tr(lang, "Opacidad: 70% (Sutil)", "Opacity: 70% (Subtle)"), cfg.widget_opacity < 0.78),
            GlassMenuItem::separator(),
            GlassMenuItem::checked(23, tr(lang, "Bloquear posición de widgets", "Lock widget positions"), cfg.widgets_locked),
            GlassMenuItem::item(4, tr(lang, "Configurar Widgets...", "Configure Widgets...")),
            GlassMenuItem::item(5, tr(lang, "Quitar este widget", "Remove this widget")).destructive(),
        ]);

        let Some(cmd) = show_glass_context_menu(gfx, cursor_screen_point(), cfg.accent_rgb(), &items) else {
            return;
        };
        match cmd {
                10 => {
                    cfg.widget_placement_mut(kind).size = WidgetSize::Small;
                    cfg.save();
                    actions.push(AppAction::SyncWidgetsVisibility);
                }
                11 => {
                    cfg.widget_placement_mut(kind).size = WidgetSize::Medium;
                    cfg.save();
                    actions.push(AppAction::SyncWidgetsVisibility);
                }
                12 => {
                    cfg.widget_placement_mut(kind).size = WidgetSize::Large;
                    cfg.save();
                    actions.push(AppAction::SyncWidgetsVisibility);
                }
                15 => {
                    cfg.use_fahrenheit = !cfg.use_fahrenheit;
                    cfg.save();
                    self.mark_dirty(WidgetKind::Weather);
                    actions.push(AppAction::ApplyConfigChanges);
                }
                16 => {
                    if !cfg.note_text.is_empty() {
                        copy_text_to_clipboard(&cfg.note_text);
                        actions.push(AppAction::ShowIslandToast(
                            tr(lang, "Nota copiada", "Note copied").into(),
                            [246, 192, 34],
                        ));
                    }
                }
                17 => {
                    cfg.note_text.clear();
                    cfg.save();
                    self.mark_dirty(WidgetKind::Notes);
                }
                18 => actions.push(AppAction::PickPhotoWidgetImage),
                19 => {
                    cfg.reminders.retain(|r| !r.done);
                    cfg.save();
                    self.mark_dirty(WidgetKind::Reminders);
                    self.mark_dirty(WidgetKind::Calendar);
                }
                6 => {
                    cfg.widget_style = WidgetStyle::LiquidClear;
                    cfg.save();
                    self.mark_all_dirty();
                }
                1 => {
                    cfg.widget_style = WidgetStyle::Glass;
                    cfg.save();
                    self.mark_all_dirty();
                }
                2 => {
                    cfg.widget_style = WidgetStyle::Dark;
                    cfg.save();
                    self.mark_all_dirty();
                }
                3 => {
                    cfg.widget_style = WidgetStyle::Light;
                    cfg.save();
                    self.mark_all_dirty();
                }
                20 => {
                    cfg.widget_opacity = 1.0;
                    cfg.save();
                    self.mark_all_dirty();
                }
                21 => {
                    cfg.widget_opacity = 0.85;
                    cfg.save();
                    self.mark_all_dirty();
                }
                22 => {
                    cfg.widget_opacity = 0.70;
                    cfg.save();
                    self.mark_all_dirty();
                }
                23 => {
                    cfg.widgets_locked = !cfg.widgets_locked;
                    cfg.save();
                    self.mark_all_dirty();
                    actions.push(AppAction::ShowIslandToast(
                        if cfg.widgets_locked {
                            tr(lang, "Widgets bloqueados", "Widgets locked").into()
                        } else {
                            tr(lang, "Widgets desbloqueados", "Widgets unlocked").into()
                        },
                        cfg.accent_rgb(),
                    ));
                }
                4 => actions.push(AppAction::OpenWidgetEditor(kind)),
                5 => {
                    cfg.widget_placement_mut(kind).enabled = false;
                    cfg.save();
                    actions.push(AppAction::SyncWidgetsVisibility);
                }
                _ => {}
            }
    }

    fn snap_position(
        &self,
        moving: WidgetKind,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        cursor_pt: Option<POINT>,
    ) -> (i32, i32, bool) {
        // Multi-monitor free drag: resolve the monitor under the cursor (or widget center),
        // allow seamless gliding across touching monitor seams, and clamp to the virtual desktop!
        let focus_pt = cursor_pt.unwrap_or(POINT { x: x + w / 2, y: y + h / 2 });
        let mon = get_monitor_rect_for_point(focus_pt);
        let vbounds = crate::shell::get_virtual_desktop_bounds();

        let mut sx = x.clamp(vbounds.left, (vbounds.right - w).max(vbounds.left));
        let mut sy = y.clamp(mon.top, (mon.bottom - h).max(mon.top));

        // 4px micro-grid aligned relative to the active monitor's origin (preserves exact 16px card gaps!)
        sx = mon.left + ((sx - mon.left).div_euclid(4) * 4);
        sy = mon.top + ((sy - mon.top).div_euclid(4) * 4);

        const SNAP: i32 = 14;
        let mut snapped = false;
        // Snap gently to 24px Apple desktop outer margins on ANY monitor!
        if (sx - (mon.left + 24)).abs() <= SNAP {
            sx = mon.left + 24;
            snapped = true;
        } else if ((sx + w) - (mon.right - 24)).abs() <= SNAP {
            sx = mon.right - 24 - w;
            snapped = true;
        }
        if (sy - (mon.top + 36)).abs() <= SNAP {
            sy = mon.top + 36;
            snapped = true;
        } else if ((sy + h) - (mon.bottom - 24)).abs() <= SNAP {
            sy = mon.bottom - 24 - h;
            snapped = true;
        }

        for (&okind, other) in &self.widgets {
            if okind == moving {
                continue;
            }
            let ow = (other.w_dip * other.dpi_scale).round() as i32;
            let oh = (other.h_dip * other.dpi_scale).round() as i32;
            let ox = other.x_px;
            let oy = other.y_px;
            let pad2 = (SHADOW_PAD * 2.0 * other.dpi_scale).round() as i32;
            let gap = (crate::design::WIDGET_CARD_GAP_DIP * other.dpi_scale).round() as i32;

            if (sx - ox).abs() <= SNAP {
                sx = ox;
                snapped = true;
            } else if ((sx + w) - (ox + ow)).abs() <= SNAP {
                sx = ox + ow - w;
                snapped = true;
            } else if (sx - (ox + ow - pad2 + gap)).abs() <= SNAP {
                sx = ox + ow - pad2 + gap;
                snapped = true;
            } else if ((sx + w - pad2 + gap) - ox).abs() <= SNAP {
                sx = ox - w + pad2 - gap;
                snapped = true;
            }

            if (sy - oy).abs() <= SNAP {
                sy = oy;
                snapped = true;
            } else if ((sy + h) - (oy + oh)).abs() <= SNAP {
                sy = oy + oh - h;
                snapped = true;
            } else if (sy - (oy + oh - pad2 + gap)).abs() <= SNAP {
                sy = oy + oh - pad2 + gap;
                snapped = true;
            } else if ((sy + h - pad2 + gap) - oy).abs() <= SNAP {
                sy = oy - h + pad2 - gap;
                snapped = true;
            }
        }
        (sx, sy, snapped)
    }
}

fn fg_colors(
    style: WidgetStyle,
) -> (
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    match style {
        WidgetStyle::Light => (
            rgba(18, 20, 28, 0.96),
            rgba(74, 80, 96, 0.78),
            rgba(0, 0, 0, 0.08),
        ),
        _ => (
            rgba(255, 255, 255, 0.97),
            rgba(255, 255, 255, 0.56),
            rgba(255, 255, 255, 0.09),
        ),
    }
}

/// 1. iPhone Weather Widget (Small 1x1, Medium 2x1 with 6h hourly, Large 2x2 with 6h hourly + 5-day gradient bars!)
mod render;
use render::*;
fn cycle_sibling_photo(cur_path: &str, step: isize) -> Option<String> {
    let p = std::path::Path::new(cur_path);
    let parent = p.parent()?;
    let mut imgs: Vec<String> = std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|ext| matches!(ext.to_lowercase().as_str(), "png" | "jpg" | "jpeg" | "bmp"))
                    .unwrap_or(false)
        })
        .map(|path| path.to_string_lossy().to_string())
        .collect();
    if imgs.len() <= 1 {
        return None;
    }
    imgs.sort_by_key(|s| s.to_lowercase());
    let cur_idx = imgs
        .iter()
        .position(|s| s.eq_ignore_ascii_case(cur_path))
        .unwrap_or(0);
    let next_idx = ((cur_idx as isize + step).rem_euclid(imgs.len() as isize)) as usize;
    Some(imgs[next_idx].clone())
}

fn parse_hhmm_minutes(s: &str) -> Option<i32> {
    let mut parts = s.trim().split(':');
    let h: i32 = parts.next()?.parse().ok()?;
    let m: i32 = parts.next()?.parse().ok()?;
    if (0..24).contains(&h) && (0..60).contains(&m) {
        Some(h * 60 + m)
    } else {
        None
    }
}

/// Returns true when current local minute-of-day is within ±45 min of sunrise or sunset (Apple Golden Hour!).
fn is_twilight_window(now_mins: i32, sunrise: &str, sunset: &str) -> bool {
    let near = |target: Option<i32>| -> bool {
        target.map(|t| (now_mins - t).abs() <= 45).unwrap_or(false)
    };
    near(parse_hhmm_minutes(sunrise)) || near(parse_hhmm_minutes(sunset))
}

/// Real NYSE regular trading session indicator (Mon-Fri 09:30–16:00 US Eastern).
fn is_nyse_market_open(utc_dow: u16, utc_hour: u16, utc_min: u16, month: u16) -> bool {
    if utc_dow == 0 || utc_dow == 6 {
        return false;
    }
    let mins = utc_hour as i32 * 60 + utc_min as i32;
    let is_edt = (3..=10).contains(&month);
    let open_utc = if is_edt { 13 * 60 + 30 } else { 14 * 60 + 30 };
    let close_utc = if is_edt { 20 * 60 } else { 21 * 60 };
    mins >= open_utc && mins < close_utc
}

fn clamp_rect_to_nearest_monitor(x: i32, y: i32, w: i32, h: i32, monitors: &[RECT]) -> (i32, i32) {
    if monitors.is_empty() {
        return (x, y);
    }
    let cx = x + w / 2;
    let cy = y + h / 2;
    let mut best = monitors[0];
    let mut best_dist = i64::MAX;
    for &m in monitors {
        let dx = if cx < m.left {
            (m.left - cx) as i64
        } else if cx > m.right {
            (cx - m.right) as i64
        } else {
            0
        };
        let dy = if cy < m.top {
            (m.top - cy) as i64
        } else if cy > m.bottom {
            (cy - m.bottom) as i64
        } else {
            0
        };
        let d2 = dx * dx + dy * dy;
        if d2 < best_dist {
            best_dist = d2;
            best = m;
        }
    }
    let fx = x.clamp(best.left, (best.right - w).max(best.left));
    let fy = y.clamp(best.top, (best.bottom - h).max(best.top));
    (fx, fy)
}

fn note_word_char_stats(text: &str) -> (usize, usize) {
    (text.split_whitespace().count(), text.chars().count())
}

fn city_clock(city: &crate::config::WorldClockCity, utc: &windows::Win32::Foundation::SYSTEMTIME,
    local: &windows::Win32::Foundation::SYSTEMTIME) -> (u16, u16, i32, i32) {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    use windows::Win32::System::Time::{EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx, DYNAMIC_TIME_ZONE_INFORMATION};
    static ZONES: OnceLock<HashMap<String, DYNAMIC_TIME_ZONE_INFORMATION>> = OnceLock::new();
    let zones = ZONES.get_or_init(|| {
        let mut map = HashMap::new();
        for i in 0..1024 {
            let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
            if unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) } != 0 { break; }
            let n = zone.TimeZoneKeyName.iter().position(|&x| x == 0).unwrap_or(zone.TimeZoneKeyName.len());
            map.insert(String::from_utf16_lossy(&zone.TimeZoneKeyName[..n]).to_lowercase(), zone);
        }
        map
    });
    let name = match city.name.trim().to_lowercase().as_str() {
        "madrid" | "paris" | "parís" | "berlin" | "berlín" | "rome" | "roma" => "romance standard time".to_string(),
        "new york" | "nueva york" | "toronto" => "eastern standard time".to_string(),
        "los angeles" | "los ángeles" | "seattle" => "pacific standard time".to_string(),
        "london" | "londres" => "gmt standard time".to_string(),
        "tokyo" | "tokio" => "tokyo standard time".to_string(),
        "sydney" => "aus eastern standard time".to_string(),
        "santiago" => "pacific sa standard time".to_string(),
        _ => city.name.trim().to_lowercase(),
    };
    let mut target = windows::Win32::Foundation::SYSTEMTIME::default();
    let converted = zones.get(&name).is_some_and(|zone| unsafe {
        SystemTimeToTzSpecificLocalTimeEx(Some(zone), utc, &mut target).is_ok()
    });
    let (hour, minute, weekday, offset) = if converted {
        let day = (target.wDayOfWeek as i32 - utc.wDayOfWeek as i32 + 3).rem_euclid(7) - 3;
        let offset = day * 1440 + (target.wHour as i32 - utc.wHour as i32) * 60
            + target.wMinute as i32 - utc.wMinute as i32;
        (target.wHour, target.wMinute, target.wDayOfWeek as i32, offset)
    } else {
        let h = utc.wHour as i32 + city.utc_offset_hours;
        (h.rem_euclid(24) as u16, utc.wMinute, (utc.wDayOfWeek as i32 + h.div_euclid(24)).rem_euclid(7), city.utc_offset_hours * 60)
    };
    let day = (weekday - local.wDayOfWeek as i32 + 3).rem_euclid(7) - 3;
    (hour, minute, offset, day.clamp(-1, 1))
}

/// Computes relative calendar day delta (`-1` = Yesterday, `0` = Today, `+1` = Tomorrow) between local & target UTC offset.
#[cfg(test)]
fn world_clock_day_delta(utc_hour: i32, local_off: i32, city_off: i32) -> i32 {
    let local_day = (utc_hour + local_off).div_euclid(24);
    let city_day = (utc_hour + city_off).div_euclid(24);
    (city_day - local_day).clamp(-1, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_word_and_char_counter_handles_unicode_and_whitespace() {
        assert_eq!(note_word_char_stats(""), (0, 0));
        assert_eq!(note_word_char_stats("   \n\t  "), (0, 7));
        assert_eq!(note_word_char_stats("Hola mundo áéíóú"), (3, 16));
    }

    #[test]
    fn hover_size_pill_rect_stays_inside_widget_card() {
        let pill = hover_size_pill_rect(352.0);
        assert!(pill.right <= 352.0 && pill.left > 240.0);
        assert!(pill.bottom > pill.top);
    }

    #[test]
    fn multi_monitor_widget_clamping_preserves_secondary_displays() {
        let mons = [
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            RECT { left: 1920, top: 0, right: 3840, bottom: 1080 },
        ];
        // Widget dropped on Monitor 2 stays on Monitor 2!
        assert_eq!(clamp_rect_to_nearest_monitor(2100, 120, 200, 200, &mons), (2100, 120));
        // Widget straddling right edge of Monitor 2 clamps cleanly inside Monitor 2
        assert_eq!(clamp_rect_to_nearest_monitor(3750, 950, 200, 200, &mons), (3640, 880));
        // Widget on a disconnected Monitor 3 is rescued cleanly onto nearest Monitor 2
        assert_eq!(clamp_rect_to_nearest_monitor(4200, 100, 200, 200, &mons), (3640, 100));
        // Negative-coordinate left monitor works too
        let left_mons = [
            RECT { left: -1920, top: 0, right: 0, bottom: 1080 },
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
        ];
        assert_eq!(clamp_rect_to_nearest_monitor(-1800, 80, 200, 200, &left_mons), (-1800, 80));
    }

    #[test]
    fn gregorian_calendar_math_is_exact() {
        // 2024 is leap year; 2026 is not; 2000 is; 1900 is not
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        // 2026-12-20 is Sunday -> Monday=0..Sunday=6 => 6
        assert_eq!(weekday_monday_zero(2026, 12, 20), 6);
        // 2026-01-01 is Thursday => 3
        assert_eq!(weekday_monday_zero(2026, 1, 1), 3);
        // 2027-01-02 (Saturday) week spans Dec 28..31 and Jan 1..3
        let wk = render::current_week_days(2027, 1, 2);
        assert_eq!(wk, [(28, false), (29, false), (30, false), (31, false), (1, false), (2, true), (3, false)]);
    }

    #[test]
    fn twilight_and_nyse_market_helpers() {
        // Within ±45 min of sunrise (07:30 = 450) or sunset (18:15 = 1095)
        assert!(is_twilight_window(450, "07:30", "18:15"));
        assert!(is_twilight_window(1120, "07:30", "18:15"));
        assert!(!is_twilight_window(780, "07:30", "18:15"));
        assert!(!is_twilight_window(120, "07:30", "18:15"));

        // NYSE closed on Sunday/Saturday
        assert!(!is_nyse_market_open(0, 16, 0, 6));
        assert!(!is_nyse_market_open(6, 16, 0, 6));
        // Open Monday 15:00 UTC in June (EDT: 13:30–20:00 UTC)
        assert!(is_nyse_market_open(1, 15, 0, 6));
        // Closed Monday 13:00 UTC in June
        assert!(!is_nyse_market_open(1, 13, 0, 6));
        // Open Wednesday 20:30 UTC in December (EST: 14:30–21:00 UTC)
        assert!(is_nyse_market_open(3, 20, 30, 12));
    }

    #[test]
    fn media_mm_ss_formatting_handles_edges() {
        assert_eq!(format_media_mm_ss(-5.0), "00:00");
        assert_eq!(format_media_mm_ss(0.0), "00:00");
        assert_eq!(format_media_mm_ss(65.9), "01:05");
        assert_eq!(format_media_mm_ss(225.0), "03:45");
    }

    #[test]
    fn world_clock_day_delta_handles_midnight_crossings_cleanly() {
        // UTC 20:00, Local UTC+1 (21:00 today) vs Tokyo UTC+9 (05:00 tomorrow -> +1)
        assert_eq!(world_clock_day_delta(20, 1, 9), 1);
        // UTC 02:00, Local UTC+1 (03:00 today) vs New York UTC-5 (21:00 yesterday -> -1)
        assert_eq!(world_clock_day_delta(2, 1, -5), -1);
        // UTC 12:00, Local UTC+1 (13:00) vs London UTC+0 (12:00 -> same day 0)
        assert_eq!(world_clock_day_delta(12, 1, 0), 0);
    }
}
