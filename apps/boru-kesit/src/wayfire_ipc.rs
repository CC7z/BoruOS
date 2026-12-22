//! Native Wayfire Unix-Socket IPC & XDG Desktop Portal (D-Bus) fallback protocols.
//! Zero Hyprland dependency — engineered natively for Wayfire & standard Wayland.

use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk4::gio;
use gtk4::glib;
use gtk4::glib::prelude::ToVariant;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRect {
    pub id: i64,
    pub title: String,
    pub app_id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub focused: bool,
}

impl WindowRect {
    pub fn slurp_rect(&self) -> String {
        format!("{},{} {}x{}", self.x, self.y, self.width, self.height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorRect {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl MonitorRect {
    pub fn slurp_rect(&self) -> String {
        format!("{},{} {}x{}", self.x, self.y, self.width, self.height)
    }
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

pub fn has_cli_tool(name: &str) -> bool {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            if dir.join(name).is_file() {
                return true;
            }
        }
    }
    false
}

pub fn detect_active_protocol_label() -> &'static str {
    if wayfire_socket_path().is_some() {
        "Wayfire IPC + wlroots"
    } else if has_cli_tool("grim") {
        "Wayland wlroots (grim)"
    } else {
        "XDG Desktop Portal"
    }
}

pub fn encode_wayfire_frame(json_bytes: &[u8]) -> Vec<u8> {
    let len = json_bytes.len() as u32;
    let mut out = Vec::with_capacity(4 + json_bytes.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(json_bytes);
    out
}

pub fn wayfire_call_socket(sock_path: &Path, method: &str) -> Result<Value, String> {
    let mut stream = UnixStream::connect(sock_path)
        .map_err(|e| format!("Wayfire IPC soketine bağlanılamadı: {e}"))?;
    let timeout = Some(Duration::from_millis(1500));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    let payload = serde_json::to_vec(&json!({ "method": method }))
        .map_err(|e| format!("IPC JSON hatası: {e}"))?;
    let frame = encode_wayfire_frame(&payload);
    stream
        .write_all(&frame)
        .map_err(|e| format!("Wayfire IPC yazma hatası: {e}"))?;

    let mut len_buf = [0u8; 4];
    stream
        .read_exact(&mut len_buf)
        .map_err(|e| format!("Wayfire IPC başlık okuma hatası: {e}"))?;
    let resp_len = u32::from_le_bytes(len_buf) as usize;
    if resp_len == 0 || resp_len > 16 * 1024 * 1024 {
        return Err("Wayfire IPC geçersiz yanıt boyutu.".into());
    }
    let mut resp_buf = vec![0u8; resp_len];
    stream
        .read_exact(&mut resp_buf)
        .map_err(|e| format!("Wayfire IPC yanıt okuma hatası: {e}"))?;
    let val: Value = serde_json::from_slice(&resp_buf)
        .map_err(|e| format!("Wayfire IPC JSON ayrıştırma hatası: {e}"))?;
    Ok(val)
}

fn parse_view_obj(v: &Value) -> Option<WindowRect> {
    let mapped = v.get("mapped").and_then(|x| x.as_bool()).unwrap_or(true);
    let minimized = v.get("minimized").and_then(|x| x.as_bool()).unwrap_or(false);
    if !mapped || minimized {
        return None;
    }
    if let Some(ty) = v.get("type").and_then(|x| x.as_str()) {
        if ty != "toplevel" && !ty.is_empty() {
            return None;
        }
    }
    let geom = v.get("geometry")?;
    let x = geom.get("x").and_then(|n| n.as_i64())? as i32;
    let y = geom.get("y").and_then(|n| n.as_i64())? as i32;
    let width = geom.get("width").and_then(|n| n.as_i64())? as i32;
    let height = geom.get("height").and_then(|n| n.as_i64())? as i32;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(WindowRect {
        id: v.get("id").and_then(|n| n.as_i64()).unwrap_or(0),
        title: v.get("title").and_then(|s| s.as_str()).unwrap_or("").to_string(),
        app_id: v.get("app-id").and_then(|s| s.as_str()).unwrap_or("").to_string(),
        x,
        y,
        width,
        height,
        focused: v.get("activated").and_then(|b| b.as_bool()).unwrap_or(false),
    })
}

pub fn list_wayfire_views_at(sock_path: &Path) -> Result<Vec<WindowRect>, String> {
    let val = wayfire_call_socket(sock_path, "window-rules/list-views")?;
    let arr = val
        .as_array()
        .or_else(|| val.get("views").and_then(|v| v.as_array()))
        .ok_or_else(|| "Wayfire list-views dizisi bulunamadı.".to_string())?;
    Ok(arr.iter().filter_map(parse_view_obj).collect())
}

pub fn get_wayfire_focused_view_at(sock_path: &Path) -> Result<Option<WindowRect>, String> {
    let val = wayfire_call_socket(sock_path, "window-rules/get-focused-view")?;
    let view_val = val.get("info").unwrap_or(&val);
    if view_val.is_null() {
        return Ok(None);
    }
    Ok(parse_view_obj(view_val))
}

pub fn list_wayfire_outputs_at(sock_path: &Path) -> Result<Vec<MonitorRect>, String> {
    let val = wayfire_call_socket(sock_path, "window-rules/list-outputs")?;
    let arr = val
        .as_array()
        .or_else(|| val.get("outputs").and_then(|v| v.as_array()))
        .ok_or_else(|| "Wayfire list-outputs dizisi bulunamadı.".to_string())?;
    let mut out = Vec::new();
    for item in arr {
        let Some(geom) = item.get("geometry") else {
            continue;
        };
        let x = geom.get("x").and_then(|n| n.as_i64()).unwrap_or(0) as i32;
        let y = geom.get("y").and_then(|n| n.as_i64()).unwrap_or(0) as i32;
        let width = geom.get("width").and_then(|n| n.as_i64()).unwrap_or(0) as i32;
        let height = geom.get("height").and_then(|n| n.as_i64()).unwrap_or(0) as i32;
        if width <= 0 || height <= 0 {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|s| s.as_str())
            .unwrap_or("OUTPUT")
            .to_string();
        out.push(MonitorRect {
            name,
            x,
            y,
            width,
            height,
        });
    }
    Ok(out)
}

pub fn list_wayfire_views() -> Result<Vec<WindowRect>, String> {
    let sock = wayfire_socket_path()
        .ok_or_else(|| "WAYFIRE_SOCKET bulunamadı (ipc / ipc-rules etkin olmalı).".to_string())?;
    list_wayfire_views_at(&sock)
}

pub fn get_wayfire_focused_view() -> Result<Option<WindowRect>, String> {
    let sock = wayfire_socket_path()
        .ok_or_else(|| "WAYFIRE_SOCKET bulunamadı.".to_string())?;
    get_wayfire_focused_view_at(&sock)
}

pub fn list_wayfire_outputs() -> Result<Vec<MonitorRect>, String> {
    let sock = wayfire_socket_path()
        .ok_or_else(|| "WAYFIRE_SOCKET bulunamadı.".to_string())?;
    list_wayfire_outputs_at(&sock)
}

/// Percent-decode a `file://` URI into a local filesystem `PathBuf`.
pub fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file://")?;
    let slash = rest.find('/')?;
    let enc = &rest[slash..];
    let src = enc.as_bytes();
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'%' && i + 2 < src.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(src[i + 1]), hex_nibble(src[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(src[i]);
        i += 1;
    }
    String::from_utf8(out).ok().map(PathBuf::from)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Invoke `org.freedesktop.portal.Screenshot` using a dedicated per-call `MainContext` (non-blocking to UI).
fn call_portal_method(
    method: &str,
    options: HashMap<&str, glib::Variant>,
) -> Result<(u32, glib::Variant), String> {
    let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)
        .map_err(|e| format!("Oturum D-Bus bağlantısı açılamadı: {e}"))?;
    let unique = conn
        .unique_name()
        .ok_or_else(|| "D-Bus benzersiz adı alınamadı.".to_string())?;
    let sender_clean = unique
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let token = format!("borukesit_{}_{}", std::process::id(), glib::monotonic_time());
    let req_path = format!("/org/freedesktop/portal/desktop/request/{sender_clean}/{token}");

    let ctx = glib::MainContext::new();
    let _guard = ctx
        .acquire()
        .map_err(|_| "D-Bus MainContext kilitlenemedi.".to_string())?;
    let main_loop = glib::MainLoop::new(Some(&ctx), false);
    let result: Rc<RefCell<Option<(u32, glib::Variant)>>> = Rc::new(RefCell::new(None));

    let res_cb = result.clone();
    let loop_cb = main_loop.clone();
    let sub_id = conn.signal_subscribe(
        Some("org.freedesktop.portal.Desktop"),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&req_path),
        None,
        gio::DBusSignalFlags::NONE,
        move |_, _, _, _, _, params| {
            if let Some((code, dict)) = params.get::<(u32, glib::Variant)>() {
                *res_cb.borrow_mut() = Some((code, dict));
            }
            loop_cb.quit();
        },
    );

    let mut opts = options;
    opts.insert("handle_token", token.to_variant());
    let opts_variant = opts.to_variant();
    let params = ("", opts_variant).to_variant();

    let call_res = conn.call_sync(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Screenshot",
        method,
        Some(&params),
        None,
        gio::DBusCallFlags::NONE,
        5_000,
        None::<&gio::Cancellable>,
    );
    if let Err(err) = call_res {
        conn.signal_unsubscribe(sub_id);
        return Err(format!("XDG Portal {method} çağrısı başarısız: {err}"));
    }

    let loop_to = main_loop.clone();
    let timeout_src = glib::timeout_source_new(
        Duration::from_secs(60),
        None,
        glib::Priority::DEFAULT,
        move || {
            loop_to.quit();
            glib::ControlFlow::Break
        },
    );
    timeout_src.attach(Some(&ctx));

    main_loop.run();
    timeout_src.destroy();
    conn.signal_unsubscribe(sub_id);

    let out = result
        .borrow_mut()
        .take()
        .ok_or_else(|| "XDG Portal yanıt vermedi veya zaman aşımına uğradı.".to_string());
    out
}

pub fn portal_screenshot(interactive: bool) -> Result<PathBuf, String> {
    let mut opts: HashMap<&str, glib::Variant> = HashMap::new();
    opts.insert("interactive", interactive.to_variant());
    let (code, dict_v) = call_portal_method("Screenshot", opts)?;
    if code != 0 {
        return Err("Portal ekran yakalama iptal edildi.".into());
    }
    let dict = dict_v
        .get::<HashMap<String, glib::Variant>>()
        .ok_or_else(|| "Portal yanıt sözlüğü okunamadı.".to_string())?;
    let uri = dict
        .get("uri")
        .and_then(|v| v.get::<String>())
        .ok_or_else(|| "Portal URI bilgisi dönmedi.".to_string())?;
    decode_file_uri(&uri).ok_or_else(|| format!("Portal URI çözümlenemedi: {uri}"))
}

pub fn portal_pick_color() -> Result<(u8, u8, u8), String> {
    let opts: HashMap<&str, glib::Variant> = HashMap::new();
    let (code, dict_v) = call_portal_method("PickColor", opts)?;
    if code != 0 {
        return Err("Portal renk seçimi iptal edildi.".into());
    }
    let dict = dict_v
        .get::<HashMap<String, glib::Variant>>()
        .ok_or_else(|| "Portal renk yanıtı okunamadı.".to_string())?;
    let (r, g, b) = dict
        .get("color")
        .and_then(|v| v.get::<(f64, f64, f64)>())
        .ok_or_else(|| "Portal color değeri eksik.".to_string())?;
    Ok((
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
    ))
}
