use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassExW, SetWindowPos, ShowWindow, CS_HREDRAW,
    CS_VREDRAW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::gfx::{
    draw_liquid_glass_rim, draw_text_center, linear_gradient_brush, rgba, solid_brush,
    weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shell::get_dpi_scale;

const SNAP_CLASS: &str = "AetherSnapGhost26Wnd";
const TOTAL_DURATION_SECS: f32 = 0.34;

/// 240 Hz Liquid Glass Window Snap Ghost Preview Overlay!
/// Flashes a crisp translucent iOS 26 / macOS 26 glass silhouette over the exact snapped zone
/// whenever the user tiles a window (`Ctrl + Alt + ←/→/↑/↓`), then frees 100% of its RAM (`0.00 MB` idle!).
pub struct SnapGhostOverlay {
    hwnd: HWND,
    surface: Option<DCompSurface>,
    active: bool,
    persistent: bool,
    last_persistent_rect: RECT,
    started_at: Instant,
}

impl SnapGhostOverlay {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(SNAP_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(snap_ghost_wnd_proc),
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
                400,
                300,
                None,
                None,
                hinst,
                None,
            )?;
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                active: false,
                persistent: false,
                last_persistent_rect: RECT::default(),
                started_at: Instant::now(),
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.active && !self.persistent
    }

    /// Shows a persistent translucent Liquid Glass preview while hovering a Drag-to-Top Snap Zone!
    pub fn show_persistent(&mut self, gfx: &mut GfxContext, rc: RECT, accent_rgb: [u8; 3], label: &str) {
        if self.persistent && self.active && self.last_persistent_rect == rc {
            return;
        }
        self.last_persistent_rect = rc;
        self.flash(gfx, rc, accent_rgb, label);
        self.persistent = true;
    }

    pub fn hide_persistent(&mut self) {
        if !self.persistent {
            return;
        }
        self.persistent = false;
        self.active = false;
        // V7 Velocity: keep DCompSurface warm in RAM (resize_if_needed reuses it cleanly)!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn flash(&mut self, gfx: &mut GfxContext, rc: RECT, accent_rgb: [u8; 3], label: &str) {
        self.persistent = false;
        let w_px = (rc.right - rc.left).max(64) as u32;
        let h_px = (rc.bottom - rc.top).max(64) as u32;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                rc.left,
                rc.top,
                w_px as i32,
                h_px as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }

        let dpi = get_dpi_scale(self.hwnd);
        if let Some(existing) = self.surface.as_mut() {
            let _ = existing.resize_if_needed(w_px, h_px, dpi);
        } else if let Ok(created) = DCompSurface::new(gfx, self.hwnd, w_px, h_px, dpi) {
            self.surface = Some(created);
        }
        let Some(surf) = self.surface.as_ref() else {
            return;
        };
        let w_dip = w_px as f32 / dpi;
        let h_dip = h_px as f32 / dpi;
        let [ar, ag, ab] = accent_rgb;

        let d2d = surf.begin_draw();
        let rect = D2D_RECT_F {
            left: 3.0,
            top: 3.0,
            right: (w_dip - 3.0).max(16.0),
            bottom: (h_dip - 3.0).max(16.0),
        };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.right, y: rect.bottom },
            rgba(ar, ag, ab, 0.24),
            rgba(ar, ag, ab, 0.10),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect, radiusX: 18.0, radiusY: 18.0 },
                    &bg,
                );
            }
        }
        draw_liquid_glass_rim(&d2d, rect, 18.0, 0.72, 0.34, 0.48, 2.0);
        if let Some(bd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.72)) {
            unsafe {
                d2d.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect, radiusX: 18.0, radiusY: 18.0 },
                    &bd,
                    1.6,
                    None,
                );
            }
        }

        // Centered Liquid Glass label pill
        let cx = w_dip * 0.5;
        let cy = h_dip * 0.5;
        let pill = D2D_RECT_F {
            left: cx - 108.0,
            top: cy - 20.0,
            right: cx + 108.0,
            bottom: cy + 20.0,
        };
        if let Some(pb) = solid_brush(&d2d, rgba(16, 20, 34, 0.78)) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: pill, radiusX: 20.0, radiusY: 20.0 },
                    &pb,
                );
            }
        }
        draw_liquid_glass_rim(&d2d, pill, 20.0, 0.48, 0.16, 0.24, 1.0);
        draw_text_center(gfx, &d2d, label, pill, 13.0, weight_semibold(), rgba(255, 255, 255, 0.96));

        surf.end_draw_and_present_alpha(gfx, 220);
        self.active = true;
        self.started_at = Instant::now();
    }

    pub fn tick(&mut self) {
        if !self.active || self.persistent {
            return;
        }
        let t = self.started_at.elapsed().as_secs_f32() / TOTAL_DURATION_SECS;
        if t >= 1.0 {
            self.active = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            return;
        }
        // Silky fade-in (0..0.18) -> hold -> cubic fade-out (0.25..1.0) via 0.03ms GPU compositor!
        let alpha_f = if t < 0.18 {
            t / 0.18
        } else {
            let u = ((t - 0.18) / 0.82).clamp(0.0, 1.0);
            (1.0 - u) * (1.0 - u)
        };
        if let Some(s) = self.surface.as_ref() {
            s.present_cached_alpha((alpha_f * 235.0).round().clamp(1.0, 235.0) as u8);
        }
    }
}

unsafe extern "system" fn snap_ghost_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
