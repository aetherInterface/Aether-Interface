use std::collections::HashMap;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::gfx::{
    draw_fallback_app_icon, draw_fast_bitmap, draw_soft_shadow, draw_text_center, draw_text_left,
    draw_text_right, extract_app_icon_bitmap, linear_gradient_brush, rgba, solid_brush,
    weight_bold, weight_medium, weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shell::{
    get_dpi_scale, get_primary_monitor_rect, launch_path, list_recent_in_dir, open_file_location,
    user_folder_path, DownloadFileEntry,
};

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

pub struct DownloadsStackPopup {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    pub visible: bool,
    pub dirty: bool,
    fade_alpha: f32,
    last_anim: Instant,

    active_folder: StackFolder,
    tab_rects: [(D2D_RECT_F, StackFolder); 3],
    items: Vec<DownloadFileEntry>,
    row_rects: Vec<D2D_RECT_F>,
    footer_rect: D2D_RECT_F,
    hovered_row: Option<usize>,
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
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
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
                dpi_scale: dpi,
                w_px,
                h_px,
                visible: false,
                dirty: true,
                fade_alpha: 1.0,
                last_anim: Instant::now(),
                active_folder: StackFolder::Downloads,
                tab_rects: [
                    (D2D_RECT_F::default(), StackFolder::Downloads),
                    (D2D_RECT_F::default(), StackFolder::Desktop),
                    (D2D_RECT_F::default(), StackFolder::Documents),
                ],
                items: Vec::new(),
                row_rects: Vec::new(),
                footer_rect: D2D_RECT_F::default(),
                hovered_row: None,
                hovered_footer: false,
                hovered_tab: None,
                icon_cache: HashMap::new(),
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.visible && self.fade_alpha < 0.995
    }

    pub fn toggle_at(&mut self, anchor_x_px: i32, dock_top_px: i32) {
        if self.visible {
            self.close();
            return;
        }
        self.items = list_recent_in_dir(&self.active_folder.dir_path(), 7);
        self.hovered_row = None;
        self.hovered_footer = false;
        self.hovered_tab = None;
        self.visible = true;
        self.fade_alpha = 0.08;
        self.last_anim = Instant::now();
        self.dirty = true;

        let mon = get_primary_monitor_rect();
        let x = (anchor_x_px - (self.w_px as i32) / 2)
            .clamp(mon.left + 8, (mon.right - self.w_px as i32 - 8).max(mon.left));
        let y = (dock_top_px - self.h_px as i32 + (PAD * self.dpi_scale) as i32 - 8)
            .clamp(mon.top + 8, (mon.bottom - self.h_px as i32).max(mon.top));

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y,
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
        self.visible = false;
        self.surface = None; // 0 MB RAM while closed!
        self.icon_cache.clear();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn render_if_dirty(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        if !self.visible {
            return;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_anim).as_secs_f32().clamp(0.001, 0.033);
        self.last_anim = now;
        let mut fade_moved = false;
        if self.fade_alpha < 0.995 {
            self.fade_alpha += (1.0 - self.fade_alpha) * (1.0 - (-24.0 * dt).exp());
            if self.fade_alpha >= 0.995 {
                self.fade_alpha = 1.0;
            }
            fade_moved = true;
        }
        if !self.dirty {
            if fade_moved {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.fade_alpha.clamp(0.05, 1.0) * 255.0).round() as u8;
                    s.present_cached_alpha(a);
                }
            }
            return;
        }
        self.dirty = false;
        self.row_rects.clear();

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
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
        let d2d = {
            let s = self.surface.as_ref().unwrap();
            s.begin_draw();
            s.d2d.clone()
        };

        draw_soft_shadow(&d2d, card, 18.0, 12.0, 5.0, 0.58);
        let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 18.0, radiusY: 18.0 };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left, y: card.top },
            D2D_POINT_2F { x: card.left, y: card.bottom },
            rgba(22, 25, 36, 0.96),
            rgba(12, 14, 22, 0.98),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if let Some(bd) = solid_brush(&d2d, rgba(255, 255, 255, 0.20)) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.0, None); }
        }

        // 3-Tab macOS Folder Stack Segmented Bar (Downloads | Desktop | Documents)
        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();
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

        // Subheader count + divider
        draw_text_left(
            gfx, &d2d,
            match self.active_folder {
                StackFolder::Downloads => tr(lang, "ARCHIVOS RECIENTES", "RECENT FILES"),
                StackFolder::Desktop => tr(lang, "EN TU ESCRITORIO", "ON YOUR DESKTOP"),
                StackFolder::Documents => tr(lang, "DOCUMENTOS RECIENTES", "RECENT DOCUMENTS"),
            },
            D2D_RECT_F { left: card.left + 16.0, top: card.top + 48.0, right: card.right - 88.0, bottom: card.top + 64.0 },
            9.6, weight_bold(), rgba(255, 255, 255, 0.42),
        );
        draw_text_right(
            gfx,
            &d2d,
            &format!("{} {}", self.items.len(), tr(lang, "elem.", "items")),
            D2D_RECT_F { left: card.right - 92.0, top: card.top + 48.0, right: card.right - 16.0, bottom: card.top + 64.0 },
            9.8,
            weight_medium(),
            rgba(255, 255, 255, 0.46),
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
                self.row_rects.push(row);
                if self.hovered_row == Some(i) {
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
                draw_text_left(
                    gfx,
                    &d2d,
                    &item.name,
                    D2D_RECT_F { left: ir.right + 10.0, top: row.top + 4.0, right: row.right - 10.0, bottom: row.top + 23.0 },
                    12.5,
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
                    D2D_RECT_F { left: ir.right + 10.0, top: row.top + 22.0, right: row.right - 10.0, bottom: row.bottom - 2.0 },
                    10.6,
                    weight_normal(),
                    rgba(255, 255, 255, 0.48),
                );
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
            let a = (self.fade_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            s.end_draw_and_present_alpha(gfx, a);
        }
    }

    pub fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) {
        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE && self.visible {
                    self.close();
                }
            }
            WM_KEYDOWN => {
                if wparam.0 as u16 == VK_ESCAPE.0 {
                    self.close();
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
                    || next_foot != self.hovered_footer
                    || next_tab != self.hovered_tab
                {
                    self.hovered_row = next_row;
                    self.hovered_footer = next_foot;
                    self.hovered_tab = next_tab;
                    self.dirty = true;
                }
            }
            WM_LBUTTONDOWN => {
                if let Some(f) = self.hovered_tab {
                    if f != self.active_folder {
                        self.active_folder = f;
                        self.items = list_recent_in_dir(&f.dir_path(), 7);
                        self.hovered_row = None;
                        self.dirty = true;
                    }
                } else if self.hovered_footer {
                    let dir = self.active_folder.dir_path();
                    self.close();
                    launch_path(&dir.to_string_lossy(), "");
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
