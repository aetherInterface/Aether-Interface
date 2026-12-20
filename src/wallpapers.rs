use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER,
};

use crate::config::wallpapers_dir;
use crate::gfx::wide;
use crate::shell::get_primary_monitor_rect;

#[derive(Debug, Clone, Copy)]
pub struct WallpaperPreset {
    pub name_es: &'static str,
    pub name_en: &'static str,
    pub base: [f32; 3],
    pub glow1: ([f32; 3], f32, f32, f32), // rgb, cx, cy, radius
    pub glow2: ([f32; 3], f32, f32, f32),
    pub glow3: ([f32; 3], f32, f32, f32),
    pub ribbon_rgb: [f32; 3],
    pub ribbon_phase: f32,
    pub accent_rgb: [u8; 3],
}

pub const WALLPAPER_PRESETS: &[WallpaperPreset] = &[
    // 0: Midnight Nebula (Grwoth signature)
    WallpaperPreset {
        name_es: "Nebulosa Medianoche",
        name_en: "Midnight Nebula",
        base: [7.0, 9.0, 21.0],
        glow1: ([166.0, 46.0, 148.0], 0.84, 0.16, 0.56),
        glow2: ([38.0, 74.0, 178.0], 0.52, 0.62, 0.56),
        glow3: ([24.0, 34.0, 96.0], 0.12, 0.84, 0.52),
        ribbon_rgb: [195.0, 118.0, 255.0],
        ribbon_phase: 0.4,
        accent_rgb: [138, 112, 245],
    },
    // 1: Sequoia Aurora
    WallpaperPreset {
        name_es: "Aurora Sequoia",
        name_en: "Sequoia Aurora",
        base: [5.0, 14.0, 18.0],
        glow1: ([24.0, 188.0, 138.0], 0.76, 0.22, 0.58),
        glow2: ([20.0, 102.0, 162.0], 0.24, 0.68, 0.56),
        glow3: ([16.0, 62.0, 98.0], 0.86, 0.86, 0.50),
        ribbon_rgb: [72.0, 238.0, 182.0],
        ribbon_phase: 1.2,
        accent_rgb: [56, 212, 160],
    },
    // 2: Solar Ember
    WallpaperPreset {
        name_es: "Brasa Solar",
        name_en: "Solar Ember",
        base: [16.0, 9.0, 12.0],
        glow1: ([232.0, 96.0, 44.0], 0.80, 0.18, 0.56),
        glow2: ([152.0, 34.0, 76.0], 0.34, 0.62, 0.56),
        glow3: ([78.0, 28.0, 48.0], 0.10, 0.24, 0.46),
        ribbon_rgb: [255.0, 152.0, 82.0],
        ribbon_phase: 2.0,
        accent_rgb: [242, 126, 68],
    },
    // 3: Arctic Prism
    WallpaperPreset {
        name_es: "Cristal Ártico",
        name_en: "Arctic Prism",
        base: [9.0, 15.0, 28.0],
        glow1: ([92.0, 178.0, 250.0], 0.22, 0.22, 0.58),
        glow2: ([74.0, 104.0, 218.0], 0.78, 0.64, 0.56),
        glow3: ([142.0, 216.0, 255.0], 0.50, 0.12, 0.42),
        ribbon_rgb: [158.0, 224.0, 255.0],
        ribbon_phase: 2.8,
        accent_rgb: [108, 184, 252],
    },
    // 4: Velvet Obsidian
    WallpaperPreset {
        name_es: "Obsidiana Seda",
        name_en: "Velvet Obsidian",
        base: [7.0, 7.0, 12.0],
        glow1: ([124.0, 76.0, 224.0], 0.66, 0.30, 0.58),
        glow2: ([52.0, 34.0, 122.0], 0.24, 0.74, 0.54),
        glow3: ([172.0, 96.0, 238.0], 0.88, 0.82, 0.42),
        ribbon_rgb: [188.0, 134.0, 255.0],
        ribbon_phase: 3.6,
        accent_rgb: [156, 114, 248],
    },
    // 5: Ocean Caustics
    WallpaperPreset {
        name_es: "Abismo Oceánico",
        name_en: "Ocean Caustics",
        base: [4.0, 11.0, 24.0],
        glow1: ([16.0, 140.0, 206.0], 0.72, 0.28, 0.56),
        glow2: ([14.0, 72.0, 152.0], 0.26, 0.60, 0.56),
        glow3: ([38.0, 202.0, 218.0], 0.16, 0.14, 0.42),
        ribbon_rgb: [82.0, 224.0, 248.0],
        ribbon_phase: 4.4,
        accent_rgb: [52, 182, 230],
    },
    // 6: Rose Dusk
    WallpaperPreset {
        name_es: "Atardecer Rosa",
        name_en: "Rose Dusk",
        base: [16.0, 9.0, 20.0],
        glow1: ([228.0, 84.0, 148.0], 0.76, 0.24, 0.56),
        glow2: ([108.0, 54.0, 174.0], 0.28, 0.68, 0.56),
        glow3: ([245.0, 146.0, 108.0], 0.88, 0.78, 0.42),
        ribbon_rgb: [255.0, 148.0, 198.0],
        ribbon_phase: 5.1,
        accent_rgb: [236, 112, 166],
    },
    // 7: Titanium Carbon
    WallpaperPreset {
        name_es: "Titanio Carbón",
        name_en: "Titanium Carbon",
        base: [9.0, 10.0, 13.0],
        glow1: ([84.0, 90.0, 104.0], 0.52, 0.26, 0.60),
        glow2: ([44.0, 48.0, 58.0], 0.20, 0.78, 0.54),
        glow3: ([102.0, 110.0, 126.0], 0.84, 0.72, 0.46),
        ribbon_rgb: [176.0, 184.0, 204.0],
        ribbon_phase: 0.9,
        accent_rgb: [172, 180, 198],
    },
    // 8: Cyber Violet
    WallpaperPreset {
        name_es: "Violeta Neón",
        name_en: "Cyber Violet",
        base: [10.0, 6.0, 22.0],
        glow1: ([192.0, 48.0, 228.0], 0.26, 0.24, 0.56),
        glow2: ([46.0, 128.0, 245.0], 0.78, 0.70, 0.56),
        glow3: ([240.0, 72.0, 164.0], 0.82, 0.18, 0.42),
        ribbon_rgb: [220.0, 110.0, 255.0],
        ribbon_phase: 1.7,
        accent_rgb: [196, 98, 250],
    },
    // 9: Golden Dune
    WallpaperPreset {
        name_es: "Duna Dorada",
        name_en: "Golden Dune",
        base: [16.0, 12.0, 9.0],
        glow1: ([228.0, 168.0, 68.0], 0.74, 0.26, 0.58),
        glow2: ([148.0, 86.0, 38.0], 0.26, 0.72, 0.56),
        glow3: ([246.0, 196.0, 106.0], 0.18, 0.20, 0.40),
        ribbon_rgb: [255.0, 212.0, 124.0],
        ribbon_phase: 2.5,
        accent_rgb: [238, 182, 84],
    },
    // 10: Deep Cobalt
    WallpaperPreset {
        name_es: "Cobalto Profundo",
        name_en: "Deep Cobalt",
        base: [5.0, 9.0, 24.0],
        glow1: ([32.0, 98.0, 242.0], 0.30, 0.30, 0.58),
        glow2: ([18.0, 48.0, 146.0], 0.74, 0.74, 0.56),
        glow3: ([68.0, 152.0, 255.0], 0.82, 0.22, 0.44),
        ribbon_rgb: [104.0, 174.0, 255.0],
        ribbon_phase: 3.3,
        accent_rgb: [68, 138, 255],
    },
    // 11: Emerald Mist
    WallpaperPreset {
        name_es: "Niebla Esmeralda",
        name_en: "Emerald Mist",
        base: [6.0, 14.0, 12.0],
        glow1: ([44.0, 198.0, 124.0], 0.28, 0.28, 0.58),
        glow2: ([22.0, 112.0, 84.0], 0.76, 0.68, 0.56),
        glow3: ([118.0, 232.0, 168.0], 0.78, 0.18, 0.40),
        ribbon_rgb: [128.0, 248.0, 188.0],
        ribbon_phase: 4.1,
        accent_rgb: [64, 214, 138],
    },
    // 12: Carbon OLED
    WallpaperPreset {
        name_es: "Carbono OLED",
        name_en: "Carbon OLED",
        base: [3.0, 4.0, 7.0],
        glow1: ([42.0, 74.0, 132.0], 0.50, 0.22, 0.52),
        glow2: ([20.0, 28.0, 48.0], 0.18, 0.78, 0.50),
        glow3: ([78.0, 128.0, 216.0], 0.86, 0.76, 0.36),
        ribbon_rgb: [128.0, 174.0, 248.0],
        ribbon_phase: 0.2,
        accent_rgb: [96, 152, 245],
    },
    // 13: Cyber Sakura
    WallpaperPreset {
        name_es: "Sakura Nocturno",
        name_en: "Cyber Sakura",
        base: [12.0, 6.0, 18.0],
        glow1: ([246.0, 96.0, 172.0], 0.78, 0.22, 0.56),
        glow2: ([68.0, 42.0, 156.0], 0.24, 0.74, 0.58),
        glow3: ([255.0, 164.0, 212.0], 0.22, 0.18, 0.38),
        ribbon_rgb: [255.0, 158.0, 216.0],
        ribbon_phase: 2.2,
        accent_rgb: [248, 112, 182],
    },
    // 14: Nordic Glacial
    WallpaperPreset {
        name_es: "Glaciar Nórdico",
        name_en: "Nordic Glacial",
        base: [5.0, 13.0, 22.0],
        glow1: ([56.0, 216.0, 242.0], 0.24, 0.26, 0.58),
        glow2: ([24.0, 92.0, 156.0], 0.76, 0.72, 0.56),
        glow3: ([154.0, 244.0, 255.0], 0.78, 0.18, 0.38),
        ribbon_rgb: [132.0, 238.0, 255.0],
        ribbon_phase: 3.1,
        accent_rgb: [64, 214, 242],
    },
    // 15: Solar Eclipse
    WallpaperPreset {
        name_es: "Eclipse Solar",
        name_en: "Solar Eclipse",
        base: [6.0, 4.0, 5.0],
        glow1: ([248.0, 142.0, 28.0], 0.50, 0.42, 0.50),
        glow2: ([138.0, 46.0, 18.0], 0.20, 0.78, 0.48),
        glow3: ([255.0, 206.0, 92.0], 0.80, 0.26, 0.34),
        ribbon_rgb: [255.0, 188.0, 74.0],
        ribbon_phase: 4.8,
        accent_rgb: [255, 162, 42],
    },
];

/// Generates (if needed) and applies a studio silk-wave wallpaper on a background thread (0 UI lag!).
pub fn apply_preset_wallpaper_async(index: usize) -> Option<[u8; 3]> {
    let preset = *WALLPAPER_PRESETS.get(index)?;
    let mon = get_primary_monitor_rect();
    let target_w = ((mon.right - mon.left).max(1920) as u32).min(3840);
    let target_h = ((mon.bottom - mon.top).max(1080) as u32).min(2160);
    let path = wallpapers_dir().join(format!("aether_silk_v2_{}_{}x{}.png", index, target_w, target_h));

    if path.exists() {
        apply_wallpaper_file(&path.to_string_lossy());
    } else {
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            if render_silk_preset_png(&preset, &path, target_w, target_h).is_ok() && path.exists() {
                apply_wallpaper_file(&path.to_string_lossy());
            }
            unsafe {
                CoUninitialize();
            }
        });
    }
    Some(preset.accent_rgb)
}

pub fn apply_wallpaper_file(path: &str) -> bool {
    if path.is_empty() || !Path::new(path).exists() {
        return false;
    }
    let wpath = wide(path);
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(wpath.as_ptr() as *mut _),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .is_ok()
    }
}

#[inline]
fn eval_glow(nx: f32, ny: f32, g: ([f32; 3], f32, f32, f32)) -> [f32; 3] {
    let dx = (nx - g.1) * 1.38;
    let dy = ny - g.2;
    let d2 = dx * dx + dy * dy;
    let r2 = g.3 * g.3;
    let w = (-d2 / (r2 * 0.62)).exp();
    [g.0[0] * w, g.0[1] * w, g.0[2] * w]
}

/// Renders a true studio macOS Sequoia / Sonoma layered silk-wave caustic wallpaper with anti-banding dither.
fn render_silk_preset_png(
    preset: &WallpaperPreset,
    path: &Path,
    width: u32,
    height: u32,
) -> windows::core::Result<()> {
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let inv_w = 1.0 / (width as f32);
    let inv_h = 1.0 / (height as f32);
    let ph = preset.ribbon_phase;

    // Precompute flowing horizontal wave centerlines per X column (super fast!)
    let mut w1_y = vec![0.0f32; width as usize];
    let mut w2_y = vec![0.0f32; width as usize];
    for x in 0..width as usize {
        let nx = x as f32 * inv_w;
        w1_y[x] = 0.44 + 0.16 * (nx * 4.4 + ph).sin() + 0.06 * (nx * 9.2 - ph * 1.3).cos();
        w2_y[x] = 0.62 + 0.14 * (nx * 3.6 - ph * 0.8 + 1.5).sin() - 0.05 * (nx * 7.8 + ph).cos();
    }

    for y in 0..height {
        let ny = y as f32 * inv_h;
        let row_off = (y * width * 4) as usize;
        for x in 0..width as usize {
            let nx = x as f32 * inv_w;
            let g1 = eval_glow(nx, ny, preset.glow1);
            let g2 = eval_glow(nx, ny, preset.glow2);
            let g3 = eval_glow(nx, ny, preset.glow3);

            // Flowing dual silk-wave caustic ribbons (authentic macOS abstract wallpaper depth!)
            let d1 = ny - w1_y[x];
            let d2 = ny - w2_y[x];
            let silk1 = (-d1 * d1 / 0.0115).exp() * 0.34;
            let silk2 = (-d2 * d2 / 0.0185).exp() * 0.24;
            // Subtle sharp specular fold along crest of primary wave
            let crest = (-d1 * d1 / 0.0014).exp() * 0.14;
            let rib = silk1 + silk2 + crest;

            // Gentle vignette to keep screen edges ultra-refined
            let vx = (nx - 0.5) * 1.15;
            let vy = (ny - 0.5) * 1.15;
            let vig = (1.0 - (vx * vx + vy * vy) * 0.26).clamp(0.72, 1.0);

            // Fine blue-noise-like dither to completely eliminate 8-bit banding
            let dither = (((x as u32).wrapping_mul(73856093) ^ y.wrapping_mul(19349663)) & 15) as f32
                * 0.0625
                - 0.5;

            let r = ((preset.base[0] + g1[0] + g2[0] + g3[0] + preset.ribbon_rgb[0] * rib) * vig + dither)
                .clamp(0.0, 255.0) as u8;
            let g = ((preset.base[1] + g1[1] + g2[1] + g3[1] + preset.ribbon_rgb[1] * rib) * vig + dither)
                .clamp(0.0, 255.0) as u8;
            let b = ((preset.base[2] + g1[2] + g2[2] + g3[2] + preset.ribbon_rgb[2] * rib) * vig + dither)
                .clamp(0.0, 255.0) as u8;

            let i = row_off + x * 4;
            bgra[i] = b;
            bgra[i + 1] = g;
            bgra[i + 2] = r;
            bgra[i + 3] = 255;
        }
    }

    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        let wpath = wide(&path.to_string_lossy());
        stream.InitializeFromFilename(PCWSTR(wpath.as_ptr()), GENERIC_WRITE.0)?;

        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

        let mut frame = None;
        let mut props = None;
        encoder.CreateNewFrame(&mut frame, &mut props)?;
        let frame = frame.unwrap();
        frame.Initialize(props.as_ref())?;
        frame.SetSize(width, height)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WritePixels(height, width * 4, &bgra)?;
        frame.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_16_wallpaper_presets_are_valid() {
        assert_eq!(WALLPAPER_PRESETS.len(), 16);
        for p in WALLPAPER_PRESETS {
            assert!(!p.name_es.is_empty());
            assert!(!p.name_en.is_empty());
            assert!(p.glow1.3 > 0.1 && p.glow2.3 > 0.1 && p.glow3.3 > 0.1);
            let g = eval_glow(0.5, 0.5, p.glow1);
            assert!(g[0].is_finite() && g[1].is_finite() && g[2].is_finite());
        }
    }
}
