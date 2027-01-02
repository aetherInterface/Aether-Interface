//! Background Shell Worker — offloads all periodic Win32 shell enumeration (`EnumWindows`,
//! `OpenProcess`, `QueryFullProcessImageNameW`, `IShellLinkW`, and `SHQueryRecycleBinW`) off the
//! 240 Hz UI thread so rendering and input never hitch on OS window/process queries.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

use crate::config::AppConfig;
use crate::shell::{
    collect_dock_apps, foreground_top_bar_info, get_active_monitor_rect,
    is_foreground_true_fullscreen, is_monitor_true_fullscreen, query_recycle_bin_items,
    should_dock_auto_hide_on_monitor, AppEntry,
};

const FAST_POLL_INTERVAL: Duration = Duration::from_millis(300);
const DOCK_POLL_INTERVAL: Duration = Duration::from_millis(1500);
const TRASH_POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct ShellWorkerConfig {
    pub own_pid: u32,
    pub dock_monitor: RECT,
    pub dock_zone_top_px: i32,
    pub dock_dodge_windows: bool,
    pub dock_auto_hide_fullscreen: bool,
    pub bar_height_px: i32,
    pub secondary_monitors: Vec<RECT>,
    pub poll_trash: bool,
    pub app_cfg: AppConfig,
}

#[derive(Debug, Clone)]
pub struct ShellSnapshot {
    pub fast_gen: u64,
    pub dock_gen: u64,
    pub trash_gen: u64,
    pub is_primary_fullscreen: bool,
    pub fullscreen_monitors: Vec<RECT>,
    pub should_dodge_dock: bool,
    pub active_app_name: String,
    pub overlap_top_bar: bool,
    pub active_monitor: RECT,
    pub dock_entries: Vec<AppEntry>,
    pub trash_items: u64,
    #[allow(dead_code)]
    pub last_poll_us: u64,
}

impl ShellSnapshot {
    pub fn initial(primary_mon: RECT) -> Self {
        Self {
            fast_gen: 0,
            dock_gen: 0,
            trash_gen: 0,
            is_primary_fullscreen: false,
            fullscreen_monitors: Vec::new(),
            should_dodge_dock: false,
            active_app_name: "Escritorio".to_string(),
            overlap_top_bar: false,
            active_monitor: primary_mon,
            dock_entries: Vec::new(),
            trash_items: 0,
            last_poll_us: 0,
        }
    }
}

#[derive(Default)]
struct WakeFlags {
    fast: bool,
    dock: bool,
    trash: bool,
}

pub struct ShellWorker {
    shared_cfg: Arc<Mutex<ShellWorkerConfig>>,
    snapshot: Arc<Mutex<ShellSnapshot>>,
    stop: Arc<AtomicBool>,
    wake: Arc<(Mutex<WakeFlags>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl ShellWorker {
    pub fn start(initial_cfg: ShellWorkerConfig) -> Self {
        let initial_snap = ShellSnapshot::initial(initial_cfg.dock_monitor);
        let shared_cfg = Arc::new(Mutex::new(initial_cfg));
        let snapshot = Arc::new(Mutex::new(initial_snap));
        let stop = Arc::new(AtomicBool::new(false));
        let wake = Arc::new((
            Mutex::new(WakeFlags {
                fast: true,
                dock: true,
                trash: true,
            }),
            Condvar::new(),
        ));

        let cfg_t = Arc::clone(&shared_cfg);
        let snap_t = Arc::clone(&snapshot);
        let stop_t = Arc::clone(&stop);
        let wake_t = Arc::clone(&wake);

        let thread = thread::Builder::new()
            .name("aether-shell-worker".to_string())
            .spawn(move || {
                worker_loop(cfg_t, snap_t, stop_t, wake_t);
            })
            .ok();

        Self {
            shared_cfg,
            snapshot,
            stop,
            wake,
            thread,
        }
    }

    /// Non-blocking snapshot fetch for the 240 Hz UI thread. Never stalls waiting on Win32 I/O.
    pub fn try_snapshot(&self) -> Option<ShellSnapshot> {
        self.snapshot.try_lock().ok().map(|g| g.clone())
    }

    /// Updates polling parameters from the UI thread without blocking on any Win32 work.
    pub fn update_config(&self, next: ShellWorkerConfig, force_dock: bool) {
        if let Ok(mut guard) = self.shared_cfg.lock() {
            *guard = next;
        }
        if force_dock {
            self.request_dock_refresh();
        }
    }

    /// Wakes the background worker immediately to re-collect Dock running/pinned apps.
    pub fn request_dock_refresh(&self) {
        let (lock, cv) = &*self.wake;
        if let Ok(mut flags) = lock.lock() {
            flags.dock = true;
            flags.fast = true;
            cv.notify_one();
        }
    }

    /// Wakes the background worker immediately to re-query Recycle Bin item count.
    #[allow(dead_code)]
    pub fn request_trash_refresh(&self) {
        let (lock, cv) = &*self.wake;
        if let Ok(mut flags) = lock.lock() {
            flags.trash = true;
            cv.notify_one();
        }
    }

    /// Signals clean shutdown and joins the worker thread.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let (lock, cv) = &*self.wake;
        if let Ok(mut flags) = lock.lock() {
            flags.fast = true;
            cv.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ShellWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn worker_loop(
    shared_cfg: Arc<Mutex<ShellWorkerConfig>>,
    snapshot: Arc<Mutex<ShellSnapshot>>,
    stop: Arc<AtomicBool>,
    wake: Arc<(Mutex<WakeFlags>, Condvar)>,
) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };

    let now = Instant::now();
    let mut last_fast = now - FAST_POLL_INTERVAL;
    let mut last_dock = now - DOCK_POLL_INTERVAL;
    let mut last_trash = now - TRASH_POLL_INTERVAL;

    let mut last_app_name = "Escritorio".to_string();
    let mut last_primary_fs = false;

    while !stop.load(Ordering::Acquire) {
        let (force_fast, force_dock, force_trash) = {
            let (lock, cv) = &*wake;
            let mut flags = match lock.lock() {
                Ok(g) => g,
                Err(_) => break,
            };

            let elapsed_fast = last_fast.elapsed();
            let elapsed_dock = last_dock.elapsed();
            let elapsed_trash = last_trash.elapsed();

            let any_due = flags.fast
                || flags.dock
                || flags.trash
                || elapsed_fast >= FAST_POLL_INTERVAL
                || elapsed_dock >= DOCK_POLL_INTERVAL
                || elapsed_trash >= TRASH_POLL_INTERVAL;

            if !any_due && !stop.load(Ordering::Acquire) {
                let wait_fast = FAST_POLL_INTERVAL.saturating_sub(elapsed_fast);
                let wait_dock = DOCK_POLL_INTERVAL.saturating_sub(elapsed_dock);
                let wait_trash = TRASH_POLL_INTERVAL.saturating_sub(elapsed_trash);
                let wait_dur = wait_fast.min(wait_dock).min(wait_trash).max(Duration::from_millis(25));
                if let Ok((g, _)) = cv.wait_timeout(flags, wait_dur) {
                    flags = g;
                } else {
                    break;
                }
            }

            let res = (flags.fast, flags.dock, flags.trash);
            flags.fast = false;
            flags.dock = false;
            flags.trash = false;
            res
        };

        if stop.load(Ordering::Acquire) {
            break;
        }

        let cfg = match shared_cfg.lock() {
            Ok(g) => g.clone(),
            Err(_) => break,
        };

        let t0 = Instant::now();
        let do_fast = force_fast || last_fast.elapsed() >= FAST_POLL_INTERVAL;
        let do_dock = force_dock || last_dock.elapsed() >= DOCK_POLL_INTERVAL;
        let do_trash = cfg.poll_trash && (force_trash || last_trash.elapsed() >= TRASH_POLL_INTERVAL);

        let mut fast_result: Option<(bool, Vec<RECT>, bool, String, bool, RECT)> = None;
        if do_fast {
            last_fast = Instant::now();
            let is_fs = is_foreground_true_fullscreen(cfg.own_pid);
            last_primary_fs = is_fs;
            let active_mon = get_active_monitor_rect(cfg.own_pid);

            let should_dodge = if is_fs {
                true
            } else {
                should_dock_auto_hide_on_monitor(
                    cfg.own_pid,
                    cfg.dock_monitor,
                    cfg.dock_zone_top_px,
                    cfg.dock_dodge_windows,
                    cfg.dock_auto_hide_fullscreen,
                )
            };

            let (app_name, overlap_top) = if is_fs {
                (last_app_name.clone(), true)
            } else {
                let (aname, ov) = foreground_top_bar_info(cfg.own_pid, cfg.bar_height_px);
                last_app_name = aname.clone();
                (aname, ov)
            };

            let mut fs_monitors = Vec::new();
            for &mon in &cfg.secondary_monitors {
                if is_monitor_true_fullscreen(mon, cfg.own_pid) {
                    fs_monitors.push(mon);
                }
            }

            fast_result = Some((
                is_fs,
                fs_monitors,
                should_dodge,
                app_name,
                overlap_top,
                active_mon,
            ));
        }

        let dock_result = if do_dock && (!last_primary_fs || force_dock) {
            last_dock = Instant::now();
            Some(collect_dock_apps(&cfg.app_cfg))
        } else {
            None
        };

        let trash_result = if do_trash && (!last_primary_fs || force_trash) {
            last_trash = Instant::now();
            Some(query_recycle_bin_items())
        } else {
            None
        };

        let poll_us = t0.elapsed().as_micros() as u64;

        if fast_result.is_some() || dock_result.is_some() || trash_result.is_some() {
            if let Ok(mut snap) = snapshot.lock() {
                if let Some((is_fs, fs_mons, dodge, app_name, ov_top, active_mon)) = fast_result {
                    snap.is_primary_fullscreen = is_fs;
                    snap.fullscreen_monitors = fs_mons;
                    snap.should_dodge_dock = dodge;
                    snap.active_app_name = app_name;
                    snap.overlap_top_bar = ov_top;
                    snap.active_monitor = active_mon;
                    snap.fast_gen = snap.fast_gen.wrapping_add(1);
                }
                if let Some(entries) = dock_result {
                    snap.dock_entries = entries;
                    snap.dock_gen = snap.dock_gen.wrapping_add(1);
                }
                if let Some(items) = trash_result {
                    snap.trash_items = items;
                    snap.trash_gen = snap.trash_gen.wrapping_add(1);
                }
                snap.last_poll_us = poll_us;
            }
        }
    }

    if com_ok {
        unsafe {
            CoUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::get_primary_monitor_rect;

    fn test_worker_cfg() -> ShellWorkerConfig {
        let primary = get_primary_monitor_rect();
        ShellWorkerConfig {
            own_pid: std::process::id(),
            dock_monitor: primary,
            dock_zone_top_px: primary.bottom - 90,
            dock_dodge_windows: false,
            dock_auto_hide_fullscreen: true,
            bar_height_px: 30,
            secondary_monitors: Vec::new(),
            poll_trash: true,
            app_cfg: AppConfig::default(),
        }
    }

    #[test]
    fn shell_worker_populates_snapshot_and_shuts_down_cleanly() {
        let mut worker = ShellWorker::start(test_worker_cfg());
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        while Instant::now() < deadline {
            if let Some(snap) = worker.try_snapshot() {
                if snap.fast_gen >= 1 && snap.dock_gen >= 1 && snap.trash_gen >= 1 {
                    ready = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(ready, "ShellWorker should populate fast, dock, and trash snapshots promptly");

        let before_dock = worker.try_snapshot().unwrap().dock_gen;
        worker.request_dock_refresh();
        let wake_deadline = Instant::now() + Duration::from_secs(2);
        let mut refreshed = false;
        while Instant::now() < wake_deadline {
            if let Some(snap) = worker.try_snapshot() {
                if snap.dock_gen > before_dock {
                    refreshed = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(refreshed, "request_dock_refresh should immediately trigger a new dock_gen");

        worker.stop();
    }
}
