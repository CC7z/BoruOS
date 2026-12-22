//! Atomic calculation history (backward compatible with legacy v1.0 JSON) and tab prefs.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Local;
use serde_json::{json, Value};

static HIST_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub id: String,
    pub expr: String,
    pub result: String,
    pub mode: String,
    pub pinned: bool,
    pub timestamp: String,
}

impl HistoryEntry {
    pub fn new(expr: impl Into<String>, result: impl Into<String>, mode: impl Into<String>) -> Self {
        let seq = HIST_SEQ.fetch_add(1, Ordering::Relaxed);
        Self {
            id: format!("{}-{}", std::process::id(), seq),
            expr: expr.into(),
            result: result.into(),
            mode: mode.into(),
            pinned: false,
            timestamp: Local::now().format("%d.%m %H:%M").to_string(),
        }
    }
}

pub fn history_file_path() -> PathBuf {
    if let Ok(env_p) = env::var("BORU_HESAP_HIST") {
        let t = env_p.trim();
        if !t.is_empty() {
            return PathBuf::from(t);
        }
    }
    if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("boru-hesap").join("history.json");
        }
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/boru"));
    home.join(".local").join("share").join("boru-hesap").join("history.json")
}

pub fn prefs_file_path() -> PathBuf {
    history_file_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("prefs.json")
}

pub fn load_history(path: Option<&Path>) -> Vec<HistoryEntry> {
    let fp = path.map(PathBuf::from).unwrap_or_else(history_file_path);
    let Ok(raw) = fs::read_to_string(&fp) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, item) in arr.iter().take(200).enumerate() {
        let Some(expr) = item.get("expr").and_then(|v| v.as_str()) else {
            continue;
        };
        let result = item.get("result").and_then(|v| v.as_str()).unwrap_or("0");
        let mode = item.get("mode").and_then(|v| v.as_str()).unwrap_or("Normal");
        let pinned = item.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
        let timestamp = item
            .get("timestamp")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| format!("legacy-{idx}"));
        out.push(HistoryEntry {
            id,
            expr: expr.to_string(),
            result: result.to_string(),
            mode: mode.to_string(),
            pinned,
            timestamp,
        });
    }
    out
}

pub fn save_history(items: &[HistoryEntry], path: Option<&Path>) -> Result<(), String> {
    let fp = path.map(PathBuf::from).unwrap_or_else(history_file_path);
    if let Some(parent) = fp.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let arr: Vec<Value> = items
        .iter()
        .take(200)
        .map(|it| {
            json!({
                "id": it.id,
                "expr": it.expr,
                "result": it.result,
                "mode": it.mode,
                "pinned": it.pinned,
                "timestamp": it.timestamp,
            })
        })
        .collect();
    let tmp = fp.with_file_name(format!("history.json.tmp.{}", std::process::id()));
    let s = serde_json::to_string_pretty(&arr).map_err(|e| e.to_string())?;
    fs::write(&tmp, format!("{s}\n")).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &fp).map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Prefs {
    pub last_tab: String,
    pub degrees: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            last_tab: "normal".into(),
            degrees: true,
        }
    }
}

pub fn load_prefs() -> Prefs {
    let fp = prefs_file_path();
    let Ok(raw) = fs::read_to_string(&fp) else {
        return Prefs::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Prefs::default();
    };
    let last_tab = val
        .get("last_tab")
        .and_then(|v| v.as_str())
        .filter(|s| matches!(*s, "normal" | "scientific" | "desmos" | "bluebook" | "units" | "currency" | "history"))
        .unwrap_or("normal")
        .to_string();
    let degrees = val.get("degrees").and_then(|v| v.as_bool()).unwrap_or(true);
    Prefs { last_tab, degrees }
}

pub fn save_prefs(prefs: &Prefs) {
    let fp = prefs_file_path();
    if let Some(parent) = fp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let payload = json!({
        "last_tab": prefs.last_tab,
        "degrees": prefs.degrees,
    });
    let tmp = fp.with_file_name(format!("prefs.json.tmp.{}", std::process::id()));
    if let Ok(s) = serde_json::to_string_pretty(&payload) {
        if fs::write(&tmp, format!("{s}\n")).is_ok() {
            let _ = fs::rename(&tmp, &fp);
        }
    }
}
