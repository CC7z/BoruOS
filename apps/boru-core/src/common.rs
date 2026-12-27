//! Shared utilities for `boru-core` applets: paths, atomic JSON, process execution,
//! shell-word splitting (without spawning sh/bash), `/etc/passwd` lookup, and URL encoding.

use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Utc;
use rand::RngCore;
use serde_json::{Map, Value};

use crate::ffi;

pub const VERSION: &str = "2.0.0";
pub const SIGTERM: i32 = 15;
pub const SIGUSR1: i32 = 10;

pub fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub fn home_dir() -> PathBuf {
    if let Ok(h) = env::var("HOME") {
        if !h.trim().is_empty() {
            return PathBuf::from(h);
        }
    }
    let uid = ffi::get_uid();
    if let Some(u) = lookup_passwd_by_uid(uid) {
        return PathBuf::from(u.home);
    }
    PathBuf::from("/tmp")
}

pub fn runtime_dir() -> PathBuf {
    if let Ok(rt) = env::var("XDG_RUNTIME_DIR") {
        let trimmed = rt.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    PathBuf::from(format!("/run/user/{}", ffi::get_uid()))
}

pub fn config_home() -> PathBuf {
    if let Ok(v) = env::var("XDG_CONFIG_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".config")
}

pub fn data_home() -> PathBuf {
    if let Ok(v) = env::var("XDG_DATA_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".local").join("share")
}

pub fn cache_home() -> PathBuf {
    if let Ok(v) = env::var("XDG_CACHE_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".cache")
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return home_dir();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(raw)
}

pub fn current_username() -> String {
    if let Some(u) = lookup_passwd_by_uid(ffi::get_uid()) {
        return u.name;
    }
    env::var("USER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "boru".to_string())
}

#[derive(Debug, Clone)]
pub struct PasswdEntry {
    pub name: String,
    pub uid: u32,
    pub home: String,
    pub shell: String,
}

pub fn read_passwd_entries() -> Vec<PasswdEntry> {
    let Ok(txt) = fs::read_to_string("/etc/passwd") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in txt.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() < 7 {
            continue;
        }
        let Ok(uid) = parts[2].parse::<u32>() else {
            continue;
        };
        out.push(PasswdEntry {
            name: parts[0].to_string(),
            uid,
            home: parts[5].to_string(),
            shell: parts[6].to_string(),
        });
    }
    out
}

pub fn lookup_passwd_by_uid(uid: u32) -> Option<PasswdEntry> {
    read_passwd_entries().into_iter().find(|e| e.uid == uid)
}

pub fn lookup_passwd_by_name(name: &str) -> Option<PasswdEntry> {
    read_passwd_entries().into_iter().find(|e| e.name == name)
}

/// Find an executable on `$PATH` (or verify an explicit path).
pub fn which(bin: &str) -> Option<PathBuf> {
    let p = Path::new(bin);
    if bin.contains('/') {
        return is_executable_file(p).then(|| p.to_path_buf());
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if is_executable_file(&cand) {
            return Some(cand);
        }
    }
    None
}

pub fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
}

/// Run a program directly with arguments and optional stdin + timeout.
/// Returns `(exit_code, stdout, stderr)`.
pub fn run_cmd(
    program: &str,
    args: &[&str],
    stdin_text: Option<&str>,
    timeout: Duration,
) -> (i32, String, String) {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if stdin_text.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });

    let Ok(mut child) = cmd.spawn() else {
        return (127, String::new(), format!("Komut başlatılamadı: {program}"));
    };

    if let Some(input) = stdin_text {
        if let Some(mut sin) = child.stdin.take() {
            let _ = sin.write_all(input.as_bytes());
        }
    }

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                return match child.wait_with_output() {
                    Ok(out) => (
                        out.status.code().unwrap_or(1),
                        String::from_utf8_lossy(&out.stdout).into_owned(),
                        String::from_utf8_lossy(&out.stderr).into_owned(),
                    ),
                    Err(e) => (1, String::new(), e.to_string()),
                };
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return (124, String::new(), "Zaman aşımı".to_string());
                }
                thread::sleep(Duration::from_millis(12));
            }
            Err(e) => return (1, String::new(), e.to_string()),
        }
    }
}

pub fn run_cmd_owned(
    argv: &[String],
    stdin_text: Option<&str>,
    timeout: Duration,
) -> (i32, String, String) {
    if argv.is_empty() {
        return (127, String::new(), "Boş komut".to_string());
    }
    let refs: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    run_cmd(&argv[0], &refs, stdin_text, timeout)
}

/// Run an interactive/pass-through command inheriting stdio.
pub fn run_status(program: &str, args: &[String]) -> i32 {
    match Command::new(program).args(args).status() {
        Ok(st) => st.code().unwrap_or(1),
        Err(e) => {
            eprintln!("[boru-core] Çalıştırma hatası ({program}): {e}");
            1
        }
    }
}

pub fn read_json_object(path: &Path) -> Map<String, Value> {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
            return map;
        }
    }
    Map::new()
}

pub fn write_json_atomic(path: &Path, val: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        "{}.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("state.json"),
        std::process::id()
    ));
    let mut text = serde_json::to_string_pretty(val)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    text.push('\n');
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn random_hex(n_bytes: usize) -> String {
    let mut bytes = vec![0u8; n_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    let mut s = String::with_capacity(n_bytes * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Safe POSIX-like word splitter (supports single/double quotes and backslash escapes)
/// so commands are executed directly via `Command::new` without invoking `sh`/`bash`.
pub fn split_shell_words(input: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_token = false;

    for ch in input.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                cur.push(ch);
            }
            has_token = true;
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => escaped = true,
                _ => cur.push(ch),
            }
            has_token = true;
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                has_token = true;
            }
            '\'' => {
                in_single = true;
                has_token = true;
            }
            '"' => {
                in_double = true;
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    words.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            _ => {
                cur.push(ch);
                has_token = true;
            }
        }
    }
    if in_single || in_double {
        return Err("Kapatılmamış tırnak işareti".to_string());
    }
    if escaped {
        cur.push('\\');
    }
    if has_token {
        words.push(cur);
    }
    Ok(words)
}

/// Quote a single CLI argument for display (like Python `shlex.quote`).
pub fn shell_quote(arg: &str) -> String {
    if arg.is_empty() {
        return "''".to_string();
    }
    let safe = arg.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '@' | '%' | '_' | '+' | '=' | ':' | ',' | '.' | '/' | '-')
    });
    if safe {
        arg.to_string()
    } else {
        format!("'{}'", arg.replace('\'', "'\"'\"'"))
    }
}

pub fn shell_join(args: &[String]) -> String {
    args.iter()
        .map(|s| shell_quote(s))
        .collect::<Vec<_>>()
        .join(" ")
}

/// RFC 3986 / application/x-www-form-urlencoded query encoding.
pub fn url_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push('+'),
            other => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "%{other:02X}");
            }
        }
    }
    out
}

pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn path_to_file_uri(path: &Path) -> String {
    let s = path.to_string_lossy();
    let mut out = String::from("file://");
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(*b as char);
            }
            other => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "%{other:02X}");
            }
        }
    }
    out
}

pub fn is_valid_safe_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 48 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

pub fn has_help_flag(args: &[String]) -> bool {
    args.iter().any(|a| a == "-h" || a == "--help")
}

/// Set or clear DND state file and notify Quickshell if running.
pub fn set_dnd(enabled: bool) {
    let rt = runtime_dir();
    let _ = fs::create_dir_all(&rt);
    let dnd_file = rt.join("boru-dnd");
    if enabled {
        let _ = fs::write(&dnd_file, "1\n");
    } else if dnd_file.exists() {
        let _ = fs::remove_file(&dnd_file);
    }
    if which("qs").is_some() {
        let val = if enabled { "true" } else { "false" };
        let _ = run_cmd(
            "qs",
            &[
                "ipc",
                "-p",
                "/etc/boru-os/quickshell/shell.qml",
                "call",
                "boru",
                "setDnd",
                val,
            ],
            None,
            Duration::from_secs(2),
        );
    }
}

pub fn set_idle_inhibit(enabled: bool) {
    let rt = runtime_dir();
    let _ = fs::create_dir_all(&rt);
    let f = rt.join("boru-inhibit-idle");
    if enabled {
        let ts = Utc::now().timestamp();
        let _ = fs::write(&f, format!("{ts}\n"));
    } else if f.exists() {
        let _ = fs::remove_file(&f);
    }
}

pub fn default_iface() -> String {
    let (rc, out, _) = run_cmd("ip", &["route", "show", "default"], None, Duration::from_secs(3));
    if rc == 0 {
        let tokens: Vec<&str> = out.split_whitespace().collect();
        for win in tokens.windows(2) {
            if win[0] == "dev" && !win[1].is_empty() {
                return win[1].to_string();
            }
        }
    }
    String::new()
}
