//! `boru-kisad` — Wayfire IPC event-driven automation & macro daemon.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{json, Value};

use crate::common::{
    config_home, data_home, expand_tilde, has_help_flag, run_cmd, run_cmd_owned, split_shell_words,
    which, write_json_atomic,
};
use crate::{dropd, node, power, vault, wf_ipc};

fn rules_file_path() -> PathBuf {
    env::var("BORU_KISA_RULES")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config_home().join("boru-os").join("kisa-rules.json"))
}

fn events_log_path() -> PathBuf {
    data_home().join("boru-kisa").join("events.log")
}

pub fn default_rules() -> Vec<Value> {
    vec![
        json!({
            "id": "oyun-turbo-ornek",
            "name": "Steam Açılınca Turbo Güç",
            "enabled": false,
            "trigger": {"type": "window_open", "match": "steam"},
            "actions": [
                {"type": "power_set", "arg": "turbo"},
                {"type": "notify", "arg": "Oyun algılandı: Turbo güç profili etkin"}
            ]
        }),
        json!({
            "id": "indirme-drop-ornek",
            "name": "BörüDrop Klasör İzleme",
            "enabled": false,
            "trigger": {"type": "folder_watch", "match": "~/Downloads/OtoDrop"},
            "actions": [
                {"type": "borudrop_add", "arg": "$BORU_TRIGGER_FILE"},
                {"type": "notify", "arg": "Yeni dosya BörüDrop rafına eklendi"}
            ]
        }),
    ]
}

fn canonical_trigger(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "hypr_window_open" => "window_open".to_string(),
        "hypr_window_close" => "window_close".to_string(),
        other => other.to_string(),
    }
}

pub fn load_rules(path: Option<&Path>) -> Vec<Value> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(rules_file_path);
    if let Ok(raw) = fs::read_to_string(&fp) {
        if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) {
            return arr.into_iter().filter(Value::is_object).collect();
        }
    }
    default_rules()
}

pub fn save_rules(rules: &[Value], path: Option<&Path>) -> std::io::Result<()> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(rules_file_path);
    write_json_atomic(&fp, &Value::Array(rules.to_vec()))
}

fn append_event_log(message: &str) {
    let lp = events_log_path();
    if let Some(parent) = lp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let ts = Utc::now().format("%Y-%m-%d %H:%M:%S");
    if let Ok(mut fh) = OpenOptions::new().create(true).append(true).open(&lp) {
        let _ = writeln!(fh, "[{ts}] {message}");
    }
}

pub fn match_rule_event(rule: &Value, event_type: &str, event_payload: &str) -> bool {
    if !rule.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
        return false;
    }
    let Some(trig) = rule.get("trigger").and_then(Value::as_object) else {
        return false;
    };
    let rtype = canonical_trigger(trig.get("type").and_then(Value::as_str).unwrap_or(""));
    if rtype != canonical_trigger(event_type) {
        return false;
    }
    let needle = trig
        .get("match")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if needle.is_empty() || needle == "*" {
        return true;
    }
    event_payload.to_ascii_lowercase().contains(&needle)
}

pub fn build_action_command(
    action: &Value,
    context: &BTreeMap<String, String>,
) -> (&'static str, Vec<String>) {
    let atype = action
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("shell_cmd");
    let mut raw_arg = action
        .get("arg")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    for (k, v) in context {
        raw_arg = raw_arg.replace(&format!("${k}"), v);
    }

    match atype {
        "power_set" => {
            let low = raw_arg.to_ascii_lowercase();
            let prof = if matches!(low.as_str(), "arm" | "balanced" | "turbo") {
                low
            } else {
                "balanced".to_string()
            };
            ("exec", vec!["boru-power".into(), "set".into(), prof])
        }
        "node_ctrl" => {
            let parts = split_shell_words(&raw_arg).unwrap_or_default();
            let mut argv = vec!["boru-node".into()];
            if parts.is_empty() {
                argv.push("status".into());
            } else {
                argv.extend(parts);
            }
            ("exec", argv)
        }
        "vault_run" => {
            let parts = split_shell_words(&raw_arg).unwrap_or_default();
            let mut argv = vec!["boru-vault".into(), "run".into()];
            argv.extend(parts);
            ("exec", argv)
        }
        "wayfire_ipc" | "hypr_dispatch" => {
            let parts = split_shell_words(&raw_arg).unwrap_or_default();
            let mut argv = vec!["boru-wf-ipc".into()];
            if parts.is_empty() {
                argv.push("state".into());
            } else {
                argv.extend(parts);
            }
            ("exec", argv)
        }
        "borudrop_add" => ("borudrop", vec![raw_arg]),
        "notify" => (
            "notify",
            vec![if raw_arg.is_empty() {
                "BörüKısa kuralı tetiklendi".to_string()
            } else {
                raw_arg
            }],
        ),
        _ => {
            let parts = split_shell_words(&raw_arg).unwrap_or_default();
            if parts.is_empty() {
                ("direct", vec!["true".into()])
            } else {
                ("direct", parts)
            }
        }
    }
}

pub fn execute_action(
    action: &Value,
    context: &BTreeMap<String, String>,
    dry_run: bool,
) -> (bool, String) {
    let (kind, args) = build_action_command(action, context);
    if dry_run {
        return (true, format!("[DRY-RUN] {kind}: {}", args.join(" ")));
    }
    match kind {
        "borudrop" => {
            let target = args.first().map(String::as_str).unwrap_or("");
            let p = expand_tilde(target);
            let ok = if !target.is_empty() && p.exists() {
                dropd::push_paths(&[p], "boru-kisa").is_some()
            } else {
                dropd::ingest_text_value(target, "boru-kisa", false).is_some()
            };
            (ok, format!("BörüDrop: {target}"))
        }
        "notify" => {
            let body = args
                .first()
                .map(String::as_str)
                .unwrap_or("Otomasyon çalıştırıldı");
            if which("notify-send").is_some() {
                let (rc, _, _) = run_cmd(
                    "notify-send",
                    &["BörüKısa", body],
                    None,
                    Duration::from_secs(3),
                );
                if rc == 0 {
                    return (true, format!("Bildirim gönderildi: {body}"));
                }
            }
            (true, format!("Bildirim: {body}"))
        }
        "direct" => {
            if let Some(prog) = args.first() {
                let mut cmd = Command::new(prog);
                cmd.args(&args[1..])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                for (k, v) in context {
                    cmd.env(k, v);
                }
                let _ = cmd.spawn();
            }
            (true, format!("Komut başlatıldı: {}", args.join(" ")))
        }
        _ => {
            // Execute internal applets in-process when possible!
            match args.first().map(String::as_str) {
                Some("boru-power") => {
                    let rc = power::run_cli(&args[1..]);
                    (rc == 0, format!("{} -> {rc}", args.join(" ")))
                }
                Some("boru-wf-ipc") => {
                    let rc = wf_ipc::run(&args[1..]);
                    (rc == 0, format!("{} -> {rc}", args.join(" ")))
                }
                Some("boru-node") => {
                    let rc = node::run(&args[1..]);
                    (rc == 0, format!("{} -> {rc}", args.join(" ")))
                }
                Some("boru-vault") => {
                    let rc = vault::run(&args[1..]);
                    (rc == 0, format!("{} -> {rc}", args.join(" ")))
                }
                _ => {
                    let (rc, out, err) = run_cmd_owned(&args, None, Duration::from_secs(15));
                    let msg = if !out.trim().is_empty() {
                        out.trim().to_string()
                    } else if !err.trim().is_empty() {
                        err.trim().to_string()
                    } else {
                        format!("{} -> {rc}", args.join(" "))
                    };
                    (rc == 0, msg)
                }
            }
        }
    }
}

pub fn execute_rule(
    rule: &Value,
    context: &BTreeMap<String, String>,
    dry_run: bool,
) -> Vec<(bool, String)> {
    let mut results = Vec::new();
    if let Some(actions) = rule.get("actions").and_then(Value::as_array) {
        for act in actions {
            if act.is_object() {
                results.push(execute_action(act, context, dry_run));
            }
        }
    }
    let name = rule
        .get("name")
        .or_else(|| rule.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("kural");
    append_event_log(&format!(
        "Kural '{name}' çalıştırıldı ({} aksiyon)",
        results.len()
    ));
    results
}

fn dispatch_event(event_type: &str, payload: &str, ctx: &BTreeMap<String, String>) {
    for rule in load_rules(None) {
        if match_rule_event(&rule, event_type, payload) {
            let _ = execute_rule(&rule, ctx, false);
        }
    }
}

struct KisaState {
    last_power_sig: String,
    last_net_sig: String,
    folder_snapshots: BTreeMap<String, BTreeSet<String>>,
    last_timer_runs: BTreeMap<String, Instant>,
}

impl KisaState {
    fn new() -> Self {
        Self {
            last_power_sig: String::new(),
            last_net_sig: String::new(),
            folder_snapshots: BTreeMap::new(),
            last_timer_runs: BTreeMap::new(),
        }
    }

    fn poll_once(&mut self) {
        let rules = load_rules(None);
        let now = Instant::now();

        let wants_power = rules.iter().any(|r| {
            r.get("enabled").and_then(Value::as_bool).unwrap_or(false)
                && r.pointer("/trigger/type").and_then(Value::as_str) == Some("power_state")
        });
        if wants_power {
            let st = power::get_status_value();
            let ac = if st
                .pointer("/power/ac_online")
                .and_then(Value::as_bool)
                .unwrap_or(true)
            {
                "ac"
            } else {
                "battery"
            };
            let prof = st.get("profile").and_then(Value::as_str).unwrap_or("");
            let sig = format!("{ac}:{prof}");
            if !self.last_power_sig.is_empty() && sig != self.last_power_sig {
                let mut ctx = BTreeMap::new();
                ctx.insert("BORU_TRIGGER_POWER".into(), sig.clone());
                dispatch_event("power_state", &sig, &ctx);
            }
            self.last_power_sig = sig;
        }

        for r in &rules {
            if !r.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            if r.pointer("/trigger/type").and_then(Value::as_str) == Some("folder_watch") {
                let raw_dir = r
                    .pointer("/trigger/match")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if raw_dir.is_empty() {
                    continue;
                }
                let d = expand_tilde(raw_dir);
                if !d.is_dir() {
                    continue;
                }
                let cur: BTreeSet<String> = fs::read_dir(&d)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .filter_map(|e| e.file_name().to_str().map(ToString::to_string))
                    .filter(|n| !n.starts_with('.'))
                    .collect();
                let key = d.to_string_lossy().into_owned();
                if let Some(prev) = self.folder_snapshots.get(&key) {
                    for fname in cur.difference(prev) {
                        let mut ctx = BTreeMap::new();
                        ctx.insert(
                            "BORU_TRIGGER_FILE".into(),
                            d.join(fname).to_string_lossy().into_owned(),
                        );
                        let _ = execute_rule(r, &ctx, false);
                    }
                }
                self.folder_snapshots.insert(key, cur);
            }
        }

        let wants_net = rules.iter().any(|r| {
            r.get("enabled").and_then(Value::as_bool).unwrap_or(false)
                && r.pointer("/trigger/type").and_then(Value::as_str) == Some("network_device")
        });
        if wants_net && which("nmcli").is_some() {
            let (rc, out, _) = run_cmd(
                "nmcli",
                &["-t", "-f", "DEVICE,STATE,CONNECTION", "dev"],
                None,
                Duration::from_secs(3),
            );
            if rc == 0 {
                let sig = out.trim().to_string();
                if !self.last_net_sig.is_empty() && sig != self.last_net_sig {
                    let mut ctx = BTreeMap::new();
                    ctx.insert("BORU_TRIGGER_NET".into(), sig.clone());
                    dispatch_event("network_device", &sig, &ctx);
                }
                self.last_net_sig = sig;
            }
        }

        for r in &rules {
            if !r.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            if r.pointer("/trigger/type").and_then(Value::as_str) == Some("timer") {
                let rid = r
                    .get("id")
                    .or_else(|| r.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("timer")
                    .to_string();
                let interval_s = r
                    .pointer("/trigger/match")
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(60.0)
                    .max(10.0);
                match self.last_timer_runs.get(&rid) {
                    None => {
                        self.last_timer_runs.insert(rid, now);
                    }
                    Some(&last) if now.duration_since(last).as_secs_f64() >= interval_s => {
                        self.last_timer_runs.insert(rid, now);
                        let mut ctx = BTreeMap::new();
                        ctx.insert("BORU_TRIGGER_TIMER".into(), (interval_s as u64).to_string());
                        let _ = execute_rule(r, &ctx, false);
                    }
                    _ => {}
                }
            }
        }
    }
}

fn wayfire_ipc_event_loop(running: Arc<AtomicBool>) {
    let watch_events = ["view-mapped", "view-unmapped"];
    while running.load(Ordering::SeqCst) {
        let Some(sp) = wf_ipc::socket_path() else {
            thread::sleep(Duration::from_secs(3));
            continue;
        };
        if let Ok(mut stream) = UnixStream::connect(&sp) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let req = json!({
                "method": "window-rules/events/watch",
                "data": {"events": watch_events}
            });
            if stream.write_all(&wf_ipc::encode_frame(&req)).is_ok()
                && wf_ipc::decode_frame(&mut stream).is_ok()
            {
                while running.load(Ordering::SeqCst) {
                    match wf_ipc::decode_frame(&mut stream) {
                        Ok(ev) => {
                            let ev_name = ev.get("event").and_then(Value::as_str).unwrap_or("");
                            let view = ev.get("view").and_then(Value::as_object);
                            let app_id = view
                                .and_then(|v| v.get("app-id").or_else(|| v.get("app_id")))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let title = view
                                .and_then(|v| v.get("title"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let ev_data = format!("{app_id},{title}").trim_matches(',').to_string();
                            let mut ctx = BTreeMap::new();
                            ctx.insert("BORU_TRIGGER_WINDOW".into(), ev_data.clone());
                            if ev_name == "view-mapped" {
                                dispatch_event("window_open", &ev_data, &ctx);
                            } else if ev_name == "view-unmapped" {
                                dispatch_event("window_close", &ev_data, &ctx);
                            }
                        }
                        Err(e) if e.contains("timed out") || e.contains("WouldBlock") => continue,
                        Err(_) => break,
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(1500));
    }
}

pub fn run_self_check() -> i32 {
    let rule = json!({
        "id": "t1",
        "name": "Test Rule",
        "enabled": true,
        "trigger": {"type": "window_open", "match": "steam"},
        "actions": [
            {"type": "power_set", "arg": "turbo"},
            {"type": "borudrop_add", "arg": "$BORU_TRIGGER_FILE"},
            {"type": "wayfire_ipc", "arg": "toggle-expo"}
        ]
    });
    if !match_rule_event(&rule, "window_open", "steam,Steam")
        || !match_rule_event(&rule, "hypr_window_open", "0x123,1,steam,Steam")
        || match_rule_event(&rule, "window_open", "firefox,Web")
    {
        return 1;
    }
    let empty_ctx = BTreeMap::new();
    let (k1, a1) = build_action_command(&rule["actions"][0], &empty_ctx);
    let mut ctx2 = BTreeMap::new();
    ctx2.insert("BORU_TRIGGER_FILE".into(), "/tmp/a.png".into());
    let (k2, a2) = build_action_command(&rule["actions"][1], &ctx2);
    let (k3, a3) = build_action_command(&rule["actions"][2], &empty_ctx);
    if k1 != "exec"
        || a1 != vec!["boru-power", "set", "turbo"]
        || k2 != "borudrop"
        || a2 != vec!["/tmp/a.png"]
        || k3 != "exec"
        || a3 != vec!["boru-wf-ipc", "toggle-expo"]
    {
        return 1;
    }
    let tmp = env::temp_dir().join(format!("boru-kisa-chk-{}.json", std::process::id()));
    if save_rules(&[rule], Some(&tmp)).is_err() {
        return 1;
    }
    let loaded = load_rules(Some(&tmp));
    let _ = fs::remove_file(&tmp);
    if loaded.first().and_then(|r| r["id"].as_str()) != Some("t1") {
        return 1;
    }
    println!("[boru-kisad] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-kisad [seçenekler]

BörüKısa Wayfire IPC Olay Güdümlü Otomasyon ve Makro Motoru

Seçenekler:
  --once               Tek kontrol döngüsü çalıştırıp çık
  --trigger <id|ad>    Belirtilen kuralı el ile tetikle
  --check              Kural motoru duman testi çalıştır
  -h, --help           Bu yardım metnini göster"
    );
}

pub fn run(args: &[String]) -> i32 {
    if has_help_flag(args) {
        print_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_self_check();
    }

    let mut once = false;
    let mut trigger_id: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--once" => once = true,
            "--trigger" => {
                trigger_id = args.get(i + 1).cloned();
                i += 1;
            }
            s if s.starts_with("--trigger=") => {
                trigger_id = s.strip_prefix("--trigger=").map(ToString::to_string);
            }
            other => {
                eprintln!("[boru-kisad] Bilinmeyen seçenek: {other}");
                return 2;
            }
        }
        i += 1;
    }

    if let Some(tid) = trigger_id {
        let empty = BTreeMap::new();
        for r in load_rules(None) {
            if r.get("id").and_then(Value::as_str) == Some(tid.as_str())
                || r.get("name").and_then(Value::as_str) == Some(tid.as_str())
            {
                for (ok, msg) in execute_rule(&r, &empty, false) {
                    println!("[boru-kisad] {}: {msg}", if ok { "OK" } else { "ERR" });
                }
                return 0;
            }
        }
        eprintln!("[boru-kisad] Kural bulunamadı: {tid}");
        return 1;
    }

    let running = Arc::new(AtomicBool::new(true));
    let mut state = KisaState::new();
    if once {
        state.poll_once();
        return 0;
    }

    let ipc_run = Arc::clone(&running);
    let _ipc_thread = thread::spawn(move || wayfire_ipc_event_loop(ipc_run));
    while running.load(Ordering::SeqCst) {
        state.poll_once();
        thread::sleep(Duration::from_secs(2));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kisad_rules_matching() {
        assert_eq!(run_self_check(), 0);
    }
}
