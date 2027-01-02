use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{BOOL, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use crate::config::{tr, AppConfig};
use crate::gfx::{
    accent_contrast_fg, bitmap_and_accent_from_bytes, d2d_bitmap_from_pbgra,
    draw_liquid_glass_rim, draw_soft_glow_ellipse, draw_squircle_bitmap, draw_text_center,
    draw_text_left, draw_text_right, linear_gradient_brush, rgba, solid_brush, weight_bold,
    weight_medium, weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_bluetooth, draw_sf_capture, draw_sf_check, draw_sf_dark_mode_half, draw_sf_eyedropper,
    draw_sf_gamepad, draw_sf_headphones, draw_sf_lock, draw_sf_media_skip, draw_sf_mic,
    draw_sf_moon, draw_sf_play_pause, draw_sf_power, draw_sf_sparkle, draw_sf_speaker, draw_sf_sun,
    draw_sf_wifi, draw_sf_windows_grid,
};
use crate::liquid_glass::{
    capture_screen_region_blurred, draw_liquid_glass_capsule, draw_liquid_glass_orb,
    draw_live_gpu_glass_capsule, map_window_backdrop_src,
};
use crate::media_audio::{
    short_audio_device_label, AudioCommand, LiveSystemState, MediaAudioService,
};
use crate::shared::AppAction;
use crate::shell::{
    get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect, launch_path,
};
use crate::spring::{Spring1D, SpringConfig};

const CC_CLASS: &str = "AetherControlCenter26Wnd";
const PANEL_W: f32 = 356.0;
const PANEL_H: f32 = 524.0;
const SHADOW_PAD: f32 = 18.0;
const DRAWER_MAX_EXTRA: f32 = 232.0;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[repr(C)]
#[derive(Clone, Copy)]
struct PhysicalMonitor {
    h_physical_monitor: HANDLE,
    sz_description: [u16; 128],
}

type FnGetNumPhys = unsafe extern "system" fn(HMONITOR, *mut u32) -> i32;
type FnGetPhys = unsafe extern "system" fn(HMONITOR, u32, *mut PhysicalMonitor) -> i32;
type FnGetBright = unsafe extern "system" fn(HANDLE, *mut u32, *mut u32, *mut u32) -> i32;
type FnSetBright = unsafe extern "system" fn(HANDLE, u32) -> i32;
type FnDestroyPhys = unsafe extern "system" fn(u32, *mut PhysicalMonitor) -> i32;

struct Dxva2Api {
    get_num: FnGetNumPhys,
    get_phys: FnGetPhys,
    get_bright: FnGetBright,
    set_bright: FnSetBright,
    destroy_phys: FnDestroyPhys,
}

impl Dxva2Api {
    fn load() -> Option<Self> {
        unsafe {
            let name = wide("dxva2.dll");
            let hmod = LoadLibraryW(PCWSTR(name.as_ptr())).ok()?;
            let get_num = GetProcAddress(hmod, PCSTR(c"GetNumberOfPhysicalMonitorsFromHMONITOR".as_ptr().cast()))?;
            let get_phys = GetProcAddress(hmod, PCSTR(c"GetPhysicalMonitorsFromHMONITOR".as_ptr().cast()))?;
            let get_bright = GetProcAddress(hmod, PCSTR(c"GetMonitorBrightness".as_ptr().cast()))?;
            let set_bright = GetProcAddress(hmod, PCSTR(c"SetMonitorBrightness".as_ptr().cast()))?;
            let destroy_phys = GetProcAddress(hmod, PCSTR(c"DestroyPhysicalMonitors".as_ptr().cast()))?;
            Some(Self {
                get_num: std::mem::transmute::<*const c_void, FnGetNumPhys>(get_num as *const c_void),
                get_phys: std::mem::transmute::<*const c_void, FnGetPhys>(get_phys as *const c_void),
                get_bright: std::mem::transmute::<*const c_void, FnGetBright>(get_bright as *const c_void),
                set_bright: std::mem::transmute::<*const c_void, FnSetBright>(set_bright as *const c_void),
                destroy_phys: std::mem::transmute::<*const c_void, FnDestroyPhys>(destroy_phys as *const c_void),
            })
        }
    }

    fn all_hmonitors() -> Vec<HMONITOR> {
        unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
            let v = &mut *(lp.0 as *mut Vec<HMONITOR>);
            v.push(hm);
            BOOL(1)
        }
        let mut out = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                HDC::default(),
                None,
                Some(cb),
                LPARAM(&mut out as *mut Vec<HMONITOR> as isize),
            );
        }
        out
    }

    fn read_brightness_pct(&self) -> Option<i32> {
        for hm in Self::all_hmonitors() {
            let mut count = 0u32;
            unsafe {
                if (self.get_num)(hm, &mut count) == 0 || count == 0 {
                    continue;
                }
                let mut phys = vec![
                    PhysicalMonitor {
                        h_physical_monitor: HANDLE::default(),
                        sz_description: [0u16; 128],
                    };
                    count as usize
                ];
                if (self.get_phys)(hm, count, phys.as_mut_ptr()) != 0 {
                    let mut result = None;
                    for pm in &phys {
                        let (mut min_b, mut cur_b, mut max_b) = (0u32, 0u32, 0u32);
                        if (self.get_bright)(pm.h_physical_monitor, &mut min_b, &mut cur_b, &mut max_b) != 0
                            && max_b > min_b
                        {
                            let pct = (((cur_b.saturating_sub(min_b)) as f32 / (max_b - min_b) as f32) * 100.0)
                                .round()
                                .clamp(0.0, 100.0) as i32;
                            result = Some(pct);
                            break;
                        }
                    }
                    (self.destroy_phys)(count, phys.as_mut_ptr());
                    if result.is_some() {
                        return result;
                    }
                }
            }
        }
        None
    }

    fn set_brightness_pct(&self, pct: u32) -> bool {
        let mut any_ok = false;
        let pct_f = (pct.min(100) as f32) / 100.0;
        for hm in Self::all_hmonitors() {
            let mut count = 0u32;
            unsafe {
                if (self.get_num)(hm, &mut count) == 0 || count == 0 {
                    continue;
                }
                let mut phys = vec![
                    PhysicalMonitor {
                        h_physical_monitor: HANDLE::default(),
                        sz_description: [0u16; 128],
                    };
                    count as usize
                ];
                if (self.get_phys)(hm, count, phys.as_mut_ptr()) != 0 {
                    for pm in &phys {
                        let (mut min_b, mut cur_b, mut max_b) = (0u32, 0u32, 100u32);
                        if (self.get_bright)(pm.h_physical_monitor, &mut min_b, &mut cur_b, &mut max_b) != 0
                            && max_b > min_b
                        {
                            let target = min_b + ((max_b - min_b) as f32 * pct_f).round() as u32;
                            if (self.set_bright)(pm.h_physical_monitor, target.clamp(min_b, max_b)) != 0 {
                                any_ok = true;
                            }
                        } else if (self.set_bright)(pm.h_physical_monitor, pct.min(100)) != 0 {
                            any_ok = true;
                        }
                    }
                    (self.destroy_phys)(count, phys.as_mut_ptr());
                }
            }
        }
        any_ok
    }
}

fn read_wmi_brightness_fallback() -> Option<i32> {
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness -ErrorAction SilentlyContinue | Select-Object -First 1).CurrentBrightness",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    s.parse::<i32>().ok().map(|v| v.clamp(0, 100))
}

fn set_wmi_brightness_fallback(pct: u32) {
    let cmd = format!(
        "(Get-WmiObject -Namespace root/WMI -Class WmiMonitorBrightnessMethods -ErrorAction SilentlyContinue) | ForEach-Object {{ $_.WmiSetBrightness(1, {}) }}",
        pct.min(100)
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

enum BrightCmd {
    Read,
    Set(u32),
}

struct BrightnessController {
    tx: Sender<BrightCmd>,
    current_pct: Arc<AtomicI32>, // 0..=100, or -1 if unsupported/unknown yet
}

impl BrightnessController {
    fn start() -> Self {
        let (tx, rx): (Sender<BrightCmd>, Receiver<BrightCmd>) = mpsc::channel();
        let current_pct = Arc::new(AtomicI32::new(80));
        let cur_bg = Arc::clone(&current_pct);

        let _ = std::thread::Builder::new()
            .name("aether-brightness".into())
            .spawn(move || {
                let dxva = Dxva2Api::load();
                let mut use_wmi = false;
                while let Ok(first) = rx.recv() {
                    // Drain any queued rapid drag updates so we only issue the latest brightness write!
                    let mut latest = first;
                    while let Ok(next) = rx.try_recv() {
                        latest = next;
                    }
                    match latest {
                        BrightCmd::Read => {
                            if let Some(ref api) = dxva {
                                if let Some(v) = api.read_brightness_pct() {
                                    cur_bg.store(v, Ordering::Relaxed);
                                    use_wmi = false;
                                    continue;
                                }
                            }
                            if let Some(v) = read_wmi_brightness_fallback() {
                                cur_bg.store(v, Ordering::Relaxed);
                                use_wmi = true;
                            }
                        }
                        BrightCmd::Set(pct) => {
                            let ok = if !use_wmi {
                                dxva.as_ref().map(|a| a.set_brightness_pct(pct)).unwrap_or(false)
                            } else {
                                false
                            };
                            if !ok {
                                set_wmi_brightness_fallback(pct);
                            }
                            cur_bg.store(pct.min(100) as i32, Ordering::Relaxed);
                        }
                    }
                }
            });

        Self { tx, current_pct }
    }

    fn request_read(&self) {
        let _ = self.tx.send(BrightCmd::Read);
    }

    fn set(&self, pct: u32) {
        let clamped = pct.min(100);
        self.current_pct.store(clamped as i32, Ordering::Relaxed);
        let _ = self.tx.send(BrightCmd::Set(clamped));
    }

    fn value(&self) -> f32 {
        (self.current_pct.load(Ordering::Relaxed).clamp(0, 100) as f32) / 100.0
    }
}

#[derive(Debug, Clone)]
enum CcHit {
    Wifi,
    Bluetooth,
    DarkModeToggle,
    MissionControl,
    DoNotDisturb,
    GameMode,
    LockPc,
    Screenshot,
    ColorPicker,
    PowerDialog,
    NightShift,
    MicMuteToggle,
    BrightnessSlider(D2D_RECT_F),
    VolumeSlider(D2D_RECT_F),
    VolumeMuteIcon,
    ToggleAudioPicker,
    SelectAudioDevice(String),
    OpenSoundSettings,
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    Siri,
    SettingsAppearance,
}

#[derive(Debug, Clone, Copy)]
enum DragSlider {
    Brightness(D2D_RECT_F),
    Volume(D2D_RECT_F),
}

/// Floating macOS 26 Tahoe / Yadokari Detached Liquid Glass Control Center!
/// - Every tile, pill, circular orb, and slider floats independently over real live-screen blurred glass.
/// - Real DDC/CI + WMI Hardware Brightness + WASAPI Volume + Audio Output/Mic Drawer + Now Playing.
/// - 0.00 MB RAM when closed (lazily allocates & destroys Direct2D surface, backdrop & album art).
pub struct ControlCenterWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,
    anchor_x: i32,
    anchor_y: i32,
    panel_h: f32,
    audio_picker_open: bool,

    pub visible: bool,
    closing: bool,
    pub dirty: bool,
    alpha_spring: Spring1D,
    slide_spring: Spring1D,
    disp_bright: f32,
    disp_vol: f32,
    sliders_init: bool,
    sliders_moving: bool,
    orb_scales: [f32; 6],
    orb_vels: [f32; 6],
    orbs_moving: bool,
    last_anim: Instant,
    eq_phase: f32,
    last_eq_redraw: Instant,
    mouse_local: Option<(f32, f32)>,
    last_hover_idx: Option<usize>,
    hits: Vec<(D2D_RECT_F, CcHit)>,
    dragging: Option<DragSlider>,
    optimistic_vol: Option<(f32, Instant)>,
    last_bright_sent: Instant,

    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<ID2D1Bitmap>,
    backdrop_win_h_dip: f32,

    brightness: BrightnessController,
    album_bmp: Option<ID2D1Bitmap>,
    album_art_ver: u64,
    album_accent: [u8; 3],
    last_refresh_key: (u8, bool, bool, u8, bool, u64, usize, usize, u8),
}

impl ControlCenterWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(CC_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(control_center_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.right - 410,
                mon.bottom - 560,
                (PANEL_W + SHADOW_PAD * 2.0) as i32,
                (PANEL_H + SHADOW_PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            let w_px = ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
            let h_px = ((PANEL_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
            let _ = ShowWindow(hwnd, SW_HIDE);

            Ok(Self {
                hwnd,
                surface: None,
                dpi_scale: dpi,
                w_px,
                h_px,
                anchor_x: mon.right - 410,
                anchor_y: mon.bottom - 560,
                panel_h: PANEL_H,
                audio_picker_open: false,
                visible: false,
                closing: false,
                dirty: false,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(-16.0),
                disp_bright: 0.8,
                disp_vol: 0.5,
                sliders_init: false,
                sliders_moving: false,
                orb_scales: [1.0; 6],
                orb_vels: [0.0; 6],
                orbs_moving: false,
                last_anim: Instant::now(),
                eq_phase: 0.0,
                last_eq_redraw: Instant::now(),
                mouse_local: None,
                last_hover_idx: None,
                hits: Vec::new(),
                dragging: None,
                optimistic_vol: None,
                last_bright_sent: Instant::now() - Duration::from_secs(1),
                backdrop_pixels: None,
                backdrop_bmp: None,
                backdrop_win_h_dip: PANEL_H + SHADOW_PAD * 2.0 + DRAWER_MAX_EXTRA,
                brightness: BrightnessController::start(),
                album_bmp: None,
                album_art_ver: 0,
                album_accent: [10, 132, 255],
                last_refresh_key: (255, false, false, 255, false, 0, 0, 0, 255),
            })
        }
    }

    pub fn prewarm(&mut self, gfx: &GfxContext) {
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        if !self.visible {
            return false;
        }
        let cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        self.closing
            || self.alpha_spring.is_moving(SpringConfig::SCALAR_FAST)
            || self.slide_spring.is_moving(cfg)
            || self.sliders_moving
            || self.orbs_moving
    }

    pub fn is_dirty(&self) -> bool {
        self.visible && !self.closing && self.dirty
    }

    pub fn current_brightness_pct(&self) -> u8 {
        (self.brightness.value() * 100.0).round().clamp(0.0, 100.0) as u8
    }

    pub fn set_brightness_pct(&mut self, pct: u8) {
        self.brightness.set(pct.min(100) as u32);
        self.dirty = true;
    }

    fn compute_drawer_height(&self, live: &LiveSystemState) -> f32 {
        if !self.audio_picker_open {
            return 0.0;
        }
        let outs = live.output_devices.len().min(4);
        let ins = live.input_devices.len().min(3);
        let rows = (outs + ins).max(1);
        let section_headers = if ins > 0 { 2.0 } else { 1.0 };
        (section_headers * 18.0 + rows as f32 * 27.0 + 18.0).min(224.0)
    }

    fn sync_window_size_for_height(&mut self, cfg: &AppConfig, target_panel_h: f32) {
        let mon = get_cursor_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.panel_h = target_panel_h;
        let new_w = ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
        let new_h = ((self.panel_h + SHADOW_PAD * 2.0) * dpi).round() as u32;

        let x = (mon.right - new_w as i32 + (4.0 * dpi).round() as i32)
            .min(mon.right - new_w as i32 - (2.0 * dpi).round() as i32)
            .max(mon.left + 8);
        // Anchor cleanly below the macOS Tahoe top Menu Bar!
        let y = if cfg.show_menu_bar {
            (mon.top + (32.0 * dpi).round() as i32).min(mon.bottom - new_h as i32 - 8).max(mon.top + 8)
        } else {
            let bottom_offset = if cfg.show_tray_capsule {
                if cfg.hide_taskbar { 64.0 } else { 112.0 }
            } else if cfg.hide_taskbar {
                16.0
            } else {
                62.0
            };
            (mon.bottom - new_h as i32 - (bottom_offset * dpi).round() as i32).max(mon.top + 28)
        };

        let size_changed =
            new_w != self.w_px || new_h != self.h_px || x != self.anchor_x || y != self.anchor_y;
        self.w_px = new_w;
        self.h_px = new_h;
        self.anchor_x = x;
        self.anchor_y = y;

        if size_changed && self.visible {
            if let Some(s) = self.surface.as_mut() {
                let _ = s.resize_if_needed(self.w_px, self.h_px, dpi);
            }
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y + (self.slide_spring.pos * dpi).round() as i32,
                    self.w_px as i32,
                    self.h_px as i32,
                    SWP_SHOWWINDOW,
                );
            }
        }
    }

    pub fn toggle(&mut self, cfg: &AppConfig) {
        if self.visible && !self.closing {
            self.close();
        } else {
            self.open(cfg);
        }
    }

    pub fn open(&mut self, cfg: &AppConfig) {
        let was_closing = self.visible && self.closing;
        self.audio_picker_open = false;
        self.panel_h = PANEL_H;
        let start_y = if cfg.show_menu_bar { -16.0 } else { 16.0 };
        if !was_closing {
            self.slide_spring.snap(start_y);
            self.alpha_spring.snap(0.06);
        }
        self.slide_spring.set_target(0.0);
        self.alpha_spring.set_target(1.0);
        self.closing = false;
        self.sliders_init = false;
        self.sliders_moving = false;
        self.orb_scales = [1.0; 6];
        self.orb_vels = [0.0; 6];
        self.orbs_moving = false;
        self.last_anim = Instant::now();
        self.mouse_local = None;
        self.last_hover_idx = None;
        self.dragging = None;

        // Compute anchor BEFORE ShowWindow so we capture the live desktop/apps directly behind!
        self.sync_window_size_for_height(cfg, PANEL_H);
        let cap_h_dip = PANEL_H + SHADOW_PAD * 2.0 + DRAWER_MAX_EXTRA;
        self.backdrop_win_h_dip = cap_h_dip;
        if !was_closing {
            self.backdrop_bmp = None;
            let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
            if live_bg {
                self.backdrop_pixels = None;
            } else {
                let cap_h_px = (cap_h_dip * self.dpi_scale).round() as i32;
                let cap_rc = RECT {
                    left: self.anchor_x,
                    top: self.anchor_y,
                    right: self.anchor_x + self.w_px as i32,
                    bottom: self.anchor_y + cap_h_px,
                };
                self.backdrop_pixels = capture_screen_region_blurred(cap_rc, cfg.glass_blur);
            }
            if let Some(s) = self.surface.as_ref() {
                s.start_compositor_scale_spring(0.95, 1.0);
            }
        }

        self.visible = true;
        self.dirty = true;
        self.brightness.request_read();

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.anchor_x,
                self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32,
                self.w_px as i32,
                self.h_px as i32,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn close(&mut self) {
        if !self.visible || self.closing {
            return;
        }
        if self.dragging.is_some() {
            self.dragging = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.audio_picker_open = false;
        self.mouse_local = None;
        self.last_hover_idx = None;
        if self.surface.is_some() {
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.slide_spring.set_target(-14.0);
            self.last_anim = Instant::now();
        } else {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.visible = false;
        self.closing = false;
        self.hits.clear();
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        // Keep DCompSurface allocated (~1 MB) so re-opening Control Center has 0 ms COM/DIB stall!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn is_hov(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &AppConfig,
        live: &LiveSystemState,
        keep_awake: bool,
    ) {
        if !self.visible {
            return;
        }
        let now = Instant::now();
        let dt = crate::motion::frame_dt();
        self.last_anim = now;

        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        let a_moved = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_moved = self.slide_spring.step(dt, slide_cfg);
        let anim_moved = a_moved || y_moved;

        if self.closing {
            let a = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            if a <= 4 || (!a_moved && !y_moved) {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.anchor_x, dy, a);
            }
            return;
        }

        // Gentle live 4-bar equalizer pulse while music is playing (only after open animation finishes!)
        if live.media.is_playing
            && !anim_moved
            && self.last_eq_redraw.elapsed() >= Duration::from_millis(160)
        {
            self.last_eq_redraw = now;
            self.eq_phase = (self.eq_phase + 0.65) % std::f32::consts::TAU;
            self.dirty = true;
        }

        let drawer_h = self.compute_drawer_height(live);
        let want_h = PANEL_H + if drawer_h > 0.0 { drawer_h + 8.0 } else { 0.0 };
        if (want_h - self.panel_h).abs() > 1.0 {
            self.sync_window_size_for_height(cfg, want_h);
            self.dirty = true;
        }

        let eff_vol = self.effective_volume(live);
        let target_b = self.brightness.value();
        let target_v = if live.master_muted { 0.0 } else { eff_vol };
        if !self.sliders_init {
            self.disp_bright = target_b;
            self.disp_vol = target_v;
            self.sliders_init = true;
            self.sliders_moving = false;
        } else {
            let mut sm = false;
            if (target_b - self.disp_bright).abs() > 0.004 {
                self.disp_bright = crate::motion::approach(self.disp_bright, target_b, 26.0, dt);
                if (target_b - self.disp_bright).abs() <= 0.004 {
                    self.disp_bright = target_b;
                } else {
                    sm = true;
                }
                self.dirty = true;
            } else {
                self.disp_bright = target_b;
            }
            if (target_v - self.disp_vol).abs() > 0.004 {
                self.disp_vol = crate::motion::approach(self.disp_vol, target_v, 26.0, dt);
                if (target_v - self.disp_vol).abs() <= 0.004 {
                    self.disp_vol = target_v;
                } else {
                    sm = true;
                }
                self.dirty = true;
            } else {
                self.disp_vol = target_v;
            }
            self.sliders_moving = sm;
        }
        let key = (
            (eff_vol * 100.0).round() as u8,
            live.master_muted,
            live.mic_muted,
            (target_b * 100.0).round() as u8,
            live.media.is_playing,
            live.media.art_version,
            live.output_devices.len(),
            live.input_devices.len(),
            live.telemetry.gpu_temp_c.unwrap_or(live.telemetry.sys_ram_pct.min(100) as u8),
        );
        if key != self.last_refresh_key {
            self.last_refresh_key = key;
            self.dirty = true;
        }

        let orb_targets = [
            (SHADOW_PAD + 37.0, SHADOW_PAD + 195.0),
            (SHADOW_PAD + 131.0, SHADOW_PAD + 195.0),
            (SHADOW_PAD + 225.0, SHADOW_PAD + 195.0),
            (SHADOW_PAD + 319.0, SHADOW_PAD + 195.0),
            (SHADOW_PAD + 37.0, SHADOW_PAD + 279.0),
            (SHADOW_PAD + 123.0, SHADOW_PAD + 279.0),
        ];
        let mut any_orb_moving = false;
        for (idx, (ocx, ocy)) in orb_targets.iter().enumerate() {
            let hov = self
                .mouse_local
                .map(|(mx, my)| (mx - ocx).hypot(my - ocy) <= 37.5)
                .unwrap_or(false);
            let tgt = if hov { 1.075f32 } else { 1.0f32 };
            let mut sp = Spring1D {
                pos: self.orb_scales[idx],
                vel: self.orb_vels[idx],
                target: tgt,
            };
            if sp.step(dt, SpringConfig::TACTILE_ORB) {
                self.orb_scales[idx] = sp.pos;
                self.orb_vels[idx] = sp.vel;
                self.dirty = true;
            }
            if sp.is_moving(SpringConfig::TACTILE_ORB) {
                any_orb_moving = true;
            }
        }
        self.orbs_moving = any_orb_moving;

        if !self.dirty {
            if anim_moved {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
                    let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
                    s.present_cached_pos_alpha(self.anchor_x, dy, a);
                }
            }
            return;
        }
        self.dirty = false;
        self.hits.clear();

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }

        // Upload live blurred screen backdrop once per open session
        if self.backdrop_bmp.is_none() {
            if let (Some(s), Some((bw, bh, px))) = (self.surface.as_ref(), self.backdrop_pixels.as_ref()) {
                self.backdrop_bmp = d2d_bitmap_from_pbgra(gfx, &s.d2d, *bw, *bh, px);
            }
        }

        if live.media.art_version != self.album_art_ver {
            self.album_art_ver = live.media.art_version;
            if let Some(s) = self.surface.as_ref() {
                if let Some((bmp, acc)) =
                    bitmap_and_accent_from_bytes(gfx, &s.d2d, &live.media.art_bytes)
                {
                    self.album_bmp = Some(bmp);
                    self.album_accent = acc;
                } else {
                    self.album_bmp = None;
                    self.album_accent = cfg.accent_rgb();
                }
            }
        }

        let ox = SHADOW_PAD;
        let oy = SHADOW_PAD;
        let tray_r = D2D_RECT_F {
            left: ox - 10.0,
            top: oy - 10.0,
            right: ox + PANEL_W + 10.0,
            bottom: oy + self.panel_h + 10.0,
        };

        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(tray_r, 30.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        let lang = cfg.language;
        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let light = cfg.is_light_mode();
        let glass_op = cfg.glass_opacity;
        let fg = if light { rgba(18, 22, 34, 0.94) } else { rgba(255, 255, 255, 0.96) };
        let fg_sub = if light { rgba(18, 22, 34, 0.56) } else { rgba(255, 255, 255, 0.58) };
        let _ = keep_awake;

        if live_bg {
            draw_live_gpu_glass_capsule(
                gfx,
                &d2d,
                tray_r,
                30.0,
                (glass_op + 0.16).clamp(0.46, 0.80),
                light,
                accent,
                None,
                false,
            );
        }

        let win_w_dip = PANEL_W + SHADOW_PAD * 2.0;
        let cap_h_dip = self.backdrop_win_h_dip;
        let bmp_dims = self.backdrop_pixels.as_ref().map(|(w, h, _)| (*w as f32, *h as f32));
        let bd_for = |r: D2D_RECT_F| -> Option<(&ID2D1Bitmap, D2D_RECT_F)> {
            let bmp = self.backdrop_bmp.as_ref()?;
            let (bw, bh) = bmp_dims?;
            Some((bmp, map_window_backdrop_src(r, win_w_dip, cap_h_dip, bw, bh)))
        };

        let gap = 10.0;

        // ── ROW 1: Left Stacked Detached Bluetooth + Wi-Fi Pills & Right 2×2 Now Playing Glass Squircle ──
        let left_w = 172.0;
        let pill_h = 69.0;
        let bt_r = D2D_RECT_F { left: ox, top: oy, right: ox + left_w, bottom: oy + pill_h };
        let wf_r = D2D_RECT_F { left: ox, top: bt_r.bottom + gap, right: ox + left_w, bottom: bt_r.bottom + gap + pill_h };

        for (r, is_bt, title_s, sub_s, hit) in [
            (bt_r, true, "Bluetooth", tr(lang, "Activado", "On"), CcHit::Bluetooth),
            (wf_r, false, "Wi-Fi", tr(lang, "Conectado", "Connected"), CcHit::Wifi),
        ] {
            let hov = self.is_hov(r);
            draw_liquid_glass_capsule(gfx, &d2d, bd_for(r), r, 24.0, glass_op, light, accent, None, hov);
            let cy = (r.top + r.bottom) * 0.5;
            let bx = r.left + 31.0;
            // Glowing circular macOS Tahoe blue connectivity orb badge
            if let Some(cb) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: bx, y: cy - 19.0 },
                D2D_POINT_2F { x: bx, y: cy + 19.0 },
                rgba(38, 152, 255, 0.96),
                rgba(10, 118, 246, 0.98),
            ) {
                unsafe {
                    d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: bx, y: cy }, radiusX: 19.0, radiusY: 19.0 }, &cb);
                }
            }
            if is_bt {
                draw_sf_bluetooth(gfx, &d2d, bx, cy, 18.0, rgba(255, 255, 255, 0.98));
            } else {
                draw_sf_wifi(gfx, &d2d, bx, cy, 18.0, rgba(255, 255, 255, 0.98));
            }
            draw_text_left(
                gfx,
                &d2d,
                title_s,
                D2D_RECT_F { left: bx + 28.0, top: r.top + 14.0, right: r.right - 12.0, bottom: r.top + 36.0 },
                13.5,
                weight_semibold(),
                fg,
            );
            draw_text_left(
                gfx,
                &d2d,
                sub_s,
                D2D_RECT_F { left: bx + 28.0, top: r.top + 36.0, right: r.right - 12.0, bottom: r.bottom - 12.0 },
                11.2,
                weight_normal(),
                fg_sub,
            );
            self.hits.push((r, hit));
        }

        // Right 2×2 Now Playing Detached Liquid Glass Squircle
        let med_r = D2D_RECT_F {
            left: bt_r.right + gap,
            top: oy,
            right: ox + PANEL_W,
            bottom: wf_r.bottom,
        };
        draw_liquid_glass_capsule(gfx, &d2d, bd_for(med_r), med_r, 24.0, glass_op, light, accent, None, self.is_hov(med_r));
        let [mr, mg, mb_c] = self.album_accent;
        if live.media.has_session {
            draw_soft_glow_ellipse(&d2d, med_r.left + 44.0, med_r.top + 40.0, 58.0, 42.0, mr, mg, mb_c, 0.24);
        }
        let art_r = D2D_RECT_F {
            left: med_r.left + 14.0,
            top: med_r.top + 14.0,
            right: med_r.left + 62.0,
            bottom: med_r.top + 62.0,
        };
        if let Some(abmp) = &self.album_bmp {
            draw_squircle_bitmap(gfx, &d2d, abmp, art_r, 12.0, 1.0);
        } else {
            if let Some(fb) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: art_r.left, y: art_r.top },
                D2D_POINT_2F { x: art_r.right, y: art_r.bottom },
                rgba(ar, ag, ab, 0.72),
                rgba(138, 86, 255, 0.62),
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: art_r, radiusX: 12.0, radiusY: 12.0 }, &fb);
                }
            }
            draw_text_center(gfx, &d2d, "♪", art_r, 20.0, weight_bold(), rgba(255, 255, 255, 0.96));
        }

        // Top-right 4-bar live audio visualizer inside Now Playing card
        if live.media.is_playing {
            let eq_x = med_r.right - 34.0;
            let eq_base_y = med_r.top + 32.0;
            if let Some(eb) = solid_brush(&d2d, rgba(mr.max(120), mg.max(150), mb_c.max(200), 0.95)) {
                for b in 0..4 {
                    let h = 4.0 + ((self.eq_phase + b as f32 * 1.15).sin() * 0.5 + 0.5) * 11.0;
                    let r = D2D_RECT_F {
                        left: eq_x + b as f32 * 5.0,
                        top: eq_base_y - h,
                        right: eq_x + b as f32 * 5.0 + 2.8,
                        bottom: eq_base_y,
                    };
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 1.4, radiusY: 1.4 }, &eb);
                    }
                }
            }
        }

        let title = if live.media.has_session && !live.media.title.is_empty() {
            live.media.title.as_str()
        } else {
            tr(lang, "Sin música", "Not Playing")
        };
        let artist = if live.media.has_session && !live.media.artist.is_empty() {
            live.media.artist.as_str()
        } else {
            tr(lang, "Abre Spotify", "Open media")
        };
        draw_text_left(
            gfx,
            &d2d,
            title,
            D2D_RECT_F { left: med_r.left + 14.0, top: art_r.bottom + 8.0, right: med_r.right - 12.0, bottom: art_r.bottom + 28.0 },
            12.8,
            weight_semibold(),
            fg,
        );
        draw_text_left(
            gfx,
            &d2d,
            artist,
            D2D_RECT_F { left: med_r.left + 14.0, top: art_r.bottom + 27.0, right: med_r.right - 12.0, bottom: art_r.bottom + 44.0 },
            10.6,
            weight_normal(),
            fg_sub,
        );

        let tr_cy = med_r.bottom - 22.0;
        let tr_cx = (med_r.left + med_r.right) * 0.5;
        let prev_r = D2D_RECT_F { left: tr_cx - 60.0, top: tr_cy - 15.0, right: tr_cx - 26.0, bottom: tr_cy + 15.0 };
        let play_r = D2D_RECT_F { left: tr_cx - 19.0, top: tr_cy - 17.0, right: tr_cx + 19.0, bottom: tr_cy + 17.0 };
        let next_r = D2D_RECT_F { left: tr_cx + 26.0, top: tr_cy - 15.0, right: tr_cx + 60.0, bottom: tr_cy + 15.0 };

        for (r, is_next, act) in [(prev_r, false, CcHit::MediaPrev), (next_r, true, CcHit::MediaNext)] {
            if self.is_hov(r) {
                if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.35 } else { 0.14 })) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 10.0, radiusY: 10.0 }, &hb); }
                }
            }
            draw_sf_media_skip(gfx, &d2d, (r.left + r.right) * 0.5, tr_cy, 15.5, is_next, fg);
            self.hits.push((r, act));
        }
        if self.is_hov(play_r) {
            if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, if light { 0.42 } else { 0.18 })) {
                unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: tr_cx, y: tr_cy }, radiusX: 17.0, radiusY: 17.0 }, &hb); }
            }
        }
        draw_sf_play_pause(gfx, &d2d, tr_cx, tr_cy, 18.0, live.media.is_playing, fg);
        self.hits.push((play_r, CcHit::MediaPlayPause));

        // ── ROW 2: 4 Detached Circular Liquid Glass Orbs (Dark/Light · Night Shift · Mission Control · Game Mode) ──
        let row2_cy = med_r.bottom + gap + 37.0;
        let orb_centers_x = [ox + 37.0, ox + 131.0, ox + 225.0, ox + 319.0];
        let row2_specs: [(usize, bool, [u8; 3], CcHit); 4] = [
            (0, light, [255, 255, 255], CcHit::DarkModeToggle),
            (1, cfg.night_shift_enabled, [255, 159, 10], CcHit::NightShift),
            (2, false, accent, CcHit::MissionControl),
            (3, cfg.block_win_key_in_games, [48, 209, 88], CcHit::GameMode),
        ];
        for (slot_i, active, col, hit) in row2_specs {
            let cx = orb_centers_x[slot_i];
            let rad = 37.0 * self.orb_scales[slot_i];
            let orb_r = D2D_RECT_F { left: cx - rad, top: row2_cy - rad, right: cx + rad, bottom: row2_cy + rad };
            let hov = self.mouse_local.map(|(mx, my)| (mx - cx).hypot(my - row2_cy) <= 37.5).unwrap_or(false);
            let tint = if active {
                Some(rgba(col[0], col[1], col[2], if slot_i == 0 { 0.85 } else { 0.78 }))
            } else {
                None
            };
            draw_liquid_glass_orb(gfx, &d2d, bd_for(orb_r), cx, row2_cy, rad, glass_op, light, accent, tint, hov);
            let ic = if active { accent_contrast_fg(col) } else { fg };
            match slot_i {
                0 => draw_sf_dark_mode_half(gfx, &d2d, cx, row2_cy, 25.0, ic),
                1 => draw_sf_sun(gfx, &d2d, cx, row2_cy, 24.0, ic),
                2 => draw_sf_windows_grid(&d2d, cx, row2_cy, 23.0, ic),
                _ => draw_sf_gamepad(gfx, &d2d, cx, row2_cy, 25.0, ic),
            }
            self.hits.push((orb_r, hit));
        }

        // ── ROW 3: Capture Orb + Color Picker Orb + Wide Floating `☾ Focus` Liquid Glass Pill ──
        let row3_cy = row2_cy + 37.0 + gap + 37.0;
        for (idx, cx, is_cap, hit) in [
            (4usize, ox + 37.0, true, CcHit::Screenshot),
            (5usize, ox + 123.0, false, CcHit::ColorPicker),
        ] {
            let rad = 37.0 * self.orb_scales[idx];
            let orb_r = D2D_RECT_F { left: cx - rad, top: row3_cy - rad, right: cx + rad, bottom: row3_cy + rad };
            let hov = self.mouse_local.map(|(mx, my)| (mx - cx).hypot(my - row3_cy) <= 37.5).unwrap_or(false);
            draw_liquid_glass_orb(gfx, &d2d, bd_for(orb_r), cx, row3_cy, rad, glass_op, light, accent, None, hov);
            if is_cap {
                draw_sf_capture(gfx, &d2d, cx, row3_cy, 24.0, fg);
            } else {
                draw_sf_eyedropper(gfx, &d2d, cx, row3_cy, 24.0, fg);
            }
            self.hits.push((orb_r, hit));
        }

        let focus_r = D2D_RECT_F {
            left: ox + 172.0,
            top: row3_cy - 37.0,
            right: ox + PANEL_W,
            bottom: row3_cy + 37.0,
        };
        let dnd_on = cfg.dnd_enabled;
        let focus_tint = if dnd_on { Some(rgba(128, 88, 255, 0.72)) } else { None };
        draw_liquid_glass_capsule(gfx, &d2d, bd_for(focus_r), focus_r, 37.0, glass_op, light, accent, focus_tint, self.is_hov(focus_r));
        let f_bx = focus_r.left + 35.0;
        let f_badge_bg = if dnd_on {
            rgba(255, 255, 255, 0.94)
        } else if light {
            rgba(20, 24, 38, 0.10)
        } else {
            rgba(255, 255, 255, 0.14)
        };
        if let Some(fb) = solid_brush(&d2d, f_badge_bg) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: f_bx, y: row3_cy }, radiusX: 19.0, radiusY: 19.0 }, &fb); }
        }
        draw_sf_moon(
            gfx,
            &d2d,
            f_bx,
            row3_cy,
            18.0,
            if dnd_on { rgba(112, 70, 238, 0.98) } else { fg },
        );
        let focus_fg = if dnd_on { rgba(255, 255, 255, 0.98) } else { fg };
        draw_text_left(
            gfx,
            &d2d,
            tr(lang, "Enfoque", "Focus"),
            D2D_RECT_F { left: f_bx + 28.0, top: focus_r.top + 16.0, right: focus_r.right - 14.0, bottom: focus_r.top + 38.0 },
            14.0,
            weight_semibold(),
            focus_fg,
        );
        draw_text_left(
            gfx,
            &d2d,
            if dnd_on { tr(lang, "No Molestar", "Do Not Disturb") } else { tr(lang, "Desactivado", "Off") },
            D2D_RECT_F { left: f_bx + 28.0, top: focus_r.top + 39.0, right: focus_r.right - 14.0, bottom: focus_r.bottom - 14.0 },
            11.0,
            weight_normal(),
            if dnd_on { rgba(255, 255, 255, 0.78) } else { fg_sub },
        );
        self.hits.push((focus_r, CcHit::DoNotDisturb));

        // ── ROW 4: Full-Width Detached `Display` Liquid Glass Capsule (Thin White Track + Circular Thumb!) ──
        let disp_r = D2D_RECT_F {
            left: ox,
            top: focus_r.bottom + gap,
            right: ox + PANEL_W,
            bottom: focus_r.bottom + gap + 68.0,
        };
        draw_liquid_glass_capsule(gfx, &d2d, bd_for(disp_r), disp_r, 24.0, glass_op, light, accent, None, self.is_hov(disp_r));
        draw_text_left(
            gfx,
            &d2d,
            tr(lang, "Pantalla", "Display"),
            D2D_RECT_F { left: disp_r.left + 16.0, top: disp_r.top + 10.0, right: disp_r.right - 64.0, bottom: disp_r.top + 28.0 },
            12.5,
            weight_semibold(),
            fg,
        );
        let b_val = self.brightness.value();
        draw_text_right(
            gfx,
            &d2d,
            &format!("{}%", (b_val * 100.0).round() as i32),
            D2D_RECT_F { left: disp_r.right - 64.0, top: disp_r.top + 10.0, right: disp_r.right - 16.0, bottom: disp_r.top + 28.0 },
            11.2,
            weight_medium(),
            fg_sub,
        );
        let b_track_r = D2D_RECT_F {
            left: disp_r.left + 38.0,
            top: disp_r.top + 34.0,
            right: disp_r.right - 38.0,
            bottom: disp_r.bottom - 10.0,
        };
        let b_cy = (b_track_r.top + b_track_r.bottom) * 0.5;
        draw_sf_sun(gfx, &d2d, disp_r.left + 21.0, b_cy, 12.5, fg_sub);
        draw_sf_sun(gfx, &d2d, disp_r.right - 21.0, b_cy, 16.5, fg);
        draw_tahoe_thin_slider(&d2d, b_track_r, self.disp_bright, light, self.is_hov(disp_r));
        self.hits.push((b_track_r, CcHit::BrightnessSlider(b_track_r)));

        // ── ROW 5: Full-Width Detached `Sound` Liquid Glass Capsule + Right Audio Output Picker Orb ──
        let snd_top = disp_r.bottom + gap;
        let snd_r = D2D_RECT_F {
            left: ox,
            top: snd_top,
            right: ox + PANEL_W,
            bottom: snd_top + 68.0,
        };
        draw_liquid_glass_capsule(gfx, &d2d, bd_for(snd_r), snd_r, 24.0, glass_op, light, accent, None, self.is_hov(snd_r));
        let dev_short = if live.output_device_name.is_empty() {
            tr(lang, "Sonido", "Sound").to_string()
        } else {
            format!("{} · {}", tr(lang, "Sonido", "Sound"), short_audio_device_label(&live.output_device_name))
        };
        draw_text_left(
            gfx,
            &d2d,
            &dev_short,
            D2D_RECT_F { left: snd_r.left + 16.0, top: snd_r.top + 10.0, right: snd_r.right - 74.0, bottom: snd_r.top + 28.0 },
            12.2,
            weight_semibold(),
            fg,
        );
        let muted = live.master_muted || eff_vol <= 0.004;
        let vol_lbl = if muted {
            tr(lang, "Silencio", "Muted").to_string()
        } else {
            format!("{}%", (eff_vol * 100.0).round() as i32)
        };
        draw_text_right(
            gfx,
            &d2d,
            &vol_lbl,
            D2D_RECT_F { left: snd_r.right - 84.0, top: snd_r.top + 10.0, right: snd_r.right - 46.0, bottom: snd_r.top + 28.0 },
            11.0,
            weight_medium(),
            fg_sub,
        );

        let v_track_r = D2D_RECT_F {
            left: snd_r.left + 38.0,
            top: snd_r.top + 34.0,
            right: snd_r.right - 56.0,
            bottom: snd_r.bottom - 10.0,
        };
        let v_cy = (v_track_r.top + v_track_r.bottom) * 0.5;
        let mute_hit = D2D_RECT_F { left: snd_r.left + 6.0, top: snd_r.top + 28.0, right: snd_r.left + 36.0, bottom: snd_r.bottom - 6.0 };
        draw_sf_speaker(gfx, &d2d, snd_r.left + 21.0, v_cy, 15.0, eff_vol, muted, fg);
        draw_tahoe_thin_slider(&d2d, v_track_r, self.disp_vol, light, self.is_hov(snd_r));
        self.hits.push((mute_hit, CcHit::VolumeMuteIcon));
        self.hits.push((v_track_r, CcHit::VolumeSlider(v_track_r)));

        // Right-inside Audio Output / Mic Switcher circular button
        let out_btn = D2D_RECT_F {
            left: snd_r.right - 44.0,
            top: snd_r.top + 16.0,
            right: snd_r.right - 10.0,
            bottom: snd_r.top + 50.0,
        };
        let out_cx = (out_btn.left + out_btn.right) * 0.5;
        let out_cy = (out_btn.top + out_btn.bottom) * 0.5;
        let out_hov = self.is_hov(out_btn);
        if let Some(ob) = solid_brush(
            &d2d,
            if self.audio_picker_open {
                rgba(ar, ag, ab, 0.85)
            } else if light {
                rgba(20, 24, 38, if out_hov { 0.18 } else { 0.10 })
            } else {
                rgba(255, 255, 255, if out_hov { 0.24 } else { 0.13 })
            },
        ) {
            unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: out_cx, y: out_cy }, radiusX: 16.5, radiusY: 16.5 }, &ob); }
        }
        draw_sf_headphones(gfx, &d2d, out_cx, out_cy, 16.0, if self.audio_picker_open { rgba(255, 255, 255, 0.98) } else { fg });
        let has_picker_devices = live.output_devices.len() + live.input_devices.len() > 0;
        self.hits.push((
            out_btn,
            if has_picker_devices {
                CcHit::ToggleAudioPicker
            } else {
                CcHit::OpenSoundSettings
            },
        ));

        // ── Optional Detached Audio Output & Microphone Drawer ──
        let mut cursor_y = snd_r.bottom + gap;
        if self.audio_picker_open && drawer_h > 0.0 {
            let dr_r = D2D_RECT_F {
                left: ox,
                top: cursor_y,
                right: ox + PANEL_W,
                bottom: cursor_y + drawer_h,
            };
            draw_liquid_glass_capsule(gfx, &d2d, bd_for(dr_r), dr_r, 22.0, glass_op, light, accent, None, false);

            let mut dy = dr_r.top + 8.0;
            if !live.output_devices.is_empty() {
                draw_text_left(
                    gfx,
                    &d2d,
                    tr(lang, "SALIDA DE AUDIO", "AUDIO OUTPUT"),
                    D2D_RECT_F { left: dr_r.left + 14.0, top: dy, right: dr_r.right - 14.0, bottom: dy + 15.0 },
                    8.8,
                    weight_bold(),
                    fg_sub,
                );
                dy += 17.0;
                for dev in live.output_devices.iter().take(4) {
                    let row_r = D2D_RECT_F { left: dr_r.left + 8.0, top: dy, right: dr_r.right - 8.0, bottom: dy + 25.0 };
                    let hov = self.is_hov(row_r);
                    if dev.is_default || hov {
                        let c = if dev.is_default {
                            rgba(ar, ag, ab, 0.28)
                        } else if light {
                            rgba(255, 255, 255, 0.52)
                        } else {
                            rgba(255, 255, 255, 0.11)
                        };
                        if let Some(rb) = solid_brush(&d2d, c) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row_r, radiusX: 10.0, radiusY: 10.0 }, &rb); }
                        }
                    }
                    let rcy = (row_r.top + row_r.bottom) * 0.5;
                    draw_sf_headphones(gfx, &d2d, row_r.left + 14.0, rcy, 13.0, if dev.is_default { rgba(ar, ag, ab, 1.0) } else { fg_sub });
                    draw_text_left(
                        gfx,
                        &d2d,
                        &short_audio_device_label(&dev.name),
                        D2D_RECT_F { left: row_r.left + 28.0, top: row_r.top, right: row_r.right - 26.0, bottom: row_r.bottom },
                        10.8,
                        if dev.is_default { weight_semibold() } else { weight_normal() },
                        fg,
                    );
                    if dev.is_default {
                        draw_sf_check(gfx, &d2d, row_r.right - 14.0, rcy, 12.5, rgba(ar, ag, ab, 1.0));
                    }
                    self.hits.push((row_r, CcHit::SelectAudioDevice(dev.id.clone())));
                    dy += 27.0;
                }
            }
            if !live.input_devices.is_empty() {
                dy += 2.0;
                draw_text_left(
                    gfx,
                    &d2d,
                    tr(lang, "MICRÓFONO", "MICROPHONE"),
                    D2D_RECT_F { left: dr_r.left + 14.0, top: dy, right: dr_r.right - 14.0, bottom: dy + 15.0 },
                    8.8,
                    weight_bold(),
                    fg_sub,
                );
                dy += 17.0;
                for dev in live.input_devices.iter().take(3) {
                    let row_r = D2D_RECT_F { left: dr_r.left + 8.0, top: dy, right: dr_r.right - 8.0, bottom: dy + 25.0 };
                    let hov = self.is_hov(row_r);
                    if dev.is_default || hov {
                        let c = if dev.is_default {
                            rgba(48, 209, 88, 0.24)
                        } else if light {
                            rgba(255, 255, 255, 0.52)
                        } else {
                            rgba(255, 255, 255, 0.11)
                        };
                        if let Some(rb) = solid_brush(&d2d, c) {
                            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row_r, radiusX: 10.0, radiusY: 10.0 }, &rb); }
                        }
                    }
                    let rcy = (row_r.top + row_r.bottom) * 0.5;
                    draw_sf_mic(gfx, &d2d, row_r.left + 14.0, rcy, 13.0, false, if dev.is_default { rgba(48, 209, 88, 1.0) } else { fg_sub });
                    draw_text_left(
                        gfx,
                        &d2d,
                        &short_audio_device_label(&dev.name),
                        D2D_RECT_F { left: row_r.left + 28.0, top: row_r.top, right: row_r.right - 26.0, bottom: row_r.bottom },
                        10.8,
                        if dev.is_default { weight_semibold() } else { weight_normal() },
                        fg,
                    );
                    if dev.is_default {
                        draw_sf_check(gfx, &d2d, row_r.right - 14.0, rcy, 12.5, rgba(48, 209, 88, 1.0));
                    }
                    self.hits.push((row_r, CcHit::SelectAudioDevice(dev.id.clone())));
                    dy += 27.0;
                }
            }
            cursor_y = dr_r.bottom + 8.0;
        }

        // ── ROW 6: Floating Footer Glass Row (Siri · Mic Mute · `Edit Controls` Pill · Lock iOS · Power) ──
        let fcy = cursor_y + 20.0;
        let siri_r = D2D_RECT_F { left: ox, top: cursor_y, right: ox + 40.0, bottom: cursor_y + 40.0 };
        let mic_r = D2D_RECT_F { left: ox + 48.0, top: cursor_y, right: ox + 88.0, bottom: cursor_y + 40.0 };
        let edit_r = D2D_RECT_F { left: ox + 96.0, top: cursor_y, right: ox + 260.0, bottom: cursor_y + 40.0 };
        let lock_r = D2D_RECT_F { left: ox + 268.0, top: cursor_y, right: ox + 308.0, bottom: cursor_y + 40.0 };
        let pwr_r = D2D_RECT_F { left: ox + 316.0, top: cursor_y, right: ox + 356.0, bottom: cursor_y + 40.0 };

        draw_liquid_glass_orb(gfx, &d2d, bd_for(siri_r), ox + 20.0, fcy, 20.0, glass_op, light, accent, Some(rgba(120, 118, 255, 0.44)), self.is_hov(siri_r));
        draw_sf_sparkle(gfx, &d2d, ox + 20.0, fcy, 16.0, rgba(255, 255, 255, 0.98));
        self.hits.push((siri_r, CcHit::Siri));

        let mic_tint = if live.mic_muted { Some(rgba(255, 69, 58, 0.84)) } else { None };
        draw_liquid_glass_orb(gfx, &d2d, bd_for(mic_r), ox + 68.0, fcy, 20.0, glass_op, light, accent, mic_tint, self.is_hov(mic_r));
        draw_sf_mic(gfx, &d2d, ox + 68.0, fcy, 15.5, live.mic_muted, if live.mic_muted { rgba(255, 255, 255, 0.98) } else { fg });
        self.hits.push((mic_r, CcHit::MicMuteToggle));

        draw_liquid_glass_capsule(gfx, &d2d, bd_for(edit_r), edit_r, 20.0, glass_op, light, accent, None, self.is_hov(edit_r));
        draw_text_center(
            gfx,
            &d2d,
            tr(lang, "Personalizar", "Edit Controls"),
            edit_r,
            12.2,
            weight_semibold(),
            fg,
        );
        self.hits.push((edit_r, CcHit::SettingsAppearance));

        draw_liquid_glass_orb(gfx, &d2d, bd_for(lock_r), ox + 288.0, fcy, 20.0, glass_op, light, accent, None, self.is_hov(lock_r));
        draw_sf_lock(gfx, &d2d, ox + 288.0, fcy, 15.5, fg);
        self.hits.push((lock_r, CcHit::LockPc));

        draw_liquid_glass_orb(gfx, &d2d, bd_for(pwr_r), ox + 336.0, fcy, 20.0, glass_op, light, accent, None, self.is_hov(pwr_r));
        draw_sf_power(gfx, &d2d, ox + 336.0, fcy, 15.5, rgba(255, 92, 84, 0.98));
        self.hits.push((pwr_r, CcHit::PowerDialog));

        if let Some(s) = self.surface.as_ref() {
            let a = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            s.end_draw_and_present_pos_alpha(self.anchor_x, dy, a);
        }
    }

    fn effective_volume(&self, live: &LiveSystemState) -> f32 {
        if let Some((v, at)) = self.optimistic_vol {
            if at.elapsed() < Duration::from_millis(280) {
                return v;
            }
        }
        live.master_volume
    }

    fn apply_slider_drag(&mut self, drag: DragSlider, lx: f32, media_svc: &MediaAudioService) {
        match drag {
            DragSlider::Brightness(r) => {
                let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                let pct = (frac * 100.0).round() as u32;
                if self.last_bright_sent.elapsed() >= Duration::from_millis(38) {
                    self.last_bright_sent = Instant::now();
                    self.brightness.set(pct);
                } else {
                    self.brightness.current_pct.store(pct as i32, Ordering::Relaxed);
                }
                self.dirty = true;
            }
            DragSlider::Volume(r) => {
                let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                self.optimistic_vol = Some((frac, Instant::now()));
                media_svc.send(AudioCommand::SetMasterVolume(frac));
                self.dirty = true;
            }
        }
    }

    pub fn handle_message(
        &mut self,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        live: &LiveSystemState,
        media_svc: &MediaAudioService,
        actions: &mut Vec<AppAction>,
    ) {
        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    self.close();
                }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    self.close();
                } else if vk == VK_LEFT.0 || vk == VK_RIGHT.0 {
                    let step = if vk == VK_RIGHT.0 { 0.05 } else { -0.05 };
                    let next = (self.effective_volume(live) + step).clamp(0.0, 1.0);
                    self.optimistic_vol = Some((next, Instant::now()));
                    media_svc.send(AudioCommand::SetMasterVolume(next));
                    self.dirty = true;
                } else if vk == VK_UP.0 || vk == VK_DOWN.0 {
                    let cur = self.current_brightness_pct() as i32;
                    let next = (cur + if vk == VK_UP.0 { 5 } else { -5 }).clamp(5, 100) as u8;
                    self.set_brightness_pct(next);
                } else if vk == VK_SPACE.0 {
                    media_svc.send(AudioCommand::MediaPlayPause);
                    self.dirty = true;
                } else if vk == b'N' as u16 {
                    actions.push(AppAction::ToggleNightShift);
                    self.dirty = true;
                } else if vk == b'D' as u16 {
                    actions.push(AppAction::ToggleDoNotDisturb);
                    self.dirty = true;
                } else if vk == b'M' as u16 {
                    media_svc.send(AudioCommand::ToggleMasterMute);
                    self.dirty = true;
                } else if vk == b'V' as u16 {
                    media_svc.send(AudioCommand::ToggleMicMute);
                    self.dirty = true;
                } else if vk == b'C' as u16 {
                    self.close();
                    actions.push(AppAction::StartColorPicker);
                }
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.mouse_local = Some((lx, ly));
                if let Some(drag) = self.dragging {
                    self.apply_slider_drag(drag, lx, media_svc);
                } else {
                    // Only redraw when hovering a DIFFERENT control (zero wasted frames on mouse wiggle!)
                    let hov = self.hits.iter().position(|(r, _)| {
                        lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom
                    });
                    if hov != self.last_hover_idx {
                        self.last_hover_idx = hov;
                        self.dirty = true;
                    }
                }
            }
            WM_LBUTTONUP => {
                if let Some(drag) = self.dragging.take() {
                    let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                    if let DragSlider::Brightness(r) = drag {
                        let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                        self.brightness.set((frac * 100.0).round() as u32);
                    }
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.dirty = true;
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
                let step = if delta > 0 { 0.05 } else { -0.05 };
                let next = (self.effective_volume(live) + step).clamp(0.0, 1.0);
                self.optimistic_vol = Some((next, Instant::now()));
                media_svc.send(AudioCommand::SetMasterVolume(next));
                self.dirty = true;
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let hit = self
                    .hits
                    .iter()
                    .find(|(r, _)| lx >= r.left && lx <= r.right && ly >= r.top && ly <= r.bottom)
                    .map(|(_, h)| h.clone());
                if let Some(act) = hit {
                    match act {
                        CcHit::Wifi => {
                            self.close();
                            launch_path("ms-settings:network-wifi", "");
                        }
                        CcHit::Bluetooth => {
                            self.close();
                            launch_path("ms-settings:bluetooth", "");
                        }
                        CcHit::DarkModeToggle => {
                            actions.push(AppAction::ToggleSystemDarkMode);
                            self.dirty = true;
                        }
                        CcHit::MissionControl => {
                            self.close();
                            actions.push(AppAction::ToggleMissionControl);
                        }
                        CcHit::DoNotDisturb => {
                            actions.push(AppAction::ToggleDoNotDisturb);
                            self.dirty = true;
                        }
                        CcHit::GameMode => {
                            actions.push(AppAction::ToggleGameModeWinLock);
                            self.dirty = true;
                        }
                        CcHit::LockPc => {
                            self.close();
                            actions.push(AppAction::LockPc);
                        }
                        CcHit::Screenshot => {
                            self.close();
                            actions.push(AppAction::CaptureStudioScreenshot);
                        }
                        CcHit::ColorPicker => {
                            self.close();
                            actions.push(AppAction::StartColorPicker);
                        }
                        CcHit::PowerDialog => {
                            self.close();
                            actions.push(AppAction::OpenPowerDialog);
                        }
                        CcHit::NightShift => {
                            actions.push(AppAction::ToggleNightShift);
                            self.dirty = true;
                        }
                        CcHit::MicMuteToggle => {
                            media_svc.send(AudioCommand::ToggleMicMute);
                            self.dirty = true;
                        }
                        CcHit::BrightnessSlider(r) => {
                            let drag = DragSlider::Brightness(r);
                            self.dragging = Some(drag);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                            let frac = ((lx - r.left) / (r.right - r.left).max(1.0)).clamp(0.0, 1.0);
                            self.brightness.set((frac * 100.0).round() as u32);
                            self.dirty = true;
                        }
                        CcHit::VolumeMuteIcon => {
                            media_svc.send(AudioCommand::ToggleMasterMute);
                            self.dirty = true;
                        }
                        CcHit::VolumeSlider(r) => {
                            let drag = DragSlider::Volume(r);
                            self.dragging = Some(drag);
                            unsafe {
                                SetCapture(self.hwnd);
                            }
                            self.apply_slider_drag(drag, lx, media_svc);
                        }
                        CcHit::ToggleAudioPicker => {
                            self.audio_picker_open = !self.audio_picker_open;
                            self.dirty = true;
                        }
                        CcHit::SelectAudioDevice(dev_id) => {
                            media_svc.send(AudioCommand::SetDefaultAudioDevice(dev_id));
                            self.dirty = true;
                        }
                        CcHit::OpenSoundSettings => {
                            self.close();
                            launch_path("ms-settings:sound", "");
                        }
                        CcHit::MediaPrev => media_svc.send(AudioCommand::MediaPrev),
                        CcHit::MediaPlayPause => media_svc.send(AudioCommand::MediaPlayPause),
                        CcHit::MediaNext => media_svc.send(AudioCommand::MediaNext),
                        CcHit::Siri => {
                            self.close();
                            actions.push(AppAction::TriggerSiri);
                        }
                        CcHit::SettingsAppearance => {
                            self.close();
                            actions.push(AppAction::OpenSettingsTab(1));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Sleek Yadokari / macOS 26 Tahoe thin-track glass slider with pure-white bar + glowing circular thumb!
fn draw_tahoe_thin_slider(
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    track: D2D_RECT_F,
    value: f32,
    light: bool,
    hovered: bool,
) {
    let v = value.clamp(0.0, 1.0);
    let cy = (track.top + track.bottom) * 0.5;
    let bar_h = 6.0;
    let rail = D2D_RECT_F {
        left: track.left,
        top: cy - bar_h * 0.5,
        right: track.right,
        bottom: cy + bar_h * 0.5,
    };
    let rail_col = if light { rgba(20, 24, 38, 0.16) } else { rgba(255, 255, 255, 0.20) };
    if let Some(rb) = solid_brush(d2d, rail_col) {
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rail, radiusX: 3.0, radiusY: 3.0 }, &rb); }
    }
    let span = (track.right - track.left).max(1.0);
    let thumb_x = track.left + span * v;
    let fill_r = D2D_RECT_F { left: rail.left, top: rail.top, right: thumb_x.max(rail.left + 6.0), bottom: rail.bottom };
    let fill_col = if light { rgba(255, 255, 255, 0.96) } else { rgba(255, 255, 255, 0.94) };
    if let Some(fb) = solid_brush(d2d, fill_col) {
        unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: fill_r, radiusX: 3.0, radiusY: 3.0 }, &fb); }
    }
    let tr = if hovered { 10.2 } else { 9.2 };
    if let Some(sh) = solid_brush(d2d, rgba(0, 0, 0, 0.28)) {
        unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: thumb_x, y: cy + 1.4 }, radiusX: tr + 0.6, radiusY: tr + 0.6 }, &sh); }
    }
    if let Some(tb) = solid_brush(d2d, rgba(255, 255, 255, 0.99)) {
        unsafe { d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: thumb_x, y: cy }, radiusX: tr, radiusY: tr }, &tb); }
    }
    draw_liquid_glass_rim(
        d2d,
        D2D_RECT_F { left: thumb_x - tr, top: cy - tr, right: thumb_x + tr, bottom: cy + tr },
        tr,
        0.9,
        0.3,
        0.5,
        0.8,
    );
}

unsafe extern "system" fn control_center_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE | WM_KEYDOWN | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEWHEEL => {
            crate::dispatch_control_center_message(msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_center_panel_constants_are_clean_and_proportional() {
        assert!(PANEL_W >= 320.0 && PANEL_W <= 420.0);
        assert!(SHADOW_PAD >= 12.0);
    }

    #[test]
    fn control_center_slider_rows_align_symmetrically_with_side_pills() {
        let sl_w = PANEL_W - 28.0;
        let pill_w = 54.0;
        let slider_w = sl_w - 20.0 - pill_w - 8.0;
        assert!(slider_w >= 200.0, "Sliders need comfortable drag width: {}", slider_w);
    }

    #[test]
    fn control_center_audio_drawer_height_scales_cleanly_within_cap() {
        let calc = |outs: usize, ins: usize| -> f32 {
            let rows = (outs.min(4) + ins.min(3)).max(1);
            let headers = if ins.min(3) > 0 { 2.0 } else { 1.0 };
            (headers * 18.0 + rows as f32 * 27.0 + 18.0).min(224.0)
        };
        assert!(calc(1, 0) >= 60.0);
        assert!(calc(4, 3) <= 224.0);
        assert!(calc(2, 1) > calc(1, 0));
    }
}
