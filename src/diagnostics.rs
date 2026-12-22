use std::io::Write;

/// Best-effort bounded local diagnostics. Never include clipboard or note contents.
pub fn log(message: &str) {
    let path = crate::config::app_data_dir().join("aether.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 2 * 1024 * 1024) {
        let _ = std::fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let _ = writeln!(file, "{time} {message}");
    }
}
