use super::*;
use crate::gfx::{d2d_bitmap_from_pbgra, draw_fast_bitmap};
use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;

pub(super) fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}
pub(super) fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
fn fill(d: &ID2D1RenderTarget, r: D2D_RECT_F, color: D2D1_COLOR_F, radius: f32) {
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    if let Some(b) = solid_brush(d, color) {
        unsafe {
            if radius > 0.0 {
                d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: r,
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &b,
                );
            } else {
                d.FillRectangle(&r, &b);
            }
        }
    }
}
fn line(d: &ID2D1RenderTarget, x: f32, y: f32, xx: f32, yy: f32, color: D2D1_COLOR_F, width: f32) {
    if let Some(b) = solid_brush(d, color) {
        unsafe {
            d.DrawLine(
                D2D_POINT_2F { x, y },
                D2D_POINT_2F { x: xx, y: yy },
                &b,
                width,
                None,
            );
        }
    }
}
fn circle(d: &ID2D1RenderTarget, x: f32, y: f32, r: f32, c: D2D1_COLOR_F) {
    if let Some(b) = solid_brush(d, c) {
        unsafe {
            d.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x, y },
                    radiusX: r,
                    radiusY: r,
                },
                &b,
            );
        }
    }
}
fn tool_icon(d: &ID2D1RenderTarget, r: D2D_RECT_F, hit: Hit, c: D2D1_COLOR_F) {
    let x = (r.left + r.right) / 2.0;
    let y = (r.top + r.bottom) / 2.0;
    let stroke = |a, b, aa, bb| line(d, x + a, y + b, x + aa, y + bb, c, 1.65);
    match hit {
        Hit::Back => {
            stroke(3.0, -6.0, -3.0, 0.0);
            stroke(-3.0, 0.0, 3.0, 6.0);
        }
        Hit::Forward => {
            stroke(-3.0, -6.0, 3.0, 0.0);
            stroke(3.0, 0.0, -3.0, 6.0);
        }
        Hit::Parent => {
            stroke(-6.0, 2.0, 0.0, -4.0);
            stroke(0.0, -4.0, 6.0, 2.0);
            stroke(0.0, -4.0, 0.0, 7.0);
        }
        Hit::Icons => {
            for a in [-6.0, 1.0] {
                for b in [-6.0, 1.0] {
                    fill(d, rect(x + a, y + b, x + a + 5.0, y + b + 5.0), c, 1.3);
                }
            }
        }
        Hit::List => {
            for b in [-5.0, 0.0, 5.0] {
                circle(d, x - 6.0, y + b, 1.1, c);
                stroke(-2.0, b, 7.0, b);
            }
        }
        Hit::Gallery => {
            stroke(-7.0, -6.0, 7.0, -6.0);
            stroke(-7.0, -6.0, -7.0, 6.0);
            stroke(7.0, -6.0, 7.0, 6.0);
            stroke(-7.0, 2.0, 7.0, 2.0);
            for a in [-4.0, 0.0, 4.0] {
                stroke(a, 3.0, a, 6.0);
            }
            stroke(-7.0, 6.0, 7.0, 6.0);
        }
        Hit::Columns => {
            stroke(-8.0, -6.0, 8.0, -6.0);
            stroke(-8.0, 6.0, 8.0, 6.0);
            for a in [-8.0, -3.0, 3.0, 8.0] {
                stroke(a, -6.0, a, 6.0);
            }
        }
        Hit::Sort => {
            stroke(-7.0, -5.0, 2.0, -5.0);
            stroke(-7.0, 0.0, 0.0, 0.0);
            stroke(-7.0, 5.0, -2.0, 5.0);
            stroke(5.0, -5.0, 5.0, 5.0);
            stroke(2.0, 2.0, 5.0, 5.0);
            stroke(5.0, 5.0, 8.0, 2.0);
        }
        Hit::Search => {
            if let Some(b) = solid_brush(d, c) {
                unsafe {
                    d.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: x - 2.0,
                                y: y - 2.0,
                            },
                            radiusX: 4.8,
                            radiusY: 4.8,
                        },
                        &b,
                        1.6,
                        None,
                    );
                }
            }
            stroke(2.0, 2.0, 7.0, 7.0);
        }
        _ => {}
    }
}
fn place_icon(d: &ID2D1RenderTarget, symbol: &str, y: f32, c: D2D1_COLOR_F) {
    let x = 28.0;
    let stroke = |a: f32, b: f32, aa: f32, bb: f32| {
        line(d, x + a, y + 13.0 + b, x + aa, y + 13.0 + bb, c, 1.7)
    };
    match symbol {
        "H" => {
            stroke(-9.0, 0.0, 0.0, -8.0);
            stroke(0.0, -8.0, 9.0, 0.0);
            stroke(-6.0, -1.0, -6.0, 7.0);
            stroke(6.0, -1.0, 6.0, 7.0);
            stroke(-6.0, 7.0, -2.0, 7.0);
            stroke(2.0, 7.0, 6.0, 7.0);
            stroke(-2.0, 7.0, -2.0, 2.0);
            stroke(-2.0, 2.0, 2.0, 2.0);
            stroke(2.0, 2.0, 2.0, 7.0);
        }
        "D" => {
            fill(d, rect(18.0, y + 5.0, 38.0, y + 19.0), c, 2.0);
            line(d, 16.0, y + 22.0, 40.0, y + 22.0, c, 2.0);
        }
        "F" => {
            stroke(-6.0, -8.0, 2.0, -8.0);
            stroke(2.0, -8.0, 7.0, -3.0);
            stroke(7.0, -3.0, 7.0, 8.0);
            stroke(7.0, 8.0, -6.0, 8.0);
            stroke(-6.0, 8.0, -6.0, -8.0);
            stroke(-3.0, 0.0, 4.0, 0.0);
            stroke(-3.0, 4.0, 4.0, 4.0);
        }
        "P" => {
            stroke(-8.0, -7.0, 8.0, -7.0);
            stroke(8.0, -7.0, 8.0, 7.0);
            stroke(8.0, 7.0, -8.0, 7.0);
            stroke(-8.0, 7.0, -8.0, -7.0);
            stroke(-7.0, 5.0, -2.0, 0.0);
            stroke(-2.0, 0.0, 1.0, 3.0);
            stroke(1.0, 3.0, 4.0, 0.0);
            stroke(4.0, 0.0, 7.0, 4.0);
            circle(d, 32.0, y + 9.0, 1.6, c);
        }
        "▣" => {
            fill(d, rect(19.0, y + 7.0, 37.0, y + 20.0), c, 3.0);
        }
        "★" | "↓" | "♫" | "▶" => {}
        _ => {
            fill(d, rect(18.0, y + 8.0, 29.0, y + 15.0), c, 2.0);
            fill(d, rect(18.0, y + 11.0, 38.0, y + 21.0), c, 3.0);
        }
    }
}

fn folder(d: &ID2D1RenderTarget, x: f32, y: f32, w: f32, h: f32) {
    fill(
        d,
        rect(x + w * 0.06, y + h * 0.12, x + w * 0.52, y + h * 0.48),
        rgba(36, 132, 220, 1.0),
        w * 0.07,
    );
    fill(
        d,
        rect(x + w * 0.04, y + h * 0.25, x + w * 0.96, y + h * 0.91),
        rgba(53, 153, 235, 1.0),
        w * 0.08,
    );
    fill(
        d,
        rect(x + w * 0.06, y + h * 0.30, x + w * 0.94, y + h * 0.67),
        rgba(98, 187, 252, 1.0),
        w * 0.065,
    );
    fill(
        d,
        rect(x + w * 0.11, y + h * 0.32, x + w * 0.89, y + h * 0.35),
        rgba(174, 218, 255, 0.85),
        1.0,
    );
}
fn file(gfx: &mut GfxContext, d: &ID2D1RenderTarget, x: f32, y: f32, w: f32, h: f32, name: &str) {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (r, g, b) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => (76, 158, 118),
        "mp3" | "wav" | "flac" | "m4a" => (215, 91, 135),
        "mp4" | "mov" | "mkv" | "avi" => (150, 103, 207),
        "pdf" => (220, 81, 76),
        "zip" | "7z" | "rar" | "tar" | "gz" => (198, 144, 60),
        "rs" | "js" | "ts" | "py" | "json" | "html" | "css" | "toml" => (72, 131, 203),
        _ => (119, 133, 152),
    };
    fill(
        d,
        rect(x + w * 0.19, y + h * 0.07, x + w * 0.81, y + h * 0.94),
        rgba(151, 158, 168, 0.75),
        w * 0.065,
    );
    fill(
        d,
        rect(x + w * 0.21, y + h * 0.08, x + w * 0.79, y + h * 0.90),
        rgba(249, 250, 252, 1.0),
        w * 0.055,
    );
    fill(
        d,
        rect(x + w * 0.28, y + h * 0.48, x + w * 0.72, y + h * 0.73),
        rgba(r, g, b, 1.0),
        w * 0.035,
    );
    if !ext.is_empty() && w >= 38.0 {
        let short = ext.chars().take(4).collect::<String>().to_uppercase();
        draw_text_center(
            gfx,
            d,
            &short,
            rect(x + w * 0.26, y + h * 0.47, x + w * 0.74, y + h * 0.74),
            w * 0.13,
            weight_semibold(),
            rgba(255, 255, 255, 1.0),
        );
    }
}
fn icon(
    gfx: &mut GfxContext,
    d: &ID2D1RenderTarget,
    entry: &Entry,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    if entry.directory {
        folder(d, x, y, w, h);
    } else {
        file(gfx, d, x, y, w, h, &entry.name);
    }
}
fn size_label(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = n as f64;
    let mut i = 0;
    while value >= 1024.0 && i < UNITS.len() - 1 {
        value /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{value:.1} {}", UNITS[i])
    }
}
fn date_label(t: Option<SystemTime>) -> String {
    // Convert to local time using Windows, including the current time-zone rules.
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let Some(t) = t else { return "—".into() };
    let Ok(since) = t.duration_since(UNIX_EPOCH) else {
        return "—".into();
    };
    let ticks = since
        .as_secs()
        .saturating_mul(10_000_000)
        .saturating_add(116444736000000000);
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = windows::Win32::Foundation::SYSTEMTIME::default();
    let mut local = windows::Win32::Foundation::SYSTEMTIME::default();
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err()
            || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err()
        {
            return "—".into();
        }
    }
    format!(
        "{:02}/{:02}/{}  {:02}:{:02}",
        local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute
    )
}

impl FinderWindow {
    fn draw_thumbnail(
        &mut self,
        gfx: &mut GfxContext,
        d: &ID2D1RenderTarget,
        e: &Entry,
        area: D2D_RECT_F,
    ) -> bool {
        self.request_thumbnail(e);
        if !self.thumbnail_bitmaps.contains_key(&e.path) {
            if let Some(image) = self.thumbnail_pixels.get(&e.path) {
                let bmp = image
                    .as_ref()
                    .and_then(|i| d2d_bitmap_from_pbgra(gfx, d, i.width, i.height, &i.pixels));
                self.thumbnail_bitmaps.insert(e.path.clone(), bmp);
            }
        }
        let Some(Some(bitmap)) = self.thumbnail_bitmaps.get(&e.path) else {
            return false;
        };
        let size = unsafe { bitmap.GetSize() };
        if size.width <= 0.0 || size.height <= 0.0 {
            return false;
        }
        let scale =
            ((area.right - area.left) / size.width).min((area.bottom - area.top) / size.height);
        let (w, h) = (size.width * scale, size.height * scale);
        let (x, y) = (
            (area.left + area.right - w) / 2.0,
            (area.top + area.bottom - h) / 2.0,
        );
        draw_fast_bitmap(d, bitmap, rect(x, y, x + w, y + h), 1.0);
        true
    }

    pub fn tick_and_render(&mut self, gfx: &mut GfxContext, lang: Language, dark: bool) {
        self.poll();
        if !self.visible || !self.dirty || unsafe { IsIconic(self.hwnd).as_bool() } {
            return;
        }
        // Measure full window rect (GetWindowRect) because UpdateLayeredWindow sizes the
        // entire window, NOT just GetClientRect! Prevents any shrink-on-click feedback loop!
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rc) }.is_err() {
            return;
        }
        let w_raw = rc.right - rc.left;
        let h_raw = rc.bottom - rc.top;
        if w_raw < 2 || h_raw < 2 {
            return;
        }
        let dpi = get_dpi_scale(self.hwnd).max(0.5);
        let (wp, hp) = (w_raw as u32, h_raw as u32);
        if self.surface.is_none() {
            self.surface = DCompSurface::new(gfx, self.hwnd, wp, hp, dpi).ok();
        }
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        if surface.resize_if_needed(wp, hp, dpi).is_err() {
            return;
        }
        let d = surface.begin_draw();
        self.dirty = false;
        self.hits.clear();
        self.crumbs.clear();
        let (w, h) = (wp as f32 / dpi, hp as f32 / dpi);
        let (bg, side, bar, border, fg, sub, selected, stripe) = if dark {
            (
                rgba(37, 38, 42, 1.0),
                rgba(47, 49, 56, 1.0),
                rgba(52, 54, 60, 1.0),
                rgba(77, 79, 86, 1.0),
                rgba(240, 241, 245, 1.0),
                rgba(165, 169, 180, 1.0),
                rgba(10, 110, 220, 1.0),
                rgba(43, 44, 49, 1.0),
            )
        } else {
            (
                rgba(255, 255, 255, 1.0),
                rgba(232, 237, 245, 1.0),
                rgba(246, 247, 249, 1.0),
                rgba(210, 214, 222, 1.0),
                rgba(35, 38, 46, 1.0),
                rgba(105, 111, 125, 1.0),
                rgba(10, 105, 215, 1.0),
                rgba(247, 248, 251, 1.0),
            )
        };
        let white = rgba(255, 255, 255, 1.0);
        fill(&d, rect(0.0, 0.0, w, h), bg, 0.0);
        fill(&d, rect(0.0, 0.0, w, 38.0), bar, 0.0);
        fill(&d, rect(0.0, 38.0, SIDEBAR, h), side, 0.0);
        fill(&d, rect(SIDEBAR, 38.0, w, CONTENT_TOP), bar, 0.0);
        line(&d, 0.0, 37.5, w, 37.5, border, 1.0);
        line(&d, SIDEBAR, 38.0, SIDEBAR, h, border, 1.0);
        line(&d, SIDEBAR, CONTENT_TOP, w, CONTENT_TOP, border, 1.0);
        for (x, c, hit, mark) in [
            (18.0, rgba(255, 95, 87, 1.0), Hit::Close, "×"),
            (38.0, rgba(254, 188, 46, 1.0), Hit::Minimize, "−"),
            (58.0, rgba(40, 200, 64, 1.0), Hit::Zoom, "+"),
        ] {
            circle(&d, x, 19.0, 6.6, c);
            if self.traffic_hover {
                draw_text_center(
                    gfx,
                    &d,
                    mark,
                    rect(x - 7.0, 11.0, x + 7.0, 27.0),
                    10.0,
                    weight_semibold(),
                    rgba(75, 47, 38, 0.7),
                );
            }
            self.hits.push((rect(x - 9.0, 9.0, x + 9.0, 29.0), hit));
        }
        let title = self
            .path()
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path().display().to_string());
        draw_text_center(
            gfx,
            &d,
            &title,
            rect(95.0, 0.0, w - 95.0, 38.0),
            14.0,
            weight_semibold(),
            fg,
        );

        draw_text_left(
            gfx,
            &d,
            tr(lang, "FAVORITOS", "FAVORITES"),
            rect(16.0, 47.0, SIDEBAR - 8.0, 69.0),
            10.0,
            weight_semibold(),
            sub,
        );
        let mut sy = 72.0 - self.sidebar_scroll as f32 * 29.0;
        let mut locations = false;
        for (i, p) in self.places.iter().enumerate() {
            if p.symbol == "▣" && !locations {
                locations = true;
                sy += 9.0;
                if sy >= 72.0 {
                    draw_text_left(
                        gfx,
                        &d,
                        tr(lang, "UBICACIONES", "LOCATIONS"),
                        rect(16.0, sy, SIDEBAR - 8.0, sy + 22.0),
                        10.0,
                        weight_semibold(),
                        sub,
                    );
                }
                sy += 24.0;
            }
            if sy + 27.0 > h - 8.0 {
                break;
            }
            if sy < 72.0 {
                sy += 29.0;
                continue;
            }
            let active = self.path() == p.path;
            let r = rect(8.0, sy, SIDEBAR - 8.0, sy + 27.0);
            if active {
                fill(&d, r, selected, 6.0);
            }
            let icon_color = if active {
                white
            } else {
                rgba(53, 131, 207, 1.0)
            };
            if p.symbol == "↓" || p.symbol == "♫" || p.symbol == "▶" || p.symbol == "★" {
                draw_text_center(
                    gfx,
                    &d,
                    p.symbol,
                    rect(17.0, sy, 40.0, sy + 27.0),
                    17.0,
                    weight_semibold(),
                    icon_color,
                );
            } else {
                place_icon(&d, p.symbol, sy, icon_color);
            }
            let name = if p.symbol == "▣" {
                format!("{} ({})", tr(lang, p.es, p.en), p.path.display())
            } else if p.symbol == "★" {
                p.path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.path.display().to_string())
            } else {
                tr(lang, p.es, p.en).into()
            };
            draw_text_left(
                gfx,
                &d,
                &name,
                rect(46.0, sy, SIDEBAR - 12.0, sy + 27.0),
                13.0,
                weight_medium(),
                if active { white } else { fg },
            );
            self.hits.push((r, Hit::Sidebar(i)));
            sy += 29.0;
        }

        let mut tool = |r: D2D_RECT_F, _label: &str, hit: Hit, active: bool| {
            if active {
                fill(&d, r, rgba(10, 105, 215, 0.15), 5.0);
            }
            tool_icon(&d, r, hit, if active { selected } else { fg });
            self.hits.push((r, hit));
        };
        tool(
            rect(SIDEBAR + 10.0, 43.0, SIDEBAR + 42.0, 75.0),
            "‹",
            Hit::Back,
            false,
        );
        tool(
            rect(SIDEBAR + 42.0, 43.0, SIDEBAR + 74.0, 75.0),
            "›",
            Hit::Forward,
            false,
        );
        tool(
            rect(SIDEBAR + 77.0, 43.0, SIDEBAR + 109.0, 75.0),
            "↑",
            Hit::Parent,
            false,
        );
        tool(
            rect(SIDEBAR + 119.0, 43.0, SIDEBAR + 151.0, 75.0),
            "▦",
            Hit::Icons,
            self.view == View::Icons,
        );
        tool(
            rect(SIDEBAR + 151.0, 43.0, SIDEBAR + 183.0, 75.0),
            "☰",
            Hit::List,
            self.view == View::List,
        );
        tool(
            rect(SIDEBAR + 183.0, 43.0, SIDEBAR + 215.0, 75.0),
            "|||",
            Hit::Columns,
            self.view == View::Columns,
        );
        tool(
            rect(SIDEBAR + 215.0, 43.0, SIDEBAR + 247.0, 75.0),
            "▣",
            Hit::Gallery,
            self.view == View::Gallery,
        );
        tool(
            rect(SIDEBAR + 252.0, 43.0, SIDEBAR + 287.0, 75.0),
            "↕",
            Hit::Sort,
            false,
        );
        tool(
            rect(w - 48.0, 43.0, w - 12.0, 75.0),
            "⌕",
            Hit::Search,
            !self.search.is_empty(),
        );
        line(&d, SIDEBAR, 80.0, w, 80.0, border, 1.0);
        let available = (w - SIDEBAR - 42.0).max(40.0);
        let tw = (available / self.tabs.len() as f32).min(210.0);
        for (i, tab) in self.tabs.iter().enumerate() {
            let x = SIDEBAR + i as f32 * tw;
            let r = rect(x + 2.0, 84.0, x + tw - 2.0, 115.0);
            if i == self.tab {
                fill(&d, r, bg, 6.0);
            }
            let name = tab
                .path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| tab.path.display().to_string());
            draw_text_center(
                gfx,
                &d,
                &name,
                rect(r.left + 3.0, 85.0, r.right - 19.0, 114.0),
                12.0,
                weight_medium(),
                fg,
            );
            if i == self.tab {
                draw_text_center(
                    gfx,
                    &d,
                    "×",
                    rect(r.right - 20.0, 85.0, r.right, 114.0),
                    13.0,
                    weight_normal(),
                    sub,
                );
                self.hits
                    .push((rect(r.right - 20.0, 85.0, r.right, 114.0), Hit::CloseTab));
            }
            self.hits.push((r, Hit::Tab(i)));
        }
        let plus = rect(
            SIDEBAR + tw * self.tabs.len() as f32 + 2.0,
            85.0,
            SIDEBAR + tw * self.tabs.len() as f32 + 32.0,
            114.0,
        );
        draw_text_center(gfx, &d, "+", plus, 17.0, weight_normal(), sub);
        self.hits.push((plus, Hit::NewTab));

        let bottom = h - FOOTER;
        let content_left = SIDEBAR + 14.0;
        self.hits
            .push((rect(SIDEBAR, CONTENT_TOP, w, bottom), Hit::Empty));
        if self.view == View::Icons {
            self.columns = (((w - SIDEBAR - 20.0) / TILE_W).floor() as usize).max(1);
            let cols = self.columns;
            let rows = ((bottom - CONTENT_TOP - 8.0) / TILE_H).ceil().max(0.0) as usize;
            self.viewport_rows = (((bottom - CONTENT_TOP - 8.0) / TILE_H).floor() as usize).max(1);
            for n in 0..rows * cols {
                let i = self.scroll * cols + n;
                let Some(e) = self
                    .indices
                    .get(i)
                    .and_then(|j| self.entries.get(*j))
                    .cloned()
                else {
                    break;
                };
                let x = content_left + (n % cols) as f32 * TILE_W;
                let y = CONTENT_TOP + 8.0 + (n / cols) as f32 * TILE_H;
                if y + TILE_H > bottom + 1.0 {
                    break;
                }
                let r = rect(x + 2.0, y, x + TILE_W - 2.0, y + TILE_H - 3.0);
                let active = self.selection.contains(&i);
                if active {
                    fill(&d, r, selected, 8.0);
                }
                if !self.draw_thumbnail(gfx, &d, &e, rect(x + 23.0, y + 7.0, x + 89.0, y + 56.0)) {
                    icon(gfx, &d, &e, x + 27.0, y + 7.0, 58.0, 49.0);
                }
                draw_text_center(
                    gfx,
                    &d,
                    &e.name,
                    rect(x + 5.0, y + 59.0, x + TILE_W - 5.0, y + 91.0),
                    12.5,
                    weight_medium(),
                    if active { white } else { fg },
                );
                self.hits.insert(0, (r, Hit::Entry(i)));
            }
        } else if self.view == View::List {
            self.columns = 1;
            let name_end = SIDEBAR + (w - SIDEBAR) * 0.55;
            let date_end = SIDEBAR + (w - SIDEBAR) * 0.83;
            fill(
                &d,
                rect(SIDEBAR, CONTENT_TOP, w, CONTENT_TOP + 29.0),
                bar,
                0.0,
            );
            for (s, r) in [
                (
                    tr(lang, "Nombre", "Name"),
                    rect(content_left, CONTENT_TOP, name_end, CONTENT_TOP + 29.0),
                ),
                (
                    tr(lang, "Modificado", "Modified"),
                    rect(name_end + 5.0, CONTENT_TOP, date_end, CONTENT_TOP + 29.0),
                ),
                (
                    tr(lang, "Tamaño", "Size"),
                    rect(date_end + 5.0, CONTENT_TOP, w - 5.0, CONTENT_TOP + 29.0),
                ),
            ] {
                draw_text_left(gfx, &d, s, r, 11.0, weight_semibold(), sub);
            }
            let rows = ((bottom - CONTENT_TOP - 29.0) / ROW).floor().max(0.0) as usize;
            self.viewport_rows = rows.max(1);
            for n in 0..rows {
                let i = self.scroll + n;
                let Some(e) = self.indices.get(i).and_then(|j| self.entries.get(*j)) else {
                    break;
                };
                let y = CONTENT_TOP + 29.0 + n as f32 * ROW;
                let r = rect(SIDEBAR, y, w, y + ROW);
                let active = self.selection.contains(&i);
                fill(
                    &d,
                    r,
                    if active {
                        selected
                    } else if n % 2 == 0 {
                        stripe
                    } else {
                        bg
                    },
                    0.0,
                );
                icon(gfx, &d, e, content_left, y + 4.0, 26.0, 23.0);
                let color = if active { white } else { fg };
                draw_text_left(
                    gfx,
                    &d,
                    &e.name,
                    rect(content_left + 34.0, y, name_end - 4.0, y + ROW),
                    13.0,
                    weight_normal(),
                    color,
                );
                draw_text_left(
                    gfx,
                    &d,
                    &date_label(e.modified),
                    rect(name_end + 5.0, y, date_end, y + ROW),
                    12.0,
                    weight_normal(),
                    if active { white } else { sub },
                );
                draw_text_right(
                    gfx,
                    &d,
                    &if e.directory {
                        "—".into()
                    } else {
                        size_label(e.size)
                    },
                    rect(date_end + 3.0, y, w - 12.0, y + ROW),
                    12.0,
                    weight_normal(),
                    if active { white } else { sub },
                );
                self.hits.insert(0, (r, Hit::Entry(i)));
            }
        } else if self.view == View::Columns {
            self.columns = 1;
            let cw = (w - SIDEBAR) / 3.0;
            let rows = ((bottom - CONTENT_TOP - 8.0) / 28.0).floor().max(1.0) as usize;
            self.viewport_rows = rows;
            let mut draw_row = |e: &Entry, x: f32, y: f32, active: bool| {
                if active {
                    fill(&d, rect(x + 4.0, y, x + cw - 4.0, y + 26.0), selected, 5.0);
                }
                icon(gfx, &d, e, x + 9.0, y + 3.0, 23.0, 20.0);
                draw_text_left(
                    gfx,
                    &d,
                    &e.name,
                    rect(x + 37.0, y, x + cw - 19.0, y + 26.0),
                    12.5,
                    weight_normal(),
                    if active { white } else { fg },
                );
                if e.directory {
                    draw_text_center(
                        gfx,
                        &d,
                        "›",
                        rect(x + cw - 19.0, y, x + cw - 4.0, y + 26.0),
                        15.0,
                        weight_medium(),
                        if active { white } else { sub },
                    );
                }
            };
            for (n, (i, e)) in self
                .column_data
                .parent
                .iter()
                .enumerate()
                .filter(|(_, e)| self.show_hidden || !e.hidden)
                .skip(self.column_data.parent_scroll)
                .take(rows)
                .enumerate()
            {
                let y = CONTENT_TOP + 4.0 + n as f32 * 28.0;
                let active = e.path == self.path();
                draw_row(e, SIDEBAR, y, active);
                self.hits.insert(
                    0,
                    (
                        rect(SIDEBAR, y, SIDEBAR + cw, y + 26.0),
                        Hit::ParentEntry(i),
                    ),
                );
            }
            for n in 0..rows {
                let i = self.scroll + n;
                let Some(e) = self.indices.get(i).and_then(|j| self.entries.get(*j)) else {
                    break;
                };
                let y = CONTENT_TOP + 4.0 + n as f32 * 28.0;
                draw_row(e, SIDEBAR + cw, y, self.selection.contains(&i));
                self.hits.insert(
                    0,
                    (
                        rect(SIDEBAR + cw, y, SIDEBAR + 2.0 * cw, y + 26.0),
                        Hit::Entry(i),
                    ),
                );
            }
            if self.entry().is_some_and(|e| e.directory) {
                for (n, (i, e)) in self
                    .column_data
                    .child
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| self.show_hidden || !e.hidden)
                    .skip(self.column_data.child_scroll)
                    .take(rows)
                    .enumerate()
                {
                    let y = CONTENT_TOP + 4.0 + n as f32 * 28.0;
                    draw_row(e, SIDEBAR + 2.0 * cw, y, false);
                    self.hits.insert(
                        0,
                        (rect(SIDEBAR + 2.0 * cw, y, w, y + 26.0), Hit::ChildEntry(i)),
                    );
                }
            } else if let Some(e) = self.entry().cloned() {
                let x = SIDEBAR + 2.0 * cw;
                let area = rect(x + 12.0, CONTENT_TOP + 20.0, w - 12.0, CONTENT_TOP + 132.0);
                if !self.draw_thumbnail(gfx, &d, &e, area) {
                    icon(
                        gfx,
                        &d,
                        &e,
                        (x + w - 70.0) / 2.0,
                        CONTENT_TOP + 24.0,
                        70.0,
                        70.0,
                    );
                }
                draw_text_center(
                    gfx,
                    &d,
                    &e.name,
                    rect(x + 8.0, CONTENT_TOP + 138.0, w - 8.0, CONTENT_TOP + 170.0),
                    13.0,
                    weight_semibold(),
                    fg,
                );
                draw_text_center(
                    gfx,
                    &d,
                    &size_label(e.size),
                    rect(x + 8.0, CONTENT_TOP + 171.0, w - 8.0, CONTENT_TOP + 195.0),
                    11.0,
                    weight_normal(),
                    sub,
                );
            }
            for x in [SIDEBAR + cw, SIDEBAR + 2.0 * cw] {
                line(&d, x, CONTENT_TOP, x, bottom, border, 1.0);
            }
        } else {
            self.columns = 1;
            let strip_top = (bottom - 105.0).max(CONTENT_TOP + 110.0);
            let slots = (((w - SIDEBAR - 18.0) / 86.0).floor() as usize).max(1);
            self.viewport_rows = slots;
            fill(&d, rect(SIDEBAR, strip_top, w, bottom), bar, 0.0);
            line(&d, SIDEBAR, strip_top, w, strip_top, border, 1.0);
            if let Some(e) = self.entry().cloned() {
                let preview = rect(
                    content_left + 16.0,
                    CONTENT_TOP + 12.0,
                    w - 16.0,
                    strip_top - 45.0,
                );
                if !self.draw_thumbnail(gfx, &d, &e, preview) {
                    let side = (preview.bottom - preview.top).clamp(25.0, 100.0);
                    icon(
                        gfx,
                        &d,
                        &e,
                        (preview.left + preview.right - side) / 2.0,
                        (preview.top + preview.bottom - side) / 2.0,
                        side,
                        side,
                    );
                }
                let detail = if e.directory {
                    tr(lang, "Carpeta", "Folder").to_string()
                } else {
                    format!("{} · {}", size_label(e.size), date_label(e.modified))
                };
                draw_text_center(
                    gfx,
                    &d,
                    &format!("{}  ·  {}", e.name, detail),
                    rect(content_left, strip_top - 39.0, w - 10.0, strip_top - 4.0),
                    13.0,
                    weight_medium(),
                    fg,
                );
            }
            for n in 0..slots {
                let i = self.scroll + n;
                let Some(e) = self
                    .indices
                    .get(i)
                    .and_then(|j| self.entries.get(*j))
                    .cloned()
                else {
                    break;
                };
                let x = content_left + n as f32 * 86.0;
                let r = rect(x, strip_top + 8.0, x + 80.0, bottom - 8.0);
                if self.selection.contains(&i) {
                    fill(&d, r, selected, 7.0);
                }
                icon(gfx, &d, &e, x + 18.0, strip_top + 16.0, 44.0, 42.0);
                draw_text_center(
                    gfx,
                    &d,
                    &e.name,
                    rect(x + 3.0, strip_top + 61.0, x + 77.0, bottom - 8.0),
                    10.0,
                    weight_medium(),
                    if self.selection.contains(&i) {
                        white
                    } else {
                        fg
                    },
                );
                self.hits.insert(0, (r, Hit::Entry(i)));
            }
        }
        if self.indices.is_empty() {
            let text = if self.loading {
                tr(lang, "Cargando…", "Loading…").to_string()
            } else if let Some(m) = &self.message {
                m.clone()
            } else if !self.search.is_empty() {
                tr(lang, "Sin resultados", "No results").into()
            } else {
                tr(lang, "Carpeta vacía", "Empty folder").into()
            };
            draw_text_center(
                gfx,
                &d,
                &text,
                rect(SIDEBAR + 15.0, CONTENT_TOP + 15.0, w - 15.0, bottom - 10.0),
                15.0,
                weight_medium(),
                sub,
            );
        }
        fill(&d, rect(SIDEBAR, bottom, w, h), bar, 0.0);
        line(&d, SIDEBAR, bottom, w, bottom, border, 1.0);
        let paths: Vec<_> = self.path().ancestors().map(Path::to_path_buf).collect();
        self.crumbs = paths.into_iter().rev().collect();
        let mut cx = SIDEBAR + 12.0;
        let limit = (w - 130.0).max(cx + 40.0);
        let labels: Vec<_> = self
            .crumbs
            .iter()
            .map(|p| {
                let s = p
                    .file_name()
                    .map(|v| v.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.display().to_string());
                let width = (s.chars().count() as f32 * 7.0 + 15.0).clamp(28.0, 145.0);
                (s, width)
            })
            .collect();
        let mut start = labels.len();
        let mut used = 0.0;
        while start > 0 && used + labels[start - 1].1 + 12.0 <= limit - cx {
            start -= 1;
            used += labels[start].1 + 12.0;
        }
        for (i, (s, width)) in labels.iter().enumerate().skip(start) {
            let width = *width;
            let r = rect(cx, bottom + 4.0, cx + width, h - 4.0);
            draw_text_center(gfx, &d, s, r, 11.0, weight_medium(), sub);
            self.hits.insert(0, (r, Hit::Crumb(i)));
            cx += width;
            if i + 1 < self.crumbs.len() {
                draw_text_center(
                    gfx,
                    &d,
                    "›",
                    rect(cx, bottom, cx + 12.0, h),
                    13.0,
                    weight_normal(),
                    sub,
                );
                cx += 12.0;
            }
        }
        self.hits.push((rect(SIDEBAR, bottom, w, h), Hit::Address));
        let count = format!("{} {}", self.indices.len(), tr(lang, "elementos", "items"));
        draw_text_right(
            gfx,
            &d,
            &count,
            rect(w - 125.0, bottom, w - 12.0, h),
            11.0,
            weight_normal(),
            sub,
        );
        if let Some((x, y, items)) = &self.menu {
            let mw = 218.0;
            let mh = items.len() as f32 * 28.0 + 12.0;
            let mx = x.min((w - mw - 5.0).max(0.0)).max(0.0);
            let my = y.min((h - mh - 5.0).max(0.0)).max(0.0);
            self.hits.clear();
            fill(
                &d,
                rect(mx + 2.0, my + 3.0, mx + mw + 2.0, my + mh + 3.0),
                rgba(0, 0, 0, 0.22),
                9.0,
            );
            fill(&d, rect(mx, my, mx + mw, my + mh), bar, 9.0);
            for (i, (es, en, action)) in items.iter().enumerate() {
                let r = rect(
                    mx + 5.0,
                    my + 6.0 + i as f32 * 28.0,
                    mx + mw - 5.0,
                    my + 34.0 + i as f32 * 28.0,
                );
                let active = matches!(
                    (*action, self.sort),
                    (MenuAction::SortName, Sort::Name)
                        | (MenuAction::SortModified, Sort::Modified)
                        | (MenuAction::SortSize, Sort::Size)
                );
                if active {
                    draw_text_left(
                        gfx,
                        &d,
                        "✓",
                        rect(r.left + 7.0, r.top, r.left + 24.0, r.bottom),
                        13.0,
                        weight_semibold(),
                        selected,
                    );
                }
                draw_text_left(
                    gfx,
                    &d,
                    tr(lang, es, en),
                    rect(r.left + 25.0, r.top, r.right, r.bottom),
                    13.0,
                    weight_normal(),
                    fg,
                );
                self.hits.push((r, Hit::Menu(i)));
            }
        }
        if let Some(message) = &self.message {
            let r = rect(SIDEBAR + 12.0, bottom - 39.0, w - 12.0, bottom - 5.0);
            fill(&d, r, bar, 7.0);
            draw_text_left(
                gfx,
                &d,
                message,
                rect(r.left + 10.0, r.top, r.right - 30.0, r.bottom),
                12.0,
                weight_medium(),
                fg,
            );
            draw_text_center(
                gfx,
                &d,
                "×",
                rect(r.right - 28.0, r.top, r.right, r.bottom),
                15.0,
                weight_medium(),
                sub,
            );
            self.hits.insert(
                0,
                (
                    rect(r.right - 28.0, r.top, r.right, r.bottom),
                    Hit::DismissMessage,
                ),
            );
        }
        if self.edit.is_some() || self.confirm_trash.is_some() {
            self.hits.clear();
            fill(&d, rect(0.0, 0.0, w, h), rgba(0, 0, 0, 0.27), 0.0);
            let x = (w - 420.0).max(0.0) / 2.0;
            let y = (h - 170.0).max(0.0) / 2.0;
            fill(&d, rect(x, y, x + 420.0, y + 170.0), bar, 12.0);
            let label = match self.edit.as_ref().map(|e| e.0) {
                Some(Edit::Address) => tr(lang, "Ir a la carpeta", "Go to Folder"),
                Some(Edit::Search) => tr(lang, "Buscar en esta carpeta", "Search this folder"),
                Some(Edit::NewFolder) => tr(lang, "Nueva carpeta", "New Folder"),
                Some(Edit::Rename) => tr(lang, "Renombrar elemento", "Rename Item"),
                None => tr(lang, "¿Mover a la papelera?", "Move to Trash?"),
            };
            draw_text_left(
                gfx,
                &d,
                label,
                rect(x + 20.0, y + 10.0, x + 400.0, y + 44.0),
                17.0,
                weight_semibold(),
                fg,
            );
            if let Some((_, value)) = &self.edit {
                fill(
                    &d,
                    rect(x + 20.0, y + 51.0, x + 400.0, y + 87.0),
                    selected,
                    5.0,
                );
                fill(
                    &d,
                    rect(x + 22.0, y + 53.0, x + 398.0, y + 85.0),
                    if self.edit_select_all {
                        rgba(202, 225, 255, 1.0)
                    } else {
                        bg
                    },
                    4.0,
                );
                let shown = if self.edit_select_all {
                    value.clone()
                } else {
                    let mut chars: Vec<char> = value.chars().collect();
                    chars.insert(self.edit_cursor.min(chars.len()), '▏');
                    chars
                        .into_iter()
                        .skip(self.edit_cursor.saturating_sub(40))
                        .take(48)
                        .collect()
                };
                draw_text_left(
                    gfx,
                    &d,
                    &shown,
                    rect(x + 30.0, y + 54.0, x + 391.0, y + 84.0),
                    14.0,
                    weight_normal(),
                    if self.edit_select_all {
                        rgba(35, 38, 46, 1.0)
                    } else {
                        fg
                    },
                );
            } else {
                let name = self
                    .confirm_trash
                    .as_ref()
                    .map(|paths| {
                        if paths.len() == 1 {
                            paths[0]
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        } else {
                            format!("{} {}", paths.len(), tr(lang, "elementos", "items"))
                        }
                    })
                    .unwrap_or_default();
                draw_text_left(
                    gfx,
                    &d,
                    &name,
                    rect(x + 20.0, y + 45.0, x + 400.0, y + 90.0),
                    14.0,
                    weight_normal(),
                    fg,
                );
            }
            let cancel = rect(x + 184.0, y + 113.0, x + 284.0, y + 148.0);
            let accept = rect(x + 292.0, y + 113.0, x + 400.0, y + 148.0);
            fill(&d, cancel, side, 6.0);
            fill(&d, accept, selected, 6.0);
            draw_text_center(
                gfx,
                &d,
                tr(lang, "Cancelar", "Cancel"),
                cancel,
                13.0,
                weight_medium(),
                fg,
            );
            draw_text_center(
                gfx,
                &d,
                if self.confirm_trash.is_some() {
                    tr(lang, "Mover", "Move")
                } else {
                    tr(lang, "Aceptar", "OK")
                },
                accept,
                13.0,
                weight_semibold(),
                white,
            );
            self.hits.push((cancel, Hit::EditCancel));
            self.hits.push((accept, Hit::EditAccept));
        }
        self.surface.as_ref().unwrap().end_draw_and_present(gfx);
    }
}
