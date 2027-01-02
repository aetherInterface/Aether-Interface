use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetForegroundWindow, GetWindowRect, IsWindow,
    RegisterClassExW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig, Language};
use crate::gfx::{
    d2d_bitmap_from_pbgra, draw_ios26_liquid_glass_panel, draw_liquid_glass_rim, draw_text_center,
    rgba, solid_brush, weight_bold, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::liquid_glass::{
    capture_screen_region_blurred, draw_liquid_glass_capsule, map_window_backdrop_src,
};
use crate::shell::{
    compute_snap_rect, get_dpi_scale, is_snappable_window, monitor_rects_at_point, snap_window_hwnd,
};
use crate::snap_preview::SnapGhostOverlay;
use crate::spring::{Spring1D, SpringConfig};

const SNAP_ZONES_CLASS: &str = "AetherSnapZonesBar26Wnd";
const BAR_W: f32 = 668.0;
const BAR_H: f32 = 84.0;
const SHADOW_PAD: f32 = 16.0;

#[derive(Debug, Clone, Copy)]
struct ZoneHit {
    rect: D2D_RECT_F,
    mode: u8,
}

/// Visual Apple macOS 26 Tahoe Drag-to-Top Liquid Glass Window Snapping Bar!
/// - Zero global mouse hooks, 0.00 MB RAM when idle!
/// - Detects genuine window drags (left button held + foreground window moved >= 6px with constant size).
/// - When the user drags a window near the top of ANY monitor, smoothly drops a 240 Hz Liquid Glass
///   tiling bar offering 7 instant layouts (Left/Right Half, Maximize, Studio Center, and 3-Column Thirds).
/// - Hovering any layout previews the exact destination rectangle via `SnapGhostOverlay`; releasing snaps!
pub struct SnapZonesBar {
    hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<ID2D1Bitmap>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    anchor_x: i32,
    anchor_y: i32,
    target_mon: RECT,
    target_wa: RECT,

    pub visible: bool,
    closing: bool,
    demo_until: Option<Instant>,
    alpha_spring: Spring1D,
    slide_spring: Spring1D,
    last_anim: Instant,
    dirty: bool,

    // Zero-hook drag detector state
    prev_lbtn: bool,
    drag_candidate: Option<(HWND, RECT)>,
    dragging_hwnd: Option<HWND>,
    hovered_mode: Option<u8>,
    zones: Vec<ZoneHit>,
}

impl SnapZonesBar {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(SNAP_ZONES_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(snap_zones_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                ),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                (BAR_W + SHADOW_PAD * 2.0) as i32,
                (BAR_H + SHADOW_PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let _ = ShowWindow(hwnd, SW_HIDE);
            let dpi = get_dpi_scale(hwnd);
            let zero = RECT::default();

            Ok(Self {
                hwnd,
                surface: None,
                backdrop_pixels: None,
                backdrop_bmp: None,
                dpi_scale: dpi,
                w_px: ((BAR_W + SHADOW_PAD * 2.0) * dpi).round() as u32,
                h_px: ((BAR_H + SHADOW_PAD * 2.0) * dpi).round() as u32,
                anchor_x: 0,
                anchor_y: 0,
                target_mon: zero,
                target_wa: zero,
                visible: false,
                closing: false,
                demo_until: None,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(-18.0),
                last_anim: Instant::now(),
                dirty: false,
                prev_lbtn: false,
                drag_candidate: None,
                dragging_hwnd: None,
                hovered_mode: None,
                zones: Vec::new(),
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
    }

    /// Shows a short interactive demo preview of the Snap Zones bar (used for QA & discovery).
    pub fn show_demo(&mut self, cfg: &AppConfig) {
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let (mon, wa) = monitor_rects_at_point(pt);
        self.open_on_monitor(mon, wa, cfg);
        self.hovered_mode = Some(0);
        self.demo_until = Some(Instant::now() + Duration::from_millis(2400));
        self.dirty = true;
    }

    fn open_on_monitor(&mut self, mon: RECT, wa: RECT, cfg: &AppConfig) {
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.w_px = ((BAR_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
        self.h_px = ((BAR_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
        self.target_mon = mon;
        self.target_wa = wa;

        let top_offset = if cfg.show_island {
            (cfg.island_top_margin.max(6) as f32 + 44.0) * dpi
        } else {
            10.0 * dpi
        };
        self.anchor_x = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
        self.anchor_y = mon.top + top_offset.round() as i32;

        let was_open_active = self.visible && !self.closing;
        let was_closing = self.visible && self.closing;
        if !was_open_active || self.target_mon != mon {
            if !was_closing {
                self.backdrop_bmp = None;
                let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
                self.backdrop_pixels = if live_bg {
                    None
                } else {
                    capture_screen_region_blurred(
                        RECT {
                            left: self.anchor_x,
                            top: self.anchor_y,
                            right: self.anchor_x + self.w_px as i32,
                            bottom: self.anchor_y + self.h_px as i32,
                        },
                        cfg.glass_blur,
                    )
                };
                if let Some(s) = self.surface.as_ref() {
                    s.start_compositor_scale_spring(0.95, 1.0);
                }
                self.alpha_spring.snap(0.06);
                self.slide_spring.snap(-18.0);
            }
            self.alpha_spring.set_target(1.0);
            self.slide_spring.set_target(0.0);
            self.visible = true;
            self.closing = false;
            self.last_anim = Instant::now();
            self.dirty = true;
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.anchor_x,
                self.anchor_y + (self.slide_spring.pos * dpi).round() as i32,
                self.w_px as i32,
                self.h_px as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn close(&mut self, snap_ghost: &mut SnapGhostOverlay) {
        if !self.visible || self.closing {
            return;
        }
        self.demo_until = None;
        self.hovered_mode = None;
        snap_ghost.hide_persistent();
        if self.surface.is_some() {
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.slide_spring.set_target(-16.0);
            self.last_anim = Instant::now();
        } else {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.visible = false;
        self.closing = false;
        self.zones.clear();
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        // V7 Velocity: keep DCompSurface warm in RAM for instant 0.0 ms Snap Bar drop!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    /// Polls window drag state + animates/renders the Snap Zones bar.
    /// Returns `Some((snapped_rect, toast_label))` if the user just dropped a window onto a zone!
    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        own_pid: u32,
        is_true_fullscreen: bool,
        snap_ghost: &mut SnapGhostOverlay,
    ) -> Option<(RECT, String)> {
        if !cfg.snap_zones_enabled || is_true_fullscreen {
            if self.visible {
                self.close(snap_ghost);
            }
            self.prev_lbtn = false;
            self.drag_candidate = None;
            self.dragging_hwnd = None;
            return None;
        }

        // Demo preview expiration check
        if let Some(until) = self.demo_until {
            if Instant::now() >= until {
                self.close(snap_ghost);
                return None;
            }
            self.render_frame(gfx, cfg);
            return None;
        }

        let lbtn_down = unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let mut committed: Option<(RECT, String)> = None;

        if lbtn_down && !self.prev_lbtn {
            // Left mouse button pressed: capture potential dragged window
            let fg = unsafe { GetForegroundWindow() };
            if is_snappable_window(fg, own_pid) {
                let mut rc = RECT::default();
                if unsafe { GetWindowRect(fg, &mut rc).is_ok() } {
                    self.drag_candidate = Some((fg, rc));
                }
            }
            self.dragging_hwnd = None;
        } else if lbtn_down {
            // Still held: check if window position actually moved (not resized!)
            if self.dragging_hwnd.is_none() {
                if let Some((cand, start_rc)) = self.drag_candidate {
                    if unsafe { IsWindow(cand).as_bool() } {
                        let mut cur_rc = RECT::default();
                        if unsafe { GetWindowRect(cand, &mut cur_rc).is_ok() } {
                            let dx = (cur_rc.left - start_rc.left).abs();
                            let dy = (cur_rc.top - start_rc.top).abs();
                            let dw = ((cur_rc.right - cur_rc.left) - (start_rc.right - start_rc.left)).abs();
                            let dh = ((cur_rc.bottom - cur_rc.top) - (start_rc.bottom - start_rc.top)).abs();
                            if (dx >= 6 || dy >= 6) && dw <= 2 && dh <= 2 {
                                self.dragging_hwnd = Some(cand);
                            }
                        }
                    }
                }
            }

            if self.dragging_hwnd.is_some() {
                let (mon, wa) = monitor_rects_at_point(pt);
                let in_trigger = pt.y <= mon.top + 30;
                let in_bar_zone = self.visible
                    && !self.closing
                    && pt.x >= self.anchor_x - 36
                    && pt.x <= self.anchor_x + self.w_px as i32 + 36
                    && pt.y >= mon.top
                    && pt.y <= self.anchor_y + self.h_px as i32 + 28;

                if in_trigger || in_bar_zone {
                    if !self.visible || self.closing || self.target_mon != mon {
                        self.open_on_monitor(mon, wa, cfg);
                    }
                    // Map cursor into local DIP coordinates to find hovered layout tile
                    let lx = (pt.x - self.anchor_x) as f32 / self.dpi_scale;
                    let ly = (pt.y - self.anchor_y) as f32 / self.dpi_scale;
                    let next_hov = self
                        .zones
                        .iter()
                        .find(|z| lx >= z.rect.left && lx <= z.rect.right && ly >= z.rect.top && ly <= z.rect.bottom)
                        .map(|z| z.mode);
                    if next_hov != self.hovered_mode {
                        self.hovered_mode = next_hov;
                        self.dirty = true;
                        if let Some(m) = next_hov {
                            let dst = compute_snap_rect(self.target_wa, m);
                            let lbl = snap_mode_label(cfg.language, m);
                            snap_ghost.show_persistent(gfx, dst, cfg.accent_rgb(), lbl);
                        } else {
                            snap_ghost.hide_persistent();
                        }
                    }
                } else if self.visible {
                    self.close(snap_ghost);
                }
            }
        } else if !lbtn_down && self.prev_lbtn {
            // Left button released: snap dragged window if hovering a zone!
            if self.visible {
                if let (Some(hwnd), Some(mode)) = (self.dragging_hwnd, self.hovered_mode) {
                    let target_wa = self.target_wa;
                    self.close(snap_ghost);
                    if let Some(dst) = snap_window_hwnd(hwnd, own_pid, mode, Some(target_wa)) {
                        let lbl = snap_mode_label(cfg.language, mode).to_string();
                        snap_ghost.flash(gfx, dst, cfg.accent_rgb(), &lbl);
                        committed = Some((dst, lbl));
                    }
                } else {
                    self.close(snap_ghost);
                }
            }
            self.drag_candidate = None;
            self.dragging_hwnd = None;
        }
        self.prev_lbtn = lbtn_down;

        if self.visible {
            self.render_frame(gfx, cfg);
        }
        committed
    }

    fn render_frame(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        let dt = crate::motion::frame_dt();
        self.last_anim = Instant::now();

        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        let a_m = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_m = self.slide_spring.step(dt, slide_cfg);
        let anim_moved = a_m || y_m;

        if self.closing {
            let a = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            if a <= 5 || !anim_moved {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.anchor_x, dy, a);
            }
            return;
        }

        if !self.dirty {
            if anim_moved {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
                    let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
                    s.present_cached_pos_alpha(self.anchor_x, dy, a);
                }
            }
            return;
        }
        self.dirty = false;
        self.zones.clear();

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

        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + BAR_W,
            bottom: SHADOW_PAD + BAR_H,
        };
        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 24.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        let lang = cfg.language;
        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let light = cfg.is_light_mode();
        let fg = if light { rgba(18, 20, 30, 0.94) } else { rgba(255, 255, 255, 0.94) };
        let fg_sub = if light { rgba(18, 20, 30, 0.56) } else { rgba(255, 255, 255, 0.54) };

        if live_bg {
            crate::liquid_glass::draw_live_gpu_glass_capsule(
                gfx,
                &d2d,
                card,
                24.0,
                (cfg.glass_opacity + 0.12).min(0.86),
                light,
                accent,
                None,
                false,
            );
        } else if let Some(bmp) = self.backdrop_bmp.as_ref() {
            let sz = unsafe { bmp.GetSize() };
            let src = map_window_backdrop_src(
                card,
                BAR_W + SHADOW_PAD * 2.0,
                BAR_H + SHADOW_PAD * 2.0,
                sz.width,
                sz.height,
            );
            draw_liquid_glass_capsule(
                gfx,
                &d2d,
                Some((bmp, src)),
                card,
                24.0,
                (cfg.glass_opacity + 0.12).min(0.88),
                light,
                accent,
                None,
                false,
            );
        } else {
            draw_ios26_liquid_glass_panel(gfx, &d2d, card, 24.0, accent, light);
        }

        // 6 Visual Layout Cards across the bar (card 5 = Thirds 1/3, card 6 = Quarters 1/4!)
        let pad_x = 12.0;
        let gap = 9.0;
        let tile_w = (BAR_W - pad_x * 2.0 - gap * 5.0) / 6.0;
        let tile_top = card.top + 10.0;
        let tile_bot = card.bottom - 10.0;

        let simple_tiles: [(usize, u8, &str); 4] = [
            (0, 0, tr(lang, "Izquierda", "Left Half")),
            (1, 1, tr(lang, "Derecha", "Right Half")),
            (2, 2, tr(lang, "Maximizar", "Maximize")),
            (3, 3, tr(lang, "Estudio", "Studio")),
        ];

        for (i, mode, lbl) in simple_tiles {
            let tx = card.left + pad_x + i as f32 * (tile_w + gap);
            let tr_r = D2D_RECT_F { left: tx, top: tile_top, right: tx + tile_w, bottom: tile_bot };
            let hov = self.hovered_mode == Some(mode);
            draw_tile_backdrop(&d2d, tr_r, hov, accent, light);

            // Miniature monitor outline showing exact snapped region
            let m = D2D_RECT_F { left: tr_r.left + 14.0, top: tr_r.top + 8.0, right: tr_r.right - 14.0, bottom: tr_r.top + 42.0 };
            draw_mini_screen(&d2d, m, light);
            let mw = m.right - m.left - 6.0;
            let mh = m.bottom - m.top - 6.0;
            let hi = match mode {
                0 => D2D_RECT_F { left: m.left + 3.0, top: m.top + 3.0, right: m.left + 3.0 + mw * 0.48, bottom: m.bottom - 3.0 },
                1 => D2D_RECT_F { left: m.left + 3.0 + mw * 0.52, top: m.top + 3.0, right: m.right - 3.0, bottom: m.bottom - 3.0 },
                2 => D2D_RECT_F { left: m.left + 3.0, top: m.top + 3.0, right: m.right - 3.0, bottom: m.bottom - 3.0 },
                _ => D2D_RECT_F { left: m.left + 3.0 + mw * 0.14, top: m.top + 3.0 + mh * 0.12, right: m.right - 3.0 - mw * 0.14, bottom: m.bottom - 3.0 - mh * 0.12 },
            };
            if let Some(hb) = solid_brush(&d2d, if hov { rgba(ar, ag, ab, 0.96) } else { rgba(ar, ag, ab, 0.56) }) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: hi, radiusX: 4.0, radiusY: 4.0 }, &hb); }
            }
            draw_text_center(
                gfx, &d2d, lbl,
                D2D_RECT_F { left: tr_r.left + 2.0, top: m.bottom + 3.0, right: tr_r.right - 2.0, bottom: tr_r.bottom - 3.0 },
                10.0, if hov { weight_bold() } else { weight_semibold() }, if hov { fg } else { fg_sub },
            );
            self.zones.push(ZoneHit { rect: tr_r, mode });
        }

        // 5th Card: 3-Column Ultrawide Thirds (Left 1/3 | Center 1/3 | Right 1/3)
        let tx = card.left + pad_x + 4.0 * (tile_w + gap);
        let tr_r = D2D_RECT_F { left: tx, top: tile_top, right: tx + tile_w, bottom: tile_bot };
        let any_third_hov = matches!(self.hovered_mode, Some(4..=6));
        draw_tile_backdrop(&d2d, tr_r, any_third_hov, accent, light);
        let m = D2D_RECT_F { left: tr_r.left + 10.0, top: tr_r.top + 8.0, right: tr_r.right - 10.0, bottom: tr_r.top + 42.0 };
        draw_mini_screen(&d2d, m, light);
        let seg_w = (m.right - m.left - 10.0) / 3.0;
        let hit_seg_w = (tr_r.right - tr_r.left) / 3.0;
        for col in 0..3u8 {
            let mode = 4 + col;
            let hov = self.hovered_mode == Some(mode);
            let sr = D2D_RECT_F {
                left: m.left + 3.0 + col as f32 * (seg_w + 2.0),
                top: m.top + 3.0,
                right: m.left + 3.0 + col as f32 * (seg_w + 2.0) + seg_w,
                bottom: m.bottom - 3.0,
            };
            if let Some(hb) = solid_brush(&d2d, if hov { rgba(ar, ag, ab, 0.98) } else { rgba(ar, ag, ab, 0.42) }) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 3.5, radiusY: 3.5 }, &hb); }
            }
            let hr = D2D_RECT_F {
                left: tr_r.left + col as f32 * hit_seg_w,
                top: tr_r.top,
                right: tr_r.left + (col + 1) as f32 * hit_seg_w,
                bottom: tr_r.bottom,
            };
            self.zones.push(ZoneHit { rect: hr, mode });
        }
        draw_text_center(
            gfx, &d2d,
            tr(lang, "Tercios (1/3)", "Thirds (1/3)"),
            D2D_RECT_F { left: tr_r.left + 2.0, top: m.bottom + 3.0, right: tr_r.right - 2.0, bottom: tr_r.bottom - 3.0 },
            10.0, if any_third_hov { weight_bold() } else { weight_semibold() }, if any_third_hov { fg } else { fg_sub },
        );

        // 6th Card: 4-Corner Quarters Grid (TL=7 | TR=8 | BL=9 | BR=10)
        let qx = card.left + pad_x + 5.0 * (tile_w + gap);
        let qr_r = D2D_RECT_F { left: qx, top: tile_top, right: qx + tile_w, bottom: tile_bot };
        let any_q_hov = matches!(self.hovered_mode, Some(7..=10));
        draw_tile_backdrop(&d2d, qr_r, any_q_hov, accent, light);
        let qm = D2D_RECT_F { left: qr_r.left + 10.0, top: qr_r.top + 8.0, right: qr_r.right - 10.0, bottom: qr_r.top + 42.0 };
        draw_mini_screen(&d2d, qm, light);
        let qcw = (qm.right - qm.left - 8.0) * 0.5;
        let qch = (qm.bottom - qm.top - 8.0) * 0.5;
        let h_half_w = (qr_r.right - qr_r.left) * 0.5;
        let h_half_h = (qr_r.bottom - qr_r.top) * 0.5;
        for row in 0..2u8 {
            for col in 0..2u8 {
                let mode = 7 + row * 2 + col;
                let hov = self.hovered_mode == Some(mode);
                let sr = D2D_RECT_F {
                    left: qm.left + 3.0 + col as f32 * (qcw + 2.0),
                    top: qm.top + 3.0 + row as f32 * (qch + 2.0),
                    right: qm.left + 3.0 + col as f32 * (qcw + 2.0) + qcw,
                    bottom: qm.top + 3.0 + row as f32 * (qch + 2.0) + qch,
                };
                if let Some(hb) = solid_brush(&d2d, if hov { rgba(ar, ag, ab, 0.98) } else { rgba(ar, ag, ab, 0.42) }) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 3.0, radiusY: 3.0 }, &hb); }
                }
                let hr = D2D_RECT_F {
                    left: qr_r.left + col as f32 * h_half_w,
                    top: qr_r.top + row as f32 * h_half_h,
                    right: qr_r.left + (col + 1) as f32 * h_half_w,
                    bottom: qr_r.top + (row + 1) as f32 * h_half_h,
                };
                self.zones.push(ZoneHit { rect: hr, mode });
            }
        }
        draw_text_center(
            gfx, &d2d,
            tr(lang, "Cuartos (1/4)", "Quarters (1/4)"),
            D2D_RECT_F { left: qr_r.left + 2.0, top: qm.bottom + 3.0, right: qr_r.right - 2.0, bottom: qr_r.bottom - 3.0 },
            10.0, if any_q_hov { weight_bold() } else { weight_semibold() }, if any_q_hov { fg } else { fg_sub },
        );

        if let Some(s) = self.surface.as_ref() {
            let a = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            s.end_draw_and_present_pos_alpha(self.anchor_x, dy, a);
        }
    }
}

fn draw_tile_backdrop(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    r: D2D_RECT_F,
    hov: bool,
    accent: [u8; 3],
    light: bool,
) {
    let [ar, ag, ab] = accent;
    let bg = if hov {
        rgba(ar, ag, ab, if light { 0.24 } else { 0.26 })
    } else if light {
        rgba(255, 255, 255, 0.44)
    } else {
        rgba(255, 255, 255, 0.065)
    };
    if let Some(b) = solid_brush(d2d, bg) {
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 15.0, radiusY: 15.0 }, &b); }
    }
    if hov {
        if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.88)) {
            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 15.0, radiusY: 15.0 }, &bd, 1.4, None); }
        }
    } else {
        draw_liquid_glass_rim(d2d, r, 15.0, if light { 0.42 } else { 0.16 }, 0.05, 0.10, 0.85);
    }
}

fn draw_mini_screen(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    r: D2D_RECT_F,
    light: bool,
) {
    if let Some(bg) = solid_brush(d2d, if light { rgba(18, 22, 34, 0.10) } else { rgba(0, 0, 0, 0.34) }) {
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 6.0, radiusY: 6.0 }, &bg); }
    }
    if let Some(bd) = solid_brush(d2d, if light { rgba(18, 22, 34, 0.20) } else { rgba(255, 255, 255, 0.16) }) {
        unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 6.0, radiusY: 6.0 }, &bd, 0.9, None); }
    }
    // Tiny top reflection bar inside mini screen
    if let Some(hl) = solid_brush(d2d, rgba(255, 255, 255, if light { 0.24 } else { 0.10 })) {
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: r.left + 4.0, y: r.top + 1.0 },
                D2D_POINT_2F { x: r.right - 4.0, y: r.top + 1.0 },
                &hl,
                0.8,
                None,
            );
        }
    }
}

pub fn snap_mode_label(lang: Language, mode: u8) -> &'static str {
    match mode {
        0 => tr(lang, "Ventana: Mitad Izquierda", "Snap: Left Half"),
        1 => tr(lang, "Ventana: Mitad Derecha", "Snap: Right Half"),
        2 => tr(lang, "Ventana: Maximizada", "Snap: Maximized"),
        4 => tr(lang, "Ventana: Tercio Izquierdo", "Snap: Left Third"),
        5 => tr(lang, "Ventana: Tercio Central", "Snap: Center Third"),
        6 => tr(lang, "Ventana: Tercio Derecho", "Snap: Right Third"),
        7 => tr(lang, "Ventana: Cuarto Sup. Izq.", "Snap: Top-Left Quarter"),
        8 => tr(lang, "Ventana: Cuarto Sup. Der.", "Snap: Top-Right Quarter"),
        9 => tr(lang, "Ventana: Cuarto Inf. Izq.", "Snap: Bottom-Left Quarter"),
        10 => tr(lang, "Ventana: Cuarto Inf. Der.", "Snap: Bottom-Right Quarter"),
        _ => tr(lang, "Ventana: Estudio Centrada", "Snap: Centered Studio"),
    }
}

unsafe extern "system" fn snap_zones_wnd_proc(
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
    fn snap_rects_tile_halves_and_thirds_without_overlap_even_on_negative_monitors() {
        let wa = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        let l = compute_snap_rect(wa, 0);
        let r = compute_snap_rect(wa, 1);
        assert!(l.left >= wa.left && l.right < r.left && r.right <= wa.right);

        let t1 = compute_snap_rect(wa, 4);
        let t2 = compute_snap_rect(wa, 5);
        let t3 = compute_snap_rect(wa, 6);
        assert!(t1.left >= wa.left && t1.right < t2.left && t2.right < t3.left && t3.right <= wa.right);

        let max_rc = compute_snap_rect(wa, 2);
        assert_eq!(max_rc, wa);

        let studio = compute_snap_rect(wa, 3);
        let sw = studio.right - studio.left;
        let sh = studio.bottom - studio.top;
        assert!(sw > 1400 && sw < 1500);
        assert!(sh > 880 && sh < 940);
    }

    #[test]
    fn snap_mode_labels_are_bilingual_and_non_empty() {
        for mode in 0..=10u8 {
            assert!(!snap_mode_label(Language::Es, mode).is_empty());
            assert!(!snap_mode_label(Language::En, mode).is_empty());
        }
    }

    #[test]
    fn snap_quarters_on_secondary_monitor_stay_within_work_area() {
        let wa = RECT { left: 1920, top: 0, right: 4480, bottom: 1440 };
        let q: Vec<RECT> = (7..=10).map(|m| compute_snap_rect(wa, m)).collect();
        for rc in &q {
            assert!(rc.left >= wa.left && rc.right <= wa.right);
            assert!(rc.top >= wa.top && rc.bottom <= wa.bottom);
            assert!((rc.right - rc.left) > 1200 && (rc.bottom - rc.top) > 680);
        }
        assert!(q[0].right < q[1].left);
        assert!(q[2].right < q[3].left);
        assert!(q[0].bottom < q[2].top);
        assert!(q[1].bottom < q[3].top);
    }
}
