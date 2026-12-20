#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod color_picker;
mod config;
mod desktop_icons;
mod dock;
mod gfx;
mod island;
mod lock_screen;
mod macos_cursor;
mod media_audio;
mod net_data;
mod settings;
mod shared;
mod shell;
mod spotlight;
mod stack_popup;
mod tray;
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

use crate::color_picker::ColorPickerLoupe;
use crate::config::{default_widget_placements, tr, AppConfig, CustomPin, WidgetKind, WidgetSize};
use crate::desktop_icons::DesktopIconManager;
use crate::dock::DockWindow;
use crate::gfx::{open_file_dialog, save_file_dialog, wide, GfxContext};
use crate::island::IslandWindow;
use crate::lock_screen::LockScreenWindow;
use crate::media_audio::{AudioCommand, MediaAudioService};
use crate::net_data::{default_stocks, fetch_stock_quote, fetch_weather};
use crate::settings::{SettingsTab, SettingsWindow};
use crate::shared::{AppAction, SharedNetState, SharedTimer};
use crate::shell::{
    copy_text_to_clipboard, empty_recycle_bin, enforce_taskbar_hidden_if_enabled,
    get_primary_monitor_rect, hide_windows_taskbar, idle_time_secs, is_foreground_true_fullscreen,
    launch_path, launch_snipping_tool, lock_workstation, open_recycle_bin, restore_all_windows_ui,
    restore_windows_taskbar, set_desktop_icons_visible, set_keep_awake, set_start_with_windows,
    should_dock_auto_hide, snap_foreground_window, unclip_cursor_if_stuck,
};
use crate::spotlight::SpotlightWindow;
use crate::stack_popup::DownloadsStackPopup;
use crate::tray::{TrayIcon, WM_TRAY_ICON};
use crate::updater::{
    spawn_download_and_install, spawn_update_check, SharedUpdateState, UpdateStatus,
    CURRENT_VERSION,
};
use crate::wallpapers::{apply_preset_wallpaper_async, apply_wallpaper_file};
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

struct RestoreGuard;
impl Drop for RestoreGuard {
    fn drop(&mut self) {
        set_keep_awake(false);
        restore_all_windows_ui();
    }
}

struct AppState {
    host_hwnd: HWND,
    own_pid: u32,
    gfx: GfxContext,
    cfg: AppConfig,
    dock: DockWindow,
    island: IslandWindow,
    widgets: WidgetManager,
    desktop_icons: DesktopIconManager,
    settings: SettingsWindow,
    spotlight: SpotlightWindow,
    downloads_stack: DownloadsStackPopup,
    color_picker: ColorPickerLoupe,
    lock_screen: LockScreenWindow,
    tray: TrayIcon,
    media_svc: MediaAudioService,
    timer: SharedTimer,
    net: Arc<Mutex<SharedNetState>>,
    updater: Arc<Mutex<SharedUpdateState>>,
    net_loaded: bool,
    net_retry_count: u8,
    pending_actions: Vec<AppAction>,

    last_fast_win_check: Instant,
    last_housekeeping: Instant,
    last_ws_trim: Instant,
    last_net_refresh: Instant,
    hot_corner_state: Option<(u8, Instant, bool)>,
    should_dodge_dock: bool,
    is_true_fullscreen: bool,
    prev_true_fullscreen: bool,
    keep_awake: bool,

    benchmark_until: Option<Instant>,
    bench_frames: u32,
    bench_render_us_total: u64,
}

thread_local! {
    static APP: RefCell<Option<Box<AppState>>> = const { RefCell::new(None) };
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
                    WM_RBUTTONUP => app.dock.handle_right_up(&app.gfx, &mut app.cfg, &mut actions),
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
                    WM_RBUTTONUP => app.island.handle_right_up(&app.cfg, &mut actions),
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
                app.lock_screen
                    .handle_message(hwnd, msg, wparam, lparam, &app.media_svc);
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
                    .handle_message(msg, wparam, lparam, &app.cfg, &mut actions);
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
                app.downloads_stack.handle_message(msg, wparam, lparam);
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
                app.settings.open(&app.cfg, None);
            }
            AppAction::OpenSettingsTab(idx) => {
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
                app.spotlight.toggle(&app.cfg, app.own_pid);
            }
            AppAction::OpenSpotlightClipboard => {
                app.spotlight.open_with_query(&app.cfg, app.own_pid, "clip ");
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
                if snap_foreground_window(app.own_pid, mode) {
                    let msg = match mode {
                        0 => tr(app.cfg.language, "Ventana: Mitad Izquierda", "Snap: Left Half"),
                        1 => tr(app.cfg.language, "Ventana: Mitad Derecha", "Snap: Right Half"),
                        2 => tr(app.cfg.language, "Ventana: Maximizada", "Snap: Maximized"),
                        _ => tr(app.cfg.language, "Ventana: Estudio Centrada", "Snap: Centered Studio"),
                    };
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
            AppAction::ToggleMacosCursor => {
                app.cfg.macos_cursor = !app.cfg.macos_cursor;
                app.cfg.save();
                if app.cfg.macos_cursor {
                    macos_cursor::apply_macos_cursors();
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
                set_start_with_windows(app.cfg.start_with_windows);
                app.dock.sync_layout(&app.cfg);
                app.dock.refresh_apps(&app.gfx, &app.cfg);
                app.widgets.mark_all_dirty();
                app.settings.dirty = true;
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
                    _ => &[
                        (WidgetKind::Weather, WidgetSize::Small, 24, 24),
                        (WidgetKind::Calendar, WidgetSize::Small, 212, 24),
                        (WidgetKind::NowPlaying, WidgetSize::Medium, 24, 212),
                        (WidgetKind::SystemMonitor, WidgetSize::Medium, 24, 400),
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
                    app.settings.close();
                    app.spotlight.close();
                    app.downloads_stack.close();
                    app.lock_screen.lock(&app.gfx, &app.cfg);
                } else {
                    lock_workstation();
                }
            }
            AppAction::Screenshot => launch_snipping_tool(),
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
                let (ram_mb, cpu_pct) = app
                    .media_svc
                    .state
                    .lock()
                    .map(|s| (s.telemetry.own_ram_mb, s.telemetry.own_cpu_pct))
                    .unwrap_or((0.0, 0.0));
                let (slots, loaded) = app.dock.icon_counts();
                let diag = format!(
                    "Aether Interface Pro v{} | Direct2D 240Hz | RAM: {:.2} MB | CPU: {:.2}% | Display: {}x{} | Dock: {}/{} icons | Desktop Icons: {} | Active Widgets: {} | Taskbar Hidden: {} | Caffeine: {}",
                    CURRENT_VERSION,
                    ram_mb,
                    cpu_pct,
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
        app.island.show_toast(
            tr(app.cfg.language, "¡Temporizador finalizado!", "Timer finished!").into(),
            [255, 159, 10],
        );
        // Subtle Windows notification chime when countdown hits 00:00
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(
                windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK,
            );
        }
    }

    if now.duration_since(app.last_fast_win_check) >= Duration::from_millis(65) {
        app.last_fast_win_check = now;
        let next_fs = is_foreground_true_fullscreen(app.own_pid);
        if app.prev_true_fullscreen && !next_fs {
            // Leaving fullscreen game (e.g. pausing/alt-tabbing out of Rocket League) -> guarantee cursor is never trapped in a stale ClipCursor box!
            unclip_cursor_if_stuck();
        }
        app.prev_true_fullscreen = next_fs;
        app.is_true_fullscreen = next_fs;
        let zone_top = app.dock.dock_zone_top_px(&app.cfg);
        app.should_dodge_dock = should_dock_auto_hide(
            app.own_pid,
            zone_top,
            app.cfg.dock_dodge_windows,
            app.cfg.dock_auto_hide_fullscreen,
        );
    }

    if now.duration_since(app.last_housekeeping) >= Duration::from_millis(900) {
        app.last_housekeeping = now;
        // Never touch Explorer taskbar or refresh Dock while a DX11/Vulkan game is true fullscreen!
        if !app.is_true_fullscreen {
            enforce_taskbar_hidden_if_enabled(app.cfg.hide_taskbar);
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

    if now.duration_since(app.last_ws_trim) >= Duration::from_secs(20)
        && !app.dock.is_animating()
        && !app.island.is_animating()
    {
        app.last_ws_trim = now;
        unsafe {
            let _ = EmptyWorkingSet(GetCurrentProcess());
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

    let live_snap = app
        .media_svc
        .state
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();

    let t0 = Instant::now();

    app.dock.update_cursor_and_physics(
        &app.cfg,
        app.should_dodge_dock,
        app.downloads_stack.visible,
        app.is_true_fullscreen,
    );
    app.dock.render_if_dirty(&mut app.gfx, &app.cfg);

    app.island.update_physics(
        &app.cfg,
        &live_snap,
        &app.timer,
        &app.media_svc,
        app.is_true_fullscreen,
    );
    let net_snap = app.net.lock().map(|g| g.clone()).unwrap_or_default();
    app.island
        .render_if_dirty(&mut app.gfx, &app.cfg, &live_snap, &net_snap, &app.timer);

    app.widgets
        .tick_and_render(&mut app.gfx, &app.cfg, &net_snap, &live_snap, &app.timer);
    app.desktop_icons
        .tick_and_render(&mut app.gfx, &mut app.cfg, app.is_true_fullscreen);
    let upd_status = app
        .updater
        .lock()
        .map(|g| g.status.clone())
        .unwrap_or(UpdateStatus::Idle);
    app.settings
        .render_if_dirty(&mut app.gfx, &app.cfg, &live_snap, &upd_status);
    app.spotlight.render_if_dirty(&mut app.gfx, &app.cfg);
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

    // Optional macOS Hot Corners (180ms corner dwell, disabled in true fullscreen)
    if app.cfg.hot_corners_enabled && !app.is_true_fullscreen && !app.color_picker.active {
        let mut pt = POINT::default();
        unsafe { let _ = GetCursorPos(&mut pt); }
        let mon = get_primary_monitor_rect();
        let corner = if pt.x <= mon.left + 4 && pt.y <= mon.top + 4 {
            Some(0u8) // Top-Left -> Spotlight
        } else if pt.x >= mon.right - 5 && pt.y <= mon.top + 4 {
            Some(1u8) // Top-Right -> Dynamic Island
        } else if pt.x >= mon.right - 5 && pt.y >= mon.bottom - 5 {
            Some(2u8) // Bottom-Right -> Toggle Widgets
        } else if pt.x <= mon.left + 4 && pt.y >= mon.bottom - 5 {
            Some(3u8) // Bottom-Left -> Color Picker Loupe
        } else {
            None
        };
        match (corner, app.hot_corner_state) {
            (Some(c), Some((prev_c, since, fired))) if prev_c == c => {
                if !fired && now.duration_since(since) >= Duration::from_millis(180) {
                    app.hot_corner_state = Some((c, since, true));
                    match c {
                        0 => app.pending_actions.push(AppAction::OpenSpotlight),
                        1 => app.island.toggle_expanded(),
                        2 => app.pending_actions.push(AppAction::ToggleWidgets),
                        3 => app.pending_actions.push(AppAction::StartColorPicker),
                        _ => {}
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
        || app.island.is_animating()
        || app.settings.is_animating()
        || app.spotlight.is_animating()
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
                        || a.island.is_animating()
                        || a.settings.is_animating()
                        || a.spotlight.is_animating()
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
                        app.settings.open(&app.cfg, None);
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
        WM_TRAY_ICON => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(app) = opt.as_deref_mut() {
                        let mut actions = Vec::new();
                        app.tray.handle_callback(lparam, &app.cfg, app.keep_awake, &mut actions);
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
    }

    let gfx = GfxContext::new().expect("Direct2D init failed");
    let dock = DockWindow::new(&gfx, &cfg).expect("DockWindow init failed");
    let island = IslandWindow::new(&gfx, &cfg).expect("IslandWindow init failed");
    let mut widgets = WidgetManager::new();
    widgets.sync_with_config(&gfx, &cfg);
    let mut desktop_icons = DesktopIconManager::new();
    desktop_icons.sync_with_config(&gfx, &mut cfg);
    let settings = SettingsWindow::new(&gfx, &cfg).expect("SettingsWindow init failed");
    let spotlight = SpotlightWindow::new().expect("SpotlightWindow init failed");
    let downloads_stack = DownloadsStackPopup::new().expect("DownloadsStackPopup init failed");
    let color_picker = ColorPickerLoupe::new().expect("ColorPickerLoupe init failed");
    let lock_screen = LockScreenWindow::new().expect("LockScreenWindow init failed");
    let tray = TrayIcon::new(host_hwnd);
    let media_svc = MediaAudioService::start();

    if cfg.hide_taskbar {
        hide_windows_taskbar(cfg.reclaim_work_area);
    }
    if cfg.hide_desktop_icons || cfg.macos_desktop_icons {
        set_desktop_icons_visible(false);
    }
    if cfg.start_with_windows {
        set_start_with_windows(true);
    }
    if cfg.macos_cursor && !benchmark_mode {
        macos_cursor::apply_macos_cursors();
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
        island,
        widgets,
        desktop_icons,
        settings,
        spotlight,
        downloads_stack,
        color_picker,
        lock_screen,
        tray,
        media_svc,
        timer: SharedTimer::default(),
        net,
        updater,
        net_loaded: false,
        net_retry_count: 0,
        pending_actions: Vec::new(),
        last_fast_win_check: now - Duration::from_secs(1),
        last_housekeeping: now - Duration::from_secs(1),
        last_ws_trim: now - Duration::from_secs(18),
        last_net_refresh: now,
        hot_corner_state: None,
        should_dodge_dock: false,
        is_true_fullscreen: false,
        prev_true_fullscreen: false,
        keep_awake: false,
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
        let _ = SetTimer(host_hwnd, TIMER_IDLE_ID, 33, None);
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
    }

    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().take() {
            app.media_svc.send(AudioCommand::Shutdown);
        }
    });
    restore_all_windows_ui();
    unsafe {
        CoUninitialize();
    }
}
