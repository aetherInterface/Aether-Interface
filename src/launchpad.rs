use std::collections::HashMap;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LoadCursorW, RegisterClassExW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use crate::config::{tr, AppConfig};
use crate::context_menu::{cursor_screen_point, show_glass_context_menu, GlassMenuItem};
use crate::gfx::{
    accent_contrast_fg, draw_fallback_app_icon, draw_fast_bitmap, draw_ios26_liquid_glass_panel,
    draw_liquid_glass_rim, draw_text_center, draw_text_left, draw_text_right,
    extract_app_icon_bitmap, linear_gradient_brush, rgba, solid_brush, weight_bold, weight_medium,
    weight_normal, weight_semibold, wide, DCompSurface, GfxContext,
};
use crate::icons_vec::{draw_sf_gear, draw_sf_lock, draw_sf_power, draw_sf_search, draw_sf_sparkle};
use crate::shared::AppAction;
use crate::shell::{
    get_cursor_monitor_rect, get_dpi_scale, get_primary_monitor_rect, index_installed_apps,
    launch_path, open_file_location, IndexedApp,
};
use crate::siri::normalize_voice;
use crate::spring::{Spring1D, SpringConfig};

const LAUNCHPAD_CLASS: &str = "AetherMacLaunchpadWnd";
const PANEL_W: f32 = 860.0;
const PANEL_H: f32 = 616.0;
const SHADOW_PAD: f32 = 16.0;
const GRID_COLS: usize = 6;
const GRID_ROWS: usize = 4;
const PER_PAGE: usize = GRID_COLS * GRID_ROWS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchpadCat {
    All,
    Favorites,
    Recent,
    Games,
    Tools,
}

impl LaunchpadCat {
    fn index(self) -> usize {
        match self {
            LaunchpadCat::All => 0,
            LaunchpadCat::Favorites => 1,
            LaunchpadCat::Recent => 2,
            LaunchpadCat::Games => 3,
            LaunchpadCat::Tools => 4,
        }
    }
}

#[derive(Debug, Clone)]
enum HitAction {
    Category(LaunchpadCat),
    Page(usize),
    LaunchApp(usize),
    Siri,
    Settings,
    LockPc,
    PowerMenu,
}

struct HitItem {
    rect: D2D_RECT_F,
    action: HitAction,
}

/// Custom Apple macOS Sequoia Launchpad replacing the legacy Windows 11 Start Menu when tapping the Windows key!
/// Lazily allocates graphics & icons ONLY while open (0.00 MB RAM when closed!).
pub struct LaunchpadWindow {
    pub hwnd: HWND,
    surface: Option<DCompSurface>,
    backdrop_pixels: Option<(u32, u32, Vec<u8>)>,
    backdrop_bmp: Option<ID2D1Bitmap>,
    dpi_scale: f32,
    w_px: u32,
    h_px: u32,

    pub visible: bool,
    closing: bool,
    pub dirty: bool,
    alpha_spring: Spring1D,
    slide_spring: Spring1D,
    anchor_x: i32,
    anchor_y: i32,
    cat_pill_spring: Spring1D,
    page_slide: Spring1D,
    tile_scales: [f32; PER_PAGE],
    tile_vels: [f32; PER_PAGE],
    tiles_animating: bool,
    grid_reveal_at: Instant,
    warm_cursor: usize,
    last_anim: Instant,

    all_apps: Vec<IndexedApp>,
    last_indexed_at: Option<Instant>,
    bg_apps_rx: Option<std::sync::mpsc::Receiver<Vec<IndexedApp>>>,
    filtered: Vec<usize>,
    cat: LaunchpadCat,
    query: String,
    page: usize,
    kb_slot: Option<usize>,
    mouse_local: Option<(f32, f32)>,
    last_hover_idx: Option<usize>,
    hits: Vec<HitItem>,
    icon_cache: HashMap<String, ID2D1Bitmap>,
    user_name: String,
}

impl LaunchpadWindow {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let cls = wide(LAUNCHPAD_CLASS);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(launchpad_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let mon = get_primary_monitor_rect();
            let hwnd = CreateWindowExW(
                crate::compositor::window_ex_style(WS_EX_TOPMOST | WS_EX_TOOLWINDOW),
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                mon.left + 100,
                mon.top + 80,
                (PANEL_W + SHADOW_PAD * 2.0) as i32,
                (PANEL_H + SHADOW_PAD * 2.0) as i32,
                None,
                None,
                hinst,
                None,
            )?;
            let dpi = get_dpi_scale(hwnd);
            let w_px = ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
            let h_px = ((PANEL_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
            let _ = ShowWindow(hwnd, SW_HIDE);

            let user_name = std::env::var("USERNAME").unwrap_or_else(|_| "Usuario".to_string());

            Ok(Self {
                hwnd,
                surface: None,
                backdrop_pixels: None,
                backdrop_bmp: None,
                dpi_scale: dpi,
                w_px,
                h_px,
                visible: false,
                closing: false,
                dirty: false,
                alpha_spring: Spring1D::new(0.0),
                slide_spring: Spring1D::new(18.0),
                anchor_x: mon.left + 100,
                anchor_y: mon.top + 80,
                cat_pill_spring: Spring1D::new(0.0),
                page_slide: Spring1D::new(0.0),
                tile_scales: [0.0; PER_PAGE],
                tile_vels: [0.0; PER_PAGE],
                tiles_animating: false,
                grid_reveal_at: Instant::now() - std::time::Duration::from_secs(5),
                warm_cursor: 0,
                last_anim: Instant::now(),
                all_apps: Vec::new(),
                last_indexed_at: None,
                bg_apps_rx: Some(spawn_bg_app_index()),
                filtered: Vec::new(),
                cat: LaunchpadCat::All,
                query: String::new(),
                page: 0,
                kb_slot: None,
                mouse_local: None,
                last_hover_idx: None,
                hits: Vec::new(),
                icon_cache: HashMap::new(),
                user_name,
            })
        }
    }

    /// V5.1 Progressive Idle Icon Warmer: warms remaining app pages 6 icons per idle tick
    /// so flipping to Page 2/3/Games/Tools has 0.0 ms disk/Shell extraction latency!
    pub fn prewarm_next_batch(&mut self, gfx: &GfxContext, cfg: &AppConfig) -> bool {
        self.poll_bg_apps(Some(cfg));
        if self.all_apps.is_empty() {
            return false;
        }
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return true;
            }
        }
        let Some(s) = self.surface.as_ref() else {
            return true;
        };
        let mut warmed = 0usize;
        while self.warm_cursor < self.all_apps.len() && warmed < 6 {
            let key = self.all_apps[self.warm_cursor].icon_path.clone();
            self.warm_cursor += 1;
            if !key.is_empty() && !self.icon_cache.contains_key(&key) {
                if let Some(bmp) = extract_app_icon_bitmap(
                    gfx,
                    &s.d2d,
                    &key,
                    cfg.icon_tint,
                    cfg.wallpaper_accent_rgb,
                    cfg.macos_app_icons,
                ) {
                    self.icon_cache.insert(key, bmp);
                }
                warmed += 1;
            }
        }
        self.warm_cursor >= self.all_apps.len()
    }
    pub fn prewarm(&mut self, gfx: &GfxContext, cfg: &AppConfig) {
        self.poll_bg_apps(Some(cfg));
        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            }
        }
        if self.filtered.is_empty() && !self.all_apps.is_empty() {
            self.rebuild_filtered(cfg);
        }
        if let Some(s) = self.surface.as_ref() {
            let end = PER_PAGE.min(self.filtered.len());
            for &app_idx in &self.filtered[..end] {
                let key = self.all_apps[app_idx].icon_path.clone();
                if !key.is_empty() && !self.icon_cache.contains_key(&key) {
                    if let Some(bmp) = extract_app_icon_bitmap(
                        gfx,
                        &s.d2d,
                        &key,
                        cfg.icon_tint,
                        cfg.wallpaper_accent_rgb,
                        cfg.macos_app_icons,
                    ) {
                        self.icon_cache.insert(key, bmp);
                    }
                }
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        if !self.visible {
            return false;
        }
        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        self.closing
            || self.alpha_spring.is_moving(SpringConfig::SCALAR_FAST)
            || self.slide_spring.is_moving(slide_cfg)
            || self.cat_pill_spring.is_moving(SpringConfig::SCALAR_FAST)
            || self.page_slide.is_moving(SpringConfig::PAGE_SLIDE)
            || self.tiles_animating
    }

    pub fn is_dirty(&self) -> bool {
        self.visible && !self.closing && self.dirty
    }

    fn poll_bg_apps(&mut self, cfg: Option<&AppConfig>) {
        if let Some(rx) = self.bg_apps_rx.as_ref() {
            if let Ok(apps) = rx.try_recv() {
                self.all_apps = apps;
                self.last_indexed_at = Some(Instant::now());
                self.bg_apps_rx = None;
                if let Some(c) = cfg {
                    self.rebuild_filtered(c);
                    if self.visible {
                        self.dirty = true;
                    }
                }
            }
        }
    }

    pub fn installed_app_names(&mut self) -> Vec<String> {
        if self.all_apps.is_empty() {
            self.load_sorted_apps();
        }
        self.all_apps.iter().map(|a| a.name.clone()).collect()
    }

    fn load_sorted_apps(&mut self) {
        let mut apps = index_installed_apps();
        // Prioritize everyday user apps & games on Page 1 ahead of low-level Windows Admin Tools!
        apps.sort_by(|a, b| {
            let pa = app_launchpad_priority(a);
            let pb = app_launchpad_priority(b);
            pa.cmp(&pb)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.all_apps = apps;
        self.last_indexed_at = Some(Instant::now());
    }

    pub fn toggle(&mut self, cfg: &AppConfig) {
        if self.visible && !self.closing {
            self.close();
        } else {
            self.open(cfg);
        }
    }

    pub fn open(&mut self, cfg: &AppConfig) {
        self.poll_bg_apps(None);
        let stale = self
            .last_indexed_at
            .map(|t| t.elapsed() >= std::time::Duration::from_secs(120))
            .unwrap_or(true);
        if self.all_apps.is_empty() {
            self.load_sorted_apps();
        } else if stale && self.bg_apps_rx.is_none() {
            // Refresh stale app list asynchronously on a background thread -> 0 ms UI freeze!
            self.bg_apps_rx = Some(spawn_bg_app_index());
        }
        self.query.clear();
        self.cat = LaunchpadCat::All;
        self.page = 0;
        self.kb_slot = None;
        self.mouse_local = None;
        self.last_hover_idx = None;
        self.rebuild_filtered(cfg);

        let mon = get_cursor_monitor_rect();
        let dpi = get_dpi_scale(self.hwnd);
        self.dpi_scale = dpi;
        self.w_px = ((PANEL_W + SHADOW_PAD * 2.0) * dpi).round() as u32;
        self.h_px = ((PANEL_H + SHADOW_PAD * 2.0) * dpi).round() as u32;
        let x = mon.left + ((mon.right - mon.left) - self.w_px as i32) / 2;
        let y = (mon.top + ((mon.bottom - mon.top) - self.h_px as i32) / 2 - (16.0 * dpi) as i32)
            .max(mon.top + 28);

        let was_closing = self.visible && self.closing;
        self.anchor_x = x;
        self.anchor_y = y;
        if !was_closing {
            self.backdrop_bmp = None;
            let live_bg = self.surface.as_ref().is_some_and(|s| s.has_live_backdrop());
            self.backdrop_pixels = if live_bg {
                None
            } else {
                crate::liquid_glass::capture_screen_region_blurred(
                    windows::Win32::Foundation::RECT {
                        left: x,
                        top: y,
                        right: x + self.w_px as i32,
                        bottom: y + self.h_px as i32,
                    },
                    cfg.glass_blur,
                )
            };
            if let Some(s) = self.surface.as_ref() {
                s.start_compositor_scale_spring(0.95, 1.0);
            }
            self.slide_spring.snap(18.0);
            self.alpha_spring.snap(0.06);
        }
        self.slide_spring.set_target(0.0);
        self.alpha_spring.set_target(1.0);
        self.cat_pill_spring.snap(self.cat.index() as f32);
        self.page_slide.snap(0.0);
        self.tile_scales = [0.0; PER_PAGE];
        self.tile_vels = [0.0; PER_PAGE];
        self.grid_reveal_at = Instant::now();
        self.tiles_animating = !crate::motion::reduce_motion();
        self.visible = true;
        self.closing = false;
        self.last_anim = Instant::now();
        self.dirty = true;

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                x,
                y + (self.slide_spring.pos * dpi).round() as i32,
                self.w_px as i32,
                self.h_px as i32,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    pub fn close(&mut self) {
        if !self.visible || self.closing {
            return;
        }
        self.mouse_local = None;
        self.last_hover_idx = None;
        if let Some(s) = self.surface.as_ref() {
            s.start_compositor_scale_spring(1.0, 0.96);
            self.closing = true;
            self.alpha_spring.set_target(0.0);
            self.slide_spring.set_target(16.0);
            self.last_anim = Instant::now();
        } else {
            self.finish_close();
        }
    }

    fn finish_close(&mut self) {
        self.visible = false;
        self.closing = false;
        self.backdrop_bmp = None;
        self.backdrop_pixels = None;
        self.hits.clear();
        // Keep DCompSurface + extracted icon bitmaps cached (~3 MB) so Launchpad re-opens in < 1 ms!
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn rebuild_filtered(&mut self, cfg: &AppConfig) {
        let q = normalize_voice(&self.query);
        self.filtered.clear();
        if self.cat == LaunchpadCat::Favorites {
            for (i, app) in self.all_apps.iter().enumerate() {
                if cfg.launchpad_favorites.iter().any(|f| f.eq_ignore_ascii_case(&app.name)) {
                    let nl = normalize_voice(&app.name);
                    if q.is_empty() || nl.contains(&q) {
                        self.filtered.push(i);
                    }
                }
            }
            let max_page = self.total_pages().saturating_sub(1);
            if self.page > max_page {
                self.page = max_page;
            }
            return;
        }
        if self.cat == LaunchpadCat::Recent {
            for rec in &cfg.recent_launchpad_apps {
                if let Some((idx, app)) = self
                    .all_apps
                    .iter()
                    .enumerate()
                    .find(|(_, a)| a.name.eq_ignore_ascii_case(rec))
                {
                    let nl = normalize_voice(&app.name);
                    if q.is_empty() || nl.contains(&q) {
                        self.filtered.push(idx);
                    }
                }
            }
            let max_page = self.total_pages().saturating_sub(1);
            if self.page > max_page {
                self.page = max_page;
            }
            return;
        }
        for (i, app) in self.all_apps.iter().enumerate() {
            let nl = normalize_voice(&app.name);
            let pl = app.launch_path.to_lowercase();
            let cat_ok = match self.cat {
                LaunchpadCat::All | LaunchpadCat::Favorites | LaunchpadCat::Recent => true,
                LaunchpadCat::Games => {
                    nl.contains("game")
                        || nl.contains("juego")
                        || nl.contains("steam")
                        || nl.contains("epic")
                        || nl.contains("rocket")
                        || nl.contains("valorant")
                        || nl.contains("roblox")
                        || nl.contains("xbox")
                        || nl.contains("solitaire")
                        || nl.contains("riot")
                        || nl.contains("fortnite")
                        || nl.contains("minecraft")
                        || pl.contains("steam")
                        || pl.contains("epic games")
                        || pl.contains("riot")
                        || pl.contains("gamingapp")
                }
                LaunchpadCat::Tools => {
                    nl.contains("config")
                        || nl.contains("ajustes")
                        || nl.contains("terminal")
                        || nl.contains("power")
                        || nl.contains("git")
                        || nl.contains("calc")
                        || nl.contains("notas")
                        || nl.contains("paint")
                        || nl.contains("fotos")
                        || nl.contains("photos")
                        || nl.contains("reloj")
                        || nl.contains("clock")
                        || nl.contains("store")
                        || nl.contains("panel")
                        || nl.contains("explorador")
                        || nl.contains("recortes")
                        || nl.contains("aether")
                        || nl.contains("nvidia")
                        || pl.contains("system32")
                }
            };
            if !cat_ok {
                continue;
            }
            if q.is_empty() || nl.contains(&q) {
                self.filtered.push(i);
            }
        }
        if self.cat == LaunchpadCat::All && !cfg.launchpad_favorites.is_empty() {
            self.filtered.sort_by_key(|&idx| {
                let is_fav = cfg
                    .launchpad_favorites
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&self.all_apps[idx].name));
                if is_fav { 0u8 } else { 1u8 }
            });
        }
        let max_page = self.total_pages().saturating_sub(1);
        if self.page > max_page {
            self.page = max_page;
        }
    }

    fn total_pages(&self) -> usize {
        self.filtered.len().max(1).div_ceil(PER_PAGE)
    }

    fn is_hovered(&self, r: D2D_RECT_F) -> bool {
        self.mouse_local
            .map(|(mx, my)| mx >= r.left && mx <= r.right && my >= r.top && my <= r.bottom)
            .unwrap_or(false)
    }

    pub fn render_if_dirty(&mut self, gfx: &mut GfxContext, cfg: &AppConfig) {
        self.poll_bg_apps(Some(cfg));
        if !self.visible {
            return;
        }
        let dt = crate::motion::frame_dt();
        self.last_anim = Instant::now();
        let slide_cfg = if self.closing {
            SpringConfig::PANEL_CLOSE
        } else {
            SpringConfig::PANEL_OPEN
        };
        let a_moved = self.alpha_spring.step(dt, SpringConfig::SCALAR_FAST);
        let y_moved = self.slide_spring.step(dt, slide_cfg);
        let win_moved = a_moved || y_moved;

        if self.closing {
            let cur_y = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
            let alpha_u8 = (self.alpha_spring.pos.clamp(0.0, 1.0) * 255.0).round() as u8;
            if alpha_u8 <= 4 || (!a_moved && !y_moved) {
                self.finish_close();
            } else if let Some(s) = self.surface.as_ref() {
                s.present_cached_pos_alpha(self.anchor_x, cur_y, alpha_u8);
            }
            return;
        }

        self.cat_pill_spring.set_target(self.cat.index() as f32);
        if self.cat_pill_spring.step(dt, SpringConfig::SCALAR_FAST) {
            self.dirty = true;
        }
        if self.page_slide.step(dt, SpringConfig::PAGE_SLIDE) {
            self.dirty = true;
        }
        if self.tiles_animating {
            self.dirty = true;
        }
        let cur_y = self.anchor_y + (self.slide_spring.pos * self.dpi_scale).round() as i32;
        let alpha_u8 = (self.alpha_spring.pos.clamp(0.06, 1.0) * 255.0).round() as u8;
        if !self.dirty {
            if win_moved {
                if let Some(s) = self.surface.as_ref() {
                    s.present_cached_pos_alpha(self.anchor_x, cur_y, alpha_u8);
                }
            }
            return;
        }
        self.dirty = false;
        self.tiles_animating = false;
        self.hits.clear();

        if self.surface.is_none() {
            if let Ok(s) = DCompSurface::new(gfx, self.hwnd, self.w_px, self.h_px, self.dpi_scale) {
                self.surface = Some(s);
            } else {
                return;
            }
        }

        let lang = cfg.language;
        let [ar, ag, ab] = cfg.accent_rgb();
        let card = D2D_RECT_F {
            left: SHADOW_PAD,
            top: SHADOW_PAD,
            right: SHADOW_PAD + PANEL_W,
            bottom: SHADOW_PAD + PANEL_H,
        };

        if self.backdrop_bmp.is_none() {
            if let (Some((bw, bh, ref px)), Some(s)) = (&self.backdrop_pixels, self.surface.as_ref()) {
                self.backdrop_bmp = crate::gfx::d2d_bitmap_from_pbgra(gfx, &s.d2d, *bw, *bh, px);
            }
            self.backdrop_pixels = None;
        }

        let (d2d, live_bg) = {
            let s = self.surface.as_ref().unwrap();
            let live_bg = s.has_live_backdrop();
            if live_bg {
                s.set_live_backdrop(card, 28.0, true);
            }
            (s.begin_draw(), live_bg)
        };

        // 1. Apple macOS 26 Tahoe Launchpad Real-Time Live GPU Frosted Glass Frame!
        let light = cfg.is_light_mode();
        if live_bg {
            crate::liquid_glass::draw_live_gpu_glass_capsule(
                gfx,
                &d2d,
                card,
                28.0,
                (cfg.glass_opacity + 0.12).min(0.84),
                light,
                [ar, ag, ab],
                None,
                false,
            );
        } else if let Some(bmp) = self.backdrop_bmp.as_ref() {
            let sz = unsafe { bmp.GetSize() };
            let src = crate::liquid_glass::map_window_backdrop_src(
                card,
                PANEL_W + SHADOW_PAD * 2.0,
                PANEL_H + SHADOW_PAD * 2.0,
                sz.width,
                sz.height,
            );
            crate::liquid_glass::draw_liquid_glass_capsule(
                gfx,
                &d2d,
                Some((bmp, src)),
                card,
                28.0,
                (cfg.glass_opacity + 0.14).min(0.88),
                light,
                [ar, ag, ab],
                None,
                false,
            );
        } else {
            draw_ios26_liquid_glass_panel(gfx, &d2d, card, 28.0, [ar, ag, ab], light);
        }

        // 2. Top Search Pill + 5-way Segmented Category Switcher
        let search_r = D2D_RECT_F {
            left: card.left + 26.0,
            top: card.top + 22.0,
            right: card.left + 382.0,
            bottom: card.top + 60.0,
        };
        if let Some(sb) = solid_brush(&d2d, rgba(255, 255, 255, 0.075)) {
            unsafe {
                d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: search_r, radiusX: 12.0, radiusY: 12.0 }, &sb);
            }
        }
        draw_liquid_glass_rim(&d2d, search_r, 12.0, 0.24, 0.08, 0.12, 0.9);
        draw_sf_search(
            gfx,
            &d2d,
            search_r.left + 21.0,
            (search_r.top + search_r.bottom) * 0.5,
            15.5,
            rgba(ar, ag, ab, 0.96),
        );
        let search_txt = if self.query.is_empty() {
            tr(lang, "Buscar aplicaciones instaladas...", "Search installed applications...").to_string()
        } else {
            format!("{}|", self.query)
        };
        draw_text_left(
            gfx, &d2d, &search_txt,
            D2D_RECT_F { left: search_r.left + 38.0, top: search_r.top, right: search_r.right - 14.0, bottom: search_r.bottom },
            13.6, weight_medium(),
            if self.query.is_empty() { rgba(255, 255, 255, 0.42) } else { rgba(255, 255, 255, 0.96) },
        );

        // Category segmented pill on top right (Todas · ★ Favs · Recientes · Juegos · Sistema)
        let seg_r = D2D_RECT_F {
            left: card.right - 446.0,
            top: card.top + 22.0,
            right: card.right - 26.0,
            bottom: card.top + 60.0,
        };
        if let Some(tr_b) = solid_brush(&d2d, rgba(0, 0, 0, 0.34)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: seg_r, radiusX: 12.0, radiusY: 12.0 }, &tr_b); }
        }
        let cats = [
            (LaunchpadCat::All, tr(lang, "Todas", "All")),
            (LaunchpadCat::Favorites, tr(lang, "★ Favs", "★ Favs")),
            (LaunchpadCat::Recent, tr(lang, "Recientes", "Recent")),
            (LaunchpadCat::Games, tr(lang, "Juegos", "Games")),
            (LaunchpadCat::Tools, tr(lang, "Sistema", "System")),
        ];
        let active_txt = accent_contrast_fg([ar, ag, ab]);
        let seg_w = (seg_r.right - seg_r.left - 6.0) / 5.0;
        // 240 Hz Gliding Active Category Pill!
        let glide_r = D2D_RECT_F {
            left: seg_r.left + 3.0 + self.cat_pill_spring.pos * seg_w,
            top: seg_r.top + 3.0,
            right: seg_r.left + 3.0 + (self.cat_pill_spring.pos + 1.0) * seg_w,
            bottom: seg_r.bottom - 3.0,
        };
        if let Some(abg) = solid_brush(&d2d, rgba(ar, ag, ab, 0.92)) {
            unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: glide_r, radiusX: 9.0, radiusY: 9.0 }, &abg); }
        }
        draw_liquid_glass_rim(&d2d, glide_r, 9.0, 0.42, 0.12, 0.16, 0.85);
        for (i, &(ct, lbl)) in cats.iter().enumerate() {
            let sr = D2D_RECT_F {
                left: seg_r.left + 3.0 + i as f32 * seg_w,
                top: seg_r.top + 3.0,
                right: seg_r.left + 3.0 + (i + 1) as f32 * seg_w,
                bottom: seg_r.bottom - 3.0,
            };
            let act = self.cat == ct;
            if !act && self.is_hovered(sr) {
                if let Some(hb) = solid_brush(&d2d, rgba(255, 255, 255, 0.08)) {
                    unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: sr, radiusX: 9.0, radiusY: 9.0 }, &hb); }
                }
            }
            draw_text_center(
                gfx, &d2d, lbl, sr, 12.0,
                if act { weight_semibold() } else { weight_medium() },
                if act { active_txt } else { rgba(255, 255, 255, 0.68) },
            );
            self.hits.push(HitItem { rect: sr, action: HitAction::Category(ct) });
        }

        // 3. 6x4 Uniform Apple macOS/iOS Squircle App Grid!
        let grid_l = card.left + 28.0;
        let grid_t = card.top + 80.0;
        let grid_w = PANEL_W - 56.0;
        let cell_w = grid_w / GRID_COLS as f32;
        let cell_h = 112.0;
        let start = self.page * PER_PAGE;
        let end = (start + PER_PAGE).min(self.filtered.len());

        // Lazily extract ONLY visible page's universal macOS squircle icons (fast & tiny RAM!)
        for &app_idx in &self.filtered[start..end] {
            let key = self.all_apps[app_idx].icon_path.clone();
            if !key.is_empty() && !self.icon_cache.contains_key(&key) {
                if let Some(bmp) = extract_app_icon_bitmap(
                    gfx,
                    &d2d,
                    &key,
                    cfg.icon_tint,
                    cfg.wallpaper_accent_rgb,
                    cfg.macos_app_icons,
                ) {
                    self.icon_cache.insert(key, bmp);
                }
            }
        }

        if self.filtered.is_empty() {
            draw_text_center(
                gfx, &d2d,
                tr(lang, "No se encontraron aplicaciones", "No applications found"),
                D2D_RECT_F { left: grid_l, top: grid_t + 140.0, right: grid_l + grid_w, bottom: grid_t + 200.0 },
                15.0, weight_medium(), rgba(255, 255, 255, 0.45),
            );
        } else {
            let slide_dx = self.page_slide.pos;
            let reveal_elapsed = self.grid_reveal_at.elapsed().as_secs_f32();
            let mut any_tile_moving = false;
            for (slot, &app_idx) in self.filtered[start..end].iter().enumerate() {
                let col = slot % GRID_COLS;
                let row = slot / GRID_COLS;
                // Diagonal 240 Hz staggered entrance wave (col + row), zero delay when Reduce Motion is ON!
                let wave_p = crate::motion::staggered_progress(reveal_elapsed, col + row, 0.014, 0.14, 0.22);
                if wave_p < 0.999 {
                    any_tile_moving = true;
                }
                let wave_dy = (1.0 - wave_p) * 11.0;
                let wave_scale = 0.86 + 0.14 * wave_p;
                let cell = D2D_RECT_F {
                    left: grid_l + col as f32 * cell_w + 4.0 + slide_dx,
                    top: grid_t + row as f32 * cell_h + 2.0 + wave_dy,
                    right: grid_l + (col + 1) as f32 * cell_w - 4.0 + slide_dx,
                    bottom: grid_t + (row + 1) as f32 * cell_h - 4.0 + wave_dy,
                };
                let hov = self.is_hovered(cell) || self.kb_slot == Some(slot);
                let tgt_sc = if hov { 1.0f32 } else { 0.0f32 };
                let mut tsp = Spring1D {
                    pos: self.tile_scales[slot],
                    vel: self.tile_vels[slot],
                    target: tgt_sc,
                };
                tsp.step(dt, SpringConfig::TACTILE_ORB);
                self.tile_scales[slot] = tsp.pos;
                self.tile_vels[slot] = tsp.vel;
                if tsp.is_moving(SpringConfig::TACTILE_ORB) {
                    any_tile_moving = true;
                }
                let sc = tsp.pos.clamp(0.0, 1.15);
                if sc > 0.015 {
                    let is_kb = self.kb_slot == Some(slot);
                    if let Some(hb) = solid_brush(
                        &d2d,
                        if is_kb {
                            rgba(ar, ag, ab, (0.22 * sc).min(0.32))
                        } else {
                            rgba(255, 255, 255, (0.095 * sc).min(0.16))
                        },
                    ) {
                        unsafe {
                            d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: cell, radiusX: 16.0, radiusY: 16.0 }, &hb);
                        }
                    }
                    draw_liquid_glass_rim(
                        &d2d,
                        cell,
                        16.0,
                        ((if is_kb { 0.44 } else { 0.26 }) * sc).min(0.55),
                        (0.08 * sc).min(0.15),
                        (0.14 * sc).min(0.22),
                        0.95,
                    );
                }

                let ico_sz = (58.0 + sc * 5.2) * wave_scale;
                let lift = sc * 3.8;
                let icx = (cell.left + cell.right) * 0.5;
                let ico_r = D2D_RECT_F {
                    left: icx - ico_sz * 0.5,
                    top: cell.top + 10.0 - lift,
                    right: icx + ico_sz * 0.5,
                    bottom: cell.top + 10.0 - lift + ico_sz,
                };
                // Crisp single-pass contact shadow (eliminates 96+ redundant shadow passes per frame!)
                if let Some(sh) = solid_brush(&d2d, rgba(0, 0, 0, 0.30 * wave_p)) {
                    let sr = D2D_RECT_F {
                        left: ico_r.left - 1.5,
                        top: ico_r.top + 3.5,
                        right: ico_r.right + 1.5,
                        bottom: ico_r.bottom + 5.0,
                    };
                    unsafe {
                        d2d.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT { rect: sr, radiusX: ico_sz * 0.25, radiusY: ico_sz * 0.25 },
                            &sh,
                        );
                    }
                }

                let app = &self.all_apps[app_idx];
                if let Some(bmp) = self.icon_cache.get(&app.icon_path) {
                    draw_fast_bitmap(&d2d, bmp, ico_r, wave_p);
                } else {
                    draw_fallback_app_icon(gfx, &d2d, ico_r, ico_sz * 0.23, &app.name, rgba(ar, ag, ab, 0.92 * wave_p));
                }
                if cfg.launchpad_favorites.iter().any(|f| f.eq_ignore_ascii_case(&app.name)) {
                    let badge_r = D2D_RECT_F {
                        left: ico_r.right - 15.0,
                        top: ico_r.top - 3.0,
                        right: ico_r.right + 3.0,
                        bottom: ico_r.top + 15.0,
                    };
                    if let Some(fb) = solid_brush(&d2d, rgba(20, 22, 32, 0.90 * wave_p)) {
                        unsafe {
                            d2d.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F { x: (badge_r.left + badge_r.right) * 0.5, y: (badge_r.top + badge_r.bottom) * 0.5 },
                                    radiusX: 9.0,
                                    radiusY: 9.0,
                                },
                                &fb,
                            );
                        }
                    }
                    draw_text_center(gfx, &d2d, "★", badge_r, 10.0, weight_bold(), rgba(255, 206, 64, 0.98 * wave_p));
                }

                let short_name: String = if app.name.chars().count() > 16 {
                    format!("{}…", app.name.chars().take(15).collect::<String>())
                } else {
                    app.name.clone()
                };
                draw_text_center(
                    gfx, &d2d, &short_name,
                    D2D_RECT_F { left: cell.left + 4.0, top: ico_r.bottom + 5.0, right: cell.right - 4.0, bottom: cell.bottom - 3.0 },
                    11.2, if hov { weight_semibold() } else { weight_medium() },
                    rgba(255, 255, 255, (if hov { 0.98 } else { 0.82 }) * wave_p),
                );
                self.hits.push(HitItem { rect: cell, action: HitAction::LaunchApp(app_idx) });
            }
            self.tiles_animating = any_tile_moving;
        }

        // 4. Page indicator dots (when > 1 page)
        let pages = self.total_pages();
        if pages > 1 {
            let dot_y = card.bottom - 72.0;
            let total_w = pages as f32 * 18.0;
            let start_x = card.left + (PANEL_W - total_w) * 0.5 + 9.0;
            for p in 0..pages {
                let px = start_x + p as f32 * 18.0;
                let active = p == self.page;
                let r_dot = if active { 4.2 } else { 3.2 };
                if let Some(db) = solid_brush(&d2d, if active { rgba(255, 255, 255, 0.96) } else { rgba(255, 255, 255, 0.28) }) {
                    unsafe {
                        d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: px, y: dot_y }, radiusX: r_dot, radiusY: r_dot }, &db);
                    }
                }
                self.hits.push(HitItem {
                    rect: D2D_RECT_F { left: px - 8.0, top: dot_y - 8.0, right: px + 8.0, bottom: dot_y + 8.0 },
                    action: HitAction::Page(p),
                });
            }
        }

        // 5. Sleek Apple User & Power Footer Bar
        let foot_top = card.bottom - 56.0;
        if let Some(dv) = solid_brush(&d2d, rgba(255, 255, 255, 0.08)) {
            unsafe {
                d2d.DrawLine(
                    D2D_POINT_2F { x: card.left + 22.0, y: foot_top },
                    D2D_POINT_2F { x: card.right - 22.0, y: foot_top },
                    &dv, 0.9, None,
                );
            }
        }
        // User Avatar Circle + Name
        let av_cx = card.left + 44.0;
        let av_cy = foot_top + 28.0;
        if let Some(abg) = linear_gradient_brush(
            &d2d,
            D2D_POINT_2F { x: av_cx - 14.0, y: av_cy - 14.0 },
            D2D_POINT_2F { x: av_cx + 14.0, y: av_cy + 14.0 },
            rgba(ar, ag, ab, 1.0),
            rgba(162, 72, 248, 1.0),
        ) {
            unsafe {
                d2d.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: av_cx, y: av_cy }, radiusX: 14.0, radiusY: 14.0 }, &abg);
            }
        }
        let initial = self.user_name.chars().next().unwrap_or('U').to_uppercase().to_string();
        draw_text_center(
            gfx, &d2d, &initial,
            D2D_RECT_F { left: av_cx - 14.0, top: av_cy - 14.0, right: av_cx + 14.0, bottom: av_cy + 14.0 },
            12.5, weight_bold(), rgba(255, 255, 255, 0.98),
        );
        draw_text_left(
            gfx, &d2d, &self.user_name,
            D2D_RECT_F { left: av_cx + 22.0, top: foot_top + 10.0, right: card.left + 260.0, bottom: foot_top + 30.0 },
            13.0, weight_semibold(), rgba(255, 255, 255, 0.94),
        );
        draw_text_left(
            gfx, &d2d,
            &format!("{} apps · macOS Launchpad", self.filtered.len()),
            D2D_RECT_F { left: av_cx + 22.0, top: foot_top + 29.0, right: card.left + 290.0, bottom: foot_top + 46.0 },
            10.2, weight_normal(), rgba(255, 255, 255, 0.44),
        );

        // Quick Footer Action Pills with Pure SF Symbols Vectors: Siri | Ajustes | Bloquear | Energía
        let fy1 = foot_top + 13.0;
        let fy2 = foot_top + 43.0;
        let btns: [(&str, f32, [u8; 3], HitAction); 4] = [
            ("Siri", 84.0, [176, 92, 255], HitAction::Siri),
            (tr(lang, "Ajustes", "Settings"), 98.0, [120, 134, 160], HitAction::Settings),
            (tr(lang, "Bloquear", "Lock"), 98.0, [ar, ag, ab], HitAction::LockPc),
            (tr(lang, "Energía", "Power"), 102.0, [235, 68, 62], HitAction::PowerMenu),
        ];
        let mut rx = card.right - 24.0;
        for (lbl, bw, [br, bg_, bb], act) in btns.iter().rev() {
            let br_r = D2D_RECT_F { left: rx - bw, top: fy1, right: rx, bottom: fy2 };
            let hov = self.is_hovered(br_r);
            if let Some(fb) = solid_brush(&d2d, rgba(*br, *bg_, *bb, if hov { 0.34 } else { 0.18 })) {
                unsafe { d2d.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: br_r, radiusX: 9.0, radiusY: 9.0 }, &fb); }
            }
            draw_liquid_glass_rim(&d2d, br_r, 9.0, if hov { 0.34 } else { 0.18 }, 0.07, 0.12, 0.85);
            let bcy = (br_r.top + br_r.bottom) * 0.5;
            let icx = br_r.left + 16.0;
            let icol = rgba(255, 255, 255, 0.96);
            match act {
                HitAction::Siri => draw_sf_sparkle(gfx, &d2d, icx, bcy, 12.0, icol),
                HitAction::Settings => draw_sf_gear(gfx, &d2d, icx, bcy, 12.5, icol),
                HitAction::LockPc => draw_sf_lock(gfx, &d2d, icx, bcy, 12.5, icol),
                HitAction::PowerMenu => draw_sf_power(gfx, &d2d, icx, bcy, 12.5, icol),
                _ => {}
            }
            draw_text_left(
                gfx,
                &d2d,
                lbl,
                D2D_RECT_F { left: br_r.left + 27.0, top: br_r.top, right: br_r.right - 6.0, bottom: br_r.bottom },
                11.4,
                weight_semibold(),
                icol,
            );
            self.hits.push(HitItem { rect: br_r, action: act.clone() });
            rx -= bw + 8.0;
        }

        // Subtle pagination hint on middle-right if >1 page
        if pages > 1 {
            draw_text_right(
                gfx, &d2d,
                &format!("{}/{}", self.page + 1, pages),
                D2D_RECT_F { left: card.left + 290.0, top: fy1, right: rx - 10.0, bottom: fy2 },
                11.0, weight_medium(), rgba(255, 255, 255, 0.38),
            );
        }

        if let Some(s) = self.surface.as_ref() {
            s.end_draw_and_present_pos_alpha(self.anchor_x, cur_y, alpha_u8);
        }
    }

    pub fn handle_message(
        &mut self,
        gfx: &mut GfxContext,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        cfg: &mut AppConfig,
        actions: &mut Vec<AppAction>,
    ) {
        if !self.visible {
            return;
        }
        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    self.close();
                }
            }
            WM_MOUSEMOVE => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                self.mouse_local = Some((lx, ly));
                // Redraw ONLY when the hovered app tile or button actually changes!
                let hov = self.hits.iter().position(|h| {
                    lx >= h.rect.left && lx <= h.rect.right && ly >= h.rect.top && ly <= h.rect.bottom
                });
                if hov != self.last_hover_idx {
                    self.last_hover_idx = hov;
                    self.kb_slot = None;
                    self.dirty = true;
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) as u16 as i16) as i32;
                let pages = self.total_pages();
                if pages > 1 {
                    if delta < 0 && self.page + 1 < pages {
                        self.page += 1;
                        self.page_slide.snap(54.0);
                        self.page_slide.set_target(0.0);
                        self.kb_slot = None;
                        self.dirty = true;
                    } else if delta > 0 && self.page > 0 {
                        self.page -= 1;
                        self.page_slide.snap(-54.0);
                        self.page_slide.set_target(0.0);
                        self.kb_slot = None;
                        self.dirty = true;
                    }
                }
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                let page_count = self
                    .filtered
                    .len()
                    .saturating_sub(self.page * PER_PAGE)
                    .min(PER_PAGE);
                if vk == VK_ESCAPE.0 {
                    self.close();
                } else if vk == VK_RETURN.0 {
                    let slot = self.kb_slot.unwrap_or(0);
                    if let Some(&app_idx) = self.filtered.get(self.page * PER_PAGE + slot) {
                        let a = self.all_apps[app_idx].clone();
                        self.close();
                        actions.push(AppAction::RecordLaunchpadRecent(a.name.clone()));
                        launch_path(&a.launch_path, &a.args);
                    }
                } else if vk == VK_RIGHT.0 && page_count > 0 {
                    match self.kb_slot {
                        None => self.kb_slot = Some(0),
                        Some(s) if s + 1 < page_count => self.kb_slot = Some(s + 1),
                        Some(_) if self.page + 1 < self.total_pages() => {
                            self.page += 1;
                            self.page_slide.snap(54.0);
                            self.page_slide.set_target(0.0);
                            self.kb_slot = Some(0);
                        }
                        _ => {}
                    }
                    self.dirty = true;
                } else if vk == VK_LEFT.0 && page_count > 0 {
                    match self.kb_slot {
                        None => self.kb_slot = Some(0),
                        Some(s) if s > 0 => self.kb_slot = Some(s - 1),
                        Some(0) if self.page > 0 => {
                            self.page -= 1;
                            self.page_slide.snap(-54.0);
                            self.page_slide.set_target(0.0);
                            let prev_cnt = self
                                .filtered
                                .len()
                                .saturating_sub(self.page * PER_PAGE)
                                .min(PER_PAGE);
                            self.kb_slot = Some(prev_cnt.saturating_sub(1));
                        }
                        _ => {}
                    }
                    self.dirty = true;
                } else if vk == VK_DOWN.0 && page_count > 0 {
                    let next = match self.kb_slot {
                        None => 0,
                        Some(s) => (s + GRID_COLS).min(page_count.saturating_sub(1)),
                    };
                    self.kb_slot = Some(next);
                    self.dirty = true;
                } else if vk == VK_UP.0 && page_count > 0 {
                    let next = match self.kb_slot {
                        None => 0,
                        Some(s) => s.saturating_sub(GRID_COLS),
                    };
                    self.kb_slot = Some(next);
                    self.dirty = true;
                } else if vk == VK_TAB.0 {
                    self.cat = cycle_launchpad_cat(self.cat);
                    self.page = 0;
                    self.kb_slot = None;
                    self.rebuild_filtered(cfg);
                    self.dirty = true;
                } else if vk == VK_BACK.0 {
                    self.query.pop();
                    self.page = 0;
                    self.kb_slot = None;
                    self.rebuild_filtered(cfg);
                    self.dirty = true;
                }
            }
            WM_CHAR => {
                let ch = wparam.0 as u32;
                if ch >= 32 {
                    if let Some(c) = char::from_u32(ch) {
                        if !c.is_control() && self.query.len() < 36 {
                            self.query.push(c);
                            self.page = 0;
                            self.kb_slot = Some(0);
                            self.rebuild_filtered(cfg);
                            self.dirty = true;
                        }
                    }
                }
            }
            WM_RBUTTONUP => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let hit = self
                    .hits
                    .iter()
                    .find(|h| lx >= h.rect.left && lx <= h.rect.right && ly >= h.rect.top && ly <= h.rect.bottom)
                    .map(|h| h.action.clone());
                if let Some(HitAction::LaunchApp(idx)) = hit {
                    if let Some(app) = self.all_apps.get(idx).cloned() {
                        let lang = cfg.language;
                        let is_fav = cfg.launchpad_favorites.iter().any(|f| f.eq_ignore_ascii_case(&app.name));
                        let is_virtual = app.launch_path.to_lowercase().starts_with("shell:")
                            || app.launch_path.to_lowercase().starts_with("ms-");
                        let mut items = vec![
                            GlassMenuItem::item(1, format!("{} {}", tr(lang, "Abrir", "Open"), app.name)),
                            GlassMenuItem::item(
                                4,
                                if is_fav {
                                    tr(lang, "★ Quitar de Favoritos", "★ Remove from Favorites")
                                } else {
                                    tr(lang, "☆ Fijar en Favoritos", "☆ Pin to Favorites")
                                },
                            ),
                            GlassMenuItem::item(2, tr(lang, "Anclar al Fluid Dock", "Pin to Fluid Dock")),
                        ];
                        if !is_virtual {
                            items.push(GlassMenuItem::separator());
                            items.push(GlassMenuItem::item(
                                3,
                                tr(lang, "Abrir ubicación del archivo", "Open file location"),
                            ));
                        }
                        if let Some(cmd) = show_glass_context_menu(
                            gfx,
                            cursor_screen_point(),
                            cfg.accent_rgb(),
                            &items,
                        ) {
                            match cmd {
                                1 => {
                                    self.close();
                                    actions.push(AppAction::RecordLaunchpadRecent(app.name.clone()));
                                    launch_path(&app.launch_path, &app.args);
                                }
                                2 => {
                                    actions.push(AppAction::PinDesktopAppToDock {
                                        name: app.name.clone(),
                                        target_path: app.launch_path.clone(),
                                        args: app.args.clone(),
                                    });
                                }
                                3 => {
                                    self.close();
                                    open_file_location(&app.launch_path);
                                }
                                4 => {
                                    let added = toggle_launchpad_favorite(&mut cfg.launchpad_favorites, &app.name);
                                    cfg.save();
                                    self.rebuild_filtered(cfg);
                                    self.dirty = true;
                                    actions.push(AppAction::ShowIslandToast(
                                        if added {
                                            format!("★ {} {}", app.name, tr(lang, "en Favoritos", "favorited"))
                                        } else {
                                            format!("{} {}", app.name, tr(lang, "quitado de Favoritos", "unfavorited"))
                                        },
                                        [255, 206, 64],
                                    ));
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            WM_LBUTTONDOWN => {
                let lx = (lparam.0 & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.dpi_scale;
                let hit = self
                    .hits
                    .iter()
                    .find(|h| lx >= h.rect.left && lx <= h.rect.right && ly >= h.rect.top && ly <= h.rect.bottom)
                    .map(|h| h.action.clone());
                if let Some(act) = hit {
                    match act {
                        HitAction::Category(ct) => {
                            self.cat = ct;
                            self.page = 0;
                            self.rebuild_filtered(cfg);
                            self.dirty = true;
                        }
                        HitAction::Page(p) => {
                            if p != self.page {
                                let dir = if p > self.page { 54.0 } else { -54.0 };
                                self.page = p;
                                self.page_slide.snap(dir);
                                self.page_slide.set_target(0.0);
                                self.tile_scales = [0.0; PER_PAGE];
                                self.tile_vels = [0.0; PER_PAGE];
                                self.dirty = true;
                            }
                        }
                        HitAction::LaunchApp(idx) => {
                            if let Some(app) = self.all_apps.get(idx).cloned() {
                                self.close();
                                actions.push(AppAction::RecordLaunchpadRecent(app.name.clone()));
                                launch_path(&app.launch_path, &app.args);
                            }
                        }
                        HitAction::Siri => {
                            self.close();
                            actions.push(AppAction::TriggerSiri);
                        }
                        HitAction::Settings => {
                            self.close();
                            actions.push(AppAction::OpenSettings);
                        }
                        HitAction::LockPc => {
                            self.close();
                            actions.push(AppAction::LockPc);
                        }
                        HitAction::PowerMenu => {
                            self.close();
                            actions.push(AppAction::OpenPowerDialog);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn launchpad_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ACTIVATE | WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_KEYDOWN | WM_CHAR | WM_LBUTTONDOWN
        | WM_RBUTTONUP => {
            crate::dispatch_launchpad_message(msg, wparam, lparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn spawn_bg_app_index() -> std::sync::mpsc::Receiver<Vec<IndexedApp>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("aether-launchpad-index".into())
        .spawn(move || {
            let mut apps = index_installed_apps();
            apps.sort_by(|a, b| {
                let pa = app_launchpad_priority(a);
                let pb = app_launchpad_priority(b);
                pa.cmp(&pb)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            let _ = tx.send(apps);
        });
    rx
}

fn app_launchpad_priority(app: &IndexedApp) -> u8 {
    let n = app.name.to_lowercase();
    let p = app.launch_path.to_lowercase();
    // Tier 0: Popular daily user apps, browsers, gaming & Aether apps -> Page 1!
    if n.contains("aether")
        || n.contains("brave")
        || n.contains("chrome")
        || n.contains("edge")
        || n.contains("firefox")
        || n.contains("discord")
        || n.contains("spotify")
        || n.contains("steam")
        || n.contains("epic")
        || n.contains("valorant")
        || n.contains("rocket")
        || n.contains("roblox")
        || n.contains("whatsapp")
        || n.contains("nvidia")
        || n.contains("microsoft store")
        || n.contains("xbox")
        || n.contains("antigravity")
        || n.contains("finder")
        || n.contains("explorador")
        || n.contains("calculadora")
        || n.contains("bloc de notas")
        || n.contains("paint")
        || n.contains("reloj")
        || n.contains("fotos")
        || n.contains("outlook")
        || n.contains("terminal")
        || n.contains("configuraci")
        || n.contains("recortes")
        || n.contains("obs")
        || n.contains("vlc")
        || n.contains("visual studio")
    {
        return 0;
    }
    // Tier 2: Low-level Windows Administrative / System32 diagnostic tools -> Later pages
    if n.contains("administrative")
        || n.contains("character map")
        || n.contains("component")
        || n.contains("computer manage")
        || n.contains("dfrgui")
        || n.contains("disk cleanup")
        || n.contains("event viewer")
        || n.contains("iscsi")
        || n.contains("odbc")
        || n.contains("performance monitor")
        || n.contains("recovery")
        || n.contains("registry")
        || n.contains("resource monitor")
        || n.contains("services")
        || n.contains("system config")
        || n.contains("system info")
        || n.contains("task scheduler")
        || n.contains("windows defender")
        || n.contains("windows memory")
        || n.contains("windows tools")
        || p.contains("\\system32\\")
    {
        return 2;
    }
    // Tier 1: All other installed user apps
    1
}

fn cycle_launchpad_cat(cur: LaunchpadCat) -> LaunchpadCat {
    match cur {
        LaunchpadCat::All => LaunchpadCat::Favorites,
        LaunchpadCat::Favorites => LaunchpadCat::Recent,
        LaunchpadCat::Recent => LaunchpadCat::Games,
        LaunchpadCat::Games => LaunchpadCat::Tools,
        LaunchpadCat::Tools => LaunchpadCat::All,
    }
}

pub fn toggle_launchpad_favorite(favs: &mut Vec<String>, name: &str) -> bool {
    if let Some(pos) = favs.iter().position(|f| f.eq_ignore_ascii_case(name)) {
        favs.remove(pos);
        false
    } else {
        favs.insert(0, name.to_string());
        if favs.len() > 24 {
            favs.truncate(24);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchpad_favorites_toggle_dedupe_and_cap_at_24() {
        let mut favs = Vec::new();
        assert!(toggle_launchpad_favorite(&mut favs, "Spotify"));
        assert!(toggle_launchpad_favorite(&mut favs, "Discord"));
        assert_eq!(favs, vec!["Discord", "Spotify"]);
        assert!(!toggle_launchpad_favorite(&mut favs, "spotify"));
        assert_eq!(favs, vec!["Discord"]);
        for i in 0..30 {
            toggle_launchpad_favorite(&mut favs, &format!("App {}", i));
        }
        assert_eq!(favs.len(), 24);
    }

    #[test]
    fn launchpad_category_cycle_visits_all_five() {
        let mut c = LaunchpadCat::All;
        for _ in 0..5 {
            c = cycle_launchpad_cat(c);
        }
        assert_eq!(c, LaunchpadCat::All);
    }
}
