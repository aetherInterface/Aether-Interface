//! Floating macOS 26 Tahoe / Yadokari Multi-Window Live GPU Fan-Out Carousel (`pick it.`)!
//! Displays up to 4 detached macOS-framed live `DwmRegisterThumbnail` window cards fanning out
//! side-by-side right above any hovered running Dock icon — each with clickable macOS `● ● ●`
//! traffic lights (Close / Minimize / Maximize), centered title, real blurred glass chrome,
//! and 240 Hz spring hover elevation lift!

use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, CreateSolidBrush, SetWindowRgn};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsIconic, IsWindow, LoadCursorW,
    PostMessageW, RegisterClassExW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST,
    IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_SHOWNOACTIVATE, WM_CLOSE,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig};
use crate::gfx::{
    d2d_bitmap_from_pbgra, draw_liquid_glass_rim, draw_soft_shadow, draw_text_center, rgba,
    solid_brush, weight_medium, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::liquid_glass::{
    capture_screen_region_blurred, draw_liquid_glass_capsule, map_window_backdrop_src,
};
use crate::shell::{
    focus_window_hwnd, get_dpi_scale, get_monitor_rect_for_point, get_window_title_short,
    snap_window_hwnd,
};
use crate::spring::{Spring1D, SpringConfig};

const PREVIEW_CLASS: &str = "AetherDockHoverPreviewWnd";
const PREVIEW_THUMB_CLASS: &str = "AetherDockHoverThumbHostWnd";
const CARD_W: f32 = 224.0;
const CARD_H: f32 = 152.0;
const TITLEBAR_H: f32 = 26.0;
const CARD_GAP: f32 = 14.0;
const SHADOW_PAD: f32 = 18.0;
const LIFT_HEADROOM: f32 = 10.0;
const MAX_PREVIEW_CARDS: usize = 4;

#[derive(Debug, Clone)]
enum PreviewHit {
    Focus(isize),
    Maximize(isize),
    Minimize(isize),
    Close(usize),
}

struct DockThumbHost {
    host_hwnd: HWND,
    thumb_handle: isize,
    last_y: i32,
}

pub struct DockHoverPreview {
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
    closing: bool,
    pub dirty: bool,
    alpha_spring: Spring1D,
    slide_spring: Spring1D,
    card_lifts: [f32; MAX_PREVIEW_CARDS],
    card_vels: [f32; MAX_PREVIEW_CARDS],
    lifts_moving: bool,
    last_anim: Instant,

    app_id: String,
    app_name: String,
    items: Vec<(isize, String)>,
    thumb_hosts: Vec<Option<DockThumbHost>>,
    mouse_local: Option<(f32, f32)>,
    hits: Vec<(D2D_RECT_F, PreviewHit)>,

    pending_app: Option<(String, Instant)>,
    leave_since: Option<Instant>,
}

impl DockHoverPreview {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(PREVIEW_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(dock_preview_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let tcls = wide(PREVIEW_THUMB_CLASS);
            let dark_bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00161210));
            let twc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(dock_preview_thumb_wnd_proc),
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
                100,
                100,
                260,
                190,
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
                win_x: 100,
                win_y: 100,
                w_dip: 260.0,
                h_dip: 190.0,
                w_px: 260,
                h_px: 190,
                visible: false,
                closing: false,
                dirty: false,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(14.0),
                card_lifts: [0.0; MAX_PREVIEW_CARDS],
                card_vels: [0.0; MAX_PREVIEW_CARDS],
                lifts_moving: false,
                last_anim: Instant::now(),
                app_id: String::new(),
                app_name: String::new(),
                items: Vec::new(),
                thumb_hosts: Vec::new(),
                mouse_local: None,
                hits: Vec::new(),
                pending_app: None,
                leave_since: None,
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
        if !self.visible {
            return false;
        }
        let cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        self.closing
            || self.alpha_spring.is_moving(SpringConfig::SCALAR_FAST)
            || self.slide_spring.is_moving(cfg)
            || self.lifts_moving
    }

    pub fn close(&mut self) {
        self.pending_app = None;
        self.leave_since = None;
        if !self.visible || self.closing {
            return;
        }
        self.destroy_thumbs();
        self.mouse_local = None;
        if self.surface.is_some() {
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.slide_spring.set_target(12.0);
            self.last_anim = Instant::now();
        } else {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.visible = false;
        self.closing = false;
        self.app_id.clear();
        self.items.clear();
        self.hits.clear();
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        // V7 Velocity: keep DCompSurface resident in RAM so Dock hover previews appear with 0 ms stall!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn destroy_thumbs(&mut self) {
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

    #[allow(clippy::too_many_arguments)]
    pub fn update_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        hovered_anchor: Option<(String, String, Vec<isize>, i32, i32)>,
        blocked: bool,
    ) {
        if !cfg.dock_hover_previews || blocked {
            if self.visible {
                self.close();
            } else {
                self.pending_app = None;
            }
            return;
        }

        let now = Instant::now();
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }

        let cursor_in_preview = self.visible
            && pt.x >= self.win_x - 8
            && pt.x <= self.win_x + self.w_px as i32 + 8
            && pt.y >= self.win_y - 8
            && pt.y <= self.win_y + self.h_px as i32 + 34;

        if let Some((id, name, hwnds, anchor_cx, anchor_top_y)) = hovered_anchor {
            self.leave_since = None;
            if self.visible && !self.closing && self.app_id == id {
                // Keep active
            } else if self.visible {
                self.open_for_app(cfg, id, name, hwnds, anchor_cx, anchor_top_y);
            } else {
                match &self.pending_app {
                    Some((pid, since)) if *pid == id => {
                        if now.duration_since(*since) >= Duration::from_millis(260) {
                            self.open_for_app(cfg, id, name, hwnds, anchor_cx, anchor_top_y);
                        }
                    }
                    _ => {
                        self.pending_app = Some((id, now));
                    }
                }
            }
        } else {
            self.pending_app = None;
            if self.visible {
                if cursor_in_preview {
                    self.leave_since = None;
                } else {
                    match self.leave_since {
                        None => self.leave_since = Some(now),
                        Some(t) if now.duration_since(t) >= Duration::from_millis(240) => {
                            self.close();
                            return;
                        }
                        _ => {}
                    }
                }
            }
        }

        if !self.visible {
            return;
        }

        if cursor_in_preview {
            let lx = (pt.x - self.win_x) as f32 / self.dpi_scale;
            let ly = (pt.y - self.win_y) as f32 / self.dpi_scale;
            let next = Some((lx, ly));
            if next != self.mouse_local {
                self.mouse_local = next;
                self.dirty = true;
            }
        } else if self.mouse_local.is_some() {
            self.mouse_local = None;
            self.dirty = true;
        }

        let dt = crate::motion::frame_dt();
        self.last_anim = now;
        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        let a_m = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_m = self.slide_spring.step(dt, slide_cfg);
        let win_moved = a_m || y_m;

        if self.closing {
            let a = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            let dy = self.win_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            if a <= 5 || !win_moved {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.win_x, dy, a);
            }
            return;
        }

        let mut lifts_moved = false;
        for i in 0..self.items.len().min(MAX_PREVIEW_CARDS) {
            let base = self.base_card_rect(i);
            let hov = self
                .mouse_local
                .map(|(mx, my)| mx >= base.left && mx <= base.right && my >= base.top - 8.0 && my <= base.bottom)
                .unwrap_or(false);
            let tgt = if hov { -6.5f32 } else { 0.0f32 };
            let mut sp = Spring1D {
                pos: self.card_lifts[i],
                vel: self.card_vels[i],
                target: tgt,
            };
            if sp.step(dt, SpringConfig::TACTILE_ORB) {
                self.card_lifts[i] = sp.pos;
                self.card_vels[i] = sp.vel;
                self.dirty = true;
            }
            if sp.is_moving(SpringConfig::TACTILE_ORB) {
                lifts_moved = true;
            }
        }
        self.lifts_moving = lifts_moved;

        if win_moved || lifts_moved {
            self.sync_thumb_positions();
        }

        if !self.dirty {
            if win_moved {
                if let Some(s) = self.surface.as_ref() {
                    let dy = self.win_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
                    s.present_cached_pos_alpha(
                        self.win_x,
                        dy,
                        (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8,
                    );
                }
            }
            return;
        }
        self.dirty = false;
        self.render(gfx, cfg);
    }

    fn open_for_app(
        &mut self,
        cfg: &AppConfig,
        id: String,
        name: String,
        hwnds: Vec<isize>,
        anchor_cx: i32,
        anchor_top_y: i32,
    ) {
        let mut live_items = Vec::new();
        for raw in hwnds.into_iter().take(MAX_PREVIEW_CARDS) {
            let hw = HWND(raw as *mut _);
            if unsafe { IsWindow(hw).as_bool() } {
                let title = get_window_title_short(raw);
                let clean = if title.is_empty() { name.clone() } else { title };
                live_items.push((raw, clean));
            }
        }
        if live_items.is_empty() {
            self.close();
            return;
        }

        self.app_id = id;
        self.app_name = name;
        self.items = live_items;
        self.visible = true;
        self.closing = false;
        self.alpha_spring.snap(0.10);
        self.alpha_spring.set_target(1.0);
        self.slide_spring.snap(14.0);
        self.slide_spring.set_target(0.0);
        self.card_lifts = [0.0; MAX_PREVIEW_CARDS];
        self.card_vels = [0.0; MAX_PREVIEW_CARDS];
        self.last_anim = Instant::now();
        self.mouse_local = None;
        self.backdrop_bmp = None;

        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        let count = self.items.len();
        let cards_w = count as f32 * CARD_W + count.saturating_sub(1) as f32 * CARD_GAP;
        self.w_dip = cards_w + SHADOW_PAD * 2.0;
        self.h_dip = CARD_H + LIFT_HEADROOM + SHADOW_PAD * 2.0;
        let w_px = (self.w_dip * dpi).round() as u32;
        let h_px = (self.h_dip * dpi).round() as u32;

        let mon = get_monitor_rect_for_point(POINT { x: anchor_cx, y: anchor_top_y });
        let win_x = (anchor_cx - (w_px as i32) / 2)
            .clamp(mon.left + 6, (mon.right - w_px as i32 - 6).max(mon.left + 6));
        let win_y = (anchor_top_y - h_px as i32 + (10.0 * dpi).round() as i32).max(mon.top + 38);

        self.win_x = win_x;
        self.win_y = win_y;
        self.w_px = w_px;
        self.h_px = h_px;

        // Skip CPU BitBlt screen capture when live GPU HostBackdropBrush is active (0.0 ms open!)
        let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
        self.backdrop_pixels = if live_bg {
            None
        } else {
            capture_screen_region_blurred(
                RECT {
                    left: win_x,
                    top: win_y,
                    right: win_x + w_px as i32,
                    bottom: win_y + h_px as i32,
                },
                cfg.glass_blur,
            )
        };

        if let Some(s) = self.surface.as_mut() {
            let _ = s.resize_if_needed(w_px, h_px, dpi);
            s.start_compositor_scale_spring(0.95, 1.0);
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                win_x,
                win_y + (self.slide_spring.pos * dpi).round() as i32,
                w_px as i32,
                h_px as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.rebuild_thumbnails();
        self.dirty = true;
    }

    fn base_card_rect(&self, idx: usize) -> D2D_RECT_F {
        let x = SHADOW_PAD + idx as f32 * (CARD_W + CARD_GAP);
        let y = SHADOW_PAD + LIFT_HEADROOM;
        D2D_RECT_F { left: x, top: y, right: x + CARD_W, bottom: y + CARD_H }
    }

    fn card_rect(&self, idx: usize) -> D2D_RECT_F {
        let b = self.base_card_rect(idx);
        let lift = self.card_lifts.get(idx).copied().unwrap_or(0.0);
        D2D_RECT_F {
            left: b.left,
            top: b.top + lift,
            right: b.right,
            bottom: b.bottom + lift,
        }
    }

    fn thumb_slot_rect(&self, idx: usize) -> D2D_RECT_F {
        let cr = self.card_rect(idx);
        D2D_RECT_F {
            left: cr.left + 4.0,
            top: cr.top + TITLEBAR_H + 1.0,
            right: cr.right - 4.0,
            bottom: cr.bottom - 4.0,
        }
    }

    fn sync_thumb_positions(&mut self) {
        let dpi = self.dpi_scale;
        let slide_px = (self.slide_spring.pos * dpi).round() as i32;
        for i in 0..self.thumb_hosts.len() {
            let slot = self.thumb_slot_rect(i);
            let sx = self.win_x + (slot.left * dpi).round() as i32;
            let sy = self.win_y + slide_px + (slot.top * dpi).round() as i32;
            if let Some(th) = self.thumb_hosts[i].as_mut() {
                if th.last_y != sy {
                    th.last_y = sy;
                    unsafe {
                        let _ = SetWindowPos(
                            th.host_hwnd,
                            HWND_TOPMOST,
                            sx,
                            sy,
                            0,
                            0,
                            SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
                        );
                    }
                }
            }
        }
    }

    fn rebuild_thumbnails(&mut self) {
        self.destroy_thumbs();
        if !self.visible {
            return;
        }
        let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
            return;
        };
        let tcls = wide(PREVIEW_THUMB_CLASS);
        let dpi = self.dpi_scale;
        let slide_px = (self.slide_spring.pos * dpi).round() as i32;

        for (i, (raw_hwnd, _)) in self.items.iter().enumerate() {
            let src_hwnd = HWND(*raw_hwnd as *mut _);
            let ok_src = unsafe { IsWindow(src_hwnd).as_bool() && !IsIconic(src_hwnd).as_bool() };
            if !ok_src {
                self.thumb_hosts.push(None);
                continue;
            }
            let slot = self.thumb_slot_rect(i);
            let sx = self.win_x + (slot.left * dpi).round() as i32;
            let sy = self.win_y + slide_px + (slot.top * dpi).round() as i32;
            let sw = ((slot.right - slot.left) * dpi).round().max(16.0) as i32;
            let sh = ((slot.bottom - slot.top) * dpi).round().max(16.0) as i32;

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

                let rad_px = (10.0 * dpi).round() as i32;
                let rgn = CreateRoundRectRgn(0, 0, sw + 1, sh + 1, rad_px * 2, rad_px * 2);
                if !rgn.is_invalid() {
                    let _ = SetWindowRgn(host_hwnd, rgn, true);
                }

                if let Ok(thumb_id) = DwmRegisterThumbnail(host_hwnd, src_hwnd) {
                    let src_sz = DwmQueryThumbnailSourceSize(thumb_id).unwrap_or(SIZE { cx: sw, cy: sh });
                    let dst = fit_aspect(sw, sh, src_sz.cx.max(1), src_sz.cy.max(1));
                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION
                            | DWM_TNP_VISIBLE
                            | DWM_TNP_OPACITY
                            | DWM_TNP_SOURCECLIENTAREAONLY,
                        rcDestination: dst,
                        rcSource: RECT::default(),
                        opacity: 250,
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
                        self.thumb_hosts.push(Some(DockThumbHost {
                            host_hwnd,
                            thumb_handle: thumb_id,
                            last_y: sy,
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

    fn render(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        self.hits.clear();
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }
        if self.backdrop_bmp.is_none() {
            if let (Some(s), Some((bw, bh, px))) = (self.surface.as_ref(), self.backdrop_pixels.as_ref()) {
                self.backdrop_bmp = d2d_bitmap_from_pbgra(gfx, &s.d2d, *bw, *bh, px);
            }
        }
        let strip_r = if !self.items.is_empty() {
            let first = self.base_card_rect(0);
            let last = self.base_card_rect(self.items.len() - 1);
            D2D_RECT_F {
                left: first.left,
                top: first.top,
                right: last.right,
                bottom: last.bottom,
            }
        } else {
            D2D_RECT_F::default()
        };
        let d2d = {
            let s = self.surface.as_ref().unwrap();
            if s.has_live_backdrop() {
                s.set_live_backdrop(strip_r, 14.0, !self.items.is_empty());
            }
            s.begin_draw()
        };

        let lang = cfg.language;
        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let light = cfg.is_light_mode();
        let fg = if light { rgba(18, 22, 32, 0.94) } else { rgba(255, 255, 255, 0.94) };
        let fg_sub = if light { rgba(18, 22, 32, 0.56) } else { rgba(255, 255, 255, 0.54) };
        let bmp_dims = self.backdrop_pixels.as_ref().map(|(w, h, _)| (*w as f32, *h as f32));

        // Detached floating macOS-framed window cards fanning out cleanly above the Dock icon!
        for (i, (raw_hwnd, title)) in self.items.iter().enumerate() {
            let cr = self.card_rect(i);
            let hov = self.is_hov(cr);

            let bd_opt = self.backdrop_bmp.as_ref().zip(bmp_dims).map(|(bmp, (bw, bh))| {
                (bmp, map_window_backdrop_src(cr, self.w_dip, self.h_dip, bw, bh))
            });

            draw_soft_shadow(&d2d, cr, 14.0, if hov { 14.0 } else { 9.0 }, if hov { 7.0 } else { 4.5 }, 0.48);
            draw_liquid_glass_capsule(
                gfx,
                &d2d,
                bd_opt,
                cr,
                14.0,
                (cfg.glass_opacity + 0.24).min(0.86),
                light,
                accent,
                None,
                hov,
            );

            // Luminous accent focus ring when hovering a window card
            if hov {
                if let Some(bd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.88)) {
                    unsafe {
                        d2d.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: cr, radiusX: 14.0, radiusY: 14.0 },
                            &bd,
                            1.5,
                            None,
                        );
                    }
                }
            } else {
                draw_liquid_glass_rim(&d2d, cr, 14.0, 0.44, 0.14, 0.24, 1.0);
            }

            // Authentic macOS Traffic Lights (`● ● ●`: Red Close · Yellow Minimize · Green Maximize!)
            let tcy = cr.top + TITLEBAR_H * 0.5;
            let red_c = (cr.left + 14.0, tcy);
            let yel_c = (cr.left + 29.0, tcy);
            let grn_c = (cr.left + 44.0, tcy);
            for ((cx, cy), col, hit) in [
                (red_c, rgba(255, 95, 87, 0.98), PreviewHit::Close(i)),
                (yel_c, rgba(254, 188, 46, 0.98), PreviewHit::Minimize(*raw_hwnd)),
                (grn_c, rgba(40, 200, 64, 0.98), PreviewHit::Maximize(*raw_hwnd)),
            ] {
                let tr_hit = D2D_RECT_F { left: cx - 6.5, top: cy - 6.5, right: cx + 6.5, bottom: cy + 6.5 };
                let r = if self.is_hov(tr_hit) { 5.4 } else { 4.7 };
                if let Some(tb) = solid_brush(&d2d, col) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r }, &tb);
                    }
                }
                self.hits.push((tr_hit, hit));
            }

            // Centered macOS Window Title in Titlebar
            draw_text_center(
                gfx,
                &d2d,
                title,
                D2D_RECT_F {
                    left: cr.left + 56.0,
                    top: cr.top + 2.0,
                    right: cr.right - 10.0,
                    bottom: cr.top + TITLEBAR_H,
                },
                10.8,
                weight_semibold(),
                fg,
            );

            // Recessed preview well behind live DWM thumbnail
            let slot = self.thumb_slot_rect(i);
            if let Some(wb) = solid_brush(&d2d, rgba(8, 10, 16, 0.78)) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: slot, radiusX: 10.0, radiusY: 10.0 }, &wb);
                }
            }
            let has_live = self.thumb_hosts.get(i).and_then(|o| o.as_ref()).is_some();
            if !has_live {
                draw_text_center(
                    gfx,
                    &d2d,
                    tr(lang, "Ventana minimizada", "Minimized window"),
                    slot,
                    10.4,
                    weight_medium(),
                    fg_sub,
                );
            }

            self.hits.push((cr, PreviewHit::Focus(*raw_hwnd)));
        }

        if let Some(s) = self.surface.as_ref() {
            let dy = self.win_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            s.end_draw_and_present_pos_alpha(
                self.win_x,
                dy,
                (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8,
            );
        }
    }

    pub fn handle_message(&mut self, msg: u32, lparam: LPARAM) {
        if !self.visible {
            return;
        }
        let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
        let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
        match msg {
            WM_MOUSEMOVE => {
                self.mouse_local = Some((lx, ly));
                self.dirty = true;
            }
            WM_LBUTTONDOWN => {
                let hit = self
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| h.clone());
                if let Some(act) = hit {
                    match act {
                        PreviewHit::Focus(raw) => {
                            self.close();
                            focus_window_hwnd(raw);
                        }
                        PreviewHit::Maximize(raw) => {
                            let own = unsafe { GetCurrentProcessId() };
                            self.close();
                            focus_window_hwnd(raw);
                            let _ = snap_window_hwnd(HWND(raw as *mut _), own, 2, None);
                        }
                        PreviewHit::Minimize(raw) => {
                            unsafe {
                                let hw = HWND(raw as *mut _);
                                if IsWindow(hw).as_bool() {
                                    let _ = ShowWindow(hw, SW_MINIMIZE);
                                }
                            }
                            self.rebuild_thumbnails();
                            self.dirty = true;
                        }
                        PreviewHit::Close(idx) => {
                            if let Some(raw) = self.items.get(idx).map(|(r, _)| *r) {
                                unsafe {
                                    let hw = HWND(raw as *mut _);
                                    if IsWindow(hw).as_bool() {
                                        let _ = PostMessageW(hw, WM_CLOSE, WPARAM(0), LPARAM(0));
                                    }
                                }
                                self.items.remove(idx);
                                if self.items.is_empty() {
                                    self.close();
                                } else {
                                    self.rebuild_thumbnails();
                                    self.dirty = true;
                                }
                            }
                        }
                    }
                }
            }
            WM_MBUTTONDOWN => {
                for i in 0..self.items.len() {
                    let cr = self.card_rect(i);
                    if lx >= cr.left && lx <= cr.right && ly >= cr.top && ly <= cr.bottom {
                        let raw = self.items[i].0;
                        unsafe {
                            let hw = HWND(raw as *mut _);
                            if IsWindow(hw).as_bool() {
                                let _ = PostMessageW(hw, WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                        }
                        self.items.remove(i);
                        if self.items.is_empty() {
                            self.close();
                        } else {
                            self.rebuild_thumbnails();
                            self.dirty = true;
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

fn fit_aspect(box_w: i32, box_h: i32, src_w: i32, src_h: i32) -> RECT {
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

unsafe extern "system" fn dock_preview_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            crate::dispatch_dock_preview_message(msg, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn dock_preview_thumb_wnd_proc(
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
    fn fit_aspect_preserves_widescreen_and_portrait_ratios() {
        let wide = fit_aspect(180, 100, 1920, 1080);
        assert_eq!(wide.right - wide.left, 178);
        assert_eq!(wide.bottom - wide.top, 100);
        assert!(wide.left >= 0 && wide.right <= 180);

        let tall = fit_aspect(180, 100, 600, 1200);
        assert_eq!(tall.bottom - tall.top, 100);
        assert_eq!(tall.right - tall.left, 50);
        assert_eq!(tall.left, 65);
    }

    #[test]
    fn fit_aspect_handles_zero_and_negative_dimensions_safely() {
        let r = fit_aspect(100, 80, 0, -10);
        assert!(r.right > r.left && r.bottom > r.top);
    }
}
