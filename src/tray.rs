use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_RBUTTONUP,
};

use crate::config::{tr, AppConfig};
use crate::gfx::wide;
use crate::shared::AppAction;

pub const WM_TRAY_ICON: u32 = WM_APP + 25;
const TRAY_UID: u32 = 0xAE74;

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    installed: bool,
}

impl TrayIcon {
    pub fn new(host_hwnd: HWND) -> Self {
        let hicon = create_aether_hicon();
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: host_hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: hicon,
            ..Default::default()
        };
        let tip = wide("Aether Interface Pro · 240 Hz");
        let n = tip.len().min(nid.szTip.len());
        nid.szTip[..n].copy_from_slice(&tip[..n]);

        let installed = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        Self {
            hwnd: host_hwnd,
            hicon,
            installed,
        }
    }

    /// Re-installs the system tray icon cleanly after Windows Explorer crashes or restarts (`TaskbarCreated`).
    pub fn reinstall(&mut self) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: self.hicon,
            ..Default::default()
        };
        let tip = wide("Aether Interface Pro · 240 Hz");
        let n = tip.len().min(nid.szTip.len());
        nid.szTip[..n].copy_from_slice(&tip[..n]);
        self.installed = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
    }

    pub fn handle_callback(&self, lparam: LPARAM, cfg: &AppConfig, keep_awake: bool, actions: &mut Vec<AppAction>) {
        let evt = (lparam.0 & 0xFFFF) as u32;
        match evt {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                actions.push(AppAction::OpenSettings);
            }
            WM_RBUTTONUP => {
                self.show_context_menu(cfg, keep_awake, actions);
            }
            _ => {}
        }
    }

    fn show_context_menu(&self, cfg: &AppConfig, keep_awake: bool, actions: &mut Vec<AppAction>) {
        let lang = cfg.language;
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let m_set = wide(tr(lang, "Ajustes de Aether...  (Ctrl+Alt+S)", "Aether Settings...  (Ctrl+Alt+S)"));
            let m_upd = wide(tr(lang, "Buscar actualizaciones...", "Check for Updates..."));
            let m_spot = wide(tr(lang, "Buscador Spotlight  (Alt+Space)", "Spotlight Search  (Alt+Space)"));
            let m_clip = wide(tr(lang, "Historial portapapeles  (Ctrl+Alt+V)", "Clipboard History  (Ctrl+Alt+V)"));
            let m_pick = wide(tr(lang, "Cuentagotas de color  (Ctrl+Alt+C)", "Screen Color Picker  (Ctrl+Alt+C)"));
            let m_lock = wide(tr(lang, "Pantalla de bloqueo iPhone  (Ctrl+Alt+L)", "iPhone Lock Screen  (Ctrl+Alt+L)"));
            let m_awake = wide(tr(lang, "Mantener PC despierto (Café)", "Keep PC Awake (Caffeine)"));
            let m_tb = wide(tr(lang, "Ocultar barra de Windows  (Ctrl+Alt+T)", "Hide Windows Taskbar  (Ctrl+Alt+T)"));
            let m_wd = wide(tr(lang, "Mostrar Widgets iPhone  (Ctrl+Alt+W)", "Show iPhone Widgets  (Ctrl+Alt+W)"));
            let m_is = wide(tr(lang, "Mostrar Isla Dinámica", "Show Dynamic Island"));
            let m_dk = wide(tr(lang, "Mostrar Fluid Dock", "Show Fluid Dock"));
            let m_quit = wide(tr(lang, "Salir y restaurar Windows", "Quit & Restore Windows"));

            let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(m_set.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 11, PCWSTR(m_upd.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(m_spot.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 7, PCWSTR(m_clip.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 8, PCWSTR(m_pick.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 12, PCWSTR(m_lock.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if keep_awake { MF_CHECKED } else { MF_UNCHECKED }, 10, PCWSTR(m_awake.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING | if cfg.hide_taskbar { MF_CHECKED } else { MF_UNCHECKED }, 3, PCWSTR(m_tb.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if cfg.show_widgets { MF_CHECKED } else { MF_UNCHECKED }, 4, PCWSTR(m_wd.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if cfg.show_island { MF_CHECKED } else { MF_UNCHECKED }, 5, PCWSTR(m_is.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING | if cfg.show_dock { MF_CHECKED } else { MF_UNCHECKED }, 6, PCWSTR(m_dk.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, 9, PCWSTR(m_quit.as_ptr()));

            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);

            match cmd.0 {
                1 => actions.push(AppAction::OpenSettings),
                11 => {
                    actions.push(AppAction::OpenSettingsTab(5));
                    actions.push(AppAction::CheckForUpdates { silent: false });
                }
                2 => actions.push(AppAction::OpenSpotlight),
                7 => actions.push(AppAction::OpenSpotlightClipboard),
                8 => actions.push(AppAction::StartColorPicker),
                12 => actions.push(AppAction::LockPc),
                10 => actions.push(AppAction::ToggleKeepAwake),
                3 => actions.push(AppAction::ToggleTaskbar),
                4 => actions.push(AppAction::ToggleWidgets),
                5 => actions.push(AppAction::ToggleIsland),
                6 => actions.push(AppAction::ToggleDock),
                9 => actions.push(AppAction::QuitAndRestore),
                _ => {}
            }
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.installed {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: TRAY_UID,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !self.hicon.is_invalid() {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

/// Builds a crisp 32×32 procedural Aether gradient squircle HICON directly in memory!
fn create_aether_hicon() -> HICON {
    const SZ: i32 = 32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SZ,
            biHeight: -SZ,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    unsafe {
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(hcolor) = CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        if bits.is_null() {
            let _ = DeleteObject(hcolor);
            return HICON::default();
        }
        let slice = std::slice::from_raw_parts_mut(bits as *mut u8, (SZ * SZ * 4) as usize);
        let rad = 7.5f32;
        let half = SZ as f32 * 0.5;
        let inner = half - rad - 1.0;

        for y in 0..SZ {
            for x in 0..SZ {
                let u = (x as f32 + 0.5) / SZ as f32;
                let v = (y as f32 + 0.5) / SZ as f32;
                let px = (x as f32 + 0.5 - half).abs() - inner;
                let py = (y as f32 + 0.5 - half).abs() - inner;
                let mut alpha = 1.0f32;
                if px > 0.0 && py > 0.0 {
                    let d = (px * px + py * py).sqrt() - rad;
                    alpha = ((0.75 - d) / 1.5).clamp(0.0, 1.0);
                } else if x == 0 || y == 0 || x == SZ - 1 || y == SZ - 1 {
                    alpha = 0.0;
                }

                // Blue-to-violet macOS prism gradient
                let mut r = 68.0 + 104.0 * u;
                let mut g = 148.0 - 68.0 * v;
                let mut b = 252.0;

                // Crisp white 'A' prism legs inside icon
                let dy = v - 0.24;
                if dy >= 0.0 && dy <= 0.52 {
                    let spread = dy * 0.46;
                    let d_left = (u - (0.50 - spread)).abs();
                    let d_right = (u - (0.50 + spread)).abs();
                    let bar = (v - 0.58).abs() < 0.042 && (u - 0.50).abs() < 0.14;
                    if d_left < 0.055 || d_right < 0.055 || bar {
                        r = 255.0;
                        g = 255.0;
                        b = 255.0;
                    }
                }

                let i = ((y * SZ + x) * 4) as usize;
                slice[i] = (b * alpha) as u8;
                slice[i + 1] = (g * alpha) as u8;
                slice[i + 2] = (r * alpha) as u8;
                slice[i + 3] = (255.0 * alpha) as u8;
            }
        }

        let mask_bytes = vec![0u8; (SZ * SZ / 8) as usize];
        let hmask: HBITMAP = CreateBitmap(SZ, SZ, 1, 1, Some(mask_bytes.as_ptr() as *const _));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hmask,
            hbmColor: hcolor,
        };
        let hicon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(hcolor);
        let _ = DeleteObject(hmask);
        hicon
    }
}
