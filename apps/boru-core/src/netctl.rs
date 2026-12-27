//! `boru-netctl` — Local network discovery, nftables/tc bandwidth shaping & IP blocking.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::common::{has_help_flag, read_json_object, run_cmd, which, write_json_atomic};
use crate::ffi;

fn state_dir() -> PathBuf {
    env::var("BORU_NETCTL_STATE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/run/boru-netctl"))
}

fn rules_file() -> PathBuf {
    state_dir().join("rules.json")
}

pub fn validate_iface(iface: &str) -> Result<String, String> {
    let clean = iface.trim();
    if clean.is_empty()
        || clean.len() > 15
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!("Geçersiz ağ arayüzü adı: {iface:?}"));
    }
    Ok(clean.to_string())
}

pub fn validate_ipv4(ip_str: &str) -> Result<String, String> {
    let addr: Ipv4Addr = ip_str
        .trim()
        .parse()
        .map_err(|_| format!("Yalnızca geçerli IPv4 adresi desteklenir: {ip_str:?}"))?;
    if addr.is_multicast() || addr.is_unspecified() {
        return Err(format!("Geçersiz hedef IPv4: {ip_str:?}"));
    }
    Ok(addr.to_string())
}

pub fn validate_rate_kbps(kbps: i64) -> Result<i64, String> {
    if !(64..=10_000_000).contains(&kbps) {
        return Err(format!(
            "Hız sınırı 64..10000000 kbps aralığında olmalı: {kbps}"
        ));
    }
    Ok(kbps)
}

fn is_valid_mac(mac: &str) -> bool {
    let parts: Vec<&str> = mac.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn parse_ip_neigh_json(raw: &str) -> Vec<Map<String, Value>> {
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else { continue };
        let dst = obj
            .get("dst")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if dst.is_empty() || dst.contains(':') {
            continue;
        }
        let state_str = match obj.get("state") {
            Some(Value::Array(states)) => states
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(","),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let mut dev = Map::new();
        dev.insert("ip".into(), json!(dst));
        dev.insert(
            "mac".into(),
            json!(obj
                .get("lladdr")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase()),
        );
        dev.insert(
            "iface".into(),
            json!(obj.get("dev").and_then(Value::as_str).unwrap_or("")),
        );
        dev.insert(
            "state".into(),
            json!(if state_str.is_empty() {
                "UNKNOWN"
            } else {
                &state_str
            }),
        );
        dev.insert("vendor".into(), json!(""));
        dev.insert("source".into(), json!("ip-neigh"));
        devices.push(dev);
    }
    devices
}

pub fn parse_arp_scan_plain(raw: &str, iface: &str) -> Vec<Map<String, Value>> {
    let mut devices = Vec::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = if s.contains('\t') {
            s.split('\t').collect()
        } else {
            s.splitn(3, char::is_whitespace).collect()
        };
        if parts.len() < 2 {
            continue;
        }
        let ip_cand = parts[0].trim();
        let mac_cand = parts[1].trim().to_ascii_lowercase();
        if ip_cand.parse::<Ipv4Addr>().is_err() || !is_valid_mac(&mac_cand) {
            continue;
        }
        let vendor = if parts.len() >= 3 {
            parts[2].trim()
        } else {
            ""
        };
        let mut dev = Map::new();
        dev.insert("ip".into(), json!(ip_cand));
        dev.insert("mac".into(), json!(mac_cand));
        dev.insert("iface".into(), json!(iface));
        dev.insert("state".into(), json!("REACHABLE"));
        dev.insert("vendor".into(), json!(vendor));
        dev.insert("source".into(), json!("arp-scan"));
        devices.push(dev);
    }
    devices
}

fn load_rules() -> Map<String, Value> {
    let mut m = read_json_object(&rules_file());
    if !m.contains_key("limits") {
        m.insert("limits".into(), Value::Object(Map::new()));
    }
    if !m.contains_key("blocked") {
        m.insert("blocked".into(), Value::Array(Vec::new()));
    }
    m
}

fn save_rules(rules: &Map<String, Value>) {
    let _ = write_json_atomic(&rules_file(), &Value::Object(rules.clone()));
}

pub fn detect_default_iface() -> String {
    let (rc, out, _) = run_cmd(
        "ip",
        &["-j", "route", "show", "default"],
        None,
        Duration::from_secs(4),
    );
    if rc == 0 {
        if let Ok(Value::Array(routes)) = serde_json::from_str::<Value>(&out) {
            if let Some(dev) = routes
                .first()
                .and_then(|r| r.get("dev"))
                .and_then(Value::as_str)
            {
                if validate_iface(dev).is_ok() {
                    return dev.to_string();
                }
            }
        }
    }
    let (rc2, out2, _) = run_cmd("ip", &["-j", "link", "show", "up"], None, Duration::from_secs(4));
    if rc2 == 0 {
        if let Ok(Value::Array(links)) = serde_json::from_str::<Value>(&out2) {
            for lnk in links {
                if let Some(ifname) = lnk.get("ifname").and_then(Value::as_str) {
                    if ifname != "lo" && validate_iface(ifname).is_ok() {
                        return ifname.to_string();
                    }
                }
            }
        }
    }
    "eth0".to_string()
}

fn apply_nft_table(rules: &Map<String, Value>) -> (bool, String) {
    if which("nft").is_none() {
        return (false, "nftables (nft) komutu bulunamadı.".to_string());
    }
    let blocked: BTreeSet<String> = rules
        .get("blocked")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    let limits: BTreeMap<String, Value> = rules
        .get("limits")
        .and_then(Value::as_object)
        .map(|obj| obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();

    let mut lines = vec![
        "table inet boru_netctl".to_string(),
        "delete table inet boru_netctl".to_string(),
        "table inet boru_netctl {".to_string(),
        "  chain input {".to_string(),
        "    type filter hook input priority 0; policy accept;".to_string(),
    ];
    for ip in &blocked {
        lines.push(format!("    ip saddr {ip} drop comment \"boru-block-{ip}\""));
    }
    for (ip, lim) in &limits {
        let dk = (lim.get("down_kbps").and_then(Value::as_i64).unwrap_or(1024) / 8).max(8);
        lines.push(format!(
            "    ip saddr {ip} limit rate over {dk} kbytes/second burst 64 kbytes drop comment \"boru-limit-in-{ip}\""
        ));
    }
    lines.push("  }".to_string());
    lines.push("  chain output {".to_string());
    lines.push("    type filter hook output priority 0; policy accept;".to_string());
    for ip in &blocked {
        lines.push(format!("    ip daddr {ip} drop comment \"boru-block-{ip}\""));
    }
    for (ip, lim) in &limits {
        let uk = (lim.get("up_kbps").and_then(Value::as_i64).unwrap_or(1024) / 8).max(8);
        lines.push(format!(
            "    ip daddr {ip} limit rate over {uk} kbytes/second burst 64 kbytes drop comment \"boru-limit-out-{ip}\""
        ));
    }
    lines.push("  }".to_string());
    lines.push("  chain forward {".to_string());
    lines.push("    type filter hook forward priority 0; policy accept;".to_string());
    for ip in &blocked {
        lines.push(format!("    ip saddr {ip} drop comment \"boru-block-fwd-{ip}\""));
        lines.push(format!("    ip daddr {ip} drop comment \"boru-block-fwd-{ip}\""));
    }
    for (ip, lim) in &limits {
        let dk = (lim.get("down_kbps").and_then(Value::as_i64).unwrap_or(1024) / 8).max(8);
        let uk = (lim.get("up_kbps").and_then(Value::as_i64).unwrap_or(1024) / 8).max(8);
        lines.push(format!(
            "    ip daddr {ip} limit rate over {dk} kbytes/second burst 64 kbytes drop comment \"boru-limit-fwd-in-{ip}\""
        ));
        lines.push(format!(
            "    ip saddr {ip} limit rate over {uk} kbytes/second burst 64 kbytes drop comment \"boru-limit-fwd-out-{ip}\""
        ));
    }
    lines.push("  }".to_string());
    lines.push("}".to_string());

    let script = format!("{}\n", lines.join("\n"));
    let (rc, _, err) = run_cmd("nft", &["-f", "-"], Some(&script), Duration::from_secs(10));
    if rc != 0 {
        let msg = if err.trim().is_empty() {
            format!("nft hata kodu: {rc}")
        } else {
            err.trim().to_string()
        };
        return (false, msg);
    }
    (true, "nftables kuralları güncellendi".to_string())
}

fn apply_tc_limits(iface: &str, rules: &Map<String, Value>) -> (bool, String) {
    if which("tc").is_none() {
        return (true, "tc bulunamadı (nftables kotası aktif)".to_string());
    }
    let for_iface: BTreeMap<String, Value> = rules
        .get("limits")
        .and_then(Value::as_object)
        .map(|obj| {
            obj.iter()
                .filter(|(_, v)| v.get("iface").and_then(Value::as_str) == Some(iface))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();

    let _ = run_cmd("tc", &["qdisc", "del", "dev", iface, "root"], None, Duration::from_secs(4));
    if for_iface.is_empty() {
        return (true, "tc kuralları temizlendi".to_string());
    }
    let (rc, _, err) = run_cmd(
        "tc",
        &["qdisc", "replace", "dev", iface, "root", "handle", "1:", "htb", "default", "99"],
        None,
        Duration::from_secs(4),
    );
    if rc != 0 {
        return (
            false,
            if err.trim().is_empty() {
                "tc root qdisc oluşturulamadı".to_string()
            } else {
                err.trim().to_string()
            },
        );
    }
    let _ = run_cmd(
        "tc",
        &["class", "replace", "dev", iface, "parent", "1:", "classid", "1:1", "htb", "rate", "1000mbit"],
        None,
        Duration::from_secs(4),
    );
    let _ = run_cmd(
        "tc",
        &["class", "replace", "dev", iface, "parent", "1:1", "classid", "1:99", "htb", "rate", "1000mbit"],
        None,
        Duration::from_secs(4),
    );
    for (idx, (ip, lim)) in for_iface.iter().enumerate() {
        let cid = format!("1:{}", 10 + idx);
        let rate = format!("{}kbit", lim.get("up_kbps").and_then(Value::as_i64).unwrap_or(1024));
        let dst = format!("{ip}/32");
        let _ = run_cmd(
            "tc",
            &["class", "replace", "dev", iface, "parent", "1:1", "classid", &cid, "htb", "rate", &rate, "ceil", &rate],
            None,
            Duration::from_secs(4),
        );
        let _ = run_cmd(
            "tc",
            &["filter", "replace", "dev", iface, "protocol", "ip", "parent", "1:0", "prio", "1", "u32", "match", "ip", "dst", &dst, "flowid", &cid],
            None,
            Duration::from_secs(4),
        );
    }
    (true, "tc HTB trafik şekillendirme uygulandı".to_string())
}

fn cmd_scan(iface: Option<&str>, as_json: bool) -> i32 {
    let target_iface = match iface {
        Some(ifc) => match validate_iface(ifc) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[boru-netctl] {e}");
                return 2;
            }
        },
        None => detect_default_iface(),
    };

    let mut merged: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    if which("ip").is_some() {
        let (rc, out, _) = run_cmd("ip", &["-j", "neigh", "show"], None, Duration::from_secs(4));
        if rc == 0 {
            for dev in parse_ip_neigh_json(&out) {
                if let Some(ip) = dev.get("ip").and_then(Value::as_str) {
                    merged.insert(ip.to_string(), dev);
                }
            }
        }
    }
    if ffi::get_euid() == 0 && which("arp-scan").is_some() {
        let (rc, out, _) = run_cmd(
            "arp-scan",
            &["--interface", &target_iface, "--localnet", "--plain", "--quiet"],
            None,
            Duration::from_secs(10),
        );
        if rc == 0 {
            for mut dev in parse_arp_scan_plain(&out, &target_iface) {
                if let Some(ip) = dev.get("ip").and_then(Value::as_str).map(ToString::to_string) {
                    if let Some(cur) = merged.get(&ip) {
                        if dev.get("vendor").and_then(Value::as_str).unwrap_or("").is_empty() {
                            if let Some(v) = cur.get("vendor") {
                                dev.insert("vendor".into(), v.clone());
                            }
                        }
                    }
                    merged.insert(ip, dev);
                }
            }
        }
    }

    let mut devices: Vec<Value> = merged.into_values().map(Value::Object).collect();
    devices.sort_by_key(|d| {
        d.get("ip")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<Ipv4Addr>().ok())
            .map(u32::from)
            .unwrap_or(u32::MAX)
    });

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "iface": target_iface,
                "devices": devices,
                "count": devices.len()
            }))
            .unwrap_or_else(|_| "{}".into())
        );
    } else {
        println!("Arayüz: {target_iface} ({} cihaz)", devices.len());
        for d in &devices {
            println!(
                "  {:<16} {:<18} {:<12} {}",
                d.get("ip").and_then(Value::as_str).unwrap_or(""),
                d.get("mac").and_then(Value::as_str).unwrap_or(""),
                d.get("state").and_then(Value::as_str).unwrap_or(""),
                d.get("vendor").and_then(Value::as_str).unwrap_or(""),
            );
        }
    }
    0
}

pub fn run_self_check() -> i32 {
    if validate_iface("wlan0").as_deref() != Ok("wlan0")
        || validate_ipv4("192.168.1.42").as_deref() != Ok("192.168.1.42")
        || validate_rate_kbps(2048) != Ok(2048)
    {
        return 1;
    }
    if validate_iface("eth0; rm -rf /").is_ok()
        || validate_ipv4("127.0.0.1/24").is_ok()
        || validate_ipv4("::1").is_ok()
        || validate_ipv4("999.1.1.1").is_ok()
    {
        return 1;
    }
    let neigh = parse_ip_neigh_json(
        r#"[{"dst":"192.168.1.1","lladdr":"aa:bb:cc:dd:ee:ff","dev":"wlan0","state":["REACHABLE"]}]"#,
    );
    if neigh.len() != 1 || neigh[0].get("mac").and_then(Value::as_str) != Some("aa:bb:cc:dd:ee:ff") {
        return 1;
    }
    let arp = parse_arp_scan_plain("192.168.1.15\t00:11:22:33:44:55\tBoru Device\n", "wlan0");
    if arp.len() != 1 || arp[0].get("vendor").and_then(Value::as_str) != Some("Boru Device") {
        return 1;
    }
    println!("[boru-netctl] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-netctl <komut> [seçenekler]

Börü OS Yerel Ağ Keşif, Bant Genişliği (tc/nftables) ve Erişim Kontrol Yardımcısı

Komutlar:
  scan [--iface IFACE] [--json]                     Yerel ağdaki cihazları tara
  limit [--iface IFACE] --ip IP --down K --up K [--json]  IP için bant genişliği sınırı uygula
  block --ip IP [--json]                            Seçili IP erişimini engelle (nftables)
  unblock --ip IP [--json]                          Seçili IP engelini ve hız sınırını kaldır
  rules [--json]                                    Aktif kuralları listele
  reset [--json]                                    Tüm yerel ağ kurallarını temizle

Seçenekler:
  --check                                           Doğrulama ve ayrıştırıcı öz-denetimi
  -h, --help                                        Bu yardım metnini göster"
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

    let as_json = args.iter().any(|a| a == "--json");
    match args[0].as_str() {
        "scan" => cmd_scan(flag_val(&args[1..], "--iface"), as_json),
        "limit" => {
            if ffi::get_euid() != 0 {
                let msg = "Bant genişliği sınırlama root/pkexec yetkisi gerektirir.";
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg}));
                } else {
                    eprintln!("{msg}");
                }
                return 1;
            }
            let Some(ip_raw) = flag_val(&args[1..], "--ip") else {
                eprintln!("[boru-netctl] --ip gerekli");
                return 2;
            };
            let down_raw: i64 = match flag_val(&args[1..], "--down").and_then(|v| v.parse().ok()) {
                Some(v) => v,
                None => {
                    eprintln!("[boru-netctl] --down <kbps> gerekli");
                    return 2;
                }
            };
            let up_raw: i64 = match flag_val(&args[1..], "--up").and_then(|v| v.parse().ok()) {
                Some(v) => v,
                None => {
                    eprintln!("[boru-netctl] --up <kbps> gerekli");
                    return 2;
                }
            };
            let clean_iface = match flag_val(&args[1..], "--iface") {
                Some(i) => match validate_iface(i) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("[boru-netctl] {e}");
                        return 2;
                    }
                },
                None => detect_default_iface(),
            };
            let clean_ip = match validate_ipv4(ip_raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[boru-netctl] {e}");
                    return 2;
                }
            };
            let (down, up) = match (validate_rate_kbps(down_raw), validate_rate_kbps(up_raw)) {
                (Ok(d), Ok(u)) => (d, u),
                (Err(e), _) | (_, Err(e)) => {
                    eprintln!("[boru-netctl] {e}");
                    return 2;
                }
            };
            let mut rules = load_rules();
            if let Some(lims) = rules.get_mut("limits").and_then(Value::as_object_mut) {
                lims.insert(
                    clean_ip.clone(),
                    json!({"iface": clean_iface, "down_kbps": down, "up_kbps": up}),
                );
            }
            let (ok_nft, msg_nft) = apply_nft_table(&rules);
            let (ok_tc, msg_tc) = apply_tc_limits(&clean_iface, &rules);
            let ok = ok_nft && ok_tc;
            if ok {
                save_rules(&rules);
            }
            if as_json {
                println!(
                    "{}",
                    json!({"ok": ok, "ip": clean_ip, "iface": clean_iface, "down_kbps": down, "up_kbps": up, "nft": msg_nft, "tc": msg_tc})
                );
            } else {
                println!("[boru-netctl] {msg_nft} / {msg_tc}");
            }
            if ok { 0 } else { 1 }
        }
        "block" | "unblock" => {
            let unblock = args[0] == "unblock";
            if ffi::get_euid() != 0 {
                let msg = "Ağ kuralı değiştirmek root/pkexec yetkisi gerektirir.";
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg}));
                } else {
                    eprintln!("{msg}");
                }
                return 1;
            }
            let Some(ip_raw) = flag_val(&args[1..], "--ip") else {
                eprintln!("[boru-netctl] --ip gerekli");
                return 2;
            };
            let clean_ip = match validate_ipv4(ip_raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[boru-netctl] {e}");
                    return 2;
                }
            };
            let mut rules = load_rules();
            let mut blocked: BTreeSet<String> = rules
                .get("blocked")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if unblock {
                blocked.remove(&clean_ip);
                if let Some(lims) = rules.get_mut("limits").and_then(Value::as_object_mut) {
                    lims.remove(&clean_ip);
                }
            } else {
                blocked.insert(clean_ip.clone());
            }
            rules.insert(
                "blocked".into(),
                json!(blocked.into_iter().collect::<Vec<_>>()),
            );
            let (ok_nft, msg_nft) = apply_nft_table(&rules);
            if ok_nft {
                save_rules(&rules);
            }
            if as_json {
                println!(
                    "{}",
                    json!({"ok": ok_nft, "ip": clean_ip, "blocked": !unblock, "message": msg_nft})
                );
            } else {
                println!("[boru-netctl] {msg_nft}");
            }
            if ok_nft { 0 } else { 1 }
        }
        "rules" => {
            let mut rules = load_rules();
            if as_json {
                rules.insert("iface_default".into(), json!(detect_default_iface()));
                println!(
                    "{}",
                    serde_json::to_string_pretty(&Value::Object(rules))
                        .unwrap_or_else(|_| "{}".into())
                );
            } else {
                let blocked: Vec<&str> = rules
                    .get("blocked")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                println!(
                    "Engellenen IP'ler: {}",
                    if blocked.is_empty() {
                        "yok".to_string()
                    } else {
                        blocked.join(", ")
                    }
                );
                if let Some(lims) = rules.get("limits").and_then(Value::as_object) {
                    for (ip, lim) in lims {
                        println!(
                            "Limit {ip}: down={} kbps, up={} kbps ({})",
                            lim.get("down_kbps").and_then(Value::as_i64).unwrap_or(0),
                            lim.get("up_kbps").and_then(Value::as_i64).unwrap_or(0),
                            lim.get("iface").and_then(Value::as_str).unwrap_or("-")
                        );
                    }
                }
            }
            0
        }
        "reset" => {
            if ffi::get_euid() != 0 {
                let msg = "Kuralları sıfırlamak root/pkexec yetkisi gerektirir.";
                if as_json {
                    println!("{}", json!({"ok": false, "error": msg}));
                } else {
                    eprintln!("{msg}");
                }
                return 1;
            }
            let rules = load_rules();
            let mut ifaces: BTreeSet<String> = rules
                .get("limits")
                .and_then(Value::as_object)
                .map(|o| {
                    o.values()
                        .filter_map(|v| v.get("iface").and_then(Value::as_str))
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            ifaces.insert(detect_default_iface());
            if which("nft").is_some() {
                let _ = run_cmd(
                    "nft",
                    &["delete", "table", "inet", "boru_netctl"],
                    None,
                    Duration::from_secs(4),
                );
            }
            if which("tc").is_some() {
                for ifc in ifaces {
                    let _ = run_cmd(
                        "tc",
                        &["qdisc", "del", "dev", &ifc, "root"],
                        None,
                        Duration::from_secs(4),
                    );
                }
            }
            let mut empty = Map::new();
            empty.insert("limits".into(), json!({}));
            empty.insert("blocked".into(), json!([]));
            save_rules(&empty);
            let msg = "Tüm boru-netctl kuralları sıfırlandı";
            if as_json {
                println!("{}", json!({"ok": true, "message": msg}));
            } else {
                println!("{msg}");
            }
            0
        }
        other => {
            eprintln!("[boru-netctl] Bilinmeyen komut: '{other}'. Yardım için: boru-netctl --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netctl_validators_and_parsers() {
        assert_eq!(run_self_check(), 0);
        assert!(validate_rate_kbps(10).is_err());
        assert!(validate_ipv4("0.0.0.0").is_err());
        assert!(validate_ipv4("224.0.0.1").is_err());
    }
}
