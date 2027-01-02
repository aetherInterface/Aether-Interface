//! V7 Internal Real-Time Performance Telemetry HUD (`Ctrl + Alt + Shift + F` / `--perf-hud`)
//!
//! - Zero RAM / zero CPU when closed (`surface` allocated lazily and freed immediately on close).
//! - Click-through (`WS_EX_TRANSPARENT`) top-right Liquid Glass telemetry pill showing:
//!   - Active DWM refresh rate (`Hz`) & target frame budget (`ms`)
//!   - Live animated frame-interval percentiles (`p50`, `p95`, `p99`), UI work `p99`, and dropped `%`
//!   - Real-time 60-sample frame-interval sparkline with budget threshold line
//!   - Process RAM (`MB`), CPU (`%`), and `Reduce Motion` status

use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassExW, SetWindowPos, ShowWindow, CS_HREDRAW,
    CS_VREDRAW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::AppConfig;
use crate::gfx::{
    draw_liquid_glass_rim, draw_soft_shadow, draw_text_center, draw_text_left, draw_text_right,
    linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium, weight_semibold, wide,
    DCompSurface, GfxContext,
};
use crate::media_audio::LiveSystemState;
use crate::motion;
use crate::shell::{get_dpi_scale, get_primary_monitor_rect};

const PERF_HUD_CLASS: &str = "AetherPerfHudV7Wnd";
const CARD_W: f32 = 276.0;
const CARD_H: f32 = 132.0;
const PAD: f32 = 12.0;

pub struct PerfHudWindow {
    hwnd: HWND,
    surface: Option<DCompSurface>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    x_px: i32,
    y_px: i32,
    pub visible: bool,
    last_redraw: Instant,
    dirty: bool,
}

impl PerfHudWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(PERF_HUD_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(perf_hud_wnd_proc),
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
                (CARD_W + PAD * 2.0) as i32,
                (CARD_H + PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            Ok(Self {
                hwnd,
                surface: None,
                dpi_scale: dpi,
                w_px: ((CARD_W + PAD * 2.0) * dpi).round() as u32,
                h_px: ((CARD_H + PAD * 2.0) * dpi).round() as u32,
                x_px: 0,
                y_px: 0,
                visible: false,
                last_redraw: Instant::now() - Duration::from_secs(1),
                dirty: false,
            })
        }
    }

    pub fn toggle(&mut self) {
        if self.visible {
            self.hide();
        } else {
            self.show();
        }
    }

    pub fn show(&mut self) {
        self.visible = true;
        self.dirty = true;
        self.reposition();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.dirty = false;
        self.surface = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn reposition(&mut self) {
        let mon = get_primary_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.w_px = ((CARD_W + PAD * 2.0) * dpi).round() as u32;
        self.h_px = ((CARD_H + PAD * 2.0) * dpi).round() as u32;
        self.x_px = mon.right - self.w_px as i32 - (8.0 * dpi).round() as i32;
        self.y_px = mon.top + (38.0 * dpi).round() as i32;
        unsafe {
            let show_flag = if self.visible { SWP_SHOWWINDOW } else { Default::default() };
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.x_px,
                self.y_px,
                self.w_px as i32,
                self.h_px as i32,
                SWP_NOACTIVATE | show_flag,
            );
        }
        if let Some(s) = self.surface.as_mut() {
            let _ = s.resize_if_needed(self.w_px, self.h_px, dpi);
        }
        self.dirty = true;
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        avg_frame_ms: f32,
    ) {
        if !self.visible {
            return;
        }
        let now = Instant::now();
        if !self.dirty && now.duration_since(self.last_redraw) < Duration::from_millis(120) {
            return;
        }
        self.last_redraw = now;
        self.dirty = false;

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }

        let (p50, p95, p99, work99, dropped_pct, hz) = motion::perf_summary();
        let samples = motion::recent_intervals_ms(60);
        let budget_ms = 1000.0 / hz.max(1.0);
        let [ar, ag, ab] = cfg.accent_rgb();

        let card = D2D_RECT_F {
            left: PAD,
            top: PAD,
            right: PAD + CARD_W,
            bottom: PAD + CARD_H,
        };
        let (d2d, live_bg, is_gpu) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 16.0, true);
            }
            (s.begin_draw(), live_bg, s.is_gpu())
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: card,
            radiusX: 16.0,
            radiusY: 16.0,
        };
        draw_soft_shadow(&d2d, card, 16.0, 9.0, 4.0, 0.36);

        let (bg_top_a, bg_bot_a) = if live_bg { (0.58, 0.72) } else { (0.90, 0.94) };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left, y: card.top },
            D2D_POINT_2F { x: card.left, y: card.bottom },
            rgba(18, 22, 34, bg_top_a),
            rgba(10, 12, 20, bg_bot_a),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(&rr, &bg);
            }
        }
        draw_liquid_glass_rim(&d2d, card, 16.0, 0.32, 0.10, 0.16, 1.0);

        // Header row: AETHER V7 GPU/DIB + Refresh badge
        let mode_lbl = if live_bg {
            "AETHER V7 · WINRT GPU"
        } else if is_gpu {
            "AETHER V7 · GPU"
        } else {
            "AETHER V7 · DIB"
        };
        draw_text_left(
            gfx,
            &d2d,
            mode_lbl,
            D2D_RECT_F {
                left: card.left + 12.0,
                top: card.top + 8.0,
                right: card.left + 152.0,
                bottom: card.top + 24.0,
            },
            10.2,
            weight_bold(),
            rgba(ar, ag, ab, 0.96),
        );
        let hz_badge = if motion::reduce_motion() {
            format!("{:.0} Hz · REDUCED", hz)
        } else {
            format!("{:.0} Hz · {:.1}ms", hz, budget_ms)
        };
        draw_text_right(
            gfx,
            &d2d,
            &hz_badge,
            D2D_RECT_F {
                left: card.left + 140.0,
                top: card.top + 8.0,
                right: card.right - 12.0,
                bottom: card.top + 24.0,
            },
            10.0,
            weight_semibold(),
            rgba(220, 232, 252, 0.86),
        );

        // Metrics row: p50 / p95 / p99 / Work p99 / Drop %
        let drop_col = if dropped_pct <= 1.0 {
            rgba(48, 209, 88, 0.98)
        } else if dropped_pct <= 5.0 {
            rgba(255, 180, 40, 0.98)
        } else {
            rgba(255, 82, 74, 0.98)
        };
        let cols: [(&str, String, windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F); 4] = [
            ("p50", format!("{:.1}ms", p50), rgba(255, 255, 255, 0.95)),
            ("p99", format!("{:.1}ms", p99), if p99 <= budget_ms * 1.25 { rgba(48, 209, 88, 0.96) } else { rgba(255, 180, 40, 0.96) }),
            ("UI p99", format!("{:.2}ms", work99), rgba(140, 205, 255, 0.96)),
            ("Drop", format!("{:.1}%", dropped_pct), drop_col),
        ];
        let cw = (CARD_W - 24.0) / 4.0;
        for (i, (lbl, val, col)) in cols.iter().enumerate() {
            let lx = card.left + 12.0 + i as f32 * cw;
            draw_text_center(
                gfx,
                &d2d,
                lbl,
                D2D_RECT_F { left: lx, top: card.top + 26.0, right: lx + cw, bottom: card.top + 38.0 },
                8.8,
                weight_medium(),
                rgba(190, 204, 224, 0.68),
            );
            draw_text_center(
                gfx,
                &d2d,
                val,
                D2D_RECT_F { left: lx, top: card.top + 38.0, right: lx + cw, bottom: card.top + 54.0 },
                11.0,
                weight_bold(),
                *col,
            );
        }

        // Frame interval sparkline graph (with target frame budget guide)
        let graph = D2D_RECT_F {
            left: card.left + 12.0,
            top: card.top + 58.0,
            right: card.right - 12.0,
            bottom: card.top + 104.0,
        };
        if let Some(gb) = solid_brush(&d2d, rgba(255, 255, 255, 0.045)) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: graph, radiusX: 7.0, radiusY: 7.0 },
                    &gb,
                );
            }
        }
        let max_y_ms = (budget_ms * 2.4).max(16.0);
        let budget_y = graph.bottom - ((budget_ms / max_y_ms).clamp(0.05, 0.92) * (graph.bottom - graph.top));
        if let Some(bl) = solid_brush(&d2d, rgba(48, 209, 88, 0.42)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: graph.left + 4.0, y: budget_y },
                    D2D_POINT_2F { x: graph.right - 4.0, y: budget_y },
                    &bl,
                    0.9,
                    None,
                );
            }
        }
        if !samples.is_empty() {
            let gw = (graph.right - graph.left - 8.0).max(1.0);
            let gh = (graph.bottom - graph.top - 6.0).max(1.0);
            let bar_w = (gw / 60.0).max(2.0);
            let start_x = graph.right - 4.0 - (samples.len() as f32) * bar_w;
            for (idx, &ms) in samples.iter().enumerate() {
                let norm = (ms / max_y_ms).clamp(0.04, 1.0);
                let bh = norm * gh;
                let bx = start_x + idx as f32 * bar_w;
                let col = if ms <= budget_ms * 1.25 {
                    rgba(48, 209, 88, 0.88)
                } else if ms <= budget_ms * 1.75 {
                    rgba(255, 180, 40, 0.92)
                } else {
                    rgba(255, 82, 74, 0.96)
                };
                if let Some(b) = solid_brush(&d2d, col) {
                    let br = D2D_RECT_F {
                        left: bx + 0.4,
                        top: graph.bottom - 3.0 - bh,
                        right: bx + bar_w - 0.6,
                        bottom: graph.bottom - 3.0,
                    };
                    unsafe {
                        d2d.FillRectangle(&br, &b);
                    }
                }
            }
        } else {
            draw_text_center(
                gfx,
                &d2d,
                "Idle (0% GPU) — interact to sample",
                graph,
                9.6,
                weight_medium(),
                rgba(190, 205, 225, 0.55),
            );
        }

        // Footer: RAM · CPU · p95 · Avg
        let foot = format!(
            "RAM {:.0}MB · CPU {:.1}% · p95 {:.1}ms · avg {:.2}ms",
            live.telemetry.own_ram_mb, live.telemetry.own_cpu_pct, p95, avg_frame_ms
        );
        draw_text_left(
            gfx,
            &d2d,
            &foot,
            D2D_RECT_F {
                left: card.left + 12.0,
                top: card.top + 109.0,
                right: card.right - 12.0,
                bottom: card.bottom - 6.0,
            },
            9.2,
            weight_medium(),
            rgba(205, 218, 238, 0.78),
        );

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present_pos_alpha(self.x_px, self.y_px, 255);
        }
    }
}

unsafe extern "system" fn perf_hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
