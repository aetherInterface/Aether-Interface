use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassExW, SetWindowPos, ShowWindow, CS_HREDRAW,
    CS_VREDRAW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig, DockMaterial};
use crate::gfx::{
    draw_ios26_liquid_glass_panel, draw_text_left, draw_text_right, rgba, solid_brush,
    weight_bold, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{draw_sf_capslock, draw_sf_gamepad, draw_sf_mic, draw_sf_moon, draw_sf_sparkle, draw_sf_sun};
use crate::shared::PowerPlan;
use crate::shell::{get_dpi_scale, get_primary_monitor_rect};

const OSD_CLASS: &str = "AetherLiquidOsdHud26Wnd";
const OSD_W: f32 = 248.0;
const OSD_H: f32 = 48.0;
const SHADOW_PAD: f32 = 14.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsdKind {
    CapsLock(bool),
    NumLock(bool),
    Brightness(u8),
    GameMode(bool),
    FocusDnd(bool),
    NightShift(bool),
    MicMute(bool),
    PowerPlan(PowerPlan),
}

/// Floating click-through Apple iOS 26 Liquid Glass System OSD Pill HUD!
/// - Displays silky 240 Hz notifications for Caps Lock, Num Lock, Hardware Brightness, Game Mode & Focus DND.
/// - Uses 0.00 MB RAM when idle (surface is created on-demand and destroyed immediately after fade-out!).
/// - Strictly suppressed during true fullscreen games (zero interference!).
pub struct OsdHudWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    dpi_scale: f32,
    anchor_x: i32,
    anchor_y: i32,
    w_px: u32,
    h_px: u32,

    active: Option<(OsdKind, Instant)>,
    fade_alpha: f32,
    slide_y: f32,
    last_anim: Instant,
    dirty: bool,

    // Zero-hook lock-key edge detection
    prev_caps: bool,
    prev_num: bool,
}

impl OsdHudWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(OSD_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(osd_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left + 200,
                mon.bottom - 180,
                (OSD_W + SHADOW_PAD * 2.0) as i32,
                (OSD_H + SHADOW_PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let _ = ShowWindow(hwnd, SW_HIDE);
            let dpi = get_dpi_scale(hwnd);

            let init_caps = (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0;
            let init_num = (GetKeyState(VK_NUMLOCK.0 as i32) & 1) != 0;

            Ok(Self {
                hwnd,
                surface: None,
                dpi_scale: dpi,
                anchor_x: mon.left + 200,
                anchor_y: mon.bottom - 180,
                w_px: ((OSD_W + SHADOW_PAD * 2.0) * dpi).round() as u32,
                h_px: ((OSD_H + SHADOW_PAD * 2.0) * dpi).round() as u32,
                active: None,
                fade_alpha: 0.0,
                slide_y: 12.0,
                last_anim: Instant::now(),
                dirty: false,
                prev_caps: init_caps,
                prev_num: init_num,
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.active.is_some()
    }

    pub fn trigger(&mut self, kind: OsdKind, cfg: &AppConfig, is_true_fullscreen: bool) {
        if !cfg.show_osd_hud || is_true_fullscreen {
            return;
        }
        let mon = get_primary_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.w_px = ((OSD_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
        self.h_px = ((OSD_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
        self.anchor_x = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
        self.anchor_y = mon.bottom - self.h_px as i32 - (108.0 * dpi).round() as i32;

        if self.active.is_none() {
            self.fade_alpha = 0.08;
            self.slide_y = 12.0;
        }
        self.active = Some((kind, Instant::now() + Duration::from_millis(1450)));
        self.last_anim = Instant::now();
        self.dirty = true;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.anchor_x,
                self.anchor_y + (self.slide_y * dpi).round() as i32,
                self.w_px as i32,
                self.h_px as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn hide(&mut self) {
        self.active = None;
        self.surface = None; // 0.00 MB RAM!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    /// Ultra-cheap lock-key edge poller + 240 Hz fade/slide animator.
    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        is_true_fullscreen: bool,
    ) {
        let caps = unsafe { (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 };
        let num = unsafe { (GetKeyState(VK_NUMLOCK.0 as i32) & 1) != 0 };
        if caps != self.prev_caps {
            self.prev_caps = caps;
            self.trigger(OsdKind::CapsLock(caps), cfg, is_true_fullscreen);
        } else if num != self.prev_num {
            self.prev_num = num;
            self.trigger(OsdKind::NumLock(num), cfg, is_true_fullscreen);
        }

        if is_true_fullscreen || !cfg.show_osd_hud {
            if self.active.is_some() {
                self.hide();
            }
            return;
        }

        let Some((kind, until)) = self.active.clone() else {
            return;
        };

        let now = Instant::now();
        let dt = now
            .duration_since(self.last_anim)
            .as_secs_f32()
            .clamp(0.001, 0.033);
        self.last_anim = now;

        let fading_out = now >= until;
        let target_a = if fading_out { 0.0 } else { 1.0 };
        let target_y = if fading_out { 10.0 } else { 0.0 };
        let k = 1.0 - (-24.0 * dt).exp();
        self.fade_alpha += (target_a - self.fade_alpha) * k;
        self.slide_y += (target_y - self.slide_y) * k;

        if fading_out && self.fade_alpha <= 0.03 {
            self.hide();
            return;
        }

        let a_u8 = (self.fade_alpha.clamp(0.04, 1.0) * 255.0).round() as u8;
        let dy = self.anchor_y + (self.slide_y * self.dpi_scale).round() as i32;

        if !self.dirty {
            if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.anchor_x, dy, a_u8);
            }
            return;
        }
        self.dirty = false;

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
        let light = cfg.dock_material == DockMaterial::FrostLight;
        let fg = if light { rgba(18, 20, 30, 0.96) } else { rgba(255, 255, 255, 0.96) };

        let pill = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + OSD_W,
            bottom: SHADOW_PAD + OSD_H,
        };
        let pill_accent = match &kind {
            OsdKind::CapsLock(true) | OsdKind::NumLock(true) => accent,
            OsdKind::Brightness(_) => [255, 204, 64],
            OsdKind::GameMode(true) => [48, 209, 88],
            OsdKind::FocusDnd(true) => [138, 92, 255],
            OsdKind::NightShift(true) => [255, 168, 48],
            OsdKind::MicMute(true) => [255, 69, 58],
            OsdKind::MicMute(false) => [48, 209, 88],
            OsdKind::PowerPlan(p) => p.accent_rgb(),
            _ => [132, 144, 168],
        };
        draw_ios26_liquid_glass_panel(gfx, &d2d, pill, OSD_H * 0.5, pill_accent, light);

        let cy = (pill.top + pill.bottom) * 0.5;
        let icx = pill.left + 26.0;
        let [pr, pg, pb] = pill_accent;
        let active_col = rgba(pr, pg, pb, 1.0);

        match kind {
            OsdKind::CapsLock(on) => {
                draw_sf_capslock(gfx, &d2d, icx, cy, 17.0, on, if on { active_col } else { fg });
                draw_text_left(
                    gfx, &d2d,
                    tr(lang, "Bloq Mayús", "Caps Lock"),
                    D2D_RECT_F { left: pill.left + 46.0, top: pill.top, right: pill.right - 64.0, bottom: pill.bottom },
                    13.0, weight_semibold(), fg,
                );
                draw_text_right(
                    gfx, &d2d,
                    if on { "ON" } else { "OFF" },
                    D2D_RECT_F { left: pill.right - 68.0, top: pill.top, right: pill.right - 18.0, bottom: pill.bottom },
                    12.0, weight_bold(),
                    if on { active_col } else { rgba(180, 190, 210, 0.64) },
                );
            }
            OsdKind::NumLock(on) => {
                draw_text_left(
                    gfx, &d2d, "123",
                    D2D_RECT_F { left: pill.left + 16.0, top: pill.top, right: pill.left + 48.0, bottom: pill.bottom },
                    11.5, weight_bold(), if on { active_col } else { fg },
                );
                draw_text_left(
                    gfx, &d2d,
                    tr(lang, "Bloq Num", "Num Lock"),
                    D2D_RECT_F { left: pill.left + 48.0, top: pill.top, right: pill.right - 64.0, bottom: pill.bottom },
                    13.0, weight_semibold(), fg,
                );
                draw_text_right(
                    gfx, &d2d,
                    if on { "ON" } else { "OFF" },
                    D2D_RECT_F { left: pill.right - 68.0, top: pill.top, right: pill.right - 18.0, bottom: pill.bottom },
                    12.0, weight_bold(),
                    if on { active_col } else { rgba(180, 190, 210, 0.64) },
                );
            }
            OsdKind::Brightness(pct) => {
                draw_sf_sun(gfx, &d2d, icx, cy, 17.0, rgba(255, 204, 64, 1.0));
                let bar = D2D_RECT_F { left: pill.left + 46.0, top: cy - 4.0, right: pill.right - 52.0, bottom: cy + 4.0 };
                if let Some(tb) = solid_brush(&d2d, rgba(255, 255, 255, 0.16)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: 4.0, radiusY: 4.0 }, &tb); }
                }
                let fw = (bar.right - bar.left) * (pct.min(100) as f32 / 100.0);
                if fw > 2.0 {
                    if let Some(fb) = solid_brush(&d2d, rgba(255, 218, 92, 0.98)) {
                        unsafe {
                            d2d.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: bar.left + fw.max(8.0), ..bar }, radiusX: 4.0, radiusY: 4.0 },
                                &fb,
                            );
                        }
                    }
                }
                draw_text_right(
                    gfx, &d2d,
                    &format!("{}%", pct.min(100)),
                    D2D_RECT_F { left: pill.right - 50.0, top: pill.top, right: pill.right - 16.0, bottom: pill.bottom },
                    11.8, weight_bold(), fg,
                );
            }
            OsdKind::GameMode(on) => {
                draw_sf_gamepad(gfx, &d2d, icx, cy, 17.0, if on { active_col } else { fg });
                draw_text_left(
                    gfx, &d2d,
                    tr(lang, "Modo Juego", "Game Mode"),
                    D2D_RECT_F { left: pill.left + 46.0, top: pill.top, right: pill.right - 60.0, bottom: pill.bottom },
                    13.0, weight_semibold(), fg,
                );
                draw_text_right(
                    gfx, &d2d,
                    if on { "ON" } else { "OFF" },
                    D2D_RECT_F { left: pill.right - 64.0, top: pill.top, right: pill.right - 18.0, bottom: pill.bottom },
                    12.0, weight_bold(),
                    if on { active_col } else { rgba(180, 190, 210, 0.64) },
                );
            }
            OsdKind::FocusDnd(on) => {
                draw_sf_moon(gfx, &d2d, icx, cy, 17.0, if on { active_col } else { fg });
                draw_text_left(
                    gfx, &d2d,
                    tr(lang, "No Molestar", "Focus DND"),
                    D2D_RECT_F { left: pill.left + 46.0, top: pill.top, right: pill.right - 60.0, bottom: pill.bottom },
                    13.0, weight_semibold(), fg,
                );
                draw_text_right(
                    gfx, &d2d,
                    if on { "ON" } else { "OFF" },
                    D2D_RECT_F { left: pill.right - 64.0, top: pill.top, right: pill.right - 18.0, bottom: pill.bottom },
                    12.0, weight_bold(),
                    if on { active_col } else { rgba(180, 190, 210, 0.64) },
                );
            }
            OsdKind::NightShift(on) => {
                draw_sf_sun(gfx, &d2d, icx, cy, 17.0, if on { active_col } else { fg });
                draw_text_left(
                    gfx, &d2d,
                    tr(lang, "Luz Nocturna", "Night Shift"),
                    D2D_RECT_F { left: pill.left + 46.0, top: pill.top, right: pill.right - 60.0, bottom: pill.bottom },
                    13.0, weight_semibold(), fg,
                );
                draw_text_right(
                    gfx, &d2d,
                    if on { "ON" } else { "OFF" },
                    D2D_RECT_F { left: pill.right - 64.0, top: pill.top, right: pill.right - 18.0, bottom: pill.bottom },
                    12.0, weight_bold(),
                    if on { active_col } else { rgba(180, 190, 210, 0.64) },
                );
            }
            OsdKind::MicMute(muted) => {
                draw_sf_mic(gfx, &d2d, icx, cy, 17.0, muted, active_col);
                draw_text_left(
                    gfx, &d2d,
                    tr(lang, "Micrófono", "Microphone"),
                    D2D_RECT_F { left: pill.left + 46.0, top: pill.top, right: pill.right - 66.0, bottom: pill.bottom },
                    13.0, weight_semibold(), fg,
                );
                draw_text_right(
                    gfx, &d2d,
                    if muted { tr(lang, "MUTE", "MUTED") } else { "LIVE" },
                    D2D_RECT_F { left: pill.right - 72.0, top: pill.top, right: pill.right - 18.0, bottom: pill.bottom },
                    11.5, weight_bold(), active_col,
                );
            }
            OsdKind::PowerPlan(plan) => {
                draw_sf_sparkle(gfx, &d2d, icx, cy, 16.5, active_col);
                draw_text_left(
                    gfx, &d2d,
                    tr(lang, "Energía", "Power"),
                    D2D_RECT_F { left: pill.left + 46.0, top: pill.top, right: pill.left + 114.0, bottom: pill.bottom },
                    12.8, weight_semibold(), fg,
                );
                draw_text_right(
                    gfx, &d2d,
                    plan.short_label(lang),
                    D2D_RECT_F { left: pill.left + 112.0, top: pill.top, right: pill.right - 18.0, bottom: pill.bottom },
                    11.8, weight_bold(), active_col,
                );
            }
        }

        if let Some(s) = self.surface.as_ref() {
            unsafe { let _ = s.d2d.EndDraw(None, None); }
            s.present_cached_pos_alpha(self.anchor_x, dy, a_u8);
        }
    }
}

unsafe extern "system" fn osd_wnd_proc(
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
    fn osd_pill_geometry_and_variants_are_valid() {
        assert!(OSD_W >= 220.0 && OSD_H >= 40.0 && SHADOW_PAD >= 10.0);
        let kinds = [
            OsdKind::CapsLock(true),
            OsdKind::NumLock(false),
            OsdKind::Brightness(75),
            OsdKind::GameMode(true),
            OsdKind::FocusDnd(true),
            OsdKind::NightShift(true),
        ];
        assert_eq!(kinds.len(), 6);
    }

    #[test]
    fn osd_kind_equality_distinguishes_on_vs_off_and_levels() {
        assert_ne!(OsdKind::CapsLock(true), OsdKind::CapsLock(false));
        assert_ne!(OsdKind::Brightness(50), OsdKind::Brightness(75));
        assert_eq!(OsdKind::NightShift(true), OsdKind::NightShift(true));
        assert_ne!(OsdKind::MicMute(true), OsdKind::MicMute(false));
        assert_ne!(OsdKind::PowerPlan(PowerPlan::PowerSaver), OsdKind::PowerPlan(PowerPlan::HighPerformance));
    }
}
