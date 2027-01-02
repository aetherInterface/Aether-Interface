use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, SHFileOperationW, FOF_ALLOWUNDO,
    FOF_NOCONFIRMATION, FOF_SILENT, FO_DELETE, HDROP, SHFILEOPSTRUCTW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW, SetWindowPos,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_DROPFILES, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, CustomPin, DockMaterial, IconStyle, IconTint};
use crate::context_menu::{cursor_screen_point, show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    draw_fallback_app_icon, draw_fast_bitmap, draw_liquid_glass_rim, draw_polygon_filled,
    draw_soft_glow_ellipse, draw_soft_shadow, draw_text_center, extract_app_icon_styled,
    linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium, wide, DCompSurface,
    GfxContext,
};
use crate::icons_vec::draw_sf_launchpad_grid;
use crate::liquid_glass::{
    draw_liquid_glass_capsule, draw_live_gpu_glass_capsule, map_monitor_backdrop_src,
    WallpaperGlassCache,
};
use crate::shared::AppAction;
use crate::shell::{
    activate_or_launch_app, close_app_windows, collect_dock_apps, focus_window_hwnd,
    get_all_monitor_rects, get_dpi_scale, get_monitor_rect_for_point, get_primary_monitor_rect,
    get_window_title_short, launch_path, open_file_location, query_recycle_bin_items,
    set_click_through, user_folder_path, AppEntry,
};
use crate::spring::{Spring1D, SpringConfig};

const DOCK_CLASS: &str = "AetherFluidDockWnd";
const DOCK_HEADROOM: f32 = 76.0; // Generous headroom even at 64px icons × 1.5x magnification + tooltip!
const DOCK_BOTTOM_PAD: f32 = 12.0;
const DOCK_SIDE_MARGIN: f32 = 52.0;
const PILL_PAD_X: f32 = 14.0;
const PILL_PAD_Y: f32 = 10.0;
const ICON_GAP: f32 = 10.0;
const SEP_WIDTH: f32 = 18.0;

struct DockSlot {
    entry: AppEntry,
    scale: f32,
    scale_vel: f32,
    target_scale: f32,
    bounce_phase: Option<f32>, // 0.0..1.0 spring bounce on launch
    cx: f32,
    size: f32,
}

pub struct DockWindow {
    pub hwnd: HWND,
    surface: DCompSurface,
    active_mon: RECT,
    dpi_scale: f32,
    win_x: i32,
    win_y: i32,
    win_w_dip: f32,
    win_h_dip: f32,

    slots: Vec<DockSlot>,
    icon_cache: HashMap<String, Option<ID2D1Bitmap>>,
    cached_icon_style: IconStyle,
    cached_tint: IconTint,
    cached_accent: [u8; 3],
    cached_macos_icons: bool,
    backdrop_bmp: Option<ID2D1Bitmap>,
    backdrop_ver: u64,
    backdrop_dims: (f32, f32),

    // Interaction & animation state
    hovered_idx: Option<usize>,
    hovered_spotlight: bool,
    hovered_launchpad: bool,
    hovered_settings: bool,
    hovered_downloads: bool,
    hovered_trash: bool,
    pressed_idx: Option<usize>,
    pressed_spotlight: bool,
    pressed_launchpad: bool,
    pressed_settings: bool,
    pressed_downloads: bool,
    pressed_trash: bool,
    spotlight_scale: f32,
    spotlight_vel: f32,
    spotlight_target_scale: f32,
    spotlight_cx: f32,
    launchpad_scale: f32,
    launchpad_vel: f32,
    launchpad_target_scale: f32,
    launchpad_cx: f32,
    settings_scale: f32,
    settings_vel: f32,
    settings_target_scale: f32,
    settings_cx: f32,
    downloads_scale: f32,
    downloads_vel: f32,
    downloads_target_scale: f32,
    downloads_cx: f32,
    trash_scale: f32,
    trash_vel: f32,
    trash_target_scale: f32,
    trash_cx: f32,
    shelf_glow_x: Spring1D,
    shelf_glow_alpha: Spring1D,
    shelf_glow_init: bool,
    trash_items: u64,
    mouse_local: Option<(f32, f32)>,
    drag_idx: Option<usize>,
    drag_start_x: f32,
    dragging_reorder: bool,

    // Smoothly gliding 240 Hz Spring tooltip state
    tooltip_x: Spring1D,
    tooltip_y: Spring1D,
    tooltip_alpha: Spring1D,
    tooltip_text: String,

    hide_progress: f32, // 0.0 = fully visible, 1.0 = slid off-screen
    hide_vel: f32,
    target_hidden: bool,
    reveal_until: Option<Instant>,
    follow_dwell: Option<(RECT, Instant)>,
    pill_rect: D2D_RECT_F,
    spotlight_rect: D2D_RECT_F,
    launchpad_rect: D2D_RECT_F,
    settings_rect: D2D_RECT_F,
    downloads_rect: D2D_RECT_F,
    trash_rect: D2D_RECT_F,

    last_frame: Instant,
    dirty: bool,
    animating: bool,
    visible: bool,
    hidden_for_fs: bool,
}

impl DockWindow {
    pub fn new(gfx: &GfxContext, cfg: &AppConfig) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(DOCK_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(dock_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let init_w = 680;
            let init_h = 140;
            let x = mon.left + ((mon.right - mon.left) - init_w) / 2;
            let y = mon.bottom - init_h;

            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                ),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                x,
                y,
                init_w,
                init_h,
                None,
                None,
                hinst,
                None,
            )?;

            DragAcceptFiles(hwnd, true);

            let dpi_scale = get_dpi_scale(hwnd);
            let surface = DCompSurface::new(gfx, hwnd, init_w as u32, init_h as u32, dpi_scale)?;

            if cfg.show_dock {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }

            let mut dock = Self {
                hwnd,
                surface,
                active_mon: mon,
                dpi_scale,
                win_x: x,
                win_y: y,
                win_w_dip: init_w as f32 / dpi_scale,
                win_h_dip: init_h as f32 / dpi_scale,
                slots: Vec::new(),
                icon_cache: HashMap::new(),
                cached_icon_style: cfg.icon_style,
                cached_tint: cfg.icon_tint,
                cached_accent: cfg.accent_rgb(),
                cached_macos_icons: cfg.macos_app_icons,
                backdrop_bmp: None,
                backdrop_ver: 0,
                backdrop_dims: (1.0, 1.0),
                hovered_idx: None,
                hovered_spotlight: false,
                hovered_launchpad: false,
                hovered_settings: false,
                hovered_downloads: false,
                hovered_trash: false,
                pressed_idx: None,
                pressed_spotlight: false,
                pressed_launchpad: false,
                pressed_settings: false,
                pressed_downloads: false,
                pressed_trash: false,
                spotlight_scale: 1.0,
                spotlight_vel: 0.0,
                spotlight_target_scale: 1.0,
                spotlight_cx: 0.0,
                launchpad_scale: 1.0,
                launchpad_vel: 0.0,
                launchpad_target_scale: 1.0,
                launchpad_cx: 0.0,
                settings_scale: 1.0,
                settings_vel: 0.0,
                settings_target_scale: 1.0,
                settings_cx: 0.0,
                downloads_scale: 1.0,
                downloads_vel: 0.0,
                downloads_target_scale: 1.0,
                downloads_cx: 0.0,
                trash_scale: 1.0,
                trash_vel: 0.0,
                trash_target_scale: 1.0,
                trash_cx: 0.0,
                shelf_glow_x: Spring1D::new(340.0),
                shelf_glow_alpha: Spring1D::new(0.0),
                shelf_glow_init: false,
                trash_items: 0,
                mouse_local: None,
                drag_idx: None,
                drag_start_x: 0.0,
                dragging_reorder: false,
                tooltip_x: Spring1D::new(0.0),
                tooltip_y: Spring1D::new(0.0),
                tooltip_alpha: Spring1D::new(0.0),
                tooltip_text: String::new(),
                hide_progress: 0.0,
                hide_vel: 0.0,
                target_hidden: false,
                reveal_until: None,
                follow_dwell: None,
                pill_rect: D2D_RECT_F::default(),
                spotlight_rect: D2D_RECT_F::default(),
                launchpad_rect: D2D_RECT_F::default(),
                settings_rect: D2D_RECT_F::default(),
                downloads_rect: D2D_RECT_F::default(),
                trash_rect: D2D_RECT_F::default(),
                last_frame: Instant::now(),
                dirty: true,
                animating: false,
                visible: cfg.show_dock,
                hidden_for_fs: false,
            };
            dock.refresh_apps(gfx, cfg);
            Ok(dock)
        }
    }

    pub fn set_visible(&mut self, show: bool) {
        self.visible = show;
        unsafe {
            let _ = ShowWindow(
                self.hwnd,
                if show && !self.hidden_for_fs { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
        }
        if show && !self.hidden_for_fs {
            self.dirty = true;
        }
    }

    pub fn clear_icon_cache(&mut self) {
        self.icon_cache.clear();
        self.dirty = true;
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn sync_layout(&mut self, cfg: &AppConfig) {
        self.preview_layout(cfg);
    }

    pub fn set_trash_items(&mut self, count: u64) {
        if self.trash_items != count {
            self.trash_items = count;
            self.dirty = true;
        }
    }

    pub fn preview_layout(&mut self, cfg: &AppConfig) {
        self.ensure_window_bounds(cfg);
        self.dirty = true;
    }

    pub fn is_animating(&self) -> bool {
        self.animating
    }

    pub fn icon_counts(&self) -> (usize, usize) {
        let loaded = self.icon_cache.values().filter(|v| v.is_some()).count();
        (self.slots.len(), loaded)
    }

    pub fn active_monitor_rect(&self) -> RECT {
        self.active_mon
    }

    pub fn dock_zone_top_px(&self, cfg: &AppConfig) -> i32 {
        let mon = self.active_mon;
        let pill_h = (cfg.dock_icon_size.clamp(34.0, 68.0) + PILL_PAD_Y * 2.0 + DOCK_BOTTOM_PAD + 8.0)
            * self.dpi_scale;
        mon.bottom - pill_h.round() as i32
    }

    /// Returns `(app_id, app_name, hwnds, screen_cx_px, dock_top_y_px)` if cursor is hovering a running app icon.
    pub fn hovered_running_anchor(&self) -> Option<(String, String, Vec<isize>, i32, i32)> {
        if !self.visible || self.hidden_for_fs || self.hide_progress > 0.20 || self.dragging_reorder {
            return None;
        }
        let idx = self.hovered_idx?;
        let slot = self.slots.get(idx)?;
        if !slot.entry.is_running || slot.entry.hwnds.is_empty() {
            return None;
        }
        let screen_cx = self.win_x + (slot.cx * self.dpi_scale).round() as i32;
        let dock_top_y = self.win_y + ((self.pill_rect.top - 18.0) * self.dpi_scale).round() as i32;
        Some((
            slot.entry.id.clone(),
            slot.entry.name.clone(),
            slot.entry.hwnds.clone(),
            screen_cx,
            dock_top_y,
        ))
    }

    /// Synchronizes pinned + running apps immediately (for explicit user actions like pin/unpin).
    pub fn refresh_apps(&mut self, gfx: &GfxContext, cfg: &AppConfig) {
        let entries = collect_dock_apps(cfg);
        self.apply_dock_entries(gfx, cfg, entries);
    }

    /// Applies pre-collected `AppEntry` list from the background `ShellWorker` with zero UI-thread
    /// Win32 process/window enumeration.
    pub fn apply_dock_entries(&mut self, gfx: &GfxContext, cfg: &AppConfig, entries: Vec<AppEntry>) {
        let cur_accent = cfg.accent_rgb();
        let tint_changed = self.cached_icon_style != cfg.icon_style
            || self.cached_tint != cfg.icon_tint
            || self.cached_macos_icons != cfg.macos_app_icons
            || ((cfg.icon_style == IconStyle::Tinted || cfg.icon_tint != IconTint::Original)
                && self.cached_accent != cur_accent);
        if tint_changed {
            self.icon_cache.clear();
            self.cached_icon_style = cfg.icon_style;
            self.cached_tint = cfg.icon_tint;
            self.cached_accent = cur_accent;
            self.cached_macos_icons = cfg.macos_app_icons;
        } else {
            self.cached_accent = cur_accent;
        }

        let missing_icons = entries.iter().any(|e| !self.icon_cache.contains_key(&e.id));
        // Skip redrawing ONLY if the exact same apps, states AND cached icon bitmaps are all present!
        let changed = missing_icons
            || entries.len() != self.slots.len()
            || entries.iter().zip(self.slots.iter()).any(|(a, b)| {
                a.id != b.entry.id
                    || a.is_pinned != b.entry.is_pinned
                    || a.is_running != b.entry.is_running
                    || a.is_active != b.entry.is_active
                    || a.name != b.entry.name
            });

        if !changed && !self.slots.is_empty() {
            // Still update hwnds silently without forcing a repaint
            for (slot, e) in self.slots.iter_mut().zip(entries) {
                slot.entry.hwnds = e.hwnds;
            }
            return;
        }

        let mut old_state: HashMap<String, (f32, f32, Option<f32>)> = self
            .slots
            .iter()
            .map(|s| (s.entry.id.clone(), (s.scale, s.scale_vel, s.bounce_phase)))
            .collect();

        // Retain cache entries only for currently active/pinned apps so closed ephemeral apps don't accumulate GPU bitmaps!
        let active_ids: std::collections::HashSet<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        self.icon_cache.retain(|k, _| active_ids.contains(k.as_str()));

        self.slots = entries
            .into_iter()
            .map(|entry| {
                let (scale, scale_vel, bounce) =
                    old_state.remove(&entry.id).unwrap_or((1.0, 0.0, None));
                if !self.icon_cache.contains_key(&entry.id) {
                    let bmp = extract_app_icon_styled(
                        gfx,
                        &self.surface.d2d,
                        &entry.target_path,
                        0,
                        cfg.icon_style,
                        cfg.icon_tint,
                        cfg.accent_rgb(),
                        cfg.macos_app_icons,
                    );
                    // Cache None misses too so a missing icon NEVER causes an infinite 900ms re-extraction/redraw loop!
                    self.icon_cache.insert(entry.id.clone(), bmp);
                }
                DockSlot {
                    entry,
                    scale,
                    scale_vel,
                    target_scale: 1.0,
                    bounce_phase: bounce,
                    cx: 0.0,
                    size: cfg.dock_icon_size,
                }
            })
            .collect();

        self.ensure_window_bounds(cfg);
        self.dirty = true;
    }

    /// Computes fixed generous window bounds anchored to the active monitor (or Primary when locked).
    fn ensure_window_bounds(&mut self, cfg: &AppConfig) {
        let mon = if cfg.dock_follow_cursor {
            let mons = get_all_monitor_rects();
            if mons.iter().any(|(r, _)| *r == self.active_mon) {
                self.active_mon
            } else {
                get_primary_monitor_rect()
            }
        } else {
            get_primary_monitor_rect()
        };
        self.active_mon = mon;
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        let mon_w_dip = (mon.right - mon.left) as f32 / dpi;

        let icon = cfg.dock_icon_size.clamp(34.0, 68.0);
        let mag = cfg.dock_magnification.clamp(1.0, 1.85);
        // Count + Settings + optional Spotlight + optional Launchpad + optional Downloads + optional Trash
        let extra_icons = 1
            + if cfg.dock_show_spotlight { 1 } else { 0 }
            + if cfg.dock_show_launchpad { 1 } else { 0 }
            + if cfg.dock_show_downloads { 1 } else { 0 }
            + if cfg.dock_show_trash { 1 } else { 0 };
        let total_icons = self.slots.len() + extra_icons;
        let has_running_sep = self.slots.iter().any(|s| s.entry.is_pinned)
            && self.slots.iter().any(|s| !s.entry.is_pinned);
        let sep_count = 1
            + if has_running_sep { 1 } else { 0 }
            + if cfg.dock_show_spotlight || cfg.dock_show_launchpad { 1 } else { 0 };
        let base_pill_w = PILL_PAD_X * 2.0
            + (total_icons as f32) * icon
            + (total_icons.saturating_sub(1) as f32) * ICON_GAP
            + (sep_count as f32) * SEP_WIDTH;
        let max_extra = icon * (mag - 1.0) * 2.6;
        let desired_w_dip = (base_pill_w + max_extra + DOCK_SIDE_MARGIN * 2.0)
            .clamp(280.0, mon_w_dip - 16.0);
        let desired_h_dip = DOCK_HEADROOM + icon + PILL_PAD_Y * 2.0 + DOCK_BOTTOM_PAD + 14.0;

        let w_px = (desired_w_dip * dpi).round() as i32;
        let h_px = (desired_h_dip * dpi).round() as i32;
        let x = mon.left + ((mon.right - mon.left) - w_px) / 2;
        let y = mon.bottom - h_px;

        if (w_px - self.surface.width_px as i32).abs() > 2
            || (h_px - self.surface.height_px as i32).abs() > 2
            || (x - self.win_x).abs() > 1
            || (y - self.win_y).abs() > 1
        {
            self.win_x = x;
            self.win_y = y;
            self.win_w_dip = w_px as f32 / dpi;
            self.win_h_dip = h_px as f32 / dpi;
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
            let _ = self.surface.resize_if_needed(w_px as u32, h_px as u32, dpi);
            self.dirty = true;
        }
    }

    /// Updates cursor tracking, click-through state, smart window-dodging auto-hide, and 240Hz smooth magnification.
    pub fn update_cursor_and_physics(
        &mut self,
        cfg: &AppConfig,
        should_dodge: bool,
        downloads_stack_open: bool,
        is_true_fullscreen: bool,
    ) {
        if !self.visible {
            self.animating = false;
            return;
        }

        // Completely SW_HIDE the topmost Dock window during true fullscreen games (Rocket League, VALORANT, etc.)
        // so DirectX/Vulkan Exclusive Fullscreen Independent Flip & ClipCursor NEVER get interrupted!
        let want_fs_hide = is_true_fullscreen && cfg.dock_auto_hide_fullscreen && self.drag_idx.is_none() && !downloads_stack_open;
        if want_fs_hide != self.hidden_for_fs {
            self.hidden_for_fs = want_fs_hide;
            unsafe {
                if self.hidden_for_fs {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                } else {
                    // Re-anchor strictly on the Windows Primary Monitor & re-assert HWND_TOPMOST cleanly!
                    self.active_mon = get_primary_monitor_rect();
                    self.ensure_window_bounds(cfg);
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        self.win_x,
                        self.win_y,
                        0,
                        0,
                        windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                            | SWP_NOACTIVATE
                            | SWP_SHOWWINDOW,
                    );
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
            if !self.hidden_for_fs {
                self.dirty = true;
            }
        }
        if self.hidden_for_fs {
            self.reveal_until = None;
            self.mouse_local = None;
            self.animating = false;
            return;
        }

        let now = Instant::now();
        let dt = crate::motion::frame_dt();
        self.last_frame = now;

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }

        // Multi-monitor macOS Dock following: touching the bottom edge of another monitor for
        // 180 ms glides the Fluid Dock smoothly onto that display (or stays pinned to Primary if OFF).
        if cfg.dock_follow_cursor {
            let cursor_mon = get_monitor_rect_for_point(pt);
            if cursor_mon != self.active_mon
                && pt.y >= cursor_mon.bottom - 4
                && pt.x >= cursor_mon.left
                && pt.x <= cursor_mon.right
                && self.drag_idx.is_none()
            {
                match self.follow_dwell {
                    Some((m, since)) if m == cursor_mon => {
                        if now.duration_since(since) >= Duration::from_millis(180) {
                            self.follow_dwell = None;
                            self.active_mon = cursor_mon;
                            self.ensure_window_bounds(cfg);
                            self.reveal_until = Some(now + Duration::from_millis(900));
                            self.dirty = true;
                        }
                    }
                    _ => {
                        self.follow_dwell = Some((cursor_mon, now));
                    }
                }
            } else if pt.y < cursor_mon.bottom - 12 {
                self.follow_dwell = None;
            }
        } else {
            self.follow_dwell = None;
            let primary = get_primary_monitor_rect();
            if primary != self.active_mon {
                self.active_mon = primary;
                self.ensure_window_bounds(cfg);
            }
        }
        let mon = self.active_mon;

        // Bottom-edge reveal trigger when hidden (touch bottom 5px of active monitor)
        let should_auto_hide = cfg.dock_always_auto_hide || should_dodge;
        if pt.y >= mon.bottom - 5 && pt.x >= mon.left && pt.x <= mon.right {
            self.reveal_until = Some(now + std::time::Duration::from_millis(700));
        }

        let local_x = (pt.x - self.win_x) as f32 / self.dpi_scale;
        let local_y = (pt.y - self.win_y) as f32 / self.dpi_scale;

        // Check whether cursor is inside the visible interactive silhouette (pill + magnified icon headroom)
        let in_pill = self.hide_progress < 0.72
            && local_x >= self.pill_rect.left - 8.0
            && local_x <= self.pill_rect.right + 8.0
            && local_y >= self.pill_rect.top - 28.0
            && local_y <= self.pill_rect.bottom + 12.0;

        if in_pill && should_auto_hide {
            self.reveal_until = Some(now + std::time::Duration::from_millis(380));
        }

        let revealed = self.reveal_until.map(|t| now < t).unwrap_or(false);
        self.target_hidden = should_auto_hide
            && !revealed
            && !in_pill
            && self.drag_idx.is_none()
            && !downloads_stack_open;

        // Zero-resize click-through toggle outside the active pill!
        set_click_through(self.hwnd, !in_pill && self.drag_idx.is_none());

        let next_mouse = if in_pill || self.drag_idx.is_some() {
            Some((local_x, local_y))
        } else {
            None
        };
        let mouse_moved = match (self.mouse_local, next_mouse) {
            (Some((ax, ay)), Some((bx, by))) => (ax - bx).abs() > 0.25 || (ay - by).abs() > 0.25,
            (None, None) => false,
            _ => true,
        };
        self.mouse_local = next_mouse;
        if mouse_moved {
            self.dirty = true;
        }

        // Unified critically-damped spring for ultra-smooth macOS hide/reveal slide
        let target_h = if self.target_hidden { 1.0 } else { 0.0 };
        let mut still_moving = false;
        let mut hide_sp = Spring1D {
            pos: self.hide_progress,
            vel: self.hide_vel,
            target: target_h,
        };
        if hide_sp.step(dt, SpringConfig::HIDE_SLIDE) {
            self.hide_progress = hide_sp.pos.clamp(0.0, 1.05);
            self.hide_vel = hide_sp.vel;
            self.dirty = true;
        }
        if hide_sp.is_moving(SpringConfig::HIDE_SLIDE) {
            still_moving = true;
        }

        // Compute target magnification scales using macOS-like Gaussian curve
        let icon_base = cfg.dock_icon_size.clamp(34.0, 68.0);
        let max_mag = cfg.dock_magnification.clamp(1.0, 1.85);
        let sigma = icon_base * 1.45;
        let prev_hover = (
            self.hovered_idx,
            self.hovered_spotlight,
            self.hovered_launchpad,
            self.hovered_settings,
            self.hovered_downloads,
            self.hovered_trash,
        );
        self.hovered_idx = None;
        self.hovered_spotlight = false;
        self.hovered_launchpad = false;
        self.hovered_settings = false;
        self.hovered_downloads = false;
        self.hovered_trash = false;

        if let Some((mx, my)) = self.mouse_local {
            // Smooth Gaussian magnification on Spotlight, Launchpad, Settings, Downloads, and Trash too!
            if cfg.dock_show_spotlight {
                let dx = (mx - self.spotlight_cx).abs();
                self.spotlight_target_scale = 1.0 + (max_mag - 1.0) * (-0.5 * (dx / sigma).powi(2)).exp();
                if mx >= self.spotlight_rect.left - 4.0
                    && mx <= self.spotlight_rect.right + 4.0
                    && my >= self.spotlight_rect.top - 16.0
                    && my <= self.spotlight_rect.bottom + 4.0
                {
                    self.hovered_spotlight = true;
                }
            } else {
                self.spotlight_target_scale = 1.0;
            }

            if cfg.dock_show_launchpad {
                let ldx = (mx - self.launchpad_cx).abs();
                self.launchpad_target_scale = 1.0 + (max_mag - 1.0) * (-0.5 * (ldx / sigma).powi(2)).exp();
                if mx >= self.launchpad_rect.left - 4.0
                    && mx <= self.launchpad_rect.right + 4.0
                    && my >= self.launchpad_rect.top - 16.0
                    && my <= self.launchpad_rect.bottom + 4.0
                {
                    self.hovered_launchpad = true;
                }
            } else {
                self.launchpad_target_scale = 1.0;
            }

            let sdx = (mx - self.settings_cx).abs();
            self.settings_target_scale = 1.0 + (max_mag - 1.0) * (-0.5 * (sdx / sigma).powi(2)).exp();
            if mx >= self.settings_rect.left - 4.0
                && mx <= self.settings_rect.right + 4.0
                && my >= self.settings_rect.top - 16.0
                && my <= self.settings_rect.bottom + 4.0
            {
                self.hovered_settings = true;
            }

            if cfg.dock_show_downloads {
                let ddx = (mx - self.downloads_cx).abs();
                self.downloads_target_scale = 1.0 + (max_mag - 1.0) * (-0.5 * (ddx / sigma).powi(2)).exp();
                if mx >= self.downloads_rect.left - 4.0
                    && mx <= self.downloads_rect.right + 4.0
                    && my >= self.downloads_rect.top - 16.0
                    && my <= self.downloads_rect.bottom + 4.0
                {
                    self.hovered_downloads = true;
                }
            } else {
                self.downloads_target_scale = 1.0;
            }

            if cfg.dock_show_trash {
                let tdx = (mx - self.trash_cx).abs();
                self.trash_target_scale = 1.0 + (max_mag - 1.0) * (-0.5 * (tdx / sigma).powi(2)).exp();
                if mx >= self.trash_rect.left - 4.0
                    && mx <= self.trash_rect.right + 4.0
                    && my >= self.trash_rect.top - 16.0
                    && my <= self.trash_rect.bottom + 4.0
                {
                    self.hovered_trash = true;
                }
            } else {
                self.trash_target_scale = 1.0;
            }

            let any_special = self.hovered_spotlight
                || self.hovered_launchpad
                || self.hovered_settings
                || self.hovered_downloads
                || self.hovered_trash;
            let mut best_dist = f32::MAX;
            for (i, slot) in self.slots.iter_mut().enumerate() {
                let dx = (mx - slot.cx).abs();
                let gaussian = (-0.5 * (dx / sigma).powi(2)).exp();
                slot.target_scale = 1.0 + (max_mag - 1.0) * gaussian;
                if !any_special && dx < slot.size * 0.56 && dx < best_dist {
                    best_dist = dx;
                    self.hovered_idx = Some(i);
                }
            }
        } else {
            self.spotlight_target_scale = 1.0;
            self.launchpad_target_scale = 1.0;
            self.settings_target_scale = 1.0;
            self.downloads_target_scale = 1.0;
            self.trash_target_scale = 1.0;
            for slot in &mut self.slots {
                slot.target_scale = 1.0;
            }
        }
        if prev_hover
            != (
                self.hovered_idx,
                self.hovered_spotlight,
                self.hovered_launchpad,
                self.hovered_settings,
                self.hovered_downloads,
                self.hovered_trash,
            )
        {
            self.dirty = true;
        }

        // V5.1 Sub-Stepped Critically-Damped Spring Magnification (240 Hz magnetic macOS wave!)
        for (cur, vel, tgt) in [
            (&mut self.spotlight_scale, &mut self.spotlight_vel, self.spotlight_target_scale),
            (&mut self.launchpad_scale, &mut self.launchpad_vel, self.launchpad_target_scale),
            (&mut self.settings_scale, &mut self.settings_vel, self.settings_target_scale),
            (&mut self.downloads_scale, &mut self.downloads_vel, self.downloads_target_scale),
            (&mut self.trash_scale, &mut self.trash_vel, self.trash_target_scale),
        ] {
            let mut sp = Spring1D { pos: *cur, vel: *vel, target: tgt };
            if sp.step(dt, SpringConfig::DOCK_MAG) {
                *cur = sp.pos;
                *vel = sp.vel;
                self.dirty = true;
            }
            if sp.is_moving(SpringConfig::DOCK_MAG) {
                still_moving = true;
            }
        }
        for slot in &mut self.slots {
            let mut sp = Spring1D {
                pos: slot.scale,
                vel: slot.scale_vel,
                target: slot.target_scale,
            };
            if sp.step(dt, SpringConfig::DOCK_MAG) {
                slot.scale = sp.pos;
                slot.scale_vel = sp.vel;
                self.dirty = true;
            }
            if sp.is_moving(SpringConfig::DOCK_MAG) {
                still_moving = true;
            }

            if let Some(p) = slot.bounce_phase {
                let next_p = p + dt * 0.88;
                if next_p >= 1.0 {
                    slot.bounce_phase = None;
                } else {
                    slot.bounce_phase = Some(next_p);
                    still_moving = true;
                }
                self.dirty = true;
            }
        }

        // V5.1 Liquid-Light Gliding Shelf Reflection beneath hovered icon!
        let target_glow_x = if self.hovered_spotlight {
            Some(self.spotlight_cx)
        } else if self.hovered_launchpad {
            Some(self.launchpad_cx)
        } else if self.hovered_settings {
            Some(self.settings_cx)
        } else if self.hovered_downloads {
            Some(self.downloads_cx)
        } else if self.hovered_trash {
            Some(self.trash_cx)
        } else {
            self.hovered_idx.and_then(|idx| self.slots.get(idx).map(|s| s.cx))
        };
        if let Some(gx) = target_glow_x {
            if !self.shelf_glow_init || self.shelf_glow_alpha.pos < 0.04 {
                self.shelf_glow_x.snap(gx);
                self.shelf_glow_init = true;
            } else {
                self.shelf_glow_x.set_target(gx);
            }
            self.shelf_glow_alpha.set_target(1.0);
        } else {
            self.shelf_glow_alpha.set_target(0.0);
        }
        if self.shelf_glow_x.step(dt, SpringConfig::PILL_GLIDE)
            || self.shelf_glow_alpha.step(dt, SpringConfig::SCALAR_FAST)
        {
            self.dirty = true;
        }
        if self.shelf_glow_x.is_moving(SpringConfig::PILL_GLIDE)
            || self.shelf_glow_alpha.is_moving(SpringConfig::SCALAR_FAST)
        {
            still_moving = true;
        }

        // Smoothly glide floating tooltip X/Y and fade opacity in/out at 240 FPS with Spring1D!
        let want_tip = if self.hide_progress < 0.25 && !self.dragging_reorder {
            if self.hovered_spotlight {
                Some((
                    self.spotlight_cx,
                    self.spotlight_rect.top - 10.0,
                    "Spotlight".to_string(),
                ))
            } else if self.hovered_launchpad {
                Some((
                    self.launchpad_cx,
                    self.launchpad_rect.top - 10.0,
                    "Launchpad".to_string(),
                ))
            } else if self.hovered_settings {
                Some((
                    self.settings_cx,
                    self.settings_rect.top - 10.0,
                    tr(cfg.language, "Ajustes", "Settings").to_string(),
                ))
            } else if self.hovered_downloads {
                Some((
                    self.downloads_cx,
                    self.downloads_rect.top - 10.0,
                    tr(cfg.language, "Descargas", "Downloads").to_string(),
                ))
            } else if self.hovered_trash {
                let lbl = if self.trash_items > 0 {
                    format!("{} ({})", tr(cfg.language, "Papelera", "Trash"), self.trash_items)
                } else {
                    tr(cfg.language, "Papelera", "Trash").to_string()
                };
                Some((self.trash_cx, self.trash_rect.top - 10.0, lbl))
            } else if let Some(idx) = self.hovered_idx {
                self.slots.get(idx).map(|s| {
                    let lift = (s.scale - 1.0) * icon_base * 0.45;
                    let top = (self.win_h_dip - DOCK_BOTTOM_PAD - PILL_PAD_Y) - s.size - lift;
                    let lbl = if s.entry.hwnds.len() >= 2 {
                        format!("{} ({})", s.entry.name, s.entry.hwnds.len())
                    } else {
                        s.entry.name.clone()
                    };
                    (s.cx, top - 10.0, lbl)
                })
            } else {
                None
            }
        } else {
            None
        };
        if let Some((tx, ty, txt)) = want_tip {
            if self.tooltip_alpha.pos < 0.04 {
                self.tooltip_x.snap(tx);
                self.tooltip_y.snap(ty);
            } else {
                self.tooltip_x.set_target(tx);
                self.tooltip_y.set_target(ty);
            }
            if self.tooltip_text != txt {
                self.tooltip_text = txt;
                self.dirty = true;
            }
            self.tooltip_alpha.set_target(1.0);
        } else {
            self.tooltip_alpha.set_target(0.0);
        }
        let tx_m = self.tooltip_x.step(dt, SpringConfig::PILL_GLIDE);
        let ty_m = self.tooltip_y.step(dt, SpringConfig::PILL_GLIDE);
        let ta_m = self.tooltip_alpha.step(dt, SpringConfig::SCALAR_FAST);
        if tx_m || ty_m || ta_m {
            self.dirty = true;
        }
        if self.tooltip_x.is_moving(SpringConfig::PILL_GLIDE)
            || self.tooltip_y.is_moving(SpringConfig::PILL_GLIDE)
            || self.tooltip_alpha.is_moving(SpringConfig::SCALAR_FAST)
        {
            still_moving = true;
        }

        // ONLY stay in high-FPS animation mode when something is actually moving or cursor just moved!
        self.animating = still_moving || mouse_moved;
    }

    pub fn render_if_dirty(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        wallpaper_glass: &WallpaperGlassCache,
    ) {
        if !self.visible || self.hidden_for_fs {
            return;
        }
        if self.backdrop_ver != wallpaper_glass.version || self.backdrop_bmp.is_none() {
            self.backdrop_bmp = wallpaper_glass.build_blurred_bitmap(gfx, &self.surface.d2d);
            self.backdrop_ver = wallpaper_glass.version;
            self.backdrop_dims = (
                wallpaper_glass.width.max(1) as f32,
                wallpaper_glass.height.max(1) as f32,
            );
            self.dirty = true;
        }
        if !self.dirty {
            return;
        }
        self.dirty = false;

        let icon_base = cfg.dock_icon_size.clamp(34.0, 68.0);
        let pill_h = icon_base + PILL_PAD_Y * 2.0;
        let slide_y = self.hide_progress * (pill_h + DOCK_BOTTOM_PAD + 24.0);
        let pill_bottom = self.win_h_dip - DOCK_BOTTOM_PAD + slide_y;
        let pill_top = pill_bottom - pill_h;

        // Calculate dynamic pill width from current scaled slots + settings gear
        let first_unpinned = self.slots.iter().position(|s| !s.entry.is_pinned);
        let has_pinned = self.slots.iter().any(|s| s.entry.is_pinned);
        let has_running_sep = has_pinned && first_unpinned.is_some();

        let spotlight_size = if cfg.dock_show_spotlight { icon_base * self.spotlight_scale } else { 0.0 };
        let launchpad_size = if cfg.dock_show_launchpad { icon_base * self.launchpad_scale } else { 0.0 };
        let settings_size = icon_base * self.settings_scale;
        let downloads_size = if cfg.dock_show_downloads { icon_base * self.downloads_scale } else { 0.0 };
        let trash_size = if cfg.dock_show_trash { icon_base * self.trash_scale } else { 0.0 };

        let mut content_w = 0.0f32;
        if cfg.dock_show_spotlight {
            content_w += spotlight_size;
            if cfg.dock_show_launchpad {
                content_w += ICON_GAP;
            }
        }
        if cfg.dock_show_launchpad {
            content_w += launchpad_size;
        }
        if cfg.dock_show_spotlight || cfg.dock_show_launchpad {
            content_w += SEP_WIDTH;
        }
        for (i, slot) in self.slots.iter().enumerate() {
            if has_running_sep && Some(i) == first_unpinned {
                content_w += SEP_WIDTH;
            }
            content_w += icon_base * slot.scale;
            if i + 1 < self.slots.len() {
                content_w += ICON_GAP;
            }
        }
        // Always include separator + Settings gear + optional Downloads Stack + optional macOS Trash
        if !self.slots.is_empty() {
            content_w += SEP_WIDTH;
        }
        content_w += settings_size;
        if cfg.dock_show_downloads {
            content_w += ICON_GAP + downloads_size;
        }
        if cfg.dock_show_trash {
            content_w += ICON_GAP + trash_size;
        }

        let pill_w = (content_w + PILL_PAD_X * 2.0).min(self.win_w_dip - 12.0);
        let pill_left = (self.win_w_dip - pill_w) * 0.5;
        let pill_right = pill_left + pill_w;
        self.pill_rect = D2D_RECT_F {
            left: pill_left,
            top: pill_top,
            right: pill_right,
            bottom: pill_bottom,
        };

        let d2d = self.surface.begin_draw();

        if self.hide_progress < 0.99 {
            // 1. Real-Time GPU Live HostBackdropBrush OR Wallpaper Liquid Glass Dock Pill!
            let radius = (pill_h * 0.36).clamp(18.0, 26.0);
            let accent = cfg.accent_rgb();
            let [wr, wg, wb] = accent;
            let is_light_dock = cfg.is_light_mode();

            if cfg.dock_material == DockMaterial::Obsidian {
                self.surface.set_live_backdrop(self.pill_rect, radius, false);
                draw_soft_shadow(&d2d, self.pill_rect, radius, 12.0, 5.0, 0.54);
                let pill_rr = D2D1_ROUNDED_RECT { rect: self.pill_rect, radiusX: radius, radiusY: radius };
                if let Some(bg) = linear_gradient_brush(
                    &d2d,
                    D2D_POINT_2F { x: pill_left, y: pill_top },
                    D2D_POINT_2F { x: pill_left, y: pill_bottom },
                    rgba(12, 13, 18, 0.94),
                    rgba(5, 6, 9, 0.97),
                ) {
                    unsafe { d2d.FillRoundedRectangle(&pill_rr, &bg); }
                }
                draw_liquid_glass_rim(&d2d, self.pill_rect, radius, 0.30, 0.12, 0.20, 1.1);
            } else if self.surface.has_live_backdrop() {
                self.surface.set_live_backdrop(self.pill_rect, radius, true);
                draw_live_gpu_glass_capsule(
                    gfx,
                    &d2d,
                    self.pill_rect,
                    radius,
                    cfg.glass_opacity,
                    is_light_dock,
                    accent,
                    None,
                    false,
                );
            } else {
                let bd_opt = self.backdrop_bmp.as_ref().map(|bmp| {
                    let src = map_monitor_backdrop_src(
                        self.pill_rect,
                        self.win_x,
                        self.win_y,
                        self.dpi_scale,
                        self.active_mon,
                        self.backdrop_dims.0,
                        self.backdrop_dims.1,
                    );
                    (bmp, src)
                });
                draw_liquid_glass_capsule(
                    gfx,
                    &d2d,
                    bd_opt,
                    self.pill_rect,
                    radius,
                    cfg.glass_opacity,
                    is_light_dock,
                    accent,
                    None,
                    false,
                );
            }

            // V5.1 Liquid-Light Gliding Ambient Shelf Glow under hovered icon!
            let ga = self.shelf_glow_alpha.pos.clamp(0.0, 1.0);
            if ga > 0.015 {
                let hcx = self.shelf_glow_x.pos.clamp(pill_left + 28.0, pill_right - 28.0);
                draw_soft_glow_ellipse(
                    &d2d,
                    hcx,
                    pill_bottom - 14.0,
                    icon_base * 0.76,
                    16.0,
                    ((wr as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
                    ((wg as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
                    ((wb as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
                    0.24 * ga,
                );
            }

            // 2. Render Dock Icons & Vertical-Gradient Glass Separators
            let mut x = pill_left + PILL_PAD_X;
            let icon_baseline = pill_bottom - PILL_PAD_Y;

            let draw_sep = |sx: f32| {
                let (sc_outer, sc_core) = if is_light_dock {
                    (rgba(20, 24, 36, 0.12), rgba(20, 24, 36, 0.28))
                } else {
                    (rgba(255, 255, 255, 0.14), rgba(255, 255, 255, 0.30))
                };
                if let Some(sb) = solid_brush(&d2d, sc_outer) {
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: sx, y: pill_top + 11.0 },
                            D2D_POINT_2F { x: sx, y: pill_bottom - 11.0 },
                            &sb,
                            1.0,
                            None,
                        );
                    }
                }
                if let Some(sb) = solid_brush(&d2d, sc_core) {
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: sx, y: pill_top + 17.0 },
                            D2D_POINT_2F { x: sx, y: pill_bottom - 17.0 },
                            &sb,
                            1.0,
                            None,
                        );
                    }
                }
            };

            // Optional Far-Left Built-in Spotlight & Launchpad Buttons (respecting IconStyle!)
            if cfg.dock_show_spotlight {
                let sp_press = if self.pressed_spotlight { 0.91 } else { 1.0 };
                let sp_draw = spotlight_size * sp_press;
                let sp_off = (spotlight_size - sp_draw) * 0.5;
                let sp_lift = ((self.spotlight_scale - 1.0) * icon_base * 0.45 - if self.pressed_spotlight { 2.5 } else { 0.0 }).max(0.0);
                let sp_rect = D2D_RECT_F {
                    left: x + sp_off,
                    top: icon_baseline - sp_draw - sp_lift,
                    right: x + sp_off + sp_draw,
                    bottom: icon_baseline - sp_lift,
                };
                self.spotlight_rect = D2D_RECT_F {
                    left: x,
                    top: icon_baseline - spotlight_size - sp_lift,
                    right: x + spotlight_size,
                    bottom: icon_baseline - sp_lift,
                };
                self.spotlight_cx = x + spotlight_size * 0.5;
                draw_builtin_dock_plate(&d2d, sp_rect, cfg.icon_style, accent, rgba(56, 148, 255, 0.98), rgba(88, 64, 232, 0.98), self.hovered_spotlight);
                draw_spotlight_glyph(gfx, &d2d, sp_rect, builtin_glyph_color(cfg.icon_style, accent));
                x += spotlight_size;
                if cfg.dock_show_launchpad {
                    x += ICON_GAP;
                }
            }

            if cfg.dock_show_launchpad {
                let lp_press = if self.pressed_launchpad { 0.91 } else { 1.0 };
                let lp_draw = launchpad_size * lp_press;
                let lp_off = (launchpad_size - lp_draw) * 0.5;
                let lp_lift = ((self.launchpad_scale - 1.0) * icon_base * 0.45 - if self.pressed_launchpad { 2.5 } else { 0.0 }).max(0.0);
                let lp_rect = D2D_RECT_F {
                    left: x + lp_off,
                    top: icon_baseline - lp_draw - lp_lift,
                    right: x + lp_off + lp_draw,
                    bottom: icon_baseline - lp_lift,
                };
                self.launchpad_rect = D2D_RECT_F {
                    left: x,
                    top: icon_baseline - launchpad_size - lp_lift,
                    right: x + launchpad_size,
                    bottom: icon_baseline - lp_lift,
                };
                self.launchpad_cx = x + launchpad_size * 0.5;
                draw_builtin_dock_plate(&d2d, lp_rect, cfg.icon_style, accent, rgba(108, 122, 246, 0.96), rgba(74, 86, 198, 0.98), self.hovered_launchpad);
                draw_sf_launchpad_grid(
                    &d2d,
                    (lp_rect.left + lp_rect.right) * 0.5,
                    (lp_rect.top + lp_rect.bottom) * 0.5,
                    lp_draw * 0.62,
                    builtin_glyph_color(cfg.icon_style, accent),
                );
                x += launchpad_size;
            }

            if cfg.dock_show_spotlight || cfg.dock_show_launchpad {
                draw_sep(x + SEP_WIDTH * 0.5);
                x += SEP_WIDTH;
            }

            for i in 0..self.slots.len() {
                if has_running_sep && Some(i) == first_unpinned {
                    draw_sep(x + SEP_WIDTH * 0.5);
                    x += SEP_WIDTH;
                }

                let sz = icon_base * self.slots[i].scale;
                let press_mul = if self.pressed_idx == Some(i) && !self.dragging_reorder {
                    0.91
                } else {
                    1.0
                };
                let draw_sz = sz * press_mul;
                let draw_off_x = (sz - draw_sz) * 0.5;
                let (bounce_y, squash_x, squash_y) = self.slots[i]
                    .bounce_phase
                    .map(compute_dock_bounce_physics)
                    .unwrap_or((0.0, 1.0, 1.0));

                // Magnified icons rise slightly above the dock baseline just like macOS!
                let is_dragged = self.dragging_reorder && self.drag_idx == Some(i);
                let press_drop = if press_mul < 1.0 { 2.5 } else { 0.0 };
                let drag_lift = if is_dragged { 8.5 } else { 0.0 };
                let lift = ((self.slots[i].scale - 1.0) * icon_base * 0.45 + bounce_y + drag_lift - press_drop).max(0.0);
                let draw_w = draw_sz * squash_x;
                let draw_h = draw_sz * squash_y;
                let draw_off_x_s = (sz - draw_w) * 0.5;
                let icon_rect = D2D_RECT_F {
                    left: x + draw_off_x_s,
                    top: icon_baseline - draw_h - lift,
                    right: x + draw_off_x_s + draw_w,
                    bottom: icon_baseline - lift,
                };
                let _ = draw_off_x;
                self.slots[i].cx = x + sz * 0.5;
                self.slots[i].size = sz;

                let icon_radius = draw_sz * 0.23;

                if is_dragged {
                    draw_soft_glow_ellipse(
                        &d2d,
                        (icon_rect.left + icon_rect.right) * 0.5,
                        (icon_rect.top + icon_rect.bottom) * 0.5,
                        draw_sz * 0.72,
                        draw_sz * 0.72,
                        wr,
                        wg,
                        wb,
                        0.42,
                    );
                } else if Some(i) == self.hovered_idx {
                    // Authentic macOS 26 Tahoe magnetic optical deck reflection beneath hovered icon!
                    draw_soft_glow_ellipse(
                        &d2d,
                        (icon_rect.left + icon_rect.right) * 0.5,
                        icon_baseline - 2.0,
                        draw_sz * 0.64,
                        14.0,
                        wr,
                        wg,
                        wb,
                        0.32,
                    );
                }

                // Subtle crisp icon drop shadow so real logos pop with macOS depth off the glass pill!
                draw_soft_shadow(
                    &d2d,
                    icon_rect,
                    icon_radius,
                    if is_dragged || Some(i) == self.hovered_idx { 8.5 } else { 3.5 },
                    if is_dragged || Some(i) == self.hovered_idx { 5.0 } else { 2.0 },
                    if is_dragged || Some(i) == self.hovered_idx { 0.52 } else { 0.24 },
                );

                if let Some(Some(bmp)) = self.icon_cache.get(&self.slots[i].entry.id) {
                    // Ultra-fast 0-layer draw: squircle rounding is already baked into the bitmap!
                    draw_fast_bitmap(&d2d, bmp, icon_rect, 1.0);
                } else {
                    draw_fallback_app_icon(
                        gfx,
                        &d2d,
                        icon_rect,
                        icon_radius,
                        &self.slots[i].entry.name,
                        rgba(96, 118, 220, 0.95),
                    );
                }
                if is_dragged {
                    if let Some(gb) = solid_brush(&d2d, rgba(wr, wg, wb, 0.96)) {
                        unsafe {
                            d2d.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: icon_rect, radiusX: icon_radius, radiusY: icon_radius },
                                &gb,
                                2.0,
                                None,
                            );
                        }
                    }
                }

                // Multi-window macOS-style corner count badge (2, 3, ..., 9+)
                let win_cnt = self.slots[i].entry.hwnds.len();
                if win_cnt >= 2 {
                    let badge_lbl = if win_cnt > 9 { "9+".to_string() } else { win_cnt.to_string() };
                    let br_w = if win_cnt > 9 { 18.0 } else { 15.0 };
                    let br_h = 15.0;
                    let b_rect = D2D_RECT_F {
                        left: icon_rect.right - br_w * 0.72,
                        top: icon_rect.top - 2.5,
                        right: icon_rect.right + br_w * 0.28,
                        bottom: icon_rect.top - 2.5 + br_h,
                    };
                    let b_rr = D2D1_ROUNDED_RECT { rect: b_rect, radiusX: 7.5, radiusY: 7.5 };
                    draw_soft_shadow(&d2d, b_rect, 7.5, 3.0, 1.5, 0.42);
                    if let Some(bg) = solid_brush(&d2d, rgba(20, 24, 34, 0.95)) {
                        unsafe { d2d.FillRoundedRectangle(&b_rr, &bg); }
                    }
                    if let Some(bd) = solid_brush(&d2d, rgba(wr, wg, wb, 0.85)) {
                        unsafe { d2d.DrawRoundedRectangle(&b_rr, &bd, 1.0, None); }
                    }
                    draw_text_center(
                        gfx,
                        &d2d,
                        &badge_lbl,
                        b_rect,
                        9.4,
                        weight_bold(),
                        rgba(255, 255, 255, 0.98),
                    );
                }

                // Active app = sleek glowing pill bar with halo; multi-window = dual crisp dots!
                if self.slots[i].entry.is_running {
                    let cx_i = x + sz * 0.5;
                    let ind_light = cfg.dock_material == DockMaterial::FrostLight;
                    if self.slots[i].entry.is_active {
                        draw_soft_glow_ellipse(&d2d, cx_i, pill_bottom - 4.1, 12.0, 4.5, wr, wg, wb, 0.40);
                        let ic = if ind_light { rgba(16, 18, 28, 0.92) } else { rgba(255, 255, 255, 0.98) };
                        if let Some(db) = solid_brush(&d2d, ic) {
                            let ind_r = D2D_RECT_F {
                                left: cx_i - 6.5,
                                top: pill_bottom - 5.6,
                                right: cx_i + 6.5,
                                bottom: pill_bottom - 2.6,
                            };
                            unsafe {
                                d2d.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT { rect: ind_r, radiusX: 1.5, radiusY: 1.5 },
                                    &db,
                                );
                            }
                        }
                    } else {
                        let dc = if ind_light { rgba(28, 32, 46, 0.65) } else { rgba(225, 232, 255, 0.72) };
                        if let Some(db) = solid_brush(&d2d, dc) {
                            let multi = self.slots[i].entry.hwnds.len() >= 2;
                            if multi {
                                unsafe {
                                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx_i - 3.6, y: pill_bottom - 4.2 }, radiusX: 2.0, radiusY: 2.0 }, &db);
                                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx_i + 3.6, y: pill_bottom - 4.2 }, radiusX: 2.0, radiusY: 2.0 }, &db);
                                }
                            } else {
                                unsafe {
                                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx_i, y: pill_bottom - 4.2 }, radiusX: 2.2, radiusY: 2.2 }, &db);
                                }
                            }
                        }
                    }
                }

                x += sz;
                if i + 1 < self.slots.len() {
                    x += ICON_GAP;
                }
            }

            // Separator + Built-in macOS System Settings Titanium Gear Button
            if !self.slots.is_empty() {
                draw_sep(x + SEP_WIDTH * 0.5);
                x += SEP_WIDTH;
            }
            let s_press = if self.pressed_settings { 0.91 } else { 1.0 };
            let s_draw = settings_size * s_press;
            let s_off = (settings_size - s_draw) * 0.5;
            let s_lift = ((self.settings_scale - 1.0) * icon_base * 0.45 - if self.pressed_settings { 2.5 } else { 0.0 }).max(0.0);
            let s_rect = D2D_RECT_F {
                left: x + s_off,
                top: icon_baseline - s_draw - s_lift,
                right: x + s_off + s_draw,
                bottom: icon_baseline - s_lift,
            };
            self.settings_rect = D2D_RECT_F {
                left: x,
                top: icon_baseline - settings_size - s_lift,
                right: x + settings_size,
                bottom: icon_baseline - s_lift,
            };
            self.settings_cx = x + settings_size * 0.5;
            draw_builtin_dock_plate(&d2d, s_rect, cfg.icon_style, accent, rgba(116, 122, 142, 0.96), rgba(48, 52, 66, 0.98), self.hovered_settings);
            // Precision sculpted macOS System Settings metallic gear inside button
            draw_settings_glyph(&d2d, s_rect);
            x += settings_size;

            // Optional macOS Blue Downloads Folder Stack Button
            if cfg.dock_show_downloads {
                x += ICON_GAP;
                let dl_press = if self.pressed_downloads { 0.91 } else { 1.0 };
                let dl_draw = downloads_size * dl_press;
                let dl_off = (downloads_size - dl_draw) * 0.5;
                let dl_lift = ((self.downloads_scale - 1.0) * icon_base * 0.45 - if self.pressed_downloads { 2.5 } else { 0.0 }).max(0.0);
                let dl_rect = D2D_RECT_F {
                    left: x + dl_off,
                    top: icon_baseline - dl_draw - dl_lift,
                    right: x + dl_off + dl_draw,
                    bottom: icon_baseline - dl_lift,
                };
                self.downloads_rect = D2D_RECT_F {
                    left: x,
                    top: icon_baseline - downloads_size - dl_lift,
                    right: x + downloads_size,
                    bottom: icon_baseline - dl_lift,
                };
                self.downloads_cx = x + downloads_size * 0.5;
                draw_macos_downloads_icon(gfx, &d2d, dl_rect, cfg.icon_style, accent, self.hovered_downloads);
                x += downloads_size;
            }

            // Optional Far-Right Authentic macOS Glass Trash / Recycle Bin
            if cfg.dock_show_trash {
                x += ICON_GAP;
                let tr_press = if self.pressed_trash { 0.91 } else { 1.0 };
                let tr_draw = trash_size * tr_press;
                let tr_off = (trash_size - tr_draw) * 0.5;
                let tr_lift = ((self.trash_scale - 1.0) * icon_base * 0.45 - if self.pressed_trash { 2.5 } else { 0.0 }).max(0.0);
                let tr_rect = D2D_RECT_F {
                    left: x + tr_off,
                    top: icon_baseline - tr_draw - tr_lift,
                    right: x + tr_off + tr_draw,
                    bottom: icon_baseline - tr_lift,
                };
                self.trash_rect = D2D_RECT_F {
                    left: x,
                    top: icon_baseline - trash_size - tr_lift,
                    right: x + trash_size,
                    bottom: icon_baseline - tr_lift,
                };
                self.trash_cx = x + trash_size * 0.5;
                draw_macos_trash_icon(gfx, &d2d, tr_rect, self.trash_items > 0, cfg.icon_style, accent, self.hovered_trash);
            }

            // 3. V5.1 Spring-Gliding Liquid Glass Floating macOS Tooltip with Specular Rim & Pointer Arrow
            let tip_a = self.tooltip_alpha.pos.clamp(0.0, 1.0);
            if tip_a > 0.02 && !self.tooltip_text.is_empty() {
                let a = tip_a;
                let (tw, _) = gfx.measure_text(&self.tooltip_text, 12.0, weight_medium());
                let box_w = (tw + 24.0).clamp(56.0, 210.0);
                let box_h = 26.0;
                let left = (self.tooltip_x.pos - box_w * 0.5).clamp(4.0, self.win_w_dip - box_w - 4.0);
                let top = (self.tooltip_y.pos - box_h - 4.0 + (1.0 - a) * 5.0).max(2.0);
                let tr_rect = D2D_RECT_F {
                    left,
                    top,
                    right: left + box_w,
                    bottom: top + box_h,
                };
                draw_soft_shadow(&d2d, tr_rect, 10.0, 6.0, 2.5, if is_light_dock { 0.22 * a } else { 0.40 * a });
                let tr_rr = D2D1_ROUNDED_RECT { rect: tr_rect, radiusX: 10.0, radiusY: 10.0 };
                let tip_bg = if is_light_dock {
                    rgba(248, 250, 255, 0.94 * a)
                } else {
                    rgba(18, 21, 32, 0.90 * a)
                };
                let tip_fg = if is_light_dock {
                    rgba(16, 18, 28, 0.96 * a)
                } else {
                    rgba(255, 255, 255, 0.98 * a)
                };
                if let Some(tbg) = solid_brush(&d2d, tip_bg) {
                    unsafe { d2d.FillRoundedRectangle(&tr_rr, &tbg); }
                }
                draw_liquid_glass_rim(&d2d, tr_rect, 10.0, 0.34 * a, 0.12 * a, 0.18 * a, 0.9);
                let ax = self.tooltip_x.pos.clamp(left + 11.0, left + box_w - 11.0);
                draw_polygon_filled(
                    gfx,
                    &d2d,
                    &[
                        D2D_POINT_2F { x: ax - 5.0, y: tr_rect.bottom - 0.5 },
                        D2D_POINT_2F { x: ax + 5.0, y: tr_rect.bottom - 0.5 },
                        D2D_POINT_2F { x: ax, y: tr_rect.bottom + 4.5 },
                    ],
                    tip_bg,
                );
                draw_text_center(
                    gfx,
                    &d2d,
                    &self.tooltip_text,
                    tr_rect,
                    11.8,
                    weight_medium(),
                    tip_fg,
                );
            }
        }

        self.surface.end_draw_and_present(gfx);
    }

    pub fn handle_left_down(&mut self, lparam: LPARAM) {
        let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
        self.pressed_idx = self.hovered_idx;
        self.pressed_spotlight = self.hovered_spotlight;
        self.pressed_launchpad = self.hovered_launchpad;
        self.pressed_settings = self.hovered_settings;
        self.pressed_downloads = self.hovered_downloads;
        self.pressed_trash = self.hovered_trash;
        if let Some(idx) = self.hovered_idx {
            if self.slots.get(idx).map(|s| s.entry.is_pinned).unwrap_or(false) {
                self.drag_idx = Some(idx);
                self.drag_start_x = lx;
                self.dragging_reorder = false;
            }
        }
        self.dirty = true;
    }

    pub fn handle_mouse_move(&mut self, lparam: LPARAM, cfg: &mut AppConfig) {
        let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
        if let Some(from) = self.drag_idx {
            if (lx - self.drag_start_x).abs() > 10.0 {
                self.dragging_reorder = true;
            }
            if self.dragging_reorder {
                // Find target pinned slot by cursor X
                for i in 0..self.slots.len() {
                    if i != from && self.slots[i].entry.is_pinned
                        && (lx - self.slots[i].cx).abs() < self.slots[i].size * 0.42 {
                            self.slots.swap(from, i);
                            self.drag_idx = Some(i);
                            cfg.pin_order = self
                                .slots
                                .iter()
                                .filter(|s| s.entry.is_pinned)
                                .map(|s| s.entry.id.clone())
                                .collect();
                            cfg.save();
                            self.dirty = true;
                            break;
                        }
                }
            }
        }
    }

    pub fn handle_left_up(&mut self, actions: &mut Vec<AppAction>) {
        let was_reordering = self.dragging_reorder;
        self.drag_idx = None;
        self.dragging_reorder = false;
        self.pressed_idx = None;
        self.pressed_spotlight = false;
        self.pressed_launchpad = false;
        self.pressed_settings = false;
        self.pressed_downloads = false;
        self.pressed_trash = false;
        self.dirty = true;
        if was_reordering {
            return;
        }
        if self.hovered_spotlight {
            actions.push(AppAction::OpenSpotlight);
            return;
        }
        if self.hovered_launchpad {
            actions.push(AppAction::OpenLaunchpad);
            return;
        }
        if self.hovered_settings {
            actions.push(AppAction::OpenSettings);
            return;
        }
        if self.hovered_downloads {
            let screen_cx = self.win_x + (self.downloads_cx * self.dpi_scale).round() as i32;
            actions.push(AppAction::ToggleDownloadsStack(screen_cx));
            return;
        }
        if self.hovered_trash {
            actions.push(AppAction::OpenTrash);
            return;
        }
        if let Some(idx) = self.hovered_idx {
            if let Some(slot) = self.slots.get_mut(idx) {
                let launched = activate_or_launch_app(&slot.entry);
                if launched {
                    slot.bounce_phase = Some(0.0);
                    self.animating = true;
                    self.dirty = true;
                }
            }
        }
    }

    /// Middle-click any Dock app icon to launch a fresh new window/instance immediately!
    pub fn handle_middle_down(&mut self) {
        if let Some(idx) = self.hovered_idx {
            if let Some(slot) = self.slots.get_mut(idx) {
                launch_path(&slot.entry.target_path, &slot.entry.args);
                slot.bounce_phase = Some(0.0);
                self.animating = true;
                self.dirty = true;
            }
        }
    }

    /// Scroll wheel over a hovered running Dock app icon smoothly cycles through its open windows!
    pub fn handle_wheel(&mut self, wparam: WPARAM) {
        let Some(idx) = self.hovered_idx else { return };
        let Some(slot) = self.slots.get(idx) else { return };
        if slot.entry.hwnds.is_empty() {
            return;
        }
        let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
        if slot.entry.hwnds.len() == 1 {
            focus_window_hwnd(slot.entry.hwnds[0]);
            return;
        }
        let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize };
        let cur = slot.entry.hwnds.iter().position(|&h| h == fg).unwrap_or(0);
        let len = slot.entry.hwnds.len() as isize;
        let step = if delta > 0 { -1isize } else { 1isize };
        let next = ((cur as isize + step).rem_euclid(len)) as usize;
        focus_window_hwnd(slot.entry.hwnds[next]);
    }

    pub fn handle_drop_files(
        &mut self,
        wparam: WPARAM,
        gfx: &GfxContext,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        let hdrop = HDROP(wparam.0 as *mut _);
        let mut drop_pt = POINT::default();
        let has_drop_pt = unsafe { DragQueryPoint(hdrop, &mut drop_pt).as_bool() };
        let drop_lx = drop_pt.x as f32 / self.dpi_scale;
        let drop_ly = drop_pt.y as f32 / self.dpi_scale;
        let dropped_on_trash = has_drop_pt
            && cfg.dock_show_trash
            && drop_lx >= self.trash_rect.left - 8.0
            && drop_lx <= self.trash_rect.right + 8.0
            && drop_ly >= self.trash_rect.top - 12.0
            && drop_ly <= self.trash_rect.bottom + 8.0;

        // Check if file was dropped directly onto an existing Dock app icon (macOS Drag-To-Open!)
        let dropped_on_slot: Option<usize> = if has_drop_pt && !dropped_on_trash {
            self.slots.iter().enumerate().find_map(|(i, s)| {
                let half = (s.size * 0.5).max(20.0);
                if (drop_lx - s.cx).abs() <= half
                    && drop_ly >= self.pill_rect.top - 24.0
                    && drop_ly <= self.pill_rect.bottom + 6.0
                {
                    Some(i)
                } else {
                    None
                }
            })
        } else {
            None
        };

        let mut paths = Vec::new();
        unsafe {
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                if Path::new(&path).exists() {
                    paths.push(path);
                }
            }
            DragFinish(hdrop);
        }

        if paths.is_empty() {
            return;
        }

        if dropped_on_trash {
            // Safe Drag-to-Trash: sends dropped files to Windows Recycle Bin with Undo support!
            let mut double_null: Vec<u16> = Vec::new();
            for p in &paths {
                double_null.extend(p.encode_utf16());
                double_null.push(0);
            }
            double_null.push(0);
            let mut op = SHFILEOPSTRUCTW {
                hwnd: self.hwnd,
                wFunc: FO_DELETE,
                pFrom: PCWSTR(double_null.as_ptr()),
                pTo: PCWSTR::null(),
                fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0) as u16,
                ..Default::default()
            };
            unsafe {
                let _ = SHFileOperationW(&mut op);
            }
            self.trash_items = query_recycle_bin_items();
            self.dirty = true;
            actions.push(AppAction::ShowIslandToast(
                tr(cfg.language, "Movido a la Papelera", "Moved to Trash").into(),
                [255, 105, 97],
            ));
            return;
        }

        if let Some(slot_idx) = dropped_on_slot {
            // If non-executable file(s) dropped onto an existing app icon, open them WITH that app (just like macOS!)
            let all_are_apps = paths.iter().all(|p| {
                Path::new(p)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|ext| matches!(ext.to_lowercase().as_str(), "exe" | "lnk"))
                    .unwrap_or(false)
            });
            if !all_are_apps {
                if let Some(slot) = self.slots.get_mut(slot_idx) {
                    let app_name = slot.entry.name.clone();
                    let target_exe = slot.entry.target_path.clone();
                    for fp in &paths {
                        launch_path(&target_exe, &format!("\"{}\"", fp));
                    }
                    slot.bounce_phase = Some(0.0);
                    self.animating = true;
                    self.dirty = true;
                    actions.push(AppAction::ShowIslandToast(
                        format!("{} {}", tr(cfg.language, "Abriendo en", "Opening in"), app_name),
                        cfg.accent_rgb(),
                    ));
                    return;
                }
            }
        }

        for path in paths {
            let name = Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "App".to_string());
            let id = path.to_lowercase();
            cfg.hidden_pin_paths.retain(|p| p.to_lowercase() != id);
            if !cfg.custom_pins.iter().any(|p| p.target_path.eq_ignore_ascii_case(&path)) {
                cfg.custom_pins.push(CustomPin {
                    name,
                    target_path: path,
                    args: String::new(),
                });
            }
        }
        cfg.save();
        self.refresh_apps(gfx, cfg);
        actions.push(AppAction::ShowIslandToast(
            tr(cfg.language, "App anclada al Dock", "App pinned to Dock").into(),
            cfg.accent_rgb(),
        ));
    }

    /// Shows a sleek Apple macOS Sequoia Liquid Glass context menu on right-click.
    pub fn handle_right_up(&mut self, gfx: &mut GfxContext, cfg: &mut AppConfig, actions: &mut Vec<AppAction>) {
        let lang = cfg.language;
        let pt = cursor_screen_point();
        let accent = cfg.accent_rgb();

        if let Some(idx) = self.hovered_idx {
            let entry = self.slots[idx].entry.clone();
            let mut items: Vec<GlassMenuItem> = Vec::new();
            let mut win_items: Vec<(u32, isize)> = Vec::new();
            if !entry.hwnds.is_empty() {
                for (wi, &hw) in entry.hwnds.iter().take(8).enumerate() {
                    let title = get_window_title_short(hw);
                    if !title.is_empty() {
                        let id = 500 + wi as u32;
                        items.push(GlassMenuItem::item(id, title));
                        win_items.push((id, hw));
                    }
                }
                if !win_items.is_empty() {
                    items.push(GlassMenuItem::separator());
                }
            }
            items.push(GlassMenuItem::item(101, tr(lang, "Abrir / Enfocar", "Open / Focus")));
            if entry.is_running {
                items.push(GlassMenuItem::item(105, tr(lang, "Nueva ventana", "New window")));
                if let Some(&first_hw) = entry.hwnds.first() {
                    let _ = first_hw;
                    items.push(GlassMenuItem::item(106, tr(lang, "Encajar a la izquierda", "Snap window left")));
                    items.push(GlassMenuItem::item(107, tr(lang, "Encajar a la derecha", "Snap window right")));
                }
            }
            items.push(GlassMenuItem::item(
                102,
                if entry.is_pinned {
                    tr(lang, "Desanclar del Dock", "Unpin from Dock")
                } else {
                    tr(lang, "Anclar al Dock", "Pin to Dock")
                },
            ));
            let is_virtual = entry.target_path.to_lowercase().starts_with("shell:")
                || entry.target_path.to_lowercase().starts_with("ms-");
            if !is_virtual {
                items.push(GlassMenuItem::item(
                    103,
                    tr(lang, "Abrir ubicación del archivo", "Open file location"),
                ));
            }
            if entry.is_running {
                items.push(GlassMenuItem::separator());
                items.push(
                    GlassMenuItem::item(
                        104,
                        if entry.hwnds.len() >= 2 {
                            tr(lang, "Cerrar todas las ventanas", "Close all windows")
                        } else {
                            tr(lang, "Cerrar ventana", "Close window")
                        },
                    )
                    .destructive(),
                );
            }

            let Some(cmd) = show_glass_context_menu(gfx, pt, accent, &items) else {
                return;
            };
            if let Some(&(_, target_hw)) = win_items.iter().find(|&&(id, _)| id == cmd) {
                focus_window_hwnd(target_hw);
            } else {
                match cmd {
                    101 => {
                        if activate_or_launch_app(&entry) {
                            if let Some(slot) = self.slots.get_mut(idx) {
                                slot.bounce_phase = Some(0.0);
                                self.animating = true;
                                self.dirty = true;
                            }
                        }
                    }
                    105 => {
                        launch_path(&entry.target_path, &entry.args);
                        if let Some(slot) = self.slots.get_mut(idx) {
                            slot.bounce_phase = Some(0.0);
                            self.animating = true;
                            self.dirty = true;
                        }
                    }
                    106 => {
                        if let Some(&hw) = entry.hwnds.first() {
                            focus_window_hwnd(hw);
                            actions.push(AppAction::SnapWindow(0));
                        }
                    }
                    107 => {
                        if let Some(&hw) = entry.hwnds.first() {
                            focus_window_hwnd(hw);
                            actions.push(AppAction::SnapWindow(1));
                        }
                    }
                    102 => {
                        if entry.is_pinned {
                            cfg.custom_pins
                                .retain(|p| !p.target_path.eq_ignore_ascii_case(&entry.target_path));
                            if !cfg.hidden_pin_paths.iter().any(|p| p.eq_ignore_ascii_case(&entry.id)) {
                                cfg.hidden_pin_paths.push(entry.id.clone());
                            }
                        } else {
                            cfg.hidden_pin_paths.retain(|p| !p.eq_ignore_ascii_case(&entry.id));
                            cfg.custom_pins.push(CustomPin {
                                name: entry.name.clone(),
                                target_path: entry.target_path.clone(),
                                args: entry.args.clone(),
                            });
                        }
                        cfg.save();
                        self.refresh_apps(gfx, cfg);
                    }
                    103 => open_file_location(&entry.target_path),
                    104 => close_app_windows(&entry),
                    _ => {}
                }
            }
        } else if self.hovered_downloads {
            let items = vec![
                GlassMenuItem::item(310, tr(lang, "Abrir Stack de carpetas", "Open Folder Stack")),
                GlassMenuItem::separator(),
                GlassMenuItem::item(311, tr(lang, "Abrir Descargas", "Open Downloads")),
                GlassMenuItem::item(312, tr(lang, "Abrir Escritorio", "Open Desktop")),
                GlassMenuItem::item(313, tr(lang, "Abrir Documentos", "Open Documents")),
            ];
            let Some(cmd) = show_glass_context_menu(gfx, pt, accent, &items) else {
                return;
            };
            match cmd {
                310 => {
                    let screen_cx = self.win_x + (self.downloads_cx * self.dpi_scale).round() as i32;
                    actions.push(AppAction::ToggleDownloadsStack(screen_cx));
                }
                311 => launch_path(&user_folder_path("Downloads").to_string_lossy(), ""),
                312 => launch_path(&user_folder_path("Desktop").to_string_lossy(), ""),
                313 => launch_path(&user_folder_path("Documents").to_string_lossy(), ""),
                _ => {}
            }
        } else if self.hovered_trash {
            let mut items = vec![GlassMenuItem::item(301, tr(lang, "Abrir Papelera", "Open Trash"))];
            if self.trash_items > 0 {
                items.push(GlassMenuItem::separator());
                items.push(GlassMenuItem::item(302, tr(lang, "Vaciar Papelera", "Empty Trash")).destructive());
            }
            let Some(cmd) = show_glass_context_menu(gfx, pt, accent, &items) else {
                return;
            };
            match cmd {
                301 => actions.push(AppAction::OpenTrash),
                302 => actions.push(AppAction::EmptyTrash),
                _ => {}
            }
        } else {
            let items = vec![
                GlassMenuItem::item(200, tr(lang, "Buscar con Spotlight", "Search with Spotlight")).with_shortcut("Alt+Space"),
                GlassMenuItem::item(208, tr(lang, "Centro de Control", "Control Center")).with_shortcut("Ctrl+Alt+N"),
                GlassMenuItem::item(209, "Mission Control").with_shortcut("Ctrl+Alt+M"),
                GlassMenuItem::item(201, tr(lang, "Ajustes de Aether...", "Aether Settings...")).with_shortcut("Ctrl+Alt+S"),
                GlassMenuItem::separator(),
                GlassMenuItem::checked(202, tr(lang, "Ocultar barra de Windows", "Hide Windows Taskbar"), cfg.hide_taskbar).with_shortcut("Ctrl+Alt+T"),
                GlassMenuItem::checked(203, tr(lang, "Ocultar iconos del escritorio", "Hide Desktop Icons"), cfg.hide_desktop_icons),
                GlassMenuItem::checked(204, tr(lang, "Mostrar Widgets iPhone", "Show iPhone Widgets"), cfg.show_widgets).with_shortcut("Ctrl+Alt+W"),
                GlassMenuItem::checked(205, tr(lang, "Mostrar Isla Dinámica", "Show Dynamic Island"), cfg.show_island),
                GlassMenuItem::checked(213, tr(lang, "Luz Nocturna (Night Shift)", "Night Shift (Warm Display)"), cfg.night_shift_enabled),
                GlassMenuItem::separator(),
                GlassMenuItem::item(206, tr(lang, "Iniciar temporizador (25 min)", "Start 25 min timer")),
                GlassMenuItem::separator(),
                GlassMenuItem::checked(210, "Material: Liquid Glass", cfg.dock_material == DockMaterial::LiquidGlass),
                GlassMenuItem::checked(211, "Material: Obsidian OLED", cfg.dock_material == DockMaterial::Obsidian),
                GlassMenuItem::checked(212, "Material: Frost Light", cfg.dock_material == DockMaterial::FrostLight),
                GlassMenuItem::separator(),
                GlassMenuItem::checked(220, tr(lang, "Tamaño: Compacto (40 px)", "Size: Compact (40 px)"), cfg.dock_icon_size <= 44.0),
                GlassMenuItem::checked(221, tr(lang, "Tamaño: Normal (52 px)", "Size: Normal (52 px)"), cfg.dock_icon_size > 44.0 && cfg.dock_icon_size <= 56.0),
                GlassMenuItem::checked(222, tr(lang, "Tamaño: Grande (62 px)", "Size: Large (62 px)"), cfg.dock_icon_size > 56.0),
                GlassMenuItem::separator(),
                GlassMenuItem::item(207, tr(lang, "Salir y restaurar Windows", "Quit & Restore Windows")).destructive(),
            ];
            let Some(cmd) = show_glass_context_menu(gfx, pt, accent, &items) else {
                return;
            };
            match cmd {
                200 => actions.push(AppAction::OpenSpotlight),
                208 => actions.push(AppAction::ToggleControlCenter),
                209 => actions.push(AppAction::ToggleMissionControl),
                201 => actions.push(AppAction::OpenSettings),
                202 => actions.push(AppAction::ToggleTaskbar),
                203 => actions.push(AppAction::ToggleDesktopIcons),
                204 => actions.push(AppAction::ToggleWidgets),
                205 => actions.push(AppAction::ToggleIsland),
                213 => actions.push(AppAction::ToggleNightShift),
                206 => actions.push(AppAction::StartQuickTimer(25)),
                210 => {
                    cfg.dock_material = DockMaterial::LiquidGlass;
                    cfg.save();
                    actions.push(AppAction::ApplyConfigChanges);
                }
                211 => {
                    cfg.dock_material = DockMaterial::Obsidian;
                    cfg.save();
                    actions.push(AppAction::ApplyConfigChanges);
                }
                212 => {
                    cfg.dock_material = DockMaterial::FrostLight;
                    cfg.save();
                    actions.push(AppAction::ApplyConfigChanges);
                }
                220 => {
                    cfg.dock_icon_size = 40.0;
                    cfg.save();
                    actions.push(AppAction::ApplyConfigChanges);
                }
                221 => {
                    cfg.dock_icon_size = 52.0;
                    cfg.save();
                    actions.push(AppAction::ApplyConfigChanges);
                }
                222 => {
                    cfg.dock_icon_size = 62.0;
                    cfg.save();
                    actions.push(AppAction::ApplyConfigChanges);
                }
                207 => actions.push(AppAction::QuitAndRestore),
                _ => {}
            }
        }
    }
}

fn builtin_glyph_color(style: IconStyle, accent: [u8; 3]) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    match style {
        IconStyle::Tinted => rgba(
            ((accent[0] as f32 * 0.65 + 255.0 * 0.35).min(255.0)) as u8,
            ((accent[1] as f32 * 0.65 + 255.0 * 0.35).min(255.0)) as u8,
            ((accent[2] as f32 * 0.65 + 255.0 * 0.35).min(255.0)) as u8,
            0.96,
        ),
        _ => rgba(248, 251, 255, 0.96),
    }
}

/// Renders a uniform macOS 26 Tahoe / Yadokari squircle tile for built-in Dock icons
/// (`Transparent` clear glass, `Tinted`, `Dark` obsidian, or `Default` full color).
fn draw_builtin_dock_plate(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    style: IconStyle,
    accent: [u8; 3],
    def_top: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    def_bot: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    hovered: bool,
) {
    let w = rect.right - rect.left;
    let rad = w * 0.23;
    draw_soft_shadow(d2d, rect, rad, if hovered { 7.5 } else { 3.5 }, 2.5, if style == IconStyle::Transparent { 0.26 } else { 0.36 });
    let rr = D2D1_ROUNDED_RECT { rect, radiusX: rad, radiusY: rad };
    let (c0, c1) = match style {
        IconStyle::Transparent => (
            rgba(255, 255, 255, if hovered { 0.28 } else { 0.20 }),
            rgba(38, 46, 62, if hovered { 0.44 } else { 0.36 }),
        ),
        IconStyle::Tinted => (
            rgba(accent[0], accent[1], accent[2], if hovered { 0.42 } else { 0.32 }),
            rgba((accent[0] / 3).max(16), (accent[1] / 3).max(18), (accent[2] / 3).max(24), 0.56),
        ),
        IconStyle::Dark => (rgba(32, 35, 44, 0.96), rgba(14, 16, 22, 0.98)),
        IconStyle::Default => (def_top, def_bot),
    };
    if let Some(bg) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: rect.left, y: rect.top },
        D2D_POINT_2F { x: rect.right, y: rect.bottom },
        c0,
        c1,
    ) {
        unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
    }
    let (rt, rm, rb) = match style {
        IconStyle::Transparent | IconStyle::Tinted => (0.72, 0.24, 0.46),
        _ => (0.42, 0.16, 0.24),
    };
    draw_liquid_glass_rim(d2d, rect, rad, rt, rm, rb, 1.05);
}

/// Authentic macOS Sequoia / Tahoe Downloads Folder Icon (supports all 4 Yadokari IconStyles!).
fn draw_macos_downloads_icon(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    style: IconStyle,
    accent: [u8; 3],
    hovered: bool,
) {
    let w = rect.right - rect.left;
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    draw_builtin_dock_plate(d2d, rect, style, accent, rgba(104, 198, 255, 0.98), rgba(38, 132, 238, 0.98), hovered);
    let glyph = builtin_glyph_color(style, accent);

    // Subtle top folder tab strip
    let tab = D2D_RECT_F {
        left: rect.left + w * 0.14,
        top: rect.top + w * 0.18,
        right: rect.left + w * 0.46,
        bottom: rect.top + w * 0.30,
    };
    if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.28)) {
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tab, radiusX: 3.5, radiusY: 3.5 }, &tb); }
    }
    // Downward arrow circle emblem inside folder
    let ar = w * 0.22;
    let acy = cy + w * 0.06;
    if let Some(cb) = solid_brush(d2d, rgba(255, 255, 255, 0.20)) {
        unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: acy }, radiusX: ar, radiusY: ar }, &cb); }
    }
    if let Some(wb) = solid_brush(d2d, glyph) {
        let st = (w * 0.055).max(1.8);
        unsafe {
            d2d.DrawLine(D2D_POINT_2F { x: cx, y: acy - ar * 0.55 }, D2D_POINT_2F { x: cx, y: acy + ar * 0.45 }, &wb, st, &gfx.round_stroke);
            d2d.DrawLine(D2D_POINT_2F { x: cx - ar * 0.42, y: acy + ar * 0.06 }, D2D_POINT_2F { x: cx, y: acy + ar * 0.48 }, &wb, st, &gfx.round_stroke);
            d2d.DrawLine(D2D_POINT_2F { x: cx + ar * 0.42, y: acy + ar * 0.06 }, D2D_POINT_2F { x: cx, y: acy + ar * 0.48 }, &wb, st, &gfx.round_stroke);
        }
    }
}

/// Crisp Spotlight magnifying-glass icon inside the Dock button.
fn draw_spotlight_glyph(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    let w = rect.right - rect.left;
    let r = w * 0.19;
    let stroke = (w * 0.068).max(2.0);
    if let Some(wb) = solid_brush(d2d, color) {
        unsafe {
            d2d.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx - w * 0.06, y: cy - w * 0.06 },
                    radiusX: r,
                    radiusY: r,
                },
                &wb,
                stroke,
                None,
            );
            d2d.DrawLine(
                D2D_POINT_2F { x: cx + r * 0.52, y: cy + r * 0.52 },
                D2D_POINT_2F { x: cx + w * 0.24, y: cy + w * 0.24 },
                &wb,
                stroke * 1.15,
                &gfx.round_stroke,
            );
        }
    }
}

/// Authentic sculpted macOS translucent glass Trash / Recycle Bin icon with live empty/full paper state!
fn draw_macos_trash_icon(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    has_items: bool,
    style: IconStyle,
    accent: [u8; 3],
    hovered: bool,
) {
    let w = rect.right - rect.left;
    let cx = (rect.left + rect.right) * 0.5;
    draw_builtin_dock_plate(d2d, rect, style, accent, rgba(92, 98, 118, 0.90), rgba(42, 46, 62, 0.94), hovered);

    // Tapered translucent mesh bin silhouette
    let top_y = rect.top + w * 0.27;
    let bot_y = rect.bottom - w * 0.16;
    let top_hw = w * 0.25;
    let bot_hw = w * 0.18;

    // Crumpled white papers peeking out when Recycle Bin is non-empty!
    if has_items {
        if let Some(p1) = solid_brush(d2d, rgba(245, 248, 255, 0.94)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - w * 0.08, y: top_y - w * 0.02 }, radiusX: w * 0.095, radiusY: w * 0.075 }, &p1);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + w * 0.07, y: top_y - w * 0.04 }, radiusX: w * 0.10, radiusY: w * 0.085 }, &p1);
            }
        }
        if let Some(p2) = solid_brush(d2d, rgba(215, 224, 244, 0.92)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: top_y + w * 0.02 }, radiusX: w * 0.11, radiusY: w * 0.07 }, &p2);
            }
        }
    }

    // Main metallic-glass trapezoid basket
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx - top_hw, y: top_y },
            D2D_POINT_2F { x: cx + top_hw, y: top_y },
            D2D_POINT_2F { x: cx + bot_hw, y: bot_y },
            D2D_POINT_2F { x: cx - bot_hw, y: bot_y },
        ],
        rgba(225, 232, 248, 0.72),
    );
    // Vertical mesh ribs inside basket
    if let Some(rib) = solid_brush(d2d, rgba(58, 64, 82, 0.56)) {
        for &f in &[-0.55f32, 0.0, 0.55] {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx + top_hw * f, y: top_y + w * 0.06 },
                    D2D_POINT_2F { x: cx + bot_hw * f, y: bot_y - w * 0.04 },
                    &rib,
                    (w * 0.032).max(1.2),
                    &gfx.round_stroke,
                );
            }
        }
    }
    // Crisp top aluminum rim ellipse
    if let Some(rim) = solid_brush(d2d, rgba(255, 255, 255, 0.92)) {
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: cx - top_hw - 1.5, y: top_y },
                D2D_POINT_2F { x: cx + top_hw + 1.5, y: top_y },
                &rim,
                (w * 0.048).max(1.8),
                &gfx.round_stroke,
            );
        }
    }
}

/// Authentic sculpted macOS System Settings precision metallic gear icon!
fn draw_settings_glyph(d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget, rect: D2D_RECT_F) {
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    let w = rect.right - rect.left;
    let outer_r = w * 0.31;
    let tooth_len = w * 0.095;
    let tooth_w = (w * 0.068).max(2.2);

    let Some(metal) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: cx, y: cy - outer_r - tooth_len },
        D2D_POINT_2F { x: cx, y: cy + outer_r + tooth_len },
        rgba(246, 248, 255, 0.98),
        rgba(170, 178, 198, 0.95),
    ) else {
        return;
    };
    let Some(hub_dark) = solid_brush(d2d, rgba(36, 40, 52, 0.98)) else { return };
    let Some(rim_hi) = solid_brush(d2d, rgba(255, 255, 255, 0.55)) else { return };

    unsafe {
        // 12 precision outer teeth
        for i in 0..12 {
            let a = (i as f32 / 12.0) * std::f32::consts::TAU;
            let p0 = D2D_POINT_2F {
                x: cx + (outer_r - 2.0) * a.cos(),
                y: cy + (outer_r - 2.0) * a.sin(),
            };
            let p1 = D2D_POINT_2F {
                x: cx + (outer_r + tooth_len) * a.cos(),
                y: cy + (outer_r + tooth_len) * a.sin(),
            };
            d2d.DrawLine(p0, p1, &metal, tooth_w, None);
        }
        // Main metallic gear body
        d2d.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: outer_r, radiusY: outer_r },
            &metal,
        );
        // Dark machined inner ring + 3 radial spokes
        d2d.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: outer_r * 0.62, radiusY: outer_r * 0.62 },
            &hub_dark,
        );
        for i in 0..3 {
            let a = (i as f32 / 3.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            d2d.DrawLine(
                D2D_POINT_2F { x: cx, y: cy },
                D2D_POINT_2F { x: cx + outer_r * 0.64 * a.cos(), y: cy + outer_r * 0.64 * a.sin() },
                &metal,
                (w * 0.055).max(1.8),
                None,
            );
        }
        // Precision center metallic axle + tiny dark pinhole
        d2d.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: outer_r * 0.28, radiusY: outer_r * 0.28 },
            &metal,
        );
        d2d.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: outer_r * 0.12, radiusY: outer_r * 0.12 },
            &hub_dark,
        );
        d2d.DrawEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: outer_r - 0.5, radiusY: outer_r - 0.5 },
            &rim_hi,
            0.8,
            None,
        );
    }
}

unsafe extern "system" fn dock_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_DROPFILES => {
            crate::dispatch_dock_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Authentic macOS 3-hop parabolic gravity bounce with subtle landing squash-and-stretch (`p` in `0.0..=1.0`).
/// Returns `(lift_y_dip, squash_x, squash_y)`.
pub fn compute_dock_bounce_physics(p: f32) -> (f32, f32, f32) {
    let p = p.clamp(0.0, 1.0);
    // 3 gravity parabolas: [0.00..0.46] high hop, [0.46..0.80] medium hop, [0.80..1.00] micro settle hop
    let (lift, impact_near) = if p < 0.46 {
        let t = p / 0.46;
        let arc = 4.0 * t * (1.0 - t);
        let imp = if t > 0.88 { (t - 0.88) / 0.12 } else { 0.0 };
        (arc * 21.0, imp * 0.055)
    } else if p < 0.80 {
        let t = (p - 0.46) / 0.34;
        let arc = 4.0 * t * (1.0 - t);
        let imp = if t < 0.14 { 1.0 - t / 0.14 } else if t > 0.86 { (t - 0.86) / 0.14 } else { 0.0 };
        (arc * 11.5, imp * 0.036)
    } else {
        let t = (p - 0.80) / 0.20;
        let arc = 4.0 * t * (1.0 - t);
        let imp = if t < 0.20 { 1.0 - t / 0.20 } else { 0.0 };
        (arc * 4.2, imp * 0.018)
    };
    (lift, 1.0 + impact_near, 1.0 - impact_near)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_bounce_physics_arcs_and_settles_cleanly() {
        let (y0, _, _) = compute_dock_bounce_physics(0.0);
        let (y_peak1, sx1, sy1) = compute_dock_bounce_physics(0.23);
        let (y_peak2, _, _) = compute_dock_bounce_physics(0.63);
        let (y_peak3, _, _) = compute_dock_bounce_physics(0.90);
        let (y_end, sx_end, sy_end) = compute_dock_bounce_physics(1.0);

        assert!(y0.abs() < 0.01);
        assert!(y_peak1 > 19.0 && y_peak1 <= 21.1);
        assert!((sx1 - 1.0).abs() < 0.001 && (sy1 - 1.0).abs() < 0.001);
        assert!(y_peak2 > 10.0 && y_peak2 < y_peak1);
        assert!(y_peak3 > 3.5 && y_peak3 < y_peak2);
        assert!(y_end.abs() < 0.01);
        assert!((sx_end - 1.0).abs() < 0.001 && (sy_end - 1.0).abs() < 0.001);
    }

    #[test]
    fn dock_bounce_physics_clamps_out_of_range_progress() {
        let (y_neg, sx_neg, sy_neg) = compute_dock_bounce_physics(-0.5);
        let (y_over, sx_over, sy_over) = compute_dock_bounce_physics(2.5);
        assert!(y_neg.abs() < 0.01 && (sx_neg - 1.0).abs() < 0.01 && (sy_neg - 1.0).abs() < 0.01);
        assert!(y_over.abs() < 0.01 && (sx_over - 1.0).abs() < 0.01 && (sy_over - 1.0).abs() < 0.01);
    }

    #[test]
    fn dock_bounce_landing_introduces_subtle_squash_stretch() {
        let (_, sx, sy) = compute_dock_bounce_physics(0.45);
        assert!(sx > 1.01 && sy < 0.99);
        assert!((sx + sy - 2.0).abs() < 0.001);
    }
}
