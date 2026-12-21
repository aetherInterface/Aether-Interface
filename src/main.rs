#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alt_tab;
mod color_picker;
mod config;
mod context_menu;
mod control_center;
mod desktop_icons;
mod dock;
mod dock_preview;
mod gamma_filter;
mod gfx;
mod hooks;
mod icons_vec;
mod island;
mod launchpad;
mod lock_screen;
mod macos_cursor;
mod media_audio;
mod menu_bar;
mod mission_control;
mod net_data;
mod osd_hud;
mod power_dialog;
mod quick_look;
mod settings;
mod shared;
mod shell;
mod siri;
mod snap_preview;
mod snap_zones;
mod spotlight;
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
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, GetCurrentProcessId};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_DOWN, VK_LEFT,
    VK_RIGHT, VK_UP,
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
    default_widget_placements, tr, AppConfig, CustomPin, DockMaterial, Language, LockClockStyle,
    ReminderItem, WidgetKind, WidgetSize,
};
use crate::context_menu::{show_glass_context_menu, GlassMenuItem};
use crate::control_center::ControlCenterWindow;
use crate::desktop_icons::DesktopIconManager;
use crate::dock::DockWindow;
use crate::dock_preview::DockHoverPreview;
use crate::gfx::{open_file_dialog, save_file_dialog, wide, GfxContext};
use crate::hooks::{
    ShellHooks, WM_ALTTAB_CANCEL, WM_ALTTAB_CLOSE_SEL, WM_ALTTAB_COMMIT, WM_ALTTAB_STEP,
    WM_DESKTOP_GLASS_MENU, WM_TOGGLE_LAUNCHPAD,
};
use crate::island::IslandWindow;
use crate::launchpad::LaunchpadWindow;
use crate::lock_screen::{format_iphone_date, LockScreenWindow};
use crate::media_audio::{format_net_speed, AudioCommand, MediaAudioService};
use crate::menu_bar::MenuBarWindow;
use crate::mission_control::MissionControlWindow;
use crate::net_data::{default_stocks, fetch_stock_quote, fetch_weather, url_encode_simple};
use crate::osd_hud::{OsdHudWindow, OsdKind};
use crate::power_dialog::PowerDialogWindow;
use crate::quick_look::QuickLookWindow;
use crate::settings::{SettingsTab, SettingsWindow};
use crate::shared::{AppAction, SharedNetState, SharedTimer};
use crate::shell::{
    capture_primary_screen_png_and_clipboard, cleanup_legacy_aether_cache, collect_open_windows,
    copy_text_to_clipboard, empty_recycle_bin, enforce_desktop_icons_hidden_if_enabled,
    enforce_taskbar_hidden_if_enabled, focus_window_hwnd, foreground_top_bar_info,
    get_cursor_monitor_rect, get_primary_monitor_rect, hide_windows_taskbar, idle_time_secs,
    is_foreground_true_fullscreen, launch_path, launch_snipping_tool, lock_workstation,
    open_recycle_bin, query_active_power_plan, restore_all_windows_ui, restore_windows_taskbar,
    resume_wallpaper_engine_if_running, set_desktop_icons_visible, set_keep_awake,
    set_start_with_windows, set_windows_power_plan, should_dock_auto_hide, snap_foreground_window,
    snap_window_hwnd, unclip_cursor_if_stuck,
};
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

struct RestoreGuard;
impl Drop for RestoreGuard {
    fn drop(&mut self) {
        set_keep_awake(false);
        gamma_filter::restore_neutral_gamma();
        restore_all_windows_ui();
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
    widgets: WidgetManager,
    desktop_icons: DesktopIconManager,
    settings: SettingsWindow,
    spotlight: SpotlightWindow,
    launchpad: LaunchpadWindow,
    alt_tab: AltTabSwitcher,
    control_center: ControlCenterWindow,
    power_dialog: PowerDialogWindow,
    quick_look: QuickLookWindow,
    snap_ghost: SnapGhostOverlay,
    snap_zones: SnapZonesBar,
    tray_capsule: TrayCapsuleWindow,
    downloads_stack: DownloadsStackPopup,
    color_picker: ColorPickerLoupe,
    lock_screen: LockScreenWindow,
    siri: SiriService,
    tray: TrayIcon,
    _hooks: Option<ShellHooks>,
    media_svc: MediaAudioService,
    timer: SharedTimer,
    net: Arc<Mutex<SharedNetState>>,
    updater: Arc<Mutex<SharedUpdateState>>,
    net_loaded: bool,
    net_retry_count: u8,
    pending_actions: Vec<AppAction>,

    last_fast_win_check: Instant,
    last_housekeeping: Instant,
    last_primary_mon: windows::Win32::Foundation::RECT,
    initial_ws_trimmed: bool,
    startup_instant: Instant,
    last_net_refresh: Instant,
    hot_corner_state: Option<(u8, Instant, bool)>,
    should_dodge_dock: bool,
    active_app_name: String,
    overlap_top_bar: bool,
    is_true_fullscreen: bool,
    prev_true_fullscreen: bool,
    keep_awake: bool,
    last_mic_muted: Option<bool>,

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
    let hwnd_val = host_hwnd.0 as isize;
    std::thread::spawn(move || {
        let wx = fetch_weather(&city, lang);
        let mut quotes = Vec::new();
        for sym in &tickers {
            if let Some(q) = fetch_stock_quote(sym) {
                quotes.push(q);
            }
        }
        if let Ok(mut st) = net.lock() {
            if let Some(w) = wx {
                st.weather = w;
            }
            if !quotes.is_empty() {
                st.stocks = quotes;
            }
        }
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_val as *mut _),
                WM_NET_UPDATED,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn process_actions_inner(app: &mut AppState) {
    let actions = std::mem::take(&mut app.pending_actions);
    for act in actions {
        match act {
            AppAction::OpenSettings => {
                if app.lock_screen.is_open() { continue; }
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                app.settings.open(&app.cfg, None);
            }
            AppAction::OpenSettingsTab(idx) => {
                if app.lock_screen.is_open() { continue; }
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                let tab = match idx {
                    1 => SettingsTab::Dock,
                    2 => SettingsTab::Island,
                    3 => SettingsTab::Widgets,
                    4 => SettingsTab::Wallpapers,
                    5 => SettingsTab::Updates,
                    _ => SettingsTab::General,
                };
                app.settings.open(&app.cfg, Some(tab));
            }
            AppAction::OpenSpotlight => {
                if app.lock_screen.is_open() { continue; }
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                app.spotlight.toggle(&app.cfg, app.own_pid);
            }
            AppAction::OpenSpotlightClipboard => {
                if app.lock_screen.is_open() { continue; }
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.dock_preview.close();
                app.spotlight.open_with_query(&app.cfg, app.own_pid, "clip ");
            }
            AppAction::ToggleControlCenter => {
                if app.lock_screen.is_open() { continue; }
                app.launchpad.close();
                app.mission_control.close();
                app.power_dialog.close();
                app.dock_preview.close();
                app.tray_capsule.close_popover();
                app.control_center.toggle(&app.cfg);
            }
            AppAction::ToggleTrayPopover => {
                if app.lock_screen.is_open() { continue; }
                app.control_center.close();
                app.spotlight.close();
                app.tray_capsule.toggle_popover(app.own_pid);
            }
            AppAction::SetPowerPlan(plan) => {
                set_windows_power_plan(plan);
                app.widgets.set_active_power_plan(plan);
                app.island.active_power_plan = plan;
                app.island.mark_dirty();
                app.osd_hud.trigger(OsdKind::PowerPlan(plan), &app.cfg, false);
                app.island.show_toast(
                    format!("{}: {}", tr(app.cfg.language, "Plan", "Power"), plan.label(app.cfg.language)),
                    plan.accent_rgb(),
                );
            }
            AppAction::ResetAllDefaults => {
                let lang_keep = app.cfg.language;
                app.cfg = AppConfig::default();
                app.cfg.language = lang_keep;
                app.cfg.save();
                app.pending_actions.push(AppAction::ApplyConfigChanges);
                app.pending_actions.push(AppAction::SyncWidgetsVisibility);
                app.pending_actions.push(AppAction::ApplyNightShiftStrength);
                app.pending_actions.push(AppAction::ApplyMacosCursorScale);
                app.pending_actions.push(AppAction::SyncSiriConfig);
                app.settings.dirty = true;
                app.island.show_toast(
                    tr(app.cfg.language, "Ajustes restablecidos de fábrica", "All defaults restored").into(),
                    [48, 209, 88],
                );
            }
            AppAction::ToggleMissionControl => {
                if app.lock_screen.is_open() { continue; }
                app.launchpad.close();
                app.spotlight.close();
                app.alt_tab.cancel();
                app.control_center.close();
                app.power_dialog.close();
                app.dock_preview.close();
                app.tray_capsule.close_popover();
                app.mission_control.toggle(app.own_pid);
            }
            AppAction::OpenPowerDialog => {
                app.launchpad.close();
                app.mission_control.close();
                app.control_center.close();
                app.dock_preview.close();
                app.tray_capsule.close_popover();
                app.power_dialog.open();
            }
            AppAction::PowerSleep => {
                launch_path("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0");
            }
            AppAction::PowerRestart => {
                restore_all_windows_ui();
                launch_path("shutdown.exe", "/r /t 0");
            }
            AppAction::PowerShutdown => {
                restore_all_windows_ui();
                launch_path("shutdown.exe", "/s /t 0");
            }
            AppAction::ToggleDoNotDisturb => {
                app.cfg.dnd_enabled = !app.cfg.dnd_enabled;
                app.cfg.save();
                app.control_center.dirty = true;
                app.menu_bar.mark_dirty();
                app.osd_hud
                    .trigger(OsdKind::FocusDnd(app.cfg.dnd_enabled), &app.cfg, app.is_true_fullscreen);
                app.island.show_toast(
                    if app.cfg.dnd_enabled {
                        tr(app.cfg.language, "No Molestar activado", "Do Not Disturb ON").into()
                    } else {
                        tr(app.cfg.language, "No Molestar desactivado", "Do Not Disturb OFF").into()
                    },
                    [138, 92, 255],
                );
            }
            AppAction::ToggleNightShift => {
                app.cfg.night_shift_enabled = !app.cfg.night_shift_enabled;
                app.cfg.save();
                gamma_filter::apply_night_shift(app.cfg.night_shift_enabled, app.cfg.night_shift_strength);
                app.control_center.dirty = true;
                app.settings.dirty = true;
                app.menu_bar.mark_dirty();
                app.widgets.mark_dirty(WidgetKind::GamingHub);
                app.osd_hud.trigger(
                    OsdKind::NightShift(app.cfg.night_shift_enabled),
                    &app.cfg,
                    app.is_true_fullscreen,
                );
                app.island.show_toast(
                    if app.cfg.night_shift_enabled {
                        tr(app.cfg.language, "Luz Nocturna activada (filtro cálido)", "Night Shift enabled (warm filter)").into()
                    } else {
                        tr(app.cfg.language, "Luz Nocturna desactivada", "Night Shift OFF").into()
                    },
                    [255, 168, 48],
                );
            }
            AppAction::ToggleTempUnit => {
                app.cfg.use_fahrenheit = !app.cfg.use_fahrenheit;
                app.cfg.save();
                app.widgets.mark_dirty(WidgetKind::Weather);
                app.island.mark_dirty();
                app.island.show_toast(
                    if app.cfg.use_fahrenheit {
                        tr(app.cfg.language, "Temperatura en Fahrenheit (°F)", "Temperature in Fahrenheit (°F)").into()
                    } else {
                        tr(app.cfg.language, "Temperatura en Celsius (°C)", "Temperature in Celsius (°C)").into()
                    },
                    [56, 189, 248],
                );
            }
            AppAction::ApplyNightShiftStrength => {
                if app.cfg.night_shift_enabled {
                    gamma_filter::apply_night_shift(true, app.cfg.night_shift_strength);
                }
                app.control_center.dirty = true;
                app.settings.dirty = true;
                app.menu_bar.mark_dirty();
                app.widgets.mark_dirty(WidgetKind::GamingHub);
            }
            AppAction::ToggleGameModeWinLock => {
                app.cfg.block_win_key_in_games = !app.cfg.block_win_key_in_games;
                app.cfg.save();
                ShellHooks::update_flags(
                    app.cfg.macos_start_menu,
                    app.cfg.block_win_key_in_games,
                    app.cfg.custom_desktop_menu,
                    app.cfg.macos_alt_tab,
                    app.is_true_fullscreen,
                );
                app.widgets.mark_dirty(WidgetKind::GamingHub);
                app.control_center.dirty = true;
                app.menu_bar.mark_dirty();
                app.settings.dirty = true;
                app.osd_hud.trigger(
                    OsdKind::GameMode(app.cfg.block_win_key_in_games),
                    &app.cfg,
                    app.is_true_fullscreen,
                );
                app.island.show_toast(
                    if app.cfg.block_win_key_in_games {
                        tr(app.cfg.language, "Modo Juego ON (Win bloqueada)", "Game Mode ON (Win Locked)").into()
                    } else {
                        tr(app.cfg.language, "Modo Juego desactivado", "Game Mode OFF").into()
                    },
                    if app.cfg.block_win_key_in_games { [48, 209, 88] } else { [142, 152, 174] },
                );
            }
            AppAction::ExecuteSiriText(cmd) => {
                execute_siri_command(app, &cmd);
            }
            AppAction::RecordLaunchpadRecent(name) => {
                app.cfg
                    .recent_launchpad_apps
                    .retain(|x| !x.eq_ignore_ascii_case(&name));
                app.cfg.recent_launchpad_apps.insert(0, name);
                app.cfg.recent_launchpad_apps.truncate(12);
                app.cfg.save();
            }
            AppAction::ApplyQuickProfile(pid) => {
                match pid {
                    0 => {
                        // Gaming 0% Impacto
                        app.cfg.block_win_key_in_games = true;
                        app.cfg.dock_auto_hide_fullscreen = true;
                        app.cfg.dock_dodge_windows = true;
                        app.cfg.show_widgets = false;
                        app.cfg.show_menu_bar = false;
                        app.cfg.show_osd_hud = false;
                        app.cfg.alttab_live_previews = true;
                        app.island.show_toast(
                            tr(app.cfg.language, "Perfil Gaming 0% aplicado", "Gaming 0% profile applied").into(),
                            [48, 209, 88],
                        );
                    }
                    1 => {
                        // macOS 26 Completo
                        app.cfg.hide_taskbar = true;
                        app.cfg.hide_desktop_icons = false;
                        app.cfg.macos_desktop_icons = true;
                        app.cfg.show_dock = true;
                        app.cfg.dock_always_auto_hide = false;
                        app.cfg.dock_hover_previews = true;
                        app.cfg.show_island = true;
                        app.cfg.show_menu_bar = true;
                        app.cfg.show_osd_hud = true;
                        app.cfg.show_widgets = true;
                        app.cfg.macos_start_menu = true;
                        app.cfg.macos_alt_tab = true;
                        app.cfg.alttab_live_previews = true;
                        app.cfg.custom_desktop_menu = true;
                        app.cfg.show_tray_capsule = true;
                        app.cfg.iphone_lock_screen = true;
                        app.cfg.lock_clock_style = LockClockStyle::LiquidGlass;
                        app.cfg.dock_material = DockMaterial::LiquidGlass;
                        app.island.show_toast(
                            tr(app.cfg.language, "Perfil ❖ macOS 27 Studio aplicado", "❖ macOS 27 Studio profile applied").into(),
                            app.cfg.accent_rgb(),
                        );
                    }
                    _ => {
                        // Minimal Zen
                        app.cfg.hide_taskbar = true;
                        app.cfg.hide_desktop_icons = true;
                        app.cfg.show_widgets = false;
                        app.cfg.show_dock = true;
                        app.cfg.dock_always_auto_hide = true;
                        app.cfg.show_island = true;
                        app.island.show_toast(
                            tr(app.cfg.language, "Perfil ◌ Minimal Zen aplicado", "◌ Minimal Zen profile applied").into(),
                            [162, 118, 255],
                        );
                    }
                }
                app.cfg.save();
                let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                set_desktop_icons_visible(show_win_icons);
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.dock.set_visible(app.cfg.show_dock);
                app.island.set_visible(app.cfg.show_island);
                app.pending_actions.push(AppAction::ApplyConfigChanges);
            }
            AppAction::StartColorPicker => {
                app.color_picker.start();
            }
            AppAction::ToggleKeepAwake => {
                app.keep_awake = !app.keep_awake;
                set_keep_awake(app.keep_awake);
                app.island.keep_awake = app.keep_awake;
                app.island.show_toast(
                    if app.keep_awake {
                        tr(app.cfg.language, "Modo Café: PC siempre despierto", "Caffeine: Keep PC Awake ON").into()
                    } else {
                        tr(app.cfg.language, "Modo Café desactivado", "Caffeine: Keep Awake OFF").into()
                    },
                    if app.keep_awake { [255, 159, 10] } else { [142, 152, 174] },
                );
            }
            AppAction::SnapWindow(mode) => {
                if let Some(target_rc) = snap_foreground_window(app.own_pid, mode) {
                    let msg = snap_mode_label(app.cfg.language, mode);
                    app.snap_ghost.flash(&mut app.gfx, target_rc, app.cfg.accent_rgb(), msg);
                    app.island.show_toast(msg.into(), app.cfg.accent_rgb());
                }
            }
            AppAction::ToggleDownloadsStack(anchor_x) => {
                let top_px = app.dock.dock_zone_top_px(&app.cfg);
                app.downloads_stack.toggle_at(anchor_x, top_px);
            }
            AppAction::ToggleTaskbar => {
                app.cfg.hide_taskbar = !app.cfg.hide_taskbar;
                app.cfg.save();
                if app.cfg.hide_taskbar {
                    hide_windows_taskbar(app.cfg.reclaim_work_area);
                    app.island.show_toast(
                        tr(app.cfg.language, "Barra de Windows oculta", "Windows Taskbar hidden").into(),
                        [56, 189, 248],
                    );
                } else {
                    restore_windows_taskbar();
                    app.island.show_toast(
                        tr(app.cfg.language, "Barra de Windows visible", "Windows Taskbar restored").into(),
                        [48, 209, 88],
                    );
                }
                app.settings.dirty = true;
            }
            AppAction::ToggleDesktopIcons => {
                app.cfg.hide_desktop_icons = !app.cfg.hide_desktop_icons;
                app.cfg.save();
                let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                set_desktop_icons_visible(show_win_icons);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.island.show_toast(
                    if app.cfg.hide_desktop_icons {
                        tr(app.cfg.language, "Iconos ocultos", "Desktop icons hidden").into()
                    } else {
                        tr(app.cfg.language, "Iconos visibles", "Desktop icons visible").into()
                    },
                    [175, 82, 222],
                );
                app.settings.dirty = true;
            }
            AppAction::ToggleMacDesktopIcons => {
                app.cfg.macos_desktop_icons = !app.cfg.macos_desktop_icons;
                app.cfg.save();
                let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                set_desktop_icons_visible(show_win_icons);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.island.show_toast(
                    if app.cfg.macos_desktop_icons {
                        tr(app.cfg.language, "Iconos de escritorio macOS activados", "macOS Desktop Icons enabled").into()
                    } else {
                        tr(app.cfg.language, "Iconos nativos de Windows restaurados", "Native Windows Icons restored").into()
                    },
                    app.cfg.accent_rgb(),
                );
                app.settings.dirty = true;
            }
            AppAction::SyncDesktopIcons => {
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
            }
            AppAction::ArrangeDesktopIcons => {
                app.desktop_icons.auto_arrange(&mut app.cfg);
                app.island.show_toast(
                    tr(app.cfg.language, "Iconos ordenados (estilo macOS)", "Icons arranged (macOS)").into(),
                    app.cfg.accent_rgb(),
                );
            }
            AppAction::SetDesktopIconScale(scale) => {
                app.cfg.desktop_icon_scale = scale.clamp(0.80, 1.25);
                app.cfg.save();
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.island.show_toast(
                    format!(
                        "{}: {:.0}%",
                        tr(app.cfg.language, "Tamaño de iconos", "Icon size"),
                        app.cfg.desktop_icon_scale * 100.0
                    ),
                    app.cfg.accent_rgb(),
                );
            }
            AppAction::OpenQuickLook(path) => {
                app.power_dialog.close();
                app.control_center.close();
                app.mission_control.close();
                app.launchpad.close();
                app.spotlight.close();
                app.quick_look.toggle_path(&path);
            }
            AppAction::PinDesktopAppToDock { name, target_path, args } => {
                app.cfg
                    .hidden_pin_paths
                    .retain(|p| !p.eq_ignore_ascii_case(&target_path));
                if !app
                    .cfg
                    .custom_pins
                    .iter()
                    .any(|p| p.target_path.eq_ignore_ascii_case(&target_path))
                {
                    app.cfg.custom_pins.push(CustomPin {
                        name: name.clone(),
                        target_path,
                        args,
                    });
                    app.cfg.save();
                    app.dock.clear_icon_cache();
                    app.dock.refresh_apps(&app.gfx, &app.cfg);
                    app.island.show_toast(
                        format!("{}: {}", tr(app.cfg.language, "Anclado al Dock", "Pinned to Dock"), name),
                        [48, 209, 88],
                    );
                }
            }
            AppAction::ToggleWidgets => {
                app.cfg.show_widgets = !app.cfg.show_widgets;
                app.cfg.save();
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.island.show_toast(
                    if app.cfg.show_widgets {
                        tr(app.cfg.language, "Widgets activados", "Widgets enabled").into()
                    } else {
                        tr(app.cfg.language, "Widgets ocultos", "Widgets hidden").into()
                    },
                    [48, 209, 88],
                );
                app.settings.dirty = true;
            }
            AppAction::ToggleIsland => {
                app.cfg.show_island = !app.cfg.show_island;
                app.cfg.save();
                app.island.set_visible(app.cfg.show_island);
                app.settings.dirty = true;
            }
            AppAction::ToggleExpandIsland => {
                if app.lock_screen.is_open() { continue; }
                app.power_dialog.close();
                app.spotlight.close();
                app.control_center.close();
                app.island.toggle_expanded();
            }
            AppAction::ToggleMacosCursor => {
                app.cfg.macos_cursor = !app.cfg.macos_cursor;
                app.cfg.save();
                if app.cfg.macos_cursor {
                    macos_cursor::apply_macos_cursors(app.cfg.cursor_scale);
                    app.island.show_toast(
                        tr(app.cfg.language, "Cursor macOS activado (0% CPU)", "macOS Cursor enabled (0% CPU)").into(),
                        [48, 209, 88],
                    );
                } else {
                    macos_cursor::restore_windows_cursors();
                    app.island.show_toast(
                        tr(app.cfg.language, "Cursor de Windows restaurado", "Windows cursor restored").into(),
                        [142, 142, 147],
                    );
                }
                app.settings.dirty = true;
            }
            AppAction::ApplyMacosCursorScale => {
                if app.cfg.macos_cursor {
                    macos_cursor::apply_macos_cursors(app.cfg.cursor_scale);
                    app.island.show_toast(
                        format!(
                            "{}: {:.0}%",
                            tr(app.cfg.language, "Tamaño cursor", "Cursor size"),
                            app.cfg.cursor_scale * 100.0
                        ),
                        app.cfg.accent_rgb(),
                    );
                }
                app.settings.dirty = true;
            }
            AppAction::ToggleDock => {
                app.cfg.show_dock = !app.cfg.show_dock;
                app.cfg.save();
                app.dock.set_visible(app.cfg.show_dock);
                app.settings.dirty = true;
            }
            AppAction::RefreshDockIcons => {
                app.dock.clear_icon_cache();
                app.dock.refresh_apps(&app.gfx, &app.cfg);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
            }
            AppAction::RefreshNetData => {
                app.last_net_refresh = Instant::now();
                spawn_net_fetch(
                    app.host_hwnd,
                    Arc::clone(&app.net),
                    app.cfg.weather_city.clone(),
                    app.cfg.stock_tickers.clone(),
                    app.cfg.language,
                );
            }
            AppAction::SyncWidgetsVisibility => {
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.widgets.mark_all_dirty();
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.settings.dirty = true;
            }
            AppAction::ApplyConfigChanges => {
                if app.cfg.hide_taskbar {
                    hide_windows_taskbar(app.cfg.reclaim_work_area);
                } else {
                    restore_windows_taskbar();
                }
                app.island.reposition(&app.cfg);
                app.island.mark_dirty();
                app.menu_bar.sync_config(&app.cfg);
                set_start_with_windows(app.cfg.start_with_windows);
                app.dock.sync_layout(&app.cfg);
                app.dock.refresh_apps(&app.gfx, &app.cfg);
                app.widgets.mark_all_dirty();
                app.settings.dirty = true;
                app.tray_capsule.sync_config(&app.cfg);
                ShellHooks::update_flags(
                    app.cfg.macos_start_menu,
                    app.cfg.block_win_key_in_games,
                    app.cfg.custom_desktop_menu,
                    app.cfg.macos_alt_tab,
                    app.is_true_fullscreen,
                );
                app.siri.sync_config(
                    app.cfg.siri_enabled,
                    app.cfg.siri_wake_word,
                    app.cfg.siri_sensitivity,
                    app.cfg.siri_voice_reply,
                    app.cfg.language,
                );
            }
            AppAction::ApplyWallpaperPreset(idx) => {
                if let Some(accent) = apply_preset_wallpaper_async(idx) {
                    app.cfg.active_wallpaper_preset = idx;
                    app.cfg.custom_wallpaper_path.clear();
                    app.cfg.wallpaper_accent_rgb = accent;
                    app.cfg.save();
                    app.dock.refresh_apps(&app.gfx, &app.cfg);
                    app.dock.sync_layout(&app.cfg);
                    app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                    app.widgets.mark_all_dirty();
                    app.island.mark_dirty();
                    app.menu_bar.mark_dirty();
                    app.tray_capsule.mark_dirty();
                    app.island.show_toast(
                        tr(app.cfg.language, "Fondo 4K aplicado", "4K Wallpaper applied").into(),
                        accent,
                    );
                    app.settings.dirty = true;
                }
            }
            AppAction::ImportCustomWallpaper => {
                if let Some(path) = open_file_dialog(
                    app.settings.hwnd,
                    "Imágenes (*.png;*.jpg;*.jpeg;*.bmp)|*.png;*.jpg;*.jpeg;*.bmp",
                    tr(app.cfg.language, "Seleccionar fondo de pantalla", "Select wallpaper"),
                ) {
                    if apply_wallpaper_file(&path) {
                        app.cfg.custom_wallpaper_path = path;
                        app.cfg.save();
                        app.settings.dirty = true;
                    }
                }
            }
            AppAction::PickPhotoWidgetImage => {
                if let Some(path) = open_file_dialog(
                    app.settings.hwnd,
                    "Imágenes (*.png;*.jpg;*.jpeg;*.bmp)|*.png;*.jpg;*.jpeg;*.bmp",
                    tr(app.cfg.language, "Seleccionar foto para widget", "Select photo for widget"),
                ) {
                    app.cfg.photo_path = path;
                    app.cfg.save();
                    app.widgets.mark_dirty(WidgetKind::Photos);
                }
            }
            AppAction::StartQuickTimer(mins) => {
                app.timer.start_minutes(mins);
                app.widgets.mark_dirty(WidgetKind::Timer);
                app.island.show_toast(format!("Timer: {} min", mins), [255, 159, 10]);
            }
            AppAction::OpenWidgetEditor(_kind) => {
                app.settings.open(&app.cfg, Some(SettingsTab::Widgets));
            }
            AppAction::ApplyWidgetLayoutPreset(pid) => {
                app.cfg.show_widgets = true;
                for &k in WidgetKind::all() {
                    app.cfg.widget_placement_mut(k).enabled = false;
                }
                let specs: &[(WidgetKind, WidgetSize, i32, i32)] = match pid {
                    // 0: Minimal clean top-left iPhone cluster (S + M)
                    0 => &[
                        (WidgetKind::Weather, WidgetSize::Small, 24, 24),
                        (WidgetKind::Calendar, WidgetSize::Medium, 212, 24),
                    ],
                    // 1: Productivity Studio (Weather M + Calendar M + Notes S + Timer S + Reminders M)
                    1 => &[
                        (WidgetKind::Weather, WidgetSize::Medium, 24, 24),
                        (WidgetKind::Calendar, WidgetSize::Medium, 24, 212),
                        (WidgetKind::Reminders, WidgetSize::Medium, 24, 400),
                        (WidgetKind::Notes, WidgetSize::Small, 400, 24),
                        (WidgetKind::Timer, WidgetSize::Small, 400, 212),
                    ],
                    // 2: Full Dashboard Pro with Large iOS 18 hero widgets!
                    2 => &[
                        (WidgetKind::Weather, WidgetSize::Large, 24, 24),
                        (WidgetKind::Stocks, WidgetSize::Medium, 24, 400),
                        (WidgetKind::Calendar, WidgetSize::Large, 400, 24),
                        (WidgetKind::SystemMonitor, WidgetSize::Medium, 400, 400),
                    ],
                    // 3: Music & PC Studio (Apple Music M + SystemMonitor M + Weather S + Calendar S)
                    3 => &[
                        (WidgetKind::Weather, WidgetSize::Small, 24, 24),
                        (WidgetKind::Calendar, WidgetSize::Small, 212, 24),
                        (WidgetKind::NowPlaying, WidgetSize::Medium, 24, 212),
                        (WidgetKind::SystemMonitor, WidgetSize::Medium, 24, 400),
                    ],
                    // 4: Gaming Esports Hub (GamingHub M + NowPlaying M + Weather S + Timer S)
                    _ => &[
                        (WidgetKind::GamingHub, WidgetSize::Medium, 24, 24),
                        (WidgetKind::NowPlaying, WidgetSize::Medium, 24, 212),
                        (WidgetKind::Weather, WidgetSize::Small, 24, 400),
                        (WidgetKind::Timer, WidgetSize::Small, 212, 400),
                    ],
                };
                for &(k, sz, x, y) in specs {
                    let p = app.cfg.widget_placement_mut(k);
                    p.enabled = true;
                    p.size = sz;
                    p.x = x;
                    p.y = y;
                }
                app.cfg.save();
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.settings.dirty = true;
            }
            AppAction::ResetWidgetPositions => {
                let defaults = default_widget_placements();
                for d in defaults {
                    let p = app.cfg.widget_placement_mut(d.kind);
                    p.x = d.x;
                    p.y = d.y;
                    p.size = d.size;
                }
                app.cfg.save();
                app.widgets.sync_with_config(&app.gfx, &app.cfg);
                app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                app.settings.dirty = true;
            }
            AppAction::ShowIslandToast(msg, rgb) => {
                app.island.show_toast(msg, rgb);
            }
            AppAction::MediaCommand(code) => match code {
                0 => app.media_svc.send(AudioCommand::MediaPlayPause),
                1 => app.media_svc.send(AudioCommand::MediaNext),
                2 => app.media_svc.send(AudioCommand::MediaPrev),
                3 => app.media_svc.send(AudioCommand::ToggleMasterMute),
                4 => app.media_svc.send(AudioCommand::MediaNextSession),
                _ => {}
            },
            AppAction::SetMasterVolumePct(pct) => {
                let v = (pct.min(100) as f32) / 100.0;
                app.media_svc.send(AudioCommand::SetMasterVolume(v));
                app.island.show_toast(format!("Volumen: {}%", pct.min(100)), app.cfg.accent_rgb());
            }
            AppAction::LockPc => {
                if app.cfg.iphone_lock_screen {
                    if app.lock_screen.is_open() {
                        app.lock_screen.begin_unlock();
                    } else {
                        app.settings.close();
                        app.spotlight.close();
                        app.launchpad.close();
                        app.mission_control.close();
                        app.alt_tab.cancel();
                        app.control_center.close();
                        app.power_dialog.close();
                        app.dock_preview.close();
                        app.tray_capsule.close_popover();
                        app.downloads_stack.close();
                        app.osd_hud.hide();
                        app.lock_screen.lock(&app.gfx, &app.cfg);
                    }
                } else {
                    lock_workstation();
                }
            }
            AppAction::TriggerSiri => {
                app.siri.trigger_listen(app.cfg.language);
                app.island.mark_dirty();
            }
            AppAction::CancelSiri => {
                app.siri.cancel();
                app.island.mark_dirty();
            }
            AppAction::SyncSiriConfig => {
                app.siri.sync_config(
                    app.cfg.siri_enabled,
                    app.cfg.siri_wake_word,
                    app.cfg.siri_sensitivity,
                    app.cfg.siri_voice_reply,
                    app.cfg.language,
                );
                app.island.mark_dirty();
            }
            AppAction::Screenshot => launch_snipping_tool(),
            AppAction::CaptureStudioScreenshot => {
                app.control_center.close();
                app.spotlight.close();
                app.launchpad.close();
                match capture_primary_screen_png_and_clipboard() {
                    Ok(path) => {
                        let fname = std::path::Path::new(&path)
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "PNG".to_string());
                        app.island.show_toast(
                            format!(
                                "{}: {}",
                                tr(app.cfg.language, "Captura PNG + Portapapeles", "Saved PNG + Clipboard"),
                                fname
                            ),
                            [48, 209, 88],
                        );
                    }
                    Err(_) => {
                        launch_snipping_tool();
                    }
                }
            }
            AppAction::OpenTrash => open_recycle_bin(),
            AppAction::EmptyTrash => {
                empty_recycle_bin(app.host_hwnd);
                app.dock.sync_layout(&app.cfg);
                app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                app.island.show_toast(
                    tr(app.cfg.language, "Papelera vaciada", "Trash emptied").into(),
                    [255, 105, 97],
                );
            }
            AppAction::OpenConfigFolder => {
                launch_path(&config::app_data_dir().to_string_lossy(), "");
            }
            AppAction::ExportConfig => {
                if let Some(path) = save_file_dialog(
                    app.settings.hwnd,
                    "Aether Config (*.json)|*.json",
                    tr(app.cfg.language, "Exportar ajustes de Aether", "Export Aether settings"),
                    "aether-backup.json",
                ) {
                    if let Ok(json) = serde_json::to_string_pretty(&app.cfg) {
                        if std::fs::write(&path, json).is_ok() {
                            app.island.show_toast(
                                tr(app.cfg.language, "Ajustes exportados", "Settings exported").into(),
                                [48, 209, 88],
                            );
                        }
                    }
                }
            }
            AppAction::ImportConfig => {
                if let Some(path) = open_file_dialog(
                    app.settings.hwnd,
                    "Aether Config (*.json)|*.json",
                    tr(app.cfg.language, "Importar ajustes de Aether", "Import Aether settings"),
                ) {
                    if let Ok(raw) = std::fs::read_to_string(&path) {
                        if let Ok(loaded) = serde_json::from_str::<AppConfig>(&raw) {
                            app.cfg = loaded;
                            app.cfg.save();
                            let show_win_icons = !app.cfg.hide_desktop_icons && !app.cfg.macos_desktop_icons;
                            set_desktop_icons_visible(show_win_icons);
                            app.widgets.sync_with_config(&app.gfx, &app.cfg);
                            app.desktop_icons.sync_with_config(&app.gfx, &mut app.cfg);
                            app.dock.clear_icon_cache();
                            app.dock.sync_layout(&app.cfg);
                            app.dock.refresh_apps(&app.gfx, &app.cfg);
                            app.island.reposition(&app.cfg);
                            app.island.mark_dirty();
                            app.menu_bar.sync_config(&app.cfg);
                            app.tray_capsule.sync_config(&app.cfg);
                            app.tray_capsule.mark_dirty();
                            app.settings.dirty = true;
                            app.island.show_toast(
                                tr(app.cfg.language, "Ajustes importados", "Settings imported").into(),
                                [10, 132, 255],
                            );
                        }
                    }
                }
            }
            AppAction::CopyDiagnostics => {
                let mon = get_primary_monitor_rect();
                let (ram_mb, cpu_pct, gpu_str) = app
                    .media_svc
                    .state
                    .lock()
                    .map(|s| {
                        let g = crate::media_audio::format_gpu_badge(
                            s.telemetry.gpu_util_pct,
                            s.telemetry.gpu_temp_c,
                        )
                        .unwrap_or_else(|| "GPU N/A".to_string());
                        (s.telemetry.own_ram_mb, s.telemetry.own_cpu_pct, g)
                    })
                    .unwrap_or((0.0, 0.0, "GPU N/A".to_string()));
                let (slots, loaded) = app.dock.icon_counts();
                let diag = format!(
                    "Aether Interface Pro v{} | Direct2D 240Hz | RAM: {:.2} MB | CPU: {:.2}% | {} | Display: {}x{} | Dock: {}/{} icons | Desktop Icons: {} | Active Widgets: {} | Taskbar Hidden: {} | Caffeine: {}",
                    CURRENT_VERSION,
                    ram_mb,
                    cpu_pct,
                    gpu_str,
                    mon.right - mon.left,
                    mon.bottom - mon.top,
                    loaded,
                    slots,
                    app.desktop_icons.active_count(),
                    app.widgets.active_count(),
                    app.cfg.hide_taskbar,
                    app.keep_awake,
                );
                copy_text_to_clipboard(&diag);
                app.island.show_toast(
                    tr(app.cfg.language, "Diagnóstico copiado", "Diagnostics copied").into(),
                    [48, 209, 88],
                );
            }
            AppAction::CheckForUpdates { silent } => {
                spawn_update_check(
                    app.host_hwnd,
                    WM_UPDATE_STATE,
                    Arc::clone(&app.updater),
                    app.cfg.update_feed_url.clone(),
                    app.cfg.language,
                    silent,
                );
            }
            AppAction::DownloadAndInstallUpdate => {
                let rel_opt = app.updater.lock().ok().and_then(|s| match &s.status {
                    UpdateStatus::Available(r) => Some(r.clone()),
                    _ => None,
                });
                if let Some(rel) = rel_opt {
                    spawn_download_and_install(
                        app.host_hwnd,
                        WM_UPDATE_STATE,
                        Arc::clone(&app.updater),
                        rel,
                        app.cfg.language,
                    );
                }
            }
            AppAction::QuitAndRestore => {
                app.media_svc.send(AudioCommand::Shutdown);
                restore_all_windows_ui();
                unsafe { PostQuitMessage(0); }
            }
        }
    }
}

fn tick_frame(app: &mut AppState) -> bool {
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
                let report = format!(
                    "BENCHMARK_OK ram_mb={:.2} cpu_pct={:.2} avg_frame_ms={:.3} frames={} dodge_dock={} dock_slots={} icons_loaded={}\n",
                    live.telemetry.own_ram_mb,
                    live.telemetry.own_cpu_pct,
                    avg_ms,
                    app.bench_frames,
                    app.should_dodge_dock,
                    slots,
                    loaded,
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

    if now.duration_since(app.last_fast_win_check) >= Duration::from_millis(220) {
        app.last_fast_win_check = now;
        let next_fs = is_foreground_true_fullscreen(app.own_pid);
        if app.prev_true_fullscreen && !next_fs {
            // Leaving fullscreen game (e.g. pausing/alt-tabbing out of Rocket League) -> guarantee cursor is never trapped in a stale ClipCursor box!
            unclip_cursor_if_stuck();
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
        // Skip expensive EnumWindows window-dodge sweep while in true fullscreen (Dock is already SW_HIDE!)
        app.should_dodge_dock = if app.is_true_fullscreen {
            true
        } else {
            let zone_top = app.dock.dock_zone_top_px(&app.cfg);
            should_dock_auto_hide(
                app.own_pid,
                zone_top,
                app.cfg.dock_dodge_windows,
                app.cfg.dock_auto_hide_fullscreen,
            )
        };
        if app.is_true_fullscreen {
            app.overlap_top_bar = true;
        } else {
            let (aname, ov_top) = foreground_top_bar_info(app.own_pid);
            app.active_app_name = aname;
            app.overlap_top_bar = ov_top;
        }
    }

    if now.duration_since(app.last_housekeeping) >= Duration::from_millis(900) {
        app.last_housekeeping = now;
        // Never touch Explorer taskbar or refresh Dock while a DX11/Vulkan game is true fullscreen!
        if !app.is_true_fullscreen {
            let cur_primary = get_primary_monitor_rect();
            if cur_primary != app.last_primary_mon {
                app.last_primary_mon = cur_primary;
                if app.cfg.hide_taskbar {
                    hide_windows_taskbar(app.cfg.reclaim_work_area);
                }
                app.dock.sync_layout(&app.cfg);
                app.island.reposition(&app.cfg);
                app.menu_bar.sync_config(&app.cfg);
                app.tray_capsule.sync_config(&app.cfg);
            }
            enforce_taskbar_hidden_if_enabled(app.cfg.hide_taskbar);
            enforce_desktop_icons_hidden_if_enabled(
                app.cfg.hide_desktop_icons || app.cfg.macos_desktop_icons,
            );
            app.dock.refresh_apps(&app.gfx, &app.cfg);
        }
        app.spotlight.poll_clipboard_history();
        if app.settings.visible {
            app.settings.dirty = true;
        }
        // Optional idle auto-lock into iPhone Lock Screen (NEVER triggers during fullscreen games or Keep-Awake!)
        if app.cfg.iphone_lock_screen
            && app.cfg.lock_idle_minutes > 0
            && !app.is_true_fullscreen
            && !app.keep_awake
            && !app.lock_screen.is_open()
            && app.benchmark_until.is_none()
            && idle_time_secs() >= (app.cfg.lock_idle_minutes as u64) * 60
        {
            app.lock_screen.lock(&app.gfx, &app.cfg);
        }
    }

    // One-time post-startup working-set trim + gentle idle memory cap (never trims during games or animations!)
    if (!app.initial_ws_trimmed && now.duration_since(app.startup_instant) >= Duration::from_secs(12))
        || (app.initial_ws_trimmed
            && !app.is_true_fullscreen
            && now.duration_since(app.startup_instant).as_secs() % 90 == 0
            && now.duration_since(app.last_housekeeping) < Duration::from_millis(80))
    {
        if !app.dock.is_animating() && !app.island.is_animating() && !app.lock_screen.is_open() {
            app.initial_ws_trimmed = true;
            unsafe {
                let _ = EmptyWorkingSet(GetCurrentProcess());
            }
        }
    }

    let net_interval = if !app.net_loaded && app.net_retry_count < 4 {
        Duration::from_secs(12)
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
    app.dock.render_if_dirty(&mut app.gfx, &app.cfg);
    let hover_anchor = app.dock.hovered_running_anchor();
    let preview_blocked = app.is_true_fullscreen
        || app.downloads_stack.visible
        || app.alt_tab.visible
        || app.launchpad.visible
        || app.mission_control.visible
        || app.spotlight.visible
        || app.control_center.visible
        || app.power_dialog.visible
        || app.lock_screen.is_open();
    app.dock_preview
        .update_and_render(&mut app.gfx, &app.cfg, hover_anchor, preview_blocked);

    app.island.update_physics(
        &app.cfg,
        &live_snap,
        &app.timer,
        &app.media_svc,
        &app.siri.ui,
        app.is_true_fullscreen,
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
        &app.active_app_name,
        app.overlap_top_bar || app.mission_control.visible || app.launchpad.visible || app.lock_screen.is_open(),
        app.is_true_fullscreen,
    );

    app.widgets
        .tick_and_render(&mut app.gfx, &app.cfg, &net_snap, &live_snap, &app.timer);
    if let Some(ql_path) = app
        .desktop_icons
        .tick_and_render(&mut app.gfx, &mut app.cfg, app.is_true_fullscreen)
    {
        app.quick_look.toggle_path(&ql_path);
    }
    let upd_status = app
        .updater
        .lock()
        .map(|g| g.status.clone())
        .unwrap_or(UpdateStatus::Idle);
    app.settings
        .render_if_dirty(&mut app.gfx, &app.cfg, &live_snap, &upd_status);
    app.spotlight.render_if_dirty(&mut app.gfx, &app.cfg);
    app.launchpad.render_if_dirty(&mut app.gfx, &app.cfg);
    app.mission_control.tick_and_render(&mut app.gfx, &app.cfg);
    app.alt_tab.tick_and_render(&mut app.gfx, &app.cfg);
    app.control_center
        .tick_and_render(&mut app.gfx, &app.cfg, &live_snap, app.keep_awake);
    app.power_dialog.tick_and_render(&mut app.gfx, &app.cfg);
    app.quick_look.tick_and_render(&mut app.gfx, &app.cfg);
    app.osd_hud
        .tick_and_render(&mut app.gfx, &app.cfg, app.is_true_fullscreen);
    if let Some((_dst, lbl)) = app.snap_zones.tick_and_render(
        &mut app.gfx,
        &app.cfg,
        app.own_pid,
        app.is_true_fullscreen || app.lock_screen.is_open() || app.mission_control.visible,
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
    app.lock_screen
        .tick_and_render(&mut app.gfx, &app.cfg, &live_snap, &net_snap, &app.timer);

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

    if app.benchmark_until.is_some() {
        app.bench_frames += 1;
        app.bench_render_us_total += t0.elapsed().as_micros() as u64;
    }

    app.dock.is_animating()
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
        || app.desktop_icons.is_animating()
        || app.lock_screen.is_animating()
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
                        || a.desktop_icons.is_animating()
                        || a.lock_screen.is_animating()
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
    let tb_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
    if tb_msg != 0 && msg == tb_msg {
        // Automatic Explorer.exe crash/restart recovery: re-install tray, re-hide taskbar, re-anchor widgets!
        APP.with(|cell| {
            if let Ok(mut opt) = cell.try_borrow_mut() {
                if let Some(app) = opt.as_deref_mut() {
                    app.tray.reinstall();
                    if app.cfg.hide_taskbar {
                        hide_windows_taskbar(app.cfg.reclaim_work_area);
                    }
                    if app.cfg.hide_desktop_icons || app.cfg.macos_desktop_icons {
                        set_desktop_icons_visible(false);
                    }
                    app.widgets.reanchor_all();
                    app.desktop_icons.reanchor_all();
                    app.dock.sync_layout(&app.cfg);
                    app.island.reposition(&app.cfg);
                    app.menu_bar.sync_config(&app.cfg);
                    app.tray_capsule.sync_config(&app.cfg);
                }
            }
        });
        return LRESULT(0);
    }

    match msg {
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
                                    app.alt_tab.step(app.own_pid, false, true, app.cfg.alttab_live_previews);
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
                            23 => app.pending_actions.push(AppAction::OpenSettingsTab(4)),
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
                            _ => app.pending_actions.push(AppAction::OpenSettings),
                        }
                        process_actions_inner(app);
                    }
                }
            });
            LRESULT(0)
        }
        WM_NET_UPDATED => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        app.net_loaded = true;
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
                        app.alt_tab
                            .step(app.own_pid, wparam.0 != 0, false, app.cfg.alttab_live_previews);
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
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        if app.cfg.hide_taskbar {
                            hide_windows_taskbar(app.cfg.reclaim_work_area);
                        }
                        app.dock.sync_layout(&app.cfg);
                        app.island.reposition(&app.cfg);
                        app.menu_bar.sync_config(&app.cfg);
                        app.tray_capsule.sync_config(&app.cfg);
                        app.widgets.clamp_all_to_monitor(&mut app.cfg);
                        app.desktop_icons.resolve_widget_collisions(&mut app.cfg, false);
                    }
                }
            });
            LRESULT(0)
        }
        WM_QUERYENDSESSION | WM_ENDSESSION | WM_CLOSE => {
            restore_all_windows_ui();
            if msg == WM_CLOSE {
                PostQuitMessage(0);
            }
            LRESULT(1)
        }
        WM_DESTROY => {
            restore_all_windows_ui();
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--restore") {
        restore_all_windows_ui();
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
    // If `--quit` was passed when no instance is running, exit cleanly instead of launching a new instance!
    if args.iter().any(|a| a == "--quit") {
        return;
    }

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_all_windows_ui();
        prev_hook(info);
    }));
    let _restore_guard = RestoreGuard;

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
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
    }
    if !benchmark_mode {
        cleanup_legacy_aether_cache();
    }

    let gfx = GfxContext::new().expect("Direct2D init failed");
    let dock = DockWindow::new(&gfx, &cfg).expect("DockWindow init failed");
    let dock_preview = DockHoverPreview::new().expect("DockHoverPreview init failed");
    let mut island = IslandWindow::new(&gfx, &cfg).expect("IslandWindow init failed");
    let menu_bar = MenuBarWindow::new(&cfg).expect("MenuBarWindow init failed");
    let mission_control = MissionControlWindow::new().expect("MissionControlWindow init failed");
    let osd_hud = OsdHudWindow::new().expect("OsdHudWindow init failed");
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
    let snap_ghost = SnapGhostOverlay::new().expect("SnapGhostOverlay init failed");
    let snap_zones = SnapZonesBar::new().expect("SnapZonesBar init failed");
    let tray_capsule = TrayCapsuleWindow::new(&cfg).expect("TrayCapsuleWindow init failed");
    let downloads_stack = DownloadsStackPopup::new().expect("DownloadsStackPopup init failed");
    let color_picker = ColorPickerLoupe::new().expect("ColorPickerLoupe init failed");
    let lock_screen = LockScreenWindow::new().expect("LockScreenWindow init failed");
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
        hide_windows_taskbar(cfg.reclaim_work_area);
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
        weather: net_data::WeatherData {
            city: cfg.weather_city.clone(),
            ..Default::default()
        },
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

    let own_pid = unsafe { GetCurrentProcessId() };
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
        widgets,
        desktop_icons,
        settings,
        spotlight,
        launchpad,
        alt_tab,
        control_center,
        power_dialog,
        quick_look,
        snap_ghost,
        snap_zones,
        tray_capsule,
        downloads_stack,
        color_picker,
        lock_screen,
        siri,
        tray,
        _hooks: hooks,
        media_svc,
        timer: SharedTimer::default(),
        net,
        updater,
        net_loaded: false,
        net_retry_count: 0,
        pending_actions: Vec::new(),
        last_fast_win_check: now - Duration::from_secs(1),
        last_housekeeping: now - Duration::from_secs(1),
        last_primary_mon: get_primary_monitor_rect(),
        initial_ws_trimmed: false,
        startup_instant: now,
        last_net_refresh: now,
        hot_corner_state: None,
        should_dodge_dock: false,
        active_app_name: "Finder".to_string(),
        overlap_top_bar: false,
        is_true_fullscreen: false,
        prev_true_fullscreen: false,
        keep_awake: false,
        last_mic_muted: None,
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

    // Hybrid 240 Hz VSync (`DwmFlush`) + Zero-CPU Blocking Idle Loop
    unsafe {
        let _ = SetTimer(host_hwnd, TIMER_IDLE_ID, 50, None);
        let mut msg = MSG::default();
        let mut quit = false;
        let mut high_res_active = false;

        while !quit {
            if is_any_animating() || benchmark_mode {
                if !high_res_active {
                    timeBeginPeriod(1);
                    high_res_active = true;
                }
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
                if still_anim || benchmark_mode {
                    let _ = DwmFlush();
                }
            } else {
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
    }

    APP.with(|cell| {
        if let Some(mut app) = cell.borrow_mut().take() {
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
fn execute_siri_command(app: &mut AppState, raw_text: &str) {
    let intents = parse_siri_chain(raw_text);
    let live = app
        .media_svc
        .state
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let net = app.net.lock().map(|g| g.clone()).unwrap_or_default();

    let mut replies: Vec<String> = Vec::new();
    let mut any_speak = false;
    let mut last_col = app.cfg.accent_rgb();

    for intent in intents {
        if let Some((reply, speak, col)) = execute_single_siri_intent(app, intent, &live, &net) {
            if !reply.is_empty() {
                replies.push(reply);
            }
            any_speak |= speak;
            last_col = col;
        } else {
            return;
        }
    }

    let combined = replies.join(" · ");
    app.siri
        .speak_and_show(raw_text, &combined, last_col, any_speak && !app.cfg.dnd_enabled);
    app.island.mark_dirty();
    if !app.pending_actions.is_empty() {
        process_actions_inner(app);
    }
}

fn execute_single_siri_intent(
    app: &mut AppState,
    intent: SiriIntent,
    live: &crate::media_audio::LiveSystemState,
    net: &SharedNetState,
) -> Option<(String, bool, [u8; 3])> {
    let lang = app.cfg.language;
    let accent = app.cfg.accent_rgb();

    let (reply, speak, col): (String, bool, [u8; 3]) = match intent {
        // 🎵 Music & Songs
        SiriIntent::PlaySong { query, force_youtube } => {
            let platform = play_song_on_pc(&query, force_youtube);
            let msg = match lang {
                Language::Es => format!("Poniendo «{}» en {}", query, platform),
                Language::En => format!("Playing «{}» on {}", query, platform),
            };
            (msg, true, [250, 88, 106])
        }
        SiriIntent::MediaPlayPause => {
            app.media_svc.send(AudioCommand::MediaPlayPause);
            let msg = if live.media.is_playing {
                tr(lang, "Música en pausa", "Music paused")
            } else {
                tr(lang, "Reproduciendo música", "Playing music")
            };
            (msg.into(), false, [250, 88, 106])
        }
        SiriIntent::MediaNext => {
            app.media_svc.send(AudioCommand::MediaNext);
            (tr(lang, "Siguiente canción", "Next track").into(), false, [250, 88, 106])
        }
        SiriIntent::MediaPrev => {
            app.media_svc.send(AudioCommand::MediaPrev);
            (tr(lang, "Canción anterior", "Previous track").into(), false, [250, 88, 106])
        }
        SiriIntent::MediaWhatIsPlaying => {
            let msg = if live.media.has_session && !live.media.title.is_empty() {
                if live.media.artist.is_empty() {
                    match lang {
                        Language::Es => format!("Está sonando {}", live.media.title),
                        Language::En => format!("Now playing {}", live.media.title),
                    }
                } else {
                    match lang {
                        Language::Es => format!("Está sonando {} de {}", live.media.title, live.media.artist),
                        Language::En => format!("Now playing {} by {}", live.media.title, live.media.artist),
                    }
                }
            } else {
                tr(lang, "Ahora mismo no hay música reproduciéndose", "Nothing is playing right now").into()
            };
            (msg, true, [250, 88, 106])
        }
        SiriIntent::MediaSwitchPlayer => {
            app.media_svc.send(AudioCommand::MediaNextSession);
            (tr(lang, "Reproductor cambiado", "Switched media player").into(), false, accent)
        }

        // 🔊 Per-App WASAPI Volume & Mute ("baja el volumen de Spotify", "pon Discord al 30%", "silencia Chrome")
        SiriIntent::AppVolumeDelta { app_query, delta } => {
            let q = normalize_voice(&app_query);
            if let Some(sess) = live.audio_sessions.iter().find(|s| {
                let n = normalize_voice(&s.name);
                let ex = normalize_voice(&s.exe_path);
                n.contains(&q) || q.contains(&n) || ex.contains(&q)
            }) {
                let next = (sess.volume + delta).clamp(0.0, 1.0);
                app.media_svc.send(AudioCommand::SetAppVolume(sess.pids.clone(), next));
                let pct = (next * 100.0).round() as u32;
                let msg = match lang {
                    Language::Es => format!("Volumen de {} al {}%", sess.name, pct),
                    Language::En => format!("{} volume set to {}%", sess.name, pct),
                };
                (msg, true, [56, 189, 248])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» abierto en el mezclador", app_query),
                    Language::En => format!("Couldn't find «{}» in the audio mixer", app_query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::AppVolumeSet { app_query, pct } => {
            let q = normalize_voice(&app_query);
            if let Some(sess) = live.audio_sessions.iter().find(|s| {
                let n = normalize_voice(&s.name);
                let ex = normalize_voice(&s.exe_path);
                n.contains(&q) || q.contains(&n) || ex.contains(&q)
            }) {
                let v = pct.clamp(0.0, 1.0);
                app.media_svc.send(AudioCommand::SetAppVolume(sess.pids.clone(), v));
                let p = (v * 100.0).round() as u32;
                let msg = match lang {
                    Language::Es => format!("{} al {}%", sess.name, p),
                    Language::En => format!("{} set to {}%", sess.name, p),
                };
                (msg, true, [56, 189, 248])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» en el mezclador de audio", app_query),
                    Language::En => format!("Couldn't find «{}» in audio mixer", app_query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::AppMute { app_query } => {
            let q = normalize_voice(&app_query);
            if let Some(sess) = live.audio_sessions.iter().find(|s| {
                let n = normalize_voice(&s.name);
                let ex = normalize_voice(&s.exe_path);
                n.contains(&q) || q.contains(&n) || ex.contains(&q)
            }) {
                app.media_svc.send(AudioCommand::ToggleAppMute(sess.pids.clone()));
                let msg = if sess.muted {
                    match lang {
                        Language::Es => format!("Sonido de {} activado", sess.name),
                        Language::En => format!("Unmuted {}", sess.name),
                    }
                } else {
                    match lang {
                        Language::Es => format!("{} silenciado", sess.name),
                        Language::En => format!("Muted {}", sess.name),
                    }
                };
                (msg, true, [56, 189, 248])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» con audio activo", app_query),
                    Language::En => format!("Couldn't find «{}» with active audio", app_query),
                };
                (msg, true, [255, 159, 10])
            }
        }

        // Master Volume, Mic & Audio Output Switching
        SiriIntent::MasterVolumeDelta(delta) => {
            let next = (live.master_volume + delta).clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMasterVolume(next));
            let pct = (next * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Volumen al", "Volume at"), pct), false, accent)
        }
        SiriIntent::MasterVolumeSet(v) => {
            let nv = v.clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMasterVolume(nv));
            let pct = (nv * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Volumen al", "Volume at"), pct), true, accent)
        }
        SiriIntent::MasterMute => {
            app.media_svc.send(AudioCommand::ToggleMasterMute);
            let msg = if live.master_muted {
                tr(lang, "Sonido activado", "Audio unmuted")
            } else {
                tr(lang, "PC silenciado", "PC muted")
            };
            (msg.into(), false, accent)
        }
        SiriIntent::MicVolumeDelta(delta) => {
            let next = (live.mic_volume + delta).clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMicVolume(next));
            let pct = (next * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Micrófono al", "Mic at"), pct), true, [255, 159, 10])
        }
        SiriIntent::MicVolumeSet(v) => {
            let nv = v.clamp(0.0, 1.0);
            app.media_svc.send(AudioCommand::SetMicVolume(nv));
            let pct = (nv * 100.0).round() as u32;
            (format!("{} {}%", tr(lang, "Micrófono al", "Mic at"), pct), true, [255, 159, 10])
        }
        SiriIntent::MicMute => {
            app.media_svc.send(AudioCommand::ToggleMicMute);
            let msg = if live.mic_muted {
                tr(lang, "Micrófono activado", "Microphone unmuted")
            } else {
                tr(lang, "Micrófono silenciado", "Microphone muted")
            };
            (msg.into(), true, [255, 159, 10])
        }
        SiriIntent::SwitchAudioOutput(hint) => {
            let target = if hint == "head" {
                live.output_devices.iter().find(|d| {
                    let n = normalize_voice(&d.name);
                    n.contains("auricular") || n.contains("head") || n.contains("casco") || n.contains("usb")
                })
            } else if hint == "speaker" {
                live.output_devices.iter().find(|d| {
                    let n = normalize_voice(&d.name);
                    n.contains("altavoz") || n.contains("speaker") || n.contains("monitor") || n.contains("nvidia") || n.contains("hdmi")
                })
            } else {
                live.output_devices.iter().find(|d| !d.is_default)
            };
            if let Some(dev) = target {
                app.media_svc.send(AudioCommand::SetDefaultAudioDevice(dev.id.clone()));
                let msg = match lang {
                    Language::Es => format!("Audio cambiado a {}", dev.name),
                    Language::En => format!("Audio switched to {}", dev.name),
                };
                (msg, true, [48, 209, 88])
            } else {
                (tr(lang, "No encontré otra salida de audio conectada", "No matching audio output found").into(), true, [255, 159, 10])
            }
        }

        // 🚀 Open / Close ANY Installed App
        SiriIntent::OpenApp(query) => {
            if let Some((name, path, args)) = resolve_builtin_app_alias(&query) {
                launch_path(path, args);
                let msg = match lang {
                    Language::Es => format!("Abriendo {}", name),
                    Language::En => format!("Opening {}", name),
                };
                (msg, true, accent)
            } else if let Some((name, path, args)) = app.spotlight.find_installed_app(&query) {
                launch_path(&path, &args);
                let msg = match lang {
                    Language::Es => format!("Abriendo {}", name),
                    Language::En => format!("Opening {}", name),
                };
                (msg, true, accent)
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré la aplicación «{}»", query),
                    Language::En => format!("Couldn't find app «{}»", query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::CloseApp(query) => {
            let q = normalize_voice(&query);
            let wins = collect_open_windows(app.own_pid);
            let mut closed_name = None;
            for w in wins {
                let t = normalize_voice(&w.title);
                let p = normalize_voice(&w.exe_path);
                if t.contains(&q) || p.contains(&q) {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(w.hwnd as *mut _),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    if closed_name.is_none() {
                        closed_name = Some(w.title);
                    }
                }
            }
            if let Some(name) = closed_name {
                let short: String = name.chars().take(28).collect();
                let msg = match lang {
                    Language::Es => format!("Cerrando {}", short),
                    Language::En => format!("Closing {}", short),
                };
                (msg, true, [255, 105, 97])
            } else {
                let msg = match lang {
                    Language::Es => format!("No encontré «{}» abierto", query),
                    Language::En => format!("«{}» doesn't seem to be open", query),
                };
                (msg, true, [255, 159, 10])
            }
        }
        SiriIntent::SnapWindow(dir) => {
            app.pending_actions.push(AppAction::SnapWindow(dir));
            (tr(lang, "Ventana encajada", "Window snapped").into(), false, accent)
        }
        SiriIntent::MinimizeActiveWindow => {
            unsafe {
                let fg = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
                if !fg.0.is_null() {
                    let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                        fg,
                        windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE,
                    );
                }
            }
            (tr(lang, "Ventana minimizada", "Window minimized").into(), false, accent)
        }
        SiriIntent::ShowDesktop => {
            launch_path("powershell.exe", "-NoProfile -WindowStyle Hidden -Command \"(New-Object -ComObject Shell.Application).MinimizeAll()\"");
            (tr(lang, "Mostrando el escritorio", "Showing desktop").into(), false, accent)
        }

        // ⏱️ Timers, Clock & Date
        SiriIntent::StartTimer(secs) => {
            app.timer.start_seconds(secs);
            app.widgets.mark_dirty(WidgetKind::Timer);
            let msg = if secs >= 3600 {
                let h = secs / 3600;
                match lang {
                    Language::Es => format!("Temporizador de {} h iniciado", h),
                    Language::En => format!("Timer set for {} hour(s)", h),
                }
            } else if secs >= 60 {
                let m = secs / 60;
                match lang {
                    Language::Es => format!("Temporizador de {} minutos iniciado", m),
                    Language::En => format!("Timer set for {} minutes", m),
                }
            } else {
                match lang {
                    Language::Es => format!("Temporizador de {} segundos iniciado", secs),
                    Language::En => format!("Timer set for {} seconds", secs),
                }
            };
            (msg, true, [255, 159, 10])
        }
        SiriIntent::PauseTimer => {
            app.timer.toggle_pause();
            app.widgets.mark_dirty(WidgetKind::Timer);
            let msg = if app.timer.running {
                tr(lang, "Temporizador reanudado", "Timer resumed")
            } else {
                tr(lang, "Temporizador en pausa", "Timer paused")
            };
            (msg.into(), true, [255, 159, 10])
        }
        SiriIntent::CancelTimer => {
            app.timer.reset();
            app.widgets.mark_dirty(WidgetKind::Timer);
            (tr(lang, "Temporizador cancelado", "Timer cancelled").into(), true, [255, 159, 10])
        }
        SiriIntent::QueryTimer => {
            let msg = if app.timer.is_active() {
                match lang {
                    Language::Es => format!("Quedan {}", app.timer.formatted_mm_ss()),
                    Language::En => format!("{} remaining", app.timer.formatted_mm_ss()),
                }
            } else {
                tr(lang, "No hay ningún temporizador activo", "No active timer").into()
            };
            (msg, true, [255, 159, 10])
        }
        SiriIntent::StopwatchStart => {
            app.timer.sw_start();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            (tr(lang, "Cronómetro iniciado", "Stopwatch started").into(), true, [56, 189, 248])
        }
        SiriIntent::StopwatchStop => {
            app.timer.sw_stop();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            let msg = match lang {
                Language::Es => format!("Cronómetro en pausa ({})", app.timer.formatted_stopwatch()),
                Language::En => format!("Stopwatch paused ({})", app.timer.formatted_stopwatch()),
            };
            (msg, true, [56, 189, 248])
        }
        SiriIntent::StopwatchLap => {
            app.timer.sw_record_lap();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            let msg = match lang {
                Language::Es => format!("Vuelta {} registrada ({})", app.timer.sw_laps.len(), app.timer.formatted_stopwatch()),
                Language::En => format!("Lap {} recorded ({})", app.timer.sw_laps.len(), app.timer.formatted_stopwatch()),
            };
            (msg, true, [56, 189, 248])
        }
        SiriIntent::StopwatchReset => {
            app.timer.sw_reset();
            app.widgets.mark_dirty(WidgetKind::Timer);
            app.island.mark_dirty();
            (tr(lang, "Cronómetro reiniciado", "Stopwatch reset").into(), true, [56, 189, 248])
        }
        SiriIntent::TellTime => {
            let lt = unsafe { GetLocalTime() };
            let msg = match lang {
                Language::Es => format!("Son las {:02}:{:02}", lt.wHour, lt.wMinute),
                Language::En => format!("It's {:02}:{:02}", lt.wHour, lt.wMinute),
            };
            (msg, true, accent)
        }
        SiriIntent::TellDate => {
            let lt = unsafe { GetLocalTime() };
            let d = format_iphone_date(lt.wDayOfWeek, lt.wDay, lt.wMonth, lang);
            let msg = match lang {
                Language::Es => format!("Hoy es {}", d),
                Language::En => format!("Today is {}", d),
            };
            (msg, true, accent)
        }

        // 🌤️ Weather, Stocks, Notes & Reminders
        SiriIntent::TellWeather => {
            let w = &net.weather;
            let msg = match lang {
                Language::Es => format!(
                    "En {} hay {:.0}°, {} (Máx {:.0}° · Mín {:.0}°)",
                    w.city,
                    app.cfg.display_temp(w.temp_c),
                    w.condition,
                    app.cfg.display_temp(w.high_c),
                    app.cfg.display_temp(w.low_c)
                ),
                Language::En => format!(
                    "In {} it's {:.0}°, {} (H:{:.0}° L:{:.0}°)",
                    w.city,
                    app.cfg.display_temp(w.temp_c),
                    w.condition,
                    app.cfg.display_temp(w.high_c),
                    app.cfg.display_temp(w.low_c)
                ),
            };
            (msg, true, [56, 189, 248])
        }
        SiriIntent::TellStocks => {
            let summary: Vec<String> = net
                .stocks
                .iter()
                .take(3)
                .map(|s| format!("{} ${:.1} ({:+.1}%)", s.symbol, s.price, s.change_pct))
                .collect();
            let msg = if summary.is_empty() {
                tr(lang, "Sin acciones configuradas", "No stock tickers configured").into()
            } else {
                summary.join(" · ")
            };
            (msg, true, [48, 209, 88])
        }
        SiriIntent::AddReminder(txt) => {
            app.cfg.reminders.insert(0, ReminderItem { text: txt.clone(), done: false });
            app.cfg.save();
            app.widgets.mark_dirty(WidgetKind::Reminders);
            app.widgets.mark_dirty(WidgetKind::Calendar);
            let msg = match lang {
                Language::Es => format!("Recordatorio añadido: {}", txt),
                Language::En => format!("Added reminder: {}", txt),
            };
            (msg, true, [10, 132, 255])
        }
        SiriIntent::ListReminders => {
            let pending: Vec<&str> = app
                .cfg
                .reminders
                .iter()
                .filter(|r| !r.done)
                .take(3)
                .map(|r| r.text.as_str())
                .collect();
            let msg = if pending.is_empty() {
                tr(lang, "No tienes recordatorios pendientes", "You have no pending reminders").into()
            } else {
                match lang {
                    Language::Es => format!("Pendientes: {}", pending.join(", ")),
                    Language::En => format!("Pending: {}", pending.join(", ")),
                }
            };
            (msg, true, [10, 132, 255])
        }
        SiriIntent::ClearDoneReminders => {
            app.cfg.reminders.retain(|r| !r.done);
            app.cfg.save();
            app.widgets.mark_dirty(WidgetKind::Reminders);
            (tr(lang, "Recordatorios completados limpiados", "Cleared completed reminders").into(), true, [48, 209, 88])
        }
        SiriIntent::AddNote(txt) => {
            if !app.cfg.note_text.is_empty() && !app.cfg.note_text.ends_with('\n') {
                app.cfg.note_text.push('\n');
            }
            app.cfg.note_text.push_str(&format!("• {}", txt));
            app.cfg.save();
            app.widgets.mark_dirty(WidgetKind::Notes);
            let msg = match lang {
                Language::Es => format!("Anotado: {}", txt),
                Language::En => format!("Noted: {}", txt),
            };
            (msg, true, [246, 192, 34])
        }

        // 💻 Aether Shell & PC System Control
        SiriIntent::LockPc => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::LockPc);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::ChangeWallpaper(hint) => {
            let next_idx = if let Some(h) = hint {
                WALLPAPER_PRESETS
                    .iter()
                    .position(|p| {
                        normalize_voice(p.name_es).contains(&h) || normalize_voice(p.name_en).contains(&h)
                    })
                    .unwrap_or((app.cfg.active_wallpaper_preset + 1) % WALLPAPER_PRESETS.len())
            } else {
                (app.cfg.active_wallpaper_preset + 1) % 8
            };
            let name = match lang {
                Language::Es => WALLPAPER_PRESETS[next_idx].name_es,
                Language::En => WALLPAPER_PRESETS[next_idx].name_en,
            };
            app.pending_actions.push(AppAction::ApplyWallpaperPreset(next_idx));
            let msg = match lang {
                Language::Es => format!("Fondo 4K cambiado a {}", name),
                Language::En => format!("4K wallpaper changed to {}", name),
            };
            (msg, true, WALLPAPER_PRESETS[next_idx].accent_rgb)
        }
        SiriIntent::ToggleWidgets(target) => {
            let next = target.unwrap_or(!app.cfg.show_widgets);
            if next != app.cfg.show_widgets {
                app.pending_actions.push(AppAction::ToggleWidgets);
            }
            let msg = if next {
                tr(lang, "Widgets visibles", "Widgets shown")
            } else {
                tr(lang, "Widgets ocultos", "Widgets hidden")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleDock(target) => {
            let next = target.unwrap_or(!app.cfg.show_dock);
            if next != app.cfg.show_dock {
                app.pending_actions.push(AppAction::ToggleDock);
            }
            let msg = if next {
                tr(lang, "Dock visible", "Dock shown")
            } else {
                tr(lang, "Dock oculto", "Dock hidden")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleTaskbar(hide_opt) => {
            let next_hide = hide_opt.unwrap_or(!app.cfg.hide_taskbar);
            if next_hide != app.cfg.hide_taskbar {
                app.pending_actions.push(AppAction::ToggleTaskbar);
            }
            let msg = if next_hide {
                tr(lang, "Barra de tareas oculta", "Windows taskbar hidden")
            } else {
                tr(lang, "Barra de tareas visible", "Windows taskbar shown")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleZenMode(hide_opt) => {
            let next_hide = hide_opt.unwrap_or(!app.cfg.hide_desktop_icons);
            if next_hide != app.cfg.hide_desktop_icons {
                app.pending_actions.push(AppAction::ToggleDesktopIcons);
            }
            let msg = if next_hide {
                tr(lang, "Modo Zen activado", "Zen mode enabled")
            } else {
                tr(lang, "Iconos del escritorio visibles", "Desktop icons shown")
            };
            (msg.into(), true, accent)
        }
        SiriIntent::ToggleCaffeine(on_opt) => {
            let next = on_opt.unwrap_or(!app.keep_awake);
            if next != app.keep_awake {
                app.pending_actions.push(AppAction::ToggleKeepAwake);
            }
            let msg = if next {
                tr(lang, "Modo Café activado", "Caffeine mode on")
            } else {
                tr(lang, "Modo Café desactivado", "Caffeine mode off")
            };
            (msg.into(), true, [255, 159, 10])
        }
        SiriIntent::ToggleDoNotDisturb(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.dnd_enabled);
            if next != app.cfg.dnd_enabled {
                app.pending_actions.push(AppAction::ToggleDoNotDisturb);
            }
            let msg = if next {
                tr(lang, "Modo No Molestar activado", "Do Not Disturb enabled")
            } else {
                tr(lang, "Modo No Molestar desactivado", "Do Not Disturb disabled")
            };
            (msg.into(), true, [138, 92, 255])
        }
        SiriIntent::ToggleNightShift(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.night_shift_enabled);
            if next != app.cfg.night_shift_enabled {
                app.pending_actions.push(AppAction::ToggleNightShift);
            }
            let msg = if next {
                tr(lang, "Luz Nocturna activada", "Night Shift enabled")
            } else {
                tr(lang, "Luz Nocturna desactivada", "Night Shift disabled")
            };
            (msg.into(), true, [255, 168, 52])
        }
        SiriIntent::ToggleGameMode(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.block_win_key_in_games);
            if next != app.cfg.block_win_key_in_games {
                app.pending_actions.push(AppAction::ToggleGameModeWinLock);
            }
            let msg = if next {
                tr(lang, "Modo Juego activado", "Game Mode enabled")
            } else {
                tr(lang, "Modo Juego desactivado", "Game Mode disabled")
            };
            (msg.into(), true, [48, 209, 88])
        }
        SiriIntent::OpenControlCenter => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::ToggleControlCenter);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenMissionControl => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::ToggleMissionControl);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::BrightnessSet(pct) => {
            let clamped = pct.clamp(5, 100);
            app.control_center.set_brightness_pct(clamped);
            app.osd_hud
                .trigger(OsdKind::Brightness(clamped), &app.cfg, app.is_true_fullscreen);
            let msg = match lang {
                Language::Es => format!("Brillo al {}%", clamped),
                Language::En => format!("Brightness set to {}%", clamped),
            };
            (msg, true, [255, 204, 0])
        }
        SiriIntent::BrightnessDelta(delta) => {
            let cur = app.control_center.current_brightness_pct() as i32;
            let next = (cur + delta as i32).clamp(5, 100) as u8;
            app.control_center.set_brightness_pct(next);
            app.osd_hud
                .trigger(OsdKind::Brightness(next), &app.cfg, app.is_true_fullscreen);
            let msg = match lang {
                Language::Es => format!("Brillo al {}%", next),
                Language::En => format!("Brightness at {}%", next),
            };
            (msg, true, [255, 204, 0])
        }
        SiriIntent::TakeScreenshot => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::CaptureStudioScreenshot);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenSpotlight => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::OpenSpotlight);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenLaunchpad => {
            app.siri.cancel();
            if !app.lock_screen.is_open() {
                app.launchpad.open(&app.cfg);
            }
            return None;
        }
        SiriIntent::ToggleTempUnit(f_opt) => {
            let want_f = f_opt.unwrap_or(!app.cfg.use_fahrenheit);
            if want_f != app.cfg.use_fahrenheit {
                app.pending_actions.push(AppAction::ToggleTempUnit);
            }
            let msg = if want_f {
                tr(lang, "Temperatura en Fahrenheit", "Switched to Fahrenheit")
            } else {
                tr(lang, "Temperatura en Celsius", "Switched to Celsius")
            };
            (msg.into(), true, [56, 189, 248])
        }
        SiriIntent::TileSideBySide => {
            let wins = collect_open_windows(app.own_pid);
            if wins.len() >= 2 {
                let h0 = wins[0].hwnd;
                let h1 = wins[1].hwnd;
                focus_window_hwnd(h1);
                let _ = snap_window_hwnd(HWND(h1 as *mut _), app.own_pid, 1, None);
                focus_window_hwnd(h0);
                let _ = snap_window_hwnd(HWND(h0 as *mut _), app.own_pid, 0, None);
                (tr(lang, "Ventanas divididas 50/50", "Tiled two windows side-by-side").into(), true, [48, 209, 88])
            } else {
                (tr(lang, "Necesitas al menos dos ventanas abiertas", "Open at least two windows to tile").into(), true, [255, 159, 10])
            }
        }
        SiriIntent::ToggleHotCorners(on_opt) => {
            let next = on_opt.unwrap_or(!app.cfg.hot_corners_enabled);
            app.cfg.hot_corners_enabled = next;
            app.cfg.save();
            app.settings.dirty = true;
            let msg = if next {
                tr(lang, "Esquinas activas macOS activadas", "macOS Hot Corners enabled")
            } else {
                tr(lang, "Esquinas activas macOS desactivadas", "macOS Hot Corners disabled")
            };
            (msg.into(), true, [48, 209, 88])
        }
        SiriIntent::OpenSettings => {
            app.pending_actions.push(AppAction::OpenSettings);
            (tr(lang, "Abriendo Ajustes de Aether", "Opening Aether Settings").into(), false, accent)
        }
        SiriIntent::ToggleTrayPopover => {
            app.pending_actions.push(AppAction::ToggleTrayPopover);
            (tr(lang, "Mostrando procesos en segundo plano", "Showing background processes").into(), false, accent)
        }
        SiriIntent::SetPowerPlan(plan) => {
            app.pending_actions.push(AppAction::SetPowerPlan(plan));
            (
                format!("{}: {}", tr(lang, "Plan de energía", "Power plan"), plan.label(lang)),
                true,
                plan.accent_rgb(),
            )
        }
        SiriIntent::OpenColorPicker => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::StartColorPicker);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::OpenClipboard => {
            app.siri.cancel();
            app.pending_actions.push(AppAction::OpenSpotlightClipboard);
            process_actions_inner(app);
            return None;
        }
        SiriIntent::SystemStatus => {
            let t = &live.telemetry;
            let msg = format!(
                "CPU {:.0}% · RAM {}% · ↓ {} · Aether {:.0} MB",
                t.sys_cpu_pct,
                t.sys_ram_pct,
                format_net_speed(t.net_down_kbps),
                t.own_ram_mb
            );
            (msg, true, [48, 209, 88])
        }
        SiriIntent::BatteryStatus => {
            let t = &live.telemetry;
            let msg = if t.has_battery {
                match lang {
                    Language::Es => format!(
                        "Batería al {}%{}",
                        t.battery_pct,
                        if t.is_charging { " (cargando)" } else { "" }
                    ),
                    Language::En => format!(
                        "Battery at {}%{}",
                        t.battery_pct,
                        if t.is_charging { " (charging)" } else { "" }
                    ),
                }
            } else {
                tr(lang, "Tu PC está conectado a corriente sin batería", "PC is running on AC power").into()
            };
            (msg, true, [48, 209, 88])
        }
        SiriIntent::EmptyRecycleBin => {
            app.pending_actions.push(AppAction::EmptyTrash);
            (tr(lang, "Vaciando la papelera", "Emptying recycle bin").into(), true, [255, 105, 97])
        }
        SiriIntent::SleepPc => {
            launch_path("rundll32.exe", "powrprof.dll,SetSuspendState 0,1,0");
            (tr(lang, "Suspendiendo el PC...", "Putting PC to sleep...").into(), true, accent)
        }

        // 🧮 Math, Web Search & Classic iPhone Siri Fun
        SiriIntent::MathCalc(val, expr) => {
            let res_str = if (val - val.round()).abs() < 1e-6 {
                format!("{:.0}", val.round())
            } else {
                format!("{:.2}", val)
            };
            copy_text_to_clipboard(&res_str);
            (format!("{} = {}", expr, res_str), true, accent)
        }
        SiriIntent::WebSearch { query, engine } => {
            let enc = url_encode_simple(&query);
            let (url, eng_name) = match engine {
                SearchEngine::Google => (format!("https://www.google.com/search?q={}", enc), "Google"),
                SearchEngine::YouTube => (format!("https://www.youtube.com/results?search_query={}", enc), "YouTube"),
                SearchEngine::Wikipedia => (
                    format!(
                        "https://{}.wikipedia.org/wiki/Special:Search?search={}",
                        if lang == Language::Es { "es" } else { "en" },
                        enc
                    ),
                    "Wikipedia",
                ),
                SearchEngine::Spotify => (format!("spotify:search:{}", enc), "Spotify"),
            };
            launch_path(&url, "");
            let msg = match lang {
                Language::Es => format!("Buscando «{}» en {}", query, eng_name),
                Language::En => format!("Searching «{}» on {}", query, eng_name),
            };
            (msg, true, accent)
        }
        SiriIntent::FlipCoin => {
            let ticks = unsafe { GetTickCount64() };
            let heads = (ticks / 7) % 2 == 0;
            let msg = if heads {
                tr(lang, "Ha salido Cara", "It's Heads")
            } else {
                tr(lang, "Ha salido Cruz", "It's Tails")
            };
            (msg.into(), true, [246, 192, 34])
        }
        SiriIntent::RollDice => {
            let ticks = unsafe { GetTickCount64() };
            let n = ((ticks.wrapping_mul(2654435761) >> 16) % 6) + 1;
            let msg = match lang {
                Language::Es => format!("Has sacado un {}", n),
                Language::En => format!("You rolled a {}", n),
            };
            (msg, true, [176, 108, 255])
        }
        SiriIntent::RandomNumber(lo, hi) => {
            let ticks = unsafe { GetTickCount64() };
            let span = (hi - lo + 1).max(1) as u64;
            let n = lo + ((ticks.wrapping_mul(1103515245) >> 12) % span) as i32;
            let msg = match lang {
                Language::Es => format!("Tu número es el {}", n),
                Language::En => format!("Your number is {}", n),
            };
            (msg, true, [176, 108, 255])
        }
        SiriIntent::TellJoke => (app.siri.next_joke(lang).to_string(), true, [255, 168, 52]),
        SiriIntent::Greeting => (
            tr(lang, "¡Hola! ¿En qué te ayudo hoy?", "Hey! How can I help you?").into(),
            true,
            accent,
        ),
        SiriIntent::Thanks => (
            tr(lang, "¡Para eso estoy!", "You're welcome!").into(),
            true,
            [48, 209, 88],
        ),
        SiriIntent::HelpCapabilities => (
            tr(
                lang,
                "Puedo abrir apps, controlar volumen por app, cambiar canciones, poner timers, clima y bloquear tu PC.",
                "I can open apps, adjust per-app volume, change songs, set timers, check weather and lock your PC.",
            )
            .into(),
            true,
            accent,
        ),
        SiriIntent::Cancel => {
            app.siri.cancel();
            app.island.mark_dirty();
            return None;
        }
        SiriIntent::Unknown(orig) => {
            let msg = match lang {
                Language::Es => format!("No entendí «{}». Prueba «abre Spotify» o «baja el volumen de...»", orig),
                Language::En => format!("Didn't catch «{}». Try «open Spotify» or «volume down»", orig),
            };
            (msg, true, [255, 159, 10])
        }
    };

    Some((reply, speak, col))
}

/// Custom Apple macOS Sequoia Liquid Glass right-click menu for the Windows Desktop!
/// (Hold Shift + Right-Click anytime if you want the native Windows 11 desktop menu.)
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
    let desktop_dir = std::env::var_os("USERPROFILE")
        .map(std::path::PathBuf::from)
        .map(|p| p.join("Desktop"));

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
