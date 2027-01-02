use std::collections::HashMap;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::gfx::{
    d2d_bitmap_from_pbgra, draw_fallback_app_icon, draw_fast_bitmap, draw_ios26_liquid_glass_panel,
    draw_text_center, draw_text_left, draw_text_right, extract_app_icon_bitmap, rgba, solid_brush,
    weight_bold, weight_medium, weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::liquid_glass::{
    capture_screen_region_blurred, draw_liquid_glass_capsule, map_window_backdrop_src,
};
use crate::shared::AppAction;
use crate::shell::{
    get_dpi_scale, get_monitor_rect_for_point, launch_path, list_recent_in_dir, open_file_location,
    user_folder_path, DownloadFileEntry,
};
use crate::spring::{Spring1D, SpringConfig};

const STACK_CLASS: &str = "AetherDownloadsStackWnd";
const POP_W_DIP: f32 = 352.0;
const POP_H_DIP: f32 = 446.0;
const PAD: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StackFolder {
    Downloads,
    Desktop,
    Documents,
}

impl StackFolder {
    fn dir_path(self) -> std::path::PathBuf {
        match self {
            StackFolder::Downloads => user_folder_path("Downloads"),
            StackFolder::Desktop => user_folder_path("Desktop"),
            StackFolder::Documents => user_folder_path("Documents"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StackSortMode {
    Recent,
    Name,
    Size,
}

impl StackSortMode {
    fn next(self) -> Self {
        match self {
            StackSortMode::Recent => StackSortMode::Name,
            StackSortMode::Name => StackSortMode::Size,
            StackSortMode::Size => StackSortMode::Recent,
        }
    }

    fn label(self, lang: crate::config::Language) -> &'static str {
        match self {
            StackSortMode::Recent => tr(lang, "Recientes ▾", "Recent ▾"),
            StackSortMode::Name => tr(lang, "Nombre ▾", "Name ▾"),
            StackSortMode::Size => tr(lang, "Tamaño ▾", "Size ▾"),
        }
    }
}

pub struct DownloadsStackPopup {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<ID2D1Bitmap>,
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

    active_folder: StackFolder,
    sort_mode: StackSortMode,
    sort_rect: D2D_RECT_F,
    hovered_sort: bool,
    tab_rects: [(D2D_RECT_F, StackFolder); 3],
    items: Vec<DownloadFileEntry>,
    row_rects: Vec<D2D_RECT_F>,
    ql_rects: Vec<D2D_RECT_F>,
    footer_rect: D2D_RECT_F,
    hovered_row: Option<usize>,
    hovered_ql: Option<usize>,
    hovered_footer: bool,
    hovered_tab: Option<StackFolder>,
    icon_cache: HashMap<String, ID2D1Bitmap>,
}

impl DownloadsStackPopup {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(STACK_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(stack_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                100,
                100,
                370,
                452,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            let w_px = ((POP_W_DIP + PAD * 2.0) * dpi).round() as u32;
            let h_px = ((POP_H_DIP + PAD * 2.0) * dpi).round() as u32;
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                backdrop_pixels: None,
                backdrop_bmp: None,
                dpi_scale: dpi,
                w_px,
                h_px,
                anchor_x: 100,
                anchor_y: 100,
                visible: false,
                closing: false,
                dirty: true,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(14.0),
                last_anim: Instant::now(),
                active_folder: StackFolder::Downloads,
                sort_mode: StackSortMode::Recent,
                sort_rect: D2D_RECT_F::default(),
                hovered_sort: false,
                tab_rects: [
                    (D2D_RECT_F::default(), StackFolder::Downloads),
                    (D2D_RECT_F::default(), StackFolder::Desktop),
                    (D2D_RECT_F::default(), StackFolder::Documents),
                ],
                items: Vec::new(),
                row_rects: Vec::new(),
                ql_rects: Vec::new(),
                footer_rect: D2D_RECT_F::default(),
                hovered_row: None,
                hovered_ql: None,
                hovered_footer: false,
                hovered_tab: None,
                icon_cache: HashMap::new(),
            })
        }
    }

    pub fn prewarm(&mut self, gfx: &GfxContext) {
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            }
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

    pub fn toggle_at(&mut self, anchor_x_px: i32, dock_top_px: i32) {
        if self.visible && !self.closing {
            self.close();
            return;
        }
        let was_closing = self.visible && self.closing;
        self.items = list_recent_in_dir(&self.active_folder.dir_path(), 7);
        sort_stack_items(&mut self.items, self.sort_mode);
        self.hovered_row = None;
        self.hovered_ql = None;
        self.hovered_sort = false;
        self.hovered_footer = false;
        self.hovered_tab = None;

        let mon = get_monitor_rect_for_point(POINT { x: anchor_x_px, y: dock_top_px });
        let x = (anchor_x_px - (self.w_px as i32) / 2)
            .clamp(mon.left + 8, (mon.right - self.w_px as i32 - 8).max(mon.left));
        let y = (dock_top_px - self.h_px as i32 + (PAD * self.dpi_scale) as i32 - 8)
            .clamp(mon.top + 8, (mon.bottom - self.h_px as i32).max(mon.top));
        self.anchor_x = x;
        self.anchor_y = y;

        if !was_closing {
            self.backdrop_bmp = None;
            let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
            self.backdrop_pixels = if live_bg {
                None
            } else {
                capture_screen_region_blurred(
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
        self.dirty = true;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y + (self.slide_spring.pos * self.dpi_scale).round() as i32,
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
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        // V5.1 Velocity: keep DCompSurface & icon_cache warm in RAM for instant reopen!
        if self.icon_cache.len() > 64 {
            self.icon_cache.clear();
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn render_if_dirty(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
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
        let a_m = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_m = self.slide_spring.step(dt, slide_cfg);
        let cur_y = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;

        if self.closing {
            let a = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            if a <= 4 || (!a_m && !y_m) {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.anchor_x, cur_y, a);
            }
            return;
        }

        if !self.dirty {
            if a_m || y_m {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.alpha_spring.pos.clamp(0.05, 1.0) * 255.0).round() as u8;
                    s.present_cached_pos_alpha(self.anchor_x, cur_y, a);
                }
            }
            return;
        }
        self.dirty = false;
        self.row_rects.clear();
        self.ql_rects.clear();

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }
        if self.backdrop_bmp.is_none() {
            if let (Some((bw, bh, ref px)), Some(s)) = (&self.backdrop_pixels, self.surface.as_ref()) {
                self.backdrop_bmp = d2d_bitmap_from_pbgra(gfx, &s.d2d, *bw, *bh, px);
            }
            self.backdrop_pixels = None;
        }

        if let Some(s) = self.surface.as_ref() {
            for item in &self.items {
                if !self.icon_cache.contains_key(&item.path) {
                    if let Some(bmp) = extract_app_icon_bitmap(
                        gfx,
                        &s.d2d,
                        &item.path,
                        IconTint::Original,
                        cfg.wallpaper_accent_rgb,
                        false,
                    ) {
                        self.icon_cache.insert(item.path.clone(), bmp);
                    }
                }
            }
        }

        let card = D2D_RECT_F {
            left: PAD,
            top: PAD,
            right: PAD + POP_W_DIP,
            bottom: PAD + POP_H_DIP,
        };
        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 20.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        let light = cfg.is_light_mode();
        let [ar, ag, ab] = cfg.accent_rgb();
        if live_bg {
            crate::liquid_glass::draw_live_gpu_glass_capsule(
                gfx,
                &d2d,
                card,
                20.0,
                (cfg.glass_opacity + 0.14).min(0.84),
                light,
                [ar, ag, ab],
                None,
                false,
            );
        } else if let Some(bmp) = self.backdrop_bmp.as_ref() {
            let sz = unsafe { bmp.GetSize() };
            let src = map_window_backdrop_src(
                card,
                POP_W_DIP + PAD * 2.0,
                POP_H_DIP + PAD * 2.0,
                sz.width,
                sz.height,
            );
            draw_liquid_glass_capsule(
                gfx,
                &d2d,
                Some((bmp, src)),
                card,
                20.0,
                (cfg.glass_opacity + 0.14).min(0.88),
                light,
                [ar, ag, ab],
                None,
                false,
            );
        } else {
            draw_ios26_liquid_glass_panel(gfx, &d2d, card, 20.0, [ar, ag, ab], light);
        }

        // 3-Tab macOS Folder Stack Segmented Bar (Downloads | Desktop | Documents)
        let lang = cfg.language;
        let tab_bar = D2D_RECT_F {
            left: card.left + 12.0,
            top: card.top + 12.0,
            right: card.right - 12.0,
            bottom: card.top + 42.0,
        };
        if let Some(tbg) = solid_brush(&d2d, rgba(255, 255, 255, 0.065)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tab_bar, radiusX: 10.0, radiusY: 10.0 }, &tbg); }
        }
        let folders = [
            (StackFolder::Downloads, tr(lang, "Descargas", "Downloads")),
            (StackFolder::Desktop, tr(lang, "Escritorio", "Desktop")),
            (StackFolder::Documents, tr(lang, "Documentos", "Documents")),
        ];
        let tw = (tab_bar.right - tab_bar.left - 6.0) / 3.0;
        for (i, &(f, lbl)) in folders.iter().enumerate() {
            let tr_r = D2D_RECT_F {
                left: tab_bar.left + 3.0 + i as f32 * tw,
                top: tab_bar.top + 3.0,
                right: tab_bar.left + 3.0 + (i + 1) as f32 * tw,
                bottom: tab_bar.bottom - 3.0,
            };
            self.tab_rects[i] = (tr_r, f);
            let is_cur = self.active_folder == f;
            let is_hov = self.hovered_tab == Some(f);
            if is_cur || is_hov {
                let col = if is_cur { rgba(ar, ag, ab, 0.34) } else { rgba(255, 255, 255, 0.09) };
                if let Some(tb) = solid_brush(&d2d, col) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tr_r, radiusX: 7.5, radiusY: 7.5 }, &tb); }
                }
            }
            draw_text_center(
                gfx, &d2d, lbl, tr_r, 11.4,
                if is_cur { weight_bold() } else { weight_medium() },
                if is_cur { rgba(255, 255, 255, 0.98) } else { rgba(255, 255, 255, 0.58) },
            );
        }

        // Subheader count + interactive 3-mode Sort cycle pill!
        draw_text_left(
            gfx, &d2d,
            match self.active_folder {
                StackFolder::Downloads => tr(lang, "ARCHIVOS RECIENTES", "RECENT FILES"),
                StackFolder::Desktop => tr(lang, "EN TU ESCRITORIO", "ON YOUR DESKTOP"),
                StackFolder::Documents => tr(lang, "DOCUMENTOS RECIENTES", "RECENT DOCUMENTS"),
            },
            D2D_RECT_F { left: card.left + 16.0, top: card.top + 48.0, right: card.right - 138.0, bottom: card.top + 64.0 },
            9.6, weight_bold(), rgba(255, 255, 255, 0.42),
        );
        let sr = D2D_RECT_F { left: card.right - 90.0, top: card.top + 47.0, right: card.right - 14.0, bottom: card.top + 64.0 };
        self.sort_rect = sr;
        if let Some(sb) = solid_brush(&d2d, rgba(255, 255, 255, if self.hovered_sort { 0.16 } else { 0.075 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 6.5, radiusY: 6.5 }, &sb); }
        }
        draw_text_center(gfx, &d2d, self.sort_mode.label(lang), sr, 9.2, weight_semibold(), rgba(214, 232, 255, 0.90));
        draw_text_right(
            gfx,
            &d2d,
            &format!("{}", self.items.len()),
            D2D_RECT_F { left: sr.left - 34.0, top: card.top + 48.0, right: sr.left - 6.0, bottom: card.top + 64.0 },
            9.6,
            weight_semibold(),
            rgba(255, 255, 255, 0.44),
        );

        let mut y = card.top + 68.0;
        let row_h = 46.0;
        if self.items.is_empty() {
            draw_text_center(
                gfx,
                &d2d,
                tr(lang, "Esta carpeta está vacía", "This folder is empty"),
                D2D_RECT_F { left: card.left + 16.0, top: y + 40.0, right: card.right - 16.0, bottom: y + 90.0 },
                12.5,
                weight_medium(),
                rgba(255, 255, 255, 0.45),
            );
        } else {
            for (i, item) in self.items.iter().enumerate() {
                let row = D2D_RECT_F {
                    left: card.left + 10.0,
                    top: y,
                    right: card.right - 10.0,
                    bottom: y + row_h - 4.0,
                };
                let ql_r = D2D_RECT_F {
                    left: row.right - 52.0,
                    top: row.top + 10.0,
                    right: row.right - 8.0,
                    bottom: row.bottom - 10.0,
                };
                self.row_rects.push(row);
                self.ql_rects.push(ql_r);
                let row_hov = self.hovered_row == Some(i);
                if row_hov {
                    if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.10)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 10.0, radiusY: 10.0 }, &hb); }
                    }
                }
                let ir = D2D_RECT_F { left: row.left + 8.0, top: row.top + 7.0, right: row.left + 36.0, bottom: row.top + 35.0 };
                if let Some(bmp) = self.icon_cache.get(&item.path) {
                    draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                } else {
                    draw_fallback_app_icon(gfx, &d2d, ir, 7.0, &item.name, rgba(56, 152, 255, 0.92));
                }
                let txt_right = if row_hov { ql_r.left - 6.0 } else { row.right - 48.0 };
                draw_text_left(
                    gfx,
                    &d2d,
                    &item.name,
                    D2D_RECT_F { left: ir.right + 10.0, top: row.top + 4.0, right: txt_right, bottom: row.top + 23.0 },
                    12.4,
                    weight_semibold(),
                    rgba(255, 255, 255, 0.95),
                );
                let sz_str = if item.is_dir {
                    tr(lang, "Carpeta", "Folder").to_string()
                } else {
                    format_file_size(item.size_bytes)
                };
                let ago_str = format_relative_time(item.modified_secs_ago, lang);
                draw_text_left(
                    gfx,
                    &d2d,
                    &format!("{}  ·  {}", sz_str, ago_str),
                    D2D_RECT_F { left: ir.right + 10.0, top: row.top + 22.0, right: txt_right, bottom: row.bottom - 2.0 },
                    10.5,
                    weight_normal(),
                    rgba(255, 255, 255, 0.48),
                );
                if row_hov {
                    let ql_hov = self.hovered_ql == Some(i);
                    if let Some(qb) = solid_brush(&d2d, rgba(ar, ag, ab, if ql_hov { 0.48 } else { 0.24 })) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ql_r, radiusX: 7.5, radiusY: 7.5 }, &qb); }
                    }
                    draw_text_center(gfx, &d2d, tr(lang, "Vista", "Look"), ql_r, 9.4, weight_bold(), rgba(235, 245, 255, 0.98));
                } else {
                    let (tag, [tr_, tg_, tb_]) = stack_ext_badge(&item.name, item.is_dir);
                    let br = D2D_RECT_F { left: row.right - 44.0, top: row.top + 12.0, right: row.right - 8.0, bottom: row.bottom - 12.0 };
                    if let Some(bb) = solid_brush(&d2d, rgba(tr_, tg_, tb_, 0.18)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: br, radiusX: 6.0, radiusY: 6.0 }, &bb); }
                    }
                    draw_text_center(gfx, &d2d, &tag, br, 8.6, weight_bold(), rgba(tr_, tg_, tb_, 0.96));
                }
                y += row_h;
            }
        }

        // Footer CTA: Open Downloads in Finder / Explorer
        let foot = D2D_RECT_F {
            left: card.left + 12.0,
            top: card.bottom - 42.0,
            right: card.right - 12.0,
            bottom: card.bottom - 10.0,
        };
        self.footer_rect = foot;
        let fcol = if self.hovered_footer {
            rgba(ar, ag, ab, 0.34)
        } else {
            rgba(255, 255, 255, 0.08)
        };
        if let Some(fb) = solid_brush(&d2d, fcol) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: foot, radiusX: 10.0, radiusY: 10.0 }, &fb); }
        }
        let foot_lbl = match self.active_folder {
            StackFolder::Downloads => tr(lang, "Abrir Descargas en Explorador  →", "Open Downloads in Explorer  →"),
            StackFolder::Desktop => tr(lang, "Abrir Escritorio en Explorador  →", "Open Desktop in Explorer  →"),
            StackFolder::Documents => tr(lang, "Abrir Documentos en Explorador  →", "Open Documents in Explorer  →"),
        };
        draw_text_center(
            gfx,
            &d2d,
            foot_lbl,
            foot,
            12.0,
            weight_semibold(),
            rgba(132, 198, 255, 0.98),
        );

        if let Some(s) = self.surface.as_ref() {
            let a = (self.alpha_spring.pos.clamp(0.05, 1.0) * 255.0).round() as u8;
            s.end_draw_and_present_pos_alpha(self.anchor_x, cur_y, a);
        }
    }

    pub fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM, actions: &mut Vec<AppAction>) {
        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE && self.visible {
                    self.close();
                }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    self.close();
                } else if vk == VK_SPACE.0 {
                    if let Some(idx) = self.hovered_row {
                        if let Some(item) = self.items.get(idx).cloned() {
                            self.close();
                            actions.push(AppAction::OpenQuickLook(item.path));
                        }
                    }
                }
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let mut next_row = None;
                for (i, r) in self.row_rects.iter().enumerate() {
                    if lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom {
                        next_row = Some(i);
                        break;
                    }
                }
                let mut next_ql = None;
                for (i, r) in self.ql_rects.iter().enumerate() {
                    if lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom {
                        next_ql = Some(i);
                        break;
                    }
                }
                let next_sort = lx >= self.sort_rect.left
                    && lx <= self.sort_rect.right
                    && ly >= self.sort_rect.top
                    && ly <= self.sort_rect.bottom;
                let next_foot = lx >= self.footer_rect.left
                    && lx <= self.footer_rect.right
                    && ly >= self.footer_rect.top
                    && ly <= self.footer_rect.bottom;
                let mut next_tab = None;
                for &(tr_r, f) in &self.tab_rects {
                    if lx >= tr_r.left && lx <= tr_r.right && ly >= tr_r.top && ly <= tr_r.bottom {
                        next_tab = Some(f);
                        break;
                    }
                }
                if next_row != self.hovered_row
                    || next_ql != self.hovered_ql
                    || next_sort != self.hovered_sort
                    || next_foot != self.hovered_footer
                    || next_tab != self.hovered_tab
                {
                    self.hovered_row = next_row;
                    self.hovered_ql = next_ql;
                    self.hovered_sort = next_sort;
                    self.hovered_footer = next_foot;
                    self.hovered_tab = next_tab;
                    self.dirty = true;
                }
            }
            WM_LBUTTONDOWN => {
                if self.hovered_sort {
                    self.sort_mode = self.sort_mode.next();
                    sort_stack_items(&mut self.items, self.sort_mode);
                    self.dirty = true;
                } else if let Some(f) = self.hovered_tab {
                    if f != self.active_folder {
                        self.active_folder = f;
                        self.items = list_recent_in_dir(&f.dir_path(), 7);
                        sort_stack_items(&mut self.items, self.sort_mode);
                        self.hovered_row = None;
                        self.hovered_ql = None;
                        self.dirty = true;
                    }
                } else if self.hovered_footer {
                    let dir = self.active_folder.dir_path();
                    self.close();
                    launch_path(&dir.to_string_lossy(), "");
                } else if let Some(idx) = self.hovered_ql {
                    if let Some(item) = self.items.get(idx).cloned() {
                        self.close();
                        actions.push(AppAction::OpenQuickLook(item.path));
                    }
                } else if let Some(idx) = self.hovered_row {
                    if let Some(item) = self.items.get(idx).cloned() {
                        self.close();
                        launch_path(&item.path, "");
                    }
                }
            }
            WM_RBUTTONUP => {
                if let Some(idx) = self.hovered_row {
                    if let Some(item) = self.items.get(idx).cloned() {
                        self.close();
                        open_file_location(&item.path);
                    }
                }
            }
            _ => {}
        }
    }
}

fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn format_relative_time(secs: u64, lang: crate::config::Language) -> String {
    if secs < 60 {
        tr(lang, "ahora", "just now").to_string()
    } else if secs < 3600 {
        let m = secs / 60;
        match lang {
            crate::config::Language::Es => format!("hace {} min", m),
            crate::config::Language::En => format!("{}m ago", m),
        }
    } else if secs < 86400 {
        let h = secs / 3600;
        match lang {
            crate::config::Language::Es => format!("hace {} h", h),
            crate::config::Language::En => format!("{}h ago", h),
        }
    } else {
        let d = secs / 86400;
        match lang {
            crate::config::Language::Es => format!("hace {} d", d),
            crate::config::Language::En => format!("{}d ago", d),
        }
    }
}

fn sort_stack_items(items: &mut [DownloadFileEntry], mode: StackSortMode) {
    match mode {
        StackSortMode::Recent => items.sort_by_key(|e| e.modified_secs_ago),
        StackSortMode::Name => items.sort_by_key(|e| e.name.to_lowercase()),
        StackSortMode::Size => items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes)),
    }
}

fn stack_ext_badge(name: &str, is_dir: bool) -> (String, [u8; 3]) {
    if is_dir {
        return ("DIR".into(), [56, 189, 248]);
    }
    let ext = std::path::Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => (ext.to_uppercase(), [191, 90, 242]),
        "pdf" => ("PDF".into(), [255, 69, 58]),
        "zip" | "rar" | "7z" | "tar" | "gz" => (ext.to_uppercase(), [255, 159, 10]),
        "msi" | "exe" => (ext.to_uppercase(), [48, 209, 88]),
        "mp4" | "mkv" | "mov" | "mp3" | "wav" => (ext.to_uppercase(), [255, 55, 95]),
        "" => ("DOC".into(), [152, 162, 184]),
        other => (other.chars().take(4).collect::<String>().to_uppercase(), [100, 210, 255]),
    }
}

unsafe extern "system" fn stack_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE | WM_KEYDOWN | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONUP => {
            crate::dispatch_stack_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Language;

    #[test]
    fn stack_sort_modes_and_extension_badges_work() {
        let mut items = vec![
            DownloadFileEntry { name: "zeta.pdf".into(), path: "".into(), size_bytes: 500, is_dir: false, modified_secs_ago: 10 },
            DownloadFileEntry { name: "alpha.png".into(), path: "".into(), size_bytes: 9000, is_dir: false, modified_secs_ago: 60 },
            DownloadFileEntry { name: "installer.msi".into(), path: "".into(), size_bytes: 2000, is_dir: false, modified_secs_ago: 30 },
        ];
        sort_stack_items(&mut items, StackSortMode::Name);
        assert_eq!(items[0].name, "alpha.png");
        sort_stack_items(&mut items, StackSortMode::Size);
        assert_eq!(items[0].name, "alpha.png");
        assert_eq!(items[1].name, "installer.msi");
        sort_stack_items(&mut items, StackSortMode::Recent);
        assert_eq!(items[0].name, "zeta.pdf");

        assert_eq!(stack_ext_badge("doc.pdf", false).0, "PDF");
        assert_eq!(stack_ext_badge("Folder", true).0, "DIR");
        assert_eq!(stack_ext_badge("photo.webp", false).0, "WEBP");
    }

    #[test]
    fn stack_relative_time_and_file_size_format_bilingually() {
        assert_eq!(format_relative_time(12, Language::Es), "ahora");
        assert_eq!(format_relative_time(12, Language::En), "just now");
        assert_eq!(format_relative_time(300, Language::Es), "hace 5 min");
        assert_eq!(format_relative_time(7200, Language::En), "2h ago");
        assert_eq!(format_file_size(1536), "1.5 KB");
    }
}
