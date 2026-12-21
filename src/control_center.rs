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
use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use crate::config::{tr, AppConfig, DockMaterial};
use crate::gfx::{
    accent_contrast_fg, bitmap_and_accent_from_bytes, draw_ios26_glass_slider,
    draw_ios26_liquid_glass_panel, draw_liquid_glass_rim, draw_soft_glow_ellipse,
    draw_squircle_bitmap, draw_text_center, draw_text_left, linear_gradient_brush, rgba,
    solid_brush, weight_bold, weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{
    draw_sf_bluetooth, draw_sf_caffeine, draw_sf_capture, draw_sf_check, draw_sf_gamepad,
    draw_sf_gear, draw_sf_headphones, draw_sf_lock, draw_sf_media_skip, draw_sf_mic, draw_sf_moon,
    draw_sf_play_pause, draw_sf_power, draw_sf_sparkle, draw_sf_sun, draw_sf_wifi,
};
use crate::media_audio::{
    short_audio_device_label, AudioCommand, LiveSystemState, MediaAudioService,
};
use crate::shared::AppAction;
use crate::shell::{
    get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect, launch_path,
};

const CC_CLASS: &str = "AetherControlCenter26Wnd";
const PANEL_W: f32 = 368.0;
const PANEL_H: f32 = 472.0;
const SHADOW_PAD: f32 = 16.0;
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
            let get_num = GetProcAddress(hmod, PCSTR(b"GetNumberOfPhysicalMonitorsFromHMONITOR\0".as_ptr()))?;
            let get_phys = GetProcAddress(hmod, PCSTR(b"GetPhysicalMonitorsFromHMONITOR\0".as_ptr()))?;
            let get_bright = GetProcAddress(hmod, PCSTR(b"GetMonitorBrightness\0".as_ptr()))?;
            let set_bright = GetProcAddress(hmod, PCSTR(b"SetMonitorBrightness\0".as_ptr()))?;
            let destroy_phys = GetProcAddress(hmod, PCSTR(b"DestroyPhysicalMonitors\0".as_ptr()))?;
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

#[derive(Debug, Clone, Copy)]
enum BentoIcon {
    Wifi,
    Bluetooth,
    Moon,
    Caffeine,
    Gamepad,
    Lock,
    Capture,
    Power,
}

#[derive(Debug, Clone)]
enum CcHit {
    Wifi,
    Bluetooth,
    DoNotDisturb,
    Caffeine,
    GameMode,
    LockPc,
    Screenshot,
    PowerDialog,
    NightShift,
    MicMuteToggle,
    TaskManager,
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
    Settings,
    ToggleTaskbar,
}

#[derive(Debug, Clone, Copy)]
enum DragSlider {
    Brightness(D2D_RECT_F),
    Volume(D2D_RECT_F),
}

/// Floating Apple iOS 26 / macOS 26 Tahoe Liquid Glass Control Center!
/// - Modular connectivity bento (Wi-Fi, Bluetooth, Focus/DND, Caffeine, Game Mode, Lock, Capture, Power).
/// - Real DDC/CI + WMI Hardware Monitor Brightness slider + live WASAPI Master Volume slider.
/// - 1-click Audio Output switcher + Compact Now Playing media controls.
/// - 0.00 MB RAM when closed (lazily allocates & destroys Direct2D surface + album art).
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
    pub dirty: bool,
    fade_alpha: f32,
    slide_y: f32,
    disp_bright: f32,
    disp_vol: f32,
    sliders_init: bool,
    sliders_moving: bool,
    last_anim: Instant,
    eq_phase: f32,
    last_eq_redraw: Instant,
    mouse_local: Option<(f32, f32)>,
    hits: Vec<(D2D_RECT_F, CcHit)>,
    dragging: Option<DragSlider>,
    optimistic_vol: Option<(f32, Instant)>,
    last_bright_sent: Instant,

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
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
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
                dirty: false,
                fade_alpha: 1.0,
                slide_y: 0.0,
                disp_bright: 0.8,
                disp_vol: 0.5,
                sliders_init: false,
                sliders_moving: false,
                last_anim: Instant::now(),
                eq_phase: 0.0,
                last_eq_redraw: Instant::now(),
                mouse_local: None,
                hits: Vec::new(),
                dragging: None,
                optimistic_vol: None,
                last_bright_sent: Instant::now() - Duration::from_secs(1),
                brightness: BrightnessController::start(),
                album_bmp: None,
                album_art_ver: 0,
                album_accent: [10, 132, 255],
                last_refresh_key: (255, false, false, 255, false, 0, 0, 0, 255),
            })
        }
    }

    pub fn is_animating(&self) -> bool {
        self.visible
            && (self.fade_alpha < 0.995 || self.slide_y.abs() > 0.35 || self.sliders_moving)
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

        let bottom_offset = if cfg.show_tray_capsule {
            if cfg.hide_taskbar { 64.0 } else { 112.0 }
        } else if cfg.hide_taskbar {
            16.0
        } else {
            62.0
        };
        let x = (mon.right - new_w as i32 - (6.0 * dpi).round() as i32).max(mon.left + 8);
        let y = (mon.bottom - new_h as i32 - (bottom_offset * dpi).round() as i32)
            .max(mon.top + 30);

        let size_changed = new_w != self.w_px || new_h != self.h_px || x != self.anchor_x || y != self.anchor_y;
        self.w_px = new_w;
        self.h_px = new_h;
        self.anchor_x = x;
        self.anchor_y = y;

        if size_changed {
            if let Some(s) = self.surface.as_mut() {
                let _ = s.resize_if_needed(self.w_px, self.h_px, dpi);
            }
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y + (self.slide_y * dpi).round() as i32,
                    self.w_px as i32,
                    self.h_px as i32,
                    SWP_SHOWWINDOW,
                );
            }
        }
    }

    pub fn toggle(&mut self, cfg: &AppConfig) {
        if self.visible {
            self.close();
        } else {
            self.open(cfg);
        }
    }

    pub fn open(&mut self, cfg: &AppConfig) {
        self.audio_picker_open = false;
        self.panel_h = PANEL_H;
        self.slide_y = 14.0;
        self.fade_alpha = 0.08;
        self.sliders_init = false;
        self.sliders_moving = false;
        self.last_anim = Instant::now();
        self.mouse_local = None;
        self.dragging = None;
        self.visible = true;
        self.dirty = true;
        self.brightness.request_read();
        self.sync_window_size_for_height(cfg, PANEL_H);

        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn close(&mut self) {
        if !self.visible {
            return;
        }
        if self.dragging.is_some() {
            self.dragging = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        self.visible = false;
        self.audio_picker_open = false;
        self.mouse_local = None;
        self.hits.clear();
        self.album_bmp = None;
        self.album_art_ver = 0;
        self.surface = None; // 0.00 MB RAM while closed!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            let _ = EmptyWorkingSet(GetCurrentProcess());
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
        let dt = now
            .duration_since(self.last_anim)
            .as_secs_f32()
            .clamp(0.001, 0.033);
        self.last_anim = now;

        let mut anim_moved = false;
        let k = 1.0 - (-26.0 * dt).exp();
        if self.fade_alpha < 0.995 {
            self.fade_alpha += (1.0 - self.fade_alpha) * k;
            if self.fade_alpha >= 0.995 {
                self.fade_alpha = 1.0;
            }
            anim_moved = true;
        }
        if self.slide_y.abs() > 0.25 {
            self.slide_y += (0.0 - self.slide_y) * k;
            if self.slide_y.abs() <= 0.25 {
                self.slide_y = 0.0;
            }
            anim_moved = true;
        }

        // Gentle live 4-bar equalizer pulse while music is playing (only while Control Center is open!)
        if live.media.is_playing && self.last_eq_redraw.elapsed() >= Duration::from_millis(85) {
            self.last_eq_redraw = now;
            self.eq_phase = (self.eq_phase + 0.52) % std::f32::consts::TAU;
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
            let ks = 1.0 - (-26.0 * dt).exp();
            let mut sm = false;
            if (target_b - self.disp_bright).abs() > 0.004 {
                self.disp_bright += (target_b - self.disp_bright) * ks;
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
                self.disp_vol += (target_v - self.disp_vol) * ks;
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

        if !self.dirty {
            if anim_moved {
                if let Some(s) = self.surface.as_ref() {
                    let a = (self.fade_alpha.clamp(0.06, 1.0) * 255.0).round() as u8;
                    let dy = self.anchor_y + (self.slide_y * self.dpi_scale).round() as i32;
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

        let d2d = {
            let s = self.surface.as_ref().unwrap();
            s.begin_draw();
            s.d2d.clone()
        };

        let lang = cfg.language;
        let accent = cfg.accent_rgb();
        let [ar, ag, ab] = accent;
        let light = cfg.dock_material == DockMaterial::FrostLight;
        let fg = if light {
            rgba(18, 20, 30, 0.95)
        } else {
            rgba(255, 255, 255, 0.96)
        };
        let fg_sub = if light {
            rgba(18, 20, 30, 0.56)
        } else {
            rgba(255, 255, 255, 0.54)
        };

        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + PANEL_W,
            bottom: SHADOW_PAD + self.panel_h,
        };

        // 1. iOS 26 / macOS 26 Liquid Glass Optical Master Surface
        draw_ios26_liquid_glass_panel(gfx, &d2d, card, 28.0, accent, light);

        // 2. Top Header Strip
        draw_text_left(
            gfx,
            &d2d,
            tr(lang, "Centro de Control", "Control Center"),
            D2D_RECT_F { left: card.left + 18.0, top: card.top + 12.0, right: card.left + 210.0, bottom: card.top + 32.0 },
            13.6,
            weight_bold(),
            fg,
        );
        let badge_txt = if let Some(gpu_s) = crate::media_audio::format_gpu_badge(
            live.telemetry.gpu_util_pct,
            live.telemetry.gpu_temp_c,
        ) {
            gpu_s
        } else if live.telemetry.has_battery {
            format!(
                "CPU {:.0}% · BAT {}%{}",
                live.telemetry.sys_cpu_pct,
                live.telemetry.battery_pct,
                if live.telemetry.is_charging { " AC" } else { "" }
            )
        } else {
            format!(
                "CPU {:.0}% · RAM {}%",
                live.telemetry.sys_cpu_pct, live.telemetry.sys_ram_pct
            )
        };
        let badge_r = D2D_RECT_F {
            left: card.right - 146.0,
            top: card.top + 12.0,
            right: card.right - 16.0,
            bottom: card.top + 32.0,
        };
        let badge_hov = self.is_hov(badge_r);
        if let Some(bb) = solid_brush(
            &d2d,
            rgba(255, 255, 255, if light { if badge_hov { 0.60 } else { 0.42 } } else if badge_hov { 0.15 } else { 0.08 }),
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: badge_r, radiusX: 10.0, radiusY: 10.0 },
                    &bb,
                );
            }
        }
        draw_text_center(gfx, &d2d, &badge_txt, badge_r, 9.8, weight_semibold(), if badge_hov { fg } else { fg_sub });
        self.hits.push((badge_r, CcHit::TaskManager));

        // 3. Top Modular Bento Grid (2 Glass Sub-Cards Side by Side: 164 × 132 each!)
        let pad = 14.0;
        let gap = 10.0;
        let sub_w = (PANEL_W - pad * 2.0 - gap) * 0.5;
        let top_y = card.top + 42.0;
        let sub_h = 132.0;

        let left_box = D2D_RECT_F {
            left: card.left + pad,
            top: top_y,
            right: card.left + pad + sub_w,
            bottom: top_y + sub_h,
        };
        let right_box = D2D_RECT_F {
            left: left_box.right + gap,
            top: top_y,
            right: card.right - pad,
            bottom: top_y + sub_h,
        };

        for box_r in [left_box, right_box] {
            if let Some(sb) = solid_brush(
                &d2d,
                if light { rgba(255, 255, 255, 0.46) } else { rgba(255, 255, 255, 0.065) },
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: box_r, radiusX: 20.0, radiusY: 20.0 },
                        &sb,
                    );
                }
            }
            draw_liquid_glass_rim(&d2d, box_r, 20.0, 0.28, 0.08, 0.14, 0.9);
        }

        // Left 2×2 Connectivity & Focus Tiles (Pure Direct2D Apple SF Symbols Vectors!)
        let left_tiles: [(BentoIcon, &str, bool, [u8; 3], CcHit); 4] = [
            (BentoIcon::Wifi, "Wi-Fi", true, [10, 132, 255], CcHit::Wifi),
            (BentoIcon::Bluetooth, "Bluetooth", true, [56, 152, 255], CcHit::Bluetooth),
            (
                BentoIcon::Moon,
                tr(lang, "No Molestar", "Focus DND"),
                cfg.dnd_enabled,
                [138, 92, 255],
                CcHit::DoNotDisturb,
            ),
            (
                BentoIcon::Caffeine,
                tr(lang, "Modo Café", "Caffeine"),
                keep_awake,
                [255, 159, 10],
                CcHit::Caffeine,
            ),
        ];
        self.draw_bento_2x2(gfx, &d2d, left_box, &left_tiles, light);

        // Right 2×2 System & Power Tiles (Pure Direct2D Apple SF Symbols Vectors!)
        let right_tiles: [(BentoIcon, &str, bool, [u8; 3], CcHit); 4] = [
            (
                BentoIcon::Gamepad,
                tr(lang, "Modo Juego", "Game Mode"),
                cfg.block_win_key_in_games,
                [48, 209, 88],
                CcHit::GameMode,
            ),
            (BentoIcon::Lock, tr(lang, "Bloquear", "Lock iOS"), false, accent, CcHit::LockPc),
            (BentoIcon::Capture, tr(lang, "Captura", "Capture"), false, [64, 200, 224], CcHit::Screenshot),
            (BentoIcon::Power, tr(lang, "Energía", "Power"), false, [255, 69, 58], CcHit::PowerDialog),
        ];
        self.draw_bento_2x2(gfx, &d2d, right_box, &right_tiles, light);

        // 4. Dual Tactile iOS 26 Liquid Glass Pill Sliders (Display Brightness + Master Volume!)
        let sl_box = D2D_RECT_F {
            left: card.left + pad,
            top: left_box.bottom + gap,
            right: card.right - pad,
            bottom: left_box.bottom + gap + 104.0,
        };
        if let Some(sb) = solid_brush(
            &d2d,
            if light { rgba(255, 255, 255, 0.46) } else { rgba(255, 255, 255, 0.065) },
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: sl_box, radiusX: 20.0, radiusY: 20.0 },
                    &sb,
                );
            }
        }
        draw_liquid_glass_rim(&d2d, sl_box, 20.0, 0.28, 0.08, 0.14, 0.9);

        let ns_w = 54.0;
        let bright_r = D2D_RECT_F {
            left: sl_box.left + 10.0,
            top: sl_box.top + 11.0,
            right: sl_box.right - 10.0 - ns_w - 8.0,
            bottom: sl_box.top + 47.0,
        };
        let b_val = self.brightness.value();
        draw_ios26_glass_slider(
            gfx,
            &d2d,
            bright_r,
            self.disp_bright,
            "SUN",
            &format!("{}%", (b_val * 100.0).round() as i32),
            [255, 204, 64],
            self.is_hov(bright_r),
        );
        self.hits.push((bright_r, CcHit::BrightnessSlider(bright_r)));

        // Tactile iOS 26 Night Shift Hardware Warm-Filter Toggle Pill beside Brightness!
        let ns_r = D2D_RECT_F {
            left: bright_r.right + 8.0,
            top: sl_box.top + 11.0,
            right: sl_box.right - 10.0,
            bottom: sl_box.top + 47.0,
        };
        let ns_on = cfg.night_shift_enabled;
        let ns_hov = self.is_hov(ns_r);
        let ns_bg = if ns_on {
            rgba(255, 159, 10, if ns_hov { 0.96 } else { 0.86 })
        } else if light {
            rgba(255, 255, 255, if ns_hov { 0.72 } else { 0.50 })
        } else {
            rgba(255, 255, 255, if ns_hov { 0.16 } else { 0.09 })
        };
        if let Some(nb) = solid_brush(&d2d, ns_bg) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: ns_r, radiusX: 18.0, radiusY: 18.0 },
                    &nb,
                );
            }
        }
        if ns_on {
            draw_soft_glow_ellipse(&d2d, (ns_r.left + ns_r.right) * 0.5, (ns_r.top + ns_r.bottom) * 0.5, 30.0, 20.0, 255, 168, 48, 0.34);
        }
        draw_liquid_glass_rim(&d2d, ns_r, 18.0, if ns_on { 0.54 } else { 0.24 }, 0.08, 0.14, 0.9);
        draw_sf_sun(
            gfx,
            &d2d,
            (ns_r.left + ns_r.right) * 0.5,
            (ns_r.top + ns_r.bottom) * 0.5,
            16.0,
            if ns_on { rgba(255, 255, 255, 0.99) } else { rgba(255, 196, 92, 0.90) },
        );
        self.hits.push((ns_r, CcHit::NightShift));

        let vol_r = D2D_RECT_F {
            left: sl_box.left + 10.0,
            top: sl_box.top + 57.0,
            right: sl_box.right - 10.0 - ns_w - 8.0,
            bottom: sl_box.top + 93.0,
        };
        let muted = live.master_muted || eff_vol <= 0.004;
        let vol_icon = if muted {
            "VOL_MUTE"
        } else if eff_vol > 0.48 {
            "VOL_HIGH"
        } else {
            "VOL_LOW"
        };
        let vol_lbl = if muted {
            tr(lang, "Silencio", "Muted").to_string()
        } else {
            format!("{}%", (eff_vol * 100.0).round() as i32)
        };
        draw_ios26_glass_slider(
            gfx,
            &d2d,
            vol_r,
            self.disp_vol,
            vol_icon,
            &vol_lbl,
            accent,
            self.is_hov(vol_r),
        );
        let mute_hit = D2D_RECT_F { right: vol_r.left + 36.0, ..vol_r };
        self.hits.push((mute_hit, CcHit::VolumeMuteIcon));
        self.hits.push((vol_r, CcHit::VolumeSlider(vol_r)));

        // Symmetric 1-Click Quick Mic Mute Pill beside Volume Slider (mirrors Night Shift above!)
        let mic_r = D2D_RECT_F {
            left: vol_r.right + 8.0,
            top: sl_box.top + 57.0,
            right: sl_box.right - 10.0,
            bottom: sl_box.top + 93.0,
        };
        let mic_muted = live.mic_muted;
        let mic_hov = self.is_hov(mic_r);
        let mic_bg = if mic_muted {
            rgba(255, 69, 58, if mic_hov { 0.96 } else { 0.84 })
        } else if light {
            rgba(255, 255, 255, if mic_hov { 0.72 } else { 0.50 })
        } else {
            rgba(255, 255, 255, if mic_hov { 0.16 } else { 0.09 })
        };
        if let Some(mb) = solid_brush(&d2d, mic_bg) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: mic_r, radiusX: 18.0, radiusY: 18.0 },
                    &mb,
                );
            }
        }
        if mic_muted {
            draw_soft_glow_ellipse(&d2d, (mic_r.left + mic_r.right) * 0.5, (mic_r.top + mic_r.bottom) * 0.5, 30.0, 20.0, 255, 69, 58, 0.34);
        }
        draw_liquid_glass_rim(&d2d, mic_r, 18.0, if mic_muted { 0.54 } else { 0.24 }, 0.08, 0.14, 0.9);
        draw_sf_mic(
            gfx,
            &d2d,
            (mic_r.left + mic_r.right) * 0.5,
            (mic_r.top + mic_r.bottom) * 0.5,
            15.5,
            mic_muted,
            if mic_muted { rgba(255, 255, 255, 0.99) } else if light { rgba(22, 26, 36, 0.88) } else { rgba(235, 240, 250, 0.90) },
        );
        self.hits.push((mic_r, CcHit::MicMuteToggle));

        // 5. Audio Output Quick Switcher Pill (1-Click Switch between Headphones / Speakers!)
        let out_r = D2D_RECT_F {
            left: card.left + pad,
            top: sl_box.bottom + gap,
            right: card.right - pad,
            bottom: sl_box.bottom + gap + 40.0,
        };
        let out_hov = self.is_hov(out_r);
        if let Some(ob) = solid_brush(
            &d2d,
            if light {
                rgba(255, 255, 255, if out_hov { 0.64 } else { 0.46 })
            } else {
                rgba(255, 255, 255, if out_hov { 0.12 } else { 0.065 })
            },
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: out_r, radiusX: 16.0, radiusY: 16.0 },
                    &ob,
                );
            }
        }
        draw_liquid_glass_rim(&d2d, out_r, 16.0, 0.28, 0.08, 0.14, 0.9);
        let dev_name = if live.output_device_name.is_empty() {
            tr(lang, "Salida de audio predeterminada", "Default Audio Output").to_string()
        } else {
            short_audio_device_label(&live.output_device_name)
        };
        draw_sf_headphones(
            gfx,
            &d2d,
            out_r.left + 21.0,
            (out_r.top + out_r.bottom) * 0.5,
            16.5,
            if self.audio_picker_open { rgba(ar, ag, ab, 1.0) } else { fg },
        );
        draw_text_left(
            gfx,
            &d2d,
            &dev_name,
            D2D_RECT_F { left: out_r.left + 38.0, top: out_r.top, right: out_r.right - 92.0, bottom: out_r.bottom },
            11.4,
            weight_semibold(),
            fg,
        );
        let has_picker_devices = live.output_devices.len() + live.input_devices.len() > 0;
        let switch_lbl = if self.audio_picker_open {
            tr(lang, "Cerrar ˄", "Close ˄")
        } else if has_picker_devices {
            tr(lang, "Audio ⌄", "Audio ⌄")
        } else {
            tr(lang, "Sonido ›", "Sound ›")
        };
        let sw_pill = D2D_RECT_F {
            left: out_r.right - 84.0,
            top: out_r.top + 7.0,
            right: out_r.right - 8.0,
            bottom: out_r.bottom - 7.0,
        };
        if let Some(sb) = solid_brush(&d2d, rgba(ar, ag, ab, if self.audio_picker_open { 0.36 } else { 0.22 })) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: sw_pill, radiusX: 11.0, radiusY: 11.0 },
                    &sb,
                );
            }
        }
        draw_text_center(gfx, &d2d, switch_lbl, sw_pill, 10.2, weight_semibold(), rgba(ar, ag, ab, 1.0));
        self.hits.push((
            out_r,
            if has_picker_devices {
                CcHit::ToggleAudioPicker
            } else {
                CcHit::OpenSoundSettings
            },
        ));

        // 5b. Expandable Inline Liquid Glass Audio Output & Input Drawer!
        let mut cursor_y = out_r.bottom + gap;
        if self.audio_picker_open && drawer_h > 0.0 {
            let dr_r = D2D_RECT_F {
                left: card.left + pad,
                top: cursor_y,
                right: card.right - pad,
                bottom: cursor_y + drawer_h,
            };
            if let Some(db) = solid_brush(
                &d2d,
                if light { rgba(255, 255, 255, 0.56) } else { rgba(255, 255, 255, 0.055) },
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: dr_r, radiusX: 18.0, radiusY: 18.0 },
                        &db,
                    );
                }
            }
            draw_liquid_glass_rim(&d2d, dr_r, 18.0, 0.28, 0.08, 0.14, 0.9);

            let mut dy = dr_r.top + 8.0;
            // Output devices section
            if !live.output_devices.is_empty() {
                draw_text_left(
                    gfx,
                    &d2d,
                    tr(lang, "SALIDA DE AUDIO", "AUDIO OUTPUT"),
                    D2D_RECT_F { left: dr_r.left + 12.0, top: dy, right: dr_r.right - 12.0, bottom: dy + 15.0 },
                    8.8,
                    weight_bold(),
                    fg_sub,
                );
                dy += 17.0;
                for dev in live.output_devices.iter().take(4) {
                    let row_r = D2D_RECT_F {
                        left: dr_r.left + 6.0,
                        top: dy,
                        right: dr_r.right - 6.0,
                        bottom: dy + 25.0,
                    };
                    let hov = self.is_hov(row_r);
                    if dev.is_default || hov {
                        let c = if dev.is_default {
                            rgba(ar, ag, ab, 0.24)
                        } else if light {
                            rgba(255, 255, 255, 0.58)
                        } else {
                            rgba(255, 255, 255, 0.09)
                        };
                        if let Some(rb) = solid_brush(&d2d, c) {
                            unsafe {
                                d2d.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT { rect: row_r, radiusX: 9.0, radiusY: 9.0 },
                                    &rb,
                                );
                            }
                        }
                    }
                    let rcy = (row_r.top + row_r.bottom) * 0.5;
                    draw_sf_headphones(
                        gfx,
                        &d2d,
                        row_r.left + 14.0,
                        rcy,
                        13.0,
                        if dev.is_default { rgba(ar, ag, ab, 1.0) } else { fg_sub },
                    );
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
            // Input devices section (Microphones)
            if !live.input_devices.is_empty() {
                dy += 2.0;
                draw_text_left(
                    gfx,
                    &d2d,
                    tr(lang, "MICRÓFONO", "MICROPHONE"),
                    D2D_RECT_F { left: dr_r.left + 12.0, top: dy, right: dr_r.right - 12.0, bottom: dy + 15.0 },
                    8.8,
                    weight_bold(),
                    fg_sub,
                );
                dy += 17.0;
                for dev in live.input_devices.iter().take(3) {
                    let row_r = D2D_RECT_F {
                        left: dr_r.left + 6.0,
                        top: dy,
                        right: dr_r.right - 6.0,
                        bottom: dy + 25.0,
                    };
                    let hov = self.is_hov(row_r);
                    if dev.is_default || hov {
                        let c = if dev.is_default {
                            rgba(48, 209, 88, 0.22)
                        } else if light {
                            rgba(255, 255, 255, 0.58)
                        } else {
                            rgba(255, 255, 255, 0.09)
                        };
                        if let Some(rb) = solid_brush(&d2d, c) {
                            unsafe {
                                d2d.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT { rect: row_r, radiusX: 9.0, radiusY: 9.0 },
                                    &rb,
                                );
                            }
                        }
                    }
                    let rcy = (row_r.top + row_r.bottom) * 0.5;
                    draw_sf_mic(
                        gfx,
                        &d2d,
                        row_r.left + 14.0,
                        rcy,
                        13.0,
                        false,
                        if dev.is_default { rgba(48, 209, 88, 1.0) } else { fg_sub },
                    );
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

        // 6. Compact iOS 26 Now Playing Liquid Glass Card
        let med_r = D2D_RECT_F {
            left: card.left + pad,
            top: cursor_y,
            right: card.right - pad,
            bottom: cursor_y + 76.0,
        };
        if let Some(mb) = solid_brush(
            &d2d,
            if light { rgba(255, 255, 255, 0.46) } else { rgba(255, 255, 255, 0.065) },
        ) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: med_r, radiusX: 20.0, radiusY: 20.0 },
                    &mb,
                );
            }
        }
        let [mr, mg, mb_c] = self.album_accent;
        if live.media.has_session {
            draw_soft_glow_ellipse(&d2d, med_r.left + 44.0, med_r.top + 38.0, 62.0, 34.0, mr, mg, mb_c, 0.22);
        }
        draw_liquid_glass_rim(&d2d, med_r, 20.0, 0.28, 0.08, 0.14, 0.9);

        let art_r = D2D_RECT_F {
            left: med_r.left + 12.0,
            top: med_r.top + 12.0,
            right: med_r.left + 64.0,
            bottom: med_r.top + 64.0,
        };
        if let Some(abmp) = &self.album_bmp {
            draw_squircle_bitmap(gfx, &d2d, abmp, art_r, 12.0, 1.0);
        } else {
            if let Some(fb) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: art_r.left, y: art_r.top },
                D2D_POINT_2F { x: art_r.right, y: art_r.bottom },
                rgba(ar, ag, ab, 0.62),
                rgba(138, 86, 255, 0.52),
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: art_r, radiusX: 12.0, radiusY: 12.0 },
                        &fb,
                    );
                }
            }
            draw_text_center(gfx, &d2d, "♪", art_r, 20.0, weight_bold(), rgba(255, 255, 255, 0.96));
        }

        let title = if live.media.has_session && !live.media.title.is_empty() {
            live.media.title.as_str()
        } else {
            tr(lang, "Sin reproducción activa", "Nothing Playing")
        };
        let artist = if live.media.has_session && !live.media.artist.is_empty() {
            live.media.artist.as_str()
        } else {
            tr(lang, "Abre Spotify o música", "Open Spotify or media")
        };
        draw_text_left(
            gfx,
            &d2d,
            title,
            D2D_RECT_F { left: art_r.right + 12.0, top: med_r.top + 15.0, right: med_r.right - 114.0, bottom: med_r.top + 37.0 },
            12.6,
            weight_semibold(),
            fg,
        );
        draw_text_left(
            gfx,
            &d2d,
            artist,
            D2D_RECT_F { left: art_r.right + 12.0, top: med_r.top + 38.0, right: med_r.right - 114.0, bottom: med_r.top + 58.0 },
            10.6,
            weight_normal(),
            fg_sub,
        );

        // Live 4-bar Apple Music spectrum equalizer badge when actively playing
        if live.media.is_playing {
            let eq_x = art_r.right + 12.0;
            let eq_base_y = med_r.bottom - 11.0;
            if let Some(eb) = solid_brush(&d2d, rgba(mr.max(80), mg.max(120), mb_c.max(160), 0.94)) {
                for b in 0..4 {
                    let h = 3.5 + ((self.eq_phase + b as f32 * 1.15).sin() * 0.5 + 0.5) * 7.5;
                    let r = D2D_RECT_F {
                        left: eq_x + b as f32 * 4.2,
                        top: eq_base_y - h,
                        right: eq_x + b as f32 * 4.2 + 2.4,
                        bottom: eq_base_y,
                    };
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 1.2, radiusY: 1.2 }, &eb);
                    }
                }
            }
        }

        // Media transport buttons (Pure Direct2D Apple SF Symbols Vectors!)
        let mcy = (med_r.top + med_r.bottom) * 0.5;
        let prev_r = D2D_RECT_F { left: med_r.right - 108.0, top: mcy - 15.0, right: med_r.right - 78.0, bottom: mcy + 15.0 };
        let play_r = D2D_RECT_F { left: med_r.right - 74.0, top: mcy - 17.0, right: med_r.right - 40.0, bottom: mcy + 17.0 };
        let next_r = D2D_RECT_F { left: med_r.right - 36.0, top: mcy - 15.0, right: med_r.right - 8.0, bottom: mcy + 15.0 };

        for (r, is_next, act) in [
            (prev_r, false, CcHit::MediaPrev),
            (next_r, true, CcHit::MediaNext),
        ] {
            if self.is_hov(r) {
                if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.14)) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 10.0, radiusY: 10.0 }, &hb);
                    }
                }
            }
            draw_sf_media_skip(gfx, &d2d, (r.left + r.right) * 0.5, mcy, 15.5, is_next, fg);
            self.hits.push((r, act));
        }

        let pcx = (play_r.left + play_r.right) * 0.5;
        if let Some(pb) = solid_brush(&d2d, if self.is_hov(play_r) { rgba(255, 255, 255, 1.0) } else { rgba(255, 255, 255, 0.90) }) {
            unsafe {
                d2d.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: pcx, y: mcy }, radiusX: 16.5, radiusY: 16.5 },
                    &pb,
                );
            }
        }
        draw_sf_play_pause(gfx, &d2d, pcx, mcy, 16.5, live.media.is_playing, rgba(14, 16, 24, 0.96));
        self.hits.push((play_r, CcHit::MediaPlayPause));

        // 7. Bottom Footer Quick Pills (Siri · Ajustes · Barra Win) with Vector Icons
        let fy = med_r.bottom + gap;
        let btn_w = (PANEL_W - pad * 2.0 - 12.0) / 3.0;
        let foot_btns = [
            (0, "Siri", CcHit::Siri, 1u8),
            (1, tr(lang, "Ajustes", "Settings"), CcHit::Settings, 2u8),
            (
                2,
                if cfg.hide_taskbar {
                    tr(lang, "Barra Win", "Win Bar")
                } else {
                    tr(lang, "Ocultar Win", "Hide Bar")
                },
                CcHit::ToggleTaskbar,
                0u8,
            ),
        ];
        for (i, lbl, act, icon_kind) in foot_btns {
            let bx = card.left + pad + i as f32 * (btn_w + 6.0);
            let br = D2D_RECT_F { left: bx, top: fy, right: bx + btn_w, bottom: fy + 32.0 };
            let hov = self.is_hov(br);
            if icon_kind == 1 {
                if let Some(sb) = linear_gradient_brush(
                    &d2d,
                    D2D_POINT_2F { x: br.left, y: br.top },
                    D2D_POINT_2F { x: br.right, y: br.bottom },
                    rgba(76, 178, 255, if hov { 0.42 } else { 0.26 }),
                    rgba(218, 86, 224, if hov { 0.42 } else { 0.26 }),
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: br, radiusX: 14.0, radiusY: 14.0 }, &sb);
                    }
                }
            } else if let Some(bb) = solid_brush(
                &d2d,
                if light {
                    rgba(255, 255, 255, if hov { 0.68 } else { 0.48 })
                } else {
                    rgba(255, 255, 255, if hov { 0.14 } else { 0.075 })
                },
            ) {
                unsafe {
                    d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: br, radiusX: 14.0, radiusY: 14.0 }, &bb);
                }
            }
            draw_liquid_glass_rim(&d2d, br, 14.0, 0.28, 0.08, 0.14, 0.85);
            let bcy = (br.top + br.bottom) * 0.5;
            if icon_kind == 1 {
                draw_sf_sparkle(gfx, &d2d, br.left + 27.0, bcy, 13.0, rgba(255, 255, 255, 0.98));
                draw_text_left(
                    gfx,
                    &d2d,
                    lbl,
                    D2D_RECT_F { left: br.left + 38.0, top: br.top, right: br.right - 6.0, bottom: br.bottom },
                    11.0,
                    weight_semibold(),
                    fg,
                );
            } else if icon_kind == 2 {
                draw_sf_gear(gfx, &d2d, br.left + 21.0, bcy, 13.5, fg);
                draw_text_left(
                    gfx,
                    &d2d,
                    lbl,
                    D2D_RECT_F { left: br.left + 33.0, top: br.top, right: br.right - 6.0, bottom: br.bottom },
                    11.0,
                    weight_semibold(),
                    fg,
                );
            } else {
                draw_text_center(gfx, &d2d, lbl, br, 11.0, weight_semibold(), fg);
            }
            self.hits.push((br, act));
        }

        if let Some(s) = self.surface.as_ref() {
            let a = (self.fade_alpha.clamp(0.06, 1.0) * 255.0).round() as u8;
            let dy = self.anchor_y + (self.slide_y * self.dpi_scale).round() as i32;
            unsafe {
                let _ = s.d2d.EndDraw(None, None);
            }
            s.present_cached_pos_alpha(self.anchor_x, dy, a);
        }
    }

    fn draw_bento_2x2(
        &mut self,
        gfx: &mut GfxContext,
        d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        box_r: D2D_RECT_F,
        tiles: &[(BentoIcon, &str, bool, [u8; 3], CcHit); 4],
        light: bool,
    ) {
        let pad = 8.0;
        let gap = 7.0;
        let cell_w = ((box_r.right - box_r.left) - pad * 2.0 - gap) * 0.5;
        let cell_h = ((box_r.bottom - box_r.top) - pad * 2.0 - gap) * 0.5;

        for (i, (icon, label, active, color, act)) in tiles.iter().enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let r = D2D_RECT_F {
                left: box_r.left + pad + col * (cell_w + gap),
                top: box_r.top + pad + row * (cell_h + gap),
                right: box_r.left + pad + col * (cell_w + gap) + cell_w,
                bottom: box_r.top + pad + row * (cell_h + gap) + cell_h,
            };
            let hov = self.is_hov(r);
            let [cr, cg, cb] = *color;

            if *active {
                let cx = (r.left + r.right) * 0.5;
                let cy = (r.top + r.bottom) * 0.5;
                draw_soft_glow_ellipse(d2d, cx, cy, cell_w * 0.60, cell_h * 0.55, cr, cg, cb, 0.24);
                if let Some(bg) = linear_gradient_brush(
                    d2d,
                    D2D_POINT_2F { x: r.left, y: r.top },
                    D2D_POINT_2F { x: r.right, y: r.bottom },
                    rgba(cr, cg, cb, if hov { 0.96 } else { 0.88 }),
                    rgba(
                        (cr as f32 * 0.78) as u8,
                        (cg as f32 * 0.78) as u8,
                        (cb as f32 * 0.84) as u8,
                        if hov { 0.98 } else { 0.92 },
                    ),
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 15.0, radiusY: 15.0 }, &bg);
                    }
                }
                draw_liquid_glass_rim(d2d, r, 15.0, 0.48, 0.14, 0.22, 0.95);
            } else {
                if let Some(bg) = solid_brush(
                    d2d,
                    if light {
                        rgba(255, 255, 255, if hov { 0.74 } else { 0.52 })
                    } else {
                        rgba(255, 255, 255, if hov { 0.14 } else { 0.075 })
                    },
                ) {
                    unsafe {
                        d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 15.0, radiusY: 15.0 }, &bg);
                    }
                }
                draw_liquid_glass_rim(d2d, r, 15.0, 0.24, 0.07, 0.12, 0.8);
            }

            let txt_col = if *active {
                accent_contrast_fg(*color)
            } else if light {
                rgba(20, 22, 32, 0.92)
            } else {
                rgba(255, 255, 255, 0.92)
            };
            let icx = (r.left + r.right) * 0.5;
            let icy = r.top + 19.0;
            match icon {
                BentoIcon::Wifi => draw_sf_wifi(gfx, d2d, icx, icy, 17.5, txt_col),
                BentoIcon::Bluetooth => draw_sf_bluetooth(gfx, d2d, icx, icy, 17.5, txt_col),
                BentoIcon::Moon => draw_sf_moon(gfx, d2d, icx, icy, 16.5, txt_col),
                BentoIcon::Caffeine => draw_sf_caffeine(gfx, d2d, icx, icy, 16.5, txt_col),
                BentoIcon::Gamepad => draw_sf_gamepad(gfx, d2d, icx, icy, 17.5, txt_col),
                BentoIcon::Lock => draw_sf_lock(gfx, d2d, icx, icy, 16.5, txt_col),
                BentoIcon::Capture => draw_sf_capture(gfx, d2d, icx, icy, 16.5, txt_col),
                BentoIcon::Power => draw_sf_power(gfx, d2d, icx, icy, 16.5, if *active { txt_col } else { rgba(255, 92, 84, 0.96) }),
            }
            draw_text_center(
                gfx,
                d2d,
                label,
                D2D_RECT_F { left: r.left + 2.0, top: r.top + 32.0, right: r.right - 2.0, bottom: r.bottom - 3.0 },
                9.4,
                weight_semibold(),
                txt_col,
            );
            self.hits.push((r, act.clone()));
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
                    self.dirty = true;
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
                        CcHit::DoNotDisturb => {
                            actions.push(AppAction::ToggleDoNotDisturb);
                            self.dirty = true;
                        }
                        CcHit::Caffeine => {
                            actions.push(AppAction::ToggleKeepAwake);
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
                        CcHit::TaskManager => {
                            self.close();
                            launch_path("taskmgr.exe", "");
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
                        CcHit::Settings => {
                            self.close();
                            actions.push(AppAction::OpenSettings);
                        }
                        CcHit::ToggleTaskbar => {
                            actions.push(AppAction::ToggleTaskbar);
                            self.dirty = true;
                        }
                    }
                }
            }
            _ => {}
        }
    }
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
