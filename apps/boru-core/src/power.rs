//! `boru-powerd` & `boru-power` — Sysfs CPU/GPU/Battery (80% charge limit) + ARM/Balanced/Turbo
//! power engine with 0o660 `wheel`-owned UNIX socket (`/run/boru-power/powerd.sock`) and SO_PEERCRED.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::common::{has_help_flag, now_iso, read_trimmed, run_cmd, which, write_json_atomic, SIGUSR1};
use crate::ffi;

pub const DEFAULT_SOCKET_PATH: &str = "/run/boru-power/powerd.sock";
const LEGACY_SOCKET_PATH: &str = "/run/boru-powerd.sock";
const DEFAULT_CONFIG_PATH: &str = "/etc/boru-os/power.conf";
const DEFAULT_RUN_STATE: &str = "/run/boru-power/state.json";
const DEFAULT_VAR_STATE: &str = "/var/lib/boru-power/state.json";

const PROTECTED_SERVICES: &[&str] = &[
    "NetworkManager.service",
    "pipewire.service",
    "pipewire-pulse.service",
    "wireplumber.service",
    "dbus.service",
    "dbus-broker.service",
    "systemd-journald.service",
    "systemd-logind.service",
    "systemd-udevd.service",
    "boru-powerd.service",
];

pub fn daemon_socket_path() -> PathBuf {
    env::var("BORU_POWER_SOCK")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SOCKET_PATH))
}

fn client_socket_candidates() -> Vec<PathBuf> {
    if let Ok(raw) = env::var("BORU_POWER_SOCK") {
        let t = raw.trim();
        if !t.is_empty() {
            return vec![PathBuf::from(t)];
        }
    }
    vec![
        PathBuf::from(DEFAULT_SOCKET_PATH),
        PathBuf::from(LEGACY_SOCKET_PATH),
    ]
}

fn config_path() -> PathBuf {
    env::var("BORU_POWER_CONF")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG_PATH))
}

fn run_state_path() -> PathBuf {
    env::var("BORU_POWER_RUN_STATE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_RUN_STATE))
}

fn var_state_path() -> PathBuf {
    env::var("BORU_POWER_VAR_STATE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_VAR_STATE))
}

pub fn default_config() -> Value {
    json!({
        "version": "2.0",
        "auto_switch": true,
        "battery_charge_limit": 80,
        "default_ac_profile": "balanced",
        "default_battery_profile": "arm",
        "poll_interval_seconds": 2.0,
        "arm": {
            "target_watts": 7.5,
            "min_online_physical_cores": 2,
            "max_online_physical_cores": 2,
            "park_smt": true,
            "governor": "powersave",
            "epp": "power",
            "boost": false,
            "platform_profile": "low-power",
            "pcie_aspm": "powersupersave",
            "nvidia_rtd3": "auto",
            "throttle_services": [
                "waydroid-container.service",
                "gamemoded.service",
                "cups.service",
                "avahi-daemon.service"
            ],
            "ryzenadj": {
                "stapm_limit": 8000,
                "fast_limit": 10000,
                "slow_limit": 8000,
                "power_saving": true
            }
        },
        "balanced": {
            "governor": "schedutil",
            "epp": "balance_performance",
            "boost": true,
            "platform_profile": "balanced",
            "pcie_aspm": "default",
            "nvidia_rtd3": "auto",
            "ryzenadj": {
                "stapm_limit": 25000,
                "fast_limit": 30000,
                "slow_limit": 25000
            }
        },
        "turbo": {
            "require_ac": true,
            "governor": "performance",
            "epp": "performance",
            "boost": true,
            "platform_profile": "performance",
            "pcie_aspm": "performance",
            "nvidia_rtd3": "on",
            "ryzenadj": {
                "stapm_limit": 54000,
                "fast_limit": 65000,
                "slow_limit": 54000,
                "tctl_temp": 90,
                "max_performance": true,
                "safe_co_offset": 10
            }
        }
    })
}

pub fn load_config(path: &Path) -> Result<Value, String> {
    let mut cfg = default_config();
    if path.exists() {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Yapılandırma okunamadı ({}): {e}", path.display()))?;
        let loaded: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Geçersiz JSON ({}): {e}", path.display()))?;
        let Some(loaded_obj) = loaded.as_object() else {
            return Err(format!("Geçersiz yapılandırma biçimi: {}", path.display()));
        };
        if let Some(cfg_obj) = cfg.as_object_mut() {
            for (k, v) in loaded_obj {
                match (cfg_obj.get_mut(k), v) {
                    (Some(Value::Object(dst)), Value::Object(src)) => {
                        for (sk, sv) in src {
                            dst.insert(sk.clone(), sv.clone());
                        }
                    }
                    _ => {
                        cfg_obj.insert(k.clone(), v.clone());
                    }
                }
            }
        }
    }
    for req in ["arm", "balanced", "turbo"] {
        if !cfg.get(req).map(Value::is_object).unwrap_or(false) {
            return Err(format!("Eksik profil bölümü: {req}"));
        }
    }
    Ok(cfg)
}

fn read_int(path: &Path) -> Option<i64> {
    read_trimmed(path)?.parse::<i64>().ok()
}

fn write_sysfs(path: &Path, val: &str) -> bool {
    if !path.exists() {
        return false;
    }
    fs::write(path, format!("{val}\n")).is_ok()
}

fn list_all_cpus() -> Vec<u32> {
    let Ok(rd) = fs::read_dir("/sys/devices/system/cpu") else {
        return Vec::new();
    };
    let mut cpus = Vec::new();
    for entry in rd.filter_map(Result::ok) {
        let name = entry.file_name();
        if let Some(s) = name.to_str().and_then(|n| n.strip_prefix("cpu")) {
            if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(id) = s.parse::<u32>() {
                    cpus.push(id);
                }
            }
        }
    }
    cpus.sort_unstable();
    cpus
}

pub fn read_cpu_temp() -> Option<f64> {
    let preferred = ["k10temp", "zenpower", "coretemp", "acpitz", "x86_pkg_temp"];
    let mut cands: Vec<(usize, f64)> = Vec::new();
    if let Ok(rd) = fs::read_dir("/sys/class/hwmon") {
        let mut dirs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        dirs.sort();
        for hw in dirs {
            let name = read_trimmed(&hw.join("name"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let prio = preferred
                .iter()
                .position(|&p| p == name)
                .unwrap_or(preferred.len() + 1);
            if let Ok(files) = fs::read_dir(&hw) {
                let mut tfiles: Vec<PathBuf> = files
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| n.starts_with("temp") && n.ends_with("_input"))
                            .unwrap_or(false)
                    })
                    .collect();
                tfiles.sort();
                for tf in tfiles {
                    if let Some(raw) = read_int(&tf) {
                        if raw > 0 && raw < 150_000 {
                            cands.push((prio, (raw as f64 / 100.0).round() / 10.0));
                            break;
                        }
                    }
                }
            }
        }
    }
    if !cands.is_empty() {
        cands.sort_by_key(|c| c.0);
        return Some(cands[0].1);
    }
    if let Ok(rd) = fs::read_dir("/sys/class/thermal") {
        let mut dirs: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("thermal_zone"))
                    .unwrap_or(false)
            })
            .collect();
        dirs.sort();
        for tz in dirs {
            let ttype = read_trimmed(&tz.join("type"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if let Some(raw) = read_int(&tz.join("temp")) {
                if raw > 0
                    && raw < 150_000
                    && ["x86_pkg", "k10temp", "cpu", "soc", "acpitz"]
                        .iter()
                        .any(|k| ttype.contains(k))
                {
                    return Some((raw as f64 / 100.0).round() / 10.0);
                }
            }
        }
    }
    None
}

pub fn parse_cpu_info() -> Value {
    let mut vendor = "unknown".to_string();
    let mut model = "unknown".to_string();
    if let Ok(cpuinfo) = fs::read_to_string("/proc/cpuinfo") {
        for line in cpuinfo.lines() {
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let k = k.trim();
            let v = v.trim();
            if k == "vendor_id" && vendor == "unknown" {
                vendor = v.to_string();
            } else if k == "model name" && model == "unknown" {
                model = v.to_string();
            }
            if vendor != "unknown" && model != "unknown" {
                break;
            }
        }
    }

    let all_cpus = list_all_cpus();
    let total_cores = all_cpus.len();
    let mut online_cpus = Vec::new();
    let mut parked_cpus = Vec::new();
    for cid in all_cpus {
        let online_file = PathBuf::from(format!("/sys/devices/system/cpu/cpu{cid}/online"));
        if cid == 0 || !online_file.exists() || read_int(&online_file) != Some(0) {
            online_cpus.push(cid);
        } else {
            parked_cpus.push(cid);
        }
    }

    let governor = read_trimmed(Path::new(
        "/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor",
    ));
    let epp = read_trimmed(Path::new(
        "/sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference",
    ));
    let boost_enabled = read_int(Path::new("/sys/devices/system/cpu/cpufreq/boost"))
        .map(|v| v == 1)
        .or_else(|| {
            read_int(Path::new("/sys/devices/system/cpu/intel_pstate/no_turbo")).map(|v| v == 0)
        })
        .or_else(|| {
            read_int(Path::new("/sys/devices/system/cpu/amd_pstate/cpb_boost")).map(|v| v == 1)
        });
    let freq_mhz = read_int(Path::new(
        "/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
    ))
    .map(|khz| (khz as f64 / 100.0).round() / 10.0);

    json!({
        "vendor": vendor,
        "model": model,
        "online_cores": online_cpus.len(),
        "total_cores": total_cores,
        "online_cpus": online_cpus,
        "parked_cpus": parked_cpus,
        "governor": governor,
        "epp": epp,
        "boost_enabled": boost_enabled,
        "freq_mhz": freq_mhz,
        "temp_c": read_cpu_temp(),
    })
}

fn sample_rapl_watts() -> Option<f64> {
    let rd = fs::read_dir("/sys/class/powercap").ok()?;
    let mut energy_files: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("intel-rapl:"))
                .unwrap_or(false)
        })
        .map(|p| p.join("energy_uj"))
        .filter(|p| p.is_file())
        .collect();
    energy_files.sort();
    if energy_files.is_empty() {
        return None;
    }
    let t0 = Instant::now();
    let mut vals0: Vec<(PathBuf, i64)> = Vec::new();
    for ef in energy_files {
        if let Some(v) = read_int(&ef) {
            vals0.push((ef, v));
        }
    }
    if vals0.is_empty() {
        return None;
    }
    thread::sleep(Duration::from_millis(120));
    let dt = t0.elapsed().as_secs_f64().max(0.01);
    let mut total_w = 0.0;
    let mut valid = false;
    for (ef, v0) in vals0 {
        if let Some(v1) = read_int(&ef) {
            if v1 >= v0 {
                total_w += ((v1 - v0) as f64 / 1_000_000.0) / dt;
                valid = true;
            }
        }
    }
    valid.then(|| (total_w * 100.0).round() / 100.0)
}

fn read_hwmon_watts() -> Option<f64> {
    let rd = fs::read_dir("/sys/class/hwmon").ok()?;
    let mut dirs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    dirs.sort();
    for suffix in ["_average", "_input"] {
        let mut total = 0.0;
        let mut found = false;
        for hw in &dirs {
            if let Ok(files) = fs::read_dir(hw) {
                for f in files.filter_map(Result::ok).map(|e| e.path()) {
                    let match_name = f
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("power") && n.ends_with(suffix))
                        .unwrap_or(false);
                    if match_name {
                        if let Some(raw) = read_int(&f) {
                            if raw > 0 {
                                total += raw as f64 / 1_000_000.0;
                                found = true;
                            }
                        }
                    }
                }
            }
        }
        if found {
            return Some((total * 100.0).round() / 100.0);
        }
    }
    None
}

pub fn detect_power_supply() -> Value {
    let ps_root = Path::new("/sys/class/power_supply");
    let mut ac_states = Vec::new();
    let mut bat_percents = Vec::new();
    let mut bat_statuses = Vec::new();
    let mut bat_watts = Vec::new();
    let mut charge_limits = Vec::new();

    if let Ok(rd) = fs::read_dir(ps_root) {
        let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for entry in entries {
            let ptype = read_trimmed(&entry.join("type"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if ptype == "mains" {
                if let Some(on) = read_int(&entry.join("online")) {
                    ac_states.push(on == 1);
                }
            } else if ptype == "battery" {
                if let Some(cap) = read_int(&entry.join("capacity")) {
                    bat_percents.push(cap as f64);
                }
                if let Some(st) = read_trimmed(&entry.join("status")) {
                    if !st.is_empty() {
                        bat_statuses.push(st);
                    }
                }
                if let Some(lim) = read_int(&entry.join("charge_control_end_threshold")) {
                    charge_limits.push(lim);
                }
                if let Some(p_now) = read_int(&entry.join("power_now")) {
                    if p_now > 0 {
                        bat_watts.push((p_now as f64 / 10_000.0).round() / 100.0);
                        continue;
                    }
                }
                if let (Some(c_now), Some(v_now)) = (
                    read_int(&entry.join("current_now")),
                    read_int(&entry.join("voltage_now")),
                ) {
                    if c_now > 0 && v_now > 0 {
                        let w = (c_now as f64 * v_now as f64) / 1_000_000_000_000.0;
                        bat_watts.push((w * 100.0).round() / 100.0);
                    }
                }
            }
        }
    }

    let has_battery = !bat_percents.is_empty() || !bat_statuses.is_empty();
    let ac_online = if ac_states.is_empty() {
        true
    } else {
        ac_states.iter().any(|&a| a)
    };
    let battery_percent = if bat_percents.is_empty() {
        None
    } else {
        let avg = bat_percents.iter().sum::<f64>() / bat_percents.len() as f64;
        Some((avg * 10.0).round() / 10.0)
    };
    let battery_status = bat_statuses.into_iter().next();
    let charge_limit = charge_limits.into_iter().next();

    let (watts, source) = if !bat_watts.is_empty() && !ac_online {
        let sum = bat_watts.iter().sum::<f64>();
        (Some((sum * 100.0).round() / 100.0), "battery_sysfs")
    } else if let Some(rw) = sample_rapl_watts() {
        (Some(rw), "intel_rapl")
    } else if !bat_watts.is_empty() {
        let sum = bat_watts.iter().sum::<f64>();
        (Some((sum * 100.0).round() / 100.0), "battery_sysfs")
    } else if let Some(hw) = read_hwmon_watts() {
        (Some(hw), "hwmon")
    } else {
        (None, "unavailable")
    };

    json!({
        "watts": watts,
        "source": source,
        "ac_online": ac_online,
        "has_battery": has_battery,
        "battery_percent": battery_percent,
        "battery_status": battery_status,
        "charge_limit_percent": charge_limit,
    })
}

pub fn discover_gpus(allow_nvidia_smi: bool) -> Value {
    let mut gpus: Vec<Value> = Vec::new();
    let mut nvidia_present = false;
    let mut nvidia_active = false;

    if let Ok(rd) = fs::read_dir("/sys/bus/pci/devices") {
        let mut devs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        devs.sort();
        for dev in devs {
            let cls = read_trimmed(&dev.join("class"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !cls.starts_with("0x03") {
                continue;
            }
            let vendor = read_trimmed(&dev.join("vendor"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let pci_slot = dev
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let runtime_status = read_trimmed(&dev.join("power/runtime_status"));
            let power_control = read_trimmed(&dev.join("power/control"));

            let vendor_name = match vendor.as_str() {
                "0x10de" => {
                    nvidia_present = true;
                    if runtime_status.as_deref() != Some("suspended") {
                        nvidia_active = true;
                    }
                    "nvidia"
                }
                "0x1002" => "amd",
                "0x8086" => "intel",
                _ => "unknown",
            };

            let mut temp_c: Option<f64> = None;
            if let Ok(hw_rd) = fs::read_dir(dev.join("hwmon")) {
                for hw in hw_rd.filter_map(Result::ok).map(|e| e.path()) {
                    if let Ok(tf_rd) = fs::read_dir(&hw) {
                        for tf in tf_rd.filter_map(Result::ok).map(|e| e.path()) {
                            let is_t = tf
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(|n| n.starts_with("temp") && n.ends_with("_input"))
                                .unwrap_or(false);
                            if is_t {
                                if let Some(raw) = read_int(&tf) {
                                    if raw > 0 && raw < 150_000 {
                                        temp_c = Some((raw as f64 / 100.0).round() / 10.0);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    if temp_c.is_some() {
                        break;
                    }
                }
            }

            gpus.push(json!({
                "pci": pci_slot,
                "vendor": vendor_name,
                "name": Value::Null,
                "runtime_status": runtime_status,
                "power_control": power_control,
                "temp_c": temp_c,
                "power_watts": Value::Null,
            }));
        }
    }

    // Never invoke nvidia-smi when NVIDIA dGPU is D3cold-suspended.
    if allow_nvidia_smi && nvidia_present && nvidia_active && which("nvidia-smi").is_some() {
        let (rc, out, _) = run_cmd(
            "nvidia-smi",
            &[
                "--query-gpu=pci.bus_id,name,temperature.gpu,power.draw",
                "--format=csv,noheader,nounits",
            ],
            None,
            Duration::from_secs(2),
        );
        if rc == 0 && !out.trim().is_empty() {
            let mut nv_indices: Vec<usize> = gpus
                .iter()
                .enumerate()
                .filter(|(_, g)| g.get("vendor").and_then(Value::as_str) == Some("nvidia"))
                .map(|(i, _)| i)
                .collect();
            for (row_idx, line) in out.lines().filter(|l| !l.trim().is_empty()).enumerate() {
                let parts: Vec<&str> = line.split(',').map(str::trim).collect();
                if parts.len() < 4 || row_idx >= nv_indices.len() {
                    continue;
                }
                let gi = nv_indices.swap_remove(0);
                if let Some(obj) = gpus[gi].as_object_mut() {
                    obj.insert("name".into(), Value::String(parts[1].to_string()));
                    if let Ok(t) = parts[2].parse::<f64>() {
                        obj.insert("temp_c".into(), json!(t));
                    }
                    if let Ok(w) = parts[3].parse::<f64>() {
                        obj.insert("power_watts".into(), json!((w * 100.0).round() / 100.0));
                    }
                }
            }
        }
    }

    json!({
        "nvidia_present": nvidia_present,
        "gpus": gpus,
    })
}

pub fn collect_status(state: &Value, daemon_running: bool) -> Value {
    let profile = state
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or("balanced");
    let auto_switch = state
        .get("auto_switch")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let throttled = state
        .get("throttled_services")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let last_applied = state.get("last_applied").cloned().unwrap_or(Value::Null);
    let notes = state.get("notes").cloned().unwrap_or_else(|| json!([]));

    let cpu = parse_cpu_info();
    let power = detect_power_supply();
    let gpu = discover_gpus(profile != "arm");

    json!({
        "schema_version": "1.0",
        "profile": profile,
        "auto_switch": auto_switch,
        "daemon_running": daemon_running,
        "power": power,
        "cpu": cpu,
        "gpu": gpu,
        "platform": {
            "acpi_profile": read_trimmed(Path::new("/sys/firmware/acpi/platform_profile")),
            "pcie_aspm": read_trimmed(Path::new("/sys/module/pcie_aspm/parameters/policy")),
        },
        "tools": {
            "ryzenadj": which("ryzenadj").is_some(),
            "nvidia_smi": which("nvidia-smi").is_some(),
            "native_rust": true,
        },
        "throttled_services": throttled,
        "last_applied": last_applied,
        "notes": notes,
    })
}

pub fn apply_battery_charge_limit(limit_percent: u8) -> usize {
    let clamped = limit_percent.clamp(50, 100);
    let mut updated = 0usize;
    let ps_root = Path::new("/sys/class/power_supply");
    if let Ok(rd) = fs::read_dir(ps_root) {
        for entry in rd.filter_map(Result::ok).map(|e| e.path()) {
            let name = entry
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.starts_with("BAT") {
                let th = entry.join("charge_control_end_threshold");
                if write_sysfs(&th, &clamped.to_string()) {
                    updated += 1;
                }
            }
        }
    }
    updated
}

fn select_arm_online_cpus(max_phys: usize, min_phys: usize, park_smt: bool) -> Vec<u32> {
    let all_cpus = list_all_cpus();
    if all_cpus.is_empty() {
        return vec![0];
    }
    let target_phys = max_phys.max(min_phys).max(1);
    let mut groups: BTreeMap<(String, String), Vec<u32>> = BTreeMap::new();
    for cid in all_cpus {
        let pkg = read_trimmed(&PathBuf::from(format!(
            "/sys/devices/system/cpu/cpu{cid}/topology/physical_package_id"
        )))
        .unwrap_or_else(|| "0".to_string());
        let core = read_trimmed(&PathBuf::from(format!(
            "/sys/devices/system/cpu/cpu{cid}/topology/core_id"
        )))
        .unwrap_or_else(|| cid.to_string());
        groups.entry((pkg, core)).or_default().push(cid);
    }
    let mut sorted_groups: Vec<Vec<u32>> = groups.into_values().collect();
    sorted_groups.sort_by_key(|v| *v.iter().min().unwrap_or(&0));

    let mut chosen = Vec::new();
    for mut threads in sorted_groups {
        if chosen.len() >= target_phys {
            break;
        }
        threads.sort_unstable();
        if park_smt {
            chosen.push(threads[0]);
        } else {
            chosen.extend(threads);
        }
    }
    if !chosen.contains(&0) {
        chosen.insert(0, 0);
    }
    chosen.sort_unstable();
    chosen.dedup();
    chosen
}

fn apply_cpu_online(keep_online: Option<&[u32]>, bring_all_online: bool) {
    for cid in list_all_cpus() {
        if cid == 0 {
            continue;
        }
        let f = PathBuf::from(format!("/sys/devices/system/cpu/cpu{cid}/online"));
        if !f.exists() {
            continue;
        }
        let enable = bring_all_online || keep_online.map(|k| k.contains(&cid)).unwrap_or(false);
        write_sysfs(&f, if enable { "1" } else { "0" });
    }
}

fn apply_governor_and_epp(preferred_gov: &str, epp: &str) {
    for cid in list_all_cpus() {
        let cpufreq = PathBuf::from(format!("/sys/devices/system/cpu/cpu{cid}/cpufreq"));
        let gov_path = cpufreq.join("scaling_governor");
        if gov_path.exists() {
            let avail_txt =
                read_trimmed(&cpufreq.join("scaling_available_governors")).unwrap_or_default();
            let avail: Vec<&str> = avail_txt.split_whitespace().collect();
            let mut chosen = preferred_gov;
            if !avail.is_empty() && !avail.contains(&chosen) {
                for fb in ["schedutil", "ondemand", "powersave", "performance"] {
                    if avail.contains(&fb) {
                        chosen = fb;
                        break;
                    }
                }
            }
            write_sysfs(&gov_path, chosen);
        }
        let epp_path = cpufreq.join("energy_performance_preference");
        write_sysfs(&epp_path, epp);
    }
}

fn apply_boost(enabled: bool) {
    write_sysfs(
        Path::new("/sys/devices/system/cpu/cpufreq/boost"),
        if enabled { "1" } else { "0" },
    );
    write_sysfs(
        Path::new("/sys/devices/system/cpu/intel_pstate/no_turbo"),
        if enabled { "0" } else { "1" },
    );
    write_sysfs(
        Path::new("/sys/devices/system/cpu/amd_pstate/cpb_boost"),
        if enabled { "1" } else { "0" },
    );
}

fn apply_platform_profile(preferred: &str) {
    let choices =
        read_trimmed(Path::new("/sys/firmware/acpi/platform_profile_choices")).unwrap_or_default();
    if choices.split_whitespace().any(|c| c == preferred) {
        write_sysfs(Path::new("/sys/firmware/acpi/platform_profile"), preferred);
    }
}

fn apply_pcie_aspm(policy: &str) {
    write_sysfs(
        Path::new("/sys/module/pcie_aspm/parameters/policy"),
        policy,
    );
}

fn apply_nvidia_power_control(control: &str) -> Vec<String> {
    let mut touched = Vec::new();
    if let Ok(rd) = fs::read_dir("/sys/bus/pci/devices") {
        let mut devs: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        devs.sort();
        for dev in devs {
            let cls = read_trimmed(&dev.join("class"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let vendor = read_trimmed(&dev.join("vendor"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if cls.starts_with("0x03")
                && vendor == "0x10de"
                && write_sysfs(&dev.join("power/control"), control)
            {
                if let Some(name) = dev.file_name().and_then(|n| n.to_str()) {
                    touched.push(name.to_string());
                }
            }
        }
    }
    touched
}

fn apply_ryzenadj(settings: &Value, notes: &mut Vec<String>) {
    if which("ryzenadj").is_none() {
        return;
    }
    let cpu = parse_cpu_info();
    let vendor = cpu.get("vendor").and_then(Value::as_str).unwrap_or("");
    if !vendor.contains("AMD") {
        return;
    }
    let Some(obj) = settings.as_object() else {
        return;
    };
    let mut args = Vec::new();
    if let Some(v) = obj.get("stapm_limit").and_then(Value::as_i64) {
        args.push(format!("--stapm-limit={v}"));
    }
    if let Some(v) = obj.get("fast_limit").and_then(Value::as_i64) {
        args.push(format!("--fast-limit={v}"));
    }
    if let Some(v) = obj.get("slow_limit").and_then(Value::as_i64) {
        args.push(format!("--slow-limit={v}"));
    }
    if let Some(v) = obj.get("tctl_temp").and_then(Value::as_i64) {
        args.push(format!("--tctl-temp={v}"));
    }
    if obj
        .get("power_saving")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        args.push("--power-saving".to_string());
    }
    if obj
        .get("max_performance")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        args.push("--max-performance".to_string());
    }
    if !args.is_empty() {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let (rc, _, err) = run_cmd("ryzenadj", &refs, None, Duration::from_secs(4));
        if rc != 0 {
            notes.push(format!(
                "ryzenadj profil uyarısı: {}",
                if err.trim().is_empty() {
                    "uygulanamadı"
                } else {
                    err.trim()
                }
            ));
        }
    }
    if let Some(co) = obj.get("safe_co_offset").and_then(Value::as_i64) {
        if co > 0 {
            let co_val = format!("0x{:x}", 0x10_0000i64 - co.min(25));
            let flag = format!("--set-coall={co_val}");
            let (rc, _, err) = run_cmd("ryzenadj", &[&flag], None, Duration::from_secs(4));
            if rc != 0 {
                notes.push(format!(
                    "ryzenadj CO ayarı atlandı: {}",
                    if err.trim().is_empty() {
                        "desteklenmiyor"
                    } else {
                        err.trim()
                    }
                ));
            }
        }
    }
}

fn manage_services(throttle: bool, service_list: &[String], prev: &[String]) -> Vec<String> {
    if which("systemctl").is_none() {
        return prev.to_vec();
    }
    if throttle {
        let mut stopped = prev.to_vec();
        for svc in service_list {
            if PROTECTED_SERVICES.contains(&svc.as_str()) {
                continue;
            }
            let (rc, out, _) = run_cmd("systemctl", &["is-active", svc], None, Duration::from_secs(3));
            if rc == 0 && out.trim() == "active" {
                let (rc_s, _, _) = run_cmd("systemctl", &["stop", svc], None, Duration::from_secs(5));
                if rc_s == 0 && !stopped.contains(svc) {
                    stopped.push(svc.clone());
                }
            }
        }
        return stopped;
    }

    let mut remaining = Vec::new();
    for svc in prev {
        if PROTECTED_SERVICES.contains(&svc.as_str()) {
            continue;
        }
        let (rc, _, _) = run_cmd("systemctl", &["start", svc], None, Duration::from_secs(5));
        if rc != 0 {
            remaining.push(svc.clone());
        }
    }
    remaining
}

pub fn apply_profile(profile_raw: &str, cfg: &Value, state: &Value) -> (bool, String, Value) {
    let profile = profile_raw.trim().to_ascii_lowercase();
    if !matches!(profile.as_str(), "arm" | "balanced" | "turbo") {
        return (
            false,
            format!("Geçersiz güç profili: {profile} (arm, balanced veya turbo olmalı)"),
            state.clone(),
        );
    }

    let power = detect_power_supply();
    let ac_online = power
        .get("ac_online")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut notes: Vec<String> = Vec::new();

    if profile == "turbo" {
        let require_ac = cfg
            .pointer("/turbo/require_ac")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if require_ac && !ac_online {
            return (
                false,
                "Börü Turbo Modu yalnızca AC adaptör bağlıyken etkinleştirilebilir; pil modunda reddedildi."
                    .to_string(),
                state.clone(),
            );
        }
    }

    let bat_limit = cfg
        .get("battery_charge_limit")
        .and_then(Value::as_u64)
        .unwrap_or(80) as u8;
    let _ = apply_battery_charge_limit(bat_limit);

    let prev_throttled: Vec<String> = state
        .get("throttled_services")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();

    let throttled = match profile.as_str() {
        "arm" => {
            let ac = cfg.get("arm").cloned().unwrap_or(Value::Null);
            apply_nvidia_power_control(
                ac.get("nvidia_rtd3").and_then(Value::as_str).unwrap_or("auto"),
            );
            apply_pcie_aspm(
                ac.get("pcie_aspm")
                    .and_then(Value::as_str)
                    .unwrap_or("powersupersave"),
            );
            apply_boost(ac.get("boost").and_then(Value::as_bool).unwrap_or(false));
            apply_governor_and_epp(
                ac.get("governor")
                    .and_then(Value::as_str)
                    .unwrap_or("powersave"),
                ac.get("epp").and_then(Value::as_str).unwrap_or("power"),
            );
            let max_p = ac
                .get("max_online_physical_cores")
                .and_then(Value::as_u64)
                .unwrap_or(2) as usize;
            let min_p = ac
                .get("min_online_physical_cores")
                .and_then(Value::as_u64)
                .unwrap_or(2) as usize;
            let park_smt = ac.get("park_smt").and_then(Value::as_bool).unwrap_or(true);
            let keep = select_arm_online_cpus(max_p, min_p, park_smt);
            apply_cpu_online(Some(&keep), false);
            apply_platform_profile(
                ac.get("platform_profile")
                    .and_then(Value::as_str)
                    .unwrap_or("low-power"),
            );
            let svcs: Vec<String> = ac
                .get("throttle_services")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let t = manage_services(true, &svcs, &prev_throttled);
            if let Some(rz) = ac.get("ryzenadj") {
                apply_ryzenadj(rz, &mut notes);
            }
            t
        }
        "balanced" => {
            let bc = cfg.get("balanced").cloned().unwrap_or(Value::Null);
            apply_cpu_online(None, true);
            apply_nvidia_power_control(
                bc.get("nvidia_rtd3").and_then(Value::as_str).unwrap_or("auto"),
            );
            apply_pcie_aspm(
                bc.get("pcie_aspm")
                    .and_then(Value::as_str)
                    .unwrap_or("default"),
            );
            apply_boost(bc.get("boost").and_then(Value::as_bool).unwrap_or(true));
            apply_governor_and_epp(
                bc.get("governor")
                    .and_then(Value::as_str)
                    .unwrap_or("schedutil"),
                bc.get("epp")
                    .and_then(Value::as_str)
                    .unwrap_or("balance_performance"),
            );
            apply_platform_profile(
                bc.get("platform_profile")
                    .and_then(Value::as_str)
                    .unwrap_or("balanced"),
            );
            let t = manage_services(false, &[], &prev_throttled);
            if let Some(rz) = bc.get("ryzenadj") {
                apply_ryzenadj(rz, &mut notes);
            }
            t
        }
        _ => {
            let tc = cfg.get("turbo").cloned().unwrap_or(Value::Null);
            apply_cpu_online(None, true);
            let nv_touched = apply_nvidia_power_control(
                tc.get("nvidia_rtd3").and_then(Value::as_str).unwrap_or("on"),
            );
            apply_pcie_aspm(
                tc.get("pcie_aspm")
                    .and_then(Value::as_str)
                    .unwrap_or("performance"),
            );
            apply_boost(tc.get("boost").and_then(Value::as_bool).unwrap_or(true));
            apply_governor_and_epp(
                tc.get("governor")
                    .and_then(Value::as_str)
                    .unwrap_or("performance"),
                tc.get("epp")
                    .and_then(Value::as_str)
                    .unwrap_or("performance"),
            );
            apply_platform_profile(
                tc.get("platform_profile")
                    .and_then(Value::as_str)
                    .unwrap_or("performance"),
            );
            let t = manage_services(false, &[], &prev_throttled);
            if let Some(rz) = tc.get("ryzenadj") {
                apply_ryzenadj(rz, &mut notes);
            }
            if !nv_touched.is_empty() && which("nvidia-smi").is_some() {
                let _ = run_cmd("nvidia-smi", &["-pm", "1"], None, Duration::from_secs(3));
                let (rc_lim, lim_out, _) = run_cmd(
                    "nvidia-smi",
                    &["--query-gpu=power.max_limit", "--format=csv,noheader,nounits"],
                    None,
                    Duration::from_secs(3),
                );
                if rc_lim == 0 {
                    if let Some(first) = lim_out.lines().next() {
                        if let Ok(val) = first.trim().parse::<f64>() {
                            let max_w = val as i64;
                            if max_w > 0 {
                                let w_s = max_w.to_string();
                                let _ = run_cmd(
                                    "nvidia-smi",
                                    &["-pl", &w_s],
                                    None,
                                    Duration::from_secs(3),
                                );
                            }
                        }
                    }
                }
            }
            t
        }
    };

    let mut new_state = state.as_object().cloned().unwrap_or_default();
    new_state.insert("profile".into(), Value::String(profile.clone()));
    new_state.insert("throttled_services".into(), json!(throttled));
    new_state.insert("last_applied".into(), Value::String(now_iso()));
    new_state.insert("notes".into(), json!(notes));
    (
        true,
        format!("Güç profili '{profile}' uygulandı."),
        Value::Object(new_state),
    )
}

pub fn load_saved_state(cfg: &Value) -> Value {
    for cand in [run_state_path(), var_state_path()] {
        if cand.is_file() {
            if let Ok(raw) = fs::read_to_string(&cand) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    if val.is_object() {
                        return val;
                    }
                }
            }
        }
    }
    let power = detect_power_supply();
    let ac_online = power
        .get("ac_online")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let init = if ac_online {
        cfg.get("default_ac_profile")
            .and_then(Value::as_str)
            .unwrap_or("balanced")
    } else {
        cfg.get("default_battery_profile")
            .and_then(Value::as_str)
            .unwrap_or("arm")
    };
    json!({
        "profile": init,
        "auto_switch": cfg.get("auto_switch").and_then(Value::as_bool).unwrap_or(true),
        "throttled_services": [],
        "last_applied": Value::Null,
        "notes": [],
    })
}

pub fn save_state(state: &Value) {
    for target in [run_state_path(), var_state_path()] {
        let _ = write_json_atomic(&target, state);
    }
}

fn handle_daemon_request(
    req: &Value,
    authorized: bool,
    cfg: &Value,
    state_lock: &Mutex<Value>,
    wake_flag: &AtomicBool,
) -> Value {
    let action = req
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    if action == "status" {
        let guard = state_lock.lock().unwrap_or_else(|e| e.into_inner());
        let st = collect_status(&guard, true);
        return json!({"ok": true, "status": st});
    }
    if action == "notify_ac" {
        wake_flag.store(true, Ordering::SeqCst);
        return json!({"ok": true, "message": "AC kontrolü tetiklendi."});
    }
    if !authorized {
        return json!({
            "ok": false,
            "code": 1,
            "error": "Yetkisiz istek: root veya wheel grubu gerekir."
        });
    }
    if action == "set" {
        let profile = req
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let mut guard = state_lock.lock().unwrap_or_else(|e| e.into_inner());
        let (ok, msg, new_state) = apply_profile(&profile, cfg, &guard);
        if ok {
            *guard = new_state;
            save_state(&guard);
            return json!({"ok": true, "message": msg, "profile": profile});
        }
        return json!({"ok": false, "code": 3, "error": msg});
    }
    if action == "auto" {
        let enabled = req.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let mut guard = state_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = guard.as_object_mut() {
            m.insert("auto_switch".into(), Value::Bool(enabled));
        }
        save_state(&guard);
        let msg = format!(
            "Otomatik AC/Pil geçişi {}.",
            if enabled { "açıldı" } else { "kapatıldı" }
        );
        return json!({"ok": true, "auto_switch": enabled, "message": msg});
    }
    if action == "battery_limit" {
        let pct = req
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(80)
            .clamp(50, 100) as u8;
        let touched = apply_battery_charge_limit(pct);
        return json!({
            "ok": true,
            "limit": pct,
            "batteries_updated": touched,
            "message": format!("Batarya şarj sınırı %{pct} olarak ayarlandı ({touched} batarya).")
        });
    }

    json!({"ok": false, "code": 2, "error": format!("Bilinmeyen işlem: {action}")})
}

/// Bind daemon Unix socket with strict `0o660` permissions and `wheel` group ownership.
pub fn bind_powerd_socket(sock_path: &Path) -> Result<UnixListener, String> {
    if let Some(parent) = sock_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Soket dizini oluşturulamadı ({}): {e}", parent.display()))?;
    }
    if sock_path.exists() {
        let _ = fs::remove_file(sock_path);
    }
    let listener = UnixListener::bind(sock_path)
        .map_err(|e| format!("Soket bağlanamadı ({}): {e}", sock_path.display()))?;
    if !ffi::setup_wheel_socket(sock_path) {
        return Err(format!(
            "Soket izinleri 0660/wheel olarak ayarlanamadı: {}",
            sock_path.display()
        ));
    }
    Ok(listener)
}

fn send_socket_request(payload: &Value, timeout: Duration) -> Option<Value> {
    for sp in client_socket_candidates() {
        if !sp.exists() {
            continue;
        }
        let Ok(mut stream) = UnixStream::connect(&sp) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let line = format!("{}\n", serde_json::to_string(payload).ok()?);
        if stream.write_all(line.as_bytes()).is_err() {
            continue;
        }
        let mut reader = BufReader::new(stream);
        let mut resp_line = String::new();
        if reader.read_line(&mut resp_line).is_ok() && !resp_line.trim().is_empty() {
            if let Ok(v) = serde_json::from_str::<Value>(resp_line.trim()) {
                return Some(v);
            }
        }
    }
    None
}

pub fn run_powerd_self_check() -> i32 {
    let cfg = default_config();
    let st = load_saved_state(&cfg);
    let status = collect_status(&st, false);
    if status.get("profile").is_none()
        || status.get("cpu").is_none()
        || status.get("power").is_none()
    {
        eprintln!("[boru-powerd] Durum şeması eksik");
        return 1;
    }
    // Verify 0o660 socket permission enforcement in temp dir
    let tmp_dir = env::temp_dir().join(format!("boru-powerd-chk-{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);
    let sock_p = tmp_dir.join("powerd.sock");
    if let Ok(listener) = bind_powerd_socket(&sock_p) {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&sock_p)
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or(0);
        drop(listener);
        let _ = fs::remove_dir_all(&tmp_dir);
        if mode != 0o660 {
            eprintln!("[boru-powerd] Soket izni 0660 değil: 0o{mode:o}");
            return 1;
        }
    } else {
        let _ = fs::remove_dir_all(&tmp_dir);
        return 1;
    }
    println!("[boru-powerd] self-check OK");
    0
}

fn print_powerd_help() {
    println!(
        "Kullanım: boru-powerd [seçenekler]

Börü OS Güç, Termal ve Performans Daemon Motoru (0660 wheel UNIX soket + SO_PEERCRED)

Seçenekler:
  --foreground          Daemon'ı ön planda çalıştır
  --once                Başlangıç profilini tek sefer uygula ve çık
  --check-config        Yapılandırma dosyasını doğrula ve çık
  --status-json         Mevcut telemetri durumunu JSON olarak bas
  --config <yol>        power.conf dosya yolu (varsayılan: /etc/boru-os/power.conf)
  --check               Öz-denetim (soket 0660 + telemetri şeması)
  -h, --help            Bu yardım metnini göster"
    );
}

pub fn run_daemon(args: &[String]) -> i32 {
    if has_help_flag(args) {
        print_powerd_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_powerd_self_check();
    }

    let mut cfg_path = config_path();
    let mut once = false;
    let mut check_config = false;
    let mut status_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--foreground" => {}
            "--once" => once = true,
            "--check-config" => check_config = true,
            "--status-json" => status_json = true,
            "--config" => {
                if let Some(p) = args.get(i + 1) {
                    cfg_path = PathBuf::from(p);
                    i += 1;
                }
            }
            other => {
                if let Some(p) = other.strip_prefix("--config=") {
                    cfg_path = PathBuf::from(p);
                } else {
                    eprintln!("[boru-powerd] Bilinmeyen seçenek: {other}");
                    return 2;
                }
            }
        }
        i += 1;
    }

    let cfg = match load_config(&cfg_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[boru-powerd] Yapılandırma hatası: {e}");
            return 1;
        }
    };

    if check_config {
        println!(
            "{}",
            json!({"ok": true, "config": cfg_path.to_string_lossy(), "profiles": ["arm", "balanced", "turbo"]})
        );
        return 0;
    }

    let initial_state = load_saved_state(&cfg);
    if status_json {
        let running = daemon_socket_path().exists();
        let st = collect_status(&initial_state, running);
        println!(
            "{}",
            serde_json::to_string_pretty(&st).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }

    // Apply initial profile & 80% battery limit
    let power = detect_power_supply();
    let mut last_ac = power
        .get("ac_online")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut target = initial_state
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or("balanced")
        .to_string();
    let auto_sw = initial_state
        .get("auto_switch")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if !last_ac && auto_sw {
        target = cfg
            .get("default_battery_profile")
            .and_then(Value::as_str)
            .unwrap_or("arm")
            .to_string();
    } else if target == "turbo" && !last_ac {
        target = "arm".to_string();
    }
    let (ok, _, applied_state) = apply_profile(&target, &cfg, &initial_state);
    let cur_state = if ok { applied_state } else { initial_state };
    save_state(&cur_state);

    if once {
        return 0;
    }

    let sock_path = daemon_socket_path();
    let listener = match bind_powerd_socket(&sock_path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[boru-powerd] Hata: {e}");
            return 1;
        }
    };
    let _ = listener.set_nonblocking(true);

    let state_arc = Arc::new(Mutex::new(cur_state));
    let cfg_arc = Arc::new(cfg.clone());
    let stop_flag = Arc::new(AtomicBool::new(false));
    let wake_flag = Arc::new(AtomicBool::new(false));

    let s_state = Arc::clone(&state_arc);
    let s_cfg = Arc::clone(&cfg_arc);
    let s_stop = Arc::clone(&stop_flag);
    let s_wake = Arc::clone(&wake_flag);
    let s_path = sock_path.clone();

    let sock_thread = thread::spawn(move || {
        while !s_stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let authorized = ffi::peer_is_wheel_or_root(stream.as_raw_fd());
                    let mut line = String::new();
                    let resp = {
                        let mut reader = BufReader::new(&stream);
                        match reader.read_line(&mut line) {
                            Ok(_) => {
                                let req = serde_json::from_str::<Value>(line.trim())
                                    .unwrap_or_else(|_| json!({}));
                                handle_daemon_request(&req, authorized, &s_cfg, &s_state, &s_wake)
                            }
                            Err(e) => json!({"ok": false, "code": 1, "error": e.to_string()}),
                        }
                    };
                    if let Ok(encoded) = serde_json::to_string(&resp) {
                        let _ = stream.write_all(format!("{encoded}\n").as_bytes());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(_) => break,
            }
        }
        let _ = fs::remove_file(&s_path);
    });

    let poll_ms = (cfg
        .get("poll_interval_seconds")
        .and_then(Value::as_f64)
        .unwrap_or(2.0)
        * 1000.0)
        .clamp(250.0, 30_000.0) as u64;

    while !stop_flag.load(Ordering::SeqCst) {
        let waited_until = Instant::now() + Duration::from_millis(poll_ms);
        while Instant::now() < waited_until && !stop_flag.load(Ordering::SeqCst) {
            if wake_flag.swap(false, Ordering::SeqCst) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if stop_flag.load(Ordering::SeqCst) {
            break;
        }
        let p = detect_power_supply();
        let ac_now = p.get("ac_online").and_then(Value::as_bool).unwrap_or(true);
        if ac_now != last_ac {
            last_ac = ac_now;
            let mut guard = state_arc.lock().unwrap_or_else(|e| e.into_inner());
            let auto_on = guard
                .get("auto_switch")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let cur_prof = guard
                .get("profile")
                .and_then(Value::as_str)
                .unwrap_or("balanced")
                .to_string();
            let next_target = if !ac_now {
                if auto_on || cur_prof == "turbo" {
                    Some(
                        cfg.get("default_battery_profile")
                            .and_then(Value::as_str)
                            .unwrap_or("arm")
                            .to_string(),
                    )
                } else {
                    None
                }
            } else if auto_on && cur_prof == "arm" {
                Some(
                    cfg.get("default_ac_profile")
                        .and_then(Value::as_str)
                        .unwrap_or("balanced")
                        .to_string(),
                )
            } else {
                None
            };
            if let Some(t) = next_target {
                if t != cur_prof {
                    let (applied, _, new_s) = apply_profile(&t, &cfg, &guard);
                    if applied {
                        *guard = new_s;
                        save_state(&guard);
                    }
                }
            }
        }
    }

    let _ = sock_thread.join();
    0
}

/* =========================== boru-power CLI =========================== */

pub fn get_status_value() -> Value {
    if let Some(resp) = send_socket_request(&json!({"action": "status"}), Duration::from_secs(3)) {
        if resp.get("ok").and_then(Value::as_bool) == Some(true) {
            if let Some(st) = resp.get("status") {
                return st.clone();
            }
        }
    }
    let cfg = load_config(&config_path()).unwrap_or_else(|_| default_config());
    let state = load_saved_state(&cfg);
    collect_status(&state, false)
}

fn cmd_power_status(as_json: bool) -> i32 {
    let st = get_status_value();
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&st).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }

    let pwr = st.get("power").cloned().unwrap_or(Value::Null);
    let cpu = st.get("cpu").cloned().unwrap_or(Value::Null);
    let gpu = st.get("gpu").cloned().unwrap_or(Value::Null);

    let watts_str = match pwr.get("watts").and_then(Value::as_f64) {
        Some(w) => format!(
            "{w} W ({})",
            pwr.get("source").and_then(Value::as_str).unwrap_or("-")
        ),
        None => "Ölçüm yok".to_string(),
    };
    let bat_str = if pwr.get("has_battery").and_then(Value::as_bool).unwrap_or(false) {
        if let Some(pct) = pwr.get("battery_percent").and_then(Value::as_f64) {
            format!(
                "%{pct} ({})",
                pwr.get("battery_status")
                    .and_then(Value::as_str)
                    .unwrap_or("Bilinmiyor")
            )
        } else {
            "Batarya yok".to_string()
        }
    } else {
        "Batarya yok".to_string()
    };
    let ac_str = if pwr.get("ac_online").and_then(Value::as_bool).unwrap_or(true) {
        "Bağlı"
    } else {
        "Pil Modu"
    };
    let temp_str = match cpu.get("temp_c").and_then(Value::as_f64) {
        Some(t) => format!("{t} C"),
        None => "N/A".to_string(),
    };

    println!(
        "Aktif Profil      : {}",
        st.get("profile").and_then(Value::as_str).unwrap_or("balanced")
    );
    println!(
        "Otomatik Geçiş    : {}",
        if st.get("auto_switch").and_then(Value::as_bool).unwrap_or(true) {
            "Açık"
        } else {
            "Kapalı"
        }
    );
    println!(
        "Daemon Durumu     : {}",
        if st
            .get("daemon_running")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            "Çalışıyor"
        } else {
            "Çevrimdışı"
        }
    );
    println!("Güç Tüketimi      : {watts_str}");
    println!("AC Adaptör        : {ac_str}");
    println!("Batarya           : {bat_str}");
    println!(
        "Çekirdekler       : {} / {} çevrimiçi",
        cpu.get("online_cores").and_then(Value::as_u64).unwrap_or(0),
        cpu.get("total_cores").and_then(Value::as_u64).unwrap_or(0)
    );
    println!(
        "CPU Governor      : {} (EPP: {})",
        cpu.get("governor").and_then(Value::as_str).unwrap_or("N/A"),
        cpu.get("epp").and_then(Value::as_str).unwrap_or("N/A")
    );
    println!("CPU Sıcaklık      : {temp_str}");
    if let Some(arr) = gpu.get("gpus").and_then(Value::as_array) {
        for g in arr {
            let gtemp = match g.get("temp_c").and_then(Value::as_f64) {
                Some(t) => format!("{t} C"),
                None => "N/A".to_string(),
            };
            println!(
                "GPU [{}]     : {} | {} | {}",
                g.get("pci").and_then(Value::as_str).unwrap_or("?"),
                g.get("vendor").and_then(Value::as_str).unwrap_or("unknown"),
                g.get("runtime_status")
                    .and_then(Value::as_str)
                    .unwrap_or("N/A"),
                gtemp
            );
        }
    }
    0
}

fn cmd_power_set(profile: &str, as_json: bool) -> i32 {
    if !matches!(profile, "arm" | "balanced" | "turbo") {
        let msg = format!("Geçersiz profil: {profile} (arm, balanced veya turbo olmalı)");
        if as_json {
            println!("{}", json!({"ok": false, "code": 2, "error": msg}));
        } else {
            eprintln!("[boru-power] Hata: {msg}");
        }
        return 2;
    }

    if let Some(resp) = send_socket_request(
        &json!({"action": "set", "profile": profile}),
        Duration::from_secs(4),
    ) {
        let ok = resp.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&resp).unwrap_or_else(|_| "{}".into())
            );
        } else {
            let txt = resp
                .get("message")
                .or_else(|| resp.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if ok {
                println!("[boru-power] {txt}");
            } else {
                eprintln!("[boru-power] {txt}");
            }
        }
        return if ok {
            0
        } else {
            resp.get("code").and_then(Value::as_i64).unwrap_or(1) as i32
        };
    }

    if ffi::get_euid() != 0 {
        let msg = "boru-powerd servisi çalışmıyor ve profil değişimi için root yetkisi gerekiyor.";
        if as_json {
            println!("{}", json!({"ok": false, "code": 1, "error": msg}));
        } else {
            eprintln!("[boru-power] Hata: {msg}");
        }
        return 1;
    }

    let cfg = load_config(&config_path()).unwrap_or_else(|_| default_config());
    let state = load_saved_state(&cfg);
    let (ok, msg, new_state) = apply_profile(profile, &cfg, &state);
    if ok {
        save_state(&new_state);
        if as_json {
            println!("{}", json!({"ok": true, "profile": profile, "message": msg}));
        } else {
            println!("[boru-power] {msg}");
        }
        return 0;
    }
    if as_json {
        println!("{}", json!({"ok": false, "code": 3, "error": msg}));
    } else {
        eprintln!("[boru-power] Uyarı: {msg}");
    }
    3
}

fn cmd_power_auto(mode: &str, as_json: bool) -> i32 {
    if mode != "on" && mode != "off" {
        eprintln!("[boru-power] Hata: auto modu 'on' veya 'off' olmalı.");
        return 2;
    }
    let enabled = mode == "on";
    if let Some(resp) = send_socket_request(
        &json!({"action": "auto", "enabled": enabled}),
        Duration::from_secs(4),
    ) {
        let ok = resp.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&resp).unwrap_or_else(|_| "{}".into())
            );
        } else {
            let txt = resp
                .get("message")
                .or_else(|| resp.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if ok {
                println!("[boru-power] {txt}");
            } else {
                eprintln!("[boru-power] {txt}");
            }
        }
        return if ok { 0 } else { 1 };
    }

    if ffi::get_euid() != 0 {
        let msg = "boru-powerd servisi çalışmıyor ve ayar değişimi root yetkisi gerektirir.";
        if as_json {
            println!("{}", json!({"ok": false, "code": 1, "error": msg}));
        } else {
            eprintln!("[boru-power] Hata: {msg}");
        }
        return 1;
    }

    let cfg = load_config(&config_path()).unwrap_or_else(|_| default_config());
    let mut state = load_saved_state(&cfg);
    if let Some(m) = state.as_object_mut() {
        m.insert("auto_switch".into(), Value::Bool(enabled));
    }
    save_state(&state);
    let msg = format!(
        "Otomatik AC/Pil geçişi {}.",
        if enabled { "açıldı" } else { "kapatıldı" }
    );
    if as_json {
        println!("{}", json!({"ok": true, "auto_switch": enabled, "message": msg}));
    } else {
        println!("[boru-power] {msg}");
    }
    0
}

fn cmd_power_notify_ac() -> i32 {
    if let Some(resp) = send_socket_request(
        &json!({"action": "notify_ac"}),
        Duration::from_millis(1500),
    ) {
        if resp.get("ok").and_then(Value::as_bool) == Some(true) {
            return 0;
        }
    }
    if which("pgrep").is_some() {
        let (rc, out, _) = run_cmd("pgrep", &["-x", "boru-powerd"], None, Duration::from_secs(2));
        if rc == 0 {
            for line in out.lines() {
                if let Ok(pid) = line.trim().parse::<i32>() {
                    let _ = ffi::kill_pid(pid, SIGUSR1);
                }
            }
        }
    }
    0
}

fn print_power_help() {
    println!(
        "Kullanım: boru-power <komut> [seçenekler]

Börü OS Güç ve Performans Motoru CLI (ARM / Balanced / Turbo)

Komutlar:
  status [--json]                     Anlık güç, sıcaklık ve profil telemetrisini göster
  set <arm|balanced|turbo> [--json]   Güç profilini ayarla
  auto <on|off> [--json]              AC/Pil otomatik geçişini aç veya kapat
  battery-limit <50..100> [--json]    Batarya şarj üst sınırını ayarla (varsayılan: %80)
  notify-ac                           udev AC olayını boru-powerd servisine ilet

Seçenekler:
  --check                             Telemetri ve profil öz-denetimi
  -h, --help                          Bu yardım metnini göster"
    );
}

pub fn run_cli(args: &[String]) -> i32 {
    if args.is_empty() || has_help_flag(args) {
        print_power_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        let st = get_status_value();
        if st.get("cpu").is_some() && st.get("power").is_some() {
            println!("[boru-power] self-check OK");
            return 0;
        }
        return 1;
    }

    let as_json = args.iter().any(|a| a == "--json");
    match args[0].as_str() {
        "status" => cmd_power_status(as_json),
        "set" => {
            let Some(prof) = args.get(1).filter(|a| !a.starts_with('-')) else {
                eprintln!("[boru-power] Hata: Profil belirtilmedi (arm|balanced|turbo).");
                return 2;
            };
            cmd_power_set(prof, as_json)
        }
        "auto" => {
            let Some(mode) = args.get(1).filter(|a| !a.starts_with('-')) else {
                eprintln!("[boru-power] Hata: Mod belirtilmedi (on|off).");
                return 2;
            };
            cmd_power_auto(mode, as_json)
        }
        "battery-limit" => {
            let pct = args
                .get(1)
                .and_then(|s| s.parse::<u8>().ok())
                .unwrap_or(80)
                .clamp(50, 100);
            if let Some(resp) = send_socket_request(
                &json!({"action": "battery_limit", "limit": pct}),
                Duration::from_secs(3),
            ) {
                let ok = resp.get("ok").and_then(Value::as_bool).unwrap_or(false);
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&resp).unwrap_or_else(|_| "{}".into())
                    );
                } else {
                    println!(
                        "[boru-power] {}",
                        resp.get("message")
                            .or_else(|| resp.get("error"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                    );
                }
                return if ok { 0 } else { 1 };
            }
            let n = apply_battery_charge_limit(pct);
            if as_json {
                println!("{}", json!({"ok": true, "limit": pct, "batteries_updated": n}));
            } else {
                println!("[boru-power] Batarya şarj sınırı %{pct} uygulandı ({n} batarya).");
            }
            0
        }
        "notify-ac" => cmd_power_notify_ac(),
        other => {
            eprintln!("[boru-power] Bilinmeyen komut: '{other}'. Yardım için: boru-power --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn socket_permissions_strictly_0660_never_0666() {
        let tmp = env::temp_dir().join(format!("boru-pwr-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        let sp = tmp.join("powerd.sock");
        let listener = bind_powerd_socket(&sp).expect("bind socket");
        let mode = fs::metadata(&sp).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o660, "Socket must be 0660, never 0666");
        drop(listener);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn daemon_rejects_unauthorized_set_and_allows_status() {
        let cfg = default_config();
        let state = Mutex::new(load_saved_state(&cfg));
        let wake = AtomicBool::new(false);

        let unauth = handle_daemon_request(
            &json!({"action": "set", "profile": "arm"}),
            false,
            &cfg,
            &state,
            &wake,
        );
        assert_eq!(unauth["ok"], json!(false));
        assert_eq!(unauth["code"], json!(1));

        let status = handle_daemon_request(&json!({"action": "status"}), false, &cfg, &state, &wake);
        assert_eq!(status["ok"], json!(true));
        assert!(status["status"]["cpu"].is_object());

        let notify = handle_daemon_request(&json!({"action": "notify_ac"}), false, &cfg, &state, &wake);
        assert_eq!(notify["ok"], json!(true));
        assert!(wake.load(Ordering::SeqCst));
    }

    #[test]
    fn power_checks_and_status_json() {
        assert_eq!(run_powerd_self_check(), 0);
        let st = get_status_value();
        assert!(st.get("cpu").is_some());
        assert!(st.get("power").is_some());
        assert!(st.get("gpu").is_some());
    }
}
