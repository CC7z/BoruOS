//! Always-on opt-out auto-repair, auto-update, and background daemon for BörüStore.
//! Honors `$XDG_RUNTIME_DIR/boru-store-pause` (created by `boru yayin ac`) to pause background maintenance.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::{
    curated_fdroid_ids, list_installed_protons, load_default_proton, parse_waydroid_apps,
    resolve_fdroid_apk, set_default_proton,
};
use crate::games::check_watchlist_live;
use crate::http_cache::{
    cache_dir, find_in_path, home_dir, maintenance_log_path, now_iso, proton_default_config_path,
    proton_env_dropin_path, proton_tools_dir, run_cmd_args, store_config_path, watchlist_path,
    write_atomic_json,
};

pub const MAX_LOG_ENTRIES: usize = 50;

fn default_true() -> bool {
    true
}

fn default_interval() -> u32 {
    60
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaintConfig {
    #[serde(default = "default_true")]
    pub auto_maintain_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_repair_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_update_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_check_watchlist: bool,
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,
    #[serde(default = "default_true")]
    pub notify_on_action: bool,
    #[serde(default)]
    pub excluded_apps: Vec<String>,
}

impl Default for MaintConfig {
    fn default() -> Self {
        Self {
            auto_maintain_enabled: true,
            auto_repair_enabled: true,
            auto_update_enabled: true,
            auto_check_watchlist: true,
            interval_minutes: 60,
            notify_on_action: true,
            excluded_apps: Vec::new(),
        }
    }
}

impl MaintConfig {
    pub fn normalize(mut self) -> Self {
        self.interval_minutes = self.interval_minutes.clamp(15, 720);
        let dedup: BTreeSet<String> = self
            .excluded_apps
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.excluded_apps = dedup.into_iter().collect();
        self
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RepairCheck {
    pub name: String,
    pub status: String,
    pub repaired: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RepairReport {
    pub checks: Vec<RepairCheck>,
    pub repaired_count: usize,
    pub warning_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateAction {
    pub name: String,
    pub status: String,
    pub updated: usize,
    pub detail: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UpdateReport {
    pub actions: Vec<UpdateAction>,
    pub updated_count: usize,
    pub alerts_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaintenanceRecord {
    pub timestamp: String,
    pub dry_run: bool,
    pub repair_only: bool,
    pub skipped: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub config: MaintConfig,
    pub repair: RepairReport,
    pub update: UpdateReport,
}

pub struct RepairPaths {
    pub cache_root: PathBuf,
    pub watchlist_file: PathBuf,
    pub tools_dir: PathBuf,
    pub proton_cfg: PathBuf,
    pub proton_env: PathBuf,
}

impl Default for RepairPaths {
    fn default() -> Self {
        Self {
            cache_root: cache_dir(),
            watchlist_file: watchlist_path(),
            tools_dir: proton_tools_dir(),
            proton_cfg: proton_default_config_path(),
            proton_env: proton_env_dropin_path(),
        }
    }
}

pub fn load_maint_config(cfg_path: Option<&Path>) -> MaintConfig {
    let fp = cfg_path
        .map(PathBuf::from)
        .unwrap_or_else(store_config_path);
    fs::read_to_string(fp)
        .ok()
        .and_then(|raw| serde_json::from_str::<MaintConfig>(&raw).ok())
        .unwrap_or_default()
        .normalize()
}

pub fn save_maint_config(cfg: &MaintConfig, cfg_path: Option<&Path>) -> Result<MaintConfig, String> {
    let fp = cfg_path
        .map(PathBuf::from)
        .unwrap_or_else(store_config_path);
    let clean = cfg.clone().normalize();
    write_atomic_json(&fp, &clean)?;
    Ok(clean)
}

pub fn load_maintenance_log(log_path: Option<&Path>) -> Vec<MaintenanceRecord> {
    let fp = log_path
        .map(PathBuf::from)
        .unwrap_or_else(maintenance_log_path);
    fs::read_to_string(fp)
        .ok()
        .and_then(|raw| serde_json::from_str::<Vec<MaintenanceRecord>>(&raw).ok())
        .unwrap_or_default()
}

pub fn append_maintenance_log(
    entry: &MaintenanceRecord,
    log_path: Option<&Path>,
) -> Result<PathBuf, String> {
    let fp = log_path
        .map(PathBuf::from)
        .unwrap_or_else(maintenance_log_path);
    let mut items = load_maintenance_log(Some(&fp));
    items.insert(0, entry.clone());
    items.truncate(MAX_LOG_ENTRIES);
    write_atomic_json(&fp, &items)?;
    Ok(fp)
}

pub fn pause_file_path_from(xdg_runtime_dir: Option<&str>) -> PathBuf {
    if let Some(dir) = xdg_runtime_dir.map(str::trim).filter(|s| !s.is_empty()) {
        PathBuf::from(dir).join("boru-store-pause")
    } else {
        env::temp_dir().join("boru-store-pause")
    }
}

pub fn pause_file_path() -> PathBuf {
    let xdg = env::var("XDG_RUNTIME_DIR").ok();
    pause_file_path_from(xdg.as_deref())
}

pub fn is_daemon_paused(pause_path: &Path) -> bool {
    pause_path.exists()
}

fn is_root_uid() -> bool {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|txt| {
            txt.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(2))
                .map(|euid| euid == "0")
        })
        .unwrap_or(false)
}

fn has_passwordless_sudo() -> bool {
    if is_root_uid() {
        return true;
    }
    if find_in_path("sudo").is_none() {
        return false;
    }
    matches!(
        run_cmd_args("sudo", &["-n".into(), "true".into()]),
        Ok((0, _, _))
    )
}

fn pacman_running() -> bool {
    if find_in_path("pgrep").is_none() {
        return false;
    }
    matches!(
        run_cmd_args("pgrep", &["-x".into(), "pacman".into()]),
        Ok((0, out, _)) if !out.trim().is_empty()
    )
}

fn repair_json_caches(cache_root: &Path, wl_path: &Path, dry_run: bool) -> RepairCheck {
    let mut targets: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Ok(rd) = fs::read_dir(cache_root) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("json") {
                targets.push((p, "{}\n"));
            }
        }
    }
    if wl_path.is_file() {
        targets.push((wl_path.to_path_buf(), "[]\n"));
    }

    let mut corrupt_files = Vec::new();
    let mut repaired_files = Vec::new();

    for (fp, empty_json) in targets {
        let valid = fs::read_to_string(&fp)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .is_some();
        if !valid {
            let fname = fp
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cache.json")
                .to_string();
            corrupt_files.push(fname.clone());
            if !dry_run {
                let quarantine = fp.with_file_name(format!("{fname}.corrupt"));
                let _ = fs::remove_file(&quarantine);
                if fs::rename(&fp, &quarantine).is_ok() && fs::write(&fp, empty_json).is_ok() {
                    repaired_files.push(fname);
                }
            }
        }
    }

    if corrupt_files.is_empty() {
        RepairCheck {
            name: "Önbellek & JSON Bütünlüğü".into(),
            status: "ok".into(),
            repaired: false,
            detail: "Tüm JSON önbellek ve takip dosyaları sağlıklı.".into(),
        }
    } else if dry_run {
        RepairCheck {
            name: "Önbellek & JSON Bütünlüğü".into(),
            status: "warn".into(),
            repaired: false,
            detail: format!(
                "Bozuk JSON tespit edildi (onarılacak): {}",
                corrupt_files.join(", ")
            ),
        }
    } else {
        RepairCheck {
            name: "Önbellek & JSON Bütünlüğü".into(),
            status: "repaired".into(),
            repaired: true,
            detail: format!(
                "Karantinaya alınıp yenilendi: {}",
                repaired_files.join(", ")
            ),
        }
    }
}

fn repair_proton_integrity(
    tools_dir: &Path,
    proton_cfg: &Path,
    proton_env: &Path,
    dry_run: bool,
) -> RepairCheck {
    let installed: Vec<_> = list_installed_protons(Some(tools_dir), Some(proton_cfg))
        .into_iter()
        .filter(|p| p.has_proton_bin)
        .collect();
    let cur = load_default_proton(Some(proton_cfg));
    let cur_path = (!cur.proton_path.is_empty()).then(|| PathBuf::from(&cur.proton_path));
    let cur_ok = cur_path
        .as_ref()
        .map(|p| p.is_dir() && p.join("proton").exists())
        .unwrap_or(false);
    let env_ok = cur_ok
        && fs::read_to_string(proton_env)
            .map(|txt| {
                cur_path
                    .as_ref()
                    .map(|p| txt.contains(&p.display().to_string()))
                    .unwrap_or(false)
            })
            .unwrap_or(false);

    if cur_ok && env_ok {
        return RepairCheck {
            name: "Proton-GE / UMU Bütünlüğü".into(),
            status: "ok".into(),
            repaired: false,
            detail: format!("Varsayılan runtime sağlıklı: {}", cur.name),
        };
    }

    let Some(candidate) = installed.first() else {
        return RepairCheck {
            name: "Proton-GE / UMU Bütünlüğü".into(),
            status: "ok".into(),
            repaired: false,
            detail: "Henüz yerel GE-Proton kurulu değil (Proton-GE sekmesinden kurulabilir).".into(),
        };
    };

    if dry_run {
        return RepairCheck {
            name: "Proton-GE / UMU Bütünlüğü".into(),
            status: "warn".into(),
            repaired: false,
            detail: format!("Kırık/eksik PROTONPATH onarılacak -> {}", candidate.name),
        };
    }

    match set_default_proton(
        &candidate.name,
        Path::new(&candidate.path),
        Some(proton_cfg),
        Some(proton_env),
    ) {
        Ok(_) => RepairCheck {
            name: "Proton-GE / UMU Bütünlüğü".into(),
            status: "repaired".into(),
            repaired: true,
            detail: format!("Varsayılan runtime onarıldı -> {}", candidate.name),
        },
        Err(e) => RepairCheck {
            name: "Proton-GE / UMU Bütünlüğü".into(),
            status: "warn".into(),
            repaired: false,
            detail: format!("Proton-GE onarım hatası: {e}"),
        },
    }
}

fn repair_flatpak(dry_run: bool) -> RepairCheck {
    if find_in_path("flatpak").is_none() {
        return RepairCheck {
            name: "Flatpak / Flathub Onarımı".into(),
            status: "skip".into(),
            repaired: false,
            detail: "flatpak bu ortamda bulunamadı.".into(),
        };
    }
    let has_flathub = matches!(
        run_cmd_args("flatpak", &["remotes".into(), "--columns=name".into()]),
        Ok((0, out, _)) if out.lines().any(|l| l.trim() == "flathub")
    );
    let mut added = false;
    if !has_flathub {
        if dry_run {
            return RepairCheck {
                name: "Flatpak / Flathub Onarımı".into(),
                status: "warn".into(),
                repaired: false,
                detail: "Flathub deposu eksik (otomatik eklenecek ve flatpak repair çalışacak)."
                    .into(),
            };
        }
        if matches!(
            run_cmd_args(
                "flatpak",
                &[
                    "remote-add".into(),
                    "--user".into(),
                    "--if-not-exists".into(),
                    "flathub".into(),
                    "https://dl.flathub.org/repo/flathub.flatpakrepo".into(),
                ]
            ),
            Ok((0, _, _))
        ) {
            added = true;
        }
    }
    if dry_run {
        return RepairCheck {
            name: "Flatpak / Flathub Onarımı".into(),
            status: "ok".into(),
            repaired: false,
            detail: "Flathub mevcut; gerçek çalışmada 'flatpak repair --user' uygulanır.".into(),
        };
    }
    match run_cmd_args("flatpak", &["repair".into(), "--user".into()]) {
        Ok((0, _, _)) => RepairCheck {
            name: "Flatpak / Flathub Onarımı".into(),
            status: if added { "repaired" } else { "ok" }.into(),
            repaired: added,
            detail: if added {
                "flathub deposu eklendi; flatpak repair --user tamamlandı.".into()
            } else {
                "flatpak repair --user tamamlandı.".into()
            },
        },
        Ok((rc, _, err)) => RepairCheck {
            name: "Flatpak / Flathub Onarımı".into(),
            status: "warn".into(),
            repaired: false,
            detail: err
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("Kod: {rc}")),
        },
        Err(e) => RepairCheck {
            name: "Flatpak / Flathub Onarımı".into(),
            status: "warn".into(),
            repaired: false,
            detail: e,
        },
    }
}

fn repair_pacman(excluded: &BTreeSet<String>, dry_run: bool) -> RepairCheck {
    if find_in_path("pacman").is_none() {
        return RepairCheck {
            name: "Arch pacman Paket Onarımı".into(),
            status: "skip".into(),
            repaired: false,
            detail: "pacman bu ortamda bulunamadı.".into(),
        };
    }

    let mut actions = Vec::new();
    let mut repaired = false;
    let lock_path = Path::new("/var/lib/pacman/db.lck");
    if lock_path.exists() && !pacman_running() {
        if dry_run {
            actions.push("Eski db.lck kilidi tespit edildi (kaldırılacak)".to_string());
        } else if has_passwordless_sudo() {
            let res = if is_root_uid() {
                run_cmd_args("rm", &["-f".into(), lock_path.display().to_string()])
            } else {
                run_cmd_args(
                    "sudo",
                    &["-n".into(), "rm".into(), "-f".into(), lock_path.display().to_string()],
                )
            };
            if matches!(res, Ok((0, _, _))) {
                actions.push("Eski db.lck kilidi temizlendi".to_string());
                repaired = true;
            }
        } else {
            actions.push("Eski db.lck kilidi bulundu (yetki gerekiyor)".to_string());
        }
    }

    if let Ok((rc_dk, out_dk, err_dk)) = run_cmd_args("pacman", &["-Dk".into()]) {
        if rc_dk != 0 {
            let first = err_dk
                .lines()
                .chain(out_dk.lines())
                .find(|l| !l.trim().is_empty())
                .unwrap_or("tespit edildi");
            actions.push(format!("Bağımlılık uyarısı: {first}"));
        }
    }

    let mut broken_pkgs: Vec<String> = Vec::new();
    if let Ok((rc_qk, out_qk, _)) = run_cmd_args("pacman", &["-Qk".into()]) {
        if rc_qk != 0 || out_qk.to_ascii_lowercase().contains("missing") {
            for line in out_qk.lines() {
                let low = line.to_ascii_lowercase();
                if low.contains("missing file") && !low.contains("0 missing file") {
                    if let Some((pkg, _)) = line.split_once(':') {
                        let p = pkg.trim().to_string();
                        if !p.is_empty() && !excluded.contains(&p) && !broken_pkgs.contains(&p) {
                            broken_pkgs.push(p);
                        }
                    }
                }
            }
        }
    }

    if !broken_pkgs.is_empty() {
        let subset: Vec<String> = broken_pkgs.into_iter().take(12).collect();
        if dry_run {
            actions.push(format!(
                "Eksik dosyalı paketler (yeniden kurulacak): {}",
                subset.join(", ")
            ));
        } else if has_passwordless_sudo() {
            let mut args = vec!["-S".into(), "--noconfirm".into(), "--needed".into()];
            args.extend(subset.clone());
            let res = if is_root_uid() {
                run_cmd_args("pacman", &args)
            } else {
                let mut sudo_args = vec!["-n".into(), "pacman".into()];
                sudo_args.extend(args);
                run_cmd_args("sudo", &sudo_args)
            };
            if matches!(res, Ok((0, _, _))) {
                actions.push(format!("Yeniden kurularak onarıldı: {}", subset.join(", ")));
                repaired = true;
            } else {
                actions.push(format!("Onarım başarısız: {}", subset.join(", ")));
            }
        } else {
            actions.push(format!(
                "Eksik dosyalı paketler (yetkili onarım bekliyor): {}",
                subset.join(", ")
            ));
        }
    }

    if actions.is_empty() {
        RepairCheck {
            name: "Arch pacman Paket Onarımı".into(),
            status: "ok".into(),
            repaired: false,
            detail: "Kilit yok, bağımlılıklar ve paket dosyaları sağlıklı.".into(),
        }
    } else {
        RepairCheck {
            name: "Arch pacman Paket Onarımı".into(),
            status: if repaired { "repaired" } else { "warn" }.into(),
            repaired,
            detail: actions.join(" • "),
        }
    }
}

fn repair_waydroid_props(dry_run: bool) -> RepairCheck {
    if find_in_path("waydroid").is_none() || !Path::new("/var/lib/waydroid/waydroid.cfg").is_file()
    {
        return RepairCheck {
            name: "Waydroid Entegrasyon".into(),
            status: "skip".into(),
            repaired: false,
            detail: "Waydroid henüz başlatılmamış.".into(),
        };
    }
    let Some(compat_bin) = find_in_path("boru-compat-init") else {
        return RepairCheck {
            name: "Waydroid Entegrasyon".into(),
            status: "skip".into(),
            repaired: false,
            detail: "boru-compat-init bulunamadı.".into(),
        };
    };
    if dry_run {
        return RepairCheck {
            name: "Waydroid Entegrasyon".into(),
            status: "ok".into(),
            repaired: false,
            detail: "persist.waydroid.multi_windows=true doğrulaması hazır.".into(),
        };
    }
    match run_cmd_args(&compat_bin.display().to_string(), &["apply-waydroid-props".into()]) {
        Ok((0, _, _)) => RepairCheck {
            name: "Waydroid Entegrasyon".into(),
            status: "ok".into(),
            repaired: false,
            detail: "Waydroid çoklu pencere ayarları doğrulandı.".into(),
        },
        _ => RepairCheck {
            name: "Waydroid Entegrasyon".into(),
            status: "warn".into(),
            repaired: false,
            detail: "Waydroid özellikleri uygulanamadı.".into(),
        },
    }
}

fn repair_desktop_and_icon_caches(dry_run: bool) -> RepairCheck {
    let user_apps = home_dir().join(".local/share/applications");
    let user_icons = home_dir().join(".local/share/icons/hicolor");
    let mut invalid_entries = Vec::new();
    if let Ok(rd) = fs::read_dir(&user_apps) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("desktop") {
                let ok = fs::read_to_string(&p)
                    .map(|txt| txt.contains("[Desktop Entry]"))
                    .unwrap_or(false);
                if !ok {
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        invalid_entries.push(name.to_string());
                    }
                }
            }
        }
    }

    if dry_run {
        let msg = if invalid_entries.is_empty() {
            "Kullanıcı .desktop ve ikon önbellekleri yenilenecek.".into()
        } else {
            format!("Hatalı .desktop girişleri: {}", invalid_entries.join(", "))
        };
        return RepairCheck {
            name: "Masaüstü & İkon Önbelleği".into(),
            status: if invalid_entries.is_empty() {
                "ok"
            } else {
                "warn"
            }
            .into(),
            repaired: false,
            detail: msg,
        };
    }

    let mut refreshed = Vec::new();
    if user_apps.is_dir()
        && find_in_path("update-desktop-database").is_some()
        && matches!(
            run_cmd_args("update-desktop-database", &[user_apps.display().to_string()]),
            Ok((0, _, _))
        )
    {
        refreshed.push("desktop-db");
    }
    if user_icons.is_dir()
        && find_in_path("gtk-update-icon-cache").is_some()
        && matches!(
            run_cmd_args(
                "gtk-update-icon-cache",
                &["-f".into(), "-t".into(), user_icons.display().to_string()]
            ),
            Ok((0, _, _))
        )
    {
        refreshed.push("icon-cache");
    }
    let mut detail = if refreshed.is_empty() {
        "Kullanıcı kısayol dizinleri sağlıklı.".to_string()
    } else {
        format!("Önbellekler tazelendi ({})", refreshed.join(", "))
    };
    if !invalid_entries.is_empty() {
        detail.push_str(&format!(" • Geçersiz kayıt: {}", invalid_entries.join(", ")));
    }
    RepairCheck {
        name: "Masaüstü & İkon Önbelleği".into(),
        status: if invalid_entries.is_empty() {
            "ok"
        } else {
            "warn"
        }
        .into(),
        repaired: false,
        detail,
    }
}

pub fn run_auto_repair(dry_run: bool, cfg: &MaintConfig, paths: &RepairPaths) -> RepairReport {
    let excluded: BTreeSet<String> = cfg.excluded_apps.iter().cloned().collect();
    let checks = vec![
        repair_json_caches(&paths.cache_root, &paths.watchlist_file, dry_run),
        repair_proton_integrity(&paths.tools_dir, &paths.proton_cfg, &paths.proton_env, dry_run),
        repair_flatpak(dry_run),
        repair_pacman(&excluded, dry_run),
        repair_waydroid_props(dry_run),
        repair_desktop_and_icon_caches(dry_run),
    ];
    let repaired_count = checks.iter().filter(|c| c.repaired).count();
    let warning_count = checks.iter().filter(|c| c.status == "warn").count();
    RepairReport {
        checks,
        repaired_count,
        warning_count,
    }
}

pub fn run_auto_update(dry_run: bool, cfg: &MaintConfig) -> UpdateReport {
    let excluded: BTreeSet<String> = cfg.excluded_apps.iter().cloned().collect();
    let mut actions = Vec::new();
    let mut updated_count = 0usize;

    // 1. Flatpak updates
    if find_in_path("flatpak").is_some() {
        if dry_run {
            let pending = match run_cmd_args(
                "flatpak",
                &[
                    "remote-ls".into(),
                    "--updates".into(),
                    "--columns=application".into(),
                ],
            ) {
                Ok((0, out, _)) => out
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !excluded.contains(*l))
                    .count(),
                _ => 0,
            };
            actions.push(UpdateAction {
                name: "Flatpak Güncellemeleri".into(),
                status: if pending > 0 { "warn" } else { "ok" }.into(),
                updated: 0,
                detail: if pending > 0 {
                    format!("{pending} bekleyen Flatpak güncellemesi.")
                } else {
                    "Flatpak uygulamaları güncel.".into()
                },
            });
        } else {
            match run_cmd_args(
                "flatpak",
                &["update".into(), "-y".into(), "--noninteractive".into()],
            ) {
                Ok((0, out, _)) => {
                    let changed = !out.contains("Nothing to do") && !out.trim().is_empty();
                    if changed {
                        updated_count += 1;
                    }
                    actions.push(UpdateAction {
                        name: "Flatpak Güncellemeleri".into(),
                        status: if changed { "updated" } else { "ok" }.into(),
                        updated: usize::from(changed),
                        detail: if changed {
                            "Flatpak güncellemeleri uygulandı.".into()
                        } else {
                            "Flatpak uygulamaları zaten güncel.".into()
                        },
                    });
                }
                Ok((rc, out, err)) => {
                    let msg = err
                        .lines()
                        .chain(out.lines())
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .map(ToOwned::to_owned)
                        .unwrap_or_else(|| format!("Kod: {rc}"));
                    actions.push(UpdateAction {
                        name: "Flatpak Güncellemeleri".into(),
                        status: "warn".into(),
                        updated: 0,
                        detail: msg,
                    });
                }
                Err(e) => actions.push(UpdateAction {
                    name: "Flatpak Güncellemeleri".into(),
                    status: "warn".into(),
                    updated: 0,
                    detail: e,
                }),
            }
        }
    } else {
        actions.push(UpdateAction {
            name: "Flatpak Güncellemeleri".into(),
            status: "skip".into(),
            updated: 0,
            detail: "flatpak bu ortamda bulunamadı.".into(),
        });
    }

    // 2. Arch pacman updates
    if find_in_path("pacman").is_some() {
        let pending_pkgs: Vec<String> = match run_cmd_args("pacman", &["-Qu".into()]) {
            Ok((0, out, _)) => out
                .lines()
                .filter_map(|l| l.split_whitespace().next())
                .filter(|p| !excluded.contains(*p))
                .map(ToOwned::to_owned)
                .collect(),
            _ => Vec::new(),
        };
        if pending_pkgs.is_empty() {
            actions.push(UpdateAction {
                name: "Arch pacman Güncellemeleri".into(),
                status: "ok".into(),
                updated: 0,
                detail: "Tüm Arch paketleri güncel.".into(),
            });
        } else if dry_run {
            let preview: Vec<&str> = pending_pkgs.iter().take(8).map(String::as_str).collect();
            actions.push(UpdateAction {
                name: "Arch pacman Güncellemeleri".into(),
                status: "warn".into(),
                updated: 0,
                detail: format!(
                    "{} güncelleme bekliyor: {}",
                    pending_pkgs.len(),
                    preview.join(", ")
                ),
            });
        } else if has_passwordless_sudo() {
            let mut args = vec!["-Syu".into(), "--noconfirm".into()];
            if !excluded.is_empty() {
                args.push("--ignore".into());
                args.push(excluded.iter().cloned().collect::<Vec<_>>().join(","));
            }
            let res = if is_root_uid() {
                run_cmd_args("pacman", &args)
            } else {
                let mut sudo_args = vec!["-n".into(), "pacman".into()];
                sudo_args.extend(args);
                run_cmd_args("sudo", &sudo_args)
            };
            match res {
                Ok((0, _, _)) => {
                    let n = pending_pkgs.len();
                    updated_count += n;
                    actions.push(UpdateAction {
                        name: "Arch pacman Güncellemeleri".into(),
                        status: "updated".into(),
                        updated: n,
                        detail: format!("{n} paket otomatik güncellendi."),
                    });
                }
                _ => actions.push(UpdateAction {
                    name: "Arch pacman Güncellemeleri".into(),
                    status: "warn".into(),
                    updated: 0,
                    detail: "Arch güncellemesi tamamlanamadı.".into(),
                }),
            }
        } else {
            actions.push(UpdateAction {
                name: "Arch pacman Güncellemeleri".into(),
                status: "warn".into(),
                updated: 0,
                detail: format!(
                    "{} güncelleme bekliyor (yetkili oturum gerekiyor).",
                    pending_pkgs.len()
                ),
            });
        }
    } else {
        actions.push(UpdateAction {
            name: "Arch pacman Güncellemeleri".into(),
            status: "skip".into(),
            updated: 0,
            detail: "pacman bu ortamda bulunamadı.".into(),
        });
    }

    // 3. Waydroid F-Droid APK check
    if find_in_path("waydroid").is_some() && Path::new("/var/lib/waydroid/waydroid.cfg").is_file() {
        let wd_apps = match run_cmd_args("waydroid", &["app".into(), "list".into()]) {
            Ok((0, out, _)) => parse_waydroid_apps(&out),
            _ => Vec::new(),
        };
        let known_fdroid = curated_fdroid_ids();
        let mut checked = 0usize;
        let mut verified = 0usize;
        for app in wd_apps {
            if !known_fdroid.contains(&app.id) || excluded.contains(&app.id) {
                continue;
            }
            checked += 1;
            if !dry_run && resolve_fdroid_apk(&app.id).is_some() {
                verified += 1;
            }
        }
        actions.push(UpdateAction {
            name: "Android (F-Droid / NeoStore) Kontrolü".into(),
            status: "ok".into(),
            updated: 0,
            detail: format!(
                "{checked} bilinen Android paketi kontrol edildi ({verified} kaynak doğrulandı)."
            ),
        });
    } else {
        actions.push(UpdateAction {
            name: "Android (F-Droid / NeoStore) Kontrolü".into(),
            status: "skip".into(),
            updated: 0,
            detail: "Waydroid konteyneri etkin değil.".into(),
        });
    }

    // 4. Watchlist price drop check
    let mut alerts_count = 0usize;
    if cfg.auto_check_watchlist && !dry_run {
        let alerts = check_watchlist_live(true, None);
        alerts_count = alerts.len();
        actions.push(UpdateAction {
            name: "Oyun Fiyat Takibi".into(),
            status: if alerts_count > 0 { "updated" } else { "ok" }.into(),
            updated: alerts_count,
            detail: if alerts_count > 0 {
                format!("{alerts_count} oyun hedef TL fiyatına düştü!")
            } else {
                "Takip listesindeki fiyatlar güncel.".into()
            },
        });
    }

    UpdateReport {
        actions,
        updated_count,
        alerts_count,
    }
}

pub fn run_maintenance_cycle(
    dry_run: bool,
    repair_only: bool,
    force: bool,
    cfg_path: Option<&Path>,
    log_path: Option<&Path>,
) -> MaintenanceRecord {
    let cfg = load_maint_config(cfg_path);
    if !force && !dry_run && !cfg.auto_maintain_enabled {
        return MaintenanceRecord {
            timestamp: now_iso(),
            dry_run,
            repair_only,
            skipped: true,
            reason: Some("Otomatik bakım kullanıcı tarafından kapatılmış.".into()),
            config: cfg,
            repair: RepairReport::default(),
            update: UpdateReport::default(),
        };
    }

    let paths = RepairPaths::default();
    let repair = if cfg.auto_repair_enabled || force || repair_only {
        run_auto_repair(dry_run, &cfg, &paths)
    } else {
        RepairReport::default()
    };

    let update = if !repair_only && (cfg.auto_update_enabled || force) {
        run_auto_update(dry_run, &cfg)
    } else {
        UpdateReport::default()
    };

    let record = MaintenanceRecord {
        timestamp: now_iso(),
        dry_run,
        repair_only,
        skipped: false,
        reason: None,
        config: cfg.clone(),
        repair,
        update,
    };

    if !dry_run {
        let _ = append_maintenance_log(&record, log_path);
        let rep_cnt = record.repair.repaired_count;
        let upd_cnt = record.update.updated_count;
        if cfg.notify_on_action && (rep_cnt > 0 || upd_cnt > 0) {
            let summary = format!(
                "BörüStore otomatik bakım: {rep_cnt} onarım, {upd_cnt} güncelleme tamamlandı."
            );
            if find_in_path("notify-send").is_some() {
                let _ = run_cmd_args(
                    "notify-send",
                    &[
                        "-a".into(),
                        "BörüStore".into(),
                        "Otomatik Bakım Tamamlandı".into(),
                        summary.clone(),
                    ],
                );
            }
            let _ = boru_ui_rs::send_text_to_borudrop(&summary, "boru-store");
        }
    }

    record
}

fn process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).is_dir()
}

pub fn run_daemon(once: bool, initial_delay_sec: u64) -> i32 {
    let pid_path = cache_dir().join("daemon.pid");
    if let Some(parent) = pid_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let my_pid = std::process::id();
    if let Ok(raw) = fs::read_to_string(&pid_path) {
        if let Ok(old_pid) = raw.trim().parse::<u32>() {
            if old_pid != my_pid && process_alive(old_pid) {
                return 0;
            }
        }
    }
    let _ = fs::write(&pid_path, format!("{my_pid}\n"));

    let pause_path = pause_file_path();

    let exit_code = if once {
        if is_daemon_paused(&pause_path) {
            println!(
                "[boru-store daemon] Duraklatma dosyası etkin ({}), döngü atlandı.",
                pause_path.display()
            );
        } else {
            let _ = run_maintenance_cycle(false, false, false, None, None);
        }
        0
    } else {
        if initial_delay_sec > 0 {
            thread::sleep(Duration::from_secs(initial_delay_sec));
        }
        loop {
            let cfg = load_maint_config(None);
            let pfile = pause_file_path();
            if cfg.auto_maintain_enabled && !is_daemon_paused(&pfile) {
                let _ = run_maintenance_cycle(false, false, false, None, None);
            }
            let interval_secs = u64::from(cfg.interval_minutes.max(15)) * 60;
            let mut slept = 0u64;
            while slept < interval_secs {
                let step = (interval_secs - slept).min(15);
                thread::sleep(Duration::from_secs(step));
                slept += step;
            }
        }
    };

    if fs::read_to_string(&pid_path)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        == Some(my_pid)
    {
        let _ = fs::remove_file(&pid_path);
    }
    exit_code
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_cache::TempDirGuard;

    #[test]
    fn maintain_dry_run_json_has_required_defaults_and_checks() {
        let td = TempDirGuard::new("boru-maint-dry").expect("temp dir");
        let cfg_file = td.path().join("store-config.json");
        let log_file = td.path().join("store-log.json");

        let rec = run_maintenance_cycle(true, false, false, Some(&cfg_file), Some(&log_file));
        let json_str = serde_json::to_string_pretty(&rec).expect("serialize");
        let val: Value = serde_json::from_str(&json_str).expect("valid json");

        assert_eq!(val["dry_run"], true);
        assert_eq!(val["config"]["auto_maintain_enabled"], true);
        assert_eq!(val["config"]["auto_repair_enabled"], true);
        assert_eq!(val["config"]["auto_update_enabled"], true);
        assert!(val["repair"]["checks"].is_array());
        assert!(!val["repair"]["checks"].as_array().unwrap().is_empty());
        assert!(!log_file.exists(), "dry-run must not write maintenance log");
    }

    #[test]
    fn auto_repair_fixes_corrupt_json_and_broken_proton() {
        let td = TempDirGuard::new("boru-maint-fix").expect("temp dir");
        let croot = td.path().join("cache");
        let wl = td.path().join("watchlist.json");
        let tools = td.path().join("compat");
        let pcfg = td.path().join("proton-default.json");
        let penv = td.path().join("60-boru-proton.conf");

        fs::create_dir_all(&croot).unwrap();
        let bad_json = croot.join("broken.json");
        fs::write(&bad_json, "{not valid json").unwrap();
        fs::write(&wl, "[]\n").unwrap();

        let ge = tools.join("GE-Proton9-25");
        fs::create_dir_all(&ge).unwrap();
        fs::write(ge.join("proton"), "#!/bin/sh\n").unwrap();

        let paths = RepairPaths {
            cache_root: croot,
            watchlist_file: wl,
            tools_dir: tools,
            proton_cfg: pcfg.clone(),
            proton_env: penv.clone(),
        };
        let rep = run_auto_repair(false, &MaintConfig::default(), &paths);
        assert!(rep.repaired_count >= 2, "expected >=2 repairs, got {rep:?}");
        let fixed: Value = serde_json::from_str(&fs::read_to_string(&bad_json).unwrap()).unwrap();
        assert_eq!(fixed, serde_json::json!({}));
        assert_eq!(load_default_proton(Some(&pcfg)).name, "GE-Proton9-25");
        assert!(fs::read_to_string(&penv)
            .unwrap()
            .contains("PROTONPATH="));
    }

    #[test]
    fn daemon_pause_file_uses_xdg_runtime_dir() {
        let td = TempDirGuard::new("boru-xdg-rt").expect("temp dir");
        let p = pause_file_path_from(Some(&td.path().display().to_string()));
        assert_eq!(p, td.path().join("boru-store-pause"));
        assert!(!is_daemon_paused(&p));
        fs::write(&p, "1\n").unwrap();
        assert!(is_daemon_paused(&p));
    }
}
