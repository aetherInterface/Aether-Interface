use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1RenderTarget, D2D1_BITMAP_PROPERTIES,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeMedianCut,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETDESKWALLPAPER,
};

use crate::config::wallpapers_dir;
use crate::gfx::{wide, GfxContext};

#[derive(Debug, Clone, Copy)]
pub struct WallpaperPreset {
    pub name_es: &'static str,
    pub name_en: &'static str,
    /// Bundled wallpaper file (inside `wallpapers/`), or `None` for procedural 4K silk-wave.
    pub asset_file: Option<&'static str>,
    pub base: [f32; 3],
    pub glow1: ([f32; 3], f32, f32, f32), // rgb, cx, cy, radius
    pub glow2: ([f32; 3], f32, f32, f32),
    pub glow3: ([f32; 3], f32, f32, f32),
    pub ribbon_rgb: [f32; 3],
    pub ribbon_phase: f32,
    pub accent_rgb: [u8; 3],
}

pub const WALLPAPER_PRESETS: &[WallpaperPreset] = &[
    // ── ROW 1–2: 8 bundled wallpapers ──
    WallpaperPreset {
        name_es: "Liquid Glass Cobalto",
        name_en: "Liquid Glass Cobalt",
        asset_file: Some("nb_01_obsidian_cobalt.jpg"),
        base: [5.0, 8.0, 18.0],
        glow1: ([32.0, 112.0, 255.0], 0.56, 0.42, 0.58),
        glow2: ([16.0, 56.0, 148.0], 0.24, 0.72, 0.54),
        glow3: ([112.0, 196.0, 255.0], 0.80, 0.24, 0.42),
        ribbon_rgb: [120.0, 192.0, 255.0],
        ribbon_phase: 0.3,
        accent_rgb: [64, 152, 255],
    },
    WallpaperPreset {
        name_es: "VisionOS Zafiro",
        name_en: "VisionOS Sapphire",
        asset_file: Some("nb_02_vision_sapphire.jpg"),
        base: [4.0, 14.0, 26.0],
        glow1: ([32.0, 186.0, 224.0], 0.68, 0.46, 0.58),
        glow2: ([16.0, 82.0, 148.0], 0.26, 0.62, 0.56),
        glow3: ([124.0, 232.0, 248.0], 0.84, 0.28, 0.40),
        ribbon_rgb: [110.0, 230.0, 248.0],
        ribbon_phase: 1.1,
        accent_rgb: [56, 198, 232],
    },
    WallpaperPreset {
        name_es: "Obsidiana Amatista",
        name_en: "Obsidian Amethyst",
        asset_file: Some("nb_03_obsidian_amethyst.jpg"),
        base: [10.0, 6.0, 18.0],
        glow1: ([168.0, 64.0, 245.0], 0.52, 0.46, 0.58),
        glow2: ([84.0, 32.0, 168.0], 0.24, 0.74, 0.54),
        glow3: ([220.0, 128.0, 255.0], 0.78, 0.28, 0.42),
        ribbon_rgb: [204.0, 124.0, 255.0],
        ribbon_phase: 1.9,
        accent_rgb: [176, 108, 255],
    },
    WallpaperPreset {
        name_es: "Titanio Solar",
        name_en: "Solar Titanium",
        asset_file: Some("nb_04_solar_titanium.jpg"),
        base: [14.0, 9.0, 6.0],
        glow1: ([242.0, 152.0, 56.0], 0.54, 0.48, 0.58),
        glow2: ([164.0, 74.0, 34.0], 0.26, 0.72, 0.54),
        glow3: ([255.0, 206.0, 118.0], 0.78, 0.30, 0.40),
        ribbon_rgb: [255.0, 192.0, 108.0],
        ribbon_phase: 2.7,
        accent_rgb: [246, 168, 72],
    },
    WallpaperPreset {
        name_es: "Aurora Esmeralda",
        name_en: "Emerald Aurora",
        asset_file: Some("nb_05_sequoia_emerald.jpg"),
        base: [4.0, 18.0, 14.0],
        glow1: ([38.0, 208.0, 134.0], 0.36, 0.46, 0.58),
        glow2: ([18.0, 118.0, 86.0], 0.72, 0.66, 0.56),
        glow3: ([124.0, 244.0, 184.0], 0.20, 0.24, 0.40),
        ribbon_rgb: [108.0, 242.0, 178.0],
        ribbon_phase: 3.5,
        accent_rgb: [56, 218, 146],
    },
    WallpaperPreset {
        name_es: "Sakura Crepúsculo",
        name_en: "Twilight Sakura",
        asset_file: Some("nb_06_twilight_sakura.jpg"),
        base: [20.0, 6.0, 16.0],
        glow1: ([240.0, 78.0, 178.0], 0.64, 0.44, 0.58),
        glow2: ([132.0, 32.0, 108.0], 0.26, 0.66, 0.56),
        glow3: ([255.0, 152.0, 216.0], 0.80, 0.26, 0.40),
        ribbon_rgb: [255.0, 144.0, 208.0],
        ribbon_phase: 4.3,
        accent_rgb: [244, 108, 186],
    },
    WallpaperPreset {
        name_es: "Rubí Obsidiana",
        name_en: "Obsidian Ruby",
        asset_file: Some("nb_07_crimson_ember.jpg"),
        base: [16.0, 5.0, 9.0],
        glow1: ([236.0, 52.0, 96.0], 0.52, 0.48, 0.58),
        glow2: ([132.0, 22.0, 52.0], 0.24, 0.72, 0.54),
        glow3: ([255.0, 128.0, 156.0], 0.76, 0.28, 0.40),
        ribbon_rgb: [255.0, 104.0, 136.0],
        ribbon_phase: 5.0,
        accent_rgb: [255, 76, 112],
    },
    WallpaperPreset {
        name_es: "Titanio Ártico",
        name_en: "Arctic Titanium",
        asset_file: Some("nb_08_arctic_titanium.jpg"),
        base: [8.0, 9.0, 12.0],
        glow1: ([152.0, 162.0, 178.0], 0.54, 0.44, 0.60),
        glow2: ([68.0, 74.0, 86.0], 0.24, 0.74, 0.54),
        glow3: ([216.0, 224.0, 238.0], 0.78, 0.26, 0.44),
        ribbon_rgb: [212.0, 220.0, 236.0],
        ribbon_phase: 0.9,
        accent_rgb: [196, 206, 224],
    },
    // ── ROW 3–4: 8 Native Procedural 4K Silk-Wave Presets (0 KB disk footprint!) ──
    WallpaperPreset {
        name_es: "Nebulosa Medianoche",
        name_en: "Midnight Nebula",
        asset_file: None,
        base: [7.0, 9.0, 21.0],
        glow1: ([166.0, 46.0, 148.0], 0.84, 0.16, 0.56),
        glow2: ([38.0, 74.0, 178.0], 0.52, 0.62, 0.56),
        glow3: ([24.0, 34.0, 96.0], 0.12, 0.84, 0.52),
        ribbon_rgb: [195.0, 118.0, 255.0],
        ribbon_phase: 0.4,
        accent_rgb: [138, 112, 245],
    },
    WallpaperPreset {
        name_es: "Brasa Solar",
        name_en: "Solar Ember",
        asset_file: None,
        base: [16.0, 9.0, 12.0],
        glow1: ([232.0, 96.0, 44.0], 0.80, 0.18, 0.56),
        glow2: ([152.0, 34.0, 76.0], 0.34, 0.62, 0.56),
        glow3: ([78.0, 28.0, 48.0], 0.10, 0.24, 0.46),
        ribbon_rgb: [255.0, 152.0, 82.0],
        ribbon_phase: 2.0,
        accent_rgb: [242, 126, 68],
    },
    WallpaperPreset {
        name_es: "Cristal Ártico",
        name_en: "Arctic Prism",
        asset_file: None,
        base: [9.0, 15.0, 28.0],
        glow1: ([92.0, 178.0, 250.0], 0.22, 0.22, 0.58),
        glow2: ([74.0, 104.0, 218.0], 0.78, 0.64, 0.56),
        glow3: ([142.0, 216.0, 255.0], 0.50, 0.12, 0.42),
        ribbon_rgb: [158.0, 224.0, 255.0],
        ribbon_phase: 2.8,
        accent_rgb: [108, 184, 252],
    },
    WallpaperPreset {
        name_es: "Abismo Oceánico",
        name_en: "Ocean Caustics",
        asset_file: None,
        base: [4.0, 11.0, 24.0],
        glow1: ([16.0, 140.0, 206.0], 0.72, 0.28, 0.56),
        glow2: ([14.0, 72.0, 152.0], 0.26, 0.60, 0.56),
        glow3: ([38.0, 202.0, 218.0], 0.16, 0.14, 0.42),
        ribbon_rgb: [82.0, 224.0, 248.0],
        ribbon_phase: 4.4,
        accent_rgb: [52, 182, 230],
    },
    WallpaperPreset {
        name_es: "Violeta Neón",
        name_en: "Cyber Violet",
        asset_file: None,
        base: [10.0, 6.0, 22.0],
        glow1: ([192.0, 48.0, 228.0], 0.26, 0.24, 0.56),
        glow2: ([46.0, 128.0, 245.0], 0.78, 0.70, 0.56),
        glow3: ([240.0, 72.0, 164.0], 0.82, 0.18, 0.42),
        ribbon_rgb: [220.0, 110.0, 255.0],
        ribbon_phase: 1.7,
        accent_rgb: [196, 98, 250],
    },
    WallpaperPreset {
        name_es: "Duna Dorada",
        name_en: "Golden Dune",
        asset_file: None,
        base: [16.0, 12.0, 9.0],
        glow1: ([228.0, 168.0, 68.0], 0.74, 0.26, 0.58),
        glow2: ([148.0, 86.0, 38.0], 0.26, 0.72, 0.56),
        glow3: ([246.0, 196.0, 106.0], 0.18, 0.20, 0.40),
        ribbon_rgb: [255.0, 212.0, 124.0],
        ribbon_phase: 2.5,
        accent_rgb: [238, 182, 84],
    },
    WallpaperPreset {
        name_es: "Carbono OLED",
        name_en: "Carbon OLED",
        asset_file: None,
        base: [3.0, 4.0, 7.0],
        glow1: ([42.0, 74.0, 132.0], 0.50, 0.22, 0.52),
        glow2: ([20.0, 28.0, 48.0], 0.18, 0.78, 0.50),
        glow3: ([78.0, 128.0, 216.0], 0.86, 0.76, 0.36),
        ribbon_rgb: [128.0, 174.0, 248.0],
        ribbon_phase: 0.2,
        accent_rgb: [96, 152, 245],
    },
    WallpaperPreset {
        name_es: "Eclipse Solar",
        name_en: "Solar Eclipse",
        asset_file: None,
        base: [6.0, 4.0, 5.0],
        glow1: ([248.0, 142.0, 28.0], 0.50, 0.42, 0.50),
        glow2: ([138.0, 46.0, 18.0], 0.20, 0.78, 0.48),
        glow3: ([255.0, 206.0, 92.0], 0.80, 0.26, 0.34),
        ribbon_rgb: [255.0, 188.0, 74.0],
        ribbon_phase: 4.8,
        accent_rgb: [255, 162, 42],
    },
];

/// Resolves a bundled wallpaper asset across MSI install dir, dev repo dir, or AppData.
pub fn resolve_bundled_wallpaper_path(asset_file: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidates = [
                dir.join("wallpapers").join(asset_file),
                dir.join("assets").join("wallpapers").join(asset_file),
                dir.join("..").join("..").join("assets").join("wallpapers").join(asset_file),
            ];
            for c in candidates {
                if c.exists() {
                    return Some(c);
                }
            }
        }
    }
    let cwd_c = Path::new("assets").join("wallpapers").join(asset_file);
    if cwd_c.exists() {
        return Some(cwd_c);
    }
    let app_c = wallpapers_dir().join(asset_file);
    if app_c.exists() {
        return Some(app_c);
    }
    None
}

/// Decodes a compact `240×135` Direct2D preview thumbnail for Settings gallery (0 MB when Settings is closed!).
pub fn load_wallpaper_thumb_bitmap(
    gfx: &GfxContext,
    d2d: &ID2D1RenderTarget,
    asset_file: &str,
) -> Option<ID2D1Bitmap> {
    let path = resolve_bundled_wallpaper_path(asset_file)?;
    let wpath = wide(&path.to_string_lossy());
    unsafe {
        let dec = gfx
            .wic
            .CreateDecoderFromFilename(
                PCWSTR(wpath.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let scaler = gfx.wic.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, 240, 135, WICBitmapInterpolationModeFant)
            .ok()?;
        let conv = gfx.wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )
        .ok()?;
        let mut buf = vec![0u8; 240 * 135 * 4];
        conv.CopyPixels(std::ptr::null(), 240 * 4, &mut buf).ok()?;
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        d2d.CreateBitmap(
            D2D_SIZE_U { width: 240, height: 135 },
            Some(buf.as_ptr() as *const _),
            240 * 4,
            &props,
        )
        .ok()
    }
}

static WALLPAPER_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static WALLPAPER_APPLY: std::sync::Mutex<()> = std::sync::Mutex::new(());

// A cache is usable only after the PNG encoder has finished writing it.
fn complete_png(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return false; };
    complete_png_stream(file)
}

fn complete_png_stream(mut file: impl std::io::Read + std::io::Seek) -> bool {
    use std::io::SeekFrom;
    let mut header = [0u8; 8];
    let mut end = [0u8; 12];
    file.read_exact(&mut header).is_ok() && header == *b"\x89PNG\r\n\x1a\n"
        && file.seek(SeekFrom::End(-12)).is_ok()
        && file.read_exact(&mut end).is_ok() && end == *b"\0\0\0\0IEND\xaeB\x60\x82"
}

pub fn is_current_request(request: u64) -> bool {
    WALLPAPER_REQUEST.load(std::sync::atomic::Ordering::SeqCst) == request
}

fn apply_requested_wallpaper(path: &Path, request: u64) -> Option<bool> {
    let _guard = WALLPAPER_APPLY.lock().unwrap_or_else(|e| e.into_inner());
    if !is_current_request(request) { return None; }
    let applied = apply_wallpaper_file_inner(&path.to_string_lossy());
    if !applied {
        crate::diagnostics::log(&format!("Wallpaper could not be applied: {}", path.display()));
    }
    Some(applied)
}

/// Prepare wallpapers off the UI thread. Only the newest request may apply.
pub fn apply_preset_wallpaper_async(index: usize, host: isize) -> bool {
    let Some(&preset) = WALLPAPER_PRESETS.get(index) else { return false; };
    let source = match preset.asset_file {
        Some(name) => match resolve_bundled_wallpaper_path(name) {
            Some(path) => Some(path),
            None => return false,
        },
        None => None,
    };
    let request = WALLPAPER_REQUEST.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let cache = if let Some(name) = preset.asset_file {
        let Some(stem) = Path::new(name).file_stem() else { return false; };
        let stem = stem.to_string_lossy();
        wallpapers_dir().join(format!("{stem}_4k_uhd_v5.png"))
    } else {
        wallpapers_dir().join(format!("aether_silk_v4_{index}_3840x2160.png"))
    };
    std::thread::spawn(move || {
        let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        if !initialized {
            crate::diagnostics::log("Wallpaper COM initialization failed");
            crate::publish_work_result(host, crate::WorkResult::Wallpaper { index, request, applied: false });
            return;
        }
        if !complete_png(&cache) {
            let tmp = cache.with_extension(format!("{request}.{}.tmp", std::process::id()));
            let generated = if let Some(src) = source.as_ref() {
                transcode_to_lossless_png(src, &tmp).is_ok()
            } else {
                render_silk_preset_png(&preset, &tmp, 3840, 2160).is_ok()
            };
            if generated && complete_png(&tmp) {
                let _ = std::fs::rename(&tmp, &cache);
            }
            let _ = std::fs::remove_file(&tmp);
        }
        let applied = if complete_png(&cache) {
            apply_requested_wallpaper(&cache, request)
        } else if let Some(src) = source {
            apply_requested_wallpaper(&src, request)
        } else {
            crate::diagnostics::log("Wallpaper generation failed");
            Some(false)
        };
        if let Some(applied) = applied {
            crate::publish_work_result(host, crate::WorkResult::Wallpaper { index, request, applied });
        }
        unsafe { CoUninitialize(); }
    });
    true
}
/// Decodes a high-res JPEG wallpaper via WIC and writes an uncompressed/lossless PNG so Windows applies razor-sharp 4K pixels.
fn transcode_to_lossless_png(src: &Path, dst: &Path) -> windows::core::Result<()> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let wsrc = wide(&src.to_string_lossy());
        let dec = wic.CreateDecoderFromFilename(
            PCWSTR(wsrc.as_ptr()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnLoad,
        )?;
        let frame_in = dec.GetFrame(0)?;
        let mut w = 0u32;
        let mut h = 0u32;
        frame_in.GetSize(&mut w, &mut h)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(
            &frame_in,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )?;
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;

        let stream = wic.CreateStream()?;
        let wdst = wide(&dst.to_string_lossy());
        stream.InitializeFromFilename(PCWSTR(wdst.as_ptr()), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame_out = None;
        let mut props = None;
        encoder.CreateNewFrame(&mut frame_out, &mut props)?;
        let frame_out = frame_out.ok_or_else(windows::core::Error::from_win32)?;
        frame_out.Initialize(props.as_ref())?;
        frame_out.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame_out.SetPixelFormat(&mut fmt)?;
        frame_out.WritePixels(h, w * 4, &bgra)?;
        frame_out.Commit()?;
        encoder.Commit()?;
    }
    Ok(())
}

/// Forces Windows 10/11 desktop wallpaper engine to Fill mode with 100% quality (disables blurry 85% JPEG compression!).
fn configure_windows_4k_wallpaper_quality() {
    unsafe {
        let sub = wide(r"Control Panel\Desktop");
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
        .is_ok()
        {
            let q: u32 = 100;
            let k_q = wide("JPEGImportQuality");
            let _ = RegSetValueExW(hkey, PCWSTR(k_q.as_ptr()), 0, REG_DWORD, Some(&q.to_le_bytes()));

            let k_style = wide("WallpaperStyle");
            let v_style = wide("10"); // Fill (aspect-preserving 4K crop)
            let style_bytes = std::slice::from_raw_parts(v_style.as_ptr() as *const u8, v_style.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(k_style.as_ptr()), 0, REG_SZ, Some(style_bytes));

            let k_tile = wide("TileWallpaper");
            let v_tile = wide("0");
            let tile_bytes = std::slice::from_raw_parts(v_tile.as_ptr() as *const u8, v_tile.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(k_tile.as_ptr()), 0, REG_SZ, Some(tile_bytes));

            let _ = RegCloseKey(hkey);
        }
    }
}

pub fn apply_wallpaper_file(path: &str) -> bool {
    let _guard = WALLPAPER_APPLY.lock().unwrap_or_else(|e| e.into_inner());
    WALLPAPER_REQUEST.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    apply_wallpaper_file_inner(path)
}

fn apply_wallpaper_file_inner(path: &str) -> bool {
    if path.is_empty() || !Path::new(path).exists() {
        return false;
    }
    configure_windows_4k_wallpaper_quality();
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

            let d1 = ny - w1_y[x];
            let d2 = ny - w2_y[x];
            let silk1 = (-d1 * d1 / 0.0115).exp() * 0.34;
            let silk2 = (-d2 * d2 / 0.0185).exp() * 0.24;
            let crest = (-d1 * d1 / 0.0014).exp() * 0.14;
            let rib = silk1 + silk2 + crest;

            let vx = (nx - 0.5) * 1.15;
            let vy = (ny - 0.5) * 1.15;
            let vig = (1.0 - (vx * vx + vy * vy) * 0.26).clamp(0.72, 1.0);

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
        let frame = frame.ok_or_else(windows::core::Error::from_win32)?;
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
    fn incomplete_wallpaper_cache_is_rejected() {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        assert!(!complete_png_stream(std::io::Cursor::new(&bytes)));
        bytes.extend_from_slice(b"\0\0\0\0IEND\xaeB\x60\x82");
        assert!(complete_png_stream(std::io::Cursor::new(&bytes)));
        bytes.pop();
        assert!(!complete_png_stream(std::io::Cursor::new(&bytes)));
    }

    #[test]
    fn all_16_wallpaper_presets_are_valid() {
        assert_eq!(WALLPAPER_PRESETS.len(), 16);
        let nb_count = WALLPAPER_PRESETS.iter().filter(|p| p.asset_file.is_some()).count();
        assert_eq!(nb_count, 8);
        for p in WALLPAPER_PRESETS {
            assert!(!p.name_es.is_empty());
            assert!(!p.name_en.is_empty());
            assert!(p.glow1.3 > 0.1 && p.glow2.3 > 0.1 && p.glow3.3 > 0.1);
            let g = eval_glow(0.5, 0.5, p.glow1);
            assert!(g[0].is_finite() && g[1].is_finite() && g[2].is_finite());
        }
    }

    #[test]
    fn wallpaper_preset_names_are_unique_and_accent_rgb_non_black() {
        let mut seen = std::collections::HashSet::new();
        for p in WALLPAPER_PRESETS {
            assert!(seen.insert(p.name_en), "duplicate wallpaper name: {}", p.name_en);
            let [r, g, b] = p.accent_rgb;
            assert!(r as u32 + g as u32 + b as u32 > 30);
        }
    }
}
