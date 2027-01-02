use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW, SetWindowPos,
    ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig};
use crate::gfx::{
    draw_soft_shadow, draw_text_left, linear_gradient_brush, rgba, solid_brush, weight_bold,
    weight_medium, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shared::AppAction;
use crate::shell::{copy_text_to_clipboard, get_dpi_scale, get_monitor_rect_for_point};

const PICKER_CLASS: &str = "AetherColorPickerLoupeWnd";
const CARD_W: f32 = 212.0;
const CARD_H: f32 = 86.0;
const PAD: f32 = 12.0;
const GRID_N: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorCopyFormat {
    Hex,
    Rgb,
    Hsl,
    CssRgb,
}

impl ColorCopyFormat {
    pub fn next(self) -> Self {
        match self {
            ColorCopyFormat::Hex => ColorCopyFormat::Rgb,
            ColorCopyFormat::Rgb => ColorCopyFormat::Hsl,
            ColorCopyFormat::Hsl => ColorCopyFormat::CssRgb,
            ColorCopyFormat::CssRgb => ColorCopyFormat::Hex,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            ColorCopyFormat::Hex => "HEX",
            ColorCopyFormat::Rgb => "RGB",
            ColorCopyFormat::Hsl => "HSL",
            ColorCopyFormat::CssRgb => "CSS",
        }
    }
}

pub fn format_color_copy(rgb: [u8; 3], fmt: ColorCopyFormat) -> String {
    let [r, g, b] = rgb;
    match fmt {
        ColorCopyFormat::Hex => format!("#{:02X}{:02X}{:02X}", r, g, b),
        ColorCopyFormat::Rgb => format!("rgb({}, {}, {})", r, g, b),
        ColorCopyFormat::Hsl => {
            let (h, s, l) = rgb_to_hsl(r, g, b);
            format!("hsl({}deg, {}%, {}%)", h, s, l)
        }
        ColorCopyFormat::CssRgb => format!("rgb({} {} {})", r, g, b),
    }
}

pub struct ColorPickerLoupe {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    pub active: bool,
    copy_fmt: ColorCopyFormat,
    last_cursor: (i32, i32),
    prev_lbtn: bool,
    prev_rbtn: bool,
    prev_esc: bool,
    prev_tab: bool,
    pixels: [[u8; 3]; GRID_N * GRID_N],
    center_rgb: [u8; 3],
}

impl ColorPickerLoupe {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(PICKER_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(picker_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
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
                236,
                110,
                None,
                None,
                hinst,
                None,
            )?;

            let dpi = get_dpi_scale(hwnd);
            let w_px = ((CARD_W + PAD * 2.0) * dpi).round() as i32;
            let h_px = ((CARD_H + PAD * 2.0) * dpi).round() as i32;
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, w_px, h_px, SWP_NOACTIVATE);
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                dpi_scale: dpi,
                w_px: w_px as u32,
                h_px: h_px as u32,
                active: false,
                copy_fmt: ColorCopyFormat::Hex,
                last_cursor: (-9999, -9999),
                prev_lbtn: true,
                prev_rbtn: true,
                prev_esc: true,
                prev_tab: false,
                pixels: [[24, 28, 38]; GRID_N * GRID_N],
                center_rgb: [10, 132, 255],
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.active
    }

    pub fn start(&mut self) {
        self.active = true;
        self.last_cursor = (-9999, -9999);
        // Latch current button state so the click that opened the picker doesn't immediately commit
        unsafe {
            self.prev_lbtn = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
            self.prev_rbtn = (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0;
            self.prev_esc = (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0;
            self.prev_tab = (GetAsyncKeyState(VK_TAB.0 as i32) as u16 & 0x8000) != 0;
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn stop(&mut self) {
        self.active = false;
        self.surface = None; // 0 MB RAM while inactive!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        if !self.active {
            return;
        }

        let (lbtn, rbtn, esc, tab) = unsafe {
            (
                (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_TAB.0 as i32) as u16 & 0x8000) != 0,
            )
        };
        let l_pressed = lbtn && !self.prev_lbtn;
        let r_pressed = rbtn && !self.prev_rbtn;
        let esc_pressed = esc && !self.prev_esc;
        let tab_pressed = tab && !self.prev_tab;
        self.prev_lbtn = lbtn;
        self.prev_rbtn = rbtn;
        self.prev_esc = esc;
        self.prev_tab = tab;

        if r_pressed || esc_pressed {
            self.stop();
            return;
        }
        if tab_pressed {
            self.copy_fmt = self.copy_fmt.next();
            self.last_cursor = (-9999, -9999);
        }

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }

        if l_pressed {
            self.sample_grid(pt.x, pt.y);
            let out = format_color_copy(self.center_rgb, self.copy_fmt);
            copy_text_to_clipboard(&out);
            actions.push(AppAction::ShowIslandToast(
                format!("{} {}", out, tr(cfg.language, "copiado", "copied")),
                self.center_rgb,
            ));
            self.stop();
            return;
        }

        // Only resample & repaint when cursor moves (or on very first active frame)
        if (pt.x, pt.y) == self.last_cursor && self.surface.is_some() {
            return;
        }
        self.last_cursor = (pt.x, pt.y);
        self.sample_grid(pt.x, pt.y);

        // Position loupe neatly beside cursor on whichever monitor the cursor currently sits on!
        let mon = get_monitor_rect_for_point(pt);
        let off = (22.0 * self.dpi_scale).round() as i32;
        let mut wx = pt.x + off;
        let mut wy = pt.y + off;
        if wx + self.w_px as i32 > mon.right - 6 {
            wx = pt.x - self.w_px as i32 - off + 8;
        }
        if wy + self.h_px as i32 > mon.bottom - 6 {
            wy = pt.y - self.h_px as i32 - off + 8;
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                wx,
                wy,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }

        let card = D2D_RECT_F {
            left: PAD,
            top: PAD,
            right: PAD + CARD_W,
            bottom: PAD + CARD_H,
        };
        let d2d = {
            let s = self.surface.as_ref().unwrap();
            s.begin_draw()
        };

        // Liquid-Glass floating macOS loupe card
        draw_soft_shadow(&d2d, card, 16.0, 10.0, 4.5, 0.56);
        let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 16.0, radiusY: 16.0 };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left, y: card.top },
            D2D_POINT_2F { x: card.left, y: card.bottom },
            rgba(18, 20, 30, 0.96),
            rgba(10, 12, 18, 0.98),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if let Some(bd) = solid_brush(&d2d, rgba(255, 255, 255, 0.22)) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.0, None); }
        }

        // Left: Crisp 7x7 magnified live pixel loupe (63x63 DIP, 9 DIP per pixel)
        let cell = 9.0f32;
        let gx0 = card.left + 11.0;
        let gy0 = card.top + (CARD_H - cell * GRID_N as f32) * 0.5;
        let grid_r = D2D_RECT_F {
            left: gx0,
            top: gy0,
            right: gx0 + cell * GRID_N as f32,
            bottom: gy0 + cell * GRID_N as f32,
        };
        for row in 0..GRID_N {
            for col in 0..GRID_N {
                let [r, g, b] = self.pixels[row * GRID_N + col];
                let pr = D2D_RECT_F {
                    left: gx0 + col as f32 * cell,
                    top: gy0 + row as f32 * cell,
                    right: gx0 + (col + 1) as f32 * cell,
                    bottom: gy0 + (row + 1) as f32 * cell,
                };
                if let Some(pb) = solid_brush(&d2d, rgba(r, g, b, 1.0)) {
                    unsafe { d2d.FillRectangle(&pr, &pb); }
                }
            }
        }
        if let Some(gb) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
            for i in 1..GRID_N {
                let f = i as f32 * cell;
                unsafe {
                    d2d.DrawLine(D2D_POINT_2F { x: gx0 + f, y: gy0 }, D2D_POINT_2F { x: gx0 + f, y: grid_r.bottom }, &gb, 0.5, None);
                    d2d.DrawLine(D2D_POINT_2F { x: gx0, y: gy0 + f }, D2D_POINT_2F { x: grid_r.right, y: gy0 + f }, &gb, 0.5, None);
                }
            }
        }
        if let Some(ob) = solid_brush(&d2d, rgba(255, 255, 255, 0.42)) {
            unsafe { d2d.DrawRectangle(&grid_r, &ob, 1.0, None); }
        }
        // High-contrast center pixel target reticle
        let c_idx = GRID_N / 2;
        let cr = D2D_RECT_F {
            left: gx0 + c_idx as f32 * cell,
            top: gy0 + c_idx as f32 * cell,
            right: gx0 + (c_idx + 1) as f32 * cell,
            bottom: gy0 + (c_idx + 1) as f32 * cell,
        };
        let [cr_r, cr_g, cr_b] = self.center_rgb;
        let luma = 0.299 * cr_r as f32 + 0.587 * cr_g as f32 + 0.114 * cr_b as f32;
        let reticle_col = if luma > 150.0 { rgba(0, 0, 0, 0.96) } else { rgba(255, 255, 255, 0.99) };
        if let Some(rb) = solid_brush(&d2d, reticle_col) {
            unsafe { d2d.DrawRectangle(&cr, &rb, 1.8, None); }
        }

        // Right: Live Color Swatch + HEX + RGB + HSL
        let tx = grid_r.right + 12.0;
        let sw_r = D2D_RECT_F { left: tx, top: card.top + 12.0, right: tx + 16.0, bottom: card.top + 28.0 };
        if let Some(sb) = solid_brush(&d2d, rgba(cr_r, cr_g, cr_b, 1.0)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sw_r, radiusX: 5.0, radiusY: 5.0 }, &sb); }
        }
        if let Some(sbd) = solid_brush(&d2d, rgba(255, 255, 255, 0.40)) {
            unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sw_r, radiusX: 5.0, radiusY: 5.0 }, &sbd, 0.9, None); }
        }

        let hex = format!("#{:02X}{:02X}{:02X}", cr_r, cr_g, cr_b);
        let [ar, ag, ab] = cfg.accent_rgb();
        let active_col = rgba(ar.saturating_add(40), ag.saturating_add(40), ab.saturating_add(40), 1.0);
        draw_text_left(
            gfx, &d2d, &hex,
            D2D_RECT_F { left: sw_r.right + 8.0, top: card.top + 10.0, right: card.right - 10.0, bottom: card.top + 30.0 },
            15.0, weight_bold(),
            if self.copy_fmt == ColorCopyFormat::Hex { active_col } else { rgba(255, 255, 255, 0.96) },
        );
        draw_text_left(
            gfx, &d2d,
            if self.copy_fmt == ColorCopyFormat::CssRgb {
                format!("rgb({} {} {})", cr_r, cr_g, cr_b)
            } else {
                format!("rgb({}, {}, {})", cr_r, cr_g, cr_b)
            }.as_str(),
            D2D_RECT_F { left: tx, top: card.top + 32.0, right: card.right - 10.0, bottom: card.top + 48.0 },
            10.8, weight_semibold(),
            if matches!(self.copy_fmt, ColorCopyFormat::Rgb | ColorCopyFormat::CssRgb) { active_col } else { rgba(255, 255, 255, 0.72) },
        );
        let (h, s, l) = rgb_to_hsl(cr_r, cr_g, cr_b);
        draw_text_left(
            gfx, &d2d, &format!("hsl({}°, {}%, {}%)", h, s, l),
            D2D_RECT_F { left: tx, top: card.top + 48.0, right: card.right - 10.0, bottom: card.top + 63.0 },
            10.4, weight_medium(),
            if self.copy_fmt == ColorCopyFormat::Hsl { active_col } else { rgba(255, 255, 255, 0.56) },
        );
        let hint = format!(
            "{} {} · Tab",
            tr(cfg.language, "Clic:", "Click:"),
            self.copy_fmt.tag()
        );
        draw_text_left(
            gfx, &d2d, &hint,
            D2D_RECT_F { left: tx, top: card.bottom - 20.0, right: card.right - 10.0, bottom: card.bottom - 6.0 },
            9.4, weight_medium(), rgba(132, 194, 255, 0.90),
        );

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present(gfx);
        }
    }

    /// Ultra-fast 1-BitBlt 7x7 screen capture into a tiny 32-bit top-down DIB (~0.08 ms!)
    fn sample_grid(&mut self, cx: i32, cy: i32) {
        let half = (GRID_N / 2) as i32;
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: GRID_N as i32,
                    biHeight: -(GRID_N as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            if let Ok(hbmp) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                let old = SelectObject(mem_dc, hbmp);
                let _ = BitBlt(
                    mem_dc,
                    0,
                    0,
                    GRID_N as i32,
                    GRID_N as i32,
                    screen_dc,
                    cx - half,
                    cy - half,
                    SRCCOPY,
                );
                if !bits.is_null() {
                    let slice = std::slice::from_raw_parts(bits as *const u8, GRID_N * GRID_N * 4);
                    for i in 0..(GRID_N * GRID_N) {
                        let b = slice[i * 4];
                        let g = slice[i * 4 + 1];
                        let r = slice[i * 4 + 2];
                        self.pixels[i] = [r, g, b];
                    }
                    self.center_rgb = self.pixels[(GRID_N / 2) * GRID_N + (GRID_N / 2)];
                }
                SelectObject(mem_dc, old);
                let _ = DeleteObject(hbmp);
            }
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
        }
    }
}

pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-4 {
        return (0, 0, (l * 100.0).round() as u8);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let mut h = if (max - rf).abs() < 1e-4 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-4 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h *= 60.0;
    (h.round().rem_euclid(360.0) as u16, (s * 100.0).round() as u8, (l * 100.0).round() as u8)
}

unsafe extern "system" fn picker_wnd_proc(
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
    fn rgb_to_hsl_matches_primaries() {
        assert_eq!(rgb_to_hsl(255, 0, 0), (0, 100, 50));
        assert_eq!(rgb_to_hsl(0, 255, 0), (120, 100, 50));
        assert_eq!(rgb_to_hsl(0, 0, 255), (240, 100, 50));
        assert_eq!(rgb_to_hsl(255, 255, 255), (0, 0, 100));
        assert_eq!(rgb_to_hsl(0, 0, 0), (0, 0, 0));
    }

    #[test]
    fn rgb_to_hsl_handles_secondary_colors_and_grays() {
        assert_eq!(rgb_to_hsl(255, 255, 0), (60, 100, 50));
        assert_eq!(rgb_to_hsl(0, 255, 255), (180, 100, 50));
        assert_eq!(rgb_to_hsl(255, 0, 255), (300, 100, 50));
        let (h, s, l) = rgb_to_hsl(128, 128, 128);
        assert_eq!(h, 0);
        assert_eq!(s, 0);
        assert!((49..=51).contains(&l));
    }

    #[test]
    fn color_copy_format_cycles_all_four_and_formats_accurately() {
        let mut f = ColorCopyFormat::Hex;
        for _ in 0..4 {
            assert!(!f.tag().is_empty());
            f = f.next();
        }
        assert_eq!(f, ColorCopyFormat::Hex);

        let c = [10, 132, 255];
        assert_eq!(format_color_copy(c, ColorCopyFormat::Hex), "#0A84FF");
        assert_eq!(format_color_copy(c, ColorCopyFormat::Rgb), "rgb(10, 132, 255)");
        assert_eq!(format_color_copy(c, ColorCopyFormat::CssRgb), "rgb(10 132 255)");
        assert!(format_color_copy(c, ColorCopyFormat::Hsl).starts_with("hsl("));
    }
}
