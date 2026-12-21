use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    Es,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
pub enum DockMaterial {
    LiquidGlass,
    Obsidian,
    FrostLight,
}

impl Default for DockMaterial {
    fn default() -> Self {
        DockMaterial::LiquidGlass
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentTheme {
    AppleBlue,
    SequoiaPurple,
    Emerald,
    SolarAmber,
    Rose,
    MatchWallpaper,
}

impl Default for AccentTheme {
    fn default() -> Self {
        AccentTheme::AppleBlue
    }
}

impl AccentTheme {
    pub fn all() -> &'static [AccentTheme] {
        &[
            AccentTheme::AppleBlue,
            AccentTheme::SequoiaPurple,
            AccentTheme::Emerald,
            AccentTheme::SolarAmber,
            AccentTheme::Rose,
            AccentTheme::MatchWallpaper,
        ]
    }

    pub fn rgb(&self, wallpaper_accent: [u8; 3]) -> [u8; 3] {
        match self {
            AccentTheme::AppleBlue => [10, 132, 255],
            AccentTheme::SequoiaPurple => [162, 89, 255],
            AccentTheme::Emerald => [48, 209, 88],
            AccentTheme::SolarAmber => [255, 159, 10],
            AccentTheme::Rose => [255, 55, 95],
            AccentTheme::MatchWallpaper => wallpaper_accent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WidgetStyle {
    Glass,
    Dark,
    Light,
}

/// iOS 26 / 27 Lock Screen Clock Styles
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockClockStyle {
    LiquidGlass,
    Classic,
    Rounded,
    Editorial,
}

impl Default for LockClockStyle {
    fn default() -> Self {
        LockClockStyle::LiquidGlass
    }
}

impl LockClockStyle {
    #[allow(dead_code)]
    pub fn all() -> &'static [LockClockStyle] {
        &[
            LockClockStyle::LiquidGlass,
            LockClockStyle::Classic,
            LockClockStyle::Rounded,
            LockClockStyle::Editorial,
        ]
    }
}

/// Authentic iPhone iOS 18 Widget Sizes: Small (1x1), Medium (2x1), Large (2x2)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WidgetSize {
    Small,
    Medium,
    Large,
}

impl Default for WidgetSize {
    fn default() -> Self {
        WidgetSize::Small
    }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub language: Language,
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
    pub dnd_enabled: bool,
    pub iphone_lock_screen: bool,
    pub lock_clock_style: LockClockStyle,
    pub lock_idle_minutes: u32,
    pub siri_enabled: bool,
    pub siri_wake_word: bool,
    pub siri_sensitivity: u8,
    pub siri_voice_reply: bool,
    pub recent_launchpad_apps: Vec<String>,
    pub desktop_icon_positions: HashMap<String, [i32; 2]>,
    pub start_with_windows: bool,
    pub hot_corners_enabled: bool,
    pub auto_check_updates: bool,
    pub update_feed_url: String,

    // Dock
    pub show_dock: bool,
    pub dock_icon_size: f32,
    pub dock_magnification: f32,
    pub dock_dodge_windows: bool,
    pub dock_auto_hide_fullscreen: bool,
    pub dock_always_auto_hide: bool,
    pub dock_follow_cursor: bool,
    pub dock_sync_taskbar_pins: bool,
    pub dock_show_spotlight: bool,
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
    pub island_expand_on_hover: bool,
    pub island_show_charging_alerts: bool,
    pub island_scroll_volume: bool,
    pub island_top_margin: i32,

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
            show_tray_capsule: true,
            dnd_enabled: false,
            iphone_lock_screen: true,
            lock_clock_style: LockClockStyle::LiquidGlass,
            lock_idle_minutes: 0,
            siri_enabled: true,
            siri_wake_word: true,
            siri_sensitivity: 1,
            siri_voice_reply: true,
            recent_launchpad_apps: Vec::new(),
            desktop_icon_positions: HashMap::new(),
            start_with_windows: false,
            hot_corners_enabled: false,
            auto_check_updates: true,
            update_feed_url: crate::updater::DEFAULT_UPDATE_FEED_URL.to_string(),

            show_dock: true,
            dock_icon_size: 48.0,
            dock_magnification: 1.50,
            dock_dodge_windows: true,
            dock_auto_hide_fullscreen: true,
            dock_always_auto_hide: false,
            dock_follow_cursor: true,
            dock_sync_taskbar_pins: true,
            dock_show_spotlight: true,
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
            island_expand_on_hover: false,
            island_show_charging_alerts: true,
            island_scroll_volume: true,
            island_top_margin: 10,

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
        WidgetPlacement { kind: WidgetKind::Weather, enabled: true, size: WidgetSize::Medium, x: 36, y: 36 },
        WidgetPlacement { kind: WidgetKind::Calendar, enabled: true, size: WidgetSize::Small, x: 36, y: 224 },
        WidgetPlacement { kind: WidgetKind::Timer, enabled: false, size: WidgetSize::Small, x: 224, y: 224 },
        WidgetPlacement { kind: WidgetKind::Stocks, enabled: true, size: WidgetSize::Medium, x: 36, y: 412 },
        WidgetPlacement { kind: WidgetKind::WorldClocks, enabled: false, size: WidgetSize::Medium, x: 420, y: 36 },
        WidgetPlacement { kind: WidgetKind::Notes, enabled: false, size: WidgetSize::Small, x: 420, y: 224 },
        WidgetPlacement { kind: WidgetKind::Reminders, enabled: false, size: WidgetSize::Medium, x: 420, y: 412 },
        WidgetPlacement { kind: WidgetKind::Photos, enabled: false, size: WidgetSize::Small, x: 608, y: 224 },
        WidgetPlacement { kind: WidgetKind::SystemMonitor, enabled: false, size: WidgetSize::Medium, x: 420, y: 600 },
        WidgetPlacement { kind: WidgetKind::NowPlaying, enabled: false, size: WidgetSize::Medium, x: 36, y: 600 },
        WidgetPlacement { kind: WidgetKind::QuickLaunch, enabled: false, size: WidgetSize::Small, x: 608, y: 412 },
        WidgetPlacement { kind: WidgetKind::BatteryPower, enabled: false, size: WidgetSize::Medium, x: 420, y: 788 },
        WidgetPlacement { kind: WidgetKind::GamingHub, enabled: false, size: WidgetSize::Medium, x: 36, y: 788 },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryState {
    pub taskbar_was_hidden: bool,
    pub desktop_icons_were_hidden: bool,
    pub original_work_area: [i32; 4],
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
                return cfg;
            }
        }
        let cfg = Self::default();
        cfg.save();
        cfg
    }

    pub fn save(&self) {
        let path = config_path();
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn accent_rgb(&self) -> [u8; 3] {
        self.accent_theme.rgb(self.wallpaper_accent_rgb)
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
            let _ = fs::write(recovery_path(), json);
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
    fn config_roundtrip_and_temperature_units() {
        let mut cfg = AppConfig::default();
        assert_eq!(WidgetKind::all().len(), 13);
        assert_eq!(LockClockStyle::all().len(), 4);
        assert!(cfg.alttab_live_previews);
        assert!(cfg.dock_follow_cursor);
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
        assert!(parsed.dock_follow_cursor);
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
}
