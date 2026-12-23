//! Standalone Finder when the full Aether shell is not running.
use super::*;
use std::cell::RefCell;
use windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA;

struct Runtime {
    finder: FinderWindow,
    quick_look: Option<QuickLookWindow>,
    gfx: GfxContext,
    cfg: AppConfig,
}
thread_local! {
    static STATE: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

fn actions(state: &mut Runtime, actions: Vec<AppAction>) {
    for action in actions {
        if let AppAction::OpenQuickLook(path) = action {
            if let Some(ql) = state.quick_look.as_mut() {
                ql.toggle_path(&path);
            }
        }
    }
}
pub fn dispatch_finder(msg: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    STATE.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            return true;
        };
        let Some(state) = state.as_mut() else {
            return false;
        };
        let mut pending = Vec::new();
        state
            .finder
            .handle_message(msg, wparam, lparam, &mut pending);
        actions(state, pending);
        true
    })
}
pub fn dispatch_quick_look(msg: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    STATE.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            return true;
        };
        let Some(state) = state.as_mut() else {
            return false;
        };
        let mut pending = Vec::new();
        if let Some(ql) = state.quick_look.as_mut() {
            ql.handle_message(msg, wparam, lparam, &mut pending);
        }
        actions(state, pending);
        true
    })
}

unsafe extern "system" fn host_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COPYDATA {
        return finder::accept_copydata(hwnd, lparam);
    }
    if msg == finder::OPEN_REQUEST {
        let requests = finder::take_requests();
        STATE.with(|cell| {
            if let Ok(mut state) = cell.try_borrow_mut() {
                if let Some(state) = state.as_mut() {
                    for (path, selected) in requests {
                        state.finder.open(path, selected);
                    }
                }
            }
        });
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn start(path: std::path::PathBuf) {
    if let Some(host) = finder::find_host() {
        let _ = finder::send_to_host(host, &path, None);
        return;
    }
    let mutex_name = wide("Local\\AetherFinderStandalone_v1");
    let Ok(_mutex) = (unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) }) else {
        return;
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        for _ in 0..30 {
            if let Some(host) = finder::find_host() {
                let _ = finder::send_to_host(host, &path, None);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(instance) = GetModuleHandleW(None) else {
            CoUninitialize();
            return;
        };
        let class = wide(finder::STANDALONE_HOST);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_proc),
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
            CoUninitialize();
            return;
        };
        let (Ok(finder), Ok(gfx)) = (FinderWindow::new(), GfxContext::new()) else {
            CoUninitialize();
            return;
        };
        let quick_look = QuickLookWindow::new().ok();
        let cfg = AppConfig::load();
        STATE.with(|cell| {
            *cell.borrow_mut() = Some(Runtime {
                finder,
                quick_look,
                gfx,
                cfg,
            });
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.finder.open(path, None);
            }
        });
        let timer = SetTimer(HWND::default(), 0, 16, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            let keep_running = STATE.with(|cell| {
                let mut state = cell.borrow_mut();
                let Some(state) = state.as_mut() else {
                    return false;
                };
                state.finder.tick_and_render(
                    &mut state.gfx,
                    state.cfg.language,
                    matches!(state.cfg.dock_material, DockMaterial::Obsidian),
                );
                if let Some(ql) = state.quick_look.as_mut() {
                    ql.tick_and_render(&mut state.gfx, &state.cfg);
                }
                state.finder.is_visible() || state.finder.is_busy()
            });
            if !keep_running {
                break;
            }
        }
        let _ = KillTimer(HWND::default(), timer);
        STATE.with(|cell| {
            cell.borrow_mut().take();
        });
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(host);
        CoUninitialize();
    }
}
