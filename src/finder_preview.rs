//! Isolated debug preview of the Finder window. It does not install shell hooks.
use super::*;
use std::cell::RefCell;

thread_local! {
    static PREVIEW: RefCell<Option<(FinderWindow, GfxContext)>> = const { RefCell::new(None) };
}

pub fn dispatch(msg: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    PREVIEW.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            return true;
        };
        let Some((finder, _)) = state.as_mut() else {
            return false;
        };
        finder.handle_message(msg, wparam, lparam, &mut Vec::new());
        true
    })
}

pub fn run() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let (Ok(finder), Ok(gfx)) = (FinderWindow::new(), GfxContext::new()) else {
        return;
    };
    PREVIEW.with(|cell| {
        *cell.borrow_mut() = Some((finder, gfx));
        if let Some((finder, _)) = cell.borrow_mut().as_mut() {
            let fixture = std::env::current_exe()
                .ok()
                .and_then(|p| {
                    p.parent()
                        .and_then(|p| p.parent())
                        .map(|p| p.join("finder-preview-data"))
                })
                .unwrap_or_default();
            finder.open(
                if fixture.is_dir() {
                    fixture
                } else {
                    finder::home()
                },
                None,
            );
        }
    });
    unsafe {
        let timer = SetTimer(HWND::default(), 0, 16, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            let visible = PREVIEW.with(|cell| {
                let mut state = cell.borrow_mut();
                let Some((finder, gfx)) = state.as_mut() else {
                    return false;
                };
                finder.tick_and_render(gfx, config::Language::Es, false);
                finder.is_visible()
            });
            if !visible {
                break;
            }
        }
        let _ = KillTimer(HWND::default(), timer);
        PREVIEW.with(|cell| {
            cell.borrow_mut().take();
        });
        CoUninitialize();
    }
}
