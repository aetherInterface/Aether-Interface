use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetAncestor, GetClassNameW, GetMessageW, PeekMessageW, PostMessageW,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WindowFromPoint, GA_ROOT,
    KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP,
    WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub const WM_TOGGLE_LAUNCHPAD: u32 = WM_APP + 20;
pub const WM_DESKTOP_GLASS_MENU: u32 = WM_APP + 21;
/// `wparam`: `0` = next (Tab / Right), `1` = prev (Shift+Tab / Left), `2` = down, `3` = up.
pub const WM_ALTTAB_STEP: u32 = WM_APP + 22;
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
static ALTTAB_MANUAL_PREVIEW: AtomicBool = AtomicBool::new(false);
static SUPPRESS_NEXT_RBUTTONUP: AtomicBool = AtomicBool::new(false);

/// Dedicated high-priority hook thread hosting `WH_KEYBOARD_LL` & `WH_MOUSE_LL`.
///
/// Running low-level hooks on a dedicated non-blocking thread guarantees `< 10 µs`
/// hook latency so heavy D2D/DWM/UI work on the main thread can NEVER trigger
/// Windows' `LowLevelHooksTimeout` or silently unhook `Alt + Tab` / `Win`!
pub struct ShellHooks {
    thread_id: AtomicU32,
    join: Option<JoinHandle<()>>,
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
        ALTTAB_MANUAL_PREVIEW.store(false, Ordering::SeqCst);
        WIN_KEY_DOWN.store(false, Ordering::SeqCst);
        WIN_COMBO_USED.store(false, Ordering::SeqCst);

        let (tx, rx) = mpsc::sync_channel::<u32>(1);
        let join = thread::Builder::new()
            .name("aether-shell-hooks".into())
            .spawn(move || unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                let tid = GetCurrentThreadId();
                // Force creation of this thread's Win32 message queue before signaling ready.
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);

                let kbd = SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(low_level_keyboard_proc),
                    None,
                    0,
                )
                .ok();
                let mouse = SetWindowsHookExW(
                    WH_MOUSE_LL,
                    Some(low_level_mouse_proc),
                    None,
                    0,
                )
                .ok();

                let _ = tx.send(tid);

                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    if msg.message == WM_QUIT {
                        break;
                    }
                }

                if let Some(h) = kbd {
                    let _ = UnhookWindowsHookEx(h);
                }
                if let Some(h) = mouse {
                    let _ = UnhookWindowsHookEx(h);
                }
            })
            .ok();

        let tid = rx.recv().unwrap_or(0);
        Self {
            thread_id: AtomicU32::new(tid),
            join,
        }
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
        if !active {
            ALTTAB_MANUAL_PREVIEW.store(false, Ordering::SeqCst);
        }
    }

    pub fn set_alttab_manual_preview(manual: bool) {
        ALTTAB_MANUAL_PREVIEW.store(manual, Ordering::SeqCst);
        if manual {
            ALTTAB_ACTIVE.store(true, Ordering::SeqCst);
        }
    }

    pub fn is_alttab_active() -> bool {
        ALTTAB_ACTIVE.load(Ordering::SeqCst)
    }
}

impl Drop for ShellHooks {
    fn drop(&mut self) {
        ALTTAB_ACTIVE.store(false, Ordering::SeqCst);
        ALTTAB_MANUAL_PREVIEW.store(false, Ordering::SeqCst);
        let tid = self.thread_id.swap(0, Ordering::SeqCst);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

/// Injects an unassigned virtual key (`0xE8`) down + up so Windows never interprets
/// a standalone `Win` or masked `Alt` release as a Start Menu or App Menu Bar (`SC_KEYMENU`) tap.
#[inline]
unsafe fn send_mask_key() {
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
}

#[inline]
fn is_alt_vk(vk: u16) -> bool {
    vk == VK_LMENU.0 || vk == VK_RMENU.0 || vk == VK_MENU.0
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
/// 1. Custom macOS 26 Tahoe `Alt + Tab` window switcher (`Alt+Tab`, `Alt+Shift+Tab`,
///    `←`/`→`/`↑`/`↓`, `Enter`/`Space` commit, `W`/`Del` close, `Esc` cancel).
/// 2. Standalone `Windows` key interception -> NEVER pops up the legacy Windows 11 Start Menu
///    (even inside fullscreen games!), while passing ALL `Win+*` combos natively!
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

            let lalt_async = (GetAsyncKeyState(VK_LMENU.0 as i32) as u16 & 0x8000) != 0;
            let ralt_async = (GetAsyncKeyState(VK_RMENU.0 as i32) as u16 & 0x8000) != 0;
            let alt_down = (kb.flags.0 & 0x20) != 0 || lalt_async || ralt_async;

            // On Spanish/EU keyboards, Right Alt (AltGr) synthesizes Left Ctrl; ignore synthetic Ctrl!
            let lctrl_async = (GetAsyncKeyState(VK_LCONTROL.0 as i32) as u16 & 0x8000) != 0;
            let rctrl_async = (GetAsyncKeyState(VK_RCONTROL.0 as i32) as u16 & 0x8000) != 0;
            let ctrl_down = rctrl_async || (lctrl_async && !ralt_async);
            let shift_down = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;

            // --- 1. Custom macOS 26 Tahoe Alt + Tab Switcher ---
            if ALTTAB_HOOK_ENABLED.load(Ordering::Relaxed) {
                let host = HOST_HWND_RAW.load(Ordering::Relaxed);
                if host != 0 {
                    // Opening or stepping with Alt + Tab (skip Ctrl+Alt+Tab so Windows accessibility isn't broken)
                    if vk == VK_TAB.0 && alt_down && !ctrl_down {
                        if is_down {
                            ALTTAB_MANUAL_PREVIEW.store(false, Ordering::SeqCst);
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
                        let manual = ALTTAB_MANUAL_PREVIEW.load(Ordering::SeqCst);

                        // Releasing Alt commits the selected window immediately (never swallow Alt-up!).
                        if is_alt_vk(vk) && is_up {
                            if !manual && ALTTAB_ACTIVE.swap(false, Ordering::SeqCst) {
                                send_mask_key();
                                let _ = PostMessageW(
                                    HWND(host as *mut _),
                                    WM_ALTTAB_COMMIT,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        } else if !manual && !is_alt_vk(vk) && !alt_down {
                            // Self-heal if Alt key-up was missed (e.g., UAC / elevated window took focus):
                            // commit cleanly and pass this key through so we NEVER trap user keys!
                            if ALTTAB_ACTIVE.swap(false, Ordering::SeqCst) {
                                let _ = PostMessageW(
                                    HWND(host as *mut _),
                                    WM_ALTTAB_COMMIT,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        } else if vk == VK_ESCAPE.0 {
                            if is_down {
                                ALTTAB_ACTIVE.store(false, Ordering::SeqCst);
                                ALTTAB_MANUAL_PREVIEW.store(false, Ordering::SeqCst);
                                if alt_down {
                                    send_mask_key();
                                }
                                let _ = PostMessageW(
                                    HWND(host as *mut _),
                                    WM_ALTTAB_CANCEL,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                            return LRESULT(1);
                        } else if vk == VK_RETURN.0 || (manual && vk == VK_SPACE.0) {
                            if is_down {
                                ALTTAB_ACTIVE.store(false, Ordering::SeqCst);
                                ALTTAB_MANUAL_PREVIEW.store(false, Ordering::SeqCst);
                                if alt_down {
                                    send_mask_key();
                                }
                                let _ = PostMessageW(
                                    HWND(host as *mut _),
                                    WM_ALTTAB_COMMIT,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                            return LRESULT(1);
                        } else if vk == VK_RIGHT.0 || vk == VK_LEFT.0 || vk == VK_DOWN.0 || vk == VK_UP.0 {
                            if is_down {
                                let dir = match vk {
                                    x if x == VK_LEFT.0 => 1usize,
                                    x if x == VK_DOWN.0 => 2usize,
                                    x if x == VK_UP.0 => 3usize,
                                    _ => 0usize,
                                };
                                let _ = PostMessageW(
                                    HWND(host as *mut _),
                                    WM_ALTTAB_STEP,
                                    WPARAM(dir),
                                    LPARAM(0),
                                );
                            }
                            return LRESULT(1);
                        } else if vk == b'W' as u16 || vk == VK_DELETE.0 {
                            if is_down {
                                let _ = PostMessageW(
                                    HWND(host as *mut _),
                                    WM_ALTTAB_CLOSE_SEL,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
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
                            send_mask_key();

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
