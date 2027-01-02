use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

mod data;

const WM_PREVIEW_READY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 51;
type PreviewRequest = (u64, String, bool);
type PreviewResult = (u64, Option<data::Preview>);

fn preview_worker(hwnd: HWND) -> (Sender<PreviewRequest>, Receiver<PreviewResult>) {
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    let (requests, incoming) = mpsc::channel::<PreviewRequest>();
    let (outgoing, results) = mpsc::channel();
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        while let Ok(mut request) = incoming.recv() {
            // Skip previews superseded while a slow filesystem was responding.
            while let Ok(next) = incoming.try_recv() { request = next; }
            let (generation, path, refresh) = request;
            let preview = data::load(&path, refresh);
            if outgoing.send((generation, preview)).is_err() { break; }
            unsafe { let _ = PostMessageW(HWND(raw as *mut _), WM_PREVIEW_READY, WPARAM(0), LPARAM(0)); }
        }
    });
    (requests, results)
}

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ROUNDED_RECT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_OEM_MINUS, VK_OEM_PLUS, VK_RETURN, VK_RIGHT,
    VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::gfx::{
    bitmap_from_file, d2d_bitmap_from_pbgra, draw_fallback_app_icon, draw_fast_bitmap,
    draw_ios26_liquid_glass_panel, draw_liquid_glass_rim, draw_squircle_bitmap, draw_text_center,
    draw_text_left, draw_text_right, extract_app_icon_bitmap, rgba, solid_brush, weight_bold,
    weight_medium, weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::liquid_glass::{
    capture_screen_region_blurred, draw_liquid_glass_capsule, map_window_backdrop_src,
};
use crate::shared::AppAction;
use crate::shell::{
    copy_text_to_clipboard, get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect,
    launch_path, open_file_location,
};
use crate::spring::{Spring1D, SpringConfig};

const QL_CLASS: &str = "AetherQuickLook26Wnd";
const PANEL_W: f32 = 650.0;
const PANEL_H: f32 = 486.0;
const SHADOW_PAD: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickLookKind {
    Image,
    Text,
    Folder,
    File,
}

#[derive(Debug, Clone, Copy)]
enum QlHit {
    Open,
    Reveal,
    CopyPath,
    CopyText,
    PrevSibling,
    NextSibling,
    ZoomOut,
    ZoomIn,
    Close,
}

/// Apple macOS 26 Tahoe Quick Look Inspector (`Space` on any Desktop file / folder)!
/// - Renders native WIC images (preserving aspect ratio), UTF-8 code/text snippets,
///   folder listings, and file metadata cards inside a Liquid Glass studio window.
/// - Releases the preview surface and bitmap when closed.
pub struct QuickLookWindow {
    pub hwnd: HWND,
    preview_requests: Sender<PreviewRequest>,
    preview_results: Receiver<PreviewResult>,
    preview_generation: u64,
    loading: bool,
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
    mouse_local: Option<(f32, f32)>,
    hits: Vec<(D2D_RECT_F, QlHit)>,

    target_path: String,
    title: String,
    ext: String,
    size_label: String,
    kind: QuickLookKind,
    text_preview: String,
    text_lines: Vec<String>,
    text_scroll: usize,
    siblings: Vec<String>,
    sibling_idx: usize,
    img_zoom: f32,
    folder_entries: Vec<(String, bool)>,
    preview_bmp: Option<ID2D1Bitmap>,
    preview_bmp_loaded: bool,
    img_dims: Option<(u32, u32)>,
}

impl QuickLookWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(QL_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(quick_look_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left + 200,
                mon.top + 160,
                (PANEL_W + SHADOW_PAD * 2.0) as i32,
                (PANEL_H + SHADOW_PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            let _ = ShowWindow(hwnd, SW_HIDE);
            let (preview_requests, preview_results) = preview_worker(hwnd);

            Ok(Self {
                hwnd,
                preview_requests,
                preview_results,
                preview_generation: 0,
                loading: false,
                surface: None,
                backdrop_pixels: None,
                backdrop_bmp: None,
                dpi_scale: dpi,
                w_px: ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32,
                h_px: ((PANEL_H + SHADOW_PAD * 2.0) * dpi).round() as u32,
                anchor_x: mon.left + 200,
                anchor_y: mon.top + 160,
                visible: false,
                closing: false,
                dirty: false,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(16.0),
                last_anim: Instant::now(),
                mouse_local: None,
                hits: Vec::new(),
                target_path: String::new(),
                title: String::new(),
                ext: String::new(),
                size_label: String::new(),
                kind: QuickLookKind::File,
                text_preview: String::new(),
                text_lines: Vec::new(),
                text_scroll: 0,
                siblings: Vec::new(),
                sibling_idx: 0,
                img_zoom: 1.0,
                folder_entries: Vec::new(),
                preview_bmp: None,
                preview_bmp_loaded: false,
                img_dims: None,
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

    pub fn toggle_path(&mut self, path: &str) {
        if self.visible && !self.closing && self.target_path.eq_ignore_ascii_case(path) {
            self.close();
        } else {
            self.open_path(path);
        }
    }

    pub fn open_path(&mut self, path: &str) {
        self.load_path_internal(path, true);
    }

    fn load_path_internal(&mut self, path: &str, refresh_siblings: bool) {
        let p = Path::new(path);
        self.target_path = path.to_string();
        self.title = p
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string());
        self.ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        self.preview_bmp = None;
        self.preview_bmp_loaded = false;
        self.img_dims = None;
        self.img_zoom = 1.0;
        self.text_preview.clear();
        self.text_lines.clear();
        self.text_scroll = 0;
        self.folder_entries.clear();

        if refresh_siblings {
            self.siblings.clear();
            self.sibling_idx = 0;
        }
        self.size_label = "…".into();
        self.kind = QuickLookKind::File;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.loading = self.preview_requests.send((self.preview_generation, path.to_owned(), refresh_siblings)).is_ok();
        let was_open_active = self.visible && !self.closing;
        let was_closing = self.visible && self.closing;
        if !was_open_active {
            let mon = get_cursor_monitor_rect();
            let dpi = get_dpi_scale(self.hwnd);
            self.dpi_scale = dpi;
            self.w_px = ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
            self.h_px = ((PANEL_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
            self.anchor_x = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
            self.anchor_y = mon.top + ((mon.bottom - mon.top) - self.h_px as i32) / 2;

            if !was_closing {
                self.backdrop_bmp = None;
                let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
                self.backdrop_pixels = if live_bg {
                    None
                } else {
                    capture_screen_region_blurred(
                        windows::Win32::Foundation::RECT {
                            left: self.anchor_x,
                            top: self.anchor_y,
                            right: self.anchor_x + self.w_px as i32,
                            bottom: self.anchor_y + self.h_px as i32,
                        },
                        0.66,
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
            self.mouse_local = None;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.anchor_x,
                    self.anchor_y + (self.slide_spring.pos * dpi).round() as i32,
                    self.w_px as i32,
                    self.h_px as i32,
                    SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
                let _ = SetFocus(self.hwnd);
            }
        }
        self.dirty = true;
    }

    fn apply_preview_results(&mut self) {
        while let Ok((generation, result)) = self.preview_results.try_recv() {
            if generation != self.preview_generation || !self.visible { continue; }
            self.loading = false;
            if let Some(preview) = result {
                self.kind = preview.kind;
                self.size_label = preview.size;
                self.text_lines = preview.text.lines().take(240).map(|l| l.replace('\t', "    ")).collect();
                self.text_preview = preview.text;
                self.folder_entries = preview.entries;
                if let Some(files) = preview.siblings {
                    self.sibling_idx = files.iter().position(|s| s.eq_ignore_ascii_case(&self.target_path)).unwrap_or(0);
                    self.siblings = files;
                }
            } else {
                self.size_label = "—".into();
                self.preview_bmp_loaded = true;
            }
            self.dirty = true;
        }
    }
    fn step_sibling(&mut self, delta: isize) {
        if self.siblings.len() <= 1 {
            return;
        }
        self.sibling_idx = step_wrapped_index(self.sibling_idx, self.siblings.len(), delta);
        if let Some(next_path) = self.siblings.get(self.sibling_idx).cloned() {
            self.load_path_internal(&next_path, false);
        }
    }

    pub fn close(&mut self) {
        if !self.visible || self.closing {
            return;
        }
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.loading = false;
        self.mouse_local = None;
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
        self.hits.clear();
        self.preview_bmp = None;
        self.preview_bmp_loaded = false;
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        self.text_preview.clear();
        self.text_lines.clear();
        self.text_scroll = 0;
        self.siblings.clear();
        self.folder_entries.clear();
        // V7 Velocity: keep DCompSurface warm in RAM for 0.0 ms Spacebar Quick Look open!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn is_hov(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    pub fn tick_and_render(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        if !self.visible {
            return;
        }
        if self.loading { self.apply_preview_results(); }
        let dt = crate::motion::frame_dt();
        self.last_anim = Instant::now();

        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        let a_m = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_m = self.slide_spring.step(dt, slide_cfg);
        let anim_moved = a_m || y_m;

        if self.closing {
            let a = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            if a <= 5 || !anim_moved {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.anchor_x, dy, a);
            }
            return;
        }

        if !self.dirty {
            if anim_moved {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
                    let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
                    s.present_cached_pos_alpha(self.anchor_x, dy, a);
                }
            }
            return;
        }
        self.dirty = false;
        self.hits.clear();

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

        if !self.loading && !self.preview_bmp_loaded {
            self.preview_bmp_loaded = true;
            if let Some(s) = self.surface.as_ref() {
                match self.kind {
                    QuickLookKind::Image => {
                        if let Some(bmp) = bitmap_from_file(gfx, &s.d2d, &self.target_path) {
                            let sz = unsafe { bmp.GetPixelSize() };
                            self.img_dims = Some((sz.width, sz.height));
                            self.preview_bmp = Some(bmp);
                        }
                    }
                    QuickLookKind::File => {
                        self.preview_bmp = extract_app_icon_bitmap(
                            gfx,
                            &s.d2d,
                            &self.target_path,
                            IconTint::Original,
                            cfg.wallpaper_accent_rgb,
                            cfg.macos_app_icons,
                        );
                    }
                    _ => {}
                }
            }
        }

        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + PANEL_W,
            bottom: SHADOW_PAD + PANEL_H,
        };
        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 24.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        let lang = cfg.language;
        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let light = cfg.is_light_mode();
        let fg = if light { rgba(18, 20, 30, 0.96) } else { rgba(255, 255, 255, 0.96) };
        let fg_sub = if light { rgba(18, 20, 30, 0.56) } else { rgba(255, 255, 255, 0.54) };

        if live_bg {
            crate::liquid_glass::draw_live_gpu_glass_capsule(
                gfx,
                &d2d,
                card,
                24.0,
                (cfg.glass_opacity + 0.16).min(0.88),
                light,
                accent,
                None,
                false,
            );
        } else if let Some(bmp) = self.backdrop_bmp.as_ref() {
            let sz = unsafe { bmp.GetSize() };
            let src = map_window_backdrop_src(
                card,
                PANEL_W + SHADOW_PAD * 2.0,
                PANEL_H + SHADOW_PAD * 2.0,
                sz.width,
                sz.height,
            );
            draw_liquid_glass_capsule(
                gfx,
                &d2d,
                Some((bmp, src)),
                card,
                26.0,
                (cfg.glass_opacity + 0.14).min(0.88),
                light,
                accent,
                None,
                false,
            );
        } else {
            draw_ios26_liquid_glass_panel(gfx, &d2d, card, 26.0, accent, light);
        }

        // 1. Header Bar
        let hdr_h = 46.0;
        let badge_txt = if self.kind == QuickLookKind::Folder {
            tr(lang, "CARPETA", "FOLDER").to_string()
        } else if self.ext.is_empty() {
            tr(lang, "ARCHIVO", "FILE").to_string()
        } else {
            self.ext.to_uppercase()
        };
        let badge_r = D2D_RECT_F {
            left: card.left + 18.0,
            top: card.top + 13.0,
            right: card.left + 84.0,
            bottom: card.top + 33.0,
        };
        if let Some(bb) = solid_brush(&d2d, rgba(ar, ag, ab, 0.24)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 8.0, radiusY: 8.0 }, &bb); }
        }
        draw_text_center(gfx, &d2d, &badge_txt, badge_r, 9.6, weight_bold(), rgba(ar.saturating_add(40), ag.saturating_add(40), ab.saturating_add(40), 1.0));

        draw_text_left(
            gfx, &d2d, &self.title,
            D2D_RECT_F { left: badge_r.right + 10.0, top: card.top + 8.0, right: card.right - 220.0, bottom: card.top + 38.0 },
            14.0, weight_bold(), fg,
        );
        let meta = if let Some((iw, ih)) = self.img_dims {
            format!("{}×{} · {} · {:.0}%", iw, ih, self.size_label, self.img_zoom * 100.0)
        } else if self.kind == QuickLookKind::Text && !self.text_lines.is_empty() {
            format!("{} L · {}", self.text_lines.len(), self.size_label)
        } else {
            self.size_label.clone()
        };
        let nav_right = if self.siblings.len() > 1 {
            let prev_r = D2D_RECT_F { left: card.right - 96.0, top: card.top + 11.0, right: card.right - 72.0, bottom: card.top + 35.0 };
            let next_r = D2D_RECT_F { left: card.right - 68.0, top: card.top + 11.0, right: card.right - 44.0, bottom: card.top + 35.0 };
            for (nr, lbl, act) in [(prev_r, "‹", QlHit::PrevSibling), (next_r, "›", QlHit::NextSibling)] {
                if let Some(nb) = solid_brush(&d2d, rgba(255, 255, 255, if self.is_hov(nr) { 0.22 } else { 0.09 })) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: nr, radiusX: 8.0, radiusY: 8.0 }, &nb); }
                }
                draw_text_center(gfx, &d2d, lbl, nr, 15.0, weight_bold(), fg);
                self.hits.push((nr, act));
            }
            card.right - 104.0
        } else {
            card.right - 46.0
        };
        draw_text_right(
            gfx, &d2d, &meta,
            D2D_RECT_F { left: nav_right - 170.0, top: card.top + 10.0, right: nav_right, bottom: card.top + 36.0 },
            10.5, weight_medium(), fg_sub,
        );

        let close_r = D2D_RECT_F { left: card.right - 38.0, top: card.top + 11.0, right: card.right - 14.0, bottom: card.top + 35.0 };
        if let Some(cb) = solid_brush(&d2d, rgba(255, 255, 255, if self.is_hov(close_r) { 0.20 } else { 0.09 })) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: close_r, radiusX: 12.0, radiusY: 12.0 }, &cb); }
        }
        draw_text_center(gfx, &d2d, "×", close_r, 14.0, weight_bold(), fg);
        self.hits.push((close_r, QlHit::Close));

        // 2. Main Preview Canvas
        let stage = D2D_RECT_F {
            left: card.left + 16.0,
            top: card.top + hdr_h + 2.0,
            right: card.right - 16.0,
            bottom: card.bottom - 58.0,
        };
        if let Some(sb) = solid_brush(&d2d, if light { rgba(255, 255, 255, 0.48) } else { rgba(0, 0, 0, 0.30) }) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: stage, radiusX: 16.0, radiusY: 16.0 }, &sb); }
        }
        draw_liquid_glass_rim(&d2d, stage, 16.0, if light { 0.45 } else { 0.16 }, 0.05, 0.10, 0.9);

        match self.kind {
            QuickLookKind::Image => {
                if let Some(bmp) = &self.preview_bmp {
                    let (iw, ih) = self.img_dims.unwrap_or((16, 9));
                    let sw = (stage.right - stage.left - 24.0).max(60.0);
                    let sh = (stage.bottom - stage.top - 24.0).max(60.0);
                    let scale = (sw / iw.max(1) as f32).min(sh / ih.max(1) as f32) * self.img_zoom;
                    let dw = (iw as f32 * scale).max(32.0);
                    let dh = (ih as f32 * scale).max(32.0);
                    let dst = D2D_RECT_F {
                        left: (stage.left + stage.right - dw) * 0.5,
                        top: (stage.top + stage.bottom - dh) * 0.5,
                        right: (stage.left + stage.right + dw) * 0.5,
                        bottom: (stage.top + stage.bottom + dh) * 0.5,
                    };
                    let clip_r = D2D_RECT_F { left: stage.left + 4.0, top: stage.top + 4.0, right: stage.right - 4.0, bottom: stage.bottom - 4.0 };
                    unsafe { d2d.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE); }
                    draw_squircle_bitmap(gfx, &d2d, bmp, dst, 12.0, 1.0);
                    unsafe { d2d.PopAxisAlignedClip(); }

                    // Floating zoom controls pill in bottom-right of image stage
                    let zm_r = D2D_RECT_F { left: stage.right - 92.0, top: stage.bottom - 34.0, right: stage.right - 10.0, bottom: stage.bottom - 10.0 };
                    if let Some(zb) = solid_brush(&d2d, rgba(12, 14, 22, 0.78)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: zm_r, radiusX: 10.0, radiusY: 10.0 }, &zb); }
                    }
                    let z_out = D2D_RECT_F { left: zm_r.left + 2.0, top: zm_r.top + 2.0, right: zm_r.left + 26.0, bottom: zm_r.bottom - 2.0 };
                    let z_in = D2D_RECT_F { left: zm_r.right - 26.0, top: zm_r.top + 2.0, right: zm_r.right - 2.0, bottom: zm_r.bottom - 2.0 };
                    draw_text_center(gfx, &d2d, "−", z_out, 13.0, weight_bold(), rgba(255, 255, 255, 0.94));
                    draw_text_center(gfx, &d2d, &format!("{:.0}%", self.img_zoom * 100.0), D2D_RECT_F { left: z_out.right, top: zm_r.top, right: z_in.left, bottom: zm_r.bottom }, 9.5, weight_semibold(), rgba(210, 232, 255, 0.95));
                    draw_text_center(gfx, &d2d, "+", z_in, 13.0, weight_bold(), rgba(255, 255, 255, 0.94));
                    self.hits.push((z_out, QlHit::ZoomOut));
                    self.hits.push((z_in, QlHit::ZoomIn));
                } else {
                    draw_text_center(gfx, &d2d, tr(lang, "No se pudo previsualizar la imagen", "Could not decode image preview"), stage, 12.5, weight_medium(), fg_sub);
                }
            }
            QuickLookKind::Text => {
                if self.text_lines.is_empty() {
                    draw_text_center(gfx, &d2d, tr(lang, "(Archivo de texto vacío)", "(Empty text file)"), stage, 12.2, weight_medium(), fg_sub);
                } else {
                    let gutter_w = 40.0f32;
                    let gutter_r = D2D_RECT_F { left: stage.left + 1.0, top: stage.top + 1.0, right: stage.left + gutter_w, bottom: stage.bottom - 1.0 };
                    if let Some(gb) = solid_brush(&d2d, if light { rgba(18, 20, 30, 0.05) } else { rgba(255, 255, 255, 0.03) }) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: gutter_r, radiusX: 12.0, radiusY: 12.0 }, &gb); }
                    }
                    if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.16 } else { 0.08 })) {
                        unsafe {
                            d2d.DrawLine(
                                D2D_POINT_2F { x: stage.left + gutter_w, y: stage.top + 8.0 },
                                D2D_POINT_2F { x: stage.left + gutter_w, y: stage.bottom - 8.0 },
                                &dv, 1.0, None,
                            );
                        }
                    }
                    let line_h = 17.8f32;
                    let max_vis = (((stage.bottom - stage.top - 20.0) / line_h).floor() as usize).max(1);
                    let max_scroll = self.text_lines.len().saturating_sub(max_vis);
                    if self.text_scroll > max_scroll {
                        self.text_scroll = max_scroll;
                    }
                    for (vi, line) in self.text_lines.iter().skip(self.text_scroll).take(max_vis).enumerate() {
                        let ln = self.text_scroll + vi + 1;
                        let ly = stage.top + 10.0 + vi as f32 * line_h;
                        draw_text_right(
                            gfx, &d2d, &ln.to_string(),
                            D2D_RECT_F { left: stage.left + 2.0, top: ly, right: stage.left + gutter_w - 7.0, bottom: ly + line_h },
                            9.6, weight_medium(), rgba(160, 172, 198, if light { 0.72 } else { 0.44 }),
                        );
                        let col = if let Some([tr_, tg_, tb_]) = classify_code_line_tint(line, &self.ext) {
                            if light {
                                rgba(tr_.saturating_sub(65), tg_.saturating_sub(65), tb_.saturating_sub(65), 0.96)
                            } else {
                                rgba(tr_, tg_, tb_, 0.96)
                            }
                        } else {
                            fg
                        };
                        draw_text_left(
                            gfx, &d2d, line,
                            D2D_RECT_F { left: stage.left + gutter_w + 10.0, top: ly, right: stage.right - 14.0, bottom: ly + line_h },
                            11.0, weight_normal(), col,
                        );
                    }
                }
            }
            QuickLookKind::Folder => {
                if self.folder_entries.is_empty() {
                    draw_text_center(gfx, &d2d, tr(lang, "Carpeta vacía", "Empty folder"), stage, 13.0, weight_medium(), fg_sub);
                } else {
                    for (i, (name, is_d)) in self.folder_entries.iter().enumerate() {
                        let ry = stage.top + 14.0 + i as f32 * 33.0;
                        if ry + 28.0 > stage.bottom - 8.0 {
                            break;
                        }
                        let rr = D2D_RECT_F { left: stage.left + 14.0, top: ry, right: stage.right - 14.0, bottom: ry + 28.0 };
                        if let Some(rb) = solid_brush(&d2d, rgba(255, 255, 255, 0.055)) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rr, radiusX: 8.0, radiusY: 8.0 }, &rb); }
                        }
                        let tag = if *is_d { "DIR" } else { "DOC" };
                        let tag_col = if *is_d { rgba(56, 189, 248, 0.96) } else { fg_sub };
                        draw_text_left(gfx, &d2d, tag, D2D_RECT_F { left: rr.left + 10.0, top: rr.top, right: rr.left + 48.0, bottom: rr.bottom }, 9.6, weight_bold(), tag_col);
                        draw_text_left(gfx, &d2d, name, D2D_RECT_F { left: rr.left + 52.0, top: rr.top, right: rr.right - 10.0, bottom: rr.bottom }, 12.0, weight_medium(), fg);
                    }
                }
            }
            QuickLookKind::File => {
                let cx = (stage.left + stage.right) * 0.5;
                let cy = (stage.top + stage.bottom) * 0.5 - 32.0;
                let ir = D2D_RECT_F { left: cx - 48.0, top: cy - 48.0, right: cx + 48.0, bottom: cy + 48.0 };
                if let Some(bmp) = &self.preview_bmp {
                    draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                } else {
                    draw_fallback_app_icon(gfx, &d2d, ir, 22.0, &self.title, rgba(ar, ag, ab, 0.95));
                }
                draw_text_center(gfx, &d2d, &self.title, D2D_RECT_F { left: stage.left + 24.0, top: ir.bottom + 14.0, right: stage.right - 24.0, bottom: ir.bottom + 40.0 }, 15.0, weight_bold(), fg);
                draw_text_center(gfx, &d2d, &self.target_path, D2D_RECT_F { left: stage.left + 24.0, top: ir.bottom + 42.0, right: stage.right - 24.0, bottom: ir.bottom + 72.0 }, 10.6, weight_normal(), fg_sub);
            }
        }

        // 3. Bottom Liquid Glass Action Bar
        let bar_y = card.bottom - 46.0;
        let btn_h = 32.0;
        let b_open = D2D_RECT_F { left: card.left + 16.0, top: bar_y, right: card.left + 140.0, bottom: bar_y + btn_h };
        let b_rev = D2D_RECT_F { left: b_open.right + 8.0, top: bar_y, right: b_open.right + 146.0, bottom: bar_y + btn_h };
        let b_copy = D2D_RECT_F { left: b_rev.right + 8.0, top: bar_y, right: b_rev.right + 124.0, bottom: bar_y + btn_h };

        self.draw_ql_btn(gfx, &d2d, b_open, tr(lang, "Abrir (Enter)", "Open (Enter)"), rgba(ar, ag, ab, if self.is_hov(b_open) { 0.96 } else { 0.82 }), rgba(255, 255, 255, 0.98), QlHit::Open);
        self.draw_ql_btn(gfx, &d2d, b_rev, tr(lang, "Ver carpeta", "Reveal"), rgba(255, 255, 255, if self.is_hov(b_rev) { 0.16 } else { 0.085 }), fg, QlHit::Reveal);
        if self.kind == QuickLookKind::Text && !self.text_preview.is_empty() {
            self.draw_ql_btn(gfx, &d2d, b_copy, tr(lang, "Copiar texto", "Copy Text"), rgba(255, 255, 255, if self.is_hov(b_copy) { 0.16 } else { 0.085 }), fg, QlHit::CopyText);
        } else {
            self.draw_ql_btn(gfx, &d2d, b_copy, tr(lang, "Copiar ruta", "Copy Path"), rgba(255, 255, 255, if self.is_hov(b_copy) { 0.16 } else { 0.085 }), fg, QlHit::CopyPath);
        }

        let meta_hint = format_quick_look_footer_hint(
            lang,
            self.kind,
            self.img_dims,
            self.text_lines.len(),
        );
        draw_text_right(
            gfx, &d2d, &meta_hint,
            D2D_RECT_F { left: b_copy.right + 8.0, top: bar_y, right: card.right - 18.0, bottom: bar_y + btn_h },
            10.0, weight_medium(), fg_sub,
        );

        if let Some(s) = self.surface.as_ref() {
            let a = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            s.end_draw_and_present_pos_alpha(self.anchor_x, dy, a);
        }
    }

    fn draw_ql_btn(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        rect: D2D_RECT_F,
        label: &str,
        bg: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        fg: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
        act: QlHit,
    ) {
        if let Some(b) = solid_brush(d2d, bg) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 11.0, radiusY: 11.0 }, &b); }
        }
        draw_liquid_glass_rim(d2d, rect, 11.0, 0.28, 0.08, 0.14, 0.9);
        draw_text_center(gfx, d2d, label, rect, 11.6, weight_semibold(), fg);
        self.hits.push((rect, act));
    }

    pub fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM, actions: &mut Vec<AppAction>) {
        match msg {
            WM_PREVIEW_READY => self.apply_preview_results(),
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    self.close();
                }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 || vk == VK_SPACE.0 {
                    self.close();
                } else if vk == VK_RETURN.0 {
                    let p = self.target_path.clone();
                    self.close();
                    launch_path(&p, "");
                } else if vk == VK_LEFT.0 {
                    self.step_sibling(-1);
                } else if vk == VK_RIGHT.0 {
                    self.step_sibling(1);
                } else if vk == VK_UP.0 && self.kind == QuickLookKind::Text {
                    self.text_scroll = self.text_scroll.saturating_sub(3);
                    self.dirty = true;
                } else if vk == VK_DOWN.0 && self.kind == QuickLookKind::Text {
                    self.text_scroll = (self.text_scroll + 3).min(self.text_lines.len().saturating_sub(1));
                    self.dirty = true;
                } else if (vk == VK_OEM_PLUS.0 || vk == 0x6B) && self.kind == QuickLookKind::Image {
                    self.img_zoom = (self.img_zoom + 0.25).min(3.0);
                    self.dirty = true;
                } else if (vk == VK_OEM_MINUS.0 || vk == 0x6D) && self.kind == QuickLookKind::Image {
                    self.img_zoom = (self.img_zoom - 0.25).max(1.0);
                    self.dirty = true;
                } else if (vk == b'0' as u16 || vk == b'F' as u16) && self.kind == QuickLookKind::Image {
                    self.img_zoom = 1.0;
                    self.dirty = true;
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                if self.kind == QuickLookKind::Image {
                    if delta > 0 {
                        self.img_zoom = (self.img_zoom + 0.20).min(3.0);
                    } else {
                        self.img_zoom = (self.img_zoom - 0.20).max(1.0);
                    }
                    self.dirty = true;
                } else if self.kind == QuickLookKind::Text && !self.text_lines.is_empty() {
                    if delta > 0 {
                        self.text_scroll = self.text_scroll.saturating_sub(3);
                    } else {
                        self.text_scroll = (self.text_scroll + 3).min(self.text_lines.len().saturating_sub(1));
                    }
                    self.dirty = true;
                }
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.mouse_local = Some((lx, ly));
                self.dirty = true;
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let hit = self
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| *h);
                if let Some(act) = hit {
                    let p = self.target_path.clone();
                    match act {
                        QlHit::Open => {
                            self.close();
                            launch_path(&p, "");
                        }
                        QlHit::Reveal => {
                            self.close();
                            open_file_location(&p);
                        }
                        QlHit::CopyPath => {
                            copy_text_to_clipboard(&p);
                            actions.push(AppAction::ShowIslandToast("Ruta copiada".into(), [48, 209, 88]));
                            self.close();
                        }
                        QlHit::CopyText => {
                            copy_text_to_clipboard(&self.text_preview);
                            actions.push(AppAction::ShowIslandToast("Texto copiado".into(), [48, 209, 88]));
                            self.close();
                        }
                        QlHit::PrevSibling => self.step_sibling(-1),
                        QlHit::NextSibling => self.step_sibling(1),
                        QlHit::ZoomOut => {
                            self.img_zoom = (self.img_zoom - 0.25).max(1.0);
                            self.dirty = true;
                        }
                        QlHit::ZoomIn => {
                            self.img_zoom = (self.img_zoom + 0.25).min(3.0);
                            self.dirty = true;
                        }
                        QlHit::Close => self.close(),
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn classify_quick_look_ext(ext: &str) -> QuickLookKind {
    match ext.to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" | "ico" | "tif" | "tiff" => QuickLookKind::Image,
        "txt" | "md" | "json" | "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "html" | "css"
        | "toml" | "yaml" | "yml" | "xml" | "ini" | "cfg" | "log" | "bat" | "cmd" | "ps1"
        | "c" | "cpp" | "h" | "hpp" | "cs" | "java" | "go" | "sh" | "sql" | "csv" => QuickLookKind::Text,
        _ => QuickLookKind::File,
    }
}

pub fn format_quick_look_footer_hint(
    lang: crate::config::Language,
    kind: QuickLookKind,
    img_dims: Option<(u32, u32)>,
    text_lines: usize,
) -> String {
    match kind {
        QuickLookKind::Image => {
            if let Some((w, h)) = img_dims {
                format!("{}×{} px · {}", w, h, tr(lang, "F ajustar · ←/→", "F fit · ←/→"))
            } else {
                tr(lang, "←/→ archivos · Espacio cerrar", "←/→ files · Space close").to_string()
            }
        }
        QuickLookKind::Text if text_lines > 0 => {
            format!("{} {} · ←/→", text_lines, tr(lang, "líneas", "lines"))
        }
        _ => tr(lang, "←/→ archivos · Espacio cerrar", "←/→ files · Space close").to_string(),
    }
}

pub fn format_file_size(bytes: u64) -> String {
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

pub fn step_wrapped_index(cur: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let m = len as isize;
    (((cur as isize + delta) % m) + m) as usize % len
}

/// Lightweight zero-allocation syntax line highlighter for Quick Look 2.0 code previews.
pub fn classify_code_line_tint(line: &str, ext: &str) -> Option<[u8; 3]> {
    let t = line.trim_start();
    if t.is_empty() {
        return None;
    }
    if t.starts_with("//") || t.starts_with("/*") || t.starts_with("--") || (t.starts_with('#') && ext != "md") {
        return Some([124, 214, 152]);
    }
    if ext == "md" && t.starts_with('#') {
        return Some([255, 210, 96]);
    }
    if matches!(ext, "json" | "toml" | "yaml" | "yml" | "ini")
        && ((t.starts_with('"') && t.contains("\":")) || (t.starts_with('[') && t.ends_with(']')) || t.contains(" = ")) {
            return Some([120, 206, 255]);
        }
    for kw in [
        "fn ", "pub ", "struct ", "enum ", "impl ", "use ", "mod ", "const ", "let ",
        "def ", "class ", "import ", "from ", "function ", "export ", "return ", "async ",
    ] {
        if t.starts_with(kw) {
            return Some([206, 156, 255]);
        }
    }
    None
}

unsafe extern "system" fn quick_look_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PREVIEW_READY | WM_ACTIVATE | WM_KEYDOWN | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_MOUSEWHEEL => {
            crate::dispatch_quick_look_message(msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_look_classifies_extensions_and_formats_sizes() {
        assert_eq!(classify_quick_look_ext("PNG"), QuickLookKind::Image);
        assert_eq!(classify_quick_look_ext("jpg"), QuickLookKind::Image);
        assert_eq!(classify_quick_look_ext("rs"), QuickLookKind::Text);
        assert_eq!(classify_quick_look_ext("json"), QuickLookKind::Text);
        assert_eq!(classify_quick_look_ext("exe"), QuickLookKind::File);

        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
        assert_eq!(format_file_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_file_size(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn quick_look_handles_all_common_code_and_image_types() {
        for ext in ["webp", "bmp", "ico", "gif", "jpeg"] {
            assert_eq!(classify_quick_look_ext(ext), QuickLookKind::Image);
        }
        for ext in ["ts", "tsx", "py", "toml", "ps1", "md", "sql", "yaml"] {
            assert_eq!(classify_quick_look_ext(ext), QuickLookKind::Text);
        }
        for ext in ["msi", "zip", "pdf", "mp4", ""] {
            assert_eq!(classify_quick_look_ext(ext), QuickLookKind::File);
        }
    }

    #[test]
    fn quick_look_syntax_highlighter_and_sibling_wrap_work() {
        assert_eq!(classify_code_line_tint("  // comment", "rs"), Some([124, 214, 152]));
        assert_eq!(classify_code_line_tint("pub fn main() {", "rs"), Some([206, 156, 255]));
        assert_eq!(classify_code_line_tint("  \"hide_taskbar\": true,", "json"), Some([120, 206, 255]));
        assert_eq!(classify_code_line_tint("# Heading", "md"), Some([255, 210, 96]));
        assert_eq!(classify_code_line_tint("plain text", "txt"), None);

        assert_eq!(step_wrapped_index(0, 5, -1), 4);
        assert_eq!(step_wrapped_index(4, 5, 1), 0);
        assert_eq!(step_wrapped_index(2, 5, 1), 3);
        assert_eq!(step_wrapped_index(0, 0, 1), 0);
    }

    #[test]
    fn quick_look_footer_hint_formats_image_dims_and_line_counts() {
        let img = format_quick_look_footer_hint(crate::config::Language::Es, QuickLookKind::Image, Some((3840, 2160)), 0);
        assert!(img.contains("3840×2160 px"));
        let code = format_quick_look_footer_hint(crate::config::Language::En, QuickLookKind::Text, None, 128);
        assert!(code.contains("128 lines"));
        let generic = format_quick_look_footer_hint(crate::config::Language::Es, QuickLookKind::File, None, 0);
        assert!(generic.contains("Espacio"));
    }
}
