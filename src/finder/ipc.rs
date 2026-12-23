use super::{enqueue, wide, Path, PathBuf, HWND, LPARAM, LRESULT, PCWSTR};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW,
    SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_COPYDATA,
};

pub const STANDALONE_HOST: &str = "AetherFinderStandaloneHost";
const MAGIC: usize = 0x41455448;
const MAX_BYTES: usize = 131_072;

pub fn find_host() -> Option<HWND> {
    let mut hosts = Vec::new();
    for class in [crate::HOST_CLASS, STANDALONE_HOST] {
        let name = wide(class);
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(name.as_ptr()), PCWSTR::null()) } {
            hosts.push(hwnd);
        }
    }
    hosts
        .iter()
        .copied()
        .find(|h| is_own_host(*h))
        .or_else(|| hosts.first().copied())
}

pub fn is_own_host(hwnd: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

/// WM_COPYDATA is copied by Windows and is valid only during the synchronous call.
pub fn send_to_host(hwnd: HWND, path: &Path, selected: Option<&Path>) -> bool {
    let mut data: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if let Some(selected) = selected {
        data.extend(selected.as_os_str().encode_wide());
    }
    data.push(0);
    if data.len() * 2 > MAX_BYTES {
        return false;
    }
    let packet = COPYDATASTRUCT {
        dwData: MAGIC,
        cbData: (data.len() * 2) as u32,
        lpData: data.as_mut_ptr() as *mut _,
    };
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let mut result = 0usize;
        let sent = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            super::WPARAM(0),
            LPARAM(&packet as *const _ as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            3000,
            Some(&mut result),
        );
        sent.0 != 0 && result == 1
    }
}

pub unsafe fn accept_copydata(hwnd: HWND, lparam: LPARAM) -> LRESULT {
    if lparam.0 == 0 {
        return LRESULT(0);
    }
    let packet = &*(lparam.0 as *const COPYDATASTRUCT);
    let bytes = packet.cbData as usize;
    if packet.dwData != MAGIC
        || packet.lpData.is_null()
        || !(4..=MAX_BYTES).contains(&bytes)
        || bytes & 1 != 0
    {
        return LRESULT(0);
    }
    let units = std::slice::from_raw_parts(packet.lpData as *const u16, bytes / 2);
    let Some(end) = units.iter().position(|v| *v == 0) else {
        return LRESULT(0);
    };
    let path = PathBuf::from(std::ffi::OsString::from_wide(&units[..end]));
    if !path.is_absolute() {
        return LRESULT(0);
    }
    let tail = &units[end + 1..];
    let Some(last) = tail.iter().position(|v| *v == 0) else {
        return LRESULT(0);
    };
    let selected = if last == 0 {
        None
    } else {
        let p = PathBuf::from(std::ffi::OsString::from_wide(&tail[..last]));
        if !p.is_absolute() {
            return LRESULT(0);
        }
        Some(p)
    };
    if enqueue(hwnd, path, selected) {
        LRESULT(1)
    } else {
        LRESULT(0)
    }
}
