//! Börü OS v2.0 design tokens and live theme path/state helpers.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub const DEFAULT_TOKENS_PATH: &str = "/etc/boru-os/theme/design-tokens.json";
pub const DEFAULT_THEME_FILE: &str = "/etc/boru-os/theme/default-theme";

pub struct WindowControlsSpec {
    pub titlebar_height: i32,
    pub control_size: i32,
    pub minimize: &'static str,
    pub maximize: &'static str,
    pub close: &'static str,
    pub glyph: &'static str,
}

pub const WINDOW_CONTROLS: WindowControlsSpec = WindowControlsSpec {
    titlebar_height: 20,
    control_size: 14,
    minimize: "#5E8B7E",
    maximize: "#D49B35",
    close: "#C84B31",
    glyph: "#FAF4EC",
};

pub const FONT_SANS: &str = "IBM Plex Sans";
pub const FONT_MONO: &str = "JetBrains Mono";
pub const SHELL_ALPHA: f32 = 0.82;
pub const SHEET_ALPHA: f32 = 0.96;

#[derive(Clone, Debug)]
pub struct Palette {
    pub name: String,
    pub is_dark: bool,
    pub canvas: String,
    pub surface: String,
    pub input: String,
    pub surface_hover: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub accent_contrast: String,
    pub ok: String,
    pub warn: String,
    pub danger: String,
    pub info: String,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            name: "Kum Beji".into(),
            is_dark: false,
            canvas: "#F2E6D8".into(),
            surface: "#FAF4EC".into(),
            input: "#E8DAC9".into(),
            surface_hover: "#DFCEBA".into(),
            text: "#2B3033".into(),
            muted: "#5C6368".into(),
            accent: "#2B3033".into(),
            accent_contrast: "#FAF4EC".into(),
            ok: "#2E5E4E".into(),
            warn: "#8C5A2B".into(),
            danger: "#8F342E".into(),
            info: "#35536B".into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            name: "RAL 7016".into(),
            is_dark: true,
            canvas: "#2B3033".into(),
            surface: "#383E42".into(),
            input: "#31373B".into(),
            surface_hover: "#434A4F".into(),
            text: "#F2E6D8".into(),
            muted: "#BDB3A7".into(),
            accent: "#F2E6D8".into(),
            accent_contrast: "#2B3033".into(),
            ok: "#7FB39E".into(),
            warn: "#D9A76A".into(),
            danger: "#D97A73".into(),
            info: "#88AEC7".into(),
        }
    }

    pub fn shell_rgba(&self) -> String {
        hex_to_rgba(&self.canvas, SHELL_ALPHA)
    }

    pub fn sheet_rgba(&self) -> String {
        hex_to_rgba(&self.surface, SHEET_ALPHA)
    }
}

pub fn hex_to_rgba(hex: &str, alpha: f32) -> String {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return format!("rgba({r}, {g}, {b}, {alpha:.2})");
        }
    }
    hex.to_string()
}

pub fn load_palette(mode: &str) -> Palette {
    load_palette_from(mode, Path::new(DEFAULT_TOKENS_PATH))
}

pub fn load_palette_from(mode: &str, tokens_path: &Path) -> Palette {
    let is_dark = mode.trim().eq_ignore_ascii_case("dark");
    let mut p = if is_dark { Palette::dark() } else { Palette::light() };
    let key = if is_dark { "dark" } else { "light" };

    if let Ok(raw) = fs::read_to_string(tokens_path) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(colors) = val.pointer(&format!("/themes/{key}/colors")).and_then(|v| v.as_object()) {
                let apply = |k: &str, target: &mut String| {
                    if let Some(h) = colors.get(k).and_then(|o| o.get("hex")).and_then(|v| v.as_str()) {
                        *target = h.to_string();
                    }
                };
                apply("canvas", &mut p.canvas);
                apply("surface", &mut p.surface);
                apply("input", &mut p.input);
                apply("textPrimary", &mut p.text);
                apply("textSecondary", &mut p.muted);
                apply("accent", &mut p.accent);
                apply("accentContrast", &mut p.accent_contrast);
                apply("ok", &mut p.ok);
                apply("warn", &mut p.warn);
                apply("danger", &mut p.danger);
                apply("info", &mut p.info);
            }
        }
    }
    p
}

pub fn user_theme_file_path() -> PathBuf {
    let cfg = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    cfg.join("boru-os").join("theme")
}

pub fn get_active_theme() -> String {
    for cand in [user_theme_file_path(), PathBuf::from(DEFAULT_THEME_FILE)] {
        if let Ok(raw) = fs::read_to_string(cand) {
            let clean = raw.trim().to_ascii_lowercase();
            if clean == "light" || clean == "dark" {
                return clean;
            }
        }
    }
    "light".into()
}
