//! Persistent configuration and color sample types for BörüKesit (~/.config/boru-os/kesit.json).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    Png,
    Jpeg,
    Webp,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::Webp => "webp",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => Self::Jpeg,
            "webp" => Self::Webp,
            _ => Self::Png,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorSample {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub hex: String,
    pub rgb: String,
}

impl ColorSample {
    pub fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self {
            r,
            g,
            b,
            hex: format!("#{r:02X}{g:02X}{b:02X}"),
            rgb: format!("rgb({r}, {g}, {b})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KesitConfig {
    pub delay_sec: u32,
    pub output_format: OutputFormat,
    pub quality: u8,
    pub auto_copy_clipboard: bool,
    pub borudrop_enabled: bool,
    pub hide_window_on_capture: bool,
    pub save_dir: Option<String>,
    pub color_history: Vec<ColorSample>,
}

impl Default for KesitConfig {
    fn default() -> Self {
        Self {
            delay_sec: 0,
            output_format: OutputFormat::Png,
            quality: 90,
            auto_copy_clipboard: true,
            borudrop_enabled: true,
            hide_window_on_capture: true,
            save_dir: None,
            color_history: Vec::new(),
        }
    }
}

impl KesitConfig {
    pub fn clamped(mut self) -> Self {
        self.delay_sec = self.delay_sec.min(15);
        self.quality = self.quality.clamp(50, 100);
        if self.color_history.len() > 24 {
            self.color_history.truncate(24);
        }
        self
    }

    pub fn push_color(&mut self, sample: ColorSample) {
        self.color_history.retain(|c| c.hex != sample.hex);
        self.color_history.insert(0, sample);
        if self.color_history.len() > 24 {
            self.color_history.truncate(24);
        }
    }

    pub fn to_json(&self) -> Value {
        let hist: Vec<Value> = self
            .color_history
            .iter()
            .map(|c| json!({ "r": c.r, "g": c.g, "b": c.b, "hex": c.hex, "rgb": c.rgb }))
            .collect();
        json!({
            "delay_sec": self.delay_sec,
            "output_format": self.output_format.as_str(),
            "quality": self.quality,
            "auto_copy_clipboard": self.auto_copy_clipboard,
            "borudrop_enabled": self.borudrop_enabled,
            "hide_window_on_capture": self.hide_window_on_capture,
            "save_dir": self.save_dir,
            "color_history": hist,
        })
    }

    pub fn from_json(val: &Value) -> Self {
        let mut cfg = Self::default();
        if let Some(v) = val.get("delay_sec").and_then(|v| v.as_u64()) {
            cfg.delay_sec = v as u32;
        }
        if let Some(v) = val.get("output_format").and_then(|v| v.as_str()) {
            cfg.output_format = OutputFormat::from_str(v);
        }
        if let Some(v) = val.get("quality").and_then(|v| v.as_u64()) {
            cfg.quality = v as u8;
        }
        if let Some(v) = val.get("auto_copy_clipboard").and_then(|v| v.as_bool()) {
            cfg.auto_copy_clipboard = v;
        }
        if let Some(v) = val.get("borudrop_enabled").and_then(|v| v.as_bool()) {
            cfg.borudrop_enabled = v;
        }
        if let Some(v) = val.get("hide_window_on_capture").and_then(|v| v.as_bool()) {
            cfg.hide_window_on_capture = v;
        }
        if let Some(v) = val.get("save_dir").and_then(|v| v.as_str()) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                cfg.save_dir = Some(trimmed.to_string());
            }
        }
        if let Some(arr) = val.get("color_history").and_then(|v| v.as_array()) {
            for item in arr {
                let r = item.get("r").and_then(|v| v.as_u64()).unwrap_or(0).min(255) as u8;
                let g = item.get("g").and_then(|v| v.as_u64()).unwrap_or(0).min(255) as u8;
                let b = item.get("b").and_then(|v| v.as_u64()).unwrap_or(0).min(255) as u8;
                let sample = ColorSample::from_rgb(r, g, b);
                if !cfg.color_history.iter().any(|c| c.hex == sample.hex) {
                    cfg.color_history.push(sample);
                }
            }
        }
        cfg.clamped()
    }
}

pub fn config_path() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("boru-os").join("kesit.json")
}

pub fn screenshots_dir(cfg: &KesitConfig) -> PathBuf {
    if let Ok(env_dir) = env::var("BORU_SHOT_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Some(ref sd) = cfg.save_dir {
        let trimmed = sd.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Pictures").join("Screenshots")
}

pub fn load_config() -> KesitConfig {
    load_config_from(&config_path())
}

pub fn load_config_from(path: &Path) -> KesitConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return KesitConfig::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return KesitConfig::default();
    };
    KesitConfig::from_json(&val)
}

pub fn save_config(cfg: &KesitConfig) -> Result<(), String> {
    save_config_to(cfg, &config_path())
}

pub fn save_config_to(cfg: &KesitConfig, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Dizin oluşturulamadı: {e}"))?;
    }
    let body = serde_json::to_string_pretty(&cfg.to_json())
        .map_err(|e| format!("JSON serileştirme hatası: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, body).map_err(|e| format!("Geçici dosya yazılamadı: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("Yapılandırma kaydedilemedi: {e}"))?;
    Ok(())
}
