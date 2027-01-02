#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alt_tab;
mod color_picker;
mod compositor;
mod config;
mod diagnostics;
mod context_menu;
mod control_center;
mod dates;
mod design;
mod desktop_icons;
mod dock;
mod dock_preview;
#[allow(dead_code)]
mod finder;
#[allow(dead_code)]
mod finder_agent;
#[allow(dead_code)]
mod finder_runtime;
#[cfg(debug_assertions)]
mod finder_preview;
mod gamma_filter;
mod gfx;
mod hooks;
mod icons_vec;
mod island;
mod launchpad;
mod liquid_glass;
mod lock_screen;
mod macos_cursor;
mod media_audio;
mod menu_bar;
mod mission_control;
mod motion;
mod net_data;
mod osd_hud;
mod perf_hud;
mod power_dialog;
mod quick_look;
mod settings;
mod shared;
mod shell;
mod shell_worker;
mod siri;
mod snap_preview;
mod snap_zones;
mod spotlight;
mod spring;
mod stack_popup;
mod tray;
mod tray_capsule;
mod updater;
mod wallpapers;
mod widgets;

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentProcessId, SetPriorityClass,
    ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_DOWN,
    VK_LEFT, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW,
    KillTimer, PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SetTimer, TranslateMessage, MSG, PM_REMOVE, WM_APP, WM_CLOSE,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DROPFILES, WM_ENDSESSION, WM_HOTKEY, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUERYENDSESSION, WM_QUIT,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
};

use crate::alt_tab::AltTabSwitcher;
use crate::color_picker::ColorPickerLoupe;
use crate::config::{
    default_widget_placements, tr, AppearanceMode, AppConfig, CustomPin, DockMaterial, Language,
    LockClockStyle, ReminderItem, WidgetKind, WidgetSize,
};
use crate::context_menu::{show_glass_context_menu, GlassMenuItem};
use crate::control_center::ControlCenterWindow;
use crate::desktop_icons::DesktopIconManager;
use crate::dock::DockWindow;
use crate::dock_preview::DockHoverPreview;
use crate::finder::FinderWindow;
use crate::gfx::{open_file_dialog, save_file_dialog, wide, GfxContext};
use crate::hooks::{
    ShellHooks, WM_ALTTAB_CANCEL, WM_ALTTAB_CLOSE_SEL, WM_ALTTAB_COMMIT, WM_ALTTAB_STEP,
    WM_DESKTOP_GLASS_MENU, WM_TOGGLE_LAUNCHPAD,
};
use crate::island::IslandWindow;
use crate::launchpad::LaunchpadWindow;
use crate::liquid_glass::WallpaperGlassCache;
use crate::lock_screen::LockScreenWindow;
use crate::dates::format_local_date;
use crate::media_audio::{format_net_speed, AudioCommand, MediaAudioService};
use crate::menu_bar::MenuBarWindow;
use crate::mission_control::MissionControlWindow;
use crate::net_data::{default_stocks, fetch_stock_quote, fetch_weather, url_encode_simple};
use crate::osd_hud::{OsdHudWindow, OsdKind};
use crate::perf_hud::PerfHudWindow;
use crate::power_dialog::PowerDialogWindow;
use crate::quick_look::QuickLookWindow;
use crate::settings::{SettingsTab, SettingsWindow};
use crate::shared::{AppAction, SharedNetState, SharedTimer};
use crate::shell::{
    apply_all_monitors_work_area, capture_primary_screen_png_and_clipboard,
    cleanup_legacy_aether_cache, collect_open_windows, copy_text_to_clipboard, empty_recycle_bin,
    enforce_desktop_icons_hidden_if_enabled, enforce_taskbar_hidden_if_enabled,
    enforce_work_area_if_needed, focus_window_hwnd, get_cursor_monitor_rect,
    get_primary_monitor_rect, hide_windows_taskbar, idle_time_secs, install_taskbar_hide_hook,
    launch_path, launch_snipping_tool, move_foreground_window_to_adjacent_monitor,
    open_recycle_bin, query_active_power_plan, restore_all_windows_ui, restore_windows_taskbar,
    resume_wallpaper_engine_if_running, set_desktop_icons_visible, set_keep_awake,
    set_start_with_windows, set_windows_dark_mode, set_windows_power_plan,
    snap_foreground_window, snap_window_hwnd, snapshot_original_work_areas_if_unset,
    system_prefers_reduced_motion, unclip_cursor_if_stuck,
};
use crate::shell_worker::{ShellSnapshot, ShellWorker, ShellWorkerConfig};
use crate::siri::{
    normalize_voice, parse_siri_chain, play_song_on_pc, resolve_builtin_app_alias, SearchEngine,
    SiriIntent, SiriService,
};
use crate::snap_preview::SnapGhostOverlay;
use crate::snap_zones::{snap_mode_label, SnapZonesBar};
use crate::spotlight::SpotlightWindow;
use crate::stack_popup::DownloadsStackPopup;
use crate::tray::{TrayIcon, WM_TRAY_ICON};
use crate::tray_capsule::TrayCapsuleWindow;
use crate::updater::{
    spawn_download_and_install, spawn_update_check, SharedUpdateState, UpdateStatus,
    CURRENT_VERSION,
};
use crate::wallpapers::{apply_preset_wallpaper_async, apply_wallpaper_file, WALLPAPER_PRESETS};
use crate::widgets::WidgetManager;

const HOST_CLASS: &str = "AetherHostCoordinatorWnd";
const TIMER_IDLE_ID: usize = 1;
const WM_OPEN_SETTINGS: u32 = WM_APP + 10;
const WM_NET_UPDATED: u32 = WM_APP + 11;
const WM_CLI_CMD: u32 = WM_APP + 12;
const WM_UPDATE_STATE: u32 = WM_APP + 13;
const WM_WORK_DONE: u32 = WM_APP + 14;
static WORK_RESULTS: std::sync::OnceLock<Mutex<Vec<WorkResult>>> = std::sync::OnceLock::new();
enum WorkResult {
    Screenshot(Result<String, String>),
    Trash(bool),
    File(bool),
    Wallpaper { index: usize, request: u64, applied: bool },
}

fn publish_work_result(raw: isize, result: WorkResult) {
    WORK_RESULTS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).push(result);
    unsafe { let _ = PostMessageW(HWND(raw as *mut _), WM_WORK_DONE, WPARAM(0), LPARAM(0)); }
}

fn run_desktop_work(hwnd: HWND, work: impl FnOnce() -> WorkResult + Send + 'static) {
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        let com_initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
        let result = work();
        if com_initialized { unsafe { CoUninitialize(); } }
        publish_work_result(raw, result);
    });
}

pub fn queue_recycle_file(path: String) -> bool {
    let name = wide(HOST_CLASS);
    if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(name.as_ptr()), PCWSTR::null()) } {
        run_desktop_work(hwnd, move || WorkResult::File(crate::shell::delete_path_to_recycle_bin_sync(&path)));
        true
    } else {
        false
    }
}

static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

const HK_TOGGLE_TASKBAR: i32 = 1;
const HK_TOGGLE_WIDGETS: i32 = 2;
const HK_TOGGLE_ISLAND: i32 = 3;
const HK_OPEN_SETTINGS: i32 = 4;
const HK_SPOTLIGHT: i32 = 5;
const HK_COLOR_PICKER: i32 = 6;
const HK_CLIPBOARD_HISTORY: i32 = 7;
const HK_SNAP_LEFT: i32 = 8;
const HK_SNAP_RIGHT: i32 = 9;
const HK_SNAP_UP: i32 = 10;
const HK_SNAP_DOWN: i32 = 11;
const HK_LOCK_SCREEN: i32 = 12;
const HK_SIRI: i32 = 13;
const HK_CONTROL_CENTER: i32 = 14;
const HK_MISSION_CONTROL: i32 = 15;
const HK_STUDIO_SCREENSHOT: i32 = 16;
const HK_MOVE_MON_NEXT: i32 = 17;
const HK_MOVE_MON_PREV: i32 = 18;
const HK_PERF_HUD: i32 = 19;

struct RestoreGuard;
impl Drop for RestoreGuard {
    fn drop(&mut self) {
        set_keep_awake(false);
        restore_all_windows_ui();
        let _ = std::fs::remove_file(config::app_data_dir().join("watchdog.pid"));
    }
}

struct AppState {
    host_hwnd: HWND,
    own_pid: u32,
    gfx: GfxContext,
    cfg: AppConfig,
    dock: DockWindow,
    dock_preview: DockHoverPreview,
    island: IslandWindow,
    menu_bar: MenuBarWindow,
    mission_control: MissionControlWindow,
    osd_hud: OsdHudWindow,
    perf_hud: PerfHudWindow,
    widgets: WidgetManager,
    desktop_icons: DesktopIconManager,
    settings: SettingsWindow,
    spotlight: SpotlightWindow,
    launchpad: LaunchpadWindow,
    alt_tab: AltTabSwitcher,
    control_center: ControlCenterWindow,
    power_dialog: PowerDialogWindow,
    quick_look: QuickLookWindow,
    finder: FinderWindow,
    snap_ghost: SnapGhostOverlay,
    snap_zones: SnapZonesBar,
    tray_capsule: TrayCapsuleWindow,
    downloads_stack: DownloadsStackPopup,
    color_picker: ColorPickerLoupe,
    lock_screen: LockScreenWindow,
    wallpaper_glass: WallpaperGlassCache,
    siri: SiriService,
    tray: TrayIcon,
    _hooks: Option<ShellHooks>,
    shell_worker: ShellWorker,
    shell_snap: ShellSnapshot,
    last_fast_gen: u64,
    last_dock_gen: u64,
    last_trash_gen: u64,
    media_svc: MediaAudioService,
    timer: SharedTimer,
    net: Arc<Mutex<SharedNetState>>,
    updater: Arc<Mutex<SharedUpdateState>>,
    net_loaded: bool,
    net_retry_count: u8,
    pending_actions: Vec<AppAction>,

    started_at: Instant,
    prewarm_done: bool,
    deep_warm_done: bool,
    last_housekeeping: Instant,
    last_primary_mon: windows::Win32::Foundation::RECT,
    last_net_refresh: Instant,
    hot_corner_state: Option<(u8, Instant, bool)>,
    should_dodge_dock: bool,
    active_app_name: String,
    overlap_top_bar: bool,
    is_true_fullscreen: bool,
    prev_true_fullscreen: bool,
    keep_awake: bool,
    last_mic_muted: Option<bool>,
    avg_frame_ms: f32,

    benchmark_until: Option<Instant>,
    bench_frames: u32,
    bench_render_us_total: u64,
}

thread_local! {
    static APP: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
}

pub fn dispatch_dock_preview_message(msg: u32, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                app.dock_preview.handle_message(msg, lparam);
            }
        }
    });
}

pub fn dispatch_lock_screen_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.lock_screen.handle_message(
                    hwnd,
                    msg,
                    wparam,
                    lparam,
                    &mut app.cfg,
                    &app.media_svc,
                    &mut actions,
                );
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_mission_control_message(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                app.mission_control.handle_message(msg, wparam, lparam);
            }
        }
    });
}

pub fn dispatch_menu_bar_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                let live = app
                    .media_svc
                    .state
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                app.menu_bar.handle_message(
                    &mut app.gfx,
                    hwnd,
                    msg,
                    wparam,
                    lparam,
                    &app.cfg,
                    &live,
                    &app.media_svc,
                    &mut actions,
                );
                app.menu_bar.keep_below_island(app.island.hwnd);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_dock_message(_hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                match msg {
                    WM_LBUTTONDOWN => app.dock.handle_left_down(lparam),
                    WM_MOUSEMOVE => app.dock.handle_mouse_move(lparam, &mut app.cfg),
                    WM_LBUTTONUP => app.dock.handle_left_up(&mut actions),
                    WM_MBUTTONDOWN => app.dock.handle_middle_down(),
                    WM_MOUSEWHEEL => app.dock.handle_wheel(wparam),
                    WM_RBUTTONUP => app.dock.handle_right_up(&mut app.gfx, &mut app.cfg, &mut actions),
                    WM_DROPFILES => app.dock.handle_drop_files(wparam, &app.gfx, &mut app.cfg, &mut actions),
                    _ => {}
                }
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_island_message(_hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                match msg {
                    WM_LBUTTONDOWN => {
                        app.island
                            .handle_left_down(lparam, &app.media_svc, &mut app.timer, &mut actions);
                        app.widgets.mark_dirty(WidgetKind::Timer);
                    }
                    WM_MOUSEMOVE => app.island.handle_mouse_move(lparam, &app.media_svc),
                    WM_LBUTTONUP => app.island.handle_left_up(),
                    WM_MBUTTONDOWN => app.island.handle_middle_down(&app.media_svc),
                    WM_RBUTTONUP => app.island.handle_right_up(&mut app.gfx, &app.cfg, &mut actions),
                    WM_MOUSEWHEEL => {
                        let live = app
                            .media_svc
                            .state
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        app.island
                            .handle_wheel(wparam, &app.cfg, &live, &app.media_svc);
                    }
                    WM_DROPFILES => app.island.handle_drop_files(wparam, &app.cfg),
                    _ => {}
                }
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_widget_message(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                let res = app.widgets.handle_message(
                    &mut app.gfx,
                    hwnd,
                    msg,
                    wparam,
                    lparam,
                    &mut app.cfg,
                    &mut app.timer,
                    &app.media_svc,
                    &mut actions,
                );
                app.pending_actions.extend(actions);
                process_actions_inner(app);
                return res;
            }
        }
        None
    })
}

pub fn dispatch_desktop_icon_message(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                let res = app.desktop_icons.handle_message(
                    &mut app.gfx,
                    hwnd,
                    msg,
                    wparam,
                    lparam,
                    &mut app.cfg,
                    &mut actions,
                );
                app.pending_actions.extend(actions);
                process_actions_inner(app);
                return res;
            }
        }
        None
    })
}

pub fn dispatch_settings_message(_hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.settings
                    .handle_message(msg, wparam, lparam, &mut app.cfg, &mut actions);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_spotlight_message(_hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.spotlight
                    .handle_message(msg, wparam, lparam, &mut app.cfg, &mut actions);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_stack_message(_hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.downloads_stack.handle_message(msg, wparam, lparam, &mut actions);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_launchpad_message(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.launchpad
                    .handle_message(&mut app.gfx, msg, wparam, lparam, &mut app.cfg, &mut actions);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_alttab_message(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                app.alt_tab.handle_message(msg, wparam, lparam);
            }
        }
    });
}

pub fn dispatch_control_center_message(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let live = app
                    .media_svc
                    .state
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let mut actions = Vec::new();
                app.control_center.handle_message(
                    msg,
                    wparam,
                    lparam,
                    &live,
                    &app.media_svc,
                    &mut actions,
                );
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_power_dialog_message(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.power_dialog.handle_message(msg, wparam, lparam, &mut actions);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_quick_look_message(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    if finder_runtime::dispatch_quick_look(msg, wparam, lparam) { return; }
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.quick_look.handle_message(msg, wparam, lparam, &mut actions);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_finder_message(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    if finder_runtime::dispatch_finder(msg, wparam, lparam) { return; }
    #[cfg(debug_assertions)]
    if finder_preview::dispatch(msg, wparam, lparam) { return; }
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                app.finder.handle_message(msg, wparam, lparam, &mut actions);
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

pub fn dispatch_tray_capsule_message(is_popover: bool, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    APP.with(|cell| {
        if let Ok(mut opt) = cell.try_borrow_mut() {
            if let Some(app) = opt.as_deref_mut() {
                let mut actions = Vec::new();
                if is_popover {
                    app.tray_capsule.handle_popover_message(
                        msg,
                        wparam,
                        lparam,
                        app.own_pid,
                        &mut actions,
                    );
                } else {
                    let live = app
                        .media_svc
                        .state
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    app.tray_capsule.handle_capsule_message(
                        &mut app.gfx,
                        msg,
                        wparam,
                        lparam,
                        &app.cfg,
                        &live,
                        &app.media_svc,
                        app.own_pid,
                        &mut actions,
                    );
                }
                app.pending_actions.extend(actions);
                process_actions_inner(app);
            }
        }
    });
}

fn spawn_net_fetch(
    host_hwnd: HWND,
    net: Arc<Mutex<SharedNetState>>,
    city: String,
    tickers: Vec<String>,
    lang: config::Language,
) {
    static FETCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if FETCHING.swap(true, std::sync::atomic::Ordering::AcqRel) { return; }
    let hwnd_val = host_hwnd.0 as isize;
    std::thread::spawn(move || {
        let wx = fetch_weather(&city, lang);
        let mut quotes = Vec::new();
        for sym in &tickers {
            if let Some(q) = fetch_stock_quote(sym) {
                quotes.push(q);
            }
        }
        let complete = wx.is_some() && (tickers.is_empty() || quotes.len() == tickers.len());
        if let Ok(mut st) = net.lock() {
            if let Some(w) = wx {
                st.weather = w;
            }
            if !quotes.is_empty() {
                st.stocks = quotes;
            }
        }
        FETCHING.store(false, std::sync::atomic::Ordering::Release);
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_val as *mut _),
                WM_NET_UPDATED,
                WPARAM(complete as usize),
                LPARAM(0),
            );
        }
    });
}

mod actions;
use actions::*;
fn tick_frame(app: &mut AppState) -> bool {
    let _frame_dt = motion::begin_frame();
    let now = Instant::now();

    if let Some(until) = app.benchmark_until {
        if now >= until {
            let avg_ms = if app.bench_frames > 0 {
                (app.bench_render_us_total as f64 / app.bench_frames as f64) / 1000.0
            } else {
                0.0
            };
            if let Ok(live) = app.media_svc.state.lock() {
                let (slots, loaded) = app.dock.icon_counts();
                let perf_line = motion::perf_report();
                let report = format!(
                    "BENCHMARK_OK ram_mb={:.2} cpu_pct={:.2} avg_frame_ms={:.3} frames={} dodge_dock={} dock_slots={} icons_loaded={}\n{}\n",
                    live.telemetry.own_ram_mb,
                    live.telemetry.own_cpu_pct,
                    avg_ms,
                    app.bench_frames,
                    app.should_dodge_dock,
                    slots,
                    loaded,
                    perf_line,
                );
                let _ = std::fs::write(config::app_data_dir().join("benchmark.txt"), report);
            }
            app.media_svc.send(AudioCommand::Shutdown);
            restore_all_windows_ui();
            unsafe { PostQuitMessage(0); }
            return false;
        }
    }

    if app.timer.tick() {
        app.widgets.mark_dirty(WidgetKind::Timer);
        let msg = if app.timer.pomodoro_is_break {
            let mins = app.timer.total_secs / 60;
            match app.cfg.language {
                Language::Es => format!("¡Pomodoro #{} listo! Descanso de {} min", app.timer.completed_sessions, mins),
                Language::En => format!("Pomodoro #{} done! {}-min break started", app.timer.completed_sessions, mins),
            }
        } else {
            tr(app.cfg.language, "¡Temporizador finalizado!", "Timer finished!").into()
        };
        app.island.show_toast(
            msg,
            if app.timer.pomodoro_is_break { [48, 209, 88] } else { [255, 159, 10] },
        );
        // Subtle Windows notification chime when countdown hits 00:00
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
                windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK,
            );
        }
    }

    // V5.2 Quantum Full-Shell Pre-Warm (~750 ms after boot when idle): pre-allocates ALL 11 overlay
    // DCompSurfaces and Page 1 Launchpad icons into RAM so EVERY window opens at locked 240 FPS with 0.0 ms stall!
    if !app.prewarm_done
        && app.benchmark_until.is_none()
        && !app.is_true_fullscreen
        && now.duration_since(app.started_at) >= Duration::from_millis(750)
    {
        app.prewarm_done = true;
        app.launchpad.prewarm(&app.gfx, &app.cfg);
        app.spotlight.prewarm(&app.gfx);
        app.control_center.prewarm(&app.gfx);
        app.settings.prewarm(&app.gfx);
        app.alt_tab.prewarm(&app.gfx);
        app.osd_hud.prewarm(&app.gfx);
        app.mission_control.prewarm(&app.gfx);
        app.quick_look.prewarm(&app.gfx);
        app.dock_preview.prewarm(&app.gfx);
        app.snap_zones.prewarm(&app.gfx);
        app.downloads_stack.prewarm(&app.gfx);
    }

    let overlay_animating = app.launchpad.is_animating()
        || app.spotlight.is_animating()
        || app.control_center.is_animating()
        || app.settings.is_animating()
        || app.power_dialog.is_animating()
        || app.alt_tab.is_animating()
        || app.downloads_stack.is_animating()
        || app.osd_hud.is_animating()
        || app.mission_control.is_animating()
        || app.quick_look.is_animating()
        || app.dock_preview.is_animating()
        || app.snap_zones.is_animating();

    // V5.1 Progressive Deep RAM Warmer: trickles remaining Launchpad pages' icons & all 16 4K wallpaper
    // preset thumbnails into RAM during idle housekeeping ticks with 0.0 ms UI impact!
    if app.prewarm_done
        && !app.deep_warm_done
        && !overlay_animating
        && !app.is_true_fullscreen
        && app.benchmark_until.is_none()
    {
        let lp_done = app.launchpad.prewarm_next_batch(&app.gfx, &app.cfg);
        let wp_done = app.settings.prewarm_next_wallpaper(&app.gfx);
        if lp_done && wp_done {
            app.deep_warm_done = true;
        }
    }

    // Non-blocking snapshot pull from background ShellWorker (zero Win32 EnumWindows / OpenProcess on UI thread!)
    if let Some(snap) = app.shell_worker.try_snapshot() {
        app.shell_snap = snap;
    }
    if app.shell_snap.fast_gen != app.last_fast_gen {
        app.last_fast_gen = app.shell_snap.fast_gen;
        let next_fs = app.shell_snap.is_primary_fullscreen;
        if app.prev_true_fullscreen != next_fs {
            // V5 Adaptive Priority: boost UI scheduling on desktop, yield to Normal automatically in fullscreen games!
            unsafe {
                let prio = if next_fs {
                    NORMAL_PRIORITY_CLASS
                } else {
                    ABOVE_NORMAL_PRIORITY_CLASS
                };
                let _ = SetPriorityClass(GetCurrentProcess(), prio);
            }
        }
        if app.prev_true_fullscreen && !next_fs {
            // Leaving fullscreen game (e.g. pausing/alt-tabbing out of Rocket League) -> guarantee cursor is never trapped in a stale ClipCursor box!
            unclip_cursor_if_stuck();
            enforce_work_area_if_needed(
                app.cfg.hide_taskbar && app.cfg.reclaim_work_area,
                app.menu_bar.reserved_top_px(&app.cfg),
                app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                app.own_pid,
            );
        }
        app.prev_true_fullscreen = next_fs;
        app.is_true_fullscreen = next_fs;
        ShellHooks::update_flags(
            app.cfg.macos_start_menu,
            app.cfg.block_win_key_in_games,
            app.cfg.custom_desktop_menu,
            app.cfg.macos_alt_tab,
            app.is_true_fullscreen,
        );
        app.should_dodge_dock = app.shell_snap.should_dodge_dock;
        app.active_app_name = app.shell_snap.active_app_name.clone();
        app.overlap_top_bar = app.shell_snap.overlap_top_bar;
    }
    if app.shell_snap.trash_gen != app.last_trash_gen {
        app.last_trash_gen = app.shell_snap.trash_gen;
        app.dock.set_trash_items(app.shell_snap.trash_items);
    }
    if !overlay_animating
        && !app.is_true_fullscreen
        && app.shell_snap.dock_gen != app.last_dock_gen
    {
        app.last_dock_gen = app.shell_snap.dock_gen;
        let entries = app.shell_snap.dock_entries.clone();
        app.dock.apply_dock_entries(&app.gfx, &app.cfg, entries);
    }

    // Defer non-urgent housekeeping while an interactive overlay animation is in flight -> 0 frame hitches!
    if !overlay_animating && now.duration_since(app.last_housekeeping) >= Duration::from_millis(900) {
        app.last_housekeeping = now;
        // Keep background ShellWorker synced with current Dock monitor, secondary monitors, and config
        app.shell_worker.update_config(
            ShellWorkerConfig {
                own_pid: app.own_pid,
                dock_monitor: app.dock.active_monitor_rect(),
                dock_zone_top_px: app.dock.dock_zone_top_px(&app.cfg),
                dock_dodge_windows: app.cfg.dock_dodge_windows,
                dock_auto_hide_fullscreen: app.cfg.dock_auto_hide_fullscreen,
                bar_height_px: app.menu_bar.bar_height_px(),
                secondary_monitors: app.menu_bar.secondary_monitor_rects(),
                poll_trash: app.cfg.dock_show_trash || app.cfg.macos_desktop_icons,
                app_cfg: app.cfg.clone(),
            },
            false,
        );
        // Never touch Explorer taskbar while a DX11/Vulkan game is true fullscreen!
        if !app.is_true_fullscreen {
            let cur_primary = get_primary_monitor_rect();
            if cur_primary != app.last_primary_mon {
                app.last_primary_mon = cur_primary;
                app.dock.sync_layout(&app.cfg);
                app.island.reposition(&app.cfg);
                app.menu_bar.sync_config(&app.cfg);
                app.tray_capsule.sync_config(&app.cfg);
                if app.cfg.hide_taskbar {
                    hide_windows_taskbar(
                        app.cfg.reclaim_work_area,
                        app.menu_bar.reserved_top_px(&app.cfg),
                        app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                        app.own_pid,
                    );
                } else if app.cfg.show_menu_bar {
                    let _ = apply_all_monitors_work_area(
                        false,
                        app.menu_bar.reserved_top_px(&app.cfg),
                        app.cfg.menu_bar_all_monitors,
                        app.own_pid,
                        false,
                    );
                }
            }
            enforce_taskbar_hidden_if_enabled(app.cfg.hide_taskbar);
            enforce_work_area_if_needed(
                app.cfg.hide_taskbar && app.cfg.reclaim_work_area,
                app.menu_bar.reserved_top_px(&app.cfg),
                app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                app.own_pid,
            );
            enforce_desktop_icons_hidden_if_enabled(
                app.cfg.hide_desktop_icons || app.cfg.macos_desktop_icons,
            );
        }
        // Recover GPU composition device seamlessly if a driver update / sleep reset occurred
        if app.gfx.recover_gpu_if_lost() {
            app.dock.mark_dirty();
            app.menu_bar.mark_dirty();
            app.island.mark_dirty();
            app.widgets.mark_all_dirty();
            app.settings.dirty = true;
        }
        // Keep Reduce Motion synced with Windows "Show animations in Windows" accessibility toggle
        motion::set_reduce_motion(app.cfg.reduce_motion || system_prefers_reduced_motion());
        app.spotlight.poll_clipboard_history(app.cfg.clipboard_history_enabled);
        if app.settings.visible {
            app.settings.dirty = true;
        }
        // Optional idle auto-lock using Aether iPhone Liquid Glass Lock Screen!
        if app.cfg.iphone_lock_screen
            && !app.lock_screen.is_open()
            && app.cfg.lock_idle_minutes > 0
            && !app.is_true_fullscreen
            && !app.keep_awake
            && app.benchmark_until.is_none()
            && idle_time_secs() >= (app.cfg.lock_idle_minutes as u64) * 60
        {
            app.lock_screen.lock(&app.gfx, &app.cfg);
        }
        // Keep active wallpaper blurred backdrop cache fresh for Liquid Glass Dock, Menu Bar & Settings
        let mon = app.last_primary_mon;
        if app.wallpaper_glass.ensure_fresh(
            &app.gfx,
            mon.right - mon.left,
            mon.bottom - mon.top,
            app.cfg.glass_blur,
            false,
        ) {
            app.dock.mark_dirty();
            app.menu_bar.mark_dirty();
            app.widgets.mark_all_dirty();
            app.settings.dirty = true;
        }
    }

    let net_interval = if !app.net_loaded {
        Duration::from_secs((12u64 << app.net_retry_count.min(3)).min(90))
    } else {
        Duration::from_secs(15 * 60)
    };
    if now.duration_since(app.last_net_refresh) >= net_interval {
        app.last_net_refresh = now;
        if !app.net_loaded {
            app.net_retry_count = app.net_retry_count.saturating_add(1);
        }
        spawn_net_fetch(
            app.host_hwnd,
            Arc::clone(&app.net),
            app.cfg.weather_city.clone(),
            app.cfg.stock_tickers.clone(),
            app.cfg.language,
        );
    }

    // Poll offline «Oye Siri» voice worker (non-blocking lock-free channel -> ~0.001 ms!)
    let (siri_cmds, siri_changed) = app.siri.poll_events(app.cfg.language);
    if siri_changed {
        app.island.mark_dirty();
    }
    for raw_cmd in siri_cmds {
        execute_siri_command(app, &raw_cmd);
    }

    let live_snap = app
        .media_svc
        .state
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    if let Some(prev_mm) = app.last_mic_muted {
        if prev_mm != live_snap.mic_muted {
            app.osd_hud
                .trigger(OsdKind::MicMute(live_snap.mic_muted), &app.cfg, app.is_true_fullscreen);
        }
    }
    app.last_mic_muted = Some(live_snap.mic_muted);

    let t0 = Instant::now();

    app.dock.update_cursor_and_physics(
        &app.cfg,
        app.should_dodge_dock,
        app.downloads_stack.visible || app.dock_preview.visible,
        app.is_true_fullscreen,
    );
    app.dock.render_if_dirty(&mut app.gfx, &app.cfg, &app.wallpaper_glass);
    let hover_anchor = app.dock.hovered_running_anchor();
    let preview_blocked = app.is_true_fullscreen
        || app.downloads_stack.visible
        || app.alt_tab.visible
        || app.launchpad.visible
        || app.mission_control.visible
        || app.spotlight.visible
        || app.control_center.visible
        || app.power_dialog.visible;
    app.dock_preview
        .update_and_render(&mut app.gfx, &app.cfg, hover_anchor, preview_blocked);

    app.island.update_physics(
        &app.cfg,
        &live_snap,
        &app.timer,
        &app.media_svc,
        &app.siri.ui,
        app.is_true_fullscreen,
        app.overlap_top_bar || app.mission_control.visible || app.launchpad.visible,
    );
    if app.control_center.visible {
        app.media_svc.set_high_rate(true);
    }
    let net_snap = app.net.lock().map(|g| g.clone()).unwrap_or_default();
    app.island.render_if_dirty(
        &mut app.gfx,
        &app.cfg,
        &live_snap,
        &net_snap,
        &app.timer,
        &app.siri.ui,
    );
    app.menu_bar.tick_and_render(
        &mut app.gfx,
        &app.cfg,
        &live_snap,
        &net_snap,
        &app.active_app_name,
        app.shell_snap.active_monitor,
        app.mission_control.visible || app.launchpad.visible,
        app.is_true_fullscreen,
        &app.shell_snap.fullscreen_monitors,
        &app.wallpaper_glass,
        app.island.hwnd,
    );

    app.widgets.tick_and_render(
        &mut app.gfx,
        &app.cfg,
        &net_snap,
        &live_snap,
        &app.timer,
        &app.wallpaper_glass,
    );
    if let Some(ql_path) = app.desktop_icons.tick_and_render(
        &mut app.gfx,
        &mut app.cfg,
        app.is_true_fullscreen,
        app.shell_snap.trash_items,
    ) {
        app.quick_look.toggle_path(&ql_path);
    }
    let upd_status = app
        .updater
        .lock()
        .map(|g| g.status.clone())
        .unwrap_or(UpdateStatus::Idle);
    app.settings.avg_frame_ms = app.avg_frame_ms;
    app.settings
        .render_if_dirty(&mut app.gfx, &app.cfg, &live_snap, &upd_status, &app.wallpaper_glass);
    app.spotlight.render_if_dirty(&mut app.gfx, &app.cfg);
    app.launchpad.render_if_dirty(&mut app.gfx, &app.cfg);
    app.mission_control.tick_and_render(&mut app.gfx, &app.cfg);
    app.alt_tab.tick_and_render(&mut app.gfx, &app.cfg);
    app.control_center
        .tick_and_render(&mut app.gfx, &app.cfg, &live_snap, app.keep_awake);
    app.power_dialog.tick_and_render(&mut app.gfx, &app.cfg);
    app.quick_look.tick_and_render(&mut app.gfx, &app.cfg);
    app.finder.tick_and_render(&mut app.gfx, app.cfg.language, !app.cfg.is_light_mode());
    if app.lock_screen.is_open() {
        app.lock_screen
            .tick_and_render(&mut app.gfx, &app.cfg, &live_snap, &net_snap, &app.timer);
    }
    app.osd_hud
        .tick_and_render(&mut app.gfx, &app.cfg, app.is_true_fullscreen);
    app.perf_hud
        .tick_and_render(&mut app.gfx, &app.cfg, &live_snap, app.avg_frame_ms);
    if let Some((_dst, lbl)) = app.snap_zones.tick_and_render(
        &mut app.gfx,
        &app.cfg,
        app.own_pid,
        app.is_true_fullscreen || app.mission_control.visible,
        &mut app.snap_ghost,
    ) {
        app.island.show_toast(lbl, app.cfg.accent_rgb());
    }
    app.snap_ghost.tick();
    app.tray_capsule.tick_and_render(
        &mut app.gfx,
        &app.cfg,
        &live_snap,
        app.is_true_fullscreen,
        app.own_pid,
    );
    app.downloads_stack.render_if_dirty(&mut app.gfx, &app.cfg);

    // Live 240Hz Color Picker Loupe (0 MB RAM when inactive)
    let mut picker_acts = Vec::new();
    app.color_picker
        .tick_and_render(&mut app.gfx, &app.cfg, &mut picker_acts);
    if !picker_acts.is_empty() {
        app.pending_actions.extend(picker_acts);
        process_actions_inner(app);
    }

    // Configurable Multi-Monitor macOS Hot Corners (180ms corner dwell, disabled in true fullscreen)
    if app.cfg.hot_corners_enabled && !app.is_true_fullscreen && !app.color_picker.active {
        let mut pt = POINT::default();
        unsafe { let _ = GetCursorPos(&mut pt); }
        let mon = get_cursor_monitor_rect();
        let corner = if pt.x <= mon.left + 4 && pt.y <= mon.top + 4 {
            Some(0u8)
        } else if pt.x >= mon.right - 5 && pt.y <= mon.top + 4 {
            Some(1u8)
        } else if pt.x <= mon.left + 4 && pt.y >= mon.bottom - 5 {
            Some(2u8)
        } else if pt.x >= mon.right - 5 && pt.y >= mon.bottom - 5 {
            Some(3u8)
        } else {
            None
        };
        match (corner, app.hot_corner_state) {
            (Some(c), Some((prev_c, since, fired))) if prev_c == c => {
                if !fired && now.duration_since(since) >= Duration::from_millis(180) {
                    app.hot_corner_state = Some((c, since, true));
                    let hc_act = match c {
                        0 => app.cfg.hot_corner_tl,
                        1 => app.cfg.hot_corner_tr,
                        2 => app.cfg.hot_corner_bl,
                        _ => app.cfg.hot_corner_br,
                    };
                    match hc_act {
                        config::HotCornerAction::None => {}
                        config::HotCornerAction::MissionControl => {
                            app.pending_actions.push(AppAction::ToggleMissionControl);
                        }
                        config::HotCornerAction::ControlCenter => {
                            app.pending_actions.push(AppAction::ToggleControlCenter);
                        }
                        config::HotCornerAction::Spotlight => {
                            app.pending_actions.push(AppAction::OpenSpotlight);
                        }
                        config::HotCornerAction::DynamicIsland => {
                            app.island.toggle_expanded();
                        }
                        config::HotCornerAction::Launchpad => {
                            app.launchpad.toggle(&app.cfg);
                        }
                        config::HotCornerAction::ToggleWidgets => {
                            app.pending_actions.push(AppAction::ToggleWidgets);
                        }
                        config::HotCornerAction::ColorPicker => {
                            app.pending_actions.push(AppAction::StartColorPicker);
                        }
                        config::HotCornerAction::LockScreen => {
                            app.pending_actions.push(AppAction::LockPc);
                        }
                        config::HotCornerAction::NightShift => {
                            app.pending_actions.push(AppAction::ToggleNightShift);
                        }
                    }
                    process_actions_inner(app);
                }
            }
            (Some(c), _) => {
                app.hot_corner_state = Some((c, now, false));
            }
            (None, _) => {
                app.hot_corner_state = None;
            }
        }
    } else {
        app.hot_corner_state = None;
    }

    let frame_ms = t0.elapsed().as_secs_f32() * 1000.0;
    if frame_ms > 0.01 {
        app.avg_frame_ms = app.avg_frame_ms * 0.88 + frame_ms * 0.12;
    }
    if app.benchmark_until.is_some() {
        app.bench_frames += 1;
        app.bench_render_us_total += t0.elapsed().as_micros() as u64;
    }

    let still_anim = app.dock.is_animating()
        || app.dock_preview.is_animating()
        || app.island.is_animating()
        || app.menu_bar.is_animating()
        || app.mission_control.is_animating()
        || app.osd_hud.is_animating()
        || app.settings.is_animating()
        || app.spotlight.is_animating()
        || app.launchpad.is_animating()
        || app.alt_tab.is_animating()
        || app.control_center.is_animating()
        || app.power_dialog.is_animating()
        || app.quick_look.is_animating()
        || app.snap_ghost.is_animating()
        || app.snap_zones.is_animating()
        || app.tray_capsule.is_animating()
        || app.downloads_stack.is_animating()
        || app.color_picker.is_animating()
        || app.lock_screen.is_animating()
        || app.desktop_icons.is_animating()
        || app.widgets.is_animating();
    motion::record_present(still_anim || app.benchmark_until.is_some(), frame_ms);
    still_anim
}

fn is_any_animating() -> bool {
    APP.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|o| {
                o.as_ref().map(|a| {
                    a.dock.is_animating()
                        || a.dock_preview.is_animating()
                        || a.island.is_animating()
                        || a.menu_bar.is_animating()
                        || a.mission_control.is_animating()
                        || a.osd_hud.is_animating()
                        || a.settings.is_animating()
                        || a.spotlight.is_animating()
                        || a.launchpad.is_animating()
                        || a.alt_tab.is_animating()
                        || a.control_center.is_animating()
                        || a.power_dialog.is_animating()
                        || a.quick_look.is_animating()
                        || a.snap_ghost.is_animating()
                        || a.snap_zones.is_animating()
                        || a.tray_capsule.is_animating()
                        || a.downloads_stack.is_animating()
                        || a.color_picker.is_animating()
                        || a.lock_screen.is_animating()
                        || a.desktop_icons.is_animating()
                        || a.widgets.is_animating()
                })
            })
            .unwrap_or(false)
    })
}

/// Returns true whenever ANY interactive overlay has a pending repaint (`dirty == true`),
/// eliminating the 50 ms (`20 FPS`) `TIMER_IDLE_ID` input-to-render lag while keeping 0.0% idle CPU!
fn is_any_dirty() -> bool {
    APP.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|o| {
                o.as_ref().map(|a| {
                    a.settings.is_dirty()
                        || a.launchpad.is_dirty()
                        || a.control_center.is_dirty()
                        || a.spotlight.is_dirty()
                        || a.menu_bar.is_dirty()
                        || a.tray_capsule.is_dirty()
                        || a.island.is_dirty()
                        || a.alt_tab.is_dirty()
                        || (a.downloads_stack.visible && a.downloads_stack.dirty)
                        || (a.power_dialog.visible && a.power_dialog.dirty)
                        || (a.mission_control.visible && a.mission_control.dirty)
                        || (a.quick_look.visible && a.quick_look.dirty)
                        || a.finder.is_dirty()
                })
            })
            .unwrap_or(false)
    })
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA {
        return finder::accept_copydata(hwnd, lparam);
    }
    if msg == finder::ASSOCIATION_STATE {
        finder::association::set_active(wparam.0 == 1);
        return LRESULT(0);
    }
    let tb_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
    if tb_msg != 0 && msg == tb_msg {
        // Automatic Explorer.exe crash/restart recovery: re-install tray, re-hide taskbar, re-anchor widgets!
        APP.with(|cell| {
            if let Ok(mut opt) = cell.try_borrow_mut() {
                if let Some(app) = opt.as_deref_mut() {
                    app.tray.reinstall();
                    app.widgets.reanchor_all();
                    app.desktop_icons.reanchor_all();
                    app.dock.sync_layout(&app.cfg);
                    app.island.reposition(&app.cfg);
                    app.menu_bar.reregister_appbars(&app.cfg);
                    app.perf_hud.reposition();
                    app.tray_capsule.sync_config(&app.cfg);
                    if app.cfg.hide_taskbar {
                        install_taskbar_hide_hook(true);
                        hide_windows_taskbar(
                            app.cfg.reclaim_work_area,
                            app.menu_bar.reserved_top_px(&app.cfg),
                            app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                            app.own_pid,
                        );
                    } else if app.cfg.show_menu_bar {
                        let _ = apply_all_monitors_work_area(
                            false,
                            app.menu_bar.reserved_top_px(&app.cfg),
                            app.cfg.menu_bar_all_monitors,
                            app.own_pid,
                            false,
                        );
                    }
                    if app.cfg.hide_desktop_icons || app.cfg.macos_desktop_icons {
                        set_desktop_icons_visible(false);
                    }
                }
            }
        });
        return LRESULT(0);
    }

    match msg {
        finder::OPEN_REQUEST => {
            let requests = finder::take_requests();
            if requests.is_empty() {
                launch_path("explorer.exe", "");
            } else {
                for (path, _) in requests {
                    launch_path(&path.to_string_lossy(), "");
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_IDLE_ID {
                APP.with(|cell| {
                    if let Ok(mut opt) = cell.try_borrow_mut() {
                        if let Some(app) = opt.as_deref_mut() {
                            tick_frame(app);
                        }
                    }
                });
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        match wparam.0 as i32 {
                            HK_TOGGLE_TASKBAR => app.pending_actions.push(AppAction::ToggleTaskbar),
                            HK_TOGGLE_WIDGETS => app.pending_actions.push(AppAction::ToggleWidgets),
                            HK_TOGGLE_ISLAND => app.island.toggle_expanded(),
                            HK_OPEN_SETTINGS => app.pending_actions.push(AppAction::OpenSettings),
                            HK_SPOTLIGHT => app.pending_actions.push(AppAction::OpenSpotlight),
                            HK_COLOR_PICKER => app.pending_actions.push(AppAction::StartColorPicker),
                            HK_CLIPBOARD_HISTORY => app.pending_actions.push(AppAction::OpenSpotlightClipboard),
                            HK_SNAP_LEFT => app.pending_actions.push(AppAction::SnapWindow(0)),
                            HK_SNAP_RIGHT => app.pending_actions.push(AppAction::SnapWindow(1)),
                            HK_SNAP_UP => app.pending_actions.push(AppAction::SnapWindow(2)),
                            HK_SNAP_DOWN => app.pending_actions.push(AppAction::SnapWindow(3)),
                            HK_LOCK_SCREEN => app.pending_actions.push(AppAction::LockPc),
                            HK_SIRI => app.pending_actions.push(AppAction::TriggerSiri),
                            HK_CONTROL_CENTER => app.pending_actions.push(AppAction::ToggleControlCenter),
                            HK_MISSION_CONTROL => app.pending_actions.push(AppAction::ToggleMissionControl),
                            HK_STUDIO_SCREENSHOT => app.pending_actions.push(AppAction::CaptureStudioScreenshot),
                            HK_MOVE_MON_NEXT => app.pending_actions.push(AppAction::MoveWindowToMonitor(1)),
                            HK_MOVE_MON_PREV => app.pending_actions.push(AppAction::MoveWindowToMonitor(-1)),
                            HK_PERF_HUD => app.pending_actions.push(AppAction::TogglePerfHud),
                            _ => {}
                        }
                        process_actions_inner(app);
                    }
                }
            });
            LRESULT(0)
        }
        WM_OPEN_SETTINGS => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.pending_actions.push(AppAction::OpenSettings);
                        process_actions_inner(app);
                    }
                }
            });
            LRESULT(0)
        }
        WM_CLI_CMD => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        match wparam.0 {
                            1 => app.pending_actions.push(AppAction::OpenSpotlight),
                            2 => app.pending_actions.push(AppAction::OpenSpotlightClipboard),
                            3 => app.pending_actions.push(AppAction::StartColorPicker),
                            4 => app.pending_actions.push(AppAction::ToggleTaskbar),
                            5 => app.pending_actions.push(AppAction::ToggleWidgets),
                            6 => app.island.toggle_expanded(),
                            7 => app.pending_actions.push(AppAction::ToggleKeepAwake),
                            8 => app.pending_actions.push(AppAction::QuitAndRestore),
                            9 => app.pending_actions.push(AppAction::LockPc),
                            10 => app.launchpad.toggle(&app.cfg),
                            11 => app.tray_capsule.toggle_popover(app.own_pid),
                            12 => {
                                if app.alt_tab.visible {
                                    app.alt_tab.cancel();
                                } else {
                                    app.alt_tab.step_dir(app.own_pid, 0, true, app.cfg.alttab_live_previews);
                                }
                            }
                            13 => app.pending_actions.push(AppAction::ToggleControlCenter),
                            14 => {
                                app.launchpad.close();
                                app.mission_control.close();
                                app.control_center.close();
                                app.dock_preview.close();
                                app.tray_capsule.close_popover();
                                app.power_dialog.toggle();
                            }
                            15 => app.pending_actions.push(AppAction::ToggleMissionControl),
                            16 => app.osd_hud.trigger(OsdKind::Brightness(78), &app.cfg, false),
                            17 => app.settings.close(),
                            18 => app.pending_actions.push(AppAction::OpenSettingsTab(1)),
                            19 => app.pending_actions.push(AppAction::OpenSettingsTab(2)),
                            20 => app.pending_actions.push(AppAction::OpenSettingsTab(3)),
                            21 => app.snap_zones.show_demo(&app.cfg),
                            22 => {
                                let cfg_file = config::config_path().to_string_lossy().to_string();
                                app.quick_look.toggle_path(&cfg_file);
                            }
                            23 => app.pending_actions.push(AppAction::OpenSettingsTab(5)),
                            24 => {
                                if app.timer.sw_elapsed_secs > 0.0 && !app.timer.sw_running {
                                    app.timer.sw_reset();
                                    app.timer.stopwatch_mode = false;
                                    app.island.expanded = false;
                                    app.island.mark_dirty();
                                } else {
                                    app.timer.stopwatch_mode = true;
                                    app.timer.sw_elapsed_secs = 42.7;
                                    if app.timer.sw_laps.is_empty() {
                                        app.timer.sw_laps = vec![31.4, 15.2];
                                    }
                                    app.island.active_tab = island::IslandTab::Timer;
                                    app.island.expanded = true;
                                    app.island.mark_dirty();
                                }
                            }
                            25 => app.pending_actions.push(AppAction::OpenSettingsTab(0)),
                            26 => app.pending_actions.push(AppAction::OpenFinder),
                            27 => app.pending_actions.push(AppAction::OpenSettingsTab(1)),
                            28 => app.pending_actions.push(AppAction::TogglePerfHud),
                            29 => {
                                let _ = std::fs::write(
                                    config::app_data_dir().join("perf_report.txt"),
                                    format!("{}\n", motion::perf_report()),
                                );
                            }
                            30 => motion::reset_perf_stats(),
                            _ => app.pending_actions.push(AppAction::OpenSettings),
                        }
                        process_actions_inner(app);
                    }
                }
            });
            LRESULT(0)
        }
        WM_WORK_DONE => {
            let results = WORK_RESULTS.get().map(|r| std::mem::take(&mut *r.lock().unwrap_or_else(|e| e.into_inner()))).unwrap_or_default();
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        for result in results {
                            let message = match result {
                                WorkResult::Screenshot(Ok(path)) => Some(format!("{}: {}", tr(app.cfg.language, "Captura guardada", "Screenshot saved"), path)),
                                WorkResult::Screenshot(Err(e)) => Some(e),
                                WorkResult::Trash(true) => Some(tr(app.cfg.language, "Papelera vaciada", "Trash emptied").into()),
                                WorkResult::Trash(false) => None,
                                WorkResult::File(true) => None,
                                WorkResult::File(false) => Some(tr(app.cfg.language, "No se pudo mover el archivo", "Could not move file").into()),
                                WorkResult::Wallpaper { index, request, applied } => {
                                    if !wallpapers::is_current_request(request) { continue; }
                                    if applied {
                                        let accent = WALLPAPER_PRESETS[index].accent_rgb;
                                        app.cfg.active_wallpaper_preset = index;
                                        app.cfg.custom_wallpaper_path.clear();
                                        app.cfg.wallpaper_accent_rgb = accent;
                                        app.cfg.save();
                                        let mon = app.last_primary_mon;
                                        app.wallpaper_glass.ensure_fresh(
                                            &app.gfx,
                                            mon.right - mon.left,
                                            mon.bottom - mon.top,
                                            app.cfg.glass_blur,
                                            true,
                                        );
                                        app.dock.refresh_apps(&app.gfx, &app.cfg);
                                        app.widgets.mark_all_dirty();
                                        app.island.mark_dirty();
                                        app.menu_bar.mark_dirty();
                                        app.tray_capsule.mark_dirty();
                                        app.settings.dirty = true;
                                        Some(tr(app.cfg.language, "Fondo aplicado", "Wallpaper applied").into())
                                    } else {
                                        Some(tr(app.cfg.language, "No se pudo aplicar el fondo", "Could not apply wallpaper").into())
                                    }
                                }
                            };
                            if let Some(message) = message { app.island.show_toast(message, app.cfg.accent_rgb()); }
                        }
                        app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                        app.dock.sync_layout(&app.cfg);
                        app.shell_worker.request_trash_refresh();
                    }
                }
            });
            LRESULT(0)
        }
        WM_NET_UPDATED => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.net_loaded = wparam.0 == 1;
                        if app.net_loaded { app.net_retry_count = 0; }
                        app.widgets.mark_dirty(WidgetKind::Weather);
                        app.widgets.mark_dirty(WidgetKind::Stocks);
                        app.island.mark_dirty();
                    }
                }
            });
            LRESULT(0)
        }
        WM_UPDATE_STATE => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.settings.dirty = true;
                        if wparam.0 == 2 {
                            // MSI upgrade helper launched -> cleanly exit and restore Windows UI during upgrade!
                            app.pending_actions.push(AppAction::QuitAndRestore);
                            process_actions_inner(app);
                        } else if wparam.0 == 1 {
                            if let Ok(st) = app.updater.lock() {
                                match &st.status {
                                    UpdateStatus::Available(rel) => {
                                        app.island.show_toast(
                                            format!(
                                                "{} v{}",
                                                tr(app.cfg.language, "Actualización disponible:", "Update available:"),
                                                rel.version
                                            ),
                                            [48, 209, 88],
                                        );
                                    }
                                    UpdateStatus::UpToDate { .. } if !st.silent_check => {
                                        app.island.show_toast(
                                            format!(
                                                "Aether v{} {}",
                                                CURRENT_VERSION,
                                                tr(app.cfg.language, "al día", "up to date")
                                            ),
                                            [56, 189, 248],
                                        );
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_TOGGLE_LAUNCHPAD => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        unclip_cursor_if_stuck();
                        app.spotlight.close();
                        app.mission_control.close();
                        app.alt_tab.cancel();
                        app.control_center.close();
                        app.power_dialog.close();
                        app.dock_preview.close();
                        app.tray_capsule.close_popover();
                        app.launchpad.toggle(&app.cfg);
                    }
                }
            });
            LRESULT(0)
        }
        WM_ALTTAB_STEP => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.launchpad.close();
                        app.mission_control.close();
                        app.spotlight.close();
                        app.control_center.close();
                        app.power_dialog.close();
                        app.dock_preview.close();
                        app.tray_capsule.close_popover();
                        app.alt_tab.step_dir(
                            app.own_pid,
                            wparam.0 as u8,
                            false,
                            app.cfg.alttab_live_previews,
                        );
                    }
                }
            });
            LRESULT(0)
        }
        WM_ALTTAB_COMMIT => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.alt_tab.commit();
                    }
                }
            });
            LRESULT(0)
        }
        WM_ALTTAB_CANCEL => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.alt_tab.cancel();
                    }
                }
            });
            LRESULT(0)
        }
        WM_ALTTAB_CLOSE_SEL => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.alt_tab.close_selected();
                    }
                }
            });
            LRESULT(0)
        }
        WM_DESKTOP_GLASS_MENU => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        let x = (lparam.0 & 0xFFFF) as i16 as i32;
                        let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                        show_desktop_glass_context_menu(app, POINT { x, y });
                    }
                }
            });
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        let mut actions = Vec::new();
                        app.tray.handle_callback(&mut app.gfx, lparam, &app.cfg, app.keep_awake, &mut actions);
                        app.pending_actions.extend(actions);
                        process_actions_inner(app);
                    }
                }
            });
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            crate::shell::rebase_work_area();
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.dock.sync_layout(&app.cfg);
                        app.island.reposition(&app.cfg);
                        app.menu_bar.sync_config(&app.cfg);
                        app.perf_hud.reposition();
                        app.tray_capsule.sync_config(&app.cfg);
                        if app.cfg.hide_taskbar {
                            hide_windows_taskbar(
                                app.cfg.reclaim_work_area,
                                app.menu_bar.reserved_top_px(&app.cfg),
                                app.cfg.show_menu_bar && app.cfg.menu_bar_all_monitors,
                                app.own_pid,
                            );
                        } else if app.cfg.show_menu_bar {
                            let _ = apply_all_monitors_work_area(
                                false,
                                app.menu_bar.reserved_top_px(&app.cfg),
                                app.cfg.menu_bar_all_monitors,
                                app.own_pid,
                                false,
                            );
                        }
                        app.widgets.clamp_all_to_monitor(&mut app.cfg);
                        app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                    }
                }
            });
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION if wparam.0 == 0 => LRESULT(0),
        WM_ENDSESSION | WM_CLOSE => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.menu_bar.unregister_appbar();
                    }
                }
            });
            restore_all_windows_ui();
            if msg == WM_CLOSE {
                PostQuitMessage(0);
            }
            LRESULT(1)
        }
        WM_DESTROY => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.menu_bar.unregister_appbar();
                    }
                }
            });
            restore_all_windows_ui();
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let raw: Vec<_> = std::env::args_os().collect();
    let args: Vec<String> = raw.iter().map(|s| s.to_string_lossy().into_owned()).collect();
    if args.iter().any(|a| a == "--finder-agent") {
        // Aether Finder replacement is retired in favor of native Windows File Explorer: clean up & exit!
        let _ = finder::association::disable();
        return;
    }

    #[cfg(debug_assertions)]
    if args.iter().any(|a| a == "--finder-preview") ||
        std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_owned()))
            .is_some_and(|s| s == "aether-finder-preview") {
        finder_preview::run();
        return;
    }

    if let Some(pid) = args.iter().position(|a| a == "--watchdog")
        .and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<u32>().ok()) {
        use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, INFINITE};
        unsafe {
            if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                let _ = WaitForSingleObject(handle, INFINITE);
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
        }
        let marker = config::app_data_dir().join("watchdog.pid");
        if std::fs::read_to_string(&marker).ok().as_deref() == Some(&pid.to_string()) {
            crate::shell::restore_after_crash();
            let _ = std::fs::remove_file(marker);
        }
        return;
    }

    if args.iter().any(|a| a == "--restore") {
        if finder::association::disable().is_ok() { finder::notify_association_state(false); }
        restore_all_windows_ui();
        return;
    }
    if args.iter().any(|a| a == "--disable-finder") {
        match finder::association::disable() {
            Ok(()) => finder::notify_association_state(false),
            Err(e) => { diagnostics::log(&format!("Finder: {e}")); std::process::exit(1); }
        }
        return;
    }
    if args.iter().any(|a| a == "--enable-finder") {
        match finder::association::enable(true) {
            Ok(()) => finder::notify_association_state(true),
            Err(e) => { diagnostics::log(&format!("Finder: {e}")); std::process::exit(1); }
        }
        return;
    }
    if args.iter().any(|a| a == "--register-finder") {
        match finder::association::enable(false) {
            Ok(()) if finder::association::active() => finder::notify_association_state(true),
            Ok(()) => {},
            Err(e) => { diagnostics::log(&format!("Finder: {e}")); std::process::exit(1); }
        }
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--finder-path") {
        let _ = finder::association::disable();
        finder_agent::stop();
        if let Some(path) = raw.get(i + 1).map(|p| std::path::PathBuf::from(p).components().collect::<std::path::PathBuf>())
            .filter(|p| p.is_absolute()) {
            launch_path(&path.to_string_lossy(), "");
        } else {
            launch_path("explorer.exe", "");
        }
        return;
    }

    let benchmark_mode = args.iter().any(|a| a == "--benchmark");
    let no_hide_mode = args.iter().any(|a| a == "--no-hide");

    let mutex_name = wide("Local\\AetherInterface_SingleInstance_v1");
    let _mutex_handle = unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let host_cls = wide(HOST_CLASS);
        let cli_code: usize = if args.iter().any(|a| a == "--spotlight") {
            1
        } else if args.iter().any(|a| a == "--clipboard") {
            2
        } else if args.iter().any(|a| a == "--picker") {
            3
        } else if args.iter().any(|a| a == "--toggle-taskbar") {
            4
        } else if args.iter().any(|a| a == "--toggle-widgets") {
            5
        } else if args.iter().any(|a| a == "--toggle-island") {
            6
        } else if args.iter().any(|a| a == "--keep-awake" || a == "--caffeine") {
            7
        } else if args.iter().any(|a| a == "--quit") {
            8
        } else if args.iter().any(|a| a == "--lock") {
            9
        } else if args.iter().any(|a| a == "--launchpad") {
            10
        } else if args.iter().any(|a| a == "--tray-popover") {
            11
        } else if args.iter().any(|a| a == "--alttab") {
            12
        } else if args.iter().any(|a| a == "--control-center") {
            13
        } else if args.iter().any(|a| a == "--power") {
            14
        } else if args.iter().any(|a| a == "--mission-control") {
            15
        } else if args.iter().any(|a| a == "--osd-test") {
            16
        } else if args.iter().any(|a| a == "--close-settings") {
            17
        } else if args.iter().any(|a| a == "--settings-dock") {
            18
        } else if args.iter().any(|a| a == "--settings-island") {
            19
        } else if args.iter().any(|a| a == "--settings-widgets") {
            20
        } else if args.iter().any(|a| a == "--snap-zones-demo") {
            21
        } else if args.iter().any(|a| a == "--quicklook-demo") {
            22
        } else if args.iter().any(|a| a == "--settings-wallpapers") {
            23
        } else if args.iter().any(|a| a == "--island-stopwatch") {
            24
        } else if args.iter().any(|a| a == "--settings-general") {
            25
        } else if args.iter().any(|a| a == "--finder") {
            26
        } else if args.iter().any(|a| a == "--settings-appearance") {
            27
        } else if args.iter().any(|a| a == "--perf-hud") {
            28
        } else if args.iter().any(|a| a == "--perf-report") {
            29
        } else if args.iter().any(|a| a == "--perf-reset") {
            30
        } else {
            0
        };
        unsafe {
            if let Ok(existing) = FindWindowW(PCWSTR(host_cls.as_ptr()), PCWSTR::null()) {
                if !existing.0.is_null() {
                    let msg = if cli_code == 0 { WM_OPEN_SETTINGS } else { WM_CLI_CMD };
                    let _ = PostMessageW(existing, msg, WPARAM(cli_code), LPARAM(0));
                }
            }
        }
        return;
    }

    if !benchmark_mode {
        use std::os::windows::process::CommandExt;
        let pid = std::process::id().to_string();
        let marker = config::app_data_dir().join("watchdog.pid");
        if std::fs::write(&marker, &pid).is_ok() {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).args(["--watchdog", &pid])
                    .creation_flags(0x0800_0000).spawn();
            }
        }
    }
    // If `--quit` was passed when no instance is running, exit cleanly instead of launching a new instance!
    if args.iter().any(|a| a == "--quit") {
        return;
    }

    // Always ensure native Windows File Explorer owns all folders, drives, and Win+E!
    if !benchmark_mode {
        let _ = finder::association::disable();
        finder_agent::stop();
    }

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        diagnostics::log("application panic");
        restore_all_windows_ui();
        prev_hook(info);
    }));
    let _restore_guard = RestoreGuard;

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    if !benchmark_mode && !no_hide_mode && config::RecoveryState::load().is_some() {
        crate::shell::repair_legacy_desktop_view();
    }
    let mut cfg = AppConfig::load();
    if no_hide_mode {
        cfg.hide_taskbar = false;
        cfg.hide_desktop_icons = false;
        cfg.macos_desktop_icons = false;
    }

    let tb_msg_name = wide("TaskbarCreated");
    let tb_msg = unsafe { RegisterWindowMessageW(PCWSTR(tb_msg_name.as_ptr())) };
    TASKBAR_CREATED_MSG.store(tb_msg, Ordering::Relaxed);

    let host_hwnd = unsafe {
        let hinst = GetModuleHandleW(None).expect("GetModuleHandleW");
        let cls = wide(HOST_CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        CreateWindowExW(
            Default::default(),
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
        .expect("CreateWindowExW host")
    };

    unsafe {
        let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
        let _ = RegisterHotKey(host_hwnd, HK_TOGGLE_TASKBAR, mods, b'T' as u32);
        let _ = RegisterHotKey(host_hwnd, HK_TOGGLE_WIDGETS, mods, b'W' as u32);
        let _ = RegisterHotKey(host_hwnd, HK_TOGGLE_ISLAND, mods, b'I' as u32);
        let _ = RegisterHotKey(host_hwnd, HK_OPEN_SETTINGS, mods, b'S' as u32);
        let _ = RegisterHotKey(host_hwnd, HK_SPOTLIGHT, MOD_ALT | MOD_NOREPEAT, 0x20); // Alt + Space!
        let _ = RegisterHotKey(host_hwnd, HK_COLOR_PICKER, mods, b'C' as u32);
        let _ = RegisterHotKey(host_hwnd, HK_CLIPBOARD_HISTORY, mods, b'V' as u32);
        let _ = RegisterHotKey(host_hwnd, HK_SNAP_LEFT, mods, VK_LEFT.0 as u32);
        let _ = RegisterHotKey(host_hwnd, HK_SNAP_RIGHT, mods, VK_RIGHT.0 as u32);
        let _ = RegisterHotKey(host_hwnd, HK_SNAP_UP, mods, VK_UP.0 as u32);
        let _ = RegisterHotKey(host_hwnd, HK_SNAP_DOWN, mods, VK_DOWN.0 as u32);
        let _ = RegisterHotKey(host_hwnd, HK_LOCK_SCREEN, mods, b'L' as u32);
        let _ = RegisterHotKey(host_hwnd, HK_SIRI, mods, 0x20); // Ctrl + Alt + Space -> Siri!
        let _ = RegisterHotKey(host_hwnd, HK_CONTROL_CENTER, mods, b'N' as u32); // Ctrl + Alt + N -> iOS 27 Control Center!
        let _ = RegisterHotKey(host_hwnd, HK_MISSION_CONTROL, mods, b'M' as u32); // Ctrl + Alt + M -> macOS 27 Mission Control!
        let _ = RegisterHotKey(host_hwnd, HK_STUDIO_SCREENSHOT, mods, b'P' as u32); // Ctrl + Alt + P -> Studio Instant Screenshot!
        let _ = RegisterHotKey(host_hwnd, HK_MOVE_MON_NEXT, mods | MOD_SHIFT, VK_RIGHT.0 as u32); // Ctrl + Alt + Shift + → -> Move window to next monitor!
        let _ = RegisterHotKey(host_hwnd, HK_MOVE_MON_PREV, mods | MOD_SHIFT, VK_LEFT.0 as u32); // Ctrl + Alt + Shift + ← -> Move window to prev monitor!
        let _ = RegisterHotKey(host_hwnd, HK_PERF_HUD, mods | MOD_SHIFT, b'F' as u32); // Ctrl + Alt + Shift + F -> Live V7 Perf HUD!
    }
    if !benchmark_mode {
        cleanup_legacy_aether_cache();
    }

    let own_pid = unsafe { GetCurrentProcessId() };
    snapshot_original_work_areas_if_unset();

    let gfx = GfxContext::new_with_gpu(cfg.gpu_compositor).expect("Direct2D/Compositor init failed");
    let dock = DockWindow::new(&gfx, &cfg).expect("DockWindow init failed");
    let dock_preview = DockHoverPreview::new().expect("DockHoverPreview init failed");
    let menu_bar = MenuBarWindow::new(&cfg).expect("MenuBarWindow init failed");
    let mut island = IslandWindow::new(&gfx, &cfg).expect("IslandWindow init failed");
    let mission_control = MissionControlWindow::new().expect("MissionControlWindow init failed");
    let osd_hud = OsdHudWindow::new().expect("OsdHudWindow init failed");
    let mut perf_hud = PerfHudWindow::new().expect("PerfHudWindow init failed");
    if args.iter().any(|a| a == "--perf-hud") {
        perf_hud.show();
    }
    motion::set_reduce_motion(cfg.reduce_motion || system_prefers_reduced_motion());
    let mut widgets = WidgetManager::new();
    let init_power_plan = query_active_power_plan();
    widgets.set_active_power_plan(init_power_plan);
    island.active_power_plan = init_power_plan;
    widgets.sync_with_config(&gfx, &cfg);
    let mut desktop_icons = DesktopIconManager::new();
    desktop_icons.sync_with_config(&gfx, &mut cfg);
    let settings = SettingsWindow::new(&gfx, &cfg).expect("SettingsWindow init failed");
    let spotlight = SpotlightWindow::new().expect("SpotlightWindow init failed");
    let mut launchpad = LaunchpadWindow::new().expect("LaunchpadWindow init failed");
    let alt_tab = AltTabSwitcher::new().expect("AltTabSwitcher init failed");
    let control_center = ControlCenterWindow::new().expect("ControlCenterWindow init failed");
    let power_dialog = PowerDialogWindow::new().expect("PowerDialogWindow init failed");
    let quick_look = QuickLookWindow::new().expect("QuickLookWindow init failed");
    let finder = FinderWindow::new().expect("FinderWindow init failed");
    let snap_ghost = SnapGhostOverlay::new().expect("SnapGhostOverlay init failed");
    let snap_zones = SnapZonesBar::new().expect("SnapZonesBar init failed");
    let tray_capsule = TrayCapsuleWindow::new(&cfg).expect("TrayCapsuleWindow init failed");
    let downloads_stack = DownloadsStackPopup::new().expect("DownloadsStackPopup init failed");
    let color_picker = ColorPickerLoupe::new().expect("ColorPickerLoupe init failed");
    let lock_screen = LockScreenWindow::new().expect("LockScreenWindow init failed");
    let mut wallpaper_glass = WallpaperGlassCache::new();
    let init_mon = get_primary_monitor_rect();
    wallpaper_glass.ensure_fresh(
        &gfx,
        init_mon.right - init_mon.left,
        init_mon.bottom - init_mon.top,
        cfg.glass_blur,
        true,
    );
    let mut siri = SiriService::new(
        cfg.siri_enabled && !benchmark_mode,
        cfg.siri_wake_word,
        cfg.siri_sensitivity,
        cfg.siri_voice_reply,
        cfg.language,
    );
    if !benchmark_mode {
        let installed_names = launchpad.installed_app_names();
        siri.set_installed_apps(&installed_names);
    }
    let tray = TrayIcon::new(host_hwnd);
    let hooks = if benchmark_mode {
        None
    } else {
        Some(ShellHooks::install(
            host_hwnd,
            cfg.macos_start_menu,
            cfg.block_win_key_in_games,
            cfg.custom_desktop_menu,
            cfg.macos_alt_tab,
        ))
    };
    let media_svc = MediaAudioService::start();

    if cfg.hide_taskbar {
        hide_windows_taskbar(
            cfg.reclaim_work_area,
            menu_bar.reserved_top_px(&cfg),
            cfg.show_menu_bar && cfg.menu_bar_all_monitors,
            own_pid,
        );
    } else if cfg.show_menu_bar {
        let _ = apply_all_monitors_work_area(
            false,
            menu_bar.reserved_top_px(&cfg),
            cfg.menu_bar_all_monitors,
            own_pid,
            false,
        );
    }
    if cfg.hide_desktop_icons || cfg.macos_desktop_icons {
        set_desktop_icons_visible(false);
    }
    if !benchmark_mode {
        resume_wallpaper_engine_if_running();
    }
    if cfg.start_with_windows {
        set_start_with_windows(true);
    }
    if cfg.macos_cursor && !benchmark_mode {
        macos_cursor::apply_macos_cursors(cfg.cursor_scale);
    }
    if cfg.night_shift_enabled && !benchmark_mode {
        gamma_filter::apply_night_shift(true, cfg.night_shift_strength);
    }

    let net = Arc::new(Mutex::new(SharedNetState {
        weather: net_data::WeatherData::default(),
        stocks: default_stocks(&cfg.stock_tickers),
    }));
    spawn_net_fetch(
        host_hwnd,
        Arc::clone(&net),
        cfg.weather_city.clone(),
        cfg.stock_tickers.clone(),
        cfg.language,
    );

    let updater = Arc::new(Mutex::new(SharedUpdateState::default()));
    if cfg.auto_check_updates && !benchmark_mode {
        spawn_update_check(
            host_hwnd,
            WM_UPDATE_STATE,
            Arc::clone(&updater),
            cfg.update_feed_url.clone(),
            cfg.language,
            true,
        );
    }

    let primary_mon = get_primary_monitor_rect();
    let shell_worker = ShellWorker::start(ShellWorkerConfig {
        own_pid,
        dock_monitor: dock.active_monitor_rect(),
        dock_zone_top_px: dock.dock_zone_top_px(&cfg),
        dock_dodge_windows: cfg.dock_dodge_windows,
        dock_auto_hide_fullscreen: cfg.dock_auto_hide_fullscreen,
        bar_height_px: menu_bar.bar_height_px(),
        secondary_monitors: menu_bar.secondary_monitor_rects(),
        poll_trash: cfg.dock_show_trash || cfg.macos_desktop_icons,
        app_cfg: cfg.clone(),
    });
    let shell_snap = ShellSnapshot::initial(primary_mon);

    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
    }
    let now = Instant::now();
    let app = Box::new(AppState {
        host_hwnd,
        own_pid,
        gfx,
        cfg,
        dock,
        dock_preview,
        island,
        menu_bar,
        mission_control,
        osd_hud,
        perf_hud,
        widgets,
        desktop_icons,
        settings,
        spotlight,
        launchpad,
        alt_tab,
        control_center,
        power_dialog,
        quick_look,
        finder,
        snap_ghost,
        snap_zones,
        tray_capsule,
        downloads_stack,
        color_picker,
        lock_screen,
        wallpaper_glass,
        siri,
        tray,
        _hooks: hooks,
        shell_worker,
        shell_snap,
        last_fast_gen: 0,
        last_dock_gen: 0,
        last_trash_gen: 0,
        media_svc,
        timer: SharedTimer::default(),
        net,
        updater,
        net_loaded: false,
        net_retry_count: 0,
        pending_actions: Vec::new(),
        started_at: now,
        prewarm_done: false,
        deep_warm_done: false,
        last_housekeeping: now - Duration::from_secs(1),
        last_primary_mon: primary_mon,
        last_net_refresh: now,
        hot_corner_state: None,
        should_dodge_dock: false,
        active_app_name: "Escritorio".to_string(),
        overlap_top_bar: false,
        is_true_fullscreen: false,
        prev_true_fullscreen: false,
        keep_awake: false,
        last_mic_muted: None,
        avg_frame_ms: 0.38,
        benchmark_until: if benchmark_mode {
            Some(now + Duration::from_secs(4))
        } else {
            None
        },
        bench_frames: 0,
        bench_render_us_total: 0,
    });

    APP.with(|cell| {
        *cell.borrow_mut() = Some(app);
    });
    if args.iter().any(|a| a == "--finder") {
        launch_path("explorer.exe", "");
    }

    // Hybrid 240 Hz VSync (`DwmFlush`) + Zero-CPU Blocking Idle Loop
    unsafe {
        let _ = SetTimer(host_hwnd, TIMER_IDLE_ID, 50, None);
        let mut msg = MSG::default();
        let mut quit = false;
        let mut high_res_active = false;

        while !quit {
            if is_any_animating() || is_any_dirty() || benchmark_mode {
                if !high_res_active {
                    timeBeginPeriod(1);
                    high_res_active = true;
                }
                motion::set_hot_loop(true);
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if quit {
                    break;
                }
                let still_anim = APP.with(|cell| {
                    cell.try_borrow_mut()
                        .ok()
                        .and_then(|mut o| o.as_deref_mut().map(tick_frame))
                        .unwrap_or(false)
                });
                if still_anim || is_any_dirty() || benchmark_mode {
                    let _ = DwmFlush();
                }
            } else {
                motion::set_hot_loop(false);
                if high_res_active {
                    timeEndPeriod(1);
                    high_res_active = false;
                }
                if GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                } else {
                    quit = true;
                }
            }
        }

        if high_res_active {
            timeEndPeriod(1);
        }
        let _ = KillTimer(host_hwnd, TIMER_IDLE_ID);
        let _ = UnregisterHotKey(host_hwnd, HK_TOGGLE_TASKBAR);
        let _ = UnregisterHotKey(host_hwnd, HK_TOGGLE_WIDGETS);
        let _ = UnregisterHotKey(host_hwnd, HK_TOGGLE_ISLAND);
        let _ = UnregisterHotKey(host_hwnd, HK_OPEN_SETTINGS);
        let _ = UnregisterHotKey(host_hwnd, HK_SPOTLIGHT);
        let _ = UnregisterHotKey(host_hwnd, HK_COLOR_PICKER);
        let _ = UnregisterHotKey(host_hwnd, HK_CLIPBOARD_HISTORY);
        let _ = UnregisterHotKey(host_hwnd, HK_SNAP_LEFT);
        let _ = UnregisterHotKey(host_hwnd, HK_SNAP_RIGHT);
        let _ = UnregisterHotKey(host_hwnd, HK_SNAP_UP);
        let _ = UnregisterHotKey(host_hwnd, HK_SNAP_DOWN);
        let _ = UnregisterHotKey(host_hwnd, HK_LOCK_SCREEN);
        let _ = UnregisterHotKey(host_hwnd, HK_SIRI);
        let _ = UnregisterHotKey(host_hwnd, HK_CONTROL_CENTER);
        let _ = UnregisterHotKey(host_hwnd, HK_MISSION_CONTROL);
        let _ = UnregisterHotKey(host_hwnd, HK_STUDIO_SCREENSHOT);
        let _ = UnregisterHotKey(host_hwnd, HK_MOVE_MON_NEXT);
        let _ = UnregisterHotKey(host_hwnd, HK_MOVE_MON_PREV);
        let _ = UnregisterHotKey(host_hwnd, HK_PERF_HUD);
    }

    APP.with(|cell| {
        if let Some(mut app) = cell.borrow_mut().take() {
            app.menu_bar.unregister_appbar();
            app.shell_worker.stop();
            app.siri.stop_worker();
            app.media_svc.send(AudioCommand::Shutdown);
        }
    });
    restore_all_windows_ui();
    unsafe {
        CoUninitialize();
    }
}

/// Executes ALL 100+ local iPhone/macOS Siri 2.0 voice & text commands (including chained multi-step commands!).
mod siri_commands;
use siri_commands::*;
fn show_desktop_glass_context_menu(app: &mut AppState, pt: POINT) {
    let lang = app.cfg.language;
    let items = vec![
        GlassMenuItem::item(1, tr(lang, "Nueva carpeta", "New Folder")),
        GlassMenuItem::item(2, tr(lang, "Nuevo documento de texto", "New Text Document")),
        GlassMenuItem::separator(),
        GlassMenuItem::item(3, tr(lang, "Ordenar iconos (macOS)", "Clean Up Icons (macOS)")),
        GlassMenuItem::item(4, tr(lang, "Actualizar escritorio", "Refresh Desktop")),
        GlassMenuItem::checked(15, tr(lang, "Iconos pequeños (84%)", "Small Icons (84%)"), app.cfg.desktop_icon_scale < 0.92),
        GlassMenuItem::checked(16, tr(lang, "Iconos medianos (100%)", "Medium Icons (100%)"), (app.cfg.desktop_icon_scale - 1.0).abs() <= 0.08),
        GlassMenuItem::checked(17, tr(lang, "Iconos grandes (120%)", "Large Icons (120%)"), app.cfg.desktop_icon_scale > 1.08),
        GlassMenuItem::checked(
            5,
            tr(lang, "Mostrar iconos del escritorio", "Show Desktop Icons"),
            !app.cfg.hide_desktop_icons,
        ),
        GlassMenuItem::checked(
            6,
            tr(lang, "Mostrar Widgets iPhone", "Show iPhone Widgets"),
            app.cfg.show_widgets,
        )
        .with_shortcut("Ctrl+Alt+W"),
        GlassMenuItem::separator(),
        GlassMenuItem::item(7, tr(lang, "Cambiar fondo 4K UHD...", "Change 4K UHD Wallpaper...")),
        GlassMenuItem::item(8, tr(lang, "Configuración de pantalla", "Display Settings")),
        GlassMenuItem::item(9, tr(lang, "Abrir en Terminal", "Open in Terminal")),
        GlassMenuItem::separator(),
        GlassMenuItem::item(10, tr(lang, "✦ Activar «Oye Siri»", "✦ Activate «Hey Siri»"))
            .with_shortcut("Ctrl+Alt+Space"),
        GlassMenuItem::item(13, tr(lang, "Centro de Control iOS 26", "iOS 26 Control Center"))
            .with_shortcut("Ctrl+Alt+N"),
        GlassMenuItem::item(14, "Mission Control (Exposé)")
            .with_shortcut("Ctrl+Alt+M"),
        GlassMenuItem::item(11, tr(lang, "Abrir Launchpad (Aplicaciones)", "Open Launchpad (Apps)"))
            .with_shortcut("Win"),
        GlassMenuItem::item(12, tr(lang, "Ajustes de Aether...", "Aether Settings..."))
            .with_shortcut("Ctrl+Alt+S"),
    ];

    let Some(cmd) = show_glass_context_menu(&mut app.gfx, pt, app.cfg.accent_rgb(), &items) else {
        return;
    };
    let desktop_dir = crate::shell::known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop);

    match cmd {
        1 => {
            if let Some(dir) = desktop_dir {
                let base = tr(lang, "Nueva carpeta", "New Folder");
                let mut target = dir.join(base);
                let mut n = 2u32;
                while target.exists() && n < 200 {
                    target = dir.join(format!("{} ({})", base, n));
                    n += 1;
                }
                if std::fs::create_dir_all(&target).is_ok() {
                    app.pending_actions.push(AppAction::SyncDesktopIcons);
                    app.island.show_toast(
                        tr(lang, "Nueva carpeta creada", "New folder created").into(),
                        [48, 209, 88],
                    );
                }
            }
        }
        2 => {
            if let Some(dir) = desktop_dir {
                let base = tr(lang, "Nuevo documento", "New Document");
                let mut target = dir.join(format!("{}.txt", base));
                let mut n = 2u32;
                while target.exists() && n < 200 {
                    target = dir.join(format!("{} ({}).txt", base, n));
                    n += 1;
                }
                if std::fs::write(&target, "").is_ok() {
                    app.pending_actions.push(AppAction::SyncDesktopIcons);
                    app.island.show_toast(
                        tr(lang, "Nuevo documento creado", "New text file created").into(),
                        [56, 189, 248],
                    );
                }
            }
        }
        3 => app.pending_actions.push(AppAction::ArrangeDesktopIcons),
        4 => {
            app.pending_actions.push(AppAction::SyncDesktopIcons);
            app.island.show_toast(
                tr(lang, "Escritorio actualizado", "Desktop refreshed").into(),
                app.cfg.accent_rgb(),
            );
        }
        5 => app.pending_actions.push(AppAction::ToggleDesktopIcons),
        6 => app.pending_actions.push(AppAction::ToggleWidgets),
        7 => app.pending_actions.push(AppAction::OpenSettingsTab(4)),
        8 => launch_path("ms-settings:display", ""),
        9 => {
            if let Some(dir) = desktop_dir {
                launch_path("wt.exe", &format!("-d \"{}\"", dir.display()));
            } else {
                launch_path("wt.exe", "");
            }
        }
        10 => app.pending_actions.push(AppAction::TriggerSiri),
        11 => app.launchpad.open(&app.cfg),
        12 => app.pending_actions.push(AppAction::OpenSettings),
        13 => app.pending_actions.push(AppAction::ToggleControlCenter),
        14 => app.pending_actions.push(AppAction::ToggleMissionControl),
        15 => app.pending_actions.push(AppAction::SetDesktopIconScale(0.84)),
        16 => app.pending_actions.push(AppAction::SetDesktopIconScale(1.0)),
        17 => app.pending_actions.push(AppAction::SetDesktopIconScale(1.20)),
        _ => {}
    }
    process_actions_inner(app);
}
