use std::io::Read;
use std::path::Path;

use super::{classify_quick_look_ext, format_file_size, QuickLookKind};

const TEXT_LIMIT: u64 = 32 * 1024;

fn read_preview(reader: impl Read) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    reader.take(TEXT_LIMIT).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) struct Preview {
    pub kind: QuickLookKind,
    pub size: String,
    pub text: String,
    pub entries: Vec<(String, bool)>,
    pub siblings: Option<Vec<String>>,
}

pub(super) fn load(path: &str, refresh_siblings: bool) -> Option<Preview> {
    let path = Path::new(path);
    let metadata = std::fs::metadata(path).ok()?;
    let siblings = refresh_siblings.then(|| {
        let mut files: Vec<String> = path.parent()
            .and_then(|p| std::fs::read_dir(p).ok())
            .into_iter().flatten().flatten().take(256)
            .map(|entry| entry.path().to_string_lossy().into_owned()).collect();
        files.sort_by_cached_key(|s| s.to_lowercase());
        files
    });
    let mut preview = Preview {
        kind: QuickLookKind::File, size: String::new(), text: String::new(),
        entries: Vec::new(), siblings,
    };
    if metadata.is_dir() {
        preview.kind = QuickLookKind::Folder;
        let mut count = 0;
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten().take(4097) {
                count += 1;
                if preview.entries.len() < 12 {
                    let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    preview.entries.push((entry.file_name().to_string_lossy().into_owned(), is_dir));
                }
            }
        }
        preview.size = if count > 4096 { "4096+ items".into() } else { format!("{count} items") };
    } else {
        preview.size = format_file_size(metadata.len());
        let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        preview.kind = classify_quick_look_ext(&ext);
        if preview.kind == QuickLookKind::Text {
            preview.text = std::fs::File::open(path).and_then(read_preview).unwrap_or_default();
        }
    }
    Some(preview)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_path_has_no_preview() {
        assert!(load("aether-nonexistent-preview-file-48f91c.txt", true).is_none());
    }

    #[test]
    fn text_preview_is_bounded() {
        let data = vec![b'x'; TEXT_LIMIT as usize * 2];
        let preview = read_preview(data.as_slice()).unwrap();
        assert_eq!(preview.len(), TEXT_LIMIT as usize);
    }
}
