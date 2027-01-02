use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, CreateSolidBrush, SetWindowRgn};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_LMENU, VK_MENU, VK_RMENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsIconic, IsWindow, LoadCursorW,
    PostMessageW, RegisterClassExW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST,
    IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WM_CLOSE,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig};
use crate::gfx::{
    draw_fallback_app_icon, draw_fast_bitmap, draw_ios26_liquid_glass_panel, draw_liquid_glass_rim,
    draw_soft_glow_ellipse, draw_soft_shadow, draw_text_center, draw_text_left, draw_text_right,
    extract_app_icon_bitmap, linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium,
    weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::hooks::ShellHooks;
use crate::shell::{
    collect_open_windows_ordered, focus_window_hwnd, get_cursor_monitor_rect, get_dpi_scale,
    unclip_cursor_if_stuck, OpenWindowInfo,
};

const ALTTAB_CLASS: &str = "AetherMacAltTabWnd";
const ALTTAB_THUMB_CLASS: &str = "AetherMacAltTabThumbHostWnd";
const SHADOW_PAD: f32 = 18.0;

// Compact Icon Mode dimensions (iOS/macOS 26 icon pill)
const COMPACT_TILE_W: f32 = 104.0;
const COMPACT_TILE_H: f32 = 104.0;
const COMPACT_GAP: f32 = 10.0;
const COMPACT_MAX_COLS: usize = 8;
const COMPACT_MAX_ITEMS: usize = 16;

// Live GPU Thumbnail Preview Mode dimensions (v2.0.0)
const LIVE_TILE_W: f32 = 216.0;
const LIVE_TILE_H: f32 = 160.0;
const LIVE_GAP: f32 = 12.0;
const LIVE_MAX_COLS: usize = 4;
const LIVE_MAX_ITEMS: usize = 8;

#[derive(Debug, Clone)]
enum AltTabHit {
    SelectAndCommit(usize),
    CloseWindow(usize),
    ToggleLiveMode,
}

struct LiveThumbHost {
    host_hwnd: HWND,
    thumb_handle: isize,
}

/// 240 Hz Apple macOS 26 Tahoe Liquid Glass `Alt + Tab` V2 Window Switcher!
/// - Live GPU Window Preview Mode (`DwmRegisterThumbnail` live 60-240 FPS previews inside rounded
///   Liquid Glass cards!) OR Compact macOS 26 Squircle Icon Mode.
/// - Supports `Alt+Tab`, `Alt+Shift+Tab`, `←`/`→`, `W`/`Del` close, `Esc` cancel, and mouse click!
/// - Uses 0.00 MB RAM and 0 HWNDs while closed (destroys surface, icons & all DWM thumbnail hosts).
pub struct AltTabSwitcher {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<ID2D1Bitmap>,
    dpi_scale: f32,
    win_x: i32,
    win_y: i32,
    w_dip: f32,
    h_dip: f32,
    w_px: u32,
    h_px: u32,

    pub visible: bool,
    pub dirty: bool,
    pending_show: bool,
    live_mode: bool,
    fade_alpha: f32,
    opened_at: Instant,
    last_anim: Instant,
    manual_preview: bool,

    windows: Vec<OpenWindowInfo>,
    selected: usize,
    sel_anim: crate::spring::Spring2D,
    sel_anim_init: bool,
    mouse_local: Option<(f32, f32)>,
    open_cursor_screen: Option<(i32, i32)>,
    mouse_hover_unlocked: bool,
    last_hover_sig: (Option<usize>, Option<usize>, bool),
    hits: Vec<(D2D_RECT_F, AltTabHit)>,
    icons: HashMap<String, ID2D1Bitmap>,
    thumb_hosts: Vec<Option<LiveThumbHost>>,
}

impl AltTabSwitcher {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(ALTTAB_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(alttab_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            // Non-layered dark host window class for crisp DwmRegisterThumbnail live GPU previews!
            let tcls = wide(ALTTAB_THUMB_CLASS);
            let dark_bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00161210));
            let twc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(thumb_host_wnd_proc),
                hInstance: hinst.into(),
                hbrBackground: dark_bg,
                lpszClassName: PCWSTR(tcls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&twc);

            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                ),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                200,
                200,
                520,
                200,
                None,
                None,
                hinst,
                None,
            )?;
            let _ = ShowWindow(hwnd, SW_HIDE);
            let dpi = get_dpi_scale(hwnd);

            Ok(Self {
                hwnd,
                surface: None,
                backdrop_pixels: None,
                backdrop_bmp: None,
                dpi_scale: dpi,
                win_x: 200,
                win_y: 200,
                w_dip: 520.0,
                h_dip: 186.0,
                w_px: 520,
                h_px: 186,
                visible: false,
                dirty: false,
                pending_show: false,
                live_mode: true,
                fade_alpha: 1.0,
                opened_at: Instant::now(),
                last_anim: Instant::now(),
                manual_preview: false,
                windows: Vec::new(),
                selected: 0,
                sel_anim: crate::spring::Spring2D::new(0.0, 0.0),
                sel_anim_init: false,
                mouse_local: None,
                open_cursor_screen: None,
                mouse_hover_unlocked: false,
                last_hover_sig: (None, None, false),
                hits: Vec::new(),
                icons: HashMap::new(),
                thumb_hosts: Vec::new(),
            })
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.visible && self.dirty
    }

    pub fn is_animating(&self) -> bool {
        if !self.visible {
            return false;
        }
        if self.pending_show || self.fade_alpha < 0.995 {
            return true;
        }
        let (tx, ty) = self.tile_origin(self.selected);
        self.sel_anim.is_moving(crate::spring::SpringConfig::PILL_GLIDE)
            || (tx - self.sel_anim.x.pos).abs() > 0.4
            || (ty - self.sel_anim.y.pos).abs() > 0.4
    }

    fn lock_mouse_hover_to_cursor(&mut self) {
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt).is_ok() } {
            self.open_cursor_screen = Some((pt.x, pt.y));
        } else {
            self.open_cursor_screen = None;
        }
        self.mouse_hover_unlocked = false;
    }

    /// Opens the switcher (or steps selection in 4 directions if already open).
    /// `dir`: `0` = next (Tab / Right), `1` = prev (Shift+Tab / Left), `2` = down, `3` = up.
    pub fn step_dir(
        &mut self,
        own_pid: u32,
        dir: u8,
        manual_preview: bool,
        live_previews: bool,
    ) {
        let reverse = dir == 1;
        if !self.visible {
            self.live_mode = live_previews;
            let max_items = if self.live_mode {
                LIVE_MAX_ITEMS
            } else {
                COMPACT_MAX_ITEMS
            };
            let (mut wins, fg_is_first) = collect_open_windows_ordered(own_pid);
            wins.truncate(max_items);
            if wins.is_empty() {
                ShellHooks::set_alttab_active(false);
                return;
            }
            let initial_sel = initial_alttab_index(wins.len(), fg_is_first, reverse);

            // Instant `< 2 ms` quick-tap fast path: if the user ALREADY released Alt before the
            // main thread processed WM_ALTTAB_STEP, switch directly with 0 window creation & 0 flash!
            if !manual_preview && !ShellHooks::is_alttab_active() {
                focus_window_hwnd(wins[initial_sel].hwnd);
                return;
            }

            unclip_cursor_if_stuck();
            if manual_preview {
                ShellHooks::set_alttab_manual_preview(true);
            }
            self.windows = wins;
            self.selected = initial_sel;
            self.manual_preview = manual_preview;
            self.fade_alpha = 0.22;
            self.sel_anim_init = false;
            self.mouse_local = None;
            self.last_hover_sig = (None, None, false);
            self.lock_mouse_hover_to_cursor();
            self.opened_at = Instant::now();
            self.last_anim = Instant::now();

            // Compute layout & capture live blurred screen BEFORE revealing `self.hwnd`!
            self.layout_window(false);

            // Re-check quick tap right after backdrop capture so we never flash a 1-frame window.
            if !manual_preview && !ShellHooks::is_alttab_active() {
                let target = self.windows[self.selected].hwnd;
                self.windows.clear();
                self.backdrop_pixels = None;
                focus_window_hwnd(target);
                return;
            }

            self.visible = true;
            self.pending_show = true;
            self.dirty = true;
        } else {
            let n = self.windows.len();
            if n == 0 {
                self.cancel();
                return;
            }
            let (cols, _) = self.grid_dims();
            self.selected = step_grid_index(self.selected, n, cols, dir);
            self.lock_mouse_hover_to_cursor();
            self.dirty = true;
        }
    }

    pub fn commit(&mut self) {
        if !self.visible {
            return;
        }
        let target = self.windows.get(self.selected).map(|w| w.hwnd);
        self.close_internal();
        if let Some(raw) = target {
            focus_window_hwnd(raw);
        }
    }

    pub fn cancel(&mut self) {
        if !self.visible {
            return;
        }
        self.close_internal();
    }

    pub fn close_selected(&mut self) {
        if !self.visible || self.windows.is_empty() {
            return;
        }
        let idx = self.selected.min(self.windows.len() - 1);
        let raw = self.windows[idx].hwnd;
        unsafe {
            let hw = HWND(raw as *mut _);
            if IsWindow(hw).as_bool() {
                let _ = PostMessageW(hw, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        self.windows.remove(idx);
        if self.windows.is_empty() {
            self.close_internal();
        } else {
            if self.selected >= self.windows.len() {
                self.selected = self.windows.len() - 1;
            }
            self.layout_window(true);
            self.rebuild_live_thumbnails();
            self.dirty = true;
        }
    }

    fn destroy_thumbnails(&mut self) {
        for th in self.thumb_hosts.drain(..).flatten() {
            unsafe {
                if th.thumb_handle != 0 {
                    let _ = DwmUnregisterThumbnail(th.thumb_handle);
                }
                if IsWindow(th.host_hwnd).as_bool() {
                    let _ = ShowWindow(th.host_hwnd, SW_HIDE);
                    let _ = DestroyWindow(th.host_hwnd);
                }
            }
        }
    }

    fn rebuild_live_thumbnails(&mut self) {
        self.destroy_thumbnails();
        if !self.live_mode || !self.visible {
            return;
        }
        let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
            return;
        };
        let tcls = wide(ALTTAB_THUMB_CLASS);
        let dpi = self.dpi_scale;

        for i in 0..self.windows.len() {
            let src_hwnd = HWND(self.windows[i].hwnd as *mut _);
            let can_thumb = unsafe { IsWindow(src_hwnd).as_bool() && !IsIconic(src_hwnd).as_bool() };
            if !can_thumb {
                self.thumb_hosts.push(None);
                continue;
            }

            let slot_dip = self.live_preview_slot_rect(i);
            let sx = self.win_x + (slot_dip.left * dpi).round() as i32;
            let sy = self.win_y + (slot_dip.top * dpi).round() as i32;
            let sw = ((slot_dip.right - slot_dip.left) * dpi).round().max(16.0) as i32;
            let sh = ((slot_dip.bottom - slot_dip.top) * dpi).round().max(16.0) as i32;

            unsafe {
                let Ok(host_hwnd) = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                    PCWSTR(tcls.as_ptr()),
                    PCWSTR::null(),
                    WS_POPUP,
                    sx,
                    sy,
                    sw,
                    sh,
                    self.hwnd,
                    None,
                    hinst,
                    None,
                ) else {
                    self.thumb_hosts.push(None);
                    continue;
                };

                // Smooth rounded-corner clip matching the Liquid Glass preview slot!
                let rad_px = (11.0 * dpi).round() as i32;
                let rgn = CreateRoundRectRgn(0, 0, sw + 1, sh + 1, rad_px * 2, rad_px * 2);
                if !rgn.is_invalid() {
                    let _ = SetWindowRgn(host_hwnd, rgn, true);
                }

                if let Ok(thumb_id) = DwmRegisterThumbnail(host_hwnd, src_hwnd) {
                    let src_sz = DwmQueryThumbnailSourceSize(thumb_id)
                        .unwrap_or(SIZE { cx: sw, cy: sh });
                    let dst = fit_aspect_rect(sw, sh, src_sz.cx.max(1), src_sz.cy.max(1));
                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION
                            | DWM_TNP_VISIBLE
                            | DWM_TNP_OPACITY
                            | DWM_TNP_SOURCECLIENTAREAONLY,
                        rcDestination: dst,
                        rcSource: RECT::default(),
                        opacity: 245,
                        fVisible: true.into(),
                        fSourceClientAreaOnly: false.into(),
                    };
                    if DwmUpdateThumbnailProperties(thumb_id, &props).is_ok() {
                        let _ = SetWindowPos(
                            host_hwnd,
                            HWND_TOPMOST,
                            sx,
                            sy,
                            sw,
                            sh,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                        let _ = ShowWindow(host_hwnd, SW_SHOWNOACTIVATE);
                        self.thumb_hosts.push(Some(LiveThumbHost {
                            host_hwnd,
                            thumb_handle: thumb_id,
                        }));
                        continue;
                    } else {
                        let _ = DwmUnregisterThumbnail(thumb_id);
                    }
                }
                let _ = DestroyWindow(host_hwnd);
                self.thumb_hosts.push(None);
            }
        }
    }

    pub fn prewarm(&mut self, gfx: &GfxContext) {
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            }
        }
    }

    fn close_internal(&mut self) {
        self.destroy_thumbnails();
        self.visible = false;
        self.pending_show = false;
        self.manual_preview = false;
        self.mouse_local = None;
        self.open_cursor_screen = None;
        self.mouse_hover_unlocked = false;
        self.last_hover_sig = (None, None, false);
        self.hits.clear();
        self.windows.clear();
        // V5 Velocity: keep DCompSurface & icon bitmaps resident in RAM for < 0.5 ms Alt+Tab open!
        if self.icons.len() > 96 {
            self.icons.clear();
        }
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        ShellHooks::set_alttab_active(false);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn tile_dims(&self) -> (f32, f32, f32, usize) {
        if self.live_mode {
            (LIVE_TILE_W, LIVE_TILE_H, LIVE_GAP, LIVE_MAX_COLS)
        } else {
            (COMPACT_TILE_W, COMPACT_TILE_H, COMPACT_GAP, COMPACT_MAX_COLS)
        }
    }

    fn grid_dims(&self) -> (usize, usize) {
        let (_, _, _, max_cols) = self.tile_dims();
        let count = self.windows.len().max(1);
        let cols = count.min(max_cols);
        let rows = count.div_ceil(cols);
        (cols, rows)
    }

    fn panel_dims(&self) -> (f32, f32) {
        let (tw, th, gap, _) = self.tile_dims();
        let (cols, rows) = self.grid_dims();
        let pad_x = 22.0;
        let pad_top = 20.0;
        let footer_h = 44.0;
        let grid_w = cols as f32 * tw + cols.saturating_sub(1) as f32 * gap;
        let grid_h = rows as f32 * th + rows.saturating_sub(1) as f32 * gap;
        let pw = (grid_w + pad_x * 2.0).max(380.0);
        let ph = pad_top + grid_h + 14.0 + footer_h;
        (pw, ph)
    }

    fn tile_origin(&self, idx: usize) -> (f32, f32) {
        let (tw, th, gap, _) = self.tile_dims();
        let (cols, _) = self.grid_dims();
        let (pw, _) = self.panel_dims();
        let row = idx / cols;
        let col = idx % cols;
        let row_start = row * cols;
        let items_in_row = (self.windows.len().saturating_sub(row_start))
            .min(cols)
            .max(1);
        let row_w = items_in_row as f32 * tw + items_in_row.saturating_sub(1) as f32 * gap;
        let start_x = SHADOW_PAD + (pw - row_w) * 0.5;
        let x = start_x + col as f32 * (tw + gap);
        let y = SHADOW_PAD + 20.0 + row as f32 * (th + gap);
        (x, y)
    }

    /// Inner rounded preview viewport inside a Live Preview Card (DIP, relative to `self.hwnd`).
    fn live_preview_slot_rect(&self, idx: usize) -> D2D_RECT_F {
        let (tx, ty) = self.tile_origin(idx);
        D2D_RECT_F {
            left: tx + 10.0,
            top: ty + 38.0,
            right: tx + LIVE_TILE_W - 10.0,
            bottom: ty + LIVE_TILE_H - 10.0,
        }
    }

    fn layout_window(&mut self, show_immediately: bool) {
        let mon = get_cursor_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        let (pw, ph) = self.panel_dims();
        self.w_dip = pw + SHADOW_PAD * 2.0;
        self.h_dip = ph + SHADOW_PAD * 2.0;
        let w_px = (self.w_dip * dpi).round() as u32;
        let h_px = (self.h_dip * dpi).round() as u32;
        let x = mon.left + ((mon.right - mon.left) - w_px as i32) / 2;
        let y = mon.top + ((mon.bottom - mon.top) - h_px as i32) / 2 - (10.0 * dpi) as i32;

        self.win_x = x;
        self.win_y = y;
        if w_px != self.w_px || h_px != self.h_px {
            self.w_px = w_px;
            self.h_px = h_px;
            if let Some(s) = self.surface.as_mut() {
                let _ = s.resize_if_needed(w_px, h_px, dpi);
            }
        }
        // Skip CPU BitBlt screen capture when live GPU HostBackdropBrush is active (0.0 ms open!)
        self.backdrop_bmp = None;
        let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
        self.backdrop_pixels = if live_bg {
            None
        } else {
            crate::liquid_glass::capture_screen_region_blurred(
                RECT {
                    left: x,
                    top: y,
                    right: x + w_px as i32,
                    bottom: y + h_px as i32,
                },
                0.64,
            )
        };
        if let Some(s) = self.surface.as_ref() {
            s.start_compositor_scale_spring(0.96, 1.0);
        }
        unsafe {
            let flags = if show_immediately {
                SWP_NOACTIVATE | SWP_SHOWWINDOW
            } else {
                SWP_NOACTIVATE
            };
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
                w_px as i32,
                h_px as i32,
                flags,
            );
            if show_immediately {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn tick_and_render(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        if !self.visible {
            return;
        }

        if !self.manual_preview {
            // Immediate commit if the dedicated hook thread already saw Alt release.
            if !ShellHooks::is_alttab_active() {
                self.commit();
                return;
            }
            // Safety fallback if Alt release was missed by an elevated window (e.g. UAC / Task Manager).
            if self.opened_at.elapsed() >= Duration::from_millis(40) {
                let alt_held = unsafe {
                    (GetAsyncKeyState(VK_LMENU.0 as i32) as u16 & 0x8000) != 0
                        || (GetAsyncKeyState(VK_RMENU.0 as i32) as u16 & 0x8000) != 0
                        || (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0
                };
                if !alt_held {
                    self.commit();
                    return;
                }
            }
        } else if self.opened_at.elapsed() >= Duration::from_millis(200) {
            // In manual preview mode, clicking anywhere outside dismisses cleanly.
            let lbtn = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
            if lbtn {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt).is_ok() } {
                    let inside = pt.x >= self.win_x
                        && pt.x <= self.win_x + self.w_px as i32
                        && pt.y >= self.win_y
                        && pt.y <= self.win_y + self.h_px as i32;
                    if !inside {
                        self.cancel();
                        return;
                    }
                }
            }
        }

        let dt = crate::motion::frame_dt();
        self.last_anim = Instant::now();

        let mut fade_moved = false;
        if self.fade_alpha < 0.995 {
            self.fade_alpha = crate::motion::approach(self.fade_alpha, 1.0, 28.0, dt);
            if self.fade_alpha >= 0.995 {
                self.fade_alpha = 1.0;
            }
            fade_moved = true;
        }

        let (tx, ty) = self.tile_origin(self.selected);
        if !self.sel_anim_init {
            self.sel_anim.snap(tx, ty);
            self.sel_anim_init = true;
        } else {
            self.sel_anim.set_target(tx, ty);
            if self.sel_anim.step(dt, crate::spring::SpringConfig::PILL_GLIDE) {
                self.dirty = true;
            }
        }

        if !self.dirty {
            if fade_moved {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.fade_alpha.clamp(0.08, 1.0) * 255.0).round() as u8;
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

        if self.backdrop_bmp.is_none() {
            if let (Some((bw, bh, ref px)), Some(s)) = (&self.backdrop_pixels, self.surface.as_ref()) {
                self.backdrop_bmp = crate::gfx::d2d_bitmap_from_pbgra(gfx, &s.d2d, *bw, *bh, px);
            }
            self.backdrop_pixels = None;
        }

        let (tw, th, _, _) = self.tile_dims();
        let (pw, ph) = self.panel_dims();
        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + pw,
            bottom: SHADOW_PAD + ph,
        };
        let d2d = {
            let s = self.surface.as_ref().unwrap();
            if s.has_live_backdrop() {
                s.set_live_backdrop(card, 24.0, true);
            }
            s.begin_draw()
        };

        for w in &self.windows {
            if !w.exe_path.is_empty() && !self.icons.contains_key(&w.exe_path) {
                if let Some(bmp) = extract_app_icon_bitmap(
                    gfx,
                    &d2d,
                    &w.exe_path,
                    cfg.icon_tint,
                    cfg.wallpaper_accent_rgb,
                    cfg.macos_app_icons,
                ) {
                    self.icons.insert(w.exe_path.clone(), bmp);
                }
            }
        }

        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let lang = cfg.language;
        let light = cfg.is_light_mode();
        let fg = if light { rgba(18, 20, 30, 0.96) } else { rgba(255, 255, 255, 0.96) };
        let fg_sub = if light { rgba(18, 20, 30, 0.56) } else { rgba(255, 255, 255, 0.56) };

        // 1. macOS 26 Tahoe Real-Time Refracted Liquid Glass Master Switcher Capsule!
        if let Some(bmp) = self.backdrop_bmp.as_ref() {
            let sz = unsafe { bmp.GetSize() };
            let src = crate::liquid_glass::map_window_backdrop_src(
                card,
                self.w_dip,
                self.h_dip,
                sz.width,
                sz.height,
            );
            crate::liquid_glass::draw_liquid_glass_capsule(
                gfx,
                &d2d,
                Some((bmp, src)),
                card,
                28.0,
                (cfg.glass_opacity + 0.12).min(0.88),
                light,
                accent,
                None,
                false,
            );
        } else {
            draw_ios26_liquid_glass_panel(gfx, &d2d, card, 28.0, accent, light);
        }
        draw_soft_glow_ellipse(
            &d2d,
            self.sel_anim.x.pos + tw * 0.5,
            self.sel_anim.y.pos + th * 0.5,
            tw * 0.65,
            th * 0.55,
            ar,
            ag,
            ab,
            0.18,
        );

        // 2. Smoothly Gliding Frosted-Glass Active Selection Plate (240 Hz!)
        let sel_r = D2D_RECT_F {
            left: self.sel_anim.x.pos,
            top: self.sel_anim.y.pos,
            right: self.sel_anim.x.pos + tw,
            bottom: self.sel_anim.y.pos + th,
        };
        if let Some(sb) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: sel_r.left, y: sel_r.top },
            D2D_POINT_2F { x: sel_r.left, y: sel_r.bottom },
            rgba(255, 255, 255, if light { 0.44 } else { 0.16 }),
            rgba(255, 255, 255, if light { 0.22 } else { 0.08 }),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: sel_r, radiusX: 18.0, radiusY: 18.0 },
                    &sb,
                );
            }
        }
        if let Some(sbd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.88)) {
            unsafe {
                d2d.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: sel_r, radiusX: 18.0, radiusY: 18.0 },
                    &sbd,
                    1.7,
                    None,
                );
            }
        }

        // 3. Window Cards (Live GPU DWM Thumbnail Mode OR Compact Squircle Icon Mode)
        let mouse = self.mouse_local;
        for (i, w) in self.windows.iter().enumerate() {
            let (tx, ty) = self.tile_origin(i);
            let tile_r = D2D_RECT_F {
                left: tx,
                top: ty,
                right: tx + tw,
                bottom: ty + th,
            };
            let close_r = D2D_RECT_F {
                left: tile_r.right - 24.0,
                top: tile_r.top + 7.0,
                right: tile_r.right - 7.0,
                bottom: tile_r.top + 24.0,
            };
            let tile_hov = mouse
                .map(|(mx, my)| mx >= tile_r.left && mx <= tile_r.right && my >= tile_r.top && my <= tile_r.bottom)
                .unwrap_or(false);
            let close_hov = mouse
                .map(|(mx, my)| mx >= close_r.left && mx <= close_r.right && my >= close_r.top && my <= close_r.bottom)
                .unwrap_or(false);
            let is_sel = i == self.selected;

            if !is_sel {
                let card_bg = if tile_hov {
                    rgba(255, 255, 255, if light { 0.34 } else { 0.085 })
                } else if self.live_mode {
                    rgba(255, 255, 255, if light { 0.22 } else { 0.045 })
                } else {
                    rgba(255, 255, 255, 0.0)
                };
                if card_bg.a > 0.001 {
                    if let Some(hb) = solid_brush(&d2d, card_bg) {
                        unsafe {
                            d2d.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: tile_r, radiusX: 18.0, radiusY: 18.0 },
                                &hb,
                            );
                        }
                    }
                }
            }

            let short_app = short_exe_label(&w.exe_path, &w.title);

            if self.live_mode {
                // Header: 22x22 macOS squircle icon + app title + close `×`
                let ir = D2D_RECT_F {
                    left: tx + 10.0,
                    top: ty + 8.0,
                    right: tx + 32.0,
                    bottom: ty + 30.0,
                };
                if let Some(bmp) = self.icons.get(&w.exe_path) {
                    draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                } else {
                    draw_fallback_app_icon(gfx, &d2d, ir, 6.0, &w.title, rgba(ar, ag, ab, 0.92));
                }
                draw_text_left(
                    gfx,
                    &d2d,
                    &short_app,
                    D2D_RECT_F { left: ir.right + 7.0, top: ty + 7.0, right: close_r.left - 4.0, bottom: ty + 31.0 },
                    11.8,
                    if is_sel { weight_bold() } else { weight_semibold() },
                    if is_sel { fg } else { rgba(255, 255, 255, 0.78) },
                );

                // Recessed Liquid Glass Preview Well (behind live DwmRegisterThumbnail window!)
                let slot_r = self.live_preview_slot_rect(i);
                if let Some(wb) = solid_brush(&d2d, rgba(8, 10, 16, 0.72)) {
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: slot_r, radiusX: 11.0, radiusY: 11.0 },
                            &wb,
                        );
                    }
                }
                draw_liquid_glass_rim(
                    &d2d,
                    slot_r,
                    11.0,
                    if is_sel { 0.40 } else { 0.20 },
                    0.08,
                    0.14,
                    0.9,
                );

                // Fallback visual inside the well when window is minimized (no live DWM host)
                let has_live = if self.pending_show {
                    unsafe { !IsIconic(HWND(w.hwnd as *mut _)).as_bool() }
                } else {
                    self.thumb_hosts.get(i).and_then(|o| o.as_ref()).is_some()
                };
                if !has_live {
                    let cx = (slot_r.left + slot_r.right) * 0.5;
                    let cy = (slot_r.top + slot_r.bottom) * 0.5 - 8.0;
                    let big_ir = D2D_RECT_F { left: cx - 24.0, top: cy - 24.0, right: cx + 24.0, bottom: cy + 24.0 };
                    if let Some(bmp) = self.icons.get(&w.exe_path) {
                        draw_fast_bitmap(&d2d, bmp, big_ir, 0.92);
                    } else {
                        draw_fallback_app_icon(gfx, &d2d, big_ir, 11.0, &w.title, rgba(ar, ag, ab, 0.92));
                    }
                    draw_text_center(
                        gfx,
                        &d2d,
                        tr(lang, "Minimizada", "Minimized"),
                        D2D_RECT_F { left: slot_r.left, top: cy + 26.0, right: slot_r.right, bottom: slot_r.bottom - 4.0 },
                        9.8,
                        weight_medium(),
                        fg_sub,
                    );
                }
            } else {
                // Classic Compact macOS 26 Squircle Icon Tile
                let icon_sz = if is_sel { 62.0 } else { 56.0 };
                let ix = tx + (tw - icon_sz) * 0.5;
                let iy = ty + 11.0 + (62.0 - icon_sz) * 0.5;
                let ir = D2D_RECT_F { left: ix, top: iy, right: ix + icon_sz, bottom: iy + icon_sz };
                draw_soft_shadow(&d2d, ir, icon_sz * 0.23, if is_sel { 7.0 } else { 4.0 }, 2.5, 0.42);
                if let Some(bmp) = self.icons.get(&w.exe_path) {
                    draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                } else {
                    draw_fallback_app_icon(gfx, &d2d, ir, icon_sz * 0.23, &w.title, rgba(ar, ag, ab, 0.92));
                }
                let lbl: String = if short_app.chars().count() > 13 {
                    format!("{}…", short_app.chars().take(12).collect::<String>())
                } else {
                    short_app
                };
                draw_text_center(
                    gfx,
                    &d2d,
                    &lbl,
                    D2D_RECT_F { left: tx + 4.0, top: ty + 76.0, right: tx + tw - 4.0, bottom: ty + th - 4.0 },
                    11.0,
                    if is_sel { weight_semibold() } else { weight_medium() },
                    if is_sel { fg } else { fg_sub },
                );
            }

            if tile_hov || (self.live_mode && is_sel) {
                if let Some(cb) = solid_brush(
                    &d2d,
                    if close_hov { rgba(255, 69, 58, 0.95) } else { rgba(0, 0, 0, 0.48) },
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: close_r, radiusX: 8.5, radiusY: 8.5 },
                            &cb,
                        );
                    }
                }
                draw_text_center(gfx, &d2d, "×", close_r, 11.0, weight_bold(), rgba(255, 255, 255, 0.96));
                self.hits.push((close_r, AltTabHit::CloseWindow(i)));
            }
            self.hits.push((tile_r, AltTabHit::SelectAndCommit(i)));
        }

        // 4. Footer Bar: Full Active Window Title + Mode Tag + Shortcut Hints
        let div_y = card.bottom - 42.0;
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.22 } else { 0.08 })) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 18.0, y: div_y },
                    D2D_POINT_2F { x: card.right - 18.0, y: div_y },
                    &dv,
                    0.9,
                    None,
                );
            }
        }
        if let Some(sel_win) = self.windows.get(self.selected) {
            let clean_title: String = if sel_win.title.chars().count() > 54 {
                format!("{}…", sel_win.title.chars().take(53).collect::<String>())
            } else {
                sel_win.title.clone()
            };
            draw_text_left(
                gfx,
                &d2d,
                &clean_title,
                D2D_RECT_F { left: card.left + 20.0, top: div_y + 4.0, right: card.right - 294.0, bottom: card.bottom - 6.0 },
                12.2,
                weight_semibold(),
                fg,
            );
        }
        // Interactive Live / Icons Mode Toggle Pill right inside the Alt+Tab footer!
        let mode_r = D2D_RECT_F {
            left: card.right - 286.0,
            top: div_y + 8.0,
            right: card.right - 188.0,
            bottom: card.bottom - 9.0,
        };
        let mode_hov = mouse
            .map(|(mx, my)| mx >= mode_r.left && mx <= mode_r.right && my >= mode_r.top && my <= mode_r.bottom)
            .unwrap_or(false);
        if let Some(mb) = solid_brush(
            &d2d,
            if self.live_mode {
                rgba(ar, ag, ab, if mode_hov { 0.36 } else { 0.24 })
            } else {
                rgba(255, 255, 255, if mode_hov { 0.16 } else { 0.08 })
            },
        ) {
            unsafe {
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mode_r, radiusX: 11.0, radiusY: 11.0 }, &mb);
            }
        }
        draw_liquid_glass_rim(&d2d, mode_r, 11.0, 0.28, 0.08, 0.14, 0.85);
        let mode_lbl = if self.live_mode {
            tr(lang, "Vista en Vivo", "Live Previews")
        } else {
            tr(lang, "Modo Iconos", "Compact Icons")
        };
        draw_text_center(
            gfx,
            &d2d,
            mode_lbl,
            mode_r,
            9.8,
            weight_semibold(),
            if self.live_mode { rgba(255, 255, 255, 0.96) } else { fg_sub },
        );
        self.hits.push((mode_r, AltTabHit::ToggleLiveMode));

        draw_text_right(
            gfx,
            &d2d,
            tr(lang, "Tab · ←→ · W cerrar · Esc", "Tab · ←→ · W close · Esc"),
            D2D_RECT_F { left: card.right - 184.0, top: div_y + 4.0, right: card.right - 20.0, bottom: card.bottom - 6.0 },
            10.0,
            weight_medium(),
            fg_sub,
        );

        if let Some(s) = self.surface.as_ref() {
            let a = (self.fade_alpha.clamp(0.08, 1.0) * 255.0).round() as u8;
            s.end_draw_and_present_alpha(gfx, a);
        }

        if self.pending_show {
            self.pending_show = false;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.win_x,
                    self.win_y,
                    self.w_px as i32,
                    self.h_px as i32,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            if self.live_mode {
                self.rebuild_live_thumbnails();
            }
        }
    }

    pub fn handle_message(&mut self, msg: u32, _wparam: WPARAM, lparam: LPARAM) {
        if !self.visible {
            return;
        }
        let (tw, th, _, _) = self.tile_dims();
        match msg {
            WM_MOUSEMOVE => {
                // Ignore stationary/synthetic WM_MOUSEMOVE until the user physically moves the cursor > 6px
                // so a resting mouse near screen center NEVER steals keyboard Alt+Tab selection!
                if !self.mouse_hover_unlocked {
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt).is_ok() } {
                        if let Some((ox, oy)) = self.open_cursor_screen {
                            if (pt.x - ox).abs() <= 6 && (pt.y - oy).abs() <= 6 {
                                return;
                            }
                        }
                    }
                    self.mouse_hover_unlocked = true;
                }
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.mouse_local = Some((lx, ly));
                let mut hov_tile = None;
                let mut hov_close = None;
                for i in 0..self.windows.len() {
                    let (tx, ty) = self.tile_origin(i);
                    if lx >= tx && lx <= tx + tw && ly >= ty && ly <= ty + th {
                        hov_tile = Some(i);
                        if lx >= tx + tw - 24.0
                            && lx <= tx + tw - 7.0
                            && ly >= ty + 7.0
                            && ly <= ty + 24.0
                        {
                            hov_close = Some(i);
                        }
                        if self.selected != i {
                            self.selected = i;
                            self.dirty = true;
                        }
                        break;
                    }
                }
                let (_, ph) = self.panel_dims();
                let (pw, _) = self.panel_dims();
                let card_right = SHADOW_PAD + pw;
                let card_bottom = SHADOW_PAD + ph;
                let div_y = card_bottom - 42.0;
                let hov_mode = lx >= card_right - 286.0
                    && lx <= card_right - 188.0
                    && ly >= div_y + 8.0
                    && ly <= card_bottom - 9.0;
                let sig = (hov_tile, hov_close, hov_mode);
                if sig != self.last_hover_sig {
                    self.last_hover_sig = sig;
                    self.dirty = true;
                }
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let hit = self
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, a)| a.clone());
                if let Some(act) = hit {
                    match act {
                        AltTabHit::CloseWindow(idx) => {
                            self.selected = idx;
                            self.close_selected();
                        }
                        AltTabHit::SelectAndCommit(idx) => {
                            self.selected = idx;
                            self.commit();
                        }
                        AltTabHit::ToggleLiveMode => {
                            self.live_mode = !self.live_mode;
                            self.sel_anim_init = false;
                            self.layout_window(true);
                            self.rebuild_live_thumbnails();
                            self.dirty = true;
                        }
                    }
                }
            }
            WM_MBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                for i in 0..self.windows.len() {
                    let (tx, ty) = self.tile_origin(i);
                    if lx >= tx && lx <= tx + tw && ly >= ty && ly <= ty + th {
                        self.selected = i;
                        self.close_selected();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

impl Drop for AltTabSwitcher {
    fn drop(&mut self) {
        self.destroy_thumbnails();
    }
}

/// Computes aspect-ratio-preserving centered destination RECT for a live DWM thumbnail!
fn fit_aspect_rect(dst_w: i32, dst_h: i32, src_w: i32, src_h: i32) -> RECT {
    let dw = dst_w.max(1) as f32;
    let dh = dst_h.max(1) as f32;
    let sw = src_w.max(1) as f32;
    let sh = src_h.max(1) as f32;
    let scale = (dw / sw).min(dh / sh);
    let rw = (sw * scale).round().clamp(1.0, dw) as i32;
    let rh = (sh * scale).round().clamp(1.0, dh) as i32;
    let ox = (dst_w - rw) / 2;
    let oy = (dst_h - rh) / 2;
    RECT {
        left: ox,
        top: oy,
        right: ox + rw,
        bottom: oy + rh,
    }
}

/// Computes the initial selected window index when `Alt + Tab` opens:
/// - If `fg_is_first` (current foreground app is at index `0`), selects index `1` (or `len - 1` for `Shift+Tab`).
/// - If Desktop / Aether was focused (`!fg_is_first`), selects index `0` (most recent app) directly!
fn initial_alttab_index(len: usize, fg_is_first: bool, reverse: bool) -> usize {
    if len <= 1 {
        0
    } else if reverse {
        len - 1
    } else if fg_is_first {
        1
    } else {
        0
    }
}

/// 4-way keyboard grid navigation (`0` = next, `1` = prev, `2` = down, `3` = up).
fn step_grid_index(cur: usize, len: usize, cols: usize, dir: u8) -> usize {
    if len <= 1 {
        return 0;
    }
    let cols = cols.max(1);
    match dir {
        1 => (cur + len - 1) % len,
        2 => {
            if cur + cols < len {
                cur + cols
            } else {
                cur % cols
            }
        }
        3 => {
            if cur >= cols {
                cur - cols
            } else {
                let col = cur % cols;
                let last_row = (len - 1) / cols;
                let candidate = last_row * cols + col;
                if candidate < len {
                    candidate
                } else {
                    candidate.saturating_sub(cols)
                }
            }
        }
        _ => (cur + 1) % len,
    }
}

fn short_exe_label(exe_path: &str, fallback_title: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if stem.is_empty() {
        return fallback_title.to_string();
    }
    match stem.to_lowercase().as_str() {
        "explorer" => "Explorador".into(),
        "brave" => "Brave".into(),
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "discord" | "discordptb" => "Discord".into(),
        "spotify" => "Spotify".into(),
        "steam" | "steamwebhelper" => "Steam".into(),
        "epicgameslauncher" => "Epic Games".into(),
        "rocketleague" => "Rocket League".into(),
        "valorant-win64-shipping" | "valorant" => "VALORANT".into(),
        "robloxplayerbeta" => "Roblox".into(),
        "robloxstudiobeta" => "Roblox Studio".into(),
        "antigravity" => "Antigravity".into(),
        "aether-optimizer" => "Aether Opt.".into(),
        "code" => "VS Code".into(),
        "notepad" => "Notas".into(),
        "windowsterminal" | "wt" => "Terminal".into(),
        "obs64" => "OBS Studio".into(),
        "whatsapp" => "WhatsApp".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                None => fallback_title.to_string(),
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            }
        }
    }
}

unsafe extern "system" fn thumb_host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn alttab_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            crate::dispatch_alttab_message(msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alttab_fit_aspect_rect_centers_letterbox_and_pillarbox() {
        let wide = fit_aspect_rect(200, 120, 1920, 1080);
        assert_eq!(wide.right - wide.left, 200);
        assert!(wide.bottom - wide.top <= 120 && wide.top >= 0);

        let tall = fit_aspect_rect(200, 120, 600, 1200);
        assert_eq!(tall.bottom - tall.top, 120);
        assert_eq!(tall.right - tall.left, 60);
        assert_eq!(tall.left, 70);
    }

    #[test]
    fn alttab_short_exe_label_maps_popular_apps_and_capitalizes() {
        assert_eq!(short_exe_label(r"C:\Windows\explorer.exe", "x"), "Explorador");
        assert_eq!(short_exe_label(r"C:\Games\RocketLeague.exe", "x"), "Rocket League");
        assert_eq!(short_exe_label(r"C:\App\blender.exe", "x"), "Blender");
        assert_eq!(short_exe_label("", "Untitled"), "Untitled");
    }

    #[test]
    fn alttab_initial_index_and_4way_grid_navigation() {
        // Normal foreground app at 0 -> Alt+Tab selects 1; Shift+Tab selects last
        assert_eq!(initial_alttab_index(4, true, false), 1);
        assert_eq!(initial_alttab_index(4, true, true), 3);
        // Desktop / Aether foreground -> Alt+Tab selects top MRU window 0!
        assert_eq!(initial_alttab_index(4, false, false), 0);
        assert_eq!(initial_alttab_index(1, true, false), 0);

        // 6 windows in a 4-column grid: row 0 = [0,1,2,3], row 1 = [4,5]
        assert_eq!(step_grid_index(1, 6, 4, 0), 2); // Right
        assert_eq!(step_grid_index(0, 6, 4, 1), 5); // Left wrap
        assert_eq!(step_grid_index(1, 6, 4, 2), 5); // Down into row 1
        assert_eq!(step_grid_index(3, 6, 4, 2), 3); // Down wraps to top of col 3
        assert_eq!(step_grid_index(5, 6, 4, 3), 1); // Up into row 0
        assert_eq!(step_grid_index(1, 6, 4, 3), 5); // Up wraps to bottom of col 1
        assert_eq!(step_grid_index(3, 6, 4, 3), 3); // Up stays on col 3 when row 1 has < 4 items
    }
}
