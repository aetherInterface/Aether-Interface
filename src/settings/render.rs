use super::*;
impl SettingsWindow {
    pub(super) fn draw_header(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        content: D2D_RECT_F,
        title: &str,
        subtitle: &str,
    ) -> f32 {
        draw_text_left(
            gfx,
            d2d,
            title,
            D2D_RECT_F { left: content.left + 70.0, top: content.top - 3.0, right: content.right - 44.0, bottom: content.top + 27.0 },
            21.0,
            weight_bold(),
            rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx,
            d2d,
            subtitle,
            D2D_RECT_F { left: content.left, top: content.top + 31.0, right: content.right - 44.0, bottom: content.top + 49.0 },
            12.2,
            weight_normal(),
            rgba(255, 255, 255, 0.50),
        );
        content.top + 62.0
    }

    /// Yadokari Screenshot 4 — Authentic macOS 26 Tahoe Appearance & Live Liquid Glass Studio!
    pub(super) fn render_appearance_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let mut y = self.draw_header(
            gfx,
            d2d,
            c,
            tr(lang, "Apariencia", "Appearance"),
            tr(
                lang,
                "Tema Claro/Oscuro en vivo, motor óptico Liquid Glass y estilos de iconos macOS 26",
                "Live Light/Dark theme, real-time Liquid Glass optics & macOS 26 icon styles",
            ),
        );

        // ── 1. Appearance Mode Visual Desktop Cards (Light | Dark | Auto) ──
        let mode_h = 104.0;
        self.draw_group_box(d2d, c.left, y, w, mode_h);
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Modo de interfaz", "Appearance"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 10.0, right: c.left + 190.0, bottom: y + 34.0 },
            13.6,
            weight_semibold(),
            rgba(255, 255, 255, 0.94),
        );
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Sincroniza Windows y Aether", "Syncs Windows & Aether live"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 36.0, right: c.left + 210.0, bottom: y + 56.0 },
            11.0,
            weight_normal(),
            rgba(255, 255, 255, 0.48),
        );

        let card_w = 104.0;
        let card_h = 64.0;
        let card_gap = 12.0;
        let cards_start_x = c.right - 16.0 - (card_w * 3.0 + card_gap * 2.0);
        for (i, &mode) in AppearanceMode::all().iter().enumerate() {
            let cx = cards_start_x + i as f32 * (card_w + card_gap);
            let cr = D2D_RECT_F { left: cx, top: y + 12.0, right: cx + card_w, bottom: y + 12.0 + card_h };
            let active = cfg.appearance_mode == mode;
            let hov = self.is_hovered(cr);

            // Miniature macOS desktop preview thumbnail
            let (bg0, bg1) = match mode {
                AppearanceMode::Light => (rgba(218, 232, 252, 0.98), rgba(164, 202, 248, 0.98)),
                AppearanceMode::Dark => (rgba(24, 34, 58, 0.98), rgba(10, 14, 26, 0.98)),
                AppearanceMode::Auto => (rgba(182, 208, 246, 0.98), rgba(18, 24, 42, 0.98)),
            };
            let crr = D2D1_ROUNDED_RECT { rect: cr, radiusX: 10.0, radiusY: 10.0 };
            if let Some(bg) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: cr.left, y: cr.top },
                D2D_POINT_2F { x: cr.right, y: cr.bottom },
                bg0,
                bg1,
            ) {
                unsafe { d2d.FillRoundedRectangle(&crr, &bg); }
            }
            // Mini top bar + miniature window + mini dock inside card
            let bar_c = if mode == AppearanceMode::Light { rgba(255, 255, 255, 0.72) } else { rgba(18, 22, 32, 0.72) };
            if let Some(bb) = solid_brush(d2d, bar_c) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: cr.left + 4.0, top: cr.top + 4.0, right: cr.right - 4.0, bottom: cr.top + 10.0 },
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &bb,
                    );
                }
            }
            let win_c = if mode == AppearanceMode::Light { rgba(255, 255, 255, 0.90) } else { rgba(34, 38, 52, 0.90) };
            if let Some(wb) = solid_brush(d2d, win_c) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: cr.left + 16.0, top: cr.top + 16.0, right: cr.right - 16.0, bottom: cr.bottom - 16.0 },
                            radiusX: 5.0,
                            radiusY: 5.0,
                        },
                        &wb,
                    );
                }
            }
            if let Some(db) = solid_brush(d2d, rgba(255, 255, 255, 0.42)) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: cr.left + 22.0, top: cr.bottom - 10.0, right: cr.right - 22.0, bottom: cr.bottom - 4.0 },
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &db,
                    );
                }
            }
            // Active ring
            if active || hov {
                if let Some(bd) = solid_brush(d2d, if active { rgba(ar, ag, ab, 0.98) } else { rgba(255, 255, 255, 0.42) }) {
                    unsafe { d2d.DrawRoundedRectangle(&crr, &bd, if active { 2.2 } else { 1.1 }, None); }
                }
            }
            draw_text_center(
                gfx,
                d2d,
                mode.label(lang),
                D2D_RECT_F { left: cx, top: cr.bottom + 3.0, right: cx + card_w, bottom: y + mode_h - 3.0 },
                11.4,
                if active { weight_semibold() } else { weight_normal() },
                if active { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.64) },
            );
            self.hits.push(HitItem {
                rect: D2D_RECT_F { bottom: y + mode_h - 2.0, ..cr },
                action: ControlAction::SetAppearanceMode(mode),
            });
        }
        y += mode_h + 14.0;

        // ── 2. LIVE Interactive `Glass` Preview Studio Card + Glass Blur & Glass Opacity Sliders ──
        let glass_h = 228.0;
        self.draw_group_box(d2d, c.left, y, w, glass_h);
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Cristal óptico (Liquid Glass)", "Liquid Glass Optics"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 8.0, right: c.right - 148.0, bottom: y + 30.0 },
            13.2,
            weight_bold(),
            rgba(255, 255, 255, 0.96),
        );
        self.draw_button(
            gfx,
            d2d,
            D2D_RECT_F { left: c.right - 142.0, top: y + 6.0, right: c.right - 16.0, bottom: y + 29.0 },
            tr(lang, "↺ Cristal Tahoe", "↺ Reset Tahoe"),
            rgba(ar, ag, ab, 0.22),
            rgba(255, 255, 255, 0.94),
            ControlAction::ResetLiquidGlass,
        );

        // Live Wallpaper + Real-Time Blurred Mini Glass Dock Preview Banner!
        let prev_r = D2D_RECT_F {
            left: c.left + 16.0,
            top: y + 34.0,
            right: c.right - 16.0,
            bottom: y + 132.0,
        };
        if let Some(sharp) = self.preview_sharp_bmp.as_ref() {
            draw_cover_squircle_bitmap(gfx, d2d, sharp, prev_r, 14.0, 1.0);
        } else if let Some(fb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: prev_r.left, y: prev_r.top },
            D2D_POINT_2F { x: prev_r.right, y: prev_r.bottom },
            rgba(24, 72, 168, 0.96),
            rgba(18, 22, 46, 0.98),
        ) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_r, radiusX: 14.0, radiusY: 14.0 }, &fb); }
        }
        draw_liquid_glass_rim(d2d, prev_r, 14.0, 0.34, 0.12, 0.20, 0.95);

        // Mini Liquid Glass Dock floating right on top of the live wallpaper preview!
        let mini_dock_w = 248.0;
        let mini_dock_h = 42.0;
        let mini_cx = (prev_r.left + prev_r.right) * 0.5;
        let mini_dock = D2D_RECT_F {
            left: mini_cx - mini_dock_w * 0.5,
            top: prev_r.bottom - mini_dock_h - 14.0,
            right: mini_cx + mini_dock_w * 0.5,
            bottom: prev_r.bottom - 14.0,
        };
        let mini_bd = self.preview_blur_bmp.as_ref().map(|bmp| {
            let sz = unsafe { bmp.GetSize() };
            let u0 = ((mini_dock.left - prev_r.left) / (prev_r.right - prev_r.left).max(1.0)).clamp(0.0, 1.0);
            let v0 = ((mini_dock.top - prev_r.top) / (prev_r.bottom - prev_r.top).max(1.0)).clamp(0.0, 1.0);
            let u1 = ((mini_dock.right - prev_r.left) / (prev_r.right - prev_r.left).max(1.0)).clamp(0.0, 1.0);
            let v1 = ((mini_dock.bottom - prev_r.top) / (prev_r.bottom - prev_r.top).max(1.0)).clamp(0.0, 1.0);
            (
                bmp,
                D2D_RECT_F { left: u0 * sz.width, top: v0 * sz.height, right: u1 * sz.width, bottom: v1 * sz.height },
            )
        });
        draw_liquid_glass_capsule(
            gfx,
            d2d,
            mini_bd,
            mini_dock,
            16.0,
            cfg.glass_opacity,
            cfg.is_light_mode(),
            accent,
            None,
            false,
        );
        // 6 live mini icon tiles inside the preview Dock reflecting `cfg.icon_style`!
        let sample_cols = [
            rgba(56, 152, 255, 0.96),
            rgba(138, 92, 255, 0.96),
            rgba(48, 209, 88, 0.96),
            rgba(255, 159, 10, 0.96),
            rgba(255, 69, 58, 0.96),
            rgba(150, 162, 184, 0.94),
        ];
        for (i, &sc) in sample_cols.iter().enumerate() {
            let ix = mini_dock.left + 16.0 + i as f32 * 37.5;
            let ir = D2D_RECT_F { left: ix, top: mini_dock.top + 7.0, right: ix + 28.0, bottom: mini_dock.top + 35.0 };
            let (fill_c, rim_a) = match cfg.icon_style {
                IconStyle::Transparent => (rgba(255, 255, 255, 0.24), 0.72),
                IconStyle::Dark => (rgba(24, 28, 38, 0.95), 0.34),
                IconStyle::Tinted => (rgba(ar, ag, ab, 0.40), 0.65),
                IconStyle::Default => (sc, 0.36),
            };
            if let Some(ib) = solid_brush(d2d, fill_c) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ir, radiusX: 7.0, radiusY: 7.0 }, &ib); }
            }
            // Inner miniature emblem dot
            let dot_c = match cfg.icon_style {
                IconStyle::Transparent => rgba(255, 255, 255, 0.92),
                IconStyle::Dark => sc,
                IconStyle::Tinted => rgba(246, 250, 255, 0.92),
                IconStyle::Default => rgba(255, 255, 255, 0.88),
            };
            if let Some(db) = solid_brush(d2d, dot_c) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: (ir.left + ir.right) * 0.5, y: (ir.top + ir.bottom) * 0.5 },
                            radiusX: 5.0,
                            radiusY: 5.0,
                        },
                        &db,
                    );
                }
            }
            draw_liquid_glass_rim(d2d, ir, 7.0, rim_a, 0.16, 0.30, 0.85);
        }

        // Glass Blur & Glass Opacity Live Sliders
        let sy1 = self.draw_slider_in_group(
            gfx,
            d2d,
            c.left,
            prev_r.bottom + 8.0,
            w,
            tr(lang, "Desenfoque de cristal (Glass blur)", "Glass blur"),
            &format!("{}%", (cfg.glass_blur * 100.0).round() as i32),
            cfg.glass_blur,
            SliderKind::GlassBlur,
            rgba(ar, ag, ab, 1.0),
            false,
        );
        let _ = self.draw_slider_in_group(
            gfx,
            d2d,
            c.left,
            sy1,
            w,
            tr(lang, "Opacidad de cristal (Glass opacity)", "Glass opacity"),
            &format!("{}%", (cfg.glass_opacity * 100.0).round() as i32),
            cfg.glass_opacity,
            SliderKind::GlassOpacity,
            rgba(ar, ag, ab, 1.0),
            true,
        );
        y += glass_h + 14.0;

        // ── 3. Icons Section: Rainbow + 8 Color Swatches & 4 Visual Icon Style Cards (Default | Dark | Transparent | Tinted) ──
        let icons_h = 228.0;
        self.draw_group_box(d2d, c.left, y, w, icons_h);
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Color de acento e iconos", "Icons & Accent Colour"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 10.0, right: c.left + 260.0, bottom: y + 32.0 },
            13.2,
            weight_bold(),
            rgba(255, 255, 255, 0.96),
        );

        // Rainbow + 8 Color Swatches aligned on top-right row (matching Yadokari Screenshot 4!)
        let sw_all = AccentTheme::all();
        let sw_step = 28.0;
        let sw_start = c.right - 16.0 - (sw_all.len() as f32 * sw_step) + 14.0;
        let sw_cy = y + 24.0;
        for (i, &th) in sw_all.iter().enumerate() {
            let sx = sw_start + i as f32 * sw_step;
            let active = cfg.accent_theme == th;
            let hit_r = D2D_RECT_F { left: sx - 12.0, top: sw_cy - 12.0, right: sx + 12.0, bottom: sw_cy + 12.0 };
            if th == AccentTheme::MatchWallpaper {
                draw_rainbow_swatch_wheel(d2d, sx, sw_cy, 9.0);
            } else {
                let [r, g, b] = th.rgb(cfg.wallpaper_accent_rgb);
                if let Some(sb) = solid_brush(d2d, rgba(r, g, b, 1.0)) {
                    unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: sx, y: sw_cy }, radiusX: 9.0, radiusY: 9.0 }, &sb); }
                }
            }
            if active {
                if let Some(ring) = solid_brush(d2d, rgba(255, 255, 255, 0.96)) {
                    unsafe { d2d.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: sx, y: sw_cy }, radiusX: 11.4, radiusY: 11.4 }, &ring, 1.8, None); }
                }
            }
            self.hits.push(HitItem { rect: hit_r, action: ControlAction::SetAccentTheme(th) });
        }

        // 4 Visual Icon Style Preview Cards (`Default | Dark | Transparent | Tinted`)
        let style_top = y + 52.0;
        let s_gap = 12.0;
        let s_w = (w - 32.0 - s_gap * 3.0) / 4.0;
        let s_h = 112.0;
        for (i, &st) in IconStyle::all().iter().enumerate() {
            let sx = c.left + 16.0 + i as f32 * (s_w + s_gap);
            let sr = D2D_RECT_F { left: sx, top: style_top, right: sx + s_w, bottom: style_top + s_h };
            let active = cfg.icon_style == st;
            let hov = self.is_hovered(sr);
            let srr = D2D1_ROUNDED_RECT { rect: sr, radiusX: 14.0, radiusY: 14.0 };
            if let Some(bg) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: sr.left, y: sr.top },
                D2D_POINT_2F { x: sr.left, y: sr.bottom },
                rgba(255, 255, 255, if active { 0.14 } else if hov { 0.09 } else { 0.05 }),
                rgba(255, 255, 255, if active { 0.07 } else { 0.025 }),
            ) {
                unsafe { d2d.FillRoundedRectangle(&srr, &bg); }
            }
            if active {
                if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.98)) {
                    unsafe { d2d.DrawRoundedRectangle(&srr, &bd, 2.0, None); }
                }
            } else {
                draw_liquid_glass_rim(d2d, sr, 14.0, 0.24, 0.08, 0.14, 0.9);
            }

            // Miniature macOS squircle File Explorer / App icon sample centered inside card!
            let icx = (sr.left + sr.right) * 0.5;
            let icy = sr.top + 46.0;
            let tile = D2D_RECT_F { left: icx - 24.0, top: icy - 24.0, right: icx + 24.0, bottom: icy + 24.0 };
            let trr = D2D1_ROUNDED_RECT { rect: tile, radiusX: 11.5, radiusY: 11.5 };
            let (t0, t1, back_c, sheet_c, front_c, clasp_c) = match st {
                IconStyle::Default => (
                    rgba(44, 54, 78, 0.98),
                    rgba(20, 26, 40, 0.99),
                    rgba(232, 162, 34, 0.98),
                    rgba(248, 250, 255, 0.98),
                    rgba(255, 208, 66, 0.99),
                    rgba(38, 158, 252, 0.99),
                ),
                IconStyle::Dark => (
                    rgba(30, 34, 46, 0.99),
                    rgba(12, 14, 22, 0.99),
                    rgba(58, 138, 228, 0.88),
                    rgba(196, 222, 255, 0.85),
                    rgba(36, 42, 58, 0.98),
                    rgba(76, 178, 255, 0.98),
                ),
                IconStyle::Transparent => (
                    rgba(255, 255, 255, 0.24),
                    rgba(56, 68, 92, 0.34),
                    rgba(220, 232, 252, 0.62),
                    rgba(255, 255, 255, 0.88),
                    rgba(246, 250, 255, 0.82),
                    rgba(156, 212, 255, 0.96),
                ),
                IconStyle::Tinted => (
                    rgba(ar, ag, ab, 0.38),
                    rgba((ar / 3).max(16), (ag / 3).max(18), (ab / 3).max(26), 0.56),
                    rgba(ar, ag, ab, 0.78),
                    rgba(248, 251, 255, 0.92),
                    rgba(
                        ((ar as u16 + 255) / 2) as u8,
                        ((ag as u16 + 255) / 2) as u8,
                        ((ab as u16 + 255) / 2) as u8,
                        0.88,
                    ),
                    rgba(255, 255, 255, 0.96),
                ),
            };
            if let Some(tb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: tile.left, y: tile.top },
                D2D_POINT_2F { x: tile.right, y: tile.bottom },
                t0,
                t1,
            ) {
                unsafe { d2d.FillRoundedRectangle(&trr, &tb); }
            }
            // Mini folder back tab + paper sheet + front pocket + clasp inside squircle
            if let Some(bb) = solid_brush(d2d, back_c) {
                let tab_r = D2D_RECT_F { left: icx - 14.0, top: icy - 12.0, right: icx - 1.0, bottom: icy - 5.0 };
                let bk_r = D2D_RECT_F { left: icx - 14.0, top: icy - 8.5, right: icx + 14.0, bottom: icy + 11.5 };
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tab_r, radiusX: 2.5, radiusY: 2.5 }, &bb);
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bk_r, radiusX: 3.5, radiusY: 3.5 }, &bb);
                }
            }
            if let Some(sb) = solid_brush(d2d, sheet_c) {
                let sh_r = D2D_RECT_F { left: icx - 11.0, top: icy - 6.5, right: icx + 11.0, bottom: icy + 1.0 };
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sh_r, radiusX: 2.0, radiusY: 2.0 }, &sb); }
            }
            if let Some(fb) = solid_brush(d2d, front_c) {
                let fr_r = D2D_RECT_F { left: icx - 14.5, top: icy - 3.5, right: icx + 14.5, bottom: icy + 12.5 };
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fr_r, radiusX: 3.8, radiusY: 3.8 }, &fb); }
            }
            if let Some(cb) = solid_brush(d2d, clasp_c) {
                let cl_r = D2D_RECT_F { left: icx - 6.5, top: icy + 4.5, right: icx + 6.5, bottom: icy + 12.5 };
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cl_r, radiusX: 2.2, radiusY: 2.2 }, &cb); }
            }
            draw_liquid_glass_rim(d2d, tile, 11.5, if matches!(st, IconStyle::Transparent | IconStyle::Tinted) { 0.78 } else { 0.40 }, 0.18, 0.34, 1.05);

            draw_text_center(
                gfx,
                d2d,
                st.label(lang),
                D2D_RECT_F { left: sr.left + 4.0, top: sr.bottom - 28.0, right: sr.right - 4.0, bottom: sr.bottom - 6.0 },
                11.8,
                if active { weight_semibold() } else { weight_normal() },
                if active { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.68) },
            );
            self.hits.push(HitItem { rect: sr, action: ControlAction::SetIconStyle(st) });
        }

        // Launchpad quick toggle row at bottom of Icons card
        let _ = self.draw_toggle_in_group(
            gfx,
            d2d,
            c.left,
            style_top + s_h + 12.0,
            w,
            tr(lang, "Mostrar botón Launchpad en el Dock", "Show Launchpad button in Dock"),
            "",
            cfg.dock_show_launchpad,
            ControlAction::ToggleDockLaunchpad,
            true,
        );
    }

    /// Elevated Apple Sequoia Liquid Glass Settings section card container
    pub(super) fn draw_group_box(
        &self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let r = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 15.0, radiusY: 15.0 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x, y },
            D2D_POINT_2F { x, y: y + h },
            rgba(255, 255, 255, 0.058),
            rgba(255, 255, 255, 0.026),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(d2d, r, 15.0, 0.20, 0.065, 0.11, 1.0);
    }

    pub(super) fn draw_row_divider(
        &self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
    ) {
        if let Some(dv) = solid_brush(d2d, rgba(255, 255, 255, 0.058)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: x + 16.0, y },
                    D2D_POINT_2F { x: x + w - 16.0, y },
                    &dv,
                    0.8,
                    None,
                );
            }
        }
    }

    pub(super) fn draw_ios_switch(
        &mut self,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        right_edge: f32,
        cy: f32,
        checked: bool,
    ) {
        let key = (self.tab.index(), self.switch_slot_counter);
        self.switch_slot_counter += 1;
        let target = if checked { 1.0f32 } else { 0.0f32 };
        let entry = self.switch_anim.entry(key).or_insert(target);
        let diff = target - *entry;
        if diff.abs() > 0.004 {
            *entry = crate::motion::approach(*entry, target, 24.0, self.frame_dt);
            if (target - *entry).abs() <= 0.004 {
                *entry = target;
            } else {
                self.switch_any_moving = true;
            }
        }
        let t = (*entry).clamp(0.0, 1.0);

        let sw = D2D_RECT_F { left: right_edge - 44.0, top: cy - 12.0, right: right_edge, bottom: cy + 12.0 };
        let sw_rr = D2D1_ROUNDED_RECT { rect: sw, radiusX: 12.0, radiusY: 12.0 };
        // Base recessed glass track
        if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.11 * (1.0 - t * 0.6))) {
            unsafe { d2d.FillRoundedRectangle(&sw_rr, &tb); }
        }
        // Smoothly blended emerald active fill + subtle glow
        if t > 0.01 {
            draw_soft_glow_ellipse(d2d, (sw.left + sw.right) * 0.5, cy, 24.0, 12.0, 48, 209, 88, 0.18 * t);
            if let Some(tb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: sw.left, y: sw.top },
                D2D_POINT_2F { x: sw.left, y: sw.bottom },
                rgba(58, 226, 108, t),
                rgba(32, 184, 74, t),
            ) {
                unsafe { d2d.FillRoundedRectangle(&sw_rr, &tb); }
            }
        }
        let bd_col = if t > 0.5 {
            rgba(168, 255, 192, 0.28 * t)
        } else {
            rgba(255, 255, 255, 0.14 * (1.0 - t * 0.5))
        };
        if let Some(bd) = solid_brush(d2d, bd_col) {
            unsafe { d2d.DrawRoundedRectangle(&sw_rr, &bd, 0.85, None); }
        }
        let knob_x = sw.left + 12.0 + t * ((sw.right - 12.0) - (sw.left + 12.0));
        if let Some(sh) = solid_brush(d2d, rgba(0, 0, 0, 0.34)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: knob_x, y: cy + 1.3 }, radiusX: 9.8, radiusY: 9.8 }, &sh);
            }
        }
        if let Some(kb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: knob_x, y: cy - 9.5 },
            D2D_POINT_2F { x: knob_x, y: cy + 9.5 },
            rgba(255, 255, 255, 1.0),
            rgba(226, 232, 242, 1.0),
        ) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: knob_x, y: cy }, radiusX: 9.4, radiusY: 9.4 }, &kb);
            }
        }
    }

    /// Upgraded macOS Studio icon-badged toggle row with optional subtitle badge & keycap pill!
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_studio_toggle_row(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        badge: ([u8; 3], &str),
        label: &str,
        tag_right: &str,
        is_keycap: bool,
        checked: bool,
        action: ControlAction,
        divider_above: bool,
    ) -> f32 {
        let h = 28.5;
        if divider_above {
            self.draw_row_divider(d2d, x + 32.0, y, w - 32.0);
        }
        let row = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        if self.is_hovered(row) {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.04)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 9.5, radiusY: 9.5 }, &hb); }
            }
        }
        // Crisp mini squircle color icon badge
        let [br, bg_, bb] = badge.0;
        let ib = D2D_RECT_F { left: x + 14.0, top: y + 4.0, right: x + 34.0, bottom: y + 24.0 };
        if let Some(bgb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: ib.left, y: ib.top },
            D2D_POINT_2F { x: ib.left, y: ib.bottom },
            rgba(br, bg_, bb, 0.28),
            rgba(br, bg_, bb, 0.14),
        ) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ib, radiusX: 6.5, radiusY: 6.5 }, &bgb); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(br, bg_, bb, 0.42)) {
            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ib, radiusX: 6.5, radiusY: 6.5 }, &bd, 0.85, None); }
        }
        let ic = rgba(br, bg_, bb, 1.0);
        let icx = (ib.left + ib.right) * 0.5;
        let icy = (ib.top + ib.bottom) * 0.5;
        match badge.1 {
            "SF_GAMEPAD" => draw_sf_gamepad(gfx, d2d, icx, icy, 12.0, ic),
            "SF_MIC" => draw_sf_mic(gfx, d2d, icx, icy, 11.5, false, ic),
            "SF_MOON" => draw_sf_moon(gfx, d2d, icx, icy, 11.5, ic),
            "SF_SPK" => draw_sf_speaker(gfx, d2d, icx, icy, 11.5, 0.85, false, ic),
            "SF_SPARKLE" => draw_sf_sparkle(gfx, d2d, icx, icy, 12.0, ic),
            other => draw_text_center(gfx, d2d, other, ib, 11.2, weight_bold(), ic),
        }

        // Optional right-side frosted keycap or muted micro-tag cleanly separated from the switch!
        let right_reserve = if tag_right.is_empty() { 70.0 } else if is_keycap { 164.0 } else { 200.0 };
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: ib.right + 12.0, top: y, right: x + w - right_reserve, bottom: y + h },
            13.0,
            weight_medium(),
            rgba(255, 255, 255, 0.93),
        );

        if !tag_right.is_empty() {
            if is_keycap {
                let kr = D2D_RECT_F { left: x + w - 156.0, top: y + 5.5, right: x + w - 70.0, bottom: y + 25.5 };
                self.draw_keycap(gfx, d2d, kr, tag_right);
            } else {
                draw_text_right(
                    gfx,
                    d2d,
                    tag_right,
                    D2D_RECT_F { left: x + w - 216.0, top: y, right: x + w - 70.0, bottom: y + h },
                    10.8,
                    weight_medium(),
                    rgba(255, 255, 255, 0.40),
                );
            }
        }

        self.draw_ios_switch(d2d, x + w - 14.0, y + h * 0.5, checked);
        self.hits.push(HitItem { rect: row, action });
        y + h
    }

    pub(super) fn draw_toggle_in_group(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        sub: &str,
        checked: bool,
        action: ControlAction,
        divider_above: bool,
    ) -> f32 {
        let h = if sub.is_empty() { 36.0 } else { 52.0 };
        if divider_above {
            self.draw_row_divider(d2d, x, y, w);
        }
        let row = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        if self.is_hovered(row) {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.038)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 12.0, radiusY: 12.0 }, &hb); }
            }
        }

        if sub.is_empty() {
            draw_text_left(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: x + 16.0, top: y, right: x + w - 72.0, bottom: y + h },
                13.0,
                weight_medium(),
                rgba(255, 255, 255, 0.92),
            );
        } else {
            draw_text_left(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: x + 16.0, top: y + 7.0, right: x + w - 72.0, bottom: y + 27.0 },
                13.0,
                weight_semibold(),
                rgba(255, 255, 255, 0.94),
            );
            draw_text_left(
                gfx,
                d2d,
                sub,
                D2D_RECT_F { left: x + 16.0, top: y + 27.0, right: x + w - 72.0, bottom: y + 45.0 },
                11.0,
                weight_normal(),
                rgba(255, 255, 255, 0.46),
            );
        }

        self.draw_ios_switch(d2d, x + w - 14.0, y + h * 0.5, checked);
        self.hits.push(HitItem { rect: row, action });
        y + h
    }

    /// Tactile 3D Apple Magic Keyboard physical keycap badge
    pub(super) fn draw_keycap(
        &self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        r: D2D_RECT_F,
        text: &str,
    ) {
        let lip = D2D_RECT_F { top: r.top + 1.5, bottom: r.bottom + 1.5, ..r };
        if let Some(lb) = solid_brush(d2d, rgba(0, 0, 0, 0.45)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: lip, radiusX: 6.5, radiusY: 6.5 }, &lb); }
        }
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 6.5, radiusY: 6.5 };
        if let Some(kb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: r.left, y: r.top },
            D2D_POINT_2F { x: r.left, y: r.bottom },
            rgba(255, 255, 255, 0.135),
            rgba(255, 255, 255, 0.065),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &kb); }
        }
        draw_liquid_glass_rim(d2d, r, 6.5, 0.24, 0.08, 0.12, 0.85);
        draw_text_center(gfx, d2d, text, r, 10.2, weight_semibold(), rgba(255, 255, 255, 0.92));
    }

    /// Authentic Apple recessed Segmented Pill Control (used for Language, Material & Card Theme)
    pub(super) fn draw_segmented_control(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        items: &[(&str, bool, ControlAction)],
        accent: [u8; 3],
    ) {
        let [ar, ag, ab] = accent;
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 10.5, radiusY: 10.5 };
        if let Some(trough) = solid_brush(d2d, rgba(0, 0, 0, 0.34)) {
            unsafe { d2d.FillRoundedRectangle(&rr, &trough); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.09)) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 0.9, None); }
        }
        if items.is_empty() {
            return;
        }
        let pad = 3.0;
        let seg_w = (rect.right - rect.left - pad * 2.0) / items.len() as f32;
        for (i, (lbl, active, act)) in items.iter().enumerate() {
            let sr = D2D_RECT_F {
                left: rect.left + pad + i as f32 * seg_w,
                top: rect.top + pad,
                right: rect.left + pad + (i + 1) as f32 * seg_w,
                bottom: rect.bottom - pad,
            };
            let hov = self.is_hovered(sr);
            let srr = D2D1_ROUNDED_RECT { rect: sr, radiusX: 8.0, radiusY: 8.0 };
            if *active {
                if let Some(abg) = linear_gradient_brush(
                    d2d,
                    D2D_POINT_2F { x: sr.left, y: sr.top },
                    D2D_POINT_2F { x: sr.left, y: sr.bottom },
                    rgba(ar.saturating_add(18), ag.saturating_add(18), ab.saturating_add(18), 0.96),
                    rgba(ar, ag, ab, 0.88),
                ) {
                    unsafe { d2d.FillRoundedRectangle(&srr, &abg); }
                }
                draw_liquid_glass_rim(d2d, sr, 8.0, 0.42, 0.14, 0.16, 0.85);
            } else if hov {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.07)) {
                    unsafe { d2d.FillRoundedRectangle(&srr, &hb); }
                }
            }
            let acc_lum = 0.299 * ar as f32 + 0.587 * ag as f32 + 0.114 * ab as f32;
            let active_fg = if acc_lum > 172.0 {
                rgba(14, 16, 24, 0.96)
            } else {
                rgba(255, 255, 255, 0.99)
            };
            draw_text_center(
                gfx,
                d2d,
                lbl,
                sr,
                12.0,
                if *active { weight_semibold() } else { weight_medium() },
                if *active { active_fg } else { rgba(255, 255, 255, 0.66) },
            );
            self.hits.push(HitItem { rect: sr, action: act.clone() });
        }
    }

    pub(super) fn draw_slider_in_group(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        value_txt: &str,
        norm: f32,
        kind: SliderKind,
        accent_col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        divider_above: bool,
    ) -> f32 {
        let h = 46.0;
        if divider_above {
            self.draw_row_divider(d2d, x, y, w);
        }
        draw_text_left(
            gfx,
            d2d,
            label,
            D2D_RECT_F { left: x + 16.0, top: y, right: x + 230.0, bottom: y + h },
            13.0,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        let cy = y + h * 0.5;
        let srect = D2D_RECT_F { left: x + 236.0, top: cy - 3.5, right: x + w - 74.0, bottom: cy + 3.5 };
        let hit_r = D2D_RECT_F { top: y, bottom: y + h, ..srect };
        let hov = self.is_hovered(hit_r);

        if let Some(tr_b) = solid_brush(d2d, rgba(255, 255, 255, 0.14)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: srect, radiusX: 3.5, radiusY: 3.5 }, &tr_b); }
        }
        let frac = norm.clamp(0.0, 1.0);
        let fill_w = (srect.right - srect.left) * frac;
        if let Some(fl_b) = solid_brush(d2d, accent_col) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { right: srect.left + fill_w.max(7.0), ..srect },
                        radiusX: 3.5,
                        radiusY: 3.5,
                    },
                    &fl_b,
                );
            }
        }
        // Crisp circular Apple slider thumb knob with subtle shadow & hover halo
        let kx = (srect.left + fill_w).clamp(srect.left + 6.0, srect.right - 6.0);
        let kr = if hov { 8.4 } else { 7.5 };
        if hov {
            if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.16)) {
                unsafe {
                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy }, radiusX: kr + 4.5, radiusY: kr + 4.5 }, &hb);
                }
            }
        }
        if let Some(sh) = solid_brush(d2d, rgba(0, 0, 0, 0.36)) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy + 1.3 }, radiusX: kr + 0.3, radiusY: kr + 0.3 }, &sh);
            }
        }
        if let Some(kb) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: kx, y: cy - kr },
            D2D_POINT_2F { x: kx, y: cy + kr },
            rgba(255, 255, 255, 1.0),
            rgba(224, 230, 242, 1.0),
        ) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: kx, y: cy }, radiusX: kr, radiusY: kr }, &kb);
            }
        }

        draw_text_right(
            gfx,
            d2d,
            value_txt,
            D2D_RECT_F { left: x + w - 68.0, top: y, right: x + w - 16.0, bottom: y + h },
            12.2,
            weight_semibold(),
            rgba(255, 255, 255, 0.72),
        );
        self.hits.push(HitItem { rect: hit_r, action: ControlAction::Slider(kind, srect) });
        y + h
    }

    pub(super) fn draw_button(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        label: &str,
        bg_col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        fg_col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        action: ControlAction,
    ) {
        let hov = self.is_hovered(rect);
        let boost = if hov { 1.16 } else { 1.0 };
        let top_col = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: (bg_col.r * boost * 1.12).min(1.0),
            g: (bg_col.g * boost * 1.12).min(1.0),
            b: (bg_col.b * boost * 1.12).min(1.0),
            a: (bg_col.a + if hov { 0.08 } else { 0.03 }).min(1.0),
        };
        let bot_col = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: (bg_col.r * boost * 0.88).min(1.0),
            g: (bg_col.g * boost * 0.88).min(1.0),
            b: (bg_col.b * boost * 0.88).min(1.0),
            a: (bg_col.a + if hov { 0.06 } else { 0.0 }).min(1.0),
        };
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 11.0, radiusY: 11.0 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.left, y: rect.bottom },
            top_col,
            bot_col,
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(d2d, rect, 11.0, if hov { 0.34 } else { 0.22 }, 0.08, 0.12, 0.9);
        draw_text_center(gfx, d2d, label, rect, 12.3, weight_semibold(), fg_col);
        self.hits.push(HitItem { rect, action });
    }

    /// Refined dark frosted-glass utility pill with optional colored accent indicator dot
    pub(super) fn draw_glass_utility_pill(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        dot_rgb: Option<[u8; 3]>,
        label: &str,
        action: ControlAction,
    ) {
        let hov = self.is_hovered(rect);
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 10.5, radiusY: 10.5 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.left, y: rect.bottom },
            rgba(255, 255, 255, if hov { 0.12 } else { 0.072 }),
            rgba(255, 255, 255, if hov { 0.065 } else { 0.036 }),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(d2d, rect, 10.5, if hov { 0.30 } else { 0.18 }, 0.07, 0.10, 0.9);
        if let Some([dr, dg, db]) = dot_rgb {
            let cy = (rect.top + rect.bottom) * 0.5;
            if let Some(dot) = solid_brush(d2d, rgba(dr, dg, db, 0.96)) {
                unsafe {
                    d2d.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: rect.left + 18.0, y: cy }, radiusX: 4.0, radiusY: 4.0 },
                        &dot,
                    );
                }
            }
            draw_text_center(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: rect.left + 12.0, ..rect },
                12.0,
                weight_semibold(),
                rgba(255, 255, 255, 0.92),
            );
        } else {
            draw_text_center(gfx, d2d, label, rect, 12.0, weight_semibold(), rgba(255, 255, 255, 0.90));
        }
        self.hits.push(HitItem { rect, action });
    }

    /// Refined translucent dark-crimson glass destructive button (replaces flat solid red brick!)
    pub(super) fn draw_destructive_glass_pill(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        label: &str,
        action: ControlAction,
    ) {
        let hov = self.is_hovered(rect);
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: 11.5, radiusY: 11.5 };
        if let Some(bg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: rect.left, y: rect.top },
            D2D_POINT_2F { x: rect.left, y: rect.bottom },
            rgba(235, 58, 52, if hov { 0.36 } else { 0.18 }),
            rgba(182, 32, 30, if hov { 0.28 } else { 0.12 }),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if let Some(bd) = solid_brush(d2d, rgba(255, 92, 86, if hov { 0.72 } else { 0.42 })) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.0, None); }
        }
        draw_text_center(
            gfx,
            d2d,
            label,
            rect,
            12.2,
            weight_semibold(),
            rgba(255, 148, 144, if hov { 1.0 } else { 0.96 }),
        );
        self.hits.push(HitItem { rect, action });
    }

    pub(super) fn render_general(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let [ar, ag, ab] = cfg.accent_rgb();
        let mut y = self.draw_header(
            gfx,
            d2d,
            c,
            tr(lang, "General y Sistema · iOS 26", "General & System · iOS 26"),
            tr(lang, "Perfiles 1-clic, integración nativa con Windows, Alt+Tab en vivo y tema Liquid Glass 26", "1-click profiles, native Windows shell integration, Live DWM Alt+Tab & Liquid Glass 26"),
        );

        // 0. 1-Click Quick Profiles Bar (Gaming 0% | macOS 26 Completo | Minimal Zen | Centro de Control)
        y -= 10.0;
        let prof_w = (w - 24.0) / 4.0;
        let profs = [
            (0, Some([48, 209, 88]), tr(lang, "Gaming 0%", "Gaming 0%"), ControlAction::ApplyQuickProfile(0)),
            (1, Some([ar, ag, ab]), tr(lang, "macOS 26 Full", "macOS 26 Full"), ControlAction::ApplyQuickProfile(1)),
            (2, Some([162, 118, 255]), tr(lang, "Minimal Zen", "Minimal Zen"), ControlAction::ApplyQuickProfile(2)),
            (3, Some([56, 189, 248]), tr(lang, "Control Center", "Control Center"), ControlAction::OpenControlCenter),
        ];
        for (i, dot, lbl, act) in profs {
            let px = c.left + i as f32 * (prof_w + 8.0);
            self.draw_glass_utility_pill(
                gfx, d2d,
                D2D_RECT_F { left: px, top: y, right: px + prof_w, bottom: y + 32.0 },
                dot, lbl, act,
            );
        }
        y += 40.0;

        // Group 1: Windows Shell Integration (10 rows x 28.5px = 285px)
        self.draw_group_box(d2d, c.left, y, w, 285.0);
        let mut gy = y;
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([56, 172, 255], "▭"),
            tr(lang, "Ocultar barra de tareas de Windows", "Hide Windows Taskbar"),
            "Ctrl + Alt + T",
            true,
            cfg.hide_taskbar, ControlAction::ToggleHideTaskbar, false,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([94, 152, 255], "❖"),
            tr(lang, "Menú Inicio macOS 26 Launchpad", "macOS 26 Launchpad Start Menu"),
            tr(lang, "Tecla Win", "Win Key"),
            true,
            cfg.macos_start_menu, ControlAction::ToggleMacStartMenu, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([74, 212, 198], "⇄"),
            tr(lang, "Alt + Tab estilo macOS 26 Liquid Glass", "macOS 26 Liquid Glass Alt + Tab"),
            "Alt + Tab",
            true,
            cfg.macos_alt_tab, ControlAction::ToggleMacAltTab, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([112, 178, 255], "▣"),
            tr(lang, "Alt + Tab: Vista previa de ventanas en vivo", "Alt + Tab: Live GPU Window Previews"),
            "DWM GPU",
            false,
            cfg.alttab_live_previews, ControlAction::ToggleAltTabLivePreviews, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([255, 118, 92], "SF_GAMEPAD"),
            tr(lang, "Bloquear tecla Win en juegos (Modo Juego)", "Block Win key in fullscreen games"),
            tr(lang, "Sin salir del juego", "Stay in game"),
            false,
            cfg.block_win_key_in_games, ControlAction::ToggleBlockWinInGames, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([210, 118, 255], "☰"),
            tr(lang, "Clic derecho macOS 26 Liquid Glass", "macOS 26 Liquid Glass Context Menu"),
            tr(lang, "Shift+Clic: Windows", "Shift+Click: Windows"),
            false,
            cfg.custom_desktop_menu, ControlAction::ToggleCustomDesktopMenu, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([180, 120, 255], "⊞"),
            tr(lang, "Iconos de escritorio estilo macOS", "macOS Desktop Icons"),
            tr(lang, "Arrastre · evitan widgets", "Marquee · avoid widgets"),
            false,
            cfg.macos_desktop_icons, ControlAction::ToggleMacDesktopIcons, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([64, 212, 244], "↖"),
            tr(lang, "Cursor macOS Sequoia", "macOS Sequoia Cursor"),
            tr(lang, "Hardware nativo · 0% CPU", "Native hardware · 0% CPU"),
            false,
            cfg.macos_cursor, ControlAction::ToggleMacosCursor, true,
        );
        gy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([52, 214, 108], "▸"),
            tr(lang, "Iniciar automáticamente con Windows", "Start automatically with Windows"),
            "",
            false,
            cfg.start_with_windows, ControlAction::ToggleStartWithWindows, true,
        );
        let _ = self.draw_studio_toggle_row(
            gfx, d2d, c.left, gy, w,
            ([255, 172, 54], "◰"),
            tr(lang, "Esquinas activas macOS", "macOS Hot Corners"),
            "Hot Corners",
            false,
            cfg.hot_corners_enabled, ControlAction::ToggleHotCorners, true,
        );
        y += 293.0;

        // Group 2: Language + Accent Orbs + Live macOS Cursor Size Slider (120px)
        self.draw_group_box(d2d, c.left, y, w, 120.0);
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Idioma de la interfaz", "Interface Language"),
            D2D_RECT_F { left: c.left + 16.0, top: y, right: c.left + 260.0, bottom: y + 36.0 },
            12.8,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        self.draw_segmented_control(
            gfx,
            d2d,
            D2D_RECT_F { left: c.right - 196.0, top: y + 4.0, right: c.right - 14.0, bottom: y + 32.0 },
            &[
                ("Español", lang == Language::Es, ControlAction::SetLang(Language::Es)),
                ("English", lang == Language::En, ControlAction::SetLang(Language::En)),
            ],
            [ar, ag, ab],
        );
        self.draw_row_divider(d2d, c.left, y + 36.0, w);
        let ay = y + 36.0;
        draw_text_left(
            gfx,
            d2d,
            tr(lang, "Color de acento global", "System Accent Color"),
            D2D_RECT_F { left: c.left + 16.0, top: ay, right: c.left + 210.0, bottom: ay + 38.0 },
            12.8,
            weight_medium(),
            rgba(255, 255, 255, 0.92),
        );
        let themes = AccentTheme::all();
        let sw_r = 10.6f32;
        for (i, &th) in themes.iter().enumerate() {
            let cx = c.right - 26.0 - (themes.len() - 1 - i) as f32 * 35.0;
            let cy = ay + 19.0;
            let [tr_, tg_, tb_] = th.rgb(cfg.wallpaper_accent_rgb);
            let sr = D2D_RECT_F { left: cx - 14.0, top: cy - 14.0, right: cx + 14.0, bottom: cy + 14.0 };
            let active_th = cfg.accent_theme == th;
            if active_th {
                draw_soft_glow_ellipse(d2d, cx, cy, 17.0, 17.0, tr_, tg_, tb_, 0.36);
            }
            if th == AccentTheme::MatchWallpaper {
                draw_rainbow_swatch_wheel(d2d, cx, cy, sw_r);
            } else if let Some(sb) = linear_gradient_brush(
                d2d,
                D2D_POINT_2F { x: cx - sw_r, y: cy - sw_r },
                D2D_POINT_2F { x: cx + sw_r, y: cy + sw_r },
                rgba(tr_.saturating_add(36), tg_.saturating_add(36), tb_.saturating_add(36), 1.0),
                rgba(tr_, tg_, tb_, 0.98),
            ) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: sw_r, radiusY: sw_r }, &sb); }
            }
            if let Some(sp) = solid_brush(d2d, rgba(255, 255, 255, 0.32)) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx - 3.4, y: cy - 3.6 }, radiusX: 2.8, radiusY: 1.8 }, &sp); }
            }
            if active_th {
                if let Some(wb) = solid_brush(d2d, rgba(255, 255, 255, 0.98)) {
                    unsafe { d2d.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: sw_r + 3.0, radiusY: sw_r + 3.0 }, &wb, 1.7, None); }
                }
            }
            self.hits.push(HitItem { rect: sr, action: ControlAction::SetAccentTheme(th) });
        }
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, y + 74.0, w,
            tr(lang, "Tamaño del cursor macOS", "macOS Cursor Size"),
            &format!("{:.0}%", cfg.cursor_scale.clamp(0.60, 1.35) * 100.0),
            (cfg.cursor_scale.clamp(0.60, 1.35) - 0.60) / (1.35 - 0.60),
            SliderKind::CursorScale,
            rgba(ar, ag, ab, 0.96),
            true,
        );
        y += 128.0;

        // Group 3: Global Shortcuts Reference Card (106px)
        self.draw_group_box(d2d, c.left, y, w, 106.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "ATAJOS GLOBALES DE TECLADO", "GLOBAL KEYBOARD SHORTCUTS"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 6.0, right: c.right - 16.0, bottom: y + 19.0 },
            9.2, weight_bold(), rgba(255, 255, 255, 0.42),
        );
        let shortcuts = [
            ("Alt + Space", tr(lang, "Spotlight / «> siri» / :emoji", "Spotlight / «> siri» / :emoji")),
            ("Ctrl + Alt + M", tr(lang, "Mission Control (Exposé GPU)", "Mission Control (GPU Exposé)")),
            ("Ctrl + Alt + N", tr(lang, "Centro de Control iOS 26", "iOS 26 Control Center")),
            ("Ctrl+Alt+Space", tr(lang, "Asistente por voz «Oye Siri»", "«Hey Siri» Voice Assistant")),
            ("Alt + Tab", tr(lang, "Cambiar apps con Vista en Vivo", "Live GPU Preview Switcher")),
            ("Ctrl + Alt + L", tr(lang, "Bloqueo iPhone · ←→↑↓ Encajar", "Lock Windows · ←→↑↓ Snap")),
        ];
        let col_w = (w - 32.0) * 0.5;
        for (i, (key, desc)) in shortcuts.iter().enumerate() {
            let sx = c.left + 16.0 + (i % 2) as f32 * col_w;
            let sy = y + 22.0 + (i / 2) as f32 * 26.0;
            let kr = D2D_RECT_F { left: sx, top: sy, right: sx + 106.0, bottom: sy + 19.5 };
            self.draw_keycap(gfx, d2d, kr, key);
            draw_text_left(
                gfx, d2d, desc,
                D2D_RECT_F { left: kr.right + 10.0, top: sy, right: sx + col_w - 6.0, bottom: sy + 19.5 },
                10.6, weight_normal(), rgba(255, 255, 255, 0.68),
            );
        }

        // Studio Utility Strip: 5 Uniform Frosted Glass Pills + Safe 2-Click Factory Reset!
        let uy = c.bottom - 82.0;
        let ugap = 6.0;
        let ubw = (w - ugap * 4.0) / 5.0;
        let reset_armed = self
            .reset_confirm_until
            .map(|t| Instant::now() < t)
            .unwrap_or(false);
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: uy, right: c.left + ubw, bottom: uy + 33.0 },
            None,
            tr(lang, "↗ Exportar", "↗ Export"),
            ControlAction::ExportConfig,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + (ubw + ugap), top: uy, right: c.left + ubw * 2.0 + ugap, bottom: uy + 33.0 },
            None,
            tr(lang, "↙ Importar", "↙ Import"),
            ControlAction::ImportConfig,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + (ubw + ugap) * 2.0, top: uy, right: c.left + ubw * 3.0 + ugap * 2.0, bottom: uy + 33.0 },
            Some(if cfg.clipboard_history_enabled { [48, 209, 88] } else { [142, 150, 168] }),
            if cfg.clipboard_history_enabled {
                tr(lang, "Historial: ON", "Clipboard: ON")
            } else {
                tr(lang, "Historial: OFF", "Clipboard: OFF")
            },
            ControlAction::ToggleClipboardHistory,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + (ubw + ugap) * 3.0, top: uy, right: c.left + ubw * 4.0 + ugap * 3.0, bottom: uy + 33.0 },
            Some([255, 84, 128]),
            tr(lang, "Cuentagotas", "Color Picker"),
            ControlAction::StartColorPicker,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.right - ubw, top: uy, right: c.right, bottom: uy + 33.0 },
            if reset_armed { Some([255, 69, 58]) } else { Some([255, 159, 10]) },
            if reset_armed {
                tr(lang, "¿Confirmar?", "Confirm?")
            } else {
                tr(lang, "↺ Fábrica", "↺ Defaults")
            },
            ControlAction::ResetAllDefaults,
        );

        // Bottom Studio Primary Action Dock: Refined Crimson Destructive Glass | Quick Lock | Accent Spotlight CTA
        let by = c.bottom - 39.0;
        let left_w = 224.0;
        let mid_w = 184.0;
        let right_w = w - left_w - mid_w - 20.0;
        self.draw_destructive_glass_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: by, right: c.left + left_w, bottom: c.bottom },
            tr(lang, "⏻ Salir y restaurar Windows", "⏻ Quit & Restore Windows"),
            ControlAction::QuitAndRestore,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + left_w + 10.0, top: by, right: c.left + left_w + 10.0 + mid_w, bottom: c.bottom },
            Some([ar, ag, ab]),
            tr(lang, "Bloquear PC (L)", "Lock Screen (L)"),
            ControlAction::TriggerLockNow,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - right_w, top: by, right: c.right, bottom: c.bottom },
            tr(lang, "⌘ Spotlight  (Alt+Space)", "⌘ Spotlight  (Alt+Space)"),
            rgba(ar, ag, ab, 0.92),
            accent_contrast_fg([ar, ag, ab]),
            ControlAction::OpenSpotlight,
        );
    }

    pub(super) fn render_dock_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let mut y = self.draw_header(
            gfx, d2d, c,
            "Fluid Dock",
            tr(lang, "Auto-ocultado inteligente, tamaño, magnificación a 240 FPS y temas de iconos", "Smart window dodging, 240 FPS magnification and icon tint themes"),
        );

        // Group 1: Behavior toggles (11 compact rows * 29.6px = 326px — multi-monitor aware!)
        self.draw_group_box(d2d, c.left, y, w, 326.0);
        let mut gy = y;
        let rows_dock: [(&str, bool, ControlAction); 11] = [
            (tr(lang, "Mostrar Fluid Dock inferior", "Show Bottom Fluid Dock"), cfg.show_dock, ControlAction::ToggleShowDock),
            (tr(lang, "Seguir ratón a otros monitores (borde inferior)", "Follow cursor across monitors (bottom edge)"), cfg.dock_follow_cursor, ControlAction::ToggleDockFollowCursor),
            (tr(lang, "Vista previa GPU al pasar el ratón por apps abiertas", "Live GPU Window Previews on Dock icon hover"), cfg.dock_hover_previews, ControlAction::ToggleDockHoverPreviews),
            (tr(lang, "Cápsula inferior derecha (Control Center, ^ procesos y reloj)", "Bottom-right Status Capsule (Control Center, ^ apps & clock)"), cfg.show_tray_capsule, ControlAction::ToggleTrayCapsule),
            (tr(lang, "Ocultar al maximizar o solapar ventanas (no tapa texto)", "Auto-dodge maximized & overlapping windows"), cfg.dock_dodge_windows, ControlAction::ToggleDodgeWindows),
            (tr(lang, "Ocultar siempre (aparece al tocar borde inferior)", "Always auto-hide (reveal on bottom edge)"), cfg.dock_always_auto_hide, ControlAction::ToggleAlwaysAutoHide),
            (tr(lang, "Sincronizar apps fijadas de Windows", "Sync Windows Taskbar pinned apps"), cfg.dock_sync_taskbar_pins, ControlAction::ToggleSyncPins),
            (tr(lang, "Botón Spotlight (Alt+Space) en el Dock", "Show Spotlight Launcher button in Dock"), cfg.dock_show_spotlight, ControlAction::ToggleDockSpotlight),
            (tr(lang, "Stack flotante de Descargas macOS en el Dock", "Show macOS Downloads Stack popup in Dock"), cfg.dock_show_downloads, ControlAction::ToggleDockDownloads),
            (tr(lang, "Papelera macOS en vivo en el Dock", "Show live macOS Trash bin in Dock"), cfg.dock_show_trash, ControlAction::ToggleDockTrash),
            (tr(lang, "Iconos estilo macOS / iOS para TODAS las apps instaladas", "Universal macOS / iOS icons for ALL installed apps"), cfg.macos_app_icons, ControlAction::ToggleMacAppIcons),
        ];
        for (i, (lbl, checked, act)) in rows_dock.into_iter().enumerate() {
            let rh = 29.6;
            if i > 0 {
                self.draw_row_divider(d2d, c.left, gy, w);
            }
            let row = D2D_RECT_F { left: c.left, top: gy, right: c.left + w, bottom: gy + rh };
            if self.is_hovered(row) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.038)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 10.0, radiusY: 10.0 }, &hb); }
                }
            }
            draw_text_left(
                gfx, d2d, lbl,
                D2D_RECT_F { left: c.left + 16.0, top: gy, right: c.left + w - 72.0, bottom: gy + rh },
                12.6, weight_medium(), rgba(255, 255, 255, 0.92),
            );
            self.draw_ios_switch(d2d, c.left + w - 14.0, gy + rh * 0.5, checked);
            self.hits.push(HitItem { rect: row, action: act });
            gy += rh;
        }
        y += 338.0;

        // Group 2: Size & Magnification Sliders (92px)
        self.draw_group_box(d2d, c.left, y, w, 92.0);
        let [ar, ag, ab] = cfg.accent_rgb();
        let acc = rgba(ar, ag, ab, 0.96);
        let mut sy = y;
        sy = self.draw_slider_in_group(
            gfx, d2d, c.left, sy, w,
            tr(lang, "Tamaño de iconos", "Icon size"),
            &format!("{:.0} px", cfg.dock_icon_size),
            (cfg.dock_icon_size - 34.0) / (64.0 - 34.0),
            SliderKind::DockIconSize,
            acc,
            false,
        );
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, sy, w,
            tr(lang, "Magnificación al pasar el ratón", "Hover magnification"),
            &format!("{:.2}×", cfg.dock_magnification),
            (cfg.dock_magnification - 1.0) / (1.75 - 1.0),
            SliderKind::DockMag,
            acc,
            true,
        );
        y += 104.0;

        // Dock Glass Material Segmented Control (3-way Apple recessed pill)
        draw_text_left(
            gfx, d2d,
            tr(lang, "MATERIAL DEL DOCK", "DOCK GLASS MATERIAL"),
            D2D_RECT_F { left: c.left + 4.0, top: y, right: c.left + 170.0, bottom: y + 34.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let [ar, ag, ab] = cfg.accent_rgb();
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 174.0, top: y, right: c.right, bottom: y + 34.0 },
            &[
                ("Liquid Glass", cfg.dock_material == DockMaterial::LiquidGlass, ControlAction::SetDockMaterial(DockMaterial::LiquidGlass)),
                ("Obsidian OLED", cfg.dock_material == DockMaterial::Obsidian, ControlAction::SetDockMaterial(DockMaterial::Obsidian)),
                ("Frost Light", cfg.dock_material == DockMaterial::FrostLight, ControlAction::SetDockMaterial(DockMaterial::FrostLight)),
            ],
            [ar, ag, ab],
        );
        y += 46.0;

        // Icon Tint Swatches
        draw_text_left(
            gfx, d2d,
            tr(lang, "TEMA DE COLOR DE ICONOS", "ICON TINT THEME"),
            D2D_RECT_F { left: c.left + 4.0, top: y, right: c.right, bottom: y + 18.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        y += 24.0;
        let tints = IconTint::all();
        let sw_w = (w - (tints.len() as f32 - 1.0) * 8.0) / tints.len() as f32;
        for (i, &tint) in tints.iter().enumerate() {
            let r = D2D_RECT_F {
                left: c.left + i as f32 * (sw_w + 8.0),
                top: y,
                right: c.left + i as f32 * (sw_w + 8.0) + sw_w,
                bottom: y + 36.0,
            };
            let bg = match tint.tint_rgb(cfg.wallpaper_accent_rgb) {
                None => rgba(255, 255, 255, 0.14),
                Some([rr, gg, bb]) => rgba(rr, gg, bb, 0.94),
            };
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 10.0, radiusY: 10.0 };
            if let Some(b) = solid_brush(d2d, bg) {
                unsafe { d2d.FillRoundedRectangle(&rr, &b); }
            }
            if cfg.icon_tint == tint {
                if let Some(bd) = solid_brush(d2d, rgba(255, 255, 255, 0.98)) {
                    unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 2.2, None); }
                }
            }
            let lbl = match tint {
                IconTint::Original => "Orig",
                IconTint::MatchWallpaper => "Auto",
                _ => "",
            };
            if !lbl.is_empty() {
                draw_text_center(gfx, d2d, lbl, r, 11.0, weight_bold(), rgba(255, 255, 255, 0.96));
            }
            self.hits.push(HitItem { rect: r, action: ControlAction::SetIconTint(tint) });
        }

        // Bottom Dock Studio Actions: Pin App | Snap Zones Toggle | Desktop Icon Size (S/M/L)
        let [ar, ag, ab] = cfg.accent_rgb();
        let by = c.bottom - 38.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: by, right: c.left + 224.0, bottom: c.bottom },
            tr(lang, "+ Anclar aplicación (.exe / .lnk)", "+ Pin application (.exe / .lnk)"),
            rgba(ar, ag, ab, 0.90),
            accent_contrast_fg([ar, ag, ab]),
            ControlAction::AddCustomApp,
        );
        self.draw_glass_utility_pill(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 234.0, top: by, right: c.left + 448.0, bottom: c.bottom },
            Some(if cfg.snap_zones_enabled { [48, 209, 88] } else { [142, 150, 168] }),
            if cfg.snap_zones_enabled {
                tr(lang, "Zonas Snap Arriba: ON", "Top Snap Zones: ON")
            } else {
                tr(lang, "Zonas Snap Arriba: OFF", "Top Snap Zones: OFF")
            },
            ControlAction::ToggleSnapZones,
        );
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 166.0, top: by + 2.0, right: c.right, bottom: c.bottom - 2.0 },
            &[
                ("S", cfg.desktop_icon_scale < 0.92, ControlAction::SetDesktopIconScale(0.84)),
                ("M", (cfg.desktop_icon_scale - 1.0).abs() <= 0.08, ControlAction::SetDesktopIconScale(1.0)),
                ("L", cfg.desktop_icon_scale > 1.08, ControlAction::SetDesktopIconScale(1.20)),
            ],
            [ar, ag, ab],
        );
    }

    pub(super) fn render_island_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let mut y = self.draw_header(
            gfx, d2d, c,
            tr(lang, "Isla Dinámica y «Oye Siri»", "Dynamic Island & «Hey Siri»"),
            tr(lang, "Música SMTC, mezclador WASAPI por app, temporizador y asistente local por voz", "SMTC media, per-app WASAPI mixer, timer & offline voice assistant"),
        );

        // Group 1: Island + Multi-Monitor Tahoe Menu Bar + Live Studio Chips + OSD + Margin Slider (9*22.5 + 42 = 244.5px)
        y -= 10.0;
        self.draw_group_box(d2d, c.left, y, w, 245.0);
        let mut gy = y;
        let island_rows: [(&str, bool, ControlAction); 9] = [
            (tr(lang, "Mostrar Isla Dinámica superior (Estante archivos + Mixer)", "Show Top Dynamic Island (File Shelf + Mixer)"), cfg.show_island, ControlAction::ToggleShowIsland),
            (tr(lang, "Esquivar pestañas de ventanas maximizadas (revela arriba)", "Auto-dodge maximized window tabs (reveal at top edge)"), cfg.island_dodge_windows, ControlAction::ToggleIslandDodge),
            (tr(lang, "Barra superior macOS Tahoe (auto-oculta en pantalla completa)", "macOS Tahoe Top Menu Bar (auto-hides in fullscreen)"), cfg.show_menu_bar, ControlAction::ToggleShowMenuBar),
            (tr(lang, "Barra superior macOS en TODOS los monitores", "Show macOS Menu Bar on ALL monitors"), cfg.menu_bar_all_monitors, ControlAction::ToggleMenuBarAllMonitors),
            (tr(lang, "Chips en vivo en Barra (Música · Clima · CPU/GPU · Mic)", "Live Menu Bar Chips (Now Playing · Weather · CPU/GPU · Mic)"), cfg.menu_bar_show_live_chips, ControlAction::ToggleMenuBarLiveChips),
            (tr(lang, "OSD Liquid Glass (Bloq Mayús, Modo Juego y Enfoque)", "Liquid Glass OSD HUD (Caps Lock, Game Mode & Focus)"), cfg.show_osd_hud, ControlAction::ToggleShowOsdHud),
            (tr(lang, "Expandir Isla automáticamente al pasar el ratón", "Auto-expand Island on hover"), cfg.island_expand_on_hover, ControlAction::ToggleIslandHover),
            (tr(lang, "Subir / bajar volumen con la rueda sobre la Isla", "Scroll mouse wheel over Island for Master Volume"), cfg.island_scroll_volume, ControlAction::ToggleIslandScrollVol),
            (tr(lang, "Avisos en vivo al conectar / desconectar cargador", "Show live charging / battery status alerts"), cfg.island_show_charging_alerts, ControlAction::ToggleIslandCharging),
        ];
        for (i, (lbl, checked, act)) in island_rows.into_iter().enumerate() {
            let rh = 22.5;
            if i > 0 {
                self.draw_row_divider(d2d, c.left, gy, w);
            }
            let row = D2D_RECT_F { left: c.left, top: gy, right: c.left + w, bottom: gy + rh };
            if self.is_hovered(row) {
                if let Some(hb) = solid_brush(d2d, rgba(255, 255, 255, 0.038)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 10.0, radiusY: 10.0 }, &hb); }
                }
            }
            draw_text_left(
                gfx, d2d, lbl,
                D2D_RECT_F { left: c.left + 16.0, top: gy, right: c.left + w - 72.0, bottom: gy + rh },
                11.8, weight_medium(), rgba(255, 255, 255, 0.92),
            );
            self.draw_ios_switch(d2d, c.left + w - 14.0, gy + rh * 0.5, checked);
            self.hits.push(HitItem { rect: row, action: act });
            gy += rh;
        }
        let [ar, ag, ab] = cfg.accent_rgb();
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, gy, w,
            tr(lang, "Separación desde el borde superior", "Top screen margin"),
            &format!("{} px", cfg.island_top_margin),
            (cfg.island_top_margin as f32 - 4.0) / 24.0,
            SliderKind::IslandMargin,
            rgba(ar, ag, ab, 0.96),
            true,
        );
        y += 251.0;

        // Group 2: «Oye Siri» V3 Anti-Noise Voice Assistant Card (166px)
        self.draw_group_box(d2d, c.left, y, w, 166.0);
        let mut sy = y;
        sy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, sy, w,
            ([176, 98, 255], "SF_SPARKLE"),
            tr(lang, "Asistente «Oye Siri» (local · sin internet)", "«Hey Siri» Voice Assistant (offline)"),
            "Ctrl+Alt+Space",
            true,
            cfg.siri_enabled,
            ControlAction::ToggleSiriEnabled,
            false,
        );
        sy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, sy, w,
            ([48, 209, 88], "SF_MIC"),
            tr(lang, "Escucha manos libres «Oye Siri» (filtro anti-ruido V3)", "Hands-free «Hey Siri» wake word (anti-noise V3)"),
            tr(lang, "0 falsas alarmas", "0 false wakes"),
            false,
            cfg.siri_wake_word,
            ControlAction::ToggleSiriWakeWord,
            true,
        );
        sy = self.draw_studio_toggle_row(
            gfx, d2d, c.left, sy, w,
            ([56, 198, 248], "SF_SPK"),
            tr(lang, "Responder hablando en voz alta", "Speak replies aloud (Windows TTS)"),
            "Helena / Zira",
            false,
            cfg.siri_voice_reply,
            ControlAction::ToggleSiriVoiceReply,
            true,
        );
        self.draw_row_divider(d2d, c.left, sy, w);
        draw_text_left(
            gfx, d2d,
            tr(lang, "Sensibilidad «Oye Siri»", "Wake Sensitivity"),
            D2D_RECT_F { left: c.left + 16.0, top: sy, right: c.left + 210.0, bottom: sy + 38.0 },
            12.4, weight_medium(), rgba(255, 255, 255, 0.90),
        );
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 314.0, top: sy + 5.0, right: c.right - 14.0, bottom: sy + 33.0 },
            &[
                (tr(lang, "Estricto", "Strict"), cfg.siri_sensitivity == 0, ControlAction::SetSiriSensitivity(0)),
                (tr(lang, "Equilibrado", "Balanced"), cfg.siri_sensitivity == 1, ControlAction::SetSiriSensitivity(1)),
                (tr(lang, "Sensible", "Sensitive"), cfg.siri_sensitivity == 2, ControlAction::SetSiriSensitivity(2)),
            ],
            [ar, ag, ab],
        );
        sy += 38.0;
        self.draw_row_divider(d2d, c.left, sy, w);
        draw_text_left(
            gfx, d2d,
            tr(lang, "Di: «abre Spotify», «baja el volumen de Discord», «siguiente canción»", "Say: «open Spotify», «turn down Discord», «next song»"),
            D2D_RECT_F { left: c.left + 16.0, top: sy, right: c.right - 166.0, bottom: sy + 40.0 },
            10.8, weight_normal(), rgba(255, 255, 255, 0.54),
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 156.0, top: sy + 6.0, right: c.right - 14.0, bottom: sy + 34.0 },
            tr(lang, "✦ Probar Siri", "✦ Test Siri"),
            rgba(164, 86, 255, 0.90),
            rgba(255, 255, 255, 0.99),
            ControlAction::TriggerSiriNow,
        );
        y += 172.0;

        // Group 3: Quick Timer Launcher Card (68px)
        self.draw_group_box(d2d, c.left, y, w, 68.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "LANZAR TEMPORIZADOR RÁPIDO EN LA ISLA", "LAUNCH QUICK TIMER ON ISLAND"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 6.0, right: c.right - 16.0, bottom: y + 20.0 },
            9.5, weight_bold(), rgba(255, 168, 52, 0.90),
        );
        let presets = [5u64, 10, 25, 45];
        let bw = (w - 32.0 - 24.0) / 4.0;
        for (i, &m) in presets.iter().enumerate() {
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F {
                    left: c.left + 16.0 + i as f32 * (bw + 8.0),
                    top: y + 26.0,
                    right: c.left + 16.0 + i as f32 * (bw + 8.0) + bw,
                    bottom: y + 58.0,
                },
                &format!("{} min", m),
                rgba(255, 159, 10, 0.22),
                rgba(255, 184, 76, 0.98),
                ControlAction::StartTimer(m),
            );
        }
        y += 74.0;

        // Group 4: Configurable 4-Corner macOS Hot Corners Studio (128px)
        self.draw_group_box(d2d, c.left, y, w, 128.0);
        draw_text_left(
            gfx, d2d,
            tr(lang, "ESQUINAS ACTIVAS macOS (HOT CORNERS) · CLIC PARA CAMBIAR", "macOS HOT CORNERS STUDIO · CLICK TO CYCLE"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 8.0, right: c.right - 120.0, bottom: y + 24.0 },
            9.5, weight_bold(), rgba(255, 255, 255, 0.50),
        );
        let hc_state_r = D2D_RECT_F { left: c.right - 112.0, top: y + 6.0, right: c.right - 14.0, bottom: y + 26.0 };
        self.draw_button(
            gfx, d2d,
            hc_state_r,
            if cfg.hot_corners_enabled { tr(lang, "Activas: ON", "Active: ON") } else { tr(lang, "Activas: OFF", "Active: OFF") },
            if cfg.hot_corners_enabled { rgba(48, 209, 88, 0.28) } else { rgba(255, 255, 255, 0.08) },
            if cfg.hot_corners_enabled { rgba(164, 255, 192, 0.98) } else { rgba(255, 255, 255, 0.65) },
            ControlAction::ToggleHotCorners,
        );
        let corners = [
            (0u8, "↖", tr(lang, "Superior Izquierda", "Top Left"), cfg.hot_corner_tl),
            (1u8, "↗", tr(lang, "Superior Derecha", "Top Right"), cfg.hot_corner_tr),
            (2u8, "↙", tr(lang, "Inferior Izquierda", "Bottom Left"), cfg.hot_corner_bl),
            (3u8, "↘", tr(lang, "Inferior Derecha", "Bottom Right"), cfg.hot_corner_br),
        ];
        let cw = (w - 32.0 - 10.0) * 0.5;
        let ch = 42.0;
        for (idx, (cid, arrow, pos_lbl, act)) in corners.iter().enumerate() {
            let col = (idx % 2) as f32;
            let row = (idx / 2) as f32;
            let cr = D2D_RECT_F {
                left: c.left + 16.0 + col * (cw + 10.0),
                top: y + 34.0 + row * (ch + 8.0),
                right: c.left + 16.0 + col * (cw + 10.0) + cw,
                bottom: y + 34.0 + row * (ch + 8.0) + ch,
            };
            let hov = self.is_hovered(cr);
            let is_on = *act != crate::config::HotCornerAction::None && cfg.hot_corners_enabled;
            let bg_c = if hov {
                rgba(ar, ag, ab, 0.26)
            } else if is_on {
                rgba(255, 255, 255, 0.085)
            } else {
                rgba(255, 255, 255, 0.04)
            };
            let rr = D2D1_ROUNDED_RECT { rect: cr, radiusX: 10.0, radiusY: 10.0 };
            if let Some(bg) = solid_brush(d2d, bg_c) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            if is_on || hov {
                draw_liquid_glass_rim(d2d, cr, 10.0, if hov { 0.34 } else { 0.18 }, 0.08, 0.12, 0.9);
            }
            let badge = D2D_RECT_F { left: cr.left + 8.0, top: cr.top + 9.0, right: cr.left + 32.0, bottom: cr.bottom - 9.0 };
            if let Some(bb) = solid_brush(d2d, if is_on { rgba(ar, ag, ab, 0.30) } else { rgba(255, 255, 255, 0.08) }) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge, radiusX: 7.0, radiusY: 7.0 }, &bb); }
            }
            draw_text_center(gfx, d2d, arrow, badge, 12.0, weight_bold(), if is_on { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.54) });
            draw_text_left(
                gfx, d2d, pos_lbl,
                D2D_RECT_F { left: badge.right + 9.0, top: cr.top + 4.0, right: cr.right - 10.0, bottom: cr.top + 19.0 },
                9.8, weight_medium(), rgba(255, 255, 255, 0.50),
            );
            draw_text_left(
                gfx, d2d, act.label(lang),
                D2D_RECT_F { left: badge.right + 9.0, top: cr.top + 18.0, right: cr.right - 10.0, bottom: cr.bottom - 3.0 },
                12.0, weight_semibold(),
                if is_on { rgba(255, 255, 255, 0.96) } else { rgba(255, 255, 255, 0.58) },
            );
            self.hits.push(HitItem { rect: cr, action: ControlAction::CycleHotCorner(*cid) });
        }
    }

    pub(super) fn render_widgets_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let mut y = self.draw_header(
            gfx, d2d, c,
            tr(lang, "Widgets estilo iPhone (iOS 26)", "iPhone Desktop Widgets (iOS 26)"),
            tr(lang, "13 widgets S, M y L (incl. Gaming Hub Ping/CPU) · Arrastra libremente entre TODAS tus pantallas", "13 S, M & L widgets (incl. Gaming Hub Ping/CPU) · Drag freely across ALL connected monitors"),
        );

        // Top master toggle + 3-way style segmented control in one sleek group (40 + 48 = 88px)
        self.draw_group_box(d2d, c.left, y, w, 88.0);
        let gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, y, w,
            tr(lang, "Mostrar Widgets en el escritorio  (Ctrl+Alt+W)", "Show Desktop Widgets  (Ctrl+Alt+W)"),
            "",
            cfg.show_widgets,
            ControlAction::ToggleShowWidgets,
            false,
        );
        self.draw_row_divider(d2d, c.left, gy, w);
        draw_text_left(
            gfx, d2d,
            tr(lang, "Apariencia", "Card theme"),
            D2D_RECT_F { left: c.left + 16.0, top: gy, right: c.left + 135.0, bottom: gy + 48.0 },
            13.0, weight_medium(), rgba(255, 255, 255, 0.90),
        );
        // Compact °C / °F + Opacity + Lock Widgets pills right next to theme pills
        let [ar, ag, ab] = cfg.accent_rgb();
        let unit_r = D2D_RECT_F { left: c.left + 106.0, top: gy + 9.0, right: c.left + 150.0, bottom: gy + 39.0 };
        self.draw_button(
            gfx, d2d,
            unit_r,
            if cfg.use_fahrenheit { "°F" } else { "°C" },
            rgba(ar, ag, ab, 0.22),
            rgba(255, 255, 255, 0.96),
            ControlAction::ToggleFahrenheit,
        );
        let op_pct = (cfg.widget_opacity.clamp(0.55, 1.0) * 100.0).round() as u32;
        let op_r = D2D_RECT_F { left: c.left + 156.0, top: gy + 9.0, right: c.left + 236.0, bottom: gy + 39.0 };
        self.draw_button(
            gfx, d2d,
            op_r,
            &format!("{}%", op_pct),
            rgba(255, 255, 255, 0.09),
            rgba(255, 255, 255, 0.94),
            ControlAction::CycleWidgetOpacity,
        );
        let lk_r = D2D_RECT_F { left: c.left + 242.0, top: gy + 9.0, right: c.left + 324.0, bottom: gy + 39.0 };
        self.draw_button(
            gfx, d2d,
            lk_r,
            if cfg.widgets_locked { tr(lang, "Fijos", "Locked") } else { tr(lang, "Libres", "Unlocked") },
            if cfg.widgets_locked { rgba(255, 159, 10, 0.34) } else { rgba(255, 255, 255, 0.08) },
            rgba(255, 255, 255, 0.95),
            ControlAction::ToggleWidgetsLocked,
        );
        self.draw_segmented_control(
            gfx, d2d,
            D2D_RECT_F { left: c.right - 332.0, top: gy + 8.0, right: c.right - 14.0, bottom: gy + 40.0 },
            &[
                ("Clear 26", cfg.widget_style == WidgetStyle::LiquidClear, ControlAction::SetWidgetStyle(WidgetStyle::LiquidClear)),
                ("Glass", cfg.widget_style == WidgetStyle::Glass, ControlAction::SetWidgetStyle(WidgetStyle::Glass)),
                (tr(lang, "Oscuro", "Dark"), cfg.widget_style == WidgetStyle::Dark, ControlAction::SetWidgetStyle(WidgetStyle::Dark)),
                (tr(lang, "Claro", "Light"), cfg.widget_style == WidgetStyle::Light, ControlAction::SetWidgetStyle(WidgetStyle::Light)),
            ],
            [ar, ag, ab],
        );
        y += 100.0;

        // 13 Interactive iPhone iOS 26 Widget Cards (7 rows x 2 cols) with S | M | L Size Picker!
        let kinds = [
            (WidgetKind::Weather, tr(lang, "Clima Dinámico", "Dynamic Weather"), rgba(52, 148, 248, 1.0)),
            (WidgetKind::Calendar, tr(lang, "Calendario", "Calendar"), rgba(255, 69, 58, 1.0)),
            (WidgetKind::Stocks, tr(lang, "Bolsa / Acciones", "Stocks"), rgba(48, 209, 88, 1.0)),
            (WidgetKind::WorldClocks, tr(lang, "Relojes", "World Clocks"), rgba(255, 159, 10, 1.0)),
            (WidgetKind::Notes, tr(lang, "Notas Apple", "Apple Notes"), rgba(246, 192, 34, 1.0)),
            (WidgetKind::Reminders, tr(lang, "Recordatorios", "Reminders"), rgba(10, 132, 255, 1.0)),
            (WidgetKind::Timer, tr(lang, "Temporizador", "Timer"), rgba(255, 149, 0, 1.0)),
            (WidgetKind::Photos, tr(lang, "Fotos", "Photos"), rgba(191, 90, 242, 1.0)),
            (WidgetKind::SystemMonitor, tr(lang, "Monitor PC", "PC Monitor"), rgba(56, 189, 248, 1.0)),
            (WidgetKind::NowPlaying, tr(lang, "Música (Apple)", "Now Playing"), rgba(250, 88, 106, 1.0)),
            (WidgetKind::QuickLaunch, tr(lang, "Accesos Rápidos", "Quick Launch"), rgba(100, 210, 255, 1.0)),
            (WidgetKind::BatteryPower, tr(lang, "Batería / Discos", "Power & Drives"), rgba(52, 211, 126, 1.0)),
            (WidgetKind::GamingHub, tr(lang, "Gaming Hub (Ping)", "Gaming Hub (Ping)"), rgba(48, 209, 88, 1.0)),
        ];
        let col_w = (w - 12.0) * 0.5;
        let row_h = 30.0;
        let row_step = 34.0;
        for (i, &(kind, lbl, dot_c)) in kinds.iter().enumerate() {
            let cx = c.left + (i % 2) as f32 * (col_w + 12.0);
            let cy = y + (i / 2) as f32 * row_step;
            let place = cfg.widget_placement(kind);
            let enabled = place.enabled;
            let cur_sz = place.size;

            let row = D2D_RECT_F { left: cx, top: cy, right: cx + col_w, bottom: cy + row_h };
            let toggle_zone = D2D_RECT_F { left: cx, top: cy, right: cx + col_w - 86.0, bottom: cy + row_h };
            let hov_toggle = self.is_hovered(toggle_zone);

            let bg_c = if enabled {
                rgba(48, 209, 88, if hov_toggle { 0.19 } else { 0.12 })
            } else {
                rgba(255, 255, 255, if hov_toggle { 0.08 } else { 0.042 })
            };
            let rr = D2D1_ROUNDED_RECT { rect: row, radiusX: 10.0, radiusY: 10.0 };
            if let Some(bg) = solid_brush(d2d, bg_c) {
                unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
            }
            let bd_c = if enabled { rgba(48, 209, 88, 0.24) } else { rgba(255, 255, 255, 0.065) };
            if let Some(bd) = solid_brush(d2d, bd_c) {
                unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 0.9, None); }
            }

            // Status Dot (glowing filled when ON, muted ring when OFF)
            let dot_pt = D2D_POINT_2F { x: cx + 15.0, y: cy + row_h * 0.5 };
            if enabled {
                if let Some(db) = solid_brush(d2d, dot_c) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: dot_pt, radiusX: 4.5, radiusY: 4.5 }, &db);
                    }
                }
            } else if let Some(db) = solid_brush(d2d, rgba(255, 255, 255, 0.30)) {
                unsafe {
                    d2d.DrawEllipse(&D2D1_ELLIPSE { point: dot_pt, radiusX: 4.2, radiusY: 4.2 }, &db, 1.3, None);
                }
            }

            draw_text_left(
                gfx, d2d, lbl,
                D2D_RECT_F { left: cx + 27.0, top: cy, right: cx + col_w - 86.0, bottom: cy + row_h },
                12.2,
                if enabled { weight_semibold() } else { weight_medium() },
                if enabled { rgba(255, 255, 255, 0.96) } else { rgba(255, 255, 255, 0.52) },
            );
            self.hits.push(HitItem { rect: toggle_zone, action: ControlAction::ToggleWidgetKind(kind) });

            // S | M | L Segmented Size Pill Tray on right
            let tray = D2D_RECT_F {
                left: cx + col_w - 80.0,
                top: cy + 5.5,
                right: cx + col_w - 6.0,
                bottom: cy + row_h - 5.5,
            };
            if let Some(tb) = solid_brush(d2d, rgba(0, 0, 0, 0.32)) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tray, radiusX: 7.0, radiusY: 7.0 }, &tb);
                }
            }
            let sizes = [WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large];
            let seg_w = (tray.right - tray.left - 4.0) / 3.0;
            for (si, &sz) in sizes.iter().enumerate() {
                let slbl = sz.short_label();
                let sr = D2D_RECT_F {
                    left: tray.left + 2.0 + si as f32 * seg_w,
                    top: tray.top + 2.0,
                    right: tray.left + 2.0 + (si + 1) as f32 * seg_w,
                    bottom: tray.bottom - 2.0,
                };
                let is_cur = cur_sz == sz;
                let shov = self.is_hovered(sr);
                if is_cur || shov {
                    let scol = if is_cur {
                        if enabled { rgba(ar, ag, ab, 0.94) } else { rgba(255, 255, 255, 0.22) }
                    } else {
                        rgba(255, 255, 255, 0.14)
                    };
                    if let Some(sb) = solid_brush(d2d, scol) {
                        unsafe {
                            d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 5.0, radiusY: 5.0 }, &sb);
                        }
                    }
                }
                draw_text_center(
                    gfx, d2d, slbl, sr, 10.0,
                    if is_cur { weight_bold() } else { weight_semibold() },
                    if is_cur {
                        rgba(255, 255, 255, 0.99)
                    } else {
                        rgba(255, 255, 255, if enabled { 0.56 } else { 0.34 })
                    },
                );
                self.hits.push(HitItem { rect: sr, action: ControlAction::SetWidgetSize(kind, sz) });
            }
        }
        // Right slot of row 7: 1-Click Gaming Esports Widget Layout Pill!
        let g7_r = D2D_RECT_F {
            left: c.left + col_w + 12.0,
            top: y + 6.0 * row_step,
            right: c.right,
            bottom: y + 6.0 * row_step + row_h,
        };
        self.draw_glass_utility_pill(
            gfx, d2d, g7_r, Some([48, 209, 88]),
            tr(lang, "Aplicar Pack Gaming (Ping + Música)", "Apply Gaming Pack (Ping + Music)"),
            ControlAction::ApplyWidgetPreset(4),
        );
        y += 7.0 * row_step + 6.0;

        // Data Inputs Group Card
        self.draw_group_box(d2d, c.left, y, w, 120.0);
        let mut iy = y + 8.0;
        let acc = [ar, ag, ab];
        let city_val = self.city_buf.clone();
        iy = self.draw_input_row(gfx, d2d, c.left + 12.0, iy, w - 24.0, tr(lang, "Ciudad clima:", "Weather city:"), &city_val, TextFieldId::WeatherCity, tr(lang, "Guardar", "Save"), acc);
        let stocks_val = self.stocks_buf.clone();
        iy = self.draw_input_row(gfx, d2d, c.left + 12.0, iy, w - 24.0, tr(lang, "Tickers bolsa:", "Stock tickers:"), &stocks_val, TextFieldId::StockTickers, tr(lang, "Guardar", "Save"), acc);
        let rem_val = self.reminder_buf.clone();
        let _ = self.draw_input_row(gfx, d2d, c.left + 12.0, iy, w - 24.0, tr(lang, "Nuevo aviso:", "Add reminder:"), &rem_val, TextFieldId::NewReminder, "+", acc);

        // 1-Click Curated Desktop Layout Presets Strip (4 studio layouts!)
        let py = y + 128.0;
        draw_text_left(
            gfx, d2d,
            tr(lang, "DISEÑOS 1-CLIC:", "1-CLICK LAYOUTS:"),
            D2D_RECT_F { left: c.left + 2.0, top: py, right: c.left + 112.0, bottom: py + 28.0 },
            10.0, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let presets = [
            (0usize, tr(lang, "Mínimo", "Minimal")),
            (1usize, tr(lang, "Productividad", "Productivity")),
            (3usize, tr(lang, "Música & PC", "Music & PC")),
            (2usize, tr(lang, "Dashboard Pro", "Dashboard Pro")),
        ];
        let pbw = (w - 114.0 - 18.0) / 4.0;
        for (i, &(pid, plbl)) in presets.iter().enumerate() {
            let px = c.left + 114.0 + i as f32 * (pbw + 6.0);
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: px, top: py, right: px + pbw, bottom: py + 28.0 },
                plbl,
                rgba(ar, ag, ab, 0.22), rgba(255, 255, 255, 0.96),
                ControlAction::ApplyWidgetPreset(pid),
            );
        }

        // Bottom Utility Buttons (3 evenly spaced clean columns spanning full width)
        let ubw = (w - 20.0) / 3.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: c.bottom - 34.0, right: c.left + ubw, bottom: c.bottom },
            tr(lang, "Elegir foto widget", "Pick photo image"),
            rgba(255, 255, 255, 0.10), rgba(255, 255, 255, 0.94),
            ControlAction::PickPhoto,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + ubw + 10.0, top: c.bottom - 34.0, right: c.left + ubw * 2.0 + 10.0, bottom: c.bottom },
            tr(lang, "Limpiar completados", "Clear done reminders"),
            rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.86),
            ControlAction::ClearDoneReminders,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - ubw, top: c.bottom - 34.0, right: c.right, bottom: c.bottom },
            tr(lang, "Restablecer orden", "Reset layout"),
            rgba(255, 255, 255, 0.08), rgba(255, 255, 255, 0.86),
            ControlAction::ResetWidgets,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_input_row(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        value: &str,
        field_id: TextFieldId,
        btn_lbl: &str,
        accent: [u8; 3],
    ) -> f32 {
        let [ar, ag, ab] = accent;
        let focused = self.focused_field == Some(field_id);
        draw_text_left(
            gfx, d2d, label,
            D2D_RECT_F { left: x, top: y, right: x + 114.0, bottom: y + 30.0 },
            12.0, weight_medium(), rgba(255, 255, 255, 0.68),
        );
        let box_r = D2D_RECT_F { left: x + 118.0, top: y, right: x + w - 82.0, bottom: y + 30.0 };
        let rr = D2D1_ROUNDED_RECT { rect: box_r, radiusX: 8.0, radiusY: 8.0 };
        if let Some(bg) = solid_brush(d2d, rgba(255, 255, 255, if focused { 0.11 } else { 0.055 })) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if focused {
            if let Some(bd) = solid_brush(d2d, rgba(ar, ag, ab, 0.94)) {
                unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.3, None); }
            }
        }
        let disp = if focused { format!("{}|", value) } else { value.to_string() };
        draw_text_left(
            gfx, d2d, &disp,
            D2D_RECT_F { left: box_r.left + 10.0, top: box_r.top, right: box_r.right - 8.0, bottom: box_r.bottom },
            12.0, weight_normal(), rgba(255, 255, 255, 0.95),
        );
        self.hits.push(HitItem { rect: box_r, action: ControlAction::FocusField(field_id) });

        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: x + w - 74.0, top: y, right: x + w, bottom: y + 30.0 },
            btn_lbl,
            rgba(ar, ag, ab, 0.88), accent_contrast_fg([ar, ag, ab]),
            ControlAction::SubmitField(field_id),
        );
        y + 36.0
    }

    pub(super) fn render_wallpapers_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let y0 = self.draw_header(
            gfx, d2d, c,
            tr(lang, "Fondos 4K UHD · Studio Pro", "4K UHD Wallpapers · Studio Pro"),
            tr(lang, "8 diseños 4K nativos (3840×2160) + 8 sedas 4K · sincronizados con Bloqueo iPhone", "8 native 4K UHD artworks (3840×2160) + 8 4K silks · synced with iPhone Lock"),
        );

        // Lazily decode compact 240x135 thumbnails ONLY while this tab is open (freed automatically on close!)
        for (i, preset) in WALLPAPER_PRESETS.iter().enumerate() {
            if let Some(asset_file) = preset.asset_file {
                if let std::collections::hash_map::Entry::Vacant(e) = self.wallpaper_thumbs.entry(i) {
                    if let Some(bmp) = load_wallpaper_thumb_bitmap(gfx, d2d, asset_file) {
                        e.insert(bmp);
                    }
                }
            }
        }

        let cols = 4;
        let gap = 12.0;
        let card_w = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let card_h = 84.0;

        for (i, preset) in WALLPAPER_PRESETS.iter().enumerate() {
            let col = (i % cols) as f32;
            let row = (i / cols) as f32;
            let r = D2D_RECT_F {
                left: c.left + col * (card_w + gap),
                top: y0 + row * (card_h + 26.0),
                right: c.left + col * (card_w + gap) + card_w,
                bottom: y0 + row * (card_h + 26.0) + card_h,
            };
            let hov = self.is_hovered(r);
            let active = cfg.active_wallpaper_preset == i && cfg.custom_wallpaper_path.is_empty();
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: 14.0, radiusY: 14.0 };

            if let Some(bmp) = self.wallpaper_thumbs.get(&i) {
                // Real native 4K UHD Studio artwork live preview thumbnail!
                draw_cover_squircle_bitmap(gfx, d2d, bmp, r, 14.0, 1.0);
                let badge_r = D2D_RECT_F { left: r.left + 7.0, top: r.top + 7.0, right: r.left + 58.0, bottom: r.top + 23.0 };
                if let Some(bb) = solid_brush(d2d, rgba(8, 10, 16, 0.74)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 7.0, radiusY: 7.0 }, &bb); }
                }
                draw_liquid_glass_rim(d2d, badge_r, 7.0, 0.30, 0.10, 0.14, 0.75);
                draw_text_center(gfx, d2d, "✦ 4K UHD", badge_r, 8.4, weight_bold(), rgba(255, 255, 255, 0.95));
            } else {
                let c0 = rgba(
                    (preset.base[0] + preset.glow1.0[0] * 0.72).min(255.0) as u8,
                    (preset.base[1] + preset.glow1.0[1] * 0.72).min(255.0) as u8,
                    (preset.base[2] + preset.glow1.0[2] * 0.72).min(255.0) as u8,
                    1.0,
                );
                let c1 = rgba(
                    (preset.base[0] + preset.glow2.0[0] * 0.62).min(255.0) as u8,
                    (preset.base[1] + preset.glow2.0[1] * 0.62).min(255.0) as u8,
                    (preset.base[2] + preset.glow2.0[2] * 0.62).min(255.0) as u8,
                    1.0,
                );
                if let Some(bg) = linear_gradient_brush(
                    d2d,
                    D2D_POINT_2F { x: r.right, y: r.top },
                    D2D_POINT_2F { x: r.left, y: r.bottom },
                    c0,
                    c1,
                ) {
                    unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
                }
                draw_soft_glow_ellipse(
                    d2d,
                    r.left + card_w * 0.52,
                    r.top + card_h * 0.52,
                    card_w * 0.42,
                    card_h * 0.22,
                    preset.ribbon_rgb[0].min(255.0) as u8,
                    preset.ribbon_rgb[1].min(255.0) as u8,
                    preset.ribbon_rgb[2].min(255.0) as u8,
                    0.38,
                );
                if let Some(rb) = solid_brush(
                    d2d,
                    rgba(
                        preset.ribbon_rgb[0].min(255.0) as u8,
                        preset.ribbon_rgb[1].min(255.0) as u8,
                        preset.ribbon_rgb[2].min(255.0) as u8,
                        0.46,
                    ),
                ) {
                    unsafe {
                        d2d.DrawLine(
                            D2D_POINT_2F { x: r.left + 12.0, y: r.bottom - 26.0 },
                            D2D_POINT_2F { x: r.right - 12.0, y: r.top + 30.0 },
                            &rb,
                            2.0,
                            &gfx.round_stroke,
                        );
                    }
                }
            }

            let bd_col = if active {
                let [ar, ag, ab] = cfg.accent_rgb();
                rgba(ar, ag, ab, 1.0)
            } else if hov {
                rgba(255, 255, 255, 0.55)
            } else {
                rgba(255, 255, 255, 0.16)
            };
            if let Some(bd) = solid_brush(d2d, bd_col) {
                unsafe { d2d.DrawRoundedRectangle(&rr, &bd, if active { 2.4 } else { 1.0 }, None); }
            }

            // Crisp active checkmark badge in top-right corner
            if active {
                let cx = r.right - 14.0;
                let cy = r.top + 14.0;
                let [ar, ag, ab] = cfg.accent_rgb();
                if let Some(fb) = solid_brush(d2d, rgba(ar, ag, ab, 0.98)) {
                    unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: 8.5, radiusY: 8.5 }, &fb); }
                }
                if let Some(cb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
                    unsafe {
                        d2d.DrawLine(D2D_POINT_2F { x: cx - 3.5, y: cy }, D2D_POINT_2F { x: cx - 0.8, y: cy + 2.8 }, &cb, 1.6, &gfx.round_stroke);
                        d2d.DrawLine(D2D_POINT_2F { x: cx - 0.8, y: cy + 2.8 }, D2D_POINT_2F { x: cx + 3.6, y: cy - 2.6 }, &cb, 1.6, &gfx.round_stroke);
                    }
                }
            }

            let name = match lang {
                Language::Es => preset.name_es,
                Language::En => preset.name_en,
            };
            draw_text_center(
                gfx, d2d, name,
                D2D_RECT_F { left: r.left, top: r.bottom + 5.0, right: r.right, bottom: r.bottom + 25.0 },
                11.5, if active { weight_semibold() } else { weight_medium() },
                if active { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.72) },
            );
            self.hits.push(HitItem { rect: r, action: ControlAction::ApplyWallpaper(i) });
        }

        let [ar, ag, ab] = cfg.accent_rgb();
        // Hardware Night Shift (Luz Nocturna) Studio Control Group Box
        let ns_y = y0 + 4.0 * (card_h + 26.0) + 4.0;
        self.draw_group_box(d2d, c.left, ns_y, w, 80.0);
        let ns_next = self.draw_studio_toggle_row(
            gfx, d2d, c.left, ns_y + 3.0, w,
            ([255, 168, 52], "SF_MOON"),
            tr(lang, "Luz Nocturna (Night Shift)", "Night Shift (Warm Display)"),
            tr(lang, "Hardware GPU · 0% CPU", "Hardware GPU · 0% CPU"),
            false,
            cfg.night_shift_enabled,
            ControlAction::ToggleNightShift,
            false,
        );
        let ns_norm = (cfg.night_shift_strength.clamp(0.20, 0.85) - 0.20) / (0.85 - 0.20);
        let _ = self.draw_slider_in_group(
            gfx, d2d, c.left, ns_next + 1.0, w,
            tr(lang, "Calidez de pantalla", "Display Warmth"),
            &format!("{:.0}%", cfg.night_shift_strength.clamp(0.20, 0.85) * 100.0),
            ns_norm,
            SliderKind::NightShiftStrength,
            rgba(255, 162, 54, 0.96),
            true,
        );

        let clk_y = c.bottom - 86.0;
        draw_text_left(
            gfx, d2d,
            tr(lang, "Pantalla de bloqueo iPhone Liquid Glass multimonitor con tu fondo activo", "Multi-monitor iPhone Liquid Glass Lock Screen using your active wallpaper"),
            D2D_RECT_F { left: c.left + 2.0, top: clk_y, right: c.right, bottom: clk_y + 34.0 },
            12.0, weight_medium(), rgba(255, 255, 255, 0.70),
        );

        let by = c.bottom - 40.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: by, right: c.left + 194.0, bottom: c.bottom },
            tr(lang, "Importar fondo...", "Import wallpaper..."),
            rgba(255, 255, 255, 0.12), rgba(255, 255, 255, 0.98),
            ControlAction::ImportWallpaper,
        );
        let lock_lbl = if cfg.iphone_lock_screen {
            tr(lang, "Bloqueo iPhone: ON", "iPhone Lock: ON")
        } else {
            tr(lang, "Bloqueo iPhone: OFF", "iPhone Lock: OFF")
        };
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 202.0, top: by, right: c.left + 382.0, bottom: c.bottom },
            lock_lbl,
            if cfg.iphone_lock_screen { rgba(48, 209, 88, 0.28) } else { rgba(255, 255, 255, 0.08) },
            rgba(255, 255, 255, 0.96),
            ControlAction::ToggleIphoneLock,
        );
        let idle_lbl = if cfg.lock_idle_minutes == 0 {
            tr(lang, "Auto: Off", "Idle: Off").to_string()
        } else {
            format!("Auto: {}m", cfg.lock_idle_minutes)
        };
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 390.0, top: by, right: c.left + 498.0, bottom: c.bottom },
            &idle_lbl,
            rgba(255, 255, 255, 0.10), rgba(255, 255, 255, 0.92),
            ControlAction::CycleLockIdle,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + 506.0, top: by, right: c.right, bottom: c.bottom },
            tr(lang, "Bloquear (Ctrl+Alt+L)", "Lock (Ctrl+Alt+L)"),
            rgba(ar, ag, ab, 0.88), accent_contrast_fg([ar, ag, ab]),
            ControlAction::TriggerLockNow,
        );
    }

    pub(super) fn render_updates_tab(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        cfg: &AppConfig,
        status: &UpdateStatus,
        c: D2D_RECT_F,
    ) {
        let lang = cfg.language;
        let w = c.right - c.left;
        let [ar, ag, ab] = cfg.accent_rgb();
        let mut y = self.draw_header(
            gfx,
            d2d,
            c,
            tr(lang, "Actualización de Software", "Software Update"),
            tr(
                lang,
                "Actualizaciones automáticas .msi con verificación criptográfica SHA-256",
                "Automatic .msi updates with cryptographic SHA-256 verification",
            ),
        );

        // 1. Hero macOS Software Update Status Card
        let hero_h = 166.0;
        self.draw_group_box(d2d, c.left, y, w, hero_h);

        let logo = D2D_RECT_F {
            left: c.left + 20.0,
            top: y + 22.0,
            right: c.left + 76.0,
            bottom: y + 78.0,
        };
        if let Some(lbg) = linear_gradient_brush(
            d2d,
            D2D_POINT_2F { x: logo.left, y: logo.top },
            D2D_POINT_2F { x: logo.right, y: logo.bottom },
            rgba(56, 152, 255, 1.0),
            rgba(132, 68, 245, 1.0),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: logo, radiusX: 15.0, radiusY: 15.0 },
                    &lbg,
                );
            }
        }
        draw_text_center(gfx, d2d, "A", logo, 28.0, weight_bold(), rgba(255, 255, 255, 0.98));

        let tx = logo.right + 18.0;
        draw_text_left(
            gfx, d2d, "Aether Interface Pro",
            D2D_RECT_F { left: tx, top: y + 20.0, right: c.right - 138.0, bottom: y + 44.0 },
            17.5, weight_bold(), rgba(255, 255, 255, 0.98),
        );
        // Installed version pill (sized generously for SemVer beta & stable tags)
        let ver_r = D2D_RECT_F { left: c.right - 130.0, top: y + 22.0, right: c.right - 20.0, bottom: y + 44.0 };
        if let Some(vb) = solid_brush(d2d, rgba(ar, ag, ab, 0.24)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ver_r, radiusX: 8.0, radiusY: 8.0 }, &vb); }
        }
        draw_text_center(gfx, d2d, &format!("v{}", CURRENT_VERSION), ver_r, 10.8, weight_bold(), rgba(255, 255, 255, 0.96));

        let (status_txt, status_col) = match status {
            UpdateStatus::Idle => (
                tr(lang, "Pulsa «Buscar actualizaciones» para comprobar nuevas versiones.", "Click «Check for Updates» to check for new releases.").to_string(),
                rgba(255, 255, 255, 0.64),
            ),
            UpdateStatus::Checking => (
                tr(lang, "Buscando nuevas versiones en el servidor...", "Checking update server for new versions...").to_string(),
                rgba(100, 198, 255, 0.96),
            ),
            UpdateStatus::UpToDate { checked_at } => (
                match lang {
                    Language::Es => format!("✓ Tu versión v{} está actualizada (comprobado a las {})", CURRENT_VERSION, checked_at),
                    Language::En => format!("✓ Aether v{} is up to date (checked at {})", CURRENT_VERSION, checked_at),
                },
                rgba(48, 209, 88, 0.98),
            ),
            UpdateStatus::Available(rel) => (
                match lang {
                    Language::Es => format!("★ ¡Nueva versión v{} disponible! ({})", rel.version, if rel.published_at.is_empty() { "Lista para instalar" } else { &rel.published_at }),
                    Language::En => format!("★ New version v{} available! ({})", rel.version, if rel.published_at.is_empty() { "Ready to install" } else { &rel.published_at }),
                },
                rgba(56, 224, 168, 0.99),
            ),
            UpdateStatus::Downloading { version, progress_pct } => (
                match lang {
                    Language::Es => format!("Descargando AetherInterface-{}-x64.msi... {}%", version, progress_pct),
                    Language::En => format!("Downloading AetherInterface-{}-x64.msi... {}%", version, progress_pct),
                },
                rgba(100, 198, 255, 0.98),
            ),
            UpdateStatus::Installing { version } => (
                match lang {
                    Language::Es => format!("Instalando v{} con Windows Installer (.msi)...", version),
                    Language::En => format!("Installing v{} with Windows Installer (.msi)...", version),
                },
                rgba(48, 209, 88, 0.98),
            ),
            UpdateStatus::Error(err) => (err.clone(), rgba(255, 118, 112, 0.98)),
        };
        draw_text_left(
            gfx, d2d, &status_txt,
            D2D_RECT_F { left: tx, top: y + 48.0, right: c.right - 20.0, bottom: y + 84.0 },
            12.4, weight_medium(), status_col,
        );

        // Progress bar during download OR action buttons!
        if let UpdateStatus::Downloading { progress_pct, .. } = status {
            let pb = D2D_RECT_F { left: c.left + 20.0, top: y + 114.0, right: c.right - 20.0, bottom: y + 124.0 };
            if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.12)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pb, radiusX: 5.0, radiusY: 5.0 }, &tb); }
            }
            let fw = ((pb.right - pb.left) * (*progress_pct as f32 / 100.0)).max(12.0);
            if let Some(fb) = solid_brush(d2d, rgba(ar, ag, ab, 0.96)) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { right: (pb.left + fw).min(pb.right), ..pb }, radiusX: 5.0, radiusY: 5.0 },
                        &fb,
                    );
                }
            }
        } else if let UpdateStatus::Available(rel) = status {
            let install_lbl = match lang {
                Language::Es => format!("Descargar e instalar v{} (.msi)", rel.version),
                Language::En => format!("Download & Install v{} (.msi)", rel.version),
            };
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: c.left + 20.0, top: y + 108.0, right: c.left + 310.0, bottom: y + 144.0 },
                &install_lbl,
                rgba(48, 209, 88, 0.90),
                rgba(255, 255, 255, 0.99),
                ControlAction::InstallUpdate,
            );
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: c.left + 322.0, top: y + 108.0, right: c.left + 492.0, bottom: y + 144.0 },
                tr(lang, "Volver a comprobar", "Check again"),
                rgba(255, 255, 255, 0.10),
                rgba(255, 255, 255, 0.94),
                ControlAction::CheckUpdates,
            );
        } else {
            let busy = matches!(status, UpdateStatus::Checking | UpdateStatus::Installing { .. });
            self.draw_button(
                gfx, d2d,
                D2D_RECT_F { left: c.left + 20.0, top: y + 108.0, right: c.left + 256.0, bottom: y + 144.0 },
                if busy {
                    tr(lang, "Comprobando...", "Checking...")
                } else {
                    tr(lang, "Buscar actualizaciones ahora", "Check for Updates Now")
                },
                rgba(ar, ag, ab, if busy { 0.45 } else { 0.92 }),
                rgba(255, 255, 255, 0.99),
                ControlAction::CheckUpdates,
            );
        }
        y += hero_h + 14.0;

        // 2. Release Notes / Distribution Guide Card
        let notes_h = 98.0;
        self.draw_group_box(d2d, c.left, y, w, notes_h);
        draw_text_left(
            gfx, d2d,
            tr(lang, "NOVEDADES Y PUBLICACIÓN GLOBAL", "RELEASE NOTES & GLOBAL UPDATES"),
            D2D_RECT_F { left: c.left + 16.0, top: y + 10.0, right: c.right - 16.0, bottom: y + 26.0 },
            10.2, weight_bold(), rgba(255, 255, 255, 0.46),
        );
        let notes_body = match status {
            UpdateStatus::Available(rel) if !rel.notes.is_empty() => rel.notes.clone(),
            _ => tr(
                lang,
                "Cuando publiques una nueva versión (ejecutando Compilar_Instalador_MSI.bat y subiendo el .msi + version.json a GitHub Releases o a tu servidor), todos los usuarios con Aether instalado recibirán el aviso y actualizarán en 1 clic sin perder sus ajustes.",
                "When you publish a new release (via Compilar_Instalador_MSI.bat and uploading the .msi + version.json to GitHub Releases or your web host), all installed users will automatically receive the update in 1 click without losing settings.",
            )
            .to_string(),
        };
        draw_text_aligned(
            gfx, d2d, &notes_body,
            D2D_RECT_F { left: c.left + 16.0, top: y + 32.0, right: c.right - 16.0, bottom: y + notes_h - 10.0 },
            11.8, weight_normal(), rgba(255, 255, 255, 0.78),
            windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING,
            false,
            true,
        );
        y += notes_h + 14.0;

        // 3. Auto-Check Toggle + Reduce Motion + GPU Compositor Engine + Editable Update Feed URL Card
        self.draw_group_box(d2d, c.left, y, w, 204.0);
        let gy0 = self.draw_toggle_in_group(
            gfx, d2d, c.left, y, w,
            tr(lang, "Buscar actualizaciones automáticamente al iniciar", "Automatically check for updates on startup"),
            "",
            cfg.auto_check_updates,
            ControlAction::ToggleAutoUpdates,
            false,
        );
        let gy1 = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy0, w,
            tr(lang, "Reducir movimiento (accesibilidad y ahorro)", "Reduce Motion (calm instant transitions)"),
            "",
            cfg.reduce_motion,
            ControlAction::ToggleReduceMotion,
            true,
        );
        let gpu_sub = if gfx.has_gpu_compositor() && gfx.has_live_blur() {
            if cfg.gpu_compositor {
                tr(lang, "Activo: WinRT GPU · Cristal en vivo HostBackdropBrush", "Active: WinRT GPU · Live HostBackdropBrush glass")
            } else {
                tr(lang, "Se cambiará a modo clásico DIB al reiniciar Aether", "Will switch to Legacy DIB on next Aether restart")
            }
        } else if gfx.has_gpu_compositor() {
            tr(lang, "Activo: WinRT GPU (sin blur de fondo en vivo)", "Active: WinRT GPU (without live host backdrop blur)")
        } else if cfg.gpu_compositor {
            tr(lang, "Se activará WinRT GPU al reiniciar Aether", "WinRT GPU will activate on next Aether restart")
        } else {
            tr(lang, "Activo: Clásico DIB (compatibilidad universal)", "Active: Legacy DIB (universal fallback)")
        };
        let gy = self.draw_toggle_in_group(
            gfx, d2d, c.left, gy1, w,
            tr(lang, "Motor GPU (Windows.UI.Composition)", "GPU Compositor (Windows.UI.Composition)"),
            gpu_sub,
            cfg.gpu_compositor,
            ControlAction::ToggleGpuCompositor,
            true,
        );
        self.draw_row_divider(d2d, c.left, gy, w);
        let url_val = self.update_url_buf.clone();
        let _ = self.draw_input_row(
            gfx, d2d, c.left + 12.0, gy + 12.0, w - 24.0,
            tr(lang, "Origen URL:", "Update feed:"),
            &url_val,
            TextFieldId::UpdateFeedUrl,
            tr(lang, "Guardar", "Save"),
            [ar, ag, ab],
        );
        draw_text_left(
            gfx, d2d,
            tr(lang, "Acepta \"github:usuario/repo\", API de GitHub Releases o URL de version.json (Ctrl+V para pegar)", "Supports \"github:owner/repo\", GitHub Releases API, or any version.json URL (Ctrl+V to paste)"),
            D2D_RECT_F { left: c.left + 16.0, top: gy + 48.0, right: c.right - 16.0, bottom: gy + 72.0 },
            10.2, weight_normal(), rgba(255, 255, 255, 0.44),
        );

        // 4. Bottom utility buttons
        let bw = (w - 20.0) / 3.0;
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left, top: c.bottom - 38.0, right: c.left + bw, bottom: c.bottom },
            tr(lang, "Restaurar URL", "Reset feed URL"),
            rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.90),
            ControlAction::ResetUpdateUrl,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.left + bw + 10.0, top: c.bottom - 38.0, right: c.left + bw * 2.0 + 10.0, bottom: c.bottom },
            tr(lang, "Abrir carpeta", "Open folder"),
            rgba(255, 255, 255, 0.09), rgba(255, 255, 255, 0.90),
            ControlAction::OpenInstallFolder,
        );
        self.draw_button(
            gfx, d2d,
            D2D_RECT_F { left: c.right - bw, top: c.bottom - 38.0, right: c.right, bottom: c.bottom },
            "Perf HUD (Ctrl+Alt+Shift+F)",
            rgba(ar, ag, ab, 0.24), rgba(255, 255, 255, 0.95),
            ControlAction::TogglePerfHud,
        );
    }


}

/// Renders an authentic Apple macOS Tahoe 6-hue multicolor rainbow spectrum wheel swatch!
fn draw_rainbow_swatch_wheel(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    r: f32,
) {
    let hues: &[(f32, [u8; 3])] = &[
        (0.0, [255, 69, 58]),
        (std::f32::consts::FRAC_PI_3, [255, 159, 10]),
        (2.0 * std::f32::consts::FRAC_PI_3, [255, 214, 10]),
        (std::f32::consts::PI, [48, 209, 88]),
        (4.0 * std::f32::consts::FRAC_PI_3, [56, 189, 248]),
        (5.0 * std::f32::consts::FRAC_PI_3, [191, 90, 242]),
    ];
    if let Some(base) = solid_brush(d2d, rgba(38, 44, 62, 1.0)) {
        unsafe {
            d2d.FillEllipse(
                &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r, radiusY: r },
                &base,
            );
        }
    }
    let orbit = r * 0.48;
    let lobe = r * 0.54;
    for &(ang, [cr, cg, cb]) in hues {
        let px = cx + ang.cos() * orbit;
        let py = cy + ang.sin() * orbit;
        if let Some(b) = solid_brush(d2d, rgba(cr, cg, cb, 0.94)) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: px, y: py }, radiusX: lobe, radiusY: lobe },
                    &b,
                );
            }
        }
    }
    if let Some(core) = solid_brush(d2d, rgba(255, 255, 255, 0.92)) {
        unsafe {
            d2d.FillEllipse(
                &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: r * 0.28, radiusY: r * 0.28 },
                &core,
            );
        }
    }
}