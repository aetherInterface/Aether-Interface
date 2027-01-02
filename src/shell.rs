use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    BOOL, COLORREF, GENERIC_WRITE, HANDLE, HWND, LPARAM, MAX_PATH, POINT, RECT, SYSTEMTIME, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
    GetDC, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, RedrawWindow, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, SRCCOPY,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, STGM,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SZ,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount, GetTickCount64};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetLastInputInfo, IsWindowEnabled, SendInput, SetActiveWindow, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, LASTINPUTINFO, VK_MENU,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellLinkW,
    SHAppBarMessage, SHEmptyRecycleBinW, SHFileOperationW, SHGetKnownFolderItem,
    SHQueryRecycleBinW, SHQueryUserNotificationState, ShellExecuteW, ShellLink, ABM_GETSTATE,
    ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT,
    FO_DELETE, KF_FLAG_DEFAULT, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
    SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHFILEOPSTRUCTW, SHQUERYRBINFO, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, SLGP_RAWPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, ClipCursor, EnumChildWindows, EnumWindows,
    FindWindowExW, FindWindowW, GetAncestor, GetClassNameW, GetClipCursor, GetForegroundWindow,
    GetLastActivePopup, GetLayeredWindowAttributes, GetWindow, GetWindowLongPtrW, GetWindowLongW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    IsZoomed, PostMessageW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, SwitchToThisWindow, SystemParametersInfoW,
    ASFW_ANY, GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GW_HWNDPREV, GW_OWNER, HWND_BOTTOM, HWND_TOP,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, SPIF_SENDCHANGE, SPI_GETCLIENTAREAANIMATION,
    SPI_GETWORKAREA, SPI_SETWORKAREA,
    SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_CLOSE, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_THICKFRAME,
};

use crate::config::{AppConfig, RecoveryState};

/// Returns `true` if Windows "Show animations in Windows" (`SPI_GETCLIENTAREAANIMATION`)
/// is disabled by the user in Accessibility / Visual Effects settings.
pub fn system_prefers_reduced_motion() -> bool {
    let mut anim_enabled = BOOL(1);
    unsafe {
        if SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut anim_enabled as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            return !anim_enabled.as_bool();
        }
    }
    false
}

/// Resolves Windows known folders, including redirected OneDrive locations.
pub fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, HANDLE::default()).ok()?;
        let path = p.to_string().ok().map(std::path::PathBuf::from);
        CoTaskMemFree(Some(p.0 as *const _));
        path
    }
}
use crate::gfx::wide;

static TASKBAR_HIDDEN: AtomicBool = AtomicBool::new(false);
static TASKBAR_HIDE_HOOK: AtomicIsize = AtomicIsize::new(0);
static LAST_AUTOHIDE_REASSERT_MS: AtomicU64 = AtomicU64::new(0);
static DESKTOP_ICONS_HIDDEN: AtomicBool = AtomicBool::new(false);
static TOPLEVEL_WW_CACHE: Mutex<Option<(Instant, Option<isize>)>> = Mutex::new(None);
static ORIGINAL_WORK_AREA: Mutex<Option<RECT>> = Mutex::new(None);
static ORIGINAL_MONITOR_WORK_AREAS: Mutex<Vec<(RECT, RECT)>> = Mutex::new(Vec::new());
static ORIGINAL_TASKBAR_STATE: Mutex<Option<u32>> = Mutex::new(None);
static WORK_AREA_MARGINS: Mutex<Option<[i32; 4]>> = Mutex::new(None);

type WinEventProc = unsafe extern "system" fn(
    h_win_event_hook: isize,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    dw_event_thread: u32,
    dwms_event_time: u32,
);

#[link(name = "user32")]
extern "system" {
    fn SetWinEventHook(
        event_min: u32,
        event_max: u32,
        hmod_win_event_proc: isize,
        pfn_win_event_proc: WinEventProc,
        id_process: u32,
        id_thread: u32,
        dw_flags: u32,
    ) -> isize;
    fn UnhookWinEvent(h_win_event_hook: isize) -> BOOL;
}

const EVENT_OBJECT_SHOW: u32 = 0x8002;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const OBJID_WINDOW: i32 = 0;

unsafe extern "system" fn taskbar_show_event_proc(
    _hook: isize,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _tid: u32,
    _time: u32,
) {
    if event != EVENT_OBJECT_SHOW
        || id_object != OBJID_WINDOW
        || hwnd.0.is_null()
        || !TASKBAR_HIDDEN.load(Ordering::Relaxed)
    {
        return;
    }
    let mut cls_buf = [0u16; 48];
    let len = GetClassNameW(hwnd, &mut cls_buf) as usize;
    if len == 0 {
        return;
    }
    let cls = String::from_utf16_lossy(&cls_buf[..len]);
    if cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd" {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// Installs a zero-CPU Win32 `EVENT_OBJECT_SHOW` hook scoped to `explorer.exe` so Windows 10/11
/// can NEVER flash or reveal `Shell_TrayWnd` / `Shell_SecondaryTrayWnd` on bottom-edge hover or
/// `ABS_AUTOHIDE` transitions while Aether is hiding the taskbar.
pub fn install_taskbar_hide_hook(reinstall: bool) {
    if reinstall {
        uninstall_taskbar_hide_hook();
    } else if TASKBAR_HIDE_HOOK.load(Ordering::SeqCst) != 0 {
        return;
    }
    unsafe {
        let primary_cls = wide("Shell_TrayWnd");
        let explorer_pid = FindWindowW(PCWSTR(primary_cls.as_ptr()), PCWSTR::null())
            .ok()
            .filter(|h| !h.0.is_null())
            .map(|h| {
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                pid
            })
            .unwrap_or(0);
        let h = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            0,
            taskbar_show_event_proc,
            explorer_pid,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if h != 0 {
            let prev = TASKBAR_HIDE_HOOK.swap(h, Ordering::SeqCst);
            if prev != 0 {
                let _ = UnhookWinEvent(prev);
            }
        }
    }
}

pub fn uninstall_taskbar_hide_hook() {
    let prev = TASKBAR_HIDE_HOOK.swap(0, Ordering::SeqCst);
    if prev != 0 {
        unsafe {
            let _ = UnhookWinEvent(prev);
        }
    }
}

fn query_taskbar_appbar_state() -> u32 {
    let mut abd = APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32 }
}

fn set_taskbar_appbar_state(state_flags: u32) {
    unsafe {
        let primary_cls = wide("Shell_TrayWnd");
        let Ok(tray) = FindWindowW(PCWSTR(primary_cls.as_ptr()), PCWSTR::null()) else {
            return;
        };
        if tray.0.is_null() {
            return;
        }
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: tray,
            lParam: LPARAM(state_flags as isize),
            ..Default::default()
        };
        let _ = SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

/// Rebase saved work areas after a resolution or display topology change.
pub fn rebase_work_area() {
    let margins = *WORK_AREA_MARGINS.lock().unwrap_or_else(|e| e.into_inner());
    let mons = get_all_monitor_infos();
    let mut updated_primary: Option<RECT> = None;

    if let Some([l, t, r, b]) = margins {
        let mon = get_primary_monitor_rect();
        let area = RECT {
            left: mon.left + l,
            top: mon.top + t,
            right: mon.right - r,
            bottom: mon.bottom - b,
        };
        if area.right > area.left && area.bottom > area.top {
            *ORIGINAL_WORK_AREA.lock().unwrap_or_else(|e| e.into_inner()) = Some(area);
            updated_primary = Some(area);
        }
    }

    {
        let mut all_guard = ORIGINAL_MONITOR_WORK_AREAS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut next_all: Vec<(RECT, RECT)> = Vec::with_capacity(mons.len());
        for (mon, cur_work, is_primary) in &mons {
            let wa = if *is_primary {
                updated_primary
                    .or_else(|| all_guard.iter().find(|(m, _)| *m == *mon).map(|(_, w)| *w))
                    .unwrap_or(*cur_work)
            } else {
                all_guard
                    .iter()
                    .find(|(m, _)| *m == *mon)
                    .map(|(_, w)| *w)
                    .unwrap_or(*cur_work)
            };
            next_all.push((*mon, sanitize_captured_work_area(*mon, wa)));
        }
        *all_guard = next_all;
    }

    if let Some(area) = updated_primary {
        save_recovery_snapshot(
            TASKBAR_HIDDEN.load(Ordering::SeqCst),
            DESKTOP_ICONS_HIDDEN.load(Ordering::SeqCst),
            area,
        );
    }
}
/// Caches resolved Windows Taskbar `.lnk` shortcuts by folder signature `(count, max_mtime)` so
/// 900ms Dock refreshes do ZERO COM `ShellLink` disk I/O on the main UI thread!
static TASKBAR_PIN_CACHE: Mutex<Option<((usize, u64), Vec<(String, String, String)>)>> =
    Mutex::new(None);

#[derive(Debug, Clone)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub target_path: String,
    pub args: String,
    pub is_pinned: bool,
    pub is_running: bool,
    pub is_active: bool,
    pub hwnds: Vec<isize>,
}

pub fn get_primary_monitor_rect() -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return mi.rcMonitor;
        }
    }
    RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
}

/// Returns the DPI scale factor (`1.0` = 96 DPI, `1.25` = 120 DPI, etc.) for the monitor
/// containing `rect`.
pub fn get_monitor_dpi_scale(mon: RECT) -> f32 {
    unsafe {
        let center = POINT {
            x: (mon.left + mon.right) / 2,
            y: (mon.top + mon.bottom) / 2,
        };
        let hmon = MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST);
        let mut dx = 96u32;
        let mut dy = 96u32;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx >= 96 {
            return (dx as f32) / 96.0;
        }
    }
    1.0
}

/// Returns the monitor `RECT` currently owning user focus (foreground window's monitor,
/// or cursor's monitor when the desktop or Aether itself is active).
pub fn get_active_monitor_rect(own_pid: u32) -> RECT {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() && IsWindowVisible(fg).as_bool() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid != 0 && pid != own_pid && !is_live_wallpaper_window(fg, pid) {
                let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    return mi.rcMonitor;
                }
            }
        }
    }
    get_cursor_monitor_rect()
}

/// Returns all connected monitors as `(rcMonitor, rcWork, is_primary)`,
/// sorted Primary first, then left-to-right.
pub fn get_all_monitor_infos() -> Vec<(RECT, RECT, bool)> {
    unsafe extern "system" fn enum_mon_info_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _clip: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<(RECT, RECT, bool)>);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let is_primary = (mi.dwFlags & 1) != 0; // MONITORINFOF_PRIMARY == 0x1
            list.push((mi.rcMonitor, mi.rcWork, is_primary));
        }
        BOOL(1)
    }

    let mut list: Vec<(RECT, RECT, bool)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_mon_info_cb),
            LPARAM(&mut list as *mut Vec<(RECT, RECT, bool)> as isize),
        );
    }
    if list.is_empty() {
        list.push((get_primary_monitor_rect(), get_primary_work_area(), true));
    } else {
        list.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.0.left.cmp(&b.0.left))
                .then_with(|| a.0.top.cmp(&b.0.top))
        });
    }
    list
}

/// Returns all connected monitors as `(rcMonitor, is_primary)`, sorted Primary first, then left-to-right.
pub fn get_all_monitor_rects() -> Vec<(RECT, bool)> {
    get_all_monitor_infos()
        .into_iter()
        .map(|(mon, _, is_primary)| (mon, is_primary))
        .collect()
}

/// Returns the monitor `RECT` containing (or nearest to) the given virtual desktop point.
pub fn get_monitor_rect_for_point(pt: POINT) -> RECT {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return mi.rcMonitor;
        }
    }
    get_primary_monitor_rect()
}

/// Returns the bounding union of all connected monitors across the virtual desktop.
pub fn get_virtual_desktop_bounds() -> RECT {
    let mons = get_all_monitor_rects();
    let mut union = mons[0].0;
    for (r, _) in mons.iter().skip(1) {
        union.left = union.left.min(r.left);
        union.top = union.top.min(r.top);
        union.right = union.right.max(r.right);
        union.bottom = union.bottom.max(r.bottom);
    }
    union
}

pub fn get_primary_work_area() -> RECT {
    let mut rc = RECT::default();
    unsafe {
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut _ as *mut _),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            return rc;
        }
    }
    get_primary_monitor_rect()
}

pub fn get_dpi_scale(hwnd: HWND) -> f32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        if dpi >= 96 {
            (dpi as f32) / 96.0
        } else {
            1.0
        }
    }
}

pub fn set_click_through(hwnd: HWND, click_through: bool) {
    unsafe {
        let cur = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let flag = WS_EX_TRANSPARENT.0 as isize;
        let is_set = (cur & flag) != 0;
        if is_set != click_through {
            let next = if click_through { cur | flag } else { cur & !flag };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
        }
    }
}

/// Returns true if an executable filename belongs to a live wallpaper engine (Wallpaper Engine, Lively, Sucrose, etc.).
pub fn is_live_wallpaper_process_name(exe_name_lower: &str) -> bool {
    matches!(
        exe_name_lower,
        "wallpaper32.exe"
            | "wallpaper64.exe"
            | "webwallpaper32.exe"
            | "webwallpaper64.exe"
            | "lively.exe"
    ) || exe_name_lower.starts_with("lively.player.")
        || exe_name_lower.starts_with("sucrose.player.")
}

/// Returns true if `hwnd` is a Windows desktop surface or an animated live-wallpaper canvas
/// (Wallpaper Engine, Lively Wallpaper, `Progman`, `WorkerW`, `WPEDesktop*`, etc.),
/// while returning false for normal user settings dialogs (e.g., Wallpaper Engine browser UI with `WS_CAPTION`).
pub fn is_live_wallpaper_window(hwnd: HWND, pid: u32) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        if matches!(
            cls.as_str(),
            "Progman" | "WorkerW" | "WPWorkerW" | "SHELLDLL_DefView" | "SysListView32"
        ) || cls.starts_with("WPEDesktop")
        {
            return true;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        if !root.0.is_null() && root != hwnd {
            let rlen = GetClassNameW(root, &mut cls_buf) as usize;
            let rcls = String::from_utf16_lossy(&cls_buf[..rlen]);
            if matches!(rcls.as_str(), "Progman" | "WorkerW" | "WPWorkerW")
                || rcls.starts_with("WPEDesktop")
            {
                return true;
            }
        }
        let p = if pid != 0 {
            pid
        } else {
            let mut tp = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut tp));
            tp
        };
        if p != 0 {
            if let Some(exe) = get_process_exe_path(p) {
                let fname = Path::new(&exe)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if is_live_wallpaper_process_name(&fname) {
                    // Only treat borderless wallpaper canvases (not normal titled settings windows) as wallpaper surfaces.
                    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                    if (style & WS_CAPTION.0) == 0 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Detects whether a top-level visible `WorkerW` window hosting Wallpaper Engine / Lively / `SHELLDLL_DefView`
/// sits in the normal Z-order band (Windows 10 & Windows 11 21H2–23H2 legacy WorkerW mode).
/// On Windows 11 24H2/25H2/26H2 Raised Desktop, Wallpaper Engine's `WorkerW` is a child of `Progman`
/// (`ZBID_DESKTOP`), so this fast-returns `None` and `HWND_BOTTOM` keeps everything strictly above it!
fn find_toplevel_wallpaper_workerw() -> Option<HWND> {
    struct WwCtx {
        found: Option<HWND>,
    }
    unsafe extern "system" fn child_is_live_wp(child: HWND, lparam: LPARAM) -> BOOL {
        let matched = &mut *(lparam.0 as *mut bool);
        let mut cls_buf = [0u16; 64];
        let n = GetClassNameW(child, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..n]);
        if cls == "SHELLDLL_DefView"
            || cls.starts_with("WPEDesktop")
            || cls == "SDL_app"
            || cls == "CefBrowserWindow"
            || cls == "Chrome_WidgetWin_0"
        {
            *matched = true;
            return BOOL(0);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(child, Some(&mut pid));
        if pid != 0 {
            if let Some(exe) = get_process_exe_path(pid) {
                let fname = Path::new(&exe)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if is_live_wallpaper_process_name(&fname) {
                    *matched = true;
                    return BOOL(0);
                }
            }
        }
        BOOL(1)
    }

    unsafe extern "system" fn enum_top_ww(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut WwCtx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut cls_buf = [0u16; 32];
        let n = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..n]);
        if cls != "WorkerW" && cls != "WPWorkerW" {
            return BOOL(1);
        }
        let mut has_wp_child = false;
        let _ = EnumChildWindows(
            hwnd,
            Some(child_is_live_wp),
            LPARAM(&mut has_wp_child as *mut bool as isize),
        );
        if has_wp_child {
            ctx.found = Some(hwnd);
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = WwCtx { found: None };
    unsafe {
        let _ = EnumWindows(Some(enum_top_ww), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.found
}

fn find_toplevel_wallpaper_workerw_cached() -> Option<HWND> {
    if let Ok(guard) = TOPLEVEL_WW_CACHE.lock() {
        if let Some((at, cached)) = *guard {
            if at.elapsed() < Duration::from_millis(250) {
                return cached.and_then(|raw| {
                    let h = HWND(raw as *mut _);
                    if unsafe { IsWindow(h).as_bool() } {
                        Some(h)
                    } else {
                        None
                    }
                });
            }
        }
    }
    let found = find_toplevel_wallpaper_workerw();
    if let Ok(mut guard) = TOPLEVEL_WW_CACHE.lock() {
        *guard = Some((Instant::now(), found.map(|h| h.0 as isize)));
    }
    found
}

/// Computes the exact `hwndInsertAfter` anchor keeping Aether desktop widgets & macOS icons
/// strictly ABOVE both `Progman` AND any Wallpaper Engine `WorkerW` canvas, and strictly BEHIND every normal app!
pub fn desktop_anchor_insert_after(self_hwnd: HWND) -> HWND {
    if let Some(worker_w) = find_toplevel_wallpaper_workerw_cached() {
        unsafe {
            let mut cur = worker_w;
            for _ in 0..64 {
                let Ok(prev) = GetWindow(cur, GW_HWNDPREV) else {
                    break;
                };
                if prev.0.is_null() {
                    break;
                }
                cur = prev;
                if prev == self_hwnd {
                    continue;
                }
                if !IsWindowVisible(prev).as_bool() {
                    continue;
                }
                // Never insert behind a TOPMOST window (Dock/Island/MenuBar) — stay strictly in the normal band!
                let ex = GetWindowLongW(prev, GWL_EXSTYLE) as u32;
                if (ex & WS_EX_TOPMOST.0) != 0 {
                    continue;
                }
                let mut cls_buf = [0u16; 64];
                let n = GetClassNameW(prev, &mut cls_buf) as usize;
                let cls = String::from_utf16_lossy(&cls_buf[..n]);
                if matches!(
                    cls.as_str(),
                    "Progman"
                        | "WorkerW"
                        | "WPWorkerW"
                        | "AetherDesktopWidgetWnd"
                        | "AetherDesktopIconWnd"
                        | "AetherDesktopMarqueeWnd"
                ) {
                    continue;
                }
                // Insert immediately behind this lowest normal window -> strictly ABOVE Wallpaper Engine WorkerW!
                return prev;
            }
            // No normal windows above WorkerW -> place at top of non-topmost band (above WorkerW, below Dock/Island!)
            return HWND_TOP;
        }
    }
    HWND_BOTTOM
}

/// Keeps a desktop widget/icon pinned strictly ABOVE `Progman` & Wallpaper Engine (`WorkerW`)
/// and strictly BEHIND every normal application window!
pub fn anchor_widget_above_desktop(hwnd: HWND) {
    let insert_after = desktop_anchor_insert_after(hwnd);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

fn find_all_taskbars() -> Vec<HWND> {
    let mut list = Vec::new();
    unsafe {
        let primary_cls = wide("Shell_TrayWnd");
        if let Ok(hwnd) = FindWindowW(PCWSTR(primary_cls.as_ptr()), PCWSTR::null()) {
            if !hwnd.0.is_null() {
                list.push(hwnd);
            }
        }
        let sec_cls = wide("Shell_SecondaryTrayWnd");
        let mut prev = HWND::default();
        loop {
            match FindWindowExW(HWND::default(), prev, PCWSTR(sec_cls.as_ptr()), PCWSTR::null()) {
                Ok(h) if !h.0.is_null() => {
                    list.push(h);
                    prev = h;
                }
                _ => break,
            }
        }
    }
    list
}

fn rects_belong_to_monitor(mon: RECT, wa: RECT) -> bool {
    wa.right > wa.left
        && wa.bottom > wa.top
        && wa.left >= mon.left
        && wa.top >= mon.top
        && wa.right <= mon.right
        && wa.bottom <= mon.bottom
}

/// Removes any stale top Menu Bar AppBar offset accidentally persisted in `recovery.json`
/// by earlier builds (Windows never docks taskbars on BOTH top and bottom simultaneously).
fn sanitize_captured_work_area(mon: RECT, mut work: RECT) -> RECT {
    if work.top > mon.top
        && work.top - mon.top <= 64
        && work.bottom < mon.bottom
        && work.bottom > work.top + 200
    {
        work.top = mon.top;
    }
    work
}

/// Captures every connected monitor's native Windows work area BEFORE Aether registers its
/// top Menu Bar AppBar or hides the Windows taskbar, so shutdown restores every monitor cleanly.
pub fn snapshot_original_work_areas_if_unset() {
    let mons = get_all_monitor_infos();
    let prev_recovery = RecoveryState::load();

    let primary_wa = {
        let mut orig_guard = ORIGINAL_WORK_AREA.lock().unwrap_or_else(|e| e.into_inner());
        if orig_guard.is_none() {
            let primary_mon = mons
                .first()
                .map(|m| m.0)
                .unwrap_or_else(get_primary_monitor_rect);
            let raw_wa = if let Some(prev) = prev_recovery.as_ref() {
                let r = prev.original_work_area;
                RECT {
                    left: r[0],
                    top: r[1],
                    right: r[2],
                    bottom: r[3],
                }
            } else {
                mons.first()
                    .map(|m| m.1)
                    .unwrap_or_else(get_primary_work_area)
            };
            *orig_guard = Some(sanitize_captured_work_area(primary_mon, raw_wa));
        }
        orig_guard.unwrap_or_else(get_primary_work_area)
    };

    {
        let mut margins = WORK_AREA_MARGINS.lock().unwrap_or_else(|e| e.into_inner());
        if margins.is_none() {
            let mon = get_primary_monitor_rect();
            *margins = Some([
                (primary_wa.left - mon.left).max(0),
                (primary_wa.top - mon.top).max(0),
                (mon.right - primary_wa.right).max(0),
                (mon.bottom - primary_wa.bottom).max(0),
            ]);
        }
    }

    let mut orig_all = ORIGINAL_MONITOR_WORK_AREAS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if orig_all.is_empty() {
        for (mon, cur_work, is_primary) in &mons {
            let saved_wa = if let Some(prev) = prev_recovery.as_ref() {
                prev.original_monitor_work_areas
                    .iter()
                    .map(|r| RECT {
                        left: r[0],
                        top: r[1],
                        right: r[2],
                        bottom: r[3],
                    })
                    .find(|wa| rects_belong_to_monitor(*mon, *wa))
                    .or_else(|| if *is_primary { Some(primary_wa) } else { None })
                    .unwrap_or(*cur_work)
            } else if *is_primary {
                primary_wa
            } else {
                *cur_work
            };
            orig_all.push((*mon, sanitize_captured_work_area(*mon, saved_wa)));
        }
    }

    let mut state_guard = ORIGINAL_TASKBAR_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if state_guard.is_none() {
        let saved_state = prev_recovery
            .as_ref()
            .and_then(|r| r.original_taskbar_state)
            .unwrap_or_else(query_taskbar_appbar_state);
        *state_guard = Some(saved_state);
    }
}

/// Computes the exact target work area for a single monitor (`is_primary` or secondary).
/// - `top_bar_reserve_px` is the pixel height reserved at the top of THIS monitor (`0` if no bar).
/// - When `reclaim_bottom` is `true`, reclaims the entire hidden Windows taskbar strip on EVERY
///   monitor (bottom, top, left, or right edge) while keeping any top Menu Bar cleanly reserved.
/// - Leaves a 1px bottom safety margin ONLY when a monitor has no top bar reserve AND a live
///   wallpaper engine is actively running, preventing Wallpaper Engine fullscreen auto-pause.
pub fn compute_target_work_area(
    mon: RECT,
    orig_work: RECT,
    reserve_top_on_this_monitor: bool,
    reclaim_bottom: bool,
    top_bar_reserve_px: i32,
    live_wallpaper_active: bool,
) -> RECT {
    let top_pad = if reserve_top_on_this_monitor {
        top_bar_reserve_px.clamp(0, 64)
    } else {
        0
    };
    let mon_h = (mon.bottom - mon.top).max(1);
    let min_h = 480.min(mon_h);

    if reclaim_bottom {
        let top = (mon.top + top_pad).min(mon.bottom - min_h);
        let bottom_pad = if top == mon.top && live_wallpaper_active {
            1
        } else {
            0
        };
        let bottom = (mon.bottom - bottom_pad).max(top + min_h);
        RECT {
            left: mon.left,
            top,
            right: mon.right,
            bottom,
        }
    } else {
        let base = if rects_belong_to_monitor(mon, orig_work) {
            orig_work
        } else {
            mon
        };
        let top = base.top.max((mon.top + top_pad).min(mon.bottom - min_h));
        let bottom = base.bottom.max(top + min_h).min(mon.bottom);
        RECT {
            left: base.left,
            top,
            right: base.right,
            bottom,
        }
    }
}

/// Computes `(x, y, w, h)` to expand or adjust an already-maximized window to match `target_wa`
/// while preserving its invisible DWM frame borders. Returns `None` if already aligned.
fn compute_maximized_sync_pos(
    raw_rc: RECT,
    vis_rc: RECT,
    target_wa: RECT,
) -> Option<(i32, i32, i32, i32)> {
    if (vis_rc.left - target_wa.left).abs() <= 2
        && (vis_rc.top - target_wa.top).abs() <= 2
        && (vis_rc.right - target_wa.right).abs() <= 2
        && (vis_rc.bottom - target_wa.bottom).abs() <= 2
    {
        return None;
    }
    let pad_l = (vis_rc.left - raw_rc.left).clamp(0, 16);
    let pad_t = (vis_rc.top - raw_rc.top).clamp(0, 16);
    let pad_r = (raw_rc.right - vis_rc.right).clamp(0, 16);
    let pad_b = (raw_rc.bottom - vis_rc.bottom).clamp(0, 16);
    let x = target_wa.left - pad_l;
    let y = target_wa.top - pad_t;
    let w = (target_wa.right - target_wa.left) + pad_l + pad_r;
    let h = (target_wa.bottom - target_wa.top) + pad_t + pad_b;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some((x, y, w, h))
}

/// Detects Aero-snapped half/third windows whose bottom edge was clipped by the old Windows 10
/// taskbar (`orig_work.bottom`, e.g. `1040`) and expands ONLY their vertical span to `target_wa`
/// while preserving their exact horizontal position and width.
fn compute_snapped_expand_pos(
    raw_rc: RECT,
    vis_rc: RECT,
    orig_work: RECT,
    target_wa: RECT,
) -> Option<(i32, i32, i32, i32)> {
    // Only touch tall windows snapped from top to old taskbar bottom (e.g. Win+Left / Win+Right)
    let clipped_by_old_taskbar = orig_work.bottom < target_wa.bottom - 12
        && (vis_rc.bottom - orig_work.bottom).abs() <= 10
        && vis_rc.top <= target_wa.top + 12
        && (vis_rc.bottom - vis_rc.top) >= ((orig_work.bottom - orig_work.top) * 85) / 100;
    if !clipped_by_old_taskbar {
        return None;
    }
    let pad_t = (vis_rc.top - raw_rc.top).clamp(0, 16);
    let pad_b = (raw_rc.bottom - vis_rc.bottom).clamp(0, 16);
    let new_top_vis = vis_rc.top.max(target_wa.top);
    let y = new_top_vis - pad_t;
    let w = raw_rc.right - raw_rc.left;
    let h = (target_wa.bottom - new_top_vis) + pad_t + pad_b;
    if w <= 0 || h <= 0 {
        return None;
    }
    Some((raw_rc.left, y, w, h))
}

/// Smoothly resizes already-maximized (`IsZoomed`) AND previously taskbar-clipped Aero-snapped
/// windows living on monitors whose work area just changed so they immediately reclaim the bottom
/// taskbar space cleanly across every monitor!
fn sync_maximized_windows_to_work_area(changed: &[(RECT, RECT, RECT)], own_pid: u32) {
    if changed.is_empty() {
        return;
    }
    struct SyncCtx<'a> {
        changed: &'a [(RECT, RECT, RECT)], // (mon, orig_work, target_wa)
        own_pid: u32,
    }
    unsafe extern "system" fn sync_enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &*(lparam.0 as *const SyncCtx<'_>);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 && (ex & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "WPWorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "ApplicationManager_ImmersiveShellWindow"
                | "Xaml_WindowedPopupClass"
                | "ForegroundStaging"
        ) || is_live_wallpaper_window(hwnd, pid)
        {
            return BOOL(1);
        }

        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if (style & WS_CAPTION.0) == 0 && (style & WS_THICKFRAME.0) == 0 {
            return BOOL(1);
        }

        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return BOOL(1);
        }
        let Some(&(mon, orig_work, target_wa)) =
            ctx.changed.iter().find(|(m, _, _)| *m == mi.rcMonitor)
        else {
            return BOOL(1);
        };

        let mut raw_rc = RECT::default();
        if GetWindowRect(hwnd, &mut raw_rc).is_err() {
            return BOOL(1);
        }
        let mut vis_rc = raw_rc;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut vis_rc as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );

        // Never touch a window already covering the full physical monitor (borderless fullscreen/F11).
        if target_wa != mon
            && vis_rc.left <= mon.left + 2
            && vis_rc.top <= mon.top + 2
            && vis_rc.right >= mon.right - 2
            && vis_rc.bottom >= mon.bottom - 2
        {
            return BOOL(1);
        }

        let next_pos = if IsZoomed(hwnd).as_bool() {
            compute_maximized_sync_pos(raw_rc, vis_rc, target_wa)
        } else {
            compute_snapped_expand_pos(raw_rc, vis_rc, orig_work, target_wa)
        };

        if let Some((x, y, w, h)) = next_pos {
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
        }
        BOOL(1)
    }

    let ctx = SyncCtx { changed, own_pid };
    unsafe {
        let _ = EnumWindows(Some(sync_enum_cb), LPARAM(&ctx as *const _ as isize));
    }
}

/// One-shot helper that aligns already-maximized and previously taskbar-clipped Aero-snapped
/// windows to each monitor's LIVE Windows work area (`GetMonitorInfoW().rcWork`), WITHOUT calling
/// `SPI_SETWORKAREA` (so Explorer stays at 0.0% CPU!).
fn sync_existing_windows_to_live_work_areas(own_pid: u32) {
    let mons = get_all_monitor_infos();
    let orig_all = ORIGINAL_MONITOR_WORK_AREAS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let orig_primary = ORIGINAL_WORK_AREA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or_else(get_primary_work_area);

    let mut pairs: Vec<(RECT, RECT, RECT)> = Vec::with_capacity(mons.len());
    for (mon, live_wa, is_primary) in mons {
        let orig_work = orig_all
            .iter()
            .find(|(m, _)| *m == mon)
            .map(|(_, w)| *w)
            .or_else(|| if is_primary { Some(orig_primary) } else { None })
            .unwrap_or(live_wa);
        pairs.push((mon, orig_work, live_wa));
    }
    if !pairs.is_empty() {
        sync_maximized_windows_to_work_area(&pairs, own_pid);
    }
}

/// Coordinates multi-monitor work areas cleanly with Windows 10/11 Explorer (`0.0%` Explorer CPU!):
/// - Whenever `ABS_AUTOHIDE` is active (the normal path when hiding the taskbar), Explorer ITSELF
///   natively owns `rcWork` on EVERY monitor from `ABS_AUTOHIDE` + our per-monitor registered
///   `MenuBarWindow` AppBars (`(0,30,1920,1080)` & `(1920,30,3840,1080)` with 0 px bottom gap and
///   native Aero Snap `Win+Left/Right`!). We NEVER call `SPI_SETWORKAREA` in that mode, avoiding
///   any `WM_SETTINGCHANGE` / `ABN_POSCHANGED` feedback storm with `explorer.exe`!
/// - Only on one-shot transitions (`sync_windows == true`), we expand already-maximized or
///   old-taskbar-clipped Aero-snapped windows to match the live monitor work areas.
/// - Only if a custom third-party shell ignores `ABM_SETSTATE(ABS_AUTOHIDE)`, we fall back to a
///   silent (`fWinIni = 0`) `SPI_SETWORKAREA` update without broadcasting.
pub fn apply_all_monitors_work_area(
    reclaim_bottom: bool,
    top_bar_reserve_px: i32,
    reserve_all_monitors_top: bool,
    own_pid: u32,
    sync_windows: bool,
) -> bool {
    snapshot_original_work_areas_if_unset();
    let autohide_active = (query_taskbar_appbar_state() & ABS_AUTOHIDE) != 0;

    // Native Windows 10/11 path: Explorer manages every monitor's work area cleanly via
    // ABS_AUTOHIDE + per-monitor SHAppBarMessage AppBars. NEVER fight Explorer with SPI_SETWORKAREA!
    if !reclaim_bottom || autohide_active {
        if sync_windows {
            sync_existing_windows_to_live_work_areas(own_pid);
            return true;
        }
        return false;
    }

    // Rare fallback only if a custom non-Explorer shell ignored ABM_SETSTATE(ABS_AUTOHIDE):
    // apply silently (fWinIni = 0, NEVER SPIF_SENDCHANGE) so no broadcast loop can ever occur.
    let mons = get_all_monitor_infos();
    let orig_all = ORIGINAL_MONITOR_WORK_AREAS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let orig_primary = ORIGINAL_WORK_AREA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or_else(get_primary_work_area);
    let live_wp = is_live_wallpaper_running();

    let mut changed: Vec<(RECT, RECT, RECT)> = Vec::new();
    for (mon, cur_work, is_primary) in mons {
        let orig_work = orig_all
            .iter()
            .find(|(m, _)| *m == mon)
            .map(|(_, w)| *w)
            .or_else(|| if is_primary { Some(orig_primary) } else { None })
            .unwrap_or(cur_work);

        let reserve_top = is_primary || reserve_all_monitors_top;
        let mon_top_px = if is_primary || top_bar_reserve_px == 0 {
            top_bar_reserve_px
        } else {
            (30.0 * get_monitor_dpi_scale(mon)).round() as i32
        };
        let mut target = compute_target_work_area(
            mon,
            orig_work,
            reserve_top,
            true,
            mon_top_px,
            live_wp,
        );
        if cur_work != target {
            unsafe {
                let _ = SystemParametersInfoW(
                    SPI_SETWORKAREA,
                    0,
                    Some(&mut target as *mut _ as *mut _),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
            }
            changed.push((mon, orig_work, target));
        }
    }

    if !changed.is_empty() {
        sync_maximized_windows_to_work_area(&changed, own_pid);
        true
    } else {
        false
    }
}

const AUTOHIDE_REASSERT_COOLDOWN_MS: u64 = 10_000;

fn should_reassert_autohide(last_ms: u64, now_ms: u64) -> bool {
    last_ms == 0 || now_ms.saturating_sub(last_ms) >= AUTOHIDE_REASSERT_COOLDOWN_MS
}

/// Zero-overhead drift guard (`0.0%` Explorer CPU!): never calls `SPI_SETWORKAREA`.
/// Only if an external app externally flips Windows taskbar auto-hide back off, re-enables
/// `ABS_AUTOHIDE` at most once every 10 seconds so a feedback storm is mathematically impossible!
pub fn enforce_work_area_if_needed(
    reclaim_bottom: bool,
    _top_bar_reserve_px: i32,
    _reserve_all_monitors_top: bool,
    _own_pid: u32,
) {
    if !reclaim_bottom || !TASKBAR_HIDDEN.load(Ordering::Relaxed) {
        return;
    }
    if (query_taskbar_appbar_state() & ABS_AUTOHIDE) == 0 {
        let now_ms = unsafe { GetTickCount64() };
        let last_ms = LAST_AUTOHIDE_REASSERT_MS.load(Ordering::Relaxed);
        if should_reassert_autohide(last_ms, now_ms) {
            LAST_AUTOHIDE_REASSERT_MS.store(now_ms, Ordering::SeqCst);
            set_taskbar_appbar_state(ABS_AUTOHIDE);
            unsafe {
                for hwnd in find_all_taskbars() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }
}

/// Completely hides the original Windows taskbar(s), enables native `ABS_AUTOHIDE` + zero-CPU
/// `EVENT_OBJECT_SHOW` suppression, and lets Windows Explorer natively reclaim the bottom 40 px
/// across ALL monitors while respecting every registered Menu Bar AppBar (`0.0%` Explorer CPU!).
pub fn hide_windows_taskbar(
    reclaim_work_area: bool,
    top_bar_reserve_px: i32,
    reserve_all_monitors_top: bool,
    own_pid: u32,
) {
    snapshot_original_work_areas_if_unset();
    let orig = ORIGINAL_WORK_AREA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or_else(get_primary_work_area);

    save_recovery_snapshot(true, DESKTOP_ICONS_HIDDEN.load(Ordering::SeqCst), orig);

    TASKBAR_HIDDEN.store(true, Ordering::SeqCst);
    install_taskbar_hide_hook(false);

    if reclaim_work_area && (query_taskbar_appbar_state() & ABS_AUTOHIDE) == 0 {
        LAST_AUTOHIDE_REASSERT_MS.store(unsafe { GetTickCount64() }, Ordering::SeqCst);
        set_taskbar_appbar_state(ABS_AUTOHIDE);
        unsafe {
            for hwnd in find_all_taskbars() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        // Let Explorer settle the ABS_AUTOHIDE work-area update on all monitors before syncing windows
        std::thread::sleep(Duration::from_millis(140));
    }

    unsafe {
        for hwnd in find_all_taskbars() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    if reclaim_work_area || top_bar_reserve_px > 0 {
        let _ = apply_all_monitors_work_area(
            reclaim_work_area,
            top_bar_reserve_px,
            reserve_all_monitors_top,
            own_pid,
            true,
        );
    }
    // Re-assert SW_HIDE in case Explorer queued a reveal during the ABM_SETSTATE transition
    unsafe {
        for hwnd in find_all_taskbars() {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn restore_windows_taskbar() {
    let prev_recovery = RecoveryState::load();
    let primary_mon = get_primary_monitor_rect();
    let orig = {
        let guard = ORIGINAL_WORK_AREA.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .or_else(|| {
                prev_recovery.as_ref().map(|r| RECT {
                    left: r.original_work_area[0],
                    top: r.original_work_area[1],
                    right: r.original_work_area[2],
                    bottom: r.original_work_area[3],
                })
            })
            .map(|wa| sanitize_captured_work_area(primary_mon, wa))
    };

    let orig_state = {
        let guard = ORIGINAL_TASKBAR_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        (*guard).or_else(|| prev_recovery.as_ref().and_then(|r| r.original_taskbar_state))
    };

    let mut restore_rects: Vec<RECT> = {
        let guard = ORIGINAL_MONITOR_WORK_AREAS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !guard.is_empty() {
            guard
                .iter()
                .map(|(m, w)| sanitize_captured_work_area(*m, *w))
                .collect()
        } else if let Some(prev) = prev_recovery.as_ref() {
            prev.original_monitor_work_areas
                .iter()
                .map(|r| RECT {
                    left: r[0],
                    top: r[1],
                    right: r[2],
                    bottom: r[3],
                })
                .collect()
        } else {
            Vec::new()
        }
    };
    if restore_rects.is_empty() {
        if let Some(wa) = orig {
            restore_rects.push(wa);
        }
    }

    // Disable hide hook BEFORE restoring taskbar state & showing taskbars!
    TASKBAR_HIDDEN.store(false, Ordering::SeqCst);
    LAST_AUTOHIDE_REASSERT_MS.store(0, Ordering::SeqCst);
    uninstall_taskbar_hide_hook();

    let mut state_restored = false;
    if let Some(prev_st) = orig_state {
        if query_taskbar_appbar_state() != prev_st {
            set_taskbar_appbar_state(prev_st);
            state_restored = true;
        }
    }

    unsafe {
        for hwnd in find_all_taskbars() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }
    if state_restored {
        std::thread::sleep(Duration::from_millis(60));
    }

    // Only apply SPI_SETWORKAREA for monitors whose work area Explorer didn't already restore natively
    let live_mons = get_all_monitor_infos();
    unsafe {
        for mut wa in restore_rects {
            if wa.right - wa.left >= 320 && wa.bottom - wa.top >= 240 {
                let already_matched = live_mons.iter().any(|(_, cur_wa, _)| *cur_wa == wa);
                if !already_matched {
                    let _ = SystemParametersInfoW(
                        SPI_SETWORKAREA,
                        0,
                        Some(&mut wa as *mut _ as *mut _),
                        SPIF_SENDCHANGE,
                    );
                }
            }
        }
    }
    *ORIGINAL_WORK_AREA.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *ORIGINAL_TASKBAR_STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    ORIGINAL_MONITOR_WORK_AREAS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    *WORK_AREA_MARGINS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if !DESKTOP_ICONS_HIDDEN.load(Ordering::SeqCst) {
        RecoveryState::clear();
    } else if let Some(o) = orig {
        save_recovery_snapshot(false, true, o);
    }
}

pub fn enforce_taskbar_hidden_if_enabled(enabled: bool) {
    if !enabled {
        return;
    }
    unsafe {
        for hwnd in find_all_taskbars() {
            if IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

/// Finds `(SHELLDLL_DefView, SysListView32)` inside `Progman` (Win11 24H2–26H2) or top-level `WorkerW` (Win10 / Win11 21H2–23H2).
fn find_desktop_defview_and_listview() -> Option<(HWND, HWND)> {
    unsafe {
        let progman_cls = wide("Progman");
        let defview_cls = wide("SHELLDLL_DefView");
        let listview_cls = wide("SysListView32");
        let worker_cls = wide("WorkerW");

        if let Ok(progman) = FindWindowW(PCWSTR(progman_cls.as_ptr()), PCWSTR::null()) {
            if !progman.0.is_null() {
                if let Ok(defview) = FindWindowExW(
                    progman,
                    HWND::default(),
                    PCWSTR(defview_cls.as_ptr()),
                    PCWSTR::null(),
                ) {
                    if !defview.0.is_null() {
                        if let Ok(lv) = FindWindowExW(
                            defview,
                            HWND::default(),
                            PCWSTR(listview_cls.as_ptr()),
                            PCWSTR::null(),
                        ) {
                            if !lv.0.is_null() {
                                return Some((defview, lv));
                            }
                        }
                    }
                }
            }
        }

        let mut worker = HWND::default();
        loop {
            match FindWindowExW(
                HWND::default(),
                worker,
                PCWSTR(worker_cls.as_ptr()),
                PCWSTR::null(),
            ) {
                Ok(w) if !w.0.is_null() => {
                    worker = w;
                    if let Ok(defview) = FindWindowExW(
                        w,
                        HWND::default(),
                        PCWSTR(defview_cls.as_ptr()),
                        PCWSTR::null(),
                    ) {
                        if !defview.0.is_null() {
                            if let Ok(lv) = FindWindowExW(
                                defview,
                                HWND::default(),
                                PCWSTR(listview_cls.as_ptr()),
                                PCWSTR::null(),
                            ) {
                                if !lv.0.is_null() {
                                    return Some((defview, lv));
                                }
                            }
                        }
                    }
                }
                _ => break,
            }
        }
    }
    None
}

/// Restores `SHELLDLL_DefView` to fully opaque non-layered state so Windows 11 Build 24H2–26H2
/// static wallpapers NEVER turn solid white!
unsafe fn strip_defview_layered(defview: HWND) {
    let cur_ex = GetWindowLongPtrW(defview, GWL_EXSTYLE);
    if (cur_ex as u32 & WS_EX_LAYERED.0) != 0 {
        let _ = SetLayeredWindowAttributes(defview, COLORREF(0), 255, LWA_ALPHA);
        let _ = SetWindowLongPtrW(defview, GWL_EXSTYLE, cur_ex & !(WS_EX_LAYERED.0 as isize));
    }
    let _ = RedrawWindow(
        defview,
        None,
        None,
        RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN,
    );
    let prog_cls = wide("Progman");
    if let Ok(progman) = FindWindowW(PCWSTR(prog_cls.as_ptr()), PCWSTR::null()) {
        if !progman.0.is_null() {
            let _ = RedrawWindow(
                progman,
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN,
            );
        }
    }
}

// Older Aether versions made the entire Explorer desktop view transparent.
// Undo that change during recovery, without altering the wallpaper itself.
pub fn repair_legacy_desktop_view() {
    if let Some((defview, _)) = find_desktop_defview_and_listview() {
        unsafe {
            let ex = GetWindowLongPtrW(defview, GWL_EXSTYLE);
            let mut color = COLORREF(0);
            let mut alpha = 255u8;
            let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
            if ex as u32 & WS_EX_LAYERED.0 != 0
                && GetLayeredWindowAttributes(defview, Some(&mut color), Some(&mut alpha), Some(&mut flags)).is_ok()
                && flags.0 & LWA_ALPHA.0 != 0 && alpha == 0
            {
                strip_defview_layered(defview);
            }
        }
    }
}

// Change only the icon list. Making SHELLDLL_DefView transparent can also
// suppress the wallpaper on some Explorer versions.
fn apply_desktop_icon_visibility(defview: HWND, lv: HWND, visible: bool) {
    unsafe {
        if visible && !IsWindowVisible(defview).as_bool() {
            let _ = ShowWindow(defview, SW_SHOW);
        }
        let _ = ShowWindow(lv, if visible { SW_SHOW } else { SW_HIDE });
        if visible {
            let _ = RedrawWindow(lv, None, None, RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW);
        }
    }
}

pub fn set_desktop_icons_visible(visible: bool) {
    let orig = ORIGINAL_WORK_AREA
        .lock().unwrap_or_else(|e| e.into_inner())
        .unwrap_or_else(get_primary_work_area);
    // Record recovery before hiding anything Explorer owns.
    if !visible {
        save_recovery_snapshot(TASKBAR_HIDDEN.load(Ordering::SeqCst), true, orig);
    }
    if let Some((defview, lv)) = find_desktop_defview_and_listview() {
        apply_desktop_icon_visibility(defview, lv, visible);
    }
    DESKTOP_ICONS_HIDDEN.store(!visible, Ordering::SeqCst);
    if visible {
        if TASKBAR_HIDDEN.load(Ordering::SeqCst) {
            save_recovery_snapshot(true, false, orig);
        } else {
            RecoveryState::clear();
        }
    }
}

pub fn enforce_desktop_icons_hidden_if_enabled(hide_native: bool) {
    if !hide_native { return; }
    if let Some((defview, lv)) = find_desktop_defview_and_listview() {
        if unsafe { IsWindowVisible(lv).as_bool() } {
            apply_desktop_icon_visibility(defview, lv, false);
        }
    }
}
/// If Wallpaper Engine (`wallpaper32.exe` / `wallpaper64.exe`) is already running on this PC,
/// asynchronously sends `-control play` once after startup so animated wallpapers resume immediately
/// even after an MSI upgrade or work-area change!
/// Fast 5-second cached check returning true if Wallpaper Engine / Lively / Sucrose is actively running.
pub fn is_live_wallpaper_running() -> bool {
    use std::sync::Mutex;
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    if let Ok(g) = CACHE.lock() {
        if let Some((at, val)) = *g {
            if at.elapsed() < Duration::from_secs(5) {
                return val;
            }
        }
    }
    struct LiveScan {
        found: bool,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let st = &mut *(lparam.0 as *mut LiveScan);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            if let Some(exe) = get_process_exe_path(pid) {
                let fname = Path::new(&exe)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if is_live_wallpaper_process_name(&fname) {
                    st.found = true;
                    return BOOL(0);
                }
            }
        }
        BOOL(1)
    }
    let mut st = LiveScan { found: false };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut st as *mut _ as isize));
    }
    if let Ok(mut g) = CACHE.lock() {
        *g = Some((Instant::now(), st.found));
    }
    st.found
}

pub fn resume_wallpaper_engine_if_running() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(600));
        let mut found_exe: Option<String> = None;
        struct WeScan {
            exe: Option<String>,
        }
        unsafe extern "system" fn scan_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = &mut *(lparam.0 as *mut WeScan);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                if let Some(exe) = get_process_exe_path(pid) {
                    let fname = Path::new(&exe)
                        .file_name()
                        .map(|s| s.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    if fname == "wallpaper32.exe" || fname == "wallpaper64.exe" {
                        st.exe = Some(exe);
                        return BOOL(0);
                    }
                }
            }
            BOOL(1)
        }
        let mut st = WeScan { exe: None };
        unsafe {
            let _ = EnumWindows(Some(scan_cb), LPARAM(&mut st as *mut _ as isize));
        }
        if st.exe.is_some() {
            found_exe = st.exe;
        }
        if let Some(exe) = found_exe {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = std::process::Command::new(&exe)
                .args(["-control", "play"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    });
}

pub fn restore_all_windows_ui() {
    restore_windows_taskbar();
    set_desktop_icons_visible(true);
    crate::macos_cursor::restore_windows_cursors();
    crate::gamma_filter::restore_neutral_gamma();
    RecoveryState::clear();
}

pub fn restore_after_crash() {
    if let Some(state) = RecoveryState::load() {
        if state.taskbar_was_hidden { restore_windows_taskbar(); }
        if state.desktop_icons_were_hidden { set_desktop_icons_visible(true); }
    }
    crate::macos_cursor::restore_windows_cursors();
    crate::gamma_filter::restore_neutral_gamma();
    RecoveryState::clear();
}

fn save_recovery_snapshot(taskbar_hidden: bool, icons_hidden: bool, orig: RECT) {
    let monitor_areas: Vec<[i32; 4]> = ORIGINAL_MONITOR_WORK_AREAS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(_, wa)| [wa.left, wa.top, wa.right, wa.bottom])
        .collect();
    let orig_state = *ORIGINAL_TASKBAR_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    RecoveryState {
        taskbar_was_hidden: taskbar_hidden,
        desktop_icons_were_hidden: icons_hidden,
        original_work_area: [orig.left, orig.top, orig.right, orig.bottom],
        original_monitor_work_areas: monitor_areas,
        original_taskbar_state: orig_state,
    }
    .save();
}

pub fn set_start_with_windows(enable: bool) {
    unsafe {
        let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = wide("AetherInterface");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            if enable {
                if let Ok(exe) = std::env::current_exe() {
                    let cmd = format!("\"{}\"", exe.display());
                    let wcmd = wide(&cmd);
                    let bytes = std::slice::from_raw_parts(
                        wcmd.as_ptr() as *const u8,
                        wcmd.len() * 2,
                    );
                    let _ = RegSetValueExW(
                        hkey,
                        PCWSTR(val_name.as_ptr()),
                        0,
                        REG_SZ,
                        Some(bytes),
                    );
                }
            } else {
                let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            }
            let _ = RegCloseKey(hkey);
        }
    }
}

/// Returns true ONLY when a true fullscreen game/app is actively covering the **Windows Primary Monitor**
/// (`MONITORINFOF_PRIMARY`). Fullscreen videos/apps on secondary monitors NEVER hide the Dock or Dynamic Island
/// on the Primary Monitor, and transient `QUNS_BUSY` flags never cause phantom disappearances!
pub fn is_foreground_true_fullscreen(own_pid: u32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == own_pid || pid == 0 {
            return false;
        }

        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(fg, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        if matches!(
            cls.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow"
        ) || is_live_wallpaper_window(fg, pid)
        {
            return false;
        }

        let mut win_rc = RECT::default();
        if GetWindowRect(fg, &mut win_rc).is_err() {
            return false;
        }
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return false;
        }
        // Only treat fullscreen windows on the Windows Primary Monitor (MONITORINFOF_PRIMARY == 0x1)
        // as covering our Primary-Monitor Dock & Dynamic Island!
        if (mi.dwFlags & 1) == 0 {
            return false;
        }

        let m = mi.rcMonitor;
        let covers_monitor = win_rc.left <= m.left + 2
            && win_rc.top <= m.top + 2
            && win_rc.right >= m.right - 2
            && win_rc.bottom >= m.bottom - 2;
        if !covers_monitor {
            return false;
        }

        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE {
                return true;
            }
        }

        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        let has_thickframe = (style & WS_THICKFRAME.0) != 0;
        let zoomed = IsZoomed(fg).as_bool();
        !zoomed || !has_thickframe
    }
}

/// Returns true if ANY visible non-minimized fullscreen window (F11 video player, Netflix,
/// YouTube, or borderless/exclusive fullscreen game) is currently covering `target_mon` —
/// even when keyboard focus is on a DIFFERENT monitor!
pub fn is_monitor_true_fullscreen(target_mon: RECT, own_pid: u32) -> bool {
    struct MonFsCtx {
        target_mon: RECT,
        own_pid: u32,
        found: bool,
    }
    unsafe extern "system" fn fs_enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut MonFsCtx);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "WPWorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "ApplicationManager_ImmersiveShellWindow"
                | "Xaml_WindowedPopupClass"
                | "ForegroundStaging"
        ) || is_live_wallpaper_window(hwnd, pid)
        {
            return BOOL(1);
        }

        let mut win_rc = RECT::default();
        if GetWindowRect(hwnd, &mut win_rc).is_err() {
            return BOOL(1);
        }
        let m = ctx.target_mon;
        let covers = win_rc.left <= m.left + 2
            && win_rc.top <= m.top + 2
            && win_rc.right >= m.right - 2
            && win_rc.bottom >= m.bottom - 2;
        if !covers {
            return BOOL(1);
        }
        // Ignore multi-monitor spanning desktop surfaces (width > 1.2x monitor width)
        if (win_rc.right - win_rc.left) > ((m.right - m.left) * 12) / 10 {
            return BOOL(1);
        }

        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let has_thickframe = (style & WS_THICKFRAME.0) != 0;
        let has_caption = (style & WS_CAPTION.0) != 0;
        let zoomed = IsZoomed(hwnd).as_bool();
        if !has_thickframe || !has_caption || !zoomed {
            ctx.found = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = MonFsCtx {
        target_mon,
        own_pid,
        found: false,
    };
    unsafe {
        let _ = EnumWindows(Some(fs_enum_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.found
}

/// Intelligent Dock Window Dodging on ANY target monitor (`target_mon`): returns true whenever
/// any visible normal window on `target_mon` is maximized or overlaps the bottom dock zone.
pub fn should_dock_auto_hide_on_monitor(
    own_pid: u32,
    target_mon: RECT,
    dock_zone_top: i32,
    dodge_windows: bool,
    hide_fullscreen: bool,
) -> bool {
    if hide_fullscreen && is_monitor_true_fullscreen(target_mon, own_pid) {
        return true;
    }
    if !dodge_windows {
        return false;
    }

    struct DodgeCtx {
        own_pid: u32,
        dock_zone_top: i32,
        target_mon: RECT,
        overlapped: bool,
    }

    unsafe extern "system" fn dodge_enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut DodgeCtx);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid || is_live_wallpaper_window(hwnd, pid) {
            return BOOL(1);
        }

        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }

        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "Xaml_WindowedPopupClass"
                | "NotifyIconOverflowWindow"
                | "ForegroundStaging"
                | "ApplicationManager_DesktopShellWindow"
        ) || is_live_wallpaper_window(hwnd, pid)
        {
            return BOOL(1);
        }

        let mut rc = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut rc).is_err()
        {
            return BOOL(1);
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w < 180 || h < 120 {
            return BOOL(1);
        }
        if rc.right <= ctx.target_mon.left + 40
            || rc.left >= ctx.target_mon.right - 40
            || rc.bottom <= ctx.target_mon.top + 40
            || rc.top >= ctx.target_mon.bottom - 40
        {
            return BOOL(1);
        }

        if IsZoomed(hwnd).as_bool() || rc.bottom > ctx.dock_zone_top {
            ctx.overlapped = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = DodgeCtx {
        own_pid,
        dock_zone_top,
        target_mon,
        overlapped: false,
    };
    unsafe {
        let _ = EnumWindows(Some(dodge_enum_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.overlapped
}

/// Returns `(active_app_label, should_hide_top_bar)` for the macOS 26 Floating Menu Bar.
/// `should_hide_top_bar` is `true` whenever a maximized window or top-overlapping window occupies
/// the primary monitor top strip, guaranteeing the Menu Bar NEVER covers browser tabs or app headers!
/// Returns true if ANY visible, non-minimized normal application window on the primary monitor
/// extends into the top Menu Bar / Dynamic Island strip (`rc.top < threshold`).
/// Ensures maximized apps on Monitor 1 NEVER have their tabs or Close/Max/Min buttons covered
/// even when focus moves to Monitor 2 or a floating dialog!
fn primary_monitor_has_top_overlap(own_pid: u32, primary: RECT, threshold: i32) -> bool {
    struct TopOverlapCtx {
        own_pid: u32,
        primary: RECT,
        threshold: i32,
        found: bool,
    }
    unsafe extern "system" fn enum_top_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut TopOverlapCtx);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 && (ex & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "XamlExplorerHostIslandWindow"
        ) || is_live_wallpaper_window(hwnd, pid)
        {
            return BOOL(1);
        }
        let mut rc = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut _ as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
        {
            let _ = GetWindowRect(hwnd, &mut rc);
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        if w < 160 || h < 100 {
            return BOOL(1);
        }
        let on_primary = rc.right > ctx.primary.left + 80
            && rc.left < ctx.primary.right - 80
            && rc.bottom > ctx.primary.top + 60;
        if on_primary && rc.top < ctx.threshold {
            ctx.found = true;
            return BOOL(0); // Found top-overlapping window -> early exit!
        }
        BOOL(1)
    }

    let mut ctx = TopOverlapCtx {
        own_pid,
        primary,
        threshold,
        found: false,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_top_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.found
}

pub fn foreground_top_bar_info(own_pid: u32, bar_h_px: i32) -> (String, bool) {
    unsafe {
        let primary = get_primary_monitor_rect();
        let threshold = primary.top + (bar_h_px.max(24) - 4);
        let overlap_top = primary_monitor_has_top_overlap(own_pid, primary, threshold);

        let fg = GetForegroundWindow();
        if fg.0.is_null() || !IsWindowVisible(fg).as_bool() {
            return ("Escritorio".to_string(), overlap_top);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return ("Aether".to_string(), overlap_top);
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(fg, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        if matches!(
            cls.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow"
        ) || is_live_wallpaper_window(fg, pid)
        {
            return ("Escritorio".to_string(), overlap_top);
        }

        let app_name = get_process_exe_path(pid)
            .and_then(|p| {
                std::path::Path::new(&p)
                    .file_stem()
                    .map(|s| friendly_app_name(&s.to_string_lossy()))
            })
            .unwrap_or_else(|| "Windows".to_string());

        (app_name, overlap_top)
    }
}

pub(crate) fn resolve_lnk(lnk_path: &Path) -> Option<(String, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        let wpath = wide(&lnk_path.to_string_lossy());
        persist.Load(PCWSTR(wpath.as_ptr()), STGM(0)).ok()?;

        let mut target_buf = [0u16; MAX_PATH as usize * 2];
        let mut find_data = Default::default();
        let _ = link.GetPath(&mut target_buf, &mut find_data, SLGP_RAWPATH.0 as u32);
        let tlen = target_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let target = String::from_utf16_lossy(&target_buf[..tlen]).trim().to_string();

        let mut args_buf = [0u16; 512];
        let _ = link.GetArguments(&mut args_buf);
        let alen = args_buf.iter().position(|&c| c == 0).unwrap_or(0);
        let args = String::from_utf16_lossy(&args_buf[..alen]).trim().to_string();

        if !target.is_empty() && Path::new(&target).exists() {
            return Some((target, args));
        }
        Some((lnk_path.to_string_lossy().to_string(), String::new()))
    }
}

pub fn get_process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; MAX_PATH as usize * 2];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

fn friendly_app_name(path: &str) -> String {
    let stem = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "App".to_string());
    match stem.to_lowercase().as_str() {
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "brave" => "Brave".into(),
        "explorer" => "Explorador".into(),
        "code" => "VS Code".into(),
        "spotify" => "Spotify".into(),
        "discord" => "Discord".into(),
        "notepad" => "Notas".into(),
        "windowsterminal" | "wt" => "Terminal".into(),
        "steam" => "Steam".into(),
        "telegram" => "Telegram".into(),
        "whatsapp" => "WhatsApp".into(),
        "notion" => "Notion".into(),
        "obs64" => "OBS Studio".into(),
        "vlc" => "VLC".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                None => stem,
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            }
        }
    }
}

pub fn collect_dock_apps(cfg: &AppConfig) -> Vec<AppEntry> {
    let own_pid = unsafe { GetCurrentProcessId() };
    let fg_hwnd = unsafe { GetForegroundWindow().0 as isize };
    let hidden_set: HashSet<String> = cfg
        .hidden_pin_paths
        .iter()
        .map(|s| s.to_lowercase())
        .collect();

    let mut entries: Vec<AppEntry> = Vec::new();
    let mut index_by_id: HashMap<String, usize> = HashMap::new();

    if cfg.dock_sync_taskbar_pins {
        if let Ok(appdata) = std::env::var("APPDATA") {
            let pin_dir = Path::new(&appdata)
                .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
            if let Ok(rd) = std::fs::read_dir(&pin_dir) {
                let mut lnks: Vec<(std::path::PathBuf, u64)> = Vec::new();
                let mut max_mt = 0u64;
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension()
                        .map(|ext| ext.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false)
                    {
                        let mt = e
                            .metadata()
                            .and_then(|m| m.modified())
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        max_mt = max_mt.max(mt);
                        lnks.push((p, mt));
                    }
                }
                let sig = (lnks.len(), max_mt);
                let resolved: Vec<(String, String, String)> = {
                    let mut guard = TASKBAR_PIN_CACHE.lock().unwrap();
                    if let Some((cached_sig, items)) = guard.as_ref() {
                        if *cached_sig == sig {
                            items.clone()
                        } else {
                            lnks.sort_by(|a, b| a.0.cmp(&b.0));
                            let mut fresh = Vec::new();
                            for (lnk, _) in lnks {
                                let display_name = lnk
                                    .file_stem()
                                    .map(|s| s.to_string_lossy().to_string())
                                    .unwrap_or_else(|| "App".to_string());
                                if let Some((target, args)) = resolve_lnk(&lnk) {
                                    fresh.push((display_name, target, args));
                                }
                            }
                            *guard = Some((sig, fresh.clone()));
                            fresh
                        }
                    } else {
                        lnks.sort_by(|a, b| a.0.cmp(&b.0));
                        let mut fresh = Vec::new();
                        for (lnk, _) in lnks {
                            let display_name = lnk
                                .file_stem()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_else(|| "App".to_string());
                            if let Some((target, args)) = resolve_lnk(&lnk) {
                                fresh.push((display_name, target, args));
                            }
                        }
                        *guard = Some((sig, fresh.clone()));
                        fresh
                    }
                };
                for (mut display_name, mut target, mut args) in resolved {
                    let t_low = target.to_lowercase();
                    let d_low = display_name.to_lowercase();
                    // Canonicalize Windows File Explorer taskbar pins (CLSID / %windir%\explorer.exe) so we NEVER
                    // show two separate File Explorer icons in the Dock!
                    if t_low.ends_with("\\explorer.exe")
                        || t_low == "explorer.exe"
                        || t_low.contains("52205fd8-5dfb-447d-801a-d0b52f2e83e1")
                        || d_low == "file explorer"
                        || d_low == "explorador de archivos"
                    {
                        target = r"C:\Windows\explorer.exe".to_string();
                        args.clear();
                        if d_low == "finder" {
                            display_name = "Explorador de archivos".to_string();
                        }
                    }
                    let id = target.to_lowercase();
                    if hidden_set.contains(&id) || index_by_id.contains_key(&id) {
                        continue;
                    }
                    let idx = entries.len();
                    index_by_id.insert(id.clone(), idx);
                    entries.push(AppEntry {
                        id,
                        name: display_name,
                        target_path: target,
                        args,
                        is_pinned: true,
                        is_running: false,
                        is_active: false,
                        hwnds: Vec::new(),
                    });
                }
            }
        }
    }

    if entries.is_empty() && cfg.custom_pins.is_empty() {
        let defaults = [
            ("Explorador de archivos", r"C:\Windows\explorer.exe"),
            ("Notas", r"C:\Windows\System32\notepad.exe"),
        ];
        for (name, path) in defaults {
            if Path::new(path).exists() {
                let id = path.to_lowercase();
                if !hidden_set.contains(&id) {
                    let idx = entries.len();
                    index_by_id.insert(id.clone(), idx);
                    entries.push(AppEntry {
                        id,
                        name: name.to_string(),
                        target_path: path.to_string(),
                        args: String::new(),
                        is_pinned: true,
                        is_running: false,
                        is_active: false,
                        hwnds: Vec::new(),
                    });
                }
            }
        }
    }

    for pin in &cfg.custom_pins {
        let id = pin.target_path.to_lowercase();
        if hidden_set.contains(&id) {
            continue;
        }
        if let Some(&idx) = index_by_id.get(&id) {
            entries[idx].is_pinned = true;
        } else {
            let idx = entries.len();
            index_by_id.insert(id.clone(), idx);
            entries.push(AppEntry {
                id,
                name: pin.name.clone(),
                target_path: pin.target_path.clone(),
                args: pin.args.clone(),
                is_pinned: true,
                is_running: false,
                is_active: false,
                hwnds: Vec::new(),
            });
        }
    }

    if !cfg.pin_order.is_empty() {
        let rank: HashMap<String, usize> = cfg
            .pin_order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.to_lowercase(), i))
            .collect();
        entries.sort_by_key(|e| rank.get(&e.id).copied().unwrap_or(usize::MAX));
        index_by_id.clear();
        for (i, e) in entries.iter().enumerate() {
            index_by_id.insert(e.id.clone(), i);
        }
    }

    struct EnumCtx {
        own_pid: u32,
        windows: Vec<(HWND, u32, String)>,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
        if !owner.0.is_null() && (ex & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, &mut title_buf) as usize;
        if tlen == 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid || is_live_wallpaper_window(hwnd, pid) {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&title_buf[..tlen]);
        ctx.windows.push((hwnd, pid, title));
        BOOL(1)
    }

    let mut ctx = EnumCtx {
        own_pid,
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
    }

    let ignored_exes = [
        "shellexperiencehost.exe",
        "searchhost.exe",
        "startmenuexperiencehost.exe",
        "textinputhost.exe",
        "lockapp.exe",
        "widgets.exe",
        "systemsettings.exe",
        "applicationframehost.exe",
        "screenclippinghost.exe",
    ];

    for (hwnd, pid, title) in ctx.windows {
        let Some(exe) = get_process_exe_path(pid) else {
            continue;
        };
        let file_name_lower = Path::new(&exe)
            .file_name()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();

        if ignored_exes.contains(&file_name_lower.as_str())
            || is_live_wallpaper_window(hwnd, pid)
        {
            continue;
        }
        if file_name_lower == "explorer.exe" && title == "Program Manager" {
            continue;
        }

        let id = exe.to_lowercase();
        let h_val = hwnd.0 as isize;
        let is_fg = h_val == fg_hwnd;

        if let Some(&idx) = index_by_id.get(&id) {
            entries[idx].is_running = true;
            if is_fg {
                entries[idx].is_active = true;
            }
            if !entries[idx].hwnds.contains(&h_val) {
                entries[idx].hwnds.push(h_val);
            }
        } else {
            let idx = entries.len();
            index_by_id.insert(id.clone(), idx);
            entries.push(AppEntry {
                id,
                name: friendly_app_name(&exe),
                target_path: exe,
                args: String::new(),
                is_pinned: false,
                is_running: true,
                is_active: is_fg,
                hwnds: vec![h_val],
            });
        }
    }

    entries
}

pub fn activate_or_launch_app(entry: &AppEntry) -> bool {
    let valid_hwnds: Vec<HWND> = entry
        .hwnds
        .iter()
        .map(|&h| HWND(h as *mut _))
        .filter(|&h| unsafe { IsWindow(h).as_bool() })
        .collect();

    if !valid_hwnds.is_empty() {
        unsafe {
            let fg = GetForegroundWindow();
            if valid_hwnds.len() == 1 {
                let target = valid_hwnds[0];
                if target == fg && !IsIconic(target).as_bool() {
                    let _ = ShowWindow(target, SW_MINIMIZE);
                } else {
                    if IsIconic(target).as_bool() {
                        let _ = ShowWindow(target, SW_RESTORE);
                    }
                    let _ = BringWindowToTop(target);
                    let _ = SetForegroundWindow(target);
                }
            } else {
                let next_idx = valid_hwnds
                    .iter()
                    .position(|&h| h == fg)
                    .map(|i| (i + 1) % valid_hwnds.len())
                    .unwrap_or(0);
                let target = valid_hwnds[next_idx];
                if IsIconic(target).as_bool() {
                    let _ = ShowWindow(target, SW_RESTORE);
                }
                let _ = BringWindowToTop(target);
                let _ = SetForegroundWindow(target);
            }
        }
        return false;
    }

    launch_path(&entry.target_path, &entry.args);
    true
}

pub fn launch_path(target_path: &str, args: &str) {
    if args.is_empty() {
        use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
            FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, FOLDERID_Profile};
        let known = match target_path.to_ascii_lowercase().as_str() {
            "shell:downloads" => Some(FOLDERID_Downloads), "shell:personal" => Some(FOLDERID_Documents),
            "shell:desktop" => Some(FOLDERID_Desktop), "shell:my pictures" => Some(FOLDERID_Pictures),
            "shell:my music" => Some(FOLDERID_Music), "shell:my video" => Some(FOLDERID_Videos),
            "shell:profile" => Some(FOLDERID_Profile), _ => None,
        };
        if let Some(folder) = known.and_then(|id| known_folder(&id)) {
            let op = wide("open");
            let explorer = wide("explorer.exe");
            let fstr = wide(&folder.to_string_lossy());
            unsafe {
                ShellExecuteW(
                    HWND::default(),
                    PCWSTR(op.as_ptr()),
                    PCWSTR(explorer.as_ptr()),
                    PCWSTR(fstr.as_ptr()),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
            }
            return;
        }
    }
    let op = wide("open");
    // Native UWP / MSIX / Microsoft Store / AppsFolder entries launch reliably via `explorer.exe shell:AppsFolder\<AUMID>`
    if target_path.to_lowercase().starts_with("shell:appsfolder\\") {
        let explorer = wide("explorer.exe");
        let params = wide(target_path);
        unsafe {
            ShellExecuteW(
                HWND::default(),
                PCWSTR(op.as_ptr()),
                PCWSTR(explorer.as_ptr()),
                PCWSTR(params.as_ptr()),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
        return;
    }
    let file = wide(target_path);
    let params = wide(args);
    unsafe {
        ShellExecuteW(
            HWND::default(),
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            if args.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(params.as_ptr())
            },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn close_app_windows(entry: &AppEntry) {
    unsafe {
        for &h in &entry.hwnds {
            let hwnd = HWND(h as *mut _);
            if IsWindow(hwnd).as_bool() {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn open_file_location(target_path: &str) {
    let op = wide("open");
    let explorer = wide("explorer.exe");
    let args = wide(&format!("/select,\"{}\"", target_path));
    unsafe {
        ShellExecuteW(
            HWND::default(),
            PCWSTR(op.as_ptr()),
            PCWSTR(explorer.as_ptr()),
            PCWSTR(args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[derive(Debug, Clone)]
pub struct IndexedApp {
    pub name: String,
    pub subtitle: String,
    pub launch_path: String,
    pub icon_path: String,
    pub args: String,
}

fn is_ignored_app_name(low: &str) -> bool {
    low.is_empty()
        || low.contains("uninstall")
        || low.contains("desinstalar")
        || low.contains("readme")
        || low.contains("léeme")
        || low.contains("leeme")
        || low.contains("help")
        || low.contains("documentation")
        || low.contains("documentación")
        || low.contains("release notes")
        || low.contains("website")
}

/// Normalizes an app name for smart cross-source deduplication (`.lnk` vs `shell:AppsFolder`).
fn app_dedup_key(name: &str) -> String {
    name.trim()
        .to_lowercase()
        .replace('á', "a")
        .replace('é', "e")
        .replace('í', "i")
        .replace('ó', "o")
        .replace('ú', "u")
        .replace('ñ', "n")
        .replace(['®', '™'], "")
        .trim()
        .to_string()
}

fn scan_lnk_dir(dir: &Path, depth: u32, seen: &mut HashSet<String>, out: &mut Vec<IndexedApp>) {
    if depth > 3 || !dir.exists() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_lnk_dir(&path, depth + 1, seen, out);
        } else if path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let low = app_dedup_key(&name);
            if is_ignored_app_name(&low) || seen.contains(&low) {
                continue;
            }
            let (target, args) = resolve_lnk(&path)
                .unwrap_or_else(|| (path.to_string_lossy().to_string(), String::new()));
            let icon_path = if Path::new(&target).exists() {
                target.clone()
            } else {
                path.to_string_lossy().to_string()
            };
            seen.insert(low);
            out.push(IndexedApp {
                name,
                subtitle: "App".to_string(),
                launch_path: path.to_string_lossy().to_string(),
                icon_path,
                args,
            });
        }
    }
}

/// Natively enumerates Windows `FOLDERID_AppsFolder` (`shell:AppsFolder`) via Shell COM in ~8ms,
/// capturing ALL UWP / MSIX / Microsoft Store / Driver / System apps (Microsoft Store, NVIDIA Control Panel,
/// NVIDIA App, Xbox, WhatsApp, Paint, Reloj, Fotos, Calculadora, Configuración, etc.)!
fn scan_apps_folder(seen: &mut HashSet<String>, out: &mut Vec<IndexedApp>) {
    unsafe {
        let Ok(folder) =
            SHGetKnownFolderItem::<_, IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, HANDLE::default())
        else {
            return;
        };
        let Ok(enumerator) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return;
        };
        loop {
            let mut batch: [Option<IShellItem>; 16] = Default::default();
            let mut fetched = 0u32;
            let hr = enumerator.Next(&mut batch, Some(&mut fetched));
            if fetched == 0 {
                break;
            }
            for item in batch.into_iter().take(fetched as usize).flatten() {
                let name = match item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                    Ok(pw) if !pw.is_null() => {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0 as *const _));
                        s
                    }
                    _ => continue,
                };
                let parsing = match item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) {
                    Ok(pw) if !pw.is_null() => {
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0 as *const _));
                        s
                    }
                    _ => continue,
                };
                let name = name.trim().to_string();
                let parsing = parsing.trim().to_string();
                if name.is_empty() || parsing.is_empty() {
                    continue;
                }
                let low = app_dedup_key(&name);
                if is_ignored_app_name(&low) || seen.contains(&low) {
                    continue;
                }
                seen.insert(low.clone());
                let shell_uri = format!("shell:AppsFolder\\{}", parsing);
                let subtitle = if parsing.contains('!') {
                    "App Store".to_string()
                } else {
                    "App".to_string()
                };
                out.push(IndexedApp {
                    name,
                    subtitle,
                    launch_path: shell_uri.clone(),
                    icon_path: shell_uri,
                    args: String::new(),
                });
            }
            if hr.is_err() || fetched < 16 {
                break;
            }
        }
    }
}

/// Indexes ALL installed Windows apps: Start Menu `.lnk`, Desktop shortcuts, AND native `FOLDERID_AppsFolder`
/// (Microsoft Store, NVIDIA Control Panel, Xbox, WhatsApp, Paint, Fotos, Reloj, Calculadora, etc.) in ~15ms!
pub fn index_installed_apps() -> Vec<IndexedApp> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    // 1. Scan classic Start Menu & Desktop `.lnk` shortcuts FIRST so Win32 apps retain direct `.exe` paths.
    if let Ok(appdata) = std::env::var("APPDATA") {
        scan_lnk_dir(
            &Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs"),
            0,
            &mut seen,
            &mut out,
        );
    }
    if let Ok(progdata) = std::env::var("PROGRAMDATA") {
        scan_lnk_dir(
            &Path::new(&progdata).join(r"Microsoft\Windows\Start Menu\Programs"),
            0,
            &mut seen,
            &mut out,
        );
    }
    if let Some(desktop) = known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop) {
        scan_lnk_dir(&desktop, 2, &mut seen, &mut out);
    }

    // 2. Scan Windows `FOLDERID_AppsFolder` (`shell:AppsFolder`) to capture ALL UWP / MSIX / Store / Driver apps!
    scan_apps_folder(&mut seen, &mut out);

    // 3. Ensure core macOS-friendly Windows utilities are always available (without duplicating AppsFolder entries).
    let builtins = [
        ("Explorador de archivos", "Archivos", r"C:\Windows\explorer.exe", "", &["explorador de archivos", "file explorer", "finder"][..]),
        ("Terminal", "Consola", r"C:\Windows\System32\cmd.exe", "", &["terminal", "windows terminal"][..]),
        ("Bloc de notas", "Texto", r"C:\Windows\System32\notepad.exe", "", &["bloc de notas", "notepad"][..]),
        ("Calculadora", "Utilidad", r"C:\Windows\System32\calc.exe", "", &["calculadora", "calculator"][..]),
        ("Administrador de tareas", "Sistema", r"C:\Windows\System32\Taskmgr.exe", "", &["administrador de tareas", "task manager"][..]),
        ("Configuración", "Sistema", "ms-settings:", "", &["configuracion", "settings"][..]),
        ("Papelera de reciclaje", "Sistema", "shell:RecycleBinFolder", "", &["papelera de reciclaje", "recycle bin"][..]),
    ];
    for (name, sub, path, args, aliases) in builtins {
        let key = app_dedup_key(name);
        let already = seen.contains(&key) || aliases.iter().any(|a| seen.contains(*a));
        if !already {
            seen.insert(key);
            out.push(IndexedApp {
                name: name.to_string(),
                subtitle: sub.to_string(),
                launch_path: path.to_string(),
                icon_path: path.to_string(),
                args: args.to_string(),
            });
        }
    }

    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

pub fn copy_text_to_clipboard(text: &str) {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * 2;
    unsafe {
        if OpenClipboard(HWND::default()).is_ok() {
            let _ = EmptyClipboard();
            if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
                let ptr = GlobalLock(hmem);
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(utf16.as_ptr() as *const u8, ptr as *mut u8, byte_len);
                    let _ = GlobalUnlock(hmem);
                    // CF_UNICODETEXT = 13
                    let _ = SetClipboardData(13, windows::Win32::Foundation::HANDLE(hmem.0));
                }
            }
            let _ = CloseClipboard();
        }
    }
}

pub fn query_recycle_bin_items() -> u64 {
    unsafe {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        if SHQueryRecycleBinW(PCWSTR::null(), &mut info).is_ok() {
            info.i64NumItems.max(0) as u64
        } else {
            0
        }
    }
}

pub fn open_recycle_bin() {
    launch_path("shell:RecycleBinFolder", "");
}

pub fn empty_recycle_bin(hwnd: HWND) -> bool {
    unsafe {
        SHEmptyRecycleBinW(
            hwnd,
            PCWSTR::null(),
            SHERB_NOPROGRESSUI | SHERB_NOSOUND | windows::Win32::UI::Shell::SHERB_NOCONFIRMATION,
        ).is_ok()
    }
}

pub fn confirm_empty_recycle_bin(hwnd: HWND, spanish: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO,
    };
    let message = wide(if spanish {
        "Se eliminarán permanentemente todos los elementos de la papelera. ¿Continuar?"
    } else {
        "All items in the Recycle Bin will be permanently deleted. Continue?"
    });
    let title = wide(if spanish { "Vaciar papelera" } else { "Empty Recycle Bin" });
    unsafe {
        MessageBoxW(hwnd, PCWSTR(message.as_ptr()), PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES
    }
}

/// Parses a Windows Internet/Game `.url` shortcut (e.g. Steam / Epic Games `.url`) into `(launch_url, icon_file, icon_index)`.
pub fn resolve_url_shortcut(url_path: &Path) -> (String, String, i32) {
    let mut url = url_path.to_string_lossy().to_string();
    let mut icon_file = String::new();
    let mut icon_index = 0i32;
    if let Ok(raw) = std::fs::read_to_string(url_path) {
        for line in raw.lines() {
            let trimmed = line.trim();
            if let Some(v) = trimmed.strip_prefix("URL=").or_else(|| trimmed.strip_prefix("url=")) {
                let v = v.trim();
                if !v.is_empty() {
                    url = v.to_string();
                }
            } else if let Some(v) = trimmed
                .strip_prefix("IconFile=")
                .or_else(|| trimmed.strip_prefix("iconfile="))
            {
                let v = v.trim().trim_matches('"');
                if !v.is_empty() {
                    icon_file = v.to_string();
                }
            } else if let Some(v) = trimmed
                .strip_prefix("IconIndex=")
                .or_else(|| trimmed.strip_prefix("iconindex="))
            {
                if let Ok(idx) = v.trim().parse::<i32>() {
                    icon_index = idx;
                }
            }
        }
    }
    (url, icon_file, icon_index)
}

/// Safely moves a file or shortcut to the Windows Recycle Bin (`FOF_ALLOWUNDO`).
pub fn delete_path_to_recycle_bin(path: &str) -> bool {
    crate::queue_recycle_file(path.to_string())
}

pub fn delete_path_to_recycle_bin_sync(path: &str) -> bool {
    let mut dbl_null: Vec<u16> = path.encode_utf16().collect();
    dbl_null.push(0);
    dbl_null.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(dbl_null.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | windows::Win32::UI::Shell::FOF_WANTNUKEWARNING | FOF_NOCONFIRMATION | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
}

/// Frees a stale small mouse-clip box (`ClipCursor`) if a fullscreen game left the cursor trapped after pause/alt-tab.
pub fn unclip_cursor_if_stuck() {
    unsafe {
        let mut clip = RECT::default();
        if GetClipCursor(&mut clip).is_ok() {
            let mon = get_primary_monitor_rect();
            let cw = clip.right - clip.left;
            let ch = clip.bottom - clip.top;
            let mw = mon.right - mon.left;
            let mh = mon.bottom - mon.top;
            // Only unclip if trapped in a small sub-box (< 85% of screen) when NOT in a fullscreen game
            if cw > 0 && ch > 0 && (cw < (mw * 85) / 100 || ch < (mh * 85) / 100) {
                let _ = ClipCursor(None);
            }
        }
    }
}

/// Returns how many seconds have elapsed since the last mouse or keyboard input (for optional iPhone Lock Screen auto-idle).
pub fn idle_time_secs() -> u64 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            let now_ms = GetTickCount();
            let delta_ms = now_ms.wrapping_sub(lii.dwTime);
            (delta_ms / 1000) as u64
        } else {
            0
        }
    }
}

#[allow(dead_code)]
pub fn lock_workstation() {
    unsafe {
        if let Err(e) = LockWorkStation() {
            crate::diagnostics::log(&format!("Windows lock failed: {e}"));
        }
    }
}

/// Reads Windows' current Dark/Light Mode from HKCU Personalize (`AppsUseLightTheme == 0` -> dark).
#[allow(dead_code)]
pub fn is_windows_dark_mode() -> bool {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val_name = wide("AppsUseLightTheme");
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let mut val: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                None,
                None,
                Some(&mut val as *mut u32 as *mut u8),
                Some(&mut size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok {
                return val == 0;
            }
        }
    }
    true
}

/// Switches Windows Apps & System theme between Dark Mode (`dark = true`) and Light Mode (`dark = false`),
/// broadcasting `WM_SETTINGCHANGE` (`ImmersiveColorSet`) so Explorer, browsers, and apps update live!
pub fn set_windows_dark_mode(dark: bool) {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let apps_val = wide("AppsUseLightTheme");
    let sys_val = wide("SystemUsesLightTheme");
    let light_flag: u32 = if dark { 0 } else { 1 };
    let bytes = light_flag.to_le_bytes();
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            let _ = RegSetValueExW(hkey, PCWSTR(apps_val.as_ptr()), 0, REG_DWORD, Some(&bytes));
            let _ = RegSetValueExW(hkey, PCWSTR(sys_val.as_ptr()), 0, REG_DWORD, Some(&bytes));
            let _ = RegCloseKey(hkey);
        }
        // Broadcast WM_SETTINGCHANGE asynchronously on a worker thread so UI never blocks even 1 ms
        std::thread::spawn(|| {
            use windows::Win32::UI::WindowsAndMessaging::{
                SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
            };
            let param = wide("ImmersiveColorSet");
            let mut res: usize = 0;
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(param.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                1500,
                Some(&mut res),
            );
        });
    }
}

pub fn launch_snipping_tool() {
    launch_path("ms-screenclip:", "");
}

/// Returns `(used_gb, total_gb)` for drive `C:\`.
pub fn query_disk_c_usage() -> (f32, f32) {
    let root = wide(r"C:\");
    let mut avail = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    unsafe {
        if GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            Some(&mut avail),
            Some(&mut total),
            Some(&mut free),
        )
        .is_ok()
            && total > 0
        {
            let gb = 1024.0 * 1024.0 * 1024.0;
            let tot_gb = total as f64 / gb;
            let used_gb = total.saturating_sub(free) as f64 / gb;
            return (used_gb as f32, tot_gb as f32);
        }
    }
    (0.0, 1.0)
}

pub fn get_system_uptime_secs() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

pub fn clipboard_sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub fn read_clipboard_text() -> Option<String> {
    read_clipboard_text_for_history(false)
}

pub fn read_clipboard_text_for_history(history: bool) -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        if history {
            use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
            let excluded = RegisterClipboardFormatW(windows::core::w!("ExcludeClipboardContentFromMonitorProcessing"));
            let included = RegisterClipboardFormatW(windows::core::w!("CanIncludeInClipboardHistory"));
            let mut skip = excluded != 0 && IsClipboardFormatAvailable(excluded).is_ok();
            if included != 0 && IsClipboardFormatAvailable(included).is_ok() {
                if let Ok(h) = GetClipboardData(included) {
                    let mem = windows::Win32::Foundation::HGLOBAL(h.0);
                    let ptr = GlobalLock(mem) as *const u32;
                    if !ptr.is_null() && windows::Win32::System::Memory::GlobalSize(mem) >= 4 {
                        skip |= *ptr == 0;
                        let _ = GlobalUnlock(mem);
                    } else {
                        skip = true;
                        if !ptr.is_null() { let _ = GlobalUnlock(mem); }
                    }
                } else {
                    skip = true;
                }
            }
            if skip {
                let _ = CloseClipboard();
                return None;
            }
        }
        let mut result = None;
        // CF_UNICODETEXT = 13
        if let Ok(handle) = GetClipboardData(13) {
            if !handle.is_invalid() {
                let hglob = windows::Win32::Foundation::HGLOBAL(handle.0);
                // Large clipboard payloads can stall the UI and consume unbounded memory.
                // Explicit paste remains available without the history limit.
                if history && windows::Win32::System::Memory::GlobalSize(hglob) > 256 * 1024 {
                    let _ = CloseClipboard();
                    return None;
                }
                let ptr = GlobalLock(hglob) as *const u16;
                if !ptr.is_null() {
                    let capacity = windows::Win32::System::Memory::GlobalSize(hglob) / 2;
                    let mut len = 0usize;
                    while len < capacity && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    if len > 0 {
                        let slice = std::slice::from_raw_parts(ptr, len);
                        let text = String::from_utf16_lossy(slice);
                        if !text.is_empty() {
                            result = Some(text);
                        }
                    }
                    let _ = GlobalUnlock(hglob);
                }
            }
        }
        let _ = CloseClipboard();
        result
    }
}

#[derive(Debug, Clone)]
pub struct OpenWindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub app_name: String,
    pub exe_path: String,
}

/// Pure MRU window-ordering helper for `Alt + Tab` & Mission Control.
///
/// Guarantees:
/// 1. The active foreground window (if present) is ALWAYS moved to index `0` (`fg_is_first = true`).
/// 2. Non-minimized normal windows come immediately after in exact `EnumWindows` MRU Z-order
///    (so non-focused `WS_EX_TOPMOST` overlays/PiP never hijack index `1`!).
/// 3. Non-focused topmost windows follow normal windows, and minimized (`IsIconic`) windows go last.
fn sort_open_windows_mru(
    mut entries: Vec<(OpenWindowInfo, bool, bool)>,
    fg_candidates: &[isize],
) -> (Vec<OpenWindowInfo>, bool) {
    let mut fg_entry: Option<OpenWindowInfo> = None;
    for &cand in fg_candidates {
        if cand == 0 {
            continue;
        }
        if let Some(pos) = entries.iter().position(|(w, _, _)| w.hwnd == cand) {
            fg_entry = Some(entries.remove(pos).0);
            break;
        }
    }

    let mut normal = Vec::with_capacity(entries.len());
    let mut topmost = Vec::new();
    let mut minimized = Vec::new();
    for (w, is_topmost, is_iconic) in entries {
        if is_iconic {
            minimized.push(w);
        } else if is_topmost {
            topmost.push(w);
        } else {
            normal.push(w);
        }
    }

    let fg_is_first = fg_entry.is_some();
    let mut out = Vec::with_capacity(
        normal.len() + topmost.len() + minimized.len() + usize::from(fg_is_first),
    );
    if let Some(fg) = fg_entry {
        out.push(fg);
    }
    out.extend(normal);
    out.extend(topmost);
    out.extend(minimized);
    (out, fg_is_first)
}

/// Collects user-visible top-level application windows in true MRU order.
/// Returns `(windows, fg_is_first)` where `fg_is_first` is `true` when `windows[0]`
/// is the currently focused foreground window.
pub fn collect_open_windows_ordered(own_pid: u32) -> (Vec<OpenWindowInfo>, bool) {
    struct Ctx {
        own_pid: u32,
        out: Vec<(OpenWindowInfo, bool, bool)>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
        if !owner.0.is_null() && (ex & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut cbuf = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut cbuf) as usize;
        if clen > 0 {
            let cls = String::from_utf16_lossy(&cbuf[..clen]);
            if matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "WPWorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "Windows.UI.Core.CoreWindow"
                    | "ApplicationManager_ImmersiveShellWindow"
                    | "Xaml_WindowedPopupClass"
                    | "ForegroundStaging"
                    | "MultitaskingViewFrame"
                    | "TaskListThumbnailWnd"
            ) {
                return BOOL(1);
            }
        }
        let mut tbuf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, &mut tbuf) as usize;
        if tlen == 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&tbuf[..tlen]);
        if matches!(
            title.as_str(),
            "Program Manager" | "Windows Input Experience" | "Default IME" | "MSCTFIME UI"
        ) {
            return BOOL(1);
        }
        let is_iconic = IsIconic(hwnd).as_bool();
        if !is_iconic {
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_ok()
                && ((rc.right - rc.left) <= 1 || (rc.bottom - rc.top) <= 1)
            {
                return BOOL(1);
            }
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid || is_live_wallpaper_window(hwnd, pid) {
            return BOOL(1);
        }
        let Some(exe_path) = get_process_exe_path(pid) else {
            return BOOL(1);
        };
        let app_name = friendly_app_name(&exe_path);
        let is_topmost = (ex & WS_EX_TOPMOST.0) != 0;
        ctx.out.push((
            OpenWindowInfo {
                hwnd: hwnd.0 as isize,
                title,
                app_name,
                exe_path,
            },
            is_topmost,
            is_iconic,
        ));
        BOOL(1)
    }

    let mut ctx = Ctx {
        own_pid,
        out: Vec::new(),
    };
    let fg_candidates = unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut _ as isize));
        let fg_raw = GetForegroundWindow();
        let fg_root = if !fg_raw.0.is_null() {
            let r = GetAncestor(fg_raw, GA_ROOT);
            if !r.0.is_null() { r } else { fg_raw }
        } else {
            HWND::default()
        };
        let fg_owner = if !fg_root.0.is_null() {
            GetWindow(fg_root, GW_OWNER).unwrap_or_default()
        } else {
            HWND::default()
        };
        [fg_root.0 as isize, fg_owner.0 as isize, fg_raw.0 as isize]
    };

    sort_open_windows_mru(ctx.out, &fg_candidates)
}

pub fn collect_open_windows(own_pid: u32) -> Vec<OpenWindowInfo> {
    collect_open_windows_ordered(own_pid).0
}

/// Reliably brings `hwnd_val` to the foreground, overcoming Windows' Foreground Lock
/// even when invoked from a `WS_EX_NOACTIVATE` overlay (`Alt + Tab`, Dock, Mission Control).
pub fn focus_window_hwnd(hwnd_val: isize) {
    unclip_cursor_if_stuck();
    let hwnd = HWND(hwnd_val as *mut _);
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return;
        }
        // If the target app has an active modal dialog (e.g. Open/Save), focus that popup directly.
        let mut target = hwnd;
        let popup = GetLastActivePopup(hwnd);
        if !popup.0.is_null()
            && popup != hwnd
            && IsWindowVisible(popup).as_bool()
            && IsWindowEnabled(popup).as_bool()
        {
            target = popup;
        }

        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let fg = GetForegroundWindow();
        if fg == target && !IsIconic(target).as_bool() {
            let _ = BringWindowToTop(target);
            return;
        }

        let _ = AllowSetForegroundWindow(ASFW_ANY);

        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let target_tid = GetWindowThreadProcessId(target, None);

        let attached_fg =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();
        let attached_tgt = target_tid != 0
            && target_tid != cur_tid
            && target_tid != fg_tid
            && AttachThreadInput(cur_tid, target_tid, true).as_bool();

        let _ = BringWindowToTop(target);
        let _ = SetWindowPos(
            target,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        let ok = SetForegroundWindow(target).as_bool();
        let _ = SetActiveWindow(target);

        if attached_tgt {
            let _ = AttachThreadInput(cur_tid, target_tid, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }

        // Reliable Win32 fallback if Windows Foreground Lock still held back activation.
        if !ok || GetForegroundWindow() != target {
            SwitchToThisWindow(target, true);
            if GetForegroundWindow() != target {
                // Silent extended Alt key-up grants a foreground token without activating app menus!
                let unlock = [INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VK_MENU,
                            dwFlags: KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
                            ..Default::default()
                        },
                    },
                }];
                let _ = SendInput(&unlock, std::mem::size_of::<INPUT>() as i32);
                let _ = BringWindowToTop(target);
                let _ = SetForegroundWindow(target);
            }
        }
    }
}

pub fn get_window_title_short(hwnd_val: isize) -> String {
    let hwnd = HWND(hwnd_val as *mut _);
    unsafe {
        if !IsWindow(hwnd).as_bool() {
            return String::new();
        }
        let mut buf = [0u16; 128];
        let len = GetWindowTextW(hwnd, &mut buf) as usize;
        if len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len]);
        let mut s: String = full.chars().take(46).collect();
        if full.chars().count() > 46 {
            s.push('…');
        }
        s
    }
}

#[derive(Debug, Clone)]
pub struct DownloadFileEntry {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub is_dir: bool,
    pub modified_secs_ago: u64,
}

pub fn downloads_dir_path() -> std::path::PathBuf {
    user_folder_path("Downloads")
}

pub fn user_folder_path(sub: &str) -> std::path::PathBuf {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
        FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos};
    let id = match sub.to_ascii_lowercase().as_str() {
        "desktop" => Some(FOLDERID_Desktop), "documents" => Some(FOLDERID_Documents),
        "downloads" => Some(FOLDERID_Downloads), "music" => Some(FOLDERID_Music),
        "pictures" => Some(FOLDERID_Pictures), "videos" => Some(FOLDERID_Videos), _ => None,
    };
    if let Some(path) = id.and_then(|id| known_folder(&id)) { return path; }
    std::env::var_os("USERPROFILE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("C:\\"))
        .join(sub)
}

pub fn list_recent_in_dir(dir: &std::path::Path, max_items: usize) -> Vec<DownloadFileEntry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let now = std::time::SystemTime::now();
    let mut list: Vec<(std::time::SystemTime, DownloadFileEntry)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() || name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        let ago = now.duration_since(mtime).map(|d| d.as_secs()).unwrap_or(0);
        list.push((
            mtime,
            DownloadFileEntry {
                name,
                path: path.to_string_lossy().to_string(),
                size_bytes: if meta.is_dir() { 0 } else { meta.len() },
                is_dir: meta.is_dir(),
                modified_secs_ago: ago,
            },
        ));
    }
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.into_iter().take(max_items).map(|(_, e)| e).collect()
}

#[derive(Debug, Clone)]
pub struct DriveUsage {
    pub letter: String,
    pub used_gb: f32,
    pub total_gb: f32,
}

pub fn list_local_drives() -> Vec<DriveUsage> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let ch = (b'A' + i as u8) as char;
        let root_str = format!("{}:\\", ch);
        let root = wide(&root_str);
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        unsafe {
            if GetDiskFreeSpaceExW(
                PCWSTR(root.as_ptr()),
                Some(&mut avail),
                Some(&mut total),
                Some(&mut free),
            )
            .is_ok()
                && total > 1024 * 1024 * 1024
            {
                let gb = 1024.0 * 1024.0 * 1024.0;
                out.push(DriveUsage {
                    letter: format!("{}:", ch),
                    used_gb: (total.saturating_sub(free) as f64 / gb) as f32,
                    total_gb: (total as f64 / gb) as f32,
                });
            }
        }
    }
    out
}

/// Keeps the display and PC awake (macOS Amphetamine / Caffeine mode) or releases cleanly.
pub fn set_keep_awake(enable: bool) {
    unsafe {
        if enable {
            let _ = SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        } else {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// Computes the exact pixel-perfect target screen rectangle inside monitor work area `wa`.
/// mode:
/// - 0: Left Half (1/2)
/// - 1: Right Half (1/2)
/// - 2: Maximize (Full)
/// - 3: Centered Studio (76% x 84%)
/// - 4: Left Third (1/3)
/// - 5: Center Third (1/3)
/// - 6: Right Third (1/3)
/// - 7: Top-Left Quarter (1/4)
/// - 8: Top-Right Quarter (1/4)
/// - 9: Bottom-Left Quarter (1/4)
/// - 10: Bottom-Right Quarter (1/4)
pub fn compute_snap_rect(wa: RECT, mode: u8) -> RECT {
    if mode == 2 {
        return wa;
    }
    let wa_w = (wa.right - wa.left).max(400);
    let wa_h = (wa.bottom - wa.top).max(300);
    const GAP: i32 = 8;
    let (vis_x, vis_y, vis_w, vis_h) = match mode {
        0 => {
            let w = (wa_w - GAP * 3) / 2;
            (wa.left + GAP, wa.top + GAP, w, wa_h - GAP * 2)
        }
        1 => {
            let w = (wa_w - GAP * 3) / 2;
            (wa.left + GAP * 2 + w, wa.top + GAP, w, wa_h - GAP * 2)
        }
        4 => {
            let w = (wa_w - GAP * 4) / 3;
            (wa.left + GAP, wa.top + GAP, w, wa_h - GAP * 2)
        }
        5 => {
            let w = (wa_w - GAP * 4) / 3;
            (wa.left + GAP * 2 + w, wa.top + GAP, w, wa_h - GAP * 2)
        }
        6 => {
            let w = (wa_w - GAP * 4) / 3;
            (wa.left + GAP * 3 + w * 2, wa.top + GAP, w, wa_h - GAP * 2)
        }
        7 => {
            let w = (wa_w - GAP * 3) / 2;
            let h = (wa_h - GAP * 3) / 2;
            (wa.left + GAP, wa.top + GAP, w, h)
        }
        8 => {
            let w = (wa_w - GAP * 3) / 2;
            let h = (wa_h - GAP * 3) / 2;
            (wa.left + GAP * 2 + w, wa.top + GAP, w, h)
        }
        9 => {
            let w = (wa_w - GAP * 3) / 2;
            let h = (wa_h - GAP * 3) / 2;
            (wa.left + GAP, wa.top + GAP * 2 + h, w, h)
        }
        10 => {
            let w = (wa_w - GAP * 3) / 2;
            let h = (wa_h - GAP * 3) / 2;
            (wa.left + GAP * 2 + w, wa.top + GAP * 2 + h, w, h)
        }
        _ => {
            // Centered Studio Window (76% width x 84% height)
            let w = ((wa_w as f32) * 0.76).round() as i32;
            let h = ((wa_h as f32) * 0.84).round() as i32;
            (wa.left + (wa_w - w) / 2, wa.top + (wa_h - h) / 2, w, h)
        }
    };
    RECT {
        left: vis_x,
        top: vis_y,
        right: vis_x + vis_w,
        bottom: vis_y + vis_h,
    }
}

/// Returns `(rcMonitor, rcWork)` for whichever monitor currently contains screen point `pt`.
pub fn monitor_rects_at_point(pt: POINT) -> (RECT, RECT) {
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return (mi.rcMonitor, mi.rcWork);
        }
    }
    let p = get_primary_monitor_rect();
    (p, p)
}

/// Returns the monitor `RECT` where the user's mouse cursor currently resides (true multi-monitor macOS UX!).
pub fn get_cursor_monitor_rect() -> RECT {
    let mut pt = POINT::default();
    if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt).is_ok() } {
        return monitor_rects_at_point(pt).0;
    }
    get_primary_monitor_rect()
}

/// Checks whether `hwnd` is a normal user application window eligible for drag-snap tiling.
pub fn is_snappable_window(hwnd: HWND, own_pid: u32) -> bool {
    unsafe {
        if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 {
            return false;
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf) as usize;
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len]);
        !matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "Xaml_WindowedPopupClass"
                | "NotifyIconOverflowWindow"
        ) && !is_live_wallpaper_window(hwnd, pid)
    }
}

/// Pixel-perfect Magnet / macOS Window Tiling with invisible Win11 DWM border compensation!
/// Snaps a specific `hwnd` onto whichever monitor `target_wa_override` specifies (or its nearest monitor).
pub fn snap_window_hwnd(hwnd: HWND, own_pid: u32, mode: u8, target_wa_override: Option<RECT>) -> Option<RECT> {
    if !is_snappable_window(hwnd, own_pid) {
        return None;
    }
    unsafe {
        let wa = if let Some(override_wa) = target_wa_override {
            override_wa
        } else {
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                return None;
            }
            mi.rcWork
        };

        let dst = compute_snap_rect(wa, mode);
        if mode == 2 {
            // Move to target monitor first if overriding, then maximize
            if target_wa_override.is_some() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    wa.left + 40,
                    wa.top + 40,
                    (wa.right - wa.left - 80).max(400),
                    (wa.bottom - wa.top - 80).max(300),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            return Some(dst);
        }

        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        // Compensate for Windows 10/11 invisible 7px resize shadow borders so visible edges align pixel-perfect!
        let mut raw_rc = RECT::default();
        let mut ext_rc = RECT::default();
        let (mut pad_l, mut pad_t, mut pad_r, mut pad_b) = (0, 0, 0, 0);
        if GetWindowRect(hwnd, &mut raw_rc).is_ok()
            && DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut ext_rc as *mut _ as *mut _,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_ok()
        {
            pad_l = (ext_rc.left - raw_rc.left).clamp(-16, 16);
            pad_t = (ext_rc.top - raw_rc.top).clamp(-16, 16);
            pad_r = (raw_rc.right - ext_rc.right).clamp(-16, 16);
            pad_b = (raw_rc.bottom - ext_rc.bottom).clamp(-16, 16);
        }

        let _ = SetWindowPos(
            hwnd,
            HWND_TOP,
            dst.left - pad_l,
            dst.top - pad_t,
            (dst.right - dst.left) + pad_l + pad_r,
            (dst.bottom - dst.top) + pad_t + pad_b,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        Some(dst)
    }
}

/// Pixel-perfect Magnet / macOS Window Tiling for the current foreground window.
pub fn snap_foreground_window(own_pid: u32, mode: u8) -> Option<RECT> {
    let fg = unsafe { GetForegroundWindow() };
    snap_window_hwnd(fg, own_pid, mode, None)
}

/// Computes the proportional destination rectangle when teleporting a floating window from
/// `src_wa` onto `dst_wa`, clamped cleanly inside `dst_wa`.
pub fn compute_adjacent_monitor_floating_rect(
    src_wa: RECT,
    dst_wa: RECT,
    win_rc: RECT,
) -> RECT {
    let sw = (src_wa.right - src_wa.left).max(1) as f32;
    let sh = (src_wa.bottom - src_wa.top).max(1) as f32;
    let dw = (dst_wa.right - dst_wa.left).max(320) as f32;
    let dh = (dst_wa.bottom - dst_wa.top).max(240) as f32;

    let rx = ((win_rc.left - src_wa.left) as f32 / sw).clamp(0.0, 0.85);
    let ry = ((win_rc.top - src_wa.top) as f32 / sh).clamp(0.0, 0.85);
    let ww = (win_rc.right - win_rc.left).min((dw as i32) - 16).max(320);
    let wh = (win_rc.bottom - win_rc.top).min((dh as i32) - 16).max(240);

    let x = (dst_wa.left + (rx * dw).round() as i32)
        .clamp(dst_wa.left, (dst_wa.right - ww).max(dst_wa.left));
    let y = (dst_wa.top + (ry * dh).round() as i32)
        .clamp(dst_wa.top, (dst_wa.bottom - wh).max(dst_wa.top));
    RECT {
        left: x,
        top: y,
        right: x + ww,
        bottom: y + wh,
    }
}

/// Instantly teleports the active foreground window to the next (`delta > 0`) or previous
/// (`delta < 0`) monitor, preserving maximized state or proportional floating geometry.
/// Returns `(destination_rect, target_monitor_1_based_index)` on success.
pub fn move_foreground_window_to_adjacent_monitor(
    own_pid: u32,
    delta: i32,
) -> Option<(RECT, usize)> {
    let mons = get_all_monitor_infos();
    if mons.len() < 2 {
        return None;
    }
    let fg = unsafe { GetForegroundWindow() };
    if !is_snappable_window(fg, own_pid) {
        return None;
    }
    unsafe {
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return None;
        }
        let cur_idx = mons
            .iter()
            .position(|(m, _, _)| *m == mi.rcMonitor)
            .unwrap_or(0);
        let step = if delta >= 0 { 1isize } else { -1isize };
        let next_idx = (cur_idx as isize + step).rem_euclid(mons.len() as isize) as usize;
        let (_, dst_wa, _) = mons[next_idx];

        let was_zoomed = IsZoomed(fg).as_bool();
        if was_zoomed {
            let _ = ShowWindow(fg, SW_RESTORE);
            let _ = SetWindowPos(
                fg,
                HWND_TOP,
                dst_wa.left + 48,
                dst_wa.top + 48,
                (dst_wa.right - dst_wa.left - 96).max(400),
                (dst_wa.bottom - dst_wa.top - 96).max(300),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(fg, SW_MAXIMIZE);
            return Some((dst_wa, next_idx + 1));
        }

        let mut raw_rc = RECT::default();
        if GetWindowRect(fg, &mut raw_rc).is_err() {
            return None;
        }
        let dst = compute_adjacent_monitor_floating_rect(mi.rcWork, dst_wa, raw_rc);
        let _ = SetWindowPos(
            fg,
            HWND_TOP,
            dst.left,
            dst.top,
            dst.right - dst.left,
            dst.bottom - dst.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        Some((dst, next_idx + 1))
    }
}

/// Maps `powercfg /getactivescheme` output (or GUID fragment) to a typed `PowerPlan`.
pub fn parse_power_plan_guid(raw: &str) -> crate::shared::PowerPlan {
    let low = raw.to_lowercase();
    if low.contains("a1841308") || low.contains("power saver") || low.contains("economizador") || low.contains("ahorro") {
        crate::shared::PowerPlan::PowerSaver
    } else if low.contains("8c5e7fda") || low.contains("e9a42b02") || low.contains("high performance") || low.contains("alto rendimiento") {
        crate::shared::PowerPlan::HighPerformance
    } else {
        crate::shared::PowerPlan::Balanced
    }
}

/// Queries the active Windows Power Scheme once (hidden window, ~12ms) so UI shows true state on boot.
pub fn query_active_power_plan() -> crate::shared::PowerPlan {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if let Ok(out) = std::process::Command::new("powercfg.exe")
        .arg("/getactivescheme")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        return parse_power_plan_guid(&text);
    }
    crate::shared::PowerPlan::Balanced
}

/// Switches the active Windows Power Scheme asynchronously with `CREATE_NO_WINDOW` (0ms main-thread stall!).
pub fn set_windows_power_plan(plan: crate::shared::PowerPlan) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let guid = plan.guid();
    std::thread::spawn(move || {
        let _ = std::process::Command::new("powercfg.exe")
            .args(["/setactive", guid])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    });
}

/// Formats a lossless Studio Screenshot PNG filename (`Aether_Capture_YYYYMMDD_HHMMSS.png`).
pub fn format_studio_capture_filename(st: &SYSTEMTIME) -> String {
    format!(
        "Aether_Capture_{:04}{:02}{:02}_{:02}{:02}{:02}.png",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Non-destructive startup housekeeping: removes stale legacy cache directories (`cursors_v1`) from old builds.
pub fn cleanup_legacy_aether_cache() {
    let legacy_cursors = crate::config::app_data_dir().join("cursors_v1");
    if legacy_cursors.is_dir() {
        let _ = std::fs::remove_dir_all(&legacy_cursors);
    }
}

/// Studio Instant Screenshot Engine (`Ctrl + Alt + P`):
/// Captures the full Windows Primary Monitor via native GDI `BitBlt`, copies a crisp `CF_DIB` image directly
/// to the Windows Clipboard, and encodes a lossless PNG via native Windows WIC to Desktop — 0.00 MB idle RAM!
pub fn capture_primary_screen_png_and_clipboard() -> Result<String, String> {
    const CF_DIB_FMT: u32 = 8;
    let mon = get_primary_monitor_rect();
    let w = (mon.right - mon.left).max(1) as u32;
    let h = (mon.bottom - mon.top).max(1) as u32;
    let stride = w * 4;
    let byte_len = (stride as usize) * (h as usize);

    let mut top_down_bgra = vec![0u8; byte_len];
    unsafe {
        let screen_dc = GetDC(HWND::default());
        if screen_dc.is_invalid() {
            return Err("GetDC failed".into());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return Err("CreateCompatibleDC failed".into());
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down BGRA for direct WIC PNG encoding
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: byte_len as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0);
        let Ok(hbmp) = hbmp else {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return Err("CreateDIBSection failed".into());
        };
        if bits_ptr.is_null() {
            let _ = DeleteObject(hbmp);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return Err("DIB bits pointer was null".into());
        }
        let old = SelectObject(mem_dc, hbmp);
        let blit_ok = BitBlt(
            mem_dc,
            0,
            0,
            w as i32,
            h as i32,
            screen_dc,
            mon.left,
            mon.top,
            SRCCOPY,
        )
        .is_ok();
        if blit_ok {
            std::ptr::copy_nonoverlapping(
                bits_ptr as *const u8,
                top_down_bgra.as_mut_ptr(),
                byte_len,
            );
        }
        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(hbmp);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);
        if !blit_ok {
            return Err("BitBlt failed".into());
        }

        // Force opaque alpha channel (0xFF) so PNG viewers & clipboard consumers never see transparent desktop pixels
        for px in top_down_bgra.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }

        // 1. Copy bottom-up CF_DIB directly to Windows Clipboard (universally pasteable in Discord, Paint, Edge, etc.)
        let hdr_sz = std::mem::size_of::<BITMAPINFOHEADER>();
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, hdr_sz + byte_len) {
            let ptr = GlobalLock(hmem) as *mut u8;
            if !ptr.is_null() {
                let dib_hdr = BITMAPINFOHEADER {
                    biSize: hdr_sz as u32,
                    biWidth: w as i32,
                    biHeight: h as i32, // bottom-up standard CF_DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: byte_len as u32,
                    ..Default::default()
                };
                std::ptr::copy_nonoverlapping(
                    &dib_hdr as *const _ as *const u8,
                    ptr,
                    hdr_sz,
                );
                let dst_pixels = ptr.add(hdr_sz);
                let row_bytes = stride as usize;
                for row in 0..(h as usize) {
                    let src_row = top_down_bgra.as_ptr().add((h as usize - 1 - row) * row_bytes);
                    std::ptr::copy_nonoverlapping(src_row, dst_pixels.add(row * row_bytes), row_bytes);
                }
                let _ = GlobalUnlock(hmem);
                if OpenClipboard(HWND::default()).is_ok() {
                    let _ = EmptyClipboard();
                    let _ = SetClipboardData(CF_DIB_FMT, HANDLE(hmem.0));
                    let _ = CloseClipboard();
                }
            }
        }
    }

    // 2. Encode lossless PNG via native Windows WIC to Desktop\Aether_Capture_YYYYMMDD_HHMMSS.png
    let lt = unsafe { GetLocalTime() };
    let fname = format_studio_capture_filename(&lt);
    let target_dir = known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop)
        .filter(|p| p.is_dir())
        .unwrap_or_else(crate::config::app_data_dir);
    let out_path = target_dir.join(fname);
    let out_str = out_path.to_string_lossy().to_string();

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory failed: {e}"))?;
        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream failed: {e}"))?;
        let wpath = wide(&out_str);
        stream
            .InitializeFromFilename(PCWSTR(wpath.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| format!("WIC InitializeFromFilename failed: {e}"))?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(|e| format!("WIC CreateEncoder failed: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("WIC Encoder::Initialize failed: {e}"))?;
        let mut frame = None;
        let mut props = None;
        encoder
            .CreateNewFrame(&mut frame, &mut props)
            .map_err(|e| format!("WIC CreateNewFrame failed: {e}"))?;
        let frame = frame.ok_or_else(|| "WIC frame missing".to_string())?;
        frame
            .Initialize(props.as_ref())
            .map_err(|e| format!("WIC frame Init failed: {e}"))?;
        frame
            .SetSize(w, h)
            .map_err(|e| format!("WIC SetSize failed: {e}"))?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("WIC SetPixelFormat failed: {e}"))?;
        frame
            .WritePixels(h, stride, &top_down_bgra)
            .map_err(|e| format!("WIC WritePixels failed: {e}"))?;
        frame
            .Commit()
            .map_err(|e| format!("WIC frame Commit failed: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("WIC encoder Commit failed: {e}"))?;
    }

    Ok(out_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_halves_are_symmetric_non_overlapping_with_gap() {
        let wa = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let left = compute_snap_rect(wa, 0);
        let right = compute_snap_rect(wa, 1);
        assert_eq!(left.left, 8);
        assert_eq!(left.top, 8);
        assert_eq!(left.bottom, 1072);
        assert_eq!(right.left - left.right, 8);
        assert_eq!(left.right - left.left, right.right - right.left);
        assert!(right.right <= wa.right);
    }

    #[test]
    fn snap_thirds_cover_work_area_without_overlap() {
        let wa = RECT { left: 100, top: 20, right: 2020, bottom: 1100 };
        let t1 = compute_snap_rect(wa, 4);
        let t2 = compute_snap_rect(wa, 5);
        let t3 = compute_snap_rect(wa, 6);
        assert_eq!(t1.left, 108);
        assert_eq!(t2.left - t1.right, 8);
        assert_eq!(t3.left - t2.right, 8);
        assert_eq!(t1.right - t1.left, t2.right - t2.left);
        assert_eq!(t2.right - t2.left, t3.right - t3.left);
        assert!(t3.right <= wa.right);
    }

    #[test]
    fn snap_maximize_and_centered_studio_geometry() {
        let wa = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
        let max_r = compute_snap_rect(wa, 2);
        assert_eq!(max_r.left, wa.left);
        assert_eq!(max_r.top, wa.top);
        assert_eq!(max_r.right, wa.right);
        assert_eq!(max_r.bottom, wa.bottom);

        let cen = compute_snap_rect(wa, 3);
        let left_margin = cen.left - wa.left;
        let right_margin = wa.right - cen.right;
        assert!((left_margin - right_margin).abs() <= 1);
        assert!((cen.right - cen.left) > 1900 && (cen.right - cen.left) < 2000);
        assert!((cen.bottom - cen.top) > 1180 && (cen.bottom - cen.top) < 1230);
    }

    #[test]
    fn snap_handles_negative_secondary_monitor_coords_safely() {
        let wa = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        let l = compute_snap_rect(wa, 0);
        let r = compute_snap_rect(wa, 1);
        assert!(l.left >= wa.left && l.right < r.left && r.right <= wa.right);
    }

    #[test]
    fn snap_quarters_tile_four_corners_without_overlap() {
        let wa = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let tl = compute_snap_rect(wa, 7);
        let tr = compute_snap_rect(wa, 8);
        let bl = compute_snap_rect(wa, 9);
        let br = compute_snap_rect(wa, 10);
        assert_eq!(tr.left - tl.right, 8);
        assert_eq!(bl.top - tl.bottom, 8);
        assert_eq!(br.left, tr.left);
        assert_eq!(br.top, bl.top);
        assert!(br.right <= wa.right && br.bottom <= wa.bottom);
    }

    #[test]
    fn parse_power_plan_guid_recognizes_all_windows_schemes() {
        assert_eq!(
            parse_power_plan_guid("Power Scheme GUID: a1841308-3541-4fab-bc81-f71556f20b4a (Power saver)"),
            crate::shared::PowerPlan::PowerSaver
        );
        assert_eq!(
            parse_power_plan_guid("GUID de plan de energía: 381b4222-f694-41f0-9685-ff5bb260df2e (Equilibrado)"),
            crate::shared::PowerPlan::Balanced
        );
        assert_eq!(
            parse_power_plan_guid("Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c (High performance)"),
            crate::shared::PowerPlan::HighPerformance
        );
        assert_eq!(
            parse_power_plan_guid("Power Scheme GUID: e9a42b02-d5df-448d-aa00-03f14749eb61 (Ultimate Performance)"),
            crate::shared::PowerPlan::HighPerformance
        );
    }

    #[test]
    fn parse_power_plan_guid_defaults_cleanly_to_balanced_on_unknown_output() {
        assert_eq!(parse_power_plan_guid(""), crate::shared::PowerPlan::Balanced);
        assert_eq!(parse_power_plan_guid("Custom OEM Profile"), crate::shared::PowerPlan::Balanced);
    }

    #[test]
    fn snap_unknown_mode_falls_back_to_centered_studio_rect() {
        let wa = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let studio = compute_snap_rect(wa, 3);
        let fallback = compute_snap_rect(wa, 255);
        assert_eq!(studio, fallback);
    }

    #[test]
    fn power_plan_accent_colors_are_distinct_across_all_three_modes() {
        let a = crate::shared::PowerPlan::PowerSaver.accent_rgb();
        let b = crate::shared::PowerPlan::Balanced.accent_rgb();
        let c = crate::shared::PowerPlan::HighPerformance.accent_rgb();
        assert_ne!(a, b);
        assert_ne!(b, c);
        assert_ne!(a, c);
    }

    #[test]
    fn live_wallpaper_process_names_detect_wallpaper_engine_and_lively() {
        assert!(is_live_wallpaper_process_name("wallpaper32.exe"));
        assert!(is_live_wallpaper_process_name("wallpaper64.exe"));
        assert!(is_live_wallpaper_process_name("webwallpaper32.exe"));
        assert!(is_live_wallpaper_process_name("lively.exe"));
        assert!(is_live_wallpaper_process_name("lively.player.mpv.exe"));
        assert!(is_live_wallpaper_process_name("sucrose.player.webview.exe"));
        // Normal user apps & Wallpaper Engine settings UI must NOT be misclassified
        assert!(!is_live_wallpaper_process_name("ui32.exe"));
        assert!(!is_live_wallpaper_process_name("chrome.exe"));
        assert!(!is_live_wallpaper_process_name("explorer.exe"));
    }

    #[test]
    fn app_dedup_key_and_ignore_filter_handle_spanish_and_trademarks() {
        assert_eq!(app_dedup_key("  Configuración  "), "configuracion");
        assert_eq!(app_dedup_key("Rocket League®"), "rocket league");
        assert!(is_ignored_app_name("uninstall brave"));
        assert!(is_ignored_app_name("desinstalar discord"));
        assert!(!is_ignored_app_name("microsoft store"));
        assert!(!is_ignored_app_name("nvidia control panel"));
    }

    #[test]
    fn index_installed_apps_enumerates_apps_folder_uwp_and_win32_apps() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        let apps = index_installed_apps();
        assert!(
            apps.len() >= 15,
            "Expected comprehensive Windows + AppsFolder catalog, got only {}",
            apps.len()
        );
        // Verify zero duplicate normalized names
        let mut seen = HashSet::new();
        for a in &apps {
            let k = app_dedup_key(&a.name);
            assert!(seen.insert(k.clone()), "Duplicate app indexed: {}", a.name);
        }
        // Verify native AppsFolder UWP/Store entries are present
        let has_apps_folder = apps
            .iter()
            .any(|a| a.launch_path.starts_with("shell:AppsFolder\\"));
        assert!(
            has_apps_folder,
            "Expected shell:AppsFolder UWP/Store apps to be indexed!"
        );
    }

    #[test]
    fn studio_capture_filename_is_sortable_and_png() {
        let st = SYSTEMTIME {
            wYear: 2026,
            wMonth: 12,
            wDay: 22,
            wHour: 9,
            wMinute: 5,
            wSecond: 4,
            ..Default::default()
        };
        assert_eq!(
            format_studio_capture_filename(&st),
            "Aether_Capture_20261222_090504.png"
        );
    }

    #[test]
    fn sort_open_windows_mru_puts_foreground_first_and_topmost_after_normal() {
        let mk = |id: isize, name: &str| OpenWindowInfo {
            hwnd: id,
            title: name.into(),
            app_name: name.into(),
            exe_path: format!("C:\\{}.exe", name),
        };
        // Simulate EnumWindows order: Topmost PiP first, then active Antigravity, Chrome, minimized Discord
        let raw = vec![
            (mk(10, "PiP"), true, false),
            (mk(20, "Antigravity"), false, false),
            (mk(30, "Chrome"), false, false),
            (mk(40, "Discord"), false, true),
        ];
        let (ordered, fg_first) = sort_open_windows_mru(raw.clone(), &[20]);
        assert!(fg_first);
        let ids: Vec<isize> = ordered.iter().map(|w| w.hwnd).collect();
        // Antigravity (fg) -> Chrome (previous normal!) -> PiP (non-fg topmost) -> Discord (minimized)
        assert_eq!(ids, vec![20, 30, 10, 40]);

        // When Desktop/Aether is foreground (not in list): fg_first == false, Chrome/Antigravity first!
        let (ordered_desk, fg_desk) = sort_open_windows_mru(raw, &[999]);
        assert!(!fg_desk);
        let ids_desk: Vec<isize> = ordered_desk.iter().map(|w| w.hwnd).collect();
        assert_eq!(ids_desk, vec![20, 30, 10, 40]);
    }

    #[test]
    fn compute_target_work_area_reclaims_bottom_gap_on_all_monitors() {
        let m1 = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let w1_orig = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let m2 = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        let w2_orig = RECT { left: 1920, top: 0, right: 3840, bottom: 1040 };
        let m_left = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        let w_left_orig = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };

        // Primary monitor with 30px top Menu Bar: 0px bottom gap even with live wallpaper!
        assert_eq!(
            compute_target_work_area(m1, w1_orig, true, true, 30, true),
            RECT { left: 0, top: 30, right: 1920, bottom: 1080 }
        );
        // Secondary monitor (right): 0px bottom gap normally, 1px guard only when live wallpaper runs
        assert_eq!(
            compute_target_work_area(m2, w2_orig, false, true, 30, false),
            RECT { left: 1920, top: 0, right: 3840, bottom: 1080 }
        );
        assert_eq!(
            compute_target_work_area(m2, w2_orig, false, true, 30, true),
            RECT { left: 1920, top: 0, right: 3840, bottom: 1079 }
        );
        // Secondary monitor on negative X coordinates
        assert_eq!(
            compute_target_work_area(m_left, w_left_orig, false, true, 30, false),
            RECT { left: -1920, top: 0, right: 0, bottom: 1080 }
        );
        // When NOT reclaiming bottom (taskbar visible), preserve native bottom taskbar space
        assert_eq!(
            compute_target_work_area(m1, w1_orig, true, false, 30, false),
            RECT { left: 0, top: 30, right: 1920, bottom: 1040 }
        );
        assert_eq!(
            compute_target_work_area(m2, w2_orig, false, false, 30, false),
            RECT { left: 1920, top: 0, right: 3840, bottom: 1040 }
        );
    }

    #[test]
    fn sanitize_captured_work_area_strips_stale_menu_bar_offset_only() {
        let m1 = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        // Stale recovery.json from earlier build had both top=30 (Menu Bar) and bottom=1040 (Taskbar)
        assert_eq!(
            sanitize_captured_work_area(m1, RECT { left: 0, top: 30, right: 1920, bottom: 1040 }),
            RECT { left: 0, top: 0, right: 1920, bottom: 1040 }
        );
        // Genuine top-docked Windows taskbar (bottom == mon.bottom) is preserved intact!
        assert_eq!(
            sanitize_captured_work_area(m1, RECT { left: 0, top: 40, right: 1920, bottom: 1080 }),
            RECT { left: 0, top: 40, right: 1920, bottom: 1080 }
        );
    }

    #[test]
    fn compute_maximized_sync_pos_expands_stuck_windows_preserving_dwm_borders() {
        let target_m2 = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        // Maximized Win32 window stuck at bottom=1040 with 8px invisible borders
        let raw = RECT { left: 1912, top: -8, right: 3848, bottom: 1048 };
        let vis = RECT { left: 1920, top: 0, right: 3840, bottom: 1040 };
        assert_eq!(
            compute_maximized_sync_pos(raw, vis, target_m2),
            Some((1912, -8, 1936, 1096))
        );
        // Already aligned window returns None (no-op)
        let ok_raw = RECT { left: 1912, top: -8, right: 3848, bottom: 1088 };
        let ok_vis = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        assert_eq!(compute_maximized_sync_pos(ok_raw, ok_vis, target_m2), None);
    }

    #[test]
    fn compute_snapped_expand_pos_fixes_win10_aero_snapped_bottom_gap() {
        let orig_wa = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let target_wa = RECT { left: 0, top: 30, right: 1920, bottom: 1080 };
        // Left-half Aero-snapped Electron/Antigravity window stuck at bottom=1040
        let raw = RECT { left: -7, top: 30, right: 967, bottom: 1047 };
        let vis = RECT { left: 0, top: 30, right: 960, bottom: 1040 };
        assert_eq!(
            compute_snapped_expand_pos(raw, vis, orig_wa, target_wa),
            Some((-7, 30, 974, 1057))
        );
        // Normal small floating window must NOT be touched!
        let flt_raw = RECT { left: 100, top: 100, right: 900, bottom: 700 };
        let flt_vis = RECT { left: 107, top: 100, right: 893, bottom: 693 };
        assert_eq!(
            compute_snapped_expand_pos(flt_raw, flt_vis, orig_wa, target_wa),
            None
        );
    }

    #[test]
    fn compute_adjacent_monitor_floating_rect_maps_cleanly_between_monitors() {
        let wa1 = RECT { left: 0, top: 30, right: 1920, bottom: 1080 };
        let wa2 = RECT { left: 1920, top: 30, right: 3840, bottom: 1080 };
        let win = RECT { left: 200, top: 120, right: 1000, bottom: 720 };
        let dst = compute_adjacent_monitor_floating_rect(wa1, wa2, win);
        assert!(dst.left >= wa2.left && dst.right <= wa2.right);
        assert!(dst.top >= wa2.top && dst.bottom <= wa2.bottom);
        assert_eq!(dst.right - dst.left, 800);
        assert_eq!(dst.bottom - dst.top, 600);
    }

    #[test]
    fn autohide_reassert_cooldown_prevents_explorer_feedback_loops() {
        assert!(should_reassert_autohide(0, 500));
        assert!(!should_reassert_autohide(10_000, 10_500));
        assert!(!should_reassert_autohide(10_000, 19_999));
        assert!(should_reassert_autohide(10_000, 20_000));
    }
}
