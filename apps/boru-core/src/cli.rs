//! `boru` & `börü` — Börü OS v2.0 central CLI engine (sifre, gizli, gamer, yayin, hardstop,
//! doktor, checkup, kimlik, kilit, odak, pencere, anlik, kurtar, kasa, dugum, win, theme, power, drop).

use std::env;
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use chrono::Utc;
use serde_json::{json, Value};

use crate::common::{
    config_home, current_username, default_iface, has_help_flag, lookup_passwd_by_uid, random_hex,
    read_json_object, read_passwd_entries, read_trimmed, run_cmd, run_status, runtime_dir, set_dnd,
    set_idle_inhibit, which, write_json_atomic, SIGTERM, VERSION,
};
use crate::{dropd, ffi, node, power, vault, wf_ipc, win};

const GIZLI_STATE_FILE: &str = "/run/boru-gizli/state.json";

const WOLF_ART: &str = r"   /\   /\    BörüOS v2.0
  // \_/ \\   Wayfire 0.11 • Oxygen Labs Mat
 (  o   o  )  Kum Beji / RAL 7016
  \  \_/  /   0px Çerçevesiz Sistem";

/* =========================== sifre =========================== */

fn list_human_users() -> Vec<Value> {
    let mut entries = read_passwd_entries();
    entries.sort_by_key(|e| e.uid);
    let mut users = Vec::new();
    for e in entries {
        if e.uid == 0 || (1000..65534).contains(&e.uid) {
            let (rc, out, _) = run_cmd("passwd", &["-S", &e.name], None, Duration::from_secs(3));
            let mut status = "UNKNOWN".to_string();
            let mut last_change = "-".to_string();
            if rc == 0 {
                let parts: Vec<&str> = out.split_whitespace().collect();
                if parts.len() >= 2 {
                    status = parts[1].to_string();
                }
                if parts.len() >= 3 {
                    last_change = parts[2].to_string();
                }
            }
            users.push(json!({
                "uid": e.uid,
                "user": e.name,
                "home": e.home,
                "shell": e.shell,
                "status": status,
                "last_change": last_change,
            }));
        }
    }
    users
}

fn print_sifre_help() {
    println!(
        "Kullanım: boru sifre [hedef] [seçenekler]

Kullanıcı parola yönetim ve sıfırlama aracı

Konumsal argümanlar:
  hedef        Kullanıcı ID (0=tümü) veya kullanıcı adı

Seçenekler:
  --liste      Tüm yönetilebilir kullanıcıların parola durumunu listele
  --kilitle    Belirtilen hesabı kilitle (passwd -l)
  --ac         Belirtilen hesabın kilidini aç (passwd -u)
  --json       JSON çıktı üret
  -h, --help   Bu yardım metnini göster"
    );
}

fn cmd_sifre(args: &[String]) -> i32 {
    if has_help_flag(args) {
        print_sifre_help();
        return 0;
    }
    let mut target: Option<String> = None;
    let mut liste = false;
    let mut kilitle = false;
    let mut ac = false;
    let mut as_json = false;

    for a in args {
        match a.as_str() {
            "--liste" => liste = true,
            "--kilitle" => kilitle = true,
            "--ac" => ac = true,
            "--json" => as_json = true,
            s if s.starts_with('-') => {
                eprintln!("[boru sifre] Bilinmeyen seçenek: {s}");
                return 2;
            }
            s if target.is_none() => target = Some(s.to_string()),
            _ => {}
        }
    }

    if liste || target.as_deref() == Some("0") {
        if target.as_deref() == Some("0") && ffi::get_euid() != 0 && !as_json && !liste {
            println!("[boru sifre] Bilgi: UID=0 tüm kullanıcı yönetimi root yetkisiyle çalışır ('sudo boru sifre 0').");
        }
        let users = list_human_users();
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "users": users,
                    "note": "Linux /etc/shadow parolaları tek yönlü özetlenir; düz metin tutulmaz."
                }))
                .unwrap_or_else(|_| "{}".into())
            );
            return 0;
        }
        println!(
            "{:<7} {:<18} {:<10} {:<12} KABUK",
            "UID", "KULLANICI", "DURUM", "SON DEĞİŞİM"
        );
        println!("{}", "-".repeat(72));
        for u in &users {
            println!(
                "{:<7} {:<18} {:<10} {:<12} {}",
                u["uid"].as_u64().unwrap_or(0),
                u["user"].as_str().unwrap_or(""),
                u["status"].as_str().unwrap_or(""),
                u["last_change"].as_str().unwrap_or("-"),
                u["shell"].as_str().unwrap_or("")
            );
        }
        if ffi::isatty_stdin() && target.as_deref() == Some("0") && !liste {
            println!("\nNot: Linux parolaları tek yönlü hash olarak saklanır. Şifre değiştirmek için 'boru sifre <UID>' veya kilitlemek için '--kilitle' kullanın.");
        }
        return 0;
    }

    let Some(raw_target) = target else {
        print_sifre_help();
        return 0;
    };

    let target_name = if raw_target.bytes().all(|b| b.is_ascii_digit()) {
        let Ok(uid) = raw_target.parse::<u32>() else {
            eprintln!("[boru sifre] Geçersiz UID: {raw_target}");
            return 1;
        };
        match lookup_passwd_by_uid(uid) {
            Some(e) => e.name,
            None => {
                eprintln!("[boru sifre] UID bulunamadı: {uid}");
                return 1;
            }
        }
    } else {
        raw_target
    };

    let mut flag: Option<&str> = None;
    if kilitle {
        flag = Some("-l");
    } else if ac {
        flag = Some("-u");
    }

    let is_self = target_name == current_username() && flag.is_none();
    let use_direct = ffi::get_euid() == 0 || is_self;
    let mut cmd_args: Vec<String> = Vec::new();
    let prog = if use_direct {
        "passwd"
    } else {
        cmd_args.push("passwd".into());
        "sudo"
    };
    if let Some(f) = flag {
        cmd_args.push(f.into());
    }
    cmd_args.push(target_name);
    run_status(prog, &cmd_args)
}

/* =========================== gizli (radios ALWAYS ON) =========================== */

pub fn build_gizli_plan(alias: &str, hostname: &str, iface: &str) -> Value {
    // Privacy-masking plan that NEVER disables Wi-Fi or Bluetooth radios.
    json!({
        "radios_kept_on": true,
        "wifi_radio_disabled": false,
        "bt_radio_disabled": false,
        "transient_hostname": hostname,
        "bluetooth_alias": alias,
        "bluetooth_cmds": [
            ["bluetoothctl", "discoverable", "off"],
            ["bluetoothctl", "pairable", "off"],
            ["bluetoothctl", "system-alias", alias],
        ],
        "nftables_table": "inet boru_gizli",
        "services_stopped": ["avahi-daemon.service"],
        "daemons_stopped": ["boru-koprud"],
        "nm_privacy_settings": {
            "802-11-wireless.cloned-mac-address": "random",
            "ipv4.dhcp-send-hostname": "no",
            "ipv6.ip6-privacy": "2",
            "ipv6.addr-gen-mode": "stable-privacy",
        },
        "default_iface": iface,
    })
}

fn apply_nft_stealth() -> (bool, String) {
    let ruleset = "
table inet boru_gizli {
  chain input {
    type filter hook input priority 0; policy drop;
    iifname \"lo\" accept
    ct state established,related accept
  }
  chain forward {
    type filter hook forward priority 0; policy drop;
  }
  chain output {
    type filter hook output priority 0; policy accept;
  }
}
";
    let _ = run_cmd(
        "nft",
        &["delete", "table", "inet", "boru_gizli"],
        None,
        Duration::from_secs(3),
    );
    let (rc, _, err) = run_cmd("nft", &["-f", "-"], Some(ruleset), Duration::from_secs(4));
    (rc == 0, err.trim().to_string())
}

pub fn stop_rotator_verified(pid: i32) -> bool {
    if pid <= 1 || pid as u32 == std::process::id() {
        return false;
    }
    let cmdline_path = format!("/proc/{pid}/cmdline");
    let Ok(raw) = fs::read(&cmdline_path) else {
        return false;
    };
    let cmdline = String::from_utf8_lossy(&raw);
    let is_ours = cmdline.contains("_rotate-worker")
        && (cmdline.contains("boru") || cmdline.contains("boru_cli.py"));
    if is_ours {
        return ffi::kill_pid(pid, SIGTERM);
    }
    false
}

fn gizli_state_file() -> PathBuf {
    let sys_path = PathBuf::from(GIZLI_STATE_FILE);
    let probe_dir = sys_path
        .parent()
        .filter(|p| p.exists())
        .unwrap_or_else(|| Path::new("/run"));
    let writable = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(probe_dir.join(format!(".boru-probe-{}", std::process::id())))
        .map(|_| {
            let _ = fs::remove_file(probe_dir.join(format!(".boru-probe-{}", std::process::id())));
            true
        })
        .unwrap_or(false);
    if writable {
        sys_path
    } else {
        runtime_dir().join("boru-gizli-state.json")
    }
}

fn cmd_gizli(args: &[String]) -> i32 {
    if has_help_flag(args) {
        println!(
            "Kullanım: boru gizli [ac|kapat|yenile|durum] [--rotasyon <dk>] [--dry-run] [--json]\n\
             Wi-Fi ve BT radyolarını KAPATMADAN ağ/kimlik gizleme ve döndürme kalkanı."
        );
        return 0;
    }

    let mut action: Option<String> = None;
    let mut rotasyon: i64 = 0;
    let mut rotate_worker: i64 = 0;
    let mut dry_run = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dry-run" => dry_run = true,
            "--json" => as_json = true,
            "--rotasyon" => {
                rotasyon = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                i += 1;
            }
            "--_rotate-worker" => {
                rotate_worker = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                i += 1;
            }
            s if s.starts_with("--rotasyon=") => {
                rotasyon = s.strip_prefix("--rotasyon=").and_then(|v| v.parse().ok()).unwrap_or(0);
            }
            s if s.starts_with("--_rotate-worker=") => {
                rotate_worker = s
                    .strip_prefix("--_rotate-worker=")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
            }
            s if !s.starts_with('-') && action.is_none() => action = Some(s.to_string()),
            other => {
                eprintln!("[boru gizli] Geçersiz argüman: {other}");
                return 2;
            }
        }
        i += 1;
    }

    let state_file = gizli_state_file();
    if rotate_worker > 0 {
        let interval = Duration::from_secs((rotate_worker * 60).max(60) as u64);
        loop {
            thread::sleep(interval);
            let st = read_json_object(&state_file);
            if !st.get("active").and_then(Value::as_bool).unwrap_or(false) {
                return 0;
            }
            let _ = cmd_gizli(&["yenile".to_string()]);
        }
    }

    let act = action.as_deref().unwrap_or("durum");
    if !matches!(act, "ac" | "kapat" | "yenile" | "durum") {
        eprintln!("[boru gizli] Geçersiz eylem: '{act}' (ac, kapat, yenile veya durum olmalı)");
        return 2;
    }

    if act == "durum" {
        let st = read_json_object(&state_file);
        let active = st.get("active").and_then(Value::as_bool).unwrap_or(false);
        let payload = json!({
            "active": active,
            "radios_kept_on": true,
            "transient_hostname": st.get("transient_hostname").and_then(Value::as_str).unwrap_or(""),
            "bluetooth_alias": st.get("bluetooth_alias").and_then(Value::as_str).unwrap_or(""),
            "rotation_min": st.get("rotation_min").and_then(Value::as_i64).unwrap_or(0),
            "rotator_pid": st.get("rotator_pid").and_then(Value::as_i64).unwrap_or(0),
            "default_iface": default_iface(),
            "nft_table_present": active,
        });
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
            );
        } else {
            println!(
                "BörüGizli: {} (Wi-Fi & BT radyoları AÇIK tutulur)",
                if active { "AKTİF" } else { "PASİF" }
            );
            if active {
                println!(
                    "  Geçici makine adı : {}",
                    payload["transient_hostname"].as_str().unwrap_or("")
                );
                println!(
                    "  BT takma adı      : {}",
                    payload["bluetooth_alias"].as_str().unwrap_or("")
                );
                println!(
                    "  Arayüz            : {}",
                    payload["default_iface"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("-")
                );
                let rmin = payload["rotation_min"].as_i64().unwrap_or(0);
                if rmin > 0 {
                    println!("  Döndürme aralığı  : {rmin} dk");
                }
                println!("  Gelen paketler    : nftables DROP (avahi & boru-koprud durduruldu)");
            }
        }
        return 0;
    }

    if act == "ac" || act == "yenile" {
        let new_host = format!("node-{}", random_hex(3));
        let new_bt = format!("BT-{}", random_hex(3));
        let iface = default_iface();
        let plan = build_gizli_plan(&new_bt, &new_host, &iface);
        if dry_run {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "dry_run": true,
                        "action": act,
                        "rotation_min": rotasyon,
                        "plan": plan,
                    }))
                    .unwrap_or_else(|_| "{}".into())
                );
            } else {
                println!("[boru gizli --dry-run] Wi-Fi ve BT kapatılmadan uygulanacak gizlilik planı:");
                println!("  Geçici makine adı : {new_host}");
                println!("  BT takma adı      : {new_bt} (discoverable off, pairable off)");
                println!("  nftables tablosu  : inet boru_gizli (gelen tüm bağlantılar DROP)");
                println!("  NM gizlilik       : random MAC, dhcp-send-hostname=no, ipv6 privacy=2");
                println!("  Durdurulan yayın  : avahi-daemon, boru-koprud");
                if rotasyon > 0 {
                    println!("  Döndürme işçisi   : her {rotasyon} dk");
                }
            }
            return 0;
        }

        let mut prev = read_json_object(&state_file);
        if !prev.get("active").and_then(Value::as_bool).unwrap_or(false) {
            let (_, old_hn, _) = run_cmd("hostname", &[], None, Duration::from_secs(2));
            prev.clear();
            prev.insert("active".into(), Value::Bool(true));
            prev.insert("orig_hostname".into(), json!(old_hn.trim()));
            prev.insert("rotation_min".into(), json!(rotasyon));
            prev.insert("started_at".into(), json!(Utc::now().timestamp()));
        }
        prev.insert("active".into(), Value::Bool(true));
        prev.insert("transient_hostname".into(), json!(new_host));
        prev.insert("bluetooth_alias".into(), json!(new_bt));
        let cur_rot = prev.get("rotation_min").and_then(Value::as_i64).unwrap_or(0);
        prev.insert(
            "rotation_min".into(),
            json!(if rotasyon > 0 { rotasyon } else { cur_rot }),
        );

        if which("hostnamectl").is_some() {
            let _ = run_cmd(
                "hostnamectl",
                &["set-hostname", "--transient", &new_host],
                None,
                Duration::from_secs(3),
            );
        }
        if which("bluetoothctl").is_some() {
            let _ = run_cmd("bluetoothctl", &["discoverable", "off"], None, Duration::from_secs(3));
            let _ = run_cmd("bluetoothctl", &["pairable", "off"], None, Duration::from_secs(3));
            let _ = run_cmd("bluetoothctl", &["system-alias", &new_bt], None, Duration::from_secs(3));
        }
        if which("systemctl").is_some() {
            let _ = run_cmd(
                "systemctl",
                &["stop", "avahi-daemon.service"],
                None,
                Duration::from_secs(4),
            );
        }
        let _ = run_cmd("pkill", &["-f", "boru-koprud"], None, Duration::from_secs(2));

        if which("nmcli").is_some() {
            let (rc_c, out_c, _) = run_cmd(
                "nmcli",
                &["-t", "-f", "NAME,TYPE,DEVICE", "con", "show", "--active"],
                None,
                Duration::from_secs(3),
            );
            if rc_c == 0 {
                let mut saved_cons: Vec<String> = prev
                    .get("nm_connections")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                for line in out_c.lines() {
                    let parts: Vec<&str> = line.split(':').collect();
                    if parts.len() >= 2
                        && matches!(parts[1], "802-11-wireless" | "802-3-ethernet")
                    {
                        let cname = parts[0];
                        if !saved_cons.iter().any(|c| c == cname) {
                            saved_cons.push(cname.to_string());
                        }
                        let _ = run_cmd(
                            "nmcli",
                            &[
                                "con",
                                "mod",
                                cname,
                                "ipv4.dhcp-send-hostname",
                                "no",
                                "ipv6.ip6-privacy",
                                "2",
                                "ipv6.addr-gen-mode",
                                "stable-privacy",
                            ],
                            None,
                            Duration::from_secs(3),
                        );
                        if parts[1] == "802-11-wireless" {
                            let _ = run_cmd(
                                "nmcli",
                                &[
                                    "con",
                                    "mod",
                                    cname,
                                    "802-11-wireless.cloned-mac-address",
                                    "random",
                                ],
                                None,
                                Duration::from_secs(3),
                            );
                        }
                        let _ = run_cmd("nmcli", &["con", "up", cname], None, Duration::from_secs(8));
                    }
                }
                prev.insert("nm_connections".into(), json!(saved_cons));
            }
        }
        if which("nft").is_some() {
            let _ = apply_nft_stealth();
        }

        if act == "ac" {
            if let Some(old_pid) = prev.get("rotator_pid").and_then(Value::as_i64) {
                stop_rotator_verified(old_pid as i32);
                prev.remove("rotator_pid");
            }
            if rotasyon > 0 {
                if let Ok(exe) = env::current_exe() {
                    let is_multicall = exe.file_name().and_then(|n| n.to_str()) == Some("boru-core");
                    let mut cmd = Command::new(&exe);
                    if is_multicall {
                        cmd.arg("boru");
                    }
                    cmd.args(["gizli", "--_rotate-worker", &rotasyon.to_string()])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    if let Ok(ch) = cmd.spawn() {
                        prev.insert("rotator_pid".into(), json!(ch.id()));
                    }
                }
            }
        }

        let _ = write_json_atomic(&state_file, &Value::Object(prev));
        println!(
            "[boru gizli] {}: host={new_host}, bt={new_bt} (Wi-Fi/BT açık)",
            if act == "yenile" {
                "Yenilendi"
            } else {
                "Etkinleştirildi"
            }
        );
        return 0;
    }

    // kapat
    if dry_run {
        println!("[boru gizli --dry-run] Kalkan kaldırılacak, önceki makine adı/BT/NM/avahi ayarları geri yüklenecek.");
        return 0;
    }
    let st = read_json_object(&state_file);
    if let Some(pid) = st.get("rotator_pid").and_then(Value::as_i64) {
        stop_rotator_verified(pid as i32);
    }
    if which("nft").is_some() {
        let _ = run_cmd(
            "nft",
            &["delete", "table", "inet", "boru_gizli"],
            None,
            Duration::from_secs(3),
        );
    }
    let orig_hn = st
        .get("orig_hostname")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !orig_hn.is_empty() {
        if which("hostnamectl").is_some() {
            let _ = run_cmd(
                "hostnamectl",
                &["set-hostname", "--transient", orig_hn],
                None,
                Duration::from_secs(3),
            );
        }
        if which("bluetoothctl").is_some() {
            let _ = run_cmd("bluetoothctl", &["system-alias", orig_hn], None, Duration::from_secs(3));
        }
    }
    if which("nmcli").is_some() {
        if let Some(cons) = st.get("nm_connections").and_then(Value::as_array) {
            for c in cons.iter().filter_map(Value::as_str) {
                let _ = run_cmd(
                    "nmcli",
                    &[
                        "con",
                        "mod",
                        c,
                        "ipv4.dhcp-send-hostname",
                        "yes",
                        "802-11-wireless.cloned-mac-address",
                        "preserve",
                    ],
                    None,
                    Duration::from_secs(3),
                );
            }
        }
    }
    if which("systemctl").is_some() {
        let _ = run_cmd(
            "systemctl",
            &["start", "avahi-daemon.service"],
            None,
            Duration::from_secs(4),
        );
    }
    let _ = fs::remove_file(&state_file);
    println!("[boru gizli] Kapatıldı; ağ kimliği ve yerel servisler normale döndü.");
    0
}

/* =========================== gamer =========================== */

fn ac_online() -> bool {
    let st = power::get_status_value();
    st.pointer("/power/ac_online")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn cmd_gamer(args: &[String]) -> i32 {
    let (main_args, wrap_cmd) = match args.iter().position(|a| a == "--") {
        Some(idx) => (&args[..idx], &args[idx + 1..]),
        None => (args, &[][..]),
    };
    if has_help_flag(main_args) {
        println!(
            "Kullanım: boru gamer [ac|kapat|durum] [--dry-run] [--json] [-- komut...]\n\
             Oyun & DND modu (Turbo/Balanced + Wayfire düşük gecikme + MangoHud/GameMode)."
        );
        return 0;
    }

    let mut action: Option<&str> = None;
    let mut dry_run = false;
    let mut as_json = false;
    for a in main_args {
        match a.as_str() {
            "--dry-run" => dry_run = true,
            "--json" => as_json = true,
            s if !s.starts_with('-') && action.is_none() => action = Some(s),
            other => {
                eprintln!("[boru gamer] Geçersiz seçenek: {other}");
                return 2;
            }
        }
    }
    let act = action.unwrap_or("durum");
    if !matches!(act, "ac" | "kapat" | "durum") {
        eprintln!("[boru gamer] Geçersiz eylem: '{act}' (ac, kapat veya durum olmalı)");
        return 2;
    }

    let sf = runtime_dir().join("boru-gamer.json");
    if act == "durum" && wrap_cmd.is_empty() {
        let st = read_json_object(&sf);
        let active = st.get("active").and_then(Value::as_bool).unwrap_or(false);
        let payload = json!({
            "active": active,
            "profile_applied": st.get("profile_applied").and_then(Value::as_str).unwrap_or(""),
            "saved_profile": st.get("saved_profile").and_then(Value::as_str).unwrap_or(""),
        });
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
            );
        } else {
            println!("BörüGamer: {}", if active { "AKTİF" } else { "PASİF" });
        }
        return 0;
    }

    let enable = |dr: bool| {
        let cur_p = power::get_status_value();
        let prev_prof = cur_p
            .get("profile")
            .and_then(Value::as_str)
            .unwrap_or("balanced")
            .to_string();
        let target_prof = if ac_online() { "turbo" } else { "balanced" };
        if !dr {
            let _ = write_json_atomic(
                &sf,
                &json!({
                    "active": true,
                    "saved_profile": prev_prof,
                    "profile_applied": target_prof,
                    "started_at": Utc::now().timestamp(),
                }),
            );
            set_dnd(true);
            set_idle_inhibit(true);
            let _ = power::run_cli(&["set".into(), target_prof.into()]);
            let _ = wf_ipc::ipc_call(
                "wayfire/set-option",
                Some(json!({"option": "animate/duration", "value": "0ms circle"})),
                Duration::from_secs(2),
            );
        }
        println!(
            "[boru gamer] {}Aktif: DND=açık, idle=engelli, güç={target_prof}, blur/animate=kapalı",
            if dr { "(dry-run) " } else { "" }
        );
    };

    let disable = |dr: bool| {
        let st = read_json_object(&sf);
        let prev_prof = st
            .get("saved_profile")
            .and_then(Value::as_str)
            .unwrap_or("balanced")
            .to_string();
        if !dr {
            set_dnd(false);
            set_idle_inhibit(false);
            let _ = power::run_cli(&["set".into(), prev_prof.clone()]);
            let _ = wf_ipc::ipc_call(
                "wayfire/set-option",
                Some(json!({"option": "animate/duration", "value": "200ms circle"})),
                Duration::from_secs(2),
            );
            let _ = fs::remove_file(&sf);
        }
        println!(
            "[boru gamer] {}Kapatıldı: DND/idle/animasyon/güç ({prev_prof}) geri yüklendi",
            if dr { "(dry-run) " } else { "" }
        );
    };

    if !wrap_cmd.is_empty() {
        enable(dry_run);
        let mut launch: Vec<String> = Vec::new();
        if which("gamemoderun").is_some() {
            launch.push("gamemoderun".into());
        }
        launch.extend(wrap_cmd.iter().cloned());
        if dry_run {
            println!("[boru gamer --dry-run] Çalıştırılacak: {}", launch.join(" "));
            disable(true);
            return 0;
        }
        let rc = Command::new(&launch[0])
            .args(&launch[1..])
            .env("MANGOHUD", "1")
            .status()
            .ok()
            .and_then(|s| s.code())
            .unwrap_or(1);
        disable(false);
        return rc;
    }

    if act == "ac" {
        enable(dry_run);
    } else {
        disable(dry_run);
    }
    0
}

/* =========================== yayin =========================== */

fn cmd_yayin(args: &[String]) -> i32 {
    if has_help_flag(args) {
        println!(
            "Kullanım: boru yayin [ac|kapat|durum] [--limit <Mbps>] [--dry-run] [--json]\n\
             Yayın modu: indirmeleri kısıtlar, DND & kilit engeli açar, mağaza güncellemesini duraklatır."
        );
        return 0;
    }
    let mut action: Option<&str> = None;
    let mut limit_mbps: f64 = 8.0;
    let mut dry_run = false;
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dry-run" => dry_run = true,
            "--json" => as_json = true,
            "--limit" => {
                limit_mbps = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(8.0);
                i += 1;
            }
            s if s.starts_with("--limit=") => {
                limit_mbps = s
                    .strip_prefix("--limit=")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(8.0);
            }
            s if !s.starts_with('-') && action.is_none() => action = Some(s),
            other => {
                eprintln!("[boru yayin] Geçersiz seçenek: {other}");
                return 2;
            }
        }
        i += 1;
    }
    let act = action.unwrap_or("durum");
    if !matches!(act, "ac" | "kapat" | "durum") {
        eprintln!("[boru yayin] Geçersiz eylem: '{act}' (ac, kapat veya durum olmalı)");
        return 2;
    }

    let sf = runtime_dir().join("boru-yayin.json");
    let pause_file = runtime_dir().join("boru-store-pause");

    if act == "durum" {
        let st = read_json_object(&sf);
        let active = st.get("active").and_then(Value::as_bool).unwrap_or(false);
        let payload = json!({
            "active": active,
            "limit_mbps": st.get("limit_mbps").and_then(Value::as_f64).unwrap_or(0.0),
            "iface": st.get("iface").and_then(Value::as_str).unwrap_or(""),
        });
        if as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
            );
        } else if active {
            println!(
                "BörüYayın: AKTİF (indirme sınırı: {} Mbps @ {})",
                payload["limit_mbps"],
                payload["iface"].as_str().unwrap_or("")
            );
        } else {
            println!("BörüYayın: PASİF");
        }
        return 0;
    }

    if act == "ac" {
        let raw_ifc = default_iface();
        let iface = if raw_ifc.is_empty() {
            "wlan0".to_string()
        } else {
            raw_ifc
        };
        let limit = limit_mbps.max(0.5);
        let rate_str = format!("{limit}mbit");
        let tc_cmds = vec![
            vec!["tc".into(), "qdisc".into(), "replace".into(), "dev".into(), iface.clone(), "handle".into(), "ffff:".into(), "ingress".into()],
            vec![
                "tc".into(), "filter".into(), "add".into(), "dev".into(), iface.clone(),
                "parent".into(), "ffff:".into(), "protocol".into(), "all".into(), "u32".into(),
                "match".into(), "u32".into(), "0".into(), "0".into(), "police".into(),
                "rate".into(), rate_str, "burst".into(), "512k".into(), "drop".into(),
                "flowid".into(), ":1".into(),
            ],
        ];
        if dry_run {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "dry_run": true,
                        "iface": iface,
                        "limit_mbps": limit,
                        "tc_cmds": tc_cmds,
                    }))
                    .unwrap_or_else(|_| "{}".into())
                );
            } else {
                println!(
                    "[boru yayin --dry-run] DND=açık, idle=engelli, boru-store=duraklatıldı, indirme sınırı={limit} Mbps ({iface})"
                );
            }
            return 0;
        }
        set_dnd(true);
        set_idle_inhibit(true);
        let _ = fs::create_dir_all(runtime_dir());
        let _ = fs::write(&pause_file, "1\n");
        if which("tc").is_some() {
            let _ = crate::common::run_cmd_owned(&tc_cmds[0], None, Duration::from_secs(3));
            let _ = crate::common::run_cmd_owned(&tc_cmds[1], None, Duration::from_secs(3));
        }
        let _ = write_json_atomic(
            &sf,
            &json!({"active": true, "limit_mbps": limit, "iface": iface, "started_at": Utc::now().timestamp()}),
        );
        println!(
            "[boru yayin] Aktif: indirme sınırı={limit} Mbps ({iface}), DND ve mağaza duraklatma etkin"
        );
        return 0;
    }

    // kapat
    let st = read_json_object(&sf);
    let saved_ifc = st.get("iface").and_then(Value::as_str).unwrap_or("");
    let iface = if !saved_ifc.is_empty() {
        saved_ifc.to_string()
    } else {
        default_iface()
    };
    if dry_run {
        println!("[boru yayin --dry-run] tc kuralı kaldırılacak, mağaza ve DND normale dönecek.");
        return 0;
    }
    if which("tc").is_some() && !iface.is_empty() {
        let _ = run_cmd(
            "tc",
            &["qdisc", "del", "dev", &iface, "ingress"],
            None,
            Duration::from_secs(3),
        );
    }
    let _ = fs::remove_file(&pause_file);
    set_dnd(false);
    set_idle_inhibit(false);
    let _ = fs::remove_file(&sf);
    println!("[boru yayin] Kapatıldı; indirme kısıtı ve yayın kilidi kaldırıldı.");
    0
}

/* =========================== hardstop (native C11 libpam) =========================== */

fn cmd_hardstop(args: &[String]) -> i32 {
    if has_help_flag(args) {
        println!(
            "Kullanım: boru hardstop [şifre] [--reboot] [--dry-run]\n\
             Parola doğrulamalı zorla kapatma / yeniden başlatma (native C11 libpam)."
        );
        return 0;
    }

    let mut cli_pw: Option<String> = None;
    let mut reboot = false;
    let mut dry_run = false;
    for a in args {
        match a.as_str() {
            "--reboot" => reboot = true,
            "--dry-run" => dry_run = true,
            s if s.starts_with('-') => {
                eprintln!("[boru hardstop] Bilinmeyen seçenek: {s}");
                return 2;
            }
            s if cli_pw.is_none() => cli_pw = Some(s.to_string()),
            _ => {}
        }
    }

    let user = current_username();
    let pw = if let Some(p) = cli_pw {
        eprintln!(
            "[boru hardstop] Uyarı: Parolayı komut satırında vermek kabuk geçmişine düşebilir; boş bırakmanız önerilir."
        );
        p
    } else if ffi::isatty_stdin() {
        ffi::read_password_tty(&format!("[boru hardstop] {user} parolası: "))
            .unwrap_or_default()
    } else {
        let mut line = String::new();
        let _ = std::io::stdin().lock().read_line(&mut line);
        line.trim_end_matches(&['\r', '\n'][..]).to_string()
    };

    if pw.is_empty() {
        eprintln!("[boru hardstop] Doğrulama reddedildi (yanlış veya boş parola).");
        return 1;
    }
    if !ffi::pam_verify(&user, &pw) {
        eprintln!("[boru hardstop] Hata: Parola doğrulanamadı, zorla kapatma iptal edildi.");
        return 1;
    }

    let action = if reboot { "reboot" } else { "poweroff" };
    if dry_run {
        println!(
            "[boru hardstop --dry-run] Parola doğrulandı; çalıştırılacak: sync && systemctl {action} --force --force"
        );
        return 0;
    }

    ffi::sync_fs();
    run_status(
        "systemctl",
        &[action.into(), "--force".into(), "--force".into()],
    )
}

/* =========================== doktor & checkup =========================== */

pub fn collect_diagnostics() -> Vec<Value> {
    let mut checks = Vec::new();
    let mut add = |cid: &str, name: &str, ok: bool, detail: String, fixable: bool| {
        checks.push(json!({
            "id": cid,
            "name": name,
            "ok": ok,
            "detail": detail,
            "fixable": fixable,
        }));
    };

    let wf_ini = config_home().join("wayfire.ini");
    let sys_wf_ini = PathBuf::from("/etc/boru-os/wayfire/wayfire.ini");
    add(
        "wayfire_cfg",
        "Wayfire Yapılandırması",
        wf_ini.is_file() || sys_wf_ini.is_file(),
        if wf_ini.is_file() {
            wf_ini.to_string_lossy().into_owned()
        } else {
            sys_wf_ini.to_string_lossy().into_owned()
        },
        !wf_ini.is_file() && sys_wf_ini.is_file(),
    );

    let wf_sock_ok = wf_ipc::socket_path().is_some();
    let wf_sock_detail = env::var("WAYFIRE_SOCKET")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "kapalı/oturum dışı".to_string());
    add("wayfire_ipc", "Wayfire IPC Soketi", wf_sock_ok, wf_sock_detail, false);

    let pam_ok = Path::new("/etc/pam.d/boru-lock").is_file();
    add(
        "pam_lock",
        "BörüKilit PAM (/etc/pam.d/boru-lock)",
        pam_ok,
        if pam_ok { "mevcut" } else { "eksik" }.to_string(),
        false,
    );

    add(
        "boru_core",
        "boru-core Yerel Rust Motoru",
        true,
        format!("v{VERSION} (19 applet)"),
        false,
    );

    let mut bat_vals = Vec::new();
    if let Ok(rd) = fs::read_dir("/sys/class/power_supply") {
        for e in rd.filter_map(Result::ok).map(|e| e.path()) {
            if e.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("BAT"))
                .unwrap_or(false)
            {
                if let Some(v) = read_trimmed(&e.join("charge_control_end_threshold")) {
                    bat_vals.push(v);
                }
            }
        }
    }
    if !bat_vals.is_empty() {
        let all_80 = bat_vals.iter().all(|v| v == "80");
        add(
            "battery_limit",
            "Batarya %80 Sınırı",
            all_80,
            bat_vals.join(","),
            false,
        );
    } else {
        add(
            "battery_limit",
            "Batarya %80 Sınırı",
            true,
            "batarya yok / masaüstü".to_string(),
            false,
        );
    }

    let has_systemd = std::path::Path::new("/run/systemd/system").is_dir() && which("systemctl").is_some();
    for svc in ["NetworkManager", "bluetooth", "boru-powerd"] {
        if has_systemd {
            let unit = format!("{svc}.service");
            let (rc, out, _) = run_cmd("systemctl", &["is-active", &unit], None, Duration::from_secs(2));
            let det = if out.trim().is_empty() {
                "pasif".to_string()
            } else {
                out.trim().to_string()
            };
            add(&format!("svc_{svc}"), &format!("Servis: {svc}"), rc == 0, det, false);
        } else {
            add(
                &format!("svc_{svc}"),
                &format!("Servis: {svc}"),
                true,
                "systemd yok".to_string(),
                false,
            );
        }
    }

    let stale_lock = runtime_dir().join("boru-lock.lock");
    let stale_bad = stale_lock.exists()
        && fs::metadata(&stale_lock).map(|m| m.len() > 1024).unwrap_or(false);
    add(
        "stale_lock",
        "Bayat Kilit Dosyası",
        !stale_bad,
        "temiz".to_string(),
        stale_lock.exists(),
    );

    let cam_cnt = fs::read_dir("/dev")
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_str()
                .map(|n| n.starts_with("video"))
                .unwrap_or(false)
        })
        .count();
    add(
        "boruyuz_cam",
        "BörüYüz Kamera",
        true,
        if cam_cnt > 0 {
            format!("{cam_cnt} cihaz")
        } else {
            "kamera yok (parola modu)".to_string()
        },
        false,
    );

    let free_bytes = ffi::statvfs_avail_bytes(Path::new("/"));
    let free_gb = free_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    add(
        "disk_free",
        "Kök Disk Boş Alanı",
        free_gb >= 2.0,
        format!("{free_gb:.1} GB boş"),
        false,
    );

    checks
}

fn cmd_doktor(args: &[String]) -> i32 {
    if has_help_flag(args) {
        println!("Kullanım: boru doktor [--fix] [--json]\nSistemsel sorun tespiti ve güvenli otomatik onarım.");
        return 0;
    }
    let fix = args.iter().any(|a| a == "--fix");
    let as_json = args.iter().any(|a| a == "--json");

    let mut fixed: Vec<String> = Vec::new();
    if fix {
        let wf_ini = config_home().join("wayfire.ini");
        let sys_wf_ini = PathBuf::from("/etc/boru-os/wayfire/wayfire.ini");
        if !wf_ini.is_file() && sys_wf_ini.is_file() {
            if let Some(p) = wf_ini.parent() {
                let _ = fs::create_dir_all(p);
            }
            if fs::copy(&sys_wf_ini, &wf_ini).is_ok() {
                fixed.push("wayfire.ini kullanıcı dizinine kopyalandı".to_string());
            }
        }
    }
    let checks = collect_diagnostics();
    let issues = checks
        .iter()
        .filter(|c| !c["ok"].as_bool().unwrap_or(false))
        .count();

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": issues == 0,
                "checks": checks,
                "issues": issues,
                "fixed": fixed,
            }))
            .unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    println!(
        "BörüDoktor v{VERSION} — {} denetim, {issues} uyarı",
        checks.len()
    );
    for c in &checks {
        let tag = if c["ok"].as_bool().unwrap_or(false) {
            "OK "
        } else {
            "WARN"
        };
        println!(
            "  [{tag}] {:<38} {}",
            c["name"].as_str().unwrap_or(""),
            c["detail"].as_str().unwrap_or("")
        );
    }
    for fx in &fixed {
        println!("  [FIX ] {fx}");
    }
    0
}

fn cmd_checkup(args: &[String]) -> i32 {
    if has_help_flag(args) {
        println!("Kullanım: boru checkup [--json]\nSistem durumu ve sağlık puanı testi (0–100).");
        return 0;
    }
    let as_json = args.iter().any(|a| a == "--json");
    let checks = collect_diagnostics();
    let passed = checks
        .iter()
        .filter(|c| c["ok"].as_bool().unwrap_or(false))
        .count();
    let total = checks.len().max(1);
    let score = ((passed as f64 / total as f64) * 100.0).round() as u32;

    let mut mem_total_gb = 0.0_f64;
    let mut mem_avail_gb = 0.0_f64;
    if let Ok(raw) = fs::read_to_string("/proc/meminfo") {
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
                    mem_total_gb = kb / (1024.0 * 1024.0);
                }
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
                    mem_avail_gb = kb / (1024.0 * 1024.0);
                }
            }
        }
    }

    let payload = json!({
        "version": "BoruOS v2.0",
        "score": score,
        "passed": passed,
        "total": checks.len(),
        "ram_total_gb": (mem_total_gb * 100.0).round() / 100.0,
        "ram_avail_gb": (mem_avail_gb * 100.0).round() / 100.0,
        "checks": checks,
    });
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    println!(
        "BörüCheckup — Sağlık Puanı: {score}/100 ({passed}/{} geçti)",
        checks.len()
    );
    println!("  RAM: {mem_avail_gb:.1} GB boş / {mem_total_gb:.1} GB toplam");
    for c in &checks {
        let mark = if c["ok"].as_bool().unwrap_or(false) {
            "+"
        } else {
            "!"
        };
        println!(
            "  [{mark}] {}: {}",
            c["name"].as_str().unwrap_or(""),
            c["detail"].as_str().unwrap_or("")
        );
    }
    0
}

/* =========================== kimlik / odak / pencere / win / help =========================== */

fn cmd_kimlik() -> i32 {
    let rel = read_trimmed(Path::new("/etc/boru-os/release"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "BoruOS v2.0".to_string());
    let (sysname, release) = ffi::uname_info();
    let theme = if which("boru-theme").is_some() {
        let (_, out, _) = run_cmd("boru-theme", &["get"], None, Duration::from_secs(2));
        let t = out.trim();
        if t.is_empty() {
            "light".to_string()
        } else {
            t.to_string()
        }
    } else {
        crate::web::read_active_theme()
    };
    let pwr = power::get_status_value();
    let prof = pwr
        .get("profile")
        .and_then(Value::as_str)
        .unwrap_or("balanced");

    println!("{WOLF_ART}");
    println!("\n  Sürüm     : {rel}");
    println!("  Çekirdek  : {sysname} {release}");
    println!("  Kompozitör: Wayfire 0.11 (5×1 çalışma alanı)");
    println!(
        "  Tema      : {theme} ({})",
        if theme == "dark" {
            "RAL 7016"
        } else {
            "Kum Beji"
        }
    );
    println!("  Güç       : {prof}");
    0
}

fn cmd_odak(args: &[String]) -> i32 {
    if has_help_flag(args) {
        println!("Kullanım: boru odak [<dakika>|kapat|durum]");
        return 0;
    }
    let act = args.first().map(String::as_str).unwrap_or("durum");
    let sf = runtime_dir().join("boru-odak.json");
    if act == "kapat" {
        set_dnd(false);
        let _ = fs::remove_file(&sf);
        println!("[boru odak] Odak modu kapatıldı.");
        return 0;
    }
    if act == "durum" {
        let st = read_json_object(&sf);
        let active = st.get("active").and_then(Value::as_bool).unwrap_or(false);
        println!("BörüOdak: {}", if active { "AKTİF" } else { "PASİF" });
        return 0;
    }
    let mins: u32 = act.parse().unwrap_or(25);
    set_dnd(true);
    let _ = write_json_atomic(
        &sf,
        &json!({"active": true, "minutes": mins, "started_at": Utc::now().timestamp()}),
    );
    println!("[boru odak] {mins} dakikalık odak modu açıldı (DND etkin).");
    0
}

fn cmd_pencere(args: &[String]) -> i32 {
    if has_help_flag(args) {
        println!("Kullanım: boru pencere [liste|expo|scale|alan <1-5>|blur <ac|kapat>]");
        return 0;
    }
    let sub = args.first().map(String::as_str).unwrap_or("liste");
    match sub {
        "liste" => wf_ipc::run(&["list-views".into()]),
        "expo" => wf_ipc::run(&["toggle-expo".into()]),
        "scale" => wf_ipc::run(&["toggle-scale".into()]),
        "alan" if args.len() >= 2 => wf_ipc::run(&["focus-workspace".into(), args[1].clone()]),
        "blur" if args.len() >= 2 => {
            let val = if args[1] == "kapat" { "0" } else { "3" };
            wf_ipc::run(&[
                "set-option".into(),
                "blur/kawase_iterations".into(),
                val.into(),
            ])
        }
        _ => {
            println!("Kullanım: boru pencere [liste|expo|scale|alan <1-5>|blur <ac|kapat>]");
            0
        }
    }
}

fn cmd_win_dispatch(args: &[String]) -> i32 {
    let has_pwsh = which("pwsh").is_some() || Path::new("/opt/microsoft/powershell/7/pwsh").is_file();
    let sub = args.first().map(String::as_str).unwrap_or("");
    match sub {
        "" => {
            if has_pwsh {
                win::run_wincmd(&["pwsh".into()])
            } else {
                win::run_wincmd(&["cmd".into()])
            }
        }
        "-h" | "--help" | "help" => {
            println!(
                "Kullanım: börü win [alt-komut]\n  \
                 (boş)          Sanal C:\\ ortamında PowerShell (pwsh) veya cmd oturumu açar\n  \
                 pwsh [...]     boru-wincmd pwsh oturumu başlatır\n  \
                 cmd [...]      boru-wincmd cmd oturumu başlatır\n  \
                 env [...]      Sanal C:\\ (%APPDATA%, %USERPROFILE%, %PATH%) değişkenlerini yazdırır\n  \
                 build [...]    mingw-w64 ile Windows .exe/.dll derler\n  \
                 paths [...]    Sanal C:\\ ve Dual-Boot Windows yol haritasını gösterir\n  \
                 prefixes       Mevcut BörüWin prefixlerini listeler\n  \
                 status         BörüWin araç durumunu gösterir\n  \
                 run <exe>      Windows .exe çalıştırır\n  \
                 install <msi>  .msi paketini kurar\n  \
                 inspect <msi>  .msi metadata bilgisini okur\n  \
                 mount-windows  Dual-Boot NTFS Windows bölümünü bağlar"
            );
            0
        }
        "pwsh" | "cmd" | "env" | "build" => win::run_wincmd(args),
        "paths" | "prefixes" | "status" | "run" | "install" | "inspect" | "mount-windows" => {
            win::run_win(args)
        }
        _ => {
            let joined = args.join(" ");
            let shell = if has_pwsh { "pwsh" } else { "cmd" };
            win::run_wincmd(&[shell.into(), "--command".into(), joined])
        }
    }
}

fn cmd_help() -> i32 {
    println!(
        "Börü OS v2.0 Merkezi Komuta Merkezi (`boru` / `börü`)

Sistem & Güvenlik:
  boru sifre <UID|ad>       Kullanıcı parolası değiştir (0=tüm hesap özeti/yönetimi)
  boru gizli [ac|kapat|yenile|durum]
                            Wi-Fi ve BT'yi KAPATMADAN ad/MAC/BT takma adı gizleme & gelen filtre
  boru hardstop [şifre]     Parola doğrulamalı zorla kapatma (--reboot, --dry-run)
  boru kilit                İzole BörüKilit oturum kilidini (BörüYüz + PAM) başlat
  boru doktor [--fix]       Sistem sorunlarını tespit et ve güvenli onarımlar uygula
  boru checkup [--json]     Sistem sağlığını 0–100 puanla test et
  boru kimlik               BörüOS v2.0 sistem kimlik kartını göster

Performans, Oyun & Yayın:
  boru gamer [ac|kapat|durum] [-- komut...]
                            DND + oyun modu (Turbo/Balanced + düşük gecikme + MangoHud)
  boru yayin [ac|kapat|durum] [--limit Mbps]
                            İndirmeleri kısıtlayıp yayın modunu açar
  boru odak [dk|kapat|durum]
                            Bildirimleri susturup odak oturumu başlatır
  boru power ...            boru-power güç profili yönetimi

Masaüstü, Btrfs & Uyumluluk:
  boru pencere ...          Canlı Wayfire pencere/alan/blur kontrolü
  boru anlik [mesaj]        Btrfs anlık görüntüsü (boru-ota snapshot)
  boru kurtar [liste|geri]  Btrfs geri dönüş noktası (boru-ota rollback)
  boru theme ...            Kum Beji <-> RAL 7016 tema yönetimi
  boru win ...              BörüWin (pwsh / cmd / .exe / .msi / mingw)
  boru kasa ...             BörüVaults izole hesap kasaları
  boru dugum ...            BörüNode cgroups v2 sunucu düğümleri
  boru drop ...             BörüDrop pano rafı
  boru mykey                Cihaz anahtarını yalnızca bu terminalde göster
  boru help                 Bu yardım listesini göster"
    );
    0
}

pub fn run_self_check() -> i32 {
    let plan = build_gizli_plan("BT-a1b2c3", "node-a1b2c3", "wlan0");
    if plan["radios_kept_on"].as_bool() != Some(true)
        || plan["wifi_radio_disabled"].as_bool() != Some(false)
        || plan["bt_radio_disabled"].as_bool() != Some(false)
    {
        return 1;
    }
    if ffi::pam_verify("root", "") {
        return 1;
    }
    let checks = collect_diagnostics();
    if checks.len() < 5 {
        return 1;
    }
    let tmp = env::temp_dir().join(format!("boru-cli-chk-{}.json", std::process::id()));
    let _ = write_json_atomic(&tmp, &json!({"ok": true}));
    let ok = read_json_object(&tmp)
        .get("ok")
        .and_then(Value::as_bool)
        == Some(true);
    let _ = fs::remove_file(&tmp);
    if !ok {
        return 1;
    }
    println!("[boru] self-check OK");
    0
}

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        return cmd_help();
    }
    let sub = args[0].to_lowercase();
    let rest = &args[1..];
    match sub.as_str() {
        "help" | "--help" | "-h" => cmd_help(),
        "--check" => run_self_check(),
        "mykey" => {
            use std::io::IsTerminal;
            use boru_archive::crypto::{ensure_device_key, format_device_key_text};
            if has_help_flag(rest) {
                println!("boru mykey — Özel anahtarı terminalde gösterir. Paylaşmayın.");
                return 0;
            }
            if !rest.is_empty() || !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
                eprintln!("boru mykey yalnızca etkileşimli terminalde kullanılabilir.");
                return 1;
            }
            match ensure_device_key().map(zeroize::Zeroizing::new) {
                Ok(key) => {
                    let text = zeroize::Zeroizing::new(format_device_key_text(&key));
                    print!("{}", text.as_str());
                    0
                }
                Err(e) => { eprintln!("{e}"); 1 }
            }
        }
        "sifre" | "şifre" => cmd_sifre(rest),
        "gizli" => cmd_gizli(rest),
        "gamer" => cmd_gamer(rest),
        "yayin" | "yayın" => cmd_yayin(rest),
        "hardstop" => cmd_hardstop(rest),
        "doktor" => cmd_doktor(rest),
        "checkup" => cmd_checkup(rest),
        "kimlik" => cmd_kimlik(),
        "odak" => cmd_odak(rest),
        "pencere" => cmd_pencere(rest),
        "kilit" => run_status("boru-lock", rest),
        "anlik" => {
            let msg = if rest.is_empty() {
                "manuel".to_string()
            } else {
                rest.join(" ")
            };
            run_status("boru-ota", &["snapshot".into(), msg])
        }
        "kurtar" => {
            if rest.is_empty() || rest[0] == "liste" {
                run_status("boru-ota", &["list".into()])
            } else {
                let mut ota_args = vec!["rollback".to_string()];
                ota_args.extend(rest[1..].iter().cloned());
                run_status("boru-ota", &ota_args)
            }
        }
        "kasa" => vault::run(rest),
        "dugum" => node::run(rest),
        "win" => cmd_win_dispatch(rest),
        "theme" => run_status("boru-theme", rest),
        "power" => power::run_cli(rest),
        "drop" => dropd::run(rest),
        other => {
            eprintln!("[boru] Bilinmeyen alt komut: '{other}'. Yardım için: boru help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gizli_never_disables_radios_and_uses_drop_policy() {
        assert_eq!(run_self_check(), 0);
        let plan = build_gizli_plan("BT-112233", "node-112233", "wlan0");
        assert_eq!(plan["radios_kept_on"], json!(true));
        assert_eq!(plan["wifi_radio_disabled"], json!(false));
        assert_eq!(plan["bt_radio_disabled"], json!(false));
        assert_eq!(
            plan["nm_privacy_settings"]["802-11-wireless.cloned-mac-address"],
            json!("random")
        );
        assert_eq!(
            plan["nm_privacy_settings"]["ipv4.dhcp-send-hostname"],
            json!("no")
        );
        assert_eq!(plan["nm_privacy_settings"]["ipv6.ip6-privacy"], json!("2"));
    }

    #[test]
    fn hardstop_rejects_empty_and_wrong_password() {
        assert_eq!(
            run(&["hardstop".into(), "invalid-test-input".into(), "--dry-run".into()]),
            1
        );
        assert!(!ffi::pam_verify("root", ""));
        assert!(!ffi::pam_verify("root", "definitely-not-the-root-password-xyz"));
    }

    #[test]
    fn unknown_subcommands_fail_cleanly() {
        assert_ne!(run(&["olmayan-komut".into()]), 0);
        assert_ne!(run(&["gizli".into(), "gecersiz-eylem".into()]), 0);
        assert_ne!(run(&["gamer".into(), "gecersiz-eylem".into()]), 0);
        assert_ne!(run(&["yayin".into(), "gecersiz-eylem".into()]), 0);
    }

    #[test]
    fn odak_durum_and_sifre_no_hang() {
        assert_eq!(run(&["odak".into(), "durum".into()]), 0);
        assert_eq!(run(&["sifre".into()]), 0);
        assert_eq!(run(&["doktor".into(), "--json".into()]), 0);
        assert_eq!(run(&["checkup".into(), "--json".into()]), 0);
        assert_eq!(run(&["kimlik".into()]), 0);
    }
}
