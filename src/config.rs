use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    Es,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconTint {
    Original,
    Dark,
    Silver,
    Blue,
    Green,
    Pink,
    Gold,
    MatchWallpaper,
}

impl IconTint {
    pub fn all() -> &'static [IconTint] {
        &[
            IconTint::Original,
            IconTint::Dark,
            IconTint::Silver,
            IconTint::Blue,
            IconTint::Green,
            IconTint::Pink,
            IconTint::Gold,
            IconTint::MatchWallpaper,
        ]
    }

    pub fn tint_rgb(&self, wallpaper_accent: [u8; 3]) -> Option<[u8; 3]> {
        match self {
            IconTint::Original => None,
            IconTint::Dark => Some([38, 40, 48]),
            IconTint::Silver => Some([185, 192, 206]),
            IconTint::Blue => Some([88, 152, 255]),
            IconTint::Green => Some([74, 214, 134]),
            IconTint::Pink => Some([242, 114, 178]),
            IconTint::Gold => Some([245, 196, 86]),
            IconTint::MatchWallpaper => Some(wallpaper_accent),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[derive(Default)]
pub enum DockMaterial {
    #[default]
    LiquidGlass,
    Obsidian,
    FrostLight,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppearanceMode {
    Light,
    #[default]
    Dark,
    Auto,
}

impl AppearanceMode {
    pub fn all() -> &'static [AppearanceMode] {
        &[AppearanceMode::Light, AppearanceMode::Dark, AppearanceMode::Auto]
    }

    pub fn label(self, lang: Language) -> &'static str {
        match self {
            AppearanceMode::Light => tr(lang, "Claro", "Light"),
            AppearanceMode::Dark => tr(lang, "Oscuro", "Dark"),
            AppearanceMode::Auto => tr(lang, "Auto", "Auto"),
        }
    }
}

/// macOS 26 Tahoe / Yadokari 4 Icon Styles (Default, Dark, Transparent Clear Glass, Tinted)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum IconStyle {
    Default,
    Dark,
    #[default]
    Transparent,
    Tinted,
}

impl IconStyle {
    pub fn all() -> &'static [IconStyle] {
        &[
            IconStyle::Default,
            IconStyle::Dark,
            IconStyle::Transparent,
            IconStyle::Tinted,
        ]
    }

    pub fn label(self, lang: Language) -> &'static str {
        match self {
            IconStyle::Default => tr(lang, "Original", "Default"),
            IconStyle::Dark => tr(lang, "Oscuro", "Dark"),
            IconStyle::Transparent => tr(lang, "Transparente", "Transparent"),
            IconStyle::Tinted => tr(lang, "Tintado", "Tinted"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[derive(Default)]
pub enum AccentTheme {
    #[default]
    AppleBlue,
    SequoiaPurple,
    Emerald,
    SolarAmber,
    Rose,
    Crimson,
    Gold,
    Graphite,
    MatchWallpaper,
}


impl AccentTheme {
    pub fn all() -> &'static [AccentTheme] {
        &[
            AccentTheme::MatchWallpaper,
            AccentTheme::AppleBlue,
            AccentTheme::SequoiaPurple,
            AccentTheme::Rose,
            AccentTheme::Crimson,
            AccentTheme::SolarAmber,
            AccentTheme::Gold,
            AccentTheme::Emerald,
            AccentTheme::Graphite,
        ]
    }

    pub fn rgb(&self, wallpaper_accent: [u8; 3]) -> [u8; 3] {
        match self {
            AccentTheme::AppleBlue => [10, 132, 255],
            AccentTheme::SequoiaPurple => [162, 89, 255],
            AccentTheme::Emerald => [48, 209, 88],
            AccentTheme::SolarAmber => [255, 159, 10],
            AccentTheme::Rose => [255, 55, 95],
            AccentTheme::Crimson => [255, 69, 58],
            AccentTheme::Gold => [255, 214, 10],
            AccentTheme::Graphite => [152, 160, 174],
            AccentTheme::MatchWallpaper => wallpaper_accent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WidgetStyle {
    LiquidClear,
    Glass,
    Dark,
    Light,
}

/// iOS 26 / 27 Lock Screen Clock Styles
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[derive(Default)]
pub enum LockClockStyle {
    #[default]
    LiquidGlass,
    Classic,
    Rounded,
    Editorial,
}

impl LockClockStyle {
    pub fn label(self, lang: Language) -> &'static str {
        match self {
            LockClockStyle::LiquidGlass => "Liquid Glass",
            LockClockStyle::Classic => tr(lang, "Clásico", "Classic"),
            LockClockStyle::Rounded => tr(lang, "Redondeado", "Rounded"),
            LockClockStyle::Editorial => "Editorial",
        }
    }
}


/// Authentic iPhone iOS 18 Widget Sizes: Small (1x1), Medium (2x1), Large (2x2)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[derive(Default)]
pub enum WidgetSize {
    #[default]
    Small,
    Medium,
    Large,
}


impl WidgetSize {
    pub fn dimensions(&self) -> (f32, f32) {
        match self {
            WidgetSize::Small => (176.0, 176.0),
            WidgetSize::Medium => (364.0, 176.0),
            WidgetSize::Large => (364.0, 364.0),
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            WidgetSize::Small => "S",
            WidgetSize::Medium => "M",
            WidgetSize::Large => "L",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WidgetKind {
    Weather,
    Calendar,
    Stocks,
    WorldClocks,
    Notes,
    Reminders,
    Timer,
    Photos,
    SystemMonitor,
    NowPlaying,
    QuickLaunch,
    BatteryPower,
    GamingHub,
}

impl WidgetKind {
    pub fn all() -> &'static [WidgetKind] {
        &[
            WidgetKind::Weather,
            WidgetKind::Calendar,
            WidgetKind::Stocks,
            WidgetKind::WorldClocks,
            WidgetKind::Notes,
            WidgetKind::Reminders,
            WidgetKind::Timer,
            WidgetKind::Photos,
            WidgetKind::SystemMonitor,
            WidgetKind::NowPlaying,
            WidgetKind::QuickLaunch,
            WidgetKind::BatteryPower,
            WidgetKind::GamingHub,
        ]
    }

    pub fn default_size_variant(&self) -> WidgetSize {
        match self {
            WidgetKind::Stocks
            | WidgetKind::WorldClocks
            | WidgetKind::SystemMonitor
            | WidgetKind::NowPlaying
            | WidgetKind::BatteryPower
            | WidgetKind::GamingHub => WidgetSize::Medium,
            _ => WidgetSize::Small,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetPlacement {
    pub kind: WidgetKind,
    pub enabled: bool,
    pub size: WidgetSize,
    pub x: i32,
    pub y: i32,
}

impl Default for WidgetPlacement {
    fn default() -> Self {
        Self {
            kind: WidgetKind::Weather,
            enabled: false,
            size: WidgetSize::Small,
            x: 36,
            y: 36,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReminderItem {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldClockCity {
    pub name: String,
    pub utc_offset_hours: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomPin {
    pub name: String,
    pub target_path: String,
    pub args: String,
}

/// Configurable macOS Hot Corner action (each of the 4 screen corners can trigger any action!).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[derive(Default)]
pub enum HotCornerAction {
    #[default]
    None,
    MissionControl,
    ControlCenter,
    Spotlight,
    DynamicIsland,
    Launchpad,
    ToggleWidgets,
    ColorPicker,
    LockScreen,
    NightShift,
}


impl HotCornerAction {
    pub fn all() -> &'static [HotCornerAction] {
        &[
            HotCornerAction::None,
            HotCornerAction::MissionControl,
            HotCornerAction::ControlCenter,
            HotCornerAction::Spotlight,
            HotCornerAction::DynamicIsland,
            HotCornerAction::Launchpad,
            HotCornerAction::ToggleWidgets,
            HotCornerAction::ColorPicker,
            HotCornerAction::LockScreen,
            HotCornerAction::NightShift,
        ]
    }

    pub fn next(self) -> Self {
        let all = Self::all();
        let idx = all.iter().position(|&a| a == self).unwrap_or(0);
        all[(idx + 1) % all.len()]
    }

    pub fn label(self, lang: Language) -> &'static str {
        match self {
            HotCornerAction::None => tr(lang, "Desactivada", "Disabled"),
            HotCornerAction::MissionControl => "Mission Control",
            HotCornerAction::ControlCenter => tr(lang, "Centro de Control", "Control Center"),
            HotCornerAction::Spotlight => "Spotlight",
            HotCornerAction::DynamicIsland => tr(lang, "Isla Dinámica", "Dynamic Island"),
            HotCornerAction::Launchpad => "Launchpad",
            HotCornerAction::ToggleWidgets => tr(lang, "Mostrar Widgets", "Toggle Widgets"),
            HotCornerAction::ColorPicker => tr(lang, "Cuentagotas", "Color Picker"),
            HotCornerAction::LockScreen => tr(lang, "Bloquear PC", "Lock Screen"),
            HotCornerAction::NightShift => tr(lang, "Luz Nocturna", "Night Shift"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub language: Language,
    pub appearance_mode: AppearanceMode,
    pub icon_style: IconStyle,
    pub glass_blur: f32,
    pub glass_opacity: f32,
    pub menu_bar_full_width: bool,
    pub hide_taskbar: bool,
    pub reclaim_work_area: bool,
    pub hide_desktop_icons: bool,
    pub macos_desktop_icons: bool,
    pub macos_cursor: bool,
    pub cursor_scale: f32,
    pub macos_start_menu: bool,
    pub block_win_key_in_games: bool,
    pub macos_alt_tab: bool,
    pub alttab_live_previews: bool,
    pub custom_desktop_menu: bool,
    pub show_tray_capsule: bool,
    pub show_menu_bar: bool,
    pub menu_bar_all_monitors: bool,
    pub menu_bar_show_live_chips: bool,
    pub menu_bar_show_telemetry: bool,
    pub show_osd_hud: bool,
    pub snap_zones_enabled: bool,
    pub desktop_icon_scale: f32,
    pub night_shift_enabled: bool,
    pub night_shift_strength: f32,
    pub dnd_enabled: bool,
    pub iphone_lock_screen: bool,
    pub lock_clock_style: LockClockStyle,
    pub lock_idle_minutes: u32,
    pub siri_enabled: bool,
    pub siri_wake_word: bool,
    pub siri_sensitivity: u8,
    pub siri_voice_reply: bool,
    pub recent_launchpad_apps: Vec<String>,
    pub launchpad_favorites: Vec<String>,
    pub pinned_clips: Vec<String>,
    pub clipboard_history_enabled: bool,
    pub desktop_icon_positions: HashMap<String, [i32; 2]>,
    pub start_with_windows: bool,
    pub hot_corners_enabled: bool,
    pub hot_corner_tl: HotCornerAction,
    pub hot_corner_tr: HotCornerAction,
    pub hot_corner_bl: HotCornerAction,
    pub hot_corner_br: HotCornerAction,
    pub auto_check_updates: bool,
    pub update_feed_url: String,
    pub reduce_motion: bool,
    pub gpu_compositor: bool,

    // Dock
    pub show_dock: bool,
    pub dock_icon_size: f32,
    pub dock_magnification: f32,
    pub dock_dodge_windows: bool,
    pub dock_auto_hide_fullscreen: bool,
    pub dock_always_auto_hide: bool,
    pub dock_follow_cursor: bool,
    pub dock_hover_previews: bool,
    pub dock_sync_taskbar_pins: bool,
    pub dock_show_spotlight: bool,
    pub dock_show_launchpad: bool,
    pub dock_show_downloads: bool,
    pub dock_show_trash: bool,
    pub dock_material: DockMaterial,
    pub accent_theme: AccentTheme,
    pub macos_app_icons: bool,
    pub icon_tint: IconTint,
    pub custom_pins: Vec<CustomPin>,
    pub hidden_pin_paths: Vec<String>,
    pub pin_order: Vec<String>,

    // Dynamic Island
    pub show_island: bool,
    pub island_dodge_windows: bool,
    pub island_expand_on_hover: bool,
    pub island_show_charging_alerts: bool,
    pub island_scroll_volume: bool,
    pub island_top_margin: i32,
    pub glass_v41_migrated: bool,
    pub v42_glass_calibrated: bool,

    // Desktop Widgets (iPhone S / M / L)
    pub show_widgets: bool,
    pub widgets_locked: bool,
    pub widget_style: WidgetStyle,
    pub widget_opacity: f32,
    pub weather_city: String,
    pub use_fahrenheit: bool,
    pub stock_tickers: Vec<String>,
    pub world_clocks: Vec<WorldClockCity>,
    pub note_text: String,
    pub reminders: Vec<ReminderItem>,
    pub photo_path: String,
    pub widgets: Vec<WidgetPlacement>,

    // Wallpapers
    pub active_wallpaper_preset: usize,
    pub custom_wallpaper_path: String,
    pub wallpaper_accent_rgb: [u8; 3],
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: Language::Es,
            appearance_mode: AppearanceMode::Dark,
            icon_style: IconStyle::Transparent,
            glass_blur: 0.62,
            glass_opacity: 0.18,
            menu_bar_full_width: true,
            hide_taskbar: true,
            reclaim_work_area: true,
            hide_desktop_icons: false,
            macos_desktop_icons: true,
            macos_cursor: true,
            cursor_scale: 0.80,
            macos_start_menu: true,
            block_win_key_in_games: false,
            macos_alt_tab: true,
            alttab_live_previews: true,
            custom_desktop_menu: true,
            show_tray_capsule: false,
            show_menu_bar: true,
            menu_bar_all_monitors: true,
            menu_bar_show_live_chips: true,
            menu_bar_show_telemetry: true,
            show_osd_hud: true,
            snap_zones_enabled: true,
            desktop_icon_scale: 1.0,
            night_shift_enabled: false,
            night_shift_strength: 0.45,
            dnd_enabled: false,
            iphone_lock_screen: true,
            lock_clock_style: LockClockStyle::LiquidGlass,
            lock_idle_minutes: 0,
            siri_enabled: true,
            siri_wake_word: true,
            siri_sensitivity: 1,
            siri_voice_reply: true,
            recent_launchpad_apps: Vec::new(),
            launchpad_favorites: Vec::new(),
            pinned_clips: Vec::new(),
            clipboard_history_enabled: false,
            desktop_icon_positions: HashMap::new(),
            start_with_windows: false,
            hot_corners_enabled: false,
            hot_corner_tl: HotCornerAction::MissionControl,
            hot_corner_tr: HotCornerAction::ControlCenter,
            hot_corner_bl: HotCornerAction::ColorPicker,
            hot_corner_br: HotCornerAction::ToggleWidgets,
            auto_check_updates: true,
            update_feed_url: crate::updater::DEFAULT_UPDATE_FEED_URL.to_string(),
            reduce_motion: false,
            gpu_compositor: true,

            show_dock: true,
            dock_icon_size: 48.0,
            dock_magnification: 1.50,
            dock_dodge_windows: true,
            dock_auto_hide_fullscreen: true,
            dock_always_auto_hide: false,
            dock_follow_cursor: false,
            dock_hover_previews: true,
            dock_sync_taskbar_pins: true,
            dock_show_spotlight: true,
            dock_show_launchpad: true,
            dock_show_downloads: true,
            dock_show_trash: true,
            dock_material: DockMaterial::LiquidGlass,
            accent_theme: AccentTheme::AppleBlue,
            macos_app_icons: true,
            icon_tint: IconTint::Original,
            custom_pins: Vec::new(),
            hidden_pin_paths: Vec::new(),
            pin_order: Vec::new(),

            show_island: true,
            island_dodge_windows: true,
            island_expand_on_hover: false,
            island_show_charging_alerts: true,
            island_scroll_volume: true,
            island_top_margin: 4,
            glass_v41_migrated: true,
            v42_glass_calibrated: false,

            show_widgets: true,
            widgets_locked: false,
            widget_style: WidgetStyle::Glass,
            widget_opacity: 1.0,
            weather_city: "Madrid".to_string(),
            use_fahrenheit: false,
            stock_tickers: vec!["NVDA".to_string(), "AAPL".to_string(), "MSFT".to_string()],
            world_clocks: vec![
                WorldClockCity { name: "Madrid".to_string(), utc_offset_hours: 1 },
                WorldClockCity { name: "New York".to_string(), utc_offset_hours: -5 },
                WorldClockCity { name: "Tokyo".to_string(), utc_offset_hours: 9 },
            ],
            note_text: "Ideas rápidas...\nHaz clic aquí para escribir directamente.".to_string(),
            reminders: vec![
                ReminderItem { text: "Probar tamaños S / M / L en Widgets".to_string(), done: false },
                ReminderItem { text: "Personalizar fondo 4K en Ajustes".to_string(), done: false },
                ReminderItem { text: "Ctrl+Alt+T muestra barra Windows".to_string(), done: true },
            ],
            photo_path: String::new(),
            widgets: default_widget_placements(),

            active_wallpaper_preset: 0,
            custom_wallpaper_path: String::new(),
            wallpaper_accent_rgb: [132, 108, 240],
        }
    }
}

pub fn default_widget_placements() -> Vec<WidgetPlacement> {
    vec![
        WidgetPlacement { kind: WidgetKind::Weather, enabled: true, size: WidgetSize::Medium, x: 36, y: 48 },
        WidgetPlacement { kind: WidgetKind::Calendar, enabled: true, size: WidgetSize::Small, x: 36, y: 236 },
        WidgetPlacement { kind: WidgetKind::Timer, enabled: false, size: WidgetSize::Small, x: 224, y: 236 },
        WidgetPlacement { kind: WidgetKind::Stocks, enabled: true, size: WidgetSize::Medium, x: 36, y: 424 },
        WidgetPlacement { kind: WidgetKind::WorldClocks, enabled: false, size: WidgetSize::Medium, x: 420, y: 48 },
        WidgetPlacement { kind: WidgetKind::Notes, enabled: false, size: WidgetSize::Small, x: 420, y: 236 },
        WidgetPlacement { kind: WidgetKind::Reminders, enabled: false, size: WidgetSize::Medium, x: 420, y: 424 },
        WidgetPlacement { kind: WidgetKind::Photos, enabled: false, size: WidgetSize::Small, x: 608, y: 236 },
        WidgetPlacement { kind: WidgetKind::SystemMonitor, enabled: false, size: WidgetSize::Medium, x: 420, y: 612 },
        WidgetPlacement { kind: WidgetKind::NowPlaying, enabled: false, size: WidgetSize::Medium, x: 36, y: 612 },
        WidgetPlacement { kind: WidgetKind::QuickLaunch, enabled: false, size: WidgetSize::Small, x: 608, y: 424 },
        WidgetPlacement { kind: WidgetKind::BatteryPower, enabled: false, size: WidgetSize::Medium, x: 420, y: 800 },
        WidgetPlacement { kind: WidgetKind::GamingHub, enabled: false, size: WidgetSize::Medium, x: 36, y: 800 },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryState {
    pub taskbar_was_hidden: bool,
    pub desktop_icons_were_hidden: bool,
    pub original_work_area: [i32; 4],
    #[serde(default)]
    pub original_monitor_work_areas: Vec<[i32; 4]>,
    #[serde(default)]
    pub original_taskbar_state: Option<u32>,
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("AetherInterface");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn recovery_path() -> PathBuf {
    app_data_dir().join("recovery.json")
}

pub fn wallpapers_dir() -> PathBuf {
    let dir = app_data_dir().join("wallpapers");
    let _ = fs::create_dir_all(&dir);
    dir
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&content) {
                for &kind in WidgetKind::all() {
                    if !cfg.widgets.iter().any(|w| w.kind == kind) {
                        if let Some(def) = default_widget_placements().into_iter().find(|d| d.kind == kind) {
                            cfg.widgets.push(def);
                        }
                    }
                }
                if !cfg.v42_glass_calibrated {
                    cfg.v42_glass_calibrated = true;
                    cfg.island_dodge_windows = true;
                    if cfg.glass_blur < 0.05 && cfg.glass_opacity < 0.05 {
                        cfg.glass_blur = 0.62;
                        cfg.glass_opacity = 0.22;
                    }
                    cfg.save();
                }
                return cfg;
            }
        }
        let mut cfg = fs::read_to_string(path.with_extension("json.bak")).ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok()).unwrap_or_default();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Some(recovered) = Self::recover_fields(&content, &cfg) { cfg = recovered; }
        }
        cfg
    }

    // Recover independently valid fields when a newer version contains an unknown enum.
    fn recover_fields(content: &str, base: &Self) -> Option<Self> {
        let input: serde_json::Value = serde_json::from_str(content).ok()?;
        let fields = input.as_object()?;
        let mut value = serde_json::to_value(base).ok()?;
        for (key, field) in fields {
            if value.get(key).is_none() { continue; }
            let mut candidate = value.clone();
            candidate[key] = field.clone();
            if serde_json::from_value::<Self>(candidate.clone()).is_ok() { value = candidate; }
        }
        serde_json::from_value(value).ok()
    }

    pub fn save(&self) {
        let path = config_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            // Preserve a valid previous configuration and retain damaged input for recovery.
            if let Ok(old) = fs::read_to_string(&path) {
                if serde_json::from_str::<AppConfig>(&old).is_ok() {
                    if fs::copy(&path, path.with_extension("json.bak")).is_err() {
                        return;
                    }
                } else {
                    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default().as_nanos();
                    if fs::copy(&path, path.with_extension(format!("json.corrupt-{stamp}"))).is_err() {
                        return;
                    }
                }
            }
            let tmp = path.with_extension("json.tmp");
            let result = (|| -> std::io::Result<()> {
                use std::io::Write;
                let mut file = fs::File::create(&tmp)?;
                file.write_all(json.as_bytes())?;
                file.sync_all()?;
                drop(file);
                fs::rename(tmp, path)
            })();
            if let Err(e) = result { crate::diagnostics::log(&format!("config save failed: {e}")); }
        }
    }

    pub fn accent_rgb(&self) -> [u8; 3] {
        self.accent_theme.rgb(self.wallpaper_accent_rgb)
    }

    pub fn is_light_mode(&self) -> bool {
        match self.appearance_mode {
            AppearanceMode::Light => true,
            AppearanceMode::Dark => self.dock_material == DockMaterial::FrostLight,
            AppearanceMode::Auto => {
                // Auto follows daytime (07:00..19:59 Light, 20:00..06:59 Dark)
                unsafe {
                    let st = windows::Win32::System::SystemInformation::GetLocalTime();
                    (7..20).contains(&st.wHour)
                }
            }
        }
    }

    pub fn display_temp(&self, celsius: f32) -> f32 {
        if self.use_fahrenheit {
            celsius * 9.0 / 5.0 + 32.0
        } else {
            celsius
        }
    }

    pub fn widget_placement(&self, kind: WidgetKind) -> WidgetPlacement {
        self.widgets
            .iter()
            .find(|w| w.kind == kind)
            .cloned()
            .unwrap_or(WidgetPlacement {
                kind,
                enabled: false,
                size: kind.default_size_variant(),
                x: 48,
                y: 48,
            })
    }

    pub fn widget_placement_mut(&mut self, kind: WidgetKind) -> &mut WidgetPlacement {
        if !self.widgets.iter().any(|w| w.kind == kind) {
            self.widgets.push(WidgetPlacement {
                kind,
                enabled: false,
                size: kind.default_size_variant(),
                x: 48,
                y: 48,
            });
        }
        self.widgets.iter_mut().find(|w| w.kind == kind).unwrap()
    }
}

impl RecoveryState {
    pub fn load() -> Option<Self> {
        let content = fs::read_to_string(recovery_path()).ok()?;
        serde_json::from_str(&content).ok()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let path = recovery_path();
            let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
            let result = fs::write(&tmp, json).and_then(|_| fs::rename(&tmp, &path));
            if let Err(e) = result {
                let _ = fs::remove_file(tmp);
                crate::diagnostics::log(&format!("recovery snapshot failed: {e}"));
            }
        }
    }

    pub fn clear() {
        let _ = fs::remove_file(recovery_path());
    }
}

pub fn tr<'a>(lang: Language, es: &'a str, en: &'a str) -> &'a str {
    match lang {
        Language::Es => es,
        Language::En => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_preserves_valid_fields_with_unknown_enum() {
        let base = AppConfig::default();
        let recovered = AppConfig::recover_fields(
            r#"{"language":"UnknownLanguage","note_text":"Keep this note"}"#,
            &base,
        ).unwrap();
        assert_eq!(recovered.note_text, "Keep this note");
        assert_eq!(serde_json::to_string(&recovered.language).unwrap(), serde_json::to_string(&base.language).unwrap());
        assert!(AppConfig::recover_fields("{truncated", &base).is_none());
    }

    #[test]
    fn config_roundtrip_and_temperature_units() {
        let mut cfg = AppConfig::default();
        assert!(!cfg.clipboard_history_enabled);
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(!legacy.clipboard_history_enabled);
        assert_eq!(WidgetKind::all().len(), 13);
        assert!(cfg.alttab_live_previews);
        assert!(!cfg.dock_follow_cursor);
        assert_eq!(cfg.lock_clock_style, LockClockStyle::LiquidGlass);
        assert!((cfg.display_temp(0.0) - 0.0).abs() < 1e-4);
        cfg.use_fahrenheit = true;
        assert!((cfg.display_temp(0.0) - 32.0).abs() < 1e-4);
        assert!((cfg.display_temp(100.0) - 212.0).abs() < 1e-4);

        // Partial legacy JSON deserializes cleanly using #[serde(default)]
        let partial = r#"{"weather_city":"Barcelona","hide_taskbar":true}"#;
        let parsed: AppConfig = serde_json::from_str(partial).unwrap();
        assert_eq!(parsed.weather_city, "Barcelona");
        assert!(parsed.hide_taskbar);
        assert!(parsed.alttab_live_previews);
        assert!(!parsed.dock_follow_cursor);
        assert_eq!(parsed.lock_clock_style, LockClockStyle::LiquidGlass);
        assert!((parsed.widget_opacity - 1.0).abs() < 1e-4);
        assert!(!parsed.widgets_locked);
    }

    #[test]
    fn accent_theme_and_widget_sizes() {
        assert_eq!(WidgetSize::Small.dimensions(), (176.0, 176.0));
        assert_eq!(WidgetSize::Medium.dimensions(), (364.0, 176.0));
        assert_eq!(WidgetSize::Large.dimensions(), (364.0, 364.0));
        assert_eq!(AccentTheme::MatchWallpaper.rgb([11, 22, 33]), [11, 22, 33]);
    }

    #[test]
    fn ios26_v2_defaults_and_styles_roundtrip() {
        let mut cfg = AppConfig::default();
        assert!(cfg.show_menu_bar);
        assert!(cfg.show_osd_hud);
        assert!(cfg.dock_hover_previews);

        cfg.widget_style = WidgetStyle::LiquidClear;
        cfg.show_menu_bar = false;
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.widget_style, WidgetStyle::LiquidClear);
        assert!(!back.show_menu_bar);
        assert!(back.show_osd_hud);
        assert!(back.dock_hover_previews);
        assert!(back.snap_zones_enabled);
        assert!((back.desktop_icon_scale - 1.0).abs() < 1e-4);
        assert!(!back.night_shift_enabled);
        assert!((back.night_shift_strength - 0.45).abs() < 1e-4);
    }

    #[test]
    fn widget_placement_lookup_and_mutation() {
        let mut cfg = AppConfig::default();
        let initial = cfg.widget_placement(WidgetKind::GamingHub);
        assert_eq!(initial.kind, WidgetKind::GamingHub);
        let p = cfg.widget_placement_mut(WidgetKind::GamingHub);
        p.enabled = true;
        p.size = WidgetSize::Large;
        assert!(cfg.widget_placement(WidgetKind::GamingHub).enabled);
        assert_eq!(cfg.widget_placement(WidgetKind::GamingHub).size, WidgetSize::Large);
    }

    #[test]
    fn night_shift_config_roundtrip() {
        let mut cfg = AppConfig::default();
        cfg.night_shift_enabled = true;
        cfg.night_shift_strength = 0.65;
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert!(back.night_shift_enabled);
        assert!((back.night_shift_strength - 0.65).abs() < 1e-4);
    }

    #[test]
    fn hot_corner_action_cycles_all_ten_variants_and_roundtrips() {
        let mut a = HotCornerAction::None;
        for _ in 0..HotCornerAction::all().len() {
            assert!(!a.label(Language::Es).is_empty());
            assert!(!a.label(Language::En).is_empty());
            a = a.next();
        }
        assert_eq!(a, HotCornerAction::None);

        let mut cfg = AppConfig::default();
        cfg.hot_corner_tl = HotCornerAction::LockScreen;
        cfg.hot_corner_br = HotCornerAction::NightShift;
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.hot_corner_tl, HotCornerAction::LockScreen);
        assert_eq!(back.hot_corner_br, HotCornerAction::NightShift);
    }

    #[test]
    fn launchpad_favorites_and_pinned_clips_roundtrip_in_json() {
        let mut c = AppConfig::default();
        c.launchpad_favorites = vec!["Spotify".into(), "Discord".into()];
        c.pinned_clips = vec!["https://example.com".into()];
        let json = serde_json::to_string(&c).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.launchpad_favorites, vec!["Spotify", "Discord"]);
        assert_eq!(back.pinned_clips, vec!["https://example.com"]);
    }

    #[test]
    fn dock_materials_and_accent_themes_return_valid_rgb() {
        for &th in AccentTheme::all() {
            let mut c = AppConfig::default();
            c.accent_theme = th;
            let [r, g, b] = c.accent_rgb();
            assert!(r > 0 || g > 0 || b > 0);
        }
    }

    #[test]
    fn default_widget_placements_include_all_13_unique_kinds() {
        let defs = default_widget_placements();
        assert_eq!(defs.len(), 13);
        let mut seen = std::collections::HashSet::new();
        for w in defs {
            assert!(seen.insert(w.kind));
        }
    }

    #[test]
    fn tr_returns_non_empty_strings_for_both_languages() {
        assert_eq!(tr(Language::Es, "Hola", "Hello"), "Hola");
        assert_eq!(tr(Language::En, "Hola", "Hello"), "Hello");
    }

    #[test]
    fn widget_size_dimensions_increase_monotonically_small_medium_large() {
        let (sw, sh) = WidgetSize::Small.dimensions();
        let (mw, mh) = WidgetSize::Medium.dimensions();
        let (lw, lh) = WidgetSize::Large.dimensions();
        assert!(sw < mw && mw <= lw);
        assert!(sh <= mh && mh < lh);
    }

    #[test]
    fn default_config_preserves_zero_regression_safety_defaults() {
        let cfg = AppConfig::default();
        assert!(cfg.show_dock && cfg.show_island && cfg.show_widgets);
        assert!(cfg.cursor_scale >= 0.60 && cfg.cursor_scale <= 1.35);
        assert!(cfg.night_shift_strength >= 0.0 && cfg.night_shift_strength <= 1.0);
        assert!(cfg.widget_opacity >= 0.40 && cfg.widget_opacity <= 1.0);
        assert!(!cfg.world_clocks.is_empty());
    }

    #[test]
    fn display_temp_converts_freezing_and_boiling_points_accurately() {
        let mut cfg = AppConfig::default();
        cfg.use_fahrenheit = false;
        assert!((cfg.display_temp(0.0) - 0.0).abs() < 1e-4);
        cfg.use_fahrenheit = true;
        assert!((cfg.display_temp(0.0) - 32.0).abs() < 1e-4);
        assert!((cfg.display_temp(100.0) - 212.0).abs() < 1e-4);
    }

    #[test]
    fn widget_kind_all_have_valid_default_sizes_and_unique_variants() {
        let mut seen = std::collections::HashSet::new();
        for &k in WidgetKind::all() {
            let (w, h) = k.default_size_variant().dimensions();
            assert!(w >= 160.0 && h >= 160.0);
            assert!(seen.insert(k));
        }
        assert_eq!(seen.len(), 13);
    }

    #[test]
    fn v4_liquid_glass_and_icon_styles_roundtrip_cleanly() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.icon_style, IconStyle::Transparent);
        assert_eq!(cfg.appearance_mode, AppearanceMode::Dark);
        assert!(cfg.glass_blur > 0.4 && cfg.glass_blur <= 1.0);
        assert!(cfg.glass_opacity >= 0.0 && cfg.glass_opacity <= 0.5);
        assert!(cfg.dock_show_launchpad);
        for &m in AppearanceMode::all() {
            assert!(!m.label(Language::Es).is_empty());
            assert!(!m.label(Language::En).is_empty());
        }
        for &s in IconStyle::all() {
            assert!(!s.label(Language::Es).is_empty());
            assert!(!s.label(Language::En).is_empty());
        }
        cfg.appearance_mode = AppearanceMode::Light;
        cfg.icon_style = IconStyle::Tinted;
        cfg.glass_blur = 0.85;
        cfg.glass_opacity = 0.42;
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.appearance_mode, AppearanceMode::Light);
        assert_eq!(back.icon_style, IconStyle::Tinted);
        assert!((back.glass_blur - 0.85).abs() < 1e-4);
        assert!((back.glass_opacity - 0.42).abs() < 1e-4);
    }

    #[test]
    fn recovery_state_deserializes_legacy_json_without_monitor_list() {
        let legacy = r#"{"taskbar_was_hidden":true,"desktop_icons_were_hidden":false,"original_work_area":[0,0,1920,1040]}"#;
        let parsed: RecoveryState = serde_json::from_str(legacy).unwrap();
        assert!(parsed.taskbar_was_hidden);
        assert_eq!(parsed.original_work_area, [0, 0, 1920, 1040]);
        assert!(parsed.original_monitor_work_areas.is_empty());
        assert!(parsed.original_taskbar_state.is_none());
    }
}
