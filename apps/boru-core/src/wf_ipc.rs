//! `boru-wf-ipc` — Wayfire 0.11 native UNIX domain socket JSON-IPC helper (4-byte LE framing).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::common::{has_help_flag, runtime_dir};

pub const WORKSPACE_COUNT: i64 = 5;
const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

pub fn encode_frame(obj: &Value) -> Vec<u8> {
    let raw = serde_json::to_vec(obj).unwrap_or_else(|_| b"{}".to_vec());
    let mut out = Vec::with_capacity(4 + raw.len());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&raw);
    out
}

pub fn decode_frame<R: Read>(reader: &mut R) -> Result<Value, String> {
    let mut hdr = [0u8; 4];
    reader
        .read_exact(&mut hdr)
        .map_err(|e| format!("Wayfire IPC bağlantısı kapandı: {e}"))?;
    let length = u32::from_le_bytes(hdr) as usize;
    if length == 0 || length > MAX_FRAME_LEN {
        return Err(format!("Geçersiz Wayfire IPC çerçeve boyutu: {length}"));
    }
    let mut payload = vec![0u8; length];
    reader
        .read_exact(&mut payload)
        .map_err(|e| format!("Wayfire IPC gövdesi okunamadı: {e}"))?;
    let text = String::from_utf8_lossy(&payload);
    let data: Value =
        serde_json::from_str(&text).map_err(|e| format!("Wayfire IPC JSON hatası: {e}"))?;
    if data.is_object() {
        Ok(data)
    } else {
        Ok(json!({ "value": data }))
    }
}

pub fn socket_path() -> Option<PathBuf> {
    if let Ok(raw) = env::var("WAYFIRE_SOCKET") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.exists() {
                return Some(p);
            }
        }
    }
    let rt = runtime_dir();
    if let Ok(rd) = fs::read_dir(&rt) {
        let mut cands: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("wayfire-wayland-") && n.ends_with(".socket"))
                    .unwrap_or(false)
            })
            .collect();
        cands.sort();
        if let Some(last) = cands.pop() {
            return Some(last);
        }
    }
    None
}

pub fn ipc_call(method: &str, data: Option<Value>, timeout: Duration) -> Result<Value, String> {
    let sp = socket_path()
        .ok_or_else(|| "Aktif Wayfire IPC soketi ($WAYFIRE_SOCKET) bulunamadı.".to_string())?;
    let mut msg = Map::new();
    msg.insert("method".into(), Value::String(method.to_string()));
    if let Some(d) = data {
        msg.insert("data".into(), d);
    }
    let mut stream =
        UnixStream::connect(&sp).map_err(|e| format!("Wayfire IPC bağlantı hatası: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let frame = encode_frame(&Value::Object(msg));
    stream
        .write_all(&frame)
        .map_err(|e| format!("Wayfire IPC yazma hatası: {e}"))?;
    decode_frame(&mut stream)
}

pub fn ws_index_to_coords(ws_id: i64) -> (i64, i64) {
    let clamped = ws_id.clamp(1, WORKSPACE_COUNT);
    (clamped - 1, 0)
}

pub fn coords_to_ws_index(x: i64, y: i64) -> i64 {
    (x + 1 + y * WORKSPACE_COUNT).clamp(1, WORKSPACE_COUNT)
}

pub fn parse_typed_value(raw: &str) -> Value {
    let s = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(s) {
        return v;
    }
    match s.to_ascii_lowercase().as_str() {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(s.to_string()),
    }
}

pub fn normalize_view(v: &Map<String, Value>) -> Value {
    let geom = v.get("geometry").and_then(Value::as_object);
    let ws = v.get("workspace").and_then(Value::as_object);
    let x = geom
        .and_then(|g| g.get("x"))
        .or_else(|| v.get("x"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let y = geom
        .and_then(|g| g.get("y"))
        .or_else(|| v.get("y"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let w = geom
        .and_then(|g| g.get("width"))
        .or_else(|| v.get("width"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let h = geom
        .and_then(|g| g.get("height"))
        .or_else(|| v.get("height"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let app_id = v
        .get("app-id")
        .or_else(|| v.get("app_id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let title = v.get("title").and_then(Value::as_str).unwrap_or("");
    let output = v
        .get("output-name")
        .or_else(|| v.get("output"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let output_id = v.get("output-id").and_then(Value::as_i64).unwrap_or(-1);
    let focused = v
        .get("activated")
        .or_else(|| v.get("focused"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let fullscreen = v
        .get("fullscreen")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let minimized = v
        .get("minimized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ws_x = ws.and_then(|w| w.get("x")).and_then(Value::as_i64).unwrap_or(0);
    let ws_y = ws.and_then(|w| w.get("y")).and_then(Value::as_i64).unwrap_or(0);

    json!({
        "id": v.get("id").and_then(Value::as_i64).unwrap_or(-1),
        "app_id": app_id,
        "title": title,
        "output": output,
        "output_id": output_id,
        "focused": focused,
        "fullscreen": fullscreen,
        "minimized": minimized,
        "x": x,
        "y": y,
        "width": w,
        "height": h,
        "workspace_x": ws_x,
        "workspace_y": ws_y,
    })
}

pub fn build_empty_state() -> Value {
    json!({
        "wayfire_active": false,
        "workspace_count": WORKSPACE_COUNT,
        "focused_output": "",
        "active_ws_by_output": {},
        "occupied_workspaces": [],
        "fullscreen_by_output": {},
        "active_title": "Masaüstü",
        "active_app_id": "",
        "active_view_id": -1,
        "views": [],
    })
}

fn extract_list(resp: &Value, keys: &[&str]) -> Vec<Value> {
    if let Some(arr) = resp.as_array() {
        return arr.clone();
    }
    if let Some(obj) = resp.as_object() {
        for key in keys {
            if let Some(arr) = obj.get(*key).and_then(Value::as_array) {
                return arr.clone();
            }
        }
        if let Some(arr) = obj.get("value").and_then(Value::as_array) {
            return arr.clone();
        }
    }
    Vec::new()
}

pub fn collect_state() -> Value {
    if socket_path().is_none() {
        return build_empty_state();
    }
    state_from_ipc(|method| ipc_call(method, None, Duration::from_millis(1500)))
}

fn state_from_ipc(call: impl Fn(&str) -> Result<Value, String>) -> Value {
    let mut active_ws_by_output: BTreeMap<String, i64> = BTreeMap::new();
    let mut out_name_by_id: BTreeMap<i64, String> = BTreeMap::new();
    let mut focused_output = String::new();

    if let Ok(outs_resp) = call("window-rules/list-outputs") {
        let mut outputs = extract_list(&outs_resp, &["outputs", "result"]);
        if outputs.is_empty() {
            if let Some(obj) = outs_resp.as_object() {
                for v in obj.values() {
                    if v.get("name").is_some() {
                        outputs.push(v.clone());
                    }
                }
            }
        }
        for o in outputs {
            let Some(obj) = o.as_object() else { continue };
            let oid = obj.get("id").and_then(Value::as_i64).unwrap_or(-1);
            let name = obj.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            if !name.is_empty() {
                out_name_by_id.insert(oid, name.clone());
                if let Some(ws) = obj.get("workspace").and_then(Value::as_object) {
                    let wx = ws.get("x").and_then(Value::as_i64).unwrap_or(0);
                    let wy = ws.get("y").and_then(Value::as_i64).unwrap_or(0);
                    active_ws_by_output.insert(name, coords_to_ws_index(wx, wy));
                }
            }
        }
    }

    if let Ok(fo) = call("window-rules/get-focused-output") {
        let info = fo
            .get("info")
            .and_then(Value::as_object)
            .or_else(|| fo.as_object());
        if let Some(info) = info {
            focused_output = info
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !focused_output.is_empty() {
                if let Some(ws) = info.get("workspace").and_then(Value::as_object) {
                    let wx = ws.get("x").and_then(Value::as_i64).unwrap_or(0);
                    let wy = ws.get("y").and_then(Value::as_i64).unwrap_or(0);
                    active_ws_by_output.insert(focused_output.clone(), coords_to_ws_index(wx, wy));
                }
            }
        }
    }

    let raw_views = call("window-rules/list-views")
        .map(|v| extract_list(&v, &["views", "result"]))
        .unwrap_or_default();

    let mut views = Vec::new();
    let mut occupied: BTreeSet<i64> = BTreeSet::new();
    let mut fs_by_out: BTreeMap<String, bool> = out_name_by_id
        .values()
        .map(|n| (n.clone(), false))
        .collect();

    for rv in raw_views {
        let Some(obj) = rv.as_object() else { continue };
        if obj.get("role").and_then(Value::as_str) == Some("desktop-environment") {
            continue;
        }
        let mut nv = normalize_view(obj);
        if let Some(m) = nv.as_object_mut() {
            let empty_out = m
                .get("output")
                .and_then(Value::as_str)
                .map(str::is_empty)
                .unwrap_or(true);
            let oid = m.get("output_id").and_then(Value::as_i64).unwrap_or(-1);
            if empty_out {
                if let Some(oname) = out_name_by_id.get(&oid) {
                    m.insert("output".into(), Value::String(oname.clone()));
                }
            }
            let out_name = m.get("output").and_then(Value::as_str).unwrap_or("").to_string();
            let fullscreen = m.get("fullscreen").and_then(Value::as_bool).unwrap_or(false);
            let minimized = m.get("minimized").and_then(Value::as_bool).unwrap_or(false);
            if !out_name.is_empty() && !minimized {
                let active = active_ws_by_output.get(&out_name).copied();
                let workspace = if obj.get("workspace").and_then(|w| w.get("x")).is_some() {
                    coords_to_ws_index(
                        m["workspace_x"].as_i64().unwrap_or(0),
                        m["workspace_y"].as_i64().unwrap_or(0),
                    )
                } else {
                    active.unwrap_or(1)
                };
                occupied.insert(workspace);
                // A fullscreen view on a hidden workspace must not hide both panels.
                if fullscreen && active.is_none_or(|ws| ws == workspace) {
                    fs_by_out.insert(out_name, true);
                }
            }
        }
        views.push(nv);
    }

    let mut active_title = "Masaüstü".to_string();
    let mut active_app_id = String::new();
    let mut active_view_id: i64 = -1;

    if let Ok(fv) = call("window-rules/get-focused-view") {
        let finfo = fv
            .get("info")
            .and_then(Value::as_object)
            .or_else(|| fv.as_object());
        if let Some(finfo) = finfo {
            if finfo.get("id").is_some() {
                let fnv = normalize_view(finfo);
                let t = fnv.get("title").and_then(Value::as_str).unwrap_or("");
                let a = fnv.get("app_id").and_then(Value::as_str).unwrap_or("");
                active_title = if !t.is_empty() {
                    t.to_string()
                } else if !a.is_empty() {
                    a.to_string()
                } else {
                    "Masaüstü".to_string()
                };
                active_app_id = a.to_string();
                active_view_id = fnv.get("id").and_then(Value::as_i64).unwrap_or(-1);
            }
        }
    }

    if active_view_id == -1 {
        for nv in &views {
            if nv.get("focused").and_then(Value::as_bool).unwrap_or(false) {
                let t = nv.get("title").and_then(Value::as_str).unwrap_or("");
                let a = nv.get("app_id").and_then(Value::as_str).unwrap_or("");
                active_title = if !t.is_empty() {
                    t.to_string()
                } else if !a.is_empty() {
                    a.to_string()
                } else {
                    "Masaüstü".to_string()
                };
                active_app_id = a.to_string();
                active_view_id = nv.get("id").and_then(Value::as_i64).unwrap_or(-1);
                break;
            }
        }
    }

    json!({
        "wayfire_active": true,
        "workspace_count": WORKSPACE_COUNT,
        "focused_output": focused_output,
        "active_ws_by_output": active_ws_by_output,
        "occupied_workspaces": occupied.into_iter().collect::<Vec<_>>(),
        "fullscreen_by_output": fs_by_out,
        "active_title": active_title,
        "active_app_id": active_app_id,
        "active_view_id": active_view_id,
        "views": views,
    })
}

fn focused_view_id() -> Result<i64, String> {
    let fv = ipc_call("window-rules/get-focused-view", None, Duration::from_millis(1500))?;
    let info = fv
        .get("info")
        .and_then(Value::as_object)
        .or_else(|| fv.as_object());
    Ok(info
        .and_then(|m| m.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(-1))
}

fn cmd_watch() -> i32 {
    let watch_events = [
        "view-mapped",
        "view-unmapped",
        "view-focused",
        "view-title-changed",
        "view-fullscreen",
        "view-workspace-changed",
        "wset-workspace-changed",
        "output-gain-focus",
        "output-added",
        "output-removed",
    ];
    let mut last_line = String::new();
    loop {
        let st = collect_state();
        if let Ok(line) = serde_json::to_string(&st) {
            if line != last_line {
                println!("{line}");
                last_line = line;
            }
        }
        let Some(sp) = socket_path() else {
            thread::sleep(Duration::from_secs(2));
            continue;
        };
        if let Ok(mut stream) = UnixStream::connect(&sp) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
            let req = json!({
                "method": "window-rules/events/watch",
                "data": { "events": watch_events }
            });
            if stream.write_all(&encode_frame(&req)).is_ok() && decode_frame(&mut stream).is_ok() {
                loop {
                    match decode_frame(&mut stream) {
                        Ok(_) => {
                            let st2 = collect_state();
                            if let Ok(line) = serde_json::to_string(&st2) {
                                if line != last_line {
                                    println!("{line}");
                                    last_line = line;
                                }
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

fn cmd_events() -> i32 {
    let watch_events = [
        "view-mapped",
        "view-unmapped",
        "view-focused",
        "view-title-changed",
        "wset-workspace-changed",
    ];
    loop {
        let Some(sp) = socket_path() else {
            thread::sleep(Duration::from_secs(2));
            continue;
        };
        if let Ok(mut stream) = UnixStream::connect(&sp) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
            let req = json!({
                "method": "window-rules/events/watch",
                "data": { "events": watch_events }
            });
            if stream.write_all(&encode_frame(&req)).is_ok() && decode_frame(&mut stream).is_ok() {
                loop {
                    match decode_frame(&mut stream) {
                        Ok(ev) => {
                            if let Ok(line) = serde_json::to_string(&ev) {
                                println!("{line}");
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
    let payload = json!({"method": "window-rules/list-views", "data": {"test": true}});
    let framed = encode_frame(&payload);
    if framed.len() < 4 {
        eprintln!("[boru-wf-ipc] Çerçeve boyutu hatası");
        return 1;
    }
    let n = u32::from_le_bytes([framed[0], framed[1], framed[2], framed[3]]) as usize;
    if n != framed.len() - 4 {
        eprintln!("[boru-wf-ipc] Çerçeve uzunluk uyuşmazlığı");
        return 1;
    }
    let mut cursor = std::io::Cursor::new(&framed);
    let Ok(parsed) = decode_frame(&mut cursor) else {
        eprintln!("[boru-wf-ipc] Çerçeve çözümleme hatası");
        return 1;
    };
    if parsed != payload {
        eprintln!("[boru-wf-ipc] Çerçeve içerik uyuşmazlığı");
        return 1;
    }
    for ws in 1..=WORKSPACE_COUNT {
        let (cx, cy) = ws_index_to_coords(ws);
        if cy != 0 || coords_to_ws_index(cx, cy) != ws {
            eprintln!("[boru-wf-ipc] Çalışma alanı koordinat hatası: {ws}");
            return 1;
        }
    }
    if parse_typed_value("true") != Value::Bool(true)
        || parse_typed_value("3") != json!(3)
        || parse_typed_value("kawase") != json!("kawase")
    {
        eprintln!("[boru-wf-ipc] Tip ayrıştırma hatası");
        return 1;
    }
    let st = build_empty_state();
    if st.get("workspace_count").and_then(Value::as_i64) != Some(WORKSPACE_COUNT) {
        return 1;
    }
    println!("[boru-wf-ipc] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-wf-ipc [seçenek] [komut]

Börü OS Wayfire 0.11 UNIX Soket JSON-IPC Yardımcısı (4-bayt LE)

Komutlar:
  state                       Anlık Wayfire durum JSON çıktısı (varsayılan)
  watch                       Değişimlerde satır-satır JSON durum akışı
  events                      Ham Wayfire olay akışı
  list-views                  Açık pencereleri JSON olarak listele
  list-outputs                Monitörleri JSON olarak listele
  focused-view                Odaklı pencere geometrisi JSON çıktısı
  focus-workspace <1..5>      Çalışma alanına geç
  close-view [id]             Belirtilen veya odaklı pencereyi kapat
  close-active                Odaklı pencereyi kapat
  toggle-maximize             Odaklı pencereyi büyüt/küçült
  minimize-active             Odaklı pencereyi simge durumuna küçült
  toggle-fullscreen           Odaklı pencereyi tam ekran yap
  toggle-expo                 Çalışma alanı genel bakışını aç/kapat
  toggle-scale                Pencere ölçek görünümünü aç/kapat
  set-option <sec/opt> <val>  Canlı Wayfire seçeneğini güncelle

Seçenekler:
  --check                     Kodlama ve koordinat eşleme testi
  -h, --help                  Bu yardım metnini göster"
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
    if args.is_empty() || args[0] == "state" {
        println!(
            "{}",
            serde_json::to_string(&collect_state()).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    let cmd = args[0].as_str();
    let rest = &args[1..];
    if cmd == "watch" {
        return cmd_watch();
    }
    if cmd == "events" {
        return cmd_events();
    }

    let timeout = Duration::from_millis(1500);
    let result: Result<Value, String> = match cmd {
        "list-views" => ipc_call("window-rules/list-views", None, timeout),
        "list-outputs" => ipc_call("window-rules/list-outputs", None, timeout),
        "focused-view" => ipc_call("window-rules/get-focused-view", None, timeout).map(|fv| {
            let info = fv
                .get("info")
                .and_then(Value::as_object)
                .or_else(|| fv.as_object());
            match info {
                Some(m) if m.get("id").is_some() => normalize_view(m),
                _ => json!({}),
            }
        }),
        "focus-workspace" => {
            let Some(ws_str) = rest.first() else {
                eprintln!("[boru-wf-ipc] Hata: focus-workspace için 1..5 arası alan numarası gerekir.");
                return 2;
            };
            let Ok(ws) = ws_str.parse::<i64>() else {
                eprintln!("[boru-wf-ipc] Hata: Geçersiz çalışma alanı numarası: {ws_str}");
                return 2;
            };
            let (x, y) = ws_index_to_coords(ws);
            let mut data = Map::new();
            data.insert("x".into(), json!(x));
            data.insert("y".into(), json!(y));
            if let Ok(fo) = ipc_call("window-rules/get-focused-output", None, timeout) {
                let info = fo
                    .get("info")
                    .and_then(Value::as_object)
                    .or_else(|| fo.as_object());
                if let Some(oid) = info.and_then(|m| m.get("id")).and_then(Value::as_i64) {
                    if oid > 0 {
                        data.insert("output-id".into(), json!(oid));
                    }
                }
            }
            ipc_call("vswitch/set-workspace", Some(Value::Object(data)), timeout)
        }
        "close-active" => focused_view_id().and_then(|vid| {
            if vid >= 0 {
                ipc_call("window-rules/close-view", Some(json!({"id": vid})), timeout)
            } else {
                Ok(json!({}))
            }
        }),
        "close-view" => {
            let vid_res = if let Some(s) = rest.first() {
                s.parse::<i64>()
                    .map_err(|_| format!("Geçersiz pencere kimliği: {s}"))
            } else {
                focused_view_id()
            };
            vid_res.and_then(|vid| {
                if vid >= 0 {
                    ipc_call("window-rules/close-view", Some(json!({"id": vid})), timeout)
                } else {
                    Ok(json!({}))
                }
            })
        }
        "toggle-maximize" => ipc_call("wm-actions/toggle_maximize", None, timeout),
        "minimize-active" => focused_view_id().and_then(|vid| {
            if vid >= 0 {
                ipc_call(
                    "wm-actions/set-minimized",
                    Some(json!({"view_id": vid, "state": true})),
                    timeout,
                )
            } else {
                Ok(json!({}))
            }
        }),
        "toggle-fullscreen" => ipc_call("wm-actions/toggle_fullscreen", None, timeout),
        "toggle-expo" => ipc_call("expo/toggle", None, timeout),
        "toggle-scale" => ipc_call("scale/toggle", None, timeout),
        "set-option" => {
            if rest.len() < 2 {
                eprintln!("[boru-wf-ipc] Hata: set-option <section/option> <value> gerekir.");
                return 2;
            }
            let val = parse_typed_value(&rest[1]);
            ipc_call(
                "wayfire/set-option",
                Some(json!({"option": rest[0], "value": val})),
                timeout,
            )
        }
        unknown => {
            eprintln!("[boru-wf-ipc] Bilinmeyen komut: '{unknown}'. Yardım için: boru-wf-ipc --help");
            return 2;
        }
    };

    match result {
        Ok(val) => {
            println!("{}", serde_json::to_string(&val).unwrap_or_else(|_| "{}".into()));
            0
        }
        Err(e) => {
            eprintln!("[boru-wf-ipc] Hata: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_and_coords() {
        assert_eq!(run_self_check(), 0);
        let msg = json!({"method": "expo/toggle"});
        let bytes = encode_frame(&msg);
        let mut cur = std::io::Cursor::new(bytes);
        assert_eq!(decode_frame(&mut cur).unwrap(), msg);
        assert_eq!(ws_index_to_coords(1), (0, 0));
        assert_eq!(ws_index_to_coords(5), (4, 0));
        assert_eq!(coords_to_ws_index(3, 0), 4);
    }

    #[test]
    fn panels_follow_only_visible_fullscreen_views_on_each_output() {
        let state = state_from_ipc(|method| match method {
            "window-rules/list-outputs" => Ok(json!([
                {"id":1, "name":"DP-1", "workspace":{"x":2}},
                {"id":2, "name":"HDMI", "workspace":{"x":1}}
            ])),
            "window-rules/get-focused-output" => Ok(json!({"info":{"name":"DP-1"}})),
            "window-rules/list-views" => Ok(json!({"value":[
                {"id":11, "output-id":1, "fullscreen":true, "workspace":{"x":3}},
                {"id":12, "output-id":1, "fullscreen":true, "minimized":true},
                {"id":13, "output-id":2, "fullscreen":true, "workspace":{"x":1}},
                {"id":14, "output-id":1, "activated":true, "app-id":"boru-web", "title":"Sekme"},
                {"id":15, "output-id":1, "role":"desktop-environment", "fullscreen":true}
            ]})),
            "window-rules/get-focused-view" => Err("unavailable".into()),
            _ => panic!("unexpected IPC method {method}"),
        });
        assert_eq!(state["fullscreen_by_output"], json!({"DP-1":false, "HDMI":true}));
        assert_eq!(state["occupied_workspaces"], json!([2, 3, 4]));
        assert_eq!(state["active_title"], "Sekme");
        assert_eq!(state["active_app_id"], "boru-web");
        assert_eq!(state["active_view_id"], 14);
        assert_eq!(state["views"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn unknown_subcommand_returns_nonzero() {
        let rc = run(&["bilinmeyen-eylem".to_string()]);
        assert_ne!(rc, 0);
    }
}
