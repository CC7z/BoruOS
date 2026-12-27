//! `boru-win` & `boru-wincmd` — BörüWin `.exe`/`.msi` runner, virtual `C:\`, dual-boot NTFS
//! detector, PowerShell/CMD terminal, and `mingw-w64` cross-compiler CLI.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::common::{
    current_username, data_home, expand_tilde, has_help_flag, is_valid_safe_name, now_iso, run_cmd,
    shell_join, shell_quote, which, write_json_atomic,
};
use crate::ffi;

const SYSTEM_WIN_USERS: &[&str] = &[
    "all users",
    "default",
    "default user",
    "defaultapppool",
    "public",
    "desktop.ini",
];

fn win_root() -> PathBuf {
    env::var("BORU_WIN_ROOT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/boru-win"))
}

fn wine_defaults_env_path() -> PathBuf {
    env::var("BORU_WINE_ENV")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/etc/boru-os/compat/wine-defaults.env"))
}

pub fn current_win_user() -> String {
    env::var("BORU_WIN_USER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(current_username)
}

pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true;
    for ch in text.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    let clipped: String = trimmed.chars().take(48).collect();
    if clipped.is_empty() {
        "win-app".to_string()
    } else {
        clipped
    }
}

pub fn resolve_prefix(prefix_arg: Option<&str>) -> Result<PathBuf, String> {
    let Some(arg) = prefix_arg else {
        if let Ok(p) = env::var("BORU_WIN_PREFIX").or_else(|_| env::var("WINEPREFIX")) {
            if !p.trim().is_empty() {
                return Ok(expand_tilde(&p));
            }
        }
        return Ok(win_root().join("prefixes").join("default"));
    };
    if arg.contains('/') || arg.starts_with('.') || arg.starts_with('~') {
        let p = expand_tilde(arg);
        return Ok(fs::canonicalize(&p).unwrap_or(p));
    }
    if !is_valid_safe_name(arg) {
        return Err(format!(
            "Geçersiz prefix ismi: '{arg}' (harf/rakam ile başlamalı, max 48 karakter)."
        ));
    }
    Ok(win_root().join("prefixes").join(arg))
}

pub fn load_wine_defaults() -> BTreeMap<String, String> {
    let mut env_map = BTreeMap::new();
    env_map.insert("WINEESYNC".into(), "1".into());
    env_map.insert("WINEFSYNC".into(), "1".into());
    env_map.insert("DXVK_STATE_CACHE".into(), "1".into());
    env_map.insert("WINEARCH".into(), "win64".into());

    let p = wine_defaults_env_path();
    if let Ok(raw) = fs::read_to_string(&p) {
        for line in raw.lines() {
            let s = line.trim();
            if s.is_empty() || s.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = s.split_once('=') {
                let val = v.trim().trim_matches('"').trim_matches('\'');
                env_map.insert(k.trim().to_string(), val.to_string());
            }
        }
    }
    env_map
}

struct VirtualCLayout {
    prefix: PathBuf,
    drive_c: PathBuf,
    program_files: PathBuf,
    program_files_x86: PathBuf,
    windows_dir: PathBuf,
    system32: PathBuf,
    user_profile: PathBuf,
    appdata: PathBuf,
    localappdata: PathBuf,
    documents: PathBuf,
    desktop: PathBuf,
    downloads: PathBuf,
}

fn virtual_c_layout(prefix: &Path, win_user: &str) -> VirtualCLayout {
    let drive_c = prefix.join("drive_c");
    let user_root = drive_c.join("users").join(win_user);
    VirtualCLayout {
        prefix: prefix.to_path_buf(),
        drive_c: drive_c.clone(),
        program_files: drive_c.join("Program Files"),
        program_files_x86: drive_c.join("Program Files (x86)"),
        windows_dir: drive_c.join("windows"),
        system32: drive_c.join("windows").join("system32"),
        user_profile: user_root.clone(),
        appdata: user_root.join("AppData").join("Roaming"),
        localappdata: user_root.join("AppData").join("Local"),
        documents: user_root.join("Documents"),
        desktop: user_root.join("Desktop"),
        downloads: user_root.join("Downloads"),
    }
}

fn ensure_virtual_c_layout(prefix: &Path, win_user: &str) -> VirtualCLayout {
    let layout = virtual_c_layout(prefix, win_user);
    for d in [
        &layout.drive_c,
        &layout.program_files,
        &layout.program_files_x86,
        &layout.windows_dir,
        &layout.system32,
        &layout.user_profile,
        &layout.appdata,
        &layout.localappdata,
        &layout.documents,
        &layout.desktop,
        &layout.downloads,
    ] {
        let _ = fs::create_dir_all(d);
    }
    layout
}

pub fn build_virtual_c_map(prefix: &Path, win_user: &str) -> Value {
    let l = virtual_c_layout(prefix, win_user);
    json!({
        "label": "Sanal C:\\",
        "win_user": win_user,
        "prefix_exists": l.prefix.is_dir(),
        "drive_c_exists": l.drive_c.is_dir(),
        "paths": {
            "prefix": l.prefix.to_string_lossy(),
            "drive_c": l.drive_c.to_string_lossy(),
            "program_files": l.program_files.to_string_lossy(),
            "program_files_x86": l.program_files_x86.to_string_lossy(),
            "windows_dir": l.windows_dir.to_string_lossy(),
            "user_profile": l.user_profile.to_string_lossy(),
            "appdata": l.appdata.to_string_lossy(),
            "localappdata": l.localappdata.to_string_lossy(),
            "documents": l.documents.to_string_lossy(),
            "desktop": l.desktop.to_string_lossy(),
            "downloads": l.downloads.to_string_lossy(),
        },
        "exists": {
            "prefix": l.prefix.exists(),
            "drive_c": l.drive_c.exists(),
            "program_files": l.program_files.exists(),
            "program_files_x86": l.program_files_x86.exists(),
            "windows_dir": l.windows_dir.exists(),
            "user_profile": l.user_profile.exists(),
            "appdata": l.appdata.exists(),
            "localappdata": l.localappdata.exists(),
            "documents": l.documents.exists(),
            "desktop": l.desktop.exists(),
            "downloads": l.downloads.exists(),
        },
        "windows_env": {
            "USERPROFILE": format!("C:\\users\\{win_user}"),
            "APPDATA": format!("C:\\users\\{win_user}\\AppData\\Roaming"),
            "LOCALAPPDATA": format!("C:\\users\\{win_user}\\AppData\\Local"),
            "PROGRAMFILES": "C:\\Program Files",
            "PROGRAMFILES(X86)": "C:\\Program Files (x86)",
        }
    })
}

pub fn build_win_env(prefix: &Path, win_user: &str) -> BTreeMap<String, String> {
    let drive_c = prefix.join("drive_c");
    let user_root = drive_c.join("users").join(win_user);
    let win_path = [
        "C:\\windows\\system32".to_string(),
        "C:\\windows".to_string(),
        "C:\\windows\\system32\\wbem".to_string(),
        "C:\\Program Files".to_string(),
        "C:\\Program Files (x86)".to_string(),
        format!("C:\\users\\{win_user}\\AppData\\Local\\Programs"),
    ]
    .join(";");

    let mut m = BTreeMap::new();
    m.insert("WINEPREFIX".into(), prefix.to_string_lossy().into_owned());
    m.insert("BORU_WIN_PREFIX".into(), prefix.to_string_lossy().into_owned());
    m.insert("BORU_WIN_DRIVE_C".into(), drive_c.to_string_lossy().into_owned());
    m.insert("USERPROFILE".into(), format!("C:\\users\\{win_user}"));
    m.insert("APPDATA".into(), format!("C:\\users\\{win_user}\\AppData\\Roaming"));
    m.insert("LOCALAPPDATA".into(), format!("C:\\users\\{win_user}\\AppData\\Local"));
    m.insert(
        "BORU_WIN_USERPROFILE_LINUX".into(),
        user_root.to_string_lossy().into_owned(),
    );
    m.insert(
        "BORU_WIN_APPDATA_LINUX".into(),
        user_root.join("AppData/Roaming").to_string_lossy().into_owned(),
    );
    m.insert(
        "BORU_WIN_LOCALAPPDATA_LINUX".into(),
        user_root.join("AppData/Local").to_string_lossy().into_owned(),
    );
    m.insert(
        "BORU_WIN_DOCUMENTS_LINUX".into(),
        user_root.join("Documents").to_string_lossy().into_owned(),
    );
    m.insert("WINEPATH".into(), win_path.clone());
    m.insert("WIN_PATH".into(), win_path);
    m
}

fn find_ci_child(parent: &Path, target_lower: &str) -> Option<PathBuf> {
    let rd = fs::read_dir(parent).ok()?;
    for entry in rd.filter_map(Result::ok) {
        if entry
            .file_name()
            .to_str()
            .map(|n| n.eq_ignore_ascii_case(target_lower))
            .unwrap_or(false)
        {
            return Some(entry.path());
        }
    }
    None
}

fn inspect_windows_mount(
    mountpoint: &Path,
    device: &str,
    fstype: &str,
    label: Option<&str>,
) -> Option<Value> {
    let win_dir = find_ci_child(mountpoint, "windows");
    let users_dir = find_ci_child(mountpoint, "users");
    if win_dir.is_none() && users_dir.is_none() {
        return None;
    }
    if let Some(ref wd) = win_dir {
        if find_ci_child(wd, "system32").is_none() && users_dir.is_none() {
            return None;
        }
    }

    let pf = find_ci_child(mountpoint, "program files");
    let pf86 = find_ci_child(mountpoint, "program files (x86)");
    let mut users = Vec::new();
    if let Some(ref ud) = users_dir {
        if let Ok(rd) = fs::read_dir(ud) {
            let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
            entries.sort_by_key(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
            });
            for entry in entries {
                if !entry.is_dir() {
                    continue;
                }
                let uname = entry
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                if SYSTEM_WIN_USERS.contains(&uname.to_ascii_lowercase().as_str()) {
                    continue;
                }
                let appdata = find_ci_child(&entry, "appdata");
                let roaming = appdata.as_deref().and_then(|a| find_ci_child(a, "roaming"));
                let local = appdata.as_deref().and_then(|a| find_ci_child(a, "local"));
                let docs = find_ci_child(&entry, "documents");
                let desk = find_ci_child(&entry, "desktop");
                let dl = find_ci_child(&entry, "downloads");
                users.push(json!({
                    "name": uname,
                    "user_profile": entry.to_string_lossy(),
                    "appdata": roaming.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| entry.join("AppData/Roaming").to_string_lossy().into_owned()),
                    "localappdata": local.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| entry.join("AppData/Local").to_string_lossy().into_owned()),
                    "documents": docs.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| entry.join("Documents").to_string_lossy().into_owned()),
                    "desktop": desk.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| entry.join("Desktop").to_string_lossy().into_owned()),
                    "downloads": dl.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| entry.join("Downloads").to_string_lossy().into_owned()),
                    "appdata_exists": roaming.as_ref().map(|p| p.is_dir()).unwrap_or(false),
                }));
            }
        }
    }

    Some(json!({
        "label": label.unwrap_or("Dual-Boot Windows"),
        "device": device,
        "fstype": fstype,
        "mounted": true,
        "mountpoint": mountpoint.to_string_lossy(),
        "windows_dir": win_dir.map(|p| p.to_string_lossy().into_owned()),
        "program_files": pf.map(|p| p.to_string_lossy().into_owned()),
        "program_files_x86": pf86.map(|p| p.to_string_lossy().into_owned()),
        "users": users,
    }))
}

pub fn detect_dual_boot_windows() -> Vec<Value> {
    let mut results = Vec::new();
    let mut seen_devices: BTreeSet<String> = BTreeSet::new();

    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 3 {
                continue;
            }
            let dev = parts[0];
            let mnt = PathBuf::from(parts[1].replace("\\040", " "));
            let fstype = parts[2].to_ascii_lowercase();
            if !matches!(fstype.as_str(), "ntfs" | "ntfs3" | "fuseblk") {
                continue;
            }
            if let Some(info) = inspect_windows_mount(&mnt, dev, &fstype, None) {
                results.push(info);
                seen_devices.insert(dev.to_string());
            }
        }
    }

    if let Ok(extra) = env::var("BORU_WINDOWS_SCAN_ROOTS") {
        for r in extra.split(':').map(str::trim).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(r);
            if p.is_dir() {
                if let Some(info) =
                    inspect_windows_mount(&p, &format!("scan:{r}"), "ntfs3", Some("Dual-Boot Windows"))
                {
                    results.push(info);
                }
            }
        }
    }

    if which("lsblk").is_some() {
        let (rc, out, _) = run_cmd(
            "lsblk",
            &["-J", "-o", "NAME,PATH,FSTYPE,LABEL,MOUNTPOINT,SIZE"],
            None,
            Duration::from_secs(4),
        );
        if rc == 0 {
            if let Ok(tree) = serde_json::from_str::<Value>(&out) {
                let mut stack: Vec<Value> = tree
                    .get("blockdevices")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                while let Some(node) = stack.pop() {
                    if let Some(ch) = node.get("children").and_then(Value::as_array) {
                        stack.extend(ch.iter().cloned());
                    }
                    let fstype = node
                        .get("fstype")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let dev_path = node
                        .get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if fstype != "ntfs" || dev_path.is_empty() || seen_devices.contains(&dev_path) {
                        continue;
                    }
                    let lbl = node.get("label").and_then(Value::as_str);
                    if let Some(mnt) = node.get("mountpoint").and_then(Value::as_str) {
                        if let Some(info) =
                            inspect_windows_mount(Path::new(mnt), &dev_path, &fstype, lbl)
                        {
                            results.push(info);
                            seen_devices.insert(dev_path);
                        }
                    } else {
                        results.push(json!({
                            "label": lbl.unwrap_or("Windows NTFS (Bağlı Değil)"),
                            "device": dev_path,
                            "fstype": "ntfs",
                            "size": node.get("size").cloned().unwrap_or(Value::Null),
                            "mounted": false,
                            "mountpoint": Value::Null,
                            "mount_hint": format!("boru-win mount-windows {dev_path}"),
                            "users": [],
                        }));
                        seen_devices.insert(dev_path);
                    }
                }
            }
        }
    }

    results
}

fn choose_runner(backend: &str) -> Option<(&'static str, PathBuf)> {
    let umu = which("umu-run");
    let wine = which("wine");
    match backend {
        "umu" => umu.map(|p| ("umu-run", p)),
        "wine" => wine.map(|p| ("wine", p)),
        _ => umu.map(|p| ("umu-run", p)).or_else(|| wine.map(|p| ("wine", p))),
    }
}

pub fn inspect_msi(msi_path: &Path) -> Result<Value, String> {
    if !msi_path.is_file() {
        return Err(format!("MSI dosyası bulunamadı: {}", msi_path.display()));
    }
    let resolved = fs::canonicalize(msi_path).unwrap_or_else(|_| msi_path.to_path_buf());
    let stem = msi_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("msi-app")
        .to_string();
    let msiinfo_ok = which("msiinfo").is_some();
    if !msiinfo_ok {
        return Ok(json!({
            "file": resolved.to_string_lossy(),
            "product_name": stem,
            "manufacturer": Value::Null,
            "product_version": Value::Null,
            "product_code": Value::Null,
            "upgrade_code": Value::Null,
            "target_dir_hints": [],
            "suminfo": {},
            "properties": {},
            "msiinfo_available": false,
        }));
    }

    let path_str = msi_path.to_string_lossy().into_owned();
    let mut suminfo = Map::new();
    let (rc_s, out_s, _) = run_cmd("msiinfo", &["suminfo", &path_str], None, Duration::from_secs(5));
    if rc_s == 0 {
        for line in out_s.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let k = k.trim();
                let v = v.trim();
                if !k.is_empty() && !v.is_empty() {
                    suminfo.insert(k.to_string(), Value::String(v.to_string()));
                }
            }
        }
    }

    let mut props = Map::new();
    let (rc_p, out_p, _) = run_cmd(
        "msiinfo",
        &["export", &path_str, "Property"],
        None,
        Duration::from_secs(5),
    );
    if rc_p == 0 {
        for line in out_p.lines().skip(3) {
            if let Some((k, v)) = line.split_once('\t') {
                let k = k.trim();
                let v = v.trim();
                if !k.is_empty() {
                    props.insert(k.to_string(), Value::String(v.to_string()));
                }
            }
        }
    }

    let mut hints = Vec::new();
    let (rc_d, out_d, _) = run_cmd(
        "msiinfo",
        &["export", &path_str, "Directory"],
        None,
        Duration::from_secs(5),
    );
    if rc_d == 0 {
        for line in out_d.lines().skip(3) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 3 {
                let dir_id = cols[0].trim();
                let parent = cols[1].trim();
                let def_dir = cols[2].trim();
                let is_target = matches!(
                    parent,
                    "ProgramFilesFolder"
                        | "ProgramFiles64Folder"
                        | "INSTALLFOLDER"
                        | "APPLICATIONFOLDER"
                ) || matches!(dir_id, "INSTALLDIR" | "INSTALLFOLDER" | "APPLICATIONFOLDER");
                if is_target {
                    let clean = def_dir
                        .rsplit('|')
                        .next()
                        .unwrap_or(def_dir)
                        .split(':')
                        .next()
                        .unwrap_or("")
                        .trim();
                    if !clean.is_empty() && clean != "." && !hints.iter().any(|h| h == clean) {
                        hints.push(clean.to_string());
                    }
                }
            }
        }
    }

    let product_name = props
        .get("ProductName")
        .or_else(|| suminfo.get("Subject"))
        .or_else(|| suminfo.get("Title"))
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .unwrap_or(stem);
    let manufacturer = props
        .get("Manufacturer")
        .or_else(|| suminfo.get("Author"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let product_version = props
        .get("ProductVersion")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let product_code = props
        .get("ProductCode")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let upgrade_code = props
        .get("UpgradeCode")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Ok(json!({
        "file": resolved.to_string_lossy(),
        "product_name": product_name,
        "manufacturer": manufacturer,
        "product_version": product_version,
        "product_code": product_code,
        "upgrade_code": upgrade_code,
        "target_dir_hints": hints,
        "suminfo": suminfo,
        "properties": props,
        "msiinfo_available": true,
    }))
}

fn snapshot_subdirs(paths: &[&Path]) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for base in paths {
        if let Ok(rd) = fs::read_dir(base) {
            for e in rd.filter_map(Result::ok) {
                let p = e.path();
                if p.is_dir() {
                    out.insert(p);
                }
            }
        }
    }
    out
}

fn collect_exes_rec(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.filter_map(Result::ok) {
        let p = entry.path();
        if p.is_dir() {
            collect_exes_rec(&p, depth + 1, out);
        } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let low = name.to_ascii_lowercase();
            if low.ends_with(".exe") && !low.contains("unins") {
                out.push(p);
            }
        }
    }
}

fn discover_installed_exes(dirs: &[PathBuf], product_name: &str) -> Vec<String> {
    let mut exes = Vec::new();
    for d in dirs {
        if d.is_dir() {
            collect_exes_rec(d, 0, &mut exes);
        }
    }
    let tokens: Vec<String> = product_name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(ToString::to_string)
        .collect();
    exes.sort_by_key(|p| {
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let hits = tokens.iter().filter(|t| stem.contains(t.as_str())).count() as isize;
        (-hits, p.components().count(), p.to_string_lossy().into_owned())
    });
    exes.into_iter()
        .take(10)
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

fn install_desktop_shortcut(
    product_name: &str,
    prefix: &Path,
    target_exe: &str,
    manufacturer: Option<&str>,
) -> Option<PathBuf> {
    let slug = slugify(product_name);
    let apps_dir = if ffi::get_euid() == 0 {
        PathBuf::from("/usr/share/applications")
    } else {
        data_home().join("applications")
    };
    fs::create_dir_all(&apps_dir).ok()?;
    let df = apps_dir.join(format!("boru-win-{slug}.desktop"));
    let comment = match manufacturer {
        Some(m) if !m.is_empty() => format!("BörüWin ({m})"),
        _ => "BörüWin Windows Uygulaması".to_string(),
    };
    let content = format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={product_name}\n\
         GenericName=Windows Uygulaması (BörüWin)\nComment={comment}\n\
         Exec=/usr/local/bin/boru-win run --prefix {} {}\n\
         Icon=application-x-ms-dos-executable\nTerminal=false\n\
         Categories=Utility;Application;\nStartupNotify=true\n",
        shell_quote(&prefix.to_string_lossy()),
        shell_quote(target_exe),
    );
    fs::write(&df, content).ok()?;
    Some(df)
}

fn record_installation(entry: &Value) {
    let candidates = [
        win_root().join("installed.json"),
        data_home().join("boru-win").join("installed.json"),
    ];
    let slug = entry.get("slug").and_then(Value::as_str).unwrap_or("");
    for db in candidates {
        let mut records: Vec<Value> = fs::read_to_string(&db)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
            .unwrap_or_default();
        records.retain(|r| r.get("slug").and_then(Value::as_str) != Some(slug));
        records.push(entry.clone());
        if write_json_atomic(&db, &Value::Array(records)).is_ok() {
            return;
        }
    }
}

fn tools_summary() -> Value {
    json!({
        "umu_run": which("umu-run").is_some(),
        "wine": which("wine").is_some(),
        "msiinfo": which("msiinfo").is_some(),
        "winetricks": which("winetricks").is_some(),
        "ntfs_3g": which("ntfs-3g").is_some(),
        "mingw_gcc": which("x86_64-w64-mingw32-gcc").is_some(),
        "mingw_gxx": which("x86_64-w64-mingw32-g++").is_some(),
        "pwsh": which("pwsh").is_some() || Path::new("/opt/microsoft/powershell/7/pwsh").is_file(),
    })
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

/* =========================== boru-win =========================== */

fn print_win_help() {
    println!(
        "Kullanım: boru-win <komut> [seçenekler]

Börü OS BörüWin — Akıllı .exe/.msi Çalıştırıcı, Kurucu ve Dual-Boot Köprüsü

Komutlar:
  run <exe> [--prefix P] [--backend auto|umu|wine] [--dry-run] [-- args...]
  inspect <msi> [--json]
  install <msi> [--prefix P] [--isolated] [--quiet] [--no-desktop] [--dry-run] [--json]
  paths [--prefix P] [--json]
  mount-windows [device] [--mountpoint M] [--ro] [--dry-run] [--json]
  prefixes [--json]
  status [--json]

Seçenekler:
  --check      Sanal C:\\ ve yol haritası öz-denetimi
  -h, --help   Bu yardım metnini göster"
    );
}

pub fn run_win(args: &[String]) -> i32 {
    if args.is_empty() || has_help_flag(args) {
        print_win_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        let pfx = resolve_prefix(Some("check-pfx")).unwrap_or_else(|_| PathBuf::from("/tmp/pfx"));
        let vmap = build_virtual_c_map(&pfx, "boru");
        if vmap.get("windows_env").is_some() && slugify("My App 2.0") == "my-app-2-0" {
            println!("[boru-win] self-check OK");
            return 0;
        }
        return 1;
    }

    let rest = &args[1..];
    let as_json = rest.iter().any(|a| a == "--json");
    let dry_run = rest.iter().any(|a| a == "--dry-run");

    match args[0].as_str() {
        "run" => {
            let mut exe: Option<String> = None;
            let mut prefix_arg: Option<String> = None;
            let mut backend = "auto".to_string();
            let mut dr = false;
            let mut extra: Vec<String> = Vec::new();
            let mut idx = 0;
            while idx < rest.len() {
                let t = &rest[idx];
                if t == "--" {
                    extra = rest[idx + 1..].to_vec();
                    break;
                }
                if t == "--dry-run" {
                    dr = true;
                    idx += 1;
                    continue;
                }
                if t == "--prefix" && idx + 1 < rest.len() {
                    prefix_arg = Some(rest[idx + 1].clone());
                    idx += 2;
                    continue;
                }
                if let Some(v) = t.strip_prefix("--prefix=") {
                    prefix_arg = Some(v.to_string());
                    idx += 1;
                    continue;
                }
                if t == "--backend" && idx + 1 < rest.len() {
                    backend = rest[idx + 1].clone();
                    idx += 2;
                    continue;
                }
                if let Some(v) = t.strip_prefix("--backend=") {
                    backend = v.to_string();
                    idx += 1;
                    continue;
                }
                if exe.is_none() && !t.starts_with('-') {
                    exe = Some(t.clone());
                    idx += 1;
                    continue;
                }
                extra = rest[idx..].to_vec();
                break;
            }
            let Some(exe_path) = exe else {
                eprintln!("[boru-win] Hata: Çalıştırılacak .exe dosyası belirtilmedi.");
                return 2;
            };
            if !matches!(backend.as_str(), "auto" | "umu" | "wine") {
                eprintln!("[boru-win] Hata: Geçersiz backend: {backend} (auto, umu veya wine olmalı)");
                return 2;
            }
            let target = expand_tilde(&exe_path);
            if !target.is_file() {
                eprintln!("[boru-win] Hata: Çalıştırılabilir dosya bulunamadı: {exe_path}");
                return 1;
            }
            let prefix = match resolve_prefix(prefix_arg.as_deref()) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("[boru-win] Hata: {e}");
                    return 2;
                }
            };
            let (runner_name, runner_bin) = match choose_runner(&backend) {
                Some((n, p)) => (n.to_string(), p.to_string_lossy().into_owned()),
                None if dr => {
                    let n = if backend == "umu" { "umu-run" } else { "wine" };
                    (n.to_string(), n.to_string())
                }
                None => {
                    eprintln!("[boru-win] Hata: Ne 'umu-run' ne de 'wine' kurulu.");
                    return 1;
                }
            };
            let resolved = fs::canonicalize(&target).unwrap_or(target);
            let mut cmd_vec = vec![runner_bin.clone(), resolved.to_string_lossy().into_owned()];
            cmd_vec.extend(extra.iter().cloned());
            if dr {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "dry_run": true,
                        "backend": runner_name,
                        "prefix": prefix.to_string_lossy(),
                        "command": cmd_vec,
                    }))
                    .unwrap_or_else(|_| "{}".into())
                );
                return 0;
            }
            let win_user = current_win_user();
            ensure_virtual_c_layout(&prefix, &win_user);
            let mut proc = Command::new(&runner_bin);
            proc.args(&cmd_vec[1..]);
            for (k, v) in load_wine_defaults() {
                proc.env(k, v);
            }
            proc.env("WINEPREFIX", &prefix);
            if env::var("GAMEID").is_err() {
                proc.env("GAMEID", "0");
            }
            match proc.status() {
                Ok(st) => st.code().unwrap_or(1),
                Err(e) => {
                    eprintln!("[boru-win] Çalıştırma hatası: {e}");
                    1
                }
            }
        }
        "inspect" => {
            let Some(msi) = rest.iter().find(|a| !a.starts_with('-')) else {
                eprintln!("[boru-win] Hata: İncelenecek .msi dosyası belirtilmedi.");
                return 2;
            };
            match inspect_msi(&expand_tilde(msi)) {
                Ok(meta) => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({"ok": true, "msi": meta}))
                                .unwrap_or_else(|_| "{}".into())
                        );
                    } else {
                        println!(
                            "MSI Dosyası     : {}",
                            meta.get("file").and_then(Value::as_str).unwrap_or("")
                        );
                        println!(
                            "Ürün Adı        : {}",
                            meta.get("product_name")
                                .and_then(Value::as_str)
                                .unwrap_or("Bilinmiyor")
                        );
                        println!(
                            "Üretici         : {}",
                            meta.get("manufacturer")
                                .and_then(Value::as_str)
                                .unwrap_or("Bilinmiyor")
                        );
                        println!(
                            "Sürüm           : {}",
                            meta.get("product_version")
                                .and_then(Value::as_str)
                                .unwrap_or("Bilinmiyor")
                        );
                    }
                    0
                }
                Err(e) => {
                    if as_json {
                        println!("{}", json!({"ok": false, "error": e}));
                    } else {
                        eprintln!("[boru-win] Hata: {e}");
                    }
                    1
                }
            }
        }
        "install" => {
            let mut msi: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "--prefix" {
                    i += 2;
                    continue;
                }
                if !rest[i].starts_with('-') && msi.is_none() {
                    msi = Some(rest[i].as_str());
                }
                i += 1;
            }
            let Some(msi_file) = msi else {
                eprintln!("[boru-win] Hata: Kurulacak .msi dosyası belirtilmedi.");
                return 2;
            };
            let msi_path = expand_tilde(msi_file);
            let meta = match inspect_msi(&msi_path) {
                Ok(m) => m,
                Err(e) => {
                    if as_json {
                        println!("{}", json!({"ok": false, "error": e}));
                    } else {
                        eprintln!("[boru-win] Hata: {e}");
                    }
                    return 1;
                }
            };
            let product_name = meta
                .get("product_name")
                .and_then(Value::as_str)
                .unwrap_or("win-app")
                .to_string();
            let slug = slugify(&product_name);
            let isolated = rest.iter().any(|a| a == "--isolated");
            let quiet = rest.iter().any(|a| a == "--quiet");
            let no_desktop = rest.iter().any(|a| a == "--no-desktop");
            let prefix_opt = flag_val(rest, "--prefix");
            let prefix = if isolated && prefix_opt.is_none() {
                win_root().join("prefixes").join(&slug)
            } else {
                match resolve_prefix(prefix_opt) {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("[boru-win] Hata: {e}");
                        return 2;
                    }
                }
            };
            let win_user = current_win_user();
            let wine_bin = which("wine")
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| dry_run.then(|| "wine".to_string()));
            let Some(wine_bin) = wine_bin else {
                let msg = "'wine' bulunamadı; .msi kurulumu için wine paketi gereklidir.";
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg, "msi": meta}));
                } else {
                    eprintln!("[boru-win] Hata: {msg}");
                }
                return 1;
            };
            let resolved_msi = fs::canonicalize(&msi_path).unwrap_or(msi_path);
            let mut msi_cmd = vec![
                wine_bin.clone(),
                "msiexec".into(),
                "/i".into(),
                resolved_msi.to_string_lossy().into_owned(),
            ];
            if quiet {
                msi_cmd.push("/qn".into());
            }
            if dry_run {
                let vmap = build_virtual_c_map(&prefix, &win_user);
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "ok": true,
                            "dry_run": true,
                            "msi": meta,
                            "prefix": prefix.to_string_lossy(),
                            "command": msi_cmd,
                            "virtual_c": vmap,
                        }))
                        .unwrap_or_else(|_| "{}".into())
                    );
                } else {
                    println!("[boru-win] [DRY-RUN] Ürün: {product_name}");
                    println!("[boru-win] [DRY-RUN] Prefix: {}", prefix.display());
                    println!("[boru-win] [DRY-RUN] Komut : {}", shell_join(&msi_cmd));
                }
                return 0;
            }

            let layout = ensure_virtual_c_layout(&prefix, &win_user);
            let before = snapshot_subdirs(&[
                &layout.program_files,
                &layout.program_files_x86,
                &layout.localappdata,
            ]);
            let mut cmd = Command::new(&wine_bin);
            cmd.args(&msi_cmd[1..]);
            for (k, v) in load_wine_defaults() {
                cmd.env(k, v);
            }
            cmd.env("WINEPREFIX", &prefix);
            let rc = cmd.status().ok().and_then(|s| s.code()).unwrap_or(1);
            if rc != 0 {
                let msg = format!("msiexec kurulumu başarısız oldu (çıkış kodu: {rc}).");
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg, "returncode": rc}));
                } else {
                    eprintln!("[boru-win] Hata: {msg}");
                }
                return rc;
            }
            let after = snapshot_subdirs(&[
                &layout.program_files,
                &layout.program_files_x86,
                &layout.localappdata,
            ]);
            let mut hint_dirs: Vec<PathBuf> = after.difference(&before).cloned().collect();
            if let Some(hints) = meta.get("target_dir_hints").and_then(Value::as_array) {
                for h in hints.iter().filter_map(Value::as_str) {
                    for base in [&layout.program_files, &layout.program_files_x86] {
                        let cand = base.join(h);
                        if cand.is_dir() && !hint_dirs.contains(&cand) {
                            hint_dirs.push(cand);
                        }
                    }
                }
            }
            let exes = discover_installed_exes(&hint_dirs, &product_name);
            let primary_exe = exes.first().cloned();
            let desktop_path = if !no_desktop {
                primary_exe.as_deref().and_then(|exe| {
                    install_desktop_shortcut(
                        &product_name,
                        &prefix,
                        exe,
                        meta.get("manufacturer").and_then(Value::as_str),
                    )
                })
            } else {
                None
            };
            let result = json!({
                "ok": true,
                "slug": slug,
                "product_name": product_name,
                "manufacturer": meta.get("manufacturer").cloned().unwrap_or(Value::Null),
                "product_version": meta.get("product_version").cloned().unwrap_or(Value::Null),
                "prefix": prefix.to_string_lossy(),
                "installed_dirs": hint_dirs.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
                "executables": exes,
                "primary_executable": primary_exe,
                "desktop_shortcut": desktop_path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                "paths": {
                    "program_files": layout.program_files.to_string_lossy(),
                    "program_files_x86": layout.program_files_x86.to_string_lossy(),
                    "appdata": layout.appdata.to_string_lossy(),
                    "localappdata": layout.localappdata.to_string_lossy(),
                    "documents": layout.documents.to_string_lossy(),
                },
                "installed_at": now_iso(),
            });
            record_installation(&result);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&result).unwrap_or_else(|_| "{}".into())
                );
            } else {
                println!("[boru-win] Kurulum tamamlandı: {product_name}");
                println!("  Prefix          : {}", prefix.display());
            }
            0
        }
        "paths" => {
            let prefix = match resolve_prefix(flag_val(rest, "--prefix")) {
                Ok(p) => p,
                Err(e) => {
                    if as_json {
                        println!("{}", json!({"ok": false, "error": e}));
                    } else {
                        eprintln!("[boru-win] Hata: {e}");
                    }
                    return 2;
                }
            };
            let win_user = current_win_user();
            let vmap = build_virtual_c_map(&prefix, &win_user);
            let dual_boot = detect_dual_boot_windows();
            let payload = json!({
                "schema_version": "1.0",
                "virtual_c": vmap,
                "dual_boot_windows": dual_boot,
                "tools": tools_summary(),
            });
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                );
            } else {
                println!("=== Sanal C:\\ (BörüWin Prefix) ===");
                for (k, lbl) in [
                    ("drive_c", "Sanal C:\\"),
                    ("program_files", "Program Files"),
                    ("program_files_x86", "Program Files (x86)"),
                    ("appdata", "%APPDATA%"),
                    ("localappdata", "%LOCALAPPDATA%"),
                    ("documents", "Belgeler"),
                ] {
                    let p = payload["virtual_c"]["paths"][k].as_str().unwrap_or("");
                    let ex = if payload["virtual_c"]["exists"][k].as_bool().unwrap_or(false) {
                        "var"
                    } else {
                        "henüz oluşturulmamış"
                    };
                    println!("  {lbl:<20}: {p} [{ex}]");
                }
            }
            0
        }
        "mount-windows" => {
            let read_only = rest.iter().any(|a| a == "--ro");
            let mountpoint = flag_val(rest, "--mountpoint").unwrap_or("/mnt/boru-windows");
            let mut dev_arg: Option<String> = None;
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "--mountpoint" {
                    i += 2;
                    continue;
                }
                if !rest[i].starts_with('-') && dev_arg.is_none() {
                    dev_arg = Some(rest[i].clone());
                }
                i += 1;
            }
            let target_dev = match dev_arg {
                Some(d) => d,
                None => {
                    let unmounted = detect_dual_boot_windows()
                        .into_iter()
                        .find(|w| w.get("mounted").and_then(Value::as_bool) == Some(false));
                    match unmounted.and_then(|w| w.get("device").and_then(Value::as_str).map(ToString::to_string)) {
                        Some(d) => d,
                        None => {
                            let msg = "Bağlanmamış NTFS Windows bölümü bulunamadı.";
                            if as_json {
                                println!("{}", json!({"ok": false, "error": msg}));
                            } else {
                                eprintln!("[boru-win] {msg}");
                            }
                            return 1;
                        }
                    }
                }
            };
            let uid = ffi::get_uid();
            let gid = ffi::get_gid();
            let opts = if read_only {
                format!("ro,uid={uid},gid={gid},windows_names")
            } else {
                format!("uid={uid},gid={gid},windows_names,big_writes")
            };
            let ntfs_bin = which("ntfs-3g")
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| dry_run.then(|| "ntfs-3g".to_string()));
            let Some(ntfs_bin) = ntfs_bin else {
                let msg = "'ntfs-3g' kurulu değil.";
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg}));
                } else {
                    eprintln!("[boru-win] Hata: {msg}");
                }
                return 1;
            };
            let mut cmd = vec![ntfs_bin, "-o".into(), opts, target_dev.clone(), mountpoint.into()];
            if ffi::get_euid() != 0 && which("sudo").is_some() {
                cmd.insert(0, "sudo".into());
            }
            if dry_run {
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "ok": true, "dry_run": true, "device": target_dev, "mountpoint": mountpoint, "command": cmd
                        }))
                        .unwrap_or_else(|_| "{}".into())
                    );
                } else {
                    println!("[boru-win] [DRY-RUN] {}", shell_join(&cmd));
                }
                return 0;
            }
            if ffi::get_euid() != 0 && which("sudo").is_some() {
                let _ = run_cmd("sudo", &["mkdir", "-p", mountpoint], None, Duration::from_secs(5));
            } else {
                let _ = fs::create_dir_all(mountpoint);
            }
            let (rc, out, err) = crate::common::run_cmd_owned(&cmd, None, Duration::from_secs(15));
            if rc != 0 {
                let msg = if !err.trim().is_empty() {
                    err.trim().to_string()
                } else if !out.trim().is_empty() {
                    out.trim().to_string()
                } else {
                    "ntfs-3g bağlama başarısız.".to_string()
                };
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg}));
                } else {
                    eprintln!("[boru-win] Hata: {msg}");
                }
                return rc;
            }
            if as_json {
                println!(
                    "{}",
                    json!({"ok": true, "device": target_dev, "mountpoint": mountpoint, "read_only": read_only})
                );
            } else {
                println!("[boru-win] Dual-Boot Windows bölümü bağlandı: {target_dev} -> {mountpoint}");
            }
            0
        }
        "prefixes" => {
            let pfx_root = win_root().join("prefixes");
            let mut prefixes = Vec::new();
            if let Ok(rd) = fs::read_dir(&pfx_root) {
                let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
                entries.sort();
                for entry in entries {
                    if entry.is_dir() {
                        prefixes.push(json!({
                            "name": entry.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                            "path": entry.to_string_lossy(),
                            "drive_c_exists": entry.join("drive_c").is_dir(),
                        }));
                    }
                }
            }
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"prefixes": prefixes, "count": prefixes.len()}))
                        .unwrap_or_else(|_| "{}".into())
                );
            } else if prefixes.is_empty() {
                println!("[boru-win] Henüz oluşturulmuş Wine/UMU prefix'i yok.");
            } else {
                for p in &prefixes {
                    println!(
                        "{:<20} | drive_c={} | {}",
                        p["name"].as_str().unwrap_or(""),
                        if p["drive_c_exists"].as_bool().unwrap_or(false) { "var" } else { "yok" },
                        p["path"].as_str().unwrap_or("")
                    );
                }
            }
            0
        }
        "status" => {
            let default_pfx = resolve_prefix(None)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "/var/lib/boru-win/prefixes/default".into());
            let tools = tools_summary();
            let db_cnt = detect_dual_boot_windows().len();
            let payload = json!({
                "default_prefix": default_pfx,
                "tools": tools,
                "dual_boot_count": db_cnt,
            });
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                );
            } else {
                println!("Varsayılan Prefix : {default_pfx}");
                println!("Dual-Boot NTFS    : {db_cnt} bölüm");
                if let Some(obj) = tools.as_object() {
                    for (k, v) in obj {
                        println!(
                            "  {k:<12}: {}",
                            if v.as_bool().unwrap_or(false) { "hazır" } else { "yok" }
                        );
                    }
                }
            }
            0
        }
        other => {
            eprintln!("[boru-win] Bilinmeyen komut: '{other}'. Yardım için: boru-win --help");
            2
        }
    }
}

/* =========================== boru-wincmd =========================== */

fn print_wincmd_help() {
    println!(
        "Kullanım: boru-wincmd <komut> [seçenekler]

Börü OS BörüWinCmd — Windows CMD/PowerShell Oturumu ve MinGW .exe/.dll Çapraz Derleyici

Komutlar:
  cmd [--prefix P] [--console] [-c/--command CMD] [--dry-run]
  pwsh [--prefix P] [-c/--command CMD] [-f/--file SCRIPT] [--dry-run]
  build <kaynaklar...> [-o OUT] [--dll] [--arch x64|x86] [--static] [--run] [--dry-run] [--json] [-- flags...]
  env [--prefix P] [--json]

Seçenekler:
  --check      Sanal C:\\ ortam ve mingw komutu öz-denetimi
  -h, --help   Bu yardım metnini göster"
    );
}

pub fn run_wincmd(args: &[String]) -> i32 {
    let (main_args, extra_flags) = match args.iter().position(|a| a == "--") {
        Some(idx) => (&args[..idx], &args[idx + 1..]),
        None => (args, &[][..]),
    };

    if main_args.is_empty() || has_help_flag(main_args) {
        print_wincmd_help();
        return 0;
    }
    if main_args.iter().any(|a| a == "--check") {
        let pfx = resolve_prefix(Some("check-pfx")).unwrap_or_else(|_| PathBuf::from("/tmp/pfx"));
        let env_map = build_win_env(&pfx, "boru");
        if env_map.contains_key("USERPROFILE") && env_map.contains_key("APPDATA") {
            println!("[boru-wincmd] self-check OK");
            return 0;
        }
        return 1;
    }

    let rest = &main_args[1..];
    let as_json = rest.iter().any(|a| a == "--json");
    let dry_run = rest.iter().any(|a| a == "--dry-run");
    let prefix_arg = flag_val(rest, "--prefix");

    match main_args[0].as_str() {
        "env" => {
            let prefix = match resolve_prefix(prefix_arg) {
                Ok(p) => p,
                Err(e) => {
                    if as_json {
                        println!("{}", json!({"ok": false, "error": e}));
                    } else {
                        eprintln!("[boru-wincmd] Hata: {e}");
                    }
                    return 2;
                }
            };
            let win_user = current_win_user();
            let env_vars = build_win_env(&prefix, &win_user);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"ok": true, "win_user": win_user, "env": env_vars}))
                        .unwrap_or_else(|_| "{}".into())
                );
            } else {
                for (k, v) in env_vars {
                    println!("export {k}={}", shell_quote(&v));
                }
            }
            0
        }
        "cmd" => {
            let prefix = match resolve_prefix(prefix_arg) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("[boru-wincmd] Hata: {e}");
                    return 2;
                }
            };
            let use_console = rest.iter().any(|a| a == "--console");
            let cmd_str = flag_val(rest, "--command").or_else(|| flag_val(rest, "-c"));
            let win_user = current_win_user();
            let win_env = build_win_env(&prefix, &win_user);

            let wineconsole = which("wineconsole");
            let wine = which("wine");
            let mut cmd: Vec<String> = if let Some(wc) = wineconsole.filter(|_| use_console) {
                vec![wc.to_string_lossy().into_owned(), "cmd".into()]
            } else if let Some(w) = wine {
                vec![w.to_string_lossy().into_owned(), "cmd".into()]
            } else if dry_run {
                vec![if use_console { "wineconsole" } else { "wine" }.into(), "cmd".into()]
            } else {
                eprintln!("[boru-wincmd] Hata: 'wine' / 'wineconsole' bulunamadı.");
                return 1;
            };
            if let Some(cs) = cmd_str {
                cmd.extend(["/c".into(), cs.to_string()]);
            }
            if dry_run {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({"ok": true, "dry_run": true, "mode": "cmd", "command": cmd, "env": win_env})
                    )
                    .unwrap_or_else(|_| "{}".into())
                );
                return 0;
            }
            ensure_virtual_c_layout(&prefix, &win_user);
            let mut proc = Command::new(&cmd[0]);
            proc.args(&cmd[1..]);
            for (k, v) in load_wine_defaults() {
                proc.env(k, v);
            }
            for (k, v) in win_env {
                proc.env(k, v);
            }
            proc.status().ok().and_then(|s| s.code()).unwrap_or(1)
        }
        "pwsh" => {
            let prefix = match resolve_prefix(prefix_arg) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("[boru-wincmd] Hata: {e}");
                    return 2;
                }
            };
            let cmd_str = flag_val(rest, "--command").or_else(|| flag_val(rest, "-c"));
            let script_file = flag_val(rest, "--file").or_else(|| flag_val(rest, "-f"));
            let win_user = current_win_user();
            let win_env = build_win_env(&prefix, &win_user);

            let pwsh_bin = which("pwsh")
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| {
                    Path::new("/opt/microsoft/powershell/7/pwsh")
                        .is_file()
                        .then(|| "/opt/microsoft/powershell/7/pwsh".to_string())
                })
                .or_else(|| dry_run.then(|| "pwsh".to_string()));
            let Some(pwsh_bin) = pwsh_bin else {
                eprintln!("[boru-wincmd] Hata: PowerShell ('pwsh') bulunamadı.");
                return 1;
            };
            let mut cmd = vec![pwsh_bin, "-NoLogo".into()];
            if let Some(cs) = cmd_str {
                cmd.extend(["-Command".into(), cs.to_string()]);
            } else if let Some(sf) = script_file {
                cmd.extend(["-File".into(), sf.to_string()]);
            }
            if dry_run {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({"ok": true, "dry_run": true, "mode": "pwsh", "command": cmd, "env": win_env})
                    )
                    .unwrap_or_else(|_| "{}".into())
                );
                return 0;
            }
            ensure_virtual_c_layout(&prefix, &win_user);
            let mut proc = Command::new(&cmd[0]);
            proc.args(&cmd[1..]);
            for (k, v) in win_env {
                proc.env(k, v);
            }
            proc.status().ok().and_then(|s| s.code()).unwrap_or(1)
        }
        "build" => {
            let as_dll = rest.iter().any(|a| a == "--dll");
            let static_link = rest.iter().any(|a| a == "--static");
            let run_after = rest.iter().any(|a| a == "--run");
            let arch = flag_val(rest, "--arch").unwrap_or("x64");
            let output = flag_val(rest, "-o").or_else(|| flag_val(rest, "--output"));
            let mut sources: Vec<PathBuf> = Vec::new();
            let mut i = 0;
            while i < rest.len() {
                let t = rest[i].as_str();
                if matches!(t, "-o" | "--output" | "--arch") {
                    i += 2;
                    continue;
                }
                if !t.starts_with('-') {
                    sources.push(expand_tilde(t));
                }
                i += 1;
            }
            if sources.is_empty() {
                let msg = "En az bir C veya C++ kaynak dosyası belirtilmelidir.";
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg}));
                } else {
                    eprintln!("[boru-wincmd] Hata: {msg}");
                }
                return 2;
            }
            if !dry_run {
                for sp in &sources {
                    if !sp.is_file() {
                        let msg = format!("Kaynak dosya bulunamadı: {}", sp.display());
                        if as_json {
                            println!("{}", json!({"ok": false, "error": msg}));
                        } else {
                            eprintln!("[boru-wincmd] Hata: {msg}");
                        }
                        return 1;
                    }
                }
            }
            let is_cpp = sources.iter().any(|sp| {
                sp.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| {
                        matches!(
                            e.to_ascii_lowercase().as_str(),
                            "cpp" | "cc" | "cxx" | "c++" | "hpp"
                        )
                    })
                    .unwrap_or(false)
            });
            let triplet = if arch == "x86" {
                "i686-w64-mingw32"
            } else {
                "x86_64-w64-mingw32"
            };
            let compiler_name = format!("{triplet}-{}", if is_cpp { "g++" } else { "gcc" });
            let compiler_bin = which(&compiler_name)
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| dry_run.then(|| compiler_name.clone()));
            let Some(compiler_bin) = compiler_bin else {
                let msg = format!("Çapraz derleyici bulunamadı: {compiler_name} (mingw-w64-gcc paketi gereklidir).");
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg}));
                } else {
                    eprintln!("[boru-wincmd] Hata: {msg}");
                }
                return 1;
            };
            let out_path = output
                .map(expand_tilde)
                .unwrap_or_else(|| sources[0].with_extension(if as_dll { "dll" } else { "exe" }));

            let mut cmd = vec![compiler_bin, "-O2".into()];
            if as_dll {
                cmd.push("-shared".into());
            }
            if static_link {
                cmd.extend(["-static".into(), "-static-libgcc".into()]);
                if is_cpp {
                    cmd.push("-static-libstdc++".into());
                }
            }
            cmd.extend(extra_flags.iter().cloned());
            cmd.extend(sources.iter().map(|s| s.to_string_lossy().into_owned()));
            cmd.extend(["-o".into(), out_path.to_string_lossy().into_owned()]);

            if dry_run {
                let payload = json!({
                    "ok": true,
                    "dry_run": true,
                    "compiler": compiler_name,
                    "arch": arch,
                    "output": out_path.to_string_lossy(),
                    "command": cmd,
                });
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                    );
                } else {
                    println!("[boru-wincmd] [DRY-RUN] {}", shell_join(&cmd));
                }
                return 0;
            }
            let (rc, _, err) = crate::common::run_cmd_owned(&cmd, None, Duration::from_secs(120));
            if rc != 0 {
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "ok": false, "compiler": compiler_name, "command": cmd, "returncode": rc, "stderr": err.trim()
                        }))
                        .unwrap_or_else(|_| "{}".into())
                    );
                } else {
                    eprintln!("{err}");
                }
                return rc;
            }
            let sz = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "ok": true,
                        "compiler": compiler_name,
                        "arch": arch,
                        "output": fs::canonicalize(&out_path).unwrap_or(out_path.clone()).to_string_lossy(),
                        "size_bytes": sz,
                    }))
                    .unwrap_or_else(|_| "{}".into())
                );
            } else {
                println!(
                    "[boru-wincmd] Windows ikilisi derlendi: {} ({sz} bayt)",
                    out_path.display()
                );
            }
            if run_after && !as_dll {
                return run_win(&["run".into(), out_path.to_string_lossy().into_owned()]);
            }
            0
        }
        other => {
            eprintln!("[boru-wincmd] Bilinmeyen komut: '{other}'. Yardım için: boru-wincmd --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win_and_wincmd_self_checks() {
        assert_eq!(run_win(&["--check".into()]), 0);
        assert_eq!(run_wincmd(&["--check".into()]), 0);
        assert_eq!(run_win(&["status".into(), "--json".into()]), 0);
        assert_eq!(run_win(&["paths".into(), "--json".into()]), 0);
    }
}
