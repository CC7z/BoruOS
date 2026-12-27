//! Shared configuration, paths, archive store, PIN generator, SHA-256 clipboard loop guard,
//! pairing URI builder, and overlay IPC helpers for the BörüKöprü v2.0 suite.

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::UdpSocket;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};

use boru_ui_rs::format_bytes;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const APK_SYSTEM_PATH: &str = "/usr/share/boru-os/android/boru-kopru.apk";
pub const DEFAULT_HTTP_PORT: u16 = 8765;
pub const DEFAULT_UDP_PORT: u16 = 8766;

fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn data_dir() -> PathBuf {
    if let Ok(raw) = env::var("BORU_KOPRU_DATA_DIR") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let base = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"));
    base.join("boru-kopru")
}

pub fn config_dir() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join("boru-os")
}

pub fn kopru_config_path() -> PathBuf {
    if let Ok(raw) = env::var("BORU_KOPRU_CONFIG") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    config_dir().join("kopru-config.json")
}

pub fn runtime_dir() -> PathBuf {
    let base = env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let uid = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(1000);
            PathBuf::from(format!("/run/user/{uid}"))
        });
    base.join("boru-kopru")
}

pub fn overlay_sock_path() -> PathBuf {
    runtime_dir().join("overlay.sock")
}

pub fn archive_file_path() -> PathBuf {
    data_dir().join("archive.json")
}

pub fn receive_dir() -> PathBuf {
    home_dir().join("BoruDrop").join("BoruKopru")
}

pub fn pin_file_path() -> PathBuf {
    config_dir().join("kopru-pin")
}

pub fn utc_now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

/// Read cryptographically secure random bytes from `/dev/urandom`.
pub fn random_bytes(buf: &mut [u8]) -> Result<(), String> {
    let mut f = fs::File::open("/dev/urandom")
        .map_err(|e| format!("/dev/urandom açılamadı: {e}"))?;
    f.read_exact(buf)
        .map_err(|e| format!("/dev/urandom okunamadı: {e}"))
}

pub fn random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    if random_bytes(&mut buf).is_err() {
        let fallback = Utc::now().timestamp_nanos_opt().unwrap_or(0).to_le_bytes();
        for (i, b) in buf.iter_mut().enumerate() {
            *b = fallback[i % fallback.len()] ^ (i as u8).wrapping_mul(31);
        }
    }
    encode_hex_lower(&buf)
}

pub fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn encode_hex_upper(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02X}");
    }
    out
}

pub fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    let clean: String = hex
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect();
    if !clean.len().is_multiple_of(2) || clean.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    for &[hi_b, lo_b] in bytes.as_chunks::<2>().0 {
        let hi = (hi_b as char).to_digit(16)?;
        let lo = (lo_b as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// Constant-time byte slice equality check (avoids timing side channels on PIN / SHA-256).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn sha256_text(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    encode_hex_lower(&digest)
}

/// Prevent echo loops between PC and Android using SHA-256 content hashes.
#[derive(Debug, Default)]
pub struct ClipboardLoopGuard {
    pub last_hash: String,
}

impl ClipboardLoopGuard {
    pub fn new() -> Self {
        Self {
            last_hash: String::new(),
        }
    }

    pub fn should_accept(&mut self, text: &str, incoming_hash: Option<&str>) -> (bool, String) {
        if text.is_empty() {
            return (false, String::new());
        }
        let digest = incoming_hash
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| sha256_text(text));
        if digest == self.last_hash {
            return (false, digest);
        }
        self.last_hash = digest.clone();
        (true, digest)
    }
}

pub fn load_kopru_config(path: Option<&Path>) -> serde_json::Map<String, Value> {
    let fp = path.map(PathBuf::from).unwrap_or_else(kopru_config_path);
    let mut cfg = serde_json::Map::new();
    cfg.insert("auto_clipboard".into(), Value::Bool(true));
    if let Ok(raw) = fs::read_to_string(&fp) {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
            for (k, v) in map {
                cfg.insert(k, v);
            }
        }
    }
    cfg
}

pub fn is_auto_clipboard_enabled(path: Option<&Path>) -> bool {
    load_kopru_config(path)
        .get("auto_clipboard")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

pub fn set_auto_clipboard_enabled(enabled: bool, path: Option<&Path>) -> bool {
    let fp = path.map(PathBuf::from).unwrap_or_else(kopru_config_path);
    let mut cfg = load_kopru_config(Some(&fp));
    cfg.insert("auto_clipboard".into(), Value::Bool(enabled));
    cfg.insert("updated_at".into(), Value::String(utc_now_rfc3339()));
    if let Some(parent) = fp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(rendered) = serde_json::to_string_pretty(&Value::Object(cfg)) {
        let _ = fs::write(&fp, format!("{rendered}\n"));
    }
    enabled
}

pub fn get_or_create_pin(path: Option<&Path>) -> String {
    let fp = path.map(PathBuf::from).unwrap_or_else(pin_file_path);
    if let Ok(raw) = fs::read_to_string(&fp) {
        let trimmed = raw.trim();
        if trimmed.len() >= 4 && trimmed.chars().all(|c| c.is_ascii_digit()) {
            return trimmed.to_string();
        }
    }
    let mut rand_buf = [0u8; 4];
    let _ = random_bytes(&mut rand_buf);
    let num = (u32::from_be_bytes(rand_buf) % 900_000) + 100_000;
    let pin = format!("{num:06}");
    if let Some(parent) = fp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(&fp)
    {
        let _ = writeln!(file, "{pin}");
        let _ = fs::set_permissions(&fp, fs::Permissions::from_mode(0o600));
    }
    pin
}

/// Best-effort LAN IPv4 detection without sending external packets.
pub fn detect_lan_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("192.0.2.1:80").is_ok() {
            if let Ok(local) = sock.local_addr() {
                let ip = local.ip().to_string();
                if !ip.starts_with("127.") {
                    return ip;
                }
            }
        }
    }
    "127.0.0.1".into()
}

pub fn get_hostname() -> String {
    fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| env::var("HOSTNAME").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| "boru-os".into())
}

/// Build the BörüKöprü v2.0 TLS-pinned pairing URI:
/// `borukopru://<ip>:<http_port>?pin=<pin>&udp=<udp_port>&fp=<sha256_hex>`
pub fn build_pairing_uri(
    host: &str,
    http_port: u16,
    udp_port: u16,
    pin: &str,
    fp: &str,
) -> String {
    format!("borukopru://{host}:{http_port}?pin={pin}&udp={udp_port}&fp={fp}")
}

/// Build the HTTPS APK download URL (plain HTTP is never advertised).
pub fn build_apk_url(host: &str, http_port: u16) -> String {
    format!("https://{host}:{http_port}/download/boru-kopru.apk")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub size: u64,
    pub size_human: String,
    pub path: String,
    pub direction: String,
    pub timestamp: String,
}

pub fn load_archive(path: Option<&Path>) -> Vec<ArchiveRecord> {
    let fp = path.map(PathBuf::from).unwrap_or_else(archive_file_path);
    let Ok(raw) = fs::read_to_string(&fp) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<ArchiveRecord>>(&raw).unwrap_or_default()
}

pub fn append_archive_record(
    name: &str,
    kind: &str,
    size: u64,
    local_path: &str,
    direction: &str,
    archive_path: Option<&Path>,
) -> ArchiveRecord {
    let fp = archive_path
        .map(PathBuf::from)
        .unwrap_or_else(archive_file_path);
    let mut items = load_archive(Some(&fp));
    let rec = ArchiveRecord {
        id: random_hex(5),
        name: name.to_string(),
        kind: kind.to_string(),
        size,
        size_human: format_bytes(size),
        path: local_path.to_string(),
        direction: direction.to_string(),
        timestamp: utc_now_rfc3339(),
    };
    items.insert(0, rec.clone());
    items.truncate(200);
    if let Some(parent) = fp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(rendered) = serde_json::to_string_pretty(&items) {
        let _ = fs::write(&fp, format!("{rendered}\n"));
    }
    rec
}

pub fn parse_kopru_message(raw_text: &str) -> Option<Value> {
    let obj: Value = serde_json::from_str(raw_text).ok()?;
    if obj.is_object() && obj.get("type").and_then(Value::as_str).is_some() {
        Some(obj)
    } else {
        None
    }
}

/// Sanitize a filename from remote upload or query string to prevent path traversal.
pub fn sanitize_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("dosya.bin")
        .trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "dosya.bin".into()
    } else {
        cleaned
    }
}

/// Send live drawing / stylus hover / clear message to `boru-kopru-overlay` Unix socket.
pub fn forward_to_overlay(msg: &Value) {
    let sp = overlay_sock_path();
    if !sp.exists() {
        return;
    }
    if let Ok(sock) = UnixDatagram::unbound() {
        if let Ok(mut payload) = serde_json::to_string(msg) {
            payload.push('\n');
            let _ = sock.send_to(payload.as_bytes(), &sp);
        }
    }
}

/// Truncate a UTF-8 string cleanly at at most `max_chars` Unicode scalar values.
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Check if an executable exists on PATH without invoking a shell.
pub fn which_program(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return if p.is_file() { Some(p) } else { None };
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub fn make_overlay_cmd(kind: &str) -> Value {
    json!({ "type": kind })
}
