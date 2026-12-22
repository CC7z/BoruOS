//! Direct Linux kernel / sysfs / procfs / DRM EDID readers (zero subprocesses).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ffi::{statvfs_info, StatvfsInfo};

pub fn read_trimmed(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

pub fn read_u64(path: impl AsRef<Path>) -> Option<u64> {
    read_trimmed(path)?.parse::<u64>().ok()
}

pub fn read_i64(path: impl AsRef<Path>) -> Option<i64> {
    read_trimmed(path)?.parse::<i64>().ok()
}

/* ---------------- Backlight ---------------- */

#[derive(Clone, Debug)]
pub struct BacklightInfo {
    pub name: String,
    pub brightness: u64,
    pub max_brightness: u64,
    #[allow(dead_code)]
    pub path: PathBuf,
}

impl BacklightInfo {
    pub fn percent(&self) -> u32 {
        if self.max_brightness == 0 {
            return 100;
        }
        ((self.brightness as f64 / self.max_brightness as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u32
    }

    pub fn value_for_percent(&self, pct: u32) -> u64 {
        let clamped = pct.clamp(1, 100) as f64;
        ((clamped / 100.0) * self.max_brightness as f64)
            .round()
            .clamp(1.0, self.max_brightness.max(1) as f64) as u64
    }
}

pub fn list_backlights() -> Vec<BacklightInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/backlight") else {
        return out;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        let Some(name) = p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()) else {
            continue;
        };
        let max_b = read_u64(p.join("max_brightness")).unwrap_or(0);
        let cur_b = read_u64(p.join("brightness")).unwrap_or(0);
        if max_b > 0 {
            out.push(BacklightInfo {
                name,
                brightness: cur_b,
                max_brightness: max_b,
                path: p,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/* ---------------- Battery & Power Supply ---------------- */

#[derive(Clone, Debug, Default)]
pub struct BatteryInfo {
    pub present: bool,
    pub name: String,
    pub capacity: Option<u32>,
    pub status: String,
    pub ac_online: Option<bool>,
    pub watts: Option<f64>,
    pub voltage_v: Option<f64>,
    pub health_pct: Option<f64>,
    pub cycle_count: Option<u64>,
    pub charge_limit_pct: Option<u32>,
    pub charge_limit_paths: Vec<PathBuf>,
}

pub fn read_battery_info() -> BatteryInfo {
    let mut info = BatteryInfo {
        status: "Bilinmiyor".into(),
        ..Default::default()
    };
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return info;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        let ptype = read_trimmed(p.join("type")).unwrap_or_default();
        if ptype.eq_ignore_ascii_case("Mains") || ptype.eq_ignore_ascii_case("USB") {
            if let Some(online) = read_u64(p.join("online")) {
                info.ac_online = Some(info.ac_online.unwrap_or(false) || online == 1);
            }
            continue;
        }
        if !ptype.eq_ignore_ascii_case("Battery") {
            continue;
        }
        let lim_p = p.join("charge_control_end_threshold");
        if lim_p.exists() {
            if let Some(v) = read_u64(&lim_p) {
                info.charge_limit_pct = Some(v.min(100) as u32);
            }
            info.charge_limit_paths.push(lim_p);
        }
        if info.present {
            continue;
        }
        info.present = true;
        info.name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("BAT0")
            .to_string();
        info.capacity = read_u64(p.join("capacity")).map(|v| v.min(100) as u32);
        info.status = read_trimmed(p.join("status")).unwrap_or_else(|| "Bilinmiyor".into());
        info.cycle_count = read_u64(p.join("cycle_count")).filter(|v| *v > 0);

        let volt_uv = read_u64(p.join("voltage_now"));
        info.voltage_v = volt_uv.map(|v| v as f64 / 1_000_000.0);

        if let Some(p_uw) = read_u64(p.join("power_now")) {
            info.watts = Some(p_uw as f64 / 1_000_000.0);
        } else if let (Some(c_ua), Some(v_uv)) = (read_u64(p.join("current_now")), volt_uv) {
            info.watts = Some((c_ua as f64 * v_uv as f64) / 1_000_000_000_000.0);
        }

        let full = read_u64(p.join("energy_full")).or_else(|| read_u64(p.join("charge_full")));
        let design = read_u64(p.join("energy_full_design"))
            .or_else(|| read_u64(p.join("charge_full_design")));
        if let (Some(f), Some(d)) = (full, design) {
            if d > 0 {
                info.health_pct = Some(((f as f64 / d as f64) * 100.0).clamp(0.0, 120.0));
            }
        }
    }
    info
}

/* ---------------- CPU, Frequency, Governor & Thermal ---------------- */

#[derive(Clone, Debug, Default)]
pub struct CpuStatSample {
    pub total: u64,
    pub idle: u64,
}

pub fn read_cpu_stat_sample() -> Option<CpuStatSample> {
    let txt = fs::read_to_string("/proc/stat").ok()?;
    let line = txt.lines().next()?;
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
    let total: u64 = vals.iter().sum();
    Some(CpuStatSample { total, idle })
}

pub fn cpu_usage_pct(prev: &CpuStatSample, cur: &CpuStatSample) -> f64 {
    let dt = cur.total.saturating_sub(prev.total);
    let di = cur.idle.saturating_sub(prev.idle);
    if dt == 0 {
        return 0.0;
    }
    ((dt.saturating_sub(di) as f64 / dt as f64) * 100.0).clamp(0.0, 100.0)
}

#[derive(Clone, Debug, Default)]
pub struct CpuInfo {
    pub model_name: String,
    pub total_cores: u32,
    pub online_cores: u32,
    pub cur_mhz: Option<f64>,
    pub governor: String,
    pub available_governors: Vec<String>,
    pub platform_profile: String,
    pub available_profiles: Vec<String>,
}

pub fn read_cpu_info() -> CpuInfo {
    let mut info = CpuInfo::default();
    if let Ok(cpuinfo) = fs::read_to_string("/proc/cpuinfo") {
        let mut count = 0u32;
        for line in cpuinfo.lines() {
            if let Some(rest) = line.strip_prefix("model name") {
                if info.model_name.is_empty() {
                    if let Some((_, val)) = rest.split_once(':') {
                        info.model_name = val.trim().to_string();
                    }
                }
            } else if line.starts_with("processor") {
                count += 1;
            }
        }
        info.online_cores = count;
        info.total_cores = count;
    }
    if let Some(present) = read_trimmed("/sys/devices/system/cpu/present") {
        if let Some((_, end_s)) = present.split_once('-') {
            if let Ok(end) = end_s.parse::<u32>() {
                info.total_cores = end + 1;
            }
        }
    }

    let mut freqs = Vec::new();
    for idx in 0..info.total_cores.max(1) {
        let cpufreq = PathBuf::from(format!("/sys/devices/system/cpu/cpu{idx}/cpufreq"));
        if !cpufreq.is_dir() {
            continue;
        }
        if info.governor.is_empty() {
            if let Some(g) = read_trimmed(cpufreq.join("scaling_governor")) {
                info.governor = g;
            }
        }
        if info.available_governors.is_empty() {
            if let Some(gs) = read_trimmed(cpufreq.join("scaling_available_governors")) {
                info.available_governors = gs.split_whitespace().map(|s| s.to_string()).collect();
            }
        }
        if let Some(khz) = read_u64(cpufreq.join("scaling_cur_freq")) {
            freqs.push(khz as f64 / 1000.0);
        }
    }
    if !freqs.is_empty() {
        info.cur_mhz = Some(freqs.iter().sum::<f64>() / freqs.len() as f64);
    }

    info.platform_profile = read_trimmed("/sys/firmware/acpi/platform_profile").unwrap_or_default();
    if let Some(choices) = read_trimmed("/sys/firmware/acpi/platform_profile_choices") {
        info.available_profiles = choices.split_whitespace().map(|s| s.to_string()).collect();
    }
    info
}

#[derive(Clone, Debug)]
pub struct ThermalReading {
    pub label: String,
    pub temp_c: f64,
}

#[derive(Clone, Debug)]
pub struct FanReading {
    pub label: String,
    pub rpm: u64,
}

pub fn read_thermals_and_fans() -> (Vec<ThermalReading>, Vec<FanReading>) {
    let mut temps = Vec::new();
    let mut fans = Vec::new();

    if let Ok(hwmons) = fs::read_dir("/sys/class/hwmon") {
        let mut dirs: Vec<PathBuf> = hwmons.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs {
            let chip = read_trimmed(dir.join("name")).unwrap_or_else(|| "sensor".into());
            let Ok(files) = fs::read_dir(&dir) else {
                continue;
            };
            for f in files.flatten() {
                let fname = f.file_name().to_string_lossy().to_string();
                if fname.starts_with("temp") && fname.ends_with("_input") {
                    if let Some(mc) = read_i64(f.path()) {
                        let c = mc as f64 / 1000.0;
                        if (-20.0..150.0).contains(&c) {
                            let prefix = fname.trim_end_matches("_input");
                            let lbl = read_trimmed(dir.join(format!("{prefix}_label")))
                                .map(|l| format!("{chip} • {l}"))
                                .unwrap_or_else(|| format!("{chip} • {prefix}"));
                            temps.push(ThermalReading { label: lbl, temp_c: c });
                        }
                    }
                } else if fname.starts_with("fan") && fname.ends_with("_input") {
                    if let Some(rpm) = read_u64(f.path()) {
                        let prefix = fname.trim_end_matches("_input");
                        let lbl = read_trimmed(dir.join(format!("{prefix}_label")))
                            .map(|l| format!("{chip} • {l}"))
                            .unwrap_or_else(|| format!("{chip} • {prefix}"));
                        fans.push(FanReading { label: lbl, rpm });
                    }
                }
            }
        }
    }

    if temps.is_empty() {
        if let Ok(zones) = fs::read_dir("/sys/class/thermal") {
            let mut dirs: Vec<PathBuf> = zones.flatten().map(|e| e.path()).collect();
            dirs.sort();
            for dir in dirs {
                let name = dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if !name.starts_with("thermal_zone") {
                    continue;
                }
                if let Some(mc) = read_i64(dir.join("temp")) {
                    let c = mc as f64 / 1000.0;
                    if (-20.0..150.0).contains(&c) {
                        let ttype = read_trimmed(dir.join("type")).unwrap_or_else(|| name.into());
                        temps.push(ThermalReading {
                            label: ttype,
                            temp_c: c,
                        });
                    }
                }
            }
        }
    }

    temps.sort_by(|a, b| a.label.cmp(&b.label));
    fans.sort_by(|a, b| a.label.cmp(&b.label));
    (temps, fans)
}

/* ---------------- Memory, Uptime, DMI, GPU, OS Release ---------------- */

#[derive(Clone, Debug, Default)]
pub struct MemoryInfo {
    pub total_bytes: u64,
    pub avail_bytes: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl MemoryInfo {
    pub fn used_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.avail_bytes)
    }
    pub fn used_ratio(&self) -> f64 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes() as f64 / self.total_bytes as f64).clamp(0.0, 1.0)
        }
    }
}

pub fn read_memory_info() -> MemoryInfo {
    let mut mem = MemoryInfo::default();
    let Ok(txt) = fs::read_to_string("/proc/meminfo") else {
        return mem;
    };
    for line in txt.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next().unwrap_or("");
        let kb = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let bytes = kb.saturating_mul(1024);
        match key {
            "MemTotal:" => mem.total_bytes = bytes,
            "MemAvailable:" => mem.avail_bytes = bytes,
            "SwapTotal:" => mem.swap_total = bytes,
            "SwapFree:" => mem.swap_free = bytes,
            _ => {}
        }
    }
    mem
}

pub fn read_uptime_secs() -> u64 {
    read_trimmed("/proc/uptime")
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|f| f.max(0.0) as u64)
        .unwrap_or(0)
}

pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days}g {hours}sa {mins}dk")
    } else if hours > 0 {
        format!("{hours}sa {mins}dk")
    } else {
        format!("{mins}dk")
    }
}

#[derive(Clone, Debug, Default)]
pub struct HardwareDmi {
    pub vendor: String,
    pub product: String,
    pub bios_version: String,
    pub board_name: String,
    pub gpus: Vec<String>,
    pub os_release: String,
}

pub fn read_hardware_dmi() -> HardwareDmi {
    let mut dmi = HardwareDmi {
        vendor: read_trimmed("/sys/class/dmi/id/sys_vendor").unwrap_or_else(|| "Bilinmiyor".into()),
        product: read_trimmed("/sys/class/dmi/id/product_name").unwrap_or_else(|| "Masaüstü".into()),
        bios_version: read_trimmed("/sys/class/dmi/id/bios_version").unwrap_or_else(|| "—".into()),
        board_name: read_trimmed("/sys/class/dmi/id/board_name").unwrap_or_else(|| "—".into()),
        gpus: Vec::new(),
        os_release: read_os_release(),
    };

    if let Ok(cards) = fs::read_dir("/sys/class/drm") {
        let mut names: Vec<String> = cards
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
            .filter(|n| n.starts_with("card") && !n.contains('-'))
            .collect();
        names.sort();
        for c in names {
            let dev_dir = PathBuf::from(format!("/sys/class/drm/{c}/device"));
            let vendor_id = read_trimmed(dev_dir.join("vendor")).unwrap_or_default();
            let device_id = read_trimmed(dev_dir.join("device")).unwrap_or_default();
            if vendor_id.is_empty() && device_id.is_empty() {
                continue;
            }
            let vlabel = match vendor_id.as_str() {
                "0x1002" => "AMD Radeon",
                "0x10de" => "NVIDIA",
                "0x8086" => "Intel Graphics",
                "0x1af4" => "VirtIO GPU",
                "0x1234" => "QEMU VGA",
                "0x15ad" => "VMware SVGA",
                other => other,
            };
            dmi.gpus.push(format!("{c}: {vlabel} ({device_id})"));
        }
    }
    dmi
}

pub fn read_os_release() -> String {
    for p in ["/etc/boru-release", "/etc/boru-os/release"] {
        if let Some(s) = read_trimmed(p) {
            if !s.is_empty() {
                return s;
            }
        }
    }
    if let Ok(txt) = fs::read_to_string("/etc/os-release") {
        for line in txt.lines() {
            if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
                return rest.trim_matches('"').to_string();
            }
        }
    }
    "Börü OS".into()
}

/* ---------------- DRM / KMS Connectors & Pure-Rust EDID 1.3/1.4 Parser ---------------- */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdidInfo {
    pub vendor: String,
    pub model: String,
    pub width_mm: u32,
    pub height_mm: u32,
}

pub fn parse_edid(bytes: &[u8]) -> Option<EdidInfo> {
    if bytes.len() < 128 {
        return None;
    }
    // Standard EDID header: 00 FF FF FF FF FF FF 00
    if bytes[0..8] != [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00] {
        return None;
    }
    let mfg = u16::from_be_bytes([bytes[8], bytes[9]]);
    let c1 = (((mfg >> 10) & 0x1F) as u8 + b'A' - 1) as char;
    let c2 = (((mfg >> 5) & 0x1F) as u8 + b'A' - 1) as char;
    let c3 = ((mfg & 0x1F) as u8 + b'A' - 1) as char;
    let vendor = format!("{c1}{c2}{c3}");

    let width_mm = (bytes[21] as u32) * 10;
    let height_mm = (bytes[22] as u32) * 10;

    let mut model = String::new();
    for slot in 0..4 {
        let off = 54 + slot * 18;
        if off + 18 > bytes.len() {
            break;
        }
        let d = &bytes[off..off + 18];
        if d[0] == 0 && d[1] == 0 && d[2] == 0 && d[3] == 0xFC {
            let txt = String::from_utf8_lossy(&d[5..18])
                .trim_matches(|ch: char| ch == '\n' || ch == '\r' || ch == '\0' || ch == ' ')
                .to_string();
            if !txt.is_empty() {
                model = txt;
                break;
            }
        }
    }
    if model.is_empty() {
        let prod = u16::from_le_bytes([bytes[10], bytes[11]]);
        model = format!("Ekran #{prod:04X}");
    }
    Some(EdidInfo {
        vendor,
        model,
        width_mm,
        height_mm,
    })
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct DrmConnector {
    pub name: String,
    pub connected: bool,
    pub enabled: bool,
    pub edid: Option<EdidInfo>,
    pub modes: Vec<String>,
}

pub fn list_drm_connectors() -> Vec<DrmConnector> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        let Some(full_name) = p.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !full_name.starts_with("card") {
            continue;
        }
        let Some((_, conn_name)) = full_name.split_once('-') else {
            continue;
        };
        let status = read_trimmed(p.join("status")).unwrap_or_default();
        let connected = status == "connected";
        if !connected {
            continue;
        }
        let enabled = read_trimmed(p.join("enabled")).as_deref() == Some("enabled");
        let edid = fs::read(p.join("edid")).ok().and_then(|b| parse_edid(&b));
        let mut modes = Vec::new();
        if let Ok(mtxt) = fs::read_to_string(p.join("modes")) {
            for line in mtxt.lines() {
                let t = line.trim();
                if !t.is_empty() && !modes.iter().any(|m: &String| m == t) {
                    modes.push(t.to_string());
                }
            }
        }
        out.push(DrmConnector {
            name: conn_name.to_string(),
            connected,
            enabled,
            edid,
            modes,
        });
    }
    out
}

/* ---------------- Storage, Mounts & Block Devices ---------------- */

#[derive(Clone, Debug)]
pub struct MountEntry {
    pub device: String,
    pub mountpoint: String,
    pub fstype: String,
    pub stats: StatvfsInfo,
}

pub fn list_mounts() -> Vec<MountEntry> {
    let mut out = Vec::new();
    let Ok(txt) = fs::read_to_string("/proc/mounts") else {
        return out;
    };
    let mut seen_mp = HashMap::new();
    for line in txt.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let dev = parts[0];
        let mp = parts[1].replace("\\040", " ");
        let fs = parts[2];
        if !dev.starts_with("/dev/") && fs != "tmpfs" {
            continue;
        }
        if matches!(
            fs,
            "proc" | "sysfs" | "devtmpfs" | "devpts" | "cgroup2" | "securityfs" | "pstore" | "bpf"
                | "debugfs" | "tracefs" | "hugetlbfs" | "mqueue" | "configfs" | "fusectl"
        ) {
            continue;
        }
        if seen_mp.contains_key(&mp) {
            continue;
        }
        let Ok(st) = statvfs_info(&mp) else {
            continue;
        };
        if st.total == 0 {
            continue;
        }
        seen_mp.insert(mp.clone(), true);
        out.push(MountEntry {
            device: dev.to_string(),
            mountpoint: mp,
            fstype: fs.to_string(),
            stats: st,
        });
    }
    out.sort_by(|a, b| a.mountpoint.cmp(&b.mountpoint));
    out
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct BlockDeviceInfo {
    pub name: String,
    pub dev_path: String,
    pub model: String,
    pub size_bytes: u64,
    pub kind: &'static str,
    pub removable: bool,
    pub temp_c: Option<f64>,
}

pub fn list_block_devices() -> Vec<BlockDeviceInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/block") else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for p in paths {
        let Some(name) = p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()) else {
            continue;
        };
        if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("zram") {
            continue;
        }
        let sectors = read_u64(p.join("size")).unwrap_or(0);
        if sectors == 0 {
            continue;
        }
        let removable = read_u64(p.join("removable")).unwrap_or(0) == 1;
        let rotational = read_u64(p.join("queue/rotational")).unwrap_or(1) == 1;
        let kind = if name.starts_with("nvme") {
            "NVMe"
        } else if removable {
            "Çıkarılabilir"
        } else if rotational {
            "HDD"
        } else {
            "SSD"
        };
        let model = read_trimmed(p.join("device/model")).unwrap_or_else(|| name.clone());

        let mut temp_c = None;
        if name.starts_with("nvme") {
            if let Ok(hw) = fs::read_dir(p.join("device/hwmon")) {
                for he in hw.flatten() {
                    if let Some(mc) = read_i64(he.path().join("temp1_input")) {
                        temp_c = Some(mc as f64 / 1000.0);
                        break;
                    }
                }
            }
        }

        out.push(BlockDeviceInfo {
            dev_path: format!("/dev/{name}"),
            name,
            model,
            size_bytes: sectors.saturating_mul(512),
            kind,
            removable,
            temp_c,
        });
    }
    out
}

/* ---------------- Network Kernel Counters & RFKill ---------------- */

#[derive(Clone, Debug, Default)]
pub struct NetCounters {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

pub fn read_net_dev_counters() -> HashMap<String, NetCounters> {
    let mut map = HashMap::new();
    let Ok(txt) = fs::read_to_string("/proc/net/dev") else {
        return map;
    };
    for line in txt.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let vals: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if vals.len() >= 9 {
            map.insert(
                iface.trim().to_string(),
                NetCounters {
                    rx_bytes: vals[0],
                    tx_bytes: vals[8],
                },
            );
        }
    }
    map
}

#[derive(Clone, Debug)]
pub struct RfkillEntry {
    pub name: String,
    pub rf_type: String,
    pub soft_blocked: bool,
    pub hard_blocked: bool,
}

pub fn list_rfkill() -> Vec<RfkillEntry> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/rfkill") else {
        return out;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        let rf_type = read_trimmed(p.join("type")).unwrap_or_default();
        let name = read_trimmed(p.join("name")).unwrap_or_else(|| rf_type.clone());
        let soft = read_u64(p.join("soft")).unwrap_or(0) == 1;
        let hard = read_u64(p.join("hard")).unwrap_or(0) == 1;
        out.push(RfkillEntry {
            name,
            rf_type,
            soft_blocked: soft,
            hard_blocked: hard,
        });
    }
    out.sort_by(|a, b| a.rf_type.cmp(&b.rf_type).then_with(|| a.name.cmp(&b.name)));
    out
}

pub fn is_airplane_mode_active() -> bool {
    let list = list_rfkill();
    if list.is_empty() {
        return false;
    }
    list.iter().all(|e| e.soft_blocked || e.hard_blocked)
}

/* ---------------- Kernel Security (sysctl & nftables) ---------------- */

#[derive(Clone, Debug, Default)]
pub struct SecuritySysctl {
    pub syncookies: Option<bool>,
    pub icmp_ignore_all: Option<bool>,
    pub disable_ipv6: Option<bool>,
    pub aslr_mode: Option<u32>,
    pub nftables_rules: Vec<String>,
}

pub fn read_security_sysctl() -> SecuritySysctl {
    let mut sec = SecuritySysctl {
        syncookies: read_u64("/proc/sys/net/ipv4/tcp_syncookies").map(|v| v > 0),
        icmp_ignore_all: read_u64("/proc/sys/net/ipv4/icmp_echo_ignore_all").map(|v| v > 0),
        disable_ipv6: read_u64("/proc/sys/net/ipv6/conf/all/disable_ipv6").map(|v| v > 0),
        aslr_mode: read_u64("/proc/sys/kernel/randomize_va_space").map(|v| v as u32),
        nftables_rules: Vec::new(),
    };
    if let Ok(nft) = fs::read_to_string("/etc/nftables.conf") {
        for line in nft.lines() {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') {
                sec.nftables_rules.push(t.to_string());
            }
        }
    }
    sec
}
