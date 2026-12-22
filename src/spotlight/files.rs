use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub(super) const READY: u32 = WM_APP + 52;
pub(super) type FileItem = (String, String, String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Query {
    pub text: String,
    pub deep: bool,
}

pub(super) fn query_for(input: &str) -> Option<Query> {
    let input = input.trim();
    let lower = input.to_lowercase();
    if matches!(lower.as_str(), "recent files" | "archivos recientes" | "recientes") {
        return Some(Query { text: String::new(), deep: false });
    }
    let explicit = lower.strip_prefix("files ").or_else(|| lower.strip_prefix("archivos "));
    let (text, deep) = match explicit {
        Some(text) => (text.trim(), true),
        None if matches!(lower.as_str(), "files" | "archivos") => return None,
        None => (lower.as_str(), false),
    };
    if text.chars().count() < 2 || text.chars().count() > 128
        || text.starts_with(['>', ':', '#']) || text.contains("://") {
        return None;
    }
    Some(Query { text: text.to_owned(), deep })
}

pub(super) struct FileSearch {
    requests: mpsc::Sender<Option<(u64, Query)>>,
    results: mpsc::Receiver<(u64, Vec<FileItem>)>,
    generation: Arc<AtomicU64>,
    current: Option<Query>,
    pub pending: bool,
}

impl FileSearch {
    pub fn new(hwnd: HWND) -> Self {
        let (requests, incoming) = mpsc::channel::<Option<(u64, Query)>>();
        let (outgoing, results) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&generation);
        let raw = hwnd.0 as isize;
        std::thread::spawn(move || {
            use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads};
            while let Ok(mut request) = incoming.recv() {
                // Wait for typing to settle and discard superseded requests.
                loop {
                    match incoming.recv_timeout(Duration::from_millis(300)) {
                        Ok(next) => request = next,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                let Some((id, query)) = request else { continue; };
                let roots = [
                    (crate::shell::known_folder(&FOLDERID_Desktop), "Escritorio"),
                    (crate::shell::known_folder(&FOLDERID_Documents), "Documentos"),
                    (crate::shell::known_folder(&FOLDERID_Downloads), "Descargas"),
                ].into_iter().filter_map(|(path, label)| path.map(|p| (p, label.to_owned()))).collect();
                if let Some(files) = collect(roots, &query, || worker_generation.load(Ordering::Acquire) != id) {
                    if outgoing.send((id, files)).is_err() { break; }
                    unsafe { let _ = PostMessageW(HWND(raw as *mut _), READY, WPARAM(0), LPARAM(0)); }
                }
            }
        });
        Self { requests, results, generation, current: None, pending: false }
    }

    pub fn request(&mut self, query: Option<Query>) -> bool {
        if self.current == query { return false; }
        let id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.pending = query.is_some();
        self.current = query.clone();
        if self.requests.send(query.map(|q| (id, q))).is_err() { self.pending = false; }
        true
    }

    pub fn poll(&mut self) -> Option<Vec<FileItem>> {
        let mut latest = None;
        while let Ok((id, files)) = self.results.try_recv() {
            if id == self.generation.load(Ordering::Acquire) && self.current.is_some() {
                self.pending = false;
                latest = Some(files);
            }
        }
        latest
    }
}

fn collect(
    roots: Vec<(PathBuf, String)>,
    query: &Query,
    cancelled: impl Fn() -> bool,
) -> Option<Vec<FileItem>> {
    let mut queue: VecDeque<_> = roots.into_iter().map(|(p, label)| (p, label, 0usize)).collect();
    let mut matches = Vec::new();
    let mut visited = 0usize;
    let budget = if query.deep { 12_000 } else { 2_500 };
    let max_depth = if query.deep { 6 } else { 0 };
    while let Some((dir, label, depth)) = queue.pop_front() {
        if cancelled() { return None; }
        let Ok(entries) = std::fs::read_dir(dir) else { continue; };
        for entry in entries.flatten() {
            if cancelled() { return None; }
            visited += 1;
            if visited > budget { break; }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.eq_ignore_ascii_case("desktop.ini")
                || name.eq_ignore_ascii_case("node_modules") { continue; }
            let Ok(kind) = entry.file_type() else { continue; };
            if kind.is_symlink() { continue; }
            let path = entry.path();
            if kind.is_dir() {
                // Avoid junctions and cloud reparse points, which can lead outside the roots.
                let reparse = entry.metadata().map(|m| m.file_attributes() & 0x400 != 0).unwrap_or(true);
                if depth < max_depth && !reparse { queue.push_back((path, label.clone(), depth + 1)); }
                continue;
            }
            if !kind.is_file() || name.to_ascii_lowercase().ends_with(".lnk") { continue; }
            let score = if query.text.is_empty() {
                entry.metadata().ok().and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs().min(i64::MAX as u64) as i64)
            } else {
                super::fuzzy_score(&name.to_lowercase(), &query.text).map(i64::from)
            };
            if let Some(score) = score {
                matches.push((score, name, path.to_string_lossy().into_owned(), label.clone()));
            }
        }
        if visited > budget { break; }
    }
    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())).then_with(|| a.2.cmp(&b.2)));
    Some(matches.into_iter().take(30).map(|(_, name, path, label)| (name, path, label)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_distinguish_deep_search_and_commands() {
        assert_eq!(query_for(" archivos Factura "), Some(Query { text: "factura".into(), deep: true }));
        assert_eq!(query_for("report"), Some(Query { text: "report".into(), deep: false }));
        assert!(query_for("> lock").is_none());
        assert!(query_for("https://example.com").is_none());
        assert!(query_for("files ").is_none());
        assert_eq!(query_for("archivos recientes"), Some(Query { text: String::new(), deep: false }));
    }

    #[test]
    fn deep_search_finds_nested_files_and_honors_cancellation() {
        let root = std::env::temp_dir().join(format!(
            "aether-search-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let child = root.join("subfolder");
        std::fs::create_dir(&child).unwrap();
        let file = child.join("invoice.txt");
        std::fs::write(&file, b"test").unwrap();
        let top = root.join("notes.txt");
        std::fs::write(&top, b"notes").unwrap();
        let roots = || vec![(root.clone(), "Documents".into())];
        let shallow = Query { text: "invoice".into(), deep: false };
        let deep = Query { text: "invoice".into(), deep: true };
        assert!(collect(roots(), &shallow, || false).unwrap().is_empty());
        assert_eq!(collect(roots(), &deep, || false).unwrap().len(), 1);
        let recent = Query { text: String::new(), deep: false };
        assert_eq!(collect(roots(), &recent, || false).unwrap()[0].0, "notes.txt");
        assert!(collect(roots(), &deep, || true).is_none());
        std::fs::remove_file(top).unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(child).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
