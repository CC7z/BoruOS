//! Direct Unix-socket client for `/run/boru-powerd.sock` with sysfs fallback.

use std::env;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

use crate::sysfs;

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PowerStatus {
    pub daemon_running: bool,
    pub profile: String,
    pub auto_switch: bool,
    pub watts: Option<f64>,
    pub governor: String,
    pub online_cores: u32,
    pub total_cores: u32,
}

fn socket_path() -> PathBuf {
    let raw = env::var("BORU_POWER_SOCK").unwrap_or_else(|_| "/run/boru-powerd.sock".into());
    PathBuf::from(raw)
}

fn send_request(payload: Value) -> Result<Value, String> {
    let sock = socket_path();
    if !sock.exists() {
        return Err("boru-powerd soketi aktif değil.".into());
    }
    let mut stream = UnixStream::connect(&sock)
        .map_err(|e| format!("boru-powerd bağlantı hatası: {e}"))?;
    let timeout = Some(Duration::from_millis(1200));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    let mut line = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("boru-powerd yazma hatası: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader
        .read_line(&mut resp)
        .map_err(|e| format!("boru-powerd okuma hatası: {e}"))?;
    serde_json::from_str(resp.trim()).map_err(|e| format!("boru-powerd JSON hatası: {e}"))
}

pub fn get_power_status() -> PowerStatus {
    let cpu = sysfs::read_cpu_info();
    let bat = sysfs::read_battery_info();

    if let Ok(resp) = send_request(json!({ "action": "status" })) {
        if resp.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
            let st = resp.get("status").unwrap_or(&resp);
            let pwr = st.get("power");
            let c = st.get("cpu");
            return PowerStatus {
                daemon_running: true,
                profile: st
                    .get("profile")
                    .and_then(|s| s.as_str())
                    .unwrap_or("balanced")
                    .to_string(),
                auto_switch: st
                    .get("auto_switch")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(true),
                watts: pwr.and_then(|p| p.get("watts")).and_then(|n| n.as_f64()).or(bat.watts),
                governor: c
                    .and_then(|x| x.get("governor"))
                    .and_then(|s| s.as_str())
                    .unwrap_or(&cpu.governor)
                    .to_string(),
                online_cores: c
                    .and_then(|x| x.get("online_cores"))
                    .and_then(|n| n.as_u64())
                    .unwrap_or(cpu.online_cores as u64) as u32,
                total_cores: c
                    .and_then(|x| x.get("total_cores"))
                    .and_then(|n| n.as_u64())
                    .unwrap_or(cpu.total_cores as u64) as u32,
            };
        }
    }

    let guessed_profile = match cpu.governor.as_str() {
        "powersave" => "arm",
        "performance" => "turbo",
        _ => "balanced",
    };

    PowerStatus {
        daemon_running: false,
        profile: guessed_profile.into(),
        auto_switch: true,
        watts: bat.watts,
        governor: cpu.governor,
        online_cores: cpu.online_cores,
        total_cores: cpu.total_cores,
    }
}

pub fn set_power_profile(profile: &str) -> Result<String, String> {
    if !matches!(profile, "arm" | "balanced" | "turbo") {
        return Err("Geçersiz güç profili (arm | balanced | turbo)".into());
    }
    let resp = send_request(json!({ "action": "set", "profile": profile }))?;
    if resp.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
        Ok(format!("Güç profili uygulandı: {}", profile.to_uppercase()))
    } else {
        Err(resp
            .get("error")
            .and_then(|s| s.as_str())
            .unwrap_or("boru-powerd profili reddetti.")
            .to_string())
    }
}

pub fn set_auto_switch(enabled: bool) -> Result<(), String> {
    let resp = send_request(json!({ "action": "auto", "enabled": enabled }))?;
    if resp.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
        Ok(())
    } else {
        Err(resp
            .get("error")
            .and_then(|s| s.as_str())
            .unwrap_or("Otomatik geçiş güncellenemedi.")
            .to_string())
    }
}
