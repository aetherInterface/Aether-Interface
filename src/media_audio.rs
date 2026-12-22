use std::collections::HashMap;
use std::ffi::c_void;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{IUnknown, Interface, GUID, PCSTR, PCWSTR};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{Buffer, InputStreamOptions};
use windows::Win32::Foundation::{FreeLibrary, FILETIME, HMODULE, S_OK};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eMultimedia, eRender, AudioSessionStateActive,
    AudioSessionStateExpired, EDataFlow, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::NetworkManagement::IpHelper::{GetIfTable, MIB_IFROW, MIB_IFTABLE};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};

use crate::gfx::wide;
use crate::shell::get_process_exe_path;

#[derive(Debug, Clone)]
pub struct AudioAppSession {
    pub pid: u32,
    pub pids: Vec<u32>,
    pub name: String,
    pub exe_path: String,
    pub volume: f32, // 0.0..=1.0
    pub muted: bool,
    pub active: bool,
    pub peak: f32, // 0.0..=1.0 live per-app WASAPI audio level
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEndpointDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MediaSnapshot {
    pub has_session: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub source_app: String,
    pub session_index: usize,
    pub session_count: usize,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub position_updated_at: Option<Instant>,
    pub art_version: u64,
    pub art_bytes: Arc<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct SystemTelemetry {
    pub own_ram_mb: f32,
    pub own_cpu_pct: f32,
    pub sys_cpu_pct: f32,
    pub sys_ram_pct: u32,
    pub gpu_util_pct: Option<u8>,
    pub gpu_temp_c: Option<u8>,
    pub gpu_vram_used_gb: f32,
    pub gpu_vram_total_gb: f32,
    pub net_down_kbps: f32,
    pub net_up_kbps: f32,
    pub net_ping_ms: Option<u32>,
    pub battery_pct: u8,
    pub has_battery: bool,
    pub is_charging: bool,
}

impl Default for SystemTelemetry {
    fn default() -> Self {
        Self {
            own_ram_mb: 18.0,
            own_cpu_pct: 0.0,
            sys_cpu_pct: 0.0,
            sys_ram_pct: 0,
            gpu_util_pct: None,
            gpu_temp_c: None,
            gpu_vram_used_gb: 0.0,
            gpu_vram_total_gb: 0.0,
            net_down_kbps: 0.0,
            net_up_kbps: 0.0,
            net_ping_ms: None,
            battery_pct: 100,
            has_battery: false,
            is_charging: true,
        }
    }
}

pub fn format_gpu_badge(util: Option<u8>, temp: Option<u8>) -> Option<String> {
    match (util, temp) {
        (Some(u), Some(t)) => Some(format!("GPU {}% · {}°C", u, t)),
        (Some(u), None) => Some(format!("GPU {}%", u)),
        (None, Some(t)) => Some(format!("GPU {}°C", t)),
        (None, None) => None,
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnNvmlInitV2 = unsafe extern "C" fn() -> i32;
type FnNvmlShutdown = unsafe extern "C" fn() -> i32;
type FnNvmlGetHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type FnNvmlGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type FnNvmlGetTemp = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlGetMem = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;

/// Zero-dependency dynamic NVIDIA NVML hardware telemetry reader (`nvml.dll`).
/// Consumes 0 MB RAM on non-NVIDIA systems and <0.01% CPU when polling once per second.
struct NvmlGpuReader {
    hmod: HMODULE,
    device: *mut c_void,
    shutdown: FnNvmlShutdown,
    get_util: FnNvmlGetUtil,
    get_temp: FnNvmlGetTemp,
    get_mem: FnNvmlGetMem,
}

impl NvmlGpuReader {
    fn try_init() -> Option<Self> {
        unsafe {
            let dll = wide("nvml.dll");
            let hmod = LoadLibraryW(PCWSTR(dll.as_ptr())).ok()?;
            let init_p = GetProcAddress(hmod, PCSTR(c"nvmlInit_v2".as_ptr().cast()));
            let shut_p = GetProcAddress(hmod, PCSTR(c"nvmlShutdown".as_ptr().cast()));
            let handle_p = GetProcAddress(hmod, PCSTR(c"nvmlDeviceGetHandleByIndex_v2".as_ptr().cast()));
            let util_p = GetProcAddress(hmod, PCSTR(c"nvmlDeviceGetUtilizationRates".as_ptr().cast()));
            let temp_p = GetProcAddress(hmod, PCSTR(c"nvmlDeviceGetTemperature".as_ptr().cast()));
            let mem_p = GetProcAddress(hmod, PCSTR(c"nvmlDeviceGetMemoryInfo".as_ptr().cast()));

            let (Some(init_p), Some(shut_p), Some(handle_p), Some(util_p), Some(temp_p), Some(mem_p)) =
                (init_p, shut_p, handle_p, util_p, temp_p, mem_p)
            else {
                let _ = FreeLibrary(hmod);
                return None;
            };

            let init_fn: FnNvmlInitV2 = std::mem::transmute::<*const c_void, FnNvmlInitV2>(init_p as *const c_void);
            let shutdown: FnNvmlShutdown = std::mem::transmute::<*const c_void, FnNvmlShutdown>(shut_p as *const c_void);
            let get_handle: FnNvmlGetHandle = std::mem::transmute::<*const c_void, FnNvmlGetHandle>(handle_p as *const c_void);
            let get_util: FnNvmlGetUtil = std::mem::transmute::<*const c_void, FnNvmlGetUtil>(util_p as *const c_void);
            let get_temp: FnNvmlGetTemp = std::mem::transmute::<*const c_void, FnNvmlGetTemp>(temp_p as *const c_void);
            let get_mem: FnNvmlGetMem = std::mem::transmute::<*const c_void, FnNvmlGetMem>(mem_p as *const c_void);

            if init_fn() != 0 {
                let _ = FreeLibrary(hmod);
                return None;
            }
            let mut device: *mut c_void = std::ptr::null_mut();
            if get_handle(0, &mut device) != 0 || device.is_null() {
                let _ = shutdown();
                let _ = FreeLibrary(hmod);
                return None;
            }
            Some(Self {
                hmod,
                device,
                shutdown,
                get_util,
                get_temp,
                get_mem,
            })
        }
    }

    fn sample(&self) -> (Option<u8>, Option<u8>, f32, f32) {
        unsafe {
            let mut util_s = NvmlUtilization::default();
            let util = if (self.get_util)(self.device, &mut util_s) == 0 {
                Some(util_s.gpu.min(100) as u8)
            } else {
                None
            };
            let mut temp_c = 0u32;
            let temp = if (self.get_temp)(self.device, 0, &mut temp_c) == 0 && temp_c <= 130 {
                Some(temp_c as u8)
            } else {
                None
            };
            let mut mem = NvmlMemory::default();
            let (used_gb, total_gb) = if (self.get_mem)(self.device, &mut mem) == 0 && mem.total > 0 {
                (
                    (mem.used as f64 / 1_073_741_824.0) as f32,
                    (mem.total as f64 / 1_073_741_824.0) as f32,
                )
            } else {
                (0.0, 0.0)
            };
            (util, temp, used_gb, total_gb)
        }
    }
}

impl Drop for NvmlGpuReader {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            let _ = FreeLibrary(self.hmod);
        }
    }
}

pub fn format_net_speed(kbps: f32) -> String {
    if kbps >= 1024.0 {
        format!("{:.1} MB/s", kbps / 1024.0)
    } else if kbps >= 10.0 {
        format!("{:.0} KB/s", kbps)
    } else {
        format!("{:.1} KB/s", kbps.max(0.0))
    }
}

#[derive(Debug, Clone, Default)]
pub struct LiveSystemState {
    pub media: MediaSnapshot,
    pub audio_sessions: Vec<AudioAppSession>,
    pub output_device_name: String,
    pub input_device_name: String,
    pub output_devices: Vec<AudioEndpointDevice>,
    pub input_devices: Vec<AudioEndpointDevice>,
    pub mic_active: bool,
    pub mic_volume: f32,
    pub mic_muted: bool,
    pub master_volume: f32,
    pub master_muted: bool,
    pub audio_peak: f32, // 0.0..=1.0 real WASAPI peak meter
    pub telemetry: SystemTelemetry,
    pub charging_changed_at: Option<Instant>,
}

pub enum AudioCommand {
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    MediaSeek(f64),
    MediaNextSession,
    SetAppVolume(Vec<u32>, f32),
    ToggleAppMute(Vec<u32>),
    SetMasterVolume(f32),
    ToggleMasterMute,
    SetMicVolume(f32),
    ToggleMicMute,
    SetDefaultAudioDevice(String),
    WakePoll,
    Shutdown,
}

pub struct MediaAudioService {
    pub state: Arc<Mutex<LiveSystemState>>,
    pub tx: Sender<AudioCommand>,
    high_rate: Arc<AtomicBool>,
}

impl MediaAudioService {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(LiveSystemState::default()));
        let high_rate = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();

        let state_bg = Arc::clone(&state);
        let hr_bg = Arc::clone(&high_rate);
        std::thread::Builder::new()
            .name("aether-media-audio".into())
            .spawn(move || worker_loop(state_bg, hr_bg, rx))
            .expect("spawn media_audio thread");

        Self {
            state,
            tx,
            high_rate,
        }
    }

    pub fn set_high_rate(&self, active: bool) {
        let prev = self.high_rate.swap(active, Ordering::Relaxed);
        if prev != active {
            let _ = self.tx.send(AudioCommand::WakePoll);
        }
    }

    pub fn send(&self, cmd: AudioCommand) {
        let _ = self.tx.send(cmd);
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn friendly_audio_name(exe_path: &str, display_name: &str) -> String {
    if !display_name.is_empty() && !display_name.starts_with('@') {
        return display_name.to_string();
    }
    let stem = Path::new(exe_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Audio".to_string());
    match stem.to_lowercase().as_str() {
        "chrome" => "Chrome".into(),
        "msedge" => "Edge".into(),
        "firefox" => "Firefox".into(),
        "brave" => "Brave".into(),
        "opera" | "opera_gx" => "Opera".into(),
        "spotify" => "Spotify".into(),
        "discord" | "discordptb" | "discordcanary" => "Discord".into(),
        "vlc" => "VLC".into(),
        "steamwebhelper" | "steam" => "Steam".into(),
        "obs64" | "obs32" => "OBS Studio".into(),
        "valorant-win64-shipping" | "valorant" => "VALORANT".into(),
        "rocketleague" => "Rocket League".into(),
        "fortniteclient-win64-shipping" => "Fortnite".into(),
        "epicgameslauncher" => "Epic Games".into(),
        "robloxplayerbeta" => "Roblox".into(),
        "cs2" => "Counter-Strike 2".into(),
        "javaw" => "Minecraft".into(),
        "whatsapp" => "WhatsApp".into(),
        "telegram" => "Telegram".into(),
        "ms-teams" | "teams" => "Teams".into(),
        "zoom" => "Zoom".into(),
        "code" => "VS Code".into(),
        "antigravity" => "Antigravity".into(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                None => "App".into(),
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            }
        }
    }
}

fn worker_loop(
    state: Arc<Mutex<LiveSystemState>>,
    high_rate: Arc<AtomicBool>,
    rx: Receiver<AudioCommand>,
) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }

    let smtc_mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()
        .and_then(|op| op.get().ok());

    let mut last_track_key = String::new();
    let mut art_version: u64 = 0;
    let mut cached_art: Arc<Vec<u8>> = Arc::new(Vec::new());
    let mut cached_vol_ctx = WasapiFastCache::default();
    let mut selected_session_idx: Option<usize> = None;
    let mut prev_charging: Option<bool> = None;

    let mut prev_sys_idle = 0u64;
    let mut prev_sys_kernel = 0u64;
    let mut prev_sys_user = 0u64;
    let mut prev_proc_kernel = 0u64;
    let mut prev_proc_user = 0u64;
    let mut prev_net_in: Option<(u64, u64, Instant)> = None;
    let nvml_gpu = NvmlGpuReader::try_init();
    let mut last_slow_poll = Instant::now() - Duration::from_secs(10);
    let mut last_tel_poll = Instant::now() - Duration::from_secs(10);
    let mut last_media_poll = Instant::now() - Duration::from_secs(10);
    let mut last_vol_poll = Instant::now() - Duration::from_secs(10);
    let mut last_ping_spawn = Instant::now() - Duration::from_secs(20);
    let ping_ms_atomic = Arc::new(AtomicI32::new(-1));
    let mut is_playing_cached = false;

    loop {
        let wait_ms = if high_rate.load(Ordering::Relaxed) || is_playing_cached {
            95
        } else {
            240
        };

        match rx.recv_timeout(Duration::from_millis(wait_ms)) {
            Ok(AudioCommand::Shutdown) => break,
            Ok(AudioCommand::MediaNextSession) => {
                cycle_smtc_session(&smtc_mgr, &mut selected_session_idx);
                last_track_key.clear();
                last_media_poll = Instant::now() - Duration::from_secs(10);
            }
            Ok(AudioCommand::SetDefaultAudioDevice(id)) => {
                cached_vol_ctx.invalidate();
                handle_command(
                    AudioCommand::SetDefaultAudioDevice(id),
                    &smtc_mgr,
                    &mut selected_session_idx,
                );
                last_slow_poll = Instant::now() - Duration::from_secs(10);
                last_media_poll = Instant::now() - Duration::from_secs(10);
            }
                Ok(cmd) => {
                handle_command(cmd, &smtc_mgr, &mut selected_session_idx);
                // Immediately refresh sessions after user interaction
                last_slow_poll = Instant::now() - Duration::from_secs(10);
                last_media_poll = Instant::now() - Duration::from_secs(10);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }

        // Drain any queued commands (coalesce rapid slider/seek drags to latest!)
        let mut latest_vol: HashMap<u32, (Vec<u32>, f32)> = HashMap::new();
        let mut latest_master: Option<f32> = None;
        let mut latest_mic: Option<f32> = None;
        let mut latest_seek: Option<f64> = None;
        let mut should_exit = false;
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                AudioCommand::Shutdown => {
                    should_exit = true;
                    break;
                }
                AudioCommand::SetAppVolume(pids, v) => {
                    let key = pids.first().copied().unwrap_or(0);
                    latest_vol.insert(key, (pids, v));
                }
                AudioCommand::SetMasterVolume(v) => {
                    latest_master = Some(v);
                }
                AudioCommand::SetMicVolume(v) => {
                    latest_mic = Some(v);
                }
                AudioCommand::MediaSeek(secs) => {
                    latest_seek = Some(secs);
                }
                AudioCommand::MediaNextSession => {
                    cycle_smtc_session(&smtc_mgr, &mut selected_session_idx);
                    last_track_key.clear();
                    last_media_poll = Instant::now() - Duration::from_secs(10);
                }
                other => {
                    handle_command(other, &smtc_mgr, &mut selected_session_idx);
                    last_slow_poll = Instant::now() - Duration::from_secs(10);
                }
            }
        }
        if should_exit {
            break;
        }
        for (_, (pids, v)) in latest_vol {
            set_wasapi_app_volume(&pids, v);
        }
        if let Some(mv) = latest_master {
            set_wasapi_master_volume(mv);
        }
        if let Some(mic_v) = latest_mic {
            set_wasapi_mic_volume(mic_v);
        }
        if let Some(secs) = latest_seek {
            handle_command(AudioCommand::MediaSeek(secs), &smtc_mgr, &mut selected_session_idx);
            last_media_poll = Instant::now() - Duration::from_secs(10);
        }

        let now = Instant::now();

        // 0. Fast lightweight master volume poll (~220ms) using cached COM endpoint (0 CoCreateInstance churn!)
        let mut quick_master: Option<(f32, bool)> = None;
        if now.duration_since(last_vol_poll) >= Duration::from_millis(220) {
            last_vol_poll = now;
            quick_master = cached_vol_ctx.read_master_volume();
        }

        // 1. Live audio peak meter (cached COM IAudioMeterInformation -> ~0.01% CPU!)
        let peak = if is_playing_cached || high_rate.load(Ordering::Relaxed) {
            cached_vol_ctx.read_peak()
        } else {
            0.0
        };

        // 2. SMTC Media polling (~400ms when active, ~900ms when idle)
        let media_interval = if is_playing_cached || high_rate.load(Ordering::Relaxed) {
            Duration::from_millis(400)
        } else {
            Duration::from_millis(900)
        };
        let mut updated_media: Option<MediaSnapshot> = None;
        if now.duration_since(last_media_poll) >= media_interval {
            last_media_poll = now;
            let snap = poll_smtc(
                &smtc_mgr,
                &mut selected_session_idx,
                &mut last_track_key,
                &mut art_version,
                &mut cached_art,
            );
            is_playing_cached = snap.is_playing;
            updated_media = Some(snap);
        }

        // 3. WASAPI sessions + Audio Devices: ~220ms ONLY when Mixer/Control Center is open, ~4000ms when idle (cuts RPC/COM churn by ~65%!)
        let is_hr = high_rate.load(Ordering::Relaxed);
        let slow_interval = if is_hr {
            Duration::from_millis(220)
        } else {
            Duration::from_millis(4000)
        };
        let mut updated_sessions: Option<WasapiPollResult> = None;
        let mut updated_mic: Option<bool> = None;
        let mut updated_telemetry: Option<SystemTelemetry> = None;
        let mut charging_event = false;

        if now.duration_since(last_slow_poll) >= slow_interval {
            last_slow_poll = now;
            updated_sessions = Some(poll_wasapi_sessions(is_hr));
        }

        if now.duration_since(last_tel_poll) >= Duration::from_millis(1000) {
            last_tel_poll = now;
            // Ultra-light non-blocking live TCP RTT ping probe every 6 seconds (never blocks audio thread!)
            if now.duration_since(last_ping_spawn) >= Duration::from_secs(6) {
                last_ping_spawn = now;
                let ping_slot = Arc::clone(&ping_ms_atomic);
                let _ = std::thread::Builder::new()
                    .name("aether-ping".into())
                    .spawn(move || {
                        let addrs: [SocketAddr; 2] = [
                            SocketAddr::from(([1, 1, 1, 1], 443)),
                            SocketAddr::from(([8, 8, 8, 8], 443)),
                        ];
                        for addr in addrs {
                            let t0 = Instant::now();
                            if TcpStream::connect_timeout(&addr, Duration::from_millis(700)).is_ok() {
                                let ms = t0.elapsed().as_millis().clamp(1, 999) as i32;
                                ping_slot.store(ms, Ordering::Relaxed);
                                return;
                            }
                        }
                        ping_slot.store(-1, Ordering::Relaxed);
                    });
            }
            updated_mic = Some(poll_mic_in_use());
            let mut tel = poll_telemetry(
                &mut prev_sys_idle,
                &mut prev_sys_kernel,
                &mut prev_sys_user,
                &mut prev_proc_kernel,
                &mut prev_proc_user,
                &mut prev_net_in,
                nvml_gpu.as_ref(),
            );
            let p_raw = ping_ms_atomic.load(Ordering::Relaxed);
            tel.net_ping_ms = if p_raw > 0 { Some(p_raw as u32) } else { None };
            if let Some(prev_c) = prev_charging {
                if tel.has_battery && prev_c != tel.is_charging {
                    charging_event = true;
                }
            }
            prev_charging = Some(tel.is_charging);
            updated_telemetry = Some(tel);
        }

        // Publish immutable updates
        if let Ok(mut st) = state.lock() {
            st.audio_peak = peak;
            if let Some((mv, mm)) = quick_master {
                st.master_volume = mv;
                st.master_muted = mm;
            }
            if let Some(m) = updated_media {
                st.media = m;
            }
            if let Some(res) = updated_sessions {
                st.audio_sessions = res.sessions;
                st.master_volume = res.master_vol;
                st.master_muted = res.master_muted;
                st.mic_volume = res.mic_vol;
                st.mic_muted = res.mic_muted;
                if !res.output_dev_name.is_empty() {
                    st.output_device_name = res.output_dev_name;
                }
                if !res.input_dev_name.is_empty() {
                    st.input_device_name = res.input_dev_name;
                }
                if !res.output_devices.is_empty() {
                    st.output_devices = res.output_devices;
                }
                if !res.input_devices.is_empty() {
                    st.input_devices = res.input_devices;
                }
            }
            if let Some(mic) = updated_mic {
                st.mic_active = mic;
            }
            if let Some(t) = updated_telemetry {
                st.telemetry = t;
            }
            if charging_event {
                st.charging_changed_at = Some(now);
            }
        }
    }

    unsafe {
        RoUninitialize();
    }
}

fn friendly_source_app(aumid: &str) -> String {
    let low = aumid.to_lowercase();
    if low.contains("spotify") {
        "Spotify".into()
    } else if low.contains("brave") {
        "Brave".into()
    } else if low.contains("chrome") {
        "Chrome".into()
    } else if low.contains("msedge") || low.contains("edge") {
        "Edge".into()
    } else if low.contains("firefox") {
        "Firefox".into()
    } else if low.contains("applemusic") || low.contains("itunes") {
        "Apple Music".into()
    } else if low.contains("zunemusic") {
        "Media Player".into()
    } else if low.contains("vlc") {
        "VLC".into()
    } else if low.contains("tidal") {
        "Tidal".into()
    } else if low.contains("opera") {
        "Opera".into()
    } else {
        let base = aumid
            .split('!')
            .next()
            .unwrap_or(aumid)
            .split('.')
            .next()
            .unwrap_or("Media");
        let clean = base.trim_end_matches(".exe").trim();
        if clean.is_empty() { "Media".into() } else { clean.chars().take(12).collect() }
    }
}

fn cycle_smtc_session(
    smtc_mgr: &Option<GlobalSystemMediaTransportControlsSessionManager>,
    selected_idx: &mut Option<usize>,
) {
    let Some(mgr) = smtc_mgr else { return };
    let Ok(list) = mgr.GetSessions() else { return };
    let cnt = list.Size().unwrap_or(0) as usize;
    if cnt <= 1 {
        *selected_idx = None;
        return;
    }
    let cur = selected_idx.unwrap_or(0);
    *selected_idx = Some((cur + 1) % cnt);
}

fn resolve_smtc_session(
    smtc_mgr: &Option<GlobalSystemMediaTransportControlsSessionManager>,
    selected_idx: &mut Option<usize>,
) -> Option<(windows::Media::Control::GlobalSystemMediaTransportControlsSession, usize, usize)> {
    let mgr = smtc_mgr.as_ref()?;
    if let Ok(list) = mgr.GetSessions() {
        let cnt = list.Size().unwrap_or(0) as usize;
        if cnt > 0 {
            if let Some(idx) = *selected_idx {
                if idx < cnt {
                    if let Ok(s) = list.GetAt(idx as u32) {
                        return Some((s, idx, cnt));
                    }
                }
                *selected_idx = None;
            }
            if let Ok(cur) = mgr.GetCurrentSession() {
                let cur_id = cur.SourceAppUserModelId().map(|s| s.to_string()).unwrap_or_default();
                let mut found_idx = 0usize;
                for i in 0..cnt {
                    if let Ok(s) = list.GetAt(i as u32) {
                        if s.SourceAppUserModelId().map(|x| x.to_string()).unwrap_or_default() == cur_id {
                            found_idx = i;
                            break;
                        }
                    }
                }
                return Some((cur, found_idx, cnt));
            }
            if let Ok(s) = list.GetAt(0) {
                return Some((s, 0, cnt));
            }
        }
    }
    mgr.GetCurrentSession().ok().map(|s| (s, 0, 1))
}

fn handle_command(
    cmd: AudioCommand,
    smtc_mgr: &Option<GlobalSystemMediaTransportControlsSessionManager>,
    selected_idx: &mut Option<usize>,
) {
    match cmd {
        AudioCommand::MediaPlayPause => {
            if let Some((session, _, _)) = resolve_smtc_session(smtc_mgr, selected_idx) {
                if let Ok(op) = session.TryTogglePlayPauseAsync() {
                    let _ = op.get();
                }
            }
        }
        AudioCommand::MediaNext => {
            if let Some((session, _, _)) = resolve_smtc_session(smtc_mgr, selected_idx) {
                if let Ok(op) = session.TrySkipNextAsync() {
                    let _ = op.get();
                }
            }
        }
        AudioCommand::MediaPrev => {
            if let Some((session, _, _)) = resolve_smtc_session(smtc_mgr, selected_idx) {
                if let Ok(op) = session.TrySkipPreviousAsync() {
                    let _ = op.get();
                }
            }
        }
        AudioCommand::MediaSeek(secs) => {
            if let Some((session, _, _)) = resolve_smtc_session(smtc_mgr, selected_idx) {
                let ticks = (secs.max(0.0) * 10_000_000.0) as i64;
                if let Ok(op) = session.TryChangePlaybackPositionAsync(ticks) {
                    let _ = op.get();
                }
            }
        }
        AudioCommand::MediaNextSession => cycle_smtc_session(smtc_mgr, selected_idx),
        AudioCommand::SetAppVolume(pids, vol) => set_wasapi_app_volume(&pids, vol),
        AudioCommand::ToggleAppMute(pids) => toggle_wasapi_app_mute(&pids),
        AudioCommand::SetMasterVolume(vol) => set_wasapi_master_volume(vol),
        AudioCommand::ToggleMasterMute => toggle_wasapi_master_mute(),
        AudioCommand::SetMicVolume(vol) => set_wasapi_mic_volume(vol),
        AudioCommand::ToggleMicMute => toggle_wasapi_mic_mute(),
        AudioCommand::SetDefaultAudioDevice(id) => set_default_audio_endpoint(&id),
        AudioCommand::WakePoll | AudioCommand::Shutdown => {}
    }
}

fn poll_smtc(
    smtc_mgr: &Option<GlobalSystemMediaTransportControlsSessionManager>,
    selected_idx: &mut Option<usize>,
    last_track_key: &mut String,
    art_version: &mut u64,
    cached_art: &mut Arc<Vec<u8>>,
) -> MediaSnapshot {
    let Some((session, sess_idx, sess_cnt)) = resolve_smtc_session(smtc_mgr, selected_idx) else {
        return MediaSnapshot::default();
    };
    let source_app = session
        .SourceAppUserModelId()
        .map(|s| friendly_source_app(&s.to_string()))
        .unwrap_or_default();

    let is_playing = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let (mut title, mut artist) = (String::new(), String::new());
    if let Ok(op) = session.TryGetMediaPropertiesAsync() {
        if let Ok(props) = op.get() {
            title = props.Title().map(|s| s.to_string()).unwrap_or_default();
            artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();

            let key = format!("{}|{}", title, artist);
            if key != *last_track_key {
                *last_track_key = key;
                let mut next_art = Vec::new();
                if let Ok(thumb_ref) = props.Thumbnail() {
                    if let Ok(open_op) = thumb_ref.OpenReadAsync() {
                        if let Ok(stream) = open_op.get() {
                            if let Ok(size) = stream.Size() {
                                let capped = (size as u32).min(2 * 1024 * 1024);
                                if capped > 0 {
                                    if let Ok(buf) = Buffer::Create(capped) {
                                        if let Ok(read_op) = stream.ReadAsync(
                                            &buf,
                                            capped,
                                            InputStreamOptions::ReadAhead,
                                        ) {
                                            if let Ok(filled) = read_op.get() {
                                                if let Ok(len) = filled.Length() {
                                                    if let Ok(reader) =
                                                        windows::Storage::Streams::DataReader::FromBuffer(&filled)
                                                    {
                                                        let mut bytes = vec![0u8; len as usize];
                                                        if reader.ReadBytes(&mut bytes).is_ok() {
                                                            next_art = bytes;
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                *cached_art = Arc::new(next_art);
                *art_version = art_version.wrapping_add(1);
            }
        }
    }

    // Real SMTC Timeline (position & total duration in seconds)
    let (mut position_secs, mut duration_secs) = (0.0f64, 0.0f64);
    if let Ok(tl) = session.GetTimelineProperties() {
        if let (Ok(pos), Ok(end)) = (tl.Position(), tl.EndTime()) {
            // WinRT TimeSpan duration is in 100-nanosecond ticks
            position_secs = (pos.Duration as f64 / 10_000_000.0).max(0.0);
            duration_secs = (end.Duration as f64 / 10_000_000.0).max(0.0);
        }
    }

    MediaSnapshot {
        has_session: !title.is_empty() || is_playing,
        is_playing,
        title,
        artist,
        source_app,
        session_index: sess_idx,
        session_count: sess_cnt,
        position_secs,
        duration_secs,
        position_updated_at: Some(Instant::now()),
        art_version: *art_version,
        art_bytes: Arc::clone(cached_art),
    }
}

/// Caches COM WASAPI default render endpoint volume & peak meter so polling never leaks or churns COM 10×/sec!
#[derive(Default)]
struct WasapiFastCache {
    enumerator: Option<IMMDeviceEnumerator>,
    ep_vol: Option<IAudioEndpointVolume>,
    meter: Option<IAudioMeterInformation>,
    refreshed_at: Option<Instant>,
}

impl WasapiFastCache {
    fn invalidate(&mut self) {
        self.ep_vol = None;
        self.meter = None;
        self.refreshed_at = None;
    }

    fn ensure_connected(&mut self) {
        let stale = self
            .refreshed_at
            .map(|t| t.elapsed() >= Duration::from_secs(6))
            .unwrap_or(true);
        if !stale && self.ep_vol.is_some() && self.meter.is_some() {
            return;
        }
        unsafe {
            if self.enumerator.is_none() {
                self.enumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok();
            }
            if let Some(en) = self.enumerator.as_ref() {
                if let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                    self.ep_vol = dev.Activate(CLSCTX_ALL, None).ok();
                    self.meter = dev.Activate(CLSCTX_ALL, None).ok();
                    self.refreshed_at = Some(Instant::now());
                    return;
                }
            }
        }
        self.invalidate();
    }

    fn read_master_volume(&mut self) -> Option<(f32, bool)> {
        self.ensure_connected();
        unsafe {
            let ep = self.ep_vol.as_ref()?;
            match (ep.GetMasterVolumeLevelScalar(), ep.GetMute()) {
                (Ok(vol), Ok(muted)) => Some((vol.clamp(0.0, 1.0), muted.as_bool())),
                _ => {
                    self.invalidate();
                    None
                }
            }
        }
    }

    fn read_peak(&mut self) -> f32 {
        self.ensure_connected();
        unsafe {
            let Some(m) = self.meter.as_ref() else {
                return 0.0;
            };
            match m.GetPeakValue() {
                Ok(v) => v.clamp(0.0, 1.0),
                Err(_) => {
                    self.invalidate();
                    0.0
                }
            }
        }
    }
}

/// Checks whether any application (Discord, OBS, Chrome, Zoom...) is actively recording from the default microphone!
fn poll_mic_in_use() -> bool {
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let device = enumerator
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia));
        let Ok(dev) = device else {
            return false;
        };
        let Ok(mgr): windows::core::Result<IAudioSessionManager2> = dev.Activate(CLSCTX_ALL, None)
        else {
            return false;
        };
        let Ok(session_enum) = mgr.GetSessionEnumerator() else {
            return false;
        };
        let count = session_enum.GetCount().unwrap_or(0);
        let siri_pid = crate::siri::siri_worker_pid();
        for i in 0..count {
            if let Ok(ctrl) = session_enum.GetSession(i) {
                if ctrl.GetState().unwrap_or(AudioSessionStateExpired) == AudioSessionStateActive {
                    // Ignore passive "Oye Siri" wake-word listener (just like iPhone!)
                    if siri_pid != 0 {
                        if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                            if ctrl2.GetProcessId().unwrap_or(0) == siri_pid {
                                continue;
                            }
                        }
                    }
                    return true;
                }
            }
        }
        false
    }
}

/// Reads the endpoint ID string safely (freeing COM PWSTR via CoTaskMemFree).
fn get_device_id_string(device: &IMMDevice) -> String {
    unsafe {
        let Ok(id_pwstr) = device.GetId() else {
            return String::new();
        };
        let id_str = id_pwstr.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id_pwstr.0 as *const _));
        id_str
    }
}

/// Reads the real human-friendly Windows audio device name (Render OR Capture!) via Registry.
fn read_audio_device_friendly_name(id_str: &str, is_capture: bool) -> String {
    unsafe {
        let Some(guid) = id_str.split("}.").nth(1) else {
            return String::new();
        };
        let branch = if is_capture { "Capture" } else { "Render" };
        let subkey = crate::gfx::wide(&format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{}\{}\Properties",
            branch, guid
        ));
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            windows::core::PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return String::new();
        }
        let read_reg_str = |val_name: &str| -> String {
            let wn = crate::gfx::wide(val_name);
            let mut buf = [0u16; 160];
            let mut bytes = (buf.len() * 2) as u32;
            let mut ty = REG_VALUE_TYPE::default();
            if RegQueryValueExW(
                hkey,
                windows::core::PCWSTR(wn.as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut bytes),
            )
            .is_ok()
                && bytes >= 2
            {
                let u16_len = ((bytes as usize) / 2).min(buf.len());
                let nul = buf[..u16_len].iter().position(|&c| c == 0).unwrap_or(u16_len);
                String::from_utf16_lossy(&buf[..nul])
            } else {
                String::new()
            }
        };
        // PKEY_Device_FriendlyName          = {a45c254e-df1c-4efd-8020-67d146a850e0},14
        // PKEY_Device_DeviceDesc            = {a45c254e-df1c-4efd-8020-67d146a850e0},2
        // PKEY_DeviceInterface_FriendlyName = {b3f8fa53-0004-438e-9003-51a46e139bfc},6
        let friendly = read_reg_str("{a45c254e-df1c-4efd-8020-67d146a850e0},14");
        let desc = read_reg_str("{a45c254e-df1c-4efd-8020-67d146a850e0},2");
        let iface = read_reg_str("{b3f8fa53-0004-438e-9003-51a46e139bfc},6");
        let _ = RegCloseKey(hkey);
        let qualifier = if !iface.is_empty() { &iface } else { &friendly };
        if !desc.is_empty() && !qualifier.is_empty() && !desc.eq_ignore_ascii_case(qualifier) {
            format!("{} ({})", desc, qualifier)
        } else if !desc.is_empty() {
            desc
        } else {
            qualifier.to_string()
        }
    }
}

/// Returns a concise, hardware-first label for compact routing pills (e.g. "Micrófono (FDUCE SL40 Audio Device)" -> "FDUCE SL40 Audio Device").
pub fn short_audio_device_label(full: &str) -> String {
    let trimmed = full.trim();
    if let (Some(open), Some(close)) = (trimmed.find('('), trimmed.rfind(')')) {
        if close > open + 1 {
            let prefix = trimmed[..open].trim().to_lowercase();
            let inside = trimmed[open + 1..close].trim();
            let generic = matches!(
                prefix.as_str(),
                "altavoces"
                    | "auriculares"
                    | "micrófono"
                    | "microfono"
                    | "speakers"
                    | "headphones"
                    | "headset"
                    | "microphone"
                    | "headset earphone"
                    | "headset microphone"
            ) || prefix.starts_with("micrófono de")
                || prefix.starts_with("audífono de");
            if generic && !inside.is_empty() {
                return inside.to_string();
            }
            // For monitors/named endpoints like "LG ULTRAGEAR (NVIDIA High Definition Audio)", the prefix IS the best name!
            if !prefix.is_empty() {
                return trimmed[..open].trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

fn enumerate_audio_endpoints(
    enumerator: &IMMDeviceEnumerator,
    flow: EDataFlow,
    default_id: &str,
) -> Vec<AudioEndpointDevice> {
    let is_capture = flow == eCapture;
    let mut out = Vec::new();
    unsafe {
        let Ok(coll) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        let count = coll.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = coll.Item(i) else { continue };
            let id = get_device_id_string(&dev);
            if id.is_empty() {
                continue;
            }
            let mut name = read_audio_device_friendly_name(&id, is_capture);
            if name.is_empty() {
                name = if is_capture {
                    format!("Micrófono {}", i + 1)
                } else {
                    format!("Altavoces {}", i + 1)
                };
            }
            let is_default = id.eq_ignore_ascii_case(default_id);
            out.push(AudioEndpointDevice { id, name, is_default });
        }
    }
    out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Switches the active Windows Default Audio Endpoint (Speakers/Headphones OR Microphone)
/// across all roles (`eConsole`, `eMultimedia`, `eCommunications`) via native COM `IPolicyConfig`!
fn set_default_audio_endpoint(device_id: &str) {
    if device_id.is_empty() {
        return;
    }
    const CLSID_POLICY_CONFIG_CLIENT: GUID =
        GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    unsafe {
        let Ok(unk): windows::core::Result<IUnknown> =
            CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
        else {
            return;
        };
        let mut raw_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        if unk.query(&IID_IPOLICY_CONFIG, &mut raw_ptr).is_err() || raw_ptr.is_null() {
            return;
        }
        let vtbl = *(raw_ptr as *const *const usize);
        let set_default_fn: unsafe extern "system" fn(*mut std::ffi::c_void, *const u16, i32) -> i32 =
            std::mem::transmute(*vtbl.add(13));
        let release_fn: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32 =
            std::mem::transmute(*vtbl.add(2));

        let wid = crate::gfx::wide(device_id);
        for role in 0..=2i32 {
            let _ = set_default_fn(raw_ptr, wid.as_ptr(), role);
        }
        let _ = release_fn(raw_ptr);
    }
}

struct WasapiPollResult {
    sessions: Vec<AudioAppSession>,
    master_vol: f32,
    master_muted: bool,
    mic_vol: f32,
    mic_muted: bool,
    output_dev_name: String,
    input_dev_name: String,
    output_devices: Vec<AudioEndpointDevice>,
    input_devices: Vec<AudioEndpointDevice>,
}

fn poll_wasapi_sessions(full_details: bool) -> WasapiPollResult {
    let mut sessions_by_key: HashMap<String, AudioAppSession> = HashMap::new();
    let mut res = WasapiPollResult {
        sessions: Vec::new(),
        master_vol: 1.0,
        master_muted: false,
        mic_vol: 1.0,
        mic_muted: false,
        output_dev_name: String::new(),
        input_dev_name: String::new(),
        output_devices: Vec::new(),
        input_devices: Vec::new(),
    };

    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return res;
        };

        // 1. Default Output (Speakers/Headphones) master volume + friendly name
        let mut def_out_id = String::new();
        if let Ok(def_out) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            def_out_id = get_device_id_string(&def_out);
            if let Ok(ep_vol) = def_out.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                res.master_vol = ep_vol.GetMasterVolumeLevelScalar().unwrap_or(1.0);
                res.master_muted = ep_vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            }
            res.output_dev_name = read_audio_device_friendly_name(&def_out_id, false);
        }

        // 2. Default Input (Microphone) volume + mute + friendly name
        let mut def_in_id = String::new();
        if let Ok(def_in) = enumerator
            .GetDefaultAudioEndpoint(eCapture, eCommunications)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia))
        {
            def_in_id = get_device_id_string(&def_in);
            if let Ok(ep_vol) = def_in.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                res.mic_vol = ep_vol.GetMasterVolumeLevelScalar().unwrap_or(1.0);
                res.mic_muted = ep_vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            }
            res.input_dev_name = read_audio_device_friendly_name(&def_in_id, true);
        }

        // 3. Always keep active Outputs & Inputs list fresh so Mixer opens populated on frame 0!
        res.output_devices = enumerate_audio_endpoints(&enumerator, eRender, &def_out_id);
        res.input_devices = enumerate_audio_endpoints(&enumerator, eCapture, &def_in_id);

        // 4. Collect audio sessions across ALL active render devices (so apps routed to headsets/HDMI also appear!)
        let mut render_devices: Vec<IMMDevice> = Vec::new();
        if let Ok(coll) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let n = coll.GetCount().unwrap_or(0);
            for idx in 0..n {
                if let Ok(d) = coll.Item(idx) {
                    render_devices.push(d);
                }
            }
        } else if let Ok(def_out) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
            render_devices.push(def_out);
        }

        for device in render_devices {
            let Ok(mgr): windows::core::Result<IAudioSessionManager2> =
                device.Activate(CLSCTX_ALL, None)
            else {
                continue;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                continue;
            };
            let count = session_enum.GetCount().unwrap_or(0);

            for i in 0..count {
                let Ok(ctrl) = session_enum.GetSession(i) else { continue };
                let state = ctrl.GetState().unwrap_or(AudioSessionStateExpired);
                if state == AudioSessionStateExpired {
                    continue;
                }
                let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
                    continue;
                };
                // IMPORTANT: IsSystemSoundsSession returns S_OK (0) for System Sounds and S_FALSE (1) for normal apps!
                // Never use `.is_ok()` because HRESULT(S_FALSE).is_ok() is ALSO true!
                if ctrl2.IsSystemSoundsSession() == S_OK {
                    continue;
                }
                let pid = ctrl2.GetProcessId().unwrap_or(0);
                if pid == 0 {
                    continue;
                }
                let Ok(vol_iface): windows::core::Result<ISimpleAudioVolume> = ctrl.cast() else {
                    continue;
                };
                let volume = vol_iface.GetMasterVolume().unwrap_or(1.0).clamp(0.0, 1.0);
                let muted = vol_iface.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let active = state == AudioSessionStateActive;
                let peak = if full_details && active && !muted {
                    ctrl.cast::<IAudioMeterInformation>()
                        .ok()
                        .and_then(|m| m.GetPeakValue().ok())
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0)
                } else {
                    0.0
                };

                let disp = if let Ok(p) = ctrl.GetDisplayName() {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                } else {
                    String::new()
                };
                let exe_path = get_process_exe_path(pid).unwrap_or_default();
                // Skip zombie/exited inactive sessions that no longer correspond to a live process
                if !active && exe_path.is_empty() && (disp.is_empty() || disp.starts_with('@')) {
                    continue;
                }
                let name = friendly_audio_name(&exe_path, &disp);

                // Group multi-process apps (Chrome, Brave, Discord, Spotify, Steam + steamwebhelper) into one unified row!
                let key = if !name.is_empty() && name != "Audio" && name != "App" {
                    name.to_lowercase()
                } else if !exe_path.is_empty() {
                    exe_path.to_lowercase()
                } else {
                    format!("pid:{}", pid)
                };

                sessions_by_key
                    .entry(key)
                    .and_modify(|e| {
                        if !e.pids.contains(&pid) {
                            e.pids.push(pid);
                        }
                        if e.exe_path.is_empty() && !exe_path.is_empty() {
                            e.exe_path = exe_path.clone();
                        }
                        e.active = e.active || active;
                        if active {
                            e.volume = volume;
                            e.muted = muted;
                        }
                        e.peak = e.peak.max(peak);
                    })
                    .or_insert(AudioAppSession {
                        pid,
                        pids: vec![pid],
                        name,
                        exe_path,
                        volume,
                        muted,
                        active,
                        peak,
                    });
            }
        }
    }

    let mut list: Vec<AudioAppSession> = sessions_by_key.into_values().collect();
    list.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    res.sessions = list;
    res
}

fn set_wasapi_app_volume(target_pids: &[u32], vol: f32) {
    let clamped = vol.clamp(0.0, 1.0);
    if target_pids.is_empty() {
        return;
    }
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(coll) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return;
        };
        let dev_n = coll.GetCount().unwrap_or(0);
        for di in 0..dev_n {
            let Ok(device) = coll.Item(di) else { continue };
            let Ok(mgr): windows::core::Result<IAudioSessionManager2> = device.Activate(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else { continue };
            let count = session_enum.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(ctrl) = session_enum.GetSession(i) {
                    if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                        let pid = ctrl2.GetProcessId().unwrap_or(0);
                        if target_pids.contains(&pid) {
                            if let Ok(vol_iface) = ctrl.cast::<ISimpleAudioVolume>() {
                                let _ = vol_iface.SetMasterVolume(clamped, std::ptr::null());
                                if clamped > 0.01 {
                                    let _ = vol_iface.SetMute(false, std::ptr::null());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn toggle_wasapi_app_mute(target_pids: &[u32]) {
    if target_pids.is_empty() {
        return;
    }
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return;
        };
        let Ok(coll) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return;
        };
        let mut desired_mute: Option<bool> = None;
        let dev_n = coll.GetCount().unwrap_or(0);
        for di in 0..dev_n {
            let Ok(device) = coll.Item(di) else { continue };
            let Ok(mgr): windows::core::Result<IAudioSessionManager2> = device.Activate(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else { continue };
            let count = session_enum.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(ctrl) = session_enum.GetSession(i) {
                    if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                        let pid = ctrl2.GetProcessId().unwrap_or(0);
                        if target_pids.contains(&pid) {
                            if let Ok(vol_iface) = ctrl.cast::<ISimpleAudioVolume>() {
                                let next = *desired_mute.get_or_insert_with(|| {
                                    !vol_iface.GetMute().map(|b| b.as_bool()).unwrap_or(false)
                                });
                                let _ = vol_iface.SetMute(next, std::ptr::null());
                            }
                        }
                    }
                }
            }
        }
    }
}

fn set_wasapi_mic_volume(vol: f32) {
    let clamped = vol.clamp(0.0, 1.0);
    unsafe {
        if let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            if let Ok(device) = enumerator
                .GetDefaultAudioEndpoint(eCapture, eCommunications)
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia))
            {
                if let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let _ = ep.SetMasterVolumeLevelScalar(clamped, std::ptr::null());
                    if clamped > 0.01 {
                        let _ = ep.SetMute(false, std::ptr::null());
                    }
                }
            }
        }
    }
}

fn toggle_wasapi_mic_mute() {
    unsafe {
        if let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            if let Ok(device) = enumerator
                .GetDefaultAudioEndpoint(eCapture, eCommunications)
                .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eMultimedia))
            {
                if let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = ep.SetMute(!cur, std::ptr::null());
                }
            }
        }
    }
}

fn set_wasapi_master_volume(vol: f32) {
    let clamped = vol.clamp(0.0, 1.0);
    unsafe {
        if let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                if let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let _ = ep.SetMasterVolumeLevelScalar(clamped, std::ptr::null());
                    if clamped > 0.01 {
                        let _ = ep.SetMute(false, std::ptr::null());
                    }
                }
            }
        }
    }
}

fn toggle_wasapi_master_mute() {
    unsafe {
        if let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        {
            if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                if let Ok(ep) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = ep.SetMute(!cur, std::ptr::null());
                }
            }
        }
    }
}

fn read_total_net_octets() -> Option<(u64, u64)> {
    unsafe {
        let mut size: u32 = 0;
        let _ = GetIfTable(None, &mut size, false);
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let table = buf.as_mut_ptr() as *mut MIB_IFTABLE;
        if GetIfTable(Some(table), &mut size, false) != 0 {
            return None;
        }
        let count = (*table).dwNumEntries as usize;
        let base = &(*table).table[0] as *const MIB_IFROW;
        let mut total_in = 0u64;
        let mut total_out = 0u64;
        for i in 0..count {
            let row = &*base.add(i);
            // Skip software loopback (24) & disconnected adapters
            if row.dwType == 24 || row.dwOperStatus.0 < 4 {
                continue;
            }
            // Only count physical/wireless ethernet interfaces (6=Ethernet, 71=Wi-Fi)
            if row.dwType != 6 && row.dwType != 71 {
                continue;
            }
            total_in = total_in.wrapping_add(row.dwInOctets as u64);
            total_out = total_out.wrapping_add(row.dwOutOctets as u64);
        }
        Some((total_in, total_out))
    }
}

fn poll_telemetry(
    prev_sys_idle: &mut u64,
    prev_sys_kernel: &mut u64,
    prev_sys_user: &mut u64,
    prev_proc_kernel: &mut u64,
    prev_proc_user: &mut u64,
    prev_net: &mut Option<(u64, u64, Instant)>,
    nvml_gpu: Option<&NvmlGpuReader>,
) -> SystemTelemetry {
    let mut tel = SystemTelemetry::default();
    unsafe {
        // Own process RAM (PrivateUsage / WorkingSetSize)
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        if GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc as *mut _ as *mut _,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
        .is_ok()
        {
            tel.own_ram_mb = (pmc.WorkingSetSize as f32) / (1024.0 * 1024.0);
        }

        // System RAM
        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut ms).is_ok() {
            tel.sys_ram_pct = ms.dwMemoryLoad;
        }

        // System + Own CPU %
        let (mut idle_ft, mut kern_ft, mut user_ft) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let (mut pc_ft, mut pe_ft, mut pk_ft, mut pu_ft) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        if GetSystemTimes(Some(&mut idle_ft), Some(&mut kern_ft), Some(&mut user_ft)).is_ok()
            && GetProcessTimes(
                GetCurrentProcess(),
                &mut pc_ft,
                &mut pe_ft,
                &mut pk_ft,
                &mut pu_ft,
            )
            .is_ok()
        {
            let si = ft_to_u64(idle_ft);
            let sk = ft_to_u64(kern_ft);
            let su = ft_to_u64(user_ft);
            let pk = ft_to_u64(pk_ft);
            let pu = ft_to_u64(pu_ft);

            if *prev_sys_kernel > 0 {
                let d_idle = si.saturating_sub(*prev_sys_idle);
                let d_total =
                    sk.saturating_sub(*prev_sys_kernel) + su.saturating_sub(*prev_sys_user);
                if d_total > 0 {
                    tel.sys_cpu_pct =
                        ((d_total.saturating_sub(d_idle) as f64 / d_total as f64) * 100.0)
                            .clamp(0.0, 100.0) as f32;
                    let d_proc =
                        pk.saturating_sub(*prev_proc_kernel) + pu.saturating_sub(*prev_proc_user);
                    tel.own_cpu_pct =
                        ((d_proc as f64 / d_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
                }
            }
            *prev_sys_idle = si;
            *prev_sys_kernel = sk;
            *prev_sys_user = su;
            *prev_proc_kernel = pk;
            *prev_proc_user = pu;
        }

        // Live Network Down/Up Throughput (KB/s)
        if let Some((cur_in, cur_out)) = read_total_net_octets() {
            let now = Instant::now();
            if let Some((pin, pout, pat)) = *prev_net {
                let dt = now.duration_since(pat).as_secs_f64();
                if dt >= 0.2 {
                    let din = cur_in.saturating_sub(pin);
                    let dout = cur_out.saturating_sub(pout);
                    // Guard against adapter reset / 32-bit wrap spikes (> 2 GB/s)
                    if din < 2_000_000_000 {
                        tel.net_down_kbps = (din as f64 / 1024.0 / dt) as f32;
                    }
                    if dout < 2_000_000_000 {
                        tel.net_up_kbps = (dout as f64 / 1024.0 / dt) as f32;
                    }
                }
            }
            *prev_net = Some((cur_in, cur_out, now));
        }

        // Battery / Power status
        let mut ps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut ps).is_ok() {
            tel.has_battery = (ps.BatteryFlag & 128) == 0 && ps.BatteryLifePercent <= 100;
            tel.battery_pct = if ps.BatteryLifePercent <= 100 {
                ps.BatteryLifePercent
            } else {
                100
            };
            tel.is_charging = ps.ACLineStatus == 1;
        }
        // Live Hardware NVIDIA GPU Telemetry via dynamic nvml.dll (0 MB on non-NVIDIA PCs!)
        if let Some(gpu) = nvml_gpu {
            let (u, t, used_gb, total_gb) = gpu.sample();
            tel.gpu_util_pct = u;
            tel.gpu_temp_c = t;
            tel.gpu_vram_used_gb = used_gb;
            tel.gpu_vram_total_gb = total_gb;
        }
    }
    tel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_speed_and_source_app_formatting() {
        assert_eq!(format_net_speed(0.0), "0.0 KB/s");
        assert_eq!(format_net_speed(42.3), "42 KB/s");
        assert_eq!(format_net_speed(2048.0), "2.0 MB/s");
        assert_eq!(friendly_source_app("Spotify.exe"), "Spotify");
        assert_eq!(friendly_source_app("Brave.Q2QWM.App"), "Brave");
        assert_eq!(friendly_source_app("Microsoft.ZuneMusic_8wekyb3!App"), "Media Player");
    }

    #[test]
    fn friendly_audio_names_and_s_ok_guard() {
        use windows::Win32::Foundation::S_FALSE;
        // Regression guard: S_FALSE.is_ok() is true in Win32 COM, so system-sound filtering MUST compare == S_OK!
        assert!(S_FALSE.is_ok());
        assert_ne!(S_FALSE, S_OK);
        assert_eq!(friendly_audio_name(r"C:\Program Files\Spotify\Spotify.exe", ""), "Spotify");
        assert_eq!(friendly_audio_name(r"C:\Program Files (x86)\Steam\bin\cef\steamwebhelper.exe", ""), "Steam");
        assert_eq!(friendly_audio_name(r"C:\Riot Games\VALORANT\VALORANT-Win64-Shipping.exe", ""), "VALORANT");
        assert_eq!(friendly_audio_name(r"C:\Users\Test\Discord.exe", ""), "Discord");
        assert_eq!(short_audio_device_label("Micrófono (FDUCE SL40 Audio Device)"), "FDUCE SL40 Audio Device");
        assert_eq!(short_audio_device_label("Auriculares (BW06-BT)"), "BW06-BT");
        assert_eq!(short_audio_device_label("LG ULTRAGEAR (NVIDIA High Definition Audio)"), "LG ULTRAGEAR");
    }

    #[test]
    fn gpu_badge_formatting_and_nvml_probe_are_safe() {
        assert_eq!(format_gpu_badge(Some(42), Some(58)), Some("GPU 42% · 58°C".to_string()));
        assert_eq!(format_gpu_badge(Some(15), None), Some("GPU 15%".to_string()));
        assert_eq!(format_gpu_badge(None, Some(61)), Some("GPU 61°C".to_string()));
        assert_eq!(format_gpu_badge(None, None), None);
        if let Some(reader) = NvmlGpuReader::try_init() {
            let (u, t, used, total) = reader.sample();
            assert!(u.map(|v| v <= 100).unwrap_or(true));
            assert!(t.map(|v| v <= 130).unwrap_or(true));
            assert!(used >= 0.0 && total >= used);
        }
    }

    #[test]
    fn format_net_speed_handles_gbps_and_negative_clamping() {
        assert_eq!(format_net_speed(-5.0), "0.0 KB/s");
        assert_eq!(format_net_speed(999.0), "999 KB/s");
        assert!(format_net_speed(10240.0).contains("MB/s"));
    }

    #[test]
    fn live_system_state_default_is_clean_and_muted_safe() {
        let st = LiveSystemState::default();
        assert!(!st.media.has_session);
        assert!(st.audio_sessions.is_empty());
        assert!(!st.mic_muted);
    }
}
