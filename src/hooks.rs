use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_LWIN, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetAncestor, GetClassNameW, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WindowFromPoint, GA_ROOT, HHOOK, KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub const WM_TOGGLE_LAUNCHPAD: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 20;
pub const WM_DESKTOP_GLASS_MENU: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 21;

static HOST_HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static START_HOOK_ENABLED: AtomicBool = AtomicBool::new(true);
static DESKTOP_RCLICK_ENABLED: AtomicBool = AtomicBool::new(true);
static IN_FULLSCREEN_GAME: AtomicBool = AtomicBool::new(false);

static WIN_KEY_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_COMBO_USED: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NEXT_RBUTTONUP: AtomicBool = AtomicBool::new(false);

pub struct ShellHooks {
    kbd: Option<HHOOK>,
    mouse: Option<HHOOK>,
}

impl ShellHooks {
    pub fn install(host_hwnd: HWND, start_menu_enabled: bool, desktop_rclick_enabled: bool) -> Self {
        HOST_HWND_RAW.store(host_hwnd.0 as isize, Ordering::SeqCst);
        START_HOOK_ENABLED.store(start_menu_enabled, Ordering::Relaxed);
        DESKTOP_RCLICK_ENABLED.store(desktop_rclick_enabled, Ordering::Relaxed);

        let kbd = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), None, 0).ok() };
        let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0).ok() };
        Self { kbd, mouse }
    }

    pub fn update_flags(start_menu_enabled: bool, desktop_rclick_enabled: bool, is_fullscreen: bool) {
        START_HOOK_ENABLED.store(start_menu_enabled, Ordering::Relaxed);
        DESKTOP_RCLICK_ENABLED.store(desktop_rclick_enabled, Ordering::Relaxed);
        IN_FULLSCREEN_GAME.store(is_fullscreen, Ordering::Relaxed);
    }
}

impl Drop for ShellHooks {
    fn drop(&mut self) {
        unsafe {
            if let Some(h) = self.kbd.take() {
                let _ = UnhookWindowsHookEx(h);
            }
            if let Some(h) = self.mouse.take() {
                let _ = UnhookWindowsHookEx(h);
            }
        }
    }
}

fn is_empty_desktop_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        let mut cls = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut cls) as usize;
        let direct = String::from_utf16_lossy(&cls[..n]);
        if matches!(
            direct.as_str(),
            "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW"
        ) {
            let root = GetAncestor(hwnd, GA_ROOT);
            let mut rcls = [0u16; 64];
            let rn = GetClassNameW(root, &mut rcls) as usize;
            let rname = String::from_utf16_lossy(&rcls[..rn]);
            return rname == "Progman" || rname == "WorkerW";
        }
        false
    }
}

/// Intercepts standalone taps of the Windows key to open Aether's macOS Launchpad Start Menu,
/// while passing ALL Win+Key shortcuts (Win+D, Win+E, Win+R, Win+Shift+S, Win+L, Win+Arrows) 100% natively!
unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && START_HOOK_ENABLED.load(Ordering::Relaxed) && !IN_FULLSCREEN_GAME.load(Ordering::Relaxed) {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        // Ignore our own injected dummy mask events (LLKHF_INJECTED = 0x10)
        if (kb.flags.0 & 0x10) == 0 {
            let vk = kb.vkCode as u16;
            let msg = wparam.0 as u32;
            let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;

            if is_win {
                if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                    if !WIN_KEY_DOWN.swap(true, Ordering::SeqCst) {
                        WIN_COMBO_USED.store(false, Ordering::SeqCst);
                    }
                } else if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                    let was_down = WIN_KEY_DOWN.swap(false, Ordering::SeqCst);
                    let combo = WIN_COMBO_USED.swap(false, Ordering::SeqCst);
                    if was_down && !combo {
                        // Inject harmless unassigned VK 0xE8 down/up BEFORE Win key-up so Windows Explorer
                        // treats it as a non-Start shortcut and NEVER pops up the legacy Windows 11 Start Menu!
                        let mask_inputs = [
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
                        let _ = SendInput(&mask_inputs, std::mem::size_of::<INPUT>() as i32);

                        let h = HOST_HWND_RAW.load(Ordering::Relaxed);
                        if h != 0 {
                            let _ = PostMessageW(HWND(h as *mut _), WM_TOGGLE_LAUNCHPAD, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            } else if WIN_KEY_DOWN.load(Ordering::Relaxed) && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) {
                WIN_COMBO_USED.store(true, Ordering::SeqCst);
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Intercepts right-click on empty Windows Desktop wallpaper to show Aether's macOS Liquid Glass Desktop Menu!
/// (Hold Shift + Right-Click anytime if you want the native Windows desktop menu.)
unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && DESKTOP_RCLICK_ENABLED.load(Ordering::Relaxed) && !IN_FULLSCREEN_GAME.load(Ordering::Relaxed) {
        let msg = wparam.0 as u32;
        if msg == WM_RBUTTONDOWN {
            let shift_held = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            if !shift_held {
                let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                let hit = WindowFromPoint(ms.pt);
                if is_empty_desktop_window(hit) {
                    SUPPRESS_NEXT_RBUTTONUP.store(true, Ordering::SeqCst);
                    return LRESULT(1); // Swallow native Explorer right-button-down on empty desktop
                }
            }
            SUPPRESS_NEXT_RBUTTONUP.store(false, Ordering::SeqCst);
        } else if msg == WM_RBUTTONUP && SUPPRESS_NEXT_RBUTTONUP.swap(false, Ordering::SeqCst) {
            let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let h = HOST_HWND_RAW.load(Ordering::Relaxed);
            if h != 0 {
                let packed = ((ms.pt.y as u16 as usize) << 16) | (ms.pt.x as u16 as usize);
                let _ = PostMessageW(HWND(h as *mut _), WM_DESKTOP_GLASS_MENU, WPARAM(0), LPARAM(packed as isize));
            }
            return LRESULT(1); // Swallow native Windows Explorer context menu!
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
