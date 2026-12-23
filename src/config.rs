// pinentry-gpui - a native GPUI pinentry for Wayland
// Copyright (C) 2026 Seth Digerati
//
// This file is part of pinentry-gpui.
//
// pinentry-gpui is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// pinentry-gpui is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with pinentry-gpui.  If not, see <https://www.gnu.org/licenses/>.

//! Optional user appearance configuration.
//!
//! A config file is entirely opt-in: when it is missing or invalid the
//! built-in defaults reproduce the original appearance exactly. Values are
//! validated and clamped so a bad config can never break the prompt, and
//! nothing here is ever logged. Precedence (low to high): built-in
//! defaults, config file, recognized environment variables
//! (`PINENTRY_GPUI_THEME`, `PINENTRY_GPUI_ICON`).

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Theme {
    pub bg: u32,
    pub text: u32,
    pub field_bg: u32,
    pub border: u32,
    pub error: u32,
    pub button_bg: u32,
    pub button_hover: u32,
    pub primary_bg: u32,
    pub primary_hover: u32,
    pub quality_track: u32,
    pub icon: u32,
}

pub(crate) const THEME_LIGHT: Theme = Theme {
    bg: 0xf4f4f6ff,
    text: 0x16181dff,
    field_bg: 0xffffffff,
    border: 0x9a9da6ff,
    error: 0xc22e2eff,
    button_bg: 0xe8e9edff,
    button_hover: 0xdcdfe7ff,
    primary_bg: 0x2f6fedff,
    primary_hover: 0x2a63d6ff,
    quality_track: 0xd8dbe2ff,
    icon: 0x2f6fedff,
};

pub(crate) const THEME_DARK: Theme = Theme {
    bg: 0x0f1115ff,
    text: 0xe8e9edff,
    field_bg: 0x080a0dff,
    border: 0x3d434dff,
    error: 0xff6b6bff,
    button_bg: 0x1f2228ff,
    button_hover: 0x2a2e36ff,
    primary_bg: 0x2f6fedff,
    primary_hover: 0x4584ffff,
    quality_track: 0x22262dff,
    icon: 0x8ab4ffff,
};

const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_ICON_BYTES: u64 = 256 * 1024;
const MIN_TEXT_CONTRAST: f32 = 3.0;

#[derive(Clone)]
pub(crate) struct UiConfig {
    pub theme: Theme,
    pub font_family: Option<String>,
    pub font_scale: f32,
    pub padding_px: f32,
    pub gap_px: f32,
    pub field_px: f32,
    pub field_py: f32,
    pub width_px: f32,
    pub height_px: f32,
    pub quality_extra_px: f32,
    pub icon_size_px: f32,
    pub show_icon: bool,
    /// User-supplied SVG bytes when `icon_path` resolved to a valid file.
    pub icon_svg: Option<Vec<u8>>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: THEME_LIGHT,
            font_family: None,
            font_scale: 1.0,
            padding_px: 10.0,
            gap_px: 6.0,
            field_px: 6.0,
            field_py: 3.0,
            width_px: 560.0,
            height_px: 200.0,
            quality_extra_px: 50.0,
            icon_size_px: 24.0,
            show_icon: false,
            icon_svg: None,
        }
    }
}

const COLOR_KEYS: [&str; 11] = [
    "color_bg",
    "color_text",
    "color_field_bg",
    "color_border",
    "color_error",
    "color_button_bg",
    "color_button_hover",
    "color_primary_bg",
    "color_primary_hover",
    "color_quality_track",
    "color_icon",
];

#[derive(Default)]
struct RawConfig {
    theme_dark: Option<bool>,
    colors: [Option<u32>; 11],
    font_family: Option<String>,
    font_scale: Option<f32>,
    padding_px: Option<f32>,
    gap_px: Option<f32>,
    field_px: Option<f32>,
    field_py: Option<f32>,
    width_px: Option<f32>,
    height_px: Option<f32>,
    quality_extra_px: Option<f32>,
    icon_size_px: Option<f32>,
    show_icon: Option<bool>,
    icon_path: Option<String>,
}

fn set_color(theme: &mut Theme, idx: usize, value: u32) {
    match idx {
        0 => theme.bg = value,
        1 => theme.text = value,
        2 => theme.field_bg = value,
        3 => theme.border = value,
        4 => theme.error = value,
        5 => theme.button_bg = value,
        6 => theme.button_hover = value,
        7 => theme.primary_bg = value,
        8 => theme.primary_hover = value,
        9 => theme.quality_track = value,
        _ => theme.icon = value,
    }
}

/// Parses `#RRGGBB` or `#RRGGBBAA`; alpha is forced opaque.
fn parse_hex_color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 && hex.len() != 8 {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    let rgb = if hex.len() == 8 { v >> 8 } else { v };
    Some((rgb << 8) | 0xff)
}

fn parse_clamped(s: &str, min: f32, max: f32) -> Option<f32> {
    let v: f32 = s.parse().ok()?;
    if v.is_finite() {
        Some(v.clamp(min, max))
    } else {
        None
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" | "on" | "yes" => Some(true),
        "false" | "0" | "off" | "no" => Some(false),
        _ => None,
    }
}

fn valid_font_family(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty()
        || s.chars().count() > 64
        || s.chars().any(|c| c.is_control() || c == '/' || c == '\\')
    {
        return None;
    }
    Some(s.to_string())
}

fn parse_config_str(text: &str) -> RawConfig {
    let mut raw = RawConfig::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if let Some(idx) = COLOR_KEYS.iter().position(|k| *k == key) {
            if let Some(c) = parse_hex_color(value) {
                raw.colors[idx] = Some(c);
            }
            continue;
        }
        match key.as_str() {
            "theme" => {
                raw.theme_dark = match value.to_ascii_lowercase().as_str() {
                    "dark" => Some(true),
                    "light" => Some(false),
                    _ => raw.theme_dark,
                };
            }
            "font_family" => {
                if let Some(f) = valid_font_family(value) {
                    raw.font_family = Some(f);
                }
            }
            "font_scale" => raw.font_scale = parse_clamped(value, 0.8, 1.5),
            "padding_px" => raw.padding_px = parse_clamped(value, 4.0, 32.0),
            "gap_px" => raw.gap_px = parse_clamped(value, 2.0, 24.0),
            "field_px" => raw.field_px = parse_clamped(value, 2.0, 24.0),
            "field_py" => raw.field_py = parse_clamped(value, 1.0, 16.0),
            "width_px" => raw.width_px = parse_clamped(value, 340.0, 1600.0),
            "height_px" => raw.height_px = parse_clamped(value, 200.0, 1200.0),
            "quality_extra_px" => raw.quality_extra_px = parse_clamped(value, 0.0, 200.0),
            "icon_size_px" => raw.icon_size_px = parse_clamped(value, 16.0, 64.0),
            "show_icon" => raw.show_icon = parse_bool(value),
            "icon_path" => {
                if value.starts_with('/') {
                    raw.icon_path = Some(value.to_string());
                }
            }
            _ => {}
        }
    }
    raw
}

fn relative_luminance(rgba: u32) -> f32 {
    let lin = |c: u32| {
        let c = (c as f32) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let r = lin((rgba >> 24) & 0xff);
    let g = lin((rgba >> 16) & 0xff);
    let b = lin((rgba >> 8) & 0xff);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Keeps text readable: rejects a text color that clashes with its
/// surfaces, then surface colors that still clash with the base text.
/// Also guards the primary button, whose label is always white.
fn guard_contrast(theme: &mut Theme, base: &Theme) {
    // Primary buttons always use a white label (guarded separately below),
    // so theme.text is only checked against the surfaces it renders on.
    let surfaces = [theme.bg, theme.field_bg, theme.button_bg];
    if surfaces
        .iter()
        .any(|&s| contrast(theme.text, s) < MIN_TEXT_CONTRAST)
    {
        theme.text = base.text;
    }
    if contrast(theme.text, theme.bg) < MIN_TEXT_CONTRAST {
        theme.bg = base.bg;
    }
    if contrast(theme.text, theme.field_bg) < MIN_TEXT_CONTRAST {
        theme.field_bg = base.field_bg;
    }
    if contrast(theme.text, theme.button_bg) < MIN_TEXT_CONTRAST {
        theme.button_bg = base.button_bg;
    }
    if contrast(0xffffffff, theme.primary_bg) < MIN_TEXT_CONTRAST {
        theme.primary_bg = base.primary_bg;
        theme.primary_hover = base.primary_hover;
    }
}

fn load_icon_svg(path: &str) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_ICON_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let head_len = bytes.len().min(1024);
    let head = String::from_utf8_lossy(&bytes[..head_len]).to_ascii_lowercase();
    if head.contains("<svg") {
        Some(bytes)
    } else {
        None
    }
}

fn resolve(raw: &RawConfig, env_dark: Option<bool>, env_icon: Option<bool>) -> UiConfig {
    let base_dark = env_dark.or(raw.theme_dark).unwrap_or(false);
    let base = if base_dark { THEME_DARK } else { THEME_LIGHT };
    let mut theme = base;
    for (idx, color) in raw.colors.iter().enumerate() {
        if let Some(c) = color {
            set_color(&mut theme, idx, *c);
        }
    }
    guard_contrast(&mut theme, &base);
    let mut cfg = UiConfig {
        theme,
        font_family: raw.font_family.clone(),
        show_icon: env_icon.or(raw.show_icon).unwrap_or(false),
        icon_svg: None,
        ..UiConfig::default()
    };
    if let Some(v) = raw.font_scale {
        cfg.font_scale = v;
    }
    if let Some(v) = raw.padding_px {
        cfg.padding_px = v;
    }
    if let Some(v) = raw.gap_px {
        cfg.gap_px = v;
    }
    if let Some(v) = raw.field_px {
        cfg.field_px = v;
    }
    if let Some(v) = raw.field_py {
        cfg.field_py = v;
    }
    if let Some(v) = raw.width_px {
        cfg.width_px = v;
    }
    if let Some(v) = raw.height_px {
        cfg.height_px = v;
    }
    if let Some(v) = raw.quality_extra_px {
        cfg.quality_extra_px = v;
    }
    if let Some(v) = raw.icon_size_px {
        cfg.icon_size_px = v;
    }
    if cfg.show_icon {
        if let Some(path) = &raw.icon_path {
            cfg.icon_svg = load_icon_svg(path);
        }
    }
    cfg
}

fn env_theme_dark() -> Option<bool> {
    match std::env::var("PINENTRY_GPUI_THEME")
        .map(|v| v.to_ascii_lowercase())
        .as_deref()
    {
        Ok("dark") => Some(true),
        Ok("light") => Some(false),
        _ => None,
    }
}

fn env_show_icon() -> Option<bool> {
    match std::env::var("PINENTRY_GPUI_ICON")
        .map(|v| v.to_ascii_lowercase())
        .as_deref()
    {
        Ok("1") | Ok("true") | Ok("on") | Ok("yes") => Some(true),
        Ok("0") | Ok("false") | Ok("off") | Ok("no") => Some(false),
        _ => None,
    }
}

fn config_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PINENTRY_GPUI_CONFIG") {
        let pb = PathBuf::from(&p);
        if pb.is_absolute() {
            return Some(pb);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let pb = PathBuf::from(&xdg);
        if pb.is_absolute() {
            return Some(pb.join("pinentry-gpui").join("config.conf"));
        }
    }
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join(".config")
            .join("pinentry-gpui")
            .join("config.conf")
    })
}

fn read_config_file(path: &std::path::Path) -> Option<RawConfig> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CONFIG_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(parse_config_str(&text))
}

impl UiConfig {
    pub(crate) fn load() -> Self {
        let raw = config_path()
            .and_then(|p| read_config_file(&p))
            .unwrap_or_default();
        resolve(&raw, env_theme_dark(), env_show_icon())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_defaults(cfg: &UiConfig) {
        assert_eq!(cfg.theme, THEME_LIGHT);
        assert_eq!(cfg.font_family, None);
        assert_eq!(cfg.font_scale, 1.0);
        assert_eq!(cfg.padding_px, 10.0);
        assert_eq!(cfg.gap_px, 6.0);
        assert_eq!(cfg.field_px, 6.0);
        assert_eq!(cfg.field_py, 3.0);
        assert_eq!(cfg.width_px, 560.0);
        assert_eq!(cfg.height_px, 200.0);
        assert_eq!(cfg.quality_extra_px, 50.0);
        assert_eq!(cfg.icon_size_px, 24.0);
        assert!(!cfg.show_icon);
        assert!(cfg.icon_svg.is_none());
    }

    #[test]
    fn defaults_are_builtin() {
        assert_defaults(&UiConfig::default());
        assert_defaults(&resolve(&RawConfig::default(), None, None));
    }

    #[test]
    fn env_overrides_defaults() {
        let cfg = resolve(&RawConfig::default(), Some(true), Some(true));
        assert_eq!(cfg.theme, THEME_DARK);
        assert!(cfg.show_icon);
    }

    #[test]
    fn parse_custom_values_with_clamps() {
        let raw = parse_config_str(
            "\
# comment line
theme = dark
color_bg = #112233
color_text = #AABBCCDD
font_family = DejaVu Sans
font_scale = 2.0
width_px = 100
padding_px = 20
show_icon = yes
unknown_key = whatever
color_border = notacolor
bad line without equals
",
        );
        let cfg = resolve(&raw, None, None);
        assert_eq!(cfg.theme.bg, 0x112233ff);
        assert_eq!(cfg.theme.text, 0xaabbccff);
        assert_eq!(cfg.theme.border, THEME_DARK.border);
        assert_eq!(cfg.font_family.as_deref(), Some("DejaVu Sans"));
        assert_eq!(cfg.font_scale, 1.5);
        assert_eq!(cfg.width_px, 340.0);
        assert_eq!(cfg.padding_px, 20.0);
        assert!(cfg.show_icon);
    }

    #[test]
    fn hex_color_variants() {
        assert_eq!(parse_hex_color("#aabbcc"), Some(0xaabbccff));
        assert_eq!(parse_hex_color("#11223344"), Some(0x112233ff));
        assert_eq!(parse_hex_color("112233"), None);
        assert_eq!(parse_hex_color("#12345"), None);
        assert_eq!(parse_hex_color("#gggggg"), None);
    }

    #[test]
    fn contrast_guard_reverts_clashing_text() {
        // Light bg with text set to the same color must be rejected.
        let raw = parse_config_str("color_text = #f4f4f6\n");
        let cfg = resolve(&raw, None, None);
        assert_eq!(cfg.theme.text, THEME_LIGHT.text);
    }

    #[test]
    fn contrast_guard_reverts_clashing_primary() {
        // Primary button label is always white; a near-white primary fails.
        let raw = parse_config_str("color_primary_bg = #f8f8f8\ncolor_primary_hover = #f8f8f8\n");
        let cfg = resolve(&raw, None, None);
        assert_eq!(cfg.theme.primary_bg, THEME_LIGHT.primary_bg);
        assert_eq!(cfg.theme.primary_hover, THEME_LIGHT.primary_hover);
    }

    #[test]
    fn font_family_validation() {
        assert_eq!(valid_font_family("DejaVu Sans").as_deref(), Some("DejaVu Sans"));
        assert_eq!(valid_font_family("Foo/Bar"), None);
        assert_eq!(valid_font_family(""), None);
        assert_eq!(valid_font_family("bad\tname"), None);
    }

    #[test]
    fn icon_svg_sniffing() {
        let dir = std::env::temp_dir();
        let svg_path = dir.join("pinentry-gpui-test-icon.svg");
        let txt_path = dir.join("pinentry-gpui-test-icon.txt");
        std::fs::write(&svg_path, "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        std::fs::write(&txt_path, "not an svg").unwrap();
        assert!(load_icon_svg(svg_path.to_str().unwrap()).is_some());
        assert!(load_icon_svg(txt_path.to_str().unwrap()).is_none());
        assert!(load_icon_svg("/nonexistent/pinentry-gpui-icon.svg").is_none());
        let _ = std::fs::remove_file(&svg_path);
        let _ = std::fs::remove_file(&txt_path);
    }
}
