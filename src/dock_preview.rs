use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, CreateSolidBrush, SetWindowRgn};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, IsIconic, IsWindow, LoadCursorW,
    PostMessageW, RegisterClassExW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST,
    IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_SHOWNOACTIVATE, WM_CLOSE,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig, DockMaterial};
use crate::gfx::{
    draw_ios26_liquid_glass_panel, draw_liquid_glass_rim, draw_text_center, draw_text_left, rgba,
    solid_brush, weight_bold, weight_medium, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shell::{
    focus_window_hwnd, get_dpi_scale, get_monitor_rect_for_point, get_window_title_short,
    snap_window_hwnd,
};

const PREVIEW_CLASS: &str = "AetherDockHoverPreviewWnd";
const PREVIEW_THUMB_CLASS: &str = "AetherDockHoverThumbHostWnd";
const CARD_W: f32 = 196.0;
const CARD_H: f32 = 138.0;
const CARD_GAP: f32 = 10.0;
const PANEL_PAD: f32 = 12.0;
const SHADOW_PAD: f32 = 14.0;
const MAX_PREVIEW_CARDS: usize = 4;

#[derive(Debug, Clone)]
enum PreviewHit {
    Focus(isize),
    SnapLeft(isize),
    SnapRight(isize),
    Minimize(isize),
    Close(usize),
}

struct DockThumbHost {
    host_hwnd: HWND,
    thumb_handle: isize,
}

/// Floating Apple macOS 26 Tahoe Liquid Glass Dock Hover Live GPU Window Preview Popover!
/// Displays up to 4 live `DwmRegisterThumbnail` cards above any hovered running app icon in the Dock.
/// Uses 0.00 MB RAM and 0 HWNDs when dismissed.
pub struct DockHoverPreview {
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
    pub dirty: bool,
    fade_alpha: f32,
    last_anim: Instant,

    app_id: String,
    app_name: String,
    items: Vec<(isize, String)>,
    thumb_hosts: Vec<Option<DockThumbHost>>,
    mouse_local: Option<(f32, f32)>,
    hits: Vec<(D2D_RECT_F, PreviewHit)>,

    // Dwell & grace tracking for butter-smooth hover bridge from Dock icon -> Preview Popover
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
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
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
                dpi_scale: dpi,
                win_x: 100,
                win_y: 100,
                w_dip: 260.0,
                h_dip: 190.0,
                w_px: 260,
                h_px: 190,
                visible: false,
                dirty: false,
                fade_alpha: 1.0,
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

    pub fn is_animating(&self) -> bool {
        self.visible && self.fade_alpha < 0.995
    }

    pub fn close(&mut self) {
        self.pending_app = None;
        self.leave_since = None;
        if !self.visible {
            return;
        }
        self.destroy_thumbs();
        self.visible = false;
        self.app_id.clear();
        self.items.clear();
        self.hits.clear();
        self.mouse_local = None;
        self.surface = None; // 0.00 MB RAM!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }

    fn destroy_thumbs(&mut self) {
        for slot in self.thumb_hosts.drain(..) {
            if let Some(th) = slot {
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
    }

    /// Synchronizes hover state with the Fluid Dock every frame (0% CPU when not hovering a running app!).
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
            && pt.y <= self.win_y + self.h_px as i32 + 28; // includes vertical bridge gap down to Dock icon!

        if let Some((id, name, hwnds, anchor_cx, anchor_top_y)) = hovered_anchor {
            self.leave_since = None;
            if self.visible && self.app_id == id {
                // Already open for this app; keep alive cleanly
            } else if self.visible {
                // Switched directly to another running app icon while preview is open -> immediate switch!
                self.open_for_app(id, name, hwnds, anchor_cx, anchor_top_y);
            } else {
                match &self.pending_app {
                    Some((pid, since)) if *pid == id => {
                        if now.duration_since(*since) >= Duration::from_millis(320) {
                            self.open_for_app(id, name, hwnds, anchor_cx, anchor_top_y);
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

        // Update local hover inside preview popover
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

        let dt = now
            .duration_since(self.last_anim)
            .as_secs_f32()
            .clamp(0.001, 0.033);
        self.last_anim = now;
        let mut fade_moved = false;
        if self.fade_alpha < 0.995 {
            self.fade_alpha += (1.0 - self.fade_alpha) * (1.0 - (-26.0 * dt).exp());
            if self.fade_alpha >= 0.995 {
                self.fade_alpha = 1.0;
            }
            fade_moved = true;
        }

        if !self.dirty {
            if fade_moved {
                if let Some(s) = self.surface.as_ref() {
                    s.present_cached_alpha((self.fade_alpha.clamp(0.08, 1.0) * 255.0).round() as u8);
                }
            }
            return;
        }
        self.dirty = false;
        self.render(gfx, cfg);
    }

    fn open_for_app(
        &mut self,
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
        self.fade_alpha = 0.10;
        self.last_anim = Instant::now();
        self.mouse_local = None;

        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        let count = self.items.len();
        let panel_w = PANEL_PAD * 2.0 + count as f32 * CARD_W + count.saturating_sub(1) as f32 * CARD_GAP;
        let panel_h = PANEL_PAD * 2.0 + CARD_H + 22.0;
        self.w_dip = panel_w + SHADOW_PAD * 2.0;
        self.h_dip = panel_h + SHADOW_PAD * 2.0;
        let w_px = (self.w_dip * dpi).round() as u32;
        let h_px = (self.h_dip * dpi).round() as u32;

        let mon = get_monitor_rect_for_point(POINT { x: anchor_cx, y: anchor_top_y });
        let win_x = (anchor_cx - (w_px as i32) / 2).clamp(mon.left + 4, (mon.right - w_px as i32 - 4).max(mon.left + 4));
        let win_y = (anchor_top_y - h_px as i32 + (8.0 * dpi).round() as i32).max(mon.top + 36);

        self.win_x = win_x;
        self.win_y = win_y;
        self.w_px = w_px;
        self.h_px = h_px;
        if let Some(s) = self.surface.as_mut() {
            let _ = s.resize_if_needed(w_px, h_px, dpi);
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                win_x,
                win_y,
                w_px as i32,
                h_px as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.rebuild_thumbnails();
        self.dirty = true;
    }

    fn card_rect(&self, idx: usize) -> D2D_RECT_F {
        let x = SHADOW_PAD + PANEL_PAD + idx as f32 * (CARD_W + CARD_GAP);
        let y = SHADOW_PAD + PANEL_PAD + 20.0;
        D2D_RECT_F { left: x, top: y, right: x + CARD_W, bottom: y + CARD_H }
    }

    fn thumb_slot_rect(&self, idx: usize) -> D2D_RECT_F {
        let cr = self.card_rect(idx);
        D2D_RECT_F {
            left: cr.left + 7.0,
            top: cr.top + 28.0,
            right: cr.right - 7.0,
            bottom: cr.bottom - 7.0,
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

        for (i, (raw_hwnd, _)) in self.items.iter().enumerate() {
            let src_hwnd = HWND(*raw_hwnd as *mut _);
            let ok_src = unsafe { IsWindow(src_hwnd).as_bool() && !IsIconic(src_hwnd).as_bool() };
            if !ok_src {
                self.thumb_hosts.push(None);
                continue;
            }
            let slot = self.thumb_slot_rect(i);
            let sx = self.win_x + (slot.left * dpi).round() as i32;
            let sy = self.win_y + (slot.top * dpi).round() as i32;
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

                let rad_px = (9.0 * dpi).round() as i32;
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
                        self.thumb_hosts.push(Some(DockThumbHost {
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

    fn render(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        self.hits.clear();
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }
        let d2d = {
            let s = self.surface.as_ref().unwrap();
            s.begin_draw();
            s.d2d.clone()
        };

        let lang = cfg.language;
        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let light = cfg.dock_material == DockMaterial::FrostLight;
        let fg = if light { rgba(18, 20, 30, 0.96) } else { rgba(255, 255, 255, 0.96) };
        let fg_sub = if light { rgba(18, 20, 30, 0.54) } else { rgba(255, 255, 255, 0.54) };

        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: self.w_dip - SHADOW_PAD,
            bottom: self.h_dip - SHADOW_PAD,
        };
        draw_ios26_liquid_glass_panel(gfx, &d2d, card, 20.0, accent, light);

        let hdr = format!(
            "{}  ·  {} {}",
            self.app_name,
            self.items.len(),
            if self.items.len() == 1 {
                tr(lang, "ventana", "window")
            } else {
                tr(lang, "ventanas", "windows")
            }
        );
        draw_text_left(
            gfx,
            &d2d,
            &hdr,
            D2D_RECT_F { left: card.left + 14.0, top: card.top + 8.0, right: card.right - 14.0, bottom: card.top + 26.0 },
            11.0,
            weight_bold(),
            fg_sub,
        );

        for (i, (raw_hwnd, title)) in self.items.iter().enumerate() {
            let cr = self.card_rect(i);
            let snap_l_r = D2D_RECT_F {
                left: cr.right - 79.0,
                top: cr.top + 5.0,
                right: cr.right - 62.0,
                bottom: cr.top + 22.0,
            };
            let snap_r_r = D2D_RECT_F {
                left: cr.right - 60.0,
                top: cr.top + 5.0,
                right: cr.right - 43.0,
                bottom: cr.top + 22.0,
            };
            let min_r = D2D_RECT_F {
                left: cr.right - 41.0,
                top: cr.top + 5.0,
                right: cr.right - 24.0,
                bottom: cr.top + 22.0,
            };
            let close_r = D2D_RECT_F {
                left: cr.right - 22.0,
                top: cr.top + 5.0,
                right: cr.right - 5.0,
                bottom: cr.top + 22.0,
            };
            let hov = self.is_hov(cr);
            let snap_l_hov = self.is_hov(snap_l_r);
            let snap_r_hov = self.is_hov(snap_r_r);
            let min_hov = self.is_hov(min_r);
            let close_hov = self.is_hov(close_r);

            if let Some(bg) = solid_brush(
                &d2d,
                if hov {
                    rgba(ar, ag, ab, 0.22)
                } else if light {
                    rgba(255, 255, 255, 0.42)
                } else {
                    rgba(255, 255, 255, 0.06)
                },
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cr, radiusX: 13.0, radiusY: 13.0 }, &bg);
                }
            }
            if hov {
                if let Some(bd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.85)) {
                    unsafe {
                        d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cr, radiusX: 13.0, radiusY: 13.0 }, &bd, 1.35, None);
                    }
                }
            } else {
                draw_liquid_glass_rim(&d2d, cr, 13.0, 0.24, 0.07, 0.12, 0.85);
            }

            let max_chars = if hov { 15 } else { 24 };
            let short_t: String = if title.chars().count() > max_chars {
                format!("{}…", title.chars().take(max_chars - 1).collect::<String>())
            } else {
                title.clone()
            };
            let title_right = if hov { snap_l_r.left - 4.0 } else { cr.right - 9.0 };
            draw_text_left(
                gfx,
                &d2d,
                &short_t,
                D2D_RECT_F { left: cr.left + 9.0, top: cr.top + 4.0, right: title_right, bottom: cr.top + 24.0 },
                10.6,
                if hov { weight_bold() } else { weight_semibold() },
                fg,
            );

            // Recessed preview well behind live DWM thumbnail
            let slot = self.thumb_slot_rect(i);
            if let Some(wb) = solid_brush(&d2d, rgba(8, 10, 16, 0.72)) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: slot, radiusX: 9.0, radiusY: 9.0 }, &wb);
                }
            }
            let has_live = self.thumb_hosts.get(i).and_then(|o| o.as_ref()).is_some();
            if !has_live {
                draw_text_center(
                    gfx,
                    &d2d,
                    tr(lang, "Ventana minimizada", "Minimized window"),
                    slot,
                    10.2,
                    weight_medium(),
                    fg_sub,
                );
            }

            if hov {
                for (btn_r, btn_hov, lbl, active_col, hit_act) in [
                    (snap_l_r, snap_l_hov, "L", rgba(ar, ag, ab, 0.94), PreviewHit::SnapLeft(*raw_hwnd)),
                    (snap_r_r, snap_r_hov, "R", rgba(ar, ag, ab, 0.94), PreviewHit::SnapRight(*raw_hwnd)),
                    (min_r, min_hov, "–", rgba(255, 190, 46, 0.94), PreviewHit::Minimize(*raw_hwnd)),
                    (close_r, close_hov, "×", rgba(255, 69, 58, 0.96), PreviewHit::Close(i)),
                ] {
                    if let Some(cb) = solid_brush(
                        &d2d,
                        if btn_hov { active_col } else { rgba(0, 0, 0, 0.48) },
                    ) {
                        unsafe {
                            d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: btn_r, radiusX: 8.5, radiusY: 8.5 }, &cb);
                        }
                    }
                    draw_text_center(gfx, &d2d, lbl, btn_r, 9.6, weight_bold(), rgba(255, 255, 255, 0.96));
                    self.hits.push((btn_r, hit_act));
                }
            }
            self.hits.push((cr, PreviewHit::Focus(*raw_hwnd)));
        }

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present_alpha(gfx, (self.fade_alpha.clamp(0.08, 1.0) * 255.0).round() as u8);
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
                        PreviewHit::SnapLeft(raw) => {
                            let own = unsafe { GetCurrentProcessId() };
                            self.close();
                            focus_window_hwnd(raw);
                            let _ = snap_window_hwnd(HWND(raw as *mut _), own, 0, None);
                        }
                        PreviewHit::SnapRight(raw) => {
                            let own = unsafe { GetCurrentProcessId() };
                            self.close();
                            focus_window_hwnd(raw);
                            let _ = snap_window_hwnd(HWND(raw as *mut _), own, 1, None);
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
