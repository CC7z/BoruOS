//! BörüApps v2.0 GTK4 UI (`boru-ui-rs` BoruWindowShell + 20px floating sheet + connected sidebar)
//! for Kurulu Uygulamalar, Proton-GE Yönetimi, ArtCraft, and Flatpak / BörüWin management.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use boru_ui_rs::{format_bytes, spawn_detached, BoruWindowShell, ThemeController};
use chrono::{DateTime, Local};
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, Button, Entry, FlowBox, Label, Orientation, Overflow,
    PolicyType, ScrolledWindow, SelectionMode, Stack, StackTransitionType, Switch,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::{self, ArtCraftApp, InstalledProton, ProtonRelease};
use crate::games;
use crate::http_cache::{
    config_dir, data_dir, find_in_path, home_dir, now_iso, run_cmd_args, write_atomic_json,
    TempDirGuard,
};
use crate::store_ui::{
    clear_box, clear_flowbox, install_suite_css, make_badge, make_btn, make_empty_state,
    make_error_state, make_heading, make_muted, make_nav_btn, make_section,
};

const DEFAULT_MANGOHUD_CONF: &str = "/etc/boru-os/mangohud/MangoHud.conf";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub id: String,
    pub name: String,
    pub source: String,
    pub kind: String,
    pub badge: String,
    pub account_label: String,
    #[serde(default)]
    pub vault_name: Option<String>,
    #[serde(default)]
    pub no_net: bool,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub exe_path: Option<String>,
    #[serde(default)]
    pub package_name: Option<String>,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub proton_path: Option<String>,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub extra_args: String,
    #[serde(default)]
    pub extra_env: String,
    #[serde(default)]
    pub hud_enabled: bool,
    #[serde(default)]
    pub turbo_enabled: bool,
    #[serde(default)]
    pub last_played_at: Option<String>,
    #[serde(default)]
    pub launch_count: u64,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UsageRecord {
    pub last_played_at: Option<String>,
    pub launch_count: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub entry_id: String,
    pub name: String,
    pub pre_commands: Vec<Vec<String>>,
    pub argv: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub hud_enabled: bool,
    pub turbo_enabled: bool,
}

pub fn custom_library_path() -> PathBuf {
    env::var("BORU_APPS_LIBRARY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config_dir().join("apps-library.json"))
}

pub fn usage_path() -> PathBuf {
    env::var("BORU_APPS_USAGE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config_dir().join("apps-usage.json"))
}

pub fn vaults_root() -> PathBuf {
    env::var("BORU_VAULTS_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/boru-vaults"))
}

pub fn boruwin_root() -> PathBuf {
    env::var("BORU_WIN_ROOT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/boru-win"))
}

pub fn load_custom_library(path: Option<&Path>) -> Vec<LibraryEntry> {
    let fp = path.map(PathBuf::from).unwrap_or_else(custom_library_path);
    fs::read_to_string(fp)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<LibraryEntry>>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_custom_library(items: &[LibraryEntry], path: Option<&Path>) -> Result<(), String> {
    let fp = path.map(PathBuf::from).unwrap_or_else(custom_library_path);
    write_atomic_json(&fp, &items)
}

pub fn add_or_update_custom_entry(
    mut entry: LibraryEntry,
    path: Option<&Path>,
) -> Result<(Vec<LibraryEntry>, LibraryEntry), String> {
    let mut items = load_custom_library(path);
    if entry.id.trim().is_empty() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        entry.id = format!("custom:{:x}", ts & 0xFFFF_FFFF);
    }
    entry.source = "custom".into();
    if entry.kind.is_empty() {
        entry.kind = "game".into();
    }
    if entry.badge.is_empty() {
        entry.badge = if let Some(v) = entry.vault_name.as_deref().filter(|s| !s.is_empty()) {
            format!("Harici • {v}")
        } else {
            format!(
                "Harici • {}",
                entry.prefix.as_deref().unwrap_or("default")
            )
        };
    }
    items.retain(|x| x.id != entry.id);
    items.insert(0, entry.clone());
    save_custom_library(&items, path)?;
    Ok((items, entry))
}

pub fn delete_custom_entry(entry_id: &str, path: Option<&Path>) -> Result<Vec<LibraryEntry>, String> {
    let mut items = load_custom_library(path);
    items.retain(|x| x.id != entry_id);
    save_custom_library(&items, path)?;
    Ok(items)
}

pub fn load_usage(path: Option<&Path>) -> BTreeMap<String, UsageRecord> {
    let fp = path.map(PathBuf::from).unwrap_or_else(usage_path);
    fs::read_to_string(fp)
        .ok()
        .and_then(|raw| serde_json::from_str::<BTreeMap<String, UsageRecord>>(&raw).ok())
        .unwrap_or_default()
}

pub fn record_usage(entry_id: &str, path: Option<&Path>) -> Result<(), String> {
    let fp = path.map(PathBuf::from).unwrap_or_else(usage_path);
    let mut usage = load_usage(Some(&fp));
    let count = usage.get(entry_id).map(|u| u.launch_count).unwrap_or(0) + 1;
    usage.insert(
        entry_id.to_string(),
        UsageRecord {
            last_played_at: Some(now_iso()),
            launch_count: count,
        },
    );
    write_atomic_json(&fp, &usage)
}

pub fn format_last_played(iso_str: Option<&str>, launch_count: u64) -> String {
    let Some(s) = iso_str.filter(|x| !x.trim().is_empty()) else {
        return "Henüz başlatılmadı".into();
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        let local_dt: DateTime<Local> = dt.with_timezone(&Local);
        let stamp = local_dt.format("%d.%m.%Y %H:%M");
        if launch_count > 0 {
            return format!("Son: {stamp} • {launch_count} kez");
        }
        return format!("Son: {stamp}");
    }
    format!("Son: {s}")
}

fn split_simple_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn clean_desktop_exec(raw: &str) -> Vec<String> {
    split_simple_args(raw)
        .into_iter()
        .filter(|tok| {
            !matches!(
                tok.as_str(),
                "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%i" | "%c" | "%k" | "%v" | "%m"
            )
        })
        .collect()
}

fn parse_desktop_entry(path: &Path) -> Option<BTreeMap<String, String>> {
    let raw = fs::read_to_string(path).ok()?;
    let mut in_section = false;
    let mut map = BTreeMap::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if s.starts_with('[') && s.ends_with(']') {
            in_section = s == "[Desktop Entry]";
            continue;
        }
        if in_section {
            if let Some((k, v)) = s.split_once('=') {
                map.entry(k.trim().to_string())
                    .or_insert_with(|| v.trim().to_string());
            }
        }
    }
    if map.is_empty() {
        None
    } else {
        Some(map)
    }
}

fn scan_steamapps_dir(steamapps: &Path) -> Vec<games::SteamAppManifest> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(steamapps) else {
        return out;
    };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    files.sort();
    for p in files {
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !fname.starts_with("appmanifest_") || !fname.ends_with(".acf") {
            continue;
        }
        if let Ok(txt) = fs::read_to_string(&p) {
            if let Some(m) = games::parse_steam_acf(&txt) {
                let low = m.name.to_ascii_lowercase();
                if !low.contains("proton") && !low.contains("steam linux runtime") {
                    out.push(m);
                }
            }
        }
    }
    out
}

fn scan_heroic_dir(v_home: &Path) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    let leg_path = v_home.join(".config/heroic/legendaryConfig/legendary/installed.json");
    if let Ok(raw) = fs::read_to_string(leg_path) {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
            for (app_id, info) in map {
                if let Some(obj) = info.as_object() {
                    let title = obj
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&app_id)
                        .to_string();
                    found.push(("Epic".into(), app_id, title));
                }
            }
        }
    }
    let gog_path = v_home.join(".config/heroic/gog_store/installed.json");
    if let Ok(raw) = fs::read_to_string(gog_path) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(arr) = val.get("installed").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(app_name) = item.get("appName").and_then(|v| v.as_str()) {
                        let title = item
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or(app_name)
                            .to_string();
                        found.push(("GOG".into(), app_name.to_string(), title));
                    }
                }
            }
        }
    }
    found
}

pub fn scan_vault_entries(vroot: Option<&Path>, user_home: Option<&Path>) -> Vec<LibraryEntry> {
    let root = vroot.map(PathBuf::from).unwrap_or_else(vaults_root);
    let mut entries = Vec::new();
    let mut seen_ids = BTreeSet::new();

    if let Ok(rd) = fs::read_dir(&root) {
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            let vjson = dir.join("vault.json");
            let Ok(raw) = fs::read_to_string(&vjson) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let vname = v
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if vname.is_empty() {
                continue;
            }
            let no_net = v.get("no_net").and_then(|x| x.as_bool()).unwrap_or(false);
            let v_home = v
                .get("home_dir")
                .or_else(|| v.get("home"))
                .and_then(|x| x.as_str())
                .map(PathBuf::from)
                .unwrap_or_else(|| dir.join("home"));

            // Steam games in vault
            for sdir in [
                v_home.join(".local/share/Steam/steamapps"),
                v_home.join(".steam/steam/steamapps"),
            ] {
                for g in scan_steamapps_dir(&sdir) {
                    let eid = format!("vault:{vname}:steam:{}", g.appid);
                    if !seen_ids.insert(eid.clone()) {
                        continue;
                    }
                    let last_played = g.last_played_ts.and_then(|ts| {
                        DateTime::from_timestamp(ts, 0).map(|d| d.to_rfc3339())
                    });
                    entries.push(LibraryEntry {
                        id: eid,
                        name: g.name,
                        source: "vault".into(),
                        kind: "game".into(),
                        badge: format!("Steam • {vname}"),
                        account_label: vname.clone(),
                        vault_name: Some(vname.clone()),
                        no_net,
                        engine: "native".into(),
                        command: vec!["steam".into(), "-applaunch".into(), g.appid.clone()],
                        last_played_at: last_played,
                        description: format!(
                            "İzole Steam kasası '{vname}' üzerinden şifresiz başlatılır (#{}).",
                            g.appid
                        ),
                        ..Default::default()
                    });
                }
            }

            // Heroic / Epic / GOG games in vault
            for (hplat, happ_id, htitle) in scan_heroic_dir(&v_home) {
                let eid = format!("vault:{vname}:{}:{happ_id}", hplat.to_ascii_lowercase());
                if !seen_ids.insert(eid.clone()) {
                    continue;
                }
                entries.push(LibraryEntry {
                    id: eid,
                    name: htitle,
                    source: "vault".into(),
                    kind: "game".into(),
                    badge: format!("{hplat} • {vname}"),
                    account_label: vname.clone(),
                    vault_name: Some(vname.clone()),
                    no_net,
                    engine: "native".into(),
                    command: vec![
                        "heroic".into(),
                        "--no-gui".into(),
                        format!("heroic://launch/{happ_id}"),
                    ],
                    description: format!("İzole {hplat} kasası '{vname}' üzerinden başlatılır."),
                    ..Default::default()
                });
            }

            // Vault profile entry
            let veid = format!("vault:{vname}:profile");
            if seen_ids.insert(veid.clone()) {
                entries.push(LibraryEntry {
                    id: veid,
                    name: format!("{vname} (BörüVault Kasası)"),
                    source: "vault".into(),
                    kind: "app".into(),
                    badge: format!("Kasa • {vname}"),
                    account_label: vname.clone(),
                    vault_name: Some(vname.clone()),
                    no_net,
                    engine: "native".into(),
                    command: vec!["steam".into()],
                    description: format!("İzole BörüVault hesap profili: {vname}"),
                    ..Default::default()
                });
            }
        }
    }

    // Host user's main Steam library
    let uhome = user_home.map(PathBuf::from).unwrap_or_else(home_dir);
    for sdir in [
        uhome.join(".local/share/Steam/steamapps"),
        uhome.join(".steam/steam/steamapps"),
    ] {
        for g in scan_steamapps_dir(&sdir) {
            let eid = format!("steam-main:{}", g.appid);
            if !seen_ids.insert(eid.clone()) {
                continue;
            }
            let last_played = g
                .last_played_ts
                .and_then(|ts| DateTime::from_timestamp(ts, 0).map(|d| d.to_rfc3339()));
            entries.push(LibraryEntry {
                id: eid,
                name: g.name,
                source: "vault".into(),
                kind: "game".into(),
                badge: "Steam • Ana".into(),
                account_label: "Ana Hesap".into(),
                engine: "native".into(),
                command: vec!["steam".into(), "-applaunch".into(), g.appid.clone()],
                last_played_at: last_played,
                description: format!("Yerel Steam kütüphanesi (#{}).", g.appid),
                ..Default::default()
            });
        }
    }
    entries
}

pub fn scan_boruwin_entries(wroot: Option<&Path>, user_data: Option<&Path>) -> Vec<LibraryEntry> {
    let wr = wroot.map(PathBuf::from).unwrap_or_else(boruwin_root);
    let ud = user_data.map(PathBuf::from).unwrap_or_else(data_dir);
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();

    for idx_path in [wr.join("installed.json"), ud.join("boru-win/installed.json")] {
        let Ok(raw) = fs::read_to_string(&idx_path) else {
            continue;
        };
        let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        for rec in arr {
            let exe = rec
                .get("primary_executable")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let pname = rec
                .get("product_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if exe.is_empty() || pname.is_empty() {
                continue;
            }
            let prefix = rec
                .get("prefix")
                .and_then(|v| v.as_str())
                .unwrap_or("default")
                .to_string();
            let key = format!("{prefix}:{exe}").to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let slug = rec
                .get("slug")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| {
                    Path::new(exe)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("app")
                        .to_string()
                });
            let pfx_short = Path::new(&prefix)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&prefix);
            entries.push(LibraryEntry {
                id: format!("boruwin:{slug}"),
                name: pname.into(),
                source: "boruwin".into(),
                kind: "app".into(),
                badge: format!("BörüWin • {pfx_short}"),
                account_label: format!("Sanal C:\\ ({pfx_short})"),
                prefix: Some(prefix),
                exe_path: Some(exe.into()),
                engine: "umu".into(),
                last_played_at: rec
                    .get("installed_at")
                    .and_then(|v| v.as_str())
                    .map(ToOwned::to_owned),
                description: format!("Sanal C:\\ uygulaması ({exe})"),
                ..Default::default()
            });
        }
    }
    entries
}

pub fn scan_flatpak_entries() -> Vec<LibraryEntry> {
    if find_in_path("flatpak").is_none() {
        return Vec::new();
    }
    let Ok((0, out, _)) = run_cmd_args(
        "flatpak",
        &[
            "list".into(),
            "--app".into(),
            "--columns=name,application,version,origin".into(),
        ],
    ) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for line in out.lines() {
        let cols: Vec<&str> = line.split('\t').map(str::trim).collect();
        if cols.len() < 2 || cols[1].is_empty() {
            continue;
        }
        let name = if cols[0].is_empty() { cols[1] } else { cols[0] };
        let app_id = cols[1];
        let ver = cols.get(2).copied().unwrap_or("");
        let origin = cols.get(3).copied().unwrap_or("flathub");
        entries.push(LibraryEntry {
            id: format!("flatpak:{app_id}"),
            name: name.into(),
            source: "flatpak".into(),
            kind: "app".into(),
            badge: format!("Flatpak • {origin}"),
            account_label: origin.into(),
            package_name: Some(app_id.into()),
            engine: "flatpak".into(),
            command: vec!["flatpak".into(), "run".into(), app_id.into()],
            description: format!("Flatpak uygulaması ({app_id} {ver})"),
            ..Default::default()
        });
    }
    entries
}

pub fn scan_artcraft_entries() -> Vec<LibraryEntry> {
    catalog::load_artcraft_registry(None)
        .into_iter()
        .filter(|a| a.installed)
        .map(|a| LibraryEntry {
            id: format!("artcraft:{}", a.slug),
            name: a.name,
            source: "artcraft".into(),
            kind: "app".into(),
            badge: format!("ArtCraft • {}", a.category),
            account_label: a.install_source,
            package_name: Some(a.slug.clone()),
            engine: "native".into(),
            command: vec!["boru-artcraft".into(), "launch".into(), a.slug],
            description: a.summary,
            ..Default::default()
        })
        .collect()
}

pub fn scan_waydroid_entries() -> Vec<LibraryEntry> {
    catalog::installed_waydroid_list()
        .into_iter()
        .map(|a| LibraryEntry {
            id: format!("android:{}", a.id),
            name: a.name,
            source: "android".into(),
            kind: "app".into(),
            badge: "Android".into(),
            account_label: "Waydroid".into(),
            package_name: Some(a.id.clone()),
            engine: "android".into(),
            command: vec!["waydroid".into(), "app".into(), "launch".into(), a.id],
            description: a.description,
            ..Default::default()
        })
        .collect()
}

pub fn scan_native_desktop_entries(user_data: Option<&Path>) -> Vec<LibraryEntry> {
    let ud = user_data.map(PathBuf::from).unwrap_or_else(data_dir);
    let dirs = [ud.join("applications"), PathBuf::from("/usr/share/applications")];
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();

    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        files.sort();
        for fp in files {
            let fname = fp.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !fname.ends_with(".desktop")
                || fname.starts_with("boru-win-")
                || fname.starts_with("waydroid.")
                || fname == "boru-apps.desktop"
                || !seen.insert(fname.to_string())
            {
                continue;
            }
            let Some(de) = parse_desktop_entry(&fp) else {
                continue;
            };
            if de.get("Type").map(String::as_str) != Some("Application") {
                continue;
            }
            if de
                .get("NoDisplay")
                .map(|s| s.eq_ignore_ascii_case("true"))
                .unwrap_or(false)
                || de
                    .get("Hidden")
                    .map(|s| s.eq_ignore_ascii_case("true"))
                    .unwrap_or(false)
            {
                continue;
            }
            let name = de.get("Name").cloned().unwrap_or_default();
            let cmd = de
                .get("Exec")
                .map(|s| clean_desktop_exec(s))
                .unwrap_or_default();
            if name.is_empty() || cmd.is_empty() {
                continue;
            }
            let cats = de
                .get("Categories")
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let kind = if cats.contains("game") { "game" } else { "app" };
            let stem = fp.file_stem().and_then(|s| s.to_str()).unwrap_or(fname);
            let desc = de
                .get("Comment")
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| format!("Yerel uygulama ({})", cmd[0]));
            entries.push(LibraryEntry {
                id: format!("native:{stem}"),
                name,
                source: "native".into(),
                kind: kind.into(),
                badge: "Native".into(),
                account_label: "Linux Yerel".into(),
                engine: "native".into(),
                command: cmd,
                description: desc,
                ..Default::default()
            });
        }
    }
    entries
}

pub fn collect_unified_library(
    include_native: bool,
    vroot: Option<&Path>,
    wroot: Option<&Path>,
    custom_path: Option<&Path>,
    usage_file: Option<&Path>,
) -> Vec<LibraryEntry> {
    let usage = load_usage(usage_file);
    let mut all = load_custom_library(custom_path);
    all.extend(scan_vault_entries(vroot, None));
    all.extend(scan_boruwin_entries(wroot, None));
    all.extend(scan_flatpak_entries());
    all.extend(scan_artcraft_entries());
    all.extend(scan_waydroid_entries());
    if include_native {
        all.extend(scan_native_desktop_entries(None));
    }

    for entry in &mut all {
        if let Some(u) = usage.get(&entry.id) {
            if u.last_played_at.is_some() {
                entry.last_played_at = u.last_played_at.clone();
            }
            entry.launch_count = u.launch_count;
        }
    }

    let source_rank = |s: &str| match s {
        "custom" => 0,
        "vault" => 1,
        "boruwin" => 2,
        "artcraft" => 3,
        "flatpak" => 4,
        "android" => 5,
        _ => 6,
    };
    all.sort_by(|a, b| {
        source_rank(&a.source)
            .cmp(&source_rank(&b.source))
            .then_with(|| (a.kind != "game").cmp(&(b.kind != "game")))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    all
}

fn build_mangohud_config_str() -> String {
    let user_conf = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("MangoHud/MangoHud.conf");
    let target = if user_conf.is_file() {
        user_conf
    } else {
        PathBuf::from(DEFAULT_MANGOHUD_CONF)
    };
    if let Ok(raw) = fs::read_to_string(&target) {
        let lines: Vec<&str> = raw
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#') && *l != "no_display")
            .collect();
        if !lines.is_empty() {
            return lines.join(",");
        }
    }
    "legacy_layout=0,horizontal,horizontal_stretch=0,hud_no_margin,position=top-left,fps,gpu_stats,gpu_text=GPU,cpu_stats,cpu_text=CPU".into()
}

pub fn build_launch_plan(
    entry: &LibraryEntry,
    use_hud: Option<bool>,
    use_turbo: Option<bool>,
    default_proton_path: Option<&str>,
) -> LaunchPlan {
    let hud_on = use_hud.unwrap_or(entry.hud_enabled);
    let turbo_on = use_turbo.unwrap_or(entry.turbo_enabled);
    let engine = if entry.engine.trim().is_empty() {
        "umu".to_string()
    } else {
        entry.engine.to_ascii_lowercase()
    };

    let mut env_map = BTreeMap::new();
    for tok in split_simple_args(&entry.extra_env) {
        if let Some((k, v)) = tok.split_once('=') {
            if !k.is_empty() {
                env_map.insert(k.to_string(), v.to_string());
            }
        }
    }
    if hud_on {
        env_map.insert("MANGOHUD".into(), "1".into());
        env_map.insert("MANGOHUD_CONFIG".into(), build_mangohud_config_str());
    }
    let proton_override = entry
        .proton_path
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(default_proton_path);
    if matches!(engine.as_str(), "ge-proton" | "umu") {
        if let Some(pp) = proton_override {
            env_map.insert("PROTONPATH".into(), pp.to_string());
        }
    }

    let mut pre_commands = Vec::new();
    if turbo_on {
        pre_commands.push(vec!["boru-power".into(), "set".into(), "turbo".into()]);
    }

    let extra_args = split_simple_args(&entry.extra_args);
    let mut inner_cmd: Vec<String> = if let Some(exe) = entry
        .exe_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let low = exe.to_ascii_lowercase();
        let prefix = entry
            .prefix
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("default");
        if low.ends_with(".msi") {
            vec![
                "boru-win".into(),
                "install".into(),
                "--prefix".into(),
                prefix.into(),
                exe.into(),
            ]
        } else if low.ends_with(".exe") {
            let backend = if engine == "wine" { "wine" } else { "umu" };
            let mut cmd = vec![
                "boru-win".into(),
                "run".into(),
                "--prefix".into(),
                prefix.into(),
                "--backend".into(),
                backend.into(),
                exe.into(),
            ];
            cmd.extend(extra_args);
            cmd
        } else {
            let mut cmd = vec![exe.into()];
            cmd.extend(extra_args);
            cmd
        }
    } else if entry.source == "android" {
        if let Some(pkg) = entry.package_name.as_deref() {
            vec!["waydroid".into(), "app".into(), "launch".into(), pkg.into()]
        } else {
            entry.command.clone()
        }
    } else {
        let mut cmd = entry.command.clone();
        cmd.extend(extra_args);
        cmd
    };

    if hud_on
        && find_in_path("mangohud").is_some()
        && inner_cmd.first().map(String::as_str) != Some("mangohud")
        && !inner_cmd.is_empty()
    {
        inner_cmd.insert(0, "mangohud".into());
    }

    let final_argv = if let Some(vname) = entry
        .vault_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let mut v = vec!["boru-vault".into(), "run".into(), vname.into()];
        if entry.no_net {
            v.push("--no-net".into());
        }
        v.push("--".into());
        v.extend(inner_cmd);
        v
    } else {
        inner_cmd
    };

    LaunchPlan {
        entry_id: entry.id.clone(),
        name: entry.name.clone(),
        pre_commands,
        argv: final_argv,
        env: env_map,
        hud_enabled: hud_on,
        turbo_enabled: turbo_on,
    }
}

pub fn execute_launch_plan(entry: &LibraryEntry, plan: &LaunchPlan) -> Result<String, String> {
    let Some((prog, args)) = plan.argv.split_first() else {
        return Err("Başlatılacak komut bulunamadı.".into());
    };
    if matches!(
        prog.as_str(),
        "sh" | "bash" | "/bin/sh" | "/bin/bash" | "/usr/bin/sh" | "/usr/bin/bash"
    ) {
        return Err("Kabuk (sh/bash) doğrudan çalıştırılamaz.".into());
    }
    for pre in &plan.pre_commands {
        if let Some((pp, pargs)) = pre.split_first() {
            if find_in_path(pp).is_some() {
                let _ = run_cmd_args(pp, pargs);
            }
        }
    }

    let mut cmd = Command::new(prog);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in &plan.env {
        cmd.env(k, v);
    }
    cmd.spawn()
        .map_err(|e| format!("Başlatma hatası ({prog}): {e}"))?;
    let _ = record_usage(&entry.id, None);
    Ok(format!("{} başlatıldı.", entry.name))
}

// --- GTK4 BörüApps Window ---

fn spawn_bg<T: Send + 'static, F: FnOnce() -> T + Send + 'static, C: FnOnce(T) + 'static>(
    work: F,
    on_done: C,
) {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    let mut cb_opt = Some(on_done);
    glib::timeout_add_local(Duration::from_millis(50), move || match rx.try_recv() {
        Ok(res) => {
            if let Some(cb) = cb_opt.take() {
                cb(res);
            }
            glib::ControlFlow::Break
        }
        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
    });
}

#[derive(Clone)]
struct AppsCtx {
    shell: BoruWindowShell,
    _theme: ThemeController,
    stack: Stack,
    status_lbl: Label,
    nav_btns: Rc<RefCell<HashMap<String, Button>>>,
    hud_sw: Switch,
    turbo_sw: Switch,
    // Installed Library
    lib_entries: Rc<RefCell<Vec<LibraryEntry>>>,
    lib_source_filter: Rc<RefCell<String>>,
    lib_source_pills: Rc<RefCell<HashMap<String, Button>>>,
    lib_search: Entry,
    lib_flow: FlowBox,
    // Proton-GE
    proton_local_box: GtkBox,
    proton_remote_box: GtkBox,
    // ArtCraft
    artcraft_flow: FlowBox,
    // Flatpak / BörüWin
    flatpak_box: GtkBox,
    boruwin_box: GtkBox,
    wiz_name: Entry,
    wiz_exe: Entry,
    wiz_prefix: Entry,
    wiz_vault: Entry,
}

impl AppsCtx {
    fn set_status(&self, msg: &str) {
        self.status_lbl.set_label(msg);
    }

    fn switch_tab(&self, key: &str) {
        self.stack.set_visible_child_name(key);
        for (k, b) in self.nav_btns.borrow().iter() {
            if k == key {
                b.add_css_class("boru-nav-item-active");
            } else {
                b.remove_css_class("boru-nav-item-active");
            }
        }
    }

    fn refresh_all(&self) {
        self.set_status("Kurulu uygulamalar, Proton-GE, ArtCraft, Flatpak ve BörüWin taranıyor...");
        let ctx = self.clone();
        spawn_bg(
            || collect_unified_library(true, None, None, None, None),
            move |entries| {
                let count = entries.len();
                *ctx.lib_entries.borrow_mut() = entries;
                ctx.render_installed();
                ctx.render_flatpak_and_boruwin();
                ctx.set_status(&format!("{count} kurulu başlık hazır."));
            },
        );
        self.refresh_proton_local();
        self.refresh_artcraft();
    }

    fn render_installed(&self) {
        clear_flowbox(&self.lib_flow);
        let q = self.lib_search.text().to_string().to_ascii_lowercase();
        let sf = self.lib_source_filter.borrow().clone();
        let entries = self.lib_entries.borrow();
        let filtered: Vec<&LibraryEntry> = entries
            .iter()
            .filter(|e| {
                let src_ok = sf == "all" || e.source == sf || (sf == "games" && e.kind == "game");
                let q_ok = q.is_empty()
                    || format!("{} {} {} {}", e.name, e.id, e.badge, e.description)
                        .to_ascii_lowercase()
                        .contains(&q);
                src_ok && q_ok
            })
            .collect();

        if filtered.is_empty() {
            self.lib_flow.insert(
                &make_empty_state(
                    "Kurulu başlık bulunamadı",
                    "Filtreyi 'Tümü' yapın veya 'Flatpak / BörüWin' sekmesinden yeni uygulama ekleyin.",
                ),
                -1,
            );
            return;
        }
        for e in filtered {
            self.lib_flow.insert(&self.build_library_card(e), -1);
        }
    }

    fn build_library_card(&self, entry: &LibraryEntry) -> GtkBox {
        let card = GtkBox::new(Orientation::Vertical, 8);
        card.add_css_class("boru-store-card");
        card.set_size_request(290, -1);

        let top = GtkBox::new(Orientation::Horizontal, 8);
        let t = Label::new(Some(&entry.name));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        t.set_hexpand(true);
        t.set_ellipsize(pango::EllipsizeMode::End);
        top.append(&t);
        top.append(&make_badge(&entry.badge, "info"));
        card.append(&top);

        let desc = Label::new(Some(&entry.description));
        desc.add_css_class("boru-store-desc");
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        desc.set_lines(2);
        desc.set_ellipsize(pango::EllipsizeMode::End);
        card.append(&desc);

        card.append(&make_muted(&format_last_played(
            entry.last_played_at.as_deref(),
            entry.launch_count,
        )));

        let actions = GtkBox::new(Orientation::Horizontal, 8);
        let b_run = make_btn("Başlat", "primary");
        {
            let e_clone = entry.clone();
            let ctx = self.clone();
            b_run.connect_clicked(move |_| {
                let def_p = catalog::load_default_proton(None);
                let def_path = (!def_p.proton_path.is_empty()).then_some(def_p.proton_path.as_str());
                let plan = build_launch_plan(
                    &e_clone,
                    Some(ctx.hud_sw.is_active()),
                    Some(ctx.turbo_sw.is_active()),
                    def_path,
                );
                match execute_launch_plan(&e_clone, &plan) {
                    Ok(msg) => {
                        ctx.shell.show_toast(&msg, "ok");
                        ctx.set_status(&msg);
                    }
                    Err(err) => {
                        ctx.shell.show_toast(&err, "danger");
                        ctx.set_status(&format!("Başlatma hatası: {err}"));
                    }
                }
            });
        }
        actions.append(&b_run);

        if entry.source == "custom" {
            let b_del = make_btn("Sil", "danger");
            let eid = entry.id.clone();
            let ctx = self.clone();
            b_del.connect_clicked(move |_| {
                let _ = delete_custom_entry(&eid, None);
                ctx.refresh_all();
                ctx.shell.show_toast("Harici giriş silindi.", "info");
            });
            actions.append(&b_del);
        }
        card.append(&actions);
        card
    }

    fn refresh_proton_local(&self) {
        let installed = catalog::list_installed_protons(None, None);
        clear_box(&self.proton_local_box);
        if installed.is_empty() {
            self.proton_local_box.append(&make_empty_state(
                "Kurulu GE-Proton sürümü yok",
                "Sağ üstteki 'Sürümleri Getir' düğmesiyle Steam/UMU için GE-Proton indirebilirsiniz.",
            ));
            return;
        }
        for p in installed {
            self.proton_local_box.append(&self.build_proton_row(&p));
        }
    }

    fn build_proton_row(&self, p: &InstalledProton) -> GtkBox {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.add_css_class("boru-store-card");
        let info = GtkBox::new(Orientation::Vertical, 2);
        info.set_hexpand(true);
        let t = Label::new(Some(&p.name));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        info.append(&t);
        info.append(&make_muted(&p.path));
        row.append(&info);

        if p.is_default {
            row.append(&make_badge("Varsayılan (PROTONPATH)", "ok"));
        } else {
            let b_def = make_btn("Varsayılan Yap", "primary");
            let name = p.name.clone();
            let path = PathBuf::from(&p.path);
            let ctx = self.clone();
            b_def.connect_clicked(move |_| {
                match catalog::set_default_proton(&name, &path, None, None) {
                    Ok(_) => {
                        ctx.refresh_proton_local();
                        ctx.shell.show_toast(&format!("Varsayılan: {name}"), "ok");
                    }
                    Err(e) => ctx.shell.show_toast(&e, "danger"),
                }
            });
            row.append(&b_def);
        }

        let b_rm = make_btn("Kaldır", "danger");
        let name = p.name.clone();
        let ctx = self.clone();
        b_rm.connect_clicked(move |_| match catalog::remove_installed_proton(&name, None) {
            Ok(msg) => {
                ctx.refresh_proton_local();
                ctx.shell.show_toast(&msg, "ok");
            }
            Err(e) => ctx.shell.show_toast(&e, "danger"),
        });
        row.append(&b_rm);
        row
    }

    fn fetch_proton_releases(&self) {
        self.set_status("GE-Proton sürümleri çekiliyor...");
        let ctx = self.clone();
        spawn_bg(
            || catalog::fetch_proton_ge_releases(10),
            move |res| {
                clear_box(&ctx.proton_remote_box);
                match res {
                    Ok(list) if !list.is_empty() => {
                        for rel in list {
                            ctx.proton_remote_box
                                .append(&ctx.build_proton_release_row(&rel));
                        }
                        ctx.set_status("GE-Proton sürümleri yüklendi.");
                    }
                    Ok(_) => {
                        ctx.proton_remote_box.append(&make_empty_state(
                            "Sürüm bulunamadı",
                            "GitHub yanıtı boş döndü.",
                        ));
                    }
                    Err(e) => {
                        ctx.proton_remote_box
                            .append(&make_error_state("GE-Proton sürümleri alınamadı", &e));
                    }
                }
            },
        );
    }

    fn build_proton_release_row(&self, rel: &ProtonRelease) -> GtkBox {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.add_css_class("boru-store-card");
        let info = GtkBox::new(Orientation::Vertical, 2);
        info.set_hexpand(true);
        let t = Label::new(Some(&rel.tag_name));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        info.append(&t);
        info.append(&make_muted(&format!(
            "{} • {}",
            rel.published_at,
            format_bytes(rel.size)
        )));
        row.append(&info);

        let b_inst = make_btn("Kur", "primary");
        let rel_c = rel.clone();
        let ctx = self.clone();
        b_inst.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            let rel_bg = rel_c.clone();
            let ctx2 = ctx.clone();
            let btn_c = btn.clone();
            spawn_bg(
                move || {
                    catalog::install_proton_ge_release::<fn(u64, u64, &str)>(&rel_bg, None, None)
                },
                move |res| {
                    btn_c.set_sensitive(true);
                    match res {
                        Ok((msg, _)) => {
                            ctx2.refresh_proton_local();
                            ctx2.shell.show_toast(&msg, "ok");
                        }
                        Err(e) => ctx2.shell.show_toast(&e, "danger"),
                    }
                },
            );
        });
        row.append(&b_inst);
        row
    }

    fn refresh_artcraft(&self) {
        let apps = catalog::load_artcraft_registry(None);
        clear_flowbox(&self.artcraft_flow);
        for ac in &apps {
            self.artcraft_flow.insert(&self.build_artcraft_card(ac), -1);
        }
    }

    fn build_artcraft_card(&self, ac: &ArtCraftApp) -> GtkBox {
        let card = GtkBox::new(Orientation::Vertical, 8);
        card.add_css_class("boru-store-card");
        card.set_size_request(280, -1);

        let top = GtkBox::new(Orientation::Horizontal, 8);
        let t = Label::new(Some(&ac.name));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        t.set_hexpand(true);
        top.append(&t);
        top.append(&make_badge(&ac.category, "info"));
        if ac.installed {
            top.append(&make_badge("Kurulu", "ok"));
        }
        card.append(&top);

        let desc = Label::new(Some(&ac.summary));
        desc.add_css_class("boru-store-desc");
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        card.append(&desc);

        if !ac.binary_path.is_empty() {
            card.append(&make_muted(&ac.binary_path));
        }

        let actions = GtkBox::new(Orientation::Horizontal, 8);
        let item = catalog::make_catalog_app(
            "artcraft",
            "artcraft",
            &ac.slug,
            &ac.name,
            "Yaratıcı",
            &ac.summary,
        );
        if ac.installed {
            let b_run = make_btn("Başlat", "primary");
            let it = item.clone();
            let ctx = self.clone();
            b_run.connect_clicked(move |_| ctx.run_catalog_action(it.clone(), "launch"));
            actions.append(&b_run);

            let b_rm = make_btn("Kaldır", "danger");
            let it2 = item;
            let ctx2 = self.clone();
            b_rm.connect_clicked(move |_| ctx2.run_catalog_action(it2.clone(), "remove"));
            actions.append(&b_rm);
        } else {
            let b_inst = make_btn("Kur", "primary");
            let it = item;
            let ctx = self.clone();
            b_inst.connect_clicked(move |_| ctx.run_catalog_action(it.clone(), "install"));
            actions.append(&b_inst);
        }
        card.append(&actions);
        card
    }

    fn run_catalog_action(&self, item: catalog::CatalogApp, action: &str) {
        let act = action.to_string();
        self.set_status(&format!("{} ({act}) çalıştırılıyor...", item.name));
        let ctx = self.clone();
        spawn_bg(
            move || catalog::execute_app_action(&item, &act),
            move |res| match res {
                Ok(msg) => {
                    ctx.shell.show_toast(&msg, "ok");
                    ctx.refresh_all();
                }
                Err(e) => ctx.shell.show_toast(&e, "danger"),
            },
        );
    }

    fn render_flatpak_and_boruwin(&self) {
        let entries = self.lib_entries.borrow();

        // Flatpak list
        clear_box(&self.flatpak_box);
        let fps: Vec<&LibraryEntry> = entries.iter().filter(|e| e.source == "flatpak").collect();
        if fps.is_empty() {
            self.flatpak_box.append(&make_empty_state(
                "Kurulu Flatpak uygulaması bulunamadı",
                "BörüStore üzerinden Flathub uygulamaları kurduğunuzda burada listelenir.",
            ));
        } else {
            for fp in fps {
                let row = GtkBox::new(Orientation::Horizontal, 10);
                row.add_css_class("boru-store-card");
                let info = GtkBox::new(Orientation::Vertical, 2);
                info.set_hexpand(true);
                let t = Label::new(Some(&fp.name));
                t.add_css_class("boru-store-card-title");
                t.set_xalign(0.0);
                info.append(&t);
                info.append(&make_muted(&fp.description));
                row.append(&info);

                let b_run = make_btn("Başlat", "primary");
                let e_c = fp.clone();
                let ctx = self.clone();
                b_run.connect_clicked(move |_| {
                    let plan = build_launch_plan(&e_c, Some(false), Some(false), None);
                    match execute_launch_plan(&e_c, &plan) {
                        Ok(msg) => ctx.shell.show_toast(&msg, "ok"),
                        Err(err) => ctx.shell.show_toast(&err, "danger"),
                    }
                });
                row.append(&b_run);

                if let Some(pkg) = fp.package_name.clone() {
                    let b_rm = make_btn("Kaldır", "danger");
                    let name = fp.name.clone();
                    let ctx2 = self.clone();
                    b_rm.connect_clicked(move |_| {
                        let it = catalog::make_catalog_app("flatpak", "flathub", &pkg, &name, "Araçlar", "");
                        ctx2.run_catalog_action(it, "remove");
                    });
                    row.append(&b_rm);
                }
                self.flatpak_box.append(&row);
            }
        }

        // BörüWin list
        clear_box(&self.boruwin_box);
        let bws: Vec<&LibraryEntry> = entries
            .iter()
            .filter(|e| e.source == "boruwin" || e.source == "custom")
            .collect();
        if bws.is_empty() {
            self.boruwin_box.append(&make_empty_state(
                "Kurulu BörüWin / Windows uygulaması yok",
                "Aşağıdaki formdan .exe veya .msi Windows uygulamanızı Sanal C:\\ önekiyle ekleyebilirsiniz.",
            ));
        } else {
            for bw in bws {
                let row = GtkBox::new(Orientation::Horizontal, 10);
                row.add_css_class("boru-store-card");
                let info = GtkBox::new(Orientation::Vertical, 2);
                info.set_hexpand(true);
                let t = Label::new(Some(&bw.name));
                t.add_css_class("boru-store-card-title");
                t.set_xalign(0.0);
                info.append(&t);
                info.append(&make_muted(&bw.description));
                row.append(&info);
                row.append(&make_badge(&bw.badge, "info"));

                let b_run = make_btn("Başlat", "primary");
                let e_c = bw.clone();
                let ctx = self.clone();
                b_run.connect_clicked(move |_| {
                    let def_p = catalog::load_default_proton(None);
                    let def_path = (!def_p.proton_path.is_empty()).then_some(def_p.proton_path.as_str());
                    let plan = build_launch_plan(
                        &e_c,
                        Some(ctx.hud_sw.is_active()),
                        Some(ctx.turbo_sw.is_active()),
                        def_path,
                    );
                    match execute_launch_plan(&e_c, &plan) {
                        Ok(msg) => ctx.shell.show_toast(&msg, "ok"),
                        Err(err) => ctx.shell.show_toast(&err, "danger"),
                    }
                });
                row.append(&b_run);
                self.boruwin_box.append(&row);
            }
        }
    }
}

fn make_scroll(child: &impl IsA<gtk4::Widget>) -> ScrolledWindow {
    let sc = ScrolledWindow::new();
    sc.set_policy(PolicyType::Never, PolicyType::Automatic);
    sc.set_hexpand(true);
    sc.set_vexpand(true);
    sc.set_child(Some(child));
    sc
}

fn make_flow() -> FlowBox {
    let fb = FlowBox::new();
    fb.set_selection_mode(SelectionMode::None);
    fb.set_row_spacing(14);
    fb.set_column_spacing(14);
    fb.set_min_children_per_line(1);
    fb.set_max_children_per_line(3);
    fb.set_valign(Align::Start);
    fb
}

pub fn launch_gui(initial_tab: &str) -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.apps")
        .build();
    let start_tab = initial_tab.to_string();
    app.connect_activate(move |a| {
        build_and_present(a, &start_tab);
    });
    let code = app.run_with_args::<&str>(&[]);
    if code == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn build_and_present(app: &Application, start_tab: &str) {
    let theme = ThemeController::install();
    install_suite_css(&theme);

    let shell = BoruWindowShell::new(
        app,
        "BörüApps",
        "Kurulu Uygulamalar • Proton-GE • ArtCraft • Flatpak / BörüWin",
        1200,
        760,
        true,
    );

    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // --- Left Translucent Sidebar ---
    let side = GtkBox::new(Orientation::Vertical, 10);
    side.add_css_class("boru-store-sidebar");
    side.set_size_request(248, -1);
    side.set_vexpand(true);

    let brand = GtkBox::new(Orientation::Vertical, 2);
    brand.set_margin_start(8);
    brand.set_margin_end(8);
    let b_t = Label::new(Some("BörüApps"));
    b_t.add_css_class("boru-heading");
    b_t.set_xalign(0.0);
    let b_s = Label::new(Some("Birleşik Kütüphane & Çalışma Ortamı"));
    b_s.add_css_class("boru-caption");
    b_s.set_xalign(0.0);
    brand.append(&b_t);
    brand.append(&b_s);
    side.append(&brand);

    let nav_inner = GtkBox::new(Orientation::Vertical, 4);
    nav_inner.append(&make_section("Yönetim"));
    let nav_btns: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    for (k, lbl) in [
        ("installed", "Kurulu Uygulamalar"),
        ("proton", "Proton-GE Yönetimi"),
        ("artcraft", "ArtCraft"),
        ("flatpak_win", "Flatpak / BörüWin"),
    ] {
        let btn = make_nav_btn(lbl);
        nav_btns.borrow_mut().insert(k.into(), btn.clone());
        nav_inner.append(&btn);
    }
    side.append(&make_scroll(&nav_inner));

    // Sidebar footer controls
    let footer = GtkBox::new(Orientation::Vertical, 8);
    footer.add_css_class("boru-store-status-card");
    let hud_row = GtkBox::new(Orientation::Horizontal, 8);
    let hud_lbl = Label::new(Some("BörüGame HUD"));
    hud_lbl.set_xalign(0.0);
    hud_lbl.set_hexpand(true);
    let hud_sw = Switch::new();
    hud_sw.set_active(true);
    hud_row.append(&hud_lbl);
    hud_row.append(&hud_sw);
    footer.append(&hud_row);

    let turbo_row = GtkBox::new(Orientation::Horizontal, 8);
    let turbo_lbl = Label::new(Some("Turbo Güç"));
    turbo_lbl.set_xalign(0.0);
    turbo_lbl.set_hexpand(true);
    let turbo_sw = Switch::new();
    turbo_row.append(&turbo_lbl);
    turbo_row.append(&turbo_sw);
    footer.append(&turbo_row);

    let btn_store = make_btn("BörüStore'u Aç", "default");
    let btn_refresh = make_btn("Yenile", "flat");
    footer.append(&btn_store);
    footer.append(&btn_refresh);
    side.append(&footer);

    root.append(&side);

    // --- Right 20px Floating Content Sheet ---
    let right = GtkBox::new(Orientation::Vertical, 0);
    right.add_css_class("boru-sheet");
    right.set_hexpand(true);
    right.set_vexpand(true);
    right.set_overflow(Overflow::Hidden);

    let stack = Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(140);

    // 1. Installed Apps Tab
    let inst_page = GtkBox::new(Orientation::Vertical, 10);
    inst_page.add_css_class("boru-store-viewport");
    let lib_search = Entry::new();
    lib_search.add_css_class("boru-store-search");
    lib_search.set_placeholder_text(Some("Kurulu oyun veya uygulama ara..."));
    inst_page.append(&lib_search);

    let lib_src_bar = GtkBox::new(Orientation::Horizontal, 6);
    let lib_source_pills: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    for (k, lbl) in [
        ("all", "Tümü"),
        ("games", "Oyunlar"),
        ("vault", "Kasalar / Steam"),
        ("flatpak", "Flatpak"),
        ("artcraft", "ArtCraft"),
        ("boruwin", "BörüWin"),
        ("native", "Linux Yerel"),
    ] {
        let b = Button::with_label(lbl);
        b.add_css_class("boru-store-pill");
        if k == "all" {
            b.add_css_class("boru-store-pill-active");
        }
        lib_source_pills.borrow_mut().insert(k.into(), b.clone());
        lib_src_bar.append(&b);
    }
    inst_page.append(&lib_src_bar);

    let lib_flow = make_flow();
    inst_page.append(&make_scroll(&lib_flow));
    stack.add_named(&inst_page, Some("installed"));

    // 2. Proton-GE Management Tab
    let pr_page = GtkBox::new(Orientation::Vertical, 12);
    pr_page.add_css_class("boru-store-viewport");
    let pr_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let pr_h = make_heading("Proton-GE Yönetimi");
    pr_h.set_hexpand(true);
    let pr_fetch_btn = make_btn("Sürümleri Getir", "primary");
    pr_hdr.append(&pr_h);
    pr_hdr.append(&pr_fetch_btn);
    pr_page.append(&pr_hdr);
    pr_page.append(&make_section("Kurulu GE-Proton Sürümleri"));
    let proton_local_box = GtkBox::new(Orientation::Vertical, 8);
    pr_page.append(&proton_local_box);
    pr_page.append(&make_section("İndirilebilir GloriousEggroll Sürümleri"));
    let proton_remote_box = GtkBox::new(Orientation::Vertical, 8);
    pr_page.append(&make_scroll(&proton_remote_box));
    stack.add_named(&pr_page, Some("proton"));

    // 3. ArtCraft Tab
    let ac_page = GtkBox::new(Orientation::Vertical, 12);
    ac_page.add_css_class("boru-store-viewport");
    ac_page.append(&make_heading("ArtCraft Yaratıcı Paket (17 Yerel Rust Aracı)"));
    let artcraft_flow = make_flow();
    ac_page.append(&make_scroll(&artcraft_flow));
    stack.add_named(&ac_page, Some("artcraft"));

    // 4. Flatpak / BörüWin Tab
    let fw_page = GtkBox::new(Orientation::Vertical, 14);
    fw_page.add_css_class("boru-store-viewport");
    fw_page.append(&make_heading("Flatpak Uygulamaları"));
    let flatpak_box = GtkBox::new(Orientation::Vertical, 8);
    fw_page.append(&flatpak_box);

    fw_page.append(&make_heading("BörüWin (Sanal C:\\) & Harici Windows Uygulamaları"));
    let boruwin_box = GtkBox::new(Orientation::Vertical, 8);
    fw_page.append(&boruwin_box);

    let wiz = GtkBox::new(Orientation::Vertical, 8);
    wiz.add_css_class("boru-card");
    wiz.append(&make_section("+ Harici Windows / Oyun Ekle"));
    let wiz_name = Entry::new();
    wiz_name.set_placeholder_text(Some("Uygulama veya Oyun Adı"));
    let wiz_exe = Entry::new();
    wiz_exe.set_placeholder_text(Some("Çalıştırılabilir Yol (.exe, .msi veya yerel dosya)"));
    let wiz_prefix = Entry::new();
    wiz_prefix.set_placeholder_text(Some("BörüWin Öneki (varsayılan: default)"));
    let wiz_vault = Entry::new();
    wiz_vault.set_placeholder_text(Some("BörüVault Kasa Adı (isteğe bağlı)"));
    let wiz_save = make_btn("Kütüphaneye Ekle", "primary");
    wiz.append(&wiz_name);
    wiz.append(&wiz_exe);
    wiz.append(&wiz_prefix);
    wiz.append(&wiz_vault);
    wiz.append(&wiz_save);
    fw_page.append(&wiz);
    stack.add_named(&make_scroll(&fw_page), Some("flatpak_win"));

    right.append(&stack);
    root.append(&right);

    let status_lbl = Label::new(Some("BörüApps v2.0 hazır."));
    status_lbl.set_xalign(0.0);
    status_lbl.add_css_class("boru-mono");
    shell.set_statusbar(Some(&status_lbl));
    shell.set_body(&root);

    let ctx = AppsCtx {
        shell: shell.clone(),
        _theme: theme,
        stack,
        status_lbl,
        nav_btns: nav_btns.clone(),
        hud_sw,
        turbo_sw,
        lib_entries: Rc::new(RefCell::new(Vec::new())),
        lib_source_filter: Rc::new(RefCell::new("all".into())),
        lib_source_pills: lib_source_pills.clone(),
        lib_search: lib_search.clone(),
        lib_flow,
        proton_local_box,
        proton_remote_box,
        artcraft_flow,
        flatpak_box,
        boruwin_box,
        wiz_name: wiz_name.clone(),
        wiz_exe: wiz_exe.clone(),
        wiz_prefix: wiz_prefix.clone(),
        wiz_vault: wiz_vault.clone(),
    };

    for (k, btn) in nav_btns.borrow().iter() {
        let key = k.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| c.switch_tab(&key));
    }

    for (src, btn) in lib_source_pills.borrow().iter() {
        let s = src.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| {
            *c.lib_source_filter.borrow_mut() = s.clone();
            for (k, b) in c.lib_source_pills.borrow().iter() {
                if *k == s {
                    b.add_css_class("boru-store-pill-active");
                } else {
                    b.remove_css_class("boru-store-pill-active");
                }
            }
            c.render_installed();
        });
    }

    {
        let c = ctx.clone();
        lib_search.connect_changed(move |_| c.render_installed());
        let c = ctx.clone();
        btn_refresh.connect_clicked(move |_| c.refresh_all());
        let sh = shell.clone();
        btn_store.connect_clicked(move |_| {
            if let Err(e) = spawn_detached("boru-store", &[], None) {
                sh.show_toast(&format!("BörüStore başlatılamadı: {e}"), "warn");
            }
        });
        let c = ctx.clone();
        pr_fetch_btn.connect_clicked(move |_| c.fetch_proton_releases());
        let c = ctx.clone();
        wiz_save.connect_clicked(move |_| {
            let name = c.wiz_name.text().trim().to_string();
            let exe = c.wiz_exe.text().trim().to_string();
            if name.is_empty() || exe.is_empty() {
                c.shell.show_toast("Ad ve dosya yolu zorunludur.", "warn");
                return;
            }
            let prefix = c.wiz_prefix.text().trim().to_string();
            let vault = c.wiz_vault.text().trim().to_string();
            let entry = LibraryEntry {
                name: name.clone(),
                source: "custom".into(),
                kind: "game".into(),
                prefix: Some(if prefix.is_empty() { "default".into() } else { prefix }),
                vault_name: (!vault.is_empty()).then_some(vault),
                exe_path: Some(exe.clone()),
                engine: "ge-proton".into(),
                description: format!("Harici uygulama ({exe})"),
                ..Default::default()
            };
            match add_or_update_custom_entry(entry, None) {
                Ok(_) => {
                    c.wiz_name.set_text("");
                    c.wiz_exe.set_text("");
                    c.wiz_prefix.set_text("");
                    c.wiz_vault.set_text("");
                    c.refresh_all();
                    c.shell.show_toast(&format!("Kütüphaneye eklendi: {name}"), "ok");
                }
                Err(e) => c.shell.show_toast(&e, "danger"),
            }
        });
    }

    let valid = ["installed", "proton", "artcraft", "flatpak_win"];
    let target = if valid.contains(&start_tab) {
        start_tab
    } else {
        "installed"
    };
    ctx.switch_tab(target);
    ctx.refresh_all();
    shell.present();
}

// --- CLI & Headless Self-Check ---

pub fn print_help() {
    println!(
        "boru-apps — Börü OS v2.0 BörüApps (Saf Rust + GTK4)\n\
         \n\
         Kullanım:\n\
           boru-apps [--tab <sekme>]                   BörüApps penceresini açar\n\
           boru-apps --check                           GTK4 başlatmadan duman testi çalıştırır\n\
           boru-apps --help                            Bu yardım metnini gösterir\n\
           boru-apps list [--source S] [--json]        Birleşik kütüphaneyi listeler\n\
           boru-apps launch <id|ad> [--hud] [--turbo] [--dry-run]\n\
         \n\
         Sekmeler: installed | proton | artcraft | flatpak_win"
    );
}

pub fn run_self_check() -> Result<(), String> {
    let td = TempDirGuard::new("boru-apps-check")?;
    let root = td.path();

    // 1. Synthetic BörüVault with Steam .acf & Epic Heroic
    let vroot = root.join("vaults");
    let v1_home = vroot.join("steam-hesap-1/home");
    let sapps = v1_home.join(".local/share/Steam/steamapps");
    fs::create_dir_all(&sapps).map_err(|e| e.to_string())?;
    fs::write(
        vroot.join("steam-hesap-1/vault.json"),
        serde_json::json!({"name": "steam-hesap-1", "no_net": false, "home_dir": v1_home.display().to_string()}).to_string(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        sapps.join("appmanifest_1091500.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"1091500\"\n\t\"name\"\t\t\"Cyberpunk 2077\"\n\t\"LastPlayed\"\t\t\"1733900000\"\n}\n",
    )
    .map_err(|e| e.to_string())?;

    let v2_home = vroot.join("epic-hesap/home");
    let leg = v2_home.join(".config/heroic/legendaryConfig/legendary");
    fs::create_dir_all(&leg).map_err(|e| e.to_string())?;
    fs::write(
        vroot.join("epic-hesap/vault.json"),
        serde_json::json!({"name": "epic-hesap", "no_net": false, "home_dir": v2_home.display().to_string()}).to_string(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        leg.join("installed.json"),
        serde_json::json!({"Sugar": {"title": "Rocket League"}}).to_string(),
    )
    .map_err(|e| e.to_string())?;

    // 2. Synthetic BörüWin installed.json
    let wroot = root.join("boru-win");
    fs::create_dir_all(&wroot).map_err(|e| e.to_string())?;
    fs::write(
        wroot.join("installed.json"),
        serde_json::json!([{
            "slug": "7zip",
            "product_name": "7-Zip 24.08",
            "prefix": "default",
            "primary_executable": "/var/lib/boru-win/prefixes/default/drive_c/Program Files/7-Zip/7zFM.exe"
        }])
        .to_string(),
    )
    .map_err(|e| e.to_string())?;

    // 3. Synthetic Custom Entry & Launch Plan
    let lib_file = root.join("apps-library.json");
    let usage_file = root.join("apps-usage.json");
    let fake_proton = root.join("GE-Proton9-25");
    let (_, custom_ent) = add_or_update_custom_entry(
        LibraryEntry {
            name: "Elden Ring".into(),
            kind: "game".into(),
            vault_name: Some("steam-hesap-1".into()),
            prefix: Some("elden".into()),
            engine: "ge-proton".into(),
            proton_path: Some(fake_proton.display().to_string()),
            exe_path: Some("/mnt/win/Games/EldenRing/eldenring.exe".into()),
            hud_enabled: true,
            turbo_enabled: true,
            ..Default::default()
        },
        Some(&lib_file),
    )?;

    let entries = collect_unified_library(
        false,
        Some(&vroot),
        Some(&wroot),
        Some(&lib_file),
        Some(&usage_file),
    );
    let names: BTreeSet<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    for expected in ["Cyberpunk 2077", "Rocket League", "7-Zip 24.08", "Elden Ring"] {
        if !names.contains(expected) {
            return Err(format!("Beklenen başlık bulunamadı: {expected}"));
        }
    }

    let plan = build_launch_plan(&custom_ent, None, None, None);
    if plan.argv.get(0..4)
        != Some(&[
            "boru-vault".to_string(),
            "run".to_string(),
            "steam-hesap-1".to_string(),
            "--".to_string(),
        ])
    {
        return Err(format!("Beklenmeyen başlatma argümanları: {:?}", plan.argv));
    }
    if !plan.argv.iter().any(|a| a == "boru-win")
        || plan.env.get("MANGOHUD").map(String::as_str) != Some("1")
        || plan.env.get("PROTONPATH").map(String::as_str) != Some(&fake_proton.display().to_string())
        || !plan
            .pre_commands
            .iter()
            .any(|c| c == &["boru-power", "set", "turbo"])
    {
        return Err("LaunchPlan doğrulaması başarısız.".into());
    }

    println!("[boru-apps] self-check OK");
    Ok(())
}

pub fn run_cli(args: &[String]) -> ExitCode {
    if args.is_empty() {
        return launch_gui("installed");
    }
    match args[0].as_str() {
        "--help" | "-h" => {
            print_help();
            ExitCode::SUCCESS
        }
        "--check" => match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-apps] self-check HATA: {e}");
                ExitCode::FAILURE
            }
        },
        "--tab" => {
            let tab = args.get(1).map(String::as_str).unwrap_or("installed");
            launch_gui(tab)
        }
        "list" => {
            let mut source = "all".to_string();
            let mut as_json = false;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--source" => {
                        if let Some(v) = args.get(i + 1) {
                            source = v.clone();
                            i += 1;
                        }
                    }
                    "--json" => as_json = true,
                    "--help" | "-h" => {
                        print_help();
                        return ExitCode::SUCCESS;
                    }
                    _ => {}
                }
                i += 1;
            }
            let mut entries = collect_unified_library(true, None, None, None, None);
            if source != "all" {
                entries.retain(|e| e.source == source);
            }
            if as_json {
                let payload = serde_json::json!({"entries": entries, "count": entries.len()});
                println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
            } else {
                for e in entries {
                    println!("[{}] {} ({})", e.badge, e.name, e.id);
                }
            }
            ExitCode::SUCCESS
        }
        "launch" => {
            let Some(target) = args.get(1) else {
                eprintln!("[boru-apps] Kullanım: boru-apps launch <id|ad> [--hud] [--turbo] [--dry-run]");
                return ExitCode::FAILURE;
            };
            let hud = args.iter().any(|a| a == "--hud");
            let turbo = args.iter().any(|a| a == "--turbo");
            let dry_run = args.iter().any(|a| a == "--dry-run");
            let entries = collect_unified_library(true, None, None, None, None);
            let Some(matched) = entries
                .into_iter()
                .find(|e| e.id == *target || e.name.eq_ignore_ascii_case(target))
            else {
                eprintln!("[boru-apps] Hata: Başlık bulunamadı: {target}");
                return ExitCode::FAILURE;
            };
            let def_p = catalog::load_default_proton(None);
            let def_path = (!def_p.proton_path.is_empty()).then_some(def_p.proton_path.as_str());
            let plan = build_launch_plan(
                &matched,
                hud.then_some(true),
                turbo.then_some(true),
                def_path,
            );
            if dry_run {
                println!("{}", serde_json::to_string_pretty(&plan).unwrap_or_default());
                return ExitCode::SUCCESS;
            }
            match execute_launch_plan(&matched, &plan) {
                Ok(msg) => {
                    println!("{msg}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[boru-apps] {e}");
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("[boru-apps] Bilinmeyen argüman: {other}");
            print_help();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_self_check_covers_vaults_boruwin_and_launch_plan() {
        run_self_check().expect("boru-apps self-check must pass");
    }
}
