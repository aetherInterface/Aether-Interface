//! Centralized Design System for Aether Interface v7.
//!
//! Single source of truth for spacing rhythm, corner radii, typographic hierarchy,
//! semantic glass surface tokens, and crisp multi-line text truncation across every
//! surface (Menu Bar, Dock, Desktop Icons, Widgets, Spotlight, Launchpad, Settings).

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::gfx::rgba;

// ── Spacing Rhythm (4 px base grid) ───────────────────────────────────────────
#[allow(dead_code)]
pub const SP_4: f32 = 4.0;
#[allow(dead_code)]
pub const SP_8: f32 = 8.0;
#[allow(dead_code)]
pub const SP_12: f32 = 12.0;
#[allow(dead_code)]
pub const SP_16: f32 = 16.0;
#[allow(dead_code)]
pub const SP_20: f32 = 20.0;
#[allow(dead_code)]
pub const SP_24: f32 = 24.0;

/// Uniform visual gap (in DIPs) between desktop widget card edges when snapping or laying out defaults.
pub const WIDGET_CARD_GAP_DIP: f32 = 16.0;

// ── Corner Radii ──────────────────────────────────────────────────────────────
#[allow(dead_code)]
pub const RADIUS_CHIP: f32 = 7.0;
#[allow(dead_code)]
pub const RADIUS_PILL: f32 = 10.0;
#[allow(dead_code)]
pub const RADIUS_SHEET: f32 = 20.0;
#[allow(dead_code)]
pub const RADIUS_PANEL: f32 = 22.0;
#[allow(dead_code)]
pub const RADIUS_CARD: f32 = 24.0;

// ── Typographic Scale (Segoe UI Variable / DirectWrite) ───────────────────────
#[allow(dead_code)]
pub const FONT_MICRO: f32 = 10.0;
#[allow(dead_code)]
pub const FONT_CAPTION: f32 = 11.0;
/// Compact chips inside the top Menu Bar (weather, telemetry, now-playing).
pub const FONT_BAR_CHIP: f32 = 11.5;
/// Unified baseline size for all Menu Bar items (active app, menus, date & clock).
pub const FONT_BAR: f32 = 12.5;
#[allow(dead_code)]
pub const FONT_BODY: f32 = 13.0;
#[allow(dead_code)]
pub const FONT_SUBHEAD: f32 = 14.5;
#[allow(dead_code)]
pub const FONT_TITLE: f32 = 17.0;
#[allow(dead_code)]
pub const FONT_LARGE_TITLE: f32 = 22.0;
#[allow(dead_code)]
pub const FONT_HERO: f32 = 28.0;

/// Semantic foreground, divider, and glass sheen tokens adapting cleanly to Light & Dark mode.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct SurfaceTokens {
    pub fg_primary: D2D1_COLOR_F,
    pub fg_secondary: D2D1_COLOR_F,
    pub fg_muted: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub hover_fill: D2D1_COLOR_F,
    pub rim_top: f32,
    pub rim_mid: f32,
    pub rim_bottom: f32,
}

impl SurfaceTokens {
    pub fn for_theme(light: bool) -> Self {
        if light {
            Self {
                fg_primary: rgba(16, 20, 30, 0.94),
                fg_secondary: rgba(16, 20, 30, 0.72),
                fg_muted: rgba(24, 30, 44, 0.54),
                divider: rgba(0, 0, 0, 0.09),
                hover_fill: rgba(0, 0, 0, 0.075),
                rim_top: 0.88,
                rim_mid: 0.36,
                rim_bottom: 0.50,
            }
        } else {
            Self {
                fg_primary: rgba(255, 255, 255, 0.96),
                fg_secondary: rgba(255, 255, 255, 0.78),
                fg_muted: rgba(255, 255, 255, 0.54),
                divider: rgba(255, 255, 255, 0.13),
                hover_fill: rgba(255, 255, 255, 0.14),
                rim_top: 0.44,
                rim_mid: 0.13,
                rim_bottom: 0.24,
            }
        }
    }
}

/// Formats a desktop icon (or card) label into **at most 2 balanced lines** that strictly fit
/// within `max_width` according to the caller's `measure_width` function, appending an authentic
/// macOS ellipsis (`…`) when truncated so a 3rd line can NEVER clip half-way off the bottom edge!
///
/// Returns `(formatted_text, line_count)` where `line_count` is `1` or `2`.
pub fn fit_two_line_label<F>(text: &str, max_width: f32, mut measure_width: F) -> (String, usize)
where
    F: FnMut(&str) -> f32,
{
    let cleaned = text.trim();
    if cleaned.is_empty() {
        return (String::new(), 1);
    }
    let limit = max_width.max(24.0);

    // Fast path: fits comfortably on 1 line!
    if measure_width(cleaned) <= limit {
        return (cleaned.to_string(), 1);
    }

    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() <= 1 {
        // Single very long token (e.g. "SuperLongFilenameWithoutSpaces.exe"): split cleanly into 2 lines + ellipsis
        let chars: Vec<char> = cleaned.chars().collect();
        let mut split_at = chars.len();
        for i in 1..=chars.len() {
            let prefix: String = chars[..i].iter().collect();
            if measure_width(&prefix) > limit {
                split_at = i.saturating_sub(1).max(1);
                break;
            }
        }
        let line1: String = chars[..split_at].iter().collect();
        let rest: String = chars[split_at..].iter().collect();
        if rest.is_empty() {
            return (line1, 1);
        }
        let line2 = truncate_with_ellipsis(&rest, limit, &mut measure_width);
        return (format!("{line1}\n{line2}"), 2);
    }

    // Greedily pack words onto line 1 while they fit
    let mut line1 = String::new();
    let mut idx = 0usize;
    while idx < words.len() {
        let candidate = if line1.is_empty() {
            words[idx].to_string()
        } else {
            format!("{line1} {}", words[idx])
        };
        if measure_width(&candidate) <= limit {
            line1 = candidate;
            idx += 1;
        } else if line1.is_empty() {
            // Even the first word exceeds line width: break it cleanly across lines
            let chars: Vec<char> = words[idx].chars().collect();
            let mut split_at = chars.len();
            for i in 1..=chars.len() {
                let prefix: String = chars[..i].iter().collect();
                if measure_width(&prefix) > limit {
                    split_at = i.saturating_sub(1).max(1);
                    break;
                }
            }
            line1 = chars[..split_at].iter().collect();
            let tail_word: String = chars[split_at..].iter().collect();
            let mut remainder = tail_word;
            for w in &words[idx + 1..] {
                if !remainder.is_empty() {
                    remainder.push(' ');
                }
                remainder.push_str(w);
            }
            let line2 = truncate_with_ellipsis(&remainder, limit, &mut measure_width);
            return (format!("{line1}\n{line2}"), 2);
        } else {
            break;
        }
    }

    if idx >= words.len() {
        return (line1, 1);
    }

    let remainder = words[idx..].join(" ");
    let line2 = truncate_with_ellipsis(&remainder, limit, &mut measure_width);
    (format!("{line1}\n{line2}"), 2)
}

fn truncate_with_ellipsis<F>(text: &str, max_width: f32, measure_width: &mut F) -> String
where
    F: FnMut(&str) -> f32,
{
    if measure_width(text) <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        while candidate.ends_with(' ') {
            candidate.pop();
        }
        candidate.push('…');
        if measure_width(&candidate) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo.max(1)].iter().collect();
    while out.ends_with(' ') && out.len() > 1 {
        out.pop();
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mono_width(s: &str) -> f32 {
        s.chars().count() as f32 * 6.5
    }

    #[test]
    fn short_label_stays_single_line() {
        let (out, lines) = fit_two_line_label("Steam", 84.0, mono_width);
        assert_eq!(out, "Steam");
        assert_eq!(lines, 1);
    }

    #[test]
    fn long_three_word_label_wraps_to_two_lines_with_ellipsis() {
        // Simulates "HidHide Configuration Client" inside an 82 DIP icon box!
        let (out, lines) = fit_two_line_label("HidHide Configuration Client", 82.0, mono_width);
        assert_eq!(lines, 2);
        let parts: Vec<&str> = out.split('\n').collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0], "HidHide");
        assert!(parts[1].ends_with('…'), "line 2 should end with ellipsis: {}", parts[1]);
        assert!(mono_width(parts[1]) <= 82.0, "line 2 must strictly fit max_width");
    }

    #[test]
    fn single_very_long_word_wraps_and_ellipsizes_cleanly() {
        let (out, lines) =
            fit_two_line_label("SuperLongApplicationNameWithoutSpaces", 78.0, mono_width);
        assert_eq!(lines, 2);
        let parts: Vec<&str> = out.split('\n').collect();
        assert_eq!(parts.len(), 2);
        assert!(mono_width(parts[0]) <= 78.0);
        assert!(mono_width(parts[1]) <= 78.0);
        assert!(parts[1].ends_with('…'));
    }

    #[test]
    fn surface_tokens_have_distinct_light_and_dark_contrast() {
        let dark = SurfaceTokens::for_theme(false);
        let light = SurfaceTokens::for_theme(true);
        assert!(dark.fg_primary.r > 0.9);
        assert!(light.fg_primary.r < 0.2);
    }
}
