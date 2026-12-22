//! Strict allowlist kernel sysfs writer & zero-shell privileged helper (Polkit / pkexec).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SysfsWritePlan {
    MultiPath { paths: Vec<PathBuf>, value: String },
    SinglePath { path: PathBuf, value: String },
}

fn is_safe_device_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

pub fn validate_sysfs_request(key: &str, value: &str) -> Result<SysfsWritePlan, String> {
    match key {
        "battery_limit" => {
            let pct: u32 = value
                .trim()
                .parse()
                .map_err(|_| "Şarj sınırı sayısal olmalıdır.".to_string())?;
            if !(60..=100).contains(&pct) {
                return Err("Şarj sınırı %60–%100 aralığında olmalıdır.".into());
            }
            let mut paths = Vec::new();
            if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
                for ent in entries.flatten() {
                    let name = ent.file_name().to_string_lossy().to_string();
                    if name.starts_with("BAT") {
                        let cand = ent.path().join("charge_control_end_threshold");
                        if cand.exists() {
                            paths.push(cand);
                        }
                    }
                }
            }
            paths.sort();
            if paths.is_empty() {
                return Err("Donanım şarj eşiği arayüzü bulunamadı.".into());
            }
            Ok(SysfsWritePlan::MultiPath {
                paths,
                value: pct.to_string(),
            })
        }
        "backlight" => {
            let (dev, raw_val) = value
                .split_once(':')
                .ok_or_else(|| "Parlaklık biçimi '<aygıt>:<değer>' olmalıdır.".to_string())?;
            if !is_safe_device_name(dev) {
                return Err("Geçersiz parlaklık aygıt adı.".into());
            }
            let target: u64 = raw_val
                .trim()
                .parse()
                .map_err(|_| "Parlaklık değeri sayısal olmalıdır.".to_string())?;
            let base = PathBuf::from("/sys/class/backlight").join(dev);
            let max_b: u64 = fs::read_to_string(base.join("max_brightness"))
                .map_err(|_| "Parlaklık aygıtı okunamadı.".to_string())?
                .trim()
                .parse()
                .map_err(|_| "max_brightness geçersiz.".to_string())?;
            if target < 1 || target > max_b {
                return Err(format!("Parlaklık 1–{max_b} aralığında olmalıdır."));
            }
            Ok(SysfsWritePlan::SinglePath {
                path: base.join("brightness"),
                value: target.to_string(),
            })
        }
        "cpu_governor" => {
            let gov = value.trim();
            if !is_safe_device_name(gov) {
                return Err("Geçersiz CPU governor adı.".into());
            }
            let avail_raw =
                fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_available_governors")
                    .map_err(|_| "CPU governor listesi okunamadı.".to_string())?;
            if !avail_raw.split_whitespace().any(|g| g == gov) {
                return Err(format!("Desteklenmeyen CPU governor: {gov}"));
            }
            let mut paths = Vec::new();
            if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
                for ent in entries.flatten() {
                    let name = ent.file_name().to_string_lossy().to_string();
                    if name.starts_with("cpu") && name[3..].chars().all(|c| c.is_ascii_digit()) {
                        let p = ent.path().join("cpufreq/scaling_governor");
                        if p.exists() {
                            paths.push(p);
                        }
                    }
                }
            }
            paths.sort();
            if paths.is_empty() {
                return Err("Yazılabilir cpufreq arayüzü bulunamadı.".into());
            }
            Ok(SysfsWritePlan::MultiPath {
                paths,
                value: gov.to_string(),
            })
        }
        "platform_profile" => {
            let prof = value.trim();
            if !is_safe_device_name(prof) {
                return Err("Geçersiz platform profili.".into());
            }
            let choices = fs::read_to_string("/sys/firmware/acpi/platform_profile_choices")
                .map_err(|_| "ACPI platform profili desteklenmiyor.".to_string())?;
            if !choices.split_whitespace().any(|c| c == prof) {
                return Err(format!("Desteklenmeyen ACPI profili: {prof}"));
            }
            Ok(SysfsWritePlan::SinglePath {
                path: PathBuf::from("/sys/firmware/acpi/platform_profile"),
                value: prof.to_string(),
            })
        }
        "sysctl_syncookies" => {
            if value != "0" && value != "1" {
                return Err("SYN cookies değeri 0 veya 1 olmalıdır.".into());
            }
            Ok(SysfsWritePlan::SinglePath {
                path: PathBuf::from("/proc/sys/net/ipv4/tcp_syncookies"),
                value: value.to_string(),
            })
        }
        "sysctl_icmp_ignore" => {
            if value != "0" && value != "1" {
                return Err("ICMP engelleme değeri 0 veya 1 olmalıdır.".into());
            }
            Ok(SysfsWritePlan::SinglePath {
                path: PathBuf::from("/proc/sys/net/ipv4/icmp_echo_ignore_all"),
                value: value.to_string(),
            })
        }
        "sysctl_disable_ipv6" => {
            if value != "0" && value != "1" {
                return Err("IPv6 devre dışı değeri 0 veya 1 olmalıdır.".into());
            }
            Ok(SysfsWritePlan::SinglePath {
                path: PathBuf::from("/proc/sys/net/ipv6/conf/all/disable_ipv6"),
                value: value.to_string(),
            })
        }
        _ => Err(format!("İzin verilmeyen çekirdek anahtarı: {key}")),
    }
}

fn write_plan_direct(plan: &SysfsWritePlan) -> Result<(), std::io::Error> {
    let payload = |v: &str| format!("{v}\n");
    match plan {
        SysfsWritePlan::SinglePath { path, value } => {
            fs::write(path, payload(value))
        }
        SysfsWritePlan::MultiPath { paths, value } => {
            let p = payload(value);
            for path in paths {
                fs::write(path, &p)?;
            }
            Ok(())
        }
    }
}

pub fn apply_sysfs_direct(key: &str, value: &str) -> Result<(), String> {
    let plan = validate_sysfs_request(key, value)?;
    write_plan_direct(&plan).map_err(|e| format!("Çekirdek yazma hatası: {e}"))
}

pub fn apply_sysfs_or_pkexec(key: &str, value: &str) -> Result<(), String> {
    let plan = validate_sysfs_request(key, value)?;
    match write_plan_direct(&plan) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            let self_bin = if Path::new("/usr/local/bin/boru-ayar").is_file() {
                PathBuf::from("/usr/local/bin/boru-ayar")
            } else {
                std::env::current_exe().map_err(|e| format!("İkili yol okunamadı: {e}"))?
            };
            let status = Command::new("pkexec")
                .arg(self_bin)
                .arg("--apply-sysfs")
                .arg(key)
                .arg(value)
                .output()
                .map_err(|e| format!("Polkit (pkexec) çalıştırılamadı: {e}"))?;
            if status.status.success() {
                Ok(())
            } else {
                let err_msg = String::from_utf8_lossy(&status.stderr).trim().to_string();
                Err(if err_msg.is_empty() {
                    "Yetkilendirme iptal edildi veya reddedildi.".into()
                } else {
                    err_msg
                })
            }
        }
        Err(err) => Err(format!("Çekirdek yazma hatası: {err}")),
    }
}

pub fn validate_face_config_json(raw: &str) -> Result<String, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("Geçersiz face.json biçimi: {e}"))?;
    let obj = val
        .as_object()
        .ok_or_else(|| "face.json kök nesne olmalıdır.".to_string())?;
    let dev = obj
        .get("device")
        .and_then(|v| v.as_str())
        .unwrap_or("auto");
    if dev != "auto" && !dev.starts_with("/dev/video") {
        return Err("Geçersiz kamera aygıtı.".into());
    }
    if dev.contains("..") {
        return Err("Geçersiz kamera yolu.".into());
    }
    serde_json::to_string_pretty(&val).map_err(|e| e.to_string())
}

pub fn apply_face_config_file(src_path: &Path) -> Result<(), String> {
    let raw = fs::read_to_string(src_path).map_err(|e| format!("Dosya okunamadı: {e}"))?;
    let clean = validate_face_config_json(&raw)?;
    let target = PathBuf::from("/etc/boru-os/face.json");
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Dizin hatası: {e}"))?;
    }
    let tmp = target.with_extension(format!("json.tmp.{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("Geçici dosya hatası: {e}"))?;
        f.write_all(clean.as_bytes()).map_err(|e| e.to_string())?;
        f.write_all(b"\n").map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, &target).map_err(|e| format!("Atomik taşıma hatası: {e}"))?;
    Ok(())
}

pub fn save_face_config_with_elevation(json_str: &str) -> Result<String, String> {
    let clean = validate_face_config_json(json_str)?;
    let target = PathBuf::from("/etc/boru-os/face.json");
    if fs::write(&target, format!("{clean}\n")).is_ok() {
        return Ok("Sistem BörüYüz politikası kaydedildi.".into());
    }

    let tmp_path = std::env::temp_dir().join(format!("boru-face-cfg-{}.json", std::process::id()));
    fs::write(&tmp_path, format!("{clean}\n")).map_err(|e| e.to_string())?;

    let self_bin = if Path::new("/usr/local/bin/boru-ayar").is_file() {
        PathBuf::from("/usr/local/bin/boru-ayar")
    } else {
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("boru-ayar"))
    };
    let out = Command::new("pkexec")
        .arg(self_bin)
        .arg("--apply-face-config")
        .arg(&tmp_path)
        .output();
    let _ = fs::remove_file(&tmp_path);

    if let Ok(o) = out {
        if o.status.success() {
            return Ok("BörüYüz politikası (Polkit) ile kaydedildi.".into());
        }
    }

    // User-level fallback so changes are never silently lost.
    let cfg_dir = crate::config::boru_config_dir();
    let _ = fs::create_dir_all(&cfg_dir);
    let user_face = cfg_dir.join("face.json");
    fs::write(&user_face, format!("{clean}\n"))
        .map_err(|e| format!("Kullanıcı BörüYüz yapılandırması yazılamadı: {e}"))?;
    Ok("Kullanıcı düzeyinde BörüYüz politikası kaydedildi.".into())
}

pub fn run_ota_command(subcmd: &str, elevate: bool) -> Result<String, String> {
    if !matches!(subcmd, "status" | "check" | "snapshot" | "rollback") {
        return Err("Desteklenmeyen boru-ota komutu.".into());
    }
    let bin = if Path::new("/usr/local/bin/boru-ota").is_file() {
        "/usr/local/bin/boru-ota"
    } else {
        "boru-ota"
    };
    let out = if elevate {
        Command::new("pkexec").arg(bin).arg(subcmd).output()
    } else {
        Command::new(bin).arg(subcmd).output()
    }
    .map_err(|e| format!("boru-ota çalıştırılamadı: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(if !stdout.is_empty() { stdout } else { stderr })
    } else {
        Err(if !stderr.is_empty() { stderr } else { stdout })
    }
}
