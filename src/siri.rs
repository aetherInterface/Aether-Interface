use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crate::config::{tr, Language};
use crate::net_data::{url_encode_simple, winhttp_get};
use crate::shared::PowerPlan;
use crate::shell::launch_path;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Global PID of the active `aether-siri.exe` worker so `media_audio::is_mic_active` ignores
/// passive wake-word listening (just like iPhone — orange mic dot only lights up for real apps!).
static SIRI_WORKER_PID: AtomicU32 = AtomicU32::new(0);

pub fn siri_worker_pid() -> u32 {
    SIRI_WORKER_PID.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiriPhase {
    Idle,
    Listening,
    Responding,
    Error,
}

/// Live UI snapshot rendered by the Dynamic Island Apple Intelligence Siri Orb at 240 FPS.
#[derive(Debug, Clone)]
pub struct SiriUiState {
    pub enabled: bool,
    pub ready: bool,
    pub culture: String,
    pub phase: SiriPhase,
    pub audio_level: f32, // 0.0..=1.0 smoothed voice energy
    pub transcript: String,
    pub reply: String,
    pub accent_rgb: [u8; 3],
    pub reply_until: Option<Instant>,
}

impl Default for SiriUiState {
    fn default() -> Self {
        Self {
            enabled: false,
            ready: false,
            culture: String::new(),
            phase: SiriPhase::Idle,
            audio_level: 0.0,
            transcript: String::new(),
            reply: String::new(),
            accent_rgb: [96, 165, 250],
            reply_until: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum SiriEvent {
    Ready(String),
    Wake,
    Partial(String),
    AudioLevel(f32),
    Command(String),
    Timeout,
    SpeakDone,
    Error(String),
}

pub struct SiriService {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    rx: Option<Receiver<SiriEvent>>,
    pub ui: SiriUiState,
    voice_reply: bool,
    wake_enabled: bool,
    sensitivity: u8,
    cached_apps: Vec<String>,
    last_culture: String,
    joke_idx: usize,
}

impl SiriService {
    pub fn new(enabled: bool, wake_word: bool, sensitivity: u8, voice_reply: bool, lang: Language) -> Self {
        let mut svc = Self {
            child: None,
            stdin: None,
            rx: None,
            ui: SiriUiState {
                enabled,
                ..Default::default()
            },
            voice_reply,
            wake_enabled: enabled && wake_word,
            sensitivity: sensitivity.min(2),
            cached_apps: Vec::new(),
            last_culture: culture_for_lang(lang).to_string(),
            joke_idx: 0,
        };
        if enabled {
            svc.start_worker(lang);
        }
        svc
    }

    pub fn sync_config(&mut self, enabled: bool, wake_word: bool, sensitivity: u8, voice_reply: bool, lang: Language) {
        self.ui.enabled = enabled;
        self.voice_reply = voice_reply;
        self.wake_enabled = enabled && wake_word;
        self.sensitivity = sensitivity.min(2);
        let target_culture = culture_for_lang(lang);

        if !enabled {
            self.stop_worker();
            self.ui.phase = SiriPhase::Idle;
            self.ui.ready = false;
            self.ui.audio_level = 0.0;
            return;
        }

        if self.child.is_none() || self.last_culture != target_culture {
            self.stop_worker();
            self.last_culture = target_culture.to_string();
            self.start_worker(lang);
        } else {
            self.send_raw(if voice_reply { "VOICE:1" } else { "VOICE:0" });
            self.send_raw(&format!("SENS:{}", self.sensitivity));
            self.send_raw(if self.wake_enabled { "WAKE:1" } else { "WAKE:0" });
        }
    }

    fn start_worker(&mut self, lang: Language) {
        let Some(exe) = resolve_siri_worker_exe() else {
            self.ui.phase = SiriPhase::Error;
            self.ui.reply = tr(
                lang,
                "Falta el motor local aether-siri.exe",
                "Local aether-siri.exe engine not found",
            )
            .to_string();
            return;
        };

        let culture = culture_for_lang(lang);
        let spawned = Command::new(&exe)
            .arg(culture)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();

        let Ok(mut child) = spawned else {
            self.ui.phase = SiriPhase::Error;
            self.ui.reply = tr(lang, "No se pudo iniciar Siri", "Could not start Siri worker").to_string();
            return;
        };

        SIRI_WORKER_PID.store(child.id(), Ordering::Relaxed);
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let (tx, rx) = mpsc::channel();

        if let Some(out) = stdout {
            std::thread::spawn(move || {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    if let Some((tag, val)) = line.split_once('|') {
                        let ev = match tag {
                            "READY" => SiriEvent::Ready(val.to_string()),
                            "WAKE" => SiriEvent::Wake,
                            "PARTIAL" => SiriEvent::Partial(val.to_string()),
                            "LVL" => {
                                let v = val.parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
                                SiriEvent::AudioLevel(v)
                            }
                            "CMD" => SiriEvent::Command(val.to_string()),
                            "TIMEOUT" => SiriEvent::Timeout,
                            "SPEAK_DONE" => SiriEvent::SpeakDone,
                            "ERROR" => SiriEvent::Error(val.to_string()),
                            _ => continue,
                        };
                        if tx.send(ev).is_err() {
                            break;
                        }
                    }
                }
            });
        }

        self.child = Some(child);
        self.stdin = stdin;
        self.rx = Some(rx);
        self.send_raw(if self.voice_reply { "VOICE:1" } else { "VOICE:0" });
        self.send_raw(&format!("SENS:{}", self.sensitivity));
        self.send_raw(if self.wake_enabled { "WAKE:1" } else { "WAKE:0" });
        if !self.cached_apps.is_empty() {
            let apps = self.cached_apps.clone();
            self.send_apps_list(&apps);
        }
    }

    pub fn stop_worker(&mut self) {
        self.send_raw("QUIT");
        self.stdin = None;
        self.rx = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        SIRI_WORKER_PID.store(0, Ordering::Relaxed);
    }

    /// Manually wakes Siri (e.g. `Ctrl + Alt + Space` or clicking the Siri Orb in Dynamic Island).
    pub fn trigger_listen(&mut self, lang: Language) {
        if self.child.is_none() {
            self.ui.enabled = true;
            self.start_worker(lang);
        }
        self.ui.phase = SiriPhase::Listening;
        self.ui.transcript.clear();
        self.ui.reply = tr(lang, "Te escucho...", "Listening...").to_string();
        self.ui.reply_until = None;
        self.send_raw("LISTEN");
    }

    pub fn cancel(&mut self) {
        self.send_raw("CANCEL");
        self.ui.phase = SiriPhase::Idle;
        self.ui.audio_level = 0.0;
        self.ui.reply_until = None;
    }

    /// Feeds dynamically discovered installed apps on this PC into the offline CFG voice grammar!
    pub fn set_installed_apps(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        self.cached_apps = names.to_vec();
        self.send_apps_list(names);
    }

    fn send_apps_list(&mut self, names: &[String]) {
        let joined: String = names
            .iter()
            .take(64)
            .map(|n| n.replace('|', " ").replace('\n', " ").trim().to_string())
            .filter(|n| n.len() >= 3 && n.len() <= 24)
            .collect::<Vec<_>>()
            .join("|");
        if !joined.is_empty() {
            self.send_raw(&format!("APPS:{}", joined));
        }
    }

    pub fn speak_and_show(&mut self, transcript: &str, reply: &str, accent: [u8; 3], speak: bool) {
        if !transcript.is_empty() {
            self.ui.transcript = transcript.to_string();
        }
        self.ui.reply = reply.to_string();
        self.ui.accent_rgb = accent;
        self.ui.phase = SiriPhase::Responding;
        self.ui.audio_level = 0.18;
        let hold_secs = (3.6 + (reply.len() as f32 * 0.035)).clamp(3.8, 7.5);
        self.ui.reply_until = Some(Instant::now() + Duration::from_secs_f32(hold_secs));
        if speak && self.voice_reply {
            let clean = strip_symbols_for_tts(reply);
            if !clean.is_empty() {
                self.send_raw(&format!("SPEAK:{}", clean));
            }
        }
    }

    pub fn next_joke(&mut self, lang: Language) -> &'static str {
        const JOKES_ES: &[&str] = &[
            "¿Qué le dice un bit a otro? Nos vemos en el bus.",
            "¿Por qué los programadores confunden Halloween con Navidad? Porque OCT 31 es igual a DEC 25.",
            "¿Qué hace una abeja en el gimnasio? Zum-ba.",
            "¿Cuál es el café más peligroso del mundo? El ex-preso.",
            "Había un perro llamado Pegamento, se cayó y se pegó.",
            "¿Por qué el libro de matemáticas estaba triste? Porque tenía demasiados problemas.",
            "¿Qué le dice una impresora a otra? ¿Esa hoja es tuya o es impresión mía?",
            "¿Cómo se llama el campeón de buceo japonés? Tokofondo.",
        ];
        const JOKES_EN: &[&str] = &[
            "Why do programmers prefer dark mode? Because light attracts bugs.",
            "Why did the computer go to the doctor? Because it caught a byte.",
            "I told my computer I needed a break, and now it won't stop sending me Kit-Kat ads.",
            "Why was the math book sad? It had too many problems.",
            "What do you call a bear with no teeth? A gummy bear.",
        ];
        let list = match lang {
            Language::Es => JOKES_ES,
            Language::En => JOKES_EN,
        };
        let j = list[self.joke_idx % list.len()];
        self.joke_idx = self.joke_idx.wrapping_add(1);
        j
    }

    /// Drains pending events from the background speech worker (returns raw recognized commands to execute).
    pub fn poll_events(&mut self, lang: Language) -> (Vec<String>, bool) {
        let mut commands = Vec::new();
        let mut ui_changed = false;

        if let Some(rx) = self.rx.as_ref() {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    SiriEvent::Ready(cult) => {
                        self.ui.ready = true;
                        self.ui.culture = cult;
                        if self.ui.phase == SiriPhase::Error {
                            self.ui.phase = SiriPhase::Idle;
                        }
                        ui_changed = true;
                    }
                    SiriEvent::Wake => {
                        self.ui.phase = SiriPhase::Listening;
                        self.ui.transcript.clear();
                        self.ui.reply = tr(lang, "Te escucho...", "Listening...").to_string();
                        self.ui.reply_until = None;
                        self.ui.audio_level = 0.25;
                        ui_changed = true;
                    }
                    SiriEvent::Partial(txt) => {
                        self.ui.transcript = txt;
                        ui_changed = true;
                    }
                    SiriEvent::AudioLevel(lvl) => {
                        // Smooth 240 Hz voice energy envelope
                        self.ui.audio_level = self.ui.audio_level * 0.45 + lvl * 0.55;
                        ui_changed = true;
                    }
                    SiriEvent::Command(cmd) => {
                        self.ui.transcript = cmd.clone();
                        commands.push(cmd);
                        ui_changed = true;
                    }
                    SiriEvent::Timeout => {
                        if self.ui.phase == SiriPhase::Listening {
                            self.ui.phase = SiriPhase::Idle;
                            self.ui.audio_level = 0.0;
                            ui_changed = true;
                        }
                    }
                    SiriEvent::SpeakDone => {
                        self.ui.audio_level = 0.0;
                        ui_changed = true;
                    }
                    SiriEvent::Error(err) => {
                        self.ui.ready = false;
                        self.ui.phase = SiriPhase::Error;
                        self.ui.reply = if err == "NO_RECOGNIZER" {
                            tr(
                                lang,
                                "Instala el paquete de Voz de Windows (Español) en Configuración",
                                "Install a Windows Speech language pack in Windows Settings",
                            )
                            .to_string()
                        } else {
                            err
                        };
                        self.ui.reply_until = Some(Instant::now() + Duration::from_secs(6));
                        ui_changed = true;
                    }
                }
            }
        }

        // Auto-return to idle after reply timer expires
        if let Some(until) = self.ui.reply_until {
            if Instant::now() >= until {
                self.ui.reply_until = None;
                self.ui.phase = SiriPhase::Idle;
                self.ui.audio_level = 0.0;
                ui_changed = true;
            }
        }

        (commands, ui_changed)
    }

    fn send_raw(&mut self, msg: &str) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{}", msg);
            let _ = stdin.flush();
        }
    }
}

impl Drop for SiriService {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn culture_for_lang(lang: Language) -> &'static str {
    match lang {
        Language::Es => "es-ES",
        Language::En => "en-US",
    }
}

fn resolve_siri_worker_exe() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidates = [
                dir.join("aether-siri.exe"),
                dir.join("..").join("release").join("aether-siri.exe"),
            ];
            for c in candidates {
                if c.exists() {
                    return Some(c);
                }
            }
        }
    }
    let dev = Path::new("target").join("release").join("aether-siri.exe");
    if dev.exists() {
        return Some(dev);
    }
    None
}

fn strip_symbols_for_tts(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            c.is_alphanumeric()
                || c.is_whitespace()
                || matches!(c, ',' | '.' | ':' | '%' | '°' | '¡' | '!' | '¿' | '?' | '-' | '+' | '/')
        })
        .collect::<String>()
        .trim()
        .to_string()
}

// ============================================================================
//  COMPREHENSIVE LOCAL iPHONE / macOS SIRI COMMAND PARSER (100+ LOCAL INTENTS)
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub enum SearchEngine {
    Google,
    YouTube,
    Wikipedia,
    Spotify,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SiriIntent {
    // 🎵 Music & Songs
    PlaySong { query: String, force_youtube: bool },
    MediaPlayPause,
    MediaNext,
    MediaPrev,
    MediaWhatIsPlaying,
    MediaSwitchPlayer,

    // 🔊 Per-App Volume, Master Volume, Mic & Audio Output Switching
    AppVolumeDelta { app_query: String, delta: f32 },
    AppVolumeSet { app_query: String, pct: f32 },
    AppMute { app_query: String },
    MasterVolumeDelta(f32),
    MasterVolumeSet(f32),
    MasterMute,
    MicVolumeDelta(f32),
    MicVolumeSet(f32),
    MicMute,
    SwitchAudioOutput(String),

    // 🚀 Apps & Windows
    OpenApp(String),
    CloseApp(String),
    SnapWindow(u8), // 0=left, 1=right, 2=max, 3=center
    MinimizeActiveWindow,
    ShowDesktop,

    // ⏱️ Timers, Stopwatch, Clock & Date
    StartTimer(u64),
    PauseTimer,
    CancelTimer,
    QueryTimer,
    StopwatchStart,
    StopwatchStop,
    StopwatchLap,
    StopwatchReset,
    TellTime,
    TellDate,

    // 🌤️ Weather, Stocks, Notes & Reminders (Live iPhone Widgets!)
    TellWeather,
    TellStocks,
    AddReminder(String),
    ListReminders,
    ClearDoneReminders,
    AddNote(String),

    // 💻 Aether Shell & PC System Control
    LockPc,
    ChangeWallpaper(Option<String>),
    ToggleWidgets(Option<bool>),
    ToggleDock(Option<bool>),
    ToggleTaskbar(Option<bool>),
    ToggleZenMode(Option<bool>),
    ToggleCaffeine(Option<bool>),
    ToggleDoNotDisturb(Option<bool>),
    ToggleNightShift(Option<bool>),
    ToggleGameMode(Option<bool>),
    OpenControlCenter,
    OpenMissionControl,
    ToggleTrayPopover,
    SetPowerPlan(PowerPlan),
    BrightnessSet(u8),
    BrightnessDelta(i8),
    TakeScreenshot,
    OpenSpotlight,
    OpenLaunchpad,
    OpenSettings,
    OpenColorPicker,
    OpenClipboard,
    ToggleTempUnit(Option<bool>),
    TileSideBySide,
    ToggleHotCorners(Option<bool>),
    SystemStatus,
    BatteryStatus,
    EmptyRecycleBin,
    SleepPc,

    // 🧮 Math, Web Search & Classic iPhone Siri Fun
    MathCalc(f64, String),
    WebSearch { query: String, engine: SearchEngine },
    FlipCoin,
    RollDice,
    RandomNumber(i32, i32),
    TellJoke,
    Greeting,
    Thanks,
    HelpCapabilities,
    Cancel,
    Unknown(String),
}

/// Accent-insensitive & punctuation-free lowercasing for ultra-reliable Spanish + English voice matching.
pub fn normalize_voice(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.to_lowercase().chars() {
        let mapped = match ch {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            '¿' | '?' | '¡' | '!' | ',' | '.' | ';' | '"' | '\'' => ' ',
            _ => ch,
        };
        out.push(mapped);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_leading_wake(norm: &str) -> String {
    for p in [
        "oye siri ",
        "hey siri ",
        "hola siri ",
        "oye aether ",
        "hey aether ",
        "siri ",
    ] {
        if let Some(rest) = norm.strip_prefix(p) {
            return rest.trim().to_string();
        }
    }
    norm.to_string()
}

/// Parses Spanish/English spoken numbers & digits (e.g., "cincuenta" -> 50, "maximo" -> 100, "mitad" -> 50).
pub fn parse_spoken_number(s: &str) -> Option<f64> {
    let clean = s.trim().trim_end_matches('%').trim();
    if let Ok(v) = clean.replace(',', ".").parse::<f64>() {
        return Some(v);
    }
    match clean {
        "cero" | "zero" | "minimo" | "minimum" => Some(0.0),
        "un" | "uno" | "una" | "one" => Some(1.0),
        "dos" | "two" => Some(2.0),
        "tres" | "three" => Some(3.0),
        "cuatro" | "four" => Some(4.0),
        "cinco" | "five" => Some(5.0),
        "seis" | "six" => Some(6.0),
        "siete" | "seven" => Some(7.0),
        "ocho" | "eight" => Some(8.0),
        "nueve" | "nine" => Some(9.0),
        "diez" | "ten" => Some(10.0),
        "once" | "eleven" => Some(11.0),
        "doce" | "twelve" => Some(12.0),
        "quince" | "fifteen" => Some(15.0),
        "veinte" | "twenty" => Some(20.0),
        "veinticinco" | "twenty five" => Some(25.0),
        "treinta" | "thirty" => Some(30.0),
        "cuarenta" | "forty" => Some(40.0),
        "cuarenta y cinco" | "forty five" => Some(45.0),
        "cincuenta" | "fifty" | "mitad" | "half" => Some(50.0),
        "sesenta" | "sixty" => Some(60.0),
        "setenta" | "seventy" => Some(70.0),
        "setenta y cinco" | "seventy five" => Some(75.0),
        "ochenta" | "eighty" => Some(80.0),
        "noventa" | "ninety" => Some(90.0),
        "cien" | "ciento" | "hundred" | "maximo" | "max" | "tope" | "full" => Some(100.0),
        _ => None,
    }
}

fn extract_first_number(s: &str) -> Option<f64> {
    // Check multi-word Spanish numbers first
    for phrase in ["cuarenta y cinco", "setenta y cinco", "twenty five", "forty five", "seventy five"] {
        if s.contains(phrase) {
            return parse_spoken_number(phrase);
        }
    }
    for tok in s.split_whitespace() {
        let t = tok.trim_end_matches('%');
        if let Some(v) = parse_spoken_number(t) {
            return Some(v);
        }
    }
    None
}

fn try_eval_spoken_math(norm: &str) -> Option<(f64, String)> {
    let expr = norm
        .strip_prefix("cuanto es ")
        .or_else(|| norm.strip_prefix("calcula "))
        .or_else(|| norm.strip_prefix("what is "))
        .or_else(|| norm.strip_prefix("calculate "))?;

    // Square root ("raiz cuadrada de 144")
    if let Some(rest) = expr.strip_prefix("la raiz cuadrada de ").or_else(|| expr.strip_prefix("raiz cuadrada de ")).or_else(|| expr.strip_prefix("square root of ")) {
        let n = extract_first_number(rest)?;
        if n >= 0.0 {
            return Some((n.sqrt(), format!("√{}", n)));
        }
    }

    // Percentage ("el 20 por ciento de 150" / "20% de 150")
    if expr.contains("por ciento de") || expr.contains("percent of") || expr.contains("% de") {
        let sep = if expr.contains("por ciento de") {
            "por ciento de"
        } else if expr.contains("% de") {
            "% de"
        } else {
            "percent of"
        };
        let (left, right) = expr.split_once(sep)?;
        let pct = extract_first_number(left)?;
        let base = extract_first_number(right)?;
        return Some(((pct / 100.0) * base, format!("{}% de {}", pct, base)));
    }

    // Basic binary operations (mas / menos / por / entre)
    for (word, sym) in [
        (" mas ", '+'),
        (" + ", '+'),
        (" plus ", '+'),
        (" menos ", '-'),
        (" - ", '-'),
        (" minus ", '-'),
        (" multiplicado por ", '*'),
        (" por ", '*'),
        (" x ", '*'),
        (" * ", '*'),
        (" times ", '*'),
        (" dividido entre ", '/'),
        (" dividido por ", '/'),
        (" entre ", '/'),
        (" / ", '/'),
        (" divided by ", '/'),
    ] {
        if let Some((l, r)) = expr.split_once(word) {
            let a = extract_first_number(l)?;
            let b = extract_first_number(r)?;
            let res = match sym {
                '+' => a + b,
                '-' => a - b,
                '*' => a * b,
                '/' if b.abs() > 1e-9 => a / b,
                _ => return None,
            };
            return Some((res, format!("{} {} {}", a, sym, b)));
        }
    }
    None
}

fn clean_app_target(s: &str) -> String {
    let mut t = s.trim().to_string();
    for p in ["el ", "la ", "los ", "las ", "de ", "a ", "al ", "the "] {
        if let Some(r) = t.strip_prefix(p) {
            t = r.trim().to_string();
        }
    }
    for suf in [" por favor", " please", " ahora", " now"] {
        if let Some(r) = t.strip_suffix(suf) {
            t = r.trim().to_string();
        }
    }
    t
}

/// Parses ANY Spanish or English spoken phrase into a concrete local Aether Siri action!
pub fn parse_siri_command(raw: &str) -> SiriIntent {
    let norm_full = normalize_voice(raw);
    let s = strip_leading_wake(&norm_full);
    if s.is_empty() || matches!(s.as_str(), "cancelar" | "cancel" | "nada" | "cierra siri" | "adios" | "bye") {
        return SiriIntent::Cancel;
    }

    // 1. Play specific song ("cambia la cancion a X", "pon la cancion X", "pon X en spotify/youtube")
    for p in [
        "cambia la cancion a ",
        "cambia la cancion por ",
        "pon la cancion de ",
        "pon la cancion ",
        "reproduce la cancion ",
        "busca la cancion ",
        "change the song to ",
        "play the song ",
        "play song ",
    ] {
        if let Some(rest) = s.strip_prefix(p) {
            let force_yt = rest.ends_with(" en youtube") || rest.ends_with(" on youtube");
            let q = rest
                .trim_end_matches(" en youtube")
                .trim_end_matches(" on youtube")
                .trim_end_matches(" en spotify")
                .trim_end_matches(" on spotify")
                .trim();
            if !q.is_empty() {
                return SiriIntent::PlaySong {
                    query: q.to_string(),
                    force_youtube: force_yt,
                };
            }
        }
    }
    for p in ["pon en spotify ", "busca en spotify ", "reproduce en spotify "] {
        if let Some(q) = s.strip_prefix(p) {
            if !q.trim().is_empty() {
                return SiriIntent::PlaySong { query: q.trim().to_string(), force_youtube: false };
            }
        }
    }
    for p in ["pon en youtube ", "reproduce en youtube "] {
        if let Some(q) = s.strip_prefix(p) {
            if !q.trim().is_empty() {
                return SiriIntent::PlaySong { query: q.trim().to_string(), force_youtube: true };
            }
        }
    }

    // 1b. Hardware Monitor Brightness ("sube el brillo", "baja el brillo", "pon el brillo al 60%", "brightness 80%")
    //     Checked BEFORE per-app volume so "pon el brillo al 75%" never treats "brillo" as an app name!
    if s.contains("brillo") || s.contains("brightness") {
        if s.contains("maximo") || s.contains("tope") || s.contains("full") {
            return SiriIntent::BrightnessSet(100);
        }
        if s.contains("minimo") || s.contains("low") {
            return SiriIntent::BrightnessSet(15);
        }
        if s.contains("mitad") || s.contains("half") {
            return SiriIntent::BrightnessSet(50);
        }
        if let Some(pct) = extract_first_number(&s) {
            return SiriIntent::BrightnessSet(pct.round().clamp(5.0, 100.0) as u8);
        }
        if s.contains("sube") || s.contains("mas") || s.contains("up") || s.contains("increase") {
            return SiriIntent::BrightnessDelta(15);
        }
        if s.contains("baja") || s.contains("menos") || s.contains("down") || s.contains("decrease") {
            return SiriIntent::BrightnessDelta(-15);
        }
    }

    // 1c. iOS 26 Control Center, Mission Control, Focus DND & Game Mode
    if s.contains("centro de control") || s.contains("control center") {
        return SiriIntent::OpenControlCenter;
    }
    if s.contains("mission control") || s.contains("expose") || s.contains("todas las ventanas") || s.contains("all windows") {
        return SiriIntent::OpenMissionControl;
    }
    if s.contains("procesos en segundo plano") || s.contains("apps en segundo plano") || s.contains("aplicaciones en segundo plano") || s.contains("background processes") || s.contains("background apps") {
        return SiriIntent::ToggleTrayPopover;
    }
    if s.contains("alto rendimiento") || s.contains("maximo rendimiento") || s.contains("high performance") || s.contains("ultimate performance") {
        return SiriIntent::SetPowerPlan(PowerPlan::HighPerformance);
    }
    if s.contains("modo ahorro") || s.contains("ahorro de energia") || s.contains("ahorro de bateria") || s.contains("economizador") || s.contains("power saver") {
        return SiriIntent::SetPowerPlan(PowerPlan::PowerSaver);
    }
    if s.contains("modo equilibrado") || s.contains("plan equilibrado") || s.contains("energia equilibrada") || s.contains("balanced mode") || s.contains("balanced power") {
        return SiriIntent::SetPowerPlan(PowerPlan::Balanced);
    }
    if s.contains("no molestar") || s.contains("do not disturb") || s == "dnd" {
        let on = if s.contains("desactiva") || s.contains("quita") || s.contains("apaga") || s.contains("off") {
            Some(false)
        } else if s.contains("activa") || s.contains("pon") || s.contains("on") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleDoNotDisturb(on);
    }
    if s.contains("modo juego") || s.contains("game mode") {
        let on = if s.contains("desactiva") || s.contains("quita") || s.contains("apaga") || s.contains("off") {
            Some(false)
        } else if s.contains("activa") || s.contains("pon") || s.contains("on") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleGameMode(on);
    }
    if s.contains("luz nocturna") || s.contains("night shift") || s.contains("filtro azul") || s.contains("modo noche") {
        let on = if s.contains("desactiva") || s.contains("quita") || s.contains("apaga") || s.contains("off") {
            Some(false)
        } else if s.contains("activa") || s.contains("pon") || s.contains("on") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleNightShift(on);
    }
    if s.contains("cronometro") || s.contains("stopwatch") {
        let sw_clean = s.replace("stopwatch", "").replace("cronometro", "");
        if sw_clean.contains("reinicia") || sw_clean.contains("borra") || sw_clean.contains("cero") || sw_clean.contains("reset") {
            return SiriIntent::StopwatchReset;
        }
        if sw_clean.contains("vuelta") || sw_clean.contains("parcial") || sw_clean.contains("lap") {
            return SiriIntent::StopwatchLap;
        }
        if sw_clean.contains("para") || sw_clean.contains("deten") || sw_clean.contains("pausa") || sw_clean.contains("stop") || sw_clean.contains("pause") {
            return SiriIntent::StopwatchStop;
        }
        return SiriIntent::StopwatchStart;
    }
    if s.contains("minimiza esta ventana") || s.contains("minimiza la ventana") || s == "minimiza" || s.contains("minimize window") || s.contains("minimize this") {
        return SiriIntent::MinimizeActiveWindow;
    }

    // 2. Per-App Volume & Mute ("baja el volumen de Spotify", "pon Discord al 30%", "silencia Chrome")
    //    Check BEFORE master volume so app-targeted commands always win!
    if let Some(intent) = try_parse_app_volume(&s) {
        return intent;
    }

    // 3. Microphone Volume & Mute
    if s.contains("microfono") || s.contains("micro") || s.contains("microphone") || s.contains("mic") {
        if s.contains("silencia") || s.contains("mutea") || s.contains("desmutea") || s.contains("activa") || s.contains("mute") {
            return SiriIntent::MicMute;
        }
        if let Some(pct) = extract_first_number(&s) {
            if s.contains("al ") || s.contains("a ") || s.contains("to ") {
                return SiriIntent::MicVolumeSet((pct as f32 / 100.0).clamp(0.0, 1.0));
            }
        }
        if s.contains("sube") || s.contains("up") {
            return SiriIntent::MicVolumeDelta(0.15);
        }
        if s.contains("baja") || s.contains("down") {
            return SiriIntent::MicVolumeDelta(-0.15);
        }
    }

    // 4. Switch Audio Output ("cambia a auriculares", "pon los altavoces", "cambia salida a cascos")
    if (s.contains("cambia") || s.contains("pon") || s.contains("switch") || s.contains("usa"))
        && (s.contains("auriculares")
            || s.contains("cascos")
            || s.contains("altavoces")
            || s.contains("parlantes")
            || s.contains("headphones")
            || s.contains("speakers")
            || s.contains("headset")
            || s.contains("salida"))
    {
        let hint = if s.contains("auriculares") || s.contains("cascos") || s.contains("head") {
            "head"
        } else if s.contains("altavoces") || s.contains("parlantes") || s.contains("speaker") {
            "speaker"
        } else {
            "next"
        };
        return SiriIntent::SwitchAudioOutput(hint.to_string());
    }

    // 5. Master Volume & Mute
    if s.contains("volumen") || s.contains("sonido") || s.contains("volume") || s == "silencia" || s == "silencia el pc" || s == "pon silencio" || s == "quita el silencio" || s == "mute" || s == "unmute" {
        if s.contains("silencia") || s.contains("silencio") || s == "mute" || s == "unmute" || s.contains("activa el sonido") {
            return SiriIntent::MasterMute;
        }
        if s.contains("maximo") || s.contains("tope") || s.contains("full") {
            return SiriIntent::MasterVolumeSet(1.0);
        }
        if s.contains("minimo") {
            return SiriIntent::MasterVolumeSet(0.05);
        }
        if s.contains("mitad") || s.contains("half") {
            return SiriIntent::MasterVolumeSet(0.50);
        }
        if let Some(pct) = extract_first_number(&s) {
            if s.contains("al ") || s.contains("a ") || s.contains("to ") || s.contains("por ciento") || s.contains('%') {
                return SiriIntent::MasterVolumeSet((pct as f32 / 100.0).clamp(0.0, 1.0));
            }
        }
        if s.contains("sube") || s.contains("mas alto") || s.contains("up") {
            let d = if s.contains("mucho") { 0.25 } else if s.contains("poco") { 0.08 } else { 0.14 };
            return SiriIntent::MasterVolumeDelta(d);
        }
        if s.contains("baja") || s.contains("mas bajo") || s.contains("down") {
            let d = if s.contains("mucho") { -0.25 } else if s.contains("poco") { -0.08 } else { -0.14 };
            return SiriIntent::MasterVolumeDelta(d);
        }
    }

    // 6. Media Playback Controls
    if s.contains("que esta sonando") || s.contains("que cancion") || s.contains("quien canta") || s.contains("what is playing") || s.contains("what song") {
        return SiriIntent::MediaWhatIsPlaying;
    }
    if s.contains("cambia de reproductor") || s.contains("switch player") {
        return SiriIntent::MediaSwitchPlayer;
    }
    if s.contains("siguiente cancion") || s.contains("pasa de cancion") || s.contains("cambia de cancion") || s.contains("otra cancion") || s.contains("salta esta cancion") || s == "siguiente" || s.contains("next song") || s.contains("next track") || s.contains("skip song") {
        return SiriIntent::MediaNext;
    }
    if s.contains("cancion anterior") || s.contains("pon la anterior") || s.contains("vuelve atras") || s.contains("repite la cancion") || s == "anterior" || s.contains("previous song") || s.contains("previous track") {
        return SiriIntent::MediaPrev;
    }
    if s == "pausa" || s == "pause" || s == "play" || s == "reproduce" || s.contains("pausa la musica") || s.contains("para la musica") || s.contains("deten la musica") || s.contains("pon musica") || s.contains("pon la musica") || s.contains("sigue la musica") || s.contains("reanuda la musica") || s.contains("pause music") || s.contains("play music") || s.contains("resume music") {
        return SiriIntent::MediaPlayPause;
    }

    // 7. Timers & Pomodoro
    if s.contains("pomodoro") {
        return SiriIntent::StartTimer(25 * 60);
    }
    if s.contains("temporizador") || s.contains("cuenta atras") || s.contains("avisame en") || s.contains("pon alarma") || s.contains("timer") {
        if s.contains("cancela") || s.contains("para") || s.contains("deten") || s.contains("borra") || s.contains("cancel") || s.contains("stop") {
            return SiriIntent::CancelTimer;
        }
        if s.contains("pausa") || s.contains("reanuda") || s.contains("pause") || s.contains("resume") {
            return SiriIntent::PauseTimer;
        }
        if s.contains("cuanto queda") || s.contains("how much") {
            return SiriIntent::QueryTimer;
        }
        let after_kw = s
            .split_once("temporizador")
            .or_else(|| s.split_once("cuenta atras"))
            .or_else(|| s.split_once("avisame"))
            .or_else(|| s.split_once("alarma"))
            .or_else(|| s.split_once("timer"))
            .map(|(_, tail)| tail)
            .unwrap_or(&s);
        let n = extract_first_number(after_kw).unwrap_or(5.0).max(1.0);
        let secs = if s.contains("hora") || s.contains("hour") {
            (n * 3600.0) as u64
        } else if s.contains("segundo") || s.contains("second") {
            n as u64
        } else {
            (n * 60.0) as u64
        };
        return SiriIntent::StartTimer(secs.clamp(5, 12 * 3600));
    }

    // 8. Reminders & Apple Notes
    for p in ["recuerdame ", "anade un recordatorio ", "agrega un recordatorio ", "nuevo recordatorio ", "remind me to ", "add reminder "] {
        if let Some(txt) = s.strip_prefix(p) {
            if !txt.trim().is_empty() {
                return SiriIntent::AddReminder(txt.trim().to_string());
            }
        }
    }
    if s.contains("limpia los recordatorios") || s.contains("clear reminders") {
        return SiriIntent::ClearDoneReminders;
    }
    if s.contains("recordatorios") || s.contains("reminders") {
        return SiriIntent::ListReminders;
    }
    for p in ["anota ", "escribe una nota ", "nueva nota ", "apunta ", "take a note ", "note "] {
        if let Some(txt) = s.strip_prefix(p) {
            if !txt.trim().is_empty() {
                return SiriIntent::AddNote(txt.trim().to_string());
            }
        }
    }

    // 9. Lock Screen, Wallpapers & Aether Shell Controls
    if s.contains("bloquea") || s.contains("bloquear") || s.contains("lock my pc") || s.contains("lock screen") || s == "lock" {
        return SiriIntent::LockPc;
    }
    if s.contains("fondo") || s.contains("wallpaper") {
        let preset_hint = [
            "cobalto", "cobalt", "zafiro", "sapphire", "amatista", "amethyst",
            "solar", "titanio", "titanium", "aurora", "esmeralda", "emerald",
            "sakura", "rubi", "ruby", "artico", "arctic", "nebulosa", "carbono", "oled", "eclipse",
        ]
        .iter()
        .find(|&&k| s.contains(k))
        .map(|s| s.to_string());
        return SiriIntent::ChangeWallpaper(preset_hint);
    }
    if s.contains("widget") {
        let on = if s.contains("oculta") || s.contains("esconde") || s.contains("quita") || s.contains("hide") {
            Some(false)
        } else if s.contains("muestra") || s.contains("ensena") || s.contains("pon") || s.contains("show") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleWidgets(on);
    }
    if s.contains("dock") {
        let on = if s.contains("oculta") || s.contains("esconde") || s.contains("hide") {
            Some(false)
        } else if s.contains("muestra") || s.contains("show") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleDock(on);
    }
    if s.contains("barra de tareas") || s.contains("taskbar") {
        let hide = if s.contains("muestra") || s.contains("ensena") || s.contains("show") {
            Some(false)
        } else if s.contains("oculta") || s.contains("esconde") || s.contains("hide") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleTaskbar(hide);
    }
    if s.contains("modo zen") || s.contains("oculta los iconos") || s.contains("muestra los iconos") || s.contains("zen mode") {
        let hide = if s.contains("muestra") || s.contains("show") {
            Some(false)
        } else if s.contains("oculta") || s.contains("hide") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleZenMode(hide);
    }
    if s.contains("modo cafe") || s.contains("caffeine") || s.contains("no apagues la pantalla") {
        let on = if s.contains("desactiva") || s.contains("quita") || s.contains("off") {
            Some(false)
        } else if s.contains("activa") || s.contains("pon") || s.contains("on") || s.contains("no apagues") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleCaffeine(on);
    }
    if s.contains("captura") || s.contains("screenshot") {
        return SiriIntent::TakeScreenshot;
    }
    if s.contains("spotlight") {
        return SiriIntent::OpenSpotlight;
    }
    if s.contains("cuentagotas") || s.contains("color picker") {
        return SiriIntent::OpenColorPicker;
    }
    if s.contains("portapapeles") || s.contains("clipboard") {
        return SiriIntent::OpenClipboard;
    }
    if s.contains("launchpad") || s.contains("abre las aplicaciones") || s.contains("muestra las aplicaciones") || s.contains("open apps") {
        return SiriIntent::OpenLaunchpad;
    }
    if s.contains("fahrenheit") {
        return SiriIntent::ToggleTempUnit(Some(true));
    }
    if s.contains("celsius") || s.contains("centigrados") {
        return SiriIntent::ToggleTempUnit(Some(false));
    }
    if s.contains("divide las ventanas") || s.contains("dos ventanas") || s.contains("tile windows") || s.contains("side by side") {
        return SiriIntent::TileSideBySide;
    }
    if s.contains("esquinas activas") || s.contains("hot corners") {
        let on = if s.contains("desactiva") || s.contains("quita") || s.contains("apaga") || s.contains("off") || s.contains("disable") {
            Some(false)
        } else if s.contains("activa") || s.contains("pon") || s.contains("enciende") || s.contains("on") || s.contains("enable") {
            Some(true)
        } else {
            None
        };
        return SiriIntent::ToggleHotCorners(on);
    }
    if s.contains("abre ajustes") || s.contains("abre configuracion") || s.contains("open settings") {
        return SiriIntent::OpenSettings;
    }
    if s.contains("arriba izquierda") || s.contains("arriba a la izquierda") || s.contains("esquina superior izquierda") || s.contains("top left") {
        return SiriIntent::SnapWindow(7);
    }
    if s.contains("arriba derecha") || s.contains("arriba a la derecha") || s.contains("esquina superior derecha") || s.contains("top right") {
        return SiriIntent::SnapWindow(8);
    }
    if s.contains("abajo izquierda") || s.contains("abajo a la izquierda") || s.contains("esquina inferior izquierda") || s.contains("bottom left") {
        return SiriIntent::SnapWindow(9);
    }
    if s.contains("abajo derecha") || s.contains("abajo a la derecha") || s.contains("esquina inferior derecha") || s.contains("bottom right") {
        return SiriIntent::SnapWindow(10);
    }
    if s.contains("ventana a la izquierda") || s.contains("snap left") {
        return SiriIntent::SnapWindow(0);
    }
    if s.contains("ventana a la derecha") || s.contains("snap right") {
        return SiriIntent::SnapWindow(1);
    }
    if s.contains("maximiza la ventana") || s.contains("maximize") {
        return SiriIntent::SnapWindow(2);
    }
    if s.contains("minimiza todo") || s.contains("muestra el escritorio") || s.contains("show desktop") {
        return SiriIntent::ShowDesktop;
    }
    if s.contains("vacia la papelera") || s.contains("empty trash") || s.contains("empty recycle") {
        return SiriIntent::EmptyRecycleBin;
    }
    if s.contains("suspende el pc") || s.contains("suspende el ordenador") || s.contains("sleep pc") {
        return SiriIntent::SleepPc;
    }

    // 10. Time, Date, Weather, Stocks & PC Telemetry
    if s.contains("que hora es") || s.contains("dime la hora") || s.contains("what time") {
        return SiriIntent::TellTime;
    }
    if s.contains("que dia es") || s.contains("que fecha") || s.contains("what day") || s.contains("what date") {
        return SiriIntent::TellDate;
    }
    if s.contains("que tiempo hace") || s.contains("que temperatura") || s.contains("va a llover") || s.contains("clima") || s.contains("weather") {
        return SiriIntent::TellWeather;
    }
    if s.contains("bolsa") || s.contains("acciones") || s.contains("stocks") {
        return SiriIntent::TellStocks;
    }
    if s.contains("bateria") || s.contains("battery") {
        return SiriIntent::BatteryStatus;
    }
    if s.contains("como esta el pc") || s.contains("rendimiento") || s.contains("cuanta ram") || s.contains("cuanta cpu") || s.contains("velocidad de internet") || s.contains("system status") {
        return SiriIntent::SystemStatus;
    }

    // 11. Spoken Math
    if let Some((val, expr)) = try_eval_spoken_math(&s) {
        return SiriIntent::MathCalc(val, expr);
    }

    // 11b. Classic iPhone Siri Fun & Smalltalk (checked BEFORE "lanza <app>" so "lanza una moneda / dado" never opens an app!)
    if s.contains("moneda") || s.contains("cara o cruz") || s.contains("flip a coin") {
        return SiriIntent::FlipCoin;
    }
    if s.contains("dado") || s.contains("dice") {
        return SiriIntent::RollDice;
    }
    if s.contains("numero aleatorio") || s.contains("numero al azar") || s.contains("random number") {
        return SiriIntent::RandomNumber(1, 100);
    }
    if s.contains("chiste") || s.contains("joke") {
        return SiriIntent::TellJoke;
    }
    if s.contains("que puedes hacer") || s == "ayuda" || s == "help" {
        return SiriIntent::HelpCapabilities;
    }
    if s.contains("gracias") || s.contains("thank") {
        return SiriIntent::Thanks;
    }
    if s == "hola" || s == "hola siri" || s == "hey" || s == "hello" || s == "buenos dias" || s == "buenas tardes" || s == "buenas noches" {
        return SiriIntent::Greeting;
    }

    // 12. Open / Close Apps ("abre Spotify", "cierra Discord")
    for p in ["abre ", "abrir ", "inicia ", "lanza ", "open ", "launch ", "start "] {
        if let Some(target) = s.strip_prefix(p) {
            let app = clean_app_target(target);
            if !app.is_empty() {
                return SiriIntent::OpenApp(app);
            }
        }
    }
    for p in ["cierra ", "cerrar ", "close "] {
        if let Some(target) = s.strip_prefix(p) {
            let app = clean_app_target(target);
            if !app.is_empty() {
                return SiriIntent::CloseApp(app);
            }
        }
    }

    // 13. Web Search ("busca X en Google / YouTube / Wikipedia")
    for p in ["busca en google ", "buscar en google ", "search google for ", "google "] {
        if let Some(q) = s.strip_prefix(p) {
            if !q.trim().is_empty() {
                return SiriIntent::WebSearch { query: q.trim().to_string(), engine: SearchEngine::Google };
            }
        }
    }
    for p in ["busca en youtube ", "buscar en youtube ", "search youtube for "] {
        if let Some(q) = s.strip_prefix(p) {
            if !q.trim().is_empty() {
                return SiriIntent::WebSearch { query: q.trim().to_string(), engine: SearchEngine::YouTube };
            }
        }
    }
    for p in ["busca en wikipedia ", "wikipedia "] {
        if let Some(q) = s.strip_prefix(p) {
            if !q.trim().is_empty() {
                return SiriIntent::WebSearch { query: q.trim().to_string(), engine: SearchEngine::Wikipedia };
            }
        }
    }
    for p in ["busca ", "buscar ", "search for ", "search "] {
        if let Some(q) = s.strip_prefix(p) {
            let qt = q.trim();
            if let Some(clean) = qt.strip_suffix(" en youtube").or_else(|| qt.strip_suffix(" on youtube")) {
                return SiriIntent::WebSearch { query: clean.trim().to_string(), engine: SearchEngine::YouTube };
            }
            if let Some(clean) = qt.strip_suffix(" en spotify").or_else(|| qt.strip_suffix(" on spotify")) {
                return SiriIntent::WebSearch { query: clean.trim().to_string(), engine: SearchEngine::Spotify };
            }
            if let Some(clean) = qt.strip_suffix(" en wikipedia") {
                return SiriIntent::WebSearch { query: clean.trim().to_string(), engine: SearchEngine::Wikipedia };
            }
            let clean = qt.strip_suffix(" en google").unwrap_or(qt).trim();
            if !clean.is_empty() {
                return SiriIntent::WebSearch { query: clean.to_string(), engine: SearchEngine::Google };
            }
        }
    }

    // Direct "pon <song>" fallback (when not matched by app/volume/timer)
    if let Some(rest) = s.strip_prefix("pon ") {
        let rt = rest.trim();
        if rt.len() >= 2 {
            return SiriIntent::PlaySong { query: rt.to_string(), force_youtube: false };
        }
    }

    SiriIntent::Unknown(raw.trim().to_string())
}

fn try_parse_app_volume(s: &str) -> Option<SiriIntent> {
    // Pattern A: "silencia <app>" / "mutea <app>" / "quita el silencio a <app>"
    for p in ["quita el silencio a ", "activa el sonido de ", "desmutea ", "silencia ", "mutea ", "unmute ", "mute "] {
        if let Some(rest) = s.strip_prefix(p) {
            let app = clean_app_target(rest);
            if !app.is_empty()
                && !matches!(
                    app.as_str(),
                    "volumen" | "pc" | "ordenador" | "sonido" | "todo" | "micro" | "microfono" | "microphone" | "mic"
                )
            {
                return Some(SiriIntent::AppMute { app_query: app });
            }
        }
    }

    // Pattern B: "pon el volumen de <app> al <N>%" / "pon <app> al <N>%" / "baja el volumen de <app> al <N>%"
    for p in [
        "pon el volumen de ",
        "pon el volumen a ",
        "ajusta el volumen de ",
        "baja el volumen de ",
        "sube el volumen de ",
        "pon el sonido de ",
        "pon ",
    ] {
        if let Some(rest) = s.strip_prefix(p) {
            if let Some((app_part, num_part)) = rest.split_once(" al ").or_else(|| rest.split_once(" a ")) {
                let app = clean_app_target(app_part);
                if let Some(pct) = extract_first_number(num_part) {
                    if !app.is_empty()
                        && !matches!(app.as_str(), "volumen" | "sonido" | "micro" | "microfono" | "temporizador" | "fondo")
                    {
                        return Some(SiriIntent::AppVolumeSet {
                            app_query: app,
                            pct: (pct as f32 / 100.0).clamp(0.0, 1.0),
                        });
                    }
                }
            }
        }
    }

    // Pattern C: "baja el volumen de <app>" / "sube el volumen de <app>" / "turn down <app>"
    for (p, delta) in [
        ("sube mucho el volumen de ", 0.30f32),
        ("baja mucho el volumen de ", -0.30f32),
        ("sube el volumen de ", 0.18f32),
        ("sube el volumen a ", 0.18f32),
        ("sube el sonido de ", 0.18f32),
        ("baja el volumen de ", -0.18f32),
        ("baja el volumen a ", -0.18f32),
        ("baja el sonido de ", -0.18f32),
        ("turn up ", 0.18f32),
        ("turn down ", -0.18f32),
    ] {
        if let Some(rest) = s.strip_prefix(p) {
            let app = clean_app_target(rest);
            if !app.is_empty() && !matches!(app.as_str(), "pc" | "ordenador" | "micro" | "microfono" | "volumen") {
                return Some(SiriIntent::AppVolumeDelta { app_query: app, delta });
            }
        }
    }
    None
}

/// Launches the requested song in Spotify (via native `spotify:search:` protocol if installed)
/// OR directly auto-plays the #1 YouTube result when requested or when Spotify isn't installed!
pub fn play_song_on_pc(query: &str, force_youtube: bool) -> &'static str {
    let spotify_installed = std::env::var("APPDATA")
        .map(|ad| Path::new(&ad).join("Spotify").join("Spotify.exe").exists())
        .unwrap_or(false);

    if !force_youtube && spotify_installed {
        let enc = url_encode_simple(query);
        launch_path(&format!("spotify:search:{}", enc), "");
        return "Spotify";
    }

    let q_owned = query.to_string();
    std::thread::spawn(move || {
        let enc = url_encode_simple(&q_owned);
        let search_path = format!("/results?search_query={}", enc);
        if let Some(html) = winhttp_get("www.youtube.com", &search_path) {
            if let Some(vid) = extract_first_youtube_video_id(&html) {
                launch_path(&format!("https://www.youtube.com/watch?v={}", vid), "");
                return;
            }
        }
        launch_path(&format!("https://www.youtube.com/results?search_query={}", enc), "");
    });
    "YouTube"
}

fn extract_first_youtube_video_id(html: &str) -> Option<String> {
    let marker = "\"videoId\":\"";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    let id = &rest[..end];
    if id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        Some(id.to_string())
    } else {
        None
    }
}

/// Resolves well-known Spanish & English app aliases to direct Windows executables / URLs.
pub fn resolve_builtin_app_alias(query: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let q = normalize_voice(query);
    let hit = match q.as_str() {
        "spotify" | "musica" | "music" => ("Spotify", "spotify:", ""),
        "discord" => ("Discord", "discord:", ""),
        "steam" => ("Steam", "steam://open/main", ""),
        "epic" | "epic games" => ("Epic Games", "com.epicgames.launcher://", ""),
        "whatsapp" => ("WhatsApp", "whatsapp:", ""),
        "telegram" => ("Telegram", "tg:", ""),
        "youtube" => ("YouTube", "https://www.youtube.com", ""),
        "twitch" => ("Twitch", "https://www.twitch.tv", ""),
        "netflix" => ("Netflix", "https://www.netflix.com", ""),
        "chatgpt" => ("ChatGPT", "https://chatgpt.com", ""),
        "calculadora" | "calculator" => ("Calculadora", "calc.exe", ""),
        "bloc de notas" | "notas" | "notepad" => ("Bloc de notas", "notepad.exe", ""),
        "explorador" | "explorador de archivos" | "archivos" | "explorer" | "finder" => {
            ("Explorador", "explorer.exe", "")
        }
        "paint" => ("Paint", "mspaint.exe", ""),
        "terminal" | "consola" | "powershell" => ("Terminal", "wt.exe", ""),
        "administrador de tareas" | "tareas" | "task manager" => ("Administrador de tareas", "taskmgr.exe", ""),
        "configuracion de windows" => ("Configuración", "ms-settings:", ""),
        "papelera" | "trash" => ("Papelera", "shell:RecycleBinFolder", ""),
        "descargas" | "downloads" => ("Descargas", "shell:Downloads", ""),
        "documentos" | "documents" => ("Documentos", "shell:Personal", ""),
        _ => return None,
    };
    Some(hit)
}

/// Siri 2.0 Chained Command Parser: splits multi-step instructions such as
/// `"abre Spotify y baja el volumen al 40%"` or `"silencia Discord y pon un temporizador de 5 minutos"`
/// ONLY when BOTH halves independently resolve to valid non-Unknown intents (so song titles or
/// reminders containing `" y "` like `"cambia la canción a café y ron"` NEVER break!).
pub fn parse_siri_chain(raw: &str) -> Vec<SiriIntent> {
    parse_siri_chain_depth(raw, 3)
}

fn parse_siri_chain_depth(raw: &str, max_parts: usize) -> Vec<SiriIntent> {
    let single = parse_siri_command(raw);
    if max_parts <= 1 {
        return vec![single];
    }
    let norm = normalize_voice(raw);

    // Protect free-text payload commands whose content legitimately contains "y"/"and"
    let protect_free_text = matches!(
        single,
        SiriIntent::PlaySong { .. }
            | SiriIntent::AddReminder(_)
            | SiriIntent::AddNote(_)
            | SiriIntent::WebSearch { .. }
            | SiriIntent::MathCalc(_, _)
    );

    if !protect_free_text {
        const CONNECTORS: [&str; 8] = [
            " y luego ",
            " y despues ",
            " y tambien ",
            " luego ",
            " despues ",
            " and then ",
            " y ",
            " and ",
        ];
        for conn in CONNECTORS {
            if let Some(pos) = norm.find(conn) {
                let left = norm[..pos].trim();
                let right = norm[pos + conn.len()..].trim();
                if left.len() >= 3 && right.len() >= 3 {
                    let i_left = parse_siri_command(left);
                    if !matches!(i_left, SiriIntent::Unknown(_)) {
                        let right_chain = parse_siri_chain_depth(right, max_parts - 1);
                        if !right_chain.is_empty()
                            && right_chain.iter().all(|i| !matches!(i, SiriIntent::Unknown(_)))
                        {
                            let mut out = vec![i_left];
                            out.extend(right_chain);
                            return out;
                        }
                    }
                }
            }
        }
    }
    vec![single]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_requested_spanish_siri_commands() {
        assert_eq!(
            parse_siri_command("Oye Siri, cambia la canción a Tití Me Preguntó"),
            SiriIntent::PlaySong {
                query: "titi me pregunto".into(),
                force_youtube: false
            }
        );
        assert_eq!(
            parse_siri_command("pon la canción Quevedo en YouTube"),
            SiriIntent::PlaySong {
                query: "quevedo".into(),
                force_youtube: true
            }
        );
        assert_eq!(
            parse_siri_command("abre Spotify"),
            SiriIntent::OpenApp("spotify".into())
        );
        assert_eq!(
            parse_siri_command("baja el volumen de Spotify"),
            SiriIntent::AppVolumeDelta {
                app_query: "spotify".into(),
                delta: -0.18
            }
        );
        assert_eq!(
            parse_siri_command("pon el volumen de Discord al treinta por ciento"),
            SiriIntent::AppVolumeSet {
                app_query: "discord".into(),
                pct: 0.30
            }
        );
        assert_eq!(
            parse_siri_command("silencia Chrome"),
            SiriIntent::AppMute {
                app_query: "chrome".into()
            }
        );
        assert_eq!(
            parse_siri_command("pon un temporizador de 10 minutos"),
            SiriIntent::StartTimer(600)
        );
        assert_eq!(
            parse_siri_command("pon un temporizador de un minuto"),
            SiriIntent::StartTimer(60)
        );
        assert_eq!(
            parse_siri_command("pon una cuenta atrás de 45 segundos"),
            SiriIntent::StartTimer(45)
        );
        assert_eq!(
            parse_siri_command("recuérdame comprar pan mañana"),
            SiriIntent::AddReminder("comprar pan manana".into())
        );
        assert_eq!(
            parse_siri_command("bloquea el PC"),
            SiriIntent::LockPc
        );
        assert_eq!(
            parse_siri_command("cambia el fondo a aurora"),
            SiriIntent::ChangeWallpaper(Some("aurora".into()))
        );
        assert_eq!(
            parse_siri_command("silencia el micrófono"),
            SiriIntent::MicMute
        );
        assert_eq!(
            parse_siri_command("pon el volumen al cincuenta por ciento"),
            SiriIntent::MasterVolumeSet(0.50)
        );
        assert_eq!(
            parse_siri_command("siguiente canción"),
            SiriIntent::MediaNext
        );
        assert_eq!(
            parse_siri_command("qué tiempo hace"),
            SiriIntent::TellWeather
        );
        if let SiriIntent::MathCalc(v, _) = parse_siri_command("cuánto es 25 por 4") {
            assert!((v - 100.0).abs() < 1e-6);
        } else {
            panic!("Expected MathCalc");
        }
        if let SiriIntent::MathCalc(v, _) = parse_siri_command("cuánto es el 20 por ciento de 150") {
            assert!((v - 30.0).abs() < 1e-6);
        } else {
            panic!("Expected percentage MathCalc");
        }
    }

    #[test]
    fn parses_siri_2_chained_commands_without_breaking_song_titles() {
        let chain1 = parse_siri_chain("abre Spotify y pon el volumen al 40 por ciento");
        assert_eq!(chain1.len(), 2);
        assert_eq!(chain1[0], SiriIntent::OpenApp("spotify".into()));
        assert_eq!(chain1[1], SiriIntent::MasterVolumeSet(0.40));

        let chain2 = parse_siri_chain("silencia Discord y luego pon un temporizador de 5 minutos");
        assert_eq!(chain2.len(), 2);
        assert_eq!(chain2[0], SiriIntent::AppMute { app_query: "discord".into() });
        assert_eq!(chain2[1], SiriIntent::StartTimer(300));

        // Song title containing "y" MUST NOT split!
        let song = parse_siri_chain("cambia la canción a café y ron");
        assert_eq!(song.len(), 1);
        assert_eq!(
            song[0],
            SiriIntent::PlaySong {
                query: "cafe y ron".into(),
                force_youtube: false
            }
        );

        // Reminder containing "y" MUST NOT split!
        let rem = parse_siri_chain("recuérdame comprar pan y leche");
        assert_eq!(rem.len(), 1);
        assert_eq!(rem[0], SiriIntent::AddReminder("comprar pan y leche".into()));
    }

    #[test]
    fn parses_ios26_brightness_control_center_and_mission_control_intents() {
        assert_eq!(parse_siri_command("pon el brillo al 75 por ciento"), SiriIntent::BrightnessSet(75));
        assert_eq!(parse_siri_command("sube el brillo"), SiriIntent::BrightnessDelta(15));
        assert_eq!(parse_siri_command("baja el brillo"), SiriIntent::BrightnessDelta(-15));
        assert_eq!(parse_siri_command("abre el centro de control"), SiriIntent::OpenControlCenter);
        assert_eq!(parse_siri_command("abre mission control"), SiriIntent::OpenMissionControl);
        assert_eq!(parse_siri_command("activa modo juego"), SiriIntent::ToggleGameMode(Some(true)));
        assert_eq!(parse_siri_command("desactiva no molestar"), SiriIntent::ToggleDoNotDisturb(Some(false)));
        assert_eq!(parse_siri_command("open control center"), SiriIntent::OpenControlCenter);
        assert_eq!(parse_siri_command("open mission control"), SiriIntent::OpenMissionControl);
        assert_eq!(parse_siri_command("brightness 60%"), SiriIntent::BrightnessSet(60));

        let chain = parse_siri_chain("pon el brillo al 50 por ciento y activa modo juego");
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0], SiriIntent::BrightnessSet(50));
        assert_eq!(chain[1], SiriIntent::ToggleGameMode(Some(true)));
    }

    #[test]
    fn parses_siri_3_night_shift_stopwatch_and_window_intents() {
        assert_eq!(parse_siri_command("Oye Siri, activa luz nocturna"), SiriIntent::ToggleNightShift(Some(true)));
        assert_eq!(parse_siri_command("quita el filtro azul"), SiriIntent::ToggleNightShift(Some(false)));
        assert_eq!(parse_siri_command("night shift"), SiriIntent::ToggleNightShift(None));
        assert_eq!(parse_siri_command("inicia el cronómetro"), SiriIntent::StopwatchStart);
        assert_eq!(parse_siri_command("para el cronómetro"), SiriIntent::StopwatchStop);
        assert_eq!(parse_siri_command("vuelta cronómetro"), SiriIntent::StopwatchLap);
        assert_eq!(parse_siri_command("reinicia el cronómetro"), SiriIntent::StopwatchReset);
        assert_eq!(parse_siri_command("start stopwatch"), SiriIntent::StopwatchStart);
        assert_eq!(parse_siri_command("stop stopwatch"), SiriIntent::StopwatchStop);
        assert_eq!(parse_siri_command("lap stopwatch"), SiriIntent::StopwatchLap);
        assert_eq!(parse_siri_command("reset stopwatch"), SiriIntent::StopwatchReset);
        assert_eq!(parse_siri_command("minimiza esta ventana"), SiriIntent::MinimizeActiveWindow);
        assert_eq!(parse_siri_command("minimize window"), SiriIntent::MinimizeActiveWindow);

        let chain = parse_siri_chain("activa luz nocturna y inicia el cronómetro");
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0], SiriIntent::ToggleNightShift(Some(true)));
        assert_eq!(chain[1], SiriIntent::StopwatchStart);
    }

    #[test]
    fn parses_spoken_numbers_and_math_edge_cases() {
        assert_eq!(parse_spoken_number("cuarenta y cinco"), Some(45.0));
        assert_eq!(parse_spoken_number("setenta y cinco"), Some(75.0));
        assert_eq!(parse_spoken_number("mitad"), Some(50.0));
        assert_eq!(parse_spoken_number("maximo"), Some(100.0));
        if let SiriIntent::MathCalc(v, _) = parse_siri_command("calcula la raíz cuadrada de 144") {
            assert!((v - 12.0).abs() < 1e-6);
        } else {
            panic!("Expected sqrt MathCalc");
        }
        // Division by zero must gracefully fall back without panicking
        assert!(!matches!(parse_siri_command("cuánto es 10 entre 0"), SiriIntent::MathCalc(_, _)));
    }

    #[test]
    fn resolves_builtin_app_aliases_and_youtube_id() {
        assert_eq!(resolve_builtin_app_alias("Spotify").map(|a| a.1), Some("spotify:"));
        assert_eq!(resolve_builtin_app_alias("Calculadora").map(|a| a.1), Some("calc.exe"));
        assert_eq!(resolve_builtin_app_alias("Finder").map(|a| a.1), Some("explorer.exe"));
        assert_eq!(
            extract_first_youtube_video_id(r#"{"videoId":"dQw4w9WgXcQ","title":"ok"}"#),
            Some("dQw4w9WgXcQ".to_string())
        );
        assert_eq!(extract_first_youtube_video_id(r#"{"videoId":"short"}"#), None);
    }

    #[test]
    fn normalize_voice_strips_spanish_accents_and_punctuation() {
        assert_eq!(normalize_voice("¡Oye Siri, ¿qué hora es?!"), "oye siri que hora es");
        assert_eq!(normalize_voice("Pon  el  niño   en   acción."), "pon el nino en accion");
    }

    #[test]
    fn siri_fun_and_smalltalk_intents_parse_bilingually() {
        assert_eq!(parse_siri_command("lanza una moneda"), SiriIntent::FlipCoin);
        assert_eq!(parse_siri_command("flip a coin"), SiriIntent::FlipCoin);
        assert_eq!(parse_siri_command("tira un dado"), SiriIntent::RollDice);
        assert_eq!(parse_siri_command("cuéntame un chiste"), SiriIntent::TellJoke);
        assert_eq!(parse_siri_command("tell me a joke"), SiriIntent::TellJoke);
        assert_eq!(parse_siri_command("gracias"), SiriIntent::Thanks);
        assert_eq!(parse_siri_command("buenos días"), SiriIntent::Greeting);
    }

    #[test]
    fn parses_siri_35_mic_launchpad_temp_tile_and_hot_corners() {
        assert_eq!(parse_siri_command("silencia el micrófono"), SiriIntent::MicMute);
        assert_eq!(parse_siri_command("activa el micro"), SiriIntent::MicMute);
        assert_eq!(parse_siri_command("unmute mic"), SiriIntent::MicMute);
        assert_eq!(parse_siri_command("abre launchpad"), SiriIntent::OpenLaunchpad);
        assert_eq!(parse_siri_command("cambia a fahrenheit"), SiriIntent::ToggleTempUnit(Some(true)));
        assert_eq!(parse_siri_command("switch to celsius"), SiriIntent::ToggleTempUnit(Some(false)));
        assert_eq!(parse_siri_command("divide las ventanas"), SiriIntent::TileSideBySide);
        assert_eq!(parse_siri_command("tile windows side by side"), SiriIntent::TileSideBySide);
        assert_eq!(parse_siri_command("activa las esquinas activas"), SiriIntent::ToggleHotCorners(Some(true)));
        assert_eq!(parse_siri_command("disable hot corners"), SiriIntent::ToggleHotCorners(Some(false)));
    }

    #[test]
    fn siri_chained_commands_support_three_mixed_actions() {
        let chain = parse_siri_chain("silencia el micrófono y activa luz nocturna y sube el brillo");
        assert_eq!(chain.len(), 3);
        assert_eq!(chain[0], SiriIntent::MicMute);
        assert_eq!(chain[1], SiriIntent::ToggleNightShift(Some(true)));
        assert!(matches!(chain[2], SiriIntent::BrightnessDelta(d) if d > 0));
    }

    #[test]
    fn parses_siri_40_power_plans_quarter_snaps_and_tray_processes() {
        assert_eq!(parse_siri_command("pon modo alto rendimiento"), SiriIntent::SetPowerPlan(PowerPlan::HighPerformance));
        assert_eq!(parse_siri_command("high performance mode"), SiriIntent::SetPowerPlan(PowerPlan::HighPerformance));
        assert_eq!(parse_siri_command("activa modo ahorro de energía"), SiriIntent::SetPowerPlan(PowerPlan::PowerSaver));
        assert_eq!(parse_siri_command("power saver"), SiriIntent::SetPowerPlan(PowerPlan::PowerSaver));
        assert_eq!(parse_siri_command("modo equilibrado"), SiriIntent::SetPowerPlan(PowerPlan::Balanced));
        assert_eq!(parse_siri_command("balanced power"), SiriIntent::SetPowerPlan(PowerPlan::Balanced));
        assert_eq!(parse_siri_command("ventana arriba izquierda"), SiriIntent::SnapWindow(7));
        assert_eq!(parse_siri_command("snap top right"), SiriIntent::SnapWindow(8));
        assert_eq!(parse_siri_command("ventana abajo izquierda"), SiriIntent::SnapWindow(9));
        assert_eq!(parse_siri_command("snap bottom right"), SiriIntent::SnapWindow(10));
        assert_eq!(parse_siri_command("ver procesos en segundo plano"), SiriIntent::ToggleTrayPopover);
        assert_eq!(parse_siri_command("show background apps"), SiriIntent::ToggleTrayPopover);
    }

    #[test]
    fn siri_40_chained_power_and_quarter_snap_commands() {
        let chain = parse_siri_chain("pon modo alto rendimiento y ventana arriba derecha");
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0], SiriIntent::SetPowerPlan(PowerPlan::HighPerformance));
        assert_eq!(chain[1], SiriIntent::SnapWindow(8));
    }
}
