//! Reversible per-user filesystem folder verbs. Explorer remains the Windows desktop shell.
use crate::config::app_data_dir;
use crate::gfx::wide;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const VERB: &str = "AetherInterfacePro.Finder";
const OWNER: &str = "AetherInterfacePro";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const AGENT_NAME: &str = "AetherFinderAgent";
const ROOTS: [&str; 2] = [
    r"Software\Classes\Directory\shell",
    r"Software\Classes\Drive\shell",
];
static ACTIVE: AtomicBool = AtomicBool::new(false);
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}
pub fn set_active(value: bool) {
    ACTIVE.store(value, Ordering::Relaxed);
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Value {
    ty: u32,
    bytes: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Backup {
    defaults: Vec<Option<Value>>,
    command: String,
    agent_original: Option<Value>,
    agent_command: String,
}

fn backup_path() -> PathBuf {
    app_data_dir().join("finder-associations.json")
}
fn disabled_path() -> PathBuf {
    app_data_dir().join("finder-associations-disabled")
}
fn verb_path(root: &str) -> String {
    format!(r"{root}\{VERB}")
}
fn command_path(root: &str) -> String {
    format!(r"{root}\command")
}
fn check(code: WIN32_ERROR) -> Result<(), String> {
    if code.0 == 0 {
        Ok(())
    } else {
        Err(format!("Registro de Windows: {}", code.0))
    }
}
fn string_value(s: &str) -> Value {
    Value {
        ty: REG_SZ.0,
        bytes: wide(s).into_iter().flat_map(u16::to_le_bytes).collect(),
    }
}
fn text(value: &Value) -> Option<String> {
    if value.ty != REG_SZ.0 || value.bytes.len() & 1 != 0 {
        return None;
    }
    let units: Vec<_> = (0..value.bytes.len())
        .step_by(2)
        .map(|i| u16::from_le_bytes([value.bytes[i], value.bytes[i + 1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16(&units).ok()
}
fn read(key: &str, name: &str) -> Result<Option<Value>, String> {
    unsafe {
        let key = wide(key);
        let name = wide(name);
        let mut h = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            0,
            KEY_QUERY_VALUE,
            &mut h,
        );
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status)?;
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let status = RegQueryValueExW(
            h,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        );
        if status == ERROR_FILE_NOT_FOUND {
            let _ = RegCloseKey(h);
            return Ok(None);
        }
        if status.0 != 0 || size > 65536 {
            let _ = RegCloseKey(h);
            return Err("No se pudo leer el registro.".into());
        }
        let mut bytes = vec![0u8; size as usize];
        let status = RegQueryValueExW(
            h,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut ty),
            Some(bytes.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(h);
        check(status)?;
        bytes.truncate(size as usize);
        Ok(Some(Value { ty: ty.0, bytes }))
    }
}
fn key_exists(key: &str) -> Result<bool, String> {
    unsafe {
        let key = wide(key);
        let mut h = HKEY::default();
        let status = RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), 0, KEY_READ, &mut h);
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        check(status)?;
        let _ = RegCloseKey(h);
        Ok(true)
    }
}
fn write(key: &str, name: &str, value: &Value) -> Result<(), String> {
    unsafe {
        let key = wide(key);
        let name = wide(name);
        let mut h = HKEY::default();
        check(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut h,
            None,
        ))?;
        let result = check(RegSetValueExW(
            h,
            PCWSTR(name.as_ptr()),
            0,
            REG_VALUE_TYPE(value.ty),
            Some(&value.bytes),
        ));
        let _ = RegCloseKey(h);
        result
    }
}
fn remove_value(key: &str, name: &str) -> Result<(), String> {
    unsafe {
        let key = wide(key);
        let name = wide(name);
        let mut h = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut h,
        );
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(status)?;
        let status = RegDeleteValueW(h, PCWSTR(name.as_ptr()));
        let _ = RegCloseKey(h);
        if status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            check(status)
        }
    }
}
fn notify() {
    #[cfg(test)]
    if std::env::var_os("AETHER_FINDER_REGISTRY_TEST").is_some() {
        return;
    }
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}
fn save_backup(backup: &Backup) -> Result<(), String> {
    use std::io::Write;
    let path = backup_path();
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(backup).map_err(|e| e.to_string())?;
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(tmp, path).map_err(|e| e.to_string())
}
fn load_backup() -> Result<Option<Backup>, String> {
    match std::fs::read(backup_path()) {
        Ok(bytes) => {
            let backup: Backup = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if backup.defaults.len() != ROOTS.len() {
                return Err("Copia del registro no válida.".into());
            }
            Ok(Some(backup))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
fn owned(root: &str) -> Result<bool, String> {
    Ok(read(&verb_path(root), "AetherOwner")?
        .as_ref()
        .and_then(text)
        .as_deref()
        == Some(OWNER))
}
fn restore(backup: &Backup) -> Result<(), String> {
    let mut error = None;
    let agent_result = (|| {
        if read(RUN, AGENT_NAME)?.as_ref().and_then(text).as_deref() == Some(&backup.agent_command)
        {
            if let Some(value) = &backup.agent_original {
                write(RUN, AGENT_NAME, value)?;
            } else {
                remove_value(RUN, AGENT_NAME)?;
            }
        }
        Ok::<_, String>(())
    })();
    if let Err(e) = agent_result {
        error = Some(e);
    }
    for (root, original) in ROOTS.iter().zip(&backup.defaults) {
        let result = (|| {
            let current = read(root, "")?;
            if current.as_ref().and_then(text).as_deref() == Some(VERB) {
                if let Some(value) = original {
                    write(root, "", value)?;
                } else {
                    remove_value(root, "")?;
                }
            }
            let verb = verb_path(root);
            let command = read(&command_path(&verb), "")?.as_ref().and_then(text);
            if owned(root)? && (command.is_none() || command.as_deref() == Some(&backup.command)) {
                unsafe {
                    check(RegDeleteTreeW(
                        HKEY_CURRENT_USER,
                        PCWSTR(wide(&verb).as_ptr()),
                    ))?;
                }
            }
            Ok::<_, String>(())
        })();
        if let Err(e) = result {
            error = Some(e);
        }
    }
    notify();
    if let Some(e) = error {
        return Err(e);
    }
    std::fs::remove_file(backup_path()).map_err(|e| e.to_string())
}

/// Install only HKCU verbs for real directories and drives. No Explorer executable or shell replacement.
pub fn enable(explicit: bool) -> Result<(), String> {
    if !explicit && disabled_path().exists() {
        return Ok(());
    }
    if explicit {
        let _ = std::fs::remove_file(disabled_path());
    }
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let command = format!(r#""{exe}" --finder-path "%1\.""#);
    let agent_command = format!(r#""{exe}" --finder-agent"#);
    if let Some(backup) = load_backup()? {
        let intact = ROOTS.iter().all(|root| {
            owned(root).unwrap_or(false)
                && read(root, "")
                    .ok()
                    .flatten()
                    .as_ref()
                    .and_then(text)
                    .as_deref()
                    == Some(VERB)
                && read(&command_path(&verb_path(root)), "")
                    .ok()
                    .flatten()
                    .as_ref()
                    .and_then(text)
                    .as_deref()
                    == Some(&backup.command)
        });
        let agent_intact = read(RUN, AGENT_NAME)?.as_ref().and_then(text).as_deref()
            == Some(&backup.agent_command);
        if intact
            && agent_intact
            && backup.command == command
            && backup.agent_command == agent_command
        {
            set_active(true);
            return Ok(());
        }
        // Respect changes made after installation and recover before registering a moved executable.
        restore(&backup)?;
        if !explicit && (!intact || !agent_intact) {
            std::fs::write(disabled_path(), b"disabled").map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    for root in ROOTS {
        if key_exists(&verb_path(root))? {
            return Err("El verbo de Finder ya existe y no se modificará.".into());
        }
    }
    let backup = Backup {
        defaults: ROOTS
            .iter()
            .map(|root| read(root, ""))
            .collect::<Result<_, _>>()?,
        command,
        agent_original: read(RUN, AGENT_NAME)?,
        agent_command,
    };
    save_backup(&backup)?;
    let result = (|| {
        for root in ROOTS {
            let verb = verb_path(root);
            write(&verb, "AetherOwner", &string_value(OWNER))?;
            write(&verb, "MUIVerb", &string_value("Aether Finder"))?;
            write(&verb, "Icon", &string_value(&format!(r#""{exe}",0"#)))?;
            write(&command_path(&verb), "", &string_value(&backup.command))?;
        }
        for root in ROOTS {
            write(root, "", &string_value(VERB))?;
        }
        write(RUN, AGENT_NAME, &string_value(&backup.agent_command))?;
        Ok::<_, String>(())
    })();
    if let Err(e) = result {
        let _ = restore(&backup);
        return Err(e);
    }
    notify();
    set_active(true);
    Ok(())
}

pub fn configured() -> bool {
    !disabled_path().exists() && load_backup().ok().flatten().is_some()
}

/// Permanently unregisters any Aether Finder HKCU folder/drive verbs and restores native Windows File Explorer.
pub fn disable() -> Result<(), String> {
    let _ = std::fs::write(disabled_path(), b"disabled");
    if let Ok(Some(backup)) = load_backup() {
        let _ = restore(&backup);
    }
    // Even if backup file was moved or missing after an upgrade, force-clean any leftover Aether Finder HKCU entries!
    #[cfg(not(test))]
    let is_isolated_test = false;
    #[cfg(test)]
    let is_isolated_test = std::env::var_os("AETHER_FINDER_REGISTRY_TEST").is_some();
    if !is_isolated_test {
        if let Ok(Some(v)) = read(RUN, AGENT_NAME) {
            if text(&v).map(|s| s.to_lowercase().contains("aether-interface")).unwrap_or(false) {
                let _ = remove_value(RUN, AGENT_NAME);
            }
        }
        for root in ROOTS {
            if read(root, "").ok().flatten().as_ref().and_then(text).as_deref() == Some(VERB) {
                let _ = remove_value(root, "");
            }
            if owned(root).unwrap_or(false) {
                let verb = verb_path(root);
                unsafe {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(&verb).as_ptr()));
                }
            }
        }
        notify();
    }
    set_active(false);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_strings_preserve_unicode_and_terminators() {
        let value = string_value(r#""C:\José\Finder.exe" --finder-path "%1\.""#);
        assert_eq!(
            text(&value).as_deref(),
            Some(r#""C:\José\Finder.exe" --finder-path "%1\.""#)
        );
        assert_eq!(&value.bytes[value.bytes.len() - 2..], &[0, 0]);
    }

    #[test]
    fn registration_roundtrip_in_isolated_hive() {
        const CHILD: &str = "AETHER_FINDER_REGISTRY_TEST";
        if std::env::var_os(CHILD).is_none() {
            let dir =
                std::env::temp_dir().join(format!("aether-finder-reg-test-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "finder::association::tests::registration_roundtrip_in_isolated_hive",
                ])
                .env(CHILD, "1")
                .env("APPDATA", &dir)
                .status()
                .unwrap();
            let app = dir.join("AetherInterface");
            for name in [
                "finder-associations.json",
                "finder-associations.tmp",
                "finder-associations-disabled",
            ] {
                let _ = std::fs::remove_file(app.join(name));
            }
            let _ = std::fs::remove_dir(&app);
            let _ = std::fs::remove_dir(&dir);
            assert!(status.success());
            return;
        }
        struct Sandbox {
            key: HKEY,
            path: String,
        }
        impl Drop for Sandbox {
            fn drop(&mut self) {
                unsafe {
                    let _ = RegOverridePredefKey(HKEY_CURRENT_USER, HKEY::default());
                    let _ = RegCloseKey(self.key);
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(&self.path).as_ptr()));
                }
            }
        }
        unsafe {
            let path = format!(r"Software\AetherFinderRegistryTest_{}", std::process::id());
            let mut key = HKEY::default();
            check(RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide(&path).as_ptr()),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_ALL_ACCESS,
                None,
                &mut key,
                None,
            ))
            .unwrap();
            let _sandbox = Sandbox { key, path };
            check(RegOverridePredefKey(HKEY_CURRENT_USER, key)).unwrap();
            let original = string_value("Previous");
            write(ROOTS[0], "", &original).unwrap();
            write(RUN, AGENT_NAME, &original).unwrap();
            enable(true).unwrap();
            for root in ROOTS {
                assert_eq!(
                    read(root, "").unwrap().as_ref().and_then(text).as_deref(),
                    Some(VERB)
                );
            }
            assert!(configured());
            disable().unwrap();
            assert_eq!(read(ROOTS[0], "").unwrap(), Some(original.clone()));
            assert_eq!(read(ROOTS[1], "").unwrap(), None);
            assert_eq!(read(RUN, AGENT_NAME).unwrap(), Some(original));
            assert!(!configured());
            enable(false).unwrap();
            assert!(!configured());
            enable(true).unwrap();
            let changed = string_value("Changed by user");
            write(ROOTS[0], "", &changed).unwrap();
            write(RUN, AGENT_NAME, &changed).unwrap();
            disable().unwrap();
            assert_eq!(read(ROOTS[0], "").unwrap(), Some(changed.clone()));
            assert_eq!(read(RUN, AGENT_NAME).unwrap(), Some(changed));
        }
    }
}
