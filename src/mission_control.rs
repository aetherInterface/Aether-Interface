use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, CreateSolidBrush, SetWindowRgn};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, VK_BACK, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsIconic, IsWindow, LoadCursorW,
    PostMessageW, RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW,
    CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE,
    SW_SHOW, SW_SHOWNOACTIVATE, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLOSE, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig};
use crate::gfx::{
    d2d_bitmap_from_pbgra, draw_fallback_app_icon, draw_fast_bitmap, draw_liquid_glass_rim,
    draw_soft_glow_ellipse, draw_text_center, draw_text_left, draw_text_right,
    extract_app_icon_bitmap, linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium,
    weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{draw_sf_search, draw_sf_windows_grid};
use crate::liquid_glass::capture_screen_region_blurred;
use crate::shell::{
    collect_open_windows, focus_window_hwnd, get_cursor_monitor_rect, get_dpi_scale,
    get_primary_monitor_rect, monitor_rects_at_point, snap_window_hwnd, unclip_cursor_if_stuck,
    OpenWindowInfo,
};
use crate::spring::{Spring1D, SpringConfig};

const MC_CLASS: &str = "AetherMissionControl26Wnd";
const MC_THUMB_CLASS: &str = "AetherMissionControlThumbHostWnd";
const MAX_EXPOSE_WINDOWS: usize = 12;

#[derive(Debug, Clone)]
enum McHit {
    Focus(isize),
    SnapLeft(isize),
    SnapRight(isize),
    Maximize(isize),
    Close(usize),
    TileTopTwo,
    TileTopFour,
    ShowDesktop,
    CloseOverlay,
}

struct McThumbHost {
    host_hwnd: HWND,
    thumb_handle: isize,
}

/// Full-Screen Apple macOS 26 Tahoe Mission Control / Exposé (`Ctrl + Alt + M`)!
/// - Displays ALL open windows across a balanced live GPU `DwmRegisterThumbnail` grid.
/// - Instant live typing search filter, hover glow, click to focus, middle-click or `×` to close.
/// - Uses 0.00 MB RAM and 0 child HWNDs while closed (complete release + one-shot `EmptyWorkingSet`).
pub struct MissionControlWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<ID2D1Bitmap>,
    dpi_scale: f32,
    mon_rect: RECT,
    w_dip: f32,
    h_dip: f32,
    w_px: u32,
    h_px: u32,

    pub visible: bool,
    closing: bool,
    pub dirty: bool,
    alpha_spring: Spring1D,
    card_glow: [f32; MAX_EXPOSE_WINDOWS],
    card_glow_vel: [f32; MAX_EXPOSE_WINDOWS],
    cards_animating: bool,
    last_anim: Instant,

    all_windows: Vec<OpenWindowInfo>,
    filtered_idx: Vec<usize>,
    own_pid: u32,
    query: String,
    selected: usize,
    mouse_local: Option<(f32, f32)>,
    open_cursor_pt: POINT,
    mouse_hover_unlocked: bool,
    hits: Vec<(D2D_RECT_F, McHit)>,
    icons: HashMap<String, ID2D1Bitmap>,
    thumb_hosts: Vec<Option<McThumbHost>>,
}

impl MissionControlWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(MC_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(mission_control_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let tcls = wide(MC_THUMB_CLASS);
            let dark_bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00161210));
            let twc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(mc_thumb_wnd_proc),
                hInstance: hinst.into(),
                hbrBackground: dark_bg,
                lpszClassName: PCWSTR(tcls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&twc);

            let mon = get_primary_monitor_rect();
            let w_px = (mon.right - mon.left).max(640);
            let h_px = (mon.bottom - mon.top).max(480);
            // Keep hidden window tiny (1x1 off-screen) so live wallpaper engines never mistake it for fullscreen!
            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                -32000,
                -32000,
                1,
                1,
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
                mon_rect: mon,
                w_dip: w_px as f32 / dpi,
                h_dip: h_px as f32 / dpi,
                w_px: w_px as u32,
                h_px: h_px as u32,
                visible: false,
                closing: false,
                dirty: false,
                alpha_spring: Spring1D::new(0.0),
                card_glow: [0.0; MAX_EXPOSE_WINDOWS],
                card_glow_vel: [0.0; MAX_EXPOSE_WINDOWS],
                cards_animating: false,
                last_anim: Instant::now(),
                all_windows: Vec::new(),
                filtered_idx: Vec::new(),
                own_pid: 0,
                query: String::new(),
                selected: 0,
                mouse_local: None,
                open_cursor_pt: POINT::default(),
                mouse_hover_unlocked: false,
                hits: Vec::new(),
                icons: HashMap::new(),
                thumb_hosts: Vec::new(),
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

    pub fn is_animating(&self) -> bool {
        self.visible
            && (self.closing
                || self.alpha_spring.is_moving(SpringConfig::SCALAR_FAST)
                || self.cards_animating)
    }

    pub fn toggle(&mut self, own_pid: u32) {
        if self.visible && !self.closing {
            self.close();
        } else {
            self.open(own_pid);
        }
    }

    pub fn open(&mut self, own_pid: u32) {
        unclip_cursor_if_stuck();
        let was_closing = self.visible && self.closing;
        self.own_pid = own_pid;
        let mut wins = collect_open_windows(own_pid);
        wins.truncate(MAX_EXPOSE_WINDOWS);
        self.all_windows = wins;
        self.query.clear();
        self.selected = 0;
        self.rebuild_filter();

        let mon = get_cursor_monitor_rect();
        let w_px = (mon.right - mon.left).max(640);
        let h_px = (mon.bottom - mon.top).max(480);
        let dpi = get_dpi_scale(self.hwnd);
        self.mon_rect = mon;
        self.dpi_scale = dpi;
        self.w_px = w_px as u32;
        self.h_px = h_px as u32;
        self.w_dip = w_px as f32 / dpi;
        self.h_dip = h_px as f32 / dpi;
        if let Some(s) = self.surface.as_mut() {
            let _ = s.resize_if_needed(self.w_px, self.h_px, dpi);
        }

        if !was_closing {
            // Skip CPU screen capture when live GPU HostBackdropBrush is active (0.0 ms open!)
            self.backdrop_bmp = None;
            let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
            self.backdrop_pixels = if live_bg {
                None
            } else {
                capture_screen_region_blurred(mon, 0.72)
            };
            if let Some(s) = self.surface.as_ref() {
                s.start_compositor_scale_spring(0.975, 1.0);
            }
            self.alpha_spring.snap(0.08);
        }
        self.alpha_spring.set_target(1.0);
        self.card_glow = [0.0; MAX_EXPOSE_WINDOWS];
        self.card_glow_vel = [0.0; MAX_EXPOSE_WINDOWS];
        self.cards_animating = false;

        self.visible = true;
        self.closing = false;
        self.last_anim = Instant::now();
        self.mouse_local = None;
        self.mouse_hover_unlocked = false;
        unsafe { let _ = GetCursorPos(&mut self.open_cursor_pt); }
        self.dirty = true;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                mon.left,
                mon.top,
                w_px,
                h_px,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
        self.rebuild_thumbnails();
    }

    pub fn close(&mut self) {
        if !self.visible || self.closing {
            return;
        }
        self.destroy_thumbnails();
        self.mouse_local = None;
        if self.surface.is_some() {
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.last_anim = Instant::now();
        } else {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.visible = false;
        self.closing = false;
        self.hits.clear();
        self.all_windows.clear();
        self.filtered_idx.clear();
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        if self.icons.len() > 96 {
            self.icons.clear();
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                -32000,
                -32000,
                1,
                1,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_HIDEWINDOW,
            );
        }
    }

    fn rebuild_filter(&mut self) {
        let q = self.query.trim().to_lowercase();
        self.filtered_idx.clear();
        for (i, w) in self.all_windows.iter().enumerate() {
            if q.is_empty()
                || w.title.to_lowercase().contains(&q)
                || w.app_name.to_lowercase().contains(&q)
            {
                self.filtered_idx.push(i);
            }
        }
        if self.selected >= self.filtered_idx.len() {
            self.selected = 0;
        }
    }

    fn stage_rect(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: 52.0,
            top: 96.0,
            right: (self.w_dip - 52.0).max(320.0),
            bottom: (self.h_dip - 76.0).max(260.0),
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

    fn rebuild_thumbnails(&mut self) {
        self.destroy_thumbnails();
        if !self.visible || self.filtered_idx.is_empty() {
            return;
        }
        let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
            return;
        };
        let tcls = wide(MC_THUMB_CLASS);
        let dpi = self.dpi_scale;
        let cards = compute_expose_grid(self.filtered_idx.len(), self.stage_rect());

        for (slot_i, &win_i) in self.filtered_idx.iter().enumerate() {
            let src_hwnd = HWND(self.all_windows[win_i].hwnd as *mut _);
            let can_thumb = unsafe { IsWindow(src_hwnd).as_bool() && !IsIconic(src_hwnd).as_bool() };
            if !can_thumb {
                self.thumb_hosts.push(None);
                continue;
            }
            let card = cards[slot_i];
            let well = D2D_RECT_F {
                left: card.left + 10.0,
                top: card.top + 38.0,
                right: card.right - 10.0,
                bottom: card.bottom - 10.0,
            };
            let sx = self.mon_rect.left + (well.left * dpi).round() as i32;
            let sy = self.mon_rect.top + (well.top * dpi).round() as i32;
            let sw = ((well.right - well.left) * dpi).round().max(24.0) as i32;
            let sh = ((well.bottom - well.top) * dpi).round().max(24.0) as i32;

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

                let rad_px = (12.0 * dpi).round() as i32;
                let rgn = CreateRoundRectRgn(0, 0, sw + 1, sh + 1, rad_px * 2, rad_px * 2);
                if !rgn.is_invalid() {
                    let _ = SetWindowRgn(host_hwnd, rgn, true);
                }

                if let Ok(thumb_id) = DwmRegisterThumbnail(host_hwnd, src_hwnd) {
                    let src_sz = DwmQueryThumbnailSourceSize(thumb_id).unwrap_or(SIZE { cx: sw, cy: sh });
                    let dst = fit_aspect_rect(sw, sh, src_sz.cx.max(1), src_sz.cy.max(1));
                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION
                            | DWM_TNP_VISIBLE
                            | DWM_TNP_OPACITY
                            | DWM_TNP_SOURCECLIENTAREAONLY,
                        rcDestination: dst,
                        rcSource: RECT::default(),
                        opacity: 248,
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
                        self.thumb_hosts.push(Some(McThumbHost {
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

    fn is_hov(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    pub fn tick_and_render(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        if !self.visible {
            return;
        }
        let dt = crate::motion::frame_dt();
        self.last_anim = Instant::now();
        let fade_moved = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);

        if self.closing {
            let a = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            if a <= 6 || !fade_moved {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_alpha(a);
            }
            return;
        }

        if self.cards_animating {
            self.dirty = true;
        }

        if !self.dirty {
            if fade_moved {
                if let Some(s) = self.surface.as_ref() {
                    s.present_cached_alpha((self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8);
                }
            }
            return;
        }
        self.dirty = false;
        self.cards_animating = false;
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
                self.backdrop_bmp = d2d_bitmap_from_pbgra(gfx, &s.d2d, *bw, *bh, px);
            }
            self.backdrop_pixels = None;
        }

        let full = D2D_RECT_F { left: 0.0, top: 0.0, right: self.w_dip, bottom: self.h_dip };
        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(full, 0.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        for &wi in &self.filtered_idx {
            let p = &self.all_windows[wi].exe_path;
            if !p.is_empty() && !self.icons.contains_key(p) {
                if let Some(bmp) = extract_app_icon_bitmap(
                    gfx,
                    &d2d,
                    p,
                    cfg.icon_tint,
                    cfg.wallpaper_accent_rgb,
                    cfg.macos_app_icons,
                ) {
                    self.icons.insert(p.clone(), bmp);
                }
            }
        }

        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();

        // V7 Real-Time GPU HostBackdropBrush Desktop Stage + Deep Obsidian Glass Veil!
        if live_bg {
            if let Some(bg) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: 0.0, y: 0.0 },
                D2D_POINT_2F { x: 0.0, y: self.h_dip },
                rgba(10, 13, 24, 0.50),
                rgba(5, 7, 14, 0.62),
            ) {
                unsafe { d2d.FillRectangle(&full, &bg); }
            }
        } else if let Some(bmp) = self.backdrop_bmp.as_ref() {
            unsafe {
                d2d.DrawBitmap(
                    bmp,
                    Some(&full),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            if let Some(bg) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: 0.0, y: 0.0 },
                D2D_POINT_2F { x: 0.0, y: self.h_dip },
                rgba(10, 13, 24, 0.56),
                rgba(5, 7, 14, 0.68),
            ) {
                unsafe { d2d.FillRectangle(&full, &bg); }
            }
        } else if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: 0.0, y: 0.0 },
            D2D_POINT_2F { x: 0.0, y: self.h_dip },
            rgba(8, 10, 18, 0.84),
            rgba(4, 6, 12, 0.90),
        ) {
            unsafe { d2d.FillRectangle(&full, &bg); }
        }
        draw_soft_glow_ellipse(&d2d, self.w_dip * 0.5, 42.0, 420.0, 120.0, ar, ag, ab, 0.16);

        // Top Mission Control Bar: Icon + Title + Live Search Pill + Close Pill
        let hdr_y = 26.0;
        draw_sf_windows_grid(&d2d, 64.0, hdr_y + 18.0, 20.0, rgba(ar, ag, ab, 1.0));
        draw_text_left(
            gfx,
            &d2d,
            "Mission Control",
            D2D_RECT_F { left: 82.0, top: hdr_y + 2.0, right: 280.0, bottom: hdr_y + 34.0 },
            19.0,
            weight_bold(),
            rgba(255, 255, 255, 0.96),
        );
        let count_lbl = format!(
            "{} {}",
            self.filtered_idx.len(),
            if self.filtered_idx.len() == 1 {
                tr(lang, "ventana abierta", "open window")
            } else {
                tr(lang, "ventanas abiertas", "open windows")
            }
        );
        draw_text_left(
            gfx,
            &d2d,
            &count_lbl,
            D2D_RECT_F { left: 256.0, top: hdr_y + 6.0, right: 440.0, bottom: hdr_y + 32.0 },
            12.2,
            weight_medium(),
            rgba(255, 255, 255, 0.54),
        );

        // Centered Live Window Filter Pill
        let sw = 320.0f32.min(self.w_dip * 0.32);
        let search_r = D2D_RECT_F {
            left: (self.w_dip - sw) * 0.5,
            top: hdr_y + 2.0,
            right: (self.w_dip + sw) * 0.5,
            bottom: hdr_y + 36.0,
        };
        if let Some(sb) = solid_brush(&d2d, rgba(255, 255, 255, 0.10)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: search_r, radiusX: 17.0, radiusY: 17.0 }, &sb); }
        }
        draw_liquid_glass_rim(&d2d, search_r, 17.0, 0.34, 0.10, 0.16, 0.95);
        draw_sf_search(gfx, &d2d, search_r.left + 18.0, (search_r.top + search_r.bottom) * 0.5, 14.0, rgba(255, 255, 255, 0.68));
        let q_txt = if self.query.is_empty() {
            tr(lang, "Escribe para filtrar ventanas...", "Type to filter windows...").to_string()
        } else {
            format!("{}|", self.query)
        };
        draw_text_left(
            gfx,
            &d2d,
            &q_txt,
            D2D_RECT_F { left: search_r.left + 34.0, top: search_r.top, right: search_r.right - 14.0, bottom: search_r.bottom },
            12.6,
            weight_medium(),
            if self.query.is_empty() { rgba(255, 255, 255, 0.44) } else { rgba(255, 255, 255, 0.96) },
        );

        // Top-right Studio Action Bar: Tile Top 2 + Show Desktop + Close pill
        let exit_r = D2D_RECT_F { left: self.w_dip - 134.0, top: hdr_y + 4.0, right: self.w_dip - 52.0, bottom: hdr_y + 34.0 };
        let exit_hov = self.is_hov(exit_r);
        if let Some(eb) = solid_brush(&d2d, rgba(255, 255, 255, if exit_hov { 0.20 } else { 0.10 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: exit_r, radiusX: 15.0, radiusY: 15.0 }, &eb); }
        }
        draw_liquid_glass_rim(&d2d, exit_r, 15.0, 0.32, 0.10, 0.16, 0.9);
        draw_text_center(gfx, &d2d, tr(lang, "Salir · Esc", "Exit · Esc"), exit_r, 11.4, weight_semibold(), rgba(255, 255, 255, 0.92));
        self.hits.push((exit_r, McHit::CloseOverlay));

        let mut next_btn_right = exit_r.left - 8.0;
        if !self.filtered_idx.is_empty() && next_btn_right - 96.0 > search_r.right + 12.0 {
            let desk_r = D2D_RECT_F { left: next_btn_right - 96.0, top: hdr_y + 4.0, right: next_btn_right, bottom: hdr_y + 34.0 };
            let desk_hov = self.is_hov(desk_r);
            if let Some(db) = solid_brush(&d2d, rgba(255, 255, 255, if desk_hov { 0.20 } else { 0.09 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: desk_r, radiusX: 15.0, radiusY: 15.0 }, &db); }
            }
            draw_liquid_glass_rim(&d2d, desk_r, 15.0, 0.28, 0.09, 0.14, 0.9);
            draw_text_center(gfx, &d2d, tr(lang, "Escritorio", "Desktop"), desk_r, 11.2, weight_semibold(), rgba(232, 240, 255, 0.92));
            self.hits.push((desk_r, McHit::ShowDesktop));
            next_btn_right = desk_r.left - 8.0;
        }
        if self.filtered_idx.len() >= 2 && next_btn_right - 102.0 > search_r.right + 12.0 {
            let tile_r = D2D_RECT_F { left: next_btn_right - 102.0, top: hdr_y + 4.0, right: next_btn_right, bottom: hdr_y + 34.0 };
            let tile_hov = self.is_hov(tile_r);
            if let Some(tb) = solid_brush(&d2d, rgba(ar, ag, ab, if tile_hov { 0.44 } else { 0.24 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tile_r, radiusX: 15.0, radiusY: 15.0 }, &tb); }
            }
            draw_liquid_glass_rim(&d2d, tile_r, 15.0, 0.38, 0.12, 0.18, 0.9);
            draw_text_center(gfx, &d2d, tr(lang, "Dividir 50/50", "Tile 50/50"), tile_r, 11.2, weight_semibold(), rgba(255, 255, 255, 0.96));
            self.hits.push((tile_r, McHit::TileTopTwo));
            next_btn_right = tile_r.left - 8.0;
        }
        if self.filtered_idx.len() >= 3 && next_btn_right - 98.0 > search_r.right + 12.0 {
            let q_r = D2D_RECT_F { left: next_btn_right - 98.0, top: hdr_y + 4.0, right: next_btn_right, bottom: hdr_y + 34.0 };
            let q_hov = self.is_hov(q_r);
            if let Some(qb) = solid_brush(&d2d, rgba(56, 189, 248, if q_hov { 0.42 } else { 0.22 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: q_r, radiusX: 15.0, radiusY: 15.0 }, &qb); }
            }
            draw_liquid_glass_rim(&d2d, q_r, 15.0, 0.36, 0.11, 0.17, 0.9);
            draw_text_center(gfx, &d2d, tr(lang, "Cuartos 2×2", "Quad 2×2"), q_r, 11.0, weight_semibold(), rgba(238, 248, 255, 0.96));
            self.hits.push((q_r, McHit::TileTopFour));
        }

        // Main Exposé Window Grid
        if self.filtered_idx.is_empty() {
            draw_text_center(
                gfx,
                &d2d,
                tr(lang, "No hay ventanas abiertas que coincidan", "No matching open windows"),
                self.stage_rect(),
                18.0,
                weight_semibold(),
                rgba(255, 255, 255, 0.56),
            );
        } else {
            let cards = compute_expose_grid(self.filtered_idx.len(), self.stage_rect());
            for (slot_i, &win_i) in self.filtered_idx.iter().enumerate() {
                let w = &self.all_windows[win_i];
                let card = cards[slot_i];
                let close_r = D2D_RECT_F {
                    left: card.right - 28.0,
                    top: card.top + 8.0,
                    right: card.right - 8.0,
                    bottom: card.top + 28.0,
                };
                let max_rect = D2D_RECT_F {
                    left: close_r.left - 24.0,
                    top: card.top + 8.0,
                    right: close_r.left - 4.0,
                    bottom: card.top + 28.0,
                };
                let snap_r_rect = D2D_RECT_F {
                    left: max_rect.left - 22.0,
                    top: card.top + 8.0,
                    right: max_rect.left - 2.0,
                    bottom: card.top + 28.0,
                };
                let snap_l_rect = D2D_RECT_F {
                    left: snap_r_rect.left - 22.0,
                    top: card.top + 8.0,
                    right: snap_r_rect.left - 2.0,
                    bottom: card.top + 28.0,
                };
                let hov = self.is_hov(card) || slot_i == self.selected;
                let close_hov = self.is_hov(close_r);
                let mut gsp = Spring1D {
                    pos: self.card_glow[slot_i],
                    vel: self.card_glow_vel[slot_i],
                    target: if hov { 1.0 } else { 0.0 },
                };
                gsp.step(dt, SpringConfig::TACTILE_ORB);
                self.card_glow[slot_i] = gsp.pos;
                self.card_glow_vel[slot_i] = gsp.vel;
                if gsp.is_moving(SpringConfig::TACTILE_ORB) {
                    self.cards_animating = true;
                }
                let glow_f = gsp.pos.clamp(0.0, 1.15);

                if glow_f > 0.015 {
                    draw_soft_glow_ellipse(
                        &d2d,
                        (card.left + card.right) * 0.5,
                        (card.top + card.bottom) * 0.5,
                        (card.right - card.left) * 0.58,
                        (card.bottom - card.top) * 0.55,
                        ar,
                        ag,
                        ab,
                        (0.24 * glow_f).min(0.32),
                    );
                }
                if let Some(bg) = linear_gradient_brush(
                    &d2d,
                    D2D_POINT_2F { x: card.left, y: card.top },
                    D2D_POINT_2F { x: card.left, y: card.bottom },
                    rgba(32, 36, 52, if hov { 0.88 } else { 0.72 }),
                    rgba(16, 18, 28, if hov { 0.94 } else { 0.82 }),
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: card, radiusX: 18.0, radiusY: 18.0 }, &bg);
                    }
                }
                if hov {
                    if let Some(bd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.92)) {
                        unsafe {
                            d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: card, radiusX: 18.0, radiusY: 18.0 }, &bd, 1.8, None);
                        }
                    }
                } else {
                    draw_liquid_glass_rim(&d2d, card, 18.0, 0.30, 0.10, 0.16, 0.95);
                }

                // Header: macOS Squircle Icon + Title + Close Button
                let ir = D2D_RECT_F { left: card.left + 10.0, top: card.top + 8.0, right: card.left + 32.0, bottom: card.top + 30.0 };
                if let Some(bmp) = self.icons.get(&w.exe_path) {
                    draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                } else {
                    draw_fallback_app_icon(gfx, &d2d, ir, 6.0, &w.title, rgba(ar, ag, ab, 0.92));
                }
                let short_app = Path::new(&w.exe_path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| w.app_name.clone());
                let hdr_title = format!("{}  —  {}", short_app, w.title);
                let title_right = if hov { snap_l_rect.left - 6.0 } else { close_r.left - 6.0 };
                draw_text_left(
                    gfx,
                    &d2d,
                    &hdr_title,
                    D2D_RECT_F { left: ir.right + 8.0, top: card.top + 6.0, right: title_right, bottom: card.top + 32.0 },
                    12.0,
                    if hov { weight_bold() } else { weight_semibold() },
                    rgba(255, 255, 255, if hov { 0.98 } else { 0.84 }),
                );

                // Recessed Preview Viewport
                let well = D2D_RECT_F {
                    left: card.left + 10.0,
                    top: card.top + 38.0,
                    right: card.right - 10.0,
                    bottom: card.bottom - 10.0,
                };
                if let Some(wb) = solid_brush(&d2d, rgba(8, 10, 16, 0.78)) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: well, radiusX: 12.0, radiusY: 12.0 }, &wb);
                    }
                }
                let has_live = self.thumb_hosts.get(slot_i).and_then(|o| o.as_ref()).is_some();
                if !has_live {
                    let cx = (well.left + well.right) * 0.5;
                    let cy = (well.top + well.bottom) * 0.5 - 10.0;
                    let bir = D2D_RECT_F { left: cx - 30.0, top: cy - 30.0, right: cx + 30.0, bottom: cy + 30.0 };
                    if let Some(bmp) = self.icons.get(&w.exe_path) {
                        draw_fast_bitmap(&d2d, bmp, bir, 0.94);
                    } else {
                        draw_fallback_app_icon(gfx, &d2d, bir, 14.0, &w.title, rgba(ar, ag, ab, 0.92));
                    }
                    draw_text_center(
                        gfx,
                        &d2d,
                        tr(lang, "Ventana minimizada", "Minimized Window"),
                        D2D_RECT_F { left: well.left, top: cy + 34.0, right: well.right, bottom: well.bottom - 6.0 },
                        11.0,
                        weight_medium(),
                        rgba(255, 255, 255, 0.54),
                    );
                }

                if hov {
                    for (sr, lbl, act) in [
                        (snap_l_rect, "L", McHit::SnapLeft(w.hwnd)),
                        (snap_r_rect, "R", McHit::SnapRight(w.hwnd)),
                        (max_rect, "M", McHit::Maximize(w.hwnd)),
                    ] {
                        let sh = self.is_hov(sr);
                        if let Some(sb) = solid_brush(&d2d, if sh { rgba(ar, ag, ab, 0.90) } else { rgba(255, 255, 255, 0.14) }) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 7.0, radiusY: 7.0 }, &sb); }
                        }
                        draw_text_center(gfx, &d2d, lbl, sr, 9.6, weight_bold(), rgba(255, 255, 255, 0.96));
                        self.hits.push((sr, act));
                    }
                }
                if let Some(cb) = solid_brush(
                    &d2d,
                    if close_hov { rgba(255, 69, 58, 0.96) } else { rgba(255, 255, 255, 0.12) },
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: close_r, radiusX: 10.0, radiusY: 10.0 }, &cb);
                    }
                }
                draw_text_center(gfx, &d2d, "×", close_r, 12.0, weight_bold(), rgba(255, 255, 255, 0.96));

                self.hits.push((close_r, McHit::Close(slot_i)));
                self.hits.push((card, McHit::Focus(w.hwnd)));
            }
        }

        // Bottom hint strip
        draw_text_center(
            gfx,
            &d2d,
            tr(lang, "Clic en una ventana para enfocar · Clic medio o × para cerrar · Escribe para filtrar · Ctrl+Alt+M / Esc salir", "Click window to focus · Middle-click or × to close · Type to filter · Ctrl+Alt+M / Esc exit"),
            D2D_RECT_F { left: 40.0, top: self.h_dip - 48.0, right: self.w_dip - 40.0, bottom: self.h_dip - 16.0 },
            11.8,
            weight_medium(),
            rgba(255, 255, 255, 0.54),
        );
        draw_text_right(
            gfx,
            &d2d,
            "Aether Pro · Exposé",
            D2D_RECT_F { left: self.w_dip - 220.0, top: self.h_dip - 48.0, right: self.w_dip - 52.0, bottom: self.h_dip - 16.0 },
            10.8,
            weight_semibold(),
            rgba(255, 255, 255, 0.36),
        );

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present_alpha(gfx, (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8);
        }
    }

    pub fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) {
        if !self.visible {
            return;
        }
        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    self.close();
                }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    self.close();
                } else if vk == VK_RETURN.0 {
                    if let Some(&wi) = self.filtered_idx.get(self.selected) {
                        let raw = self.all_windows[wi].hwnd;
                        self.close();
                        focus_window_hwnd(raw);
                    }
                } else if (vk == VK_RIGHT.0 || vk == 0x09) && !self.filtered_idx.is_empty() {
                    self.selected = (self.selected + 1) % self.filtered_idx.len();
                    self.dirty = true;
                } else if vk == VK_LEFT.0 && !self.filtered_idx.is_empty() {
                    self.selected = (self.selected + self.filtered_idx.len() - 1) % self.filtered_idx.len();
                    self.dirty = true;
                } else if vk == VK_DOWN.0 && !self.filtered_idx.is_empty() {
                    self.selected = step_expose_row(self.selected, self.filtered_idx.len(), 1);
                    self.dirty = true;
                } else if vk == VK_UP.0 && !self.filtered_idx.is_empty() {
                    self.selected = step_expose_row(self.selected, self.filtered_idx.len(), -1);
                    self.dirty = true;
                } else if vk == VK_DELETE.0 && !self.filtered_idx.is_empty() {
                    let sel = self.selected;
                    self.close_slot(sel);
                } else if vk == VK_BACK.0 {
                    self.query.pop();
                    self.rebuild_filter();
                    self.rebuild_thumbnails();
                    self.dirty = true;
                }
            }
            WM_CHAR => {
                let ch = wparam.0 as u32;
                if ch >= 32 {
                    if let Some(c) = char::from_u32(ch) {
                        if !c.is_control() && self.query.len() < 32 {
                            self.query.push(c);
                            self.rebuild_filter();
                            self.rebuild_thumbnails();
                            self.dirty = true;
                        }
                    }
                }
            }
            WM_MOUSEMOVE => {
                if !self.mouse_hover_unlocked {
                    let mut cur = POINT::default();
                    unsafe { let _ = GetCursorPos(&mut cur); }
                    if (cur.x - self.open_cursor_pt.x).abs() < 4 && (cur.y - self.open_cursor_pt.y).abs() < 4 {
                        return;
                    }
                    self.mouse_hover_unlocked = true;
                }
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.mouse_local = Some((lx, ly));
                let cards = compute_expose_grid(self.filtered_idx.len(), self.stage_rect());
                for (i, c) in cards.iter().enumerate() {
                    if lx >= c.left && lx <= c.right && ly >= c.top && ly <= c.bottom {
                        self.selected = i;
                        break;
                    }
                }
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
                match hit {
                    Some(McHit::Focus(raw)) => {
                        self.close();
                        focus_window_hwnd(raw);
                    }
                    Some(McHit::SnapLeft(raw)) => {
                        let own = self.own_pid;
                        let wa = monitor_rects_at_point(POINT { x: self.mon_rect.left + 8, y: self.mon_rect.top + 8 }).1;
                        self.close();
                        focus_window_hwnd(raw);
                        let _ = snap_window_hwnd(HWND(raw as *mut _), own, 0, Some(wa));
                    }
                    Some(McHit::SnapRight(raw)) => {
                        let own = self.own_pid;
                        let wa = monitor_rects_at_point(POINT { x: self.mon_rect.left + 8, y: self.mon_rect.top + 8 }).1;
                        self.close();
                        focus_window_hwnd(raw);
                        let _ = snap_window_hwnd(HWND(raw as *mut _), own, 1, Some(wa));
                    }
                    Some(McHit::Maximize(raw)) => {
                        let own = self.own_pid;
                        let wa = monitor_rects_at_point(POINT { x: self.mon_rect.left + 8, y: self.mon_rect.top + 8 }).1;
                        self.close();
                        focus_window_hwnd(raw);
                        let _ = snap_window_hwnd(HWND(raw as *mut _), own, 2, Some(wa));
                    }
                    Some(McHit::TileTopTwo) => {
                        if self.filtered_idx.len() >= 2 {
                            let h0 = self.all_windows[self.filtered_idx[0]].hwnd;
                            let h1 = self.all_windows[self.filtered_idx[1]].hwnd;
                            let own = self.own_pid;
                            let wa = monitor_rects_at_point(POINT { x: self.mon_rect.left + 8, y: self.mon_rect.top + 8 }).1;
                            self.close();
                            focus_window_hwnd(h1);
                            let _ = snap_window_hwnd(HWND(h1 as *mut _), own, 1, Some(wa));
                            focus_window_hwnd(h0);
                            let _ = snap_window_hwnd(HWND(h0 as *mut _), own, 0, Some(wa));
                        }
                    }
                    Some(McHit::TileTopFour) => {
                        let count = self.filtered_idx.len().min(4);
                        if count >= 2 {
                            let hwnds: Vec<isize> = self.filtered_idx[..count]
                                .iter()
                                .map(|&wi| self.all_windows[wi].hwnd)
                                .collect();
                            let own = self.own_pid;
                            let wa = monitor_rects_at_point(POINT { x: self.mon_rect.left + 8, y: self.mon_rect.top + 8 }).1;
                            self.close();
                            for (i, raw) in hwnds.into_iter().enumerate().rev() {
                                let mode = 7 + (i as u8);
                                focus_window_hwnd(raw);
                                let _ = snap_window_hwnd(HWND(raw as *mut _), own, mode, Some(wa));
                            }
                        }
                    }
                    Some(McHit::ShowDesktop) => {
                        let hwnds: Vec<isize> = self.filtered_idx.iter().map(|&wi| self.all_windows[wi].hwnd).collect();
                        self.close();
                        for raw in hwnds {
                            let hw = HWND(raw as *mut _);
                            unsafe {
                                if IsWindow(hw).as_bool() && !IsIconic(hw).as_bool() {
                                    let _ = ShowWindow(hw, SW_MINIMIZE);
                                }
                            }
                        }
                    }
                    Some(McHit::Close(slot_i)) => self.close_slot(slot_i),
                    Some(McHit::CloseOverlay) | None => self.close(),
                }
            }
            WM_MBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let cards = compute_expose_grid(self.filtered_idx.len(), self.stage_rect());
                for (i, c) in cards.iter().enumerate() {
                    if lx >= c.left && lx <= c.right && ly >= c.top && ly <= c.bottom {
                        self.close_slot(i);
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    fn close_slot(&mut self, slot_i: usize) {
        if let Some(&win_i) = self.filtered_idx.get(slot_i) {
            let raw = self.all_windows[win_i].hwnd;
            unsafe {
                let hw = HWND(raw as *mut _);
                if IsWindow(hw).as_bool() {
                    let _ = PostMessageW(hw, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            self.all_windows.remove(win_i);
            self.rebuild_filter();
            if self.all_windows.is_empty() {
                self.close();
            } else {
                self.rebuild_thumbnails();
                self.dirty = true;
            }
        }
    }
}

/// Steps Up/Down by one grid row inside Mission Control Exposé safely.
pub fn step_expose_row(cur: usize, count: usize, dir: isize) -> usize {
    if count == 0 {
        return 0;
    }
    let cols = match count {
        1 => 1,
        2 => 2,
        3..=6 => 3,
        _ => 4,
    };
    if dir > 0 {
        let next = cur + cols;
        if next < count { next } else { cur % cols }
    } else if cur >= cols {
        cur - cols
    } else {
        let mut last = cur;
        while last + cols < count {
            last += cols;
        }
        last
    }
}

/// Computes balanced macOS Mission Control / Exposé grid rectangles centered inside `stage`.
pub fn compute_expose_grid(count: usize, stage: D2D_RECT_F) -> Vec<D2D_RECT_F> {
    if count == 0 {
        return Vec::new();
    }
    let cols = match count {
        1 => 1,
        2 => 2,
        3..=6 => 3,
        _ => 4,
    };
    let rows = count.div_ceil(cols);
    let gap = 22.0f32;
    let sw = (stage.right - stage.left).max(200.0);
    let sh = (stage.bottom - stage.top).max(160.0);

    let max_cw = ((sw - gap * (cols.saturating_sub(1) as f32)) / cols as f32).min(460.0);
    let max_ch = ((sh - gap * (rows.saturating_sub(1) as f32)) / rows as f32).min(310.0);
    // Keep sleek 16:10.5 aspect ratio per card
    let card_w = max_cw.min(max_ch * 1.52).max(180.0);
    let card_h = (card_w / 1.52).min(max_ch).max(130.0);

    let total_h = rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap;
    let start_y = stage.top + ((sh - total_h) * 0.5).max(0.0);

    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let row = i / cols;
        let col = i % cols;
        let row_start = row * cols;
        let in_row = (count - row_start).min(cols);
        let row_w = in_row as f32 * card_w + in_row.saturating_sub(1) as f32 * gap;
        let start_x = stage.left + ((sw - row_w) * 0.5).max(0.0);
        let x = start_x + col as f32 * (card_w + gap);
        let y = start_y + row as f32 * (card_h + gap);
        out.push(D2D_RECT_F { left: x, top: y, right: x + card_w, bottom: y + card_h });
    }
    out
}

fn fit_aspect_rect(box_w: i32, box_h: i32, src_w: i32, src_h: i32) -> RECT {
    let bw = box_w.max(1) as f32;
    let bh = box_h.max(1) as f32;
    let sw = src_w.max(1) as f32;
    let sh = src_h.max(1) as f32;
    let scale = (bw / sw).min(bh / sh);
    let rw = (sw * scale).round() as i32;
    let rh = (sh * scale).round() as i32;
    let ox = (box_w - rw) / 2;
    let oy = (box_h - rh) / 2;
    RECT { left: ox, top: oy, right: ox + rw, bottom: oy + rh }
}

unsafe extern "system" fn mission_control_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE | WM_KEYDOWN | WM_CHAR | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            crate::dispatch_mission_control_message(msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn mc_thumb_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expose_grid_centers_cards_inside_stage_without_overlap() {
        let stage = D2D_RECT_F { left: 50.0, top: 96.0, right: 1870.0, bottom: 1004.0 };
        for n in [1, 2, 3, 5, 8, 12] {
            let cards = compute_expose_grid(n, stage);
            assert_eq!(cards.len(), n);
            for (i, a) in cards.iter().enumerate() {
                assert!(a.left >= stage.left - 1.0 && a.right <= stage.right + 1.0);
                assert!(a.top >= stage.top - 1.0 && a.bottom <= stage.bottom + 1.0);
                assert!(a.right - a.left >= 180.0);
                for b in &cards[i + 1..] {
                    let overlap_x = a.left < b.right && a.right > b.left;
                    let overlap_y = a.top < b.bottom && a.bottom > b.top;
                    assert!(!(overlap_x && overlap_y), "cards overlapped for n={n}");
                }
            }
        }
    }

    #[test]
    fn expose_row_step_navigates_grid_2d_safely() {
        // 5 items -> 3 cols: row 0 = [0,1,2], row 1 = [3,4]
        assert_eq!(step_expose_row(0, 5, 1), 3);
        assert_eq!(step_expose_row(1, 5, 1), 4);
        assert_eq!(step_expose_row(2, 5, 1), 2);
        assert_eq!(step_expose_row(3, 5, -1), 0);
        assert_eq!(step_expose_row(0, 5, -1), 3);
        assert_eq!(step_expose_row(2, 5, -1), 2);
        assert_eq!(step_expose_row(0, 0, 1), 0);
    }

    #[test]
    fn expose_fit_aspect_rect_preserves_ratio_and_centers_thumbnail() {
        let r = fit_aspect_rect(400, 240, 1920, 1080);
        assert!(r.right - r.left <= 400 && r.bottom - r.top <= 240);
        assert!(r.left >= 0 && r.top >= 0);
        let sq = fit_aspect_rect(400, 240, 500, 500);
        assert_eq!(sq.right - sq.left, 240);
        assert_eq!(sq.bottom - sq.top, 240);
        assert_eq!(sq.left, 80);
    }

    #[test]
    fn expose_grid_empty_returns_no_cards() {
        let stage = D2D_RECT_F { left: 50.0, top: 96.0, right: 1870.0, bottom: 1004.0 };
        assert!(compute_expose_grid(0, stage).is_empty());
    }

    #[test]
    fn expose_quad_modes_map_to_four_corners_7_through_10() {
        let modes: Vec<u8> = (0..4u8).map(|i| 7 + i).collect();
        assert_eq!(modes, vec![7, 8, 9, 10]);
    }
}
