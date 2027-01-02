use super::*;
pub(super) fn render_ios_weather(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    net: &SharedNetState,
) {
    let w = &net.weather;
    draw_soft_shadow(d2d, card, CARD_RADIUS, 9.0, 4.0, 0.44);
    if w.city.is_empty() {
        draw_text_center(gfx, d2d, tr(cfg.language, "Clima no disponible", "Weather unavailable"),
            card, 14.0, weight_medium(), rgba(255, 255, 255, 0.85));
        return;
    }

    let lt_now = unsafe { GetLocalTime() };
    let now_mins = lt_now.wHour as i32 * 60 + lt_now.wMinute as i32;
    let is_twilight = w.wmo_code < 51 && is_twilight_window(now_mins, &w.sunrise, &w.sunset);

    let (top_c, bot_c) = if is_twilight {
        // Authentic iPhone Apple Weather Golden-Hour / Twilight Sky Gradient!
        (rgba(42, 34, 92, 0.96), rgba(214, 112, 68, 0.93))
    } else if !w.is_day {
        (rgba(14, 24, 54, 0.95), rgba(32, 52, 102, 0.93))
    } else if w.wmo_code >= 51 {
        (rgba(38, 58, 86, 0.95), rgba(64, 88, 120, 0.93))
    } else if w.wmo_code >= 3 {
        (rgba(62, 94, 136, 0.94), rgba(94, 126, 166, 0.91))
    } else {
        (rgba(28, 112, 218, 0.95), rgba(92, 168, 248, 0.91))
    };

    let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS };
    if let Some(bg) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: card.left, y: card.top },
        D2D_POINT_2F { x: card.left, y: card.bottom },
        top_c,
        bot_c,
    ) {
        unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
    }

    // Authentic Apple Weather Atmospheric Sky Layer — strictly clipped inside CARD_RADIUS so light NEVER leaks outside!
    let cw = card.right - card.left;
    with_rounded_clip(gfx, d2d, card, CARD_RADIUS, || {
        if is_twilight {
            draw_soft_glow_ellipse(d2d, card.left + cw * 0.52, card.bottom - 18.0, cw * 0.62, 54.0, 255, 174, 96, 0.30);
        } else if !w.is_day {
            draw_soft_glow_ellipse(d2d, card.right - 34.0, card.top + 32.0, 56.0, 44.0, 128, 172, 255, 0.22);
            if let Some(sb) = solid_brush(d2d, rgba(255, 255, 255, 0.58)) {
                for &(fx, dy, r) in &[(0.74, 22.0, 1.2), (0.86, 36.0, 0.9), (0.64, 42.0, 1.0), (0.91, 18.0, 1.1), (0.54, 18.0, 0.85)] {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: card.left + cw * fx, y: card.top + dy }, radiusX: r, radiusY: r }, &sb);
                    }
                }
            }
        } else if w.wmo_code >= 51 {
            // Subtle diagonal atmospheric rain mist streaks
            if let Some(rb) = solid_brush(d2d, rgba(210, 232, 255, 0.16)) {
                for &(fx, dy, len) in &[(0.55, 16.0, 22.0), (0.68, 28.0, 26.0), (0.80, 14.0, 20.0), (0.90, 34.0, 24.0)] {
                    let rx = card.left + cw * fx;
                    let ry = card.top + dy;
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: rx, y: ry },
                            D2D_POINT_2F { x: rx - 5.0, y: ry + len },
                            &rb,
                            1.1,
                            &gfx.round_stroke,
                        );
                    }
                }
            }
        } else {
            // Silky continuous warm daytime sky glow strictly clipped inside rounded corner!
            draw_soft_glow_ellipse(d2d, card.right - 26.0, card.top + 24.0, 68.0, 54.0, 255, 234, 168, 0.30);
        }
    });

    if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.26)) {
        unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.0, None); }
    }
    if let Some(hl) = solid_brush(d2d, rgba(255, 255, 255, 0.42)) {
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: card.left + 20.0, y: card.top + 1.0 },
                D2D_POINT_2F { x: card.right - 20.0, y: card.top + 1.0 },
                &hl,
                0.9,
                None,
            );
        }
    }

    let pad = 16.0;
    let hl = match cfg.language {
        Language::Es => format!("Máx: {:.0}°  Mín: {:.0}°", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c)),
        Language::En => format!("H:{:.0}°  L:{:.0}°", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c)),
    };

    if sz == WidgetSize::Small {
        draw_text_left(gfx, d2d, &w.city, D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.right - 34.0, bottom: card.top + 34.0 }, 15.0, weight_semibold(), rgba(255, 255, 255, 0.98));
        draw_location_arrow(gfx, d2d, card.left + pad, card.top + 23.5, &w.city, 15.0, card.right - 22.0);
        draw_text_left(gfx, d2d, &format!("{:.0}°", cfg.display_temp(w.temp_c)), D2D_RECT_F { left: card.left + pad - 2.0, top: card.top + 32.0, right: card.right - pad, bottom: card.top + 92.0 }, 48.0, weight_light(), rgba(255, 255, 255, 0.99));
        draw_ios_weather_glyph(d2d, card.left + pad + 11.0, card.bottom - 58.0, w.wmo_code, w.is_day, 1.0);
        draw_text_left(gfx, d2d, &w.condition, D2D_RECT_F { left: card.left + pad, top: card.bottom - 44.0, right: card.right - pad, bottom: card.bottom - 26.0 }, 12.2, weight_semibold(), rgba(255, 255, 255, 0.95));
        draw_text_left(gfx, d2d, &hl, D2D_RECT_F { left: card.left + pad, top: card.bottom - 27.0, right: card.right - pad, bottom: card.bottom - 11.0 }, 11.8, weight_medium(), rgba(255, 255, 255, 0.85));
        return;
    }

    // Medium & Large shared Top Header + 6-Hour Hourly Strip
    draw_text_left(gfx, d2d, &w.city, D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.left + 210.0, bottom: card.top + 34.0 }, 15.5, weight_semibold(), rgba(255, 255, 255, 0.98));
    draw_location_arrow(gfx, d2d, card.left + pad, card.top + 24.0, &w.city, 15.5, card.left + 216.0);
    draw_text_left(gfx, d2d, &format!("{:.0}°", cfg.display_temp(w.temp_c)), D2D_RECT_F { left: card.left + pad - 2.0, top: card.top + 32.0, right: card.left + 150.0, bottom: card.top + 88.0 }, 44.0, weight_light(), rgba(255, 255, 255, 0.99));

    draw_ios_weather_glyph(d2d, card.right - pad - 14.0, card.top + 28.0, w.wmo_code, w.is_day, 1.05);
    draw_text_right(gfx, d2d, &w.condition, D2D_RECT_F { left: card.left + 156.0, top: card.top + 45.0, right: card.right - pad, bottom: card.top + 64.0 }, 12.5, weight_semibold(), rgba(255, 255, 255, 0.96));
    draw_text_right(gfx, d2d, &hl, D2D_RECT_F { left: card.left + 156.0, top: card.top + 64.0, right: card.right - pad, bottom: card.top + 82.0 }, 11.8, weight_medium(), rgba(255, 255, 255, 0.84));

    // Hairline separator
    if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
        unsafe {
            d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: card.top + 92.0 }, D2D_POINT_2F { x: card.right - pad, y: card.top + 92.0 }, &dv, 0.8, None);
        }
    }

    // 6-Hour Hourly Forecast Row (exact iOS 18 Weather Medium layout!)
    let h_count = w.hourly.len().clamp(1, 6);
    let col_w = (card.right - card.left - pad * 2.0) / (h_count as f32);
    for (i, hr) in w.hourly.iter().take(6).enumerate() {
        let left = card.left + pad + i as f32 * col_w;
        let right = left + col_w;
        draw_text_center(gfx, d2d, &hr.hour_label, D2D_RECT_F { left, top: card.top + 98.0, right, bottom: card.top + 114.0 }, 10.8, weight_semibold(), rgba(255, 255, 255, 0.82));
        draw_ios_weather_glyph(d2d, (left + right) * 0.5, card.top + 131.0, hr.wmo_code, hr.is_day, 0.78);
        draw_text_center(gfx, d2d, &format!("{:.0}°", cfg.display_temp(hr.temp_c)), D2D_RECT_F { left, top: card.top + 146.0, right, bottom: card.top + 166.0 }, 13.0, weight_semibold(), rgba(255, 255, 255, 0.98));
    }

    // Large (2x2): Add 5-Day iPhone Forecast with Authentic iOS Gradient Bars + Live Current Dot + Telemetry Strip!
    if sz == WidgetSize::Large && !w.daily.is_empty() {
        let div_y = card.top + 172.0;
        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
            unsafe {
                d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: div_y }, D2D_POINT_2F { x: card.right - pad, y: div_y }, &dv, 0.8, None);
            }
        }
        let mut g_min = f32::MAX;
        let mut g_max = f32::MIN;
        for d in w.daily.iter().take(5) {
            if d.low_c < g_min { g_min = d.low_c; }
            if d.high_c > g_max { g_max = d.high_c; }
        }
        let span = (g_max - g_min).max(1.0);
        let row_h = (card.bottom - div_y - 38.0) / (w.daily.len().clamp(1, 5) as f32);

        for (i, d) in w.daily.iter().take(5).enumerate() {
            let ry = div_y + 4.0 + i as f32 * row_h;
            let cy = ry + row_h * 0.5;
            draw_text_left(gfx, d2d, &d.day_label, D2D_RECT_F { left: card.left + pad, top: ry, right: card.left + 74.0, bottom: ry + row_h }, 12.6, weight_semibold(), rgba(255, 255, 255, 0.96));
            draw_ios_weather_glyph(d2d, card.left + 96.0, cy, d.wmo_code, true, 0.70);
            draw_text_right(gfx, d2d, &format!("{:.0}°", cfg.display_temp(d.low_c)), D2D_RECT_F { left: card.left + 116.0, top: ry, right: card.left + 154.0, bottom: ry + row_h }, 12.0, weight_medium(), rgba(255, 255, 255, 0.68));

            let bar_l = card.left + 164.0;
            let bar_r = card.right - 56.0;
            let bar_w = (bar_r - bar_l).max(20.0);
            let track = D2D_RECT_F { left: bar_l, top: cy - 2.6, right: bar_r, bottom: cy + 2.6 };
            if let Some(tb) = solid_brush(d2d, rgba(0, 0, 0, 0.22)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: track, radiusX: 2.6, radiusY: 2.6 }, &tb); }
            }
            let f0 = ((d.low_c - g_min) / span).clamp(0.0, 1.0);
            let f1 = ((d.high_c - g_min) / span).clamp(f0 + 0.12, 1.0);
            let fill = D2D_RECT_F { left: bar_l + f0 * bar_w, top: cy - 2.6, right: (bar_l + f1 * bar_w).min(bar_r), bottom: cy + 2.6 };
            if let Some(gb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: bar_l, y: cy },
                D2D_POINT_2F { x: bar_r, y: cy },
                rgba(104, 206, 255, 0.98),
                rgba(255, 162, 54, 0.98),
            ) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fill, radiusX: 2.6, radiusY: 2.6 }, &gb); }
            }
            // Iconic iOS Weather glowing white current-temp dot on Today's bar!
            if i == 0 {
                let ft = ((w.temp_c - g_min) / span).clamp(f0, f1);
                let dx = bar_l + ft * bar_w;
                if let Some(wb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: dx, y: cy }, radiusX: 3.4, radiusY: 3.4 }, &wb);
                    }
                }
            }

            draw_text_right(gfx, d2d, &format!("{:.0}°", cfg.display_temp(d.high_c)), D2D_RECT_F { left: card.right - 52.0, top: ry, right: card.right - pad, bottom: ry + row_h }, 12.2, weight_semibold(), rgba(255, 255, 255, 0.98));
        }

        // Bottom frosted telemetry pill: Feels Like · Humidity · Wind
        let pill_r = D2D_RECT_F {
            left: card.left + pad,
            top: card.bottom - 30.0,
            right: card.right - pad,
            bottom: card.bottom - 10.0,
        };
        if let Some(pbg) = solid_brush(d2d, rgba(0, 0, 0, 0.18)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pill_r, radiusX: 8.0, radiusY: 8.0 }, &pbg); }
        }
        let metrics = match cfg.language {
            Language::Es => format!(
                "Sens. {:.0}°  ·  ↑{} ↓{}  ·  Hum {}%",
                cfg.display_temp(w.feels_like_c),
                w.sunrise,
                w.sunset,
                w.humidity_pct
            ),
            Language::En => format!(
                "Feels {:.0}°  ·  ↑{} ↓{}  ·  Hum {}%",
                cfg.display_temp(w.feels_like_c),
                w.sunrise,
                w.sunset,
                w.humidity_pct
            ),
        };
        draw_text_center(gfx, d2d, &metrics, pill_r, 10.5, weight_semibold(), rgba(255, 255, 255, 0.90));
    }
}

pub(super) fn draw_location_arrow(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    text_x: f32,
    cy: f32,
    city: &str,
    font_size: f32,
    max_x: f32,
) {
    let (cw, _) = gfx.measure_text(city, font_size, weight_semibold());
    let ax = (text_x + cw + 7.0).min(max_x);
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: ax - 4.0, y: cy + 0.5 },
            D2D_POINT_2F { x: ax + 4.5, y: cy - 4.0 },
            D2D_POINT_2F { x: ax + 0.5, y: cy + 4.5 },
            D2D_POINT_2F { x: ax - 0.5, y: cy + 0.5 },
        ],
        rgba(255, 255, 255, 0.92),
    );
}

pub(super) fn draw_ios_weather_glyph(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    wmo: i64,
    is_day: bool,
    sc: f32,
) {
    let show_sun = is_day && wmo <= 2;
    let show_moon = !is_day && wmo <= 2;
    let show_cloud = wmo >= 1;
    let show_rain = wmo >= 51;

    if show_sun {
        let sx = if show_cloud { cx + 4.5 * sc } else { cx };
        let sy = if show_cloud { cy - 2.8 * sc } else { cy };
        if let Some(glow) = solid_brush(d2d, rgba(255, 214, 68, 0.30)) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: sx, y: sy }, radiusX: 10.5 * sc, radiusY: 10.5 * sc }, &glow); }
        }
        if let Some(sun) = solid_brush(d2d, rgba(255, 216, 62, 1.0)) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: sx, y: sy }, radiusX: 7.0 * sc, radiusY: 7.0 * sc }, &sun); }
        }
    } else if show_moon {
        if let Some(moon) = solid_brush(d2d, rgba(242, 245, 255, 0.96)) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 6.8 * sc, radiusY: 6.8 * sc }, &moon); }
        }
        if let Some(cut) = solid_brush(d2d, rgba(24, 40, 78, 0.96)) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 3.6 * sc, y: cy - 2.0 * sc }, radiusX: 6.0 * sc, radiusY: 6.0 * sc }, &cut); }
        }
    }

    if show_cloud {
        if let Some(cl) = solid_brush(d2d, rgba(255, 255, 255, 0.95)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 4.2 * sc, y: cy + 2.2 * sc }, radiusX: 4.8 * sc, radiusY: 4.2 * sc }, &cl);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 1.4 * sc, y: cy + 0.4 * sc }, radiusX: 5.8 * sc, radiusY: 5.2 * sc }, &cl);
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 7.2 * sc, y: cy + 2.8 * sc }, radiusX: 4.2 * sc, radiusY: 3.8 * sc }, &cl);
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 8.2 * sc,
                            top: cy + 1.8 * sc,
                            right: cx + 11.0 * sc,
                            bottom: cy + 6.8 * sc,
                        },
                        radiusX: 2.4 * sc,
                        radiusY: 2.4 * sc,
                    },
                    &cl,
                );
            }
        }
    }

    if show_rain {
        if let Some(rb) = solid_brush(d2d, rgba(132, 206, 255, 0.96)) {
            unsafe {
                for &dx in &[-3.8f32, 1.4, 6.6] {
                    d2d.DrawLine(
                        D2D_POINT_2F { x: cx + dx * sc, y: cy + 8.2 * sc },
                        D2D_POINT_2F { x: cx + (dx - 1.5) * sc, y: cy + 11.8 * sc },
                        &rb,
                        1.4,
                        None,
                    );
                }
            }
        }
    }
}

/// Exact day-of-week (0=Mon..6=Sun) for any Gregorian date (Sakamoto's algorithm).
pub(super) fn weekday_monday_zero(y: i32, m: i32, d: i32) -> i32 {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let yr = if m < 3 { y - 1 } else { y };
    let sun0 = (yr + yr / 4 - yr / 100 + yr / 400 + t[(m - 1) as usize] + d) % 7;
    (sun0 + 6) % 7 // 0=Monday .. 6=Sunday
}

pub(super) fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0) { 29 } else { 28 }
        }
        _ => 30,
    }
}

/// 2. iPhone Calendar Widget (S: Day+2 events | M: Side-by-side Day + Up Next | L: Interactive Multi-Month Grid + Day Picker!)
pub(super) fn render_ios_calendar(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    month_offset: i32,
    selected_day: Option<(i32, i32, i32)>,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let pad = 16.0;
    let lt = unsafe { GetLocalTime() };

    let days_es = ["DOMINGO", "LUNES", "MARTES", "MIÉRCOLES", "JUEVES", "VIERNES", "SÁBADO"];
    let days_en = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"];
    let months_es = ["ENERO", "FEBRERO", "MARZO", "ABRIL", "MAYO", "JUNIO", "JULIO", "AGOSTO", "SEPTIEMBRE", "OCTUBRE", "NOVIEMBRE", "DICIEMBRE"];
    let months_en = ["JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER"];
    let day_name = match cfg.language {
        Language::Es => days_es[(lt.wDayOfWeek as usize) % 7],
        Language::En => days_en[(lt.wDayOfWeek as usize) % 7],
    };
    let mon_name = match cfg.language {
        Language::Es => months_es[(lt.wMonth.saturating_sub(1) as usize) % 12],
        Language::En => months_en[(lt.wMonth.saturating_sub(1) as usize) % 12],
    };

    let pending: Vec<&str> = cfg.reminders.iter().filter(|r| !r.done).map(|r| r.text.as_str()).collect();
    let accents = [rgba(10, 132, 255, 0.98), rgba(255, 159, 10, 0.98), rgba(48, 209, 88, 0.98), rgba(191, 90, 242, 0.98)];
    let pill_bg = match cfg.widget_style {
        WidgetStyle::Light => rgba(0, 0, 0, 0.055),
        _ => rgba(255, 255, 255, 0.075),
    };

    match sz {
        WidgetSize::Small => {
            let mon_short: String = mon_name.chars().take(3).collect();
            draw_text_left(gfx, d2d, day_name, D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.right - 46.0, bottom: card.top + 30.0 }, 11.0, weight_bold(), rgba(255, 69, 58, 0.98));
            draw_text_right(gfx, d2d, &mon_short, D2D_RECT_F { left: card.right - 52.0, top: card.top + 14.0, right: card.right - pad, bottom: card.top + 30.0 }, 10.5, weight_semibold(), muted);
            draw_text_left(gfx, d2d, &format!("{}", lt.wDay), D2D_RECT_F { left: card.left + pad, top: card.top + 28.0, right: card.right - pad, bottom: card.top + 82.0 }, 42.0, weight_semibold(), primary);
            if pending.is_empty() {
                draw_mini_week_strip(
                    gfx,
                    d2d,
                    D2D_RECT_F { left: card.left + 12.0, top: card.top + 88.0, right: card.right - 12.0, bottom: card.top + 132.0 },
                    lt.wYear as i32,
                    lt.wMonth as i32,
                    lt.wDay as i32,
                    cfg.language,
                    primary,
                    muted,
                );
                draw_text_left(gfx, d2d, tr(cfg.language, "Sin eventos hoy", "No events today"), D2D_RECT_F { left: card.left + pad, top: card.bottom - 30.0, right: card.right - pad, bottom: card.bottom - 12.0 }, 11.2, weight_medium(), muted);
            } else {
                for (i, text) in pending.iter().take(2).enumerate() {
                    let py = card.top + 92.0 + i as f32 * 34.0;
                    draw_event_pill(gfx, d2d, D2D_RECT_F { left: card.left + pad, top: py, right: card.right - pad, bottom: py + 28.0 }, text, pill_bg, accents[i % 4], primary);
                }
            }
        }
        WidgetSize::Medium => {
            let split_x = card.left + 146.0;
            draw_text_left(gfx, d2d, day_name, D2D_RECT_F { left: card.left + pad, top: card.top + 16.0, right: split_x - 8.0, bottom: card.top + 34.0 }, 11.5, weight_bold(), rgba(255, 69, 58, 0.98));
            draw_text_left(gfx, d2d, &format!("{}", lt.wDay), D2D_RECT_F { left: card.left + pad, top: card.top + 34.0, right: split_x - 8.0, bottom: card.top + 102.0 }, 54.0, weight_semibold(), primary);
            draw_text_left(gfx, d2d, mon_name, D2D_RECT_F { left: card.left + pad, top: card.bottom - 50.0, right: split_x - 8.0, bottom: card.bottom - 32.0 }, 10.5, weight_semibold(), muted);
            draw_text_left(gfx, d2d, &format!("{:02}:{:02}", lt.wHour, lt.wMinute), D2D_RECT_F { left: card.left + pad, top: card.bottom - 32.0, right: split_x - 8.0, bottom: card.bottom - 14.0 }, 13.0, weight_semibold(), primary);

            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: split_x, y: card.top + 16.0 }, D2D_POINT_2F { x: split_x, y: card.bottom - 16.0 }, &dv, 0.8, None); }
            }
            draw_text_left(gfx, d2d, tr(cfg.language, "PRÓXIMAMENTE", "UP NEXT"), D2D_RECT_F { left: split_x + 14.0, top: card.top + 15.0, right: card.right - pad, bottom: card.top + 31.0 }, 10.2, weight_bold(), muted);
            if pending.is_empty() {
                draw_mini_week_strip(
                    gfx,
                    d2d,
                    D2D_RECT_F { left: split_x + 12.0, top: card.top + 42.0, right: card.right - 12.0, bottom: card.top + 96.0 },
                    lt.wYear as i32,
                    lt.wMonth as i32,
                    lt.wDay as i32,
                    cfg.language,
                    primary,
                    muted,
                );
                let clear_pill = D2D_RECT_F {
                    left: split_x + 14.0,
                    top: card.bottom - 48.0,
                    right: card.right - pad,
                    bottom: card.bottom - 18.0,
                };
                if let Some(pb) = solid_brush(d2d, pill_bg) {
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: clear_pill, radiusX: 9.0, radiusY: 9.0 },
                            &pb,
                        );
                    }
                }
                draw_text_center(
                    gfx,
                    d2d,
                    tr(cfg.language, "Todo despejado para hoy", "All clear for today"),
                    clear_pill,
                    11.6,
                    weight_medium(),
                    muted,
                );
            } else {
                for (i, text) in pending.iter().take(4).enumerate() {
                    let py = card.top + 36.0 + i as f32 * 31.0;
                    draw_event_pill(gfx, d2d, D2D_RECT_F { left: split_x + 14.0, top: py, right: card.right - pad, bottom: py + 26.0 }, text, pill_bg, accents[i % 4], primary);
                }
            }
        }
        WidgetSize::Large => {
            // Top Half: Authentic iOS Interactive Multi-Month Calendar Grid!
            let total_m = (lt.wYear as i32) * 12 + (lt.wMonth as i32 - 1) + month_offset;
            let disp_y = total_m.div_euclid(12);
            let disp_m = total_m.rem_euclid(12) + 1;
            let disp_mon_name = match cfg.language {
                Language::Es => months_es[((disp_m - 1) as usize) % 12],
                Language::En => months_en[((disp_m - 1) as usize) % 12],
            };
            draw_text_left(gfx, d2d, &format!("{} {}", disp_mon_name, disp_y), D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.right - 130.0, bottom: card.top + 34.0 }, 13.0, weight_bold(), rgba(255, 69, 58, 0.98));

            // Interactive Month Nav Controls (<  >  and Hoy)
            let nav_bg = match cfg.widget_style {
                WidgetStyle::Light => rgba(0, 0, 0, 0.08),
                _ => rgba(255, 255, 255, 0.10),
            };
            if month_offset != 0 || selected_day.is_some() {
                let hr = D2D_RECT_F { left: card.right - 122.0, top: card.top + 14.0, right: card.right - 84.0, bottom: card.top + 34.0 };
                if let Some(b) = solid_brush(d2d, rgba(255, 69, 58, 0.22)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: hr, radiusX: 7.0, radiusY: 7.0 }, &b); }
                }
                draw_text_center(gfx, d2d, tr(cfg.language, "Hoy", "Now"), hr, 10.2, weight_bold(), rgba(255, 105, 97, 0.98));
            }
            let prev_r = D2D_RECT_F { left: card.right - 76.0, top: card.top + 14.0, right: card.right - 48.0, bottom: card.top + 34.0 };
            let next_r = D2D_RECT_F { left: card.right - 44.0, top: card.top + 14.0, right: card.right - 16.0, bottom: card.top + 34.0 };
            if let Some(b) = solid_brush(d2d, nav_bg) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_r, radiusX: 7.0, radiusY: 7.0 }, &b);
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: next_r, radiusX: 7.0, radiusY: 7.0 }, &b);
                }
            }
            draw_text_center(gfx, d2d, "‹", prev_r, 14.0, weight_bold(), primary);
            draw_text_center(gfx, d2d, "›", next_r, 14.0, weight_bold(), primary);

            let headers = match cfg.language {
                Language::Es => ["L", "M", "X", "J", "V", "S", "D"],
                Language::En => ["M", "T", "W", "T", "F", "S", "S"],
            };
            let grid_w = card.right - card.left - pad * 2.0;
            let cell_w = grid_w / 7.0;
            let hdr_y = card.top + 40.0;
            for (c, &h) in headers.iter().enumerate() {
                let x = card.left + pad + c as f32 * cell_w;
                draw_text_center(gfx, d2d, h, D2D_RECT_F { left: x, top: hdr_y, right: x + cell_w, bottom: hdr_y + 18.0 }, 10.5, weight_bold(), muted);
            }

            let first_col = weekday_monday_zero(disp_y, disp_m, 1);
            let total_days = days_in_month(disp_y, disp_m);
            let cell_h = 26.0;
            let start_y = hdr_y + 20.0;

            for d in 1..=total_days {
                let slot = (first_col + d - 1) as usize;
                let col = (slot % 7) as f32;
                let row = (slot / 7) as f32;
                let x = card.left + pad + col * cell_w;
                let y = start_y + row * cell_h;
                let is_today = month_offset == 0 && d as u16 == lt.wDay;
                let is_selected = selected_day == Some((disp_y, disp_m, d));
                if is_today {
                    if let Some(tb) = solid_brush(d2d, rgba(255, 69, 58, 0.98)) {
                        unsafe {
                            d2d.FillEllipse(
                                &D2D1_ELLIPSE { point: D2D_POINT_2F { x: x + cell_w * 0.5, y: y + cell_h * 0.5 }, radiusX: 10.5, radiusY: 10.5 },
                                &tb,
                            );
                        }
                    }
                    // Subtle iOS event indicator dots under Today when pending reminders exist
                    let dot_n = pending.len().min(3);
                    if dot_n > 0 {
                        let cx0 = x + cell_w * 0.5 - (dot_n as f32 - 1.0) * 2.5;
                        for di in 0..dot_n {
                            if let Some(db) = solid_brush(d2d, accents[di % 4]) {
                                unsafe {
                                    d2d.FillEllipse(
                                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx0 + di as f32 * 5.0, y: y + cell_h - 1.2 }, radiusX: 1.5, radiusY: 1.5 },
                                        &db,
                                    );
                                }
                            }
                        }
                    }
                } else if is_selected {
                    let [ar, ag, ab] = cfg.accent_rgb();
                    if let Some(sb) = solid_brush(d2d, rgba(ar, ag, ab, 0.26)) {
                        unsafe {
                            d2d.FillEllipse(
                                &D2D1_ELLIPSE { point: D2D_POINT_2F { x: x + cell_w * 0.5, y: y + cell_h * 0.5 }, radiusX: 10.5, radiusY: 10.5 },
                                &sb,
                            );
                        }
                    }
                    if let Some(sbd) = solid_brush(d2d, rgba(ar, ag, ab, 0.95)) {
                        unsafe {
                            d2d.DrawEllipse(
                                &D2D1_ELLIPSE { point: D2D_POINT_2F { x: x + cell_w * 0.5, y: y + cell_h * 0.5 }, radiusX: 10.5, radiusY: 10.5 },
                                &sbd,
                                1.4,
                                None,
                            );
                        }
                    }
                }
                draw_text_center(
                    gfx,
                    d2d,
                    &format!("{}", d),
                    D2D_RECT_F { left: x, top: y, right: x + cell_w, bottom: y + cell_h },
                    11.8,
                    if is_today || is_selected { weight_bold() } else { weight_medium() },
                    if is_today || is_selected { rgba(255, 255, 255, 0.99) } else if slot % 7 >= 5 { muted } else { primary },
                );
            }

            // Bottom Half: Up Next Event Cards (shows selected date header when a day is clicked!)
            let ev_y = card.top + 224.0;
            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: ev_y }, D2D_POINT_2F { x: card.right - pad, y: ev_y }, &dv, 0.8, None); }
            }
            let ev_hdr = if let Some((sy, sm, sd)) = selected_day {
                let wd = weekday_monday_zero(sy, sm, sd);
                let wd_names_es = ["LUNES", "MARTES", "MIÉRCOLES", "JUEVES", "VIERNES", "SÁBADO", "DOMINGO"];
                let wd_names_en = ["MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY", "SUNDAY"];
                let wdn = match cfg.language {
                    Language::Es => wd_names_es[(wd as usize) % 7],
                    Language::En => wd_names_en[(wd as usize) % 7],
                };
                let mn = match cfg.language {
                    Language::Es => months_es[((sm - 1) as usize) % 12],
                    Language::En => months_en[((sm - 1) as usize) % 12],
                };
                format!("{} {} {} {}", wdn, sd, mn, sy)
            } else {
                tr(cfg.language, "EVENTOS Y AVISOS", "UPCOMING EVENTS").to_string()
            };
            draw_text_left(gfx, d2d, &ev_hdr, D2D_RECT_F { left: card.left + pad, top: ev_y + 8.0, right: card.right - pad, bottom: ev_y + 24.0 }, 10.2, weight_bold(), if selected_day.is_some() { rgba(255, 105, 97, 0.96) } else { muted });
            if pending.is_empty() {
                draw_text_left(gfx, d2d, tr(cfg.language, "No tienes eventos pendientes hoy", "No upcoming events today"), D2D_RECT_F { left: card.left + pad, top: ev_y + 34.0, right: card.right - pad, bottom: ev_y + 58.0 }, 12.5, weight_normal(), muted);
            } else {
                for (i, text) in pending.iter().take(3).enumerate() {
                    let py = ev_y + 30.0 + i as f32 * 33.0;
                    draw_event_pill(gfx, d2d, D2D_RECT_F { left: card.left + pad, top: py, right: card.right - pad, bottom: py + 28.0 }, text, pill_bg, accents[i % 4], primary);
                }
            }
        }
    }
}

/// Computes the 7 day numbers (`Monday..=Sunday`) for the week containing `(year, month, day)`,
/// cleanly handling month and year rollovers, paired with `is_today`.
pub(super) fn current_week_days(year: i32, month: i32, day: i32) -> [(i32, bool); 7] {
    let dow = weekday_monday_zero(year, month, day).clamp(0, 6);
    let mut out = [(1, false); 7];
    let cur_len = days_in_month(year, month).max(28);
    let (prev_y, prev_m) = if month <= 1 { (year - 1, 12) } else { (year, month - 1) };
    let prev_len = days_in_month(prev_y, prev_m).max(28);

    for (i, slot) in out.iter_mut().enumerate() {
        let delta = i as i32 - dow;
        let raw = day + delta;
        let num = if raw < 1 {
            prev_len + raw
        } else if raw > cur_len {
            raw - cur_len
        } else {
            raw
        };
        *slot = (num, delta == 0);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_mini_week_strip(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    year: i32,
    month: i32,
    day: i32,
    lang: Language,
    primary: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    muted: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    let headers = match lang {
        Language::Es => ["L", "M", "X", "J", "V", "S", "D"],
        Language::En => ["M", "T", "W", "T", "F", "S", "S"],
    };
    let days = current_week_days(year, month, day);
    let col_w = ((rect.right - rect.left) / 7.0).max(16.0);
    let hdr_h = 16.0;
    let num_top = rect.top + hdr_h + 2.0;
    let num_h = (rect.bottom - num_top).max(22.0);
    let compact = col_w < 23.0;
    let rad = if compact { 8.5 } else { 10.0 };

    for i in 0..7 {
        let x = rect.left + i as f32 * col_w;
        let (num, is_today) = days[i];
        draw_text_center(
            gfx,
            d2d,
            headers[i],
            D2D_RECT_F { left: x, top: rect.top, right: x + col_w, bottom: rect.top + hdr_h },
            if compact { 9.2 } else { 9.8 },
            weight_bold(),
            if is_today { rgba(255, 69, 58, 0.96) } else { muted },
        );
        if is_today {
            if let Some(tb) = solid_brush(d2d, rgba(255, 69, 58, 0.98)) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: x + col_w * 0.5, y: num_top + num_h * 0.5 },
                            radiusX: rad,
                            radiusY: rad,
                        },
                        &tb,
                    );
                }
            }
        }
        draw_text_center(
            gfx,
            d2d,
            &format!("{num}"),
            D2D_RECT_F { left: x, top: num_top, right: x + col_w, bottom: num_top + num_h },
            if compact { 10.4 } else { 11.4 },
            if is_today { weight_bold() } else { weight_medium() },
            if is_today {
                rgba(255, 255, 255, 0.99)
            } else if i >= 5 {
                muted
            } else {
                primary
            },
        );
    }
}

pub(super) fn draw_event_pill(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    r: D2D_RECT_F,
    text: &str,
    bg_c: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    accent: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    fg_c: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    if let Some(bg) = solid_brush(d2d, bg_c) {
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 8.0, radiusY: 8.0 }, &bg); }
    }
    if let Some(bar) = solid_brush(d2d, accent) {
        let br = D2D_RECT_F { left: r.left + 4.0, top: r.top + 4.5, right: r.left + 7.2, bottom: r.bottom - 4.5 };
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: br, radiusX: 1.6, radiusY: 1.6 }, &bar); }
    }
    draw_text_left(gfx, d2d, text, D2D_RECT_F { left: r.left + 13.0, top: r.top, right: r.right - 8.0, bottom: r.bottom }, 11.4, weight_medium(), fg_c);
}

/// 3. iPhone Stocks Widget (S: Single hero ticker | M: 3-row watchlist | L: Featured Big Chart + Watchlist!)
pub(super) fn render_ios_stocks(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    net: &SharedNetState,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let pad = 18.0;

    if net.stocks.is_empty() {
        draw_text_center(gfx, d2d, tr(cfg.language, "Cargando mercados...", "Loading markets..."), card, 13.0, weight_medium(), muted);
        return;
    }

    let utc = unsafe { GetSystemTime() };
    let mkt_open = is_nyse_market_open(utc.wDayOfWeek, utc.wHour, utc.wMinute, utc.wMonth);
    let mkt_col = if mkt_open { rgba(48, 209, 88, 0.96) } else { muted };
    let mkt_lbl = if mkt_open {
        tr(cfg.language, "● ABIERTO", "● LIVE")
    } else {
        tr(cfg.language, "● CERRADO", "● CLOSED")
    };

    match sz {
        WidgetSize::Small => {
            let q = &net.stocks[0];
            let up = q.change_pct >= 0.0;
            let col = if up { rgba(48, 209, 88, 1.0) } else { rgba(255, 69, 58, 1.0) };
            let pill = if up { rgba(40, 196, 82, 0.96) } else { rgba(240, 64, 54, 0.96) };

            draw_text_left(gfx, d2d, &q.symbol, D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.right - 32.0, bottom: card.top + 36.0 }, 17.0, weight_bold(), primary);
            if let Some(mb) = solid_brush(d2d, mkt_col) {
                unsafe {
                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: card.right - 18.0, y: card.top + 24.0 }, radiusX: 3.2, radiusY: 3.2 }, &mb);
                }
            }
            draw_text_left(gfx, d2d, &format!("${:.2}", q.price), D2D_RECT_F { left: card.left + pad, top: card.top + 36.0, right: card.right - pad, bottom: card.top + 56.0 }, 14.0, weight_semibold(), muted);
            draw_sparkline(gfx, d2d, D2D_RECT_F { left: card.left + pad, top: card.top + 66.0, right: card.right - pad, bottom: card.bottom - 44.0 }, &q.sparkline, col, 2.2);

            let pr = D2D_RECT_F { left: card.left + pad, top: card.bottom - 36.0, right: card.left + 96.0, bottom: card.bottom - 14.0 };
            if let Some(pb) = solid_brush(d2d, pill) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pr, radiusX: 7.0, radiusY: 7.0 }, &pb); }
            }
            let pct = if up { format!("+{:.2}%", q.change_pct) } else { format!("{:.2}%", q.change_pct) };
            draw_text_center(gfx, d2d, &pct, pr, 11.5, weight_bold(), rgba(255, 255, 255, 0.99));
        }
        WidgetSize::Medium => {
            draw_text_left(gfx, d2d, tr(cfg.language, "BOLSA NYSE", "NYSE MARKETS"), D2D_RECT_F { left: card.left + pad, top: card.top + 8.0, right: card.left + 160.0, bottom: card.top + 22.0 }, 9.4, weight_bold(), muted);
            draw_text_right(gfx, d2d, mkt_lbl, D2D_RECT_F { left: card.right - 120.0, top: card.top + 8.0, right: card.right - pad, bottom: card.top + 22.0 }, 9.4, weight_bold(), mkt_col);
            let list_area = D2D_RECT_F { top: card.top + 18.0, ..card };
            render_stock_rows(gfx, d2d, list_area, &net.stocks, 3, pad, primary, muted, divider);
        }
        WidgetSize::Large => {
            // Top Featured Hero Chart
            let q = &net.stocks[0];
            let up = q.change_pct >= 0.0;
            let col = if up { rgba(48, 209, 88, 1.0) } else { rgba(255, 69, 58, 1.0) };
            let pill = if up { rgba(40, 196, 82, 0.96) } else { rgba(240, 64, 54, 0.96) };

            draw_text_left(gfx, d2d, &q.symbol, D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.left + 160.0, bottom: card.top + 40.0 }, 22.0, weight_bold(), primary);
            draw_text_right(gfx, d2d, &format!("${:.2}", q.price), D2D_RECT_F { left: card.left + 160.0, top: card.top + 14.0, right: card.right - 92.0, bottom: card.top + 40.0 }, 20.0, weight_semibold(), primary);
            let pr = D2D_RECT_F { left: card.right - 84.0, top: card.top + 16.0, right: card.right - pad, bottom: card.top + 38.0 };
            if let Some(pb) = solid_brush(d2d, pill) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pr, radiusX: 7.0, radiusY: 7.0 }, &pb); }
            }
            let pct = if up { format!("+{:.2}%", q.change_pct) } else { format!("{:.2}%", q.change_pct) };
            draw_text_center(gfx, d2d, &pct, pr, 11.2, weight_bold(), rgba(255, 255, 255, 0.99));

            draw_sparkline(gfx, d2d, D2D_RECT_F { left: card.left + pad, top: card.top + 52.0, right: card.right - pad, bottom: card.top + 150.0 }, &q.sparkline, col, 2.4);
            let s_min = q.sparkline.iter().copied().fold(q.price, f32::min);
            let s_max = q.sparkline.iter().copied().fold(q.price, f32::max);
            draw_text_left(gfx, d2d, &format!("{} ${:.2}", tr(cfg.language, "Mín", "Low"), s_min), D2D_RECT_F { left: card.left + pad, top: card.top + 154.0, right: card.left + 130.0, bottom: card.top + 172.0 }, 10.2, weight_medium(), muted);
            draw_text_center(gfx, d2d, mkt_lbl, D2D_RECT_F { left: card.left + 130.0, top: card.top + 154.0, right: card.right - 130.0, bottom: card.top + 172.0 }, 9.8, weight_bold(), mkt_col);
            draw_text_right(gfx, d2d, &format!("{} ${:.2}", tr(cfg.language, "Máx", "High"), s_max), D2D_RECT_F { left: card.right - 130.0, top: card.top + 154.0, right: card.right - pad, bottom: card.top + 172.0 }, 10.2, weight_medium(), muted);

            let list_rect = D2D_RECT_F { top: card.top + 180.0, ..card };
            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: list_rect.top }, D2D_POINT_2F { x: card.right - pad, y: list_rect.top }, &dv, 0.8, None); }
            }
            render_stock_rows(gfx, d2d, list_rect, &net.stocks, 3, pad, primary, muted, divider);
        }
    }
}

pub(super) fn render_stock_rows(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    area: D2D_RECT_F,
    stocks: &[crate::net_data::StockQuote],
    max_rows: usize,
    pad: f32,
    primary: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    muted: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    divider: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    let count = stocks.len().clamp(1, max_rows);
    let row_h = (area.bottom - area.top - 16.0) / (count as f32);
    for (i, q) in stocks.iter().take(max_rows).enumerate() {
        let top = area.top + 8.0 + i as f32 * row_h;
        let bot = top + row_h;
        let up = q.change_pct >= 0.0;
        let line_col = if up { rgba(48, 209, 88, 1.0) } else { rgba(255, 69, 58, 1.0) };
        let pill_col = if up { rgba(40, 196, 82, 0.96) } else { rgba(240, 64, 54, 0.96) };

        if i > 0 {
            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: area.left + pad, y: top }, D2D_POINT_2F { x: area.right - pad, y: top }, &dv, 0.75, None); }
            }
        }
        draw_text_left(gfx, d2d, &q.symbol, D2D_RECT_F { left: area.left + pad, top: top + 4.0, right: area.left + 114.0, bottom: top + row_h * 0.56 }, 14.0, weight_bold(), primary);
        draw_text_left(gfx, d2d, &format!("${:.2}", q.price), D2D_RECT_F { left: area.left + pad, top: top + row_h * 0.48, right: area.left + 114.0, bottom: bot - 2.0 }, 11.0, weight_medium(), muted);
        draw_sparkline(gfx, d2d, D2D_RECT_F { left: area.left + 124.0, top: top + 10.0, right: area.right - 98.0, bottom: bot - 10.0 }, &q.sparkline, line_col, 1.9);

        let pr = D2D_RECT_F { left: area.right - 84.0, top: top + (row_h - 24.0) * 0.5, right: area.right - pad, bottom: top + (row_h + 24.0) * 0.5 };
        if let Some(pb) = solid_brush(d2d, pill_col) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pr, radiusX: 7.0, radiusY: 7.0 }, &pb); }
        }
        let pct_str = if up { format!("+{:.2}%", q.change_pct) } else { format!("{:.2}%", q.change_pct) };
        draw_text_center(gfx, d2d, &pct_str, pr, 11.2, weight_bold(), rgba(255, 255, 255, 0.99));
    }
}

/// 4. iPhone World Clocks Widget (S: Big single analog dial | M: 3 Day/Night analog dials | L: Big Hero + 3 world dials!)
pub(super) fn render_ios_world_clocks(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let utc = unsafe { GetSystemTime() };
    let lt = unsafe { GetLocalTime() };
    let mut local_off = lt.wHour as i32 - utc.wHour as i32;
    if local_off > 12 {
        local_off -= 24;
    } else if local_off < -12 {
        local_off += 24;
    }

    match sz {
        WidgetSize::Small => {
            let cx = (card.left + card.right) * 0.5;
            let cy = card.top + 78.0;
            let is_day = (7..20).contains(&lt.wHour);
            draw_ios_analog_dial(gfx, d2d, cx, cy, 56.0, lt.wHour, lt.wMinute, lt.wSecond, is_day);
            draw_text_center(gfx, d2d, &format!("{:02}:{:02}", lt.wHour, lt.wMinute), D2D_RECT_F { left: card.left + 12.0, top: card.bottom - 34.0, right: card.right - 12.0, bottom: card.bottom - 12.0 }, 13.5, weight_semibold(), primary);
        }
        WidgetSize::Medium => {
            let count = cfg.world_clocks.len().clamp(1, 3);
            let col_w = (card.right - card.left - 24.0) / (count as f32);
            for (i, city) in cfg.world_clocks.iter().take(3).enumerate() {
                let left = card.left + 12.0 + i as f32 * col_w;
                let right = left + col_w;
                let cx = (left + right) * 0.5;
                let cy = card.top + 56.0;
                let (hour, minute, offset, day_delta) = city_clock(city, &utc, &lt);
                let diff = offset - local_off * 60 - (lt.wMinute as i32 - utc.wMinute as i32);
                let diff_s = format!("{:+}h{:02}", diff / 60, diff.abs() % 60);
                let day_s = match day_delta {
                    -1 => tr(cfg.language, "Ayer", "Yest."),
                    1 => tr(cfg.language, "Mañ.", "Tom."),
                    _ => tr(cfg.language, "Hoy", "Today"),
                };
                let is_day = (7..20).contains(&hour);
                draw_ios_analog_dial(gfx, d2d, cx, cy, 36.0, hour, minute, utc.wSecond, is_day);
                // Crisp Day (golden) / Night (indigo) micro indicator dot beside city name
                let dot_c = if is_day { rgba(255, 204, 0, 0.96) } else { rgba(132, 148, 255, 0.96) };
                if let Some(db) = solid_brush(d2d, dot_c) {
                    unsafe {
                        d2d.FillEllipse(
                            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 27.0, y: cy - 27.0 }, radiusX: 3.6, radiusY: 3.6 },
                            &db,
                        );
                    }
                }
                draw_text_center(gfx, d2d, &city.name, D2D_RECT_F { left, top: card.bottom - 52.0, right, bottom: card.bottom - 32.0 }, 12.2, weight_semibold(), primary);
                draw_text_center(gfx, d2d, &format!("{:02}:{:02} · {} {}", hour, minute, day_s, diff_s), D2D_RECT_F { left, top: card.bottom - 32.0, right, bottom: card.bottom - 12.0 }, 10.2, weight_medium(), muted);
            }
        }
        WidgetSize::Large => {
            // Top Hero Local Analog Clock + Digital Time
            let cx = card.left + 96.0;
            let cy = card.top + 96.0;
            draw_ios_analog_dial(gfx, d2d, cx, cy, 66.0, lt.wHour, lt.wMinute, lt.wSecond, (7..20).contains(&lt.wHour));
            draw_text_left(gfx, d2d, tr(cfg.language, "HORA LOCAL", "LOCAL TIME"), D2D_RECT_F { left: card.left + 184.0, top: card.top + 48.0, right: card.right - 18.0, bottom: card.top + 66.0 }, 10.5, weight_bold(), rgba(255, 159, 10, 0.96));
            draw_text_left(gfx, d2d, &format!("{:02}:{:02}", lt.wHour, lt.wMinute), D2D_RECT_F { left: card.left + 184.0, top: card.top + 66.0, right: card.right - 18.0, bottom: card.top + 118.0 }, 42.0, weight_bold(), primary);
            draw_text_left(gfx, d2d, &cfg.weather_city, D2D_RECT_F { left: card.left + 184.0, top: card.top + 120.0, right: card.right - 18.0, bottom: card.top + 142.0 }, 13.0, weight_medium(), muted);

            let div_y = card.top + 184.0;
            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + 18.0, y: div_y }, D2D_POINT_2F { x: card.right - 18.0, y: div_y }, &dv, 0.8, None); }
            }
            let count = cfg.world_clocks.len().clamp(1, 3);
            let col_w = (card.right - card.left - 24.0) / (count as f32);
            for (i, city) in cfg.world_clocks.iter().take(3).enumerate() {
                let left = card.left + 12.0 + i as f32 * col_w;
                let right = left + col_w;
                let ccx = (left + right) * 0.5;
                let ccy = div_y + 56.0;
                let (hour, minute, offset, day_delta) = city_clock(city, &utc, &lt);
                let diff = offset - local_off * 60 - (lt.wMinute as i32 - utc.wMinute as i32);
                let diff_s = format!("{:+}h{:02}", diff / 60, diff.abs() % 60);
                let day_s = match day_delta {
                    -1 => tr(cfg.language, "Ayer", "Yest."),
                    1 => tr(cfg.language, "Mañ.", "Tom."),
                    _ => tr(cfg.language, "Hoy", "Today"),
                };
                let is_day = (7..20).contains(&hour);
                draw_ios_analog_dial(gfx, d2d, ccx, ccy, 36.0, hour, minute, utc.wSecond, is_day);
                let dot_c = if is_day { rgba(255, 204, 0, 0.96) } else { rgba(132, 148, 255, 0.96) };
                if let Some(db) = solid_brush(d2d, dot_c) {
                    unsafe {
                        d2d.FillEllipse(
                            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: ccx + 27.0, y: ccy - 27.0 }, radiusX: 3.6, radiusY: 3.6 },
                            &db,
                        );
                    }
                }
                draw_text_center(gfx, d2d, &city.name, D2D_RECT_F { left, top: card.bottom - 52.0, right, bottom: card.bottom - 32.0 }, 12.2, weight_semibold(), primary);
                draw_text_center(gfx, d2d, &format!("{:02}:{:02} · {} {}", hour, minute, day_s, diff_s), D2D_RECT_F { left, top: card.bottom - 32.0, right, bottom: card.bottom - 12.0 }, 10.2, weight_medium(), muted);
            }
        }
    }
}

pub(super) fn draw_ios_analog_dial(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    r: f32,
    hour: u16,
    min: u16,
    sec: u16,
    is_day: bool,
) {
    let (face_c, rim_c, tick_c, hand_c) = if is_day {
        (rgba(246, 247, 251, 0.96), rgba(255, 255, 255, 0.65), rgba(30, 34, 46, 0.55), rgba(16, 18, 24, 0.96))
    } else {
        (rgba(20, 22, 30, 0.96), rgba(255, 255, 255, 0.16), rgba(255, 255, 255, 0.52), rgba(248, 250, 255, 0.96))
    };

    let ell = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r };
    if let Some(fb) = solid_brush(d2d, face_c) {
        unsafe { d2d.FillEllipse(&ell, &fb); }
    }
    if let Some(rb) = solid_brush(d2d, rim_c) {
        unsafe { d2d.DrawEllipse(&ell, &rb, 1.0, None); }
    }

    if let Some(tb) = solid_brush(d2d, tick_c) {
        for h in 0..12 {
            let ang = (h as f32) * (std::f32::consts::TAU / 12.0) - std::f32::consts::FRAC_PI_2;
            let major = h % 3 == 0;
            let r_in = if major { r - r * 0.20 } else { r - r * 0.12 };
            let r_out = r - 2.5;
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: cx + r_in * ang.cos(), y: cy + r_in * ang.sin() },
                    D2D_POINT_2F { x: cx + r_out * ang.cos(), y: cy + r_out * ang.sin() },
                    &tb,
                    if major { 1.8 } else { 1.0 },
                    &gfx.round_stroke,
                );
            }
        }
    }

    let h_ang = (((hour % 12) as f32 + (min as f32 / 60.0)) / 12.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let m_ang = ((min as f32 + sec as f32 / 60.0) / 60.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let s_ang = (sec as f32 / 60.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;

    if let Some(hb) = solid_brush(d2d, hand_c) {
        unsafe {
            d2d.DrawLine(D2D_POINT_2F { x: cx, y: cy }, D2D_POINT_2F { x: cx + (r * 0.50) * h_ang.cos(), y: cy + (r * 0.50) * h_ang.sin() }, &hb, (r * 0.07).clamp(2.2, 3.6), &gfx.round_stroke);
            d2d.DrawLine(D2D_POINT_2F { x: cx, y: cy }, D2D_POINT_2F { x: cx + (r * 0.72) * m_ang.cos(), y: cy + (r * 0.72) * m_ang.sin() }, &hb, (r * 0.05).clamp(1.6, 2.6), &gfx.round_stroke);
        }
    }
    // Iconic Apple Watch orange second hand with delicate counterweight tail
    if let Some(sb) = solid_brush(d2d, rgba(255, 149, 0, 1.0)) {
        unsafe {
            d2d.DrawLine(
                D2D_POINT_2F { x: cx - (r * 0.16) * s_ang.cos(), y: cy - (r * 0.16) * s_ang.sin() },
                D2D_POINT_2F { x: cx + (r * 0.80) * s_ang.cos(), y: cy + (r * 0.80) * s_ang.sin() },
                &sb,
                (r * 0.025).clamp(1.0, 1.5),
                &gfx.round_stroke,
            );
            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: (r * 0.075).clamp(2.3, 3.6), radiusY: (r * 0.075).clamp(2.3, 3.6) }, &sb);
        }
    }
}

/// 5. iPhone Apple Notes Widget (S / M / L with golden header + ruled pad lines + live typing!)
pub(super) fn render_ios_notes(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    editing: bool,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let pad = 16.0;

    let hdr_h = if sz == WidgetSize::Small { 36.0 } else { 40.0 };
    let hdr = D2D_RECT_F { left: card.left + 1.0, top: card.top + 1.0, right: card.right - 1.0, bottom: card.top + hdr_h };
    if let Some(hbg) = linear_gradient_brush(
        d2d,
        D2D_POINT_2F { x: hdr.left, y: hdr.top },
        D2D_POINT_2F { x: hdr.left, y: hdr.bottom },
        rgba(246, 192, 34, 0.96),
        rgba(222, 162, 18, 0.95),
    ) {
        let hrr = D2D1_ROUNDED_RECT { rect: hdr, radiusX: CARD_RADIUS - 2.0, radiusY: CARD_RADIUS - 2.0 };
        unsafe {
            d2d.FillRoundedRectangle(&hrr, &hbg);
            d2d.FillRectangle(&D2D_RECT_F { left: hdr.left, top: hdr.bottom - 14.0, right: hdr.right, bottom: hdr.bottom }, &hbg);
        }
    }

    draw_text_left(gfx, d2d, tr(cfg.language, "Notas", "Notes"), D2D_RECT_F { left: card.left + pad, top: card.top + 2.0, right: card.right - 76.0, bottom: card.top + hdr_h }, 13.8, weight_bold(), rgba(255, 255, 255, 0.99));
    if editing {
        draw_text_right(gfx, d2d, tr(cfg.language, "Editando", "Editing"), D2D_RECT_F { left: card.right - 84.0, top: card.top + 2.0, right: card.right - pad, bottom: card.top + hdr_h }, 10.8, weight_bold(), rgba(255, 255, 255, 0.96));
    } else if !cfg.note_text.trim().is_empty() {
        let cp_r = D2D_RECT_F { left: card.right - 64.0, top: card.top + (hdr_h - 20.0) * 0.5, right: card.right - 12.0, bottom: card.top + (hdr_h + 20.0) * 0.5 };
        if let Some(cb) = solid_brush(d2d, rgba(0, 0, 0, 0.18)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cp_r, radiusX: 8.0, radiusY: 8.0 }, &cb); }
        }
        draw_text_center(gfx, d2d, tr(cfg.language, "Copiar", "Copy"), cp_r, 9.6, weight_bold(), rgba(255, 255, 255, 0.95));
    }

    // Subtle ruled notebook lines for Medium & Large
    if sz != WidgetSize::Small {
        if let Some(dv) = solid_brush(d2d, divider) {
            let mut ly = card.top + hdr_h + 28.0;
            while ly < card.bottom - 16.0 {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: ly }, D2D_POINT_2F { x: card.right - pad, y: ly }, &dv, 0.6, None); }
                ly += 24.0;
            }
        }
    }

    let body = if editing {
        format!("{}|", cfg.note_text)
    } else if cfg.note_text.is_empty() {
        tr(cfg.language, "Haz clic para escribir...", "Click to type...").to_string()
    } else {
        cfg.note_text.clone()
    };
    draw_text_aligned(
        gfx,
        d2d,
        &body,
        D2D_RECT_F { left: card.left + pad, top: card.top + hdr_h + 10.0, right: card.right - pad, bottom: card.bottom - 24.0 },
        if sz == WidgetSize::Large { 14.0 } else { 13.0 },
        weight_normal(),
        if cfg.note_text.is_empty() && !editing { muted } else { primary },
        DWRITE_TEXT_ALIGNMENT_LEADING,
        false,
        true,
    );
    if editing {
        if let Some(gb) = solid_brush(d2d, rgba(246, 192, 34, 0.72)) {
            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: card, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS }, &gb, 1.8, None); }
        }
    }
    if editing || !cfg.note_text.trim().is_empty() {
        let (words, chars) = note_word_char_stats(&cfg.note_text);
        let stats_lbl = match cfg.language {
            Language::Es => format!("{} pal · {} car", words, chars),
            Language::En => format!("{}w · {}c", words, chars),
        };
        draw_text_right(
            gfx, d2d,
            &stats_lbl,
            D2D_RECT_F { left: card.left + pad, top: card.bottom - 22.0, right: card.right - pad, bottom: card.bottom - 6.0 },
            9.6, weight_semibold(),
            if editing { rgba(246, 192, 34, 0.92) } else { muted },
        );
    }
}

/// 6. iPhone Reminders Widget (S: 3 items | M: 4 items + inline + | L: 8 items + progress bar + inline +!)
#[allow(clippy::too_many_arguments)]
pub(super) fn render_ios_reminders(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    adding_reminder: bool,
    draft: &str,
    hover_local: Option<(f32, f32)>,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let pad = 16.0;
    let [ar, ag, ab] = cfg.accent_rgb();
    let accent = rgba(ar, ag, ab, 0.98);

    let total = cfg.reminders.len();
    let done_cnt = cfg.reminders.iter().filter(|r| r.done).count();
    let pending_count = total.saturating_sub(done_cnt);

    draw_text_left(gfx, d2d, tr(cfg.language, "Recordatorios", "Reminders"), D2D_RECT_F { left: card.left + pad, top: card.top + 13.0, right: card.right - 138.0, bottom: card.top + 37.0 }, 14.5, weight_bold(), accent);
    if sz != WidgetSize::Small && done_cnt > 0 {
        let clr_r = D2D_RECT_F {
            left: card.right - 132.0,
            top: card.top + 15.0,
            right: card.right - 52.0,
            bottom: card.top + 35.0,
        };
        let clr_hov = hover_local
            .map(|(hx, hy)| hx >= clr_r.left && hx <= clr_r.right && hy >= clr_r.top && hy <= clr_r.bottom)
            .unwrap_or(false);
        if let Some(cb) = solid_brush(d2d, rgba(48, 209, 88, if clr_hov { 0.34 } else { 0.18 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: clr_r, radiusX: 8.5, radiusY: 8.5 }, &cb); }
        }
        draw_text_center(
            gfx,
            d2d,
            &format!("{} ({})", tr(cfg.language, "Limpiar", "Clear"), done_cnt),
            clr_r,
            9.6,
            weight_semibold(),
            rgba(164, 248, 188, 0.98),
        );
    }
    draw_text_right(gfx, d2d, &format!("{}", pending_count), D2D_RECT_F { left: card.right - 54.0, top: card.top + 10.0, right: card.right - pad, bottom: card.top + 38.0 }, 21.0, weight_bold(), primary);

    if sz == WidgetSize::Large && total > 0 {
        let bar = D2D_RECT_F { left: card.left + pad, top: card.top + 42.0, right: card.right - pad, bottom: card.top + 47.0 };
        if let Some(tb) = solid_brush(d2d, divider) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: 2.5, radiusY: 2.5 }, &tb); }
        }
        let frac = done_cnt as f32 / total as f32;
        if frac > 0.01 {
            if let Some(fb) = solid_brush(d2d, accent) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { right: bar.left + (bar.right - bar.left) * frac, ..bar },
                            radiusX: 2.5,
                            radiusY: 2.5,
                        },
                        &fb,
                    );
                }
            }
        }
    }

    let mut y = card.top + if sz == WidgetSize::Large { 58.0 } else { 46.0 };

    // Inline typing capsule when adding a reminder right on the desktop!
    if adding_reminder {
        let box_r = D2D_RECT_F { left: card.left + pad, top: y, right: card.right - pad, bottom: y + 28.0 };
        let rr = D2D1_ROUNDED_RECT { rect: box_r, radiusX: 8.0, radiusY: 8.0 };
        if let Some(bg) = solid_brush(d2d, rgba(ar, ag, ab, 0.16)) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if let Some(bd) = solid_brush(d2d, accent) {
            unsafe {
                d2d.DrawRoundedRectangle(&rr, &bd, 1.3, None);
                d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: card, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS }, &bd, 1.7, None);
            }
        }
        let disp = if draft.is_empty() {
            format!("{}|", tr(cfg.language, "Escribir...", "Type..."))
        } else {
            format!("{}|", draft)
        };
        draw_text_left(
            gfx, d2d, &disp,
            D2D_RECT_F { left: box_r.left + 8.0, top: box_r.top, right: box_r.right - 8.0, bottom: box_r.bottom },
            11.8, weight_medium(), if draft.is_empty() { muted } else { primary },
        );
        y += 34.0;
    }

    let max_items = match sz {
        WidgetSize::Small => if adding_reminder { 2 } else { 3 },
        WidgetSize::Medium => if adding_reminder { 3 } else { 4 },
        WidgetSize::Large => if adding_reminder { 7 } else { 8 },
    };
    let row_h = if sz == WidgetSize::Small { 34.0 } else { 32.0 };

    for (i, item) in cfg.reminders.iter().take(max_items).enumerate() {
        if i > 0 {
            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + pad + 24.0, y }, D2D_POINT_2F { x: card.right - pad, y }, &dv, 0.7, None); }
            }
        }
        let cy = y + row_h * 0.5;
        let cx = card.left + pad + 8.0;
        let circle = D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 7.5, radiusY: 7.5 };
        if item.done {
            if let Some(fb) = solid_brush(d2d, accent) {
                unsafe { d2d.FillEllipse(&circle, &fb); }
            }
            if let Some(cb) = solid_brush(d2d, rgba(255, 255, 255, 0.98)) {
                unsafe {
                    d2d.DrawLine(D2D_POINT_2F { x: cx - 3.2, y: cy + 0.2 }, D2D_POINT_2F { x: cx - 0.8, y: cy + 2.8 }, &cb, 1.5, &gfx.round_stroke);
                    d2d.DrawLine(D2D_POINT_2F { x: cx - 0.8, y: cy + 2.8 }, D2D_POINT_2F { x: cx + 3.4, y: cy - 2.6 }, &cb, 1.5, &gfx.round_stroke);
                }
            }
        } else if let Some(sb) = solid_brush(d2d, muted) {
            unsafe { d2d.DrawEllipse(&circle, &sb, 1.5, None); }
        }
        draw_text_left(gfx, d2d, &item.text, D2D_RECT_F { left: card.left + pad + 24.0, top: y, right: card.right - 36.0, bottom: y + row_h }, 12.6, weight_medium(), if item.done { muted } else { primary });
        if item.done {
            let (tw, _) = gfx.measure_text(&item.text, 12.6, weight_medium());
            let sx0 = card.left + pad + 24.0;
            let sx1 = (sx0 + tw).min(card.right - 38.0);
            if let Some(sb) = solid_brush(d2d, muted) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: sx0, y: cy }, D2D_POINT_2F { x: sx1, y: cy }, &sb, 1.0, None); }
            }
        }
        // Subtle per-row hover "×" delete button on the right edge!
        if let Some((hx, hy)) = hover_local {
            if hy >= y && hy < y + row_h && hy < card.bottom - 38.0 {
                let del_cx = card.right - 22.0;
                let over_x = hx >= card.right - 34.0;
                let bg = if over_x { rgba(255, 69, 58, 0.88) } else { rgba(255, 255, 255, 0.14) };
                let fg = if over_x { rgba(255, 255, 255, 0.99) } else { muted };
                if let Some(db) = solid_brush(d2d, bg) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: del_cx, y: cy }, radiusX: 7.5, radiusY: 7.5 }, &db);
                    }
                }
                if let Some(xb) = solid_brush(d2d, fg) {
                    unsafe {
                        d2d.DrawLine(D2D_POINT_2F { x: del_cx - 2.8, y: cy - 2.8 }, D2D_POINT_2F { x: del_cx + 2.8, y: cy + 2.8 }, &xb, 1.4, &gfx.round_stroke);
                        d2d.DrawLine(D2D_POINT_2F { x: del_cx + 2.8, y: cy - 2.8 }, D2D_POINT_2F { x: del_cx - 2.8, y: cy + 2.8 }, &xb, 1.4, &gfx.round_stroke);
                    }
                }
            }
        }
        y += row_h;
    }

    // Floating iOS circular "+" (or "×" when adding) action button at bottom-right corner
    let fab_cx = card.right - 24.0;
    let fab_cy = card.bottom - 24.0;
    let fab_col = if adding_reminder { rgba(255, 69, 58, 0.94) } else { accent };
    if let Some(fb) = solid_brush(d2d, fab_col) {
        unsafe {
            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: fab_cx, y: fab_cy }, radiusX: 11.5, radiusY: 11.5 }, &fb);
        }
    }
    if let Some(wb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
        unsafe {
            if adding_reminder {
                d2d.DrawLine(D2D_POINT_2F { x: fab_cx - 3.8, y: fab_cy - 3.8 }, D2D_POINT_2F { x: fab_cx + 3.8, y: fab_cy + 3.8 }, &wb, 1.8, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: fab_cx + 3.8, y: fab_cy - 3.8 }, D2D_POINT_2F { x: fab_cx - 3.8, y: fab_cy + 3.8 }, &wb, 1.8, &gfx.round_stroke);
            } else {
                d2d.DrawLine(D2D_POINT_2F { x: fab_cx - 4.5, y: fab_cy }, D2D_POINT_2F { x: fab_cx + 4.5, y: fab_cy }, &wb, 1.8, &gfx.round_stroke);
                d2d.DrawLine(D2D_POINT_2F { x: fab_cx, y: fab_cy - 4.5 }, D2D_POINT_2F { x: fab_cx, y: fab_cy + 4.5 }, &wb, 1.8, &gfx.round_stroke);
            }
        }
    }
}

/// 7. iPhone Timer & Stopwatch Widget (1:1 synced with Dynamic Island!)
pub(super) fn render_ios_timer(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    timer: &SharedTimer,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let sw_mode = timer.stopwatch_mode;
    let accent = if sw_mode { rgba(56, 189, 248, 1.0) } else { rgba(255, 159, 10, 1.0) };
    let track = if sw_mode { rgba(56, 189, 248, 0.22) } else { rgba(255, 159, 10, 0.22) };
    let (gr, gg, gb) = if sw_mode { (56, 189, 248) } else { (255, 152, 24) };
    let is_running = if sw_mode { timer.sw_running } else { timer.running };
    let label = if sw_mode {
        timer.formatted_stopwatch()
    } else if timer.is_active() {
        timer.formatted_mm_ss()
    } else {
        format!("{:02}:00", timer.total_secs / 60)
    };
    let prog = if sw_mode {
        if timer.sw_is_active() { ((timer.sw_elapsed_secs % 60.0) / 60.0).max(0.02) as f32 } else { 1.0 }
    } else if timer.is_active() {
        timer.progress()
    } else {
        1.0
    };
    let play_lbl = if is_running { tr(cfg.language, "Pausar", "Pause") } else { tr(cfg.language, "Iniciar", "Start") };
    let sec_lbl_short = if sw_mode && timer.sw_running { "V" } else { "↺" };
    let sec_lbl_long = if sw_mode && timer.sw_running {
        tr(cfg.language, "Vuelta", "Lap")
    } else {
        tr(cfg.language, "Reiniciar", "Reset")
    };

    match sz {
        WidgetSize::Small => {
            let cx = (card.left + card.right) * 0.5;
            let cy = card.top + 66.0;
            if is_running {
                draw_soft_glow_ellipse(d2d, cx, cy, 52.0, 52.0, gr, gg, gb, 0.22);
            }
            draw_progress_ring(gfx, d2d, cx, cy, 44.0, 5.5, prog, track, accent);
            draw_text_center(gfx, d2d, &label, D2D_RECT_F { left: card.left + 12.0, top: cy - 16.0, right: card.right - 12.0, bottom: cy + 16.0 }, if sw_mode { 19.5 } else { 23.0 }, weight_bold(), accent);

            let by = card.bottom - 40.0;
            let play_r = D2D_RECT_F { left: card.left + 16.0, top: by, right: cx + 8.0, bottom: by + 26.0 };
            let reset_r = D2D_RECT_F { left: cx + 14.0, top: by, right: card.right - 16.0, bottom: by + 26.0 };
            draw_mini_pill(gfx, d2d, play_r, play_lbl, accent, rgba(12, 12, 14, 0.98), 11.2);
            draw_mini_pill(gfx, d2d, reset_r, sec_lbl_short, rgba(255, 255, 255, 0.14), rgba(255, 255, 255, 0.92), 13.0);
        }
        WidgetSize::Medium => {
            let cx = card.left + 84.0;
            let cy = (card.top + card.bottom) * 0.5;
            if is_running {
                draw_soft_glow_ellipse(d2d, cx, cy, 66.0, 66.0, gr, gg, gb, 0.22);
            }
            draw_progress_ring(gfx, d2d, cx, cy, 56.0, 6.5, prog, track, accent);
            draw_text_center(gfx, d2d, &label, D2D_RECT_F { left: cx - 50.0, top: cy - 18.0, right: cx + 50.0, bottom: cy + 18.0 }, if sw_mode { 21.5 } else { 26.0 }, weight_bold(), accent);

            let rx = card.left + 172.0;
            let rw = card.right - rx - 16.0;
            draw_mini_pill(gfx, d2d, D2D_RECT_F { left: rx, top: card.top + 24.0, right: rx + 108.0, bottom: card.top + 58.0 }, play_lbl, accent, rgba(12, 12, 14, 0.98), 13.0);
            draw_mini_pill(gfx, d2d, D2D_RECT_F { left: rx + 116.0, top: card.top + 24.0, right: card.right - 16.0, bottom: card.top + 58.0 }, sec_lbl_short, rgba(255, 255, 255, 0.14), rgba(255, 255, 255, 0.92), 14.5);

            if sw_mode {
                let latest = timer.sw_laps.first().map(|&v| format!("V{} · {}", timer.sw_laps.len(), SharedTimer::format_stopwatch_secs(v))).unwrap_or_else(|| tr(cfg.language, "Sin vueltas aún", "No laps yet").to_string());
                draw_mini_pill(gfx, d2d, D2D_RECT_F { left: rx, top: card.top + 78.0, right: card.right - 16.0, bottom: card.top + 110.0 }, &latest, rgba(56, 189, 248, 0.15), rgba(190, 238, 255, 0.96), 11.4);
                draw_mini_pill(gfx, d2d, D2D_RECT_F { left: rx, top: card.top + 118.0, right: card.right - 16.0, bottom: card.top + 150.0 }, tr(cfg.language, "← Modo Temporizador", "← Countdown Mode"), rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.80), 11.0);
            } else {
                let presets = [5u64, 10, 25, 45];
                let pw = (rw - 8.0) * 0.5;
                for (i, &m) in presets.iter().enumerate() {
                    let col = (i % 2) as f32;
                    let row = (i / 2) as f32;
                    let pr = D2D_RECT_F {
                        left: rx + col * (pw + 8.0),
                        top: card.top + 78.0 + row * 40.0,
                        right: rx + col * (pw + 8.0) + pw,
                        bottom: card.top + 110.0 + row * 40.0,
                    };
                    draw_mini_pill(gfx, d2d, pr, &format!("{} min", m), rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.90), 11.8);
                }
            }
        }
        WidgetSize::Large => {
            let cx = (card.left + card.right) * 0.5;
            let cy = card.top + 130.0;
            if is_running {
                draw_soft_glow_ellipse(d2d, cx, cy, 104.0, 104.0, gr, gg, gb, 0.24);
            }
            // Subtle 12-tick Apple Watch studio dial around ring
            if let Some(tb) = solid_brush(d2d, rgba(gr, gg, gb, 0.28)) {
                for h in 0..12 {
                    let ang = (h as f32 / 12.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: cx + 72.0 * ang.cos(), y: cy + 72.0 * ang.sin() },
                            D2D_POINT_2F { x: cx + 77.0 * ang.cos(), y: cy + 77.0 * ang.sin() },
                            &tb,
                            1.4,
                            &gfx.round_stroke,
                        );
                    }
                }
            }
            draw_progress_ring(gfx, d2d, cx, cy, 88.0, 8.5, prog, track, accent);
            draw_text_center(gfx, d2d, &label, D2D_RECT_F { left: card.left + 20.0, top: cy - 26.0, right: card.right - 20.0, bottom: cy + 26.0 }, if sw_mode { 34.0 } else { 42.0 }, weight_bold(), accent);

            // Subtle Pomodoro Focus Session Streak Dots (or Stopwatch lap count pill)
            let dot_y = card.top + 236.0;
            if sw_mode {
                let l_txt = if timer.sw_laps.is_empty() {
                    tr(cfg.language, "CRONÓMETRO · 0.1S", "STOPWATCH · 0.1S").to_string()
                } else {
                    format!("{} {} · V{} {}", timer.sw_laps.len(), tr(cfg.language, "vueltas", "laps"), timer.sw_laps.len(), SharedTimer::format_stopwatch_secs(timer.sw_laps[0]))
                };
                draw_text_center(gfx, d2d, &l_txt, D2D_RECT_F { left: card.left + 16.0, top: dot_y - 9.0, right: card.right - 16.0, bottom: dot_y + 9.0 }, 10.6, weight_bold(), rgba(164, 232, 255, 0.90));
            } else {
                let done_cycle = (timer.completed_sessions % 4) as usize;
                let full_cycles = timer.completed_sessions / 4;
                for di in 0..4usize {
                    let dx = cx - 21.0 + di as f32 * 14.0;
                    let filled = di < done_cycle || (timer.completed_sessions > 0 && done_cycle == 0);
                    let col = if filled { accent } else { rgba(255, 159, 10, 0.24) };
                    if let Some(db) = solid_brush(d2d, col) {
                        unsafe {
                            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: dx, y: dot_y }, radiusX: 3.6, radiusY: 3.6 }, &db);
                        }
                    }
                }
                if timer.completed_sessions > 0 {
                    let s_lbl = if full_cycles > 0 {
                        format!("{}×4 + {}", full_cycles, done_cycle)
                    } else {
                        format!("{} {}", timer.completed_sessions, tr(cfg.language, "ses.", "done"))
                    };
                    draw_text_left(gfx, d2d, &s_lbl, D2D_RECT_F { left: cx + 32.0, top: dot_y - 8.0, right: card.right - 16.0, bottom: dot_y + 8.0 }, 10.2, weight_semibold(), rgba(255, 188, 92, 0.86));
                }
            }

            let by = card.bottom - 92.0;
            draw_mini_pill(gfx, d2d, D2D_RECT_F { left: card.left + 18.0, top: by, right: cx + 22.0, bottom: by + 36.0 }, play_lbl, accent, rgba(12, 12, 14, 0.98), 14.0);
            draw_mini_pill(gfx, d2d, D2D_RECT_F { left: cx + 32.0, top: by, right: card.right - 18.0, bottom: by + 36.0 }, sec_lbl_long, rgba(255, 255, 255, 0.12), rgba(255, 255, 255, 0.92), 13.0);

            let py = card.bottom - 44.0;
            if sw_mode {
                draw_mini_pill(gfx, d2d, D2D_RECT_F { left: card.left + 18.0, top: py, right: card.right - 18.0, bottom: py + 30.0 }, tr(cfg.language, "← Volver a Temporizador", "← Switch to Countdown"), rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.88), 11.8);
            } else {
                let presets = [5u64, 10, 25, 45];
                let pw = (card.right - card.left - 36.0 - 24.0) / 4.0;
                for (i, &m) in presets.iter().enumerate() {
                    let pr = D2D_RECT_F {
                        left: card.left + 18.0 + i as f32 * (pw + 8.0),
                        top: py,
                        right: card.left + 18.0 + i as f32 * (pw + 8.0) + pw,
                        bottom: py + 30.0,
                    };
                    draw_mini_pill(gfx, d2d, pr, &format!("{} min", m), rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.90), 11.8);
                }
            }
        }
    }
}

pub(super) fn draw_mini_pill(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    rect: D2D_RECT_F,
    label: &str,
    bg: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    fg: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    size: f32,
) {
    let rad = ((rect.bottom - rect.top) * 0.45).min(13.0);
    if let Some(b) = solid_brush(d2d, bg) {
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: rad, radiusY: rad }, &b); }
    }
    draw_text_center(gfx, d2d, label, rect, size, weight_bold(), fg);
}

/// 8. iPhone Photos Widget (Aspect-Preserving Cover-Crop across Small, Medium, and Large!)
pub(super) fn render_ios_photos(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    cfg: &AppConfig,
    bmp: Option<&ID2D1Bitmap>,
    hovered: bool,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    if let Some(b) = bmp {
        draw_cover_squircle_bitmap(gfx, d2d, b, card, CARD_RADIUS, 1.0);
        if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.24)) {
            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: card, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS }, &bd, 1.0, None); }
        }
        if hovered {
            // Subtle iOS slideshow prev/next chevron badges when hovering
            let cy = (card.top + card.bottom) * 0.5;
            for (cx, sym) in [(card.left + 16.0, "‹"), (card.right - 16.0, "›")] {
                if let Some(bg) = solid_brush(d2d, rgba(12, 14, 20, 0.62)) {
                    unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 11.0, radiusY: 11.0 }, &bg); }
                }
                draw_text_center(gfx, d2d, sym, D2D_RECT_F { left: cx - 10.0, top: cy - 11.0, right: cx + 10.0, bottom: cy + 11.0 }, 15.0, weight_bold(), rgba(255, 255, 255, 0.94));
            }
            let cap_r = D2D_RECT_F {
                left: card.left + 10.0,
                top: card.bottom - 30.0,
                right: card.right - 10.0,
                bottom: card.bottom - 10.0,
            };
            if let Some(bg) = solid_brush(d2d, rgba(12, 14, 20, 0.72)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cap_r, radiusX: 8.0, radiusY: 8.0 }, &bg); }
            }
            let caption = std::path::Path::new(&cfg.photo_path)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| tr(cfg.language, "Doble clic para cambiar", "Double-click to change").to_string());
            draw_text_center(gfx, d2d, &caption, cap_r, 10.5, weight_semibold(), rgba(255, 255, 255, 0.94));
        }
    } else {
        let (_, muted, _) = fg_colors(cfg.widget_style);
        let cx = (card.left + card.right) * 0.5;
        let cy = (card.top + card.bottom) * 0.5 - 14.0;
        if let Some(frame) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
            let fr = D2D_RECT_F { left: cx - 28.0, top: cy - 22.0, right: cx + 28.0, bottom: cy + 22.0 };
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fr, radiusX: 10.0, radiusY: 10.0 }, &frame); }
        }
        draw_polygon_filled(gfx, d2d, &[D2D_POINT_2F { x: cx - 19.0, y: cy + 13.0 }, D2D_POINT_2F { x: cx - 4.0, y: cy - 5.0 }, D2D_POINT_2F { x: cx + 9.0, y: cy + 13.0 }], rgba(120, 180, 255, 0.88));
        draw_polygon_filled(gfx, d2d, &[D2D_POINT_2F { x: cx - 2.0, y: cy + 13.0 }, D2D_POINT_2F { x: cx + 11.0, y: cy + 1.0 }, D2D_POINT_2F { x: cx + 21.0, y: cy + 13.0 }], rgba(92, 146, 236, 0.74));
        if let Some(sun) = solid_brush(d2d, rgba(255, 214, 72, 0.94)) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 12.0, y: cy - 10.0 }, radiusX: 4.8, radiusY: 4.8 }, &sun); }
        }
        draw_text_center(gfx, d2d, tr(cfg.language, "Clic para elegir foto", "Click to pick photo"), D2D_RECT_F { left: card.left + 12.0, top: cy + 28.0, right: card.right - 12.0, bottom: cy + 54.0 }, 12.2, weight_medium(), muted);
    }
}

pub(super) fn hover_size_pill_rect(card_right: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: card_right - 74.0,
        top: SHADOW_PAD + 8.0,
        right: card_right - 8.0,
        bottom: SHADOW_PAD + 28.0,
    }
}

/// Translucent macOS floating S · M · L quick-resize capsule revealed with a 240 Hz spring on widget hover!
pub(super) fn draw_hover_size_pill(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    cur_sz: WidgetSize,
    hover_local: Option<(f32, f32)>,
    accent_rgb: [u8; 3],
    hover_t: f32,
) {
    let t = hover_t.clamp(0.0, 1.0);
    if t <= 0.015 {
        return;
    }
    let lift = (1.0 - t) * -3.5;
    let raw = hover_size_pill_rect(card.right);
    let pill = D2D_RECT_F {
        left: raw.left,
        top: raw.top + lift,
        right: raw.right,
        bottom: raw.bottom + lift,
    };
    let prr = D2D1_ROUNDED_RECT { rect: pill, radiusX: 10.0, radiusY: 10.0 };
    if let Some(bg) = solid_brush(d2d, rgba(12, 14, 22, 0.84 * t)) {
        unsafe { d2d.FillRoundedRectangle(&prr, &bg); }
    }
    if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.26 * t)) {
        unsafe { d2d.DrawRoundedRectangle(&prr, &bd, 0.9, None); }
    }
    let [ar, ag, ab] = accent_rgb;
    let seg_w = (pill.right - pill.left - 4.0) / 3.0;
    let sizes = [WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large];
    for (i, &sz) in sizes.iter().enumerate() {
        let sr = D2D_RECT_F {
            left: pill.left + 2.0 + i as f32 * seg_w,
            top: pill.top + 2.0,
            right: pill.left + 2.0 + (i + 1) as f32 * seg_w,
            bottom: pill.bottom - 2.0,
        };
        let is_cur = sz == cur_sz;
        let is_hov = hover_local
            .map(|(mx, my)| mx >= sr.left && mx <= sr.right && my >= sr.top && my <= sr.bottom)
            .unwrap_or(false);
        if is_cur || is_hov {
            let col = if is_cur {
                rgba(ar, ag, ab, 0.96 * t)
            } else {
                rgba(255, 255, 255, 0.18 * t)
            };
            if let Some(sb) = solid_brush(d2d, col) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 7.5, radiusY: 7.5 }, &sb); }
            }
        }
        draw_text_center(
            gfx,
            d2d,
            sz.short_label(),
            sr,
            9.5,
            if is_cur { weight_bold() } else { weight_semibold() },
            if is_cur {
                rgba(255, 255, 255, 0.99 * t)
            } else {
                rgba(255, 255, 255, 0.68 * t)
            },
        );
    }
}

/// 9. iPhone / macOS Studio System Monitor Widget (S: CPU+RAM rings | M: Rings + Live Sparklines + Disk | L: Full Studio Dashboard!)
#[allow(clippy::too_many_arguments)]
pub(super) fn render_ios_system_monitor(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    live: &LiveSystemState,
    cpu_hist: &[f32],
    ram_hist: &[f32],
    disk_used: f32,
    disk_total: f32,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let pad = 16.0;
    let t = &live.telemetry;
    let cyan = rgba(56, 189, 248, 1.0);
    let green = rgba(48, 209, 88, 1.0);
    let violet = rgba(191, 90, 242, 1.0);
    let track = rgba(255, 255, 255, 0.12);

    match sz {
        WidgetSize::Small => {
            draw_text_left(gfx, d2d, tr(cfg.language, "MONITOR PC", "PC MONITOR"), D2D_RECT_F { left: card.left + pad, top: card.top + 12.0, right: card.right - pad, bottom: card.top + 28.0 }, 10.2, weight_bold(), cyan);
            let cy = card.top + 82.0;
            let c1x = card.left + 50.0;
            let c2x = card.right - 50.0;

            draw_progress_ring(gfx, d2d, c1x, cy, 31.0, 5.2, (t.sys_cpu_pct / 100.0).clamp(0.02, 1.0), track, cyan);
            draw_text_center(gfx, d2d, &format!("{:.0}%", t.sys_cpu_pct), D2D_RECT_F { left: c1x - 26.0, top: cy - 11.0, right: c1x + 26.0, bottom: cy + 9.0 }, 13.5, weight_bold(), primary);
            draw_text_center(gfx, d2d, "CPU", D2D_RECT_F { left: c1x - 26.0, top: cy + 34.0, right: c1x + 26.0, bottom: cy + 50.0 }, 10.2, weight_bold(), muted);

            draw_progress_ring(gfx, d2d, c2x, cy, 31.0, 5.2, (t.sys_ram_pct as f32 / 100.0).clamp(0.02, 1.0), track, green);
            draw_text_center(gfx, d2d, &format!("{}%", t.sys_ram_pct), D2D_RECT_F { left: c2x - 26.0, top: cy - 11.0, right: c2x + 26.0, bottom: cy + 9.0 }, 13.5, weight_bold(), primary);
            draw_text_center(gfx, d2d, "RAM", D2D_RECT_F { left: c2x - 26.0, top: cy + 34.0, right: c2x + 26.0, bottom: cy + 50.0 }, 10.2, weight_bold(), muted);

            let foot_lbl = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                gpu_s
            } else {
                format!("Aether: {:.1} MB", t.own_ram_mb)
            };
            draw_text_center(
                gfx, d2d,
                &foot_lbl,
                D2D_RECT_F { left: card.left + pad, top: card.bottom - 26.0, right: card.right - pad, bottom: card.bottom - 10.0 },
                10.5, weight_semibold(), rgba(74, 222, 128, 0.92),
            );
        }
        WidgetSize::Medium => {
            draw_text_left(gfx, d2d, tr(cfg.language, "RENDIMIENTO EN VIVO", "LIVE SYSTEM TELEMETRY"), D2D_RECT_F { left: card.left + pad, top: card.top + 12.0, right: card.right - 120.0, bottom: card.top + 28.0 }, 10.2, weight_bold(), cyan);
            let top_right_lbl = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                gpu_s
            } else {
                format!("Aether {:.1} MB", t.own_ram_mb)
            };
            draw_text_right(gfx, d2d, &top_right_lbl, D2D_RECT_F { left: card.right - 146.0, top: card.top + 12.0, right: card.right - pad, bottom: card.top + 28.0 }, 10.2, weight_bold(), green);

            let half_w = (card.right - card.left - pad * 2.0 - 12.0) * 0.5;
            // Left: CPU Ring + Live Sparkline
            let l_cx = card.left + pad + 32.0;
            let r_cy = card.top + 78.0;
            draw_progress_ring(gfx, d2d, l_cx, r_cy, 29.0, 5.0, (t.sys_cpu_pct / 100.0).clamp(0.02, 1.0), track, cyan);
            draw_text_center(gfx, d2d, &format!("{:.0}%", t.sys_cpu_pct), D2D_RECT_F { left: l_cx - 24.0, top: r_cy - 10.0, right: l_cx + 24.0, bottom: r_cy + 10.0 }, 13.0, weight_bold(), primary);
            draw_text_left(gfx, d2d, "CPU", D2D_RECT_F { left: l_cx + 38.0, top: card.top + 46.0, right: card.left + pad + half_w, bottom: card.top + 64.0 }, 12.0, weight_bold(), primary);
            draw_sparkline(gfx, d2d, D2D_RECT_F { left: l_cx + 38.0, top: card.top + 66.0, right: card.left + pad + half_w - 4.0, bottom: card.top + 108.0 }, cpu_hist, cyan, 1.8);

            // Right: RAM Ring + Live Sparkline
            let rx0 = card.left + pad + half_w + 12.0;
            let r_cx = rx0 + 32.0;
            draw_progress_ring(gfx, d2d, r_cx, r_cy, 29.0, 5.0, (t.sys_ram_pct as f32 / 100.0).clamp(0.02, 1.0), track, green);
            draw_text_center(gfx, d2d, &format!("{}%", t.sys_ram_pct), D2D_RECT_F { left: r_cx - 24.0, top: r_cy - 10.0, right: r_cx + 24.0, bottom: r_cy + 10.0 }, 13.0, weight_bold(), primary);
            draw_text_left(gfx, d2d, "RAM", D2D_RECT_F { left: r_cx + 38.0, top: card.top + 46.0, right: card.right - pad, bottom: card.top + 64.0 }, 12.0, weight_bold(), primary);
            draw_sparkline(gfx, d2d, D2D_RECT_F { left: r_cx + 38.0, top: card.top + 66.0, right: card.right - pad, bottom: card.top + 108.0 }, ram_hist, green, 1.8);

            // Bottom Disk C: Capacity Bar + Live Network Throughput
            let disk_frac = if disk_total > 0.1 { (disk_used / disk_total).clamp(0.02, 1.0) } else { 0.45 };
            draw_text_left(
                gfx, d2d,
                &format!("↓ {} · ↑ {}", format_net_speed(t.net_down_kbps), format_net_speed(t.net_up_kbps)),
                D2D_RECT_F { left: card.left + pad, top: card.bottom - 42.0, right: card.right - 114.0, bottom: card.bottom - 24.0 },
                10.6, weight_semibold(), rgba(56, 212, 168, 0.95),
            );
            draw_text_right(gfx, d2d, &format!("C: {:.0}/{:.0} GB", disk_used, disk_total), D2D_RECT_F { left: card.right - 122.0, top: card.bottom - 42.0, right: card.right - pad, bottom: card.bottom - 24.0 }, 10.6, weight_semibold(), muted);
            let bar = D2D_RECT_F { left: card.left + pad, top: card.bottom - 20.0, right: card.right - pad, bottom: card.bottom - 13.0 };
            if let Some(tb) = solid_brush(d2d, track) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: 3.5, radiusY: 3.5 }, &tb); }
            }
            if let Some(gb) = linear_gradient_brush(d2d, D2D_POINT_2F { x: bar.left, y: bar.top }, D2D_POINT_2F { x: bar.right, y: bar.top }, cyan, violet) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: bar.left + (bar.right - bar.left) * disk_frac, ..bar }, radiusX: 3.5, radiusY: 3.5 }, &gb);
                }
            }
        }
        WidgetSize::Large => {
            draw_text_left(gfx, d2d, tr(cfg.language, "MONITOR DE SISTEMA PRO", "SYSTEM MONITOR PRO"), D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.right - 120.0, bottom: card.top + 32.0 }, 11.5, weight_bold(), cyan);
            let up = get_system_uptime_secs();
            let up_str = format!("{}h {:02}m", up / 3600, (up % 3600) / 60);
            draw_text_right(gfx, d2d, &format!("UP {}", up_str), D2D_RECT_F { left: card.right - 120.0, top: card.top + 14.0, right: card.right - pad, bottom: card.top + 32.0 }, 11.0, weight_semibold(), muted);

            // Top Dual Large Rings (CPU + RAM)
            let c1x = card.left + 94.0;
            let c2x = card.right - 94.0;
            let cy = card.top + 104.0;
            draw_soft_glow_ellipse(d2d, c1x, cy, 56.0, 56.0, 56, 189, 248, 0.14);
            draw_soft_glow_ellipse(d2d, c2x, cy, 56.0, 56.0, 48, 209, 88, 0.14);
            draw_progress_ring(gfx, d2d, c1x, cy, 48.0, 7.0, (t.sys_cpu_pct / 100.0).clamp(0.02, 1.0), track, cyan);
            draw_text_center(gfx, d2d, &format!("{:.0}%", t.sys_cpu_pct), D2D_RECT_F { left: c1x - 36.0, top: cy - 16.0, right: c1x + 36.0, bottom: cy + 8.0 }, 20.0, weight_bold(), primary);
            draw_text_center(gfx, d2d, "CPU", D2D_RECT_F { left: c1x - 30.0, top: cy + 10.0, right: c1x + 30.0, bottom: cy + 26.0 }, 10.8, weight_bold(), cyan);

            draw_progress_ring(gfx, d2d, c2x, cy, 48.0, 7.0, (t.sys_ram_pct as f32 / 100.0).clamp(0.02, 1.0), track, green);
            draw_text_center(gfx, d2d, &format!("{}%", t.sys_ram_pct), D2D_RECT_F { left: c2x - 36.0, top: cy - 16.0, right: c2x + 36.0, bottom: cy + 8.0 }, 20.0, weight_bold(), primary);
            draw_text_center(gfx, d2d, "RAM", D2D_RECT_F { left: c2x - 30.0, top: cy + 10.0, right: c2x + 30.0, bottom: cy + 26.0 }, 10.8, weight_bold(), green);

            // Middle Dual Live Sparklines
            let sp_y = card.top + 174.0;
            let half_w = (card.right - card.left - pad * 2.0 - 14.0) * 0.5;
            draw_sparkline(gfx, d2d, D2D_RECT_F { left: card.left + pad, top: sp_y, right: card.left + pad + half_w, bottom: sp_y + 52.0 }, cpu_hist, cyan, 2.0);
            draw_sparkline(gfx, d2d, D2D_RECT_F { left: card.right - pad - half_w, top: sp_y, right: card.right - pad, bottom: sp_y + 52.0 }, ram_hist, green, 2.0);

            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: card.top + 242.0 }, D2D_POINT_2F { x: card.right - pad, y: card.top + 242.0 }, &dv, 0.8, None); }
            }

            // Disk C: Bar
            let disk_frac = if disk_total > 0.1 { (disk_used / disk_total).clamp(0.02, 1.0) } else { 0.45 };
            draw_text_left(gfx, d2d, tr(cfg.language, "Almacenamiento SSD (C:)", "SSD Storage (C:)"), D2D_RECT_F { left: card.left + pad, top: card.top + 252.0, right: card.left + 200.0, bottom: card.top + 272.0 }, 12.2, weight_semibold(), primary);
            draw_text_right(gfx, d2d, &format!("{:.0} / {:.0} GB", disk_used, disk_total), D2D_RECT_F { left: card.left + 190.0, top: card.top + 252.0, right: card.right - pad, bottom: card.top + 272.0 }, 12.0, weight_semibold(), muted);
            let bar = D2D_RECT_F { left: card.left + pad, top: card.top + 278.0, right: card.right - pad, bottom: card.top + 286.0 };
            if let Some(tb) = solid_brush(d2d, track) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: 4.0, radiusY: 4.0 }, &tb); }
            }
            if let Some(gb) = linear_gradient_brush(d2d, D2D_POINT_2F { x: bar.left, y: bar.top }, D2D_POINT_2F { x: bar.right, y: bar.top }, cyan, violet) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: bar.left + (bar.right - bar.left) * disk_frac, ..bar }, radiusX: 4.0, radiusY: 4.0 }, &gb);
                }
            }

            // Bottom Aether Live Efficiency + Live Network Speed Card
            let eff = D2D_RECT_F { left: card.left + pad, top: card.bottom - 56.0, right: card.right - pad, bottom: card.bottom - 14.0 };
            if let Some(ebg) = solid_brush(d2d, rgba(255, 255, 255, 0.06)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: eff, radiusX: 12.0, radiusY: 12.0 }, &ebg); }
            }
            draw_text_left(gfx, d2d, &format!("↓ {}   ↑ {}", format_net_speed(t.net_down_kbps), format_net_speed(t.net_up_kbps)), D2D_RECT_F { left: eff.left + 12.0, top: eff.top + 5.0, right: eff.left + 190.0, bottom: eff.top + 22.0 }, 11.4, weight_bold(), rgba(56, 212, 168, 0.96));
            let sub_meta = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                if t.gpu_vram_total_gb > 0.5 {
                    format!("{} · {:.1}/{:.0} GB", gpu_s, t.gpu_vram_used_gb, t.gpu_vram_total_gb)
                } else {
                    gpu_s
                }
            } else {
                "Aether · Direct2D · 240 Hz".to_string()
            };
            draw_text_left(gfx, d2d, &sub_meta, D2D_RECT_F { left: eff.left + 12.0, top: eff.top + 22.0, right: eff.left + 215.0, bottom: eff.bottom - 4.0 }, 9.8, weight_semibold(), muted);
            draw_text_right(gfx, d2d, &format!("{:.1} MB  ·  {:.1}% CPU", t.own_ram_mb, t.own_cpu_pct), D2D_RECT_F { left: eff.left + 170.0, top: eff.top, right: eff.right - 12.0, bottom: eff.bottom }, 12.0, weight_bold(), green);
        }
    }
}

/// 10. iPhone Apple Music / Now Playing Desktop Widget (S: Full-Bleed Cover | M: Horizontal Player | L: Studio Album View!)
#[allow(clippy::too_many_arguments)]
pub(super) fn render_ios_now_playing(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    live: &LiveSystemState,
    art_bmp: Option<&ID2D1Bitmap>,
    accent: [u8; 3],
    hover_local: Option<(f32, f32)>,
) {
    let [ar, ag, ab] = accent;
    draw_soft_shadow(d2d, card, CARD_RADIUS, 9.0, 4.5, 0.44);

    // Rich album-accented Apple Music card backdrop
    let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS };
    let top_c = rgba((ar as f32 * 0.42 + 16.0).min(255.0) as u8, (ag as f32 * 0.42 + 16.0).min(255.0) as u8, (ab as f32 * 0.42 + 22.0).min(255.0) as u8, 0.94);
    let bot_c = rgba((ar as f32 * 0.18 + 10.0).min(255.0) as u8, (ag as f32 * 0.18 + 10.0).min(255.0) as u8, (ab as f32 * 0.18 + 14.0).min(255.0) as u8, 0.97);
    if let Some(bg) = linear_gradient_brush(d2d, D2D_POINT_2F { x: card.left, y: card.top }, D2D_POINT_2F { x: card.right, y: card.bottom }, top_c, bot_c) {
        unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
    }

    let title = if live.media.title.is_empty() {
        tr(cfg.language, "Sin música", "Not Playing")
    } else {
        &live.media.title
    };
    let artist = if live.media.artist.is_empty() {
        tr(cfg.language, "Spotify / YouTube", "Spotify / YouTube")
    } else {
        &live.media.artist
    };

    let mut eff_pos = live.media.position_secs;
    if live.media.is_playing {
        if let Some(at) = live.media.position_updated_at {
            eff_pos += at.elapsed().as_secs_f64();
        }
    }
    let has_dur = live.media.duration_secs > 1.0;
    let frac = if has_dur {
        (eff_pos / live.media.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    match sz {
        WidgetSize::Small => {
            if let Some(bmp) = art_bmp {
                draw_cover_squircle_bitmap(gfx, d2d, bmp, card, CARD_RADIUS, 1.0);
                // Smooth bottom readability scrim
                let scrim = D2D_RECT_F { top: card.top + 76.0, ..card };
                if let Some(sg) = linear_gradient_brush(d2d, D2D_POINT_2F { x: card.left, y: scrim.top }, D2D_POINT_2F { x: card.left, y: card.bottom }, rgba(0, 0, 0, 0.0), rgba(0, 0, 0, 0.84)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: card, radiusX: CARD_RADIUS, radiusY: CARD_RADIUS }, &sg); }
                }
            } else {
                draw_text_center(gfx, d2d, "♪", D2D_RECT_F { top: card.top + 18.0, bottom: card.top + 104.0, ..card }, 52.0, weight_bold(), rgba(255, 255, 255, 0.72));
            }
            // Floating circular Play/Pause badge top-left
            let p_cx = card.left + 26.0;
            let p_cy = card.top + 26.0;
            if let Some(pb) = solid_brush(d2d, rgba(255, 255, 255, 0.92)) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: p_cx, y: p_cy }, radiusX: 13.0, radiusY: 13.0 }, &pb); }
            }
            draw_widget_play_pause(gfx, d2d, p_cx, p_cy, live.media.is_playing, rgba(14, 14, 18, 0.98), 0.72);

            draw_text_left(gfx, d2d, title, D2D_RECT_F { left: card.left + 14.0, top: card.bottom - 48.0, right: card.right - 14.0, bottom: card.bottom - 28.0 }, 13.5, weight_bold(), rgba(255, 255, 255, 0.99));
            draw_text_left(gfx, d2d, artist, D2D_RECT_F { left: card.left + 14.0, top: card.bottom - 28.0, right: card.right - 14.0, bottom: card.bottom - 12.0 }, 11.2, weight_medium(), rgba(255, 255, 255, 0.74));
        }
        WidgetSize::Medium => {
            let pad = 16.0;
            let art_r = D2D_RECT_F { left: card.left + pad, top: card.top + 24.0, right: card.left + pad + 128.0, bottom: card.top + 152.0 };
            with_rounded_clip(gfx, d2d, card, CARD_RADIUS, || {
                draw_soft_glow_ellipse(d2d, (art_r.left + art_r.right) * 0.5, (art_r.top + art_r.bottom) * 0.5, 72.0, 68.0, ar, ag, ab, 0.34);
            });
            if let Some(bmp) = art_bmp {
                draw_squircle_bitmap(gfx, d2d, bmp, art_r, 16.0, 1.0);
            } else {
                if let Some(abg) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: art_r, radiusX: 16.0, radiusY: 16.0 }, &abg); }
                }
                draw_text_center(gfx, d2d, "♪", art_r, 44.0, weight_bold(), rgba(255, 255, 255, 0.85));
            }

            let tx = art_r.right + 16.0;
            draw_text_left(gfx, d2d, if live.media.is_playing { tr(cfg.language, "SONANDO AHORA", "NOW PLAYING") } else { tr(cfg.language, "EN PAUSA", "PAUSED") }, D2D_RECT_F { left: tx, top: card.top + 22.0, right: card.right - pad, bottom: card.top + 38.0 }, 9.8, weight_bold(), rgba(255, 255, 255, 0.62));
            draw_text_left(gfx, d2d, title, D2D_RECT_F { left: tx, top: card.top + 40.0, right: card.right - pad, bottom: card.top + 66.0 }, 16.5, weight_bold(), rgba(255, 255, 255, 0.99));
            draw_text_left(gfx, d2d, artist, D2D_RECT_F { left: tx, top: card.top + 66.0, right: card.right - pad, bottom: card.top + 88.0 }, 12.8, weight_medium(), rgba(255, 255, 255, 0.68));

            // Interactive clickable seek bar (thickens with scrub knob on hover!)
            let bar_hov = has_dur
                && hover_local
                    .map(|(hx, hy)| hx >= tx - 4.0 && hx <= card.right - pad + 4.0 && hy >= card.top + 88.0 && hy <= card.top + 116.0)
                    .unwrap_or(false);
            let bh = if bar_hov { 6.0 } else { 4.0 };
            let bar = D2D_RECT_F { left: tx, top: card.top + 102.0 - bh * 0.5, right: card.right - pad, bottom: card.top + 102.0 + bh * 0.5 };
            if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, if bar_hov { 0.28 } else { 0.18 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: bh * 0.5, radiusY: bh * 0.5 }, &tb); }
            }
            if frac > 0.01 {
                if let Some(fb) = solid_brush(d2d, rgba(255, 255, 255, 0.96)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: bar.left + (bar.right - bar.left) * frac, ..bar }, radiusX: bh * 0.5, radiusY: bh * 0.5 }, &fb); }
                }
            }
            if bar_hov {
                let kx = (bar.left + (bar.right - bar.left) * frac).clamp(bar.left + 4.0, bar.right - 4.0);
                if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 1.0)) {
                    unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: card.top + 102.0 }, radiusX: 5.0, radiusY: 5.0 }, &kb); }
                }
            }
            if has_dur {
                let pos_s = format_media_mm_ss(eff_pos.min(live.media.duration_secs));
                let dur_s = format_media_mm_ss(live.media.duration_secs);
                draw_text_left(gfx, d2d, &pos_s, D2D_RECT_F { left: tx, top: card.top + 107.0, right: tx + 52.0, bottom: card.top + 121.0 }, 9.2, weight_semibold(), rgba(255, 255, 255, 0.56));
                draw_text_right(gfx, d2d, &dur_s, D2D_RECT_F { left: card.right - pad - 52.0, top: card.top + 107.0, right: card.right - pad, bottom: card.top + 121.0 }, 9.2, weight_semibold(), rgba(255, 255, 255, 0.56));
            }

            // Prev | Play-Pause | Next vector transport controls
            let ctrl_cx = (tx + card.right - pad) * 0.5;
            let ctrl_cy = card.bottom - 34.0;
            draw_widget_skip(gfx, d2d, ctrl_cx - 56.0, ctrl_cy, true, rgba(255, 255, 255, 0.90));
            if let Some(pb) = solid_brush(d2d, rgba(255, 255, 255, 0.96)) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: ctrl_cx, y: ctrl_cy }, radiusX: 18.0, radiusY: 18.0 }, &pb); }
            }
            draw_widget_play_pause(gfx, d2d, ctrl_cx, ctrl_cy, live.media.is_playing, rgba(12, 12, 16, 0.98), 0.95);
            draw_widget_skip(gfx, d2d, ctrl_cx + 56.0, ctrl_cy, false, rgba(255, 255, 255, 0.90));
        }
        WidgetSize::Large => {
            let pad = 20.0;
            let cx = (card.left + card.right) * 0.5;
            let art_sz = 186.0;
            let art_r = D2D_RECT_F { left: cx - art_sz * 0.5, top: card.top + 22.0, right: cx + art_sz * 0.5, bottom: card.top + 22.0 + art_sz };
            with_rounded_clip(gfx, d2d, card, CARD_RADIUS, || {
                draw_soft_glow_ellipse(d2d, cx, (art_r.top + art_r.bottom) * 0.5, 118.0, 108.0, ar, ag, ab, 0.36);
            });
            if let Some(bmp) = art_bmp {
                draw_squircle_bitmap(gfx, d2d, bmp, art_r, 20.0, 1.0);
            } else {
                if let Some(abg) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: art_r, radiusX: 20.0, radiusY: 20.0 }, &abg); }
                }
                draw_text_center(gfx, d2d, "♪", art_r, 64.0, weight_bold(), rgba(255, 255, 255, 0.85));
            }

            draw_text_center(gfx, d2d, title, D2D_RECT_F { left: card.left + pad, top: art_r.bottom + 14.0, right: card.right - pad, bottom: art_r.bottom + 38.0 }, 17.5, weight_bold(), rgba(255, 255, 255, 0.99));
            draw_text_center(gfx, d2d, artist, D2D_RECT_F { left: card.left + pad, top: art_r.bottom + 38.0, right: card.right - pad, bottom: art_r.bottom + 58.0 }, 13.0, weight_medium(), rgba(255, 255, 255, 0.68));

            let bar_cy = art_r.bottom + 70.5;
            let bar_hov = has_dur
                && hover_local
                    .map(|(hx, hy)| hx >= card.left + pad - 4.0 && hx <= card.right - pad + 4.0 && hy >= bar_cy - 14.0 && hy <= bar_cy + 14.0)
                    .unwrap_or(false);
            let bh = if bar_hov { 7.0 } else { 5.0 };
            let bar = D2D_RECT_F { left: card.left + pad, top: bar_cy - bh * 0.5, right: card.right - pad, bottom: bar_cy + bh * 0.5 };
            if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, if bar_hov { 0.28 } else { 0.18 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: bh * 0.5, radiusY: bh * 0.5 }, &tb); }
            }
            if frac > 0.01 {
                if let Some(fb) = solid_brush(d2d, rgba(255, 255, 255, 0.96)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: bar.left + (bar.right - bar.left) * frac, ..bar }, radiusX: bh * 0.5, radiusY: bh * 0.5 }, &fb); }
                }
            }
            if bar_hov {
                let kx = (bar.left + (bar.right - bar.left) * frac).clamp(bar.left + 4.0, bar.right - 4.0);
                if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 1.0)) {
                    unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: bar_cy }, radiusX: 5.5, radiusY: 5.5 }, &kb); }
                }
            }
            if has_dur {
                let pos_s = format_media_mm_ss(eff_pos.min(live.media.duration_secs));
                let dur_s = format_media_mm_ss(live.media.duration_secs);
                draw_text_left(gfx, d2d, &pos_s, D2D_RECT_F { left: card.left + pad, top: bar_cy + 5.0, right: card.left + pad + 56.0, bottom: bar_cy + 19.0 }, 9.6, weight_semibold(), rgba(255, 255, 255, 0.58));
                draw_text_right(gfx, d2d, &dur_s, D2D_RECT_F { left: card.right - pad - 56.0, top: bar_cy + 5.0, right: card.right - pad, bottom: bar_cy + 19.0 }, 9.6, weight_semibold(), rgba(255, 255, 255, 0.58));
            }

            let ctrl_cy = card.bottom - 36.0;
            draw_widget_skip(gfx, d2d, cx - 72.0, ctrl_cy, true, rgba(255, 255, 255, 0.92));
            if let Some(pb) = solid_brush(d2d, rgba(255, 255, 255, 0.97)) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: ctrl_cy }, radiusX: 22.0, radiusY: 22.0 }, &pb); }
            }
            draw_widget_play_pause(gfx, d2d, cx, ctrl_cy, live.media.is_playing, rgba(12, 12, 16, 0.98), 1.05);
            draw_widget_skip(gfx, d2d, cx + 72.0, ctrl_cy, false, rgba(255, 255, 255, 0.92));
        }
    }

    if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.24)) {
        unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.0, None); }
    }
}

pub(super) fn format_media_mm_ss(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{:02}:{:02}", m, s)
}

pub(super) fn draw_widget_play_pause(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    is_playing: bool,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    sc: f32,
) {
    if is_playing {
        if let Some(b) = solid_brush(d2d, color) {
            unsafe {
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - 4.8 * sc, top: cy - 6.8 * sc, right: cx - 1.4 * sc, bottom: cy + 6.8 * sc }, radiusX: 1.2, radiusY: 1.2 }, &b);
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx + 1.4 * sc, top: cy - 6.8 * sc, right: cx + 4.8 * sc, bottom: cy + 6.8 * sc }, radiusX: 1.2, radiusY: 1.2 }, &b);
            }
        }
    } else {
        draw_polygon_filled(
            gfx,
            d2d,
            &[
                D2D_POINT_2F { x: cx - 4.2 * sc, y: cy - 7.0 * sc },
                D2D_POINT_2F { x: cx + 6.8 * sc, y: cy },
                D2D_POINT_2F { x: cx - 4.2 * sc, y: cy + 7.0 * sc },
            ],
            color,
        );
    }
}

pub(super) fn draw_widget_skip(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    is_prev: bool,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) {
    let dir = if is_prev { -1.0 } else { 1.0 };
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx - 6.5 * dir, y: cy - 5.0 },
            D2D_POINT_2F { x: cx + 0.5 * dir, y: cy },
            D2D_POINT_2F { x: cx - 6.5 * dir, y: cy + 5.0 },
        ],
        color,
    );
    draw_polygon_filled(
        gfx,
        d2d,
        &[
            D2D_POINT_2F { x: cx + 0.5 * dir, y: cy - 5.0 },
            D2D_POINT_2F { x: cx + 7.5 * dir, y: cy },
            D2D_POINT_2F { x: cx + 0.5 * dir, y: cy + 5.0 },
        ],
        color,
    );
    if let Some(b) = solid_brush(d2d, color) {
        let bx = cx + 7.5 * dir;
        unsafe {
            d2d.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bx - 1.1, top: cy - 5.0, right: bx + 1.1, bottom: cy + 5.0 }, radiusX: 1.0, radiusY: 1.0 },
                &b,
            );
        }
    }
}

/// 11. iPhone Quick Launch / App Shortcuts Grid Widget (S: 2x2 | M: 4x2 | L: Studio 4x2 with labels!)
pub(super) fn render_ios_quick_launch(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    hover_local: Option<(f32, f32)>,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, _) = fg_colors(cfg.widget_style);
    let lang = cfg.language;

    let tiles = [
        (tr(lang, "Archivos", "Files"), "F", rgba(52, 152, 255, 0.96), rgba(26, 98, 226, 0.96)),
        ("Terminal", ">_", rgba(42, 46, 60, 0.98), rgba(18, 20, 28, 0.98)),
        ("Spotlight", "", rgba(98, 132, 255, 0.96), rgba(138, 72, 242, 0.96)),
        (tr(lang, "Ajustes", "Settings"), "", rgba(118, 126, 146, 0.96), rgba(62, 68, 84, 0.96)),
        (tr(lang, "Descargas", "Downloads"), "↓", rgba(64, 182, 255, 0.96), rgba(28, 120, 224, 0.96)),
        (tr(lang, "Papelera", "Trash"), "⌫", rgba(242, 92, 84, 0.96), rgba(196, 48, 56, 0.96)),
        (tr(lang, "Captura", "Snip"), "", rgba(48, 209, 88, 0.96), rgba(26, 156, 66, 0.96)),
        (tr(lang, "Calc", "Calc"), "÷", rgba(255, 162, 32, 0.96), rgba(224, 112, 12, 0.96)),
    ];

    let (cols, rows, count, top_pad) = match sz {
        WidgetSize::Small => (2usize, 2usize, 4usize, 14.0f32),
        WidgetSize::Medium => (4, 2, 8, 14.0),
        WidgetSize::Large => (4, 2, 8, 44.0),
    };

    if sz == WidgetSize::Large {
        let [ar, ag, ab] = cfg.accent_rgb();
        draw_text_left(
            gfx, d2d,
            tr(lang, "ACCESOS RÁPIDOS", "QUICK LAUNCH"),
            D2D_RECT_F { left: card.left + 16.0, top: card.top + 14.0, right: card.right - 16.0, bottom: card.top + 34.0 },
            11.5, weight_bold(), rgba(ar, ag, ab, 0.96),
        );
    }

    let gap = 10.0;
    let pad = 14.0;
    let avail_w = card.right - card.left - pad * 2.0;
    let avail_h = card.bottom - card.top - top_pad - pad;
    let cell_w = (avail_w - gap * (cols as f32 - 1.0)) / cols as f32;
    let cell_h = (avail_h - gap * (rows as f32 - 1.0)) / rows as f32;

    for (i, &(label, glyph, c0, c1)) in tiles.iter().take(count).enumerate() {
        let col = i % cols;
        let row = i / cols;
        let r = D2D_RECT_F {
            left: card.left + pad + col as f32 * (cell_w + gap),
            top: card.top + top_pad + row as f32 * (cell_h + gap),
            right: card.left + pad + col as f32 * (cell_w + gap) + cell_w,
            bottom: card.top + top_pad + row as f32 * (cell_h + gap) + cell_h,
        };
        let hov = hover_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false);

        let icon_h = if sz == WidgetSize::Large { cell_h * 0.56 } else { cell_h * 0.68 };
        let icon_sz = icon_h.min(cell_w * 0.72);
        let ix = (r.left + r.right - icon_sz) * 0.5;
        let iy = r.top + if sz == WidgetSize::Large { 14.0 } else { 4.0 };
        let ir = D2D_RECT_F { left: ix, top: iy, right: ix + icon_sz, bottom: iy + icon_sz };
        let rad = icon_sz * 0.28;

        if hov {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.10)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 12.0, radiusY: 12.0 }, &hb); }
            }
        }
        if let Some(bg) = linear_gradient_brush(d2d, D2D_POINT_2F { x: ir.left, y: ir.top }, D2D_POINT_2F { x: ir.right, y: ir.bottom }, c0, c1) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ir, radiusX: rad, radiusY: rad }, &bg); }
        }
        let ic_col = rgba(255, 255, 255, 0.98);
        let icx = (ir.left + ir.right) * 0.5;
        let icy = (ir.top + ir.bottom) * 0.5;
        let isz = (icon_sz * 0.52).clamp(14.0, 26.0);
        match i {
            2 => draw_sf_search(gfx, d2d, icx, icy, isz, ic_col),
            3 => draw_sf_gear(gfx, d2d, icx, icy, isz, ic_col),
            6 => draw_sf_capture(gfx, d2d, icx, icy, isz, ic_col),
            _ => draw_text_center(gfx, d2d, glyph, ir, (icon_sz * 0.44).clamp(14.0, 26.0), weight_bold(), ic_col),
        }
        draw_text_center(
            gfx, d2d, label,
            D2D_RECT_F { left: r.left - 2.0, top: ir.bottom + 3.0, right: r.right + 2.0, bottom: r.bottom },
            if sz == WidgetSize::Large { 11.2 } else { 9.8 },
            weight_semibold(),
            if hov { primary } else { muted },
        );
    }
}

/// 12. iPhone Batteries & Multi-Drive Storage Widget (S: Main Power Ring | M: 4 iOS Device Rings | L: Rings + All Local Drives!)
#[allow(clippy::too_many_arguments)]
pub(super) fn render_ios_battery_power(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    live: &LiveSystemState,
    disk_used: f32,
    disk_total: f32,
    drives: &[DriveUsage],
    active_plan: PowerPlan,
    hover_local: Option<(f32, f32)>,
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let pad = 16.0;
    let t = &live.telemetry;
    let green = rgba(48, 209, 88, 1.0);
    let cyan = rgba(56, 189, 248, 1.0);
    let amber = rgba(255, 159, 10, 1.0);
    let violet = rgba(191, 90, 242, 1.0);
    let track = rgba(255, 255, 255, 0.14);

    let pwr_pct = if t.has_battery { t.battery_pct as f32 } else { 100.0 };
    let ssd_pct = if disk_total > 0.1 { (disk_used / disk_total * 100.0).clamp(1.0, 100.0) } else { 45.0 };

    match sz {
        WidgetSize::Small => {
            let cx = (card.left + card.right) * 0.5;
            let cy = card.top + 68.0;
            draw_soft_glow_ellipse(d2d, cx, cy, 52.0, 52.0, 48, 209, 88, 0.20);
            draw_progress_ring(gfx, d2d, cx, cy, 42.0, 6.8, (pwr_pct / 100.0).clamp(0.02, 1.0), track, green);
            // Crisp Direct2D Vector Battery Capsule / Lightning Icon (zero fallback emoji!)
            let bw = 26.0;
            let bh = 14.0;
            let br = D2D_RECT_F { left: cx - bw * 0.5 - 1.5, top: cy - bh * 0.5, right: cx + bw * 0.5 - 1.5, bottom: cy + bh * 0.5 };
            if let Some(gb) = solid_brush(d2d, green) {
                unsafe {
                    d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: br, radiusX: 3.6, radiusY: 3.6 }, &gb, 1.8, None);
                    // Battery positive terminal tip
                    let tip = D2D_RECT_F { left: br.right + 1.5, top: cy - 3.0, right: br.right + 4.0, bottom: cy + 3.0 };
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tip, radiusX: 1.2, radiusY: 1.2 }, &gb);
                    // Fill proportional charge bar
                    let fill_w = ((bw - 5.2) * (pwr_pct / 100.0).clamp(0.12, 1.0)).max(3.0);
                    let fill_r = D2D_RECT_F { left: br.left + 2.6, top: br.top + 2.6, right: br.left + 2.6 + fill_w, bottom: br.bottom - 2.6 };
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fill_r, radiusX: 1.6, radiusY: 1.6 }, &gb);
                }
            }
            let lbl = if t.has_battery {
                format!("{}%", t.battery_pct)
            } else {
                tr(cfg.language, "Corriente AC", "AC Power").to_string()
            };
            draw_text_center(gfx, d2d, &lbl, D2D_RECT_F { left: card.left + 10.0, top: card.bottom - 50.0, right: card.right - 10.0, bottom: card.bottom - 26.0 }, 17.0, weight_bold(), primary);
            let up = get_system_uptime_secs();
            draw_text_center(gfx, d2d, &format!("UP {}h {:02}m", up / 3600, (up % 3600) / 60), D2D_RECT_F { left: card.left + 10.0, top: card.bottom - 26.0, right: card.right - 10.0, bottom: card.bottom - 10.0 }, 10.8, weight_medium(), muted);
        }
        WidgetSize::Medium | WidgetSize::Large => {
            let ring_y = card.top + 66.0;
            let rings = [
                (if t.has_battery { tr(cfg.language, "Batería", "Battery") } else { "AC" }, pwr_pct, if t.has_battery { format!("{}%", t.battery_pct) } else { "100%".into() }, green),
                ("CPU", t.sys_cpu_pct, format!("{:.0}%", t.sys_cpu_pct), cyan),
                ("RAM", t.sys_ram_pct as f32, format!("{}%", t.sys_ram_pct), amber),
                ("SSD C:", ssd_pct, format!("{:.0}%", ssd_pct), violet),
            ];
            let col_w = (card.right - card.left - pad * 2.0) / 4.0;
            for (i, (lbl, pct, val_s, col)) in rings.iter().enumerate() {
                let cx = card.left + pad + (i as f32 + 0.5) * col_w;
                draw_progress_ring(gfx, d2d, cx, ring_y, 28.0, 5.2, (*pct / 100.0).clamp(0.03, 1.0), track, *col);
                draw_text_center(gfx, d2d, val_s, D2D_RECT_F { left: cx - 24.0, top: ring_y - 11.0, right: cx + 24.0, bottom: ring_y + 11.0 }, 12.0, weight_bold(), primary);
                draw_text_center(gfx, d2d, lbl, D2D_RECT_F { left: cx - col_w * 0.5, top: ring_y + 38.0, right: cx + col_w * 0.5, bottom: ring_y + 56.0 }, 11.5, weight_semibold(), muted);
            }

            if sz == WidgetSize::Medium {
                // Compact interactive Power Mode pill at bottom center of Medium BatteryPower widget
                let [pr, pg, pb] = active_plan.accent_rgb();
                let pill_r = D2D_RECT_F {
                    left: card.left + 72.0,
                    top: card.bottom - 30.0,
                    right: card.right - 72.0,
                    bottom: card.bottom - 9.0,
                };
                let pill_hov = hover_local
                    .map(|(hx, hy)| hx >= pill_r.left && hx <= pill_r.right && hy >= pill_r.top && hy <= pill_r.bottom)
                    .unwrap_or(false);
                if let Some(bg) = solid_brush(d2d, rgba(pr, pg, pb, if pill_hov { 0.34 } else { 0.20 })) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pill_r, radiusX: 9.5, radiusY: 9.5 }, &bg); }
                }
                let lbl = format!("{} · {}", tr(cfg.language, "Plan", "Power"), active_plan.short_label(cfg.language));
                draw_text_center(gfx, d2d, &lbl, pill_r, 10.2, weight_semibold(), primary);
            } else if sz == WidgetSize::Large {
                let div_y = card.top + 148.0;
                if let Some(dv) = solid_brush(d2d, divider) {
                    unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: div_y }, D2D_POINT_2F { x: card.right - pad, y: div_y }, &dv, 0.8, None); }
                }
                draw_text_left(gfx, d2d, tr(cfg.language, "UNIDADES DE ALMACENAMIENTO", "STORAGE DRIVES"), D2D_RECT_F { left: card.left + pad, top: div_y + 10.0, right: card.right - pad, bottom: div_y + 26.0 }, 10.0, weight_bold(), muted);
                let mut dy = div_y + 32.0;
                let list: Vec<DriveUsage> = if drives.is_empty() {
                    vec![DriveUsage { letter: "C:".into(), used_gb: disk_used, total_gb: disk_total }]
                } else {
                    drives.iter().take(3).cloned().collect()
                };
                for drv in &list {
                    let frac = if drv.total_gb > 0.1 { (drv.used_gb / drv.total_gb).clamp(0.02, 1.0) } else { 0.4 };
                    let free_gb = (drv.total_gb - drv.used_gb).max(0.0);
                    draw_text_left(gfx, d2d, &format!("Disco {}", drv.letter), D2D_RECT_F { left: card.left + pad, top: dy, right: card.left + 120.0, bottom: dy + 17.0 }, 11.8, weight_semibold(), primary);
                    draw_text_right(gfx, d2d, &format!("{:.0} GB {} / {:.0} GB", free_gb, tr(cfg.language, "libres", "free"), drv.total_gb), D2D_RECT_F { left: card.left + 110.0, top: dy, right: card.right - pad, bottom: dy + 17.0 }, 10.6, weight_medium(), muted);
                    let bar = D2D_RECT_F { left: card.left + pad, top: dy + 20.0, right: card.right - pad, bottom: dy + 27.0 };
                    if let Some(tb) = solid_brush(d2d, track) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: 3.5, radiusY: 3.5 }, &tb); }
                    }
                    let bar_c = if frac > 0.85 { rgba(255, 69, 58, 0.96) } else { cyan };
                    if let Some(gb) = linear_gradient_brush(d2d, D2D_POINT_2F { x: bar.left, y: bar.top }, D2D_POINT_2F { x: bar.right, y: bar.top }, bar_c, violet) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: bar.left + (bar.right - bar.left) * frac, ..bar }, radiusX: 3.5, radiusY: 3.5 }, &gb); }
                    }
                    dy += 36.0;
                }

                // Bottom 3-Segment Native Windows Power Plan Switcher (Ahorro | Equilibrado | Alto Rend.)
                let bar_y = card.bottom - 40.0;
                let seg_gap = 6.0;
                let seg_w = (card.right - card.left - pad * 2.0 - seg_gap * 2.0) / 3.0;
                for (i, plan) in [PowerPlan::PowerSaver, PowerPlan::Balanced, PowerPlan::HighPerformance].iter().enumerate() {
                    let sr = D2D_RECT_F {
                        left: card.left + pad + i as f32 * (seg_w + seg_gap),
                        top: bar_y,
                        right: card.left + pad + i as f32 * (seg_w + seg_gap) + seg_w,
                        bottom: bar_y + 26.0,
                    };
                    let is_act = *plan == active_plan;
                    let is_hov = hover_local
                        .map(|(hx, hy)| hx >= sr.left && hx <= sr.right && hy >= sr.top && hy <= sr.bottom)
                        .unwrap_or(false);
                    let [pr, pg, pb] = plan.accent_rgb();
                    let bg_col = if is_act {
                        rgba(pr, pg, pb, if is_hov { 0.42 } else { 0.30 })
                    } else if is_hov {
                        rgba(255, 255, 255, 0.14)
                    } else {
                        rgba(255, 255, 255, 0.06)
                    };
                    if let Some(bg) = solid_brush(d2d, bg_col) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 9.0, radiusY: 9.0 }, &bg); }
                    }
                    if is_act {
                        if let Some(bd) = solid_brush(d2d, rgba(pr, pg, pb, 0.85)) {
                            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 9.0, radiusY: 9.0 }, &bd, 1.0, None); }
                        }
                    }
                    draw_text_center(
                        gfx,
                        d2d,
                        plan.short_label(cfg.language),
                        sr,
                        10.2,
                        if is_act { weight_bold() } else { weight_semibold() },
                        if is_act { primary } else { muted },
                    );
                }
            }
        }
    }
}

/// 13. iOS 26 Gaming Hub Widget (S: Live Ping + Game Mode | M: Ping + CPU/RAM Rings + Net | L: Full Esports Studio!)
#[allow(clippy::too_many_arguments)]
pub(super) fn render_ios_gaming_hub(
    gfx: &mut GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    card: D2D_RECT_F,
    sz: WidgetSize,
    cfg: &AppConfig,
    live: &LiveSystemState,
    cpu_hist: &[f32],
    _ram_hist: &[f32],
    ping_hist: &[f32],
) {
    draw_glass_card(d2d, card, CARD_RADIUS, cfg.widget_style, false);
    let (primary, muted, divider) = fg_colors(cfg.widget_style);
    let pad = 16.0;
    let t = &live.telemetry;
    let game_on = cfg.block_win_key_in_games;

    let (ping_txt, ping_col) = match t.net_ping_ms {
        Some(ms) if ms <= 45 => (format!("{} ms", ms), rgba(48, 209, 88, 1.0)),
        Some(ms) if ms <= 95 => (format!("{} ms", ms), rgba(255, 159, 10, 1.0)),
        Some(ms) => (format!("{} ms", ms), rgba(255, 69, 58, 1.0)),
        None => ("-- ms".to_string(), muted),
    };
    let cyan = rgba(56, 189, 248, 1.0);
    let violet = rgba(191, 90, 242, 1.0);
    let green = rgba(48, 209, 88, 1.0);
    let track = rgba(255, 255, 255, 0.14);

    match sz {
        WidgetSize::Small => {
            draw_text_left(
                gfx, d2d, "GAMING HUB",
                D2D_RECT_F { left: card.left + pad, top: card.top + 13.0, right: card.right - pad, bottom: card.top + 29.0 },
                9.8, weight_bold(), cyan,
            );
            let cx = (card.left + card.right) * 0.5;
            draw_soft_glow_ellipse(d2d, cx, card.top + 64.0, 56.0, 34.0, 48, 209, 88, 0.16);
            draw_text_center(
                gfx, d2d, &ping_txt,
                D2D_RECT_F { left: card.left + 8.0, top: card.top + 38.0, right: card.right - 8.0, bottom: card.top + 86.0 },
                30.0, weight_bold(), ping_col,
            );
            let sub_stat = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                gpu_s
            } else {
                format!("CPU {:.0}% · RAM {}%", t.sys_cpu_pct, t.sys_ram_pct)
            };
            draw_text_center(
                gfx, d2d,
                &sub_stat,
                D2D_RECT_F { left: card.left + 8.0, top: card.top + 88.0, right: card.right - 8.0, bottom: card.top + 108.0 },
                11.0, weight_semibold(), muted,
            );
            let pill = D2D_RECT_F { left: card.left + pad, top: card.bottom - 42.0, right: card.right - pad, bottom: card.bottom - 14.0 };
            let pbg = if game_on { rgba(48, 209, 88, 0.90) } else { rgba(255, 255, 255, 0.11) };
            let pfg = if game_on { rgba(12, 14, 20, 0.96) } else { primary };
            if let Some(b) = solid_brush(d2d, pbg) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pill, radiusX: 12.0, radiusY: 12.0 }, &b); }
            }
            draw_sf_gamepad(gfx, d2d, pill.left + 20.0, (pill.top + pill.bottom) * 0.5, 13.5, pfg);
            let plbl = if game_on {
                "Win Lock ON"
            } else {
                tr(cfg.language, "Modo Juego", "Game Mode")
            };
            draw_text_left(
                gfx, d2d, plbl,
                D2D_RECT_F { left: pill.left + 34.0, top: pill.top, right: pill.right - 6.0, bottom: pill.bottom },
                10.6, weight_bold(), pfg,
            );
        }
        WidgetSize::Medium => {
            let gh_hdr = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                format!("GAMING HUB · {}", gpu_s)
            } else {
                "GAMING HUB · iOS 27".to_string()
            };
            draw_text_left(
                gfx, d2d, &gh_hdr,
                D2D_RECT_F { left: card.left + pad, top: card.top + 13.0, right: card.right - pad, bottom: card.top + 29.0 },
                9.6, weight_bold(), cyan,
            );
            draw_soft_glow_ellipse(d2d, card.left + 76.0, card.top + 64.0, 62.0, 34.0, 48, 209, 88, 0.16);
            draw_text_left(
                gfx, d2d, &ping_txt,
                D2D_RECT_F { left: card.left + pad, top: card.top + 34.0, right: card.left + 162.0, bottom: card.top + 74.0 },
                30.0, weight_bold(), ping_col,
            );
            // Compact live ping sparkline under hero latency!
            if ping_hist.len() >= 2 {
                draw_sparkline(
                    gfx,
                    d2d,
                    D2D_RECT_F { left: card.left + pad, top: card.top + 78.0, right: card.left + 166.0, bottom: card.top + 108.0 },
                    ping_hist,
                    ping_col,
                    1.8,
                );
            }
            let pill = D2D_RECT_F { left: card.left + pad, top: card.bottom - 42.0, right: card.left + 168.0, bottom: card.bottom - 14.0 };
            let pbg = if game_on { rgba(48, 209, 88, 0.92) } else { rgba(255, 255, 255, 0.11) };
            let pfg = if game_on { rgba(12, 14, 20, 0.96) } else { primary };
            if let Some(b) = solid_brush(d2d, pbg) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pill, radiusX: 12.0, radiusY: 12.0 }, &b); }
            }
            draw_sf_gamepad(gfx, d2d, pill.left + 18.0, (pill.top + pill.bottom) * 0.5, 13.5, pfg);
            let plbl = if game_on {
                tr(cfg.language, "Modo Juego ON", "Game Mode ON")
            } else {
                tr(cfg.language, "Modo Juego", "Game Mode")
            };
            draw_text_left(
                gfx, d2d, plbl,
                D2D_RECT_F { left: pill.left + 32.0, top: pill.top, right: pill.right - 6.0, bottom: pill.bottom },
                10.6, weight_bold(), pfg,
            );

            // Right Side: Crisp CPU & RAM telemetry rings
            let ry = card.top + 78.0;
            let cpu_cx = card.right - 118.0;
            let ram_cx = card.right - 48.0;
            draw_progress_ring(gfx, d2d, cpu_cx, ry, 28.0, 5.2, (t.sys_cpu_pct / 100.0).clamp(0.03, 1.0), track, cyan);
            draw_text_center(gfx, d2d, &format!("{:.0}%", t.sys_cpu_pct), D2D_RECT_F { left: cpu_cx - 24.0, top: ry - 11.0, right: cpu_cx + 24.0, bottom: ry + 11.0 }, 12.2, weight_bold(), primary);
            draw_text_center(gfx, d2d, "CPU", D2D_RECT_F { left: cpu_cx - 28.0, top: ry + 36.0, right: cpu_cx + 28.0, bottom: ry + 54.0 }, 11.0, weight_semibold(), muted);

            draw_progress_ring(gfx, d2d, ram_cx, ry, 28.0, 5.2, (t.sys_ram_pct as f32 / 100.0).clamp(0.03, 1.0), track, violet);
            draw_text_center(gfx, d2d, &format!("{}%", t.sys_ram_pct), D2D_RECT_F { left: ram_cx - 24.0, top: ry - 11.0, right: ram_cx + 24.0, bottom: ry + 11.0 }, 12.2, weight_bold(), primary);
            draw_text_center(gfx, d2d, "RAM", D2D_RECT_F { left: ram_cx - 28.0, top: ry + 36.0, right: ram_cx + 28.0, bottom: ry + 54.0 }, 11.0, weight_semibold(), muted);
        }
        WidgetSize::Large => {
            draw_text_left(
                gfx, d2d, "GAMING HUB · ESPORTS TELEMETRY",
                D2D_RECT_F { left: card.left + pad, top: card.top + 14.0, right: card.right - 96.0, bottom: card.top + 32.0 },
                10.4, weight_bold(), cyan,
            );
            let top_gh_r = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                gpu_s
            } else {
                format!("Aether {:.0} MB", t.own_ram_mb)
            };
            draw_text_right(
                gfx, d2d, &top_gh_r,
                D2D_RECT_F { left: card.right - 146.0, top: card.top + 14.0, right: card.right - pad, bottom: card.top + 32.0 },
                10.0, weight_semibold(), green,
            );

            // Top hero KPI strip (PING | CPU | RAM)
            let kpi_y = card.top + 42.0;
            let kpi_w = (card.right - card.left - pad * 2.0 - 16.0) / 3.0;
            let kpis = [
                ("PING 1.1.1.1", ping_txt.as_str(), ping_col),
                ("CPU", &format!("{:.0}%", t.sys_cpu_pct), cyan),
                ("RAM", &format!("{}%", t.sys_ram_pct), violet),
            ];
            for (i, (lbl, val, col)) in kpis.iter().enumerate() {
                let kx = card.left + pad + i as f32 * (kpi_w + 8.0);
                let kr = D2D_RECT_F { left: kx, top: kpi_y, right: kx + kpi_w, bottom: kpi_y + 72.0 };
                if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 0.06)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: kr, radiusX: 14.0, radiusY: 14.0 }, &kb); }
                }
                draw_text_center(gfx, d2d, lbl, D2D_RECT_F { left: kr.left, top: kr.top + 8.0, right: kr.right, bottom: kr.top + 24.0 }, 9.2, weight_bold(), muted);
                draw_text_center(gfx, d2d, val, D2D_RECT_F { left: kr.left, top: kr.top + 24.0, right: kr.right, bottom: kr.bottom - 8.0 }, 22.0, weight_bold(), *col);
            }

            // Live PING (ms) Sparkline + Live CPU Sparkline!
            let sp_top = kpi_y + 88.0;
            let ping_min = ping_hist.iter().copied().fold(f32::MAX, f32::min);
            let ping_avg = if ping_hist.is_empty() { 0.0 } else { ping_hist.iter().sum::<f32>() / ping_hist.len() as f32 };
            draw_text_left(gfx, d2d, "PING LIVE (ms)", D2D_RECT_F { left: card.left + pad, top: sp_top, right: card.left + 140.0, bottom: sp_top + 16.0 }, 9.6, weight_bold(), ping_col);
            draw_text_right(
                gfx, d2d,
                &format!("Mín {:.0} · Med {:.0} ms", if ping_min.is_finite() { ping_min } else { 0.0 }, ping_avg),
                D2D_RECT_F { left: card.left + 130.0, top: sp_top, right: card.right - pad, bottom: sp_top + 16.0 },
                9.6, weight_medium(), muted,
            );
            draw_sparkline(gfx, d2d, D2D_RECT_F { left: card.left + pad, top: sp_top + 18.0, right: card.right - pad, bottom: sp_top + 72.0 }, ping_hist, ping_col, 2.2);

            let sp2_top = sp_top + 82.0;
            draw_text_left(gfx, d2d, "CPU LIVE", D2D_RECT_F { left: card.left + pad, top: sp2_top, right: card.left + 120.0, bottom: sp2_top + 16.0 }, 9.6, weight_bold(), cyan);
            draw_text_right(
                gfx, d2d,
                &format!("↓ {}  ·  ↑ {}", format_net_speed(t.net_down_kbps), format_net_speed(t.net_up_kbps)),
                D2D_RECT_F { left: card.left + 120.0, top: sp2_top, right: card.right - pad, bottom: sp2_top + 16.0 },
                9.8, weight_medium(), muted,
            );
            draw_sparkline(gfx, d2d, D2D_RECT_F { left: card.left + pad, top: sp2_top + 18.0, right: card.right - pad, bottom: sp2_top + 70.0 }, cpu_hist, cyan, 2.2);

            let div_y = card.bottom - 58.0;
            if let Some(dv) = solid_brush(d2d, divider) {
                unsafe { d2d.DrawLine(D2D_POINT_2F { x: card.left + pad, y: div_y }, D2D_POINT_2F { x: card.right - pad, y: div_y }, &dv, 0.8, None); }
            }
            let third = (card.right - card.left - pad * 2.0 - 12.0) / 3.0;
            let gm_r = D2D_RECT_F { left: card.left + pad, top: card.bottom - 46.0, right: card.left + pad + third, bottom: card.bottom - 14.0 };
            let ns_r = D2D_RECT_F { left: gm_r.right + 6.0, top: card.bottom - 46.0, right: gm_r.right + 6.0 + third, bottom: card.bottom - 14.0 };
            let cc_r = D2D_RECT_F { left: ns_r.right + 6.0, top: card.bottom - 46.0, right: card.right - pad, bottom: card.bottom - 14.0 };

            let gm_bg = if game_on { rgba(48, 209, 88, 0.92) } else { rgba(255, 255, 255, 0.11) };
            let gm_fg = if game_on { rgba(12, 14, 20, 0.96) } else { primary };
            if let Some(b) = solid_brush(d2d, gm_bg) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: gm_r, radiusX: 12.0, radiusY: 12.0 }, &b); }
            }
            draw_sf_gamepad(gfx, d2d, gm_r.left + 16.0, (gm_r.top + gm_r.bottom) * 0.5, 13.0, gm_fg);
            draw_text_left(
                gfx, d2d,
                if game_on { "Win Lock" } else { tr(cfg.language, "Juego", "Game") },
                D2D_RECT_F { left: gm_r.left + 29.0, top: gm_r.top, right: gm_r.right - 4.0, bottom: gm_r.bottom },
                10.2, weight_bold(), gm_fg,
            );

            let ns_on = cfg.night_shift_enabled;
            let ns_bg = if ns_on { rgba(255, 168, 48, 0.92) } else { rgba(255, 255, 255, 0.11) };
            let ns_fg = if ns_on { rgba(12, 14, 20, 0.96) } else { primary };
            if let Some(b) = solid_brush(d2d, ns_bg) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ns_r, radiusX: 12.0, radiusY: 12.0 }, &b); }
            }
            draw_sf_moon(gfx, d2d, ns_r.left + 16.0, (ns_r.top + ns_r.bottom) * 0.5, 12.5, ns_fg);
            draw_text_left(
                gfx, d2d,
                if ns_on { tr(cfg.language, "Noche ON", "Night ON") } else { tr(cfg.language, "Noche", "Night") },
                D2D_RECT_F { left: ns_r.left + 28.0, top: ns_r.top, right: ns_r.right - 4.0, bottom: ns_r.bottom },
                10.2, weight_bold(), ns_fg,
            );

            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, 0.11)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cc_r, radiusX: 12.0, radiusY: 12.0 }, &b); }
            }
            draw_sf_control_center(d2d, cc_r.left + 16.0, (cc_r.top + cc_r.bottom) * 0.5, 13.0, primary);
            draw_text_left(
                gfx, d2d,
                "Control",
                D2D_RECT_F { left: cc_r.left + 29.0, top: cc_r.top, right: cc_r.right - 4.0, bottom: cc_r.bottom },
                10.2, weight_bold(), primary,
            );
        }
    }
}

pub(super) unsafe extern "system" fn widget_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lparam.0 != 0 {
        let wp = &mut *(lparam.0 as *mut WINDOWPOS);
        if (wp.flags.0 & SWP_NOZORDER.0) == 0 {
            wp.hwndInsertAfter = crate::shell::desktop_anchor_insert_after(hwnd);
        }
        return LRESULT(0);
    }
    match msg {
        WM_MOUSEACTIVATE
        | WM_LBUTTONDOWN
        | WM_MOUSEMOVE
        | WM_LBUTTONUP
        | WM_LBUTTONDBLCLK
        | WM_MOUSEWHEEL
        | WM_RBUTTONUP
        | WM_CHAR => {
            if let Some(res) = crate::dispatch_widget_message(hwnd, msg, wparam, lparam) {
                return res;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
