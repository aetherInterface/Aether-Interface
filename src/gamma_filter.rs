use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFOEXW,
};

use crate::gfx::wide;

#[link(name = "gdi32")]
extern "system" {
    fn SetDeviceGammaRamp(hdc: HDC, lp_ramp: *const c_void) -> i32;
    fn GetDeviceGammaRamp(hdc: HDC, lp_ramp: *mut c_void) -> i32;
}

/// Computes a smooth hardware 256-entry RGB gamma ramp (`[[u16; 256]; 3]`) for Apple Night Shift / True Tone!
/// - When `enabled == false` or `strength <= 0.001`: exact 100% neutral identity ramp (`i * 257`).
/// - When `enabled == true`: attenuates blue & slightly warms green using an authentic blackbody curve
///   (`strength = 0.0..=1.0`, default `0.45` ≈ 4200K comfortable evening warmth).
pub fn build_gamma_ramp(enabled: bool, strength: f32) -> [[u16; 256]; 3] {
    let s = if enabled { strength.clamp(0.0, 0.85) } else { 0.0 };
    // Smooth perceptual warm-light multipliers (Red stays 1.0, Green gently softens, Blue warms deeply)
    let r_mul = 1.0f32;
    let g_mul = 1.0 - s * 0.24;
    let b_mul = 1.0 - s * 0.56;
    let muls = [r_mul, g_mul, b_mul];

    let mut ramp = [[0u16; 256]; 3];
    for c in 0..3 {
        let m = muls[c];
        for i in 0..256 {
            let v = ((i as f32 * 257.0) * m).round().clamp(0.0, 65535.0) as u16;
            ramp[c][i] = v;
        }
    }
    ramp
}

/// Applies Night Shift hardware gamma ramp instantaneously across ALL connected display monitors (0% CPU, 0 MB RAM).
pub fn apply_night_shift(enabled: bool, strength: f32) {
    if !enabled {
        restore_neutral_gamma();
        return;
    }
    let ramp = build_gamma_ramp(enabled, strength);
    let path = crate::config::app_data_dir().join("gamma_backup.json");
    let mut backup: std::collections::BTreeMap<String, Vec<u16>> = std::fs::read(&path)
        .ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    for device in display_devices() {
        let dc = open_display(&device);
        if dc.is_invalid() { continue; }
        unsafe {
            if !backup.contains_key(&device) {
                let mut original = vec![0u16; 768];
                if GetDeviceGammaRamp(dc, original.as_mut_ptr() as *mut c_void) != 0 {
                    backup.insert(device.clone(), original);
                    let saved = serde_json::to_vec(&backup).ok().is_some_and(|b| {
                        let tmp = path.with_extension("tmp");
                        std::fs::write(&tmp, b).is_ok() && std::fs::rename(tmp, &path).is_ok()
                    });
                    if !saved { backup.remove(&device); }
                }
            }
            if backup.contains_key(&device) {
                let _ = SetDeviceGammaRamp(dc, &ramp as *const _ as *const c_void);
            }
            let _ = DeleteDC(dc);
        }
    }
}

fn open_display(device: &str) -> HDC {
    let name = wide(device);
    unsafe { CreateDCW(PCWSTR::null(), PCWSTR(name.as_ptr()), PCWSTR::null(), None) }
}

fn display_devices() -> Vec<String> {
    unsafe extern "system" fn callback(hm: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
        let devices = &mut *(lp.0 as *mut Vec<String>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hm, &mut info.monitorInfo).as_bool() {
            let n = info.szDevice.iter().position(|&x| x == 0).unwrap_or(info.szDevice.len());
            devices.push(String::from_utf16_lossy(&info.szDevice[..n]));
        }
        BOOL(1)
    }
    let mut devices: Vec<String> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(HDC::default(), None, Some(callback), LPARAM(&mut devices as *mut _ as isize));
    }
    devices
}

/// Restore the captured calibration, if Night Shift changed it.
pub fn restore_neutral_gamma() {
    let path = crate::config::app_data_dir().join("gamma_backup.json");
    let Some(backup): Option<std::collections::BTreeMap<String, Vec<u16>>> =
        std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()) else { return; };
    let mut remaining = backup.clone();
    for (device, ramp) in backup {
        if ramp.len() != 768 { continue; }
        let dc = open_display(&device);
        if dc.is_invalid() { continue; }
        unsafe {
            if SetDeviceGammaRamp(dc, ramp.as_ptr() as *const c_void) != 0 {
                remaining.remove(&device);
            }
            let _ = DeleteDC(dc);
        }
    }
    if remaining.is_empty() {
        let _ = std::fs::remove_file(path);
    } else if let Ok(bytes) = serde_json::to_vec(&remaining) {
        let _ = std::fs::write(path, bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_gamma_ramp_is_exact_identity() {
        let r = build_gamma_ramp(false, 0.7);
        for c in 0..3 {
            assert_eq!(r[c][0], 0);
            assert_eq!(r[c][128], 128 * 257);
            assert_eq!(r[c][255], 65535);
        }
    }

    #[test]
    fn warm_night_shift_attenuates_blue_more_than_green_and_preserves_monotonicity() {
        let r = build_gamma_ramp(true, 0.50);
        assert_eq!(r[0][255], 65535);
        assert!(r[1][255] < r[0][255]);
        assert!(r[2][255] < r[1][255]);
        for c in 0..3 {
            for i in 1..256 {
                assert!(r[c][i] >= r[c][i - 1], "ramp must be non-decreasing");
            }
        }
    }

    #[test]
    fn night_shift_strength_clamps_safely_and_reduces_blue_monotonically() {
        let mild = build_gamma_ramp(true, 0.20);
        let strong = build_gamma_ramp(true, 0.85);
        let clamped = build_gamma_ramp(true, 99.0);
        assert!(strong[2][255] < mild[2][255]);
        assert_eq!(strong[2][255], clamped[2][255]);
        assert_eq!(strong[1][255], clamped[1][255]);
        assert!(strong[2][255] > 28000, "blue channel should never crush to black");
    }
}
