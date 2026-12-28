//! `boru-launcher-index` — FastTerminal unified search, `.desktop` indexer, directory pinning,
//! safe math/unit evaluator, and direct command runner (zero shell injection).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::common::{
    cache_home, current_username, data_home, expand_tilde, has_help_flag, home_dir, run_cmd_owned,
    runtime_dir, split_shell_words, url_encode_query, write_json_atomic,
};

const SKIP_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "__pycache__",
    ".cache",
    ".venv",
    "venv",
    ".cargo",
    ".rustup",
    ".local",
    ".mozilla",
];

fn win_root() -> PathBuf {
    env::var("BORU_WIN_ROOT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/boru-win"))
}

fn recent_dirs_file() -> PathBuf {
    cache_home().join("boru-os").join("recent-dirs.json")
}

fn apps_cache_file() -> PathBuf {
    runtime_dir().join("boru-launcher").join("apps-cache.json")
}

fn app_dirs() -> Vec<PathBuf> {
    if let Ok(raw) = env::var("BORU_APPS_DIRS") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return trimmed
                .split(':')
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .collect();
        }
    }
    vec![
        data_home().join("applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ]
}

fn strip_field_codes(exec: &str) -> String {
    let mut out = Vec::new();
    for tok in exec.split_whitespace() {
        let is_code = tok.len() == 2
            && tok.starts_with('%')
            && matches!(
                tok.as_bytes()[1],
                b'f' | b'F' | b'u' | b'U' | b'd' | b'D' | b'n' | b'N' | b'i' | b'c' | b'k' | b'v' | b'm'
            );
        if !is_code {
            out.push(tok);
        }
    }
    out.join(" ")
}

fn classify_app(desktop_name: &str, exec_cmd: &str, categories: &str) -> &'static str {
    let ln = desktop_name.to_ascii_lowercase();
    let le = exec_cmd.to_ascii_lowercase();
    let lc = categories.to_ascii_lowercase();
    if ln.contains("craft") || le.contains("craft") {
        "ArtCraft"
    } else if ln.contains("boru-win") || le.contains("boru-win") {
        "BörüWin"
    } else if ln.contains("boru-web") || ln.contains("firefox") || lc.contains("webbrowser") {
        "Web"
    } else if lc.contains("system") || lc.contains("settings") || ln.contains("boru-") {
        "Sistem"
    } else {
        "Uygulama"
    }
}

fn parse_desktop_file(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut kv: BTreeMap<String, String> = BTreeMap::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if s.starts_with('[') && s.ends_with(']') {
            in_entry = s == "[Desktop Entry]";
            continue;
        }
        if in_entry {
            if let Some((k, v)) = s.split_once('=') {
                kv.entry(k.trim().to_string())
                    .or_insert_with(|| v.trim().to_string());
            }
        }
    }
    if kv.get("NoDisplay").map(|s| s.eq_ignore_ascii_case("true")).unwrap_or(false)
        || kv.get("Hidden").map(|s| s.eq_ignore_ascii_case("true")).unwrap_or(false)
    {
        return None;
    }
    if kv.get("Type").map(String::as_str).unwrap_or("Application") != "Application" {
        return None;
    }
    let name = kv.get("Name")?.trim().to_string();
    let raw_exec = kv.get("Exec")?.trim().to_string();
    if name.is_empty() || raw_exec.is_empty() {
        return None;
    }
    let id = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let clean_exec = strip_field_codes(&raw_exec);
    let categories = kv.get("Categories").cloned().unwrap_or_default();
    let terminal = kv
        .get("Terminal")
        .map(|s| s.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    Some(json!({
        "id": id,
        "name": name,
        "generic_name": kv.get("GenericName").cloned().unwrap_or_default(),
        "comment": kv.get("Comment").cloned().unwrap_or_default(),
        "keywords": kv.get("Keywords").cloned().unwrap_or_default(),
        "exec": clean_exec,
        "terminal": terminal,
        "category": classify_app(&id, &clean_exec, &categories),
        "desktop_file": path.to_string_lossy(),
    }))
}

pub fn scan_desktop_apps(use_cache: bool) -> Vec<Value> {
    // Apply Otağ preferences after reading the cache so a change takes effect immediately.
    let mut apps = desktop_index(use_cache);
    let prefs = crate::common::config_home().join("boru-os/otag.json");
    let bytes = match fs::read(prefs) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return apps,
        Err(_) => return Vec::new(),
    };
    let Ok(data) = serde_json::from_slice::<Value>(&bytes) else {return Vec::new()};
    let Some(ids) = data["ids"].as_array() else {return Vec::new()};
    let hidden: BTreeSet<_> = ids.iter().filter_map(Value::as_str).collect();
    apps.retain(|app| {
        let Some(stem) = app["id"].as_str().and_then(|id|id.strip_suffix(".desktop")) else {return true};
        let android = stem.strip_prefix("waydroid.").unwrap_or(stem);
        !hidden.contains(format!("native:{stem}").as_str())
            && !hidden.contains(format!("flatpak:{stem}").as_str())
            && !hidden.contains(format!("android:{android}").as_str())
    });
    apps
}

fn desktop_index(use_cache: bool) -> Vec<Value> {
    let dirs = app_dirs();
    let sig = dirs
        .iter()
        .map(|d| {
            let mtime = fs::metadata(d)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("{}:{mtime}", d.display())
        })
        .collect::<Vec<_>>()
        .join("|");

    let cache_p = apps_cache_file();
    if use_cache {
        if let Ok(raw) = fs::read_to_string(&cache_p) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                if val.get("signature").and_then(Value::as_str) == Some(sig.as_str()) {
                    if let Some(arr) = val.get("apps").and_then(Value::as_array) {
                        return arr.clone();
                    }
                }
            }
        }
    }

    let mut seen_ids: BTreeSet<String> = BTreeSet::new();
    let mut apps = Vec::new();
    for d in &dirs {
        let Ok(rd) = fs::read_dir(d) else { continue };
        let mut files: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("desktop"))
            .collect();
        files.sort();
        for fp in files {
            let fname = fp
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if !seen_ids.insert(fname) {
                continue;
            }
            if let Some(app) = parse_desktop_file(&fp) {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| {
        a.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase()
    });
    let _ = write_json_atomic(&cache_p, &json!({"signature": sig, "apps": apps}));
    apps
}

fn load_recent_dirs() -> Vec<String> {
    fs::read_to_string(recent_dirs_file())
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        .unwrap_or_default()
}

pub fn record_recent_dir(path_str: &str) -> Vec<String> {
    let p = expand_tilde(path_str);
    let resolved = fs::canonicalize(&p)
        .unwrap_or(p)
        .to_string_lossy()
        .into_owned();
    let mut items: Vec<String> = load_recent_dirs()
        .into_iter()
        .filter(|x| x != &resolved)
        .collect();
    items.insert(0, resolved);
    items.truncate(20);
    let _ = write_json_atomic(&recent_dirs_file(), &json!(items));
    items
}

fn virtual_c_root() -> PathBuf {
    if let Ok(pfx) = env::var("BORU_WIN_PREFIX").or_else(|_| env::var("WINEPREFIX")) {
        if !pfx.trim().is_empty() {
            return expand_tilde(&pfx).join("drive_c");
        }
    }
    win_root().join("prefixes").join("default").join("drive_c")
}

struct DirEntry {
    path: String,
    label: String,
    display_path: String,
    badge: String,
    exists: bool,
    score: i32,
}

fn collect_curated_dirs() -> Vec<DirEntry> {
    let mut entries = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let home = home_dir();

    let mut add = |path: &Path, label: String, badge: &str| {
        let real = fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .into_owned();
        if !seen.insert(real.clone()) {
            return;
        }
        let display_path = if badge == "C:\\" {
            label.clone()
        } else {
            real.clone()
        };
        entries.push(DirEntry {
            path: real,
            label,
            display_path,
            badge: badge.to_string(),
            exists: path.is_dir(),
            score: 0,
        });
    };

    for rec in load_recent_dirs() {
        let rp = PathBuf::from(&rec);
        if rp.is_dir() {
            let lbl = rp
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| rec.clone());
            add(&rp, lbl, "SON");
        }
    }

    for base in [
        home.join("BoruDrop"),
        home.join("Downloads"),
        home.join("Documents"),
        home.join("Desktop"),
        home.join("Pictures"),
        home.join("projects"),
        home.join("Projects"),
        home.clone(),
        PathBuf::from("/etc/boru-os"),
        PathBuf::from("/etc/boru-os/quickshell"),
        PathBuf::from("/etc/boru-os/wayfire"),
        PathBuf::from("/opt/artcraft"),
        PathBuf::from("/srv/boru-shared"),
    ] {
        if base.is_dir() {
            let lbl = base
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| base.to_string_lossy().into_owned());
            add(&base, lbl, "KLASÖR");
        }
    }

    if let Ok(rd) = fs::read_dir(&home) {
        let mut children: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        children.sort();
        for ch in children {
            let Some(name) = ch.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !ch.is_dir() || name.starts_with('.') || SKIP_DIRS.contains(&name) {
                continue;
            }
            add(&ch, name.to_string(), "KLASÖR");
            if let Ok(rd2) = fs::read_dir(&ch) {
                let mut subs: Vec<PathBuf> = rd2.filter_map(Result::ok).map(|e| e.path()).collect();
                subs.sort();
                for sub in subs {
                    let Some(sname) = sub.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if !sub.is_dir() || sname.starts_with('.') || SKIP_DIRS.contains(&sname) {
                        continue;
                    }
                    add(&sub, format!("{name}/{sname}"), "KLASÖR");
                }
            }
        }
    }

    let drive_c = virtual_c_root();
    let wuser = env::var("BORU_WIN_USER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(current_username);
    for (wp, wlbl) in [
        (drive_c.clone(), "C:\\".to_string()),
        (drive_c.join("Program Files"), "C:\\Program Files".to_string()),
        (drive_c.join("Program Files (x86)"), "C:\\Program Files (x86)".to_string()),
        (drive_c.join("windows"), "C:\\windows".to_string()),
        (drive_c.join(format!("users/{wuser}/Documents")), format!("C:\\users\\{wuser}\\Documents")),
        (drive_c.join(format!("users/{wuser}/Downloads")), format!("C:\\users\\{wuser}\\Downloads")),
        (drive_c.join(format!("users/{wuser}/AppData/Roaming")), format!("C:\\users\\{wuser}\\AppData\\Roaming")),
    ] {
        if wp.is_dir() || wp == drive_c {
            add(&wp, wlbl, "C:\\");
        }
    }

    entries
}

pub fn find_directories(raw_query: &str, limit: usize) -> Vec<Value> {
    let q = raw_query.trim();
    let mut results: Vec<DirEntry> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    let mut push = |p: &Path, label: String, badge: &str, score: i32, disp: Option<String>| -> usize {
        let real = fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .into_owned();
        if !seen.insert(real.clone()) {
            return results.len();
        }
        results.push(DirEntry {
            display_path: disp.unwrap_or_else(|| real.clone()),
            path: real,
            label,
            badge: badge.to_string(),
            exists: p.is_dir(),
            score,
        });
        results.len()
    };

    if q.to_ascii_lowercase().starts_with("c:") {
        let drive_c = virtual_c_root();
        let sub = q[2..].trim_start_matches(&['\\', '/'][..]).replace('\\', "/");
        if sub.is_empty() {
            push(&drive_c, "C:\\".into(), "C:\\", 120, Some("C:\\".into()));
        } else {
            let target = drive_c.join(&sub);
            if target.is_dir() {
                let lbl = format!("C:\\{}", sub.replace('/', "\\"));
                push(&target, lbl.clone(), "C:\\", 125, Some(lbl));
            }
            let parent = target
                .parent()
                .filter(|p| p.is_dir())
                .unwrap_or(drive_c.as_path());
            let prefix = target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if let Ok(rd) = fs::read_dir(parent) {
                let mut chs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
                chs.sort();
                for ch in chs {
                    if ch.is_dir() {
                        let nm = ch
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if prefix.is_empty() || nm.starts_with(&prefix) {
                            if let Ok(rel) = ch.strip_prefix(&drive_c) {
                                let wlbl = format!("C:\\{}", rel.to_string_lossy().replace('/', "\\"));
                                push(&ch, wlbl.clone(), "C:\\", 110, Some(wlbl));
                            }
                        }
                    }
                }
            }
        }
    } else if q.starts_with('/') || q.starts_with("~/") || q == "~" || q.starts_with("./") {
        let expanded = expand_tilde(q);
        if expanded.is_dir() {
            let lbl = expanded
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| expanded.to_string_lossy().into_owned());
            push(
                &expanded,
                lbl,
                "YOL",
                130,
                Some(expanded.to_string_lossy().into_owned()),
            );
            if let Ok(rd) = fs::read_dir(&expanded) {
                let mut chs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
                chs.sort();
                for ch in chs {
                    if let Some(nm) = ch.file_name().and_then(|n| n.to_str()) {
                        if ch.is_dir() && !nm.starts_with('.') {
                            let cnt = push(
                                &ch,
                                nm.to_string(),
                                "YOL",
                                115,
                                Some(ch.to_string_lossy().into_owned()),
                            );
                            if cnt >= limit {
                                break;
                            }
                        }
                    }
                }
            }
        } else if let Some(parent) = expanded.parent().filter(|p| p.is_dir()) {
            let prefix = expanded
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if let Ok(rd) = fs::read_dir(parent) {
                let mut chs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
                chs.sort();
                for ch in chs {
                    if let Some(nm) = ch.file_name().and_then(|n| n.to_str()) {
                        if ch.is_dir() && nm.to_ascii_lowercase().starts_with(&prefix) {
                            push(&ch, nm.to_string(), "YOL", 120, Some(ch.to_string_lossy().into_owned()));
                        }
                    }
                }
            }
        }
    }

    let q_low = q.to_ascii_lowercase();
    for item in collect_curated_dirs() {
        if q_low.is_empty() {
            if item.badge == "SON"
                || matches!(item.label.as_str(), "BoruDrop" | "Downloads" | "Documents" | "C:\\")
            {
                let sc = if item.badge == "SON" { 70 } else { 50 };
                push(
                    Path::new(&item.path),
                    item.label,
                    &item.badge,
                    sc,
                    Some(item.display_path),
                );
            }
            continue;
        }
        let ll = item.label.to_ascii_lowercase();
        let pl = item.display_path.to_ascii_lowercase();
        let mut sc = if ll == q_low {
            100
        } else if ll.starts_with(&q_low) {
            88
        } else if ll.contains(&q_low) {
            72
        } else if pl.contains(&q_low) {
            55
        } else {
            0
        };
        if sc > 0 {
            if item.badge == "SON" {
                sc += 8;
            }
            push(
                Path::new(&item.path),
                item.label,
                &item.badge,
                sc,
                Some(item.display_path),
            );
        }
    }

    results.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.display_path.len().cmp(&b.display_path.len()))
            .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
    });

    results
        .into_iter()
        .take(limit)
        .map(|r| {
            json!({
                "path": r.path,
                "label": r.label,
                "display_path": r.display_path,
                "badge": r.badge,
                "exists": r.exists,
                "score": r.score,
            })
        })
        .collect()
}

/* =========================== Safe Math & Unit Evaluator =========================== */

fn format_num(val: f64) -> Result<String, String> {
    if !val.is_finite() {
        return Err("Sonsuz sonuç".to_string());
    }
    if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
        return Ok(format!("{}", val.round() as i64));
    }
    let s = format!("{val:.6}");
    Ok(s.trim_end_matches('0').trim_end_matches('.').to_string())
}

fn convert_temperature(value: f64, src: &str, dst: &str) -> f64 {
    let k = match src {
        "c" => value + 273.15,
        "f" => (value - 32.0) * 5.0 / 9.0 + 273.15,
        _ => value,
    };
    match dst {
        "c" => k - 273.15,
        "f" => (k - 273.15) * 9.0 / 5.0 + 32.0,
        _ => k,
    }
}

fn temp_alias(raw: &str) -> Option<&'static str> {
    match raw {
        "°c" | "c" | "cel" | "celsius" => Some("c"),
        "°f" | "f" | "fah" | "fahrenheit" => Some("f"),
        "k" | "kelvin" => Some("k"),
        _ => None,
    }
}

fn unit_factor(unit: &str) -> Option<(&'static str, f64)> {
    Some(match unit {
        "b" | "byte" | "bytes" => ("data", 1.0),
        "kb" => ("data", 1_000.0),
        "mb" => ("data", 1_000_000.0),
        "gb" => ("data", 1_000_000_000.0),
        "tb" => ("data", 1_000_000_000_000.0),
        "kib" => ("data", 1024.0),
        "mib" => ("data", 1024.0 * 1024.0),
        "gib" => ("data", 1024.0 * 1024.0 * 1024.0),
        "tib" => ("data", 1024.0_f64.powi(4)),
        "mm" => ("length", 0.001),
        "cm" => ("length", 0.01),
        "m" => ("length", 1.0),
        "km" => ("length", 1000.0),
        "in" | "inch" => ("length", 0.0254),
        "ft" => ("length", 0.3048),
        "yd" => ("length", 0.9144),
        "mi" => ("length", 1609.344),
        "mg" => ("weight", 0.001),
        "g" => ("weight", 1.0),
        "kg" => ("weight", 1000.0),
        "lb" | "lbs" => ("weight", 453.59237),
        "oz" => ("weight", 28.349523125),
        "ms" => ("time", 0.001),
        "s" | "sec" => ("time", 1.0),
        "min" | "dk" => ("time", 60.0),
        "h" | "hr" | "sa" => ("time", 3600.0),
        "d" | "day" => ("time", 86400.0),
        "usd" => ("currency", 1.0),
        "eur" => ("currency", 1.08),
        "gbp" => ("currency", 1.27),
        "chf" => ("currency", 1.13),
        "try" | "tl" => ("currency", 1.0 / 35.0),
        "jpy" => ("currency", 1.0 / 152.0),
        _ => return None,
    })
}

fn parse_number_literal(raw: &str) -> Option<f64> {
    let norm = raw.replace(',', ".");
    let low = norm.to_ascii_lowercase();
    if let Some(h) = low.strip_prefix("0x") {
        i64::from_str_radix(h, 16).ok().map(|v| v as f64)
    } else if let Some(b) = low.strip_prefix("0b") {
        i64::from_str_radix(b, 2).ok().map(|v| v as f64)
    } else if let Some(o) = low.strip_prefix("0o") {
        i64::from_str_radix(o, 8).ok().map(|v| v as f64)
    } else {
        norm.parse::<f64>().ok()
    }
}

fn try_unit_conversion(text: &str) -> Option<Value> {
    // Match `<num>[src] (to|->|in) <dst>`
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let sep_idx = tokens
        .iter()
        .position(|t| matches!(t.to_ascii_lowercase().as_str(), "to" | "->" | "in"))?;
    if sep_idx == 0 || sep_idx + 1 != tokens.len() - 1 {
        return None;
    }
    let dst_raw = tokens[sep_idx + 1];
    let dst_low = dst_raw.to_ascii_lowercase();
    let (num_raw, src_raw) = if sep_idx == 2 {
        (tokens[0].to_string(), tokens[1].to_ascii_lowercase())
    } else if sep_idx == 1 {
        let s = tokens[0];
        let mut split_at = 0;
        for (i, ch) in s.char_indices() {
            if ch.is_ascii_digit()
                || matches!(ch, '+' | '-' | '.' | ',')
                || (i == 1 && matches!(ch, 'x' | 'X' | 'b' | 'B' | 'o' | 'O'))
                || (s.to_ascii_lowercase().starts_with("0x") && ch.is_ascii_hexdigit())
            {
                split_at = i + ch.len_utf8();
            } else {
                break;
            }
        }
        let n_part = &s[..split_at];
        let u_part = &s[split_at..];
        let src = if u_part.is_empty() {
            "dec".to_string()
        } else {
            u_part.to_ascii_lowercase()
        };
        (n_part.to_string(), src)
    } else {
        return None;
    };

    let num_val = parse_number_literal(&num_raw)?;
    if matches!(dst_low.as_str(), "hex" | "bin" | "oct" | "dec") {
        let ival = num_val.round() as i64;
        let out = match dst_low.as_str() {
            "hex" => format!("0x{ival:X}"),
            "bin" => format!("0b{ival:b}"),
            "oct" => format!("0o{ival:o}"),
            _ => ival.to_string(),
        };
        return Some(json!({
            "expression": text,
            "result": out,
            "copy_value": out,
            "subtitle": format!("Taban dönüşümü ({num_raw} → {})", dst_low.to_ascii_uppercase()),
        }));
    }

    if let (Some(st), Some(dt)) = (temp_alias(&src_raw), temp_alias(&dst_low)) {
        let conv = convert_temperature(num_val, st, dt);
        let fmt = format_num(conv).ok()?;
        return Some(json!({
            "expression": text,
            "result": format!("{fmt} °{}", dt.to_ascii_uppercase()),
            "copy_value": fmt,
            "subtitle": "Sıcaklık dönüşümü",
        }));
    }

    if let (Some((c1, f1)), Some((c2, f2))) = (unit_factor(&src_raw), unit_factor(&dst_low)) {
        if c1 == c2 {
            let converted = num_val * f1 / f2;
            if c1 == "currency" {
                let copy_v = format!("{converted:.2}");
                let out_str = format!("{copy_v} {}", dst_low.to_ascii_uppercase());
                return Some(json!({
                    "expression": text,
                    "result": out_str,
                    "copy_value": copy_v,
                    "subtitle": "Döviz dönüşümü (yaklaşık referans kur)",
                }));
            }
            let copy_v = format_num(converted).ok()?;
            return Some(json!({
                "expression": text,
                "result": format!("{copy_v} {dst_raw}"),
                "copy_value": copy_v,
                "subtitle": format!("Birim dönüşümü ({c1})"),
            }));
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    FloorDiv,
    Percent,
    Pow,
    Tilde,
    LParen,
    RParen,
    Comma,
}

fn tokenize_math(src: &str) -> Result<Vec<Tok>, String> {
    let bytes = src.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit()) {
            let start = i;
            if c == '0' && i + 1 < bytes.len() && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
                i += 2;
                while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
            } else {
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
            }
            let raw = &src[start..i];
            let v = parse_number_literal(raw).ok_or_else(|| format!("Sayı hatası: {raw}"))?;
            toks.push(Tok::Num(v));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            toks.push(Tok::Ident(src[start..i].to_ascii_lowercase()));
            continue;
        }
        match c {
            '+' => toks.push(Tok::Plus),
            '-' => toks.push(Tok::Minus),
            '*' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                    toks.push(Tok::Pow);
                    i += 1;
                } else {
                    toks.push(Tok::Star);
                }
            }
            '/' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    toks.push(Tok::FloorDiv);
                    i += 1;
                } else {
                    toks.push(Tok::Slash);
                }
            }
            '%' => toks.push(Tok::Percent),
            '^' => toks.push(Tok::Pow),
            '~' => toks.push(Tok::Tilde),
            '(' => toks.push(Tok::LParen),
            ')' => toks.push(Tok::RParen),
            ',' => toks.push(Tok::Comma),
            _ => return Err("Geçersiz karakter".to_string()),
        }
        i += 1;
    }
    Ok(toks)
}

struct MathParser<'a> {
    toks: &'a [Tok],
    pos: usize,
}

impl<'a> MathParser<'a> {
    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos)
    }

    fn parse_expr(&mut self) -> Result<f64, String> {
        let mut left = self.parse_term()?;
        while let Some(tok) = self.peek() {
            match tok {
                Tok::Plus => {
                    self.pos += 1;
                    left += self.parse_term()?;
                }
                Tok::Minus => {
                    self.pos += 1;
                    left -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_term(&mut self) -> Result<f64, String> {
        let mut left = self.parse_unary()?;
        while let Some(tok) = self.peek() {
            match tok {
                Tok::Star => {
                    self.pos += 1;
                    left *= self.parse_unary()?;
                }
                Tok::Slash => {
                    self.pos += 1;
                    let r = self.parse_unary()?;
                    if r == 0.0 {
                        return Err("Sıfıra bölme".into());
                    }
                    left /= r;
                }
                Tok::FloorDiv => {
                    self.pos += 1;
                    let r = self.parse_unary()?;
                    if r == 0.0 {
                        return Err("Sıfıra bölme".into());
                    }
                    left = (left / r).floor();
                }
                Tok::Percent => {
                    self.pos += 1;
                    let r = self.parse_unary()?;
                    if r == 0.0 {
                        return Err("Sıfıra mod".into());
                    }
                    left %= r;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(Tok::Plus) => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(Tok::Minus) => {
                self.pos += 1;
                Ok(-self.parse_unary()?)
            }
            Some(Tok::Tilde) => {
                self.pos += 1;
                Ok((!(self.parse_unary()? as i64)) as f64)
            }
            _ => self.parse_pow(),
        }
    }

    fn parse_pow(&mut self) -> Result<f64, String> {
        let base = self.parse_primary()?;
        if matches!(self.peek(), Some(Tok::Pow)) {
            self.pos += 1;
            let exp = self.parse_unary()?;
            if exp.abs() > 1000.0 {
                return Err("Üs değeri çok büyük".into());
            }
            return Ok(base.powf(exp));
        }
        Ok(base)
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        match self.peek().cloned() {
            Some(Tok::Num(v)) => {
                self.pos += 1;
                Ok(v)
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let v = self.parse_expr()?;
                if self.peek() != Some(&Tok::RParen) {
                    return Err("Eksik parantez".into());
                }
                self.pos += 1;
                Ok(v)
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                if self.peek() == Some(&Tok::LParen) {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(&Tok::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            if self.peek() == Some(&Tok::Comma) {
                                self.pos += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    if self.peek() != Some(&Tok::RParen) {
                        return Err("Eksik ')'".into());
                    }
                    self.pos += 1;
                    eval_math_func(&name, &args)
                } else {
                    match name.as_str() {
                        "pi" => Ok(std::f64::consts::PI),
                        "e" => Ok(std::f64::consts::E),
                        _ => Err("Bilinmeyen değişken".into()),
                    }
                }
            }
            _ => Err("Beklenmeyen ifade".into()),
        }
    }
}

fn eval_math_func(name: &str, args: &[f64]) -> Result<f64, String> {
    match (name, args) {
        ("sqrt", [a]) => Ok(a.sqrt()),
        ("abs", [a]) => Ok(a.abs()),
        ("round", [a]) => Ok(a.round()),
        ("sin", [a]) => Ok(a.sin()),
        ("cos", [a]) => Ok(a.cos()),
        ("tan", [a]) => Ok(a.tan()),
        ("log", [a]) => Ok(a.ln()),
        ("log10", [a]) => Ok(a.log10()),
        ("floor", [a]) => Ok(a.floor()),
        ("ceil", [a]) => Ok(a.ceil()),
        ("pow", [a, b]) => {
            if b.abs() > 1000.0 {
                return Err("Üs çok büyük".into());
            }
            Ok(a.powf(*b))
        }
        ("min", a) if !a.is_empty() => Ok(a.iter().copied().fold(f64::INFINITY, f64::min)),
        ("max", a) if !a.is_empty() => Ok(a.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        _ => Err("Desteklenmeyen fonksiyon".into()),
    }
}

pub fn evaluate_math_or_unit(raw_query: &str) -> Option<Value> {
    let mut text = raw_query.trim();
    let explicit = if let Some(rest) = text.strip_prefix('=') {
        text = rest.trim();
        true
    } else {
        false
    };
    if text.is_empty() {
        return None;
    }

    if let Some(conv) = try_unit_conversion(text) {
        return Some(conv);
    }

    let low = text.to_ascii_lowercase();
    let looks_math = explicit
        || low.starts_with("0x")
        || low.starts_with("0b")
        || low.starts_with("0o")
        || text.chars().any(|c| matches!(c, '+' | '-' | '*' | '/' | '%' | '^' | '(' | ')'))
        || ["sqrt", "sin", "cos", "tan", "log", "log10", "abs", "round", "pow", "pi"]
            .iter()
            .any(|f| low.contains(f));
    if !looks_math {
        return None;
    }

    let toks = tokenize_math(text).ok()?;
    if toks.is_empty() {
        return None;
    }
    let mut parser = MathParser { toks: &toks, pos: 0 };
    let val = parser.parse_expr().ok()?;
    if parser.pos != toks.len() {
        return None;
    }
    let out = format_num(val).ok()?;
    let mut subtitle = "Anlık hesaplama".to_string();
    if (val - val.round()).abs() < 1e-9 && val.abs() <= 0xFF_FFFF as f64 {
        let ival = val.round() as i64;
        if low.starts_with("0x") || low.starts_with("0b") || low.starts_with("0o") || explicit {
            subtitle = format!("HEX: 0x{ival:X} · BIN: 0b{ival:b}");
        }
    }
    Some(json!({
        "expression": text,
        "result": out,
        "copy_value": out,
        "subtitle": subtitle,
    }))
}

pub fn filter_apps(raw_query: &str, limit: usize) -> Vec<Value> {
    let q = raw_query.trim().to_ascii_lowercase();
    let mut apps = scan_desktop_apps(true);
    if q.is_empty() {
        apps.sort_by(|a, b| {
            let pa = usize::from(!matches!(
                a["category"].as_str().unwrap_or(""),
                "ArtCraft" | "BörüWin" | "Web"
            ));
            let pb = usize::from(!matches!(
                b["category"].as_str().unwrap_or(""),
                "ArtCraft" | "BörüWin" | "Web"
            ));
            pa.cmp(&pb).then_with(|| {
                a["name"]
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .cmp(&b["name"].as_str().unwrap_or("").to_ascii_lowercase())
            })
        });
        apps.truncate(limit);
        return apps;
    }

    let mut scored: Vec<(i32, Value)> = Vec::new();
    for app in apps {
        let nl = app["name"].as_str().unwrap_or("").to_ascii_lowercase();
        let gl = app["generic_name"].as_str().unwrap_or("").to_ascii_lowercase();
        let kl = app["keywords"].as_str().unwrap_or("").to_ascii_lowercase();
        let il = app["id"].as_str().unwrap_or("").to_ascii_lowercase();
        let score = if nl == q {
            120
        } else if nl.starts_with(&q) {
            100
        } else if nl.contains(&q) {
            80
        } else if il.contains(&q) || gl.contains(&q) || kl.contains(&q) {
            55
        } else {
            0
        };
        if score > 0 {
            scored.push((score, app));
        }
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0).then_with(|| {
            a.1["name"]
                .as_str()
                .unwrap_or("")
                .to_ascii_lowercase()
                .cmp(&b.1["name"].as_str().unwrap_or("").to_ascii_lowercase())
        })
    });
    scored.into_iter().take(limit).map(|(_, a)| a).collect()
}

pub fn build_web_action(raw_query: &str) -> Option<Value> {
    let text = raw_query.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(rest) = text.strip_prefix('?') {
        let q = rest.trim();
        let (url, title, argv) = if !q.is_empty() {
            (
                format!("https://duckduckgo.com/?q={}", url_encode_query(q)),
                format!("DuckDuckGo'da ara: {q}"),
                json!(["boru-web", q]),
            )
        } else {
            (
                "https://duckduckgo.com/".to_string(),
                "BörüWeb (DuckDuckGo)".to_string(),
                json!(["boru-web"]),
            )
        };
        return Some(json!({"query": q, "url": url, "title": title, "argv": argv}));
    }
    if !text.contains(' ') {
        let has_scheme = text.contains("://");
        let looks_host = text.eq_ignore_ascii_case("localhost")
            || text.starts_with("localhost:")
            || text.split('/').next().unwrap_or("").contains('.');
        if has_scheme || looks_host {
            let url = if has_scheme {
                text.to_string()
            } else {
                format!("https://{text}")
            };
            return Some(json!({
                "query": text,
                "url": url,
                "title": format!("BörüWeb ile aç: {url}"),
                "argv": ["boru-web", text],
            }));
        }
    }
    None
}

fn cmd_query(text: &str, pinned_cwd: Option<&str>, limit: usize) -> i32 {
    let q = text.trim();
    let payload = if let Some(cwd) = pinned_cwd {
        let cwd_p = expand_tilde(cwd);
        json!({
            "mode": "pinned_cmd",
            "query": text,
            "pinned_cwd": cwd_p.to_string_lossy(),
            "math": if q.starts_with('=') { evaluate_math_or_unit(text) } else { None },
            "directories": [],
            "apps": [],
            "web_action": Value::Null,
            "command_action": {
                "cmd": q,
                "cwd": cwd_p.to_string_lossy(),
                "suggestions": ["ls -la", "git status", "pwd", "boru-wincmd status"],
            }
        })
    } else if let Some(cmd_str) = q.strip_prefix('>') {
        json!({
            "mode": "command",
            "query": text,
            "pinned_cwd": Value::Null,
            "math": Value::Null,
            "directories": [],
            "apps": [],
            "web_action": Value::Null,
            "command_action": {
                "cmd": cmd_str.trim(),
                "cwd": home_dir().to_string_lossy(),
                "suggestions": ["boru-power status", "boru-node status", "uname -a"],
            }
        })
    } else {
        let math_res = evaluate_math_or_unit(text);
        let web_act = build_web_action(text);
        let dirs = if q.starts_with('?') {
            Vec::new()
        } else {
            find_directories(text, limit.min(6))
        };
        let apps = if q.starts_with('=') || q.starts_with('?') {
            Vec::new()
        } else {
            filter_apps(text, limit)
        };
        json!({
            "mode": "unified",
            "query": text,
            "pinned_cwd": Value::Null,
            "math": math_res,
            "directories": dirs,
            "apps": apps,
            "web_action": web_act,
            "command_action": Value::Null,
        })
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
    );
    0
}

fn cmd_exec(cmd_str: &str, cwd_arg: Option<&str>, timeout_sec: f64) -> i32 {
    let target_cwd = cwd_arg.map(expand_tilde).unwrap_or_else(home_dir);
    let argv = match split_shell_words(cmd_str.trim()) {
        Ok(v) if !v.is_empty() => v,
        Ok(_) => {
            println!(
                "{}",
                json!({"ok": false, "exit_code": 2, "cwd": target_cwd.to_string_lossy(), "output": "Komut boş.", "duration_ms": 0})
            );
            return 2;
        }
        Err(e) => {
            println!(
                "{}",
                json!({"ok": false, "exit_code": 2, "cwd": target_cwd.to_string_lossy(), "output": e, "duration_ms": 0})
            );
            return 2;
        }
    };
    if !target_cwd.is_dir() {
        println!(
            "{}",
            json!({"ok": false, "exit_code": 2, "cwd": target_cwd.to_string_lossy(), "output": format!("Dizin bulunamadı: {}", target_cwd.display()), "duration_ms": 0})
        );
        return 2;
    }

    let _ = record_recent_dir(&target_cwd.to_string_lossy());
    let prev_dir = env::current_dir().ok();
    let _ = env::set_current_dir(&target_cwd);
    let t0 = Instant::now();
    let (rc, out, err) = run_cmd_owned(
        &argv,
        None,
        Duration::from_secs_f64(timeout_sec.clamp(0.5, 300.0)),
    );
    let elapsed_ms = t0.elapsed().as_millis() as u64;
    if let Some(pd) = prev_dir {
        let _ = env::set_current_dir(pd);
    }

    let mut combined = if err.is_empty() {
        out
    } else if out.is_empty() {
        err
    } else {
        format!("{out}\n{err}")
    };
    if combined.len() > 32768 {
        combined.truncate(32768);
        combined.push_str("\n... [çıktı 32KB ile sınırlandırıldı]");
    }
    println!(
        "{}",
        json!({
            "ok": rc == 0,
            "exit_code": rc,
            "cwd": target_cwd.to_string_lossy(),
            "output": combined.trim_end_matches('\n'),
            "duration_ms": elapsed_ms,
        })
    );
    0
}

pub fn run_self_check() -> i32 {
    let m1 = evaluate_math_or_unit("= 2 + 3 * 4");
    let m2 = evaluate_math_or_unit("100 c to f");
    let m3 = evaluate_math_or_unit("255 to hex");
    if m1.as_ref().and_then(|v| v["result"].as_str()) != Some("14")
        || m2.as_ref().and_then(|v| v["copy_value"].as_str()) != Some("212")
        || m3.as_ref().and_then(|v| v["result"].as_str()) != Some("0xFF")
    {
        return 1;
    }
    println!("[boru-launcher-index] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-launcher-index <komut> [seçenekler]

BörüFastTerminal İndeksleme, Klasör Kilitleme, Matematik ve Komut Motoru

Komutlar:
  query [metin] [--cwd DIR] [--limit N] [--json]   Birleşik arama sorgusu çalıştır
  refresh [--json]                                 Uygulama önbelleğini yenile
  exec --cmd <KOMUT> [--cwd DIR] [--timeout S]     Belirtilen dizinde komut çalıştır
  record-dir <yol>                                 Klasörü son kullanılanlara ekle
  apps [--json]                                    Tüm .desktop uygulamalarını JSON bas

Seçenekler:
  --check                                          Matematik/birim/indeks öz-denetimi
  -h, --help                                       Bu yardım metnini göster"
    );
}

fn flag_val<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    for i in 0..args.len() {
        if args[i] == key {
            return args.get(i + 1).map(String::as_str);
        }
        if let Some(v) = args[i].strip_prefix(&prefix) {
            return Some(v);
        }
    }
    None
}

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || has_help_flag(args) {
        print_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_self_check();
    }

    let rest = &args[1..];
    match args[0].as_str() {
        "query" => {
            let cwd = flag_val(rest, "--cwd");
            let limit = flag_val(rest, "--limit")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(8);
            let mut text = String::new();
            let mut i = 0;
            while i < rest.len() {
                if matches!(rest[i].as_str(), "--cwd" | "--limit") {
                    i += 2;
                    continue;
                }
                if !rest[i].starts_with('-') && text.is_empty() {
                    text = rest[i].clone();
                }
                i += 1;
            }
            cmd_query(&text, cwd, limit)
        }
        "refresh" => {
            let apps = scan_desktop_apps(false);
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"ok": true, "count": apps.len(), "apps": apps}))
                    .unwrap_or_else(|_| "{}".into())
            );
            0
        }
        "exec" => {
            let Some(cmd_s) = flag_val(rest, "--cmd") else {
                eprintln!("[boru-launcher-index] --cmd gerekli");
                return 2;
            };
            let cwd = flag_val(rest, "--cwd");
            let timeout = flag_val(rest, "--timeout")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(15.0);
            cmd_exec(cmd_s, cwd, timeout)
        }
        "record-dir" => {
            let Some(p) = rest.first() else { return 2 };
            let recent = record_recent_dir(p);
            println!("{}", json!({"ok": true, "recent": recent}));
            0
        }
        "apps" => {
            let apps = scan_desktop_apps(false);
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"apps": apps}))
                    .unwrap_or_else(|_| "{}".into())
            );
            0
        }
        other => {
            eprintln!("[boru-launcher-index] Bilinmeyen komut: '{other}'. Yardım için: boru-launcher-index --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_math_units_and_web() {
        assert_eq!(run_self_check(), 0);
        assert_eq!(
            evaluate_math_or_unit("sqrt(81) + 2^3").unwrap()["result"].as_str(),
            Some("17")
        );
        assert_eq!(
            evaluate_math_or_unit("2 gib to mib").unwrap()["copy_value"].as_str(),
            Some("2048")
        );
        let w = build_web_action("?boru os").unwrap();
        assert!(w["url"].as_str().unwrap().contains("duckduckgo.com"));
    }
}
