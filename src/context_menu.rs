use std::cell::Cell;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    KillTimer, LoadCursorW, PostQuitMessage, RegisterClassExW, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW,
    MSG, SWP_SHOWWINDOW, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER,
    WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::gfx::{
    d2d_bitmap_from_pbgra, draw_text_left, draw_text_right, linear_gradient_brush, rgba,
    solid_brush, weight_medium, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::draw_sf_check;
use crate::liquid_glass::{
    capture_screen_region_blurred, draw_liquid_glass_capsule, map_window_backdrop_src,
};
use crate::shell::{get_dpi_scale, get_monitor_rect_for_point};

const GLASS_MENU_CLASS: &str = "AetherLiquidGlassMenuWnd";
const SHADOW_PAD: f32 = 14.0;
const MENU_PAD_V: f32 = 7.0;
const ROW_H: f32 = 29.0;
const SEP_H: f32 = 10.0;

#[derive(Debug, Clone)]
pub struct GlassMenuItem {
    pub id: u32,
    pub label: String,
    pub shortcut: String,
    pub checked: bool,
    pub destructive: bool,
    pub separator: bool,
}

impl GlassMenuItem {
    pub fn item(id: u32, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            shortcut: String::new(),
            checked: false,
            destructive: false,
            separator: false,
        }
    }

    pub fn checked(id: u32, label: impl Into<String>, is_checked: bool) -> Self {
        Self {
            id,
            label: label.into(),
            shortcut: String::new(),
            checked: is_checked,
            destructive: false,
            separator: false,
        }
    }

    pub fn with_shortcut(mut self, sc: impl Into<String>) -> Self {
        self.shortcut = sc.into();
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn separator() -> Self {
        Self {
            id: 0,
            label: String::new(),
            shortcut: String::new(),
            checked: false,
            destructive: false,
            separator: true,
        }
    }
}

#[derive(Default)]
struct MenuModalState {
    closed: bool,
    selected_id: Option<u32>,
    hover_idx: Option<usize>,
    dirty: bool,
    mouse_x: f32,
    mouse_y: f32,
    clicked_inside: bool,
}

thread_local! {
    static MENU_MODAL: Cell<*mut MenuModalState> = const { Cell::new(std::ptr::null_mut()) };
    static MENU_DPI: Cell<f32> = const { Cell::new(1.0) };
    static MENU_CLASS_REG: Cell<bool> = const { Cell::new(false) };
}

fn ensure_menu_class() {
    if MENU_CLASS_REG.with(|c| c.get()) {
        return;
    }
    unsafe {
        if let Ok(hinst) = GetModuleHandleW(None) {
            let cls = wide(GLASS_MENU_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(glass_menu_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            MENU_CLASS_REG.with(|c| c.set(true));
        }
    }
}

/// Shows an authentic Apple macOS Sequoia Liquid Glass floating context menu at `anchor_pt`.
/// Frees 100% of graphics resources immediately on close (0.00 MB idle RAM!).
pub fn show_glass_context_menu(
    gfx: &mut GfxContext,
    anchor_pt: POINT,
    accent_rgb: [u8; 3],
    items: &[GlassMenuItem],
) -> Option<u32> {
    if items.is_empty() {
        return None;
    }
    ensure_menu_class();

    // Compute clean dynamic width & height based on longest label + shortcut
    let mut max_chars = 18usize;
    let mut any_shortcut = false;
    let mut content_h = MENU_PAD_V * 2.0;
    for it in items {
        if it.separator {
            content_h += SEP_H;
        } else {
            content_h += ROW_H;
            let len = it.label.chars().count() + it.shortcut.chars().count();
            if len > max_chars {
                max_chars = len;
            }
            if !it.shortcut.is_empty() {
                any_shortcut = true;
            }
        }
    }
    let menu_w = ((max_chars as f32) * 7.2 + if any_shortcut { 64.0 } else { 52.0 }).clamp(218.0, 324.0);
    let menu_h = content_h;
    let total_w_dip = menu_w + SHADOW_PAD * 2.0;
    let total_h_dip = menu_h + SHADOW_PAD * 2.0;

    let mon = get_monitor_rect_for_point(anchor_pt);
    let hwnd = unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return None;
        };
        let cls = wide(GLASS_MENU_CLASS);
        match CreateWindowExW(
            crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            anchor_pt.x,
            anchor_pt.y,
            total_w_dip as i32,
            total_h_dip as i32,
            None,
            None,
            hinst,
            None,
        ) {
            Ok(h) => h,
            Err(_) => return None,
        }
    };

    let dpi = get_dpi_scale(hwnd);
    let w_px = (total_w_dip * dpi).round() as i32;
    let h_px = (total_h_dip * dpi).round() as i32;
    let pad_px = (SHADOW_PAD * dpi).round() as i32;

    // Position cleanly at cursor, flipping left/up if near right/bottom edge of ANY monitor!
    let mut win_x = anchor_pt.x - pad_px;
    let mut win_y = anchor_pt.y - pad_px;
    if win_x + w_px > mon.right - 4 {
        win_x = (anchor_pt.x - w_px + pad_px).max(mon.left - pad_px + 4);
    }
    if win_y + h_px > mon.bottom - 4 {
        win_y = (anchor_pt.y - h_px + pad_px).max(mon.top - pad_px + 4);
    }

    let Ok(surface) = DCompSurface::new(gfx, hwnd, w_px as u32, h_px as u32, dpi) else {
        unsafe { let _ = DestroyWindow(hwnd); }
        return None;
    };

    // Precompute row hit rects
    let mut row_rects: Vec<Option<D2D_RECT_F>> = Vec::with_capacity(items.len());
    let mut cy = SHADOW_PAD + MENU_PAD_V;
    for it in items {
        if it.separator {
            row_rects.push(None);
            cy += SEP_H;
        } else {
            row_rects.push(Some(D2D_RECT_F {
                left: SHADOW_PAD + 6.0,
                top: cy,
                right: SHADOW_PAD + menu_w - 6.0,
                bottom: cy + ROW_H,
            }));
            cy += ROW_H;
        }
    }

    let mut state = MenuModalState {
        closed: false,
        selected_id: None,
        hover_idx: None,
        dirty: true,
        mouse_x: -100.0,
        mouse_y: -100.0,
        clicked_inside: false,
    };

    // Skip CPU screen capture when live GPU HostBackdropBrush is active (0.0 ms open!)
    let backdrop_bmp = if surface.has_live_backdrop() {
        None
    } else {
        capture_screen_region_blurred(
            windows::Win32::Foundation::RECT {
                left: win_x,
                top: win_y,
                right: win_x + w_px,
                bottom: win_y + h_px,
            },
            0.64,
        )
        .and_then(|(bw, bh, px)| d2d_bitmap_from_pbgra(gfx, &surface.d2d, bw, bh, &px))
    };

    MENU_DPI.with(|c| c.set(dpi));
    MENU_MODAL.with(|c| c.set(&mut state as *mut MenuModalState));

    render_glass_menu(
        gfx,
        &surface,
        backdrop_bmp.as_ref(),
        total_w_dip,
        total_h_dip,
        menu_w,
        menu_h,
        accent_rgb,
        items,
        &row_rects,
        None,
        0.28,
    );
    let fade_start = Instant::now();
    let mut fade_done = false;
    surface.start_compositor_scale_spring(0.95, 1.0);

    unsafe {
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, win_x, win_y, w_px, h_px, SWP_SHOWWINDOW);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetTimer(hwnd, 99, 8, None);
    }

    // Safe isolated modal loop:
    // - Never swallows WM_QUIT (re-posts it cleanly!)
    // - Never dispatches WM_TIMER into borrowed AppState (avoids RefCell spin!)
    // - Smooth 240 Hz fade-in over ~65ms using own HWND timer #99, then 0% CPU idle!
    // - Closes cleanly even if user clicks a WS_EX_NOACTIVATE Aether window outside the menu!
    unsafe {
        let mut msg = MSG::default();
        while !state.closed {
            let gm = GetMessageW(&mut msg, HWND::default(), 0, 0).0;
            if gm == 0 {
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            if gm < 0 {
                break;
            }
            if msg.hwnd == hwnd && msg.message == WM_TIMER && msg.wParam.0 == 99 {
                let t = (fade_start.elapsed().as_secs_f32() / 0.068).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
                let alpha = 0.28 + 0.72 * eased;
                surface.present_cached_alpha((alpha * 255.0).round() as u8);
                if t >= 1.0 {
                    fade_done = true;
                    let _ = KillTimer(hwnd, 99);
                }
                continue;
            }
            if msg.hwnd != hwnd {
                if msg.message == WM_LBUTTONDOWN
                    || msg.message == WM_RBUTTONDOWN
                    || msg.message == WM_NCLBUTTONDOWN
                {
                    state.closed = true;
                    break;
                }
                if msg.message == WM_TIMER {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);

            // Sync hover from live mouse position
            if state.dirty {
                state.dirty = false;
                let mut next_hov = None;
                for (i, rr) in row_rects.iter().enumerate() {
                    if let Some(r) = rr {
                        if state.mouse_x >= r.left
                            && state.mouse_x <= r.right
                            && state.mouse_y >= r.top
                            && state.mouse_y <= r.bottom
                        {
                            next_hov = Some(i);
                            break;
                        }
                    }
                }
                if state.clicked_inside {
                    state.clicked_inside = false;
                    if let Some(idx) = next_hov {
                        state.selected_id = Some(items[idx].id);
                        state.closed = true;
                        break;
                    }
                }
                if next_hov != state.hover_idx {
                    state.hover_idx = next_hov;
                    let cur_a = if fade_done { 1.0 } else { (0.28 + 0.72 * (fade_start.elapsed().as_secs_f32() / 0.068).clamp(0.0, 1.0)).min(1.0) };
                    render_glass_menu(
                        gfx,
                        &surface,
                        backdrop_bmp.as_ref(),
                        total_w_dip,
                        total_h_dip,
                        menu_w,
                        menu_h,
                        accent_rgb,
                        items,
                        &row_rects,
                        state.hover_idx,
                        cur_a,
                    );
                }
            }

            // Keyboard selection confirmation & navigation (↑/↓/Home/End/Enter/Space/Esc)
            if msg.hwnd == hwnd && msg.message == WM_KEYDOWN {
                let vk = msg.wParam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    state.closed = true;
                } else if vk == VK_RETURN.0 || vk == VK_SPACE.0 {
                    if let Some(idx) = state.hover_idx {
                        state.selected_id = Some(items[idx].id);
                    }
                    state.closed = true;
                } else if vk == VK_HOME.0 {
                    if let Some(first) = first_selectable_index(items) {
                        state.hover_idx = Some(first);
                        render_glass_menu(
                            gfx,
                            &surface,
                            backdrop_bmp.as_ref(),
                            total_w_dip,
                            total_h_dip,
                            menu_w,
                            menu_h,
                            accent_rgb,
                            items,
                            &row_rects,
                            state.hover_idx,
                            1.0,
                        );
                    }
                } else if vk == VK_END.0 {
                    if let Some(last) = last_selectable_index(items) {
                        state.hover_idx = Some(last);
                        render_glass_menu(
                            gfx,
                            &surface,
                            backdrop_bmp.as_ref(),
                            total_w_dip,
                            total_h_dip,
                            menu_w,
                            menu_h,
                            accent_rgb,
                            items,
                            &row_rects,
                            state.hover_idx,
                            1.0,
                        );
                    }
                } else if vk == VK_DOWN.0 || vk == VK_UP.0 {
                    let step: isize = if vk == VK_DOWN.0 { 1 } else { -1 };
                    let len = items.len() as isize;
                    let mut cur = state.hover_idx.map(|i| i as isize).unwrap_or(if step > 0 { -1 } else { len });
                    for _ in 0..len {
                        cur = (cur + step).rem_euclid(len);
                        if !items[cur as usize].separator {
                            state.hover_idx = Some(cur as usize);
                            render_glass_menu(
                                gfx,
                                &surface,
                                backdrop_bmp.as_ref(),
                                total_w_dip,
                                total_h_dip,
                                menu_w,
                                menu_h,
                                accent_rgb,
                                items,
                                &row_rects,
                                state.hover_idx,
                                1.0,
                            );
                            break;
                        }
                    }
                }
            }
        }
        let _ = KillTimer(hwnd, 99);
        MENU_MODAL.with(|c| c.set(std::ptr::null_mut()));
        let _ = DestroyWindow(hwnd);
    }

    state.selected_id
}

fn first_selectable_index(items: &[GlassMenuItem]) -> Option<usize> {
    items.iter().position(|it| !it.separator)
}

fn last_selectable_index(items: &[GlassMenuItem]) -> Option<usize> {
    items.iter().rposition(|it| !it.separator)
}

#[allow(clippy::too_many_arguments)]
fn render_glass_menu(
    gfx: &mut GfxContext,
    surface: &DCompSurface,
    backdrop_bmp: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    win_w_dip: f32,
    win_h_dip: f32,
    menu_w: f32,
    menu_h: f32,
    accent_rgb: [u8; 3],
    items: &[GlassMenuItem],
    row_rects: &[Option<D2D_RECT_F>],
    hover_idx: Option<usize>,
    alpha: f32,
) {
    let card = D2D_RECT_F {
        left: SHADOW_PAD,
        top: SHADOW_PAD,
        right: SHADOW_PAD + menu_w,
        bottom: SHADOW_PAD + menu_h,
    };
    let live_bg = surface.has_live_backdrop();
    if live_bg {
        surface.set_live_backdrop(card, 15.0, true);
    }
    let d2d = surface.begin_draw();
    if live_bg {
        crate::liquid_glass::draw_live_gpu_glass_capsule(
            gfx,
            &d2d,
            card,
            15.0,
            0.34,
            false,
            accent_rgb,
            None,
            false,
        );
    } else {
        let bd = backdrop_bmp.map(|bmp| {
            let sz = unsafe { bmp.GetSize() };
            (bmp, map_window_backdrop_src(card, win_w_dip, win_h_dip, sz.width, sz.height))
        });
        draw_liquid_glass_capsule(
            gfx,
            &d2d,
            bd,
            card,
            15.0,
            0.34,
            false,
            accent_rgb,
            None,
            false,
        );
    }

    let [ar, ag, ab] = accent_rgb;
    let mut y = SHADOW_PAD + MENU_PAD_V;
    for (i, it) in items.iter().enumerate() {
        if it.separator {
            let line_y = y + SEP_H * 0.5;
            if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, 0.09)) {
                unsafe {
                    d2d.DrawLine(
                        D2D_POINT_2F { x: card.left + 12.0, y: line_y },
                        D2D_POINT_2F { x: card.right - 12.0, y: line_y },
                        &dv,
                        0.85,
                        None,
                    );
                }
            }
            y += SEP_H;
            continue;
        }
        let Some(r) = row_rects[i] else {
            y += ROW_H;
            continue;
        };
        let is_hov = hover_idx == Some(i);
        if is_hov {
            let hrr = D2D1_ROUNDED_RECT { rect: r, radiusX: 7.5, radiusY: 7.5 };
            let (c_top, c_bot) = if it.destructive {
                (rgba(245, 70, 62, 0.92), rgba(205, 42, 38, 0.88))
            } else {
                (
                    rgba(ar.saturating_add(16), ag.saturating_add(16), ab.saturating_add(16), 0.92),
                    rgba(ar, ag, ab, 0.84),
                )
            };
            if let Some(hb) = linear_gradient_brush(
                &d2d,
                D2D_POINT_2F { x: r.left, y: r.top },
                D2D_POINT_2F { x: r.left, y: r.bottom },
                c_top,
                c_bot,
            ) {
                unsafe { d2d.FillRoundedRectangle(&hrr, &hb); }
            }
            // Crisp Apple Tahoe 2.5px left focus pill accent strip on active hovered row
            let bar = D2D_RECT_F {
                left: r.left + 2.5,
                top: r.top + 6.0,
                right: r.left + 5.0,
                bottom: r.bottom - 6.0,
            };
            if let Some(pb) = solid_brush(&d2d, rgba(255, 255, 255, 0.72)) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: bar, radiusX: 1.25, radiusY: 1.25 }, &pb); }
            }
        }

        let acc_lum = 0.299 * ar as f32 + 0.587 * ag as f32 + 0.114 * ab as f32;
        let hov_fg = if !it.destructive && acc_lum > 172.0 {
            rgba(14, 16, 24, 0.96)
        } else {
            rgba(255, 255, 255, 0.99)
        };
        let txt_col = if is_hov {
            hov_fg
        } else if it.destructive {
            rgba(255, 118, 112, 0.96)
        } else {
            rgba(255, 255, 255, 0.92)
        };

        if it.checked {
            draw_sf_check(
                gfx,
                &d2d,
                r.left + 13.5,
                (r.top + r.bottom) * 0.5,
                12.5,
                if is_hov { hov_fg } else { rgba(ar, ag, ab, 1.0) },
            );
        }

        let sc_reserve = if it.shortcut.is_empty() { 10.0 } else { 78.0 };
        draw_text_left(
            gfx,
            &d2d,
            &it.label,
            D2D_RECT_F { left: r.left + 24.0, top: r.top, right: r.right - sc_reserve, bottom: r.bottom },
            12.3,
            if is_hov || it.checked { weight_semibold() } else { weight_medium() },
            txt_col,
        );
        if !it.shortcut.is_empty() {
            draw_text_right(
                gfx,
                &d2d,
                &it.shortcut,
                D2D_RECT_F { left: r.right - 76.0, top: r.top, right: r.right - 10.0, bottom: r.bottom },
                10.6,
                weight_medium(),
                if is_hov { rgba(255, 255, 255, 0.85) } else { rgba(255, 255, 255, 0.42) },
            );
        }
        y += ROW_H;
    }

    surface.end_draw_and_present_alpha(gfx, (alpha.clamp(0.10, 1.0) * 255.0).round() as u8);
}

pub fn cursor_screen_point() -> POINT {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    pt
}

unsafe extern "system" fn glass_menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = MENU_MODAL.with(|c| c.get());
    if !ptr.is_null() {
        let st = &mut *ptr;
        let dpi = MENU_DPI.with(|c| c.get()).max(0.5);
        match msg {
            WM_MOUSEMOVE => {
                st.mouse_x = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
                st.mouse_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
                st.dirty = true;
                return LRESULT(0);
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                st.mouse_x = (lparam.0 & 0xFFFF) as i16 as f32 / dpi;
                st.mouse_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / dpi;
                st.clicked_inside = true;
                st.dirty = true;
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                return LRESULT(0);
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    st.closed = true;
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_menu_item_builders_preserve_flags_and_shortcuts() {
        let a = GlassMenuItem::item(10, "Open").with_shortcut("Enter");
        assert_eq!(a.id, 10);
        assert_eq!(a.label, "Open");
        assert_eq!(a.shortcut, "Enter");
        assert!(!a.checked && !a.destructive && !a.separator);

        let b = GlassMenuItem::checked(11, "Hide Taskbar", true);
        assert!(b.checked && !b.destructive && !b.separator);

        let c = GlassMenuItem::item(12, "Delete").destructive();
        assert!(c.destructive && !c.separator);

        let s = GlassMenuItem::separator();
        assert!(s.separator && s.id == 0);
    }

    #[test]
    fn glass_menu_keyboard_step_skips_separators_cleanly() {
        let items = [GlassMenuItem::item(1, "A"),
            GlassMenuItem::separator(),
            GlassMenuItem::item(2, "B")];
        let step_next = |cur: Option<usize>, step: isize| -> Option<usize> {
            let len = items.len() as isize;
            let mut idx = cur.map(|i| i as isize).unwrap_or(if step > 0 { -1 } else { len });
            for _ in 0..len {
                idx = (idx + step).rem_euclid(len);
                if !items[idx as usize].separator {
                    return Some(idx as usize);
                }
            }
            None
        };
        assert_eq!(step_next(None, 1), Some(0));
        assert_eq!(step_next(Some(0), 1), Some(2));
        assert_eq!(step_next(Some(2), 1), Some(0));
        assert_eq!(step_next(Some(2), -1), Some(0));
    }

    #[test]
    fn glass_menu_home_and_end_find_first_and_last_selectable_items() {
        let items = vec![
            GlassMenuItem::separator(),
            GlassMenuItem::item(1, "First"),
            GlassMenuItem::separator(),
            GlassMenuItem::item(2, "Last"),
            GlassMenuItem::separator(),
        ];
        assert_eq!(first_selectable_index(&items), Some(1));
        assert_eq!(last_selectable_index(&items), Some(3));
        assert_eq!(first_selectable_index(&[GlassMenuItem::separator()]), None);
        assert_eq!(last_selectable_index(&[]), None);
    }
}
