//! `boru-dropd` — BörüDrop multi-layer Wayland clipboard & drop shelf engine (max 25 layers).

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::common::{
    expand_tilde, has_help_flag, now_iso, path_to_file_uri, random_hex, run_cmd, runtime_dir,
    url_decode, which, write_json_atomic,
};
use crate::ffi;

pub const MAX_LAYERS: usize = 25;
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

pub fn shelf_root() -> PathBuf {
    env::var("BORU_DROP_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| runtime_dir().join("boru-drop"))
}

fn shelf_json_path() -> PathBuf {
    shelf_root().join("shelf.json")
}

fn assets_dir() -> PathBuf {
    shelf_root().join("assets")
}

fn lock_file_path() -> PathBuf {
    shelf_root().join(".shelf.lock")
}

fn stamp_file_path() -> PathBuf {
    shelf_root().join(".restore.stamp")
}

struct ShelfGuard {
    file: File,
}

impl ShelfGuard {
    fn acquire() -> std::io::Result<Self> {
        fs::create_dir_all(shelf_root())?;
        fs::create_dir_all(assets_dir())?;
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(lock_file_path())?;
        ffi::flock_fd(file.as_raw_fd(), true);
        Ok(Self { file })
    }
}

impl Drop for ShelfGuard {
    fn drop(&mut self) {
        ffi::flock_fd(self.file.as_raw_fd(), false);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn load_shelf_unlocked() -> Value {
    let fp = shelf_json_path();
    if let Ok(raw) = fs::read_to_string(&fp) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if val.is_object() && val.get("items").map(Value::is_array).unwrap_or(false) {
                return val;
            }
        }
    }
    json!({
        "schema_version": "1.0",
        "max_layers": MAX_LAYERS,
        "updated_at": now_iso(),
        "items": [],
    })
}

fn delete_item_asset(item: &Value) {
    let Some(img_path) = item.get("image_path").and_then(Value::as_str) else {
        return;
    };
    let Ok(p) = fs::canonicalize(img_path) else {
        return;
    };
    let Ok(adir) = fs::canonicalize(assets_dir()) else {
        return;
    };
    if p.parent() == Some(adir.as_path()) && p.is_file() {
        let _ = fs::remove_file(&p);
    }
}

fn prune_and_save_unlocked(mut data: Value) -> Value {
    let items: Vec<Value> = data
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let kept: Vec<Value> = if items.len() > MAX_LAYERS {
        let pinned_count = items
            .iter()
            .filter(|it| it.get("pinned").and_then(Value::as_bool).unwrap_or(false))
            .count();
        let unpinned_budget = MAX_LAYERS.saturating_sub(pinned_count);
        let mut unpinned_seen = 0usize;
        let mut out = Vec::with_capacity(MAX_LAYERS);
        for it in items {
            if it.get("pinned").and_then(Value::as_bool).unwrap_or(false) {
                out.push(it);
            } else if unpinned_seen < unpinned_budget {
                out.push(it);
                unpinned_seen += 1;
            } else {
                delete_item_asset(&it);
            }
        }
        out
    } else {
        items
    };

    if let Some(m) = data.as_object_mut() {
        m.insert("max_layers".into(), json!(MAX_LAYERS));
        m.insert("updated_at".into(), json!(now_iso()));
        m.insert("items".into(), Value::Array(kept));
    }
    let _ = write_json_atomic(&shelf_json_path(), &data);
    data
}

pub fn format_size(num_bytes: u64) -> String {
    if num_bytes < 1024 {
        format!("{num_bytes} B")
    } else if num_bytes < 1024 * 1024 {
        format!("{:.1} KB", num_bytes as f64 / 1024.0)
    } else if num_bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", num_bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", num_bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn parse_image_dimensions(raw: &[u8]) -> (Option<u32>, Option<u32>) {
    // PNG IHDR
    if raw.len() >= 24 && &raw[..8] == b"\x89PNG\r\n\x1a\n" && &raw[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([raw[16], raw[17], raw[18], raw[19]]);
        let h = u32::from_be_bytes([raw[20], raw[21], raw[22], raw[23]]);
        return (Some(w), Some(h));
    }
    // JPEG SOF0..SOF3
    if raw.len() >= 4 && raw[0] == 0xFF && raw[1] == 0xD8 {
        let mut idx = 2usize;
        while idx + 4 < raw.len() {
            if raw[idx] != 0xFF {
                idx += 1;
                continue;
            }
            let marker = raw[idx + 1];
            if matches!(marker, 0xC0..=0xC3) && idx + 9 < raw.len() {
                let h = u16::from_be_bytes([raw[idx + 5], raw[idx + 6]]) as u32;
                let w = u16::from_be_bytes([raw[idx + 7], raw[idx + 8]]) as u32;
                return (Some(w), Some(h));
            }
            if matches!(marker, 0xD8 | 0xD9 | 0x00) {
                idx += 2;
                continue;
            }
            let seg_len = u16::from_be_bytes([raw[idx + 2], raw[idx + 3]]) as usize;
            if seg_len < 2 {
                break;
            }
            idx += 2 + seg_len;
        }
    }
    (None, None)
}

pub fn parse_color_token(text: &str) -> Option<(String, String)> {
    let s = text.trim();
    if s.is_empty() || s.len() > 40 || s.contains('\n') {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        if matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let up = hex.to_ascii_uppercase();
            let norm = if up.len() == 3 {
                let b = up.as_bytes();
                format!(
                    "#{}{}{}{}{}{}",
                    b[0] as char,
                    b[0] as char,
                    b[1] as char,
                    b[1] as char,
                    b[2] as char,
                    b[2] as char
                )
            } else {
                format!("#{}", &up[..6])
            };
            return Some((norm, s.to_string()));
        }
    }
    let low = s.to_ascii_lowercase();
    let inner = low
        .strip_prefix("rgb(")
        .or_else(|| low.strip_prefix("rgba("))
        .and_then(|r| r.strip_suffix(')'))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() == 3 || parts.len() == 4 {
        let r: u16 = parts[0].parse().ok()?;
        let g: u16 = parts[1].parse().ok()?;
        let b: u16 = parts[2].parse().ok()?;
        if r <= 255 && g <= 255 && b <= 255 {
            return Some((format!("#{r:02X}{g:02X}{b:02X}"), s.to_string()));
        }
    }
    None
}

fn notify_quickshell_refresh() {
    if which("qs").is_none() || env::var("WAYLAND_DISPLAY").unwrap_or_default().is_empty() {
        return;
    }
    let _ = run_cmd(
        "qs",
        &[
            "ipc",
            "-p",
            "/etc/boru-os/quickshell/shell.qml",
            "call",
            "boru",
            "refreshDrop",
        ],
        None,
        Duration::from_millis(500),
    );
}

fn unix_secs_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn should_suppress_restore(digest: &str) -> bool {
    let sp = stamp_file_path();
    let Ok(raw) = fs::read_to_string(&sp) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    let ts = val.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
    let stored = val.get("digest").and_then(Value::as_str).unwrap_or("");
    (unix_secs_f64() - ts) <= 1.5 && stored == digest
}

fn insert_item(new_item: Value, from_watch: bool) -> Value {
    let digest = new_item
        .get("digest")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    {
        let Ok(_guard) = ShelfGuard::acquire() else {
            return new_item;
        };
        if from_watch && should_suppress_restore(&digest) {
            return new_item;
        }
        let mut data = load_shelf_unlocked();
        let items: Vec<Value> = data
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !digest.is_empty()
            && items
                .first()
                .and_then(|it| it.get("digest"))
                .and_then(Value::as_str)
                == Some(digest.as_str())
        {
            return items[0].clone();
        }
        let mut deduped = Vec::with_capacity(items.len() + 1);
        deduped.push(new_item.clone());
        for it in items {
            let same = !digest.is_empty()
                && it.get("digest").and_then(Value::as_str) == Some(digest.as_str());
            let pinned = it.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            if same && !pinned {
                delete_item_asset(&it);
                continue;
            }
            deduped.push(it);
        }
        if let Some(m) = data.as_object_mut() {
            m.insert("items".into(), Value::Array(deduped));
        }
        let _ = prune_and_save_unlocked(data);
    }
    notify_quickshell_refresh();
    new_item
}

pub fn ingest_text_value(text: &str, source: &str, from_watch: bool) -> Option<Value> {
    if text.trim().is_empty() {
        return None;
    }
    let clean = if text.lines().count() <= 1 {
        text.trim_end_matches(&['\r', '\n'][..])
    } else {
        text
    };
    let digest = sha256_hex(clean.as_bytes());
    let id = random_hex(6);

    if let Some((norm_hex, raw_disp)) = parse_color_token(clean) {
        let item = json!({
            "id": id,
            "kind": "color",
            "title": norm_hex,
            "preview": raw_disp,
            "color_hex": norm_hex,
            "color_display": raw_disp,
            "content": clean.trim(),
            "pinned": false,
            "source": source,
            "created_at": now_iso(),
            "digest": digest,
        });
        return Some(insert_item(item, from_watch));
    }

    let lines: Vec<&str> = clean.lines().collect();
    let preview_lines: Vec<&str> = lines
        .iter()
        .take(3)
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let mut preview = if preview_lines.is_empty() {
        clean.trim().to_string()
    } else {
        preview_lines.join(" / ")
    };
    if preview.chars().count() > 180 {
        let trunc: String = preview.chars().take(177).collect();
        preview = format!("{trunc}...");
    }
    let title = lines
        .first()
        .map(|l| l.trim().chars().take(64).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Metin Parçası".to_string());

    let item = json!({
        "id": id,
        "kind": "text",
        "title": title,
        "preview": preview,
        "content": text,
        "line_count": lines.len().max(1),
        "char_count": text.chars().count(),
        "pinned": false,
        "source": source,
        "created_at": now_iso(),
        "digest": digest,
    });
    Some(insert_item(item, from_watch))
}

fn ingest_image_bytes(
    raw: &[u8],
    ext: &str,
    orig_name: &str,
    source: &str,
    from_watch: bool,
) -> Option<Value> {
    if raw.is_empty() {
        return None;
    }
    let digest = sha256_hex(raw);
    let item_id = random_hex(6);
    let adir = assets_dir();
    let _ = fs::create_dir_all(&adir);
    let dest = adir.join(format!("{item_id}{ext}"));
    fs::write(&dest, raw).ok()?;
    let resolved = fs::canonicalize(&dest).unwrap_or(dest);
    let (w, h) = parse_image_dimensions(raw);
    let size_b = raw.len() as u64;
    let uri = path_to_file_uri(&resolved);
    let res_label = match (w, h) {
        (Some(ww), Some(hh)) => format!("{ww}×{hh}"),
        _ => "Görsel".to_string(),
    };
    let item = json!({
        "id": item_id,
        "kind": "image",
        "title": orig_name,
        "preview": format!("{res_label} · {}", format_size(size_b)),
        "image_path": resolved.to_string_lossy(),
        "image_uri": uri,
        "uris": [uri],
        "width": w,
        "height": h,
        "size_bytes": size_b,
        "size_label": format_size(size_b),
        "pinned": false,
        "source": source,
        "created_at": now_iso(),
        "digest": digest,
    });
    Some(insert_item(item, from_watch))
}

fn build_files_item(paths: &[PathBuf], source: &str) -> Option<Value> {
    let mut entries = Vec::new();
    let mut uris = Vec::new();
    let mut total_size = 0u64;
    for p in paths {
        let rp = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        let is_dir = rp.is_dir();
        let sz = if rp.is_file() {
            fs::metadata(&rp).map(|m| m.len()).unwrap_or(0)
        } else {
            0
        };
        total_size += sz;
        let uri = path_to_file_uri(&rp);
        let name = rp
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToString::to_string)
            .unwrap_or_else(|| rp.to_string_lossy().into_owned());
        uris.push(uri.clone());
        entries.push(json!({
            "name": name,
            "path": rp.to_string_lossy(),
            "uri": uri,
            "size_bytes": sz,
            "size_label": if is_dir { "Klasör".to_string() } else { format_size(sz) },
            "is_dir": is_dir,
        }));
    }
    if entries.is_empty() {
        return None;
    }
    let digest = sha256_hex(uris.join("\n").as_bytes());
    let title = if entries.len() == 1 {
        entries[0]["name"].as_str().unwrap_or("Dosya").to_string()
    } else {
        format!("{} Dosya / Öğe", entries.len())
    };
    let preview = if entries.len() == 1 {
        entries[0]["path"].as_str().unwrap_or("").to_string()
    } else {
        entries
            .iter()
            .take(3)
            .filter_map(|e| e["name"].as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let size_label = if entries.len() == 1 {
        entries[0]["size_label"]
            .as_str()
            .unwrap_or("0 B")
            .to_string()
    } else {
        format_size(total_size)
    };
    Some(json!({
        "id": random_hex(6),
        "kind": "files",
        "title": title,
        "preview": preview,
        "files": entries,
        "uris": uris,
        "file_count": entries.len(),
        "size_bytes": total_size,
        "size_label": size_label,
        "pinned": false,
        "source": source,
        "created_at": now_iso(),
        "digest": digest,
    }))
}

pub fn parse_uri_list(raw: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if let Some(rest) = s.strip_prefix("file://") {
            // Strip optional host portion (file://localhost/path or file:///path)
            let path_part = if rest.starts_with('/') {
                rest
            } else if let Some(idx) = rest.find('/') {
                &rest[idx..]
            } else {
                ""
            };
            let decoded = url_decode(path_part);
            if !decoded.is_empty() {
                paths.push(PathBuf::from(decoded));
            }
        } else if s.starts_with('/') {
            paths.push(PathBuf::from(s));
        }
    }
    paths
}

fn is_image_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Public helper for in-process callers (`kisad`, `golged`) to push file paths into BörüDrop.
pub fn push_paths(paths: &[PathBuf], source: &str) -> Option<Value> {
    if paths.is_empty() {
        return None;
    }
    if paths.len() == 1 && paths[0].is_file() && is_image_path(&paths[0]) {
        let raw = fs::read(&paths[0]).ok()?;
        let ext = format!(
            ".{}",
            paths[0]
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase()
        );
        let name = paths[0]
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image.png");
        return ingest_image_bytes(&raw, &ext, name, source, false);
    }
    let fitem = build_files_item(paths, source)?;
    Some(insert_item(fitem, false))
}

fn cmd_capture(mime: &str) -> i32 {
    let mut raw = Vec::new();
    if std::io::stdin().read_to_end(&mut raw).is_err() || raw.is_empty() {
        return 0;
    }
    let m_low = mime.to_ascii_lowercase();
    if m_low.contains("image/") {
        let _ = ingest_image_bytes(&raw, ".png", "Pano Görseli", "clipboard", true);
        return 0;
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    if m_low.contains("uri-list") {
        let paths = parse_uri_list(&text);
        if !paths.is_empty() {
            if paths.len() == 1 && paths[0].is_file() && is_image_path(&paths[0]) {
                if let Ok(bytes) = fs::read(&paths[0]) {
                    let ext = format!(
                        ".{}",
                        paths[0]
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("png")
                            .to_ascii_lowercase()
                    );
                    let name = paths[0]
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("image.png");
                    let _ = ingest_image_bytes(&bytes, &ext, name, "clipboard", true);
                }
            } else if let Some(fitem) = build_files_item(&paths, "clipboard") {
                let _ = insert_item(fitem, true);
            }
        }
        return 0;
    }
    let trimmed = text.trim();
    if trimmed.starts_with("file://") {
        let paths = parse_uri_list(trimmed);
        if !paths.is_empty() {
            if let Some(fitem) = build_files_item(&paths, "clipboard") {
                let _ = insert_item(fitem, true);
            }
            return 0;
        }
    }
    let _ = ingest_text_value(&text, "clipboard", true);
    0
}

fn cmd_list(as_json: bool) -> i32 {
    let data = {
        let _guard = ShelfGuard::acquire();
        load_shelf_unlocked()
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&data).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    let items = data
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        println!("[boru-drop] Raf boş.");
        return 0;
    }
    for it in &items {
        let pin = if it.get("pinned").and_then(Value::as_bool).unwrap_or(false) {
            "*"
        } else {
            " "
        };
        println!(
            "{pin} [{:<5}] {} | {} | {}",
            it.get("kind").and_then(Value::as_str).unwrap_or("?"),
            it.get("id").and_then(Value::as_str).unwrap_or(""),
            it.get("title").and_then(Value::as_str).unwrap_or(""),
            it.get("preview").and_then(Value::as_str).unwrap_or("")
        );
    }
    0
}

fn cmd_restore(item_id: &str) -> i32 {
    let target = {
        let _guard = ShelfGuard::acquire();
        let data = load_shelf_unlocked();
        data.get("items")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|it| it.get("id").and_then(Value::as_str) == Some(item_id))
                    .cloned()
            })
    };
    let Some(target) = target else {
        println!("{}", json!({"ok": false, "error": format!("Öğe bulunamadı: {item_id}")}));
        return 1;
    };
    let stamp = json!({
        "ts": unix_secs_f64(),
        "digest": target.get("digest").and_then(Value::as_str).unwrap_or("")
    });
    let _ = write_json_atomic(&stamp_file_path(), &stamp);

    if which("wl-copy").is_none() {
        println!("{}", json!({"ok": false, "error": "wl-copy komutu bulunamadı."}));
        return 1;
    }
    let kind = target.get("kind").and_then(Value::as_str).unwrap_or("text");
    let (mime_type, bytes): (&str, Vec<u8>) = if kind == "image" {
        if let Some(p) = target.get("image_path").and_then(Value::as_str) {
            if let Ok(raw) = fs::read(p) {
                ("image/png", raw)
            } else {
                ("text/plain;charset=utf-8", Vec::new())
            }
        } else {
            ("text/plain;charset=utf-8", Vec::new())
        }
    } else if kind == "files" {
        let uris: Vec<&str> = target
            .get("uris")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let payload = format!("{}\r\n", uris.join("\r\n"));
        ("text/uri-list", payload.into_bytes())
    } else {
        let txt = target
            .get("content")
            .or_else(|| target.get("preview"))
            .and_then(Value::as_str)
            .unwrap_or("");
        ("text/plain;charset=utf-8", txt.as_bytes().to_vec())
    };

    if let Ok(mut child) = Command::new("wl-copy")
        .args(["--type", mime_type])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut sin) = child.stdin.take() {
            let _ = sin.write_all(&bytes);
        }
        let _ = child.wait();
    }
    println!("{}", json!({"ok": true, "restored": item_id, "kind": kind}));
    0
}

fn cmd_pin_action(item_id: &str, mode: &str) -> i32 {
    let found = {
        let Ok(_guard) = ShelfGuard::acquire() else {
            return 1;
        };
        let mut data = load_shelf_unlocked();
        let mut items = data
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut matched: Option<Value> = None;
        for it in &mut items {
            if it.get("id").and_then(Value::as_str) == Some(item_id) {
                let cur = it.get("pinned").and_then(Value::as_bool).unwrap_or(false);
                let next = match mode {
                    "pin" => true,
                    "unpin" => false,
                    _ => !cur,
                };
                if let Some(m) = it.as_object_mut() {
                    m.insert("pinned".into(), Value::Bool(next));
                }
                matched = Some(it.clone());
                break;
            }
        }
        if matched.is_some() {
            if let Some(m) = data.as_object_mut() {
                m.insert("items".into(), Value::Array(items));
            }
            let _ = prune_and_save_unlocked(data);
        }
        matched
    };
    let Some(item) = found else {
        println!("{}", json!({"ok": false, "error": format!("Öğe bulunamadı: {item_id}")}));
        return 1;
    };
    notify_quickshell_refresh();
    println!("{}", json!({"ok": true, "item": item}));
    0
}

fn cmd_remove(item_id: &str) -> i32 {
    let removed = {
        let Ok(_guard) = ShelfGuard::acquire() else {
            return 1;
        };
        let mut data = load_shelf_unlocked();
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut kept = Vec::with_capacity(items.len());
        let mut found = false;
        for it in items {
            if !found && it.get("id").and_then(Value::as_str) == Some(item_id) {
                found = true;
                delete_item_asset(&it);
            } else {
                kept.push(it);
            }
        }
        if found {
            if let Some(m) = data.as_object_mut() {
                m.insert("items".into(), Value::Array(kept));
            }
            let _ = prune_and_save_unlocked(data);
        }
        found
    };
    if !removed {
        println!("{}", json!({"ok": false, "error": format!("Öğe bulunamadı: {item_id}")}));
        return 1;
    }
    notify_quickshell_refresh();
    println!("{}", json!({"ok": true, "removed": item_id}));
    0
}

fn cmd_clear() -> i32 {
    let remaining = {
        let Ok(_guard) = ShelfGuard::acquire() else {
            return 1;
        };
        let mut data = load_shelf_unlocked();
        let items = data
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut kept = Vec::new();
        for it in items {
            if it.get("pinned").and_then(Value::as_bool).unwrap_or(false) {
                kept.push(it);
            } else {
                delete_item_asset(&it);
            }
        }
        let n = kept.len();
        if let Some(m) = data.as_object_mut() {
            m.insert("items".into(), Value::Array(kept));
        }
        let _ = prune_and_save_unlocked(data);
        n
    };
    notify_quickshell_refresh();
    println!("{}", json!({"ok": true, "remaining": remaining}));
    0
}

fn cmd_watch() -> i32 {
    if which("wl-paste").is_none() {
        eprintln!("[boru-dropd] Hata: wl-paste bulunamadı.");
        return 1;
    }
    let self_exe = env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "/usr/local/bin/boru-dropd".to_string());
    let is_multicall = Path::new(&self_exe)
        .file_name()
        .and_then(|n| n.to_str())
        == Some("boru-core");

    {
        if let Ok(_guard) = ShelfGuard::acquire() {
            let _ = prune_and_save_unlocked(load_shelf_unlocked());
        }
    }

    let mimes = ["text/uri-list", "image/png", "text/plain"];
    let mut children: Vec<(&str, Child)> = Vec::new();
    for mime in mimes {
        let mut cmd = Command::new("wl-paste");
        cmd.args(["--type", mime, "--watch", &self_exe]);
        if is_multicall {
            cmd.arg("boru-dropd");
        }
        cmd.args(["capture", "--mime", mime]);
        if let Ok(ch) = cmd.spawn() {
            children.push((mime, ch));
        }
    }
    loop {
        thread::sleep(Duration::from_secs(1));
        for (mime, ch) in &mut children {
            if let Ok(Some(_)) = ch.try_wait() {
                let mut cmd = Command::new("wl-paste");
                cmd.args(["--type", mime, "--watch", &self_exe]);
                if is_multicall {
                    cmd.arg("boru-dropd");
                }
                cmd.args(["capture", "--mime", mime]);
                if let Ok(new_ch) = cmd.spawn() {
                    *ch = new_ch;
                }
            }
        }
    }
}

pub fn run_self_check() -> i32 {
    if parse_color_token("#f2e6d8").map(|(h, _)| h).as_deref() != Some("#F2E6D8")
        || parse_color_token("rgb(43, 48, 51)").map(|(h, _)| h).as_deref() != Some("#2B3033")
    {
        return 1;
    }
    // Minimal synthetic PNG IHDR (64x32)
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&32u32.to_be_bytes());
    if parse_image_dimensions(&png) != (Some(64), Some(32)) {
        return 1;
    }
    println!("[boru-dropd] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-dropd <komut> [seçenekler]

BörüDrop — Wayland Çok Katmanlı Pano ve Bırakma Rafı Motoru (maks {MAX_LAYERS} katman)

Komutlar:
  watch                           wl-paste --watch ile panoyu dinle
  capture --mime <MIME>           Stdin verisini belirtilen MIME tipiyle rafa ekle
  push <metin|yol> [--source S]   Dosya, URI veya metni akıllı biçimde rafa ekle
  add-file <yollar...> [--source S]
  add-uris <uris> [--source S]
  add-text <metin> [--source S]
  list [--json]                   Raf katmanlarını listele
  restore <id>                    Seçili raf katmanını aktif panoya yükle
  pin|unpin|toggle-pin <id>       Sabitleme durumunu değiştir
  remove|delete <id>              Öğeyi raftan sil
  clear                           Sabitlenmemiş tüm öğeleri temizle

Seçenekler:
  --check                         Renk/PNG/raf öz-denetimi
  -h, --help                      Bu yardım metnini göster"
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
    let source = flag_val(rest, "--source").unwrap_or("manual");
    let as_json = rest.iter().any(|a| a == "--json");

    match args[0].as_str() {
        "watch" => cmd_watch(),
        "capture" => {
            let Some(mime) = flag_val(rest, "--mime") else {
                eprintln!("[boru-dropd] --mime gerekli");
                return 2;
            };
            cmd_capture(mime)
        }
        "add-file" => {
            let mut paths = Vec::new();
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "--source" {
                    i += 2;
                    continue;
                }
                if !rest[i].starts_with('-') {
                    paths.push(expand_tilde(&rest[i]));
                }
                i += 1;
            }
            if paths.is_empty() {
                return 2;
            }
            let item = push_paths(&paths, source);
            println!("{}", json!({"ok": item.is_some(), "item": item}));
            if item.is_some() { 0 } else { 1 }
        }
        "add-uris" => {
            let Some(raw) = rest.iter().find(|a| !a.starts_with('-')) else {
                return 2;
            };
            let paths = parse_uri_list(raw);
            if paths.is_empty() {
                println!("{}", json!({"ok": false, "error": "Geçerli dosya URI bulunamadı."}));
                return 2;
            }
            let src = flag_val(rest, "--source").unwrap_or("drop");
            let item = push_paths(&paths, src);
            println!("{}", json!({"ok": item.is_some(), "item": item}));
            if item.is_some() { 0 } else { 1 }
        }
        "add-text" => {
            let Some(txt) = rest.iter().find(|a| !a.starts_with('-')) else {
                return 2;
            };
            let item = ingest_text_value(txt, source, false);
            println!("{}", json!({"ok": item.is_some(), "item": item}));
            if item.is_some() { 0 } else { 2 }
        }
        "push" => {
            let Some(val) = rest.iter().find(|a| !a.starts_with('-')) else {
                eprintln!("[boru-dropd] push için metin veya dosya yolu gerekli");
                return 2;
            };
            let item = if val.starts_with("file://") {
                let paths = parse_uri_list(val);
                push_paths(&paths, source)
            } else {
                let cand = expand_tilde(val);
                if cand.exists() {
                    push_paths(&[cand], source)
                } else {
                    ingest_text_value(val, source, false)
                }
            };
            println!("{}", json!({"ok": item.is_some(), "item": item}));
            if item.is_some() { 0 } else { 1 }
        }
        "list" => cmd_list(as_json),
        "restore" => {
            let Some(id) = rest.first() else { return 2 };
            cmd_restore(id)
        }
        "pin" | "unpin" | "toggle-pin" => {
            let Some(id) = rest.first() else { return 2 };
            cmd_pin_action(id, &args[0])
        }
        "remove" | "delete" => {
            let Some(id) = rest.first() else { return 2 };
            cmd_remove(id)
        }
        "clear" => cmd_clear(),
        other => {
            eprintln!("[boru-dropd] Bilinmeyen komut: '{other}'. Yardım için: boru-dropd --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropd_max_25_layers_and_pin_protection() {
        assert_eq!(run_self_check(), 0);
        let tmp = env::temp_dir().join(format!("boru-drop-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        env::set_var("BORU_DROP_DIR", &tmp);

        let first = ingest_text_value("#F2E6D8", "test", false).unwrap();
        assert_eq!(first["kind"].as_str(), Some("color"));
        let first_id = first["id"].as_str().unwrap().to_string();
        assert_eq!(cmd_pin_action(&first_id, "pin"), 0);

        for i in 0..30 {
            let _ = ingest_text_value(&format!("katman-{i}"), "test", false);
        }
        let data = load_shelf_unlocked();
        let items = data["items"].as_array().unwrap();
        assert_eq!(items.len(), MAX_LAYERS);
        assert!(items
            .iter()
            .any(|it| it["id"].as_str() == Some(first_id.as_str())));

        assert_eq!(cmd_remove(&first_id), 0);
        let _ = fs::remove_dir_all(&tmp);
        env::remove_var("BORU_DROP_DIR");
    }
}
