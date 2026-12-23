use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_LEFT, VK_LMENU, VK_LWIN, VK_RIGHT,
    VK_RMENU, VK_RWIN, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetAncestor, GetClassNameW, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WindowFromPoint, GA_ROOT, HHOOK, KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub const WM_TOGGLE_LAUNCHPAD: u32 = WM_APP + 20;
pub const WM_DESKTOP_GLASS_MENU: u32 = WM_APP + 21;
pub const WM_ALTTAB_STEP: u32 = WM_APP + 22;   // wparam = 0 (next) | 1 (prev)
pub const WM_ALTTAB_COMMIT: u32 = WM_APP + 23;
pub const WM_ALTTAB_CANCEL: u32 = WM_APP + 24;
pub const WM_ALTTAB_CLOSE_SEL: u32 = WM_APP + 26;

static HOST_HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static START_HOOK_ENABLED: AtomicBool = AtomicBool::new(true);
static BLOCK_WIN_IN_GAMES: AtomicBool = AtomicBool::new(false);
static DESKTOP_RCLICK_ENABLED: AtomicBool = AtomicBool::new(true);
static ALTTAB_HOOK_ENABLED: AtomicBool = AtomicBool::new(true);
static IN_FULLSCREEN_GAME: AtomicBool = AtomicBool::new(false);

static WIN_KEY_DOWN: AtomicBool = AtomicBool::new(false);
static WIN_COMBO_USED: AtomicBool = AtomicBool::new(false);
static ALTTAB_ACTIVE: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NEXT_RBUTTONUP: AtomicBool = AtomicBool::new(false);
static FINDER_KEY_HELD: AtomicBool = AtomicBool::new(false);

pub struct ShellHooks {
    kbd: Option<HHOOK>,
    mouse: Option<HHOOK>,
}

impl ShellHooks {
    pub fn install(
        host_hwnd: HWND,
        start_menu_enabled: bool,
        block_win_in_games: bool,
        desktop_rclick_enabled: bool,
        alttab_enabled: bool,
    ) -> Self {
        HOST_HWND_RAW.store(host_hwnd.0 as isize, Ordering::SeqCst);
        START_HOOK_ENABLED.store(start_menu_enabled, Ordering::Relaxed);
        BLOCK_WIN_IN_GAMES.store(block_win_in_games, Ordering::Relaxed);
        DESKTOP_RCLICK_ENABLED.store(desktop_rclick_enabled, Ordering::Relaxed);
        ALTTAB_HOOK_ENABLED.store(alttab_enabled, Ordering::Relaxed);
        ALTTAB_ACTIVE.store(false, Ordering::SeqCst);

        let kbd = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), None, 0).ok() };
        let mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0).ok() };
        Self { kbd, mouse }
    }

    pub fn update_flags(
        start_menu_enabled: bool,
        block_win_in_games: bool,
        desktop_rclick_enabled: bool,
        alttab_enabled: bool,
        is_fullscreen: bool,
    ) {
        START_HOOK_ENABLED.store(start_menu_enabled, Ordering::Relaxed);
        BLOCK_WIN_IN_GAMES.store(block_win_in_games, Ordering::Relaxed);
        DESKTOP_RCLICK_ENABLED.store(desktop_rclick_enabled, Ordering::Relaxed);
        ALTTAB_HOOK_ENABLED.store(alttab_enabled, Ordering::Relaxed);
        IN_FULLSCREEN_GAME.store(is_fullscreen, Ordering::Relaxed);
    }

    pub fn set_alttab_active(active: bool) {
        ALTTAB_ACTIVE.store(active, Ordering::SeqCst);
    }
}

impl Drop for ShellHooks {
    fn drop(&mut self) {
        ALTTAB_ACTIVE.store(false, Ordering::SeqCst);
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
            "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW" | "WPWorkerW"
        ) || direct.starts_with("WPEDesktop")
        {
            return true;
        }
        // Wallpaper Engine & Lively render inside child windows (e.g. SDL_app / CefBrowserWindow / DX11 canvas)
        // parented to `Progman` or `WorkerW` -> checking `GA_ROOT` keeps right-click glass menu 100% working!
        let root = GetAncestor(hwnd, GA_ROOT);
        if !root.0.is_null() {
            let rn = GetClassNameW(root, &mut cls) as usize;
            let rname = String::from_utf16_lossy(&cls[..rn]);
            if matches!(rname.as_str(), "Progman" | "WorkerW" | "WPWorkerW") {
                return true;
            }
        }
        crate::shell::is_live_wallpaper_window(hwnd, 0)
    }
}

/// Low-level keyboard hook powering:
/// 1. Custom macOS Sequoia `Alt + Tab` window switcher (`Alt+Tab`, `Alt+Shift+Tab`, `←`/`→`, `W` close, `Esc` cancel).
/// 2. Standalone `Windows` key interception -> NEVER pops up the legacy Windows 11 Start Menu (even inside fullscreen games!).
///    Opens Aether macOS Launchpad (or silently blocks Win key in games when Game Mode is enabled), while passing ALL `Win+*` combos natively!
unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        // Ignore our own injected dummy mask events (LLKHF_INJECTED = 0x10)
        if (kb.flags.0 & 0x10) == 0 {
            let vk = kb.vkCode as u16;
            let msg = wparam.0 as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            let alt_down = (kb.flags.0 & 0x20) != 0
                || (GetAsyncKeyState(VK_LMENU.0 as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RMENU.0 as i32) as u16 & 0x8000) != 0;
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

            // Route Win+E to Aether Finder while the shell hooks are active.
            if vk == b'E' as u16 {
                if is_up && FINDER_KEY_HELD.swap(false, Ordering::SeqCst) { return LRESULT(1); }
                let win_down = (GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0;
                let host = HOST_HWND_RAW.load(Ordering::Relaxed);
                if is_down && win_down && !alt_down && !ctrl_down && !shift_down && host != 0
                    && crate::finder::association::active()
                    && !IN_FULLSCREEN_GAME.load(Ordering::Relaxed) {
                    if !FINDER_KEY_HELD.swap(true, Ordering::SeqCst) {
                        WIN_COMBO_USED.store(true, Ordering::SeqCst);
                        let mask = [
                            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0xE8), ..Default::default()
                            } } },
                            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(0xE8), dwFlags: KEYEVENTF_KEYUP, ..Default::default()
                            } } },
                        ];
                        let _ = SendInput(&mask, std::mem::size_of::<INPUT>() as i32);
                        let _ = PostMessageW(HWND(host as *mut _), crate::finder::OPEN_REQUEST, WPARAM(1), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            }

            // --- 1. Custom macOS Sequoia Alt + Tab Switcher ---
            if ALTTAB_HOOK_ENABLED.load(Ordering::Relaxed) {
                let host = HOST_HWND_RAW.load(Ordering::Relaxed);
                if host != 0 {
                    // Opening or stepping with Alt + Tab (skip Ctrl+Alt+Tab so Windows accessibility isn't broken)
                    if vk == VK_TAB.0 && alt_down && !ctrl_down {
                        if is_down {
                            ALTTAB_ACTIVE.store(true, Ordering::SeqCst);
                            let dir = if shift_down { 1usize } else { 0usize };
                            let _ = PostMessageW(
                                HWND(host as *mut _),
                                WM_ALTTAB_STEP,
                                WPARAM(dir),
                                LPARAM(0),
                            );
                        }
                        return LRESULT(1); // Swallow legacy Windows Alt+Tab switcher!
                    }

                    if ALTTAB_ACTIVE.load(Ordering::SeqCst) {
                        // Releasing Alt commits the selected window immediately!
                        if (vk == VK_LMENU.0 || vk == VK_RMENU.0) && is_up {
                            ALTTAB_ACTIVE.store(false, Ordering::SeqCst);
                            let _ = PostMessageW(
                                HWND(host as *mut _),
                                WM_ALTTAB_COMMIT,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        } else if vk == VK_ESCAPE.0 && is_down {
                            ALTTAB_ACTIVE.store(false, Ordering::SeqCst);
                            let _ = PostMessageW(
                                HWND(host as *mut _),
                                WM_ALTTAB_CANCEL,
                                WPARAM(0),
                                LPARAM(0),
                            );
                            return LRESULT(1);
                        } else if (vk == VK_RIGHT.0 || vk == VK_LEFT.0) && is_down {
                            let dir = if vk == VK_LEFT.0 { 1usize } else { 0usize };
                            let _ = PostMessageW(
                                HWND(host as *mut _),
                                WM_ALTTAB_STEP,
                                WPARAM(dir),
                                LPARAM(0),
                            );
                            return LRESULT(1);
                        } else if (vk == b'W' as u16 || vk == VK_DELETE.0) && is_down {
                            let _ = PostMessageW(
                                HWND(host as *mut _),
                                WM_ALTTAB_CLOSE_SEL,
                                WPARAM(0),
                                LPARAM(0),
                            );
                            return LRESULT(1);
                        }
                    }
                }
            }

            // --- 2. Standalone Windows Key -> Suppress Legacy Windows Start Menu (INCLUDING inside games!) ---
            if START_HOOK_ENABLED.load(Ordering::Relaxed) {
                let is_win = vk == VK_LWIN.0 || vk == VK_RWIN.0;
                if is_win {
                    if is_down {
                        if !WIN_KEY_DOWN.swap(true, Ordering::SeqCst) {
                            WIN_COMBO_USED.store(false, Ordering::SeqCst);
                        }
                    } else if is_up {
                        let was_down = WIN_KEY_DOWN.swap(false, Ordering::SeqCst);
                        let combo = WIN_COMBO_USED.swap(false, Ordering::SeqCst);
                        if was_down && !combo {
                            // Inject unassigned VK 0xE8 down/up BEFORE Win key-up so Windows Explorer NEVER
                            // pops up the legacy Windows 11 Start Menu — neither on Desktop NOR inside games!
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

                            // Inside a fullscreen game with Game Mode ON -> silently block Win key without alt-tabbing!
                            // Otherwise -> open Aether's macOS Launchpad!
                            let suppress_in_game = IN_FULLSCREEN_GAME.load(Ordering::Relaxed)
                                && BLOCK_WIN_IN_GAMES.load(Ordering::Relaxed);
                            if !suppress_in_game {
                                let h = HOST_HWND_RAW.load(Ordering::Relaxed);
                                if h != 0 {
                                    let _ = PostMessageW(
                                        HWND(h as *mut _),
                                        WM_TOGGLE_LAUNCHPAD,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                }
                            }
                        }
                    }
                } else if WIN_KEY_DOWN.load(Ordering::Relaxed) && is_down {
                    WIN_COMBO_USED.store(true, Ordering::SeqCst);
                }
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
    // Fast-path exit on mouse-move / scroll / left-click so WH_MOUSE_LL adds literally 0.000ms latency in games!
    let msg = wparam.0 as u32;
    if code >= 0
        && (msg == WM_RBUTTONDOWN || msg == WM_RBUTTONUP)
        && DESKTOP_RCLICK_ENABLED.load(Ordering::Relaxed)
        && !IN_FULLSCREEN_GAME.load(Ordering::Relaxed)
    {
        if msg == WM_RBUTTONDOWN {
            let shift_held = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
            if !shift_held {
                let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                let hit = WindowFromPoint(ms.pt);
                if is_empty_desktop_window(hit) {
                    SUPPRESS_NEXT_RBUTTONUP.store(true, Ordering::SeqCst);
                    return LRESULT(1);
                }
            }
            SUPPRESS_NEXT_RBUTTONUP.store(false, Ordering::SeqCst);
        } else if msg == WM_RBUTTONUP && SUPPRESS_NEXT_RBUTTONUP.swap(false, Ordering::SeqCst) {
            let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let h = HOST_HWND_RAW.load(Ordering::Relaxed);
            if h != 0 {
                let packed = ((ms.pt.y as u16 as usize) << 16) | (ms.pt.x as u16 as usize);
                let _ = PostMessageW(
                    HWND(h as *mut _),
                    WM_DESKTOP_GLASS_MENU,
                    WPARAM(0),
                    LPARAM(packed as isize),
                );
            }
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
