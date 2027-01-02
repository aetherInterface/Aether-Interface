use std::time::{Duration, Instant};

use crate::config::{tr, Language, WidgetKind};
use crate::net_data::{StockQuote, WeatherData};

/// Native Windows Power Scheme selector synced across Widgets, Control Center & Siri 4.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerPlan {
    PowerSaver,
    Balanced,
    HighPerformance,
}

impl PowerPlan {
    pub fn guid(self) -> &'static str {
        match self {
            PowerPlan::PowerSaver => "a1841308-3541-4fab-bc81-f71556f20b4a",
            PowerPlan::Balanced => "381b4222-f694-41f0-9685-ff5bb260df2e",
            PowerPlan::HighPerformance => "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match self {
            PowerPlan::PowerSaver => tr(lang, "Ahorro de energía", "Power Saver"),
            PowerPlan::Balanced => tr(lang, "Equilibrado", "Balanced"),
            PowerPlan::HighPerformance => tr(lang, "Alto rendimiento", "High Performance"),
        }
    }

    pub fn short_label(self, lang: Language) -> &'static str {
        match self {
            PowerPlan::PowerSaver => tr(lang, "Ahorro", "Saver"),
            PowerPlan::Balanced => tr(lang, "Equilibrado", "Balanced"),
            PowerPlan::HighPerformance => tr(lang, "Alto Rend.", "High Perf"),
        }
    }

    pub fn next(self) -> Self {
        match self {
            PowerPlan::PowerSaver => PowerPlan::Balanced,
            PowerPlan::Balanced => PowerPlan::HighPerformance,
            PowerPlan::HighPerformance => PowerPlan::PowerSaver,
        }
    }

    pub fn accent_rgb(self) -> [u8; 3] {
        match self {
            PowerPlan::PowerSaver => [48, 209, 88],
            PowerPlan::Balanced => [56, 189, 248],
            PowerPlan::HighPerformance => [255, 159, 10],
        }
    }
}

/// Shared countdown timer & precision stopwatch synced 1:1 between the Dynamic Island and Desktop Widgets.
#[derive(Debug, Clone)]
pub struct SharedTimer {
    pub total_secs: u64,
    pub remaining_secs: f64,
    pub running: bool,
    pub last_tick: Instant,
    pub finished_flash_until: Option<Instant>,
    pub completed_sessions: u32,
    pub pomodoro_auto_cycle: bool,
    pub pomodoro_is_break: bool,
    pub stopwatch_mode: bool,
    pub sw_running: bool,
    pub sw_elapsed_secs: f64,
    pub sw_laps: Vec<f64>,
}

impl Default for SharedTimer {
    fn default() -> Self {
        Self {
            total_secs: 25 * 60,
            remaining_secs: 0.0,
            running: false,
            last_tick: Instant::now(),
            finished_flash_until: None,
            completed_sessions: 0,
            pomodoro_auto_cycle: false,
            pomodoro_is_break: false,
            stopwatch_mode: false,
            sw_running: false,
            sw_elapsed_secs: 0.0,
            sw_laps: Vec::new(),
        }
    }
}

impl SharedTimer {
    pub fn is_active(&self) -> bool {
        self.running || self.remaining_secs > 0.01
    }

    pub fn start_minutes(&mut self, mins: u64) {
        self.start_seconds(mins * 60);
    }

    pub fn start_pomodoro_cycle(&mut self) {
        self.start_seconds(25 * 60);
        self.pomodoro_auto_cycle = true;
        self.pomodoro_is_break = false;
    }

    pub fn start_seconds(&mut self, secs: u64) {
        self.total_secs = secs.max(5);
        self.remaining_secs = self.total_secs as f64;
        self.running = true;
        self.pomodoro_auto_cycle = false;
        self.pomodoro_is_break = false;
        self.last_tick = Instant::now();
        self.finished_flash_until = None;
    }

    pub fn toggle_pause(&mut self) {
        if self.remaining_secs <= 0.01 {
            self.start_pomodoro_cycle();
            return;
        }
        self.running = !self.running;
        self.last_tick = Instant::now();
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.remaining_secs = 0.0;
        self.pomodoro_auto_cycle = false;
        self.pomodoro_is_break = false;
        self.finished_flash_until = None;
    }

    pub fn adjust_seconds(&mut self, delta: i64) {
        let base = if self.remaining_secs <= 0.01 {
            self.total_secs as f64
        } else {
            self.remaining_secs
        };
        let next = (base + delta as f64).clamp(10.0, 99.0 * 60.0);
        self.remaining_secs = next;
        if next as u64 > self.total_secs {
            self.total_secs = next as u64;
        }
        self.last_tick = Instant::now();
    }

    /// Advances countdown timer and/or stopwatch; returns true if the countdown timer just reached 0.
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f64().clamp(0.0, 2.0);
        self.last_tick = now;

        if self.sw_running {
            self.sw_elapsed_secs = (self.sw_elapsed_secs + dt).min(359_999.9);
        }

        if !self.running {
            return false;
        }
        if self.remaining_secs > 0.0 {
            self.remaining_secs = (self.remaining_secs - dt).max(0.0);
            if self.remaining_secs <= 0.0 {
                self.finished_flash_until = Some(now + Duration::from_secs(5));
                if self.pomodoro_auto_cycle {
                    if !self.pomodoro_is_break {
                        self.completed_sessions = self.completed_sessions.saturating_add(1);
                        self.pomodoro_is_break = true;
                        let break_mins = if self.completed_sessions.is_multiple_of(4) { 15 } else { 5 };
                        self.total_secs = break_mins * 60;
                        self.remaining_secs = self.total_secs as f64;
                        self.running = true;
                    } else {
                        self.pomodoro_is_break = false;
                        self.pomodoro_auto_cycle = false;
                        self.running = false;
                    }
                } else {
                    self.running = false;
                    self.completed_sessions = self.completed_sessions.saturating_add(1);
                }
                return true;
            }
        }
        false
    }

    pub fn sw_is_active(&self) -> bool {
        self.sw_running || self.sw_elapsed_secs > 0.01
    }

    pub fn sw_toggle(&mut self) {
        self.sw_running = !self.sw_running;
        self.last_tick = Instant::now();
    }

    pub fn sw_start(&mut self) {
        self.stopwatch_mode = true;
        self.sw_running = true;
        self.last_tick = Instant::now();
    }

    pub fn sw_stop(&mut self) {
        self.sw_running = false;
        self.last_tick = Instant::now();
    }

    pub fn sw_reset(&mut self) {
        self.sw_running = false;
        self.sw_elapsed_secs = 0.0;
        self.sw_laps.clear();
        self.last_tick = Instant::now();
    }

    pub fn sw_record_lap(&mut self) {
        if self.sw_elapsed_secs <= 0.01 {
            return;
        }
        self.sw_laps.insert(0, self.sw_elapsed_secs);
        if self.sw_laps.len() > 8 {
            self.sw_laps.truncate(8);
        }
    }

    pub fn formatted_stopwatch(&self) -> String {
        Self::format_stopwatch_secs(self.sw_elapsed_secs)
    }

    pub fn format_stopwatch_secs(secs: f64) -> String {
        let clamped = secs.max(0.0);
        let total_tenths = (clamped * 10.0).floor() as u64;
        let tenths = total_tenths % 10;
        let total_s = total_tenths / 10;
        let s = total_s % 60;
        let m = (total_s / 60) % 60;
        let h = total_s / 3600;
        if h > 0 {
            format!("{}:{:02}:{:02}", h, m, s)
        } else {
            format!("{:02}:{:02}.{}", m, s, tenths)
        }
    }

    pub fn progress(&self) -> f32 {
        if self.total_secs == 0 {
            return 0.0;
        }
        (self.remaining_secs / self.total_secs as f64).clamp(0.0, 1.0) as f32
    }

    pub fn formatted_mm_ss(&self) -> String {
        let secs = self.remaining_secs.ceil() as u64;
        let m = secs / 60;
        let s = secs % 60;
        format!("{:02}:{:02}", m, s)
    }
}

/// High-level actions sent from Dock / Island / Widgets / Settings to the App Coordinator.
#[derive(Debug, Clone)]
pub enum AppAction {
    OpenFinder,
    OpenLaunchpad,
    OpenSettings,
    OpenSettingsTab(u8),
    SetAppearanceMode(crate::config::AppearanceMode),
    ToggleSystemDarkMode,
    ApplyLiquidGlassStyle,
    OpenSpotlight,
    OpenSpotlightClipboard,
    ToggleControlCenter,
    ToggleTrayPopover,
    ToggleMissionControl,
    SetPowerPlan(PowerPlan),
    ResetAllDefaults,
    OpenPowerDialog,
    PowerSleep,
    PowerRestart,
    PowerShutdown,
    ToggleDoNotDisturb,
    ToggleNightShift,
    ToggleTempUnit,
    ApplyNightShiftStrength,
    ToggleGameModeWinLock,
    ExecuteSiriText(String),
    RecordLaunchpadRecent(String),
    ApplyQuickProfile(u8),
    StartColorPicker,
    ToggleKeepAwake,
    SnapWindow(u8),
    MoveWindowToMonitor(i32),
    OpenIslandTab(u8),
    ToggleMicMute,
    ToggleDownloadsStack(i32),
    ToggleTaskbar,
    ToggleDesktopIcons,
    ToggleMacosCursor,
    ApplyMacosCursorScale,
    ToggleMacDesktopIcons,
    SyncDesktopIcons,
    ArrangeDesktopIcons,
    SetDesktopIconScale(f32),
    OpenQuickLook(String),
    PinDesktopAppToDock {
        name: String,
        target_path: String,
        args: String,
    },
    ToggleWidgets,
    ToggleIsland,
    ToggleExpandIsland,
    ToggleDock,
    RefreshDockIcons,
    RefreshNetData,
    SyncWidgetsVisibility,
    ApplyConfigChanges,
    PreviewDockLayout,
    PreviewIslandLayout,
    ApplyWallpaperPreset(usize),
    ImportCustomWallpaper,
    PickPhotoWidgetImage,
    StartQuickTimer(u64),
    OpenWidgetEditor(WidgetKind),
    ApplyWidgetLayoutPreset(usize),
    ResetWidgetPositions,
    ShowIslandToast(String, [u8; 3]),
    MediaCommand(u8),
    SetMasterVolumePct(u8),
    LockPc,
    TriggerSiri,
    CancelSiri,
    SyncSiriConfig,
    Screenshot,
    CaptureStudioScreenshot,
    OpenTrash,
    EmptyTrash,
    ExportConfig,
    ImportConfig,
    CopyDiagnostics,
    ToggleReduceMotion,
    ToggleGpuCompositor,
    TogglePerfHud,
    CheckForUpdates { silent: bool },
    DownloadAndInstallUpdate,
    QuitAndRestore,
}

#[derive(Debug, Clone)]
#[derive(Default)]
pub struct SharedNetState {
    pub weather: WeatherData,
    pub stocks: Vec<StockQuote>,
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_timer_lifecycle_and_pomodoro_count() {
        let mut t = SharedTimer::default();
        assert!(!t.is_active());
        t.start_minutes(5);
        assert!(t.is_active());
        assert!(t.running);
        assert_eq!(t.formatted_mm_ss(), "05:00");
        t.adjust_seconds(60);
        assert_eq!(t.formatted_mm_ss(), "06:00");
        t.toggle_pause();
        assert!(!t.running);
        assert!(t.is_active());
        // Simulate finishing countdown
        t.running = true;
        t.remaining_secs = 0.001;
        t.last_tick = Instant::now() - Duration::from_secs(2);
        assert!(t.tick());
        assert_eq!(t.completed_sessions, 1);
        assert!(!t.running);
        t.reset();
        assert!(!t.is_active());
    }

    #[test]
    fn shared_stopwatch_laps_and_formatting() {
        let mut t = SharedTimer::default();
        assert!(!t.sw_is_active());
        assert_eq!(SharedTimer::format_stopwatch_secs(0.0), "00:00.0");
        assert_eq!(SharedTimer::format_stopwatch_secs(65.47), "01:05.4");
        assert_eq!(SharedTimer::format_stopwatch_secs(3661.2), "1:01:01");

        t.sw_start();
        assert!(t.stopwatch_mode);
        assert!(t.sw_running);
        t.sw_elapsed_secs = 12.34;
        t.sw_record_lap();
        t.sw_elapsed_secs = 28.91;
        t.sw_record_lap();
        assert_eq!(t.sw_laps.len(), 2);
        assert!((t.sw_laps[0] - 28.91).abs() < 0.001);
        assert_eq!(t.formatted_stopwatch(), "00:28.9");

        t.sw_stop();
        assert!(!t.sw_running);
        assert!(t.sw_is_active());
        t.sw_reset();
        assert!(!t.sw_is_active());
        assert!(t.sw_laps.is_empty());
    }

    #[test]
    fn countdown_and_stopwatch_tick_independently_without_interference() {
        let mut t = SharedTimer::default();
        t.start_seconds(120);
        t.sw_start();
        t.last_tick = Instant::now() - Duration::from_millis(500);
        assert!(!t.tick());
        assert!(t.remaining_secs < 119.7 && t.remaining_secs > 118.5);
        assert!(t.sw_elapsed_secs >= 0.45 && t.sw_elapsed_secs < 1.5);
    }

    #[test]
    fn shared_timer_adjust_clamps_non_negative_and_sw_laps_bounded() {
        let mut t = SharedTimer::default();
        t.start_seconds(30);
        t.adjust_seconds(-120);
        assert!(t.remaining_secs >= 0.0);
        t.sw_start();
        for i in 1..=25 {
            t.sw_elapsed_secs = i as f64 * 1.5;
            t.sw_record_lap();
        }
        assert!(t.sw_laps.len() <= 16, "Laps should be bounded to avoid unbounded growth: {}", t.sw_laps.len());
    }

    #[test]
    fn power_plan_cycles_and_exposes_valid_windows_guids() {
        let mut p = PowerPlan::PowerSaver;
        assert_eq!(p.guid().len(), 36);
        assert!(!p.label(Language::Es).is_empty());
        assert!(!p.short_label(Language::En).is_empty());
        p = p.next();
        assert_eq!(p, PowerPlan::Balanced);
        assert_eq!(p.guid().len(), 36);
        p = p.next();
        assert_eq!(p, PowerPlan::HighPerformance);
        assert_eq!(p.guid().len(), 36);
        assert_eq!(p.next(), PowerPlan::PowerSaver);
    }

    #[test]
    fn pomodoro_auto_cycle_transitions_to_short_and_long_break() {
        let mut t = SharedTimer::default();
        t.start_pomodoro_cycle();
        assert!(t.pomodoro_auto_cycle && !t.pomodoro_is_break);
        t.remaining_secs = 0.001;
        t.last_tick = Instant::now() - Duration::from_secs(1);
        assert!(t.tick());
        assert_eq!(t.completed_sessions, 1);
        assert!(t.pomodoro_is_break && t.running);
        assert_eq!(t.total_secs, 5 * 60);

        // 4th completed focus session triggers 15-minute long break!
        t.completed_sessions = 3;
        t.pomodoro_is_break = false;
        t.remaining_secs = 0.001;
        t.last_tick = Instant::now() - Duration::from_secs(1);
        assert!(t.tick());
        assert_eq!(t.completed_sessions, 4);
        assert!(t.pomodoro_is_break && t.total_secs == 15 * 60);

        // Completing break ends cycle cleanly
        t.remaining_secs = 0.001;
        t.last_tick = Instant::now() - Duration::from_secs(1);
        assert!(t.tick());
        assert!(!t.running && !t.pomodoro_is_break && !t.pomodoro_auto_cycle);
    }

    #[test]
    fn shared_timer_progress_and_mm_ss_handle_zero_and_overrun() {
        let mut t = SharedTimer::default();
        t.total_secs = 0;
        assert_eq!(t.progress(), 0.0);
        t.start_seconds(65);
        assert_eq!(t.formatted_mm_ss(), "01:05");
        assert!((t.progress() - 1.0).abs() < 0.01);
        t.reset();
        assert!(!t.is_active());
        assert_eq!(t.formatted_mm_ss(), "00:00");
    }

    #[test]
    fn shared_timer_stopwatch_ignores_zero_elapsed_lap() {
        let mut t = SharedTimer::default();
        t.sw_record_lap();
        assert!(t.sw_laps.is_empty());
    }
}
