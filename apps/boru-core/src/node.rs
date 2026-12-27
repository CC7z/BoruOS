//! `boru-node` — BörüNode: cgroups v2 dynamic server & process resource manager via `systemd-run`.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::common::{
    has_help_flag, is_valid_safe_name, now_iso, run_cmd, run_cmd_owned, run_status, shell_join,
    split_shell_words, which, write_json_atomic,
};

const MIN_RAM_GB: i64 = 4;
const MAX_RAM_GB: i64 = 16;

fn nodes_root() -> PathBuf {
    env::var("BORU_NODES_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/boru-nodes"))
}

pub fn validate_name(name: &str) -> Result<String, String> {
    if !is_valid_safe_name(name) {
        return Err(
            "Geçersiz node ismi. Harf veya rakamla başlamalı ve en fazla 48 karakter olmalı."
                .to_string(),
        );
    }
    Ok(name.to_string())
}

pub fn validate_ram_gb(ram_gb: i64) -> Result<i64, String> {
    if !(MIN_RAM_GB..=MAX_RAM_GB).contains(&ram_gb) {
        return Err(format!(
            "RAM limiti {MIN_RAM_GB} GB ile {MAX_RAM_GB} GB arasında olmalıdır (verilen: {ram_gb} GB)."
        ));
    }
    Ok(ram_gb)
}

pub fn parse_cpu_list(spec: &str) -> Result<Vec<usize>, String> {
    let s = spec.trim();
    if s.is_empty() {
        return Err("CPU aralığı boş olamaz.".to_string());
    }
    let mut cpus: BTreeSet<usize> = BTreeSet::new();
    for part in s.split(',') {
        if part.is_empty() {
            return Err(format!("Geçersiz CPU aralığı biçimi: '{spec}'"));
        }
        if let Some((a, b)) = part.split_once('-') {
            let start: usize = a
                .parse()
                .map_err(|_| format!("Geçersiz CPU aralığı: '{part}'"))?;
            let end: usize = b
                .parse()
                .map_err(|_| format!("Geçersiz CPU aralığı: '{part}'"))?;
            if end < start {
                return Err(format!(
                    "Geçersiz CPU aralığı (bitiş < başlangıç): '{part}'"
                ));
            }
            for c in start..=end {
                cpus.insert(c);
            }
        } else {
            let c: usize = part
                .parse()
                .map_err(|_| format!("Geçersiz CPU numarası: '{part}'"))?;
            cpus.insert(c);
        }
    }
    let host_cpus = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let out_of_range: Vec<usize> = cpus.iter().copied().filter(|&c| c >= host_cpus).collect();
    if !out_of_range.is_empty() {
        return Err(format!(
            "Seçilen CPU çekirdekleri makine sınırı dışında (0-{}): {out_of_range:?}",
            host_cpus.saturating_sub(1)
        ));
    }
    Ok(cpus.into_iter().collect())
}

fn unit_name(name: &str) -> Result<String, String> {
    Ok(format!("boru-node-{}", validate_name(name)?))
}

fn meta_path(name: &str) -> Result<PathBuf, String> {
    Ok(nodes_root().join(format!("{}.json", validate_name(name)?)))
}

struct StartOpts<'a> {
    name: &'a str,
    ram_gb: i64,
    cpus_spec: &'a str,
    cmd_str: &'a str,
    cpu_quota: Option<i64>,
    workdir: Option<&'a str>,
    user_scope: bool,
    dry_run: bool,
    as_json: bool,
}

fn cmd_start(opts: StartOpts<'_>) -> i32 {
    let parsed_cpus = match validate_name(opts.name)
        .and_then(|_| validate_ram_gb(opts.ram_gb))
        .and_then(|_| parse_cpu_list(opts.cpus_spec))
    {
        Ok(c) => c,
        Err(e) => {
            if opts.as_json {
                println!("{}", json!({"ok": false, "error": e}));
            } else {
                eprintln!("[boru-node] Hata: {e}");
            }
            return 2;
        }
    };

    let cmd_words = match split_shell_words(opts.cmd_str.trim()) {
        Ok(w) if !w.is_empty() => w,
        Ok(_) => {
            let msg = "Çalıştırılacak komut (--cmd) boş olamaz.";
            if opts.as_json {
                println!("{}", json!({"ok": false, "error": msg}));
            } else {
                eprintln!("[boru-node] Hata: {msg}");
            }
            return 2;
        }
        Err(e) => {
            if opts.as_json {
                println!("{}", json!({"ok": false, "error": e}));
            } else {
                eprintln!("[boru-node] Hata: {e}");
            }
            return 2;
        }
    };

    let effective_quota = opts.cpu_quota.unwrap_or((parsed_cpus.len() as i64) * 100);
    if effective_quota < 10 {
        let msg = "CPUQuota en az %10 olmalıdır.";
        if opts.as_json {
            println!("{}", json!({"ok": false, "error": msg}));
        } else {
            eprintln!("[boru-node] Hata: {msg}");
        }
        return 2;
    }

    let uname = unit_name(opts.name).unwrap_or_else(|_| format!("boru-node-{}", opts.name));
    let mut sd_cmd: Vec<String> = vec!["systemd-run".into()];
    if opts.user_scope {
        sd_cmd.push("--user".into());
    } else {
        sd_cmd.push("--slice=boru-node.slice".into());
    }
    sd_cmd.extend([
        format!("--unit={uname}"),
        format!("--description=BoruNode Managed Server ({})", opts.name),
        "--property=CPUAccounting=yes".into(),
        "--property=MemoryAccounting=yes".into(),
        "--property=IOAccounting=yes".into(),
        format!("--property=MemoryMax={}G", opts.ram_gb),
        format!("--property=CPUQuota={effective_quota}%"),
        format!("--property=AllowedCPUs={}", opts.cpus_spec.trim()),
        "--property=PrivateDevices=yes".into(),
        "--property=NoNewPrivileges=yes".into(),
        "--setenv=CUDA_VISIBLE_DEVICES=".into(),
        "--setenv=DISPLAY=".into(),
        "--setenv=WAYLAND_DISPLAY=".into(),
    ]);
    if let Some(wd) = opts.workdir {
        sd_cmd.push(format!("--working-directory={wd}"));
    }
    sd_cmd.push("--".into());
    sd_cmd.extend(cmd_words);

    let record = json!({
        "name": opts.name,
        "unit": format!("{uname}.service"),
        "ram_gb": opts.ram_gb,
        "cpus": opts.cpus_spec.trim(),
        "cpu_count": parsed_cpus.len(),
        "cpu_quota_percent": effective_quota,
        "gpu_isolated": true,
        "user_scope": opts.user_scope,
        "workdir": opts.workdir,
        "command": opts.cmd_str,
        "systemd_run": sd_cmd,
        "updated_at": now_iso(),
    });

    if opts.dry_run {
        if opts.as_json {
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &json!({"ok": true, "dry_run": true, "node": record})
                )
                .unwrap_or_else(|_| "{}".into())
            );
        } else {
            println!("[boru-node] [DRY-RUN] {}", shell_join(&sd_cmd));
        }
        return 0;
    }

    if which("systemd-run").is_none() {
        let msg = "systemd-run komutu bulunamadı.";
        if opts.as_json {
            println!("{}", json!({"ok": false, "error": msg}));
        } else {
            eprintln!("[boru-node] Hata: {msg}");
        }
        return 1;
    }

    let (rc, out, err) = run_cmd_owned(&sd_cmd, None, Duration::from_secs(15));
    if rc != 0 {
        let msg = if !err.trim().is_empty() {
            err.trim().to_string()
        } else if !out.trim().is_empty() {
            out.trim().to_string()
        } else {
            "systemd-run başarısız oldu.".to_string()
        };
        if opts.as_json {
            println!("{}", json!({"ok": false, "error": msg, "node": record}));
        } else {
            eprintln!("[boru-node] Hata: {msg}");
        }
        return rc;
    }

    if let Ok(mp) = meta_path(opts.name) {
        let _ = write_json_atomic(&mp, &record);
    }

    if opts.as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"ok": true, "node": record}))
                .unwrap_or_else(|_| "{}".into())
        );
    } else {
        println!(
            "[boru-node] Sunucu başlatıldı: {uname}.service ({}G RAM, CPU {}, GPU izole)",
            opts.ram_gb, opts.cpus_spec
        );
    }
    0
}

fn cmd_stop(name: &str, user_scope: bool, as_json: bool) -> i32 {
    let uname = match unit_name(name) {
        Ok(u) => u,
        Err(e) => {
            if as_json {
                println!("{}", json!({"ok": false, "error": e}));
            } else {
                eprintln!("[boru-node] Hata: {e}");
            }
            return 2;
        }
    };
    let svc = format!("{uname}.service");
    let mut stop_cmd: Vec<String> = vec!["systemctl".into()];
    if user_scope {
        stop_cmd.push("--user".into());
    }
    let mut reset_cmd = stop_cmd.clone();
    stop_cmd.extend(["stop".into(), svc.clone()]);
    reset_cmd.extend(["reset-failed".into(), svc.clone()]);

    let (rc, out, err) = run_cmd_owned(&stop_cmd, None, Duration::from_secs(10));
    let _ = run_cmd_owned(&reset_cmd, None, Duration::from_secs(5));
    if rc != 0 {
        let msg = if !err.trim().is_empty() {
            err.trim().to_string()
        } else if !out.trim().is_empty() {
            out.trim().to_string()
        } else {
            format!("{svc} durdurulamadı.")
        };
        if as_json {
            println!("{}", json!({"ok": false, "unit": svc, "error": msg}));
        } else {
            eprintln!("[boru-node] Hata: {msg}");
        }
        return rc;
    }
    if as_json {
        println!("{}", json!({"ok": true, "stopped": svc}));
    } else {
        println!("[boru-node] Sunucu durduruldu: {svc}");
    }
    0
}

fn query_unit_state(unit: &str, user_scope: bool) -> Value {
    if which("systemctl").is_none() {
        return json!({
            "active_state": "unavailable",
            "sub_state": "unavailable",
            "memory_bytes": Value::Null,
            "main_pid": Value::Null,
        });
    }
    let mut args = vec!["systemctl".to_string()];
    if user_scope {
        args.push("--user".into());
    }
    args.extend([
        "show".into(),
        unit.into(),
        "--property=ActiveState,SubState,MemoryCurrent,MainPID".into(),
    ]);
    let (rc, out, _) = run_cmd_owned(&args, None, Duration::from_secs(5));
    if rc != 0 || out.trim().is_empty() {
        return json!({
            "active_state": "unknown",
            "sub_state": "unknown",
            "memory_bytes": Value::Null,
            "main_pid": Value::Null,
        });
    }
    let mut kv: BTreeMap<&str, &str> = BTreeMap::new();
    for line in out.lines() {
        if let Some((k, v)) = line.split_once('=') {
            kv.insert(k.trim(), v.trim());
        }
    }
    let mem_bytes = kv
        .get("MemoryCurrent")
        .and_then(|s| s.parse::<u64>().ok());
    let main_pid = kv
        .get("MainPID")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&p| p > 0);
    json!({
        "active_state": kv.get("ActiveState").copied().unwrap_or("unknown"),
        "sub_state": kv.get("SubState").copied().unwrap_or("unknown"),
        "memory_bytes": mem_bytes,
        "main_pid": main_pid,
    })
}

fn cmd_status(name: Option<&str>, user_scope: bool, as_json: bool) -> i32 {
    if let Some(n) = name {
        if let Err(e) = validate_name(n) {
            if as_json {
                println!("{}", json!({"ok": false, "error": e}));
            } else {
                eprintln!("[boru-node] Hata: {e}");
            }
            return 2;
        }
    }

    let mut nodes: Vec<Value> = Vec::new();
    let root = nodes_root();
    if root.is_dir() {
        let files: Vec<PathBuf> = if let Some(n) = name {
            meta_path(n).into_iter().collect()
        } else {
            let mut v: Vec<PathBuf> = fs::read_dir(&root)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
                .collect();
            v.sort();
            v
        };
        for fp in files {
            if !fp.is_file() {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&fp) {
                if let Ok(mut rec) = serde_json::from_str::<Value>(&raw) {
                    let u_scope = user_scope
                        || rec
                            .get("user_scope")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                    let unit = rec
                        .get("unit")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let live = query_unit_state(&unit, u_scope);
                    if let Some(m) = rec.as_object_mut() {
                        m.insert("runtime".into(), live);
                    }
                    nodes.push(rec);
                }
            }
        }
    }

    if let Some(n) = name {
        if nodes.is_empty() {
            let svc = format!("{}.service", unit_name(n).unwrap_or_else(|_| n.to_string()));
            let live = query_unit_state(&svc, user_scope);
            nodes.push(json!({"name": n, "unit": svc, "runtime": live, "gpu_isolated": true}));
        }
    }

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"nodes": nodes, "count": nodes.len()}))
                .unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    if nodes.is_empty() {
        println!("[boru-node] Kayıtlı veya çalışan sunucu düğümü yok.");
        return 0;
    }
    for n in &nodes {
        let rt = n.get("runtime").cloned().unwrap_or(Value::Null);
        let ram = n
            .get("ram_gb")
            .and_then(Value::as_i64)
            .map(|r| format!("{r}G"))
            .unwrap_or_else(|| "N/A".to_string());
        let cpus = n.get("cpus").and_then(Value::as_str).unwrap_or("N/A");
        println!(
            "{:<18} | {:<10} | RAM {:<4} | CPU {:<8} | GPU izole",
            n.get("name").and_then(Value::as_str).unwrap_or("?"),
            rt.get("active_state")
                .and_then(Value::as_str)
                .unwrap_or("unknown"),
            ram,
            cpus
        );
    }
    0
}

fn cmd_logs(name: &str, lines: usize, user_scope: bool) -> i32 {
    let svc = match unit_name(name) {
        Ok(u) => format!("{u}.service"),
        Err(e) => {
            eprintln!("[boru-node] Hata: {e}");
            return 2;
        }
    };
    let mut args = Vec::new();
    if user_scope {
        args.push("--user".to_string());
    }
    args.extend([
        "-u".to_string(),
        svc,
        "-n".to_string(),
        lines.to_string(),
        "--no-pager".to_string(),
    ]);
    let _ = run_cmd("true", &[], None, Duration::from_millis(10));
    run_status("journalctl", &args)
}

pub fn run_self_check() -> i32 {
    if validate_name("mc-server").is_err()
        || validate_name("../bad").is_ok()
        || validate_ram_gb(8).is_err()
        || validate_ram_gb(2).is_ok()
        || parse_cpu_list("0").is_err()
    {
        return 1;
    }
    println!("[boru-node] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-node <komut> [seçenekler]

Börü OS BörüNode — cgroups v2 İzole Sunucu Yöneticisi (4-16 GB RAM, Sıfır GPU Teması)

Komutlar:
  start <ad> --ram <4..16> --cpus <SPEC> --cmd <KOMUT> [--cpu-quota N] [--workdir DIR] [--user-scope] [--dry-run] [--json]
  stop <ad> [--user-scope] [--json]
  status [ad] [--user-scope] [--json]
  logs <ad> [-n N] [--user-scope]

Seçenekler:
  --check      Doğrulama öz-denetimi
  -h, --help   Bu yardım metnini göster"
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
    let as_json = rest.iter().any(|a| a == "--json");
    let user_scope = rest.iter().any(|a| a == "--user-scope");
    let dry_run = rest.iter().any(|a| a == "--dry-run");

    match args[0].as_str() {
        "start" => {
            let mut name: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                let t = rest[i].as_str();
                if matches!(t, "--ram" | "--cpus" | "--cmd" | "--cpu-quota" | "--workdir") {
                    i += 2;
                    continue;
                }
                if !t.starts_with('-') && name.is_none() {
                    name = Some(t);
                }
                i += 1;
            }
            let Some(n) = name else {
                eprintln!("[boru-node] Hata: Sunucu düğüm ismi belirtilmedi.");
                return 2;
            };
            let Some(ram) = flag_val(rest, "--ram").and_then(|v| v.parse::<i64>().ok()) else {
                eprintln!("[boru-node] Hata: --ram <4..16> gerekli.");
                return 2;
            };
            let Some(cpus) = flag_val(rest, "--cpus") else {
                eprintln!("[boru-node] Hata: --cpus <aralık> gerekli.");
                return 2;
            };
            let Some(cmd_s) = flag_val(rest, "--cmd") else {
                eprintln!("[boru-node] Hata: --cmd <komut> gerekli.");
                return 2;
            };
            let quota = flag_val(rest, "--cpu-quota").and_then(|v| v.parse::<i64>().ok());
            let workdir = flag_val(rest, "--workdir");
            cmd_start(StartOpts {
                name: n,
                ram_gb: ram,
                cpus_spec: cpus,
                cmd_str: cmd_s,
                cpu_quota: quota,
                workdir,
                user_scope,
                dry_run,
                as_json,
            })
        }
        "stop" => {
            let Some(n) = rest.iter().find(|a| !a.starts_with('-')) else {
                eprintln!("[boru-node] Hata: Sunucu düğüm ismi belirtilmedi.");
                return 2;
            };
            cmd_stop(n, user_scope, as_json)
        }
        "status" => {
            let n = rest
                .iter()
                .find(|a| !a.starts_with('-'))
                .map(String::as_str);
            cmd_status(n, user_scope, as_json)
        }
        "logs" => {
            let Some(n) = rest.iter().find(|a| !a.starts_with('-')) else {
                eprintln!("[boru-node] Hata: Sunucu düğüm ismi belirtilmedi.");
                return 2;
            };
            let lines = flag_val(rest, "-n")
                .or_else(|| flag_val(rest, "--lines"))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(50);
            cmd_logs(n, lines, user_scope)
        }
        other => {
            eprintln!("[boru-node] Bilinmeyen komut: '{other}'. Yardım için: boru-node --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_validation_and_dry_run() {
        assert_eq!(run_self_check(), 0);
        let rc = run(&[
            "start".into(),
            "test-srv".into(),
            "--ram".into(),
            "4".into(),
            "--cpus".into(),
            "0".into(),
            "--cmd".into(),
            "echo hello".into(),
            "--dry-run".into(),
            "--json".into(),
        ]);
        assert_eq!(rc, 0);
    }
}
