use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::PCWSTR;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICFormatConverter,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapIgnoreAlpha, WICBitmapPaletteTypeCustom,
    WICBitmapUseAlpha,
};
use windows::Win32::Storage::FileSystem::MoveFileW;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHFileOperationW, FOF_ALLOWUNDO,
    FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING, FO_COPY, FO_MOVE,
    SHFILEOPSTRUCTW, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub directory: bool,
    pub hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub fn supports_thumbnail(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "webp"
            | "bmp"
            | "gif"
            | "tif"
            | "tiff"
            | "heic"
            | "avif"
            | "pdf"
            | "mp4"
            | "mov"
            | "mkv"
            | "avi"
    )
}

pub fn thumbnail_factory() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() }
}

/// Shell thumbnail providers can be slow. This runs on the thumbnail worker only.
pub fn thumbnail(wic: &IWICImagingFactory, path: &Path) -> Option<Thumbnail> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        let bmp = item
            .GetImage(
                SIZE { cx: 320, cy: 320 },
                SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let decode = |alpha| -> Option<Thumbnail> {
            let source = wic
                .CreateBitmapFromHBITMAP(bmp, HPALETTE::default(), alpha)
                .ok()?;
            let converter: IWICFormatConverter = wic.CreateFormatConverter().ok()?;
            converter
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let (mut width, mut height) = (0, 0);
            converter.GetSize(&mut width, &mut height).ok()?;
            if width == 0 || height == 0 || width > 1024 || height > 1024 {
                return None;
            }
            let mut pixels = vec![0u8; (width * height * 4) as usize];
            converter
                .CopyPixels(std::ptr::null(), width * 4, &mut pixels)
                .ok()?;
            Some(Thumbnail {
                width,
                height,
                pixels,
            })
        };
        let result = decode(WICBitmapUseAlpha).and_then(|image| {
            if image
                .pixels
                .iter()
                .skip(3)
                .step_by(4)
                .any(|alpha| *alpha > 8)
            {
                Some(image)
            } else {
                decode(WICBitmapIgnoreAlpha)
            }
        });
        let _ = DeleteObject(bmp);
        result
    }
}

pub fn read_folder(path: &Path) -> Result<Vec<Entry>, String> {
    let iter = std::fs::read_dir(path).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for item in iter {
        let Ok(item) = item else { continue };
        let Ok(meta) = item.metadata() else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        entries.push(Entry {
            path: item.path(),
            hidden: meta.file_attributes() & 2 != 0 || name.starts_with('.'),
            name,
            directory: meta.is_dir(),
            size: meta.len(),
            modified: meta.modified().ok(),
        });
    }
    Ok(entries)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Name,
    Modified,
    Size,
}

pub fn sort_entries(entries: &mut [Entry], sort: Sort) {
    entries.sort_by(|a, b| {
        b.directory.cmp(&a.directory).then_with(|| {
            let primary = match sort {
                Sort::Name => std::cmp::Ordering::Equal,
                Sort::Modified => b.modified.cmp(&a.modified),
                Sort::Size => b.size.cmp(&a.size),
            };
            primary
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.name.cmp(&b.name))
        })
    });
}

pub fn valid_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed != name
        || name.ends_with('.')
        || name.chars().any(|c| c < ' ' || r#"<>:"/\|?*"#.contains(c))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

fn multi_sz(paths: &[PathBuf]) -> Vec<u16> {
    let mut out = Vec::new();
    for path in paths {
        out.extend(OsStr::new(path).encode_wide());
        out.push(0);
    }
    out.push(0);
    out
}

pub fn rename(from: &Path, to: &Path) -> Result<(), String> {
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe { MoveFileW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr())) }.map_err(|e| e.to_string())
}

pub fn transfer(paths: &[PathBuf], destination: &Path, cut: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let from = multi_sz(paths);
    let to = multi_sz(&[destination.to_path_buf()]);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: if cut { FO_MOVE } else { FO_COPY },
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR(to.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION | FOF_NOCONFIRMMKDIR | FOF_WANTNUKEWARNING).0
            as u16,
        ..Default::default()
    };
    let code = unsafe { SHFileOperationW(&mut op) };
    if code == 0 && !op.fAnyOperationsAborted.as_bool() {
        Ok(())
    } else {
        Err(format!("Windows no completó la operación ({code})."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_windows_names() {
        for name in [
            "", ".", "..", "a/b", "a\\b", "CON.txt", "LPT1", "a:", "name.", " name",
        ] {
            assert!(!valid_name(name), "{name}");
        }
        assert!(valid_name("Carpeta José"));
    }
    #[test]
    fn folders_sort_before_files() {
        let make = |name: &str, directory| Entry {
            path: PathBuf::from(name),
            name: name.into(),
            directory,
            hidden: false,
            size: 0,
            modified: None,
        };
        let mut entries = vec![make("a", false), make("z", true), make("b", true)];
        sort_entries(&mut entries, Sort::Name);
        assert_eq!(
            entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["b", "z", "a"]
        );
    }
}
