use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{
    EnumProcesses, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, GetCursorPos, IsIconic, IsWindow,
    LoadCursorW, PostMessageW, RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLOSE,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, DockMaterial};
use crate::context_menu::{cursor_screen_point, show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    draw_fallback_app_icon, draw_fast_bitmap, draw_ios26_liquid_glass_panel, draw_liquid_glass_rim,
    draw_soft_glow_ellipse, draw_soft_shadow, draw_text_center, draw_text_left, draw_text_right,
    extract_app_icon_bitmap, linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_control_center, draw_sf_restart, draw_sf_sparkle, draw_sf_speaker, draw_sf_wifi,
};
use crate::media_audio::{format_net_speed, AudioCommand, LiveSystemState, MediaAudioService};
use crate::shared::AppAction;
use crate::shell::{
    collect_open_windows, get_dpi_scale, get_primary_monitor_rect, launch_path,
};

const CAPSULE_CLASS: &str = "AetherTrayCapsuleWnd";
const POPOVER_CLASS: &str = "AetherTrayPopoverWnd";

const CAPSULE_H: f32 = 46.0;
const CAPSULE_PAD: f32 = 10.0;
const POPOVER_W: f32 = 342.0;
const POPOVER_H: f32 = 376.0;
const POPOVER_PAD: f32 = 14.0;
const POPOVER_ROW_H: f32 = 40.0;
const POPOVER_VISIBLE_ROWS: usize = 6;

#[derive(Debug, Clone)]
struct BgAppEntry {
    key: String,
    name: String,
    exe_path: String,
    pids: Vec<u32>,
    hwnds: Vec<isize>,
    ram_mb: f32,
    is_tray_bg: bool,
}

#[derive(Debug, Clone)]
enum CapsuleHit {
    TogglePopover,
    ControlCenter,
    Siri,
    Network,
    Volume,
    Clock,
}

#[derive(Debug, Clone)]
enum PopoverHit {
    Refresh,
    ClearQuery,
    FocusOrLaunch(usize),
    CloseApp(usize),
    TaskManager,
    OpenControlCenter,
    ToggleWinTaskbar,
}

/// Floating Apple Liquid Glass bottom-right Status Tray & Clock Capsule + `^` Background Processes Popover.
/// Gives instant Windows-style clock/date, quick status icons (Wi-Fi, Volume, Battery, Siri) and a
/// native background-processes drawer (`^`) even while the legacy Windows Taskbar is 100% hidden!
pub struct TrayCapsuleWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    dpi_scale: f32,
    win_x: i32,
    win_y: i32,
    w_dip: f32,
    h_dip: f32,
    w_px: u32,
    h_px: u32,

    pub visible: bool,
    hidden_for_fs: bool,
    dirty: bool,
    mouse_local: Option<(f32, f32)>,
    hits: Vec<(D2D_RECT_F, CapsuleHit)>,
    last_minute: u16,
    last_vol_key: (u8, bool, u8, bool),
    last_net_active: bool,
    last_hide_taskbar: bool,

    // `^` Background Processes Popover (0.00 MB RAM when closed!)
    pub pop_hwnd: HWND,
    pop_surface: Option<DCompSurface>,
    pub pop_visible: bool,
    pop_dirty: bool,
    pop_fade: f32,
    pop_last_anim: Instant,
    pop_mouse: Option<(f32, f32)>,
    pop_scroll: usize,
    pop_query: String,
    pop_apps: Vec<BgAppEntry>,
    pop_hits: Vec<(D2D_RECT_F, PopoverHit)>,
    pop_icons: HashMap<String, ID2D1Bitmap>,
    last_pop_refresh: Instant,
}

impl TrayCapsuleWindow {
    pub fn new(cfg: &AppConfig) -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cap_cls = wide(CAPSULE_CLASS);
            let wc1 = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(tray_capsule_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cap_cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc1);

            let pop_cls = wide(POPOVER_CLASS);
            let wc2 = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(tray_popover_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(pop_cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc2);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                ),
                PCWSTR(cap_cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.right - 290,
                mon.bottom - 72,
                280,
                66,
                None,
                None,
                hinst,
                None,
            )?;

            let pop_hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
                PCWSTR(pop_cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.right - 380,
                mon.bottom - 460,
                370,
                404,
                None,
                None,
                hinst,
                None,
            )?;
            let _ = ShowWindow(pop_hwnd, SW_HIDE);

            let dpi = get_dpi_scale(hwnd);
            let show_cap = cfg.show_tray_capsule && !cfg.show_menu_bar;
            let mut this = Self {
                hwnd,
                surface: None,
                dpi_scale: dpi,
                win_x: 0,
                win_y: 0,
                w_dip: 256.0,
                h_dip: CAPSULE_H + CAPSULE_PAD * 2.0,
                w_px: 0,
                h_px: 0,
                visible: show_cap,
                hidden_for_fs: false,
                dirty: true,
                mouse_local: None,
                hits: Vec::new(),
                last_minute: 99,
                last_vol_key: (255, false, 255, false),
                last_net_active: false,
                last_hide_taskbar: cfg.hide_taskbar,
                pop_hwnd,
                pop_surface: None,
                pop_visible: false,
                pop_dirty: false,
                pop_fade: 1.0,
                pop_last_anim: Instant::now(),
                pop_mouse: None,
                pop_scroll: 0,
                pop_query: String::new(),
                pop_apps: Vec::new(),
                pop_hits: Vec::new(),
                pop_icons: HashMap::new(),
                last_pop_refresh: Instant::now() - Duration::from_secs(10),
            };
            this.reposition(cfg, false);
            if show_cap {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            } else {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            Ok(this)
        }
    }

    pub fn is_animating(&self) -> bool {
        self.pop_visible && self.pop_fade < 0.995
    }

    pub fn is_dirty(&self) -> bool {
        (self.visible && !self.hidden_for_fs && self.dirty) || (self.pop_visible && self.pop_dirty)
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        if self.pop_visible {
            self.pop_dirty = true;
        }
    }

    pub fn sync_config(&mut self, cfg: &AppConfig) {
        // When the macOS top Menu Bar is enabled, keep only the top bar and hide the redundant bottom-right tray pill!
        let want = cfg.show_tray_capsule && !cfg.show_menu_bar;
        if want != self.visible {
            self.visible = want;
            if !want {
                self.close_popover();
                self.surface = None;
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            } else if !self.hidden_for_fs {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
            }
        }
        self.reposition(cfg, self.last_vol_key.2 != 255 && self.last_vol_key.2 <= 100);
        self.dirty = true;
        if self.pop_visible {
            self.pop_dirty = true;
        }
    }

    pub fn reposition(&mut self, cfg: &AppConfig, has_battery: bool) {
        let mon = get_primary_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        let pill_w = if has_battery { 316.0 } else { 274.0 };
        self.w_dip = pill_w + CAPSULE_PAD * 2.0;
        self.h_dip = CAPSULE_H + CAPSULE_PAD * 2.0;
        let w_px = (self.w_dip * dpi).round() as u32;
        let h_px = (self.h_dip * dpi).round() as u32;
        let bottom_gap = if cfg.hide_taskbar { 4.0 } else { 52.0 };
        let x = mon.right - w_px as i32 - (6.0 * dpi).round() as i32;
        let y = mon.bottom - h_px as i32 - (bottom_gap * dpi).round() as i32;

        if x != self.win_x || y != self.win_y || w_px != self.w_px || h_px != self.h_px {
            self.win_x = x;
            self.win_y = y;
            self.w_px = w_px;
            self.h_px = h_px;
            self.last_hide_taskbar = cfg.hide_taskbar;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    w_px as i32,
                    h_px as i32,
                    SWP_NOACTIVATE
                        | if self.visible && !self.hidden_for_fs {
                            SWP_SHOWWINDOW
                        } else {
                            Default::default()
                        },
                );
            }
            if let Some(s) = self.surface.as_mut() {
                let _ = s.resize_if_needed(w_px, h_px, dpi);
            }
            self.dirty = true;
        }
    }

    pub fn toggle_popover(&mut self, own_pid: u32) {
        if self.pop_visible {
            self.close_popover();
        } else {
            self.open_popover(own_pid);
        }
    }

    pub fn open_popover(&mut self, own_pid: u32) {
        self.pop_apps = collect_background_apps(own_pid);
        self.pop_scroll = 0;
        self.last_pop_refresh = Instant::now();

        let mon = get_primary_monitor_rect();
        let dpi = self.dpi_scale;
        let pw_px = ((POPOVER_W + POPOVER_PAD * 2.0) * dpi).round() as i32;
        let ph_px = ((POPOVER_H + POPOVER_PAD * 2.0) * dpi).round() as i32;
        let px = (mon.right - pw_px - (6.0 * dpi).round() as i32).max(mon.left + 8);
        // When opened from the top Menu Bar (`«`) while bottom capsule is hidden, anchor cleanly BELOW top Menu Bar!
        let py = if self.visible {
            (self.win_y - ph_px + (2.0 * dpi).round() as i32).max(mon.top + 32)
        } else {
            (mon.top + (34.0 * dpi).round() as i32).min(mon.bottom - ph_px - 8)
        };

        self.pop_visible = true;
        self.pop_fade = 0.08;
        self.pop_last_anim = Instant::now();
        self.pop_dirty = true;
        self.dirty = true;

        unsafe {
            let _ = SetWindowPos(
                self.pop_hwnd,
                HWND_TOPMOST,
                px,
                py,
                pw_px,
                ph_px,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.pop_hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.pop_hwnd);
        }
    }

    pub fn close_popover(&mut self) {
        if !self.pop_visible {
            return;
        }
        self.pop_visible = false;
        self.pop_mouse = None;
        self.pop_query.clear();
        self.pop_scroll = 0;
        self.pop_hits.clear();
        self.pop_icons.clear(); // Free ALL icon bitmaps -> 0.00 MB RAM while closed!
        self.pop_surface = None;
        self.dirty = true;
        unsafe {
            let _ = ShowWindow(self.pop_hwnd, SW_HIDE);
        }
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        is_true_fullscreen: bool,
        own_pid: u32,
    ) {
        if !self.visible && !self.pop_visible {
            return;
        }

        // Completely SW_HIDE in fullscreen games (Rocket League, VALORANT, etc.)
        if is_true_fullscreen != self.hidden_for_fs {
            self.hidden_for_fs = is_true_fullscreen;
            if self.hidden_for_fs {
                self.close_popover();
                if self.visible {
                    unsafe {
                        let _ = ShowWindow(self.hwnd, SW_HIDE);
                    }
                }
            } else if self.visible {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
                self.dirty = true;
            }
        }
        if self.hidden_for_fs {
            return;
        }

        if self.visible {
            if self.mouse_local.is_some() {
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                if pt.x < self.win_x
                    || pt.x > self.win_x + self.w_px as i32
                    || pt.y < self.win_y
                    || pt.y > self.win_y + self.h_px as i32
                {
                    self.mouse_local = None;
                    self.dirty = true;
                }
            }

            if cfg.hide_taskbar != self.last_hide_taskbar
                || (live.telemetry.has_battery != (self.w_dip > 305.0))
            {
                self.reposition(cfg, live.telemetry.has_battery);
            }

            let lt = unsafe { GetLocalTime() };
            let vol_pct = (live.master_volume * 100.0).round().clamp(0.0, 100.0) as u8;
            let bat_val = if live.telemetry.has_battery {
                live.telemetry.battery_pct
            } else {
                255
            };
            let vol_key = (vol_pct, live.master_muted, bat_val, live.telemetry.is_charging);
            let net_active = live.telemetry.net_down_kbps > 6.0 || live.telemetry.net_up_kbps > 6.0;
            if lt.wMinute != self.last_minute
                || vol_key != self.last_vol_key
                || net_active != self.last_net_active
            {
                self.last_minute = lt.wMinute;
                self.last_vol_key = vol_key;
                self.last_net_active = net_active;
                self.dirty = true;
            }

            if self.dirty {
                self.dirty = false;
                self.render_capsule(gfx, cfg, live, lt);
            }
        }

        if self.pop_visible {
            if self.last_pop_refresh.elapsed() >= Duration::from_secs(3) {
                self.last_pop_refresh = Instant::now();
                self.pop_apps = collect_background_apps(own_pid);
                self.pop_dirty = true;
            }
            let dt = crate::motion::frame_dt();
            self.pop_last_anim = Instant::now();
            let mut fade_moved = false;
            if self.pop_fade < 0.995 {
                self.pop_fade = crate::motion::approach(self.pop_fade, 1.0, 24.0, dt);
                if self.pop_fade >= 0.995 {
                    self.pop_fade = 1.0;
                }
                fade_moved = true;
            }
            if self.pop_dirty {
                self.pop_dirty = false;
                self.render_popover(gfx, cfg, live);
            } else if fade_moved {
                if let Some(s) = self.pop_surface.as_ref() {
                    let a = (self.pop_fade.clamp(0.06, 1.0) * 255.0).round() as u8;
                    s.present_cached_alpha(a);
                }
            }
        }
    }

    fn is_cap_hov(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    fn is_pop_hov(&self, r: D2D_RECT_F) -> bool {
        self.pop_mouse
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    fn render_capsule(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        lt: windows::Win32::Foundation::SYSTEMTIME,
    ) {
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }
        self.hits.clear();

        let d2d = {
            let s = self.surface.as_ref().unwrap();
            s.begin_draw()
        };

        let pill = D2D_RECT_F {
            left: CAPSULE_PAD,
            top: CAPSULE_PAD,
            right: self.w_dip - CAPSULE_PAD,
            bottom: CAPSULE_PAD + CAPSULE_H,
        };
        let rad = CAPSULE_H * 0.5;
        let [ar, ag, ab] = cfg.accent_rgb();
        let light = cfg.dock_material == DockMaterial::FrostLight;

        // 1. Apple Liquid Glass Pill Body matching Fluid Dock!
        draw_soft_shadow(&d2d, pill, rad, 8.0, 3.0, 0.50);
        let (c_top, c_bot) = match cfg.dock_material {
            DockMaterial::LiquidGlass => (rgba(24, 28, 42, 0.88), rgba(12, 14, 22, 0.94)),
            DockMaterial::Obsidian => (rgba(14, 15, 20, 0.94), rgba(6, 7, 10, 0.98)),
            DockMaterial::FrostLight => (rgba(246, 248, 255, 0.88), rgba(226, 232, 245, 0.92)),
        };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: pill.left, y: pill.top },
            D2D_POINT_2F { x: pill.left, y: pill.bottom },
            c_top,
            c_bot,
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: pill, radiusX: rad, radiusY: rad },
                    &bg,
                );
            }
        }
        draw_liquid_glass_rim(
            &d2d,
            pill,
            rad,
            if light { 0.65 } else { 0.34 },
            if light { 0.25 } else { 0.11 },
            if light { 0.32 } else { 0.20 },
            1.0,
        );

        let fg = if light {
            rgba(22, 24, 34, 0.94)
        } else {
            rgba(255, 255, 255, 0.94)
        };
        let fg_muted = if light {
            rgba(22, 24, 34, 0.58)
        } else {
            rgba(255, 255, 255, 0.58)
        };

        let cy = (pill.top + pill.bottom) * 0.5;
        let mut x = pill.left + 8.0;

        // 2. `^` Chevron Button (Background Processes & System Tray Popover!)
        let chev_r = D2D_RECT_F { left: x, top: cy - 15.0, right: x + 30.0, bottom: cy + 15.0 };
        let chev_hov = self.is_cap_hov(chev_r);
        if self.pop_visible || chev_hov {
            let bg_c = if self.pop_visible {
                rgba(ar, ag, ab, 0.34)
            } else if light {
                rgba(0, 0, 0, 0.08)
            } else {
                rgba(255, 255, 255, 0.12)
            };
            if let Some(b) = solid_brush(&d2d, bg_c) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: chev_r, radiusX: 11.0, radiusY: 11.0 },
                        &b,
                    );
                }
            }
        }
        // Crisp vector chevron (^ when closed, v when open!)
        let ccx = (chev_r.left + chev_r.right) * 0.5;
        let ccol = if self.pop_visible { rgba(ar, ag, ab, 1.0) } else { fg };
        if let Some(cb) = solid_brush(&d2d, ccol) {
            let dir = if self.pop_visible { 1.0 } else { -1.0 };
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: ccx - 5.0, y: cy - 2.2 * dir },
                    D2D_POINT_2F { x: ccx, y: cy + 2.6 * dir },
                    &cb,
                    1.8,
                    &gfx.round_stroke,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: ccx, y: cy + 2.6 * dir },
                    D2D_POINT_2F { x: ccx + 5.0, y: cy - 2.2 * dir },
                    &cb,
                    1.8,
                    &gfx.round_stroke,
                );
            }
        }
        self.hits.push((chev_r, CapsuleHit::TogglePopover));
        x += 32.0;

        // 2b. Apple iOS 26 / macOS 26 Control Center Dual-Toggle Switch Icon
        let cc_r = D2D_RECT_F { left: x, top: cy - 14.0, right: x + 28.0, bottom: cy + 14.0 };
        let cc_hov = self.is_cap_hov(cc_r);
        if cc_hov {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.28 } else { 0.12 })) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: cc_r, radiusX: 9.0, radiusY: 9.0 },
                        &hb,
                    );
                }
            }
        }
        let cccx = (cc_r.left + cc_r.right) * 0.5;
        draw_sf_control_center(&d2d, cccx, cy, 17.5, if cc_hov { rgba(ar, ag, ab, 1.0) } else { fg });
        self.hits.push((cc_r, CapsuleHit::ControlCenter));
        x += 30.0;

        // 3. Apple Intelligence Siri Quick Mini Orb Button (Vector Sparkle!)
        let siri_r = D2D_RECT_F { left: x, top: cy - 14.0, right: x + 28.0, bottom: cy + 14.0 };
        let siri_hov = self.is_cap_hov(siri_r);
        let scx = (siri_r.left + siri_r.right) * 0.5;
        if siri_hov {
            draw_soft_glow_ellipse(&d2d, scx, cy, 14.0, 14.0, 186, 102, 255, 0.32);
        }
        if let Some(sb) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: scx - 8.0, y: cy - 8.0 },
            D2D_POINT_2F { x: scx + 8.0, y: cy + 8.0 },
            rgba(86, 198, 255, 0.96),
            rgba(232, 86, 212, 0.96),
        ) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: scx, y: cy },
                        radiusX: if siri_hov { 8.5 } else { 7.6 },
                        radiusY: if siri_hov { 8.5 } else { 7.6 },
                    },
                    &sb,
                );
            }
        }
        draw_sf_sparkle(gfx, &d2d, scx, cy, 10.5, rgba(255, 255, 255, 0.98));
        self.hits.push((siri_r, CapsuleHit::Siri));
        x += 31.0;

        // 4. Authentic SF Symbol Wi-Fi Vector Icon
        let net_r = D2D_RECT_F { left: x, top: cy - 14.0, right: x + 28.0, bottom: cy + 14.0 };
        if self.is_cap_hov(net_r) {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.25 } else { 0.11 })) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: net_r, radiusX: 9.0, radiusY: 9.0 },
                        &hb,
                    );
                }
            }
        }
        let ncx = (net_r.left + net_r.right) * 0.5;
        let net_col = if self.last_net_active {
            rgba(56, 218, 134, 0.98)
        } else {
            fg
        };
        draw_sf_wifi(gfx, &d2d, ncx, cy, 15.5, net_col);
        self.hits.push((net_r, CapsuleHit::Network));
        x += 30.0;

        // 5. Authentic SF Symbol Volume Speaker Vector Icon (click = mute, wheel = adjust!)
        let vol_r = D2D_RECT_F { left: x, top: cy - 14.0, right: x + 28.0, bottom: cy + 14.0 };
        if self.is_cap_hov(vol_r) {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.25 } else { 0.11 })) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: vol_r, radiusX: 9.0, radiusY: 9.0 },
                        &hb,
                    );
                }
            }
        }
        let vcx = (vol_r.left + vol_r.right) * 0.5;
        let muted = live.master_muted || live.master_volume <= 0.005;
        let vcol = if muted { rgba(255, 86, 86, 0.96) } else { fg };
        draw_sf_speaker(gfx, &d2d, vcx, cy, 15.5, live.master_volume, muted, vcol);
        self.hits.push((vol_r, CapsuleHit::Volume));
        x += 31.0;

        // 6. Optional Battery Pill (shown automatically on laptops!)
        if live.telemetry.has_battery {
            let bat_r = D2D_RECT_F { left: x, top: cy - 12.0, right: x + 38.0, bottom: cy + 12.0 };
            let pct = live.telemetry.battery_pct;
            let bcol = if live.telemetry.is_charging {
                rgba(48, 209, 88, 0.96)
            } else if pct <= 20 {
                rgba(255, 69, 58, 0.96)
            } else {
                fg
            };
            draw_text_center(gfx, &d2d, &format!("{}%", pct), bat_r, 10.6, weight_semibold(), bcol);
            x += 41.0;
        }

        // Subtle Vertical Glass Separator before Clock & Date
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.22 } else { 0.14 })) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: x + 2.0, y: pill.top + 11.0 },
                    D2D_POINT_2F { x: x + 2.0, y: pill.bottom - 11.0 },
                    &dv,
                    1.0,
                    None,
                );
            }
        }
        x += 8.0;

        // 7. Stacked Crisp Clock (HH:MM) + Date (dd/MM/yyyy)
        let clk_r = D2D_RECT_F {
            left: x,
            top: pill.top + 4.0,
            right: pill.right - 10.0,
            bottom: pill.bottom - 4.0,
        };
        if self.is_cap_hov(clk_r) {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.22 } else { 0.08 })) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: clk_r, radiusX: 12.0, radiusY: 12.0 },
                        &hb,
                    );
                }
            }
        }
        let time_str = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
        let date_str = format!("{:02}/{:02}/{}", lt.wDay, lt.wMonth, lt.wYear);
        draw_text_center(
            gfx,
            &d2d,
            &time_str,
            D2D_RECT_F { left: clk_r.left, top: clk_r.top + 1.0, right: clk_r.right, bottom: cy + 2.0 },
            13.2,
            weight_bold(),
            fg,
        );
        draw_text_center(
            gfx,
            &d2d,
            &date_str,
            D2D_RECT_F { left: clk_r.left, top: cy + 1.0, right: clk_r.right, bottom: clk_r.bottom - 1.0 },
            9.6,
            weight_medium(),
            fg_muted,
        );
        self.hits.push((clk_r, CapsuleHit::Clock));

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present(gfx);
        }
    }

    fn render_popover(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
    ) {
        let dpi = self.dpi_scale;
        let pw_px = ((POPOVER_W + POPOVER_PAD * 2.0) * dpi).round() as u32;
        let ph_px = ((POPOVER_H + POPOVER_PAD * 2.0) * dpi).round() as u32;
        if self.pop_surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.pop_hwnd, pw_px, ph_px, dpi) {
                self.pop_surface = Some(s);
            } else {
                return;
            }
        }
        self.pop_hits.clear();

        let d2d = {
            let s = self.pop_surface.as_ref().unwrap();
            s.begin_draw()
        };

        let card = D2D_RECT_F {
            left: POPOVER_PAD,
            top: POPOVER_PAD,
            right: POPOVER_PAD + POPOVER_W,
            bottom: POPOVER_PAD + POPOVER_H,
        };
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();

        // 1. Apple iOS 26 / macOS 26 Liquid Glass Popover Card
        draw_ios26_liquid_glass_panel(gfx, &d2d, card, 22.0, [ar, ag, ab], false);

        // 2. Header: Title + Live System Telemetry + Refresh Button
        draw_text_left(
            gfx,
            &d2d,
            tr(lang, "Segundo plano y procesos", "Background & Running Apps"),
            D2D_RECT_F { left: card.left + 16.0, top: card.top + 12.0, right: card.right - 46.0, bottom: card.top + 30.0 },
            13.4,
            weight_bold(),
            rgba(255, 255, 255, 0.97),
        );
        let filtered_apps: Vec<(usize, BgAppEntry)> = self
            .pop_apps
            .iter()
            .enumerate()
            .filter(|(_, e)| bg_app_matches_query(e, &self.pop_query))
            .map(|(idx, e)| (idx, e.clone()))
            .collect();

        if self.pop_query.is_empty() {
            let sub = format!(
                "{} apps · CPU {:.0}% · RAM {}% · ↓ {}",
                self.pop_apps.len(),
                live.telemetry.sys_cpu_pct,
                live.telemetry.sys_ram_pct,
                format_net_speed(live.telemetry.net_down_kbps),
            );
            draw_text_left(
                gfx,
                &d2d,
                &sub,
                D2D_RECT_F { left: card.left + 16.0, top: card.top + 31.0, right: card.right - 46.0, bottom: card.top + 46.0 },
                10.2,
                weight_medium(),
                rgba(255, 255, 255, 0.48),
            );
        } else {
            let chip_r = D2D_RECT_F {
                left: card.left + 16.0,
                top: card.top + 30.0,
                right: card.right - 48.0,
                bottom: card.top + 48.0,
            };
            let chip_hov = self.is_pop_hov(chip_r);
            if let Some(cb) = solid_brush(&d2d, rgba(ar, ag, ab, if chip_hov { 0.34 } else { 0.22 })) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: chip_r, radiusX: 6.5, radiusY: 6.5 },
                        &cb,
                    );
                }
            }
            let chip_lbl = format!(
                "{}: \"{}\" ({})  ×",
                tr(lang, "Filtro", "Filter"),
                self.pop_query,
                filtered_apps.len()
            );
            draw_text_left(
                gfx,
                &d2d,
                &chip_lbl,
                D2D_RECT_F { left: chip_r.left + 8.0, top: chip_r.top, right: chip_r.right - 6.0, bottom: chip_r.bottom },
                10.1,
                weight_semibold(),
                rgba(255, 255, 255, 0.96),
            );
            self.pop_hits.push((chip_r, PopoverHit::ClearQuery));
        }

        let ref_r = D2D_RECT_F {
            left: card.right - 40.0,
            top: card.top + 14.0,
            right: card.right - 14.0,
            bottom: card.top + 40.0,
        };
        if let Some(rb) = solid_brush(&d2d, rgba(255, 255, 255, if self.is_pop_hov(ref_r) { 0.15 } else { 0.07 })) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: ref_r, radiusX: 8.5, radiusY: 8.5 },
                    &rb,
                );
            }
        }
        draw_sf_restart(
            gfx,
            &d2d,
            (ref_r.left + ref_r.right) * 0.5,
            (ref_r.top + ref_r.bottom) * 0.5,
            13.5,
            rgba(255, 255, 255, 0.90),
        );
        self.pop_hits.push((ref_r, PopoverHit::Refresh));

        // Divider
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, 0.08)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 14.0, y: card.top + 52.0 },
                    D2D_POINT_2F { x: card.right - 14.0, y: card.top + 52.0 },
                    &dv,
                    0.9,
                    None,
                );
            }
        }

        // 3. Scrollable Background Apps List (6 visible rows)
        let max_scroll = filtered_apps.len().saturating_sub(POPOVER_VISIBLE_ROWS);
        if self.pop_scroll > max_scroll {
            self.pop_scroll = max_scroll;
        }
        let list_top = card.top + 58.0;
        let visible_slice: Vec<(usize, BgAppEntry)> = filtered_apps
            .iter()
            .skip(self.pop_scroll)
            .take(POPOVER_VISIBLE_ROWS)
            .cloned()
            .collect();

        if visible_slice.is_empty() {
            draw_text_center(
                gfx,
                &d2d,
                if self.pop_query.is_empty() {
                    tr(lang, "No hay procesos activos en segundo plano", "No active background processes")
                } else {
                    tr(lang, "Sin procesos que coincidan · Esc para limpiar", "No matching processes · Esc to clear")
                },
                D2D_RECT_F {
                    left: card.left + 16.0,
                    top: list_top + 60.0,
                    right: card.right - 16.0,
                    bottom: list_top + 110.0,
                },
                11.4,
                weight_medium(),
                rgba(255, 255, 255, 0.52),
            );
        }

        // Preload crisp macOS squircle icons for visible entries
        for (_, app) in &visible_slice {
            if !app.exe_path.is_empty() && !self.pop_icons.contains_key(&app.key) {
                if let Some(bmp) = extract_app_icon_bitmap(
                    gfx,
                    &d2d,
                    &app.exe_path,
                    cfg.icon_tint,
                    cfg.wallpaper_accent_rgb,
                    cfg.macos_app_icons,
                ) {
                    self.pop_icons.insert(app.key.clone(), bmp);
                }
            }
        }

        for (row_i, (app_idx, app)) in visible_slice.iter().enumerate() {
            let ry = list_top + row_i as f32 * (POPOVER_ROW_H + 3.0);
            let row_r = D2D_RECT_F {
                left: card.left + 10.0,
                top: ry,
                right: card.right - 10.0,
                bottom: ry + POPOVER_ROW_H,
            };
            let close_r = D2D_RECT_F {
                left: row_r.right - 30.0,
                top: ry + 8.0,
                right: row_r.right - 6.0,
                bottom: ry + 32.0,
            };
            let row_hov = self.is_pop_hov(row_r);
            let close_hov = self.is_pop_hov(close_r);

            if row_hov {
                if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.085)) {
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: row_r, radiusX: 11.0, radiusY: 11.0 },
                            &hb,
                        );
                    }
                }
            }

            // Icon (28x28 macOS squircle)
            let ir = D2D_RECT_F {
                left: row_r.left + 8.0,
                top: ry + 6.0,
                right: row_r.left + 36.0,
                bottom: ry + 34.0,
            };
            if let Some(bmp) = self.pop_icons.get(&app.key) {
                draw_fast_bitmap(&d2d, bmp, ir, 1.0);
            } else {
                draw_fallback_app_icon(gfx, &d2d, ir, 7.0, &app.name, rgba(ar, ag, ab, 0.92));
            }

            // Live status dot (Emerald = background/tray service, Accent Blue = active window)
            let dot_col = if app.is_tray_bg {
                rgba(48, 209, 88, 0.96)
            } else {
                rgba(ar, ag, ab, 0.98)
            };
            if let Some(db) = solid_brush(&d2d, dot_col) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: ir.right - 2.0, y: ir.bottom - 2.0 },
                            radiusX: 3.4,
                            radiusY: 3.4,
                        },
                        &db,
                    );
                }
            }

            // App Name + Background/RAM subtitle
            draw_text_left(
                gfx,
                &d2d,
                &app.name,
                D2D_RECT_F { left: ir.right + 10.0, top: ry + 4.0, right: close_r.left - 58.0, bottom: ry + 21.0 },
                12.2,
                weight_semibold(),
                rgba(255, 255, 255, 0.95),
            );
            let role_txt = if app.is_tray_bg {
                tr(lang, "En segundo plano", "Background process")
            } else {
                tr(lang, "Ventana abierta", "Open window")
            };
            draw_text_left(
                gfx,
                &d2d,
                role_txt,
                D2D_RECT_F { left: ir.right + 10.0, top: ry + 21.0, right: close_r.left - 58.0, bottom: ry + 36.0 },
                9.8,
                weight_normal(),
                rgba(255, 255, 255, 0.46),
            );

            // Live RAM usage pill on right
            draw_text_right(
                gfx,
                &d2d,
                &format!("{:.0} MB", app.ram_mb),
                D2D_RECT_F { left: close_r.left - 60.0, top: ry, right: close_r.left - 6.0, bottom: ry + POPOVER_ROW_H },
                10.4,
                weight_semibold(),
                rgba(255, 255, 255, 0.62),
            );

            // Close / Terminate `×` button (safe: never kills Aether itself)
            let can_close = !app.key.eq_ignore_ascii_case("aether-siri");
            if can_close {
                if close_hov || row_hov {
                    if let Some(cb) = solid_brush(
                        &d2d,
                        if close_hov {
                            rgba(255, 69, 58, 0.88)
                        } else {
                            rgba(255, 255, 255, 0.08)
                        },
                    ) {
                        unsafe {
                            d2d.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: close_r, radiusX: 7.0, radiusY: 7.0 },
                                &cb,
                            );
                        }
                    }
                    draw_text_center(
                        gfx,
                        &d2d,
                        "×",
                        close_r,
                        13.0,
                        weight_bold(),
                        if close_hov {
                            rgba(255, 255, 255, 0.99)
                        } else {
                            rgba(255, 255, 255, 0.68)
                        },
                    );
                }
                self.pop_hits.push((close_r, PopoverHit::CloseApp(*app_idx)));
            }
            self.pop_hits.push((
                D2D_RECT_F { right: close_r.left - 2.0, ..row_r },
                PopoverHit::FocusOrLaunch(*app_idx),
            ));
        }

        // Scroll / Filter hint indicator
        if filtered_apps.len() > POPOVER_VISIBLE_ROWS {
            let hint = format!(
                "{}–{} / {}  ·  {}",
                self.pop_scroll + 1,
                (self.pop_scroll + POPOVER_VISIBLE_ROWS).min(filtered_apps.len()),
                filtered_apps.len(),
                tr(lang, "Rueda o escribe para filtrar", "Scroll or type to filter")
            );
            draw_text_center(
                gfx,
                &d2d,
                &hint,
                D2D_RECT_F { left: card.left + 12.0, top: card.bottom - 56.0, right: card.right - 12.0, bottom: card.bottom - 42.0 },
                9.4,
                weight_medium(),
                rgba(255, 255, 255, 0.38),
            );
        } else if self.pop_query.is_empty() && !filtered_apps.is_empty() {
            draw_text_center(
                gfx,
                &d2d,
                tr(lang, "Escribe para filtrar procesos al instante", "Type to filter running apps instantly"),
                D2D_RECT_F { left: card.left + 12.0, top: card.bottom - 56.0, right: card.right - 12.0, bottom: card.bottom - 42.0 },
                9.3,
                weight_medium(),
                rgba(255, 255, 255, 0.34),
            );
        }

        // 4. Bottom Footer Actions (Task Manager + Control Center + Toggle Windows Taskbar)
        let fy = card.bottom - 39.0;
        let gap = 6.0;
        let third = (POPOVER_W - 24.0 - gap * 2.0) / 3.0;
        let tm_r = D2D_RECT_F { left: card.left + 12.0, top: fy, right: card.left + 12.0 + third, bottom: fy + 28.0 };
        let cc_r = D2D_RECT_F { left: tm_r.right + gap, top: fy, right: tm_r.right + gap + third, bottom: fy + 28.0 };
        let tb_r = D2D_RECT_F { left: cc_r.right + gap, top: fy, right: card.right - 12.0, bottom: fy + 28.0 };

        for (r, lbl, act, accent_tint) in [
            (tm_r, tr(lang, "Admin. tareas", "Task Mgr"), PopoverHit::TaskManager, false),
            (cc_r, tr(lang, "Centro Control", "Control Ctr"), PopoverHit::OpenControlCenter, true),
            (
                tb_r,
                if cfg.hide_taskbar {
                    tr(lang, "Ver Barra Win", "Show Taskbar")
                } else {
                    tr(lang, "Ocultar Barra", "Hide Taskbar")
                },
                PopoverHit::ToggleWinTaskbar,
                false,
            ),
        ] {
            let hov = self.is_pop_hov(r);
            let fill = if accent_tint {
                rgba(ar, ag, ab, if hov { 0.34 } else { 0.20 })
            } else {
                rgba(255, 255, 255, if hov { 0.14 } else { 0.07 })
            };
            if let Some(bg) = solid_brush(&d2d, fill) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: r, radiusX: 9.0, radiusY: 9.0 },
                        &bg,
                    );
                }
            }
            draw_liquid_glass_rim(&d2d, r, 9.0, 0.22, 0.07, 0.10, 0.85);
            draw_text_center(gfx, &d2d, lbl, r, 10.2, weight_semibold(), rgba(255, 255, 255, 0.92));
            self.pop_hits.push((r, act));
        }

        if let Some(s) = self.pop_surface.as_ref() {
            let a = (self.pop_fade.clamp(0.06, 1.0) * 255.0).round() as u8;
            s.end_draw_and_present_alpha(gfx, a);
        }
    }

    pub fn handle_capsule_message(
        &mut self,
        gfx: &mut GfxContext,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        cfg: &AppConfig,
        live: &LiveSystemState,
        media_svc: &MediaAudioService,
        own_pid: u32,
        actions: &mut Vec<AppAction>,
    ) {
        match msg {
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.mouse_local = Some((lx, ly));
                self.dirty = true;
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let hit = self
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| h.clone());
                if let Some(act) = hit {
                    match act {
                        CapsuleHit::TogglePopover => self.toggle_popover(own_pid),
                        CapsuleHit::ControlCenter => {
                            self.close_popover();
                            actions.push(AppAction::ToggleControlCenter);
                        }
                        CapsuleHit::Siri => {
                            self.close_popover();
                            actions.push(AppAction::TriggerSiri);
                        }
                        CapsuleHit::Network => {
                            self.close_popover();
                            actions.push(AppAction::ToggleControlCenter);
                        }
                        CapsuleHit::Volume => {
                            media_svc.send(AudioCommand::ToggleMasterMute);
                        }
                        CapsuleHit::Clock => {
                            self.close_popover();
                            actions.push(AppAction::ToggleControlCenter);
                        }
                    }
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
                let step = if delta > 0 { 0.05 } else { -0.05 };
                let next = (live.master_volume + step).clamp(0.0, 1.0);
                media_svc.send(AudioCommand::SetMasterVolume(next));
            }
            WM_RBUTTONUP => {
                let lang = cfg.language;
                let items = vec![
                    GlassMenuItem::item(1, tr(lang, "Ver procesos en segundo plano (^)", "Background Processes (^)")),
                    GlassMenuItem::item(8, "Mission Control (Exposé)").with_shortcut("Ctrl+Alt+M"),
                    GlassMenuItem::item(2, tr(lang, "Administrador de tareas", "Task Manager")),
                    GlassMenuItem::item(3, tr(lang, "✦ Activar «Oye Siri»", "✦ Activate «Hey Siri»")),
                    GlassMenuItem::separator(),
                    GlassMenuItem::item(4, tr(lang, "Configuración de sonido", "Sound Settings")),
                    GlassMenuItem::item(5, tr(lang, "Configuración de red / Wi-Fi", "Network & Wi-Fi Settings")),
                    GlassMenuItem::separator(),
                    GlassMenuItem::checked(
                        6,
                        tr(lang, "Ocultar barra de tareas de Windows", "Hide Windows Taskbar"),
                        cfg.hide_taskbar,
                    ),
                    GlassMenuItem::item(7, tr(lang, "Ajustes de Aether...", "Aether Settings...")),
                ];
                if let Some(cmd) =
                    show_glass_context_menu(gfx, cursor_screen_point(), cfg.accent_rgb(), &items)
                {
                    match cmd {
                        1 => self.toggle_popover(own_pid),
                        2 => launch_path("taskmgr.exe", ""),
                        3 => actions.push(AppAction::TriggerSiri),
                        4 => launch_path("ms-settings:sound", ""),
                        5 => launch_path("ms-settings:network", ""),
                        6 => actions.push(AppAction::ToggleTaskbar),
                        7 => actions.push(AppAction::OpenSettings),
                        8 => actions.push(AppAction::ToggleMissionControl),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    pub fn handle_popover_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        own_pid: u32,
        actions: &mut Vec<AppAction>,
    ) {
        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    self.close_popover();
                }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    if !self.pop_query.is_empty() {
                        self.pop_query.clear();
                        self.pop_scroll = 0;
                        self.pop_dirty = true;
                    } else {
                        self.close_popover();
                    }
                } else if vk == VK_BACK.0 && !self.pop_query.is_empty() {
                    self.pop_query.pop();
                    self.pop_scroll = 0;
                    self.pop_dirty = true;
                }
            }
            WM_CHAR => {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    if !ch.is_control() && self.pop_query.chars().count() < 24 {
                        self.pop_query.push(ch);
                        self.pop_scroll = 0;
                        self.pop_dirty = true;
                    }
                }
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.pop_mouse = Some((lx, ly));
                self.pop_dirty = true;
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
                let filtered_len = self
                    .pop_apps
                    .iter()
                    .filter(|e| bg_app_matches_query(e, &self.pop_query))
                    .count();
                let max_scroll = filtered_len.saturating_sub(POPOVER_VISIBLE_ROWS);
                if delta < 0 && self.pop_scroll < max_scroll {
                    self.pop_scroll += 1;
                    self.pop_dirty = true;
                } else if delta > 0 && self.pop_scroll > 0 {
                    self.pop_scroll -= 1;
                    self.pop_dirty = true;
                }
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let hit = self
                    .pop_hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| h.clone());
                if let Some(act) = hit {
                    match act {
                        PopoverHit::Refresh => {
                            self.pop_apps = collect_background_apps(own_pid);
                            self.pop_dirty = true;
                        }
                        PopoverHit::ClearQuery => {
                            self.pop_query.clear();
                            self.pop_scroll = 0;
                            self.pop_dirty = true;
                        }
                        PopoverHit::FocusOrLaunch(idx) => {
                            if let Some(app) = self.pop_apps.get(idx).cloned() {
                                self.close_popover();
                                if app.key.eq_ignore_ascii_case("aether-siri") {
                                    actions.push(AppAction::TriggerSiri);
                                } else if let Some(&h) = app.hwnds.first() {
                                    unsafe {
                                        let hw = HWND(h as *mut _);
                                        if IsWindow(hw).as_bool() {
                                            if IsIconic(hw).as_bool() {
                                                let _ = ShowWindow(hw, SW_RESTORE);
                                            }
                                            let _ = BringWindowToTop(hw);
                                            let _ = SetForegroundWindow(hw);
                                        }
                                    }
                                } else if !app.exe_path.is_empty() {
                                    launch_path(&app.exe_path, "");
                                }
                            }
                        }
                        PopoverHit::CloseApp(idx) => {
                            if let Some(app) = self.pop_apps.get(idx).cloned() {
                                if !app.hwnds.is_empty() {
                                    unsafe {
                                        for &h in &app.hwnds {
                                            let hw = HWND(h as *mut _);
                                            if IsWindow(hw).as_bool() {
                                                let _ = PostMessageW(hw, WM_CLOSE, WPARAM(0), LPARAM(0));
                                            }
                                        }
                                    }
                                } else {
                                    for &pid in &app.pids {
                                        unsafe {
                                            if let Ok(hp) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                                                let _ = TerminateProcess(hp, 0);
                                                let _ = CloseHandle(hp);
                                            }
                                        }
                                    }
                                }
                                self.pop_apps.remove(idx);
                                self.pop_dirty = true;
                            }
                        }
                        PopoverHit::TaskManager => {
                            self.close_popover();
                            launch_path("taskmgr.exe", "");
                        }
                        PopoverHit::OpenControlCenter => {
                            self.close_popover();
                            actions.push(AppAction::ToggleControlCenter);
                        }
                        PopoverHit::ToggleWinTaskbar => {
                            self.close_popover();
                            actions.push(AppAction::ToggleTaskbar);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Enumerates real user background processes, tray utilities, and active applications cleanly grouped by app.
fn collect_background_apps(own_pid: u32) -> Vec<BgAppEntry> {
    let mut win_by_exe: HashMap<String, Vec<isize>> = HashMap::new();
    for w in collect_open_windows(own_pid) {
        if let Some(stem) = Path::new(&w.exe_path).file_stem() {
            win_by_exe
                .entry(stem.to_string_lossy().to_lowercase())
                .or_default()
                .push(w.hwnd);
        }
    }

    let mut pids = vec![0u32; 1024];
    let mut needed = 0u32;
    unsafe {
        if EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * std::mem::size_of::<u32>()) as u32,
            &mut needed,
        )
        .is_err()
        {
            return Vec::new();
        }
    }
    let count = (needed as usize) / std::mem::size_of::<u32>();
    pids.truncate(count);

    let mut grouped: HashMap<String, BgAppEntry> = HashMap::new();
    let mut path_buf = [0u16; 520];

    for pid in pids {
        if pid == 0 || pid == 4 || pid == own_pid {
            continue;
        }
        unsafe {
            let Ok(hproc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                continue;
            };
            let mut len = path_buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                hproc,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(path_buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                ..Default::default()
            };
            let ram_mb = if GetProcessMemoryInfo(
                hproc,
                &mut pmc as *mut _ as *mut _,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            )
            .is_ok()
            {
                (pmc.WorkingSetSize as f32) / (1024.0 * 1024.0)
            } else {
                0.0
            };
            let _ = CloseHandle(hproc);

            if !ok || len == 0 {
                continue;
            }
            let exe = String::from_utf16_lossy(&path_buf[..len as usize]);
            let Some(stem_os) = Path::new(&exe).file_stem() else {
                continue;
            };
            let raw_stem = stem_os.to_string_lossy().to_string();
            let low = raw_stem.to_lowercase();

            if is_hidden_os_process(&low) {
                continue;
            }

            let exe_low = exe.to_lowercase();
            let hwnds = win_by_exe.get(&low).cloned().unwrap_or_default();
            let is_user_path = exe_low.contains("\\program files")
                || exe_low.contains("\\users\\")
                || exe_low.contains("\\games\\")
                || is_known_tray_process(&low);
            if hwnds.is_empty() && !is_user_path {
                continue;
            }

            let (group_key, friendly) = normalize_bg_app(&low, &raw_stem);
            let entry = grouped.entry(group_key.clone()).or_insert_with(|| BgAppEntry {
                key: group_key,
                name: friendly,
                exe_path: exe.clone(),
                pids: Vec::new(),
                hwnds: Vec::new(),
                ram_mb: 0.0,
                is_tray_bg: true,
            });
            entry.pids.push(pid);
            entry.ram_mb += ram_mb;
            for h in hwnds {
                if !entry.hwnds.contains(&h) {
                    entry.hwnds.push(h);
                }
            }
            entry.is_tray_bg = entry.hwnds.is_empty();
        }
    }

    let mut list: Vec<BgAppEntry> = grouped.into_values().collect();
    list.sort_by(|a, b| {
        let a_siri = a.key == "aether-siri";
        let b_siri = b.key == "aether-siri";
        b_siri
            .cmp(&a_siri)
            .then_with(|| b.is_tray_bg.cmp(&a.is_tray_bg))
            .then_with(|| {
                b.ram_mb
                    .partial_cmp(&a.ram_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    list
}

fn is_hidden_os_process(low: &str) -> bool {
    matches!(
        low,
        "svchost"
            | "conhost"
            | "csrss"
            | "smss"
            | "wininit"
            | "winlogon"
            | "services"
            | "lsass"
            | "dwm"
            | "fontdrvhost"
            | "runtimebroker"
            | "searchindexer"
            | "searchhost"
            | "searchprotocolhost"
            | "searchfilterhost"
            | "wmiprvse"
            | "dllhost"
            | "sihost"
            | "ctfmon"
            | "audiodg"
            | "spoolsv"
            | "shellexperiencehost"
            | "startmenuexperiencehost"
            | "textinputhost"
            | "backgroundtaskhost"
            | "applicationframehost"
            | "useroobebroker"
            | "aggregatorhost"
            | "securityhealthservice"
            | "securityhealthsystray"
            | "msmpeng"
            | "nissrv"
            | "mousocoreworker"
            | "tiworker"
            | "trustedinstaller"
            | "taskhostw"
            | "widgetservice"
            | "widgets"
            | "phoneexperiencehost"
            | "crossdeviceservice"
            | "lockapp"
            | "explorer"
            | "msedgewebview2"
            | "crashpad_handler"
            | "systemsettings"
            | "systemsettingsbroker"
            | "compkgsrv"
            | "dashost"
            | "WUDFHost"
            | "wudfhost"
            | "nvcontainer"
            | "nvdisplay.container"
            | "nvtelemetrycontainer"
            | "smartscreen"
            | "sihclient"
            | "powershell"
            | "cmd"
            | "openconsole"
            | "widgetboard"
            | "language_server_windows_x64"
            | "language_server"
            | "onedrivestandaloneupdater"
            | "unsecapp"
            | "sppsvc"
            | "wlanext"
    )
}

fn is_known_tray_process(low: &str) -> bool {
    matches!(
        low,
        "aether-siri"
            | "discord"
            | "discordptb"
            | "spotify"
            | "steam"
            | "steamwebhelper"
            | "epicgameslauncher"
            | "epicwebhelper"
            | "riotclientservices"
            | "riotclientux"
            | "vgtray"
            | "nvidia overlay"
            | "nvidia share"
            | "nvidia app"
            | "onedrive"
            | "whatsapp"
            | "telegram"
            | "obs64"
            | "obs32"
            | "wallpaper32"
            | "wallpaper64"
            | "qbittorrent"
            | "steelseriesgg"
            | "lghub"
            | "icue"
            | "msiafterburner"
            | "rtss"
            | "brave"
            | "chrome"
            | "firefox"
            | "msedge"
            | "antigravity"
            | "code"
    )
}

fn normalize_bg_app(low: &str, raw_stem: &str) -> (String, String) {
    match low {
        "aether-siri" => ("aether-siri".into(), "Aether «Oye Siri» (Voz)".into()),
        "aether-optimizer" => ("aether-optimizer".into(), "Aether Optimizer Pro".into()),
        "discord" | "discordptb" | "discordcanary" => ("discord".into(), "Discord".into()),
        "spotify" => ("spotify".into(), "Spotify".into()),
        "steam" | "steamwebhelper" | "steamservice" => ("steam".into(), "Steam".into()),
        "epicgameslauncher" | "epicwebhelper" => ("epicgames".into(), "Epic Games".into()),
        "riotclientservices" | "riotclientux" | "riotclientuxrender" => ("riotclient".into(), "Riot Client".into()),
        "vgtray" => ("vgtray".into(), "Riot Vanguard".into()),
        "nvidia overlay" | "nvidia share" | "nvidia app" | "nvsphelper64" => ("nvidia".into(), "NVIDIA App".into()),
        "onedrive" | "onedrive.sync.service" => ("onedrive".into(), "Microsoft OneDrive".into()),
        "whatsapp" | "whatsapp.root" => ("whatsapp".into(), "WhatsApp".into()),
        "telegram" => ("telegram".into(), "Telegram".into()),
        "obs64" | "obs32" => ("obs".into(), "OBS Studio".into()),
        "brave" => ("brave".into(), "Brave Browser".into()),
        "chrome" => ("chrome".into(), "Google Chrome".into()),
        "msedge" => ("msedge".into(), "Microsoft Edge".into()),
        "firefox" => ("firefox".into(), "Mozilla Firefox".into()),
        "antigravity" => ("antigravity".into(), "Antigravity".into()),
        "code" => ("vscode".into(), "VS Code".into()),
        "rocketleague" => ("rocketleague".into(), "Rocket League".into()),
        "valorant" | "valorant-win64-shipping" => ("valorant".into(), "VALORANT".into()),
        "robloxplayerbeta" | "robloxstudiobeta" => ("roblox".into(), "Roblox".into()),
        "lghub" | "lghub_agent" | "lghub_system_tray" => ("lghub".into(), "Logitech G HUB".into()),
        "msiafterburner" => ("afterburner".into(), "MSI Afterburner".into()),
        "rtss" => ("rtss".into(), "RivaTuner".into()),
        _ => {
            let mut chars = raw_stem.chars();
            let pretty = match chars.next() {
                None => "App".into(),
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            };
            (low.to_string(), pretty)
        }
    }
}

fn bg_app_matches_query(app: &BgAppEntry, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    app.name.to_lowercase().contains(&q) || app.key.to_lowercase().contains(&q)
}

unsafe extern "system" fn tray_capsule_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONUP | WM_MOUSEWHEEL => {
            crate::dispatch_tray_capsule_message(false, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn tray_popover_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE | WM_KEYDOWN | WM_CHAR | WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_LBUTTONDOWN => {
            crate::dispatch_tray_capsule_message(true, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_bg_app_maps_known_gaming_and_media_apps() {
        assert_eq!(normalize_bg_app("spotify", "Spotify"), ("spotify".into(), "Spotify".into()));
        assert_eq!(normalize_bg_app("rocketleague", "RocketLeague"), ("rocketleague".into(), "Rocket League".into()));
        assert_eq!(normalize_bg_app("nvidia share", "NVIDIA Share"), ("nvidia".into(), "NVIDIA App".into()));
        assert_eq!(normalize_bg_app("vgtray", "vgtray"), ("vgtray".into(), "Riot Vanguard".into()));
        assert_eq!(normalize_bg_app("valorant-win64-shipping", "VALORANT-Win64-Shipping"), ("valorant".into(), "VALORANT".into()));
    }

    #[test]
    fn normalize_bg_app_capitalizes_unknown_and_handles_empty() {
        assert_eq!(normalize_bg_app("blender", "blender"), ("blender".into(), "Blender".into()));
        assert_eq!(normalize_bg_app("", ""), ("".into(), "App".into()));
    }

    #[test]
    fn bg_app_filter_matches_name_and_key_case_insensitively() {
        let entry = BgAppEntry {
            key: "vscode".into(),
            name: "VS Code".into(),
            exe_path: String::new(),
            pids: vec![123],
            hwnds: vec![],
            ram_mb: 240.0,
            is_tray_bg: false,
        };
        assert!(bg_app_matches_query(&entry, ""));
        assert!(bg_app_matches_query(&entry, "  "));
        assert!(bg_app_matches_query(&entry, "code"));
        assert!(bg_app_matches_query(&entry, "VSCODE"));
        assert!(!bg_app_matches_query(&entry, "spotify"));
    }

    #[test]
    fn hidden_os_process_filters_windows_host_noise_not_user_apps() {
        assert!(is_hidden_os_process("svchost"));
        assert!(is_hidden_os_process("explorer"));
        assert!(!is_hidden_os_process("spotify"));
        assert!(!is_hidden_os_process("discord"));
    }
}
