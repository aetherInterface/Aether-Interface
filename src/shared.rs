use std::time::{Duration, Instant};

use crate::config::WidgetKind;
use crate::net_data::{StockQuote, WeatherData};

/// Shared countdown timer synced 1:1 between the Dynamic Island and the Timer Desktop Widget.
#[derive(Debug, Clone)]
pub struct SharedTimer {
    pub total_secs: u64,
    pub remaining_secs: f64,
    pub running: bool,
    pub last_tick: Instant,
    pub finished_flash_until: Option<Instant>,
    pub completed_sessions: u32,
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

    pub fn start_seconds(&mut self, secs: u64) {
        self.total_secs = secs.max(5);
        self.remaining_secs = self.total_secs as f64;
        self.running = true;
        self.last_tick = Instant::now();
        self.finished_flash_until = None;
    }

    pub fn toggle_pause(&mut self) {
        if self.remaining_secs <= 0.01 {
            self.start_minutes(25);
            return;
        }
        self.running = !self.running;
        self.last_tick = Instant::now();
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.remaining_secs = 0.0;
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

    /// Advances timer; returns true if the timer just reached 0.
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        if !self.running {
            self.last_tick = now;
            return false;
        }
        let dt = now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;
        if self.remaining_secs > 0.0 {
            self.remaining_secs = (self.remaining_secs - dt).max(0.0);
            if self.remaining_secs <= 0.0 {
                self.running = false;
                self.completed_sessions = self.completed_sessions.saturating_add(1);
                self.finished_flash_until = Some(now + Duration::from_secs(5));
                return true;
            }
        }
        false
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
    OpenSettings,
    OpenSettingsTab(u8),
    OpenSpotlight,
    OpenSpotlightClipboard,
    ToggleControlCenter,
    OpenPowerDialog,
    PowerSleep,
    PowerRestart,
    PowerShutdown,
    ToggleDoNotDisturb,
    ToggleGameModeWinLock,
    ExecuteSiriText(String),
    RecordLaunchpadRecent(String),
    ApplyQuickProfile(u8),
    StartColorPicker,
    ToggleKeepAwake,
    SnapWindow(u8),
    ToggleDownloadsStack(i32),
    ToggleTaskbar,
    ToggleDesktopIcons,
    ToggleMacosCursor,
    ApplyMacosCursorScale,
    ToggleMacDesktopIcons,
    SyncDesktopIcons,
    ArrangeDesktopIcons,
    PinDesktopAppToDock {
        name: String,
        target_path: String,
        args: String,
    },
    ToggleWidgets,
    ToggleIsland,
    ToggleDock,
    RefreshDockIcons,
    RefreshNetData,
    SyncWidgetsVisibility,
    ApplyConfigChanges,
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
    OpenTrash,
    EmptyTrash,
    OpenConfigFolder,
    ExportConfig,
    ImportConfig,
    CopyDiagnostics,
    CheckForUpdates { silent: bool },
    DownloadAndInstallUpdate,
    QuitAndRestore,
}

#[derive(Debug, Clone)]
pub struct SharedNetState {
    pub weather: WeatherData,
    pub stocks: Vec<StockQuote>,
}

impl Default for SharedNetState {
    fn default() -> Self {
        Self {
            weather: WeatherData::default(),
            stocks: Vec::new(),
        }
    }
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
}
