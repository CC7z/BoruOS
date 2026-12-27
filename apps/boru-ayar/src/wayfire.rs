//! Native Wayfire 0.11 Unix-Socket IPC client & comment-preserving atomic `wayfire.ini` editor.
//! Built directly for Wayfire 0.11.

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct WayfireOutput {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f64,
    pub refresh_hz: f64,
    pub transform: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WayfireBinding {
    pub id: String,
    pub combo: String,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WayfireAutostart {
    pub key: String,
    pub command: String,
    pub enabled: bool,
}

pub fn wayfire_socket_path() -> Option<PathBuf> {
    let raw = env::var("WAYFIRE_SOCKET").ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = PathBuf::from(trimmed);
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

pub fn is_wayfire_active() -> bool {
    wayfire_socket_path().is_some()
}

pub fn user_wayfire_ini_path() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("wayfire.ini");
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/root".into());
    PathBuf::from(home).join(".config").join("wayfire.ini")
}

fn encode_frame(payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32;
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(payload);
    buf
}

pub fn wayfire_ipc_call(method: &str, data: Option<Value>) -> Result<Value, String> {
    let sock = wayfire_socket_path()
        .ok_or_else(|| "Aktif Wayfire IPC soketi ($WAYFIRE_SOCKET) bulunamadı.".to_string())?;
    wayfire_ipc_call_at(&sock, method, data)
}

pub fn wayfire_ipc_call_at(
    sock_path: &Path,
    method: &str,
    data: Option<Value>,
) -> Result<Value, String> {
    let mut stream = UnixStream::connect(sock_path)
        .map_err(|e| format!("Wayfire IPC bağlantı hatası: {e}"))?;
    let timeout = Some(Duration::from_millis(1200));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    let msg = match data {
        Some(d) => json!({ "method": method, "data": d }),
        None => json!({ "method": method }),
    };
    let bytes = serde_json::to_vec(&msg).map_err(|e| format!("IPC JSON hatası: {e}"))?;
    stream
        .write_all(&encode_frame(&bytes))
        .map_err(|e| format!("Wayfire IPC yazma hatası: {e}"))?;

    let mut len_buf = [0u8; 4];
    stream
        .read_exact(&mut len_buf)
        .map_err(|e| format!("Wayfire IPC yanıt başlığı hatası: {e}"))?;
    let resp_len = u32::from_le_bytes(len_buf) as usize;
    if resp_len == 0 || resp_len > 16 * 1024 * 1024 {
        return Err("Wayfire IPC geçersiz yanıt boyutu.".into());
    }
    let mut resp_buf = vec![0u8; resp_len];
    stream
        .read_exact(&mut resp_buf)
        .map_err(|e| format!("Wayfire IPC yanıt okuma hatası: {e}"))?;
    serde_json::from_slice(&resp_buf).map_err(|e| format!("Wayfire IPC JSON ayrıştırma hatası: {e}"))
}

pub fn list_wayfire_outputs() -> Vec<WayfireOutput> {
    let Ok(val) = wayfire_ipc_call("window-rules/list-outputs", None) else {
        return Vec::new();
    };
    let arr = val
        .as_array()
        .or_else(|| val.get("outputs").and_then(|o| o.as_array()));
    let Some(items) = arr else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(name) = item.get("name").and_then(|s| s.as_str()) else {
            continue;
        };
        let geom = item.get("geometry").unwrap_or(item);
        let x = geom.get("x").and_then(|n| n.as_i64()).unwrap_or(0) as i32;
        let y = geom.get("y").and_then(|n| n.as_i64()).unwrap_or(0) as i32;
        let width = geom.get("width").and_then(|n| n.as_i64()).unwrap_or(1920) as i32;
        let height = geom.get("height").and_then(|n| n.as_i64()).unwrap_or(1080) as i32;
        let scale = item.get("scale").and_then(|n| n.as_f64()).unwrap_or(1.0);
        let refresh_hz = item
            .get("refresh")
            .or_else(|| item.get("refresh_rate"))
            .and_then(|n| n.as_f64())
            .map(|r| if r > 1000.0 { r / 1000.0 } else { r })
            .unwrap_or(60.0);
        let transform = item
            .get("transform")
            .and_then(|s| s.as_str())
            .unwrap_or("normal")
            .to_string();
        out.push(WayfireOutput {
            name: name.to_string(),
            x,
            y,
            width,
            height,
            scale,
            refresh_hz,
            transform,
        });
    }
    out
}

pub fn set_wayfire_option_live(section: &str, option: &str, value: Value) -> Result<(), String> {
    if !is_wayfire_active() {
        return Ok(());
    }
    let full_opt = format!("{section}/{option}");
    let _ = wayfire_ipc_call(
        "wayfire/set-option",
        Some(json!({ "option": full_opt, "value": value })),
    )?;
    Ok(())
}

/* ---------------- Comment-Preserving Atomic Wayfire INI ---------------- */

#[derive(Clone, Debug)]
enum IniLine {
    Raw(String),
    Section(String),
    KeyVal { key: String, val: String },
}

#[derive(Clone, Debug)]
pub struct WayfireIni {
    path: PathBuf,
    lines: Vec<IniLine>,
}

impl WayfireIni {
    pub fn load_default() -> Self {
        let user_path = user_wayfire_ini_path();
        if user_path.is_file() {
            return Self::load_from(&user_path);
        }
        let sys_path = PathBuf::from("/etc/boru-os/wayfire/wayfire.ini");
        if sys_path.is_file() {
            let mut ini = Self::load_from(&sys_path);
            ini.path = user_path;
            return ini;
        }
        Self::from_str_with_path(DEFAULT_WAYFIRE_INI, user_path)
    }

    pub fn load_from(path: &Path) -> Self {
        let text = fs::read_to_string(path).unwrap_or_default();
        Self::from_str_with_path(&text, path.to_path_buf())
    }

    pub fn from_str_with_path(content: &str, path: PathBuf) -> Self {
        let mut lines = Vec::new();
        for raw in content.lines() {
            let trimmed = raw.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 3 {
                let sec = trimmed[1..trimmed.len() - 1].trim().to_string();
                lines.push(IniLine::Section(sec));
            } else if trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.is_empty() {
                lines.push(IniLine::Raw(raw.to_string()));
            } else if let Some((k, v)) = raw.split_once('=') {
                lines.push(IniLine::KeyVal {
                    key: k.trim().to_string(),
                    val: v.trim().to_string(),
                });
            } else {
                lines.push(IniLine::Raw(raw.to_string()));
            }
        }
        Self { path, lines }
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            match line {
                IniLine::Raw(s) => out.push_str(s),
                IniLine::Section(sec) => {
                    out.push('[');
                    out.push_str(sec);
                    out.push(']');
                }
                IniLine::KeyVal { key, val } => {
                    out.push_str(key);
                    out.push_str(" = ");
                    out.push_str(val);
                }
            }
            out.push('\n');
        }
        out
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        let mut cur_sec = "";
        for line in &self.lines {
            match line {
                IniLine::Section(s) => cur_sec = s.as_str(),
                IniLine::KeyVal { key: k, val: v } => {
                    if cur_sec == section && k == key {
                        return Some(v.as_str());
                    }
                }
                IniLine::Raw(_) => {}
            }
        }
        None
    }

    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let mut cur_sec = String::new();
        let mut sec_end: Option<usize> = None;
        for (idx, line) in self.lines.iter_mut().enumerate() {
            match line {
                IniLine::Section(s) => {
                    if cur_sec == section && sec_end.is_none() {
                        sec_end = Some(idx);
                    }
                    cur_sec = s.clone();
                }
                IniLine::KeyVal { key: k, val: v } => {
                    if cur_sec == section && k == key {
                        *v = value.to_string();
                        return;
                    }
                }
                IniLine::Raw(_) => {}
            }
        }
        if cur_sec == section && sec_end.is_none() {
            sec_end = Some(self.lines.len());
        }
        if let Some(insert_at) = sec_end {
            let mut pos = insert_at;
            while pos > 0 {
                if matches!(self.lines[pos - 1], IniLine::Raw(ref s) if s.trim().is_empty()) {
                    pos -= 1;
                } else {
                    break;
                }
            }
            self.lines.insert(
                pos,
                IniLine::KeyVal {
                    key: key.to_string(),
                    val: value.to_string(),
                },
            );
        } else {
            if !self.lines.is_empty()
                && !matches!(self.lines.last(), Some(IniLine::Raw(ref s)) if s.trim().is_empty())
            {
                self.lines.push(IniLine::Raw(String::new()));
            }
            self.lines.push(IniLine::Section(section.to_string()));
            self.lines.push(IniLine::KeyVal {
                key: key.to_string(),
                val: value.to_string(),
            });
        }
    }

    pub fn remove_key(&mut self, section: &str, key: &str) {
        let mut cur_sec = String::new();
        let mut idx_to_rm = None;
        for (idx, line) in self.lines.iter().enumerate() {
            match line {
                IniLine::Section(s) => cur_sec = s.clone(),
                IniLine::KeyVal { key: k, .. } if cur_sec == section && k == key => {
                    idx_to_rm = Some(idx);
                    break;
                }
                _ => {}
            }
        }
        if let Some(i) = idx_to_rm {
            self.lines.remove(i);
        }
    }

    pub fn section_entries(&self, section: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut cur_sec = "";
        for line in &self.lines {
            match line {
                IniLine::Section(s) => cur_sec = s.as_str(),
                IniLine::KeyVal { key, val } if cur_sec == section => {
                    out.push((key.clone(), val.clone()));
                }
                _ => {}
            }
        }
        out
    }

    pub fn save_atomic(&self) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "Geçersiz wayfire.ini yolu".to_string())?;
        fs::create_dir_all(parent).map_err(|e| format!("Dizin oluşturulamadı: {e}"))?;

        let bak = self.path.with_extension("ini.bak");
        if self.path.is_file() && !bak.exists() {
            let _ = fs::copy(&self.path, &bak);
        }

        let tmp = self.path.with_extension(format!("ini.tmp.{}", std::process::id()));
        let content = self.render();
        {
            let mut f = fs::File::create(&tmp).map_err(|e| format!("Geçici dosya hatası: {e}"))?;
            f.write_all(content.as_bytes())
                .map_err(|e| format!("Yazma hatası: {e}"))?;
            f.sync_all().map_err(|e| format!("Senkronizasyon hatası: {e}"))?;
        }
        fs::rename(&tmp, &self.path).map_err(|e| format!("Atomik taşıma hatası: {e}"))?;
        Ok(())
    }

    /* Typed helpers */

    pub fn plugin_enabled(&self, plugin: &str) -> bool {
        self.get("core", "plugins")
            .unwrap_or("")
            .split_whitespace()
            .any(|p| p == plugin)
    }

    pub fn set_plugin_enabled(&mut self, plugin: &str, enabled: bool) {
        let mut plugins: Vec<String> = self
            .get("core", "plugins")
            .unwrap_or("")
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        plugins.retain(|p| p != plugin);
        if enabled {
            plugins.push(plugin.to_string());
        }
        self.set("core", "plugins", &plugins.join(" "));
    }

    pub fn set_output_mode(
        &mut self,
        output_name: &str,
        mode: &str,
        scale: f64,
        transform: &str,
        pos: Option<(i32, i32)>,
    ) {
        let sec = format!("output:{output_name}");
        self.set(&sec, "mode", mode);
        self.set(&sec, "scale", &format!("{scale:.2}"));
        self.set(&sec, "transform", transform);
        if let Some((x, y)) = pos {
            self.set(&sec, "position", &format!("{x},{y}"));
        }
    }

    pub fn list_bindings(&self) -> Vec<WayfireBinding> {
        let entries = self.section_entries("command");
        let mut out = Vec::new();
        for (k, v) in &entries {
            if let Some(id) = k.strip_prefix("binding_") {
                let cmd_key = format!("command_{id}");
                let command = entries
                    .iter()
                    .find(|(ek, _)| ek == &cmd_key)
                    .map(|(_, ev)| ev.clone())
                    .unwrap_or_default();
                out.push(WayfireBinding {
                    id: id.to_string(),
                    combo: v.clone(),
                    command,
                });
            }
        }
        if out.is_empty() {
            return default_boru_wayfire_bindings();
        }
        out
    }

    pub fn upsert_binding(&mut self, id: &str, combo: &str, command: &str) {
        let clean_id: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if clean_id.is_empty() {
            return;
        }
        self.set("command", &format!("binding_{clean_id}"), combo.trim());
        self.set("command", &format!("command_{clean_id}"), command.trim());
    }

    pub fn remove_binding(&mut self, id: &str) {
        self.remove_key("command", &format!("binding_{id}"));
        self.remove_key("command", &format!("command_{id}"));
    }

    pub fn list_autostart(&self) -> Vec<WayfireAutostart> {
        let entries = self.section_entries("autostart");
        entries
            .into_iter()
            .map(|(k, v)| {
                let (enabled, command) = if let Some(rest) = v.strip_prefix('#') {
                    (false, rest.trim().to_string())
                } else {
                    (true, v)
                };
                WayfireAutostart {
                    key: k,
                    command,
                    enabled,
                }
            })
            .collect()
    }

    pub fn set_autostart_enabled(&mut self, key: &str, command: &str, enabled: bool) {
        let val = if enabled {
            command.trim().to_string()
        } else {
            format!("# {}", command.trim())
        };
        self.set("autostart", key, &val);
    }
}

pub fn default_boru_wayfire_bindings() -> Vec<WayfireBinding> {
    vec![
        WayfireBinding {
            id: "terminal".into(),
            combo: "<super> KEY_ENTER".into(),
            command: "boru-terminal".into(),
        },
        WayfireBinding {
            id: "files".into(),
            combo: "<super> KEY_E".into(),
            command: "boru-files".into(),
        },
        WayfireBinding {
            id: "settings".into(),
            combo: "<super> KEY_I".into(),
            command: "boru-ayar".into(),
        },
        WayfireBinding {
            id: "kesit".into(),
            combo: "KEY_PRINT".into(),
            command: "boru-kesit".into(),
        },
        WayfireBinding {
            id: "theme".into(),
            combo: "<super> <shift> KEY_T".into(),
            command: "boru-theme toggle".into(),
        },
        WayfireBinding {
            id: "sozluk".into(),
            combo: "<super> KEY_T".into(),
            command: "boru-sozluk --popup".into(),
        },
        WayfireBinding {
            id: "drop".into(),
            combo: "<super> KEY_V".into(),
            command: "qs ipc -p /etc/boru-os/quickshell/shell.qml call boru toggleDrop".into(),
        },
        WayfireBinding {
            id: "replay".into(),
            combo: "<alt> KEY_F10".into(),
            command: "boru-golged save".into(),
        },
        WayfireBinding {
            id: "lock".into(),
            combo: "<super> KEY_L".into(),
            command: "boru-lock".into(),
        },
    ]
}

pub const DEFAULT_WAYFIRE_INI: &str = r#"# Börü OS Wayfire 0.11 Yapılandırması (BörüAyar v2.0)

[core]
plugins = alpha animate autostart blur command decoration expo fast-switcher foreign-toplevel grid ipc ipc-rules move place resize scale session-lock shortcuts-inhibit simple-tile vswitch window-rules wm-actions
vwidth = 5
vheight = 1
preferred_decoration_mode = client
close_top_view = <super> KEY_Q
background_color = #F2E6D8FF

[input]
xkb_layout = tr,us
xkb_variant =
xkb_options = grp:alt_shift_toggle
kb_repeat_delay = 300
kb_repeat_rate = 35
mouse_cursor_speed = 0.0
mouse_accel_profile = default
natural_scroll = true
tap_to_click = true
disable_while_typing = true
touchpad_cursor_speed = 0.2

[animate]
duration = 200ms circle

[blur]
method = kawase
kawase_iterations = 3
kawase_passes = 3
kawase_offset = 2.0
kawase_degrade = 3
saturation = 0.95

[decoration]
border_size = 0
corner_radius = 20

[vswitch]
duration = 220ms circle
gap = 12
background = #F2E6D8FF
binding_1 = <super> KEY_1
binding_2 = <super> KEY_2
binding_3 = <super> KEY_3
binding_4 = <super> KEY_4
binding_5 = <super> KEY_5

[grid]
duration = 180ms circle
slot_l = <super> KEY_LEFT
slot_r = <super> KEY_RIGHT
slot_c = <super> KEY_UP
restore = <super> KEY_DOWN

[simple-tile]
inner_gap_size = 6
outer_horiz_gap_size = 10
outer_vert_gap_size = 10
preview_border_width = 0

[expo]
toggle = <super> KEY_G
duration = 220ms circle

[scale]
toggle = <super> KEY_TAB
toggle_all = <super> <shift> KEY_TAB

[wm-actions]
toggle_fullscreen = <super> KEY_F
toggle_maximize = <super> <shift> KEY_M
minimize = <super> KEY_N

[command]
binding_terminal = <super> KEY_ENTER
command_terminal = boru-terminal
binding_files = <super> KEY_E
command_files = boru-files
binding_settings = <super> KEY_I
command_settings = boru-ayar
binding_kesit = KEY_PRINT
command_kesit = boru-shot area
binding_theme = <super> <shift> KEY_T
command_theme = boru-theme toggle
binding_lock = <super> KEY_L
command_lock = boru-lock

[autostart]
autostart_wf_shell = false
0_env = dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE WAYFIRE_SOCKET
polkit = /usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1
shell = quickshell -p /etc/boru-os/quickshell/shell.qml
dropd = boru-dropd watch
store = boru-store daemon
lofi = boru-lofi-daemon
kisad = boru-kisad
koprud = boru-koprud
idle = boru-idle
hosgeldin = boru-hosgeldin --if-first-boot
"#;
