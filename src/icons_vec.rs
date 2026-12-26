//! Zero-RAM Direct2D Apple SF Symbols–grade Vector Icon Library for Aether Interface Pro (iOS 26 / macOS 26).
//! Replaces blurry/mismatched system font emojis with mathematically exact, crisp DPI-independent vector paths!

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1RenderTarget, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE,
    D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};

use crate::gfx::{draw_polygon_filled, solid_brush, GfxContext};

fn draw_arc(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    start_deg: f32,
    end_deg: f32,
    color: D2D1_COLOR_F,
    stroke_w: f32,
) {
    let Some(brush) = solid_brush(d2d, color) else {
        return;
    };
    let a0 = start_deg.to_radians();
    let a1 = end_deg.to_radians();
    let sweep = (end_deg - start_deg).abs();
    let start = D2D_POINT_2F {
        x: cx + radius * a0.cos(),
        y: cy + radius * a0.sin(),
    };
    let end = D2D_POINT_2F {
        x: cx + radius * a1.cos(),
        y: cy + radius * a1.sin(),
    };
    unsafe {
        if let Ok(path) = gfx.d2d_factory.CreatePathGeometry() {
            if let Ok(sink) = path.Open() {
                sink.BeginFigure(start, D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: end,
                    size: D2D_SIZE_F { width: radius, height: radius },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: if sweep > 180.0 {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                if sink.Close().is_ok() {
                    d2d.DrawGeometry(&path, &brush, stroke_w, &gfx.round_stroke);
                }
            }
        }
    }
}

/// Authentic Apple SF Symbol `wifi` (3 concentric rounded arcs + crisp bottom dot).
pub fn draw_sf_wifi(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let base_y = cy + 5.2 * s;
    let sw = (1.65 * s).clamp(1.2, 3.0);
    draw_arc(gfx, d2d, cx, base_y, 10.6 * s, -136.0, -44.0, color, sw);
    draw_arc(gfx, d2d, cx, base_y, 7.1 * s, -134.0, -46.0, color, sw);
    draw_arc(gfx, d2d, cx, base_y, 3.7 * s, -132.0, -48.0, color, sw);
    if let Some(b) = solid_brush(d2d, color) {
        unsafe {
            d2d.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: base_y - 0.6 * s },
                    radiusX: 1.55 * s,
                    radiusY: 1.55 * s,
                },
                &b,
            );
        }
    }
}

/// Authentic Apple SF Symbol `bluetooth` geometric Nordic rune.
pub fn draw_sf_bluetooth(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.55 * s).clamp(1.1, 2.8);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        let top = D2D_POINT_2F { x: cx, y: cy - 6.8 * s };
        let bot = D2D_POINT_2F { x: cx, y: cy + 6.8 * s };
        let mid_r_t = D2D_POINT_2F { x: cx + 4.4 * s, y: cy - 3.2 * s };
        let mid_r_b = D2D_POINT_2F { x: cx + 4.4 * s, y: cy + 3.2 * s };
        let wing_t = D2D_POINT_2F { x: cx - 4.0 * s, y: cy - 3.2 * s };
        let wing_b = D2D_POINT_2F { x: cx - 4.0 * s, y: cy + 3.2 * s };
        d2d.DrawLine(top, bot, &b, sw, &gfx.round_stroke);
        d2d.DrawLine(top, mid_r_t, &b, sw, &gfx.round_stroke);
        d2d.DrawLine(mid_r_t, wing_b, &b, sw, &gfx.round_stroke);
        d2d.DrawLine(wing_t, mid_r_b, &b, sw, &gfx.round_stroke);
        d2d.DrawLine(mid_r_b, bot, &b, sw, &gfx.round_stroke);
    }
}

/// Authentic Apple SF Symbol `moon.fill` / crescent Focus Do Not Disturb icon.
pub fn draw_sf_moon(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.65 * s).clamp(1.2, 3.0);
    draw_arc(gfx, d2d, cx, cy, 6.2 * s, -52.0, 224.0, color, sw);
    draw_arc(gfx, d2d, cx + 2.6 * s, cy - 2.4 * s, 4.9 * s, 56.0, 198.0, color, sw);
}

/// Authentic Apple SF Symbol `cup.and.saucer` (Caffeine / Keep PC Awake icon).
pub fn draw_sf_caffeine(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.55 * s).clamp(1.1, 2.8);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        let cup = D2D_RECT_F {
            left: cx - 5.6 * s,
            top: cy - 2.0 * s,
            right: cx + 3.4 * s,
            bottom: cy + 5.2 * s,
        };
        d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cup, radiusX: 2.4 * s, radiusY: 2.4 * s }, &b, sw, None);
        // Handle arc on right
        draw_arc(gfx, d2d, cx + 3.6 * s, cy + 1.4 * s, 2.5 * s, -85.0, 85.0, color, sw);
        // Saucer line
        d2d.DrawLine(
            D2D_POINT_2F { x: cx - 6.6 * s, y: cy + 7.2 * s },
            D2D_POINT_2F { x: cx + 5.2 * s, y: cy + 7.2 * s },
            &b,
            sw,
            &gfx.round_stroke,
        );
        // Twin subtle steam wisps
        d2d.DrawLine(
            D2D_POINT_2F { x: cx - 2.5 * s, y: cy - 4.0 * s },
            D2D_POINT_2F { x: cx - 2.5 * s, y: cy - 6.8 * s },
            &b,
            sw * 0.85,
            &gfx.round_stroke,
        );
        d2d.DrawLine(
            D2D_POINT_2F { x: cx + 0.5 * s, y: cy - 4.0 * s },
            D2D_POINT_2F { x: cx + 0.5 * s, y: cy - 6.8 * s },
            &b,
            sw * 0.85,
            &gfx.round_stroke,
        );
    }
}

/// Authentic Apple SF Symbol `gamecontroller` (Game Mode icon).
pub fn draw_sf_gamepad(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.55 * s).clamp(1.1, 2.8);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        let body = D2D_RECT_F {
            left: cx - 7.6 * s,
            top: cy - 4.2 * s,
            right: cx + 7.6 * s,
            bottom: cy + 4.4 * s,
        };
        d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: body, radiusX: 4.2 * s, radiusY: 4.2 * s }, &b, sw, None);
        // Left D-pad cross
        let dx = cx - 3.6 * s;
        d2d.DrawLine(D2D_POINT_2F { x: dx - 2.0 * s, y: cy }, D2D_POINT_2F { x: dx + 2.0 * s, y: cy }, &b, sw * 0.9, &gfx.round_stroke);
        d2d.DrawLine(D2D_POINT_2F { x: dx, y: cy - 2.0 * s }, D2D_POINT_2F { x: dx, y: cy + 2.0 * s }, &b, sw * 0.9, &gfx.round_stroke);
        // Right action dots
        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 2.6 * s, y: cy + 1.1 * s }, radiusX: 1.15 * s, radiusY: 1.15 * s }, &b);
        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 4.8 * s, y: cy - 1.1 * s }, radiusX: 1.15 * s, radiusY: 1.15 * s }, &b);
    }
}

/// Authentic Apple SF Symbol `lock` padlock icon.
pub fn draw_sf_lock(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.6 * s).clamp(1.15, 2.8);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        let body = D2D_RECT_F {
            left: cx - 5.2 * s,
            top: cy - 0.8 * s,
            right: cx + 5.2 * s,
            bottom: cy + 6.8 * s,
        };
        d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: body, radiusX: 2.2 * s, radiusY: 2.2 * s }, &b, sw, None);
        draw_arc(gfx, d2d, cx, cy - 2.2 * s, 3.2 * s, -180.0, 0.0, color, sw);
        d2d.DrawLine(
            D2D_POINT_2F { x: cx - 3.2 * s, y: cy - 2.2 * s },
            D2D_POINT_2F { x: cx - 3.2 * s, y: cy - 0.8 * s },
            &b, sw, &gfx.round_stroke,
        );
        d2d.DrawLine(
            D2D_POINT_2F { x: cx + 3.2 * s, y: cy - 2.2 * s },
            D2D_POINT_2F { x: cx + 3.2 * s, y: cy - 0.8 * s },
            &b, sw, &gfx.round_stroke,
        );
        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy + 3.0 * s }, radiusX: 1.2 * s, radiusY: 1.2 * s }, &b);
    }
}

/// Authentic Apple SF Symbol `viewfinder` / Screenshot Capture icon.
pub fn draw_sf_capture(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.6 * s).clamp(1.15, 2.8);
    let Some(b) = solid_brush(d2d, color) else { return };
    let r = 6.4 * s;
    let arm = 3.2 * s;
    unsafe {
        // 4 crisp viewfinder corners
        for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let x = cx + sx * r;
            let y = cy + sy * r;
            d2d.DrawLine(D2D_POINT_2F { x, y }, D2D_POINT_2F { x: x - sx * arm, y }, &b, sw, &gfx.round_stroke);
            d2d.DrawLine(D2D_POINT_2F { x, y }, D2D_POINT_2F { x, y: y - sy * arm }, &b, sw, &gfx.round_stroke);
        }
        // Center lens ring
        d2d.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 2.5 * s, radiusY: 2.5 * s }, &b, sw * 0.9, None);
    }
}

/// Authentic Apple SF Symbol `power` icon (open ring + vertical stem).
pub fn draw_sf_power(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.75 * s).clamp(1.25, 3.2);
    draw_arc(gfx, d2d, cx, cy + 0.5 * s, 5.8 * s, -52.0, 232.0, color, sw);
    if let Some(b) = solid_brush(d2d, color) {
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: cx, y: cy - 6.8 * s },
                D2D_POINT_2F { x: cx, y: cy - 0.5 * s },
                &b,
                sw,
                &gfx.round_stroke,
            );
        }
    }
}

/// Authentic Apple SF Symbol `arrow.clockwise` (Restart icon).
pub fn draw_sf_restart(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.75 * s).clamp(1.25, 3.2);
    draw_arc(gfx, d2d, cx, cy, 5.8 * s, -48.0, 250.0, color, sw);
    if let Some(b) = solid_brush(d2d, color) {
        let ax = cx + 5.8 * s * (-48.0f32.to_radians()).cos();
        let ay = cy + 5.8 * s * (-48.0f32.to_radians()).sin();
        unsafe {
            d2d.DrawLine(D2D_POINT_2F { x: ax, y: ay }, D2D_POINT_2F { x: ax + 0.6 * s, y: ay - 3.6 * s }, &b, sw, &gfx.round_stroke);
            d2d.DrawLine(D2D_POINT_2F { x: ax, y: ay }, D2D_POINT_2F { x: ax - 3.4 * s, y: ay - 0.8 * s }, &b, sw, &gfx.round_stroke);
        }
    }
}

/// Authentic Apple SF Symbol `sun.max.fill` (Display Brightness Sun).
pub fn draw_sf_sun(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.55 * s).clamp(1.15, 2.8);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 3.7 * s, radiusY: 3.7 * s }, &b);
        for k in 0..8 {
            let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
            let (ca, sa) = (ang.cos(), ang.sin());
            d2d.DrawLine(
                D2D_POINT_2F { x: cx + ca * 5.6 * s, y: cy + sa * 5.6 * s },
                D2D_POINT_2F { x: cx + ca * 7.8 * s, y: cy + sa * 7.8 * s },
                &b,
                sw,
                &gfx.round_stroke,
            );
        }
    }
}

/// Authentic Apple SF Symbol `speaker.wave.2` / `speaker.slash` (Volume & Mute).
pub fn draw_sf_speaker(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    size: f32,
    level: f32,
    muted: bool,
    color: D2D1_COLOR_F,
) {
    let s = size / 18.0;
    let sw = (1.5 * s).clamp(1.1, 2.6);
    let Some(b) = solid_brush(d2d, color) else { return };
    // Crisp filled speaker cone trapezoid
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx - 6.8 * s, y: cy - 2.3 * s },
            D2D_POINT_2F { x: cx - 3.6 * s, y: cy - 2.3 * s },
            D2D_POINT_2F { x: cx + 0.2 * s, y: cy - 5.4 * s },
            D2D_POINT_2F { x: cx + 0.2 * s, y: cy + 5.4 * s },
            D2D_POINT_2F { x: cx - 3.6 * s, y: cy + 2.3 * s },
            D2D_POINT_2F { x: cx - 6.8 * s, y: cy + 2.3 * s },
        ],
        color,
    );
    if muted || level <= 0.004 {
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: cx + 2.6 * s, y: cy - 2.6 * s },
                D2D_POINT_2F { x: cx + 7.2 * s, y: cy + 2.6 * s },
                &b,
                sw,
                &gfx.round_stroke,
            );
            d2d.DrawLine(
                D2D_POINT_2F { x: cx + 7.2 * s, y: cy - 2.6 * s },
                D2D_POINT_2F { x: cx + 2.6 * s, y: cy + 2.6 * s },
                &b,
                sw,
                &gfx.round_stroke,
            );
        }
    } else {
        draw_arc(gfx, d2d, cx + 0.2 * s, cy, 3.6 * s, -48.0, 48.0, color, sw);
        if level > 0.42 {
            draw_arc(gfx, d2d, cx + 0.2 * s, cy, 6.4 * s, -52.0, 52.0, color, sw);
        }
    }
}

/// Authentic Apple SF Symbol `headphones` / AirPods Max audio device icon.
pub fn draw_sf_headphones(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.6 * s).clamp(1.15, 2.8);
    draw_arc(gfx, d2d, cx, cy + 0.5 * s, 6.2 * s, -180.0, 0.0, color, sw);
    if let Some(b) = solid_brush(d2d, color) {
        unsafe {
            let l_cup = D2D_RECT_F {
                left: cx - 7.4 * s,
                top: cy + 0.2 * s,
                right: cx - 4.4 * s,
                bottom: cy + 6.4 * s,
            };
            let r_cup = D2D_RECT_F {
                left: cx + 4.4 * s,
                top: cy + 0.2 * s,
                right: cx + 7.4 * s,
                bottom: cy + 6.4 * s,
            };
            d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: l_cup, radiusX: 1.5 * s, radiusY: 1.5 * s }, &b);
            d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r_cup, radiusX: 1.5 * s, radiusY: 1.5 * s }, &b);
        }
    }
}

/// Authentic Apple SF Symbol `mic.fill` (Microphone icon).
pub fn draw_sf_mic(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, muted: bool, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.5 * s).clamp(1.1, 2.6);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        let cap = D2D_RECT_F {
            left: cx - 2.6 * s,
            top: cy - 6.8 * s,
            right: cx + 2.6 * s,
            bottom: cy + 1.4 * s,
        };
        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cap, radiusX: 2.6 * s, radiusY: 2.6 * s }, &b);
        draw_arc(gfx, d2d, cx, cy - 0.6 * s, 4.8 * s, 10.0, 170.0, color, sw);
        d2d.DrawLine(D2D_POINT_2F { x: cx, y: cy + 4.2 * s }, D2D_POINT_2F { x: cx, y: cy + 7.0 * s }, &b, sw, &gfx.round_stroke);
        d2d.DrawLine(D2D_POINT_2F { x: cx - 2.8 * s, y: cy + 7.0 * s }, D2D_POINT_2F { x: cx + 2.8 * s, y: cy + 7.0 * s }, &b, sw, &gfx.round_stroke);
        if muted {
            d2d.DrawLine(
                D2D_POINT_2F { x: cx - 6.4 * s, y: cy - 6.0 * s },
                D2D_POINT_2F { x: cx + 6.4 * s, y: cy + 6.2 * s },
                &b,
                sw * 1.1,
                &gfx.round_stroke,
            );
        }
    }
}

/// Authentic Apple SF Symbol `backward.end.fill` / `forward.end.fill` media transport arrows.
pub fn draw_sf_media_skip(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    size: f32,
    is_next: bool,
    color: D2D1_COLOR_F,
) {
    let s = size / 16.0;
    let dir = if is_next { 1.0f32 } else { -1.0f32 };
    // Twin sharp Apple media skip triangles
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx - 5.8 * s * dir, y: cy - 4.4 * s },
            D2D_POINT_2F { x: cx - 0.2 * s * dir, y: cy },
            D2D_POINT_2F { x: cx - 5.8 * s * dir, y: cy + 4.4 * s },
        ],
        color,
    );
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx - 0.2 * s * dir, y: cy - 4.4 * s },
            D2D_POINT_2F { x: cx + 5.2 * s * dir, y: cy },
            D2D_POINT_2F { x: cx - 0.2 * s * dir, y: cy + 4.4 * s },
        ],
        color,
    );
    if let Some(b) = solid_brush(d2d, color) {
        let bx = cx + 5.8 * s * dir;
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: bx, y: cy - 4.2 * s },
                D2D_POINT_2F { x: bx, y: cy + 4.2 * s },
                &b,
                (1.7 * s).clamp(1.2, 2.8),
                &gfx.round_stroke,
            );
        }
    }
}

/// Authentic Apple SF Symbol `play.fill` / `pause.fill`.
pub fn draw_sf_play_pause(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    size: f32,
    is_playing: bool,
    color: D2D1_COLOR_F,
) {
    let s = size / 16.0;
    if is_playing {
        if let Some(b) = solid_brush(d2d, color) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - 4.2 * s, top: cy - 5.4 * s, right: cx - 1.2 * s, bottom: cy + 5.4 * s },
                        radiusX: 1.3 * s,
                        radiusY: 1.3 * s,
                    },
                    &b,
                );
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx + 1.2 * s, top: cy - 5.4 * s, right: cx + 4.2 * s, bottom: cy + 5.4 * s },
                        radiusX: 1.3 * s,
                        radiusY: 1.3 * s,
                    },
                    &b,
                );
            }
        }
    } else {
        draw_polygon_filled(
            gfx,
            d2d,
            &[
                D2D_POINT_2F { x: cx - 3.6 * s, y: cy - 5.6 * s },
                D2D_POINT_2F { x: cx + 5.8 * s, y: cy },
                D2D_POINT_2F { x: cx - 3.6 * s, y: cy + 5.6 * s },
            ],
            color,
        );
    }
}

/// Authentic Apple Intelligence 4-point star sparkle (`✦`).
pub fn draw_sf_sparkle(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let r = size * 0.44;
    let m = size * 0.14;
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx, y: cy - r },
            D2D_POINT_2F { x: cx + m, y: cy - m },
            D2D_POINT_2F { x: cx + r, y: cy },
            D2D_POINT_2F { x: cx + m, y: cy + m },
            D2D_POINT_2F { x: cx, y: cy + r },
            D2D_POINT_2F { x: cx - m, y: cy + m },
            D2D_POINT_2F { x: cx - r, y: cy },
            D2D_POINT_2F { x: cx - m, y: cy - m },
        ],
        color,
    );
}

/// Authentic Apple SF Symbol `gearshape` (Settings icon).
pub fn draw_sf_gear(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.55 * s).clamp(1.1, 2.6);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        d2d.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 4.4 * s, radiusY: 4.4 * s }, &b, sw, None);
        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 1.5 * s, radiusY: 1.5 * s }, &b);
        for k in 0..8 {
            let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
            let (ca, sa) = (ang.cos(), ang.sin());
            d2d.DrawLine(
                D2D_POINT_2F { x: cx + ca * 4.8 * s, y: cy + sa * 4.8 * s },
                D2D_POINT_2F { x: cx + ca * 6.9 * s, y: cy + sa * 6.9 * s },
                &b,
                sw * 1.15,
                &gfx.round_stroke,
            );
        }
    }
}

/// Authentic Apple SF Symbol `checkmark` (crisp vector checkmark for menus, audio devices, reminders).
pub fn draw_sf_check(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 16.0;
    let sw = (1.8 * s).clamp(1.2, 3.0);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        d2d.DrawLine(
            D2D_POINT_2F { x: cx - 4.4 * s, y: cy + 0.2 * s },
            D2D_POINT_2F { x: cx - 1.2 * s, y: cy + 3.6 * s },
            &b,
            sw,
            &gfx.round_stroke,
        );
        d2d.DrawLine(
            D2D_POINT_2F { x: cx - 1.2 * s, y: cy + 3.6 * s },
            D2D_POINT_2F { x: cx + 4.8 * s, y: cy - 3.6 * s },
            &b,
            sw,
            &gfx.round_stroke,
        );
    }
}

/// Authentic Apple SF Symbol `magnifyingglass` (Spotlight search icon).
pub fn draw_sf_search(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let sw = (1.75 * s).clamp(1.2, 3.0);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        d2d.DrawEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 1.4 * s, y: cy - 1.4 * s }, radiusX: 4.8 * s, radiusY: 4.8 * s },
            &b,
            sw,
            None,
        );
        d2d.DrawLine(
            D2D_POINT_2F { x: cx + 2.2 * s, y: cy + 2.2 * s },
            D2D_POINT_2F { x: cx + 6.4 * s, y: cy + 6.4 * s },
            &b,
            sw * 1.15,
            &gfx.round_stroke,
        );
    }
}

/// Authentic Apple SF Symbol `switch.2` (iOS 26 / macOS 26 Control Center Dual-Toggle icon).
pub fn draw_sf_control_center(d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        d2d.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx - 6.6 * s, top: cy - 6.0 * s, right: cx + 6.6 * s, bottom: cy - 0.8 * s },
                radiusX: 2.6 * s,
                radiusY: 2.6 * s,
            },
            &b,
            (1.3 * s).clamp(1.0, 2.2),
            None,
        );
        d2d.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 3.6 * s, y: cy - 3.4 * s }, radiusX: 1.9 * s, radiusY: 1.9 * s },
            &b,
        );
        d2d.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx - 6.6 * s, top: cy + 0.8 * s, right: cx + 6.6 * s, bottom: cy + 6.0 * s },
                radiusX: 2.6 * s,
                radiusY: 2.6 * s,
            },
            &b,
            (1.3 * s).clamp(1.0, 2.2),
            None,
        );
        d2d.FillEllipse(
            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 3.6 * s, y: cy + 3.4 * s }, radiusX: 1.9 * s, radiusY: 1.9 * s },
            &b,
        );
    }
}

/// Authentic Apple SF Symbol `square.grid.2x2` / Mission Control / Windows overview icon.
pub fn draw_sf_windows_grid(d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let Some(b) = solid_brush(d2d, color) else { return };
    let sw = (1.4 * s).clamp(1.0, 2.4);
    let rects = [
        D2D_RECT_F { left: cx - 6.8 * s, top: cy - 5.4 * s, right: cx - 0.8 * s, bottom: cy - 0.6 * s },
        D2D_RECT_F { left: cx + 0.8 * s, top: cy - 5.4 * s, right: cx + 6.8 * s, bottom: cy + 0.4 * s },
        D2D_RECT_F { left: cx - 6.8 * s, top: cy + 1.0 * s, right: cx - 0.8 * s, bottom: cy + 5.6 * s },
        D2D_RECT_F { left: cx + 0.8 * s, top: cy + 1.8 * s, right: cx + 6.8 * s, bottom: cy + 5.6 * s },
    ];
    unsafe {
        for r in rects {
            d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 1.6 * s, radiusY: 1.6 * s }, &b, sw, None);
        }
    }
}

/// Authentic Apple SF Symbol `capslock` upward outlined arrow + base bar (for Liquid Glass OSD HUD).
pub fn draw_sf_capslock(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, filled: bool, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let Some(b) = solid_brush(d2d, color) else { return };
    let pts = [
        D2D_POINT_2F { x: cx, y: cy - 6.6 * s },
        D2D_POINT_2F { x: cx + 6.2 * s, y: cy - 0.2 * s },
        D2D_POINT_2F { x: cx + 2.8 * s, y: cy - 0.2 * s },
        D2D_POINT_2F { x: cx + 2.8 * s, y: cy + 3.2 * s },
        D2D_POINT_2F { x: cx - 2.8 * s, y: cy + 3.2 * s },
        D2D_POINT_2F { x: cx - 2.8 * s, y: cy - 0.2 * s },
        D2D_POINT_2F { x: cx - 6.2 * s, y: cy - 0.2 * s },
    ];
    if filled {
        draw_polygon_filled(gfx, d2d, &pts, color);
    } else {
        unsafe {
            let sw = (1.5 * s).clamp(1.1, 2.5);
            for i in 0..pts.len() {
                d2d.DrawLine(pts[i], pts[(i + 1) % pts.len()], &b, sw, &gfx.round_stroke);
            }
        }
    }
    unsafe {
        d2d.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: cx - 3.2 * s, top: cy + 4.8 * s, right: cx + 3.2 * s, bottom: cy + 6.9 * s },
                radiusX: 1.0 * s,
                radiusY: 1.0 * s,
            },
            &b,
        );
    }
}

/// Authentic Apple SF Symbol `circle.lefthalf.filled` (Dark / Light Appearance toggle orb).
pub fn draw_sf_dark_mode_half(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let r = (size * 0.42).max(4.0);
    let sw = (size / 11.0).clamp(1.2, 2.2);
    let Some(b) = solid_brush(d2d, color) else { return };
    unsafe {
        d2d.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            &b,
            sw,
            None,
        );
    }
    // Fill right half crescent cleanly using polygon fan
    let mut pts = Vec::with_capacity(14);
    let ir = (r - sw * 0.45).max(2.0);
    for i in 0..=12 {
        let ang = -std::f32::consts::FRAC_PI_2 + (i as f32 / 12.0) * std::f32::consts::PI;
        pts.push(D2D_POINT_2F {
            x: cx + ang.cos() * ir,
            y: cy + ang.sin() * ir,
        });
    }
    draw_polygon_filled(gfx, d2d, &pts, color);
}

/// Authentic Apple SF Symbol `eyedropper` (Color Picker loupe orb).
pub fn draw_sf_eyedropper(gfx: &GfxContext, d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let s = size / 18.0;
    let Some(b) = solid_brush(d2d, color) else { return };
    let sw = (1.65 * s).clamp(1.2, 2.4);
    unsafe {
        // Diagonal dropper shaft from bottom-left tip to upper-right bulb
        d2d.DrawLine(
            D2D_POINT_2F { x: cx - 5.8 * s, y: cy + 5.8 * s },
            D2D_POINT_2F { x: cx + 2.4 * s, y: cy - 2.4 * s },
            &b,
            sw * 1.1,
            &gfx.round_stroke,
        );
        // Crossbar collar
        d2d.DrawLine(
            D2D_POINT_2F { x: cx - 0.6 * s, y: cy - 3.6 * s },
            D2D_POINT_2F { x: cx + 3.6 * s, y: cy + 0.6 * s },
            &b,
            sw,
            &gfx.round_stroke,
        );
        // Bulb head
        d2d.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx + 4.2 * s, y: cy - 4.2 * s },
                radiusX: 2.5 * s,
                radiusY: 2.5 * s,
            },
            &b,
        );
    }
}

/// Authentic macOS Launchpad 3x3 rounded squircle grid glyph.
pub fn draw_sf_launchpad_grid(d2d: &ID2D1RenderTarget, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let Some(b) = solid_brush(d2d, color) else { return };
    let cell = size * 0.22;
    let step = size * 0.31;
    let rad = (cell * 0.30).max(1.2);
    unsafe {
        for r in -1..=1 {
            for c in -1..=1 {
                let x = cx + c as f32 * step;
                let y = cy + r as f32 * step;
                let rect = D2D_RECT_F {
                    left: x - cell * 0.5,
                    top: y - cell * 0.5,
                    right: x + cell * 0.5,
                    bottom: y + cell * 0.5,
                };
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect, radiusX: rad, radiusY: rad },
                    &b,
                );
            }
        }
    }
}
