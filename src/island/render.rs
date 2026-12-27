use super::*;
impl IslandWindow {
    pub(super) fn is_rect_hovered(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    pub(super) fn render_compact_idle(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        net: &SharedNetState,
        rect: D2D_RECT_F,
    ) {
        let lt = unsafe { GetLocalTime() };
        let time_str = format!("{:02}:{:02}", lt.wHour, lt.wMinute);
        let cy = (rect.top + rect.bottom) * 0.5;

        // Only show iOS privacy/status indicator dot when an active state warrants it
        // (Low Battery, Focus/DND, Keep-Awake, or active Microphone — no permanent fake-recording green dot!)
        let low_bat = live.telemetry.has_battery && !live.telemetry.is_charging && live.telemetry.battery_pct <= 15;
        let status_dot: Option<(u8, u8, u8)> = if low_bat {
            Some((255, 69, 58))
        } else if live.mic_active {
            Some((255, 159, 10))
        } else if cfg.dnd_enabled {
            Some((138, 92, 255))
        } else if self.keep_awake {
            Some((255, 184, 48))
        } else {
            None
        };

        let left_pad = if let Some((gr, gg, gb)) = status_dot {
            if let Some(glow) = solid_brush(d2d, rgba(gr, gg, gb, 0.28)) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 15.0, y: cy }, radiusX: 5.2, radiusY: 5.2 },
                        &glow,
                    );
                }
            }
            if let Some(dot) = solid_brush(d2d, rgba(gr, gg, gb, 0.98)) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 15.0, y: cy }, radiusX: 2.7, radiusY: 2.7 },
                        &dot,
                    );
                }
            }
            24.0
        } else {
            10.0
        };

        let right_pad = if live.telemetry.has_battery { 42.0 } else { 10.0 };
        let inner_l = rect.left + left_pad;
        let inner_r = (rect.right - right_pad).max(inner_l + 60.0);
        let mid_x = (inner_l + inner_r) * 0.5;

        // Perfectly centered `HH:MM · ☁ T°` layout inside compact Dynamic Island pill!
        let disp_t = cfg.display_temp(net.weather.temp_c);
        let temp_txt = if net.weather.city.is_empty() {
            "—".to_string()
        } else {
            format!("{:.0}°", disp_t)
        };
        let time_r = D2D_RECT_F {
            left: inner_l,
            top: rect.top,
            right: mid_x - 7.0,
            bottom: rect.bottom,
        };
        draw_text_right(
            gfx,
            d2d,
            &time_str,
            time_r,
            12.4,
            weight_semibold(),
            rgba(255, 255, 255, 0.96),
        );
        if let Some(sb) = solid_brush(d2d, rgba(255, 255, 255, 0.36)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: mid_x, y: cy }, radiusX: 1.4, radiusY: 1.4 },
                    &sb,
                );
            }
        }
        let wx_cx = mid_x + 13.5;
        if !net.weather.city.is_empty() {
            draw_island_weather_icon(gfx, d2d, wx_cx, cy, net.weather.wmo_code, net.weather.is_day, 12.0);
        }
        draw_text_left(
            gfx,
            d2d,
            &temp_txt,
            D2D_RECT_F {
                left: if net.weather.city.is_empty() { mid_x + 8.0 } else { wx_cx + 9.5 },
                top: rect.top,
                right: inner_r,
                bottom: rect.bottom,
            },
            12.4,
            weight_semibold(),
            rgba(255, 255, 255, 0.96),
        );

        if live.telemetry.has_battery {
            let col = if live.telemetry.is_charging {
                rgba(72, 226, 132, 0.96)
            } else {
                rgba(255, 255, 255, 0.68)
            };
            draw_text_right(
                gfx,
                d2d,
                &format!("{}%", live.telemetry.battery_pct),
                D2D_RECT_F { left: rect.right - 48.0, top: rect.top, right: rect.right - 12.0, bottom: rect.bottom },
                11.0,
                weight_medium(),
                col,
            );
        }
    }

    pub(super) fn render_compact_volume_hud(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let cy = (rect.top + rect.bottom) * 0.5;
        let vol = self
            .optimistic_vol
            .filter(|(k, _, t)| *k == 0 && t.elapsed() < Duration::from_secs(2))
            .map(|(_, v, _)| v)
            .unwrap_or(live.master_volume);

        draw_sf_speaker(
            gfx,
            d2d,
            rect.left + 18.0,
            cy,
            15.0,
            vol,
            live.master_muted || vol <= 0.005,
            if live.master_muted || vol <= 0.005 {
                rgba(255, 86, 86, 0.96)
            } else {
                rgba(255, 255, 255, 0.94)
            },
        );
        let bar = D2D_RECT_F {
            left: rect.left + 36.0,
            top: cy - 3.5,
            right: rect.right - 46.0,
            bottom: cy + 3.5,
        };
        draw_volume_bar(d2d, bar, vol, live.master_muted, rgba(255, 255, 255, 0.96), false);
        let pct_lbl = if live.master_muted {
            "MUTE".to_string()
        } else {
            format!("{}%", (vol * 100.0).round() as u32)
        };
        draw_text_right(
            gfx,
            d2d,
            &pct_lbl,
            D2D_RECT_F { left: rect.right - 48.0, top: rect.top, right: rect.right - 12.0, bottom: rect.bottom },
            11.2,
            weight_semibold(),
            if live.master_muted { rgba(255, 86, 86, 0.96) } else { rgba(255, 255, 255, 0.88) },
        );
    }

    /// iPhone 16 Pro Dual Live Activity: Album art + equalizer on left, glowing countdown ring + MM:SS on right!
    pub(super) fn render_compact_dual_activity(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        timer: &SharedTimer,
        rect: D2D_RECT_F,
    ) {
        let h = rect.bottom - rect.top;
        let cy = (rect.top + rect.bottom) * 0.5;
        let art_sz = (h - 10.0).max(20.0);
        let art_r = D2D_RECT_F {
            left: rect.left + 8.0,
            top: cy - art_sz * 0.5,
            right: rect.left + 8.0 + art_sz,
            bottom: cy + art_sz * 0.5,
        };
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_r, 6.0, 1.0);
        } else {
            draw_text_center(gfx, d2d, "♪", art_r, 13.0, weight_bold(), rgba(255, 162, 60, 0.96));
        }
        // Subtle 4-bar equalizer next to cover
        let [ar, ag, ab] = self.album_accent;
        let eq_c = rgba(
            ((ar as f32 * 0.55 + 255.0 * 0.45).min(255.0)) as u8,
            ((ag as f32 * 0.55 + 162.0 * 0.45).min(255.0)) as u8,
            ((ab as f32 * 0.55 + 60.0 * 0.45).min(255.0)) as u8,
            0.96,
        );
        if let Some(bb) = solid_brush(d2d, eq_c) {
            for (i, &f) in [1.0f32, 1.6, 1.25, 1.85].iter().enumerate() {
                let bx = art_r.right + 8.0 + i as f32 * 4.8;
                let bh = if live.media.is_playing {
                    (3.5 + ((self.eq_phase * f + i as f32).sin() * 0.5 + 0.5) * self.eq_smooth_peak * 12.0).clamp(3.5, 15.0)
                } else {
                    3.5
                };
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bx, top: cy - bh * 0.5, right: bx + 2.4, bottom: cy + bh * 0.5 }, radiusX: 1.2, radiusY: 1.2 },
                        &bb,
                    );
                }
            }
        }
        // Subtle vertical center divider
        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
            let mx = (rect.left + rect.right) * 0.5 - 6.0;
            unsafe { d2d.DrawLine(D2D_POINT_2F { x: mx, y: rect.top + 8.0 }, D2D_POINT_2F { x: mx, y: rect.bottom - 8.0 }, &dv, 0.9, None); }
        }
        let show_sw = timer.sw_is_active() && (!timer.is_active() || timer.stopwatch_mode);
        let (ring_col, track_col, prog, txt) = if show_sw {
            (
                rgba(56, 189, 248, 1.0),
                rgba(56, 189, 248, 0.24),
                ((timer.sw_elapsed_secs % 60.0) / 60.0) as f32,
                timer.formatted_stopwatch(),
            )
        } else {
            (
                rgba(255, 168, 52, 1.0),
                rgba(255, 168, 52, 0.24),
                timer.progress(),
                timer.formatted_mm_ss(),
            )
        };
        draw_progress_ring(gfx, d2d, rect.right - 80.0, cy, 7.5, 2.2, prog, track_col, ring_col);
        draw_text_right(gfx, d2d, &txt, D2D_RECT_F { left: rect.right - 70.0, top: rect.top, right: rect.right - 13.0, bottom: rect.bottom }, 12.6, weight_bold(), ring_col);
    }

    pub(super) fn render_compact_timer(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        timer: &SharedTimer,
        rect: D2D_RECT_F,
    ) {
        let cy = (rect.top + rect.bottom) * 0.5;
        let show_sw = timer.sw_is_active() && (!timer.is_active() || timer.stopwatch_mode);
        let (accent, track, prog, txt) = if show_sw {
            (
                rgba(56, 189, 248, 1.0),
                rgba(56, 189, 248, 0.24),
                ((timer.sw_elapsed_secs % 60.0) / 60.0) as f32,
                timer.formatted_stopwatch(),
            )
        } else {
            (
                rgba(255, 168, 52, 1.0),
                rgba(255, 168, 52, 0.24),
                timer.progress(),
                timer.formatted_mm_ss(),
            )
        };
        draw_progress_ring(
            gfx,
            d2d,
            rect.left + 20.0,
            cy,
            8.5,
            2.3,
            prog,
            track,
            accent,
        );
        draw_text_right(
            gfx,
            d2d,
            &txt,
            D2D_RECT_F { left: rect.left + 40.0, top: rect.top, right: rect.right - 16.0, bottom: rect.bottom },
            14.2,
            weight_semibold(),
            accent,
        );
    }

    pub(super) fn render_compact_media(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let h = rect.bottom - rect.top;
        let art_sz = (h - 10.0).max(20.0);
        let art_rect = D2D_RECT_F {
            left: rect.left + 8.0,
            top: rect.top + (h - art_sz) * 0.5,
            right: rect.left + 8.0 + art_sz,
            bottom: rect.top + (h + art_sz) * 0.5,
        };
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_rect, 6.0, 1.0);
        } else {
            let rr = D2D1_ROUNDED_RECT { rect: art_rect, radiusX: 6.0, radiusY: 6.0 };
            if let Some(bg) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: art_rect.left, y: art_rect.top },
                D2D_POINT_2F { x: art_rect.right, y: art_rect.bottom },
                rgba(255, 118, 72, 1.0),
                rgba(164, 52, 220, 1.0),
            ) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            draw_text_center(gfx, d2d, "♪", art_rect, 13.0, weight_bold(), rgba(255, 255, 255, 0.96));
        }

        let label = if !live.media.title.is_empty() {
            live.media.title.as_str()
        } else {
            "Audio"
        };
        let cy = (rect.top + rect.bottom) * 0.5;
        let show_hover_ctrls = self.hovered && !self.expanded && (rect.right - rect.left) >= 180.0;
        let text_right = if show_hover_ctrls { rect.right - 78.0 } else { rect.right - 44.0 };
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: art_rect.right + 8.0, top: rect.top, right: text_right, bottom: rect.bottom },
            11.5,
            weight_medium(),
            rgba(255, 255, 255, 0.88),
        );

        let [ar, ag, ab] = self.album_accent;
        let col = if live.media.is_playing {
            // Blend 55% album accent + 45% warm orange so bars always glow vividly on OLED black
            rgba(
                ((ar as f32 * 0.55 + 255.0 * 0.45).min(255.0)) as u8,
                ((ag as f32 * 0.55 + 162.0 * 0.45).min(255.0)) as u8,
                ((ab as f32 * 0.55 + 60.0 * 0.45).min(255.0)) as u8,
                0.98,
            )
        } else {
            rgba(165, 170, 184, 0.55)
        };
        if show_hover_ctrls {
            let prev_r = D2D_RECT_F { left: rect.right - 74.0, top: cy - 11.0, right: rect.right - 54.0, bottom: cy + 11.0 };
            let play_r = D2D_RECT_F { left: rect.right - 52.0, top: cy - 12.0, right: rect.right - 30.0, bottom: cy + 12.0 };
            let next_r = D2D_RECT_F { left: rect.right - 28.0, top: cy - 11.0, right: rect.right - 8.0, bottom: cy + 11.0 };
            if self.is_rect_hovered(prev_r) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_r, radiusX: 7.0, radiusY: 7.0 }, &hb); }
                }
            }
            if let Some(pb) = solid_brush(d2d, rgba(255, 255, 255, if self.is_rect_hovered(play_r) { 0.96 } else { 0.84 })) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: (play_r.left + play_r.right) * 0.5, y: cy }, radiusX: 10.5, radiusY: 10.5 },
                        &pb,
                    );
                }
            }
            if self.is_rect_hovered(next_r) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: next_r, radiusX: 7.0, radiusY: 7.0 }, &hb); }
                }
            }
            draw_sf_media_skip(gfx, d2d, (prev_r.left + prev_r.right) * 0.5, cy, 10.5, false, rgba(255, 255, 255, 0.92));
            draw_sf_play_pause(gfx, d2d, (play_r.left + play_r.right) * 0.5, cy, 11.0, live.media.is_playing, rgba(10, 12, 18, 0.98));
            draw_sf_media_skip(gfx, d2d, (next_r.left + next_r.right) * 0.5, cy, 10.5, true, rgba(255, 255, 255, 0.92));
            self.hit_regions.push(HitRegion { rect: prev_r, action: HitAction::MediaPrev });
            self.hit_regions.push(HitRegion { rect: play_r, action: HitAction::MediaPlayPause });
            self.hit_regions.push(HitRegion { rect: next_r, action: HitAction::MediaNext });
        } else {
            // 5-bar album-accented warm audio equalizer
            let eq_right = rect.right - 13.0;
            let bar_w = 2.6;
            let bar_gap = 2.4;
            let freqs = [1.0f32, 1.60, 1.25, 1.90, 1.15];
            if let Some(bar_brush) = solid_brush(d2d, col) {
                for (i, &f) in freqs.iter().enumerate() {
                    let bx = eq_right - (4 - i) as f32 * (bar_w + bar_gap) - bar_w;
                    let wave = if live.media.is_playing {
                        let s = ((self.eq_phase * f + i as f32 * 1.15).sin() * 0.5 + 0.5)
                            * self.eq_smooth_peak;
                        (3.5 + s * 14.0).clamp(3.5, 17.5)
                    } else {
                        4.0
                    };
                    let brr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bx,
                            top: cy - wave * 0.5,
                            right: bx + bar_w,
                            bottom: cy + wave * 0.5,
                        },
                        radiusX: 1.3,
                        radiusY: 1.3,
                    };
                    unsafe { d2d.FillRoundedRectangle(&brr, &bar_brush); }
                }
            }
        }

        // Ultra-sleek album-accented micro-progress hairline along the bottom rim of the compact pill!
        if live.media.duration_secs > 1.0 {
            let eff_pos = self.effective_media_position(live);
            let frac = (eff_pos / live.media.duration_secs).clamp(0.0, 1.0) as f32;
            let bar_l = rect.left + 20.0;
            let bar_r = rect.right - 20.0;
            let bar_w = (bar_r - bar_l).max(1.0);
            if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                let tr_r = D2D_RECT_F { left: bar_l, top: rect.bottom - 3.2, right: bar_r, bottom: rect.bottom - 1.4 };
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tr_r, radiusX: 0.9, radiusY: 0.9 }, &tb); }
            }
            if frac > 0.01 {
                if let Some(fb) = solid_brush(d2d, col) {
                    let fl_r = D2D_RECT_F {
                        left: bar_l,
                        top: rect.bottom - 3.2,
                        right: bar_l + (bar_w * frac).max(3.0),
                        bottom: rect.bottom - 1.4,
                    };
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fl_r, radiusX: 0.9, radiusY: 0.9 }, &fb); }
                }
            }
        }
    }

    pub(super) fn effective_media_position(&self, live: &LiveSystemState) -> f64 {
        if let Some((pos, at)) = self.optimistic_seek {
            if at.elapsed() < Duration::from_millis(1200) {
                return pos.clamp(0.0, live.media.duration_secs.max(1.0));
            }
        }
        let mut pos = live.media.position_secs;
        if live.media.is_playing {
            if let Some(at) = live.media.position_updated_at {
                pos += at.elapsed().as_secs_f64();
            }
        }
        if live.media.duration_secs > 0.5 {
            pos.clamp(0.0, live.media.duration_secs)
        } else {
            pos.max(0.0)
        }
    }

    pub(super) fn render_compact_track_pop(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let h = rect.bottom - rect.top;
        let cy = (rect.top + rect.bottom) * 0.5;
        let art_sz = (h - 10.0).max(26.0);
        let art_r = D2D_RECT_F {
            left: rect.left + 9.0,
            top: cy - art_sz * 0.5,
            right: rect.left + 9.0 + art_sz,
            bottom: cy + art_sz * 0.5,
        };
        let [ar, ag, ab] = self.album_accent;
        draw_soft_glow_ellipse(d2d, art_r.left + art_sz * 0.5, cy, 24.0, 18.0, ar, ag, ab, 0.28);
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_r, 8.0, 1.0);
        } else {
            draw_text_center(gfx, d2d, "♪", art_r, 15.0, weight_bold(), rgba(255, 162, 60, 0.96));
        }
        draw_text_left(
            gfx,
            d2d,
            &live.media.title,
            D2D_RECT_F { left: art_r.right + 9.0, top: rect.top + 4.0, right: rect.right - 46.0, bottom: cy + 2.0 },
            11.8,
            weight_semibold(),
            rgba(255, 255, 255, 0.98),
        );
        if !live.media.artist.is_empty() {
            draw_text_left(
                gfx,
                d2d,
                &live.media.artist,
                D2D_RECT_F { left: art_r.right + 9.0, top: cy + 1.0, right: rect.right - 46.0, bottom: rect.bottom - 4.0 },
                9.8,
                weight_normal(),
                rgba(255, 255, 255, 0.56),
            );
        }
        let eq_c = rgba(
            ((ar as f32 * 0.55 + 255.0 * 0.45).min(255.0)) as u8,
            ((ag as f32 * 0.55 + 162.0 * 0.45).min(255.0)) as u8,
            ((ab as f32 * 0.55 + 60.0 * 0.45).min(255.0)) as u8,
            0.98,
        );
        if let Some(bb) = solid_brush(d2d, eq_c) {
            for (i, &f) in [1.0f32, 1.55, 1.2, 1.85].iter().enumerate() {
                let bx = rect.right - 34.0 + i as f32 * 5.2;
                let bh = (4.0 + ((self.eq_phase * f + i as f32).sin() * 0.5 + 0.5) * self.eq_smooth_peak * 14.0).clamp(4.0, 18.0);
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: bx, top: cy - bh * 0.5, right: bx + 2.6, bottom: cy + bh * 0.5 }, radiusX: 1.3, radiusY: 1.3 },
                        &bb,
                    );
                }
            }
        }
    }

    pub(super) fn render_compact_toast(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        msg: &str,
        rgb: [u8; 3],
        rect: D2D_RECT_F,
    ) {
        let cy = (rect.top + rect.bottom) * 0.5;
        let [r, g, b] = rgb;
        draw_soft_glow_ellipse(d2d, rect.left + 18.0, cy, 10.0, 10.0, r, g, b, 0.45);
        if let Some(dot) = solid_brush(d2d, rgba(r, g, b, 1.0)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 18.0, y: cy }, radiusX: 4.0, radiusY: 4.0 },
                    &dot,
                );
            }
        }
        draw_text_left(
            gfx,
            d2d,
            msg,
            D2D_RECT_F { left: rect.left + 32.0, top: rect.top, right: rect.right - 14.0, bottom: rect.bottom },
            12.2,
            weight_semibold(),
            rgba(255, 255, 255, 0.96),
        );
    }

    pub(super) fn render_compact_charging(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        rect: D2D_RECT_F,
    ) {
        let charging = live.telemetry.is_charging;
        let accent = if charging { rgba(48, 209, 88, 1.0) } else { rgba(255, 184, 68, 1.0) };
        let label = if charging {
            tr(cfg.language, "Cargando", "Charging")
        } else {
            tr(cfg.language, "Con batería", "On Battery")
        };
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: rect.left + 16.0, top: rect.top, right: rect.right - 72.0, bottom: rect.bottom },
            12.5,
            weight_semibold(),
            rgba(255, 255, 255, 0.94),
        );
        draw_text_right(
            gfx,
            d2d,
            &format!("{}%", live.telemetry.battery_pct),
            D2D_RECT_F { left: rect.right - 74.0, top: rect.top, right: rect.right - 16.0, bottom: rect.bottom },
            13.0,
            weight_bold(),
            accent,
        );
    }

    pub(super) fn render_expanded(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        net: &SharedNetState,
        timer: &SharedTimer,
        rect: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let pad = 16.0;

        let tabs = [
            (IslandTab::Media, tr(lang, "Música", "Media")),
            (IslandTab::Mixer, tr(lang, "Mixer", "Mixer")),
            (IslandTab::Timer, tr(lang, "Timer", "Timer")),
            (IslandTab::Weather, tr(lang, "Clima", "Weather")),
            (IslandTab::Shelf, tr(lang, "Estante", "Shelf")),
            (IslandTab::System, tr(lang, "Control", "Control")),
        ];
        let bar_rect = D2D_RECT_F {
            left: rect.left + pad,
            top: rect.top + 13.0,
            right: rect.right - pad,
            bottom: rect.top + 41.0,
        };
        if let Some(tbg) = solid_brush(d2d, rgba(255, 255, 255, 0.07)) {
            let rr = D2D1_ROUNDED_RECT { rect: bar_rect, radiusX: 12.0, radiusY: 12.0 };
            unsafe { d2d.FillRoundedRectangle(&rr, &tbg); }
        }
        let tab_w = (bar_rect.right - bar_rect.left) / (tabs.len() as f32);
        // 240 FPS Gliding Liquid-Glass Active Tab Capsule!
        let pill_l = bar_rect.left + self.tab_pill_idx * tab_w + 2.5;
        let active_pill = D2D_RECT_F {
            left: pill_l,
            top: bar_rect.top + 2.5,
            right: pill_l + tab_w - 5.0,
            bottom: bar_rect.bottom - 2.5,
        };
        if let Some(ab) = solid_brush(d2d, rgba(255, 255, 255, 0.18)) {
            let rr = D2D1_ROUNDED_RECT { rect: active_pill, radiusX: 9.5, radiusY: 9.5 };
            unsafe { d2d.FillRoundedRectangle(&rr, &ab); }
        }
        if let Some(abd) = solid_brush(d2d, rgba(255, 255, 255, 0.22)) {
            let rr = D2D1_ROUNDED_RECT { rect: active_pill, radiusX: 9.5, radiusY: 9.5 };
            unsafe { d2d.DrawRoundedRectangle(&rr, &abd, 0.75, None); }
        }
        for (i, &(tab, label)) in tabs.iter().enumerate() {
            let tr_rect = D2D_RECT_F {
                left: bar_rect.left + i as f32 * tab_w + 2.5,
                top: bar_rect.top + 2.5,
                right: bar_rect.left + (i + 1) as f32 * tab_w - 2.5,
                bottom: bar_rect.bottom - 2.5,
            };
            let active = self.active_tab == tab;
            let hov = self.is_rect_hovered(tr_rect);
            if !active && hov {
                if let Some(ab) = solid_brush(d2d, rgba(255, 255, 255, 0.08)) {
                    let rr = D2D1_ROUNDED_RECT { rect: tr_rect, radiusX: 9.5, radiusY: 9.5 };
                    unsafe { d2d.FillRoundedRectangle(&rr, &ab); }
                }
            }
            draw_text_center(
                gfx,
                d2d,
                label,
                tr_rect,
                10.4,
                if active { weight_semibold() } else { weight_medium() },
                if active { rgba(255, 255, 255, 0.99) } else { rgba(255, 255, 255, 0.58) },
            );
            if tab == IslandTab::Shelf && !self.shelf_files.is_empty() {
                if let Some(dot) = solid_brush(d2d, rgba(48, 209, 88, 0.96)) {
                    unsafe {
                        d2d.FillEllipse(
                            &D2D1_ELLIPSE { point: D2D_POINT_2F { x: tr_rect.right - 5.5, y: tr_rect.top + 5.5 }, radiusX: 2.3, radiusY: 2.3 },
                            &dot,
                        );
                    }
                }
            }
            self.hit_regions.push(HitRegion { rect: tr_rect, action: HitAction::Tab(tab) });
        }

        let slide_y = (1.0 - self.tab_fade).clamp(0.0, 1.0) * 6.5;
        let body = D2D_RECT_F {
            left: rect.left + pad,
            top: bar_rect.bottom + 14.0 + slide_y,
            right: rect.right - pad,
            bottom: rect.bottom - 14.0 + slide_y * 0.35,
        };

        match self.active_tab {
            IslandTab::Media => self.render_tab_media(gfx, d2d, cfg, live, body),
            IslandTab::Mixer => self.render_tab_mixer(gfx, d2d, cfg, live, body),
            IslandTab::Timer => self.render_tab_timer(gfx, d2d, cfg, timer, body),
            IslandTab::Weather => self.render_tab_weather(gfx, d2d, cfg, net, body),
            IslandTab::Shelf => self.render_tab_shelf(gfx, d2d, cfg, body),
            IslandTab::System => self.render_tab_system(gfx, d2d, cfg, live, body),
        }
    }

    pub(super) fn render_tab_shelf(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        body: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();
        let hdr_r = D2D_RECT_F { left: body.left, top: body.top, right: body.right - 134.0, bottom: body.top + 22.0 };
        let hdr_lbl = if self.shelf_files.is_empty() {
            tr(lang, "Estante rápido (Drop Zone)", "Quick File Shelf (Drop Zone)").to_string()
        } else {
            format!("{} ({})", tr(lang, "Estante de archivos", "File Shelf"), self.shelf_files.len())
        };
        draw_text_left(gfx, d2d, &hdr_lbl, hdr_r, 11.4, weight_bold(), rgba(255, 255, 255, 0.90));

        let dl_r = D2D_RECT_F { left: body.right - 128.0, top: body.top, right: body.right - 56.0, bottom: body.top + 22.0 };
        draw_pill_btn(
            gfx, d2d, dl_r,
            tr(lang, "Descargas", "Downloads"),
            rgba(255, 255, 255, if self.is_rect_hovered(dl_r) { 0.18 } else { 0.09 }),
            rgba(255, 255, 255, 0.88), 9.4,
        );
        self.hit_regions.push(HitRegion { rect: dl_r, action: HitAction::ShelfOpenDownloads });

        let clr_r = D2D_RECT_F { left: body.right - 52.0, top: body.top, right: body.right, bottom: body.top + 22.0 };
        let has_files = !self.shelf_files.is_empty();
        draw_pill_btn(
            gfx, d2d, clr_r,
            tr(lang, "Vaciar", "Clear"),
            if has_files {
                rgba(255, 69, 58, if self.is_rect_hovered(clr_r) { 0.36 } else { 0.22 })
            } else {
                rgba(255, 255, 255, 0.05)
            },
            if has_files { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.28) },
            9.4,
        );
        if has_files {
            self.hit_regions.push(HitRegion { rect: clr_r, action: HitAction::ShelfClear });
        }

        if self.shelf_files.is_empty() {
            let dz = D2D_RECT_F {
                left: body.left,
                top: body.top + 30.0,
                right: body.right,
                bottom: body.bottom - 2.0,
            };
            if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, 0.045)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dz, radiusX: 14.0, radiusY: 14.0 }, &bg); }
            }
            draw_liquid_glass_rim(d2d, dz, 14.0, 0.24, 0.08, 0.14, 0.9);
            draw_text_center(
                gfx,
                d2d,
                tr(lang, "Arrastra aquí archivos, carpetas o capturas", "Drop files, folders or screenshots here"),
                D2D_RECT_F { left: dz.left + 12.0, top: dz.top + 18.0, right: dz.right - 12.0, bottom: dz.top + 46.0 },
                12.2,
                weight_semibold(),
                rgba(255, 255, 255, 0.88),
            );
            draw_text_center(
                gfx,
                d2d,
                tr(lang, "Guárdalos temporalmente con acceso en 1 clic desde cualquier app", "Stage items for 1-click open, reveal or copy path from any app"),
                D2D_RECT_F { left: dz.left + 16.0, top: dz.top + 46.0, right: dz.right - 16.0, bottom: dz.bottom - 12.0 },
                10.2,
                weight_normal(),
                rgba(255, 255, 255, 0.48),
            );
            return;
        }

        let mut y = body.top + 28.0;
        let row_h = 31.0;
        for i in 0..self.shelf_files.len().min(5) {
            let sf = self.shelf_files[i].clone();
            let row_r = D2D_RECT_F { left: body.left, top: y, right: body.right, bottom: y + row_h };
            let hov = self.is_rect_hovered(row_r);
            if let Some(rb) = solid_brush(d2d, rgba(255, 255, 255, if hov { 0.11 } else { 0.05 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row_r, radiusX: 9.0, radiusY: 9.0 }, &rb); }
            }
            let ir = D2D_RECT_F { left: row_r.left + 6.0, top: y + 4.5, right: row_r.left + 28.0, bottom: y + 26.5 };
            if let Some(bmp) = self.app_icon_cache.get(&sf.path) {
                draw_fast_bitmap(d2d, bmp, ir, 1.0);
            } else {
                draw_fallback_app_icon(gfx, d2d, ir, 6.0, &sf.name, rgba(ar, ag, ab, 0.92));
            }
            let ql_r = D2D_RECT_F { left: row_r.right - 140.0, top: y + 5.0, right: row_r.right - 104.0, bottom: y + row_h - 5.0 };
            let copy_r = D2D_RECT_F { left: row_r.right - 100.0, top: y + 5.0, right: row_r.right - 64.0, bottom: y + row_h - 5.0 };
            let rev_r = D2D_RECT_F { left: row_r.right - 60.0, top: y + 5.0, right: row_r.right - 28.0, bottom: y + row_h - 5.0 };
            let rm_r = D2D_RECT_F { left: row_r.right - 24.0, top: y + 5.0, right: row_r.right - 4.0, bottom: y + row_h - 5.0 };

            draw_text_left(
                gfx,
                d2d,
                &sf.name,
                D2D_RECT_F { left: ir.right + 8.0, top: y + 2.0, right: ql_r.left - 6.0, bottom: y + 18.0 },
                11.4,
                weight_semibold(),
                rgba(255, 255, 255, 0.95),
            );
            let meta = if sf.is_dir {
                tr(lang, "Carpeta", "Folder").to_string()
            } else if sf.ext.is_empty() {
                tr(lang, "Archivo", "File").to_string()
            } else {
                sf.ext.to_uppercase()
            };
            draw_text_left(
                gfx,
                d2d,
                &meta,
                D2D_RECT_F { left: ir.right + 8.0, top: y + 16.0, right: ql_r.left - 6.0, bottom: y + 30.0 },
                9.2,
                weight_medium(),
                rgba(255, 255, 255, 0.44),
            );

            draw_pill_btn(
                gfx, d2d, ql_r,
                tr(lang, "Vista", "Look"),
                rgba(191, 90, 242, if self.is_rect_hovered(ql_r) { 0.42 } else { 0.22 }),
                rgba(236, 212, 255, 0.98), 8.8,
            );
            draw_pill_btn(
                gfx, d2d, copy_r,
                tr(lang, "Ruta", "Copy"),
                rgba(ar, ag, ab, if self.is_rect_hovered(copy_r) { 0.36 } else { 0.18 }),
                rgba(220, 238, 255, 0.96), 8.8,
            );
            draw_pill_btn(
                gfx, d2d, rev_r,
                tr(lang, "Ver", "Dir"),
                rgba(255, 255, 255, if self.is_rect_hovered(rev_r) { 0.20 } else { 0.09 }),
                rgba(255, 255, 255, 0.88), 8.8,
            );
            draw_pill_btn(
                gfx, d2d, rm_r,
                "×",
                rgba(255, 69, 58, if self.is_rect_hovered(rm_r) { 0.42 } else { 0.16 }),
                rgba(255, 196, 192, 0.98), 10.5,
            );

            self.hit_regions.push(HitRegion { rect: ql_r, action: HitAction::ShelfQuickLook(i) });
            self.hit_regions.push(HitRegion { rect: copy_r, action: HitAction::ShelfCopyPath(i) });
            self.hit_regions.push(HitRegion { rect: rev_r, action: HitAction::ShelfReveal(i) });
            self.hit_regions.push(HitRegion { rect: rm_r, action: HitAction::ShelfRemove(i) });
            self.hit_regions.push(HitRegion {
                rect: D2D_RECT_F { right: ql_r.left - 2.0, ..row_r },
                action: HitAction::ShelfOpen(i),
            });
            y += row_h + 3.0;
        }
    }

    pub(super) fn render_tab_weather(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        net: &SharedNetState,
        body: D2D_RECT_F,
    ) {
        let w = &net.weather;
        if w.city.is_empty() {
            draw_text_center(gfx, d2d, tr(cfg.language, "Clima no disponible", "Weather unavailable"),
                body, 14.0, weight_medium(), rgba(255, 255, 255, 0.85));
            return;
        }
        let sky_top = if !w.is_day {
            rgba(22, 36, 78, 0.85)
        } else if w.wmo_code >= 51 {
            rgba(48, 72, 108, 0.85)
        } else {
            rgba(36, 118, 224, 0.82)
        };
        let sky_bot = rgba(18, 24, 42, 0.92);
        let sky_r = D2D_RECT_F { left: body.left, top: body.top, right: body.right, bottom: body.bottom };
        let srr = D2D1_ROUNDED_RECT { rect: sky_r, radiusX: 16.0, radiusY: 16.0 };
        if let Some(bg) = linear_gradient_brush(d2d, D2D_POINT_2F { x: sky_r.left, y: sky_r.top }, D2D_POINT_2F { x: sky_r.left, y: sky_r.bottom }, sky_top, sky_bot) {
            unsafe { d2d.FillRoundedRectangle(&srr, &bg); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
            unsafe { d2d.DrawRoundedRectangle(&srr, &bd, 0.9, None); }
        }

        draw_text_left(gfx, d2d, &w.city, D2D_RECT_F { left: sky_r.left + 14.0, top: sky_r.top + 8.0, right: sky_r.left + 185.0, bottom: sky_r.top + 26.0 }, 13.8, weight_bold(), rgba(255, 255, 255, 0.96));
        let unit_r = D2D_RECT_F { left: sky_r.left + 14.0 + 78.0, top: sky_r.top + 38.0, right: sky_r.left + 14.0 + 106.0, bottom: sky_r.top + 56.0 };
        draw_pill_btn(
            gfx, d2d, unit_r,
            if cfg.use_fahrenheit { "°F" } else { "°C" },
            rgba(255, 255, 255, if self.is_rect_hovered(unit_r) { 0.28 } else { 0.14 }),
            rgba(255, 255, 255, 0.96), 9.4,
        );
        self.hit_regions.push(HitRegion { rect: unit_r, action: HitAction::ToggleTempUnit });
        draw_text_left(gfx, d2d, &format!("{:.0}°", cfg.display_temp(w.temp_c)), D2D_RECT_F { left: sky_r.left + 14.0, top: sky_r.top + 24.0, right: sky_r.left + 92.0, bottom: sky_r.top + 66.0 }, 34.0, weight_bold(), rgba(255, 255, 255, 0.99));
        draw_text_right(gfx, d2d, &w.condition, D2D_RECT_F { left: sky_r.left + 120.0, top: sky_r.top + 10.0, right: sky_r.right - 14.0, bottom: sky_r.top + 28.0 }, 12.2, weight_semibold(), rgba(255, 255, 255, 0.94));
        let sub = match cfg.language {
            crate::config::Language::Es => format!("Máx {:.0}° · Mín {:.0}° · Hum {}%", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c), w.humidity_pct),
            crate::config::Language::En => format!("H:{:.0}° · L:{:.0}° · Hum {}%", cfg.display_temp(w.high_c), cfg.display_temp(w.low_c), w.humidity_pct),
        };
        draw_text_right(gfx, d2d, &sub, D2D_RECT_F { left: sky_r.left + 110.0, top: sky_r.top + 30.0, right: sky_r.right - 14.0, bottom: sky_r.top + 48.0 }, 10.8, weight_medium(), rgba(255, 255, 255, 0.72));
        let wind = match cfg.language {
            crate::config::Language::Es => format!("↑{} · ↓{} · Viento {:.0} km/h", w.sunrise, w.sunset, w.wind_kmh),
            crate::config::Language::En => format!("↑{} · ↓{} · Wind {:.0} km/h", w.sunrise, w.sunset, w.wind_kmh),
        };
        draw_text_right(gfx, d2d, &wind, D2D_RECT_F { left: sky_r.left + 110.0, top: sky_r.top + 46.0, right: sky_r.right - 14.0, bottom: sky_r.top + 64.0 }, 10.4, weight_normal(), rgba(255, 255, 255, 0.58));

        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.14)) {
            unsafe { d2d.DrawLine(D2D_POINT_2F { x: sky_r.left + 14.0, y: sky_r.top + 71.0 }, D2D_POINT_2F { x: sky_r.right - 14.0, y: sky_r.top + 71.0 }, &dv, 0.8, None); }
        }

        if sky_r.bottom - sky_r.top >= 128.0 {
            let cnt = w.hourly.len().clamp(1, 6);
            let col_w = (sky_r.right - sky_r.left - 24.0) / (cnt as f32);

            // Live 6-Hour Temperature Curve Sparkline behind hourly icons!
            if w.hourly.len() >= 2 {
                let temps: Vec<f32> = w.hourly.iter().take(6).map(|h| cfg.display_temp(h.temp_c)).collect();
                let mut tmin = f32::MAX;
                let mut tmax = f32::MIN;
                for &v in &temps {
                    if v < tmin { tmin = v; }
                    if v > tmax { tmax = v; }
                }
                let span = (tmax - tmin).max(1.0);
                let curve_top = sky_r.top + 96.0;
                let curve_bot = sky_r.top + 114.0;
                let pts: Vec<D2D_POINT_2F> = temps
                    .iter()
                    .enumerate()
                    .map(|(i, &t)| {
                        let cx = sky_r.left + 12.0 + (i as f32 + 0.5) * col_w;
                        let frac = ((t - tmin) / span).clamp(0.0, 1.0);
                        D2D_POINT_2F { x: cx, y: curve_bot - frac * (curve_bot - curve_top) }
                    })
                    .collect();
                if let Some(cb) = solid_brush(d2d, rgba(255, 214, 92, 0.34)) {
                    for seg in pts.windows(2) {
                        unsafe {
                            d2d.DrawLine(seg[0], seg[1], &cb, 1.6, &gfx.round_stroke);
                        }
                    }
                }
                if let Some(db) = solid_brush(d2d, rgba(255, 224, 124, 0.72)) {
                    for p in &pts {
                        unsafe {
                            d2d.FillEllipse(&D2D1_ELLIPSE { point: *p, radiusX: 2.0, radiusY: 2.0 }, &db);
                        }
                    }
                }
            }

            for (i, hr) in w.hourly.iter().take(6).enumerate() {
                let lx = sky_r.left + 12.0 + i as f32 * col_w;
                let rx = lx + col_w;
                let cx = (lx + rx) * 0.5;
                draw_text_center(gfx, d2d, &hr.hour_label, D2D_RECT_F { left: lx, top: sky_r.top + 74.0, right: rx, bottom: sky_r.top + 90.0 }, 10.2, weight_semibold(), rgba(255, 255, 255, 0.74));
                draw_island_weather_icon(gfx, d2d, cx, sky_r.top + 104.0, hr.wmo_code, hr.is_day, 14.0);
                draw_text_center(gfx, d2d, &format!("{:.0}°", cfg.display_temp(hr.temp_c)), D2D_RECT_F { left: lx, top: sky_r.top + 116.0, right: rx, bottom: (sky_r.top + 138.0).min(sky_r.bottom - 4.0) }, 12.4, weight_bold(), rgba(255, 255, 255, 0.98));
            }
        }
        self.hit_regions.push(HitRegion { rect: sky_r, action: HitAction::RefreshWeather });
    }

    pub(super) fn render_tab_media(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        body: D2D_RECT_F,
    ) {
        let art_sz = 68.0;
        let art_rect = D2D_RECT_F {
            left: body.left,
            top: body.top,
            right: body.left + art_sz,
            bottom: body.top + art_sz,
        };
        // Ambient Apple Music album glow behind cover art
        if live.media.has_session {
            let [ar, ag, ab] = self.album_accent;
            draw_soft_glow_ellipse(
                d2d,
                (art_rect.left + art_rect.right) * 0.5,
                (art_rect.top + art_rect.bottom) * 0.5,
                46.0,
                42.0,
                ar,
                ag,
                ab,
                0.28,
            );
        }
        if let Some(bmp) = &self.album_art_bmp {
            draw_squircle_bitmap(gfx, d2d, bmp, art_rect, 14.0, 1.0);
        } else {
            let rr = D2D1_ROUNDED_RECT { rect: art_rect, radiusX: 14.0, radiusY: 14.0 };
            if let Some(bg) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: art_rect.left, y: art_rect.top },
                D2D_POINT_2F { x: art_rect.right, y: art_rect.bottom },
                rgba(255, 114, 78, 0.96),
                rgba(132, 62, 224, 0.96),
            ) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            draw_text_center(gfx, d2d, "♪", art_rect, 28.0, weight_bold(), rgba(255, 255, 255, 0.95));
        }
        self.hit_regions.push(HitRegion { rect: art_rect, action: HitAction::MediaPlayPause });

        let title = if live.media.title.is_empty() {
            tr(cfg.language, "Sin reproducción activa", "Nothing Playing")
        } else {
            &live.media.title
        };
        let artist = if live.media.artist.is_empty() {
            tr(cfg.language, "Abre Spotify, YouTube o cualquier reproductor", "Play Spotify, YouTube or any media")
        } else {
            &live.media.artist
        };

        draw_text_left(
            gfx,
            d2d,
            title,
            D2D_RECT_F { left: art_rect.right + 14.0, top: art_rect.top + 2.0, right: body.right - 6.0, bottom: art_rect.top + 26.0 },
            15.5,
            weight_semibold(),
            rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx,
            d2d,
            artist,
            D2D_RECT_F { left: art_rect.right + 14.0, top: art_rect.top + 26.0, right: body.right - 6.0, bottom: art_rect.top + 44.0 },
            12.2,
            weight_normal(),
            rgba(255, 255, 255, 0.56),
        );

        // 22-Bar Live 240 Hz Album-Accented Frequency Spectrum Visualizer beneath artist!
        {
            let spec_l = art_rect.right + 14.0;
            let spec_r = body.right - 4.0;
            let spec_cy = art_rect.bottom - 9.0;
            let bars = 22usize;
            let span = (spec_r - spec_l).max(40.0);
            let step = span / bars as f32;
            let bar_w = (step * 0.54).clamp(2.2, 4.2);
            let [ar, ag, ab] = self.album_accent;
            let c_lo = rgba(
                ((ar as f32 * 0.65 + 255.0 * 0.35).min(255.0)) as u8,
                ((ag as f32 * 0.65 + 172.0 * 0.35).min(255.0)) as u8,
                ((ab as f32 * 0.65 + 90.0 * 0.35).min(255.0)) as u8,
                if live.media.is_playing { 0.94 } else { 0.30 },
            );
            let c_hi = rgba(255, 255, 255, if live.media.is_playing { 0.96 } else { 0.28 });
            if let Some(sb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: spec_l, y: spec_cy },
                D2D_POINT_2F { x: spec_r, y: spec_cy },
                c_lo,
                c_hi,
            ) {
                for i in 0..bars {
                    let t = i as f32 / (bars - 1) as f32;
                    // Bell-shaped spectral envelope (stronger mids, delicate highs/lows)
                    let env = 0.42 + 0.58 * (t * std::f32::consts::PI).sin();
                    let h = if live.media.is_playing {
                        let w1 = (self.eq_phase * (0.95 + (i % 5) as f32 * 0.28) + i as f32 * 0.72).sin() * 0.5 + 0.5;
                        let w2 = (self.eq_phase * (1.45 + (i % 3) as f32 * 0.35) - i as f32 * 0.48).cos() * 0.5 + 0.5;
                        let energy = (w1 * 0.62 + w2 * 0.38) * env * self.eq_smooth_peak;
                        (3.0 + energy * 14.5).clamp(3.0, 16.5)
                    } else {
                        2.6
                    };
                    let bx = spec_l + i as f32 * step;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bx,
                            top: spec_cy - h * 0.5,
                            right: bx + bar_w,
                            bottom: spec_cy + h * 0.5,
                        },
                        radiusX: bar_w * 0.5,
                        radiusY: bar_w * 0.5,
                    };
                    unsafe { d2d.FillRoundedRectangle(&rr, &sb); }
                }
            }
        }

        // Real Interactive Seekable SMTC Track Progress Bar (click or drag anywhere to seek!)
        let tl_y = art_rect.bottom + 14.0;
        let has_tl = live.media.duration_secs > 1.0;
        let eff_pos = self.effective_media_position(live);
        let frac = if has_tl {
            (eff_pos / live.media.duration_secs).clamp(0.0, 1.0) as f32
        } else if live.media.is_playing {
            0.35
        } else {
            0.0
        };
        let pos_lbl = if has_tl {
            let p = eff_pos as u64;
            format!("{}:{:02}", p / 60, p % 60)
        } else {
            "0:00".to_string()
        };
        let dur_lbl = if has_tl {
            let d = live.media.duration_secs as u64;
            format!("{}:{:02}", d / 60, d % 60)
        } else {
            "LIVE".to_string()
        };
        draw_text_left(
            gfx, d2d, &pos_lbl,
            D2D_RECT_F { left: body.left, top: tl_y - 6.0, right: body.left + 38.0, bottom: tl_y + 10.0 },
            10.2, weight_medium(), rgba(255, 255, 255, 0.58),
        );
        draw_text_right(
            gfx, d2d, &dur_lbl,
            D2D_RECT_F { left: body.right - 40.0, top: tl_y - 6.0, right: body.right, bottom: tl_y + 10.0 },
            10.2, weight_medium(), rgba(255, 255, 255, 0.58),
        );
        let tl_hit = D2D_RECT_F {
            left: body.left + 40.0,
            top: tl_y - 8.0,
            right: body.right - 42.0,
            bottom: tl_y + 12.0,
        };
        let tl_hov = has_tl && (self.is_rect_hovered(tl_hit) || self.dragging_seek.is_some());
        let bar_h = if tl_hov { 6.0 } else { 4.2 };
        let tl_rect = D2D_RECT_F {
            left: tl_hit.left,
            top: tl_y + 2.0 - bar_h * 0.5,
            right: tl_hit.right,
            bottom: tl_y + 2.0 + bar_h * 0.5,
        };
        if let Some(tr_b) = solid_brush(d2d, rgba(255, 255, 255, if tl_hov { 0.22 } else { 0.14 })) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: tl_rect, radiusX: bar_h * 0.5, radiusY: bar_h * 0.5 },
                    &tr_b,
                );
            }
        }
        let tl_fill_w = (tl_rect.right - tl_rect.left) * frac;
        let [ar, ag, ab] = self.album_accent;
        let bar_col = rgba(
            ((ar as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
            ((ag as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
            ((ab as f32 * 0.45 + 255.0 * 0.55).min(255.0)) as u8,
            0.98,
        );
        if tl_fill_w > 2.0 {
            if let Some(fb) = solid_brush(d2d, bar_col) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { right: tl_rect.left + tl_fill_w.max(bar_h), ..tl_rect },
                            radiusX: bar_h * 0.5,
                            radiusY: bar_h * 0.5,
                        },
                        &fb,
                    );
                }
            }
        }
        if tl_hov {
            let kx = (tl_rect.left + tl_fill_w).clamp(tl_rect.left + 4.0, tl_rect.right - 4.0);
            let ky = (tl_rect.top + tl_rect.bottom) * 0.5;
            draw_soft_glow_ellipse(d2d, kx, ky, 10.0, 10.0, ar, ag, ab, 0.45);
            if let Some(kb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
                unsafe {
                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: ky }, radiusX: 5.5, radiusY: 5.5 }, &kb);
                }
            }
        }
        if has_tl {
            self.hit_regions.push(HitRegion {
                rect: tl_hit,
                action: HitAction::MediaSeek(tl_rect, live.media.duration_secs),
            });
        }

        // Crisp Vector Transport Controls (Prev | Play/Pause | Next)
        let cx = (body.left + body.right) * 0.5;
        let btn_cy = body.bottom - 20.0;

        let prev_rect = D2D_RECT_F { left: cx - 94.0, top: btn_cy - 18.0, right: cx - 48.0, bottom: btn_cy + 18.0 };
        let play_rect = D2D_RECT_F { left: cx - 22.0, top: btn_cy - 22.0, right: cx + 22.0, bottom: btn_cy + 22.0 };
        let next_rect = D2D_RECT_F { left: cx + 48.0, top: btn_cy - 18.0, right: cx + 94.0, bottom: btn_cy + 18.0 };

        // Prev hover pill + vector icon
        if self.is_rect_hovered(prev_rect) {
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_rect, radiusX: 14.0, radiusY: 14.0 }, &b); }
            }
        }
        draw_vector_skip(gfx, d2d, (prev_rect.left + prev_rect.right) * 0.5, btn_cy, true, rgba(255, 255, 255, 0.92));

        // Center circular Play/Pause button
        let play_bg = if self.is_rect_hovered(play_rect) {
            rgba(255, 255, 255, 1.0)
        } else {
            rgba(244, 246, 252, 0.95)
        };
        if let Some(pb) = solid_brush(d2d, play_bg) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: btn_cy }, radiusX: 21.0, radiusY: 21.0 },
                    &pb,
                );
            }
        }
        draw_vector_play_pause(gfx, d2d, cx, btn_cy, live.media.is_playing, rgba(10, 10, 14, 0.98));

        // Next hover pill + vector icon
        if self.is_rect_hovered(next_rect) {
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: next_rect, radiusX: 14.0, radiusY: 14.0 }, &b); }
            }
        }
        draw_vector_skip(gfx, d2d, (next_rect.left + next_rect.right) * 0.5, btn_cy, false, rgba(255, 255, 255, 0.92));

        self.hit_regions.push(HitRegion { rect: prev_rect, action: HitAction::MediaPrev });
        self.hit_regions.push(HitRegion { rect: play_rect, action: HitAction::MediaPlayPause });
        self.hit_regions.push(HitRegion { rect: next_rect, action: HitAction::MediaNext });

        // Active SMTC source badge + multi-session player switcher (bottom-left, e.g. "Spotify 1/2 ⇄")
        if !live.media.source_app.is_empty() {
            let src_r = D2D_RECT_F {
                left: body.left,
                top: btn_cy - 12.0,
                right: cx - 100.0,
                bottom: btn_cy + 12.0,
            };
            let multi = live.media.session_count > 1;
            let hov = multi && self.is_rect_hovered(src_r);
            let sbg_a = if hov { 0.22 } else if multi { 0.12 } else { 0.07 };
            if let Some(sb) = solid_brush(d2d, rgba(255, 255, 255, sbg_a)) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: src_r, radiusX: 8.0, radiusY: 8.0 },
                        &sb,
                    );
                }
            }
            let lbl = if multi {
                format!("{} {}/{} ⇄", live.media.source_app, live.media.session_index + 1, live.media.session_count)
            } else {
                live.media.source_app.clone()
            };
            draw_text_center(
                gfx,
                d2d,
                &lbl,
                src_r,
                9.8,
                weight_semibold(),
                rgba(255, 255, 255, if multi { 0.88 } else { 0.58 }),
            );
            if multi {
                self.hit_regions.push(HitRegion { rect: src_r, action: HitAction::MediaNextSession });
            }
        }

        // Quick Master Mute / Volume status pill (bottom-right, symmetric with source badge!)
        {
            let mute_r = D2D_RECT_F {
                left: cx + 102.0,
                top: btn_cy - 12.0,
                right: body.right,
                bottom: btn_cy + 12.0,
            };
            let muted = live.master_muted;
            let hov = self.is_rect_hovered(mute_r);
            let vol_pct = (self
                .optimistic_vol
                .filter(|(k, _, t)| *k == 0 && t.elapsed() < Duration::from_secs(2))
                .map(|(_, v, _)| v)
                .unwrap_or(live.master_volume)
                * 100.0)
                .round() as u32;
            let bg_c = if muted {
                rgba(255, 69, 58, if hov { 0.38 } else { 0.24 })
            } else {
                rgba(255, 255, 255, if hov { 0.20 } else { 0.09 })
            };
            if let Some(mb) = solid_brush(d2d, bg_c) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: mute_r, radiusX: 8.0, radiusY: 8.0 },
                        &mb,
                    );
                }
            }
            let mcol = if muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.88) };
            draw_sf_speaker(
                gfx,
                d2d,
                mute_r.left + 15.0,
                (mute_r.top + mute_r.bottom) * 0.5,
                12.5,
                vol_pct as f32 / 100.0,
                muted,
                mcol,
            );
            let mlbl = if muted {
                "MUTE".to_string()
            } else {
                format!("{}%", vol_pct)
            };
            draw_text_left(
                gfx,
                d2d,
                &mlbl,
                D2D_RECT_F { left: mute_r.left + 25.0, top: mute_r.top, right: mute_r.right - 4.0, bottom: mute_r.bottom },
                9.8,
                weight_semibold(),
                mcol,
            );
            self.hit_regions.push(HitRegion { rect: mute_r, action: HitAction::MasterMute });
        }
    }

    pub(super) fn render_tab_mixer(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        body: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();
        let mut y = body.top;

        // 1. Top Dual Interactive Audio Routing Bar + 1-Click Quick Mic Mute Pill!
        let gap = 6.0;
        let mute_w = 27.0;
        let half_w = (body.right - body.left - gap * 2.0 - mute_w) * 0.5;
        let out_pill = D2D_RECT_F { left: body.left, top: y, right: body.left + half_w, bottom: y + 25.0 };
        let in_pill = D2D_RECT_F { left: out_pill.right + gap, top: y, right: out_pill.right + gap + half_w, bottom: y + 25.0 };
        let quick_mic_r = D2D_RECT_F { left: in_pill.right + gap, top: y, right: body.right, bottom: y + 25.0 };

        let out_active = self.mixer_view == MixerSubView::Outputs;
        let in_active = self.mixer_view == MixerSubView::Inputs;
        let out_bg = if out_active {
            rgba(ar, ag, ab, 0.34)
        } else if self.is_rect_hovered(out_pill) {
            rgba(255, 255, 255, 0.16)
        } else {
            rgba(255, 255, 255, 0.08)
        };
        let in_bg = if in_active {
            rgba(ar, ag, ab, 0.34)
        } else if live.mic_muted {
            rgba(255, 69, 58, if self.is_rect_hovered(in_pill) { 0.32 } else { 0.20 })
        } else if self.is_rect_hovered(in_pill) {
            rgba(255, 255, 255, 0.16)
        } else {
            rgba(255, 255, 255, 0.08)
        };
        if let Some(b) = solid_brush(d2d, out_bg) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: out_pill, radiusX: 8.5, radiusY: 8.5 }, &b); }
        }
        if let Some(b) = solid_brush(d2d, in_bg) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: in_pill, radiusX: 8.5, radiusY: 8.5 }, &b); }
        }
        if out_active {
            if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.85)) {
                unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: out_pill, radiusX: 8.5, radiusY: 8.5 }, &bd, 1.0, None); }
            }
        }
        if in_active {
            if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.85)) {
                unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: in_pill, radiusX: 8.5, radiusY: 8.5 }, &bd, 1.0, None); }
            }
        }

        let out_short = if live.output_device_name.is_empty() {
            tr(lang, "Altavoces", "Speakers").to_string()
        } else {
            short_audio_device_label(&live.output_device_name)
        };
        let in_short = if live.input_device_name.is_empty() {
            tr(lang, "Micrófono", "Microphone").to_string()
        } else {
            short_audio_device_label(&live.input_device_name)
        };
        draw_sf_headphones(
            gfx,
            d2d,
            out_pill.left + 13.0,
            (out_pill.top + out_pill.bottom) * 0.5,
            13.0,
            rgba(255, 255, 255, 0.92),
        );
        draw_text_left(
            gfx, d2d,
            &out_short,
            D2D_RECT_F { left: out_pill.left + 25.0, top: out_pill.top, right: out_pill.right - 18.0, bottom: out_pill.bottom },
            10.2, weight_semibold(), rgba(255, 255, 255, 0.94),
        );
        draw_text_right(
            gfx, d2d, if out_active { "▴" } else { "▾" },
            D2D_RECT_F { left: out_pill.right - 18.0, top: out_pill.top, right: out_pill.right - 6.0, bottom: out_pill.bottom },
            10.5, weight_bold(), rgba(255, 255, 255, 0.62),
        );
        draw_sf_mic(
            gfx,
            d2d,
            in_pill.left + 13.0,
            (in_pill.top + in_pill.bottom) * 0.5,
            13.0,
            live.mic_muted,
            if live.mic_muted { rgba(255, 140, 134, 0.98) } else { rgba(255, 255, 255, 0.92) },
        );
        draw_text_left(
            gfx, d2d,
            &in_short,
            D2D_RECT_F { left: in_pill.left + 25.0, top: in_pill.top, right: in_pill.right - 18.0, bottom: in_pill.bottom },
            10.2, weight_semibold(),
            if live.mic_muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.94) },
        );
        draw_text_right(
            gfx, d2d, if in_active { "▴" } else { "▾" },
            D2D_RECT_F { left: in_pill.right - 18.0, top: in_pill.top, right: in_pill.right - 6.0, bottom: in_pill.bottom },
            10.5, weight_bold(), rgba(255, 255, 255, 0.62),
        );
        self.hit_regions.push(HitRegion {
            rect: out_pill,
            action: HitAction::MixerView(if out_active { MixerSubView::Apps } else { MixerSubView::Outputs }),
        });
        self.hit_regions.push(HitRegion {
            rect: in_pill,
            action: HitAction::MixerView(if in_active { MixerSubView::Apps } else { MixerSubView::Inputs }),
        });
        let qm_hov = self.is_rect_hovered(quick_mic_r);
        let qm_bg = if live.mic_muted {
            rgba(255, 69, 58, if qm_hov { 0.54 } else { 0.36 })
        } else {
            rgba(255, 255, 255, if qm_hov { 0.18 } else { 0.08 })
        };
        if let Some(b) = solid_brush(d2d, qm_bg) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: quick_mic_r, radiusX: 8.5, radiusY: 8.5 }, &b); }
        }
        draw_sf_mic(
            gfx,
            d2d,
            (quick_mic_r.left + quick_mic_r.right) * 0.5,
            (quick_mic_r.top + quick_mic_r.bottom) * 0.5,
            13.0,
            live.mic_muted,
            if live.mic_muted { rgba(255, 192, 186, 0.99) } else { rgba(255, 255, 255, 0.90) },
        );
        self.hit_regions.push(HitRegion { rect: quick_mic_r, action: HitAction::MicMute });
        y += 31.0;

        // 2. Sub-views: Output Speakers Switcher OR Input Microphone Switcher + Gain!
        if self.mixer_view == MixerSubView::Outputs || self.mixer_view == MixerSubView::Inputs {
            let is_input = self.mixer_view == MixerSubView::Inputs;
            let devices = if is_input { &live.input_devices } else { &live.output_devices };

            // Header row: "← Volver" | Title | "Windows ↗"
            let back_r = D2D_RECT_F { left: body.left, top: y, right: body.left + 74.0, bottom: y + 20.0 };
            if let Some(bb) = solid_brush(d2d, rgba(255, 255, 255, if self.is_rect_hovered(back_r) { 0.18 } else { 0.09 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: back_r, radiusX: 6.0, radiusY: 6.0 }, &bb); }
            }
            draw_text_center(gfx, d2d, tr(lang, "← Apps", "← Apps"), back_r, 9.8, weight_semibold(), rgba(255, 255, 255, 0.92));
            self.hit_regions.push(HitRegion { rect: back_r, action: HitAction::MixerView(MixerSubView::Apps) });

            let total = devices.len();
            let max_scroll = total.saturating_sub(MIXER_MAX_VISIBLE);
            let start = self.mixer_scroll.min(max_scroll);

            let title_lbl = if is_input {
                tr(lang, "Entrada (Micrófono)", "Input (Microphone)")
            } else {
                tr(lang, "Salida (Altavoces)", "Output (Speakers)")
            };
            let title_right = if total > MIXER_MAX_VISIBLE {
                body.right - 122.0
            } else {
                body.right - 72.0
            };
            draw_text_center(
                gfx, d2d, title_lbl,
                D2D_RECT_F { left: back_r.right + 4.0, top: y, right: title_right, bottom: y + 20.0 },
                10.4, weight_bold(), rgba(255, 255, 255, 0.72),
            );
            if total > MIXER_MAX_VISIBLE {
                let up_r = D2D_RECT_F { left: body.right - 118.0, top: y + 1.0, right: body.right - 96.0, bottom: y + 19.0 };
                let dn_r = D2D_RECT_F { left: body.right - 94.0, top: y + 1.0, right: body.right - 72.0, bottom: y + 19.0 };
                if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start > 0 && self.is_rect_hovered(up_r) { 0.22 } else { 0.08 })) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: up_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
                }
                if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start < max_scroll && self.is_rect_hovered(dn_r) { 0.22 } else { 0.08 })) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dn_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
                }
                draw_text_center(gfx, d2d, "▲", up_r, 8.8, weight_bold(), rgba(255, 255, 255, if start > 0 { 0.92 } else { 0.26 }));
                draw_text_center(gfx, d2d, "▼", dn_r, 8.8, weight_bold(), rgba(255, 255, 255, if start < max_scroll { 0.92 } else { 0.26 }));
                if start > 0 {
                    self.hit_regions.push(HitRegion { rect: up_r, action: HitAction::MixerScroll(-1) });
                }
                if start < max_scroll {
                    self.hit_regions.push(HitRegion { rect: dn_r, action: HitAction::MixerScroll(1) });
                }
            }
            let snd_r = D2D_RECT_F { left: body.right - 68.0, top: y, right: body.right, bottom: y + 20.0 };
            if let Some(sb) = solid_brush(d2d, rgba(255, 255, 255, if self.is_rect_hovered(snd_r) { 0.16 } else { 0.08 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: snd_r, radiusX: 6.0, radiusY: 6.0 }, &sb); }
            }
            draw_text_center(gfx, d2d, "Windows ↗", snd_r, 9.4, weight_semibold(), rgba(132, 198, 255, 0.94));
            self.hit_regions.push(HitRegion { rect: snd_r, action: HitAction::OpenSoundSettings });
            y += 26.0;

            // Dedicated Microphone Gain Slider + Mute toggle right inside Input picker!
            if is_input {
                let row_h = 28.0;
                let mic_btn = D2D_RECT_F { left: body.left, top: y + 2.0, right: body.left + 74.0, bottom: y + row_h - 2.0 };
                let mb_bg = if live.mic_muted {
                    rgba(255, 69, 58, 0.34)
                } else {
                    rgba(255, 255, 255, if self.is_rect_hovered(mic_btn) { 0.18 } else { 0.10 })
                };
                if let Some(mb) = solid_brush(d2d, mb_bg) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mic_btn, radiusX: 7.0, radiusY: 7.0 }, &mb); }
                }
                let mic_col = if live.mic_muted { rgba(255, 168, 162, 0.98) } else { rgba(255, 255, 255, 0.94) };
                draw_sf_mic(
                    gfx,
                    d2d,
                    mic_btn.left + 13.0,
                    (mic_btn.top + mic_btn.bottom) * 0.5,
                    12.5,
                    live.mic_muted,
                    mic_col,
                );
                draw_text_left(
                    gfx, d2d,
                    if live.mic_muted { "MUTE" } else { tr(lang, "Nivel", "Gain") },
                    D2D_RECT_F { left: mic_btn.left + 24.0, top: mic_btn.top, right: mic_btn.right - 4.0, bottom: mic_btn.bottom },
                    10.2, weight_semibold(),
                    mic_col,
                );
                self.hit_regions.push(HitRegion { rect: mic_btn, action: HitAction::MicMute });

                let mic_sl = D2D_RECT_F { left: body.left + 84.0, top: y + 10.0, right: body.right - 40.0, bottom: y + 18.0 };
                let mic_v = self
                    .optimistic_vol
                    .filter(|(k, _, t)| *k == 1 && t.elapsed() < Duration::from_millis(600))
                    .map(|(_, v, _)| v)
                    .unwrap_or(live.mic_volume);
                let mh = self.is_rect_hovered(D2D_RECT_F { top: y, bottom: y + row_h, ..mic_sl });
                draw_volume_bar(d2d, mic_sl, mic_v, live.mic_muted, rgba(255, 159, 10, 0.98), mh);
                draw_text_right(
                    gfx, d2d, &format!("{}%", (mic_v * 100.0).round() as u32),
                    D2D_RECT_F { left: body.right - 38.0, top: y, right: body.right, bottom: y + row_h },
                    11.0, weight_semibold(), rgba(255, 255, 255, 0.72),
                );
                self.hit_regions.push(HitRegion {
                    rect: D2D_RECT_F { top: y, bottom: y + row_h, ..mic_sl },
                    action: HitAction::MicSlider(mic_sl),
                });
                y += 34.0;
            }

            if devices.is_empty() {
                draw_text_center(
                    gfx, d2d,
                    if is_input {
                        tr(lang, "No se detectaron micrófonos activos", "No active microphones found")
                    } else {
                        tr(lang, "No se detectaron salidas de audio activas", "No active audio outputs found")
                    },
                    D2D_RECT_F { left: body.left, top: y + 6.0, right: body.right, bottom: y + 32.0 },
                    11.4, weight_normal(), rgba(255, 255, 255, 0.48),
                );
                return;
            }

            for dev in devices.iter().skip(start).take(MIXER_MAX_VISIBLE) {
                if y + 26.0 > body.bottom + 4.0 {
                    break;
                }
                let row = D2D_RECT_F { left: body.left, top: y, right: body.right, bottom: y + 26.0 };
                let hov = self.is_rect_hovered(row);
                let rbg = if dev.is_default {
                    rgba(ar, ag, ab, if hov { 0.34 } else { 0.24 })
                } else if hov {
                    rgba(255, 255, 255, 0.13)
                } else {
                    rgba(255, 255, 255, 0.045)
                };
                if let Some(b) = solid_brush(d2d, rbg) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 8.0, radiusY: 8.0 }, &b); }
                }
                let rcy = (row.top + row.bottom) * 0.5;
                if dev.is_default {
                    draw_sf_check(gfx, d2d, row.left + 15.0, rcy, 12.5, rgba(48, 209, 88, 0.99));
                } else if is_input {
                    draw_sf_mic(gfx, d2d, row.left + 15.0, rcy, 12.5, false, rgba(255, 255, 255, 0.54));
                } else {
                    draw_sf_headphones(gfx, d2d, row.left + 15.0, rcy, 12.5, rgba(255, 255, 255, 0.54));
                }
                draw_text_left(
                    gfx, d2d, &dev.name,
                    D2D_RECT_F { left: row.left + 28.0, top: row.top, right: row.right - 10.0, bottom: row.bottom },
                    11.4,
                    if dev.is_default { weight_semibold() } else { weight_medium() },
                    if dev.is_default { rgba(255, 255, 255, 0.99) } else { rgba(255, 255, 255, 0.78) },
                );
                self.hit_regions.push(HitRegion {
                    rect: row,
                    action: HitAction::SelectAudioDevice(dev.id.clone(), dev.name.clone(), is_input),
                });
                y += 30.0;
            }
            return;
        }

        // 3. Main All-Apps Mixer View: Master Volume + Scrollable ALL Open Apps!
        let row_h = 29.0;
        let m_icon_r = D2D_RECT_F { left: body.left, top: y + 2.0, right: body.left + 24.0, bottom: y + 26.0 };
        draw_sf_speaker(
            gfx,
            d2d,
            body.left + 11.0,
            y + 14.0,
            14.5,
            live.master_volume,
            live.master_muted,
            if live.master_muted { rgba(255, 86, 86, 0.96) } else { rgba(255, 255, 255, 0.92) },
        );
        self.hit_regions.push(HitRegion { rect: m_icon_r, action: HitAction::MasterMute });

        draw_text_left(
            gfx, d2d,
            tr(lang, "General", "Master"),
            D2D_RECT_F { left: body.left + 30.0, top: y, right: body.left + 112.0, bottom: y + row_h },
            12.0, weight_semibold(), rgba(255, 255, 255, 0.96),
        );
        let m_slider = D2D_RECT_F {
            left: body.left + 116.0,
            top: y + 10.5,
            right: body.right - 40.0,
            bottom: y + 18.5,
        };
        let m_vol = self
            .optimistic_vol
            .filter(|(k, _, t)| *k == 0 && t.elapsed() < Duration::from_millis(600))
            .map(|(_, v, _)| v)
            .unwrap_or(live.master_volume);
        let m_hov = self.is_rect_hovered(D2D_RECT_F { top: y, bottom: y + row_h, ..m_slider });
        draw_volume_bar(d2d, m_slider, m_vol, live.master_muted, rgba(ar, ag, ab, 0.98), m_hov);
        if live.audio_peak > 0.01 && !live.master_muted {
            let mw = (m_slider.right - m_slider.left) * (live.audio_peak * m_vol).clamp(0.02, 1.0);
            let mr = D2D_RECT_F { left: m_slider.left, top: m_slider.bottom + 2.0, right: m_slider.left + mw.max(3.0), bottom: m_slider.bottom + 4.2 };
            if let Some(mb) = linear_gradient_brush(d2d, D2D_POINT_2F { x: m_slider.left, y: mr.top }, D2D_POINT_2F { x: m_slider.right, y: mr.top }, rgba(ar, ag, ab, 0.96), rgba(48, 209, 88, 0.96)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mr, radiusX: 1.1, radiusY: 1.1 }, &mb); }
            }
        }
        draw_text_right(
            gfx, d2d,
            &format!("{}%", (m_vol * 100.0).round() as u32),
            D2D_RECT_F { left: body.right - 38.0, top: y, right: body.right, bottom: y + row_h },
            11.0, weight_semibold(), rgba(255, 255, 255, 0.74),
        );
        self.hit_regions.push(HitRegion {
            rect: D2D_RECT_F { top: y, bottom: y + row_h, ..m_slider },
            action: HitAction::MasterSlider(m_slider),
        });
        y += row_h + 6.0;

        // Subtle section header for ALL open apps + pagination/scroll controls when > 5!
        let total_apps = live.audio_sessions.len();
        let max_scroll = total_apps.saturating_sub(MIXER_MAX_VISIBLE);
        let start = self.mixer_scroll.min(max_scroll);
        let end = (start + MIXER_MAX_VISIBLE).min(total_apps);
        let hdr_lbl = if total_apps > MIXER_MAX_VISIBLE {
            match lang {
                crate::config::Language::Es => format!("APPS ABIERTAS ({}–{} DE {}) · RUEDA", start + 1, end, total_apps),
                crate::config::Language::En => format!("OPEN APPS ({}–{} OF {}) · SCROLL", start + 1, end, total_apps),
            }
        } else {
            match lang {
                crate::config::Language::Es => format!("APPS ABIERTAS ({})", total_apps),
                crate::config::Language::En => format!("OPEN APPS ({})", total_apps),
            }
        };
        draw_text_left(
            gfx, d2d, &hdr_lbl,
            D2D_RECT_F { left: body.left + 2.0, top: y, right: body.right - 56.0, bottom: y + 16.0 },
            9.2, weight_bold(), rgba(255, 255, 255, 0.44),
        );
        if total_apps > MIXER_MAX_VISIBLE {
            let up_r = D2D_RECT_F { left: body.right - 48.0, top: y - 1.0, right: body.right - 26.0, bottom: y + 16.0 };
            let dn_r = D2D_RECT_F { left: body.right - 22.0, top: y - 1.0, right: body.right, bottom: y + 16.0 };
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start > 0 && self.is_rect_hovered(up_r) { 0.22 } else { 0.08 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: up_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
            }
            if let Some(b) = solid_brush(d2d, rgba(255, 255, 255, if start < max_scroll && self.is_rect_hovered(dn_r) { 0.22 } else { 0.08 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dn_r, radiusX: 5.0, radiusY: 5.0 }, &b); }
            }
            draw_text_center(gfx, d2d, "▲", up_r, 8.8, weight_bold(), rgba(255, 255, 255, if start > 0 { 0.92 } else { 0.26 }));
            draw_text_center(gfx, d2d, "▼", dn_r, 8.8, weight_bold(), rgba(255, 255, 255, if start < max_scroll { 0.92 } else { 0.26 }));
            if start > 0 {
                self.hit_regions.push(HitRegion { rect: up_r, action: HitAction::MixerScroll(-1) });
            }
            if start < max_scroll {
                self.hit_regions.push(HitRegion { rect: dn_r, action: HitAction::MixerScroll(1) });
            }
        }
        y += 20.0;

        if live.audio_sessions.is_empty() {
            draw_text_center(
                gfx, d2d,
                tr(lang, "No hay apps con audio abiertas ahora", "No open apps with audio right now"),
                D2D_RECT_F { left: body.left, top: y + 2.0, right: body.right, bottom: y + 28.0 },
                11.4, weight_normal(), rgba(255, 255, 255, 0.44),
            );
            return;
        }

        for sess in live.audio_sessions.iter().skip(start).take(MIXER_MAX_VISIBLE) {
            if y + row_h > body.bottom + 4.0 {
                break;
            }
            let row_bg_r = D2D_RECT_F { left: body.left - 4.0, top: y, right: body.right + 4.0, bottom: y + row_h };
            if self.is_rect_hovered(row_bg_r) {
                if let Some(rb) = solid_brush(d2d, rgba(255, 255, 255, 0.06)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row_bg_r, radiusX: 8.0, radiusY: 8.0 }, &rb); }
                }
            }
            let icon_r = D2D_RECT_F { left: body.left, top: y + 3.5, right: body.left + 22.0, bottom: y + 25.5 };
            if let Some(bmp) = self.app_icon_cache.get(&sess.exe_path) {
                draw_fast_bitmap(d2d, bmp, icon_r, if sess.muted { 0.38 } else { 1.0 });
            } else {
                draw_fallback_app_icon(gfx, d2d, icon_r, 6.0, &sess.name, rgba(96, 118, 220, 0.9));
            }
            if sess.muted {
                if let Some(rb) = solid_brush(d2d, rgba(255, 82, 82, 0.96)) {
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: icon_r.left + 2.0, y: icon_r.bottom - 2.0 },
                            D2D_POINT_2F { x: icon_r.right - 2.0, y: icon_r.top + 2.0 },
                            &rb,
                            2.0,
                            &gfx.round_stroke,
                        );
                    }
                }
            } else if sess.active {
                if let Some(gb) = solid_brush(d2d, rgba(48, 209, 88, 0.98)) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: icon_r.right - 1.0, y: icon_r.bottom - 1.0 }, radiusX: 3.0, radiusY: 3.0 }, &gb);
                    }
                }
            }
            self.hit_regions.push(HitRegion { rect: icon_r, action: HitAction::AppMute(sess.pids.clone()) });

            draw_text_left(
                gfx, d2d, &sess.name,
                D2D_RECT_F { left: body.left + 30.0, top: y, right: body.left + 112.0, bottom: y + row_h },
                11.8, weight_medium(),
                if sess.muted { rgba(255, 255, 255, 0.40) } else { rgba(255, 255, 255, 0.92) },
            );

            let slider = D2D_RECT_F {
                left: body.left + 116.0,
                top: y + 10.5,
                right: body.right - 40.0,
                bottom: y + 18.5,
            };
            let opt_key = 100 + (sess.pid as u64);
            let disp_vol = self
                .optimistic_vol
                .filter(|(k, _, t)| *k == opt_key && t.elapsed() < Duration::from_millis(600))
                .map(|(_, v, _)| v)
                .unwrap_or(sess.volume);
            let hov = self.is_rect_hovered(D2D_RECT_F { top: y, bottom: y + row_h, ..slider });
            draw_volume_bar(d2d, slider, disp_vol, sess.muted, rgba(255, 255, 255, 0.96), hov);
            if sess.peak > 0.01 && !sess.muted {
                let meter_w = (slider.right - slider.left) * (sess.peak * disp_vol).clamp(0.02, 1.0);
                let mr = D2D_RECT_F {
                    left: slider.left,
                    top: slider.bottom + 2.0,
                    right: slider.left + meter_w.max(3.0),
                    bottom: slider.bottom + 4.2,
                };
                if let Some(mb) = linear_gradient_brush(
                    d2d,
                    D2D_POINT_2F { x: slider.left, y: mr.top },
                    D2D_POINT_2F { x: slider.right, y: mr.top },
                    rgba(48, 209, 88, 0.96),
                    rgba(56, 189, 248, 0.96),
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: mr, radiusX: 1.1, radiusY: 1.1 },
                            &mb,
                        );
                    }
                }
            }
            draw_text_right(
                gfx, d2d,
                &format!("{}%", (disp_vol * 100.0).round() as u32),
                D2D_RECT_F { left: body.right - 38.0, top: y, right: body.right, bottom: y + row_h },
                11.0, weight_medium(), rgba(255, 255, 255, 0.64),
            );
            self.hit_regions.push(HitRegion {
                rect: D2D_RECT_F { top: y, bottom: y + row_h, ..slider },
                action: HitAction::AppSlider(sess.pid, sess.pids.clone(), slider),
            });

            y += row_h + 1.0;
        }
    }

    pub(super) fn render_tab_timer(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        timer: &SharedTimer,
        body: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let orange = rgba(255, 162, 46, 1.0);
        let cyan = rgba(56, 189, 248, 1.0);

        // Top Liquid Glass Segmented Switch: [ Temporizador | Cronómetro ]
        let seg_r = D2D_RECT_F { left: body.left, top: body.top - 2.0, right: body.right, bottom: body.top + 20.0 };
        if let Some(sbg) = solid_brush(d2d, rgba(255, 255, 255, 0.06)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: seg_r, radiusX: 8.5, radiusY: 8.5 }, &sbg); }
        }
        let mid_x = (seg_r.left + seg_r.right) * 0.5;
        let m_timer_r = D2D_RECT_F { left: seg_r.left + 2.0, top: seg_r.top + 2.0, right: mid_x - 1.5, bottom: seg_r.bottom - 2.0 };
        let m_sw_r = D2D_RECT_F { left: mid_x + 1.5, top: seg_r.top + 2.0, right: seg_r.right - 2.0, bottom: seg_r.bottom - 2.0 };
        let active_m = if timer.stopwatch_mode { m_sw_r } else { m_timer_r };
        let active_col = if timer.stopwatch_mode { rgba(56, 189, 248, 0.28) } else { rgba(255, 159, 10, 0.28) };
        if let Some(ab) = solid_brush(d2d, active_col) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: active_m, radiusX: 7.0, radiusY: 7.0 }, &ab); }
        }
        draw_text_center(
            gfx, d2d,
            tr(lang, "Temporizador", "Countdown"),
            m_timer_r, 9.8,
            if !timer.stopwatch_mode { weight_bold() } else { weight_medium() },
            if !timer.stopwatch_mode { rgba(255, 212, 146, 0.99) } else { rgba(255, 255, 255, 0.54) },
        );
        draw_text_center(
            gfx, d2d,
            tr(lang, "Cronómetro", "Stopwatch"),
            m_sw_r, 9.8,
            if timer.stopwatch_mode { weight_bold() } else { weight_medium() },
            if timer.stopwatch_mode { rgba(164, 232, 255, 0.99) } else { rgba(255, 255, 255, 0.54) },
        );
        self.hit_regions.push(HitRegion { rect: m_timer_r, action: HitAction::TimerSetMode(false) });
        self.hit_regions.push(HitRegion { rect: m_sw_r, action: HitAction::TimerSetMode(true) });

        let content_top = seg_r.bottom + 8.0;

        if timer.stopwatch_mode {
            let ring_cx = body.left + 40.0;
            let ring_cy = content_top + 42.0;
            if timer.sw_running {
                draw_soft_glow_ellipse(d2d, ring_cx, ring_cy, 38.0, 38.0, 56, 189, 248, 0.25);
            }
            let sw_prog = if timer.sw_is_active() {
                ((timer.sw_elapsed_secs % 60.0) / 60.0).max(0.02) as f32
            } else {
                1.0
            };
            draw_progress_ring(
                gfx,
                d2d,
                ring_cx,
                ring_cy,
                29.0,
                4.5,
                sw_prog,
                rgba(56, 189, 248, 0.22),
                cyan,
            );
            draw_text_center(
                gfx,
                d2d,
                &format!("{}v", timer.sw_laps.len()),
                D2D_RECT_F { left: ring_cx - 22.0, top: ring_cy - 10.0, right: ring_cx + 22.0, bottom: ring_cy + 10.0 },
                11.0,
                weight_bold(),
                rgba(182, 234, 255, 0.88),
            );

            let display = timer.formatted_stopwatch();
            draw_text_left(
                gfx,
                d2d,
                &display,
                D2D_RECT_F { left: body.left + 86.0, top: content_top + 6.0, right: body.right - 104.0, bottom: content_top + 52.0 },
                30.5,
                weight_bold(),
                cyan,
            );
            let sub_lbl = if timer.sw_running {
                tr(lang, "En marcha · 0.1s precisión", "Running · 0.1s precision")
            } else if timer.sw_is_active() {
                tr(lang, "En pausa · listo para seguir", "Paused · ready to resume")
            } else {
                tr(lang, "Listo para cronometrar", "Ready to time laps")
            };
            draw_text_left(
                gfx,
                d2d,
                sub_lbl,
                D2D_RECT_F { left: body.left + 88.0, top: content_top + 52.0, right: body.right - 104.0, bottom: content_top + 72.0 },
                10.4,
                weight_medium(),
                rgba(255, 255, 255, 0.56),
            );

            let play_r = D2D_RECT_F { left: body.right - 96.0, top: content_top + 8.0, right: body.right, bottom: content_top + 40.0 };
            let sec_r = D2D_RECT_F { left: body.right - 96.0, top: content_top + 46.0, right: body.right, bottom: content_top + 76.0 };
            let play_bg = if timer.sw_running {
                rgba(255, 159, 10, if self.is_rect_hovered(play_r) { 1.0 } else { 0.92 })
            } else {
                rgba(56, 189, 248, if self.is_rect_hovered(play_r) { 1.0 } else { 0.92 })
            };
            draw_pill_btn(
                gfx,
                d2d,
                play_r,
                if timer.sw_running { tr(lang, "Pausar", "Pause") } else { tr(lang, "Iniciar", "Start") },
                play_bg,
                rgba(8, 10, 14, 0.98),
                12.2,
            );
            self.hit_regions.push(HitRegion { rect: play_r, action: HitAction::StopwatchToggle });

            if timer.sw_running {
                draw_pill_btn(
                    gfx,
                    d2d,
                    sec_r,
                    tr(lang, "Vuelta", "Lap"),
                    rgba(56, 189, 248, if self.is_rect_hovered(sec_r) { 0.34 } else { 0.20 }),
                    rgba(186, 238, 255, 0.98),
                    11.6,
                );
                self.hit_regions.push(HitRegion { rect: sec_r, action: HitAction::StopwatchLap });
            } else {
                draw_pill_btn(
                    gfx,
                    d2d,
                    sec_r,
                    tr(lang, "Reiniciar", "Reset"),
                    rgba(255, 255, 255, if self.is_rect_hovered(sec_r) { 0.18 } else { 0.10 }),
                    rgba(255, 255, 255, 0.88),
                    11.6,
                );
                self.hit_regions.push(HitRegion { rect: sec_r, action: HitAction::StopwatchReset });
            }

            // Bottom Laps Strip (3 crisp glass chips showing latest splits)
            let py = body.bottom - 29.0;
            if timer.sw_laps.is_empty() {
                let empty_r = D2D_RECT_F { left: body.left, top: py, right: body.right, bottom: py + 27.0 };
                if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, 0.045)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: empty_r, radiusX: 9.0, radiusY: 9.0 }, &bg); }
                }
                draw_text_center(
                    gfx, d2d,
                    tr(lang, "Pulsa «Vuelta» en marcha para guardar tiempos parciales", "Press «Lap» while running to record split times"),
                    empty_r, 10.2, weight_medium(), rgba(255, 255, 255, 0.44),
                );
            } else {
                let show_n = timer.sw_laps.len().min(3);
                let cw = (body.right - body.left - 12.0) / 3.0;
                for i in 0..show_n {
                    let lap_num = timer.sw_laps.len() - i;
                    let lap_txt = format!("V{} · {}", lap_num, SharedTimer::format_stopwatch_secs(timer.sw_laps[i]));
                    let lr = D2D_RECT_F {
                        left: body.left + i as f32 * (cw + 6.0),
                        top: py,
                        right: body.left + i as f32 * (cw + 6.0) + cw,
                        bottom: py + 27.0,
                    };
                    draw_pill_btn(
                        gfx,
                        d2d,
                        lr,
                        &lap_txt,
                        if i == 0 {
                            rgba(56, 189, 248, if self.is_rect_hovered(lr) { 0.34 } else { 0.22 })
                        } else {
                            rgba(255, 255, 255, if self.is_rect_hovered(lr) { 0.14 } else { 0.075 })
                        },
                        if i == 0 { rgba(190, 238, 255, 0.98) } else { rgba(255, 255, 255, 0.80) },
                        10.6,
                    );
                    self.hit_regions.push(HitRegion { rect: lr, action: HitAction::CopyStopwatchLaps });
                }
            }
            return;
        }

        let ring_cx = body.left + 40.0;
        let ring_cy = content_top + 42.0;
        if timer.running {
            draw_soft_glow_ellipse(d2d, ring_cx, ring_cy, 38.0, 38.0, 255, 152, 36, 0.24);
        }
        draw_progress_ring(
            gfx,
            d2d,
            ring_cx,
            ring_cy,
            29.0,
            4.5,
            if timer.is_active() { timer.progress() } else { 1.0 },
            rgba(255, 162, 46, 0.22),
            orange,
        );

        let display = if timer.is_active() {
            timer.formatted_mm_ss()
        } else {
            format!("{:02}:00", timer.total_secs / 60)
        };
        draw_text_left(
            gfx,
            d2d,
            &display,
            D2D_RECT_F { left: body.left + 88.0, top: content_top + 6.0, right: body.right - 104.0, bottom: content_top + 50.0 },
            32.0,
            weight_bold(),
            orange,
        );

        let minus_r = D2D_RECT_F { left: body.left + 88.0, top: content_top + 52.0, right: body.left + 138.0, bottom: content_top + 76.0 };
        let plus_r = D2D_RECT_F { left: body.left + 144.0, top: content_top + 52.0, right: body.left + 194.0, bottom: content_top + 76.0 };
        draw_pill_btn(gfx, d2d, minus_r, "-1m", rgba(255, 255, 255, if self.is_rect_hovered(minus_r) { 0.16 } else { 0.09 }), rgba(255, 255, 255, 0.90), 11.5);
        draw_pill_btn(gfx, d2d, plus_r, "+1m", rgba(255, 255, 255, if self.is_rect_hovered(plus_r) { 0.16 } else { 0.09 }), rgba(255, 255, 255, 0.90), 11.5);
        self.hit_regions.push(HitRegion { rect: minus_r, action: HitAction::TimerDelta(-60) });
        self.hit_regions.push(HitRegion { rect: plus_r, action: HitAction::TimerDelta(60) });

        // Pomodoro completed session streak indicator dots + golden ×N session badge
        if timer.completed_sessions > 0 {
            let cy_d = content_top + 64.0;
            let done_cycle = (timer.completed_sessions % 4) as usize;
            for di in 0..4usize {
                let dx = body.left + 206.0 + di as f32 * 9.5;
                let filled = di < done_cycle || done_cycle == 0;
                if let Some(db) = solid_brush(d2d, if filled { orange } else { rgba(255, 159, 10, 0.24) }) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: dx, y: cy_d }, radiusX: 2.8, radiusY: 2.8 }, &db);
                    }
                }
            }
            let badge_r = D2D_RECT_F {
                left: body.left + 244.0,
                top: content_top + 54.0,
                right: body.left + 286.0,
                bottom: content_top + 74.0,
            };
            if let Some(bb) = solid_brush(d2d, rgba(255, 159, 10, 0.22)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 7.0, radiusY: 7.0 }, &bb); }
            }
            draw_text_center(
                gfx,
                d2d,
                &format!("×{}", timer.completed_sessions),
                badge_r,
                9.8,
                weight_bold(),
                rgba(255, 218, 148, 0.98),
            );
        }

        let play_r = D2D_RECT_F { left: body.right - 94.0, top: content_top + 8.0, right: body.right, bottom: content_top + 40.0 };
        let reset_r = D2D_RECT_F { left: body.right - 94.0, top: content_top + 46.0, right: body.right, bottom: content_top + 76.0 };
        draw_pill_btn(
            gfx,
            d2d,
            play_r,
            if timer.running { tr(lang, "Pausar", "Pause") } else { tr(lang, "Iniciar", "Start") },
            if self.is_rect_hovered(play_r) { rgba(255, 178, 68, 1.0) } else { orange },
            rgba(10, 10, 12, 0.98),
            12.2,
        );
        draw_pill_btn(
            gfx,
            d2d,
            reset_r,
            tr(lang, "Reiniciar", "Reset"),
            rgba(255, 255, 255, if self.is_rect_hovered(reset_r) { 0.18 } else { 0.10 }),
            rgba(255, 255, 255, 0.88),
            11.8,
        );
        self.hit_regions.push(HitRegion { rect: play_r, action: HitAction::TimerPlayPause });
        self.hit_regions.push(HitRegion { rect: reset_r, action: HitAction::TimerReset });

        let presets = [5u64, 10, 25, 45];
        let pw = (body.right - body.left - 18.0) / 4.0;
        let py = body.bottom - 29.0;
        for (i, &m) in presets.iter().enumerate() {
            let pr = D2D_RECT_F {
                left: body.left + i as f32 * (pw + 6.0),
                top: py,
                right: body.left + i as f32 * (pw + 6.0) + pw,
                bottom: py + 27.0,
            };
            draw_pill_btn(
                gfx,
                d2d,
                pr,
                &format!("{} min", m),
                rgba(255, 255, 255, if self.is_rect_hovered(pr) { 0.16 } else { 0.08 }),
                rgba(255, 255, 255, 0.90),
                11.5,
            );
            self.hit_regions.push(HitRegion { rect: pr, action: HitAction::TimerPreset(m) });
        }
    }

    pub(super) fn render_tab_system(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        live: &LiveSystemState,
        body: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();
        let t = &live.telemetry;
        let half_w = (body.right - body.left - 10.0) * 0.5;

        // Compact iOS 26 Mode Toggle Header inside System/Control Tab: Telemetry vs Live Notification Feed!
        let hdr_h = 18.0;
        let notif_cnt = self.notifications.len();
        let mode_lbl = if self.show_notifications {
            tr(lang, "Métricas", "Metrics").to_string()
        } else if notif_cnt > 0 {
            format!("{} ({})", tr(lang, "Avisos", "Alerts"), notif_cnt)
        } else {
            tr(lang, "Avisos", "Alerts").to_string()
        };
        let mode_r = D2D_RECT_F {
            left: body.right - 84.0,
            top: body.top - 2.0,
            right: body.right,
            bottom: body.top + hdr_h - 2.0,
        };
        draw_pill_btn(
            gfx,
            d2d,
            mode_r,
            &mode_lbl,
            if self.show_notifications || notif_cnt > 0 {
                rgba(ar, ag, ab, if self.is_rect_hovered(mode_r) { 0.42 } else { 0.24 })
            } else {
                rgba(255, 255, 255, if self.is_rect_hovered(mode_r) { 0.16 } else { 0.08 })
            },
            rgba(255, 255, 255, 0.96),
            9.2,
        );
        self.hit_regions.push(HitRegion { rect: mode_r, action: HitAction::ToggleNotifications });

        if self.show_notifications {
            draw_text_left(
                gfx,
                d2d,
                tr(lang, "CENTRO DE AVISOS RECIENTES", "RECENT NOTIFICATIONS"),
                D2D_RECT_F { left: body.left + 2.0, top: body.top - 2.0, right: mode_r.left - 62.0, bottom: body.top + hdr_h - 2.0 },
                9.0,
                weight_bold(),
                rgba(255, 255, 255, 0.48),
            );
            if !self.notifications.is_empty() {
                let clr_r = D2D_RECT_F {
                    left: mode_r.left - 58.0,
                    top: body.top - 2.0,
                    right: mode_r.left - 6.0,
                    bottom: body.top + hdr_h - 2.0,
                };
                draw_pill_btn(
                    gfx, d2d, clr_r,
                    tr(lang, "Limpiar", "Clear"),
                    rgba(255, 69, 58, if self.is_rect_hovered(clr_r) { 0.36 } else { 0.18 }),
                    rgba(255, 196, 192, 0.96),
                    8.8,
                );
                self.hit_regions.push(HitRegion { rect: clr_r, action: HitAction::ClearNotifications });
            }
            let list_top = body.top + hdr_h + 2.0;
            if self.notifications.is_empty() {
                draw_text_center(
                    gfx,
                    d2d,
                    tr(lang, "Sin avisos recientes · Todo en orden", "No recent alerts · All clear"),
                    D2D_RECT_F { left: body.left, top: list_top + 12.0, right: body.right, bottom: list_top + 56.0 },
                    11.4,
                    weight_medium(),
                    rgba(255, 255, 255, 0.46),
                );
            } else {
                for (i, n) in self.notifications.iter().take(3).enumerate() {
                    let ny = list_top + i as f32 * 23.5;
                    let nr = D2D_RECT_F { left: body.left, top: ny, right: body.right, bottom: ny + 21.0 };
                    let hov = self.is_rect_hovered(nr);
                    if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, if hov { 0.11 } else { 0.055 })) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: nr, radiusX: 7.0, radiusY: 7.0 }, &bg); }
                    }
                    let [dr, dg, db] = n.rgb;
                    if let Some(dot) = solid_brush(d2d, rgba(dr, dg, db, 0.98)) {
                        unsafe {
                            d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: nr.left + 10.0, y: (nr.top + nr.bottom) * 0.5 }, radiusX: 3.0, radiusY: 3.0 }, &dot);
                        }
                    }
                    draw_text_left(
                        gfx, d2d, &n.msg,
                        D2D_RECT_F { left: nr.left + 19.0, top: nr.top, right: nr.right - 44.0, bottom: nr.bottom },
                        10.6, weight_medium(), rgba(255, 255, 255, 0.90),
                    );
                    draw_text_right(
                        gfx, d2d, &n.hhmm,
                        D2D_RECT_F { left: nr.right - 42.0, top: nr.top, right: nr.right - 7.0, bottom: nr.bottom },
                        9.4, weight_medium(), rgba(255, 255, 255, 0.44),
                    );
                    self.hit_regions.push(HitRegion { rect: nr, action: HitAction::CopyNotification(i) });
                }
            }
        } else {
            let sys_label = if t.gpu_util_pct.is_some() || t.gpu_temp_c.is_some() {
                tr(lang, "CPU · GPU · °C", "CPU · GPU · °C")
            } else {
                tr(lang, "Sistema CPU / RAM", "System CPU / RAM")
            };
            let sys_val = if let (Some(gu), Some(gt)) = (t.gpu_util_pct, t.gpu_temp_c) {
                format!("{:.0}% · {}% · {}°C", t.sys_cpu_pct, gu, gt)
            } else {
                format!("{:.0}%  ·  {}%", t.sys_cpu_pct, t.sys_ram_pct)
            };
            let cards = [
                (tr(lang, "Aether RAM", "Aether RAM"), format!("{:.1} MB", t.own_ram_mb), rgba(74, 222, 128, 0.98)),
                (tr(lang, "Aether CPU", "Aether CPU"), format!("{:.1}%", t.own_cpu_pct), rgba(96, 178, 255, 0.98)),
                (sys_label, sys_val, rgba(255, 255, 255, 0.94)),
                (
                    if t.has_battery {
                        tr(lang, "Batería / Red", "Power / Net")
                    } else {
                        tr(lang, "Red en vivo (↓ / ↑)", "Live Network (↓ / ↑)")
                    },
                    if t.has_battery {
                        format!("{}%{} · ↓{}", t.battery_pct, if t.is_charging { " AC" } else { "" }, format_net_speed(t.net_down_kbps))
                    } else {
                        format!("↓ {} · ↑ {}", format_net_speed(t.net_down_kbps), format_net_speed(t.net_up_kbps))
                    },
                    rgba(56, 212, 168, 0.96),
                ),
            ];
            let cards_y = body.top + hdr_h + 2.0;
            for (i, (label, val, col)) in cards.iter().enumerate() {
                let c = (i % 2) as f32;
                let r = (i / 2) as f32;
                let cr = D2D_RECT_F {
                    left: body.left + c * (half_w + 10.0),
                    top: cards_y + r * 38.0,
                    right: body.left + c * (half_w + 10.0) + half_w,
                    bottom: cards_y + r * 38.0 + 34.0,
                };
                if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, 0.065)) {
                    let rr = D2D1_ROUNDED_RECT { rect: cr, radiusX: 10.0, radiusY: 10.0 };
                    unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
                }
                if i == 1 && live.mic_active {
                    let mr = D2D_RECT_F { left: cr.right - 54.0, top: cr.top + 8.0, right: cr.right - 7.0, bottom: cr.top + 25.0 };
                    if let Some(mb) = solid_brush(d2d, rgba(255, 159, 10, 0.24)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mr, radiusX: 7.0, radiusY: 7.0 }, &mb); }
                    }
                    draw_text_center(gfx, d2d, "● MIC", mr, 9.2, weight_bold(), rgba(255, 168, 38, 0.99));
                } else if i == 2 && self.cpu_hist.len() >= 2 {
                    let sp_r = D2D_RECT_F { left: cr.right - 64.0, top: cr.top + 8.0, right: cr.right - 8.0, bottom: cr.bottom - 6.0 };
                    draw_sparkline(gfx, d2d, sp_r, &self.cpu_hist, rgba(96, 186, 255, 0.90), 1.4);
                } else if i == 0 && self.ram_hist.len() >= 2 {
                    let sp_r = D2D_RECT_F { left: cr.right - 62.0, top: cr.top + 8.0, right: cr.right - 8.0, bottom: cr.bottom - 6.0 };
                    draw_sparkline(gfx, d2d, sp_r, &self.ram_hist, rgba(74, 222, 128, 0.85), 1.4);
                } else if i == 3 && self.net_hist.len() >= 2 {
                    let sp_r = D2D_RECT_F { left: cr.right - 52.0, top: cr.top + 9.0, right: cr.right - 7.0, bottom: cr.bottom - 6.0 };
                    draw_sparkline(gfx, d2d, sp_r, &self.net_hist, rgba(56, 212, 168, 0.86), 1.35);
                }
                draw_text_left(
                    gfx, d2d, label,
                    D2D_RECT_F { left: cr.left + 10.0, top: cr.top + 2.0, right: cr.right - 8.0, bottom: cr.top + 15.0 },
                    9.6, weight_medium(), rgba(255, 255, 255, 0.50),
                );
                draw_text_left(
                    gfx, d2d, val,
                    D2D_RECT_F { left: cr.left + 10.0, top: cr.top + 15.0, right: cr.right - 8.0, bottom: cr.bottom - 2.0 },
                    12.6, weight_bold(), *col,
                );
            }
            let ns_r = D2D_RECT_F {
                left: mode_r.left - 66.0,
                top: body.top - 2.0,
                right: mode_r.left - 5.0,
                bottom: body.top + hdr_h - 2.0,
            };
            draw_pill_btn(
                gfx, d2d, ns_r,
                if cfg.night_shift_enabled { tr(lang, "Noche ON", "Night ON") } else { tr(lang, "Noche", "Night") },
                if cfg.night_shift_enabled {
                    rgba(255, 159, 10, if self.is_rect_hovered(ns_r) { 0.48 } else { 0.30 })
                } else {
                    rgba(255, 255, 255, if self.is_rect_hovered(ns_r) { 0.16 } else { 0.08 })
                },
                if cfg.night_shift_enabled { rgba(255, 224, 152, 0.99) } else { rgba(255, 255, 255, 0.86) },
                8.8,
            );
            self.hit_regions.push(HitRegion { rect: ns_r, action: HitAction::ToggleNightShift });

            // Compact 1-click Power Plan cycler pill right beside Night Shift in Control header
            let [pr, pg, pb] = self.active_power_plan.accent_rgb();
            let pwr_r = D2D_RECT_F {
                left: ns_r.left - 78.0,
                top: body.top - 2.0,
                right: ns_r.left - 5.0,
                bottom: body.top + hdr_h - 2.0,
            };
            draw_pill_btn(
                gfx,
                d2d,
                pwr_r,
                self.active_power_plan.short_label(lang),
                rgba(pr, pg, pb, if self.is_rect_hovered(pwr_r) { 0.36 } else { 0.20 }),
                rgba(255, 255, 255, 0.94),
                8.8,
            );
            self.hit_regions.push(HitRegion { rect: pwr_r, action: HitAction::CyclePowerPlan });

            draw_text_left(
                gfx,
                d2d,
                if let Some(gpu_s) = crate::media_audio::format_gpu_badge(t.gpu_util_pct, t.gpu_temp_c) {
                    gpu_s
                } else {
                    tr(lang, "EN VIVO · 240 HZ", "LIVE · 240 HZ").to_string()
                }
                .as_str(),
                D2D_RECT_F { left: body.left + 2.0, top: body.top - 2.0, right: pwr_r.left - 4.0, bottom: body.top + hdr_h - 2.0 },
                8.8,
                weight_bold(),
                rgba(255, 255, 255, 0.56),
            );
        }

        let bw4 = (body.right - body.left - 18.0) / 4.0;
        let by1 = body.bottom - 62.0;
        let by2 = body.bottom - 28.0;

        let b1 = D2D_RECT_F { left: body.left, top: by1, right: body.left + bw4, bottom: by1 + 27.0 };
        let b2 = D2D_RECT_F { left: b1.right + 6.0, top: by1, right: b1.right + 6.0 + bw4, bottom: by1 + 27.0 };
        let b_siri = D2D_RECT_F { left: b2.right + 6.0, top: by1, right: b2.right + 6.0 + bw4, bottom: by1 + 27.0 };
        let b3 = D2D_RECT_F { left: b_siri.right + 6.0, top: by1, right: body.right, bottom: by1 + 27.0 };

        let b4 = D2D_RECT_F { left: body.left, top: by2, right: body.left + bw4, bottom: by2 + 27.0 };
        let b_awake = D2D_RECT_F { left: b4.right + 6.0, top: by2, right: b4.right + 6.0 + bw4, bottom: by2 + 27.0 };
        let b5 = D2D_RECT_F { left: b_awake.right + 6.0, top: by2, right: b_awake.right + 6.0 + bw4, bottom: by2 + 27.0 };
        let b6 = D2D_RECT_F { left: b5.right + 6.0, top: by2, right: body.right, bottom: by2 + 27.0 };

        draw_pill_btn(
            gfx, d2d, b1,
            if cfg.hide_taskbar { tr(lang, "Barra: No", "Bar: Off") } else { tr(lang, "Barra: Sí", "Bar: On") },
            if cfg.hide_taskbar { rgba(96, 152, 255, if self.is_rect_hovered(b1) { 0.40 } else { 0.28 }) } else { rgba(255, 255, 255, 0.10) },
            rgba(255, 255, 255, 0.94), 10.2,
        );
        draw_pill_btn(
            gfx, d2d, b2,
            if cfg.show_widgets { tr(lang, "Widgets: Sí", "Widgets: On") } else { tr(lang, "Widgets: No", "Widgets: Off") },
            if cfg.show_widgets { rgba(96, 152, 255, if self.is_rect_hovered(b2) { 0.40 } else { 0.28 }) } else { rgba(255, 255, 255, 0.10) },
            rgba(255, 255, 255, 0.94), 10.2,
        );
        if let Some(b) = solid_brush(d2d, rgba(182, 86, 255, if self.is_rect_hovered(b_siri) { 0.46 } else { 0.28 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: b_siri, radiusX: 11.0, radiusY: 11.0 }, &b); }
        }
        draw_sf_sparkle(gfx, d2d, b_siri.left + 22.0, (b_siri.top + b_siri.bottom) * 0.5, 11.5, rgba(242, 224, 255, 0.99));
        draw_text_left(
            gfx, d2d, "Siri",
            D2D_RECT_F { left: b_siri.left + 32.0, top: b_siri.top, right: b_siri.right - 4.0, bottom: b_siri.bottom },
            10.4, weight_semibold(), rgba(242, 224, 255, 0.99),
        );
        draw_pill_btn(
            gfx, d2d, b3,
            tr(lang, "Ajustes", "Settings"),
            rgba(255, 255, 255, if self.is_rect_hovered(b3) { 0.22 } else { 0.13 }),
            rgba(255, 255, 255, 0.96), 10.2,
        );

        draw_pill_btn(
            gfx, d2d, b4,
            "Spotlight",
            rgba(56, 148, 255, if self.is_rect_hovered(b4) { 0.36 } else { 0.22 }),
            rgba(164, 212, 255, 0.98), 10.4,
        );
        draw_pill_btn(
            gfx, d2d, b_awake,
            if self.keep_awake { tr(lang, "Café: ON", "Awake: ON") } else { tr(lang, "Café", "Awake") },
            if self.keep_awake {
                rgba(255, 159, 10, if self.is_rect_hovered(b_awake) { 0.48 } else { 0.34 })
            } else {
                rgba(255, 255, 255, if self.is_rect_hovered(b_awake) { 0.20 } else { 0.10 })
            },
            if self.keep_awake { rgba(255, 224, 152, 0.99) } else { rgba(255, 255, 255, 0.90) },
            10.4,
        );
        draw_pill_btn(
            gfx, d2d, b5,
            tr(lang, "Captura", "Snip"),
            rgba(255, 255, 255, if self.is_rect_hovered(b5) { 0.20 } else { 0.10 }),
            rgba(255, 255, 255, 0.92), 10.4,
        );
        draw_pill_btn(
            gfx, d2d, b6,
            tr(lang, "Bloquear", "Lock PC"),
            rgba(255, 69, 58, if self.is_rect_hovered(b6) { 0.36 } else { 0.20 }),
            rgba(255, 168, 162, 0.98), 10.4,
        );

        self.hit_regions.push(HitRegion { rect: b1, action: HitAction::ToggleTaskbar });
        self.hit_regions.push(HitRegion { rect: b2, action: HitAction::ToggleWidgets });
        self.hit_regions.push(HitRegion { rect: b_siri, action: HitAction::SiriListen });
        self.hit_regions.push(HitRegion { rect: b3, action: HitAction::OpenSettings });
        self.hit_regions.push(HitRegion { rect: b4, action: HitAction::OpenSpotlight });
        self.hit_regions.push(HitRegion { rect: b_awake, action: HitAction::ToggleKeepAwake });
        self.hit_regions.push(HitRegion { rect: b5, action: HitAction::Screenshot });
        self.hit_regions.push(HitRegion { rect: b6, action: HitAction::LockPc });
    }

    /// 240 Hz Apple Intelligence / iOS 18 Animated Siri Orb + Live Transcript & Reply Panel
    pub(super) fn render_siri_panel(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        siri: &SiriUiState,
        rect: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let cx = rect.left + 48.0;
        let cy = (rect.top + rect.bottom) * 0.5;
        let ph = self.siri_phase;
        let amp = siri.audio_level.clamp(0.0, 1.0);
        let base_r = 21.0 + amp * 9.5;

        // Ambient multi-chromatic Apple Intelligence glow inside the OLED pill
        draw_soft_glow_ellipse(d2d, cx, cy, base_r * 2.2, base_r * 1.6, 86, 164, 255, 0.22 + amp * 0.14);
        draw_soft_glow_ellipse(d2d, cx + 10.0, cy - 6.0, base_r * 1.6, base_r * 1.3, 232, 72, 212, 0.20 + amp * 0.12);

        // 4 counter-rotating luminous translucent Siri wave lobes!
        let lobes: [([u8; 3], f32, f32, f32); 4] = [
            ([44, 218, 255], ph * 1.0, 4.5 + amp * 5.0, 0.62),
            ([246, 68, 214], -ph * 1.25 + 1.4, 4.2 + amp * 4.5, 0.58),
            ([76, 126, 255], ph * 0.85 + 2.8, 3.8 + amp * 4.0, 0.60),
            ([176, 92, 255], -ph * 0.95 + 4.3, 3.5 + amp * 4.5, 0.54),
        ];
        for ([r, g, b], ang, off, a) in lobes {
            let ox = cx + ang.cos() * off;
            let oy = cy + ang.sin() * off;
            let rx = base_r * (0.86 + 0.14 * (ang * 1.3).sin().abs());
            let ry = base_r * (0.86 + 0.14 * (ang * 1.3).cos().abs());
            if let Some(lb) = solid_brush(d2d, rgba(r, g, b, a)) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: ox, y: oy }, radiusX: rx, radiusY: ry },
                        &lb,
                    );
                }
            }
        }
        // Luminous pearlescent crystal Siri core + specular highlight
        if let Some(core) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: cx - 12.0, y: cy - 12.0 },
            D2D_POINT_2F { x: cx + 12.0, y: cy + 12.0 },
            rgba(255, 255, 255, 0.95),
            rgba(182, 224, 255, 0.72),
        ) {
            let cr = 11.5 + amp * 3.5;
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: cr, radiusY: cr },
                    &core,
                );
            }
        }
        // Clicking the Siri Orb triggers listening again!
        let orb_hit = D2D_RECT_F { left: cx - 30.0, top: cy - 30.0, right: cx + 30.0, bottom: cy + 30.0 };
        self.hit_regions.push(HitRegion { rect: orb_hit, action: HitAction::SiriListen });

        // Right panel: Header + Live Transcript + Crisp Siri Reply
        let tx = rect.left + 86.0;
        let tr_right = rect.right - 16.0;

        let (status_txt, status_col) = match siri.phase {
            SiriPhase::Listening => (
                tr(lang, "✦ Siri · Escuchando...", "✦ Siri · Listening..."),
                rgba(98, 218, 255, 0.98),
            ),
            SiriPhase::Responding => (
                tr(lang, "✦ Siri · Aether", "✦ Siri · Aether"),
                rgba(216, 152, 255, 0.98),
            ),
            SiriPhase::Error => (
                tr(lang, "✦ Siri · Aviso", "✦ Siri · Notice"),
                rgba(255, 184, 76, 0.98),
            ),
            SiriPhase::Idle => ("✦ Siri", rgba(255, 255, 255, 0.85)),
        };
        draw_text_left(
            gfx, d2d, status_txt,
            D2D_RECT_F { left: tx, top: rect.top + 12.0, right: tr_right - 60.0, bottom: rect.top + 30.0 },
            11.4, weight_bold(), status_col,
        );

        // Quick Listen-Again & Close mini glass pills
        let mic_btn = D2D_RECT_F { left: tr_right - 56.0, top: rect.top + 10.0, right: tr_right - 30.0, bottom: rect.top + 32.0 };
        let close_btn = D2D_RECT_F { left: tr_right - 24.0, top: rect.top + 10.0, right: tr_right, bottom: rect.top + 32.0 };
        if let Some(mb) = solid_brush(d2d, rgba(98, 182, 255, if self.is_rect_hovered(mic_btn) { 0.36 } else { 0.18 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mic_btn, radiusX: 9.0, radiusY: 9.0 }, &mb); }
        }
        draw_sf_mic(
            gfx,
            d2d,
            (mic_btn.left + mic_btn.right) * 0.5,
            (mic_btn.top + mic_btn.bottom) * 0.5,
            12.5,
            false,
            rgba(255, 255, 255, 0.96),
        );
        draw_pill_btn(
            gfx, d2d, close_btn, "×",
            rgba(255, 255, 255, if self.is_rect_hovered(close_btn) { 0.24 } else { 0.10 }),
            rgba(255, 255, 255, 0.88), 11.5,
        );
        self.hit_regions.push(HitRegion { rect: mic_btn, action: HitAction::SiriListen });
        self.hit_regions.push(HitRegion { rect: close_btn, action: HitAction::SiriCancel });

        // Live speech transcript line
        let spoken_line = if !siri.transcript.is_empty() {
            format!("«{}»", siri.transcript)
        } else if siri.phase == SiriPhase::Listening {
            tr(
                lang,
                "Prueba: «abre Spotify», «baja el volumen de Discord»...",
                "Try: «open Spotify», «turn down Discord», «set timer»...",
            )
            .to_string()
        } else {
            String::new()
        };
        if !spoken_line.is_empty() {
            draw_text_left(
                gfx, d2d, &spoken_line,
                D2D_RECT_F { left: tx, top: rect.top + 33.0, right: tr_right, bottom: rect.top + 53.0 },
                11.6, weight_medium(), rgba(255, 255, 255, 0.56),
            );
        }

        // Primary Siri reply / status message
        let reply_top = if spoken_line.is_empty() { rect.top + 40.0 } else { rect.top + 56.0 };
        draw_text_left(
            gfx, d2d, &siri.reply,
            D2D_RECT_F { left: tx, top: reply_top, right: tr_right, bottom: rect.bottom - 12.0 },
            13.6, weight_semibold(), rgba(255, 255, 255, 0.97),
        );
    }


}
