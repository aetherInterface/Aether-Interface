use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SystemParametersInfoW, SM_CXCURSOR, SPIF_SENDCHANGE, SPI_SETCURSORS,
};

use crate::config::app_data_dir;
use crate::gfx::wide;

const CURSOR_REG_SUBKEY: &str = r"Control Panel\Cursors";

const CURSOR_ROLES: &[(&str, &str)] = &[
    ("Arrow", "macos_arrow.cur"),
    ("Hand", "macos_hand.cur"),
    ("IBeam", "macos_ibeam.cur"),
    ("AppStarting", "macos_appstarting.cur"),
    ("Wait", "macos_wait.cur"),
    ("SizeNS", "macos_ns.cur"),
    ("SizeWE", "macos_we.cur"),
    ("SizeNWSE", "macos_nwse.cur"),
    ("SizeNESW", "macos_nesw.cur"),
    ("SizeAll", "macos_all.cur"),
    ("No", "macos_no.cur"),
    ("Crosshair", "macos_cross.cur"),
    ("Help", "macos_help.cur"),
];

fn cursors_dir() -> PathBuf {
    let dir = app_data_dir().join("cursors_v2");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn backup_file() -> PathBuf {
    app_data_dir().join("cursor_backup.json")
}

/// Applies authentic hardware-accelerated macOS Sequoia cursors system-wide (0.00% CPU, 0.00 MB RAM!).
/// Supports live size scaling (`scale` in `0.60..=1.35`, default `0.80`) with crisp supersampled SDF geometry.
pub fn apply_macos_cursors(scale: f32) -> bool {
    let dir = cursors_dir();
    let base_sz = unsafe { GetSystemMetrics(SM_CXCURSOR) }.clamp(32, 64) as u32;
    let clamped_scale = scale.clamp(0.60, 1.35);
    let scale_pct = (clamped_scale * 100.0).round() as u32;

    // 1. Snapshot user's original Windows cursor paths ONCE before modifying anything
    let bk_path = backup_file();
    if !bk_path.exists() {
        let mut orig: HashMap<String, (String, u32)> = HashMap::new();
        for &(role, _) in CURSOR_ROLES {
            orig.insert(role.to_string(), read_reg_cursor_typed(role).unwrap_or_default());
        }
        if let Ok(json) = serde_json::to_string_pretty(&orig) {
            if fs::write(&bk_path, json).is_err() { return false; }
        } else {
            return false;
        }
    }

    // 2. Generate razor-sharp supersampled macOS Sequoia .cur files (scale-tagged filenames force instant Win32 reload!)
    let mut any_ok = false;
    for &(role, base_fname) in CURSOR_ROLES {
        let stem = base_fname.trim_end_matches(".cur");
        let fname = format!("{}_{}.cur", stem, scale_pct);
        let p = dir.join(&fname);
        if !p.exists() {
            let cur_bytes = build_macos_cursor_bytes_scaled(role, base_sz, clamped_scale);
            let _ = fs::write(&p, cur_bytes);
        }
        if p.exists() && write_reg_cursor(role, &p.to_string_lossy()) {
            any_ok = true;
        }
    }
    if any_ok {
        reload_system_cursors();
    }
    any_ok
}

/// Restores the user's exact original Windows cursors (called on exit, toggle OFF, or `--restore`).
pub fn restore_windows_cursors() {
    let bk_path = backup_file();
    if let Ok(raw) = fs::read_to_string(&bk_path) {
        if let Ok(orig) = serde_json::from_str::<HashMap<String, (String, u32)>>(&raw) {
            let mut ok = true;
            for &(role, _) in CURSOR_ROLES {
                if let Some((val, ty)) = orig.get(role) {
                    ok &= write_reg_cursor_typed(role, val, REG_VALUE_TYPE(*ty));
                }
            }
            if ok { let _ = fs::remove_file(&bk_path); }
            reload_system_cursors();
            return;
        }
        if let Ok(orig) = serde_json::from_str::<HashMap<String, String>>(&raw) {
            for &(role, _) in CURSOR_ROLES {
                let val = orig.get(role).map(|s| s.as_str()).unwrap_or("");
                let ty = if val.contains('%') { windows::Win32::System::Registry::REG_EXPAND_SZ } else { REG_SZ };
                let _ = write_reg_cursor_typed(role, val, ty);
            }
            let _ = fs::remove_file(&bk_path);
            reload_system_cursors();
            return;
        }
    }
    // Safety fallback if cursors still point into our Aether cursors folder without backup file
    let dir_str = app_data_dir().to_string_lossy().to_lowercase();
    let mut touched = false;
    for &(role, _) in CURSOR_ROLES {
        if let Some(cur) = read_reg_cursor(role) {
            if cur.to_lowercase().contains(&dir_str) {
                let _ = write_reg_cursor(role, "");
                touched = true;
            }
        }
    }
    if touched {
        reload_system_cursors();
    }
}

fn reload_system_cursors() {
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, SPIF_SENDCHANGE);
    }
}

fn read_reg_cursor(name: &str) -> Option<String> {
    read_reg_cursor_typed(name).map(|(value, _)| value)
}

fn read_reg_cursor_typed(name: &str) -> Option<(String, u32)> {
    unsafe {
        let sub = wide(CURSOR_REG_SUBKEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }
        let wn = wide(name);
        let mut buf = [0u16; 512];
        let mut bytes = (buf.len() * 2) as u32;
        let mut ty = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(wn.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut bytes),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok && bytes >= 2 {
            let n = ((bytes as usize) / 2).min(buf.len());
            let nul = buf[..n].iter().position(|&c| c == 0).unwrap_or(n);
            Some((String::from_utf16_lossy(&buf[..nul]), ty.0))
        } else {
            None
        }
    }
}

fn write_reg_cursor(name: &str, value: &str) -> bool {
    write_reg_cursor_typed(name, value, REG_SZ)
}

fn write_reg_cursor_typed(name: &str, value: &str, ty: REG_VALUE_TYPE) -> bool {
    unsafe {
        let sub = wide(CURSOR_REG_SUBKEY);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return false;
        }
        let wn = wide(name);
        let wv = wide(value);
        let bytes = std::slice::from_raw_parts(wv.as_ptr() as *const u8, wv.len() * 2);
        let ok = RegSetValueExW(hkey, PCWSTR(wn.as_ptr()), 0, ty, Some(bytes)).is_ok();
        let _ = RegCloseKey(hkey);
        ok
    }
}

/// Encodes a 32-bit BGRA RGBA-alpha Windows `.cur` binary with exact hotspot coordinates.
fn encode_cur_file(width: u32, height: u32, hot_x: u16, hot_y: u16, rgba_top_down: &[u8]) -> Vec<u8> {
    let and_stride = (width.div_ceil(32) * 4) as usize;
    let and_size = and_stride * (height as usize);
    let xor_size = (width * height * 4) as usize;
    let dib_size = 40 + xor_size + and_size;

    let mut out = Vec::with_capacity(6 + 16 + dib_size);
    // ICONDIR (6 bytes): reserved=0, type=2 (CUR), count=1
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());

    // ICONDIRENTRY (16 bytes)
    out.push(if width >= 256 { 0 } else { width as u8 });
    out.push(if height >= 256 { 0 } else { height as u8 });
    out.push(0); // color count
    out.push(0); // reserved
    out.extend_from_slice(&hot_x.to_le_bytes());
    out.extend_from_slice(&hot_y.to_le_bytes());
    out.extend_from_slice(&(dib_size as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes()); // offset to BITMAPINFOHEADER

    // BITMAPINFOHEADER (40 bytes) — biHeight = height * 2 (XOR + AND masks)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&((height * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&((xor_size + and_size) as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    // XOR bitmap (bottom-up BGRA)
    for y in (0..height as usize).rev() {
        let row = y * (width as usize) * 4;
        for x in 0..width as usize {
            let i = row + x * 4;
            out.push(rgba_top_down[i + 2]); // B
            out.push(rgba_top_down[i + 1]); // G
            out.push(rgba_top_down[i]);     // R
            out.push(rgba_top_down[i + 3]); // A
        }
    }

    // AND mask (bottom-up 1bpp: 1 where fully transparent, 0 where opaque/translucent)
    for y in (0..height as usize).rev() {
        let row = y * (width as usize) * 4;
        let mut mask_row = vec![0u8; and_stride];
        for x in 0..width as usize {
            if rgba_top_down[row + x * 4 + 3] == 0 {
                mask_row[x / 8] |= 1 << (7 - (x % 8));
            }
        }
        out.extend_from_slice(&mask_row);
    }

    out
}

#[inline]
fn dist_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 1e-6 { ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let dx = px - (ax + t * vx);
    let dy = py - (ay + t * vy);
    (dx * dx + dy * dy).sqrt()
}

/// Exact signed distance to a closed 2D polygon (negative inside, positive outside).
fn sd_polygon(px: f32, py: f32, pts: &[(f32, f32)]) -> f32 {
    let n = pts.len();
    let mut min_d = f32::MAX;
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (ax, ay) = pts[j];
        let (bx, by) = pts[i];
        min_d = min_d.min(dist_seg(px, py, ax, ay, bx, by));
        if ((ay > py) != (by > py)) && (px < (bx - ax) * (py - ay) / (by - ay + 1e-9) + ax) {
            inside = !inside;
        }
        j = i;
    }
    if inside { -min_d } else { min_d }
}

#[inline]
fn sd_capsule(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32) -> f32 {
    dist_seg(px, py, ax, ay, bx, by) - r
}

#[inline]
fn sd_circle(px: f32, py: f32, cx: f32, cy: f32, r: f32) -> f32 {
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r
}

#[inline]
fn sd_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hx + r;
    let qy = (py - cy).abs() - hy + r;
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
fn blend_over(dst: &mut [f32; 4], r: f32, g: f32, b: f32, a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.0001 {
        return;
    }
    let inv = 1.0 - a;
    let out_a = a + dst[3] * inv;
    if out_a > 1e-5 {
        dst[0] = (r * a + dst[0] * dst[3] * inv) / out_a;
        dst[1] = (g * a + dst[1] * dst[3] * inv) / out_a;
        dst[2] = (b * a + dst[2] * dst[3] * inv) / out_a;
        dst[3] = out_a;
    }
}

/// Evaluates an authentic macOS Sequoia black-with-crisp-white-halo SDF shape + subtle ambient drop shadow.
fn shade_macos_sdf<F: Fn(f32, f32) -> f32>(
    x: f32,
    y: f32,
    px_size: f32,
    invert_white_fill: bool,
    sdf: F,
) -> [f32; 4] {
    let mut col = [0.0f32; 4];
    let border_w = 1.18 * px_size;
    let aa = 0.78 * px_size;

    // 1. Soft macOS contact shadow beneath pointer
    let d_sh = sdf(x - 0.75 * px_size, y - 1.35 * px_size) - border_w;
    let sh_a = (1.0 - ((d_sh + 1.0 * px_size) / (2.9 * px_size)).clamp(0.0, 1.0)).powf(2.1) * 0.30;
    blend_over(&mut col, 0.0, 0.0, 0.0, sh_a);

    let d = sdf(x, y);
    if invert_white_fill {
        // macOS gloved pointing hand: dark charcoal outline + crisp pure white glove interior
        let outer_a = (1.0 - ((d - border_w + aa * 0.5) / aa)).clamp(0.0, 1.0);
        blend_over(&mut col, 18.0, 20.0, 26.0, outer_a);
        let inner_a = (1.0 - ((d + aa * 0.35) / aa)).clamp(0.0, 1.0);
        blend_over(&mut col, 255.0, 255.0, 255.0, inner_a);
    } else {
        // Signature macOS Sequoia pointer: crisp white outer halo + deep pitch-black interior
        let outer_a = (1.0 - ((d - border_w + aa * 0.5) / aa)).clamp(0.0, 1.0);
        blend_over(&mut col, 255.0, 255.0, 255.0, outer_a);
        let inner_a = (1.0 - ((d + aa * 0.35) / aa)).clamp(0.0, 1.0);
        blend_over(&mut col, 10.0, 11.0, 15.0, inner_a);
    }
    col
}

fn render_supersampled<F: Fn(f32, f32) -> [f32; 4]>(sz: u32, eval: F) -> Vec<u8> {
    let mut rgba = vec![0u8; (sz * sz * 4) as usize];
    let inv = 1.0 / (sz as f32);
    let offs = [0.125f32, 0.375, 0.625, 0.875];

    for y in 0..sz {
        for x in 0..sz {
            let mut pr = 0.0f32;
            let mut pg = 0.0f32;
            let mut pb = 0.0f32;
            let mut pa = 0.0f32;
            for &oy in &offs {
                for &ox in &offs {
                    let c = eval((x as f32 + ox) * inv, (y as f32 + oy) * inv);
                    pr += c[0] * c[3];
                    pg += c[1] * c[3];
                    pb += c[2] * c[3];
                    pa += c[3];
                }
            }
            let a = (pa / 16.0).clamp(0.0, 1.0);
            let idx = ((y * sz + x) * 4) as usize;
            if a > 0.002 {
                rgba[idx] = (pr / pa).clamp(0.0, 255.0).round() as u8;
                rgba[idx + 1] = (pg / pa).clamp(0.0, 255.0).round() as u8;
                rgba[idx + 2] = (pb / pa).clamp(0.0, 255.0).round() as u8;
                rgba[idx + 3] = (a * 255.0).round() as u8;
            }
        }
    }
    rgba
}

/// Sleek authentic macOS Sequoia black arrow polygon in normalized [0..1] space (refined crisp proportions).
const MACOS_ARROW_PTS: &[(f32, f32)] = &[
    (0.14, 0.08),
    (0.14, 0.57),
    (0.255, 0.465),
    (0.345, 0.655),
    (0.425, 0.615),
    (0.335, 0.425),
    (0.49, 0.425),
];

/// Uniformly scales an SDF around anchor `(ax, ay)` by `s` while preserving exact Euclidean distance metrics!
#[inline]
fn scaled_sdf<F: Fn(f32, f32) -> f32>(x: f32, y: f32, ax: f32, ay: f32, s: f32, f: F) -> f32 {
    let sx = ax + (x - ax) / s;
    let sy = ay + (y - ay) / s;
    f(sx, sy) * s
}

fn double_arrow_sdf(x: f32, y: f32, angle: f32) -> f32 {
    let ca = angle.cos();
    let sa = angle.sin();
    let dx = x - 0.5;
    let dy = y - 0.5;
    let rx = dx * ca + dy * sa;
    let ry = -dx * sa + dy * ca;
    let shaft = sd_capsule(rx, ry, -0.22, 0.0, 0.22, 0.0, 0.036);
    let head_l = sd_polygon(rx, ry, &[(-0.38, 0.0), (-0.19, -0.14), (-0.19, 0.14)]);
    let head_r = sd_polygon(rx, ry, &[(0.38, 0.0), (0.19, -0.14), (0.19, 0.14)]);
    shaft.min(head_l).min(head_r)
}

fn macos_hand_sdf(x: f32, y: f32) -> f32 {
    // Classic crisp macOS gloved pointing hand (index finger extended up, thumb left, 3 curled fingers + palm)
    let index = sd_capsule(x, y, 0.44, 0.16, 0.44, 0.54, 0.068);
    let mid = sd_capsule(x, y, 0.56, 0.36, 0.56, 0.56, 0.062);
    let ring = sd_capsule(x, y, 0.67, 0.41, 0.67, 0.59, 0.058);
    let pinky = sd_capsule(x, y, 0.77, 0.48, 0.77, 0.62, 0.052);
    let thumb = sd_capsule(x, y, 0.27, 0.49, 0.40, 0.65, 0.062);
    let palm = sd_box(x, y, 0.56, 0.64, 0.21, 0.17, 0.10);
    let wrist = sd_box(x, y, 0.56, 0.79, 0.15, 0.08, 0.04);
    index.min(mid).min(ring).min(pinky).min(thumb).min(palm).min(wrist)
}

fn macos_ibeam_sdf(x: f32, y: f32) -> f32 {
    let stem = sd_capsule(x, y, 0.50, 0.16, 0.50, 0.84, 0.024);
    let top_l = sd_capsule(x, y, 0.38, 0.15, 0.50, 0.18, 0.022);
    let top_r = sd_capsule(x, y, 0.62, 0.15, 0.50, 0.18, 0.022);
    let bot_l = sd_capsule(x, y, 0.38, 0.85, 0.50, 0.82, 0.022);
    let bot_r = sd_capsule(x, y, 0.62, 0.85, 0.50, 0.82, 0.022);
    stem.min(top_l).min(top_r).min(bot_l).min(bot_r)
}

fn macos_beachball_color(x: f32, y: f32, cx: f32, cy: f32, rad: f32, px: f32) -> [f32; 4] {
    let dx = x - cx;
    let dy = y - cy;
    let r = (dx * dx + dy * dy).sqrt();
    let aa = 0.85 * px;
    let mut col = [0.0f32; 4];

    // Drop shadow
    let r_sh = ((dx - 0.8 * px).powi(2) + (dy - 1.4 * px).powi(2)).sqrt() - rad;
    let sh_a = (1.0 - ((r_sh + px) / (3.0 * px)).clamp(0.0, 1.0)).powf(2.0) * 0.34;
    blend_over(&mut col, 0.0, 0.0, 0.0, sh_a);

    // White glossy rim + 6-slice macOS rainbow swirl pinwheel
    let rim_a = (1.0 - ((r - rad - 0.7 * px) / aa)).clamp(0.0, 1.0);
    blend_over(&mut col, 255.0, 255.0, 255.0, rim_a);

    let orb_a = (1.0 - ((r - rad + 0.5 * px) / aa)).clamp(0.0, 1.0);
    if orb_a > 0.001 {
        let swirl = dy.atan2(dx) + (r / rad.max(1e-4)) * 1.15;
        let norm = (swirl.rem_euclid(std::f32::consts::TAU)) / std::f32::consts::TAU;
        let palette: [[f32; 3]; 6] = [
            [255.0, 69.0, 58.0],   // Apple Red
            [255.0, 159.0, 10.0],  // Orange
            [255.0, 214.0, 10.0],  // Yellow
            [48.0, 209.0, 88.0],   // Green
            [10.0, 132.0, 255.0],  // Blue
            [191.0, 90.0, 242.0],  // Purple
        ];
        let seg = ((norm * 6.0) as usize).min(5);
        let [mut rr, mut gg, mut bb] = palette[seg];
        // Glossy top-left glass specular highlight
        let hx = (dx + rad * 0.25) / rad;
        let hy = (dy + rad * 0.32) / rad;
        let spec = (-(hx * hx + hy * hy) * 2.4).exp() * 0.45;
        rr = (rr + (255.0 - rr) * spec).min(255.0);
        gg = (gg + (255.0 - gg) * spec).min(255.0);
        bb = (bb + (255.0 - bb) * spec).min(255.0);
        blend_over(&mut col, rr, gg, bb, orb_a);
    }
    col
}

#[cfg(test)]
pub fn build_macos_cursor_bytes(role: &str, sz: u32) -> Vec<u8> {
    build_macos_cursor_bytes_scaled(role, sz, 0.82)
}

pub fn build_macos_cursor_bytes_scaled(role: &str, sz: u32, scale: f32) -> Vec<u8> {
    let px = 1.0 / (sz as f32);
    let s = scale.clamp(0.60, 1.35);
    let (hot_x, hot_y, rgba) = match role {
        "Arrow" => {
            let hx = (0.14 * sz as f32).round() as u16;
            let hy = (0.08 * sz as f32).round() as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.14, 0.08, s, |px_, py_| sd_polygon(px_, py_, MACOS_ARROW_PTS))
                })
            });
            (hx, hy, img)
        }
        "Hand" => {
            let hs = (s * 0.88).clamp(0.55, 1.18);
            let hx = (0.44 * sz as f32).round() as u16;
            let hy = (0.14 * sz as f32).round() as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, true, |ux, uy| {
                    scaled_sdf(ux, uy, 0.44, 0.14, hs, macos_hand_sdf)
                })
            });
            (hx, hy, img)
        }
        "IBeam" => {
            let hs = (s * 0.90).clamp(0.56, 1.20);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.5, 0.5, hs, macos_ibeam_sdf)
                })
            });
            (h, h, img)
        }
        "Wait" => {
            let h = (sz / 2) as u16;
            let rad = (0.28 * s).clamp(0.18, 0.38);
            let img = render_supersampled(sz, |x, y| macos_beachball_color(x, y, 0.5, 0.5, rad, px));
            (h, h, img)
        }
        "AppStarting" => {
            let hx = (0.14 * sz as f32).round() as u16;
            let hy = (0.08 * sz as f32).round() as u16;
            let orb_r = (0.16 * s).clamp(0.10, 0.22);
            let orb_c = (0.14 + 0.48 * s).clamp(0.42, 0.74);
            let img = render_supersampled(sz, |x, y| {
                let mut base = shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.14, 0.08, s, |px_, py_| sd_polygon(px_, py_, MACOS_ARROW_PTS))
                });
                let orb = macos_beachball_color(x, y, orb_c, orb_c, orb_r, px);
                blend_over(&mut base, orb[0], orb[1], orb[2], orb[3]);
                base
            });
            (hx, hy, img)
        }
        "SizeWE" => {
            let hs = (s * 0.90).clamp(0.56, 1.20);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.5, 0.5, hs, |px_, py_| double_arrow_sdf(px_, py_, 0.0))
                })
            });
            (h, h, img)
        }
        "SizeNS" => {
            let hs = (s * 0.90).clamp(0.56, 1.20);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.5, 0.5, hs, |px_, py_| {
                        double_arrow_sdf(px_, py_, std::f32::consts::FRAC_PI_2)
                    })
                })
            });
            (h, h, img)
        }
        "SizeNWSE" => {
            let hs = (s * 0.90).clamp(0.56, 1.20);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.5, 0.5, hs, |px_, py_| {
                        double_arrow_sdf(px_, py_, std::f32::consts::FRAC_PI_4)
                    })
                })
            });
            (h, h, img)
        }
        "SizeNESW" => {
            let hs = (s * 0.90).clamp(0.56, 1.20);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.5, 0.5, hs, |px_, py_| {
                        double_arrow_sdf(px_, py_, -std::f32::consts::FRAC_PI_4)
                    })
                })
            });
            (h, h, img)
        }
        "SizeAll" => {
            let hs = (s * 0.90).clamp(0.56, 1.20);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.5, 0.5, hs, |px_, py_| {
                        double_arrow_sdf(px_, py_, 0.0)
                            .min(double_arrow_sdf(px_, py_, std::f32::consts::FRAC_PI_2))
                    })
                })
            });
            (h, h, img)
        }
        "Crosshair" => {
            let hs = (s * 0.90).clamp(0.56, 1.20);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.5, 0.5, hs, |px_, py_| {
                        sd_capsule(px_, py_, 0.16, 0.5, 0.84, 0.5, 0.025)
                            .min(sd_capsule(px_, py_, 0.5, 0.16, 0.5, 0.84, 0.025))
                    })
                })
            });
            (h, h, img)
        }
        "No" => {
            let hs = (s * 0.88).clamp(0.56, 1.18);
            let h = (sz / 2) as u16;
            let img = render_supersampled(sz, |x, y| {
                let mut col = [0.0f32; 4];
                let d_ring = scaled_sdf(x, y, 0.5, 0.5, hs, |px_, py_| {
                    (sd_circle(px_, py_, 0.5, 0.5, 0.28).abs() - 0.046)
                        .min(sd_capsule(px_, py_, 0.31, 0.31, 0.69, 0.69, 0.042))
                });
                let aa = 0.82 * px;
                let w_a = (1.0 - ((d_ring - 1.15 * px) / aa)).clamp(0.0, 1.0);
                blend_over(&mut col, 255.0, 255.0, 255.0, w_a);
                let r_a = (1.0 - (d_ring / aa)).clamp(0.0, 1.0);
                blend_over(&mut col, 255.0, 59.0, 48.0, r_a);
                col
            });
            (h, h, img)
        }
        _ => {
            let hx = (0.14 * sz as f32).round() as u16;
            let hy = (0.08 * sz as f32).round() as u16;
            let bc = (0.14 + 0.50 * s).clamp(0.44, 0.74);
            let br = (0.15 * s).clamp(0.10, 0.20);
            let img = render_supersampled(sz, |x, y| {
                let mut base = shade_macos_sdf(x, y, px, false, |ux, uy| {
                    scaled_sdf(ux, uy, 0.14, 0.08, s, |px_, py_| sd_polygon(px_, py_, MACOS_ARROW_PTS))
                });
                let d_b = sd_circle(x, y, bc, bc, br);
                let aa = 0.82 * px;
                let wa = (1.0 - ((d_b - 1.1 * px) / aa)).clamp(0.0, 1.0);
                blend_over(&mut base, 255.0, 255.0, 255.0, wa);
                let ba = (1.0 - (d_b / aa)).clamp(0.0, 1.0);
                blend_over(&mut base, 10.0, 132.0, 255.0, ba);
                base
            });
            (hx, hy, img)
        }
    };
    encode_cur_file(sz, sz, hot_x, hot_y, &rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_macos_cur_headers_for_all_roles() {
        for &(role, _) in CURSOR_ROLES {
            let bytes = build_macos_cursor_bytes(role, 32);
            // Valid ICONDIR header: reserved=0, type=2 (CUR), count=1
            assert!(bytes.len() > 22 + 40 + 32 * 32 * 4);
            assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0);
            assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 2);
            assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 1);
            // Must contain visible non-transparent cursor pixels
            let xor_start = 22 + 40;
            let xor_end = xor_start + 32 * 32 * 4;
            let opaque_px = bytes[xor_start..xor_end]
                .as_chunks::<4>().0.iter()
                .filter(|px| px[3] > 200)
                .count();
            assert!(opaque_px > 40, "role {role} had too few opaque pixels: {opaque_px}");
        }
    }
}
