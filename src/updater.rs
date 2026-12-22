use std::fs::File;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::{tr, Language};
use crate::gfx::wide;

/// Single source of truth for the running Aether Interface Pro version (from `Cargo.toml`).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default update feed URL baked into builds (users can override in Settings → Actualizaciones,
/// or you can replace this with your GitHub Releases / website `version.json` URL before building `.msi`!).
pub const DEFAULT_UPDATE_FEED_URL: &str =
    "https://api.github.com/repos/aetherInterface/Aether-Interface/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRelease {
    pub version: String,
    pub msi_url: String,
    pub sha256: Option<String>,
    pub notes: String,
    pub published_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate { checked_at: String },
    Available(UpdateRelease),
    Downloading { version: String, progress_pct: u8 },
    Installing { version: String },
    Error(String),
}

#[derive(Debug, Clone)]
pub struct SharedUpdateState {
    pub status: UpdateStatus,
    pub silent_check: bool,
}

impl Default for SharedUpdateState {
    fn default() -> Self {
        Self {
            status: UpdateStatus::Idle,
            silent_check: false,
        }
    }
}

/// Normalizes shorthand feed values such as `"github:owner/repo"` into full GitHub Releases API URLs.
pub fn normalize_feed_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_UPDATE_FEED_URL.to_string();
    }
    if let Some(repo) = trimmed
        .strip_prefix("github:")
        .or_else(|| trimmed.strip_prefix("gh:"))
    {
        let clean = repo.trim().trim_matches('/');
        if clean.contains('/') {
            return format!("https://api.github.com/repos/{}/releases/latest", clean);
        }
    }
    trimmed.to_string()
}

/// Parses SemVer `"v1.2.3"` / `"1.2.3-beta"` -> `(1, 2, 3)`.
pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let clean = s
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()?
        .trim();
    let mut parts = clean.split('.');
    let maj = parts.next()?.parse::<u32>().ok()?;
    let min = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    let pat = parts.next().and_then(|p| p.parse::<u32>().ok()).unwrap_or(0);
    Some((maj, min, pat))
}

/// Returns `true` strictly when `remote` is a newer SemVer than `current`.
pub fn is_newer_version(current: &str, remote: &str) -> bool {
    match (parse_semver(current), parse_semver(remote)) {
        (Some(c), Some(r)) => r > c,
        _ => false,
    }
}

/// Extracts a 64-character lowercase hexadecimal SHA-256 digest if present in release notes or checksum text.
pub fn extract_sha256_from_text(text: &str) -> Option<String> {
    for token in text.split(|c: char| !c.is_ascii_hexdigit()) {
        if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(token.to_lowercase());
        }
    }
    None
}

/// Parses BOTH custom `version.json` manifests AND official GitHub Releases `/releases/latest` JSON!
pub fn parse_update_payload(json_str: &str) -> Result<UpdateRelease, String> {
    let v: Value = serde_json::from_str(json_str).map_err(|e| format!("JSON inválido: {}", e))?;

    // Format A: Universal `version.json` manifest
    if let (Some(ver), Some(msi_url)) = (
        v.get("version").and_then(|x| x.as_str()),
        v.get("msi_url")
            .or_else(|| v.get("url"))
            .and_then(|x| x.as_str()),
    ) {
        let version = ver.trim().trim_start_matches(['v', 'V']).to_string();
        if parse_semver(&version).is_none() {
            return Err(format!("Versión inválida: {}", ver));
        }
        let sha256 = v
            .get("sha256")
            .and_then(|x| x.as_str())
            .and_then(extract_sha256_from_text);
        let notes = v
            .get("notes")
            .or_else(|| v.get("changelog"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let published_at = v
            .get("published_at")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        return Ok(UpdateRelease {
            version,
            msi_url: msi_url.trim().to_string(),
            sha256,
            notes,
            published_at,
        });
    }

    // Format B: Official GitHub Releases API JSON (`/repos/OWNER/REPO/releases/latest`)
    if let Some(tag) = v.get("tag_name").and_then(|x| x.as_str()) {
        let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
        if parse_semver(&version).is_none() {
            return Err(format!("Tag GitHub inválido: {}", tag));
        }
        let assets = v
            .get("assets")
            .and_then(|x| x.as_array())
            .ok_or_else(|| "La release no contiene archivos adjuntos (.msi)".to_string())?;

        // Prefer `.msi` x64 installer asset
        let mut msi_url: Option<String> = None;
        let mut msi_name: Option<String> = None;
        let mut asset_digest: Option<String> = None;
        let mut sha_asset_url: Option<String> = None;
        for a in assets {
            let name = a
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_lowercase();
            let dl = a
                .get("browser_download_url")
                .and_then(|x| x.as_str())
                .unwrap_or("");
            if dl.is_empty() {
                continue;
            }
            if name.ends_with(".msi") {
                if msi_url.is_none() || name.contains("x64") {
                    msi_url = Some(dl.to_string());
                    msi_name = Some(name.clone());
                    asset_digest = a.get("digest").and_then(|v| v.as_str()).and_then(extract_sha256_from_text);
                }
            } else if name.ends_with(".sha256") || name.contains("sha256") {
                sha_asset_url = Some(dl.to_string());
            }
        }
        let msi_url = msi_url.ok_or_else(|| {
            "No se encontró ningún instalador .msi en la última release".to_string()
        })?;
        let body = v
            .get("body")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let matching_checksum = msi_name.as_ref().and_then(|name| {
            let checksum_name = format!("{name}.sha256");
            assets.iter().find(|a| a.get("name").and_then(|v| v.as_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(&checksum_name)))
                .and_then(|a| a.get("browser_download_url")).and_then(|v| v.as_str())
        });
        let sha256 = asset_digest.or_else(|| matching_checksum
            .and_then(|url| fetch_text_from_url(url).ok())
            .and_then(|s| extract_sha256_from_text(&s)))
            .or_else(|| if sha_asset_url.is_none() { extract_sha256_from_text(&body) } else { None });
        let published_at = v
            .get("published_at")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        return Ok(UpdateRelease {
            version,
            msi_url,
            sha256,
            notes: body,
            published_at,
        });
    }

    Err("Formato de feed no reconocido (usa GitHub Releases o version.json)".to_string())
}

/// Spawns a lightweight background thread to check for updates via WinHTTP (0 MB idle RAM!).
pub fn spawn_update_check(
    host_hwnd: HWND,
    notify_msg: u32,
    state: Arc<Mutex<SharedUpdateState>>,
    feed_url: String,
    lang: Language,
    silent: bool,
) {
    {
        if let Ok(mut st) = state.lock() {
            if matches!(
                st.status,
                UpdateStatus::Checking
                    | UpdateStatus::Downloading { .. }
                    | UpdateStatus::Installing { .. }
            ) {
                return;
            }
            st.status = UpdateStatus::Checking;
            st.silent_check = silent;
        }
    }
    let hwnd_raw = host_hwnd.0 as isize;
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut _), notify_msg, WPARAM(0), LPARAM(0));
    }

    std::thread::spawn(move || {
        let url = normalize_feed_url(&feed_url);
        let result = fetch_text_from_url(&url).and_then(|body| parse_update_payload(&body));
        let next_status = match result {
            Ok(rel) => {
                if is_newer_version(CURRENT_VERSION, &rel.version) {
                    UpdateStatus::Available(rel)
                } else {
                    let lt = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                    UpdateStatus::UpToDate {
                        checked_at: format!("{:02}:{:02}", lt.wHour, lt.wMinute),
                    }
                }
            }
            Err(err) => {
                if silent {
                    // Never bother user with offline errors on silent startup checks
                    UpdateStatus::Idle
                } else {
                    let msg = if err.contains("404") {
                        tr(
                            lang,
                            "No hay releases publicadas todavía en esa URL (404)",
                            "No published releases found at that URL yet (404)",
                        )
                        .to_string()
                    } else {
                        err
                    };
                    UpdateStatus::Error(msg)
                }
            }
        };

        if let Ok(mut st) = state.lock() {
            st.status = next_status;
        }
        unsafe {
            let _ = PostMessageW(HWND(hwnd_raw as *mut _), notify_msg, WPARAM(1), LPARAM(0));
        }
    });
}

/// Spawns a background download of the `.msi` installer, verifies SHA-256, and triggers silent upgrade!
pub fn spawn_download_and_install(
    host_hwnd: HWND,
    notify_msg: u32,
    state: Arc<Mutex<SharedUpdateState>>,
    release: UpdateRelease,
    lang: Language,
) {
    {
        if let Ok(mut st) = state.lock() {
            if matches!(
                st.status,
                UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. }
            ) {
                return;
            }
            st.status = UpdateStatus::Downloading {
                version: release.version.clone(),
                progress_pct: 0,
            };
            st.silent_check = false;
        }
    }
    let hwnd_raw = host_hwnd.0 as isize;
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut _), notify_msg, WPARAM(0), LPARAM(0));
    }

    std::thread::spawn(move || {
        let upd_dir = std::env::temp_dir().join(format!("AetherUpdate-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
        if std::fs::create_dir(&upd_dir).is_err() {
            if let Ok(mut st) = state.lock() { st.status = UpdateStatus::Error("No se pudo crear el directorio de actualización".into()); }
            unsafe { let _ = PostMessageW(HWND(hwnd_raw as *mut _), notify_msg, WPARAM(1), LPARAM(0)); }
            return;
        }
        let safe_ver: String = release
            .version
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
            .collect();
        let msi_path = upd_dir.join(format!("AetherInterface-{}-x64.msi", safe_ver));

        let state_cb = Arc::clone(&state);
        let ver_cb = release.version.clone();
        let last_pct = std::sync::atomic::AtomicU8::new(0);

        let dl_res = if !release.msi_url.starts_with("https://") || release.sha256.as_ref().and_then(|s| extract_sha256_from_text(s)).is_none() { Err("La actualización requiere HTTPS y SHA-256".to_string()) } else { download_url_to_file(&release.msi_url, &msi_path, |pct| {
            let prev = last_pct.swap(pct, std::sync::atomic::Ordering::Relaxed);
            if pct != prev {
                if let Ok(mut st) = state_cb.lock() {
                    st.status = UpdateStatus::Downloading {
                        version: ver_cb.clone(),
                        progress_pct: pct,
                    };
                }
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as *mut _), notify_msg, WPARAM(0), LPARAM(0));
                }
            }
        }) };

match dl_res {
            Ok(()) => {
                // Verify cryptographic SHA-256 digest when published in the release manifest!
                if let Some(expected) = &release.sha256 {
                    match std::fs::read(&msi_path) {
                        Ok(bytes) => {
                            let actual = sha256_hex(&bytes);
                            if !actual.eq_ignore_ascii_case(expected) {
                                let _ = std::fs::remove_file(&msi_path);
                                if let Ok(mut st) = state.lock() {
                                    st.status = UpdateStatus::Error(
                                        tr(
                                            lang,
                                            "Error de seguridad: el hash SHA-256 del .msi no coincide",
                                            "Security error: downloaded .msi SHA-256 mismatch",
                                        )
                                        .to_string(),
                                    );
                                }
                                unsafe {
                                    let _ = PostMessageW(
                                        HWND(hwnd_raw as *mut _),
                                        notify_msg,
                                        WPARAM(1),
                                        LPARAM(0),
                                    );
                                }
                                return;
                            }
                        }
                        Err(e) => {
                            if let Ok(mut st) = state.lock() {
                                st.status = UpdateStatus::Error(format!("Error leyendo .msi: {}", e));
                            }
                            unsafe {
                                let _ = PostMessageW(
                                    HWND(hwnd_raw as *mut _),
                                    notify_msg,
                                    WPARAM(1),
                                    LPARAM(0),
                                );
                            }
                            return;
                        }
                    }
                }

                // Launch passive MSI self-upgrade runner & notify coordinator to exit cleanly (`wparam = 2`)!
                let signature_ok = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", "if ((Get-AuthenticodeSignature -LiteralPath $env:AETHER_MSI).Status -ne 'Valid') { exit 1 }"])
                    .env("AETHER_MSI", &msi_path)
                    .creation_flags(0x0800_0000)
                    .status().is_ok_and(|s| s.success());
                if !signature_ok {
                    let _ = std::fs::remove_file(&msi_path);
                    if let Ok(mut st) = state.lock() { st.status = UpdateStatus::Error("Firma MSI no válida".into()); }
                    unsafe { let _ = PostMessageW(HWND(hwnd_raw as *mut _), notify_msg, WPARAM(1), LPARAM(0)); }
                    return;
                }
                match launch_msi_upgrade_helper(&msi_path) {
                    Ok(()) => {
                        if let Ok(mut st) = state.lock() {
                            st.status = UpdateStatus::Installing {
                                version: release.version.clone(),
                            };
                        }
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                notify_msg,
                                WPARAM(2), // Signals main coordinator to QuitAndRestore cleanly!
                                LPARAM(0),
                            );
                        }
                    }
                    Err(e) => {
                        if let Ok(mut st) = state.lock() {
                            st.status = UpdateStatus::Error(e);
                        }
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                notify_msg,
                                WPARAM(1),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
            Err(e) => {
                if let Ok(mut st) = state.lock() {
                    st.status = UpdateStatus::Error(e);
                }
                unsafe {
                    let _ = PostMessageW(HWND(hwnd_raw as *mut _), notify_msg, WPARAM(1), LPARAM(0));
                }
            }
        }
    });
}

/// Spawns a hidden self-deleting Windows Installer helper that waits for Aether to close,
/// installs the `.msi` cleanly with `/passive /norestart`, and relaunches the updated Aether!
fn launch_msi_upgrade_helper(msi_path: &Path) -> Result<(), String> {
    let script_path = msi_path.with_extension("ps1");
    let script = r#"
$ErrorActionPreference = 'Stop'
try {
    Wait-Process -Id ([int]$env:AETHER_PID) -ErrorAction SilentlyContinue
    $p = Start-Process msiexec.exe -ArgumentList @('/i', ('"' + $env:AETHER_MSI + '"'), '/passive', '/norestart') -Wait -PassThru
    if ($p.ExitCode -eq 0 -or $p.ExitCode -eq 3010) {
        Start-Process -FilePath $env:AETHER_EXE
    }
} finally {
    Remove-Item -LiteralPath $env:AETHER_MSI -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $PSCommandPath -ErrorAction SilentlyContinue
}
"#;
    std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let status = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script_path)
        .env("AETHER_PID", std::process::id().to_string())
        .env("AETHER_MSI", msi_path)
        .env("AETHER_EXE", exe)
        .creation_flags(0x0800_0000)
        .spawn().map_err(|e| e.to_string())?;
    drop(status);
    Ok(())
}
/// Parses `https://host[:port]/path` or `http://host[:port]/path`.
fn parse_http_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("La URL debe empezar por https:// o http://".to_string());
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 }))
        }
        _ => (host_port.to_string(), if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err("Host vacío en la URL de actualización".to_string());
    }
    Ok((secure, host, port, path))
}

fn fetch_text_from_url(url: &str) -> Result<String, String> {
    // Support local file:// or direct Windows paths for offline testing & LAN mirrors!
    if let Some(local) = url.strip_prefix("file:///") {
        let p = local.replace('/', "\\");
        return std::fs::read_to_string(&p)
            .map_err(|e| format!("No se pudo leer {}: {}", p, e));
    }
    if Path::new(url).exists() {
        return std::fs::read_to_string(url)
            .map_err(|e| format!("No se pudo leer {}: {}", url, e));
    }

    let mut data = Vec::new();
    winhttp_download(url, |chunk, _| {
        data.extend_from_slice(chunk);
        Ok(())
    })?;
    String::from_utf8(data).map_err(|_| "Respuesta no es texto UTF-8 válido".to_string())
}

fn download_url_to_file<F: Fn(u8)>(url: &str, dest: &Path, on_progress: F) -> Result<(), String> {
    if let Some(local) = url.strip_prefix("file:///") {
        let p = local.replace('/', "\\");
        std::fs::copy(&p, dest).map_err(|e| format!("Error copiando .msi local: {}", e))?;
        on_progress(100);
        return Ok(());
    }
    if Path::new(url).exists() {
        std::fs::copy(url, dest).map_err(|e| format!("Error copiando .msi local: {}", e))?;
        on_progress(100);
        return Ok(());
    }

    let mut file = File::create(dest).map_err(|e| format!("No se pudo crear archivo: {}", e))?;
    let mut written: u64 = 0;
    winhttp_download(url, |chunk, total_opt| {
        file.write_all(chunk)
            .map_err(|e| format!("Error escribiendo descarga: {}", e))?;
        written += chunk.len() as u64;
        if let Some(total) = total_opt.filter(|&t| t > 0) {
            let pct = ((written * 100) / total).min(100) as u8;
            on_progress(pct);
        }
        Ok(())
    })?;
    file.flush().map_err(|e| e.to_string())?;
    on_progress(100);
    Ok(())
}

fn winhttp_download<F>(url: &str, mut on_chunk: F) -> Result<(), String>
where
    F: FnMut(&[u8], Option<u64>) -> Result<(), String>,
{
    let (secure, host, port, path) = parse_http_url(url)?;
    unsafe {
        let ua = wide(&format!("AetherInterfacePro/{}", CURRENT_VERSION));
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return Err("No se pudo iniciar WinHTTP".to_string());
        }
        let _ = WinHttpSetTimeouts(h_session, 8000, 10000, 15000, 30000);
        let whost = wide(&host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(whost.as_ptr()), port, 0);
        if h_connect.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return Err(format!("No se pudo conectar con {}", host));
        }

        let wverb = wide("GET");
        let wpath = wide(&path);
        let flags = if secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let h_req = WinHttpOpenRequest(
            h_connect,
            PCWSTR(wverb.as_ptr()),
            PCWSTR(wpath.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return Err("Error creando petición HTTP".to_string());
        }

        let headers = wide("Accept: application/vnd.github+json, application/json, */*\r\n");
        let _ = WinHttpAddRequestHeaders(
            h_req,
            &headers[..headers.len().saturating_sub(1)],
            WINHTTP_ADDREQ_FLAG_ADD,
        );

        let send_ok = WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_ok();
        if !send_ok {
            let _ = WinHttpCloseHandle(h_req);
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return Err(format!("Sin respuesta de {} (revisa tu conexión)", host));
        }

        // Check HTTP status code
        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let status_ok = WinHttpQueryHeaders(
            h_req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status_code as *mut _ as *mut _),
            &mut status_len,
            std::ptr::null_mut(),
        ).is_ok();
        if !status_ok || !(200..300).contains(&status_code) {
            let _ = WinHttpCloseHandle(h_req);
            let _ = WinHttpCloseHandle(h_connect);
            let _ = WinHttpCloseHandle(h_session);
            return Err(format!("El servidor respondió HTTP {}", status_code));
        }

        // Read optional Content-Length for smooth download progress bar
        let mut cl_u32: u32 = 0;
        let mut cl_len = std::mem::size_of::<u32>() as u32;
        let total_opt = if WinHttpQueryHeaders(
            h_req,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut cl_u32 as *mut _ as *mut _),
            &mut cl_len,
            std::ptr::null_mut(),
        )
        .is_ok()
            && cl_u32 > 0
        {
            Some(cl_u32 as u64)
        } else {
            None
        };

        let mut received: u64 = 0;
        let mut err_out: Option<String> = None;
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() { err_out = Some("Descarga interrumpida".into()); break; }
            if avail == 0 {
                break;
            }
            let to_read = avail.min(65536) as usize;
            let mut buf = vec![0u8; to_read];
            let mut read: u32 = 0;
            if WinHttpReadData(h_req, buf.as_mut_ptr() as *mut _, to_read as u32, &mut read).is_err()
                || read == 0
            {
                err_out = Some("Descarga interrumpida".into());
                break;
            }
            received += read as u64;
            if let Err(e) = on_chunk(&buf[..read as usize], total_opt) {
                err_out = Some(e);
                break;
            }
        }

        if total_opt.is_some_and(|n| n != received) {
            err_out = Some("Descarga incompleta".into());
        }
        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_connect);
        let _ = WinHttpCloseHandle(h_session);
        if let Some(e) = err_out {
            return Err(e);
        }
    }
    Ok(())
}

/// Zero-dependency pure-Rust RFC 6234 SHA-256 implementation for cryptographic `.msi` verification!
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in msg.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{:08x}", word));
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_and_feed_normalization() {
        assert!(is_newer_version("1.0.0", "1.0.1"));
        assert!(is_newer_version("1.0.0", "v1.2.0"));
        assert!(is_newer_version("1.9.9", "2.0.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0"));
        assert!(!is_newer_version("1.2.0", "1.1.9"));

        assert_eq!(
            normalize_feed_url("github:rocke/aether-interface"),
            "https://api.github.com/repos/rocke/aether-interface/releases/latest"
        );
    }

    #[test]
    fn parses_both_version_json_and_github_releases() {
        let custom = r#"{
            "version": "1.1.0",
            "msi_url": "https://example.com/AetherInterface-1.1.0-x64.msi",
            "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "notes": "Mejoras de rendimiento"
        }"#;
        let r1 = parse_update_payload(custom).unwrap();
        assert_eq!(r1.version, "1.1.0");
        assert!(r1.sha256.is_some());

        let gh = r#"{
            "tag_name": "v1.2.0",
            "published_at": "2026-12-20T18:00:00Z",
            "body": "Nuevos widgets\nSHA256: e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "assets": [
                {"name": "AetherInterface-1.2.0-x64.msi", "browser_download_url": "https://github.com/x/y/releases/download/v1.2.0/AetherInterface-1.2.0-x64.msi"}
            ]
        }"#;
        let r2 = parse_update_payload(gh).unwrap();
        assert_eq!(r2.version, "1.2.0");
        assert!(r2.msi_url.ends_with(".msi"));
        assert_eq!(
            r2.sha256.as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }

    #[test]
    fn sha256_matches_official_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn updater_rejects_malformed_or_missing_msi_payloads() {
        assert!(parse_update_payload("not json").is_err());
        assert!(parse_update_payload("{}").is_err());
        let no_msi = r#"{"tag_name":"v2.1.0","assets":[{"name":"notes.txt","browser_download_url":"https://x/y.txt"}]}"#;
        assert!(parse_update_payload(no_msi).is_err());
    }

    #[test]
    fn current_version_parses_as_valid_semver() {
        let parts: Vec<u32> = CURRENT_VERSION.split('.').filter_map(|p| p.parse().ok()).collect();
        assert_eq!(parts.len(), 3);
        assert!(parts[0] >= 2);
    }
}
