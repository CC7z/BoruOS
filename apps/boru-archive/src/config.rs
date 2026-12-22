//! Persistent configuration for BörüArchive (~/.config/boru-os/archive.json).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedVault {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveConfig {
    pub borudrop_enabled: bool,
    pub smart_subdir: bool,
    pub default_level: u32,
    pub default_format: String,
    pub default_key_mode: String,
    pub secure_wipe_default: bool,
    pub recent_archives: Vec<String>,
    pub saved_vaults: Vec<SavedVault>,
}

impl Default for ArchiveConfig {
    fn default() -> Self {
        Self {
            borudrop_enabled: true,
            smart_subdir: true,
            default_level: 6,
            default_format: "tar.zst".into(),
            default_key_mode: "universal".into(),
            secure_wipe_default: false,
            recent_archives: Vec::new(),
            saved_vaults: Vec::new(),
        }
    }
}

impl ArchiveConfig {
    pub fn clamped(mut self) -> Self {
        self.default_level = self.default_level.clamp(1, 9);
        if self.recent_archives.len() > 10 {
            self.recent_archives.truncate(10);
        }
        self
    }

    pub fn record_recent(&mut self, path: &Path) {
        let p = path.to_string_lossy().into_owned();
        self.recent_archives.retain(|item| item != &p);
        self.recent_archives.insert(0, p);
        if self.recent_archives.len() > 10 {
            self.recent_archives.truncate(10);
        }
    }

    pub fn record_vault(&mut self, name: &str, path: &Path) {
        let p = path.to_string_lossy().into_owned();
        self.saved_vaults.retain(|v| v.path != p);
        self.saved_vaults.insert(
            0,
            SavedVault {
                name: name.to_string(),
                path: p,
            },
        );
        if self.saved_vaults.len() > 20 {
            self.saved_vaults.truncate(20);
        }
    }

    pub fn to_json(&self) -> Value {
        let vaults: Vec<Value> = self
            .saved_vaults
            .iter()
            .map(|v| json!({ "name": v.name, "path": v.path }))
            .collect();
        json!({
            "borudrop_enabled": self.borudrop_enabled,
            "smart_subdir": self.smart_subdir,
            "default_level": self.default_level,
            "default_format": self.default_format,
            "default_key_mode": self.default_key_mode,
            "secure_wipe_default": self.secure_wipe_default,
            "recent_archives": self.recent_archives,
            "saved_vaults": vaults,
        })
    }

    pub fn from_json(val: &Value) -> Self {
        let mut cfg = Self::default();
        if let Some(v) = val.get("borudrop_enabled").and_then(|v| v.as_bool()) {
            cfg.borudrop_enabled = v;
        }
        if let Some(v) = val.get("smart_subdir").and_then(|v| v.as_bool()) {
            cfg.smart_subdir = v;
        }
        if let Some(v) = val.get("default_level").and_then(|v| v.as_u64()) {
            cfg.default_level = v as u32;
        }
        if let Some(v) = val.get("default_format").and_then(|v| v.as_str()) {
            if !v.trim().is_empty() {
                cfg.default_format = v.trim().to_string();
            }
        }
        if let Some(v) = val.get("default_key_mode").and_then(|v| v.as_str()) {
            if matches!(v, "universal" | "device") {
                cfg.default_key_mode = v.to_string();
            }
        }
        if let Some(v) = val.get("secure_wipe_default").and_then(|v| v.as_bool()) {
            cfg.secure_wipe_default = v;
        }
        if let Some(arr) = val.get("recent_archives").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if !cfg.recent_archives.contains(&s.to_string()) {
                        cfg.recent_archives.push(s.to_string());
                    }
                }
            }
        }
        if let Some(arr) = val.get("saved_vaults").and_then(|v| v.as_array()) {
            for item in arr {
                let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let path = item.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
                if !name.is_empty() && !path.is_empty() {
                    cfg.saved_vaults.push(SavedVault {
                        name: name.to_string(),
                        path: path.to_string(),
                    });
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
    base.join("boru-os").join("archive.json")
}

pub fn load_config() -> ArchiveConfig {
    load_config_from(&config_path())
}

pub fn load_config_from(path: &Path) -> ArchiveConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return ArchiveConfig::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return ArchiveConfig::default();
    };
    ArchiveConfig::from_json(&val)
}

pub fn save_config(cfg: &ArchiveConfig) -> Result<(), String> {
    save_config_to(cfg, &config_path())
}

pub fn save_config_to(cfg: &ArchiveConfig, path: &Path) -> Result<(), String> {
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
