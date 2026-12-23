use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GlobalFree, BOOL, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};

const FILES: u32 = 15; // CF_HDROP

pub fn has_files() -> bool {
    unsafe { IsClipboardFormatAvailable(FILES).is_ok() }
}

unsafe fn put(format: u32, bytes: &[u8]) -> bool {
    let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
        return false;
    };
    let ptr = GlobalLock(memory);
    if ptr.is_null() {
        let _ = GlobalFree(memory);
        return false;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
    let _ = GlobalUnlock(memory);
    if SetClipboardData(format, HANDLE(memory.0)).is_ok() {
        true
    } else {
        let _ = GlobalFree(memory);
        false
    }
}

pub fn write(hwnd: HWND, paths: &[PathBuf], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let header = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        fWide: BOOL(1),
        ..Default::default()
    };
    let mut bytes = vec![0u8; std::mem::size_of::<DROPFILES>()];
    unsafe {
        std::ptr::write_unaligned(bytes.as_mut_ptr() as *mut DROPFILES, header);
    }
    for path in paths {
        for ch in path.as_os_str().encode_wide().chain(Some(0)) {
            bytes.extend(ch.to_le_bytes());
        }
    }
    bytes.extend([0, 0]);
    unsafe {
        if OpenClipboard(hwnd).is_err() {
            return false;
        }
        let success = EmptyClipboard().is_ok() && put(FILES, &bytes);
        if success {
            let name = crate::gfx::wide("Preferred DropEffect");
            let format = RegisterClipboardFormatW(PCWSTR(name.as_ptr()));
            if format != 0 {
                let effect: u32 = if cut { 2 } else { 1 };
                let _ = put(format, &effect.to_le_bytes());
            }
        }
        let _ = CloseClipboard();
        success
    }
}

pub fn read(hwnd: HWND) -> Option<(Vec<PathBuf>, bool)> {
    unsafe {
        OpenClipboard(hwnd).ok()?;
        let result = (|| {
            let handle = GetClipboardData(FILES).ok()?;
            let drop = HDROP(handle.0);
            let count = DragQueryFileW(drop, u32::MAX, None).min(4096);
            let mut paths = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(drop, i, None);
                let mut name = vec![0u16; len as usize + 1];
                let actual = DragQueryFileW(drop, i, Some(&mut name));
                if actual > 0 {
                    paths.push(PathBuf::from(std::ffi::OsString::from_wide(
                        &name[..actual as usize],
                    )));
                }
            }
            if paths.is_empty() {
                return None;
            }
            let name = crate::gfx::wide("Preferred DropEffect");
            let format = RegisterClipboardFormatW(PCWSTR(name.as_ptr()));
            let cut = if format != 0 {
                GetClipboardData(format)
                    .ok()
                    .map(|h| {
                        let ptr = GlobalLock(HGLOBAL(h.0));
                        if ptr.is_null() {
                            false
                        } else {
                            let effect = std::ptr::read_unaligned(ptr as *const u32);
                            let _ = GlobalUnlock(HGLOBAL(h.0));
                            effect & 2 != 0
                        }
                    })
                    .unwrap_or(false)
            } else {
                false
            };
            Some((paths, cut))
        })();
        let _ = CloseClipboard();
        result
    }
}
