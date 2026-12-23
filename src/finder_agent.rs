//! Lightweight Win+E relay. No desktop shell, UI, or file access is replaced.
use super::*;
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, AtomicIsize};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_LMENU, VK_LWIN, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT, WH_KEYBOARD_LL,
    WM_CLOSE, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

const CLASS: &str = "AetherFinderAgentHost";
const OPEN: u32 = WM_APP + 57;
static HOST: AtomicIsize = AtomicIsize::new(0);
static E_HELD: AtomicBool = AtomicBool::new(false);

fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { (GetAsyncKeyState(key.0 as i32) as u16 & 0x8000) != 0 }
}
unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let key = &*(l.0 as *const KBDLLHOOKSTRUCT);
        if key.flags.0 & 0x10 == 0 && key.vkCode == b'E' as u32 {
            let msg = w.0 as u32;
            if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && E_HELD.swap(false, Ordering::SeqCst) {
                return LRESULT(1);
            }
            if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
                && (down(VK_LWIN) || down(VK_RWIN))
                && !down(VK_CONTROL)
                && !down(VK_SHIFT)
                && !down(VK_LMENU)
                && !down(VK_RMENU)
            {
                // The full Aether shell owns Win+E while it is running.
                let class = wide(HOST_CLASS);
                if FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()).is_ok() {
                    return CallNextHookEx(None, code, w, l);
                }
                let host = HOST.load(Ordering::Relaxed);
                if host != 0 {
                    if !E_HELD.swap(true, Ordering::SeqCst) {
                        let mask = [
                            INPUT {
                                r#type: INPUT_KEYBOARD,
                                Anonymous: INPUT_0 {
                                    ki: KEYBDINPUT {
                                        wVk: VIRTUAL_KEY(0xE8),
                                        ..Default::default()
                                    },
                                },
                            },
                            INPUT {
                                r#type: INPUT_KEYBOARD,
                                Anonymous: INPUT_0 {
                                    ki: KEYBDINPUT {
                                        wVk: VIRTUAL_KEY(0xE8),
                                        dwFlags: KEYEVENTF_KEYUP,
                                        ..Default::default()
                                    },
                                },
                            },
                        ];
                        let _ = SendInput(&mask, std::mem::size_of::<INPUT>() as i32);
                        let _ = PostMessageW(HWND(host as *mut _), OPEN, WPARAM(0), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == OPEN {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .arg("--finder-path")
                .arg(finder::home())
                .creation_flags(0x0800_0000)
                .spawn();
        }
        return LRESULT(0);
    }
    if msg == WM_CLOSE {
        windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, w, l)
}
fn window() -> Option<HWND> {
    let class = wide(CLASS);
    unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()).ok() }
}
pub fn ensure_running() {
    if window().is_some() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .arg("--finder-agent")
            .creation_flags(0x0800_0000)
            .spawn();
    }
}
pub fn stop() {
    if let Some(hwnd) = window() {
        unsafe {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}
pub fn run() {
    if !finder::association::configured() {
        return;
    }
    let name = wide("Local\\AetherFinderAgent_v1");
    unsafe {
        let Ok(_mutex) = CreateMutexW(None, true, PCWSTR(name.as_ptr())) else {
            return;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        let class = wide(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(host) = CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            instance,
            None,
        ) else {
            return;
        };
        HOST.store(host.0 as isize, Ordering::Relaxed);
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), None, 0).ok();
        if hook.is_some() {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        HOST.store(0, Ordering::Relaxed);
        if let Some(hook) = hook {
            let _ = UnhookWindowsHookEx(hook);
        }
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(host);
    }
}
