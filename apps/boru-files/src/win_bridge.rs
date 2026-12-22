//! Bridge to boru-win (Virtual C:\, Dual-Boot Windows NTFS partitions) and removable drives.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use boru_ui_rs::helpers::run_cmd_capture;
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct VirtualCItem {
    pub key: String,
    pub label: String,
    pub path: PathBuf,
    pub exists: bool,
}

#[derive(Clone, Debug)]
pub struct DualBootUser {
    pub name: String,
    pub documents: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct DualBootPartition {
    pub device: String,
    pub label: String,
    pub mounted: bool,
    pub mountpoint: Option<PathBuf>,
    pub users: Vec<DualBootUser>,
}

#[derive(Clone, Debug)]
pub struct RemovableMount {
    pub label: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct WinSidebarData {
    pub virtual_c: Vec<VirtualCItem>,
    pub dual_boot: Vec<DualBootPartition>,
    pub removable: Vec<RemovableMount>,
}

pub fn parse_boru_win_paths(payload: Option<&Value>) -> WinSidebarData {
    let mut out = WinSidebarData::default();
    let Some(root) = payload.and_then(|v| v.as_object()) else {
        return out;
    };

    if let Some(vc) = root.get("virtual_c").and_then(|v| v.as_object()) {
        let paths = vc.get("paths").and_then(|v| v.as_object());
        let exists = vc.get("exists").and_then(|v| v.as_object());
        let labels = [
            ("drive_c", "Sanal C:\\"),
            ("appdata", "%APPDATA%"),
            ("localappdata", "%LOCALAPPDATA%"),
            ("documents", "Windows Belgeler"),
            ("program_files", "Program Files"),
            ("program_files_x86", "Program Files (x86)"),
        ];
        if let Some(pmap) = paths {
            for (key, lbl) in labels {
                if let Some(raw_p) = pmap.get(key).and_then(|v| v.as_str()) {
                    if !raw_p.is_empty() {
                        let ex = exists
                            .and_then(|em| em.get(key))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        out.virtual_c.push(VirtualCItem {
                            key: key.to_string(),
                            label: lbl.to_string(),
                            path: PathBuf::from(raw_p),
                            exists: ex,
                        });
                    }
                }
            }
        }
    }

    if let Some(list) = root.get("dual_boot_windows").and_then(|v| v.as_array()) {
        for win in list {
            let Some(obj) = win.as_object() else { continue };
            let device = obj
                .get("device")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let label = obj
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("Windows NTFS")
                .to_string();
            let mounted = obj.get("mounted").and_then(|v| v.as_bool()).unwrap_or(false);
            let mountpoint = obj
                .get("mountpoint")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            let mut users = Vec::new();
            if let Some(uarr) = obj.get("users").and_then(|v| v.as_array()) {
                for u in uarr {
                    if let Some(uo) = u.as_object() {
                        let name = uo
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Kullanıcı")
                            .to_string();
                        let documents = uo
                            .get("documents")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(PathBuf::from);
                        let appdata = uo
                            .get("appdata")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(PathBuf::from);
                        users.push(DualBootUser {
                            name,
                            documents,
                            appdata,
                        });
                    }
                }
            }
            out.dual_boot.push(DualBootPartition {
                device,
                label,
                mounted,
                mountpoint,
                users,
            });
        }
    }
    out
}

pub fn discover_removable_mounts() -> Vec<RemovableMount> {
    let mut mounts = Vec::new();
    let user = env::var("USER").unwrap_or_default();
    let mut roots = Vec::new();
    if !user.is_empty() {
        roots.push(PathBuf::from("/run/media").join(&user));
    }
    roots.push(PathBuf::from("/mnt"));

    for root in roots {
        if let Ok(rd) = fs::read_dir(&root) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    let lbl = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Disk")
                        .to_string();
                    mounts.push(RemovableMount { label: lbl, path: p });
                }
            }
        }
    }
    mounts
}

pub fn fetch_boru_win_sidebar() -> WinSidebarData {
    let win_bin = if Path::new("/usr/local/bin/boru-win").is_file() {
        "/usr/local/bin/boru-win"
    } else {
        "boru-win"
    };
    let mut data = match run_cmd_capture(win_bin, &["paths", "--json"]) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(v) => parse_boru_win_paths(Some(&v)),
            Err(_) => WinSidebarData::default(),
        },
        Err(_) => WinSidebarData::default(),
    };
    data.removable = discover_removable_mounts();
    data
}

pub fn mount_dual_boot(device: &str) -> Result<PathBuf, String> {
    let win_bin = if Path::new("/usr/local/bin/boru-win").is_file() {
        "/usr/local/bin/boru-win"
    } else {
        "boru-win"
    };
    let out = run_cmd_capture(win_bin, &["mount-windows", "--device", device, "--json"])?;
    let val: Value = serde_json::from_str(&out).map_err(|e| format!("JSON hatası: {e}"))?;
    if val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Some(mp) = val.get("mountpoint").and_then(|v| v.as_str()) {
            return Ok(PathBuf::from(mp));
        }
    }
    let err = val
        .get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("Windows bölümü bağlanamadı (yetki gerekebilir).");
    Err(err.to_string())
}

pub fn to_json_value(data: &WinSidebarData) -> Value {
    let vc: Vec<Value> = data
        .virtual_c
        .iter()
        .map(|it| {
            serde_json::json!({
                "key": it.key,
                "label": it.label,
                "path": it.path.display().to_string(),
                "exists": it.exists,
            })
        })
        .collect();
    let db: Vec<Value> = data
        .dual_boot
        .iter()
        .map(|p| {
            serde_json::json!({
                "device": p.device,
                "label": p.label,
                "mounted": p.mounted,
                "mountpoint": p.mountpoint.as_ref().map(|m| m.display().to_string()).unwrap_or_default(),
            })
        })
        .collect();
    let rm: Vec<Value> = data
        .removable
        .iter()
        .map(|r| {
            serde_json::json!({
                "label": r.label,
                "path": r.path.display().to_string(),
            })
        })
        .collect();
    serde_json::json!({
        "virtual_c": vc,
        "dual_boot": db,
        "removable": rm,
    })
}
