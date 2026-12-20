use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_CENTER;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetCursorPos, LoadCursorW, RegisterClassExW, SetForegroundWindow, SetWindowPos, ShowWindow,
    TrackPopupMenu, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, HWND_BOTTOM, IDC_ARROW, MA_NOACTIVATE,
    MF_SEPARATOR, MF_STRING, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SW_SHOWNOACTIVATE, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN, WINDOWPOS, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_RBUTTONUP,
    WM_WINDOWPOSCHANGING, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::config::{tr, AppConfig, IconTint};
use crate::gfx::{
    build_macos_folder_icon, build_macos_trash_icon, draw_fallback_app_icon, draw_fast_bitmap,
    draw_soft_shadow, draw_text_aligned, extract_app_icon_with_index, rgba, solid_brush,
    weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::shared::AppAction;
use crate::shell::{
    anchor_widget_above_desktop, delete_path_to_recycle_bin, get_dpi_scale,
    get_primary_monitor_rect, launch_path, open_file_location, query_recycle_bin_items,
    resolve_lnk, resolve_url_shortcut,
};

const DESKTOP_ICON_CLASS: &str = "AetherDesktopIconWnd";
const ICON_WIN_W_DIP: f32 = 90.0;
const ICON_WIN_H_DIP: f32 = 106.0;
const WIDGET_SHADOW_PAD_DIP: f32 = 12.0;
const WIDGET_CLEARANCE_PX: i32 = 14;
const TRASH_ID: &str = "__trash__";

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
    dirty: bool,
}

pub struct DesktopIconManager {
    class_registered: bool,
    icons: HashMap<String, SingleDesktopIcon>,
    order: Vec<String>,
    hwnd_to_id: HashMap<isize, String>,
    selected_id: Option<String>,
    last_scan: Instant,
    last_trash_has_items: bool,
    last_tint: IconTint,
    last_accent: [u8; 3],
    last_macos_flag: bool,
}

impl DesktopIconManager {
    pub fn new() -> Self {
        Self {
            class_registered: false,
            icons: HashMap::new(),
            order: Vec::new(),
            hwnd_to_id: HashMap::new(),
            selected_id: None,
            last_scan: Instant::now() - Duration::from_secs(10),
            last_trash_has_items: false,
            last_tint: IconTint::Original,
            last_accent: [0, 0, 0],
            last_macos_flag: true,
        }
    }

    pub fn active_count(&self) -> usize {
        self.icons.len()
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
        for (_, ic) in self.icons.drain() {
            unsafe {
                let _ = DestroyWindow(ic.hwnd);
            }
        }
        self.order.clear();
        self.hwnd_to_id.clear();
        self.selected_id = None;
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
        let style_changed = self.last_tint != cfg.icon_tint
            || self.last_accent != cfg.wallpaper_accent_rgb
            || self.last_macos_flag != cfg.macos_app_icons;
        let trash_changed = trash_has_items != self.last_trash_has_items;
        self.last_tint = cfg.icon_tint;
        self.last_accent = cfg.wallpaper_accent_rgb;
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
        let w_px = (ICON_WIN_W_DIP * dpi).round() as i32;
        let h_px = (ICON_WIN_H_DIP * dpi).round() as i32;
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

    pub fn tick_and_render(&mut self, gfx: &mut GfxContext, cfg: &mut AppConfig) {
        if cfg.hide_desktop_icons || !cfg.macos_desktop_icons {
            return;
        }
        let now = Instant::now();
        let any_dragging = self.icons.values().any(|ic| ic.dragging);
        if !any_dragging && now.duration_since(self.last_scan) >= Duration::from_secs(3) {
            self.sync_with_config(gfx, cfg);
        }

        // Lightweight hover check so macOS hover frosted backdrop lights up crisply!
        let mut cursor = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cursor);
        }
        for ic in self.icons.values_mut() {
            let inside = !ic.dragging
                && cursor.x >= ic.x_px
                && cursor.x <= ic.x_px + ic.w_px
                && cursor.y >= ic.y_px
                && cursor.y <= ic.y_px + ic.h_px;
            if inside != ic.hovered {
                ic.hovered = inside;
                ic.dirty = true;
            }
        }

        let sel_id = self.selected_id.clone();
        let accent = cfg.accent_rgb();
        for ic in self.icons.values_mut() {
            if !ic.dirty {
                continue;
            }
            ic.dirty = false;
            let selected = sel_id.as_deref() == Some(ic.info.id.as_str());
            render_single_icon(gfx, ic, selected, accent);
        }
    }

    pub fn handle_message(
        &mut self,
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
                // Select this icon and clear selection on previous icon
                if self.selected_id.as_deref() != Some(id.as_str()) {
                    if let Some(prev) = self.selected_id.take() {
                        if let Some(pic) = self.icons.get_mut(&prev) {
                            pic.dirty = true;
                        }
                    }
                    self.selected_id = Some(id.clone());
                }
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                    SetCapture(hwnd);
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
                    let (nx, ny, w_px, h_px, dpi) = {
                        let ic = &self.icons[&id];
                        let mon = get_primary_monitor_rect();
                        let x = (pt.x - ic.drag_offset_x)
                            .clamp(mon.left + 8, (mon.right - ic.w_px - 8).max(mon.left + 8));
                        let y = (pt.y - ic.drag_offset_y)
                            .clamp(mon.top + 40, (mon.bottom - ic.h_px - 16).max(mon.top + 40));
                        (x, y, ic.w_px, ic.h_px, ic.dpi_scale)
                    };
                    let exclusions = widget_exclusion_rects(cfg, dpi);
                    let blocked = rect_overlaps_any([nx, ny, nx + w_px, ny + h_px], &exclusions);
                    if let Some(ic) = self.icons.get_mut(&id) {
                        if (nx - ic.drag_origin_x).abs() > 4 || (ny - ic.drag_origin_y).abs() > 4 {
                            ic.drag_moved = true;
                        }
                        if ic.blocked_by_widget != blocked {
                            ic.blocked_by_widget = blocked;
                            ic.dirty = true;
                        }
                        move_icon_window(ic, nx, ny);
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
                if let Some((moved, was_blocked, (cx, cy, w_px, h_px, dpi))) = drag_info {
                    if moved {
                        let mon = get_primary_monitor_rect();
                        let exclusions = widget_exclusion_rects(cfg, dpi);
                        let grid = build_macos_grid_cells(mon, w_px, h_px, dpi);
                        let occupied: Vec<[i32; 4]> = self
                            .icons
                            .iter()
                            .filter(|(oid, _)| oid.as_str() != id.as_str())
                            .map(|(_, o)| [o.x_px, o.y_px, o.x_px + o.w_px, o.y_px + o.h_px])
                            .collect();
                        let (fx, fy) =
                            find_nearest_free_cell(cx, cy, w_px, h_px, &grid, &exclusions, &occupied);
                        if let Some(ic) = self.icons.get_mut(&id) {
                            move_icon_window(ic, fx, fy);
                        }
                        cfg.desktop_icon_positions.insert(id.clone(), [fx, fy]);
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
                return Some(LRESULT(0));
            }
            WM_LBUTTONDBLCLK => {
                if let Some(ic) = self.icons.get(&id) {
                    if ic.info.is_trash {
                        actions.push(AppAction::OpenTrash);
                    } else {
                        launch_path(&ic.info.launch_path, &ic.info.launch_args);
                    }
                }
                return Some(LRESULT(0));
            }
            WM_RBUTTONUP => {
                self.show_context_menu(hwnd, &id, cfg, actions);
                return Some(LRESULT(0));
            }
            _ => {}
        }
        None
    }

    fn show_context_menu(
        &mut self,
        hwnd: HWND,
        id: &str,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        let Some(info) = self.icons.get(id).map(|ic| ic.info.clone()) else {
            return;
        };
        let lang = cfg.language;
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let m_open = wide(tr(lang, "Abrir", "Open"));
            let m_reveal = wide(tr(lang, "Mostrar ubicación del archivo", "Reveal in Explorer"));
            let m_pin = wide(tr(lang, "Anclar al Fluid Dock", "Pin to Fluid Dock"));
            let m_arrange = wide(tr(lang, "Ordenar iconos (estilo macOS)", "Auto-Arrange Icons (macOS)"));
            let m_empty = wide(tr(lang, "Vaciar Papelera de reciclaje", "Empty Recycle Bin"));
            let m_del = wide(tr(lang, "Enviar a la Papelera", "Move to Recycle Bin"));

            let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(m_open.as_ptr()));
            if !info.is_trash {
                let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(m_reveal.as_ptr()));
                let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(m_pin.as_ptr()));
            } else {
                let _ = AppendMenuW(menu, MF_STRING, 5, PCWSTR(m_empty.as_ptr()));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, 4, PCWSTR(m_arrange.as_ptr()));
            if info.is_user_deletable && !info.is_trash {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let _ = AppendMenuW(menu, MF_STRING, 6, PCWSTR(m_del.as_ptr()));
            }

            let _ = SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
            anchor_widget_above_desktop(hwnd);

            match cmd.0 {
                1 => {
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
                5 => actions.push(AppAction::EmptyTrash),
                6 => {
                    if delete_path_to_recycle_bin(&info.file_path) {
                        actions.push(AppAction::SyncDesktopIcons);
                    }
                }
                _ => {}
            }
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
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            x_px,
            y_px,
            ICON_WIN_W_DIP as i32,
            ICON_WIN_H_DIP as i32,
            None,
            None,
            hinst,
            None,
        )?;
        let dpi = get_dpi_scale(hwnd);
        let w_px = (ICON_WIN_W_DIP * dpi).round() as i32;
        let h_px = (ICON_WIN_H_DIP * dpi).round() as i32;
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
    let tint_rgb = cfg.icon_tint.tint_rgb(cfg.wallpaper_accent_rgb);
    if info.is_trash {
        return build_macos_trash_icon(gfx, d2d, trash_has_items, tint_rgb);
    }
    if info.is_dir {
        return build_macos_folder_icon(gfx, d2d, tint_rgb);
    }
    extract_app_icon_with_index(
        gfx,
        d2d,
        &info.icon_path,
        info.icon_index,
        cfg.icon_tint,
        cfg.wallpaper_accent_rgb,
        cfg.macos_app_icons,
    )
    .or_else(|| {
        extract_app_icon_with_index(
            gfx,
            d2d,
            &info.file_path,
            0,
            cfg.icon_tint,
            cfg.wallpaper_accent_rgb,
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
    ic.surface.begin_draw();
    let d2d = ic.surface.d2d.clone();
    let [ar, ag, ab] = accent;

    let icon_sz = 56.0f32;
    let icon_l = (ICON_WIN_W_DIP - icon_sz) * 0.5;
    let icon_t = 9.0f32;
    let icon_r = D2D_RECT_F {
        left: icon_l,
        top: icon_t,
        right: icon_l + icon_sz,
        bottom: icon_t + icon_sz,
    };
    let icon_rad = icon_sz * 0.23;

    // Selection / Hover / Blocked-by-widget macOS glass highlight around icon
    let tile_box = D2D_RECT_F {
        left: icon_r.left - 6.0,
        top: icon_r.top - 5.0,
        right: icon_r.right + 6.0,
        bottom: icon_r.bottom + 5.0,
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
        if let Some(bd) = solid_brush(&d2d, rgba(255, 255, 255, 0.36)) {
            unsafe { d2d.DrawRoundedRectangle(&rr, &bd, 1.1, None); }
        }
    } else if ic.hovered {
        let rr = D2D1_ROUNDED_RECT { rect: tile_box, radiusX: 14.0, radiusY: 14.0 };
        if let Some(bg) = solid_brush(&d2d, rgba(255, 255, 255, 0.09)) {
            unsafe { d2d.FillRoundedRectangle(&rr, &bg); }
        }
    }

    // Crisp macOS drop shadow + pre-framed 256px Retina macOS squircle icon!
    draw_soft_shadow(
        &d2d,
        icon_r,
        icon_rad,
        if ic.hovered || ic.dragging { 7.0 } else { 5.0 },
        3.0,
        if ic.hovered || ic.dragging { 0.48 } else { 0.38 },
    );
    if let Some(bmp) = &ic.bmp {
        draw_fast_bitmap(&d2d, bmp, icon_r, if ic.blocked_by_widget { 0.62 } else { 1.0 });
    } else {
        draw_fallback_app_icon(gfx, &d2d, icon_r, icon_rad, &ic.info.label, rgba(ar, ag, ab, 0.95));
    }

    // Crisp macOS Sequoia desktop label (2-line wrap + readable dark drop shadow or blue selection pill!)
    let lbl_r = D2D_RECT_F {
        left: 3.0,
        top: icon_r.bottom + 6.0,
        right: ICON_WIN_W_DIP - 3.0,
        bottom: ICON_WIN_H_DIP - 3.0,
    };
    if selected && !ic.blocked_by_widget {
        let pill = D2D_RECT_F {
            left: 5.0,
            top: lbl_r.top - 1.0,
            right: ICON_WIN_W_DIP - 5.0,
            bottom: (lbl_r.top + 30.0).min(ICON_WIN_H_DIP - 2.0),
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
        // Subtle macOS legibility shadow behind white desktop text over any bright wallpaper
        let sh_r = D2D_RECT_F {
            left: lbl_r.left,
            top: lbl_r.top + 1.0,
            right: lbl_r.right,
            bottom: lbl_r.bottom + 1.0,
        };
        draw_text_aligned(
            gfx,
            &d2d,
            &ic.info.label,
            sh_r,
            11.0,
            weight_semibold(),
            rgba(0, 0, 0, 0.78),
            DWRITE_TEXT_ALIGNMENT_CENTER,
            false,
            true,
        );
    }

    draw_text_aligned(
        gfx,
        &d2d,
        &ic.info.label,
        lbl_r,
        11.0,
        weight_semibold(),
        rgba(255, 255, 255, 0.98),
        DWRITE_TEXT_ALIGNMENT_CENTER,
        false,
        true,
    );

    ic.surface.end_draw_and_present(gfx);
}

/// Scans `%USERPROFILE%\Desktop` & `C:\Users\Public\Desktop` + Recycle Bin without duplicating items.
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
    if let Ok(profile) = std::env::var("USERPROFILE") {
        dirs.push((Path::new(&profile).join("Desktop"), true));
    }
    if let Ok(pub_dir) = std::env::var("PUBLIC") {
        dirs.push((Path::new(&pub_dir).join("Desktop"), false));
    } else {
        dirs.push((Path::new(r"C:\Users\Public\Desktop").to_path_buf(), false));
    }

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

    raw_entries.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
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
    let step_x = (96.0 * dpi_scale).round() as i32;
    let step_y = (110.0 * dpi_scale).round() as i32;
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

unsafe extern "system" fn desktop_icon_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lparam.0 != 0 {
        let wp = &mut *(lparam.0 as *mut WINDOWPOS);
        if (wp.flags.0 & SWP_NOZORDER.0) == 0 {
            wp.hwndInsertAfter = HWND_BOTTOM;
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
}
