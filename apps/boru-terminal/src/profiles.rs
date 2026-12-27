//! Profiles, persistent configuration, shell resolution, and matte color palettes for BörüTerminal.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block = 0,
    IBeam = 1,
    Underline = 2,
}

impl CursorShape {
    pub fn as_str(self) -> &'static str {
        match self {
            CursorShape::Block => "block",
            CursorShape::IBeam => "ibeam",
            CursorShape::Underline => "underline",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "ibeam" | "beam" | "cizgi" => CursorShape::IBeam,
            "underline" | "alt" => CursorShape::Underline,
            _ => CursorShape::Block,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermProfile {
    pub id: String,
    pub name: String,
    pub command: String,
    pub cwd: Option<String>,
    pub is_win: bool,
    pub is_root: bool,
    pub builtin: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TerminalConfig {
    pub font_size: f64,
    pub opacity: f64,
    pub always_dark: bool,
    pub cursor_shape: CursorShape,
    pub scrollback_lines: i64,
    pub custom_profiles: Vec<TermProfile>,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            font_size: 11.0,
            opacity: 0.96,
            always_dark: false,
            cursor_shape: CursorShape::Block,
            scrollback_lines: 15_000,
            custom_profiles: Vec::new(),
        }
    }
}

impl TerminalConfig {
    pub fn clamped(mut self) -> Self {
        self.font_size = self.font_size.clamp(8.0, 28.0);
        self.opacity = self.opacity.clamp(0.55, 1.0);
        self.scrollback_lines = self.scrollback_lines.clamp(1_000, 100_000);
        self
    }

    pub fn to_json(&self) -> Value {
        let profiles: Vec<Value> = self
            .custom_profiles
            .iter()
            .map(|p| {
                json!({
                    "id": p.id,
                    "name": p.name,
                    "command": p.command,
                    "cwd": p.cwd,
                    "is_win": p.is_win,
                    "is_root": p.is_root,
                })
            })
            .collect();
        json!({
            "font_size": self.font_size,
            "opacity": self.opacity,
            "always_dark": self.always_dark,
            "cursor_shape": self.cursor_shape.as_str(),
            "scrollback_lines": self.scrollback_lines,
            "custom_profiles": profiles,
        })
    }

    pub fn from_json(val: &Value) -> Self {
        let mut cfg = Self::default();
        if let Some(v) = val.get("font_size").and_then(|v| v.as_f64()) {
            cfg.font_size = v;
        }
        if let Some(v) = val.get("opacity").and_then(|v| v.as_f64()) {
            cfg.opacity = v;
        }
        if let Some(v) = val.get("always_dark").and_then(|v| v.as_bool()) {
            cfg.always_dark = v;
        }
        if let Some(v) = val.get("cursor_shape").and_then(|v| v.as_str()) {
            cfg.cursor_shape = CursorShape::from_str(v);
        }
        if let Some(v) = val.get("scrollback_lines").and_then(|v| v.as_i64()) {
            cfg.scrollback_lines = v;
        }
        if let Some(arr) = val.get("custom_profiles").and_then(|v| v.as_array()) {
            for (idx, item) in arr.iter().enumerate() {
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let command = item
                    .get("command")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if name.is_empty() || command.is_empty() {
                    continue;
                }
                let id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("custom-{idx}"));
                let cwd = item
                    .get("cwd")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let is_win = item
                    .get("is_win")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let is_root = item
                    .get("is_root")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                cfg.custom_profiles.push(TermProfile {
                    id,
                    name,
                    command,
                    cwd,
                    is_win,
                    is_root,
                    builtin: false,
                });
            }
        }
        cfg.clamped()
    }
}

pub fn config_path() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("boru-os").join("terminal.json")
}

pub fn load_config() -> TerminalConfig {
    load_config_from(&config_path())
}

pub fn load_config_from(path: &Path) -> TerminalConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return TerminalConfig::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return TerminalConfig::default();
    };
    TerminalConfig::from_json(&val)
}

pub fn save_config(cfg: &TerminalConfig) -> Result<(), String> {
    save_config_to(cfg, &config_path())
}

pub fn save_config_to(cfg: &TerminalConfig, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Dizin oluşturulamadı: {e}"))?;
    }
    let body = serde_json::to_string_pretty(&cfg.to_json())
        .map_err(|e| format!("JSON serileştirme hatası: {e}"))?;
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, body).map_err(|e| format!("Geçici dosya yazılamadı: {e}"))?;
    fs::rename(&tmp_path, path).map_err(|e| format!("Yapılandırma taşınamadı: {e}"))?;
    Ok(())
}

pub fn builtin_profiles() -> Vec<TermProfile> {
    vec![
        TermProfile {
            id: "builtin-bash".into(),
            name: "Bash (Linux)".into(),
            command: "__BASH__".into(),
            cwd: None,
            is_win: false,
            is_root: false,
            builtin: true,
        },
        TermProfile {
            id: "builtin-win-pwsh".into(),
            name: "BörüWin C:\\ (PowerShell)".into(),
            command: "__WIN_PWSH__".into(),
            cwd: None,
            is_win: true,
            is_root: false,
            builtin: true,
        },
        TermProfile {
            id: "builtin-win-cmd".into(),
            name: "BörüWin C:\\ (CMD)".into(),
            command: "__WIN_CMD__".into(),
            cwd: None,
            is_win: true,
            is_root: false,
            builtin: true,
        },
        TermProfile {
            id: "builtin-su".into(),
            name: "Root Kabuğu (SU)".into(),
            command: "__SU_ROOT__".into(),
            cwd: None,
            is_win: false,
            is_root: true,
            builtin: true,
        },
    ]
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub fn resolve_shell_command(
    win_mode: bool,
    win_cmd_mode: bool,
    root_mode: bool,
    extra_cmd: &[String],
) -> Vec<String> {
    if !extra_cmd.is_empty() {
        return extra_cmd.to_vec();
    }
    if win_cmd_mode {
        let wincmd = find_in_path("boru-wincmd")
            .unwrap_or_else(|| PathBuf::from("/usr/local/bin/boru-wincmd"));
        if wincmd.exists() {
            return vec![wincmd.to_string_lossy().into_owned(), "cmd".into()];
        }
        return vec!["boru-wincmd".into(), "cmd".into()];
    }
    if win_mode {
        let boru = find_in_path("boru").unwrap_or_else(|| PathBuf::from("/usr/local/bin/boru"));
        if boru.exists() {
            return vec![boru.to_string_lossy().into_owned(), "win".into()];
        }
        return vec!["boru-wincmd".into(), "pwsh".into()];
    }
    if root_mode {
        if find_in_path("sudo").is_some() {
            return vec!["sudo".into(), "-E".into(), "bash".into()];
        }
        return vec!["su".into()];
    }
    let shell = env::var("SHELL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/bin/bash".into());
    vec![shell, "-l".into()]
}

pub fn resolve_profile_argv(profile: &TermProfile) -> Vec<String> {
    match profile.command.as_str() {
        "__BASH__" => resolve_shell_command(false, false, false, &[]),
        "__WIN_PWSH__" => resolve_shell_command(true, false, false, &[]),
        "__WIN_CMD__" => resolve_shell_command(false, true, false, &[]),
        "__SU_ROOT__" => resolve_shell_command(false, false, true, &[]),
        cmd => {
            let trimmed = cmd.trim();
            if trimmed.is_empty() {
                return resolve_shell_command(false, false, false, &[]);
            }
            if contains_shell_meta(trimmed) {
                return vec!["/bin/bash".into(), "-lc".into(), trimmed.to_string()];
            }
            let parts = split_command_line(trimmed);
            if parts.is_empty() {
                resolve_shell_command(false, false, false, &[])
            } else {
                parts
            }
        }
    }
}

fn contains_shell_meta(cmd: &str) -> bool {
    cmd.chars()
        .any(|c| matches!(c, '|' | '>' | '<' | '&' | ';' | '$' | '`' | '\n'))
}

pub fn split_command_line(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_token = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => escaped = true,
                _ => current.push(ch),
            }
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
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            _ => {
                current.push(ch);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

pub fn build_term_env() -> Vec<String> {
    let mut env_vec: Vec<String> = Vec::new();
    let mut has_term = false;
    let mut has_colorterm = false;
    for (k, v) in env::vars() {
        if k == "TERM" {
            has_term = true;
        } else if k == "COLORTERM" {
            has_colorterm = true;
        }
        env_vec.push(format!("{k}={v}"));
    }
    if !has_term {
        env_vec.push("TERM=xterm-256color".into());
    }
    if !has_colorterm {
        env_vec.push("COLORTERM=truecolor".into());
    }
    env_vec
}

pub fn su_escalate_command() -> &'static str {
    if find_in_path("sudo").is_some() {
        " sudo -E bash\n"
    } else {
        " su\n"
    }
}

pub struct VteThemeColors {
    pub fg: &'static str,
    pub bg: &'static str,
    pub cursor: &'static str,
    pub palette: [&'static str; 16],
}

pub fn vte_colors_for_mode(is_dark: bool) -> VteThemeColors {
    if is_dark {
        // RAL 7016 matte palette
        VteThemeColors {
            fg: "#F2E6D8",
            bg: "#2B3033",
            cursor: "#FAF4EC",
            palette: [
                "#2B3033", "#E6938C", "#7FB39E", "#D9A76A",
                "#88AEC7", "#BDB3A7", "#5E8B7E", "#F2E6D8",
                "#4A5156", "#C84B31", "#7FB39E", "#D49B35",
                "#88AEC7", "#F2E6D8", "#5E8B7E", "#FAF4EC",
            ],
        }
    } else {
        // Kum Beji matte palette
        VteThemeColors {
            fg: "#2B3033",
            bg: "#FAF4EC",
            cursor: "#2B3033",
            palette: [
                "#2B3033", "#8F342E", "#2E5E4E", "#8C5A2B",
                "#35536B", "#575E63", "#5E8B7E", "#E8DAC9",
                "#4A5156", "#C84B31", "#2E5E4E", "#D49B35",
                "#35536B", "#575E63", "#5E8B7E", "#F2E6D8",
            ],
        }
    }
}
