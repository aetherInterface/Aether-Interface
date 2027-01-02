use std::collections::HashMap;
use std::time::Instant;

mod files;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, LoadCursorW, RegisterClassExW,
    SetForegroundWindow, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::gfx::{
    d2d_bitmap_from_pbgra, draw_fallback_app_icon, draw_fast_bitmap, draw_liquid_glass_rim,
    draw_soft_shadow, draw_text_aligned, draw_text_center, draw_text_left, draw_text_right,
    extract_app_icon_styled, linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_caffeine, draw_sf_capture, draw_sf_control_center, draw_sf_dark_mode_half,
    draw_sf_gamepad, draw_sf_gear, draw_sf_lock, draw_sf_moon, draw_sf_power, draw_sf_search,
    draw_sf_sparkle, draw_sf_windows_grid,
};
use crate::liquid_glass::{
    capture_screen_region_blurred, draw_liquid_glass_capsule, map_window_backdrop_src,
};
use crate::shared::{AppAction, PowerPlan};
use crate::shell::{
    clipboard_sequence_number, collect_open_windows, copy_text_to_clipboard, focus_window_hwnd,
    get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect, get_system_uptime_secs,
    index_installed_apps, launch_path, open_file_location, query_disk_c_usage,
    IndexedApp, OpenWindowInfo,
};
use crate::spring::{Spring1D, SpringConfig};

const SPOTLIGHT_CLASS: &str = "AetherSpotlightWnd";
const BAR_W_DIP: f32 = 748.0;
const BAR_H_DIP: f32 = 488.0;
const CHIPS_H_DIP: f32 = 34.0;
const SHADOW_PAD: f32 = 16.0;
const MAX_RESULTS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpotlightFilter {
    All,
    Apps,
    Actions,
    Files,
    Web,
}

impl SpotlightFilter {
    fn all() -> &'static [SpotlightFilter] {
        &[
            SpotlightFilter::All,
            SpotlightFilter::Apps,
            SpotlightFilter::Actions,
            SpotlightFilter::Files,
            SpotlightFilter::Web,
        ]
    }
    fn label(self, lang: crate::config::Language) -> &'static str {
        match self {
            SpotlightFilter::All => tr(lang, "Todo", "All"),
            SpotlightFilter::Apps => "Apps",
            SpotlightFilter::Actions => tr(lang, "Acciones", "Actions"),
            SpotlightFilter::Files => tr(lang, "Archivos", "Files"),
            SpotlightFilter::Web => "Web",
        }
    }
    fn matches(self, kind: &SpotlightKind) -> bool {
        match self {
            SpotlightFilter::All => true,
            SpotlightFilter::Apps => matches!(kind, SpotlightKind::App { .. } | SpotlightKind::Window { .. }),
            SpotlightFilter::Actions => matches!(
                kind,
                SpotlightKind::Command(_)
                    | SpotlightKind::CalcResult(_)
                    | SpotlightKind::ColorSwatch(_, _)
                    | SpotlightKind::Emoji { .. }
                    | SpotlightKind::ClipboardItem(_)
                    | SpotlightKind::ClearClipboardHistory
            ),
            SpotlightFilter::Files => matches!(kind, SpotlightKind::File { .. }),
            SpotlightFilter::Web => matches!(kind, SpotlightKind::WebSearch(_) | SpotlightKind::OpenUrl(_)),
        }
    }
}

#[derive(Debug, Clone)]
enum SpotlightKind {
    Info,
    CalcResult(String),
    ColorSwatch(String, [u8; 3]),
    Emoji { glyph: String, shortcode: String },
    ClipboardItem(String),
    ClearClipboardHistory,
    Window { hwnd: isize, icon: String },
    App { launch: String, icon: String, args: String },
    File { path: String },
    Command(AppAction),
    OpenUrl(String),
    WebSearch(String),
}

#[derive(Debug, Clone)]
struct SpotlightResult {
    title: String,
    subtitle: String,
    badge: String,
    accent: [u8; 3],
    kind: SpotlightKind,
}

pub struct SpotlightWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<ID2D1Bitmap>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    pub visible: bool,
    closing: bool,
    pub dirty: bool,
    alpha_spring: Spring1D,
    slide_spring: Spring1D,
    anchor_x: i32,
    anchor_y: i32,
    sel_pill_spring: Spring1D,
    sel_pill_init: bool,
    sel_pill_moving: bool,
    rows_reveal_at: Instant,
    rows_animating: bool,
    last_anim: Instant,
    open_cursor_pt: POINT,
    mouse_hover_unlocked: bool,

    query: String,
    filter: SpotlightFilter,
    selected: usize,
    apps: Vec<IndexedApp>,
    user_files: Vec<(String, String, String)>,
    file_search: files::FileSearch,
    pending_high_surrogate: Option<u16>,
    recent_apps: Vec<String>,
    open_windows: Vec<OpenWindowInfo>,
    clipboard_history: Vec<String>,
    calc_tape: Vec<(String, String)>,
    last_clip_seq: u32,
    results: Vec<SpotlightResult>,
    row_rects: Vec<D2D_RECT_F>,
    chip_rects: Vec<(D2D_RECT_F, SpotlightFilter)>,
    pin_btn_rect: Option<D2D_RECT_F>,
    icon_cache: HashMap<String, ID2D1Bitmap>,
}

impl SpotlightWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(SPOTLIGHT_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(spotlight_wnd_proc),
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
                672,
                470,
                None,
                None,
                hinst,
                None,
            )?;

            let dpi = get_dpi_scale(hwnd);
            let w_px = ((BAR_W_DIP + SHADOW_PAD * 2.0) * dpi).round() as i32;
            let h_px = ((BAR_H_DIP + SHADOW_PAD * 2.0) * dpi).round() as i32;
            let x = mon.left + ((mon.right - mon.left) - w_px) / 2;
            let y = mon.top + ((mon.bottom - mon.top) as f32 * 0.19).round() as i32;

            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w_px, h_px, Default::default());
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                backdrop_pixels: None,
                backdrop_bmp: None,
                dpi_scale: dpi,
                w_px: w_px as u32,
                h_px: h_px as u32,
                visible: false,
                closing: false,
                dirty: true,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(-16.0),
                anchor_x: x,
                anchor_y: y,
                sel_pill_spring: Spring1D::new(0.0),
                sel_pill_init: false,
                sel_pill_moving: false,
                rows_reveal_at: Instant::now() - std::time::Duration::from_secs(5),
                rows_animating: false,
                last_anim: Instant::now(),
                open_cursor_pt: POINT::default(),
                mouse_hover_unlocked: false,
                query: String::new(),
                filter: SpotlightFilter::All,
                selected: 0,
                apps: Vec::new(),
                user_files: Vec::new(),
                file_search: files::FileSearch::new(hwnd),
                pending_high_surrogate: None,
                recent_apps: Vec::new(),
                open_windows: Vec::new(),
                clipboard_history: Vec::new(),
                calc_tape: Vec::new(),
                last_clip_seq: clipboard_sequence_number(),
                results: Vec::new(),
                row_rects: Vec::new(),
                chip_rects: Vec::new(),
                pin_btn_rect: None,
                icon_cache: HashMap::new(),
            })
        }
    }

    /// Ultra-cheap 1-integer sequence check every ~900ms to capture clipboard text history (0% CPU!)
    pub fn poll_clipboard_history(&mut self, enabled: bool) {
        let seq = clipboard_sequence_number();
        if !enabled {
            self.last_clip_seq = seq;
            self.clipboard_history.clear();
            return;
        }
        if seq != self.last_clip_seq {
            self.last_clip_seq = seq;
            if let Some(clean) = crate::shell::read_clipboard_text_for_history(true) {
                if !clean.is_empty() {
                    self.clipboard_history.retain(|x| x != &clean);
                    self.clipboard_history.insert(0, clean);
                    self.clipboard_history.truncate(15);
                }
            }
        }
    }

    pub fn prewarm(&mut self, gfx: &GfxContext) {
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            }
        }
        if self.apps.is_empty() {
            self.apps = index_installed_apps();
        }
    }

    pub fn toggle(&mut self, cfg: &AppConfig, own_pid: u32) {
        if self.visible && !self.closing {
            self.close();
        } else {
            self.open(cfg, own_pid);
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
            || self.sel_pill_moving
            || self.rows_animating
    }

    pub fn is_dirty(&self) -> bool {
        self.visible && !self.closing && self.dirty
    }

    /// Fuzzy-matches any installed Start Menu / Desktop app by voice query (used by Siri "abre <app>").
    pub fn find_installed_app(&mut self, query: &str) -> Option<(String, String, String)> {
        if self.apps.is_empty() {
            self.apps = index_installed_apps();
        }
        let q = crate::siri::normalize_voice(query);
        if q.is_empty() {
            return None;
        }
        let mut best: Option<(i32, &IndexedApp)> = None;
        for app in &self.apps {
            let name = crate::siri::normalize_voice(&app.name);
            let score = if name == q {
                100
            } else if name.starts_with(&q) {
                80
            } else if name.contains(&q) {
                60
            } else if q.contains(&name) && name.len() >= 3 {
                45
            } else {
                continue;
            };
            if best.map(|(bs, _)| score > bs).unwrap_or(true) {
                best = Some((score, app));
            }
        }
        best.map(|(_, a)| (a.name.clone(), a.launch_path.clone(), a.args.clone()))
    }

    pub fn open(&mut self, cfg: &AppConfig, own_pid: u32) {
        self.open_with_query(cfg, own_pid, "");
    }

    pub fn open_with_query(&mut self, cfg: &AppConfig, own_pid: u32, initial: &str) {
        if self.apps.is_empty() {
            self.apps = index_installed_apps();
        }
        self.poll_clipboard_history(cfg.clipboard_history_enabled);
        self.open_windows = collect_open_windows(own_pid);
        self.pending_high_surrogate = None;
        self.query = initial.to_string();
        self.filter = SpotlightFilter::All;
        self.selected = 0;
        self.rebuild_results(cfg);
        self.backdrop_bmp = None;

        let mon = get_cursor_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.w_px = ((BAR_W_DIP + SHADOW_PAD * 2.0) * dpi).round() as u32;
        self.h_px = ((BAR_H_DIP + SHADOW_PAD * 2.0) * dpi).round() as u32;
        let x = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
        let y = mon.top + ((mon.bottom - mon.top) as f32 * 0.18).round() as i32;
        self.anchor_x = x;
        self.anchor_y = y;

        // Capture live screen directly behind Spotlight BEFORE ShowWindow -> zero flicker, crystal-clear Liquid Glass!
        let was_closing = self.visible && self.closing;
        if !was_closing {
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
                    cfg.glass_blur,
                )
            };
            if let Some(s) = self.surface.as_ref() {
                s.start_compositor_scale_spring(0.955, 1.0);
            }
            self.alpha_spring.snap(0.06);
            self.slide_spring.snap(-16.0);
        }
        self.alpha_spring.set_target(1.0);
        self.slide_spring.set_target(0.0);

        self.visible = true;
        self.closing = false;
        self.sel_pill_init = false;
        self.sel_pill_moving = false;
        self.rows_reveal_at = Instant::now();
        self.rows_animating = !crate::motion::reduce_motion();
        self.last_anim = Instant::now();
        self.mouse_hover_unlocked = false;
        unsafe { let _ = GetCursorPos(&mut self.open_cursor_pt); }
        self.dirty = true;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y + (self.slide_spring.pos * dpi).round() as i32,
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
        self.user_files.clear();
        self.file_search.request(None);
        if let Some(s) = self.surface.as_ref() {
            s.start_compositor_scale_spring(1.0, 0.965);
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.slide_spring.set_target(-14.0);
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
        // Keep DCompSurface + icon cache allocated so Spotlight re-opens in < 1 ms!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn rebuild_results(&mut self, cfg: &AppConfig) {
        let lang = cfg.language;
        let q = self.query.trim();
        let q_low = q.to_lowercase();
        self.results.clear();
        let direct_path = absolute_file_path(q);
        let query = if direct_path.is_some() { None } else { files::query_for(q) };
        if self.file_search.request(query.clone()) {
            self.user_files.clear();
        }
        if let Some(path) = direct_path {
            self.results.push(SpotlightResult {
                title: tr(lang, "Abrir ruta", "Open path").into(),
                subtitle: path.clone(),
                badge: "PATH".into(),
                accent: [56, 189, 248],
                kind: SpotlightKind::File { path },
            });
            self.selected = 0;
            return;
        }

        // Explicit searches include subfolders. Ordinary searches stay at the top level.
        if q_low == "files" || q_low == "archivos" || q_low.starts_with("files ")
            || q_low.starts_with("archivos ") || matches!(q_low.as_str(), "recent files" | "archivos recientes" | "recientes") {
            if let Some(query) = query.as_ref() {
                for (name, path, _) in self.user_files.iter().take(MAX_RESULTS) {
                    self.results.push(SpotlightResult {
                        title: name.clone(),
                        subtitle: path.clone(),
                        badge: "FILE".into(),
                        accent: [56, 189, 248],
                        kind: SpotlightKind::File { path: path.clone() },
                    });
                }
                if self.results.is_empty() {
                    self.results.push(SpotlightResult {
                        title: if self.file_search.pending {
                            tr(lang, "Buscando archivos…", "Searching files…")
                        } else {
                            tr(lang, "Sin resultados en la búsqueda limitada", "No matches in the limited search")
                        }.into(),
                        subtitle: if query.text.is_empty() {
                            tr(lang, "Archivos modificados en Escritorio, Documentos y Descargas", "Files modified in Desktop, Documents and Downloads").into()
                        } else { query.text.clone() },
                        badge: "FILE".into(),
                        accent: [56, 189, 248],
                        kind: SpotlightKind::Info,
                    });
                }
            } else {
                self.results.push(SpotlightResult {
                    title: tr(lang, "Escribe el nombre del archivo", "Enter a file name").into(),
                    subtitle: tr(lang, "archivos nombre · busca en subcarpetas", "files name · searches subfolders").into(),
                    badge: "FILE".into(), accent: [56, 189, 248], kind: SpotlightKind::Info,
                });
            }
            self.selected = 0;
            return;
        }

        // 00. Direct Text-to-Siri Execution (`> <cmd>` or `siri <cmd>`)
        let siri_cmd_opt = q
            .strip_prefix('>')
            .map(str::trim)
            .or_else(|| {
                if q_low.starts_with("siri ") {
                    Some(q[5..].trim())
                } else {
                    None
                }
            })
            .filter(|s| !s.is_empty());
        if let Some(siri_cmd) = siri_cmd_opt {
            self.results.push(SpotlightResult {
                title: format!("✦ Siri: \"{}\"", siri_cmd),
                subtitle: tr(
                    lang,
                    "Ejecutar comando local de Siri 2.0 (admite acciones encadenadas con «y»)",
                    "Execute local Siri 2.0 command (supports chained actions with «and»)",
                )
                .to_string(),
                badge: "SIRI".to_string(),
                accent: [186, 102, 255],
                kind: SpotlightKind::Command(AppAction::ExecuteSiriText(siri_cmd.to_string())),
            });
        }

        // 0a. Instant Emoji & Symbol Search (`:fire`, `:rocket`, `emoji ...`) -> Enter copies emoji!
        if q_low.starts_with(':') || q_low == "emoji" || q_low.starts_with("emoji ") {
            let needle = q_low
                .strip_prefix(':')
                .or_else(|| q_low.strip_prefix("emoji "))
                .unwrap_or("")
                .trim();
            for (glyph, code, label_es, label_en) in search_emojis(needle) {
                self.results.push(SpotlightResult {
                    title: format!("{}  {}", glyph, tr(lang, label_es, label_en)),
                    subtitle: format!(":{}  ·  {}", code, tr(lang, "Enter para copiar emoji", "Enter to copy emoji")),
                    badge: "EMOJI".to_string(),
                    accent: [255, 196, 48],
                    kind: SpotlightKind::Emoji {
                        glyph: glyph.to_string(),
                        shortcode: format!(":{}", code),
                    },
                });
                if self.results.len() >= MAX_RESULTS {
                    break;
                }
            }
            if !self.results.is_empty() {
                self.selected = 0;
                return;
            }
        }

        // 0. Live HEX Color Previewer (e.g. "#0A84FF" or "#FF375F")
        if let Some((hex_norm, rgb)) = parse_hex_color(q) {
            self.results.push(SpotlightResult {
                title: format!("{}  ·  rgb({}, {}, {})", hex_norm, rgb[0], rgb[1], rgb[2]),
                subtitle: tr(lang, "Color HEX · Pulsa Enter para copiar código", "HEX Color · Press Enter to copy code").to_string(),
                badge: "HEX".to_string(),
                accent: rgb,
                kind: SpotlightKind::ColorSwatch(hex_norm, rgb),
            });
        }

        // 0b. Direct URLs & Bang Site Shortcuts ("yt ...", "gh ...", "wiki ...", "https://...")
        if let Some(rest) = q_low.strip_prefix("yt ").filter(|s| !s.trim().is_empty()) {
            let enc = url_enc(rest.trim());
            self.results.push(SpotlightResult {
                title: format!("YouTube: \"{}\"", rest.trim()),
                subtitle: "youtube.com/results".to_string(),
                badge: "YT".to_string(),
                accent: [255, 52, 52],
                kind: SpotlightKind::OpenUrl(format!("https://www.youtube.com/results?search_query={}", enc)),
            });
        } else if let Some(rest) = q_low.strip_prefix("gh ").filter(|s| !s.trim().is_empty()) {
            let enc = url_enc(rest.trim());
            self.results.push(SpotlightResult {
                title: format!("GitHub: \"{}\"", rest.trim()),
                subtitle: "github.com/search".to_string(),
                badge: "GH".to_string(),
                accent: [180, 188, 206],
                kind: SpotlightKind::OpenUrl(format!("https://github.com/search?q={}", enc)),
            });
        } else if let Some(rest) = q_low.strip_prefix("wiki ").filter(|s| !s.trim().is_empty()) {
            let enc = url_enc(rest.trim());
            let sub = match lang {
                crate::config::Language::Es => "es.wikipedia.org",
                crate::config::Language::En => "en.wikipedia.org",
            };
            self.results.push(SpotlightResult {
                title: format!("Wikipedia: \"{}\"", rest.trim()),
                subtitle: sub.to_string(),
                badge: "WIKI".to_string(),
                accent: [148, 174, 224],
                kind: SpotlightKind::OpenUrl(format!("https://{}/w/index.php?search={}", sub, enc)),
            });
        } else if looks_like_url(q) {
            let full = if q_low.starts_with("http://") || q_low.starts_with("https://") {
                q.to_string()
            } else {
                format!("https://{}", q)
            };
            self.results.push(SpotlightResult {
                title: format!("{} {}", tr(lang, "Abrir enlace:", "Open URL:"), q),
                subtitle: full.clone(),
                badge: "URL".to_string(),
                accent: [56, 189, 248],
                kind: SpotlightKind::OpenUrl(full),
            });
        }

        // 0c. Instant Utilities: Unix Timestamp ("now" / "unix" / "timestamp") & UUID v4 ("uuid" / "guid")
        if matches!(q_low.as_str(), "unix" | "timestamp" | "epoch" | "now") {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let s = secs.to_string();
            self.results.push(SpotlightResult {
                title: format!("Unix: {}", s),
                subtitle: tr(lang, "Timestamp actual en segundos · Enter para copiar", "Current Unix epoch seconds · Enter to copy").to_string(),
                badge: "UNIX".to_string(),
                accent: [100, 210, 255],
                kind: SpotlightKind::CalcResult(s),
            });
        } else if matches!(q_low.as_str(), "uuid" | "guid") {
            let u = generate_uuid_v4();
            self.results.push(SpotlightResult {
                title: u.clone(),
                subtitle: tr(lang, "Nuevo UUID v4 aleatorio · Enter para copiar", "Fresh random UUID v4 · Enter to copy").to_string(),
                badge: "UUID".to_string(),
                accent: [191, 90, 242],
                kind: SpotlightKind::CalcResult(u),
            });
        } else if matches!(q_low.as_str(), "pass" | "password" | "clave") {
            let pw = generate_strong_password(16);
            self.results.push(SpotlightResult {
                title: pw.clone(),
                subtitle: tr(lang, "Contraseña segura (16 car.) · Enter para copiar", "Strong 16-char password · Enter to copy").to_string(),
                badge: "PASS".to_string(),
                accent: [48, 209, 88],
                kind: SpotlightKind::CalcResult(pw),
            });
        } else if let Some((copy_v, disp, sub)) = eval_date_or_countdown(&q_low, lang) {
            self.results.push(SpotlightResult {
                title: disp,
                subtitle: sub,
                badge: "DATE".to_string(),
                accent: [255, 69, 58],
                kind: SpotlightKind::CalcResult(copy_v),
            });
        } else if let Some((copy_v, disp, sub)) = eval_dev_tools(q, &q_low, lang) {
            self.results.push(SpotlightResult {
                title: disp,
                subtitle: sub,
                badge: "DEV".to_string(),
                accent: [124, 158, 255],
                kind: SpotlightKind::CalcResult(copy_v),
            });
        } else if let Some((copy_v, disp, sub)) = eval_currency_conversion(&q_low, lang) {
            self.results.push(SpotlightResult {
                title: disp,
                subtitle: sub,
                badge: "FX".to_string(),
                accent: [48, 209, 88],
                kind: SpotlightKind::CalcResult(copy_v),
            });
        } else if let Some(plan) = parse_spotlight_power_plan(&q_low) {
            self.results.push(SpotlightResult {
                title: format!(
                    "{}: {}",
                    tr(lang, "Cambiar plan de energía", "Switch Windows power plan"),
                    plan.label(lang)
                ),
                subtitle: tr(lang, "Aplica el esquema de Windows inmediatamente (sin reinicio)", "Applies Windows power scheme instantly (zero stall)").to_string(),
                badge: "PWR".to_string(),
                accent: plan.accent_rgb(),
                kind: SpotlightKind::Command(AppAction::SetPowerPlan(plan)),
            });
        } else if let Some(mins) = parse_spotlight_timer_mins(&q_low) {
            self.results.push(SpotlightResult {
                title: format!(
                    "{} {} min",
                    tr(lang, "Iniciar temporizador de", "Start Dynamic Island timer for"),
                    mins
                ),
                subtitle: tr(lang, "Cuenta atrás en vivo en la Isla Dinámica + Widget", "Live countdown on Dynamic Island + Desktop Widget").to_string(),
                badge: "TIME".to_string(),
                accent: [255, 159, 10],
                kind: SpotlightKind::Command(AppAction::StartQuickTimer(mins)),
            });
        } else if matches!(q_low.as_str(), "sys" | "system" | "uptime" | "pc" | "disco" | "disk") {
            let up = format_uptime_compact(get_system_uptime_secs());
            let (used_gb, tot_gb) = query_disk_c_usage();
            let mon = get_primary_monitor_rect();
            let summary = format!(
                "Uptime {} · C: {:.0}/{:.0} GB · {}×{}",
                up,
                used_gb,
                tot_gb,
                mon.right - mon.left,
                mon.bottom - mon.top
            );
            self.results.push(SpotlightResult {
                title: summary.clone(),
                subtitle: tr(lang, "Diagnóstico instantáneo del PC · Enter para copiar", "Instant PC System Diagnostics · Enter to copy").to_string(),
                badge: "SYS".to_string(),
                accent: [48, 209, 88],
                kind: SpotlightKind::CalcResult(summary),
            });
        } else if let Some(pct) = parse_brightness_shortcut(&q_low) {
            self.results.push(SpotlightResult {
                title: format!("{} {}%", tr(lang, "Ajustar brillo al", "Set monitor brightness to"), pct),
                subtitle: tr(lang, "Brillo hardware DDC/CI + OSD Liquid Glass", "Hardware DDC/CI Brightness + Liquid Glass OSD").to_string(),
                badge: "SUN".to_string(),
                accent: [255, 204, 0],
                kind: SpotlightKind::Command(AppAction::ExecuteSiriText(format!("brillo {}", pct))),
            });
        } else if let Some((copy_v, disp, sub)) = eval_text_transform(q, lang) {
            self.results.push(SpotlightResult {
                title: disp,
                subtitle: sub,
                badge: "TXT".to_string(),
                accent: [100, 210, 255],
                kind: SpotlightKind::CalcResult(copy_v),
            });
        }

        // 1. Live Programmer Base Converter ("0xff", "0b101010", "255 hex", "42 bin")
        if !q.is_empty() {
            if let Some((copy_val, display, desc)) = eval_base_conversion(&q_low) {
                self.results.push(SpotlightResult {
                    title: display,
                    subtitle: format!("{} · {}", desc, tr(lang, "Enter para copiar", "Enter to copy")),
                    badge: "BASE".to_string(),
                    accent: [100, 210, 255],
                    kind: SpotlightKind::CalcResult(copy_val),
                });
            }
        }

        // 1a. Natural Percentage Math ("15% of 240", "20% de 85", "240 + 21%", "100 - 15%")
        if !q.is_empty() {
            if let Some((res_str, desc)) = eval_percent_math(&q_low) {
                self.results.push(SpotlightResult {
                    title: format!("= {}", res_str),
                    subtitle: format!("{} · {}", desc, tr(lang, "Enter para copiar", "Enter to copy")),
                    badge: "%".to_string(),
                    accent: [255, 159, 10],
                    kind: SpotlightKind::CalcResult(res_str),
                });
            }
        }

        // 1b. Live Unit Converter (e.g. "100 km to mi", "25 c to f", "500 mb to gb", "10 kg to lb")
        if !q.is_empty() {
            if let Some((res_str, desc)) = eval_unit_conversion(&q_low) {
                self.results.push(SpotlightResult {
                    title: format!("= {}", res_str),
                    subtitle: format!("{} · {}", desc, tr(lang, "Enter para copiar", "Enter to copy")),
                    badge: "UNIT".to_string(),
                    accent: [48, 209, 88],
                    kind: SpotlightKind::CalcResult(res_str),
                });
            }
        }

        // 1b. Live Math Calculator (e.g. "240 * 16", "(1920-388)/2", "sqrt(144)", "2^10")
        if !q.is_empty() && looks_like_math(q) {
            if let Some(val) = eval_math_expr(q) {
                let formatted = format_number(val);
                self.results.push(SpotlightResult {
                    title: format!("= {}", formatted),
                    subtitle: tr(lang, "Calculadora · Pulsa Enter para copiar al portapapeles", "Calculator · Press Enter to copy result").to_string(),
                    badge: "CALC".to_string(),
                    accent: [255, 159, 10],
                    kind: SpotlightKind::CalcResult(formatted),
                });
            }
        }

        // 1b. Calculator Tape History ("=" or "hist")
        if q_low == "=" || q_low == "hist" || q_low == "calc" {
            for (expr, val) in &self.calc_tape {
                self.results.push(SpotlightResult {
                    title: format!("= {}", val),
                    subtitle: format!("{} · {}", expr, tr(lang, "Historial de cálculos · Enter para copiar", "Calc history · Enter to copy")),
                    badge: "CALC".to_string(),
                    accent: [255, 159, 10],
                    kind: SpotlightKind::CalcResult(val.clone()),
                });
                if self.results.len() >= MAX_RESULTS {
                    break;
                }
            }
            if !self.results.is_empty() {
                self.selected = 0;
                return;
            }
        }

        // 1c. Clipboard History Viewer + Persistent Pinned Favorites ("clip", "cb", "portapapeles")
        if q_low == "clip" || q_low == "cb" || q_low.starts_with("clip ") || q_low.starts_with("portapap") {
            let filter = q_low
                .strip_prefix("clip ")
                .or_else(|| q_low.strip_prefix("portapapeles "))
                .unwrap_or("")
                .trim();
            if matches!(filter, "clear" | "limpiar" | "vaciar" | "borrar") {
                self.results.push(SpotlightResult {
                    title: tr(lang, "Limpiar historial del portapapeles", "Clear clipboard history").to_string(),
                    subtitle: tr(lang, "Borra entradas temporales y conserva tus ★ favoritos fijados", "Clears temporary clips while keeping ★ pinned favorites").to_string(),
                    badge: "CLR".to_string(),
                    accent: [255, 69, 58],
                    kind: SpotlightKind::ClearClipboardHistory,
                });
                self.selected = 0;
                return;
            }
            // Pinned favorites always appear FIRST with gold star badge!
            for item in &cfg.pinned_clips {
                if !filter.is_empty() && !item.to_lowercase().contains(filter) {
                    continue;
                }
                let one_line = item.chars().take(240).collect::<String>().replace('\r', "").replace('\n', " ⏎ ");
                self.results.push(SpotlightResult {
                    title: format!("★ {}", one_line),
                    subtitle: tr(lang, "Fijado permanentemente · Enter copiar · Ctrl+P desfijar", "Pinned favorite · Enter copy · Ctrl+P unpin").to_string(),
                    badge: "PIN".to_string(),
                    accent: [255, 196, 48],
                    kind: SpotlightKind::ClipboardItem(item.clone()),
                });
                if self.results.len() >= MAX_RESULTS {
                    break;
                }
            }
            for item in &self.clipboard_history {
                if cfg.pinned_clips.iter().any(|p| p == item) {
                    continue;
                }
                if !filter.is_empty() && !item.to_lowercase().contains(filter) {
                    continue;
                }
                let one_line = item.chars().take(240).collect::<String>().replace('\r', "").replace('\n', " ⏎ ");
                self.results.push(SpotlightResult {
                    title: one_line,
                    subtitle: tr(lang, "Portapapeles · Enter copiar · Ctrl+P fijar favorito", "Clipboard · Enter copy · Ctrl+P pin favorite").to_string(),
                    badge: "CLIP".to_string(),
                    accent: [191, 90, 242],
                    kind: SpotlightKind::ClipboardItem(item.clone()),
                });
                if self.results.len() >= MAX_RESULTS {
                    break;
                }
            }
            if self.results.is_empty() {
                self.results.push(SpotlightResult {
                    title: tr(lang, "Historial del portapapeles vacío", "Clipboard history is empty").to_string(),
                    subtitle: if cfg.clipboard_history_enabled {
                        tr(lang, "Copia texto con Ctrl+C para guardarlo aquí", "Copy text with Ctrl+C to capture it here")
                    } else {
                        tr(lang, "Actívalo en Ajustes → General → Portapapeles", "Enable it in Settings → General → Clipboard")
                    }.to_string(),
                    badge: "CLIP".to_string(),
                    accent: [191, 90, 242],
                    kind: SpotlightKind::ClipboardItem(String::new()),
                });
            }
            self.selected = 0;
            return;
        }

        // 2. Built-in Aether & Windows Quick Commands
        let commands: Vec<(&str, &str, &str, [u8; 3], AppAction)> = vec![
            (
                tr(lang, "Modo Oscuro / Claro (Dark Mode)", "Dark Mode (Switch Light & Dark)"),
                tr(lang, "Acción · Alterna el tema claro y oscuro en Windows y Aether", "Action · Switch light and dark across Windows & Aether"),
                "DARK",
                [138, 168, 255],
                AppAction::ToggleSystemDarkMode,
            ),
            (
                tr(lang, "Apariencia y Liquid Glass", "Appearance & Liquid Glass Studio"),
                tr(lang, "Desenfoque, opacidad de cristal y estilos de iconos", "Glass blur, opacity & Transparent/Dark/Tinted icons"),
                "GLASS",
                [90, 200, 250],
                AppAction::OpenSettingsTab(1),
            ),
            (
                tr(lang, "Mission Control (Exposé — Todas las ventanas)", "Mission Control (Exposé — All Windows)"),
                "Ctrl + Alt + M · Vista panorámica en vivo GPU",
                "EXP",
                [90, 200, 250],
                AppAction::ToggleMissionControl,
            ),
            (
                tr(lang, "Centro de Control iOS 27", "iOS 27 Control Center"),
                "Ctrl + Alt + N · Brillo, Audio, GPU, Enfoque",
                "CTRL",
                [10, 132, 255],
                AppAction::ToggleControlCenter,
            ),
            (
                tr(lang, "Opciones de Energía (Bloquear / Suspender / Apagar)", "Power Options (Lock / Sleep / Shut Down)"),
                tr(lang, "Panel Liquid Glass macOS 27", "macOS 27 Liquid Glass Power Sheet"),
                "PWR",
                [255, 69, 58],
                AppAction::OpenPowerDialog,
            ),
            (
                tr(lang, "Modo No Molestar (Enfoque)", "Do Not Disturb Focus Mode"),
                tr(lang, "Silencia alertas y banners en la Isla Dinámica", "Silences Dynamic Island popups and banners"),
                "DND",
                [138, 92, 255],
                AppAction::ToggleDoNotDisturb,
            ),
            (
                tr(lang, "Luz Nocturna (Night Shift filtro cálido)", "Night Shift (Warm Hardware Filter)"),
                tr(lang, "Reduce luz azul en todos los monitores (0% CPU)", "Reduces blue light across all displays (0% CPU)"),
                "WARM",
                [255, 168, 48],
                AppAction::ToggleNightShift,
            ),
            (
                tr(lang, "Modo Juego (Bloquear tecla Windows)", "Game Mode (Lock Windows Key)"),
                tr(lang, "Evita salidas accidentales al escritorio en juegos", "Prevents accidental desktop exit while gaming"),
                "GAME",
                [48, 209, 88],
                AppAction::ToggleGameModeWinLock,
            ),
            (
                tr(lang, "Explorador de archivos", "File Explorer"),
                tr(lang, "Abrir el Explorador nativo de Windows (Win+E)", "Open native Windows File Explorer (Win+E)"),
                "WIN",
                [10, 132, 255],
                AppAction::OpenFinder,
            ),
            (
                tr(lang, "Ajustes de Aether Interface", "Aether Interface Settings"),
                tr(lang, "Personalizar Dock, Isla, Widgets y Fondos 4K", "Customize Dock, Island, Widgets & 4K Wallpapers"),
                "CMD",
                [10, 132, 255],
                AppAction::OpenSettings,
            ),
            (
                tr(lang, "Mostrar / Ocultar Barra de Windows", "Toggle Windows Taskbar"),
                "Ctrl + Alt + T",
                "WIN",
                [88, 166, 255],
                AppAction::ToggleTaskbar,
            ),
            (
                tr(lang, "Mostrar / Ocultar Widgets iPhone", "Toggle Desktop Widgets"),
                "Ctrl + Alt + W",
                "IOS",
                [48, 209, 88],
                AppAction::ToggleWidgets,
            ),
            (
                tr(lang, "Mostrar / Ocultar Iconos del Escritorio", "Toggle Desktop Icons"),
                tr(lang, "Modo escritorio limpio", "Clean desktop mode"),
                "ZEN",
                [175, 82, 222],
                AppAction::ToggleDesktopIcons,
            ),
            (
                tr(lang, "Captura Studio Instantánea (PNG + Portapapeles)", "Instant Studio Screenshot (PNG + Clipboard)"),
                "Ctrl + Alt + P · Escritorio PNG sin pérdida + Portapapeles",
                "PNG",
                [56, 212, 168],
                AppAction::CaptureStudioScreenshot,
            ),
            (
                tr(lang, "Recorte de pantalla (Snipping Tool)", "Screen Snip (Snipping Tool)"),
                "Win + Shift + S",
                "SNAP",
                [90, 200, 250],
                AppAction::Screenshot,
            ),
            (
                tr(lang, "Temporizador Pomodoro (25 min)", "Pomodoro Timer (25 min)"),
                tr(lang, "Inicia en la Isla Dinámica", "Starts in Dynamic Island"),
                "25M",
                [255, 159, 10],
                AppAction::StartQuickTimer(25),
            ),
            (
                tr(lang, "Iniciar Cronómetro (Precisión 0.1s)", "Start Stopwatch (0.1s Precision)"),
                tr(lang, "Sincronizado en Isla Dinámica y Widget", "Synced across Dynamic Island & Widget"),
                "CRON",
                [56, 189, 248],
                AppAction::ExecuteSiriText("inicia el cronometro".into()),
            ),
            (
                tr(lang, "Encajar ventana: Tercio Izquierdo (1/3)", "Snap Window: Left Third (1/3)"),
                tr(lang, "Diseño Studio de 3 columnas", "3-column Studio tiling"),
                "1/3",
                [56, 189, 248],
                AppAction::SnapWindow(4),
            ),
            (
                tr(lang, "Encajar ventana: Tercio Central (2/3)", "Snap Window: Center Third (2/3)"),
                tr(lang, "Diseño Studio de 3 columnas", "3-column Studio tiling"),
                "2/3",
                [56, 189, 248],
                AppAction::SnapWindow(5),
            ),
            (
                tr(lang, "Encajar ventana: Tercio Derecho (3/3)", "Snap Window: Right Third (3/3)"),
                tr(lang, "Diseño Studio de 3 columnas", "3-column Studio tiling"),
                "3/3",
                [56, 189, 248],
                AppAction::SnapWindow(6),
            ),
            (
                tr(lang, "Bloquear equipo", "Lock PC"),
                tr(lang, "Bloquea tu sesión de Windows", "Lock Windows session"),
                "LOCK",
                [255, 69, 58],
                AppAction::LockPc,
            ),
            (
                tr(lang, "Cuentagotas de color (Lupa 240Hz)", "Screen Color Picker (240Hz Loupe)"),
                "Ctrl + Alt + C · HEX / RGB / HSL",
                "PICK",
                [255, 55, 95],
                AppAction::StartColorPicker,
            ),
            (
                tr(lang, "Modo Café (Mantener PC despierto)", "Caffeine Mode (Keep PC Awake)"),
                tr(lang, "Evita que Windows apague la pantalla", "Prevents Windows display/PC sleep"),
                "CAFE",
                [255, 159, 10],
                AppAction::ToggleKeepAwake,
            ),
            (
                tr(lang, "Encajar ventana: Mitad Izquierda", "Snap Window: Left Half"),
                "Ctrl + Alt + ←",
                "SNAP",
                [56, 189, 248],
                AppAction::SnapWindow(0),
            ),
            (
                tr(lang, "Encajar ventana: Mitad Derecha", "Snap Window: Right Half"),
                "Ctrl + Alt + →",
                "SNAP",
                [56, 189, 248],
                AppAction::SnapWindow(1),
            ),
            (
                tr(lang, "Encajar ventana: Centrada Estudio", "Snap Window: Centered Studio"),
                "Ctrl + Alt + ↓",
                "SNAP",
                [162, 89, 255],
                AppAction::SnapWindow(3),
            ),
            (
                tr(lang, "Ajustes → Fluid Dock", "Settings → Fluid Dock"),
                tr(lang, "Tamaño, material, magnificación e iconos", "Size, material, magnification & icons"),
                "DOCK",
                [10, 132, 255],
                AppAction::OpenSettingsTab(1),
            ),
            (
                tr(lang, "Ajustes → Isla Dinámica", "Settings → Dynamic Island"),
                tr(lang, "Música, Mixer WASAPI y Temporizador", "Media, WASAPI Mixer & Timer"),
                "ISLA",
                [255, 159, 10],
                AppAction::OpenSettingsTab(2),
            ),
            (
                tr(lang, "Ajustes → Widgets iPhone", "Settings → iPhone Widgets"),
                tr(lang, "12 widgets S/M/L, ciudad clima y bolsa", "12 S/M/L widgets, weather & stocks"),
                "WDGT",
                [48, 209, 88],
                AppAction::OpenSettingsTab(3),
            ),
            (
                tr(lang, "Ajustes → Fondos 4K", "Settings → 4K Wallpapers"),
                tr(lang, "Galería de 16 fondos procedurales 4K", "16 curated 4K studio wallpapers"),
                "4K",
                [191, 90, 242],
                AppAction::OpenSettingsTab(4),
            ),
            (
                tr(lang, "Buscar actualizaciones de Aether", "Check for Aether Updates"),
                tr(lang, "Comprobar nueva versión .msi", "Check for new .msi release"),
                "UPD",
                [56, 212, 248],
                AppAction::OpenSettingsTab(5),
            ),
            (
                tr(lang, "Reproducir / Pausar Música", "Play / Pause Media"),
                tr(lang, "Control rápido SMTC", "Quick SMTC media toggle"),
                "PLAY",
                [250, 88, 106],
                AppAction::MediaCommand(0),
            ),
            (
                tr(lang, "Siguiente canción", "Next Track"),
                tr(lang, "Salta a la siguiente pista", "Skip to next track"),
                "NEXT",
                [250, 88, 106],
                AppAction::MediaCommand(1),
            ),
            (
                tr(lang, "Silenciar / Activar Volumen General", "Mute / Unmute Master Audio"),
                tr(lang, "Audio maestro WASAPI", "WASAPI master mute"),
                "MUTE",
                [255, 159, 10],
                AppAction::MediaCommand(3),
            ),
            (
                tr(lang, "Vaciar Papelera de reciclaje", "Empty Recycle Bin"),
                tr(lang, "Limpia archivos eliminados", "Clear deleted files"),
                "TRASH",
                [255, 105, 97],
                AppAction::EmptyTrash,
            ),
        ];

        // Dynamic master volume command: "vol 60" or "volumen 40"
        if let Some(rest) = q_low.strip_prefix("vol ").or_else(|| q_low.strip_prefix("volumen ")) {
            if let Ok(pct) = rest.trim().trim_end_matches('%').parse::<u8>() {
                let p = pct.min(100);
                self.results.push(SpotlightResult {
                    title: format!("{} {}%", tr(lang, "Ajustar volumen al", "Set master volume to"), p),
                    subtitle: "WASAPI Audio Master · Enter".to_string(),
                    badge: format!("{}%", p),
                    accent: [10, 132, 255],
                    kind: SpotlightKind::Command(AppAction::SetMasterVolumePct(p)),
                });
            }
        }

        // Dynamic timer command: "timer 15"
        if let Some(rest) = q_low.strip_prefix("timer ").or_else(|| q_low.strip_prefix("temporizador ")) {
            if let Ok(mins) = rest.trim().parse::<u64>() {
                if (1..=180).contains(&mins) {
                    self.results.push(SpotlightResult {
                        title: format!("{} {} min", tr(lang, "Iniciar temporizador de", "Start timer for"), mins),
                        subtitle: tr(lang, "Sincronizado con la Isla Dinámica y Widget", "Synced with Dynamic Island & Widget").to_string(),
                        badge: format!("{}M", mins),
                        accent: [255, 159, 10],
                        kind: SpotlightKind::Command(AppAction::StartQuickTimer(mins)),
                    });
                }
            }
        }

        if q_low.is_empty() {
            // Boost recently launched apps first, then curated quick commands!
            for rpath in self.recent_apps.iter().take(2) {
                if let Some(app) = self.apps.iter().find(|a| a.launch_path.eq_ignore_ascii_case(rpath)) {
                    self.results.push(SpotlightResult {
                        title: app.name.clone(),
                        subtitle: tr(lang, "Usada recientemente", "Recently launched").to_string(),
                        badge: "REC".to_string(),
                        accent: [56, 189, 248],
                        kind: SpotlightKind::App {
                            launch: app.launch_path.clone(),
                            icon: app.icon_path.clone(),
                            args: app.args.clone(),
                        },
                    });
                }
            }
            for (title, sub, badge, acc, act) in commands.into_iter().take(MAX_RESULTS.saturating_sub(self.results.len() + 2)) {
                self.results.push(SpotlightResult {
                    title: title.to_string(),
                    subtitle: sub.to_string(),
                    badge: badge.to_string(),
                    accent: acc,
                    kind: SpotlightKind::Command(act),
                });
            }
            for app in self.apps.iter().take(2) {
                if self.results.len() >= MAX_RESULTS {
                    break;
                }
                if !self.results.iter().any(|r| r.title == app.name) {
                    self.results.push(SpotlightResult {
                        title: app.name.clone(),
                        subtitle: app.subtitle.clone(),
                        badge: "APP".to_string(),
                        accent: [120, 140, 220],
                        kind: SpotlightKind::App {
                            launch: app.launch_path.clone(),
                            icon: app.icon_path.clone(),
                            args: app.args.clone(),
                        },
                    });
                }
            }
        } else {
            let mut scored: Vec<(i32, SpotlightResult)> = Vec::new();
            let clean_q = q_low.trim_start_matches('>').trim();

            for (title, sub, badge, acc, act) in commands {
                if let Some(sc) = fuzzy_score(&title.to_lowercase(), clean_q)
                    .or_else(|| fuzzy_score(&sub.to_lowercase(), clean_q).map(|s| s - 15))
                {
                    let bonus = if q_low.starts_with('>') { 60 } else { 0 };
                    scored.push((
                        sc + bonus,
                        SpotlightResult {
                            title: title.to_string(),
                            subtitle: sub.to_string(),
                            badge: badge.to_string(),
                            accent: acc,
                            kind: SpotlightKind::Command(act),
                        },
                    ));
                }
            }

            if !q_low.starts_with('>') {
                // Live open windows switcher (boosted so switching active apps is instantaneous!)
                for win in &self.open_windows {
                    let s1 = fuzzy_score(&win.app_name.to_lowercase(), clean_q);
                    let s2 = fuzzy_score(&win.title.to_lowercase(), clean_q);
                    if let Some(sc) = s1.max(s2) {
                        scored.push((
                            sc + 26,
                            SpotlightResult {
                                title: win.title.clone(),
                                subtitle: format!("{} · {}", tr(lang, "Ventana abierta", "Open Window"), win.app_name),
                                badge: "WIN".to_string(),
                                accent: [48, 209, 88],
                                kind: SpotlightKind::Window {
                                    hwnd: win.hwnd,
                                    icon: win.exe_path.clone(),
                                },
                            },
                        ));
                    }
                }
                for app in &self.apps {
                    if let Some(sc) = fuzzy_score(&app.name.to_lowercase(), clean_q) {
                        scored.push((
                            sc + 10,
                            SpotlightResult {
                                title: app.name.clone(),
                                subtitle: app.subtitle.clone(),
                                badge: "APP".to_string(),
                                accent: [96, 132, 240],
                                kind: SpotlightKind::App {
                                    launch: app.launch_path.clone(),
                                    icon: app.icon_path.clone(),
                                    args: app.args.clone(),
                                },
                            },
                        ));
                    }
                }
                // Live local file search across Downloads, Desktop & Documents (when query >= 2 chars)
                if clean_q.len() >= 2 {
                    for (fname, fpath, folder_lbl) in &self.user_files {
                        if let Some(sc) = fuzzy_score(&fname.to_lowercase(), clean_q) {
                            scored.push((
                                sc - 4,
                                SpotlightResult {
                                    title: fname.clone(),
                                    subtitle: format!("{} · {}", folder_lbl, fpath),
                                    badge: "FILE".to_string(),
                                    accent: [56, 189, 248],
                                    kind: SpotlightKind::File { path: fpath.clone() },
                                },
                            ));
                        }
                    }
                }
            }

            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
            for (_, r) in scored.into_iter().take(MAX_RESULTS.saturating_sub(self.results.len())) {
                self.results.push(r);
            }

            if self.results.len() < MAX_RESULTS && (self.filter == SpotlightFilter::All || self.filter == SpotlightFilter::Web) {
                self.results.push(SpotlightResult {
                    title: format!("{} \"{}\"", tr(lang, "Buscar en la web:", "Search Web:"), q),
                    subtitle: "Google Search".to_string(),
                    badge: "WEB".to_string(),
                    accent: [66, 133, 244],
                    kind: SpotlightKind::WebSearch(q.to_string()),
                });
            }
        }

        if self.filter != SpotlightFilter::All {
            self.results.retain(|r| self.filter.matches(&r.kind));
        }

        self.results.truncate(MAX_RESULTS);
        if self.selected >= self.results.len() {
            self.selected = 0;
        }
    }

    fn refresh_file_results(&mut self, cfg: &AppConfig) {
        if let Some(files) = self.file_search.poll() {
            if self.visible {
                self.user_files = files;
                self.rebuild_results(cfg);
                self.dirty = true;
            }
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
        let a_moved = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_moved = self.slide_spring.step(dt, slide_cfg);
        let win_moved = a_moved || y_moved;

        if self.closing {
            let cur_y = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            let alpha_u8 = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            if alpha_u8 <= 4 || (!a_moved && !y_moved) {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.anchor_x, cur_y, alpha_u8);
            }
            return;
        }

        self.refresh_file_results(cfg);
        let target_pill_y = SHADOW_PAD + 62.0 + CHIPS_H_DIP + 7.0 + self.selected as f32 * 52.0;
        if !self.sel_pill_init {
            self.sel_pill_spring.snap(target_pill_y);
            self.sel_pill_init = true;
            self.sel_pill_moving = false;
        } else {
            self.sel_pill_spring.set_target(target_pill_y);
            let moved = self.sel_pill_spring.step(dt, SpringConfig::PILL_GLIDE);
            self.sel_pill_moving = self.sel_pill_spring.is_moving(SpringConfig::PILL_GLIDE);
            if moved {
                self.dirty = true;
            }
        }
        if self.rows_animating {
            self.dirty = true;
        }
        let cur_y = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
        let alpha_u8 = (self.alpha_spring.pos.clamp(0.05, 1.0) * 255.0).round() as u8;
        if !self.dirty {
            if win_moved {
                if let Some(s) = self.surface.as_ref() {
                    s.present_cached_pos_alpha(self.anchor_x, cur_y, alpha_u8);
                }
            }
            return;
        }
        self.dirty = false;
        self.rows_animating = false;
        self.row_rects.clear();
        self.chip_rects.clear();
        self.pin_btn_rect = None;

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }
        if self.backdrop_bmp.is_none() {
            if let (Some(s), Some((bw, bh, px))) = (self.surface.as_ref(), self.backdrop_pixels.as_ref()) {
                self.backdrop_bmp = d2d_bitmap_from_pbgra(gfx, &s.d2d, *bw, *bh, px);
            }
        }

        // Preload crisp 256px icons for visible app/window results
        if let Some(s) = self.surface.as_ref() {
            for r in &self.results {
                let icon_opt = match &r.kind {
                    SpotlightKind::App { icon, .. } | SpotlightKind::Window { icon, .. } => Some(icon),
                    _ => None,
                };
                if let Some(icon) = icon_opt {
                    if !icon.is_empty() && !self.icon_cache.contains_key(icon) {
                        if let Some(bmp) = extract_app_icon_styled(
                            gfx,
                            &s.d2d,
                            icon,
                            0,
                            cfg.icon_style,
                            IconTint::Original,
                            cfg.accent_rgb(),
                            cfg.macos_app_icons,
                        ) {
                            self.icon_cache.insert(icon.clone(), bmp);
                        }
                    }
                }
            }
        }

        let input_h = 62.0;
        let row_h = 52.0;
        let footer_h = 30.0;
        let has_preview = !self.results.is_empty();
        let list_h = if has_preview {
            (MAX_RESULTS as f32) * row_h + 14.0
        } else {
            42.0
        };
        let card_h = (input_h + CHIPS_H_DIP + list_h + footer_h).min(BAR_H_DIP);

        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + BAR_W_DIP,
            bottom: SHADOW_PAD + card_h,
        };

        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 26.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let light = cfg.is_light_mode();
        let fg = if light { rgba(18, 20, 30, 0.96) } else { rgba(255, 255, 255, 0.96) };
        let fg_sub = if light { rgba(18, 20, 30, 0.56) } else { rgba(255, 255, 255, 0.56) };

        // 1. Real-Time GPU HostBackdropBrush Live Frosted Glass Spotlight Container!
        if live_bg {
            crate::liquid_glass::draw_live_gpu_glass_capsule(
                gfx,
                &d2d,
                card,
                26.0,
                (cfg.glass_opacity + 0.12).min(0.86),
                light,
                accent,
                None,
                false,
            );
        } else {
            let win_w_dip = BAR_W_DIP + SHADOW_PAD * 2.0;
            let win_h_dip = BAR_H_DIP + SHADOW_PAD * 2.0;
            let bd_opt = self
                .backdrop_bmp
                .as_ref()
                .zip(self.backdrop_pixels.as_ref().map(|(w, h, _)| (*w as f32, *h as f32)))
                .map(|(bmp, (bw, bh))| (bmp, map_window_backdrop_src(card, win_w_dip, win_h_dip, bw, bh)));
            draw_liquid_glass_capsule(
                gfx,
                &d2d,
                bd_opt,
                card,
                26.0,
                (cfg.glass_opacity + 0.10).min(0.88),
                light,
                accent,
                None,
                false,
            );
        }

        // 2. Search Input Bar with SF Magnifying Glass + Inline Ghost Autocomplete (`dark — Open`) + Right Preview Icon!
        let m_cx = card.left + 32.0;
        let m_cy = card.top + input_h * 0.5;
        draw_sf_search(gfx, &d2d, m_cx, m_cy, 19.5, if light { rgba(22, 26, 38, 0.72) } else { rgba(255, 255, 255, 0.80) });

        let placeholder = tr(
            cfg.language,
            "Buscar apps, modo oscuro, calcular (240*16) o Siri (> abre Spotify)...",
            "Search apps, dark mode, math (240*16) or Siri (> open Spotify)...",
        );
        let disp = if self.query.is_empty() {
            placeholder.to_string()
        } else {
            format!("{}|", self.query)
        };
        draw_text_left(
            gfx,
            &d2d,
            &disp,
            D2D_RECT_F {
                left: card.left + 56.0,
                top: card.top + 6.0,
                right: card.right - 96.0,
                bottom: card.top + input_h - 4.0,
            },
            18.5,
            if self.query.is_empty() { weight_normal() } else { weight_medium() },
            if self.query.is_empty() { fg_sub } else { fg },
        );

        // Inline Yadokari ghost hint right beside query (`— Open` / `— Abrir`)
        if !self.query.is_empty() {
            if let Some(top_res) = self.results.get(self.selected) {
                let (qw, _) = gfx.measure_text(&disp, 18.5, weight_medium());
                let hint_x = card.left + 56.0 + qw + 10.0;
                if hint_x < card.right - 130.0 {
                    let ghost = format!("— {}", tr(cfg.language, "Abrir", "Open"));
                    draw_text_left(
                        gfx,
                        &d2d,
                        &ghost,
                        D2D_RECT_F {
                            left: hint_x,
                            top: card.top + 8.0,
                            right: card.right - 96.0,
                            bottom: card.top + input_h - 4.0,
                        },
                        16.5,
                        weight_normal(),
                        fg_sub,
                    );
                }
                // Right-side selected preview badge icon inside input bar (Yadokari Screenshot 2!)
                let prev_badge = D2D_RECT_F {
                    left: card.right - 50.0,
                    top: card.top + 15.0,
                    right: card.right - 18.0,
                    bottom: card.top + 47.0,
                };
                match &top_res.kind {
                    SpotlightKind::App { icon, .. } | SpotlightKind::Window { icon, .. } => {
                        if let Some(bmp) = self.icon_cache.get(icon) {
                            draw_fast_bitmap(&d2d, bmp, prev_badge, 1.0);
                        }
                    }
                    SpotlightKind::Command(AppAction::ToggleSystemDarkMode) => {
                        if let Some(bg) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.35 } else { 0.14 })) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_badge, radiusX: 9.0, radiusY: 9.0 }, &bg); }
                        }
                        draw_sf_dark_mode_half(gfx, &d2d, (prev_badge.left + prev_badge.right) * 0.5, (prev_badge.top + prev_badge.bottom) * 0.5, 18.0, fg);
                    }
                    _ => {
                        let [pr, pg, pb] = top_res.accent;
                        if let Some(bg) = solid_brush(&d2d, rgba(pr, pg, pb, 0.28)) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: prev_badge, radiusX: 9.0, radiusY: 9.0 }, &bg); }
                        }
                        draw_text_center(gfx, &d2d, &top_res.badge, prev_badge, 9.0, weight_bold(), fg);
                    }
                }
            }
        } else {
            // Right-side "Alt+Space" shortcut badge when input is empty
            let kb_r = D2D_RECT_F {
                left: card.right - 84.0,
                top: card.top + 19.0,
                right: card.right - 16.0,
                bottom: card.top + 43.0,
            };
            if let Some(kbg) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.44 } else { 0.10 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: kb_r, radiusX: 7.0, radiusY: 7.0 }, &kbg); }
            }
            draw_text_center(gfx, &d2d, "Alt+Space", kb_r, 10.2, weight_semibold(), fg_sub);
        }

        // 2b. Interactive Yadokari Category Filter Chips (`All | Apps | Actions | Files | Web`)
        let chip_y = card.top + input_h;
        let mut cx = card.left + 16.0;
        for &flt in SpotlightFilter::all() {
            let lbl = flt.label(cfg.language);
            let (tw, _) = gfx.measure_text(lbl, 11.4, weight_semibold());
            let cw = tw + 22.0;
            let cr = D2D_RECT_F {
                left: cx,
                top: chip_y + 3.0,
                right: cx + cw,
                bottom: chip_y + CHIPS_H_DIP - 5.0,
            };
            let active = self.filter == flt;
            let bg_c = if active {
                rgba(ar, ag, ab, 0.34)
            } else if light {
                rgba(255, 255, 255, 0.36)
            } else {
                rgba(255, 255, 255, 0.09)
            };
            if let Some(cb) = solid_brush(&d2d, bg_c) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cr, radiusX: 12.0, radiusY: 12.0 }, &cb); }
            }
            if active {
                if let Some(bd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.72)) {
                    unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cr, radiusX: 12.0, radiusY: 12.0 }, &bd, 1.0, None); }
                }
            } else {
                draw_liquid_glass_rim(&d2d, cr, 12.0, 0.24, 0.08, 0.14, 0.8);
            }
            draw_text_center(gfx, &d2d, lbl, cr, 11.2, weight_semibold(), if active { fg } else { fg_sub });
            self.chip_rects.push((cr, flt));
            cx += cw + 8.0;
        }

        // Divider below filter chips
        let list_top = card.top + input_h + CHIPS_H_DIP;
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.28 } else { 0.10 })) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 14.0, y: list_top },
                    D2D_POINT_2F { x: card.right - 14.0, y: list_top },
                    &dv,
                    1.0,
                    None,
                );
            }
        }

        // 3. Split Studio Layout: Left Results List (456px) + Right macOS 27 Quick-Look Preview Pane (276px)!
        let split_x = card.left + 462.0;
        let list_right = if has_preview { split_x - 8.0 } else { card.right - 10.0 };
        if !self.results.is_empty() {
            let glide_row = D2D_RECT_F {
                left: card.left + 10.0,
                top: self.sel_pill_spring.pos,
                right: list_right,
                bottom: self.sel_pill_spring.pos + row_h - 4.0,
            };
            let srr = D2D1_ROUNDED_RECT { rect: glide_row, radiusX: 14.0, radiusY: 14.0 };
            if let Some(sb) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: glide_row.left, y: glide_row.top },
                D2D_POINT_2F { x: glide_row.right, y: glide_row.top },
                rgba(255, 255, 255, if light { 0.56 } else { 0.20 }),
                rgba(ar, ag, ab, if light { 0.24 } else { 0.22 }),
            ) {
                unsafe { d2d.FillRoundedRectangle(&srr, &sb); }
            }
            draw_liquid_glass_rim(&d2d, glide_row, 14.0, 0.52, 0.16, 0.28, 1.0);
        }
        let mut y = list_top + 7.0;
        let row_elapsed = self.rows_reveal_at.elapsed().as_secs_f32();
        let mut any_row_anim = false;
        for (i, res) in self.results.iter().enumerate() {
            let rp = crate::motion::staggered_progress(row_elapsed, i, 0.012, 0.09, 0.19);
            if rp < 0.999 {
                any_row_anim = true;
            }
            let rdy = (1.0 - rp) * 7.0;
            let row = D2D_RECT_F {
                left: card.left + 10.0,
                top: y + rdy,
                right: list_right,
                bottom: y + rdy + row_h - 4.0,
            };
            self.row_rects.push(D2D_RECT_F {
                left: card.left + 10.0,
                top: y,
                right: list_right,
                bottom: y + row_h - 4.0,
            });
            let sel = i == self.selected;
            let row_fg = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F { a: fg.a * rp, ..fg };
            let row_fg_sub = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F { a: fg_sub.a * rp, ..fg_sub };

            // Left Icon (32x32 real app icon or colored action badge)
            let icon_r = D2D_RECT_F {
                left: row.left + 10.0,
                top: row.top + 8.0,
                right: row.left + 42.0,
                bottom: row.top + 40.0,
            };
            match &res.kind {
                SpotlightKind::App { icon, .. }
                | SpotlightKind::Window { icon, .. }
                | SpotlightKind::File { path: icon } => {
                    if let Some(bmp) = self.icon_cache.get(icon) {
                        draw_fast_bitmap(&d2d, bmp, icon_r, rp);
                    } else {
                        draw_fallback_app_icon(
                            gfx,
                            &d2d,
                            icon_r,
                            8.0,
                            &res.title,
                            rgba(res.accent[0], res.accent[1], res.accent[2], 0.94 * rp),
                        );
                    }
                }
                SpotlightKind::ColorSwatch(_, [r, g, b]) => {
                    if let Some(cb) = solid_brush(&d2d, rgba(*r, *g, *b, rp)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &cb); }
                    }
                    if let Some(bd) = solid_brush(&d2d, rgba(255, 255, 255, 0.65 * rp)) {
                        unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &bd, 1.2, None); }
                    }
                }
                SpotlightKind::Emoji { glyph, .. } => {
                    if let Some(ib) = solid_brush(&d2d, rgba(255, 255, 255, 0.08 * rp)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &ib); }
                    }
                    draw_text_center(gfx, &d2d, glyph, icon_r, 18.0, weight_normal(), row_fg);
                }
                _ => {
                    let [r, g, b] = res.accent;
                    if let Some(ib) = solid_brush(&d2d, rgba(r, g, b, 0.24 * rp)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &ib); }
                    }
                    if let Some(ibd) = solid_brush(&d2d, rgba(r, g, b, 0.55 * rp)) {
                        unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &ibd, 1.0, None); }
                    }
                    draw_text_center(gfx, &d2d, &res.badge, icon_r, 9.2, weight_bold(), rgba(r, g, b, rp));
                }
            }

            draw_text_left(
                gfx,
                &d2d,
                &res.title,
                D2D_RECT_F { left: icon_r.right + 12.0, top: row.top + 5.0, right: row.right - 64.0, bottom: row.top + 27.0 },
                13.6,
                weight_semibold(),
                row_fg,
            );
            draw_text_left(
                gfx,
                &d2d,
                &res.subtitle,
                D2D_RECT_F { left: icon_r.right + 12.0, top: row.top + 25.0, right: row.right - 64.0, bottom: row.bottom - 3.0 },
                10.8,
                weight_normal(),
                if sel { row_fg } else { row_fg_sub },
            );

            draw_text_right(
                gfx,
                &d2d,
                if sel { "↵" } else { &res.badge },
                D2D_RECT_F { left: row.right - 62.0, top: row.top, right: row.right - 10.0, bottom: row.bottom },
                if sel { 12.5 } else { 10.0 },
                weight_semibold(),
                if sel { rgba(142, 202, 255, 0.98 * rp) } else { row_fg_sub },
            );

            y += row_h;
        }
        self.rows_animating = any_row_anim;

        // 3b. Right-Side Live macOS 26 Quick-Look Preview Pane!
        if let Some(sel_res) = self.results.get(self.selected) {
            if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.24 } else { 0.10 })) {
                unsafe {
                    d2d.DrawLine(
                        D2D_POINT_2F { x: split_x, y: list_top + 10.0 },
                        D2D_POINT_2F { x: split_x, y: card.bottom - footer_h - 8.0 },
                        &dv,
                        0.9,
                        None,
                    );
                }
            }
            let pane = D2D_RECT_F {
                left: split_x + 12.0,
                top: list_top + 12.0,
                right: card.right - 14.0,
                bottom: card.bottom - footer_h - 10.0,
            };
            if let Some(pbg) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.42 } else { 0.045 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pane, radiusX: 16.0, radiusY: 16.0 }, &pbg); }
            }
            draw_liquid_glass_rim(&d2d, pane, 16.0, 0.22, 0.07, 0.12, 0.85);

            let pcx = (pane.left + pane.right) * 0.5;
            let [pr, pg, pb] = sel_res.accent;
            let lang = cfg.language;

            match &sel_res.kind {
                SpotlightKind::Info => {
                    draw_text_aligned(
                        gfx, &d2d, &sel_res.title,
                        D2D_RECT_F { left: pane.left + 14.0, top: pane.top + 24.0, right: pane.right - 14.0, bottom: pane.top + 88.0 },
                        14.0, weight_bold(), fg, DWRITE_TEXT_ALIGNMENT_LEADING, false, true,
                    );
                    draw_text_aligned(
                        gfx, &d2d, &sel_res.subtitle,
                        D2D_RECT_F { left: pane.left + 14.0, top: pane.top + 94.0, right: pane.right - 14.0, bottom: pane.bottom - 20.0 },
                        11.0, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_LEADING, false, true,
                    );
                }
                SpotlightKind::App { launch, icon, .. } => {
                    let ir = D2D_RECT_F { left: pcx - 36.0, top: pane.top + 22.0, right: pcx + 36.0, bottom: pane.top + 94.0 };
                    draw_soft_shadow(&d2d, ir, 16.0, 8.0, 4.0, 0.42);
                    if let Some(bmp) = self.icon_cache.get(icon) {
                        draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                    } else {
                        draw_fallback_app_icon(gfx, &d2d, ir, 16.0, &sel_res.title, rgba(pr, pg, pb, 0.94));
                    }
                    draw_text_center(gfx, &d2d, &sel_res.title, D2D_RECT_F { left: pane.left + 10.0, top: ir.bottom + 12.0, right: pane.right - 10.0, bottom: ir.bottom + 36.0 }, 14.6, weight_bold(), fg);
                    draw_text_center(gfx, &d2d, tr(lang, "Aplicación instalada", "Installed Application"), D2D_RECT_F { left: pane.left + 10.0, top: ir.bottom + 36.0, right: pane.right - 10.0, bottom: ir.bottom + 54.0 }, 10.6, weight_semibold(), rgba(pr, pg, pb, 0.96));
                    draw_text_aligned(gfx, &d2d, launch, D2D_RECT_F { left: pane.left + 12.0, top: ir.bottom + 64.0, right: pane.right - 12.0, bottom: pane.bottom - 44.0 }, 9.8, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                }
                SpotlightKind::Window { icon, .. } => {
                    let ir = D2D_RECT_F { left: pcx - 34.0, top: pane.top + 22.0, right: pcx + 34.0, bottom: pane.top + 90.0 };
                    draw_soft_shadow(&d2d, ir, 15.0, 8.0, 4.0, 0.42);
                    if let Some(bmp) = self.icon_cache.get(icon) {
                        draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                    } else {
                        draw_fallback_app_icon(gfx, &d2d, ir, 15.0, &sel_res.title, rgba(48, 209, 88, 0.94));
                    }
                    draw_text_center(gfx, &d2d, tr(lang, "Ventana abierta", "Active Open Window"), D2D_RECT_F { left: pane.left + 10.0, top: ir.bottom + 10.0, right: pane.right - 10.0, bottom: ir.bottom + 28.0 }, 10.4, weight_bold(), rgba(48, 209, 88, 0.98));
                    draw_text_aligned(gfx, &d2d, &sel_res.title, D2D_RECT_F { left: pane.left + 12.0, top: ir.bottom + 34.0, right: pane.right - 12.0, bottom: pane.bottom - 44.0 }, 12.4, weight_semibold(), fg, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                }
                SpotlightKind::File { path } => {
                    let ir = D2D_RECT_F { left: pcx - 32.0, top: pane.top + 20.0, right: pcx + 32.0, bottom: pane.top + 84.0 };
                    if let Some(bmp) = self.icon_cache.get(path) {
                        draw_fast_bitmap(&d2d, bmp, ir, 1.0);
                    } else {
                        draw_fallback_app_icon(gfx, &d2d, ir, 14.0, &sel_res.title, rgba(56, 189, 248, 0.94));
                    }
                    draw_text_center(gfx, &d2d, &sel_res.title, D2D_RECT_F { left: pane.left + 10.0, top: ir.bottom + 10.0, right: pane.right - 10.0, bottom: ir.bottom + 34.0 }, 13.6, weight_bold(), fg);
                    draw_text_aligned(gfx, &d2d, path, D2D_RECT_F { left: pane.left + 12.0, top: ir.bottom + 42.0, right: pane.right - 12.0, bottom: pane.bottom - 44.0 }, 9.8, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                }
                SpotlightKind::ColorSwatch(hex, rgb) => {
                    let sw_r = D2D_RECT_F { left: pane.left + 20.0, top: pane.top + 18.0, right: pane.right - 20.0, bottom: pane.top + 128.0 };
                    draw_soft_shadow(&d2d, sw_r, 16.0, 10.0, 4.0, 0.42);
                    if let Some(cb) = solid_brush(&d2d, rgba(rgb[0], rgb[1], rgb[2], 1.0)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sw_r, radiusX: 16.0, radiusY: 16.0 }, &cb); }
                    }
                    draw_liquid_glass_rim(&d2d, sw_r, 16.0, 0.56, 0.16, 0.22, 1.1);
                    let (h, s, l) = crate::color_picker::rgb_to_hsl(rgb[0], rgb[1], rgb[2]);
                    draw_text_center(gfx, &d2d, hex, D2D_RECT_F { left: pane.left + 10.0, top: sw_r.bottom + 14.0, right: pane.right - 10.0, bottom: sw_r.bottom + 40.0 }, 18.0, weight_bold(), fg);
                    draw_text_center(gfx, &d2d, &format!("RGB ({}, {}, {})", rgb[0], rgb[1], rgb[2]), D2D_RECT_F { left: pane.left + 10.0, top: sw_r.bottom + 42.0, right: pane.right - 10.0, bottom: sw_r.bottom + 62.0 }, 11.4, weight_medium(), fg_sub);
                    draw_text_center(gfx, &d2d, &format!("HSL ({}°, {}%, {}%)", h, s, l), D2D_RECT_F { left: pane.left + 10.0, top: sw_r.bottom + 62.0, right: pane.right - 10.0, bottom: sw_r.bottom + 82.0 }, 11.4, weight_medium(), fg_sub);
                }
                SpotlightKind::Emoji { glyph, shortcode } => {
                    draw_text_center(gfx, &d2d, glyph, D2D_RECT_F { left: pane.left + 10.0, top: pane.top + 32.0, right: pane.right - 10.0, bottom: pane.top + 132.0 }, 64.0, weight_normal(), fg);
                    draw_text_center(gfx, &d2d, &sel_res.title, D2D_RECT_F { left: pane.left + 10.0, top: pane.top + 138.0, right: pane.right - 10.0, bottom: pane.top + 164.0 }, 14.0, weight_bold(), fg);
                    draw_text_center(gfx, &d2d, shortcode, D2D_RECT_F { left: pane.left + 10.0, top: pane.top + 166.0, right: pane.right - 10.0, bottom: pane.top + 188.0 }, 12.0, weight_semibold(), rgba(255, 196, 48, 0.96));
                }
                SpotlightKind::CalcResult(val) => {
                    draw_text_center(gfx, &d2d, &sel_res.badge, D2D_RECT_F { left: pane.left + 10.0, top: pane.top + 22.0, right: pane.right - 10.0, bottom: pane.top + 42.0 }, 10.8, weight_bold(), rgba(pr, pg, pb, 0.98));
                    if val.len() > 24 {
                        draw_text_aligned(gfx, &d2d, val, D2D_RECT_F { left: pane.left + 14.0, top: pane.top + 52.0, right: pane.right - 14.0, bottom: pane.top + 148.0 }, 13.0, weight_semibold(), fg, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                        draw_text_aligned(gfx, &d2d, &sel_res.subtitle, D2D_RECT_F { left: pane.left + 14.0, top: pane.top + 156.0, right: pane.right - 14.0, bottom: pane.bottom - 44.0 }, 10.8, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                    } else {
                        let fsz = if val.len() > 14 { 20.0 } else if val.len() > 9 { 26.0 } else { 34.0 };
                        draw_text_center(gfx, &d2d, val, D2D_RECT_F { left: pane.left + 10.0, top: pane.top + 62.0, right: pane.right - 10.0, bottom: pane.top + 136.0 }, fsz, weight_bold(), fg);
                        draw_text_aligned(gfx, &d2d, &sel_res.subtitle, D2D_RECT_F { left: pane.left + 14.0, top: pane.top + 146.0, right: pane.right - 14.0, bottom: pane.bottom - 44.0 }, 11.0, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                    }
                }
                SpotlightKind::ClipboardItem(txt) => {
                    if txt.is_empty() {
                        let badge_r = D2D_RECT_F { left: pcx - 32.0, top: pane.top + 38.0, right: pcx + 32.0, bottom: pane.top + 102.0 };
                        if let Some(bg) = solid_brush(&d2d, rgba(191, 90, 242, 0.22)) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 16.0, radiusY: 16.0 }, &bg); }
                        }
                        draw_liquid_glass_rim(&d2d, badge_r, 16.0, 0.40, 0.14, 0.20, 1.0);
                        draw_text_center(gfx, &d2d, "CLIP", badge_r, 14.5, weight_bold(), rgba(214, 142, 255, 0.98));
                        draw_text_center(
                            gfx, &d2d,
                            tr(lang, "Portapapeles listo", "Clipboard Ready"),
                            D2D_RECT_F { left: pane.left + 12.0, top: badge_r.bottom + 14.0, right: pane.right - 12.0, bottom: badge_r.bottom + 36.0 },
                            13.8, weight_bold(), fg,
                        );
                        draw_text_aligned(
                            gfx, &d2d,
                            tr(
                                lang,
                                "Copia texto o enlaces con Ctrl+C para guardarlos aquí automáticamente.\n\nUsa Ctrl+P para fijar tus fragmentos favoritos ★",
                                "Copy any text or URL with Ctrl+C to save it automatically here.\n\nPress Ctrl+P to pin favorite snippets ★",
                            ),
                            D2D_RECT_F { left: pane.left + 16.0, top: badge_r.bottom + 42.0, right: pane.right - 16.0, bottom: pane.bottom - 18.0 },
                            11.0, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_CENTER, false, true,
                        );
                    } else {
                        let is_pinned = cfg.pinned_clips.iter().any(|p| p == txt);
                        let hdr = format!(
                            "{} · {} car.",
                            if is_pinned {
                                tr(lang, "★ Fijado", "★ Pinned")
                            } else {
                                tr(lang, "Portapapeles", "Clipboard")
                            },
                            txt.chars().count()
                        );
                        draw_text_left(
                            gfx, &d2d, &hdr,
                            D2D_RECT_F { left: pane.left + 12.0, top: pane.top + 12.0, right: pane.right - 84.0, bottom: pane.top + 30.0 },
                            10.4, weight_bold(),
                            if is_pinned { rgba(255, 196, 48, 0.98) } else { rgba(191, 90, 242, 0.98) },
                        );
                        let pin_r = D2D_RECT_F { left: pane.right - 80.0, top: pane.top + 10.0, right: pane.right - 10.0, bottom: pane.top + 32.0 };
                        let pbg = if is_pinned { rgba(255, 196, 48, 0.28) } else { rgba(255, 255, 255, 0.10) };
                        if let Some(pb) = solid_brush(&d2d, pbg) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: pin_r, radiusX: 8.0, radiusY: 8.0 }, &pb); }
                        }
                        draw_text_center(
                            gfx, &d2d,
                            if is_pinned { tr(lang, "★ Quitar", "★ Unpin") } else { tr(lang, "☆ Fijar", "☆ Pin") },
                            pin_r, 9.6, weight_bold(),
                            if is_pinned { rgba(255, 224, 128, 0.98) } else { fg },
                        );
                        self.pin_btn_rect = Some(pin_r);
                        draw_text_aligned(gfx, &d2d, txt, D2D_RECT_F { left: pane.left + 12.0, top: pane.top + 38.0, right: pane.right - 12.0, bottom: pane.bottom - 44.0 }, 11.4, weight_normal(), fg, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                    }
                }
                SpotlightKind::ClearClipboardHistory => {
                    let badge_r = D2D_RECT_F { left: pcx - 32.0, top: pane.top + 34.0, right: pcx + 32.0, bottom: pane.top + 98.0 };
                    if let Some(bg) = solid_brush(&d2d, rgba(255, 69, 58, 0.24)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 16.0, radiusY: 16.0 }, &bg); }
                    }
                    draw_liquid_glass_rim(&d2d, badge_r, 16.0, 0.42, 0.14, 0.20, 1.0);
                    draw_text_center(gfx, &d2d, "CLR", badge_r, 14.5, weight_bold(), rgba(255, 138, 128, 0.98));
                    draw_text_aligned(gfx, &d2d, &sel_res.title, D2D_RECT_F { left: pane.left + 14.0, top: badge_r.bottom + 14.0, right: pane.right - 14.0, bottom: badge_r.bottom + 54.0 }, 13.4, weight_bold(), fg, DWRITE_TEXT_ALIGNMENT_CENTER, false, true);
                    draw_text_aligned(gfx, &d2d, &sel_res.subtitle, D2D_RECT_F { left: pane.left + 14.0, top: badge_r.bottom + 58.0, right: pane.right - 14.0, bottom: pane.bottom - 44.0 }, 11.0, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_CENTER, false, true);
                }
                SpotlightKind::Command(act) => {
                    let badge_r = D2D_RECT_F { left: pcx - 36.0, top: pane.top + 28.0, right: pcx + 36.0, bottom: pane.top + 100.0 };
                    if let Some(bg) = solid_brush(&d2d, rgba(pr, pg, pb, 0.24)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 18.0, radiusY: 18.0 }, &bg); }
                    }
                    draw_liquid_glass_rim(&d2d, badge_r, 18.0, 0.42, 0.14, 0.20, 1.0);
                    let ic = rgba(pr.saturating_add(36), pg.saturating_add(36), pb.saturating_add(36), 1.0);
                    let icy = (badge_r.top + badge_r.bottom) * 0.5;
                    match act {
                        AppAction::ToggleSystemDarkMode => draw_sf_dark_mode_half(gfx, &d2d, pcx, icy, 30.0, ic),
                        AppAction::ToggleMissionControl => draw_sf_windows_grid(&d2d, pcx, icy, 30.0, ic),
                        AppAction::ToggleControlCenter => draw_sf_control_center(&d2d, pcx, icy, 30.0, ic),
                        AppAction::OpenPowerDialog => draw_sf_power(gfx, &d2d, pcx, icy, 30.0, ic),
                        AppAction::ToggleDoNotDisturb | AppAction::ToggleNightShift => draw_sf_moon(gfx, &d2d, pcx, icy, 28.0, ic),
                        AppAction::ToggleGameModeWinLock => draw_sf_gamepad(gfx, &d2d, pcx, icy, 30.0, ic),
                        AppAction::OpenSettings | AppAction::OpenSettingsTab(_) => draw_sf_gear(gfx, &d2d, pcx, icy, 30.0, ic),
                        AppAction::LockPc => draw_sf_lock(gfx, &d2d, pcx, icy, 28.0, ic),
                        AppAction::Screenshot | AppAction::CaptureStudioScreenshot => {
                            draw_sf_capture(gfx, &d2d, pcx, icy, 30.0, ic)
                        }
                        AppAction::ToggleKeepAwake => draw_sf_caffeine(gfx, &d2d, pcx, icy, 28.0, ic),
                        AppAction::ExecuteSiriText(_) => draw_sf_sparkle(gfx, &d2d, pcx, icy, 30.0, ic),
                        _ => draw_text_center(gfx, &d2d, &sel_res.badge, badge_r, 15.0, weight_bold(), ic),
                    }
                    draw_text_aligned(gfx, &d2d, &sel_res.title, D2D_RECT_F { left: pane.left + 14.0, top: badge_r.bottom + 14.0, right: pane.right - 14.0, bottom: badge_r.bottom + 58.0 }, 13.4, weight_bold(), fg, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                    draw_text_aligned(gfx, &d2d, &sel_res.subtitle, D2D_RECT_F { left: pane.left + 14.0, top: badge_r.bottom + 62.0, right: pane.right - 14.0, bottom: pane.bottom - 44.0 }, 11.0, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                }
                SpotlightKind::OpenUrl(_) | SpotlightKind::WebSearch(_) => {
                    let badge_r = D2D_RECT_F { left: pcx - 36.0, top: pane.top + 28.0, right: pcx + 36.0, bottom: pane.top + 100.0 };
                    if let Some(bg) = solid_brush(&d2d, rgba(pr, pg, pb, 0.24)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 18.0, radiusY: 18.0 }, &bg); }
                    }
                    draw_liquid_glass_rim(&d2d, badge_r, 18.0, 0.42, 0.14, 0.20, 1.0);
                    draw_sf_search(gfx, &d2d, pcx, (badge_r.top + badge_r.bottom) * 0.5, 28.0, rgba(pr, pg, pb, 1.0));
                    draw_text_aligned(gfx, &d2d, &sel_res.title, D2D_RECT_F { left: pane.left + 14.0, top: badge_r.bottom + 14.0, right: pane.right - 14.0, bottom: badge_r.bottom + 58.0 }, 13.4, weight_bold(), fg, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                    draw_text_aligned(gfx, &d2d, &sel_res.subtitle, D2D_RECT_F { left: pane.left + 14.0, top: badge_r.bottom + 62.0, right: pane.right - 14.0, bottom: pane.bottom - 44.0 }, 11.0, weight_normal(), fg_sub, DWRITE_TEXT_ALIGNMENT_LEADING, false, true);
                }
            }

            // Bottom Quick-Look action pill (skip for empty clipboard placeholder)
            let hide_bottom_pill = matches!(&sel_res.kind, SpotlightKind::Info)
                || matches!(&sel_res.kind, SpotlightKind::ClipboardItem(t) if t.is_empty());
            if !hide_bottom_pill {
                let act_r = D2D_RECT_F { left: pane.left + 14.0, top: pane.bottom - 34.0, right: pane.right - 14.0, bottom: pane.bottom - 10.0 };
                if let Some(ab) = solid_brush(&d2d, rgba(ar, ag, ab, 0.24)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: act_r, radiusX: 10.0, radiusY: 10.0 }, &ab); }
                }
                let act_lbl = match &sel_res.kind {
                    SpotlightKind::ClipboardItem(_) => {
                        tr(lang, "↵ Enter copiar  ·  Ctrl+P fijar ★", "↵ Enter copy  ·  Ctrl+P pin ★")
                    }
                    SpotlightKind::CalcResult(_) | SpotlightKind::ColorSwatch(_, _) | SpotlightKind::Emoji { .. } => {
                        tr(lang, "↵ Enter para copiar", "↵ Enter to copy")
                    }
                    SpotlightKind::Window { .. } => tr(lang, "↵ Enter para enfocar ventana", "↵ Enter to focus window"),
                    SpotlightKind::File { .. } => tr(lang, "↵ Abrir · Ctrl+↵ Carpeta · Mayús+↵ Vista previa", "↵ Open · Ctrl+↵ Folder · Shift+↵ Preview"),
                    _ => tr(lang, "↵ Enter abrir  ·  Ctrl+↵ carpeta", "↵ Enter open  ·  Ctrl+↵ reveal"),
                };
                draw_text_center(gfx, &d2d, act_lbl, act_r, 10.2, weight_semibold(), rgba(220, 240, 255, 0.96));
            }
        }

        // 4. Footer Hint Strip with crisp divider and generous horizontal breathing room
        if let Some(fdiv) = solid_brush(&d2d, crate::design::SurfaceTokens::for_theme(light).divider) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 20.0, y: card.bottom - footer_h },
                    D2D_POINT_2F { x: card.right - 20.0, y: card.bottom - footer_h },
                    &fdiv,
                    0.8,
                    None,
                );
            }
        }
        draw_text_left(
            gfx,
            &d2d,
            tr(
                cfg.language,
                "archivos <nombre>  ·  recientes  ·  Mayús+↵ vista previa  ·  Ctrl+V pegar",
                "files <name>  ·  recent  ·  Shift+↵ preview  ·  Ctrl+V paste",
            ),
            D2D_RECT_F {
                left: card.left + 20.0,
                top: card.bottom - footer_h + 1.0,
                right: card.right - 108.0,
                bottom: card.bottom - 3.0,
            },
            10.2,
            weight_medium(),
            fg_sub,
        );
        draw_text_right(
            gfx,
            &d2d,
            tr(cfg.language, "Esc cerrar", "Esc close"),
            D2D_RECT_F {
                left: card.right - 104.0,
                top: card.bottom - footer_h + 1.0,
                right: card.right - 20.0,
                bottom: card.bottom - 3.0,
            },
            10.0,
            weight_semibold(),
            fg_sub,
        );

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present_pos_alpha(self.anchor_x, cur_y, alpha_u8);
        }
    }

    pub fn handle_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        match msg {
            files::READY => self.refresh_file_results(cfg),
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE && self.visible {
                    self.close();
                }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    self.close();
                } else if vk == VK_DOWN.0 || vk == VK_TAB.0 {
                    if !self.results.is_empty() {
                        self.selected = (self.selected + 1) % self.results.len();
                        self.dirty = true;
                    }
                } else if vk == VK_UP.0 {
                    if !self.results.is_empty() {
                        self.selected = (self.selected + self.results.len() - 1) % self.results.len();
                        self.dirty = true;
                    }
                } else if vk == VK_RETURN.0 {
                    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
                    if shift {
                        if let Some(SpotlightKind::File { path }) = self.results.get(self.selected).map(|r| &r.kind) {
                            let path = path.clone();
                            self.close();
                            if ctrl {
                                copy_text_to_clipboard(&path);
                                actions.push(AppAction::ShowIslandToast(
                                    tr(cfg.language, "Ruta copiada", "Path copied").into(), [56, 189, 248],
                                ));
                            } else {
                                actions.push(AppAction::OpenQuickLook(path));
                            }
                        }
                    } else {
                        self.execute_selected(actions, ctrl);
                    }
                } else if vk == b'P' as u16 && unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 } {
                    self.toggle_selected_clip_pin(cfg, actions);
                } else if vk == VK_BACK.0 {
                    if unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 } {
                        self.query = self.query.trim_end().rsplit_once(char::is_whitespace)
                            .map_or_else(String::new, |(prefix, _)| prefix.trim_end().to_owned());
                    } else {
                        self.query.pop();
                    }
                    self.pending_high_surrogate = None;
                    self.rebuild_results(cfg);
                    self.dirty = true;
                }
            }
            WM_CHAR => {
                let ch = wparam.0 as u32;
                if ch == 22 {
                    if let Some(text) = crate::shell::read_clipboard_text() {
                        let remaining = 1024usize.saturating_sub(self.query.chars().count());
                        self.query.extend(text.chars().take_while(|c| *c != '\n' && *c != '\r')
                            .filter(|c| !c.is_control()).take(remaining));
                        self.rebuild_results(cfg);
                        self.dirty = true;
                    }
                } else if (0xD800..=0xDBFF).contains(&ch) {
                    self.pending_high_surrogate = Some(ch as u16);
                } else if ch >= 32 && ch != 127 {
                    let value = if (0xDC00..=0xDFFF).contains(&ch) {
                        self.pending_high_surrogate.take().and_then(|high| {
                            char::decode_utf16([high, ch as u16]).next()?.ok()
                        })
                    } else {
                        self.pending_high_surrogate = None;
                        char::from_u32(ch)
                    };
                    if let Some(c) = value.filter(|c| !c.is_control()) {
                        if self.query.chars().count() < 1024 {
                            self.query.push(c);
                            self.rebuild_results(cfg);
                            self.dirty = true;
                        }
                    }
                }
            }
            WM_MOUSEMOVE => {
                if !self.mouse_hover_unlocked {
                    let mut cur = POINT::default();
                    unsafe { let _ = GetCursorPos(&mut cur); }
                    if (cur.x - self.open_cursor_pt.x).abs() < 4 && (cur.y - self.open_cursor_pt.y).abs() < 4 {
                        return;
                    }
                    self.mouse_hover_unlocked = true;
                }
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                for (i, r) in self.row_rects.iter().enumerate() {
                    if lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom {
                        if self.selected != i {
                            self.selected = i;
                            self.dirty = true;
                        }
                        break;
                    }
                }
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                if let Some(pr) = self.pin_btn_rect {
                    if lx >= pr.left && lx <= pr.right && ly >= pr.top && ly <= pr.bottom {
                        self.toggle_selected_clip_pin(cfg, actions);
                        return;
                    }
                }
                for &(cr, flt) in &self.chip_rects {
                    if lx >= cr.left && lx <= cr.right && ly >= cr.top && ly <= cr.bottom {
                        if self.filter != flt {
                            self.filter = flt;
                            self.selected = 0;
                            self.rebuild_results(cfg);
                            self.dirty = true;
                        }
                        return;
                    }
                }
                for (i, r) in self.row_rects.iter().enumerate() {
                    if lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom {
                        self.selected = i;
                        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
                        self.execute_selected(actions, ctrl);
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    fn toggle_selected_clip_pin(&mut self, cfg: &mut AppConfig, actions: &mut Vec<AppAction>) {
        let Some(res) = self.results.get(self.selected) else {
            return;
        };
        if let SpotlightKind::ClipboardItem(txt) = &res.kind {
            if !txt.is_empty() {
                let pinned = toggle_pinned_clip(&mut cfg.pinned_clips, txt);
                cfg.save();
                self.rebuild_results(cfg);
                self.dirty = true;
                actions.push(AppAction::ShowIslandToast(
                    if pinned {
                        tr(cfg.language, "★ Fijado en Portapapeles", "★ Pinned to Clipboard").into()
                    } else {
                        tr(cfg.language, "Desfijado del Portapapeles", "Unpinned from Clipboard").into()
                    },
                    [255, 196, 48],
                ));
            }
        }
    }

    fn execute_selected(&mut self, actions: &mut Vec<AppAction>, reveal_folder: bool) {
        let Some(res) = self.results.get(self.selected).cloned() else {
            self.close();
            return;
        };
        if matches!(res.kind, SpotlightKind::Info) { return; }
        self.close();
        if reveal_folder {
            match &res.kind {
                SpotlightKind::File { path } => {
                    open_file_location(path);
                    actions.push(AppAction::ShowIslandToast("Carpeta abierta".into(), [56, 189, 248]));
                    return;
                }
                SpotlightKind::App { launch, icon, .. } => {
                    let target = if !icon.is_empty() && std::path::Path::new(icon).exists() {
                        icon
                    } else {
                        launch
                    };
                    if std::path::Path::new(target).exists() {
                        open_file_location(target);
                        actions.push(AppAction::ShowIslandToast("Ubicación abierta".into(), [56, 189, 248]));
                        return;
                    }
                }
                SpotlightKind::Window { icon, .. } if !icon.is_empty() => {
                    open_file_location(icon);
                    actions.push(AppAction::ShowIslandToast("Ubicación abierta".into(), [56, 189, 248]));
                    return;
                }
                _ => {}
            }
        }
        match res.kind {
            SpotlightKind::Info => {}
            SpotlightKind::CalcResult(val) => {
                let expr = self.query.trim().to_string();
                if !expr.is_empty() && expr != "=" && expr != "hist" && expr != "calc" {
                    self.calc_tape.retain(|(_, v)| v != &val);
                    self.calc_tape.insert(0, (expr, val.clone()));
                    self.calc_tape.truncate(6);
                }
                copy_text_to_clipboard(&val);
                actions.push(AppAction::ShowIslandToast(format!("Copiado: {}", val), [255, 159, 10]));
            }
            SpotlightKind::ColorSwatch(hex, rgb) => {
                copy_text_to_clipboard(&hex);
                actions.push(AppAction::ShowIslandToast(format!("Color {}", hex), rgb));
            }
            SpotlightKind::Emoji { glyph, .. } => {
                copy_text_to_clipboard(&glyph);
                actions.push(AppAction::ShowIslandToast(format!("Emoji {} copiado", glyph), [255, 196, 48]));
            }
            SpotlightKind::ClipboardItem(txt) => {
                if !txt.is_empty() {
                    copy_text_to_clipboard(&txt);
                    actions.push(AppAction::ShowIslandToast("Texto copiado".into(), [191, 90, 242]));
                }
            }
            SpotlightKind::ClearClipboardHistory => {
                self.clipboard_history.clear();
                actions.push(AppAction::ShowIslandToast("Historial de portapapeles limpio".into(), [48, 209, 88]));
            }
            SpotlightKind::Window { hwnd, .. } => focus_window_hwnd(hwnd),
            SpotlightKind::App { launch, args, .. } => {
                self.recent_apps.retain(|x| !x.eq_ignore_ascii_case(&launch));
                self.recent_apps.insert(0, launch.clone());
                self.recent_apps.truncate(4);
                launch_path(&launch, &args);
            }
            SpotlightKind::File { path } => launch_path(&path, ""),
            SpotlightKind::Command(act) => actions.push(act),
            SpotlightKind::OpenUrl(url) => launch_path(&url, ""),
            SpotlightKind::WebSearch(q) => {
                let enc = url_enc(&q);
                launch_path(&format!("https://www.google.com/search?q={}", enc), "");
            }
        }
    }
}

fn parse_spotlight_power_plan(q_low: &str) -> Option<PowerPlan> {
    let q = q_low.trim();
    match q {
        "power high" | "power perf" | "power max" | "energia alto" | "plan alto" | "alto rendimiento" => {
            Some(PowerPlan::HighPerformance)
        }
        "power balanced" | "power bal" | "energia equilibrado" | "plan equilibrado" | "equilibrado" => {
            Some(PowerPlan::Balanced)
        }
        "power saver" | "power save" | "power eco" | "energia ahorro" | "plan ahorro" | "modo ahorro" => {
            Some(PowerPlan::PowerSaver)
        }
        _ => None,
    }
}

fn parse_spotlight_timer_mins(q_low: &str) -> Option<u64> {
    if q_low == "pomodoro" {
        return Some(25);
    }
    let rest = q_low
        .strip_prefix("timer ")
        .or_else(|| q_low.strip_prefix("temporizador "))
        .or_else(|| q_low.strip_prefix("t "))?;
    let tok = rest.split_whitespace().next()?;
    let n: u64 = tok.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()?;
    if (1..=180).contains(&n) { Some(n) } else { None }
}

fn format_uptime_compact(secs: u64) -> String {
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    if d > 0 {
        format!("{}d {}h {}m", d, h, m)
    } else if h > 0 {
        format!("{}h {}m", h, m)
    } else {
        format!("{}m", m.max(1))
    }
}

pub fn search_emojis(needle: &str) -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    const EMOJIS: &[(&str, &str, &str, &str)] = &[
        ("🔥", "fire", "Fuego / Top", "Fire"),
        ("🚀", "rocket", "Cohete / Lanzar", "Rocket"),
        ("✨", "sparkles", "Destellos / Magia", "Sparkles"),
        ("❤️", "heart", "Corazón rojo", "Red Heart"),
        ("😂", "joy", "Risa lágrimas", "Face with Tears of Joy"),
        ("😎", "cool", "Gafas de sol / Genial", "Cool Sunglasses"),
        ("👍", "thumbsup", "Pulgar arriba / OK", "Thumbs Up"),
        ("👏", "clap", "Aplausos", "Clapping Hands"),
        ("🙏", "pray", "Gracias / Por favor", "Folded Hands"),
        ("🎉", "party", "Fiesta / Celebrar", "Party Popper"),
        ("⚡", "zap", "Rayo / Rápido", "Lightning Bolt"),
        ("⭐", "star", "Estrella", "Star"),
        ("💯", "100", "Cien por cien", "Hundred Points"),
        ("✅", "check", "Correcto / Verificado", "Check Mark"),
        ("❌", "x", "Error / Cancelar", "Cross Mark"),
        ("⚠️", "warn", "Advertencia", "Warning"),
        ("💡", "idea", "Bombilla / Idea", "Light Bulb"),
        ("🎯", "target", "Diana / Objetivo", "Direct Hit"),
        ("🎮", "game", "Mando / Gaming", "Video Game"),
        ("🎵", "music", "Música / Nota", "Musical Note"),
        ("🎧", "headphones", "Auriculares", "Headphones"),
        ("💻", "laptop", "Portátil / Código", "Laptop"),
        ("📱", "phone", "iPhone / Móvil", "Mobile Phone"),
        ("🔒", "lock", "Candado / Bloquear", "Locked"),
        ("🔔", "bell", "Notificación / Campana", "Bell"),
        ("📅", "calendar", "Calendario / Fecha", "Calendar"),
        ("⏰", "clock", "Reloj / Alarma", "Alarm Clock"),
        ("☀️", "sun", "Sol / Brillo", "Sun"),
        ("🌙", "moon", "Luna / Noche", "Crescent Moon"),
        ("🌈", "rainbow", "Arcoíris", "Rainbow"),
        ("☕", "coffee", "Café / Despierto", "Hot Beverage"),
        ("🍕", "pizza", "Pizza", "Pizza"),
        ("🏆", "trophy", "Trofeo / Victoria", "Trophy"),
        ("💎", "gem", "Diamante / Premium", "Gem Stone"),
        ("🧠", "brain", "Cerebro / IA", "Brain"),
        ("👀", "eyes", "Ojos / Mirar", "Eyes"),
        ("🤔", "think", "Pensando", "Thinking Face"),
        ("😭", "cry", "Llorando", "Loudly Crying Face"),
        ("😍", "love", "Enamorado", "Heart Eyes"),
        ("🥳", "celebrate", "Cumpleaños / Éxito", "Partying Face"),
        ("🙌", "hands", "Manos arriba", "Raising Hands"),
        ("🤝", "handshake", "Acuerdo / Trato", "Handshake"),
        ("💪", "muscle", "Fuerza / Vamos", "Flexed Biceps"),
        ("🫶", "heart_hands", "Manos corazón", "Heart Hands"),
    ];
    let q = needle.trim().to_lowercase();
    EMOJIS
        .iter()
        .copied()
        .filter(|(_, code, es, en)| {
            q.is_empty()
                || code.contains(&q)
                || es.to_lowercase().contains(&q)
                || en.to_lowercase().contains(&q)
        })
        .collect()
}

fn absolute_file_path(input: &str) -> Option<String> {
    let path = input.trim();
    let path = path.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(path);
    if path.chars().any(char::is_control) || path.starts_with(r"\\?\") || path.starts_with(r"\\.\") {
        return None;
    }
    std::path::Path::new(path).is_absolute().then(|| path.to_owned())
}

fn fuzzy_score(haystack: &str, needle: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(10);
    }
    if haystack == needle {
        return Some(150);
    }
    if haystack.starts_with(needle) {
        return Some(120 - (haystack.len() as i32).min(30));
    }
    if let Some(pos) = haystack.find(needle) {
        return Some(90 - (pos as i32).min(40));
    }
    // Subsequence match
    let mut hi = haystack.chars();
    let mut score = 50;
    for nc in needle.chars() {
        let mut found = false;
        for hc in hi.by_ref() {
            if hc == nc {
                found = true;
                break;
            }
            score -= 1;
        }
        if !found {
            return None;
        }
    }
    Some(score.max(5))
}

fn url_enc(s: &str) -> String {
    let mut enc = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            enc.push(b as char);
        } else if b == b' ' {
            enc.push('+');
        } else {
            enc.push_str(&format!("%{:02X}", b));
        }
    }
    enc
}

fn looks_like_url(s: &str) -> bool {
    let low = s.to_lowercase();
    if low.contains(' ') {
        return false;
    }
    low.starts_with("http://")
        || low.starts_with("https://")
        || low.ends_with(".com")
        || low.ends_with(".io")
        || low.ends_with(".org")
        || low.ends_with(".net")
        || low.ends_with(".es")
        || low.ends_with(".dev")
        || low.ends_with(".ai")
}

fn parse_hex_color(s: &str) -> Option<(String, [u8; 3])> {
    let hex = s.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let full = if hex.len() == 3 {
        let mut expanded = String::with_capacity(6);
        for c in hex.chars() {
            expanded.push(c);
            expanded.push(c);
        }
        expanded
    } else if hex.len() == 6 {
        hex.to_string()
    } else {
        return None;
    };
    let r = u8::from_str_radix(&full[0..2], 16).ok()?;
    let g = u8::from_str_radix(&full[2..4], 16).ok()?;
    let b = u8::from_str_radix(&full[4..6], 16).ok()?;
    Some((format!("#{}", full.to_uppercase()), [r, g, b]))
}

fn eval_unit_conversion(q: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = q.split_whitespace().collect();
    // Accept "<num> <from> to|a|en <to>" or "<num> <from> <to>"
    let (val_s, from, to) = if parts.len() == 4 && matches!(parts[2], "to" | "a" | "en" | "in" | "->") {
        (parts[0], parts[1], parts[3])
    } else if parts.len() == 3 {
        (parts[0], parts[1], parts[2])
    } else {
        return None;
    };
    let v: f64 = val_s.replace(',', ".").parse().ok()?;
    let (res, unit_lbl, desc) = match (from, to) {
        ("km", "mi") | ("km", "miles") => (v * 0.621371, "mi", "Kilómetros → Millas"),
        ("mi", "km") | ("miles", "km") => (v * 1.60934, "km", "Millas → Kilómetros"),
        ("m", "ft") | ("metros", "ft") => (v * 3.28084, "ft", "Metros → Pies"),
        ("ft", "m") => (v * 0.3048, "m", "Pies → Metros"),
        ("cm", "in") | ("cm", "pulgadas") => (v / 2.54, "in", "Centímetros → Pulgadas"),
        ("in", "cm") => (v * 2.54, "cm", "Pulgadas → Centímetros"),
        ("kg", "lb") | ("kg", "lbs") => (v * 2.20462, "lb", "Kilogramos → Libras"),
        ("lb", "kg") | ("lbs", "kg") => (v * 0.453592, "kg", "Libras → Kilogramos"),
        ("c", "f") | ("°c", "°f") => (v * 9.0 / 5.0 + 32.0, "°F", "Celsius → Fahrenheit"),
        ("f", "c") | ("°f", "°c") => ((v - 32.0) * 5.0 / 9.0, "°C", "Fahrenheit → Celsius"),
        ("gb", "mb") => (v * 1024.0, "MB", "Gigabytes → Megabytes"),
        ("mb", "gb") => (v / 1024.0, "GB", "Megabytes → Gigabytes"),
        ("tb", "gb") => (v * 1024.0, "GB", "Terabytes → Gigabytes"),
        ("gb", "tb") => (v / 1024.0, "TB", "Gigabytes → Terabytes"),
        ("mb", "kb") => (v * 1024.0, "KB", "Megabytes → Kilobytes"),
        ("kmh", "mph") => (v * 0.621371, "mph", "km/h → mph"),
        ("mph", "kmh") => (v * 1.60934, "km/h", "mph → km/h"),
        _ => return None,
    };
    Some((format!("{} {}", format_number((res * 1000.0).round() / 1000.0), unit_lbl), desc.to_string()))
}

fn looks_like_math(s: &str) -> bool {
    let has_digit = s.chars().any(|c| c.is_ascii_digit());
    let has_op = s.contains('+')
        || s.contains('-')
        || s.contains('*')
        || s.contains('/')
        || s.contains('^')
        || s.contains('%')
        || s.contains('(')
        || s.to_lowercase().contains("sqrt");
    has_digit && has_op
}

fn format_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e14 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{:.6}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Safe recursive-descent math evaluator for Spotlight (`+ - * / % ^ () sqrt() pi tau e`).
fn eval_math_expr(input: &str) -> Option<f64> {
    let clean: String = input
        .to_lowercase()
        .replace("sqrt", "s")
        .replace("tau", "t")
        .replace("pi", "p")
        .replace('x', "*")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let bytes = clean.as_bytes();
    let mut pos = 0;
    let val = parse_add_sub(bytes, &mut pos)?;
    if pos == bytes.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

fn parse_add_sub(b: &[u8], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_mul_div(b, pos)?;
    while *pos < b.len() {
        match b[*pos] {
            b'+' => {
                *pos += 1;
                lhs += parse_mul_div(b, pos)?;
            }
            b'-' => {
                *pos += 1;
                lhs -= parse_mul_div(b, pos)?;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_mul_div(b: &[u8], pos: &mut usize) -> Option<f64> {
    let mut lhs = parse_pow(b, pos)?;
    while *pos < b.len() {
        match b[*pos] {
            b'*' => {
                *pos += 1;
                lhs *= parse_pow(b, pos)?;
            }
            b'/' => {
                *pos += 1;
                let rhs = parse_pow(b, pos)?;
                if rhs.abs() < 1e-12 {
                    return None;
                }
                lhs /= rhs;
            }
            b'%' => {
                *pos += 1;
                let rhs = parse_pow(b, pos)?;
                if rhs.abs() < 1e-12 {
                    return None;
                }
                lhs %= rhs;
            }
            _ => break,
        }
    }
    Some(lhs)
}

fn parse_pow(b: &[u8], pos: &mut usize) -> Option<f64> {
    let base = parse_unary(b, pos)?;
    if *pos < b.len() && b[*pos] == b'^' {
        *pos += 1;
        let exp = parse_pow(b, pos)?;
        Some(base.powf(exp))
    } else {
        Some(base)
    }
}

fn parse_unary(b: &[u8], pos: &mut usize) -> Option<f64> {
    if *pos >= b.len() {
        return None;
    }
    match b[*pos] {
        b'-' => {
            *pos += 1;
            Some(-parse_unary(b, pos)?)
        }
        b'+' => {
            *pos += 1;
            parse_unary(b, pos)
        }
        b's' => {
            *pos += 1;
            let v = parse_unary(b, pos)?;
            if v < 0.0 { None } else { Some(v.sqrt()) }
        }
        _ => parse_primary(b, pos),
    }
}

fn parse_primary(b: &[u8], pos: &mut usize) -> Option<f64> {
    if *pos >= b.len() {
        return None;
    }
    if b[*pos] == b'(' {
        *pos += 1;
        let v = parse_add_sub(b, pos)?;
        if *pos < b.len() && b[*pos] == b')' {
            *pos += 1;
            return Some(v);
        }
        return None;
    }
    if b[*pos] == b'p' {
        *pos += 1;
        return Some(std::f64::consts::PI);
    }
    if b[*pos] == b't' {
        *pos += 1;
        return Some(std::f64::consts::TAU);
    }
    if b[*pos] == b'e' {
        *pos += 1;
        return Some(std::f64::consts::E);
    }
    let start = *pos;
    let mut dot = false;
    while *pos < b.len() && (b[*pos].is_ascii_digit() || (b[*pos] == b'.' && !dot)) {
        if b[*pos] == b'.' {
            dot = true;
        }
        *pos += 1;
    }
    if *pos == start {
        return None;
    }
    std::str::from_utf8(&b[start..*pos]).ok()?.parse::<f64>().ok()
}

/// Instant developer base converter ("0xff", "0b101010", "255 hex", "42 bin")
fn eval_base_conversion(q: &str) -> Option<(String, String, String)> {
    let s = q.trim();
    if let Some(hex) = s.strip_prefix("0x") {
        if !hex.is_empty() && hex.len() <= 16 {
            let v = u64::from_str_radix(hex, 16).ok()?;
            let dec = format!("{}", v);
            let disp = if v <= 0xFFFF {
                format!("= {}  ·  0b{:b}", v, v)
            } else {
                format!("= {}", v)
            };
            return Some((dec, disp, format!("HEX 0x{} → DEC / BIN", hex.to_uppercase())));
        }
    } else if let Some(bin) = s.strip_prefix("0b") {
        if !bin.is_empty() && bin.len() <= 64 {
            let v = u64::from_str_radix(bin, 2).ok()?;
            let dec = format!("{}", v);
            let disp = format!("= {}  ·  0x{:X}", v, v);
            return Some((dec, disp, format!("BIN 0b{} → DEC / HEX", bin)));
        }
    } else {
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.len() == 2 || (parts.len() == 3 && (parts[1] == "to" || parts[1] == "a")) {
            let num = parts[0].parse::<u64>().ok()?;
            let dst = *parts.last()?;
            if dst == "hex" {
                let res = format!("0x{:X}", num);
                return Some((res.clone(), format!("= {}", res), format!("{} → Hexadecimal", num)));
            } else if dst == "bin" {
                let res = format!("0b{:b}", num);
                return Some((res.clone(), format!("= {}", res), format!("{} → Binario", num)));
            }
        }
    }
    None
}

/// Evaluates natural percentage expressions: "15% of 240", "20% de 85", "240 + 21%", "100 - 15%".
fn eval_percent_math(q: &str) -> Option<(String, String)> {
    let s = q.trim();
    if !s.contains('%') {
        return None;
    }
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() == 3 {
        if let Some(pct_s) = parts[0].strip_suffix('%') {
            if matches!(parts[1], "of" | "de") {
                let pct: f64 = pct_s.replace(',', ".").parse().ok()?;
                let base: f64 = parts[2].replace(',', ".").parse().ok()?;
                let val = base * pct / 100.0;
                return Some((format_number(val), format!("{}% de {}", pct_s, parts[2])));
            }
        }
        if let Some(pct_s) = parts[2].strip_suffix('%') {
            if matches!(parts[1], "+" | "-") {
                let base: f64 = parts[0].replace(',', ".").parse().ok()?;
                let pct: f64 = pct_s.replace(',', ".").parse().ok()?;
                let val = if parts[1] == "+" {
                    base * (1.0 + pct / 100.0)
                } else {
                    base * (1.0 - pct / 100.0)
                };
                return Some((format_number(val), format!("{} {} {}%", parts[0], parts[1], pct_s)));
            }
        }
    }
    None
}

/// Fast RFC-4122 random UUID v4 generator (zero external crate bloat).
fn generate_uuid_v4() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0xCAFE_BABE_1234_5678);
    let mut s1 = nanos ^ COUNTER.fetch_add(0xBF58_476D_1CE4_E5B9, Ordering::Relaxed);
    let mut next_u64 = || {
        s1 ^= s1 >> 12;
        s1 ^= s1 << 25;
        s1 ^= s1 >> 27;
        s1.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };
    let a = next_u64();
    let b = next_u64();
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_le_bytes());
    bytes[8..].copy_from_slice(&b.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3F) | 0x80; // variant 10xx
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

/// Generates a strong random password with guaranteed upper, lower, digit & symbol classes.
fn generate_strong_password(len: usize) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static PW_CTR: AtomicU64 = AtomicU64::new(0x517C_C1B7_2722_0A95);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0xA5A5_1234_9876_FEDC);
    let mut s = nanos ^ PW_CTR.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    let mut next_u = || -> usize {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        (s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16) as usize
    };
    const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*?";
    let n = len.max(8);
    let mut out = String::with_capacity(n);
    for _ in 0..n {
        out.push(CHARSET[next_u() % CHARSET.len()] as char);
    }
    out
}

/// Instant text utilities: "upper <txt>", "lower <txt>", "len <txt>".
fn eval_text_transform(q: &str, lang: crate::config::Language) -> Option<(String, String, String)> {
    let trimmed = q.trim();
    let low = trimmed.to_lowercase();
    if low.starts_with("upper ") && trimmed.len() > 6 {
        let up = trimmed[6..].trim().to_uppercase();
        if !up.is_empty() {
            return Some((
                up.clone(),
                up,
                tr(lang, "MAYÚSCULAS · Enter para copiar", "UPPERCASE · Enter to copy").to_string(),
            ));
        }
    } else if low.starts_with("lower ") && trimmed.len() > 6 {
        let lo = trimmed[6..].trim().to_lowercase();
        if !lo.is_empty() {
            return Some((
                lo.clone(),
                lo,
                tr(lang, "minúsculas · Enter para copiar", "lowercase · Enter to copy").to_string(),
            ));
        }
    } else if low.starts_with("len ") && trimmed.len() > 4 {
        let body = trimmed[4..].trim();
        if !body.is_empty() {
            let chars = body.chars().count();
            let words = body.split_whitespace().count();
            return Some((
                chars.to_string(),
                format!("{} {} · {} {}", chars, tr(lang, "caracteres", "chars"), words, tr(lang, "palabras", "words")),
                tr(lang, "Contador de texto · Enter para copiar longitud", "Text counter · Enter to copy length").to_string(),
            ));
        }
    }
    None
}

/// Howard Hinnant's exact civil-date-to-days-since-1970-01-01 algorithm.
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

fn parse_iso_date(s: &str) -> Option<(i32, u32, u32)> {
    let mut parts = s.trim().split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1900..=2999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

fn eval_date_countdown_from(
    q_low: &str,
    cur_y: i32,
    cur_m: u32,
    cur_d: u32,
    cur_dow: u16,
    lang: crate::config::Language,
) -> Option<(String, String, String)> {
    if matches!(q_low, "date" | "fecha" | "hoy" | "today") {
        let days_es = ["Domingo", "Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado"];
        let days_en = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        let mons_es = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
        let mons_en = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let dow = (cur_dow as usize).min(6);
        let mi = (cur_m.saturating_sub(1) as usize).min(11);
        let doy = (days_from_civil(cur_y, cur_m, cur_d) - days_from_civil(cur_y, 1, 1) + 1).max(1);
        let week = (doy - 1) / 7 + 1;
        let iso = format!("{:04}-{:02}-{:02}", cur_y, cur_m, cur_d);
        let disp = match lang {
            crate::config::Language::Es => format!("{}, {} {} {} · Sem {}", days_es[dow], cur_d, mons_es[mi], cur_y, week),
            crate::config::Language::En => format!("{}, {} {}, {} · W{}", days_en[dow], mons_en[mi], cur_d, cur_y, week),
        };
        let sub = match lang {
            crate::config::Language::Es => format!("ISO {} · Día {} del año · Enter para copiar", iso, doy),
            crate::config::Language::En => format!("ISO {} · Day {} of year · Enter to copy", iso, doy),
        };
        return Some((iso, disp, sub));
    }

    let rest = q_low
        .strip_prefix("days until ")
        .or_else(|| q_low.strip_prefix("dias hasta "))
        .or_else(|| q_low.strip_prefix("días hasta "))
        .or_else(|| q_low.strip_prefix("countdown "))?;
    let (ty, tm, td) = parse_iso_date(rest)?;
    let diff = days_from_civil(ty, tm, td) - days_from_civil(cur_y, cur_m, cur_d);
    let target_iso = format!("{:04}-{:02}-{:02}", ty, tm, td);
    let disp = if diff > 0 {
        match lang {
            crate::config::Language::Es => format!("Faltan {} días para {}", diff, target_iso),
            crate::config::Language::En => format!("{} days until {}", diff, target_iso),
        }
    } else if diff == 0 {
        tr(lang, "¡Es hoy mismo! (0 días)", "That's today! (0 days)").to_string()
    } else {
        let ago = -diff;
        match lang {
            crate::config::Language::Es => format!("Hace {} días ({})", ago, target_iso),
            crate::config::Language::En => format!("{} days ago ({})", ago, target_iso),
        }
    };
    let sub = tr(lang, "Cuenta atrás calendario · Enter para copiar días", "Calendar countdown · Enter to copy days").to_string();
    Some((diff.to_string(), disp, sub))
}

fn eval_date_or_countdown(q_low: &str, lang: crate::config::Language) -> Option<(String, String, String)> {
    let lt = unsafe { GetLocalTime() };
    eval_date_countdown_from(q_low, lt.wYear as i32, lt.wMonth as u32, lt.wDay as u32, lt.wDayOfWeek, lang)
}

/// Zero-dependency RFC 4648 Base64 encode/decode, SHA-256 hash & URL encode/decode in Spotlight!
fn base64_encode(input: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((n >> 18) & 63) as usize] as char);
        out.push(TBL[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TBL[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TBL[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(input: &str) -> Option<String> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || !clean.len().is_multiple_of(4) {
        return None;
    }
    let val = |b: u8| -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut bytes = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.as_chunks::<4>().0 {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let pad1 = chunk[2] == b'=';
        let pad2 = chunk[3] == b'=';
        let c = if pad1 { 0 } else { val(chunk[2])? };
        let d = if pad2 { 0 } else { val(chunk[3])? };
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        bytes.push(((n >> 16) & 0xFF) as u8);
        if !pad1 {
            bytes.push(((n >> 8) & 0xFF) as u8);
        }
        if !pad2 {
            bytes.push((n & 0xFF) as u8);
        }
    }
    String::from_utf8(bytes).ok()
}

fn url_decode_simple(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            let v = u8::from_str_radix(hex, 16).ok()?;
            out.push(v);
            i += 3;
        } else if b[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn eval_dev_tools(q_raw: &str, q_low: &str, lang: crate::config::Language) -> Option<(String, String, String)> {
    let raw_trim = q_raw.trim();
    if let Some(pos) = q_low.strip_prefix("b64 ").or_else(|| q_low.strip_prefix("base64 ")) {
        let payload = raw_trim[raw_trim.len().saturating_sub(pos.len())..].trim();
        if !payload.is_empty() {
            let enc = base64_encode(payload.as_bytes());
            return Some((
                enc.clone(),
                enc,
                tr(lang, "Base64 codificado · Enter para copiar", "Base64 encoded · Enter to copy").to_string(),
            ));
        }
    }
    if let Some(pos) = q_low.strip_prefix("unb64 ").or_else(|| q_low.strip_prefix("b64dec ")) {
        let payload = raw_trim[raw_trim.len().saturating_sub(pos.len())..].trim();
        if let Some(dec) = base64_decode(payload) {
            return Some((
                dec.clone(),
                dec,
                tr(lang, "Base64 decodificado · Enter para copiar", "Base64 decoded · Enter to copy").to_string(),
            ));
        }
    }
    if let Some(pos) = q_low.strip_prefix("sha256 ").or_else(|| q_low.strip_prefix("hash ")) {
        let payload = raw_trim[raw_trim.len().saturating_sub(pos.len())..].trim();
        if !payload.is_empty() {
            let digest = crate::updater::sha256_hex(payload.as_bytes());
            let short = format!("{}…{}", &digest[..12], &digest[digest.len() - 8..]);
            return Some((
                digest,
                format!("SHA-256: {}", short),
                tr(lang, "Hash criptográfico completo (64 hex) · Enter para copiar", "Full SHA-256 hex digest · Enter to copy").to_string(),
            ));
        }
    }
    if let Some(pos) = q_low.strip_prefix("urlenc ") {
        let payload = raw_trim[raw_trim.len().saturating_sub(pos.len())..].trim();
        if !payload.is_empty() {
            let enc = url_enc(payload);
            return Some((
                enc.clone(),
                enc,
                tr(lang, "URL percent-encoded · Enter para copiar", "URL percent-encoded · Enter to copy").to_string(),
            ));
        }
    }
    if let Some(pos) = q_low.strip_prefix("urldec ") {
        let payload = raw_trim[raw_trim.len().saturating_sub(pos.len())..].trim();
        if let Some(dec) = url_decode_simple(payload) {
            return Some((
                dec.clone(),
                dec,
                tr(lang, "URL decodificada · Enter para copiar", "URL decoded · Enter to copy").to_string(),
            ));
        }
    }
    if let Some(pos) = q_low.strip_prefix("slug ") {
        let payload = raw_trim[raw_trim.len().saturating_sub(pos.len())..].trim();
        let slug = slugify_text(payload);
        if !slug.is_empty() {
            return Some((
                slug.clone(),
                slug,
                tr(lang, "URL slug limpio · Enter para copiar", "Clean URL slug · Enter to copy").to_string(),
            ));
        }
    }
    if matches!(q_low, "unix" | "epoch" | "timestamp") {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let iso = format_unix_epoch_utc(secs);
        return Some((
            secs.to_string(),
            format!("{}  ·  {}", secs, iso),
            tr(lang, "Timestamp Unix actual (UTC) · Enter para copiar", "Current Unix timestamp (UTC) · Enter to copy").to_string(),
        ));
    }
    if let Some(rest) = q_low.strip_prefix("unix ").or_else(|| q_low.strip_prefix("epoch ")) {
        if let Ok(ts) = rest.trim().parse::<u64>() {
            let secs = if ts > 10_000_000_000 { ts / 1000 } else { ts };
            let iso = format_unix_epoch_utc(secs);
            return Some((
                iso.clone(),
                format!("UTC: {}", iso),
                tr(lang, "Epoch decodificado (UTC) · Enter para copiar", "Decoded Unix epoch (UTC) · Enter to copy").to_string(),
            ));
        }
    }
    if q_low == "lorem" || q_low.starts_with("lorem ") {
        let n = q_low
            .strip_prefix("lorem ")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 5);
        let text = generate_lorem_sentences(n);
        let preview = if text.chars().count() > 54 {
            format!("{}…", text.chars().take(53).collect::<String>())
        } else {
            text.clone()
        };
        return Some((
            text,
            preview,
            format!(
                "Lorem Ipsum ({} {}) · {}",
                n,
                if n == 1 { tr(lang, "frase", "sentence") } else { tr(lang, "frases", "sentences") },
                tr(lang, "Enter para copiar", "Enter to copy")
            ),
        ));
    }
    None
}

/// Converts arbitrary UTF-8 text into a clean kebab-case URL slug.
fn slugify_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = true;
    for ch in input.to_lowercase().chars() {
        let mapped = match ch {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'a'..='z' | '0'..='9' => ch,
            _ => '-',
        };
        if mapped == '-' {
            if !prev_dash {
                out.push('-');
                prev_dash = true;
            }
        } else {
            out.push(mapped);
            prev_dash = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Formats a Unix epoch seconds count into `YYYY-MM-DD HH:MM:SS UTC` using Howard Hinnant's civil algorithm.
fn format_unix_epoch_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", year, m, d, hh, mm, ss)
}

fn generate_lorem_sentences(count: usize) -> String {
    const SENTENCES: [&str; 5] = [
        "Lorem ipsum dolor sit amet, consectetur adipiscing elit.",
        "Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.",
        "Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris.",
        "Duis aute irure dolor in reprehenderit in voluptate velit esse cillum.",
        "Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia.",
    ];
    SENTENCES[..count.clamp(1, SENTENCES.len())].join(" ")
}

/// Offline quick reference currency estimator (e.g. "100 eur to usd", "50 usd a eur", "200 gbp to mxn")
fn eval_currency_conversion(q_low: &str, lang: crate::config::Language) -> Option<(String, String, String)> {
    let parts: Vec<&str> = q_low.split_whitespace().collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let val: f64 = parts[0].replace(',', ".").parse().ok()?;
    let from = parts[1];
    let to = if parts.len() == 4 {
        if !matches!(parts[2], "to" | "a" | "in" | "en" | "->") {
            return None;
        }
        parts[3]
    } else {
        parts[2]
    };
    let to_usd = |code: &str| -> Option<(f64, &'static str)> {
        match code {
            "usd" | "$" | "dolar" | "dolares" => Some((1.0, "USD")),
            "eur" | "€" | "euro" | "euros" => Some((1.085, "EUR")),
            "gbp" | "£" | "libra" | "libras" => Some((1.275, "GBP")),
            "chf" => Some((1.135, "CHF")),
            "cad" => Some((0.725, "CAD")),
            "aud" => Some((0.655, "AUD")),
            "jpy" | "¥" => Some((0.0066, "JPY")),
            "mxn" => Some((0.052, "MXN")),
            "brl" => Some((0.175, "BRL")),
            _ => None,
        }
    };
    let (r_from, c_from) = to_usd(from)?;
    let (r_to, c_to) = to_usd(to)?;
    if c_from == c_to {
        return None;
    }
    let out = (val * r_from) / r_to;
    let formatted = format!("{:.2}", out);
    let disp = format!("≈ {} {}", formatted, c_to);
    let sub = match lang {
        crate::config::Language::Es => format!("{} {} → {} (tasa ref. offline) · Enter para copiar", format_number(val), c_from, c_to),
        crate::config::Language::En => format!("{} {} → {} (offline ref. rate) · Enter to copy", format_number(val), c_from, c_to),
    };
    Some((formatted, disp, sub))
}

fn parse_brightness_shortcut(q_low: &str) -> Option<u8> {
    let rest = q_low
        .strip_prefix("brillo ")
        .or_else(|| q_low.strip_prefix("brightness "))?
        .trim()
        .trim_end_matches('%');
    let n: i32 = rest.parse().ok()?;
    Some(n.clamp(5, 100) as u8)
}

unsafe extern "system" fn spotlight_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        files::READY | WM_ACTIVATE | WM_KEYDOWN | WM_CHAR | WM_MOUSEMOVE | WM_LBUTTONDOWN => {
            crate::dispatch_spotlight_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Toggles a snippet in the persistent pinned clipboard favorites list (newest first, capped at 10).
pub fn toggle_pinned_clip(pinned: &mut Vec<String>, text: &str) -> bool {
    if let Some(pos) = pinned.iter().position(|p| p == text) {
        pinned.remove(pos);
        false
    } else {
        pinned.insert(0, text.to_string());
        pinned.truncate(10);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_paths_accept_quotes_and_reject_device_paths() {
        assert_eq!(absolute_file_path(r#""C:\Users\Test\my file.txt""#).as_deref(), Some(r"C:\Users\Test\my file.txt"));
        assert!(absolute_file_path(r"\\server\share\file.txt").is_some());
        assert!(absolute_file_path(r"\\.\PhysicalDrive0").is_none());
        assert!(absolute_file_path("relative.txt").is_none());
    }

    #[test]
    fn math_evaluator_handles_precedence_and_parens() {
        assert!((eval_math_expr("2 + 3 * 4").unwrap() - 14.0).abs() < 1e-6);
        assert!((eval_math_expr("(1920 - 388) / 2").unwrap() - 766.0).abs() < 1e-6);
        assert!((eval_math_expr("2^10").unwrap() - 1024.0).abs() < 1e-6);
        assert!((eval_math_expr("sqrt(144)").unwrap() - 12.0).abs() < 1e-6);
    }

    #[test]
    fn hex_color_and_base_conversions() {
        assert_eq!(parse_hex_color("#0a84ff"), Some(("#0A84FF".into(), [10, 132, 255])));
        assert_eq!(parse_hex_color("#fff"), Some(("#FFFFFF".into(), [255, 255, 255])));
        assert!(parse_hex_color("#zzzzzz").is_none());

        let (dec, _, _) = eval_base_conversion("0xff").unwrap();
        assert_eq!(dec, "255");
        let (dec2, _, _) = eval_base_conversion("0b101010").unwrap();
        assert_eq!(dec2, "42");
        let (hex, _, _) = eval_base_conversion("255 hex").unwrap();
        assert_eq!(hex, "0xFF");
        let (bin, _, _) = eval_base_conversion("10 to bin").unwrap();
        assert_eq!(bin, "0b1010");
    }

    #[test]
    fn unit_conversions_work() {
        let (f, _) = eval_unit_conversion("0 c to f").unwrap();
        assert!(f.starts_with("32"));
        let (gb, _) = eval_unit_conversion("1024 mb to gb").unwrap();
        assert!(gb.starts_with("1"));
    }

    #[test]
    fn percent_math_and_uuid_work() {
        let (v1, _) = eval_percent_math("15% of 240").unwrap();
        assert_eq!(v1, "36");
        let (v2, _) = eval_percent_math("100 - 15%").unwrap();
        assert_eq!(v2, "85");
        let (v3, _) = eval_percent_math("200 + 21%").unwrap();
        assert_eq!(v3, "242");

        let u1 = generate_uuid_v4();
        let u2 = generate_uuid_v4();
        assert_eq!(u1.len(), 36);
        assert_eq!(&u1[14..15], "4");
        assert_ne!(u1, u2);
    }

    #[test]
    fn text_transforms_and_password_generator() {
        let (up, _, _) = eval_text_transform("upper hola mundo", crate::config::Language::Es).unwrap();
        assert_eq!(up, "HOLA MUNDO");
        let (lo, _, _) = eval_text_transform("lower AETHER", crate::config::Language::Es).unwrap();
        assert_eq!(lo, "aether");
        let (ln, disp, _) = eval_text_transform("len aether pro", crate::config::Language::Es).unwrap();
        assert_eq!(ln, "10");
        assert!(disp.contains("2 palabras"));

        let p1 = generate_strong_password(16);
        let p2 = generate_strong_password(16);
        assert_eq!(p1.len(), 16);
        assert_ne!(p1, p2);
    }

    #[test]
    fn date_and_countdown_utilities_are_exact() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 31) - days_from_civil(2026, 12, 20), 11);
        assert_eq!(days_from_civil(2024, 3, 1) - days_from_civil(2024, 2, 28), 2); // leap year

        let (iso, disp, _) = eval_date_countdown_from("fecha", 2026, 12, 20, 0, crate::config::Language::Es).unwrap();
        assert_eq!(iso, "2026-12-20");
        assert!(disp.contains("Domingo") && disp.contains("2026"));

        let (cnt, disp2, _) = eval_date_countdown_from("days until 2026-12-31", 2026, 12, 20, 0, crate::config::Language::En).unwrap();
        assert_eq!(cnt, "11");
        assert!(disp2.contains("11 days"));
    }

    #[test]
    fn emoji_picker_matches_bilingual_queries() {
        let fires = search_emojis("fire");
        assert!(!fires.is_empty());
        assert_eq!(fires[0].0, "🔥");

        let es_rocket = search_emojis("cohete");
        assert!(es_rocket.iter().any(|(e, _, _, _)| *e == "🚀"));

        let empty = search_emojis("xyz_nonexistent_token");
        assert!(empty.is_empty());
    }

    #[test]
    fn spotlight_dev_tools_and_currency_work() {
        let enc = base64_encode(b"Aether 26");
        assert_eq!(enc, "QWV0aGVyIDI2");
        assert_eq!(base64_decode(&enc).as_deref(), Some("Aether 26"));

        let (sha, disp, _) = eval_dev_tools("sha256 abc", "sha256 abc", crate::config::Language::Es).unwrap();
        assert_eq!(sha, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(disp.starts_with("SHA-256: ba7816bf8f01"));

        let (uenc, _, _) = eval_dev_tools("urlenc hola mundo", "urlenc hola mundo", crate::config::Language::Es).unwrap();
        assert_eq!(uenc, "hola+mundo");
        assert_eq!(url_decode_simple(&uenc).as_deref(), Some("hola mundo"));
        let (udec, _, _) = eval_dev_tools("urldec hola%20mundo", "urldec hola%20mundo", crate::config::Language::Es).unwrap();
        assert_eq!(udec, "hola mundo");

        let (fx, fx_disp, _) = eval_currency_conversion("100 eur to usd", crate::config::Language::Es).unwrap();
        assert!(fx.parse::<f64>().unwrap() > 100.0);
        assert!(fx_disp.contains("USD"));

        assert_eq!(parse_brightness_shortcut("brillo 70%"), Some(70));
        assert_eq!(parse_brightness_shortcut("brightness 5"), Some(5));
        assert_eq!(parse_brightness_shortcut("brillo 250%"), Some(100));
        assert_eq!(parse_brightness_shortcut("brillo 0"), Some(5));
        assert!(base64_decode("!!!invalid!!!").is_none());
        assert_eq!(url_decode_simple("a+b%21").as_deref(), Some("a b!"));
    }

    #[test]
    fn pinned_clipboard_favorites_toggle_dedupe_and_cap_at_10() {
        let mut pins: Vec<String> = Vec::new();
        assert!(toggle_pinned_clip(&mut pins, "API_KEY=123"));
        assert_eq!(pins.len(), 1);
        assert!(!toggle_pinned_clip(&mut pins, "API_KEY=123"));
        assert!(pins.is_empty());

        for i in 0..14 {
            assert!(toggle_pinned_clip(&mut pins, &format!("snippet_{}", i)));
        }
        assert_eq!(pins.len(), 10);
        assert_eq!(pins[0], "snippet_13");
    }

    #[test]
    fn spotlight_timer_parser_and_uptime_formatter_work() {
        assert_eq!(parse_spotlight_timer_mins("pomodoro"), Some(25));
        assert_eq!(parse_spotlight_timer_mins("timer 10"), Some(10));
        assert_eq!(parse_spotlight_timer_mins("temporizador 45m"), Some(45));
        assert_eq!(parse_spotlight_timer_mins("t 5"), Some(5));
        assert_eq!(parse_spotlight_timer_mins("timer 0"), None);
        assert_eq!(parse_spotlight_timer_mins("timer 999"), None);

        assert_eq!(format_uptime_compact(30), "1m");
        assert_eq!(format_uptime_compact(3720), "1h 2m");
        assert_eq!(format_uptime_compact(90060), "1d 1h 1m");
    }

    #[test]
    fn spotlight_math_handles_negatives_decimals_and_division_by_zero() {
        assert!((eval_math_expr("10.5 * 2 - 1").unwrap() - 20.0).abs() < 1e-6);
        assert!((eval_math_expr("(5 + 5) / 4").unwrap() - 2.5).abs() < 1e-6);
        assert!(eval_math_expr("10 / 0").is_none());
        assert!(eval_math_expr("not math").is_none());
    }

    #[test]
    fn spotlight_unit_conversions_cover_distance_and_weight() {
        let (mi, _) = eval_unit_conversion("10 km to mi").unwrap();
        assert!(mi.starts_with("6.21"));
        let (lb, _) = eval_unit_conversion("10 kg to lb").unwrap();
        assert!(lb.starts_with("22.04"));
    }

    #[test]
    fn spotlight_base64_and_url_helpers_roundtrip_safely() {
        let enc = base64_encode(b"Aether 2.0");
        assert_eq!(base64_decode(&enc).as_deref(), Some("Aether 2.0"));
        assert_eq!(url_decode_simple("hola%20mundo%21").as_deref(), Some("hola mundo!"));
    }

    #[test]
    fn spotlight_math_supports_pi_tau_and_euler_e() {
        assert!((eval_math_expr("2 * pi").unwrap() - std::f64::consts::TAU).abs() < 1e-6);
        assert!((eval_math_expr("tau / 2").unwrap() - std::f64::consts::PI).abs() < 1e-6);
        assert!((eval_math_expr("e ^ 2").unwrap() - std::f64::consts::E.powi(2)).abs() < 1e-6);
        assert!((eval_math_expr("pi * 10^2").unwrap() - 314.159265).abs() < 1e-4);
    }

    #[test]
    fn spotlight_power_plan_parser_matches_bilingual_queries() {
        assert_eq!(parse_spotlight_power_plan("power high"), Some(PowerPlan::HighPerformance));
        assert_eq!(parse_spotlight_power_plan("energia alto"), Some(PowerPlan::HighPerformance));
        assert_eq!(parse_spotlight_power_plan("power balanced"), Some(PowerPlan::Balanced));
        assert_eq!(parse_spotlight_power_plan("energia ahorro"), Some(PowerPlan::PowerSaver));
        assert_eq!(parse_spotlight_power_plan("power saver"), Some(PowerPlan::PowerSaver));
        assert_eq!(parse_spotlight_power_plan("random text"), None);
    }

    #[test]
    fn spotlight_slug_epoch_utc_and_lorem_work_accurately() {
        assert_eq!(slugify_text("¡Hola Mundo Pro 2026!"), "hola-mundo-pro-2026");
        assert_eq!(slugify_text("  Aether---Interface  "), "aether-interface");
        assert_eq!(format_unix_epoch_utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(format_unix_epoch_utc(1_700_000_000), "2023-11-14 22:13:20 UTC");
        let (iso, _, _) = eval_dev_tools("unix 1700000000", "unix 1700000000", crate::config::Language::En).unwrap();
        assert_eq!(iso, "2023-11-14 22:13:20 UTC");
        let (ms_iso, _, _) = eval_dev_tools("epoch 1700000000000", "epoch 1700000000000", crate::config::Language::Es).unwrap();
        assert_eq!(ms_iso, "2023-11-14 22:13:20 UTC");
        let (lorem, _, _) = eval_dev_tools("lorem 2", "lorem 2", crate::config::Language::En).unwrap();
        assert!(lorem.starts_with("Lorem ipsum") && lorem.contains("Sed do eiusmod"));
    }
}
