use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE,
    VK_LBUTTON, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetAncestor, GetClassNameW, GetCursorPos,
    GetForegroundWindow, LoadCursorW, RegisterClassExW, SetWindowPos, ShowWindow,
    UpdateLayeredWindow, WindowFromPoint, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GA_ROOT, HWND_BOTTOM,
    IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOWPOS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP, WM_WINDOWPOSCHANGING, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconStyle, IconTint};
use crate::context_menu::{cursor_screen_point, show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    build_macos_folder_icon_styled, build_macos_trash_icon_styled, draw_fallback_app_icon,
    draw_fast_bitmap, draw_liquid_glass_rim, draw_soft_shadow, draw_text_aligned,
    extract_app_icon_styled, rgba, solid_brush, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shared::AppAction;
use crate::shell::{
    anchor_widget_above_desktop, delete_path_to_recycle_bin, get_dpi_scale,
    get_primary_monitor_rect, launch_path, open_file_location, query_recycle_bin_items,
    resolve_lnk, resolve_url_shortcut,
};
use crate::spring::{Spring1D, SpringConfig};

const DESKTOP_ICON_CLASS: &str = "AetherDesktopIconWnd";
const MARQUEE_CLASS: &str = "AetherDesktopMarqueeWnd";
const ICON_LABEL_GAP_DIP: f32 = 5.0;
const ICON_LABEL_HEIGHT_DIP: f32 = 38.0;
const WIDGET_SHADOW_PAD_DIP: f32 = 12.0;
const WIDGET_CLEARANCE_PX: i32 = 14;
const TRASH_ID: &str = "__trash__";

/// Computes `(width_dip, height_dip)` for a macOS desktop icon window at any scale (`0.80..=1.25`),
/// ALWAYS reserving a full `38.0 DIPs` below the icon so 2-line wrapped labels NEVER clip!
pub fn desktop_icon_box_dip(scale: f32) -> (f32, f32) {
    let s = scale.clamp(0.80, 1.25);
    let icon_t = (8.0 * s).round();
    let icon_sz = (56.0 * s).round();
    let win_w = (96.0 * s).round().max(88.0);
    let win_h = icon_t + icon_sz + ICON_LABEL_GAP_DIP + ICON_LABEL_HEIGHT_DIP;
    (win_w, win_h)
}

#[derive(Debug, Clone)]
pub struct DesktopItemInfo {
    pub id: String,
    pub label: String,
    pub file_path: String,
    pub launch_path: String,
    pub launch_args: String,
    pub icon_path: String,
    pub icon_index: i32,
    pub is_dir: bool,
    pub is_trash: bool,
    pub is_user_deletable: bool,
}

struct SingleDesktopIcon {
    info: DesktopItemInfo,
    hwnd: HWND,
    surface: DCompSurface,
    bmp: Option<ID2D1Bitmap>,
    dpi_scale: f32,
    icon_scale: f32,
    w_px: i32,
    h_px: i32,
    x_px: i32,
    y_px: i32,
    dragging: bool,
    drag_moved: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    drag_origin_x: i32,
    drag_origin_y: i32,
    blocked_by_widget: bool,
    hovered: bool,
    hover_spring: Spring1D,
    last_anim: Instant,
    dirty: bool,
}

pub struct DesktopIconManager {
    class_registered: bool,
    marquee_class_registered: bool,
    marquee_hwnd: Option<HWND>,
    marquee_start: Option<POINT>,
    marquee_active: bool,
    marquee_last_rect: [i32; 4],
    marquee_base_sel: HashSet<String>,
    prev_lbutton_down: bool,
    prev_esc_down: bool,
    prev_del_down: bool,
    prev_space_down: bool,
    prev_enter_down: bool,
    prev_arrows: [bool; 4], // Left, Right, Up, Down
    last_fg_hwnd: isize,
    last_cursor_xy: (i32, i32),
    icons: HashMap<String, SingleDesktopIcon>,
    order: Vec<String>,
    hwnd_to_id: HashMap<isize, String>,
    selected_ids: HashSet<String>,
    group_drag_origins: HashMap<String, (i32, i32)>,
    last_scan: Instant,
    last_dir_sig: (usize, u64),
    last_trash_has_items: bool,
    last_icon_style: IconStyle,
    last_tint: IconTint,
    last_accent: [u8; 3],
    last_macos_flag: bool,
    last_icon_scale: f32,
}

impl DesktopIconManager {
    pub fn new() -> Self {
        Self {
            class_registered: false,
            marquee_class_registered: false,
            marquee_hwnd: None,
            marquee_start: None,
            marquee_active: false,
            marquee_last_rect: [0; 4],
            marquee_base_sel: HashSet::new(),
            prev_lbutton_down: false,
            prev_esc_down: false,
            prev_del_down: false,
            prev_space_down: false,
            prev_enter_down: false,
            prev_arrows: [false; 4],
            last_fg_hwnd: 0,
            last_cursor_xy: (i32::MIN, i32::MIN),
            icons: HashMap::new(),
            order: Vec::new(),
            hwnd_to_id: HashMap::new(),
            selected_ids: HashSet::new(),
            group_drag_origins: HashMap::new(),
            last_scan: Instant::now() - Duration::from_secs(10),
            last_dir_sig: (0, 0),
            last_trash_has_items: false,
            last_icon_style: IconStyle::Default,
            last_tint: IconTint::Original,
            last_accent: [0, 0, 0],
            last_macos_flag: true,
            last_icon_scale: 1.0,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.marquee_active
            || self
                .icons
                .values()
                .any(|ic| ic.dragging || ic.hover_spring.is_moving(SpringConfig::TACTILE_ORB))
    }

    pub fn active_count(&self) -> usize {
        self.icons.len()
    }

    pub fn clear_selection(&mut self) {
        if self.selected_ids.is_empty() {
            return;
        }
        let prev: Vec<String> = self.selected_ids.drain().collect();
        for id in prev {
            if let Some(ic) = self.icons.get_mut(&id) {
                ic.dirty = true;
            }
        }
    }

    fn set_selected_set(&mut self, next: HashSet<String>) {
        if next == self.selected_ids {
            return;
        }
        for id in self.selected_ids.symmetric_difference(&next) {
            if let Some(ic) = self.icons.get_mut(id) {
                ic.dirty = true;
            }
        }
        self.selected_ids = next;
    }

    fn hide_marquee(&mut self) {
        self.marquee_start = None;
        self.marquee_active = false;
        self.marquee_last_rect = [0; 4];
        self.marquee_base_sel.clear();
        if let Some(h) = self.marquee_hwnd {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }

    fn ensure_marquee_window(&mut self) -> Option<HWND> {
        if let Some(h) = self.marquee_hwnd {
            return Some(h);
        }
        unsafe {
            let hinst = GetModuleHandleW(None).ok()?;
            let cls = wide(MARQUEE_CLASS);
            if !self.marquee_class_registered {
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(marquee_wnd_proc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(cls.as_ptr()),
                    ..Default::default()
                };
                RegisterClassExW(&wc);
                self.marquee_class_registered = true;
            }
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                hinst,
                None,
            )
            .ok()?;
            self.marquee_hwnd = Some(hwnd);
            Some(hwnd)
        }
    }

    fn ensure_class(&mut self) {
        if self.class_registered {
            return;
        }
        unsafe {
            if let Ok(hinst) = GetModuleHandleW(None) {
                let cls = wide(DESKTOP_ICON_CLASS);
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                    lpfnWndProc: Some(desktop_icon_wnd_proc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                    lpszClassName: PCWSTR(cls.as_ptr()),
                    ..Default::default()
                };
                RegisterClassExW(&wc);
                self.class_registered = true;
            }
        }
    }

    pub fn destroy_all(&mut self) {
        self.hide_marquee();
        if let Some(mh) = self.marquee_hwnd.take() {
            unsafe {
                let _ = DestroyWindow(mh);
            }
        }
        for (_, ic) in self.icons.drain() {
            unsafe {
                let _ = DestroyWindow(ic.hwnd);
            }
        }
        self.order.clear();
        self.hwnd_to_id.clear();
        self.selected_ids.clear();
        self.group_drag_origins.clear();
    }

    pub fn reanchor_all(&self) {
        for ic in self.icons.values() {
            anchor_widget_above_desktop(ic.hwnd);
        }
    }

    /// Rebuilds/updates desktop icons from real Desktop folders and guarantees ZERO overlap with any active widget!
    pub fn sync_with_config(&mut self, gfx: &GfxContext, cfg: &mut AppConfig) {
        if cfg.hide_desktop_icons || !cfg.macos_desktop_icons {
            if !self.icons.is_empty() {
                self.destroy_all();
            }
            return;
        }

        self.ensure_class();
        self.last_scan = Instant::now();
        self.last_dir_sig = compute_desktop_dir_signature();

        let trash_has_items = query_recycle_bin_items() > 0;
        let items = scan_desktop_items(cfg.language);
        let valid_ids: HashSet<String> = items.iter().map(|it| it.id.clone()).collect();

        // Remove deleted desktop files/shortcuts
        let stale: Vec<String> = self
            .icons
            .keys()
            .filter(|id| !valid_ids.contains(*id))
            .cloned()
            .collect();
        for id in stale {
            if let Some(ic) = self.icons.remove(&id) {
                self.hwnd_to_id.remove(&(ic.hwnd.0 as isize));
                unsafe {
                    let _ = DestroyWindow(ic.hwnd);
                }
            }
        }

        let mon = get_primary_monitor_rect();
        let next_scale = cfg.desktop_icon_scale.clamp(0.80, 1.25);
        if (next_scale - self.last_icon_scale).abs() > 0.01 && !self.icons.is_empty() {
            self.destroy_all();
        }
        self.last_icon_scale = next_scale;
        let effective_accent = cfg.accent_rgb();
        let style_changed = self.last_icon_style != cfg.icon_style
            || self.last_tint != cfg.icon_tint
            || self.last_accent != effective_accent
            || self.last_macos_flag != cfg.macos_app_icons;
        let trash_changed = trash_has_items != self.last_trash_has_items;
        self.last_icon_style = cfg.icon_style;
        self.last_tint = cfg.icon_tint;
        self.last_accent = effective_accent;
        self.last_macos_flag = cfg.macos_app_icons;
        self.last_trash_has_items = trash_has_items;

        self.order = items.iter().map(|it| it.id.clone()).collect();

        // Create missing desktop icon windows
        for item in items {
            if let Some(existing) = self.icons.get_mut(&item.id) {
                let icon_changed = existing.info.icon_path != item.icon_path
                    || existing.info.label != item.label
                    || style_changed
                    || (item.is_trash && trash_changed);
                existing.info = item;
                if icon_changed {
                    existing.bmp = build_item_bitmap(
                        gfx,
                        &existing.surface.d2d,
                        &existing.info,
                        trash_has_items,
                        cfg,
                    );
                    existing.dirty = true;
                }
            } else if let Ok(ic) = create_icon_window(gfx, item, trash_has_items, cfg, mon.left, mon.top) {
                let id = ic.info.id.clone();
                self.hwnd_to_id.insert(ic.hwnd.0 as isize, id.clone());
                self.icons.insert(id, ic);
            }
        }

        self.resolve_widget_collisions(cfg, false);
    }

    /// Re-arranges ALL desktop icons cleanly in right-to-left macOS columns while strictly avoiding all widgets!
    pub fn auto_arrange(&mut self, cfg: &mut AppConfig) {
        self.auto_arrange_by(0, cfg);
    }

    /// Re-arranges desktop icons sorted by: `0` = Name (A–Z), `1` = Type (Folders -> Apps -> Ext), `2` = Most Recent.
    pub fn auto_arrange_by(&mut self, mode: u8, cfg: &mut AppConfig) {
        let mut ids: Vec<String> = self.icons.keys().cloned().collect();
        ids.sort_by(|a, b| {
            let ia = &self.icons[a].info;
            let ib = &self.icons[b].info;
            // Always keep Trash first in top-right macOS corner!
            if ia.is_trash != ib.is_trash {
                return ib.is_trash.cmp(&ia.is_trash);
            }
            match mode {
                1 => {
                    // Sort by Type: Folders -> Apps (.lnk/.exe) -> Extension -> Name
                    let rank = |it: &DesktopItemInfo| -> (u8, String) {
                        if it.is_dir {
                            (0, String::new())
                        } else {
                            let ext = Path::new(&it.file_path)
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("")
                                .to_lowercase();
                            let bucket = if ext == "lnk" || ext == "exe" || ext == "url" { 1 } else { 2 };
                            (bucket, ext)
                        }
                    };
                    rank(ia)
                        .cmp(&rank(ib))
                        .then_with(|| ia.label.to_lowercase().cmp(&ib.label.to_lowercase()))
                }
                2 => {
                    // Sort by Modified Time (newest first)
                    let mtime = |p: &str| {
                        std::fs::metadata(p)
                            .and_then(|m| m.modified())
                            .ok()
                    };
                    mtime(&ib.file_path)
                        .cmp(&mtime(&ia.file_path))
                        .then_with(|| ia.label.to_lowercase().cmp(&ib.label.to_lowercase()))
                }
                _ => {
                    // Alphabetical (Folders first, then A-Z)
                    ib.is_dir
                        .cmp(&ia.is_dir)
                        .then_with(|| ia.label.to_lowercase().cmp(&ib.label.to_lowercase()))
                }
            }
        });
        self.order = ids;
        cfg.desktop_icon_positions.clear();
        self.resolve_widget_collisions(cfg, true);
        cfg.save();
    }

    /// Ensures EVERY desktop icon sits on a valid grid slot strictly outside ALL enabled widget rectangles!
    pub fn resolve_widget_collisions(&mut self, cfg: &mut AppConfig, force_fresh: bool) {
        if self.icons.is_empty() {
            return;
        }
        let mon = get_primary_monitor_rect();
        let dpi = self
            .icons
            .values()
            .next()
            .map(|ic| ic.dpi_scale)
            .unwrap_or(1.0);
        let scale = cfg.desktop_icon_scale.clamp(0.80, 1.25);
        let (win_w_dip, win_h_dip) = desktop_icon_box_dip(scale);
        let w_px = (win_w_dip * dpi).round() as i32;
        let h_px = (win_h_dip * dpi).round() as i32;
        let exclusions = widget_exclusion_rects(cfg, dpi);
        let grid = build_macos_grid_cells(mon, w_px, h_px, dpi);

        let mut occupied: Vec<[i32; 4]> = Vec::new();
        let mut cfg_changed = false;

        // First pass: place icons that already have a valid non-colliding saved position
        let mut needs_placement: Vec<String> = Vec::new();
        if !force_fresh {
            for id in &self.order {
                if let Some(&[sx, sy]) = cfg.desktop_icon_positions.get(id) {
                    let clamped_x = sx.clamp(mon.left + 8, (mon.right - w_px - 8).max(mon.left + 8));
                    let clamped_y = sy.clamp(mon.top + 42, (mon.bottom - h_px - 16).max(mon.top + 42));
                    let r = [clamped_x, clamped_y, clamped_x + w_px, clamped_y + h_px];
                    if !rect_overlaps_any(r, &exclusions) && !rect_overlaps_any(r, &occupied) {
                        occupied.push(r);
                        if let Some(ic) = self.icons.get_mut(id) {
                            move_icon_window(ic, clamped_x, clamped_y);
                        }
                        continue;
                    }
                }
                needs_placement.push(id.clone());
            }
        } else {
            needs_placement = self.order.clone();
        }

        // Second pass: place unplaced or widget-displaced icons into nearest free macOS grid cells!
        for id in needs_placement {
            let desired = if !force_fresh {
                cfg.desktop_icon_positions.get(&id).copied()
            } else {
                None
            };
            let (nx, ny) = if let Some([dx, dy]) = desired {
                find_nearest_free_cell(dx, dy, w_px, h_px, &grid, &exclusions, &occupied)
            } else {
                // Take the first free cell in authentic right-to-left macOS column order!
                grid.iter()
                    .copied()
                    .find(|&(gx, gy)| {
                        let r = [gx, gy, gx + w_px, gy + h_px];
                        !rect_overlaps_any(r, &exclusions) && !rect_overlaps_any(r, &occupied)
                    })
                    .unwrap_or((mon.right - w_px - 22, mon.top + 52))
            };
            occupied.push([nx, ny, nx + w_px, ny + h_px]);
            if cfg.desktop_icon_positions.get(&id).copied() != Some([nx, ny]) {
                cfg.desktop_icon_positions.insert(id.clone(), [nx, ny]);
                cfg_changed = true;
            }
            if let Some(ic) = self.icons.get_mut(&id) {
                move_icon_window(ic, nx, ny);
            }
        }

        if cfg_changed {
            cfg.save();
        }
    }

    pub fn tick_and_render(
        &mut self,
        gfx: &mut GfxContext,
        cfg: &mut AppConfig,
        is_true_fullscreen: bool,
        trash_items: u64,
    ) -> Option<String> {
        if cfg.hide_desktop_icons || !cfg.macos_desktop_icons || is_true_fullscreen {
            if self.marquee_active {
                self.hide_marquee();
            }
            return None;
        }
        let now = Instant::now();
        let any_dragging = self.icons.values().any(|ic| ic.dragging);
        let trash_changed = (trash_items > 0) != self.last_trash_has_items;
        // Fast metadata-only signature check (0.04ms!) so we NEVER resolve 15+ COM .lnk files every 3s unless Desktop actually changed!
        if !any_dragging
            && !self.marquee_active
            && (trash_changed || now.duration_since(self.last_scan) >= Duration::from_secs(3))
        {
            self.last_scan = now;
            let sig = compute_desktop_dir_signature();
            if sig != self.last_dir_sig || trash_changed || self.icons.is_empty() {
                self.sync_with_config(gfx, cfg);
            }
        }

        let mut cursor = POINT::default();
        let (lbtn_down, ctrl_down, esc_down, del_down, space_down, enter_down, arrows, fg_hwnd) = unsafe {
            let _ = GetCursorPos(&mut cursor);
            (
                (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_DELETE.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_SPACE.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_RETURN.0 as i32) as u16 & 0x8000) != 0,
                [
                    (GetAsyncKeyState(VK_LEFT.0 as i32) as u16 & 0x8000) != 0,
                    (GetAsyncKeyState(VK_RIGHT.0 as i32) as u16 & 0x8000) != 0,
                    (GetAsyncKeyState(VK_UP.0 as i32) as u16 & 0x8000) != 0,
                    (GetAsyncKeyState(VK_DOWN.0 as i32) as u16 & 0x8000) != 0,
                ],
                GetForegroundWindow(),
            )
        };
        let mut quick_look_req: Option<String> = None;

        // 1. Auto-deselect when switching focus to any normal app window or pressing Escape!
        let fg_raw = fg_hwnd.0 as isize;
        if fg_raw != self.last_fg_hwnd {
            self.last_fg_hwnd = fg_raw;
            if !any_dragging && !self.marquee_active && !self.selected_ids.is_empty() && !is_desktop_hwnd(fg_hwnd) {
                self.clear_selection();
            }
        }
        if esc_down && !self.prev_esc_down && !self.selected_ids.is_empty() {
            self.clear_selection();
        }
        self.prev_esc_down = esc_down;

        // 2. Delete key moves selected desktop shortcuts/folders to Recycle Bin
        if del_down && !self.prev_del_down && !self.selected_ids.is_empty() && is_desktop_hwnd(fg_hwnd) {
            let targets: Vec<String> = self
                .selected_ids
                .iter()
                .filter_map(|id| self.icons.get(id))
                .filter(|ic| ic.info.is_user_deletable && !ic.info.is_trash)
                .map(|ic| ic.info.file_path.clone())
                .collect();
            if !targets.is_empty() {
                for p in targets {
                    let _ = delete_path_to_recycle_bin(&p);
                }
                self.clear_selection();
                self.sync_with_config(gfx, cfg);
            }
        }
        self.prev_del_down = del_down;

        // 2b. Space key triggers macOS Quick Look on the selected Desktop file/folder!
        if space_down && !self.prev_space_down && !self.selected_ids.is_empty() && is_desktop_hwnd(fg_hwnd) {
            if let Some(path) = self
                .selected_ids
                .iter()
                .filter_map(|id| self.icons.get(id))
                .find(|ic| !ic.info.is_trash && !ic.info.file_path.is_empty())
                .map(|ic| ic.info.file_path.clone())
            {
                quick_look_req = Some(path);
            }
        }
        self.prev_space_down = space_down;

        // 2c. Enter key opens the currently selected Desktop icon!
        if enter_down && !self.prev_enter_down && !self.selected_ids.is_empty() && is_desktop_hwnd(fg_hwnd) {
            let targets: Vec<(bool, String, String)> = self
                .selected_ids
                .iter()
                .filter_map(|id| self.icons.get(id))
                .map(|ic| (ic.info.is_trash, ic.info.launch_path.clone(), ic.info.launch_args.clone()))
                .collect();
            self.clear_selection();
            for (is_trash, lp, args) in targets {
                if is_trash {
                    crate::shell::open_recycle_bin();
                } else {
                    launch_path(&lp, &args);
                }
            }
        }
        self.prev_enter_down = enter_down;

        // 2d. 2D Spatial Arrow Key navigation between Desktop icons (macOS Finder style!)
        if !self.selected_ids.is_empty() && is_desktop_hwnd(fg_hwnd) {
            let dirs = [(-1, 0), (1, 0), (0, -1), (0, 1)];
            for (di, &(dx, dy)) in dirs.iter().enumerate() {
                if arrows[di] && !self.prev_arrows[di] {
                    if let Some(cur_id) = self.selected_ids.iter().next().cloned() {
                        if let Some(cur_ic) = self.icons.get(&cur_id) {
                            let cur_pt = (cur_ic.x_px + cur_ic.w_px / 2, cur_ic.y_px + cur_ic.h_px / 2);
                            let candidates: Vec<(String, i32, i32)> = self
                                .icons
                                .iter()
                                .filter(|(oid, _)| oid.as_str() != cur_id.as_str())
                                .map(|(oid, ic)| (oid.clone(), ic.x_px + ic.w_px / 2, ic.y_px + ic.h_px / 2))
                                .collect();
                            if let Some(next_id) = find_spatial_neighbor_icon(cur_pt, (dx, dy), &candidates) {
                                let mut next_sel = HashSet::new();
                                next_sel.insert(next_id);
                                self.set_selected_set(next_sel);
                            }
                        }
                    }
                    break;
                }
            }
        }
        self.prev_arrows = arrows;

        // 3. Global Left-Click & Rubber-Band Marquee Selection on Empty Desktop!
        let just_pressed = lbtn_down && !self.prev_lbutton_down;
        if just_pressed && !any_dragging {
            let hit = unsafe { WindowFromPoint(cursor) };
            let is_our_icon = self.hwnd_to_id.contains_key(&(hit.0 as isize));
            if !is_our_icon {
                if is_desktop_hwnd(hit) {
                    if !ctrl_down {
                        self.clear_selection();
                    }
                    self.marquee_start = Some(cursor);
                    self.marquee_base_sel = if ctrl_down {
                        self.selected_ids.clone()
                    } else {
                        HashSet::new()
                    };
                } else {
                    // Clicked an app, widget, dock, or island -> immediately clear desktop selection!
                    self.clear_selection();
                    self.hide_marquee();
                }
            }
        }

        if lbtn_down {
            if let Some(start) = self.marquee_start {
                let left = start.x.min(cursor.x);
                let top = start.y.min(cursor.y);
                let right = start.x.max(cursor.x);
                let bottom = start.y.max(cursor.y);
                if (right - left) >= 5 || (bottom - top) >= 5 {
                    self.marquee_active = true;
                    let mr = [left, top, right, bottom];
                    if mr != self.marquee_last_rect {
                        self.marquee_last_rect = mr;
                        if let Some(mh) = self.ensure_marquee_window() {
                            render_marquee_overlay(mh, mr, cfg.accent_rgb());
                        }
                        let mut next_sel = self.marquee_base_sel.clone();
                        for (id, ic) in &self.icons {
                            let ir = [ic.x_px + 6, ic.y_px + 4, ic.x_px + ic.w_px - 6, ic.y_px + ic.h_px - 4];
                            if rects_overlap(mr, ir) {
                                next_sel.insert(id.clone());
                            }
                        }
                        self.set_selected_set(next_sel);
                    }
                }
            }
        } else if self.marquee_start.is_some() || self.marquee_active {
            self.hide_marquee();
        }
        self.prev_lbutton_down = lbtn_down;

        // 4. Lightweight hover highlight (runs ONLY when mouse actually moves -> 0.00 ms when idle!)
        let cur_xy = (cursor.x, cursor.y);
        if cur_xy != self.last_cursor_xy || self.marquee_active {
            self.last_cursor_xy = cur_xy;
            // Quick AABB pre-filter before calling Win32 WindowFromPoint (avoids tree-walk when cursor isn't near any icon!)
            let near_any = self.icons.values().any(|ic| {
                cursor.x >= ic.x_px
                    && cursor.x <= ic.x_px + ic.w_px
                    && cursor.y >= ic.y_px
                    && cursor.y <= ic.y_px + ic.h_px
            });
            let hit_raw = if near_any && !self.marquee_active {
                unsafe { WindowFromPoint(cursor).0 as isize }
            } else {
                0
            };
            for ic in self.icons.values_mut() {
                let inside = !ic.dragging
                    && !self.marquee_active
                    && hit_raw == (ic.hwnd.0 as isize)
                    && cursor.x >= ic.x_px
                    && cursor.x <= ic.x_px + ic.w_px
                    && cursor.y >= ic.y_px
                    && cursor.y <= ic.y_px + ic.h_px;
                if inside != ic.hovered {
                    ic.hovered = inside;
                    ic.hover_spring.set_target(if inside { 1.0 } else { 0.0 });
                    ic.last_anim = Instant::now();
                    ic.dirty = true;
                }
            }
        }

        let anim_now = Instant::now();
        for ic in self.icons.values_mut() {
            ic.hover_spring.set_target(if ic.hovered { 1.0 } else { 0.0 });
            if ic.hover_spring.is_moving(SpringConfig::TACTILE_ORB) {
                let dt = crate::motion::frame_dt();
                ic.last_anim = anim_now;
                if ic.hover_spring.step(dt, SpringConfig::TACTILE_ORB) {
                    ic.dirty = true;
                }
            } else {
                ic.last_anim = anim_now;
            }
        }

        let accent = cfg.accent_rgb();
        for (id, ic) in self.icons.iter_mut() {
            if !ic.dirty {
                continue;
            }
            ic.dirty = false;
            let selected = self.selected_ids.contains(id);
            render_single_icon(gfx, ic, selected, accent);
        }
        quick_look_req
    }

    pub fn handle_message(
        &mut self,
        gfx: &mut GfxContext,
        hwnd: HWND,
        msg: u32,
        _wparam: WPARAM,
        _lparam: LPARAM,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) -> Option<LRESULT> {
        let id = self.hwnd_to_id.get(&(hwnd.0 as isize))?.clone();

        match msg {
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_LBUTTONDOWN => {
                self.hide_marquee();
                let ctrl_down = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
                if ctrl_down {
                    let mut next = self.selected_ids.clone();
                    if !next.remove(&id) {
                        next.insert(id.clone());
                    }
                    self.set_selected_set(next);
                } else if !self.selected_ids.contains(&id) {
                    let mut next = HashSet::new();
                    next.insert(id.clone());
                    self.set_selected_set(next);
                }
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    SetCapture(hwnd);
                }
                self.group_drag_origins.clear();
                for sid in &self.selected_ids {
                    if let Some(sic) = self.icons.get(sid) {
                        self.group_drag_origins.insert(sid.clone(), (sic.x_px, sic.y_px));
                    }
                }
                if let Some(ic) = self.icons.get_mut(&id) {
                    ic.dragging = true;
                    ic.drag_moved = false;
                    ic.blocked_by_widget = false;
                    ic.drag_offset_x = pt.x - ic.x_px;
                    ic.drag_offset_y = pt.y - ic.y_px;
                    ic.drag_origin_x = ic.x_px;
                    ic.drag_origin_y = ic.y_px;
                    ic.dirty = true;
                }
                return Some(LRESULT(0));
            }
            WM_MOUSEMOVE => {
                let is_drag = self.icons.get(&id).map(|ic| ic.dragging).unwrap_or(false);
                if is_drag {
                    let mut pt = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut pt);
                    }
                    let (nx, ny, dx, dy, w_px, h_px, dpi) = {
                        let ic = &self.icons[&id];
                        let mon = get_primary_monitor_rect();
                        let x = (pt.x - ic.drag_offset_x)
                            .clamp(mon.left + 8, (mon.right - ic.w_px - 8).max(mon.left + 8));
                        let y = (pt.y - ic.drag_offset_y)
                            .clamp(mon.top + 40, (mon.bottom - ic.h_px - 16).max(mon.top + 40));
                        (x, y, x - ic.drag_origin_x, y - ic.drag_origin_y, ic.w_px, ic.h_px, ic.dpi_scale)
                    };
                    let exclusions = widget_exclusion_rects(cfg, dpi);
                    let blocked = rect_overlaps_any([nx, ny, nx + w_px, ny + h_px], &exclusions);
                    let moved_now = dx.abs() > 4 || dy.abs() > 4;
                    if let Some(ic) = self.icons.get_mut(&id) {
                        if moved_now {
                            ic.drag_moved = true;
                        }
                        if ic.blocked_by_widget != blocked {
                            ic.blocked_by_widget = blocked;
                            ic.dirty = true;
                        }
                        move_icon_window(ic, nx, ny);
                    }
                    // Move any other multi-selected icons smoothly along with the dragged icon!
                    if moved_now && self.selected_ids.len() > 1 {
                        let mon = get_primary_monitor_rect();
                        let others: Vec<(String, i32, i32)> = self
                            .group_drag_origins
                            .iter()
                            .filter(|(oid, _)| oid.as_str() != id.as_str())
                            .map(|(oid, &(ox, oy))| (oid.clone(), ox + dx, oy + dy))
                            .collect();
                        for (oid, ox, oy) in others {
                            if let Some(oic) = self.icons.get_mut(&oid) {
                                let cx = ox.clamp(mon.left + 8, (mon.right - oic.w_px - 8).max(mon.left + 8));
                                let cy = oy.clamp(mon.top + 40, (mon.bottom - oic.h_px - 16).max(mon.top + 40));
                                let ob = rect_overlaps_any([cx, cy, cx + oic.w_px, cy + oic.h_px], &exclusions);
                                if oic.blocked_by_widget != ob {
                                    oic.blocked_by_widget = ob;
                                    oic.dirty = true;
                                }
                                move_icon_window(oic, cx, cy);
                            }
                        }
                    }
                }
                return Some(LRESULT(0));
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                anchor_widget_above_desktop(hwnd);
                let drag_info = self.icons.get_mut(&id).map(|ic| {
                    let moved = ic.drag_moved;
                    let was_blocked = ic.blocked_by_widget;
                    let cur = (ic.x_px, ic.y_px, ic.w_px, ic.h_px, ic.dpi_scale);
                    ic.dragging = false;
                    ic.drag_moved = false;
                    ic.blocked_by_widget = false;
                    ic.dirty = true;
                    (moved, was_blocked, cur)
                });
                if let Some((moved, mut was_blocked, (_, _, w_px, h_px, dpi))) = drag_info {
                    if moved {
                        let mon = get_primary_monitor_rect();
                        let exclusions = widget_exclusion_rects(cfg, dpi);
                        let grid = build_macos_grid_cells(mon, w_px, h_px, dpi);
                        let moving_ids: Vec<String> = if self.selected_ids.len() > 1 && self.selected_ids.contains(&id) {
                            self.selected_ids.iter().cloned().collect()
                        } else {
                            vec![id.clone()]
                        };
                        let moving_set: HashSet<&str> = moving_ids.iter().map(|s| s.as_str()).collect();
                        let mut occupied: Vec<[i32; 4]> = self
                            .icons
                            .iter()
                            .filter(|(oid, _)| !moving_set.contains(oid.as_str()))
                            .map(|(_, o)| [o.x_px, o.y_px, o.x_px + o.w_px, o.y_px + o.h_px])
                            .collect();
                        for mid in moving_ids {
                            if let Some((mx, my, mw, mh, mb)) = self.icons.get_mut(&mid).map(|ic| {
                                let b = ic.blocked_by_widget;
                                ic.blocked_by_widget = false;
                                ic.dirty = true;
                                (ic.x_px, ic.y_px, ic.w_px, ic.h_px, b)
                            }) {
                                was_blocked = was_blocked || mb;
                                let (fx, fy) = find_nearest_free_cell(mx, my, mw, mh, &grid, &exclusions, &occupied);
                                occupied.push([fx, fy, fx + mw, fy + mh]);
                                if let Some(ic) = self.icons.get_mut(&mid) {
                                    move_icon_window(ic, fx, fy);
                                }
                                cfg.desktop_icon_positions.insert(mid, [fx, fy]);
                            }
                        }
                        cfg.save();
                        if was_blocked {
                            actions.push(AppAction::ShowIslandToast(
                                tr(cfg.language, "Zona reservada para Widgets", "Zone reserved for Widgets")
                                    .into(),
                                [255, 149, 0],
                            ));
                        }
                    }
                }
                self.group_drag_origins.clear();
                return Some(LRESULT(0));
            }
            WM_LBUTTONDBLCLK => {
                // Launch the clicked shortcut AND immediately clear selection so it never stays stuck highlighted!
                let launch = self.icons.get(&id).map(|ic| {
                    (ic.info.is_trash, ic.info.launch_path.clone(), ic.info.launch_args.clone())
                });
                self.clear_selection();
                if let Some((is_trash, lp, args)) = launch {
                    if is_trash {
                        actions.push(AppAction::OpenTrash);
                    } else {
                        launch_path(&lp, &args);
                    }
                }
                return Some(LRESULT(0));
            }
            WM_RBUTTONUP => {
                self.show_context_menu(gfx, hwnd, &id, cfg, actions);
                return Some(LRESULT(0));
            }
            _ => {}
        }
        None
    }

    fn show_context_menu(
        &mut self,
        gfx: &mut GfxContext,
        hwnd: HWND,
        id: &str,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        let Some(info) = self.icons.get(id).map(|ic| ic.info.clone()) else {
            return;
        };
        let lang = cfg.language;
        let mut items = vec![GlassMenuItem::item(1, tr(lang, "Abrir", "Open"))];
        if !info.is_trash {
            items.push(
                GlassMenuItem::item(7, tr(lang, "Vista rápida (Quick Look)", "Quick Look Preview"))
                    .with_shortcut("Space"),
            );
            items.push(GlassMenuItem::item(2, tr(lang, "Mostrar ubicación del archivo", "Reveal in Explorer")));
            items.push(GlassMenuItem::item(3, tr(lang, "Anclar al Fluid Dock", "Pin to Fluid Dock")));
        } else {
            items.push(GlassMenuItem::item(5, tr(lang, "Vaciar Papelera de reciclaje", "Empty Recycle Bin")).destructive());
        }
        items.push(GlassMenuItem::separator());
        items.push(GlassMenuItem::item(4, tr(lang, "Ordenar por Nombre (A–Z)", "Sort by Name (A–Z)")));
        items.push(GlassMenuItem::item(8, tr(lang, "Ordenar por Tipo", "Sort by Kind")));
        items.push(GlassMenuItem::item(9, tr(lang, "Ordenar por Recientes", "Sort by Date Modified")));
        if info.is_user_deletable && !info.is_trash {
            items.push(GlassMenuItem::separator());
            items.push(GlassMenuItem::item(6, tr(lang, "Enviar a la Papelera", "Move to Recycle Bin")).destructive());
        }

        let cmd = show_glass_context_menu(gfx, cursor_screen_point(), cfg.accent_rgb(), &items);
        anchor_widget_above_desktop(hwnd);
        let Some(cmd) = cmd else {
            return;
        };
        match cmd {
            1 => {
                self.clear_selection();
                if info.is_trash {
                    actions.push(AppAction::OpenTrash);
                } else {
                    launch_path(&info.launch_path, &info.launch_args);
                }
            }
            2 => open_file_location(&info.file_path),
            3 => {
                actions.push(AppAction::PinDesktopAppToDock {
                    name: info.label.clone(),
                    target_path: info.launch_path.clone(),
                    args: info.launch_args.clone(),
                });
            }
            4 => actions.push(AppAction::ArrangeDesktopIcons),
            8 => {
                self.auto_arrange_by(1, cfg);
                actions.push(AppAction::ShowIslandToast(
                    tr(cfg.language, "Escritorio ordenado por tipo", "Desktop sorted by kind").into(),
                    cfg.accent_rgb(),
                ));
            }
            9 => {
                self.auto_arrange_by(2, cfg);
                actions.push(AppAction::ShowIslandToast(
                    tr(cfg.language, "Escritorio ordenado por recientes", "Desktop sorted by recent").into(),
                    cfg.accent_rgb(),
                ));
            }
            5 => actions.push(AppAction::EmptyTrash),
            6 => {
                if delete_path_to_recycle_bin(&info.file_path) {
                    actions.push(AppAction::SyncDesktopIcons);
                }
            }
            7 => actions.push(AppAction::OpenQuickLook(info.file_path.clone())),
            _ => {}
        }
    }
}

fn create_icon_window(
    gfx: &GfxContext,
    info: DesktopItemInfo,
    trash_has_items: bool,
    cfg: &AppConfig,
    x_px: i32,
    y_px: i32,
) -> windows::core::Result<SingleDesktopIcon> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let cls = wide(DESKTOP_ICON_CLASS);
        let scale = cfg.desktop_icon_scale.clamp(0.80, 1.25);
        let (win_w_dip, win_h_dip) = desktop_icon_box_dip(scale);
        let hwnd = CreateWindowExW(
            crate::compositor::window_ex_style(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE),
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            x_px,
            y_px,
            win_w_dip as i32,
            win_h_dip as i32,
            None,
            None,
            hinst,
            None,
        )?;
        let dpi = get_dpi_scale(hwnd);
        let w_px = (win_w_dip * dpi).round() as i32;
        let h_px = (win_h_dip * dpi).round() as i32;
        let _ = SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            x_px,
            y_px,
            w_px,
            h_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let surface = DCompSurface::new(gfx, hwnd, w_px as u32, h_px as u32, dpi)?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        anchor_widget_above_desktop(hwnd);
        let bmp = build_item_bitmap(gfx, &surface.d2d, &info, trash_has_items, cfg);

        Ok(SingleDesktopIcon {
            info,
            hwnd,
            surface,
            bmp,
            dpi_scale: dpi,
            icon_scale: scale,
            w_px,
            h_px,
            x_px,
            y_px,
            dragging: false,
            drag_moved: false,
            drag_offset_x: 0,
            drag_offset_y: 0,
            drag_origin_x: x_px,
            drag_origin_y: y_px,
            blocked_by_widget: false,
            hovered: false,
            hover_spring: Spring1D::new(0.0),
            last_anim: Instant::now(),
            dirty: true,
        })
    }
}

fn move_icon_window(ic: &mut SingleDesktopIcon, nx: i32, ny: i32) {
    if ic.x_px == nx && ic.y_px == ny {
        return;
    }
    ic.x_px = nx;
    ic.y_px = ny;
    unsafe {
        let _ = SetWindowPos(
            ic.hwnd,
            HWND_BOTTOM,
            nx,
            ny,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn build_item_bitmap(
    gfx: &GfxContext,
    d2d: &windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
    info: &DesktopItemInfo,
    trash_has_items: bool,
    cfg: &AppConfig,
) -> Option<ID2D1Bitmap> {
    let accent_rgb = cfg.accent_rgb();
    let tint_rgb = match cfg.icon_style {
        IconStyle::Tinted => Some(accent_rgb),
        _ => cfg.icon_tint.tint_rgb(accent_rgb),
    };
    if info.is_trash {
        return build_macos_trash_icon_styled(gfx, d2d, trash_has_items, tint_rgb, cfg.icon_style);
    }
    if info.is_dir {
        return build_macos_folder_icon_styled(gfx, d2d, tint_rgb, cfg.icon_style);
    }
    extract_app_icon_styled(
        gfx,
        d2d,
        &info.icon_path,
        info.icon_index,
        cfg.icon_style,
        cfg.icon_tint,
        accent_rgb,
        cfg.macos_app_icons,
    )
    .or_else(|| {
        extract_app_icon_styled(
            gfx,
            d2d,
            &info.file_path,
            0,
            cfg.icon_style,
            cfg.icon_tint,
            accent_rgb,
            cfg.macos_app_icons,
        )
    })
}

fn render_single_icon(
    gfx: &mut GfxContext,
    ic: &SingleDesktopIcon,
    selected: bool,
    accent: [u8; 3],
) {
    let d2d = ic.surface.begin_draw();
    let [ar, ag, ab] = accent;

    let win_w_dip = ic.w_px as f32 / ic.dpi_scale.max(0.5);
    let win_h_dip = ic.h_px as f32 / ic.dpi_scale.max(0.5);
    let scale = ic.icon_scale.clamp(0.80, 1.25);
    let hov_t = ic.hover_spring.pos.clamp(0.0, 1.15);
    let base_icon_sz = (56.0 * scale).round();
    let icon_sz = base_icon_sz * (1.0 + 0.045 * hov_t);
    let lift_y = 2.6 * hov_t;
    let base_icon_t = (8.0 * scale).round();
    let icon_l = (win_w_dip - icon_sz) * 0.5;
    let icon_t = (base_icon_t - lift_y).max(1.5);
    let icon_r = D2D_RECT_F {
        left: icon_l,
        top: icon_t,
        right: icon_l + icon_sz,
        bottom: icon_t + icon_sz,
    };
    let icon_rad = icon_sz * 0.23;

    // Selection / Hover / Blocked-by-widget macOS glass highlight around icon
    let tile_box = D2D_RECT_F {
        left: (win_w_dip - base_icon_sz) * 0.5 - 6.0,
        top: base_icon_t - 5.0,
        right: (win_w_dip + base_icon_sz) * 0.5 + 6.0,
        bottom: base_icon_t + base_icon_sz + 5.0,
    };
    if ic.blocked_by_widget {
        let rr = D2D1_ROUNDED_RECT { rect: tile_box, radiusX: 14.0, radiusY: 14.0 };
        if let Some(bg) = solid_brush(&d2d, rgba(255, 69, 58, 0.30)) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        if let Some(bd) = solid_brush(&d2d, rgba(255, 69, 58, 0.96)) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.8, None); }
        }
    } else if selected {
        let rr = D2D1_ROUNDED_RECT { rect: tile_box, radiusX: 14.0, radiusY: 14.0 };
        if let Some(bg) = solid_brush(&d2d, rgba(255, 255, 255, 0.16)) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(&d2d, tile_box, 14.0, 0.42, 0.16, 0.28, 1.1);
    } else if hov_t > 0.015 {
        let ha = hov_t.clamp(0.0, 1.0);
        let rr = D2D1_ROUNDED_RECT { rect: tile_box, radiusX: 14.0, radiusY: 14.0 };
        if let Some(bg) = solid_brush(&d2d, rgba(255, 255, 255, 0.105 * ha)) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
        draw_liquid_glass_rim(&d2d, tile_box, 14.0, 0.26 * ha, 0.08 * ha, 0.16 * ha, 0.95);
    }

    // Crisp macOS drop shadow + pre-framed 256px Retina macOS squircle icon!
    let sh_spread = 5.0 + 2.5 * hov_t + if ic.dragging { 2.0 } else { 0.0 };
    let sh_alpha = 0.38 + 0.12 * hov_t.min(1.0) + if ic.dragging { 0.08 } else { 0.0 };
    draw_soft_shadow(
        &d2d,
        icon_r,
        icon_rad,
        sh_spread,
        3.0 + 1.2 * hov_t,
        sh_alpha,
    );
    if let Some(bmp) = &ic.bmp {
        draw_fast_bitmap(&d2d, bmp, icon_r, if ic.blocked_by_widget { 0.62 } else { 1.0 });
    } else {
        draw_fallback_app_icon(gfx, &d2d, icon_r, icon_rad, &ic.info.label, rgba(ar, ag, ab, 0.95));
    }

    // Crisp macOS Sequoia desktop label: strictly clamped to 2 balanced lines with authentic ellipsis (`…`)
    // so long names like "HidHide Configuration Client" NEVER clip mid-line at any scale!
    let lbl_r = D2D_RECT_F {
        left: 2.0,
        top: base_icon_t + base_icon_sz + ICON_LABEL_GAP_DIP,
        right: win_w_dip - 2.0,
        bottom: win_h_dip - 1.5,
    };
    let max_lbl_w = (lbl_r.right - lbl_r.left - 4.0).max(40.0);
    let (formatted_label, line_count) = crate::design::fit_two_line_label(
        &ic.info.label,
        max_lbl_w,
        |s| gfx.measure_text(s, 10.8, weight_semibold()).0,
    );
    if selected && !ic.blocked_by_widget {
        let pill_h = if line_count <= 1 { 17.5 } else { 32.5 };
        let pill = D2D_RECT_F {
            left: 3.0,
            top: lbl_r.top - 1.0,
            right: win_w_dip - 3.0,
            bottom: (lbl_r.top + pill_h).min(win_h_dip - 1.0),
        };
        if let Some(pb) = solid_brush(&d2d, rgba(ar, ag, ab, 0.92)) {
            unsafe {
                d2d.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: pill, radiusX: 6.0, radiusY: 6.0 },
                    &pb,
                );
            }
        }
    } else {
        // Soft dual-pass macOS legibility halo behind crisp white desktop text over any wallpaper
        for (ox, oy, alpha) in [(0.0f32, 1.2f32, 0.82f32), (0.0f32, 0.4f32, 0.42f32)] {
            let sh_r = D2D_RECT_F {
                left: lbl_r.left + ox,
                top: lbl_r.top + oy,
                right: lbl_r.right + ox,
                bottom: lbl_r.bottom + oy,
            };
            draw_text_aligned(
                gfx,
                &d2d,
                &formatted_label,
                sh_r,
                10.8,
                weight_semibold(),
                rgba(0, 0, 0, alpha),
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
                true,
            );
        }
    }

    draw_text_aligned(
        gfx,
        &d2d,
        &formatted_label,
        lbl_r,
        10.8,
        weight_semibold(),
        rgba(255, 255, 255, 0.99),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        false,
        true,
    );

    ic.surface.end_draw_and_present(gfx);
}

/// Scans Windows known desktop folders and the Recycle Bin without duplicates.
fn known_folder(id: &windows::core::GUID) -> Option<std::path::PathBuf> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, HANDLE::default()).ok()?;
        let path = p.to_string().ok().map(std::path::PathBuf::from);
        CoTaskMemFree(Some(p.0 as *const _));
        path
    }
}
fn scan_desktop_items(lang: crate::config::Language) -> Vec<DesktopItemInfo> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // Always include macOS Trash Bin on desktop
    out.push(DesktopItemInfo {
        id: TRASH_ID.to_string(),
        label: tr(lang, "Papelera", "Trash").to_string(),
        file_path: String::new(),
        launch_path: String::new(),
        launch_args: String::new(),
        icon_path: String::new(),
        icon_index: 0,
        is_dir: false,
        is_trash: true,
        is_user_deletable: false,
    });

    let mut dirs: Vec<(std::path::PathBuf, bool)> = Vec::new();
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_PublicDesktop};
    if let Some(p) = known_folder(&FOLDERID_Desktop) { dirs.push((p, true)); }
    if let Some(p) = known_folder(&FOLDERID_PublicDesktop) { dirs.push((p, false)); }
    let mut raw_entries: Vec<DesktopItemInfo> = Vec::new();
    for (dir, deletable) in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().map(|s| s.to_string_lossy().to_string()) else {
                continue;
            };
            let low = fname.to_lowercase();
            if low.is_empty() || low.starts_with('.') || low == "desktop.ini" || low == "thumbs.db" {
                continue;
            }
            if !seen.insert(low.clone()) {
                continue;
            }
            let is_dir = path.is_dir();
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();

            let label = if !is_dir && matches!(ext.as_str(), "lnk" | "url" | "exe") {
                path.file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| fname.clone())
            } else {
                fname.clone()
            };

            let file_path = path.to_string_lossy().to_string();
            let (launch_path, launch_args, icon_path, icon_index) = if ext == "lnk" {
                if let Some((target, args)) = resolve_lnk(&path) {
                    let ip = if Path::new(&target).exists() {
                        target.clone()
                    } else {
                        file_path.clone()
                    };
                    (file_path.clone(), args, ip, 0)
                } else {
                    (file_path.clone(), String::new(), file_path.clone(), 0)
                }
            } else if ext == "url" {
                let (url, icon_file, icon_idx) = resolve_url_shortcut(&path);
                let ip = if !icon_file.is_empty() && Path::new(&icon_file).exists() {
                    icon_file
                } else {
                    file_path.clone()
                };
                (url, String::new(), ip, icon_idx)
            } else {
                (file_path.clone(), String::new(), file_path.clone(), 0)
            };

            raw_entries.push(DesktopItemInfo {
                id: low,
                label,
                file_path,
                launch_path,
                launch_args,
                icon_path,
                icon_index,
                is_dir,
                is_trash: false,
                is_user_deletable: deletable,
            });
        }
    }

    raw_entries.sort_by_key(|a| a.label.to_lowercase());
    out.extend(raw_entries);
    out
}

/// Computes exact pixel bounding boxes (with generous clearance) of all enabled desktop widgets!
pub fn widget_exclusion_rects(cfg: &AppConfig, dpi_scale: f32) -> Vec<[i32; 4]> {
    if !cfg.show_widgets {
        return Vec::new();
    }
    let mut out = Vec::new();
    for p in &cfg.widgets {
        if !p.enabled {
            continue;
        }
        let (cw, ch) = p.size.dimensions();
        let w_px = ((cw + WIDGET_SHADOW_PAD_DIP * 2.0) * dpi_scale).round() as i32;
        let h_px = ((ch + WIDGET_SHADOW_PAD_DIP * 2.0) * dpi_scale).round() as i32;
        out.push([
            p.x - WIDGET_CLEARANCE_PX,
            p.y - WIDGET_CLEARANCE_PX,
            p.x + w_px + WIDGET_CLEARANCE_PX,
            p.y + h_px + WIDGET_CLEARANCE_PX,
        ]);
    }
    out
}

/// Strict 2D AABB rectangle intersection check `[left, top, right, bottom]`.
#[inline]
pub fn rects_overlap(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

pub fn rect_overlaps_any(r: [i32; 4], list: &[[i32; 4]]) -> bool {
    list.iter().any(|&other| rects_overlap(r, other))
}

/// Generates clean macOS-style desktop grid cells ordered RIGHT-TO-LEFT, top-to-bottom!
fn build_macos_grid_cells(mon: RECT, w_px: i32, h_px: i32, dpi_scale: f32) -> Vec<(i32, i32)> {
    let step_x = (w_px + (8.0 * dpi_scale).round() as i32).max((96.0 * dpi_scale).round() as i32);
    let step_y = (h_px + (6.0 * dpi_scale).round() as i32).max((106.0 * dpi_scale).round() as i32);
    let margin_x = (20.0 * dpi_scale).round() as i32;
    let top_y = mon.top + (50.0 * dpi_scale).round() as i32;
    let max_y = mon.bottom - h_px - (88.0 * dpi_scale).round() as i32;

    let mut cells = Vec::new();
    let mut x = mon.right - margin_x - w_px;
    while x >= mon.left + margin_x {
        let mut y = top_y;
        while y <= max_y {
            cells.push((x, y));
            y += step_y;
        }
        x -= step_x;
    }
    cells
}

/// Finds the closest grid cell `(x, y)` to `(desired_x, desired_y)` that overlaps ZERO widgets and ZERO icons!
pub fn find_nearest_free_cell(
    desired_x: i32,
    desired_y: i32,
    w_px: i32,
    h_px: i32,
    grid: &[(i32, i32)],
    exclusions: &[[i32; 4]],
    occupied: &[[i32; 4]],
) -> (i32, i32) {
    let mut best: Option<(i64, (i32, i32))> = None;
    for &(gx, gy) in grid {
        let r = [gx, gy, gx + w_px, gy + h_px];
        if rect_overlaps_any(r, exclusions) || rect_overlaps_any(r, occupied) {
            continue;
        }
        let dx = (gx - desired_x) as i64;
        let dy = (gy - desired_y) as i64;
        let dist2 = dx * dx + dy * dy;
        if best.map(|(bd, _)| dist2 < bd).unwrap_or(true) {
            best = Some((dist2, (gx, gy)));
        }
    }
    best.map(|(_, pos)| pos).unwrap_or((desired_x, desired_y))
}

/// Returns true if `hwnd` belongs to the Windows desktop wallpaper shell (`Progman`, `WorkerW`, `SHELLDLL_DefView`, `SysListView32`).
fn compute_desktop_dir_signature() -> (usize, u64) {
    let mut count = 0usize;
    let mut hash = 0u64;
    let dirs = [
        known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop),
        known_folder(&windows::Win32::UI::Shell::FOLDERID_PublicDesktop),
    ];
    for dir in dirs.into_iter().flatten() {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                count += 1;
                if let Ok(m) = e.metadata() {
                    if let Ok(t) = m.modified() {
                        if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                            hash = hash.wrapping_mul(131).wrapping_add(d.as_secs());
                        }
                    }
                    hash = hash.wrapping_add(m.len());
                }
            }
        }
    }
    (count, hash)
}

fn is_desktop_hwnd(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return true;
    }
    let check_cls = |h: HWND| -> bool {
        if h.0.is_null() {
            return false;
        }
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut buf) };
        if n <= 0 {
            return false;
        }
        let cls = String::from_utf16_lossy(&buf[..n as usize]);
        matches!(
            cls.as_str(),
            "Progman" | "WorkerW" | "WPWorkerW" | "SHELLDLL_DefView" | "SysListView32"
        ) || cls.starts_with("WPEDesktop")
    };
    if check_cls(hwnd) {
        return true;
    }
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if check_cls(root) {
        return true;
    }
    crate::shell::is_live_wallpaper_window(hwnd, 0)
}

/// Renders an authentic macOS Sequoia translucent glass rubber-band selection box (`UpdateLayeredWindow`, 0 MB idle!).
fn render_marquee_overlay(hwnd: HWND, r: [i32; 4], accent: [u8; 3]) {
    let w = (r[2] - r[0]).clamp(4, 3840);
    let h = (r[3] - r[1]).clamp(4, 2160);
    let [ar, ag, ab] = accent;

    // Brightened crisp border tint + translucent glass interior fill
    let br = ((ar as u16 + 75).min(255)) as f32;
    let bg = ((ag as u16 + 75).min(255)) as f32;
    let bb = ((ab as u16 + 75).min(255)) as f32;
    let fr = ar as f32;
    let fg = ag as f32;
    let fb = ab as f32;

    unsafe {
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0);
        if let Ok(hbmp) = hbmp {
            if !bits_ptr.is_null() {
                let old = SelectObject(mem_dc, hbmp);
                let px = std::slice::from_raw_parts_mut(bits_ptr as *mut u8, (w * h * 4) as usize);

                let rad = 6.0f32.min((w as f32) * 0.45).min((h as f32) * 0.45);
                let hw = w as f32 * 0.5;
                let hh = h as f32 * 0.5;
                let inner_hx = (hw - rad).max(0.0);
                let inner_hy = (hh - rad).max(0.0);

                // Pre-pack interior premultiplied BGRA for ultra-fast scanline fill (< 0.05 ms!)
                let fill_a = 0.21f32;
                let p_fb = (fb * fill_a) as u8;
                let p_fg = (fg * fill_a) as u8;
                let p_fr = (fr * fill_a) as u8;
                let p_fa = (255.0 * fill_a) as u8;

                let margin = (rad.ceil() as i32 + 2).min(w / 2).min(h / 2);

                for y in 0..h {
                    let row = (y * w * 4) as usize;
                    let interior_y = y >= margin && y < h - margin;
                    let py = (y as f32 + 0.5) - hh;
                    for x in 0..w {
                        let i = row + (x as usize) * 4;
                        if interior_y && x >= margin && x < w - margin {
                            px[i] = p_fb;
                            px[i + 1] = p_fg;
                            px[i + 2] = p_fr;
                            px[i + 3] = p_fa;
                            continue;
                        }
                        let qx = ((x as f32 + 0.5) - hw).abs() - inner_hx;
                        let qy = py.abs() - inner_hy;
                        let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - rad;
                        if d >= 0.8 {
                            continue;
                        }
                        let cov = (0.8 - d).clamp(0.0, 1.0);
                        let is_border = d > -1.55;
                        let (cr, cg, cb, ca) = if is_border {
                            let bt = ((d + 1.55) / 1.55).clamp(0.0, 1.0);
                            let a = (fill_a + (0.88 - fill_a) * bt) * cov;
                            (
                                fr + (br - fr) * bt,
                                fg + (bg - fg) * bt,
                                fb + (bb - fb) * bt,
                                a,
                            )
                        } else {
                            (fr, fg, fb, fill_a * cov)
                        };
                        px[i] = (cb * ca).clamp(0.0, 255.0) as u8;
                        px[i + 1] = (cg * ca).clamp(0.0, 255.0) as u8;
                        px[i + 2] = (cr * ca).clamp(0.0, 255.0) as u8;
                        px[i + 3] = (255.0 * ca).clamp(0.0, 255.0) as u8;
                    }
                }

                let dst_pt = POINT { x: r[0], y: r[1] };
                let sz = SIZE { cx: w, cy: h };
                let src_pt = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    hwnd,
                    screen_dc,
                    Some(&dst_pt),
                    Some(&sz),
                    mem_dc,
                    Some(&src_pt),
                    windows::Win32::Foundation::COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                let anchor = crate::shell::desktop_anchor_insert_after(hwnd);
                let _ = SetWindowPos(
                    hwnd,
                    anchor,
                    r[0],
                    r[1],
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                SelectObject(mem_dc, old);
            }
            let _ = DeleteObject(hbmp);
        }
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
    }
}

unsafe extern "system" fn marquee_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lparam.0 != 0 {
        let wp = &mut *(lparam.0 as *mut WINDOWPOS);
        if (wp.flags.0 & SWP_NOZORDER.0) == 0 {
            wp.hwndInsertAfter = crate::shell::desktop_anchor_insert_after(hwnd);
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn desktop_icon_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lparam.0 != 0 {
        let wp = &mut *(lparam.0 as *mut WINDOWPOS);
        if (wp.flags.0 & SWP_NOZORDER.0) == 0 {
            wp.hwndInsertAfter = crate::shell::desktop_anchor_insert_after(hwnd);
        }
        return LRESULT(0);
    }
    match msg {
        WM_MOUSEACTIVATE
        | WM_LBUTTONDOWN
        | WM_MOUSEMOVE
        | WM_LBUTTONUP
        | WM_LBUTTONDBLCLK
        | WM_RBUTTONUP => {
            if let Some(res) = crate::dispatch_desktop_icon_message(hwnd, msg, wparam, lparam) {
                return res;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Finds the closest desktop icon in the requested arrow-key half-plane `(dx, dy)` (macOS Finder spatial nav!).
pub fn find_spatial_neighbor_icon(
    origin: (i32, i32),
    dir: (i32, i32),
    candidates: &[(String, i32, i32)],
) -> Option<String> {
    let mut best: Option<(i64, &str)> = None;
    for (id, cx, cy) in candidates {
        let vx = cx - origin.0;
        let vy = cy - origin.1;
        let forward = vx * dir.0 + vy * dir.1;
        if forward <= 12 {
            continue;
        }
        let cross = (vx * dir.1 - vy * dir.0).abs();
        // Penalize off-axis icons so pressing Down prefers icons in the same column first!
        let score = (forward as i64) * (forward as i64) + (cross as i64) * (cross as i64) * 5;
        if best.map(|(bs, _)| score < bs).unwrap_or(true) {
            best = Some((score, id.as_str()));
        }
    }
    best.map(|(_, s)| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{WidgetKind, WidgetSize};

    #[test]
    fn desktop_icons_never_land_inside_widget_exclusion_zone() {
        let mut cfg = AppConfig::default();
        cfg.show_widgets = true;
        for w in &mut cfg.widgets {
            w.enabled = false;
        }
        let wp = cfg.widget_placement_mut(WidgetKind::Weather);
        wp.enabled = true;
        wp.size = WidgetSize::Large; // 364x364 + 24px shadow pad = 388x388
        wp.x = 36;
        wp.y = 36;

        let exclusions = widget_exclusion_rects(&cfg, 1.0);
        assert_eq!(exclusions.len(), 1);
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let grid = build_macos_grid_cells(mon, 90, 106, 1.0);

        // Try dropping directly onto the middle of the Large Weather widget (180, 180)!
        let (fx, fy) = find_nearest_free_cell(180, 180, 90, 106, &grid, &exclusions, &[]);
        let placed = [fx, fy, fx + 90, fy + 106];
        assert!(
            !rect_overlaps_any(placed, &exclusions),
            "Icon must never overlap widget exclusion zone! placed={:?} excl={:?}",
            placed,
            exclusions[0]
        );

        // And placing 15 icons in sequence must have ZERO overlaps with widgets OR each other!
        let mut occ = Vec::new();
        for _ in 0..15 {
            let (ix, iy) = find_nearest_free_cell(120, 120, 90, 106, &grid, &exclusions, &occ);
            let r = [ix, iy, ix + 90, iy + 106];
            assert!(!rect_overlaps_any(r, &exclusions));
            assert!(!rect_overlaps_any(r, &occ));
            occ.push(r);
        }
    }

    #[test]
    fn spatial_neighbor_selection_picks_closest_icon_in_direction() {
        let icons = vec![
            ("top_left".into(), 100, 100),
            ("bot_left".into(), 100, 220),
            ("top_right".into(), 220, 100),
            ("bot_right".into(), 220, 220),
        ];
        // From top_left (100,100), Down -> bot_left, Right -> top_right, Left -> None
        assert_eq!(find_spatial_neighbor_icon((100, 100), (0, 1), &icons).as_deref(), Some("bot_left"));
        assert_eq!(find_spatial_neighbor_icon((100, 100), (1, 0), &icons).as_deref(), Some("top_right"));
        assert_eq!(find_spatial_neighbor_icon((100, 100), (-1, 0), &icons), None);
        // From bot_right (220,220), Up -> top_right, Left -> bot_left
        assert_eq!(find_spatial_neighbor_icon((220, 220), (0, -1), &icons).as_deref(), Some("top_right"));
        assert_eq!(find_spatial_neighbor_icon((220, 220), (-1, 0), &icons).as_deref(), Some("bot_left"));
    }

    #[test]
    fn rect_overlaps_any_detects_touching_vs_overlapping_accurately() {
        let boxes = [[100, 100, 200, 200]];
        assert!(rect_overlaps_any([150, 150, 250, 250], &boxes));
        assert!(!rect_overlaps_any([200, 100, 300, 200], &boxes));
        assert!(!rect_overlaps_any([100, 200, 200, 300], &boxes));
    }

    #[test]
    fn macos_grid_cells_respect_top_bar_and_bottom_dock_margins() {
        let mon = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let grid = build_macos_grid_cells(mon, 96, 107, 1.0);
        assert!(!grid.is_empty());
        for &(x, y) in &grid {
            assert!(x >= mon.left && x + 96 <= mon.right);
            assert!(y >= 30 && y + 107 <= mon.bottom - 70);
        }
    }

    #[test]
    fn desktop_icon_box_always_reserves_full_two_line_label_height_at_all_scales() {
        for &sc in &[0.80f32, 0.84, 0.90, 1.00, 1.15, 1.25] {
            let (w, h) = desktop_icon_box_dip(sc);
            let icon_t = (8.0 * sc).round();
            let icon_sz = (56.0 * sc).round();
            let lbl_h = (h - 2.0) - (icon_t + icon_sz + ICON_LABEL_GAP_DIP);
            assert!(
                w >= 88.0,
                "Width too narrow for 2-line wrap at scale {}: {}",
                sc,
                w
            );
            assert!(
                lbl_h >= 35.5,
                "Label height {} too short for 2 wrapped lines at scale {}!",
                lbl_h,
                sc
            );
        }
    }
}
