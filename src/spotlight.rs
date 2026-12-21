use std::collections::HashMap;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::gfx::{
    draw_fallback_app_icon, draw_fast_bitmap, draw_liquid_glass_rim, draw_soft_glow_ellipse,
    draw_soft_shadow, draw_text_center, draw_text_left, draw_text_right, extract_app_icon_bitmap,
    linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium, weight_normal,
    weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shared::AppAction;
use crate::shell::{
    clipboard_sequence_number, collect_open_windows, copy_text_to_clipboard, focus_window_hwnd,
    get_dpi_scale, get_primary_monitor_rect, index_installed_apps, launch_path, open_file_location,
    read_clipboard_text, IndexedApp, OpenWindowInfo,
};

const SPOTLIGHT_CLASS: &str = "AetherSpotlightWnd";
const BAR_W_DIP: f32 = 640.0;
const BAR_H_DIP: f32 = 438.0;
const SHADOW_PAD: f32 = 16.0;
const MAX_RESULTS: usize = 6;

#[derive(Debug, Clone)]
enum SpotlightKind {
    CalcResult(String),
    ColorSwatch(String, [u8; 3]),
    ClipboardItem(String),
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
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    pub visible: bool,
    pub dirty: bool,
    fade_alpha: f32,
    last_anim: Instant,

    query: String,
    selected: usize,
    apps: Vec<IndexedApp>,
    user_files: Vec<(String, String, String)>,
    recent_apps: Vec<String>,
    open_windows: Vec<OpenWindowInfo>,
    clipboard_history: Vec<String>,
    last_clip_seq: u32,
    results: Vec<SpotlightResult>,
    row_rects: Vec<D2D_RECT_F>,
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
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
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
                dpi_scale: dpi,
                w_px: w_px as u32,
                h_px: h_px as u32,
                visible: false,
                dirty: true,
                fade_alpha: 1.0,
                last_anim: Instant::now(),
                query: String::new(),
                selected: 0,
                apps: Vec::new(),
                user_files: Vec::new(),
                recent_apps: Vec::new(),
                open_windows: Vec::new(),
                clipboard_history: Vec::new(),
                last_clip_seq: clipboard_sequence_number(),
                results: Vec::new(),
                row_rects: Vec::new(),
                icon_cache: HashMap::new(),
            })
        }
    }

    /// Ultra-cheap 1-integer sequence check every ~900ms to capture clipboard text history (0% CPU!)
    pub fn poll_clipboard_history(&mut self) {
        let seq = clipboard_sequence_number();
        if seq != self.last_clip_seq {
            self.last_clip_seq = seq;
            if let Some(txt) = read_clipboard_text() {
                let clean: String = txt.chars().take(240).collect();
                if !clean.is_empty() {
                    self.clipboard_history.retain(|x| x != &clean);
                    self.clipboard_history.insert(0, clean);
                    self.clipboard_history.truncate(15);
                }
            }
        }
    }

    pub fn toggle(&mut self, cfg: &AppConfig, own_pid: u32) {
        if self.visible {
            self.close();
        } else {
            self.open(cfg, own_pid);
        }
    }

    pub fn is_animating(&self) -> bool {
        self.visible && self.fade_alpha < 0.995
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
        self.poll_clipboard_history();
        self.open_windows = collect_open_windows(own_pid);
        self.user_files = index_recent_user_files();
        self.query = initial.to_string();
        self.selected = 0;
        self.rebuild_results(cfg);
        self.visible = true;
        self.fade_alpha = 0.08;
        self.last_anim = Instant::now();
        self.dirty = true;

        let mon = get_primary_monitor_rect();
        let x = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
        let y = mon.top + ((mon.bottom - mon.top) as f32 * 0.19).round() as i32;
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
        self.user_files.clear();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn rebuild_results(&mut self, cfg: &AppConfig) {
        let lang = cfg.language;
        let q = self.query.trim();
        let q_low = q.to_lowercase();
        self.results.clear();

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

        // 1c. Clipboard History Viewer ("clip", "cb", "portapapeles")
        if q_low == "clip" || q_low == "cb" || q_low.starts_with("clip ") || q_low.starts_with("portapap") {
            let filter = q_low
                .strip_prefix("clip ")
                .or_else(|| q_low.strip_prefix("portapapeles "))
                .unwrap_or("")
                .trim();
            for item in &self.clipboard_history {
                if !filter.is_empty() && !item.to_lowercase().contains(filter) {
                    continue;
                }
                let one_line = item.replace('\r', "").replace('\n', " ⏎ ");
                self.results.push(SpotlightResult {
                    title: one_line,
                    subtitle: tr(lang, "Historial del portapapeles · Enter para copiar", "Clipboard History · Enter to copy").to_string(),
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
                    subtitle: tr(lang, "Copia cualquier texto (Ctrl+C) para guardarlo aquí", "Copy any text (Ctrl+C) to capture it here").to_string(),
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
                tr(lang, "Captura de pantalla rápida", "Quick Screenshot"),
                "Snipping Tool",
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

            if self.results.len() < MAX_RESULTS {
                self.results.push(SpotlightResult {
                    title: format!("{} \"{}\"", tr(lang, "Buscar en la web:", "Search Web:"), q),
                    subtitle: "Google Search".to_string(),
                    badge: "WEB".to_string(),
                    accent: [66, 133, 244],
                    kind: SpotlightKind::WebSearch(q.to_string()),
                });
            }
        }

        self.results.truncate(MAX_RESULTS);
        if self.selected >= self.results.len() {
            self.selected = 0;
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

        // Preload crisp 256px icons for visible app/window results
        if let Some(s) = self.surface.as_ref() {
            for r in &self.results {
                let icon_opt = match &r.kind {
                    SpotlightKind::App { icon, .. }
                    | SpotlightKind::Window { icon, .. }
                    | SpotlightKind::File { path: icon } => Some(icon),
                    _ => None,
                };
                if let Some(icon) = icon_opt {
                    if !icon.is_empty() && !self.icon_cache.contains_key(icon) {
                        if let Some(bmp) = extract_app_icon_bitmap(
                            gfx,
                            &s.d2d,
                            icon,
                            IconTint::Original,
                            cfg.wallpaper_accent_rgb,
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
        let list_h = (self.results.len() as f32) * row_h + if self.results.is_empty() { 0.0 } else { 14.0 };
        let card_h = (input_h + list_h + footer_h).min(BAR_H_DIP);

        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + BAR_W_DIP,
            bottom: SHADOW_PAD + card_h,
        };

        let d2d = {
            let s = self.surface.as_ref().unwrap();
            s.begin_draw();
            s.d2d.clone()
        };

        // 1. Floating macOS Sequoia Spotlight Liquid-Glass Container
        draw_soft_shadow(&d2d, card, 20.0, 14.0, 7.0, 0.62);
        let rr = D2D1_ROUNDED_RECT { rect: card, radiusX: 20.0, radiusY: 20.0 };
        if let Some(bg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: card.left, y: card.top },
            D2D_POINT_2F { x: card.left, y: card.bottom },
            rgba(22, 24, 34, 0.96),
            rgba(12, 13, 20, 0.98),
        ) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        let [ar, ag, ab] = cfg.accent_rgb();
        draw_soft_glow_ellipse(&d2d, card.right - 90.0, card.top + 32.0, 140.0, 52.0, ar, ag, ab, 0.16);
        draw_liquid_glass_rim(&d2d, card, 20.0, 0.36, 0.14, 0.22, 1.05);
        if let Some(hl) = solid_brush(&d2d, rgba(255, 255, 255, 0.34)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 22.0, y: card.top + 1.0 },
                    D2D_POINT_2F { x: card.right - 22.0, y: card.top + 1.0 },
                    &hl,
                    0.9,
                    None,
                );
            }
        }

        // 2. Search Input Bar with Vector Magnifying Glass
        let m_cx = card.left + 32.0;
        let m_cy = card.top + input_h * 0.5;
        if let Some(mb) = solid_brush(&d2d, rgba(255, 255, 255, 0.72)) {
            unsafe {
                d2d.DrawEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: m_cx - 2.0, y: m_cy - 2.0 }, radiusX: 7.5, radiusY: 7.5 },
                    &mb,
                    2.0,
                    None,
                );
                d2d.DrawLine(
                    D2D_POINT_2F { x: m_cx + 3.8, y: m_cy + 3.8 },
                    D2D_POINT_2F { x: m_cx + 9.2, y: m_cy + 9.2 },
                    &mb,
                    2.2,
                    &gfx.round_stroke,
                );
            }
        }

        let placeholder = tr(
            cfg.language,
            "Buscar apps, calcular (ej. 240*16) o comandos (> barra)...",
            "Search apps, calculate (e.g. 240*16) or commands (> taskbar)...",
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
                right: card.right - 92.0,
                bottom: card.top + input_h - 4.0,
            },
            18.5,
            if self.query.is_empty() { weight_normal() } else { weight_medium() },
            if self.query.is_empty() { rgba(255, 255, 255, 0.36) } else { rgba(255, 255, 255, 0.98) },
        );

        // Right-side "Alt+Space" shortcut badge
        let kb_r = D2D_RECT_F {
            left: card.right - 84.0,
            top: card.top + 19.0,
            right: card.right - 16.0,
            bottom: card.top + 43.0,
        };
        if let Some(kbg) = solid_brush(&d2d, rgba(255, 255, 255, 0.08)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: kb_r, radiusX: 7.0, radiusY: 7.0 }, &kbg); }
        }
        draw_text_center(gfx, &d2d, "Alt+Space", kb_r, 10.2, weight_semibold(), rgba(255, 255, 255, 0.56));

        // Divider below input
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, 0.09)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 14.0, y: card.top + input_h },
                    D2D_POINT_2F { x: card.right - 14.0, y: card.top + input_h },
                    &dv,
                    1.0,
                    None,
                );
            }
        }

        // 3. Results List
        let mut y = card.top + input_h + 7.0;
        for (i, res) in self.results.iter().enumerate() {
            let row = D2D_RECT_F {
                left: card.left + 10.0,
                top: y,
                right: card.right - 10.0,
                bottom: y + row_h - 4.0,
            };
            self.row_rects.push(row);
            let sel = i == self.selected;
            if sel {
                let srr = D2D1_ROUNDED_RECT { rect: row, radiusX: 12.0, radiusY: 12.0 };
                if let Some(sb) = linear_gradient_brush(
                    &d2d,
                    D2D_POINT_2F { x: row.left, y: row.top },
                    D2D_POINT_2F { x: row.right, y: row.top },
                    rgba(ar, ag, ab, 0.34),
                    rgba(ar, ag, ab, 0.14),
                ) {
                    unsafe { d2d.FillRoundedRectangle(&srr, &sb); }
                }
                if let Some(sbd) = solid_brush(&d2d, rgba(ar, ag, ab, 0.50)) {
                    unsafe { d2d.DrawRoundedRectangle(&srr, &sbd, 1.0, None); }
                }
            }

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
                        draw_fast_bitmap(&d2d, bmp, icon_r, 1.0);
                    } else {
                        draw_fallback_app_icon(
                            gfx,
                            &d2d,
                            icon_r,
                            8.0,
                            &res.title,
                            rgba(res.accent[0], res.accent[1], res.accent[2], 0.94),
                        );
                    }
                }
                SpotlightKind::ColorSwatch(_, [r, g, b]) => {
                    if let Some(cb) = solid_brush(&d2d, rgba(*r, *g, *b, 1.0)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &cb); }
                    }
                    if let Some(bd) = solid_brush(&d2d, rgba(255, 255, 255, 0.65)) {
                        unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &bd, 1.2, None); }
                    }
                }
                _ => {
                    let [r, g, b] = res.accent;
                    if let Some(ib) = solid_brush(&d2d, rgba(r, g, b, 0.24)) {
                        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &ib); }
                    }
                    if let Some(ibd) = solid_brush(&d2d, rgba(r, g, b, 0.55)) {
                        unsafe { d2d.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: icon_r, radiusX: 9.0, radiusY: 9.0 }, &ibd, 1.0, None); }
                    }
                    draw_text_center(gfx, &d2d, &res.badge, icon_r, 9.5, weight_bold(), rgba(r, g, b, 1.0));
                }
            }

            draw_text_left(
                gfx,
                &d2d,
                &res.title,
                D2D_RECT_F { left: icon_r.right + 12.0, top: row.top + 5.0, right: row.right - 76.0, bottom: row.top + 27.0 },
                14.0,
                weight_semibold(),
                rgba(255, 255, 255, 0.98),
            );
            draw_text_left(
                gfx,
                &d2d,
                &res.subtitle,
                D2D_RECT_F { left: icon_r.right + 12.0, top: row.top + 25.0, right: row.right - 76.0, bottom: row.bottom - 3.0 },
                11.2,
                weight_normal(),
                rgba(255, 255, 255, if sel { 0.72 } else { 0.46 }),
            );

            draw_text_right(
                gfx,
                &d2d,
                if sel { "↵ Enter" } else { &res.badge },
                D2D_RECT_F { left: row.right - 74.0, top: row.top, right: row.right - 12.0, bottom: row.bottom },
                10.5,
                weight_semibold(),
                if sel { rgba(142, 202, 255, 0.98) } else { rgba(255, 255, 255, 0.34) },
            );

            y += row_h;
        }

        // 4. Footer Hint Strip
        draw_text_left(
            gfx,
            &d2d,
            tr(cfg.language, "↑↓ · Enter Abrir · Ctrl+Enter Carpeta · \"fecha\" · \"dias hasta YYYY-MM-DD\" · \"clip\" · \"pass\"", "↑↓ · Enter Open · Ctrl+Enter Reveal · \"date\" · \"days until YYYY-MM-DD\" · \"clip\" · \"pass\""),
            D2D_RECT_F { left: card.left + 16.0, top: card.bottom - footer_h, right: card.right - 16.0, bottom: card.bottom - 2.0 },
            9.9,
            weight_medium(),
            rgba(255, 255, 255, 0.38),
        );

        if let Some(s) = self.surface.as_ref() {
            let a = (self.fade_alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            s.end_draw_and_present_alpha(gfx, a);
        }
    }

    pub fn handle_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        cfg: &AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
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
                    self.execute_selected(actions, ctrl);
                } else if vk == VK_BACK.0 {
                    self.query.pop();
                    self.rebuild_results(cfg);
                    self.dirty = true;
                }
            }
            WM_CHAR => {
                let ch = wparam.0 as u32;
                if ch >= 32 {
                    if let Some(c) = char::from_u32(ch) {
                        if !c.is_control() && self.query.len() < 64 {
                            self.query.push(c);
                            self.rebuild_results(cfg);
                            self.dirty = true;
                        }
                    }
                }
            }
            WM_MOUSEMOVE => {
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

    fn execute_selected(&mut self, actions: &mut Vec<AppAction>, reveal_folder: bool) {
        let Some(res) = self.results.get(self.selected).cloned() else {
            self.close();
            return;
        };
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
            SpotlightKind::CalcResult(val) => {
                copy_text_to_clipboard(&val);
                actions.push(AppAction::ShowIslandToast(format!("Copiado: {}", val), [255, 159, 10]));
            }
            SpotlightKind::ColorSwatch(hex, rgb) => {
                copy_text_to_clipboard(&hex);
                actions.push(AppAction::ShowIslandToast(format!("Color {}", hex), rgb));
            }
            SpotlightKind::ClipboardItem(txt) => {
                if !txt.is_empty() {
                    copy_text_to_clipboard(&txt);
                    actions.push(AppAction::ShowIslandToast("Texto copiado".into(), [191, 90, 242]));
                }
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

/// Safe recursive-descent math evaluator for Spotlight (`+ - * / % ^ () sqrt()`).
fn eval_math_expr(input: &str) -> Option<f64> {
    let clean: String = input
        .to_lowercase()
        .replace("sqrt", "s")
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

/// Scans top-level recent files in Downloads, Desktop & Documents (~1 ms, freed on Spotlight close).
fn index_recent_user_files() -> Vec<(String, String, String)> {
    let Ok(profile) = std::env::var("USERPROFILE") else {
        return Vec::new();
    };
    let roots = [
        (std::path::PathBuf::from(&profile).join("Downloads"), "Descargas"),
        (std::path::PathBuf::from(&profile).join("Desktop"), "Escritorio"),
        (std::path::PathBuf::from(&profile).join("Documents"), "Documentos"),
    ];
    let mut out = Vec::new();
    for (dir, label) in roots {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for entry in rd.flatten().take(45) {
                let p = entry.path();
                if !p.is_file() {
                    continue;
                }
                let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_string()) else {
                    continue;
                };
                if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") || name.to_lowercase().ends_with(".lnk") {
                    continue;
                }
                out.push((name, p.to_string_lossy().to_string(), label.to_string()));
            }
        }
    }
    out
}

unsafe extern "system" fn spotlight_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE | WM_KEYDOWN | WM_CHAR | WM_MOUSEMOVE | WM_LBUTTONDOWN => {
            crate::dispatch_spotlight_message(hwnd, msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
