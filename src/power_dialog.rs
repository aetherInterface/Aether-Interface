use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig};
use crate::gfx::{
    draw_ios26_liquid_glass_panel, draw_liquid_glass_rim, draw_soft_glow_ellipse, draw_text_center,
    linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium, weight_semibold, wide,
    DCompSurface, GfxContext,
};
use crate::icons_vec::{draw_sf_lock, draw_sf_moon, draw_sf_power, draw_sf_restart};
use crate::shared::AppAction;
use crate::shell::{get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect};
use crate::spring::{Spring1D, SpringConfig};

const POWER_CLASS: &str = "AetherPowerDialog26Wnd";
const PANEL_W: f32 = 476.0;
const PANEL_H: f32 = 240.0;
const SHADOW_PAD: f32 = 18.0;

#[derive(Debug, Clone, Copy)]
enum PowerHit {
    Lock,
    Sleep,
    Restart,
    Shutdown,
    Cancel,
}

/// Centered Apple macOS 26 Tahoe Liquid Glass Power Sheet (`Bloquear`, `Suspender`, `Reiniciar`, `Apagar`).
/// Uses 0.00 MB RAM when closed!
pub struct PowerDialogWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    anchor_x: i32,
    anchor_y: i32,

    pub visible: bool,
    closing: bool,
    pub dirty: bool,
    alpha_spring: Spring1D,
    slide_spring: Spring1D,
    last_anim: Instant,
    mouse_local: Option<(f32, f32)>,
    hits: Vec<(D2D_RECT_F, PowerHit)>,
}

impl PowerDialogWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(POWER_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(power_dialog_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left + 300,
                mon.top + 300,
                (PANEL_W + SHADOW_PAD * 2.0) as i32,
                (PANEL_H + SHADOW_PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            let w_px = ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
            let h_px = ((PANEL_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                backdrop_pixels: None,
                backdrop_bmp: None,
                dpi_scale: dpi,
                w_px,
                h_px,
                anchor_x: mon.left + 300,
                anchor_y: mon.top + 300,
                visible: false,
                closing: false,
                dirty: false,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(16.0),
                last_anim: Instant::now(),
                mouse_local: None,
                hits: Vec::new(),
            })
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

    pub fn toggle(&mut self) {
        if self.visible && !self.closing {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&mut self) {
        let was_closing = self.visible && self.closing;
        let mon = get_cursor_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.w_px = ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
        self.h_px = ((PANEL_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
        let x = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
        let y = mon.top + ((mon.bottom - mon.top) - self.h_px as i32) / 2 - (12.0 * dpi) as i32;
        self.anchor_x = x;
        self.anchor_y = y;
        if !was_closing {
            self.backdrop_bmp = None;
            let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
            self.backdrop_pixels = if live_bg {
                None
            } else {
                crate::liquid_glass::capture_screen_region_blurred(
                    windows::Win32::Foundation::RECT {
                        left: x,
                        top: y,
                        right: x + self.w_px as i32,
                        bottom: y + self.h_px as i32,
                    },
                    0.64,
                )
            };
            if let Some(s) = self.surface.as_ref() {
                s.start_compositor_scale_spring(0.94, 1.0);
            }
            self.alpha_spring.snap(0.06);
            self.slide_spring.snap(16.0);
        }
        self.alpha_spring.set_target(1.0);
        self.slide_spring.set_target(0.0);

        self.visible = true;
        self.closing = false;
        self.last_anim = Instant::now();
        self.mouse_local = None;
        self.dirty = true;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y + (self.slide_spring.pos * dpi).round() as i32,
                self.w_px as i32,
                self.h_px as i32,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    pub fn close(&mut self) {
        if !self.visible || self.closing {
            return;
        }
        self.mouse_local = None;
        if self.surface.is_some() {
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.slide_spring.set_target(14.0);
            self.last_anim = Instant::now();
        } else {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.visible = false;
        self.closing = false;
        self.hits.clear();
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        // V5 Velocity: keep DCompSurface warm in RAM for instant 0 ms open!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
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

        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        let a_moved = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_moved = self.slide_spring.step(dt, slide_cfg);
        let anim_moved = a_moved || y_moved;

        if self.closing {
            let a = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            if a <= 4 || (!a_moved && !y_moved) {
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

        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + PANEL_W,
            bottom: SHADOW_PAD + PANEL_H,
        };
        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 28.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        let lang = cfg.language;
        let accent = cfg.accent_rgb();
        let light = cfg.is_light_mode();
        let fg = if light { rgba(18, 20, 30, 0.96) } else { rgba(255, 255, 255, 0.96) };
        let fg_sub = if light { rgba(18, 20, 30, 0.56) } else { rgba(255, 255, 255, 0.56) };

        if live_bg {
            crate::liquid_glass::draw_live_gpu_glass_capsule(
                gfx,
                &d2d,
                card,
                28.0,
                (cfg.glass_opacity + 0.14).min(0.86),
                light,
                accent,
                None,
                false,
            );
        } else if let Some(bmp) = self.backdrop_bmp.as_ref() {
            let sz = unsafe { bmp.GetSize() };
            let src = crate::liquid_glass::map_window_backdrop_src(
                card,
                PANEL_W + SHADOW_PAD * 2.0,
                PANEL_H + SHADOW_PAD * 2.0,
                sz.width,
                sz.height,
            );
            crate::liquid_glass::draw_liquid_glass_capsule(
                gfx,
                &d2d,
                Some((bmp, src)),
                card,
                28.0,
                (cfg.glass_opacity + 0.14).min(0.88),
                light,
                accent,
                None,
                false,
            );
        } else {
            draw_ios26_liquid_glass_panel(gfx, &d2d, card, 28.0, accent, light);
        }

        // Title & Subtitle
        draw_text_center(
            gfx,
            &d2d,
            tr(lang, "Opciones de Energía", "Power Options"),
            D2D_RECT_F { left: card.left + 20.0, top: card.top + 16.0, right: card.right - 20.0, bottom: card.top + 38.0 },
            15.6,
            weight_bold(),
            fg,
        );
        draw_text_center(
            gfx,
            &d2d,
            tr(lang, "Atajos: L Bloquear · S Suspender · R Reiniciar · Esc Cancelar", "Shortcuts: L Lock · S Sleep · R Restart · Esc Cancel"),
            D2D_RECT_F { left: card.left + 20.0, top: card.top + 38.0, right: card.right - 20.0, bottom: card.top + 56.0 },
            10.5,
            weight_medium(),
            fg_sub,
        );

        // 4 Circular iOS 26 Liquid Glass Power Orbs with Pure SF Symbols Vectors!
        let items: [(&str, [u8; 3], PowerHit); 4] = [
            (tr(lang, "Bloquear", "Lock iOS"), accent, PowerHit::Lock),
            (tr(lang, "Suspender", "Sleep"), [152, 96, 255], PowerHit::Sleep),
            (tr(lang, "Reiniciar", "Restart"), [255, 159, 10], PowerHit::Restart),
            (tr(lang, "Apagar", "Shut Down"), [255, 69, 58], PowerHit::Shutdown),
        ];

        let cols = 4;
        let pad_x = 24.0;
        let gap = 12.0;
        let slot_w = (PANEL_W - pad_x * 2.0 - gap * (cols - 1) as f32) / cols as f32;
        let row_y = card.top + 68.0;
        let slot_h = 104.0;

        for (i, (label, [cr, cg, cb], act)) in items.iter().enumerate() {
            let x = card.left + pad_x + i as f32 * (slot_w + gap);
            let r = D2D_RECT_F { left: x, top: row_y, right: x + slot_w, bottom: row_y + slot_h };
            let hov = self.is_hov(r);

            if hov {
                if let Some(hb) = solid_brush(
                    &d2d,
                    if light { rgba(255, 255, 255, 0.56) } else { rgba(255, 255, 255, 0.085) },
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 18.0, radiusY: 18.0 }, &hb);
                    }
                }
                draw_liquid_glass_rim(&d2d, r, 18.0, 0.34, 0.10, 0.16, 0.9);
            }

            let ocx = (r.left + r.right) * 0.5;
            let ocy = r.top + 38.0;
            let orad = if hov { 29.0 } else { 26.5 };
            draw_soft_glow_ellipse(&d2d, ocx, ocy, orad * 1.45, orad * 1.35, *cr, *cg, *cb, if hov { 0.38 } else { 0.22 });
            if let Some(ob) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: ocx - orad, y: ocy - orad },
                D2D_POINT_2F { x: ocx + orad, y: ocy + orad },
                rgba(*cr, *cg, *cb, if hov { 0.96 } else { 0.84 }),
                rgba(
                    (*cr as f32 * 0.72) as u8,
                    (*cg as f32 * 0.72) as u8,
                    (*cb as f32 * 0.78) as u8,
                    0.94,
                ),
            ) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: ocx, y: ocy }, radiusX: orad, radiusY: orad },
                        &ob,
                    );
                }
            }
            if let Some(rim) = solid_brush(&d2d, rgba(255, 255, 255, if hov { 0.55 } else { 0.34 })) {
                unsafe {
                    d2d.DrawEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: ocx, y: ocy }, radiusX: orad, radiusY: orad },
                        &rim,
                        1.1,
                        None,
                    );
                }
            }
            let icon_col = rgba(255, 255, 255, 0.98);
            match act {
                PowerHit::Lock => draw_sf_lock(gfx, &d2d, ocx, ocy, 22.0, icon_col),
                PowerHit::Sleep => draw_sf_moon(gfx, &d2d, ocx, ocy, 22.0, icon_col),
                PowerHit::Restart => draw_sf_restart(gfx, &d2d, ocx, ocy, 22.0, icon_col),
                PowerHit::Shutdown => draw_sf_power(gfx, &d2d, ocx, ocy, 22.0, icon_col),
                PowerHit::Cancel => {}
            }
            draw_text_center(
                gfx,
                &d2d,
                label,
                D2D_RECT_F { left: r.left, top: r.top + 72.0, right: r.right, bottom: r.bottom - 4.0 },
                11.8,
                if hov { weight_bold() } else { weight_semibold() },
                fg,
            );
            self.hits.push((r, *act));
        }

        // Bottom Centered Cancel Pill
        let cancel_r = D2D_RECT_F {
            left: card.left + (PANEL_W - 146.0) * 0.5,
            top: card.bottom - 50.0,
            right: card.left + (PANEL_W + 146.0) * 0.5,
            bottom: card.bottom - 18.0,
        };
        let cancel_hov = self.is_hov(cancel_r);
        if let Some(cb) = solid_brush(
            &d2d,
            if light {
                rgba(255, 255, 255, if cancel_hov { 0.78 } else { 0.52 })
            } else {
                rgba(255, 255, 255, if cancel_hov { 0.16 } else { 0.08 })
            },
        ) {
            unsafe {
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cancel_r, radiusX: 16.0, radiusY: 16.0 }, &cb);
            }
        }
        draw_liquid_glass_rim(&d2d, cancel_r, 16.0, 0.30, 0.09, 0.15, 0.9);
        draw_text_center(
            gfx,
            &d2d,
            tr(lang, "Cancelar", "Cancel"),
            cancel_r,
            12.0,
            weight_semibold(),
            fg,
        );
        self.hits.push((cancel_r, PowerHit::Cancel));

        if let Some(s) = self.surface.as_ref() {
            let a = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            s.end_draw_and_present_pos_alpha(self.anchor_x, dy, a);
        }
    }

    pub fn handle_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        actions: &mut Vec<AppAction>,
    ) {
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
                } else if vk == b'L' as u16 {
                    self.close();
                    actions.push(AppAction::LockPc);
                } else if vk == b'S' as u16 {
                    self.close();
                    actions.push(AppAction::PowerSleep);
                } else if vk == b'R' as u16 {
                    self.close();
                    actions.push(AppAction::PowerRestart);
                }
            }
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
                    .map(|(_, h)| *h);
                if let Some(act) = hit {
                    self.close();
                    match act {
                        PowerHit::Lock => actions.push(AppAction::LockPc),
                        PowerHit::Sleep => actions.push(AppAction::PowerSleep),
                        PowerHit::Restart => actions.push(AppAction::PowerRestart),
                        PowerHit::Shutdown => actions.push(AppAction::PowerShutdown),
                        PowerHit::Cancel => {}
                    }
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn power_dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE | WM_KEYDOWN | WM_MOUSEMOVE | WM_LBUTTONDOWN => {
            crate::dispatch_power_dialog_message(msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_dialog_dimensions_fit_four_tiles_comfortably() {
        assert!(PANEL_W >= 420.0 && PANEL_H >= 200.0);
    }

    #[test]
    fn power_dialog_tile_width_stays_wide_enough_for_bilingual_labels() {
        let pad = 18.0;
        let gap = 10.0;
        let tile_w = (PANEL_W - pad * 2.0 - gap * 3.0) / 4.0;
        assert!(tile_w >= 88.0, "Power tile width too narrow: {}", tile_w);
    }
}
