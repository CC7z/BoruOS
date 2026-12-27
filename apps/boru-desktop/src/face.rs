//! boru-face — BörüYüz: Pure C11 V4L2 camera capture + Pure Rust 320-dim LBP/DCT face recognition
//! (zero OpenCV, 100% JSON & descriptor parity with `boru-face-auth`).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use boru_ui_rs::{BoruWindowShell, ThemeController};
use chrono::Utc;
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Application, Box as GtkBox, DropDown, Entry, Label, Orientation, Picture, StringList, Switch,
};
use serde_json::{json, Value};

use crate::ffi::{list_v4l2_devices, V4l2Camera, V4l2Device};
use crate::ui_common::{
    clear_box, current_username, make_badge, make_btn, make_card, make_empty_state, make_heading,
    make_kv_row, make_muted, make_page_box, spawn_bg, wrap_scroll, write_atomic, write_rgba_png,
    xdg_config_dir, RefreshSlot, V2ShellLayout,
};

pub const DEFAULT_FACE_DIR: &str = "/var/lib/boru-face";
pub const DEFAULT_FACE_CONFIG: &str = "/etc/boru-os/face.json";
pub const DESCRIPTOR_DIM_V2: usize = 320;
const DESCRIPTOR_DIM_LEGACY: usize = 288;

#[derive(Clone, Debug)]
pub struct FaceConfig {
    pub enabled: bool,
    pub device: String,
    pub timeout_sec: f64,
    pub threshold: f64,
    pub pam_services: BTreeMap<String, bool>,
}

impl Default for FaceConfig {
    fn default() -> Self {
        let mut pam_services = BTreeMap::new();
        pam_services.insert("boru-lock".into(), true);
        pam_services.insert("greetd".into(), true);
        pam_services.insert("sudo".into(), true);
        pam_services.insert("polkit".into(), true);
        Self {
            enabled: true,
            device: "auto".into(),
            timeout_sec: 2.5,
            threshold: 0.72,
            pam_services,
        }
    }
}

impl FaceConfig {
    pub fn to_json(&self) -> Value {
        let mut svcs = serde_json::Map::new();
        for (k, v) in &self.pam_services {
            svcs.insert(k.clone(), Value::Bool(*v));
        }
        json!({
            "enabled": self.enabled,
            "device": self.device,
            "timeout_sec": self.timeout_sec,
            "threshold": self.threshold,
            "pam_services": Value::Object(svcs),
        })
    }

    pub fn apply_json(&mut self, val: &Value) {
        if let Some(b) = val.get("enabled").and_then(Value::as_bool) {
            self.enabled = b;
        }
        if let Some(s) = val.get("device").and_then(Value::as_str) {
            self.device = s.to_string();
        }
        if let Some(t) = val.get("timeout_sec").and_then(Value::as_f64) {
            self.timeout_sec = t.clamp(0.5, 2.5);
        }
        if let Some(th) = val.get("threshold").and_then(Value::as_f64) {
            self.threshold = th.clamp(0.3, 0.98);
        }
        if let Some(map) = val.get("pam_services").and_then(Value::as_object) {
            for (k, v) in map {
                if let Some(b) = v.as_bool() {
                    self.pam_services.insert(k.clone(), b);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct FaceModel {
    pub version: u32,
    pub username: String,
    pub device: String,
    pub samples: usize,
    pub updated_at: String,
    pub descriptors: Vec<Vec<f32>>,
}

pub fn face_root_dir() -> PathBuf {
    env::var("BORU_FACE_DIR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FACE_DIR))
}

pub fn face_config_path() -> PathBuf {
    env::var("BORU_FACE_CONFIG")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FACE_CONFIG))
}

pub fn user_face_config_path() -> PathBuf {
    xdg_config_dir().join("boru-os").join("face.json")
}

pub fn load_face_config(override_path: Option<&Path>) -> FaceConfig {
    let mut cfg = FaceConfig::default();
    let candidates: Vec<PathBuf> = match override_path {
        Some(p) => vec![p.to_path_buf()],
        None => vec![face_config_path(), user_face_config_path()],
    };
    for p in candidates {
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                cfg.apply_json(&val);
            }
        }
    }
    cfg
}

pub fn save_face_config(cfg: &FaceConfig, override_path: Option<&Path>) -> Result<PathBuf, String> {
    let targets: Vec<PathBuf> = match override_path {
        Some(p) => vec![p.to_path_buf()],
        None => vec![face_config_path(), user_face_config_path()],
    };
    let text = serde_json::to_string_pretty(&cfg.to_json())
        .map_err(|e| e.to_string())?
        + "\n";
    let mut last_err = String::from("Hedef yol yok");
    for t in targets {
        match write_atomic(&t, &text) {
            Ok(()) => return Ok(t),
            Err(e) => last_err = e,
        }
    }
    Err(format!("BörüYüz yapılandırması yazılamadı: {last_err}"))
}

pub fn sanitize_username(username: &str) -> String {
    let cleaned: String = username
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "boru".into()
    } else {
        cleaned
    }
}

pub fn user_model_path(username: &str, root: Option<&Path>) -> PathBuf {
    let base = root.map(Path::to_path_buf).unwrap_or_else(face_root_dir);
    base.join(format!("{}.json", sanitize_username(username)))
}

pub fn legacy_user_model_path(username: &str, root: Option<&Path>) -> PathBuf {
    let base = root.map(Path::to_path_buf).unwrap_or_else(face_root_dir);
    base.join(sanitize_username(username)).join("model.json")
}

pub fn normalize_pam_service(service: &str) -> String {
    match service.trim().to_ascii_lowercase().as_str() {
        "polkit-1" | "polkit" | "pkexec" => "polkit".into(),
        "lock" | "boru-lock" => "boru-lock".into(),
        "greetd" => "greetd".into(),
        "sudo" => "sudo".into(),
        "" => "boru-lock".into(),
        other => other.into(),
    }
}

pub fn is_service_allowed(cfg: &FaceConfig, service: &str) -> bool {
    if !cfg.enabled {
        return false;
    }
    let key = normalize_pam_service(service);
    cfg.pam_services.get(&key).copied().unwrap_or(true)
}

/// Crop centered face-candidate ROI from a grayscale camera frame using integral-image contrast scoring,
/// then bilinearly resample to 48×48 grayscale (`[f64; 48*48]`).
pub fn extract_face_roi_48x48(gray: &[u8], width: usize, height: usize) -> Option<[f64; 48 * 48]> {
    if width < 16 || height < 16 || gray.len() < width * height {
        return None;
    }
    // Build summed-area table (integral image) over grayscale intensities
    let iw = width + 1;
    let mut integ = vec![0u64; iw * (height + 1)];
    for y in 0..height {
        let mut row_sum = 0u64;
        for x in 0..width {
            row_sum += u64::from(gray[y * width + x]);
            integ[(y + 1) * iw + (x + 1)] = integ[y * iw + (x + 1)] + row_sum;
        }
    }
    let rect_mean = |x0: usize, y0: usize, x1: usize, y1: usize| -> f64 {
        let area = ((x1 - x0) * (y1 - y0)).max(1) as f64;
        let s = integ[y1 * iw + x1] + integ[y0 * iw + x0] - integ[y0 * iw + x1] - integ[y1 * iw + x0];
        (s as f64) / area
    };

    // Evaluate multi-scale face boxes around central region using Haar-like eye-band vs forehead/cheek contrast
    let min_side = width.min(height);
    let mut best_box = (
        (width.saturating_sub(min_side * 3 / 5)) / 2,
        (height.saturating_sub(min_side * 3 / 5)) / 2,
        (min_side * 3 / 5).max(16),
    );
    let mut best_score = f64::NEG_INFINITY;

    for scale_pct in [45usize, 58, 72] {
        let side = (min_side * scale_pct / 100).max(16).min(min_side);
        let step = (side / 8).max(4);
        let x_start = (width - side) / 4;
        let x_end = width - side - x_start;
        let y_start = (height - side) / 6;
        let y_end = height - side - y_start;

        let mut y = y_start;
        while y <= y_end {
            let mut x = x_start;
            while x <= x_end {
                let forehead = rect_mean(x + side / 5, y + side / 12, x + side * 4 / 5, y + side / 4);
                let eyes = rect_mean(x + side / 6, y + side * 3 / 10, x + side * 5 / 6, y + side / 2);
                let cheeks = rect_mean(x + side / 5, y + side / 2, x + side * 4 / 5, y + side * 7 / 10);
                // Eye region is typically darker than forehead and cheeks; bias slightly toward frame center
                let cx = (x + side / 2) as f64 / (width as f64) - 0.5;
                let cy = (y + side / 2) as f64 / (height as f64) - 0.5;
                let center_pen = (cx * cx + cy * cy) * 40.0;
                let score = (forehead - eyes) + (cheeks - eyes) - center_pen;
                if score > best_score {
                    best_score = score;
                    best_box = (x, y, side);
                }
                x += step;
            }
            y += step;
        }
    }

    let (bx, by, bside) = best_box;
    let mut out = [0.0f64; 48 * 48];
    for r in 0..48 {
        let sy = by as f64 + (r as f64 + 0.5) * (bside as f64) / 48.0 - 0.5;
        let y0 = (sy.floor().max(0.0) as usize).min(height - 1);
        let y1 = (y0 + 1).min(height - 1);
        let fy = (sy - y0 as f64).clamp(0.0, 1.0);
        for c in 0..48 {
            let sx = bx as f64 + (c as f64 + 0.5) * (bside as f64) / 48.0 - 0.5;
            let x0 = (sx.floor().max(0.0) as usize).min(width - 1);
            let x1 = (x0 + 1).min(width - 1);
            let fx = (sx - x0 as f64).clamp(0.0, 1.0);

            let p00 = f64::from(gray[y0 * width + x0]);
            let p01 = f64::from(gray[y0 * width + x1]);
            let p10 = f64::from(gray[y1 * width + x0]);
            let p11 = f64::from(gray[y1 * width + x1]);
            let top = p00 * (1.0 - fx) + p01 * fx;
            let bot = p10 * (1.0 - fx) + p11 * fx;
            out[r * 48 + c] = top * (1.0 - fy) + bot * fy;
        }
    }
    Some(out)
}

/// Extract 320-dim v2 descriptor from a 48×48 grayscale ROI (100% aligned with `boru-face-auth`):
/// - `0..256`: 256-bin 3×3 clockwise LBP histogram (`r,c in 1..47`), L2-normalized.
/// - `256..320`: 6×6 block-averaged 8×8 patch -> zero-mean/unit-variance -> orthonormal 2D DCT-II
///   (`alpha(0)=sqrt(1/8)`, `alpha(k>0)=sqrt(2/8)`, `F[0][0]=0.0`) -> L2-normalized.
pub fn extract_descriptor_v2(roi48: &[f64; 48 * 48]) -> Vec<f32> {
    const OFFSETS: [(isize, isize); 8] = [
        (-1, -1),
        (-1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
        (1, 0),
        (1, -1),
        (0, -1),
    ];

    // 1. 256-bin 3×3 LBP histogram
    let mut lbp = [0.0f64; 256];
    for r in 1..47isize {
        for c in 1..47isize {
            let center = roi48[(r as usize) * 48 + (c as usize)];
            let mut code = 0usize;
            for (bit, &(dr, dc)) in OFFSETS.iter().enumerate() {
                let nv = roi48[((r + dr) as usize) * 48 + ((c + dc) as usize)];
                if nv >= center {
                    code |= 1 << bit;
                }
            }
            lbp[code] += 1.0;
        }
    }
    let lbp_norm = lbp.iter().map(|v| v * v).sum::<f64>().sqrt();
    if lbp_norm > 1e-12 {
        for v in &mut lbp {
            *v /= lbp_norm;
        }
    }

    // 2. 6×6 block average -> 8×8 matrix -> zero-mean unit-variance
    let mut blk = [[0.0f64; 8]; 8];
    let mut sum = 0.0;
    for (br, row) in blk.iter_mut().enumerate() {
        for (bc, cell) in row.iter_mut().enumerate() {
            let mut acc = 0.0;
            for dr in 0..6 {
                for dc in 0..6 {
                    acc += roi48[(br * 6 + dr) * 48 + (bc * 6 + dc)];
                }
            }
            *cell = acc / 36.0;
            sum += *cell;
        }
    }
    let mean = sum / 64.0;
    let mut var = 0.0;
    for row in &blk {
        for &v in row {
            let d = v - mean;
            var += d * d;
        }
    }
    let std = (var / 64.0).sqrt();
    let denom = if std > 1e-6 { std } else { 1.0 };
    for row in &mut blk {
        for v in row.iter_mut() {
            *v = (*v - mean) / denom;
        }
    }

    // 3. Orthonormal 8×8 2D DCT-II with F[0][0] = 0.0
    let a0 = (1.0f64 / 8.0).sqrt();
    let ak = (2.0f64 / 8.0).sqrt();
    let mut dct = [0.0f64; 64];
    for u in 0..8 {
        let au = if u == 0 { a0 } else { ak };
        for v in 0..8 {
            if u == 0 && v == 0 {
                dct[0] = 0.0;
                continue;
            }
            let av = if v == 0 { a0 } else { ak };
            let mut acc = 0.0;
            for (x, row) in blk.iter().enumerate() {
                let cu = ((2 * x + 1) as f64 * (u as f64) * PI / 16.0).cos();
                for (y, &val) in row.iter().enumerate() {
                    let cv = ((2 * y + 1) as f64 * (v as f64) * PI / 16.0).cos();
                    acc += val * cu * cv;
                }
            }
            dct[u * 8 + v] = au * av * acc;
        }
    }
    let dct_norm = dct.iter().map(|v| v * v).sum::<f64>().sqrt();
    if dct_norm > 1e-12 {
        for v in &mut dct {
            *v /= dct_norm;
        }
    }

    let mut desc = Vec::with_capacity(DESCRIPTOR_DIM_V2);
    desc.extend(lbp.iter().map(|&v| v as f32));
    desc.extend(dct.iter().map(|&v| v as f32));
    desc
}

fn cosine_sim(a: &[f32], b: &[f32]) -> f64 {
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let fx = f64::from(x);
        let fy = f64::from(y);
        dot += fx * fy;
        na += fx * fx;
        nb += fy * fy;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        dot / denom
    }
}

/// Compare two descriptors (supports 320-dim v2 and 288-dim legacy models), returning `[0.0, 1.0]`.
pub fn compare_descriptors(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    if a.len() == DESCRIPTOR_DIM_V2 {
        let c_lbp = cosine_sim(&a[..256], &b[..256]).clamp(0.0, 1.0);
        let c_dct = cosine_sim(&a[256..], &b[256..]).clamp(0.0, 1.0);
        return ((0.50 * c_lbp + 0.50 * c_dct) * 10000.0).round() / 10000.0;
    }
    if a.len() == DESCRIPTOR_DIM_LEGACY {
        let hist_inter: f64 = a[..144]
            .iter()
            .zip(&b[..144])
            .map(|(&x, &y)| f64::from(x.min(y)))
            .sum::<f64>()
            / 9.0;
        let cos01 = ((cosine_sim(&a[144..], &b[144..]) + 1.0) * 0.5).clamp(0.0, 1.0);
        return ((0.45 * hist_inter + 0.55 * cos01) * 10000.0).round() / 10000.0;
    }
    cosine_sim(a, b).clamp(0.0, 1.0)
}

pub fn load_user_model(username: &str, root: Option<&Path>) -> Option<FaceModel> {
    let candidates = [
        user_model_path(username, root),
        legacy_user_model_path(username, root),
    ];
    for p in candidates {
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                let descs: Vec<Vec<f32>> = val
                    .get("descriptors")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|row| {
                                row.as_array().map(|nums| {
                                    nums.iter()
                                        .filter_map(|n| n.as_f64().map(|x| x as f32))
                                        .collect::<Vec<f32>>()
                                })
                            })
                            .filter(|v| !v.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                if !descs.is_empty() {
                    return Some(FaceModel {
                        version: val.get("version").and_then(Value::as_u64).unwrap_or(2) as u32,
                        username: val
                            .get("username")
                            .and_then(Value::as_str)
                            .unwrap_or(username)
                            .to_string(),
                        device: val
                            .get("device")
                            .and_then(Value::as_str)
                            .unwrap_or("auto")
                            .to_string(),
                        samples: val
                            .get("samples")
                            .and_then(Value::as_u64)
                            .map(|n| n as usize)
                            .unwrap_or(descs.len()),
                        updated_at: val
                            .get("updated_at")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        descriptors: descs,
                    });
                }
            }
        }
    }
    None
}

pub fn save_user_model(
    username: &str,
    descriptors: &[Vec<f32>],
    device_used: &str,
    root: Option<&Path>,
) -> Result<PathBuf, String> {
    let mp = user_model_path(username, root);
    let payload = json!({
        "version": 2,
        "username": username,
        "device": device_used,
        "samples": descriptors.len(),
        "updated_at": Utc::now().to_rfc3339(),
        "descriptors": descriptors,
    });
    let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())? + "\n";
    write_atomic(&mp, &text)?;
    Ok(mp)
}

pub fn clear_user_model(username: &str, root: Option<&Path>) -> bool {
    let mut removed = false;
    let p = user_model_path(username, root);
    if p.is_file() && fs::remove_file(&p).is_ok() {
        removed = true;
    }
    let legacy_dir = root
        .map(Path::to_path_buf)
        .unwrap_or_else(face_root_dir)
        .join(sanitize_username(username));
    if legacy_dir.is_dir() && fs::remove_dir_all(&legacy_dir).is_ok() {
        removed = true;
    }
    removed
}

pub fn list_models(filter_user: Option<&str>, root: Option<&Path>) -> Vec<(FaceModel, PathBuf)> {
    let base = root.map(Path::to_path_buf).unwrap_or_else(face_root_dir);
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(&base) else {
        return out;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|x| x.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("json") {
            let uname = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if filter_user.is_some_and(|u| u != uname) {
                continue;
            }
            if let Some(m) = load_user_model(uname, Some(&base)) {
                out.push((m, p));
            }
        } else if p.is_dir() {
            let uname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if filter_user.is_some_and(|u| u != uname) {
                continue;
            }
            let mp = p.join("model.json");
            if mp.is_file() && !out.iter().any(|(m, _)| m.username == uname) {
                if let Some(m) = load_user_model(uname, Some(&base)) {
                    out.push((m, mp));
                }
            }
        }
    }
    out
}

pub fn match_against_model(desc: &[f32], model: &FaceModel, threshold: f64) -> (bool, f64) {
    let mut best = 0.0f64;
    for stored in &model.descriptors {
        let sc = compare_descriptors(desc, stored);
        if sc > best {
            best = sc;
        }
    }
    (best >= threshold, best)
}

pub fn resolve_camera_device(pref: &str) -> Option<String> {
    let clean = pref.trim();
    if !clean.is_empty() && clean != "auto" {
        return Path::new(clean).exists().then(|| clean.to_string());
    }
    let devs = list_v4l2_devices();
    if let Some(first) = devs.first() {
        return Some(first.path.clone());
    }
    if Path::new("/dev/video0").exists() {
        return Some("/dev/video0".into());
    }
    None
}

pub fn enroll_live(
    username: &str,
    device_pref: &str,
    samples: usize,
    timeout_sec: f64,
    root: Option<&Path>,
) -> Result<(PathBuf, String, usize), String> {
    let dev = resolve_camera_device(device_pref)
        .ok_or_else(|| "Kullanılabilir V4L2 kamera (/dev/video*) bulunamadı.".to_string())?;
    let mut cam = V4l2Camera::open(&dev, 640, 480)?;
    let target = samples.clamp(3, 24);
    let deadline = Instant::now() + Duration::from_secs_f64(timeout_sec.clamp(3.0, 30.0));
    let mut collected = Vec::new();

    while collected.len() < target && Instant::now() < deadline {
        if let Ok(frame) = cam.grab(640, 480) {
            if let Some(roi) =
                extract_face_roi_48x48(&frame.gray, frame.width as usize, frame.height as usize)
            {
                collected.push(extract_descriptor_v2(&roi));
                std::thread::sleep(Duration::from_millis(100));
            }
        } else {
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    if collected.len() < 3 {
        return Err(format!(
            "Yeterli yüz örneği yakalanamadı ({} örnek).",
            collected.len()
        ));
    }
    let mp = save_user_model(username, &collected, &dev, root)?;
    Ok((mp, dev, collected.len()))
}

pub fn verify_live(
    username: &str,
    device_pref: &str,
    timeout_sec: f64,
    threshold: f64,
    root: Option<&Path>,
) -> (bool, f64, String) {
    let Some(model) = load_user_model(username, root) else {
        return (false, 0.0, "Kayıtlı yüz modeli bulunamadı.".into());
    };
    let Some(dev) = resolve_camera_device(device_pref) else {
        return (false, 0.0, "Kamera bulunamadı.".into());
    };
    let Ok(mut cam) = V4l2Camera::open(&dev, 640, 480) else {
        return (false, 0.0, format!("Kamera açılamadı: {dev}"));
    };

    let deadline = Instant::now() + Duration::from_secs_f64(timeout_sec.clamp(0.5, 2.5));
    let mut best = 0.0;
    let mut matched = false;
    while Instant::now() < deadline {
        if let Ok(frame) = cam.grab(640, 480) {
            if let Some(roi) =
                extract_face_roi_48x48(&frame.gray, frame.width as usize, frame.height as usize)
            {
                let desc = extract_descriptor_v2(&roi);
                let (ok, sc) = match_against_model(&desc, &model, threshold);
                if sc > best {
                    best = sc;
                }
                if ok {
                    matched = true;
                    break;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    if matched {
        (true, best, format!("Yüz doğrulandı ({dev}, skor={best:.2})"))
    } else {
        (
            false,
            best,
            format!("Yüz eşleşmedi ({dev}, en yüksek skor={best:.2})"),
        )
    }
}

pub fn capture_preview_png(device_pref: &str, out_png: &Path) -> Result<(String, usize), String> {
    let dev = resolve_camera_device(device_pref)
        .ok_or_else(|| "Kamera bulunamadı.".to_string())?;
    let mut cam = V4l2Camera::open(&dev, 640, 480)?;
    let mut frame = None;
    for _ in 0..8 {
        if let Ok(f) = cam.grab(640, 480) {
            frame = Some(f);
            break;
        }
        std::thread::sleep(Duration::from_millis(35));
    }
    let f = frame.ok_or_else(|| "Kameradan kare okunamadı.".to_string())?;
    write_rgba_png(out_png, f.width, f.height, &f.rgba)?;
    let faces = usize::from(
        extract_face_roi_48x48(&f.gray, f.width as usize, f.height as usize).is_some(),
    );
    Ok((dev, faces))
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.face")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüYüz",
            "V4L2 RGB/IR Yüz Tanıma & PAM Yöneticisi",
            1060,
            690,
            true,
        );

        let cfg = Rc::new(RefCell::new(load_face_config(None)));
        let devices = Rc::new(RefCell::new(list_v4l2_devices()));

        let footer = GtkBox::new(Orientation::Vertical, 6);
        let btn_rescan = make_btn("Kameraları Tara", "default");
        footer.append(&btn_rescan);

        let layout = V2ShellLayout::new(
            &[
                ("capture", "Kamera & Yüz Kaydı"),
                ("models", "Kayıtlı Modeller"),
                ("pam", "PAM & Güvenlik"),
            ],
            "BörüYüz",
            "Saf C11 V4L2 • LBP/DCT",
            Some(footer.upcast_ref()),
            210,
            None,
        );

        // ---- Tab 1: Camera & Enroll ----
        let p_cap = make_page_box();
        p_cap.append(&make_heading("Kamera Önizleme, Kayıt & Doğrulama"));
        let (ccard, cin) = make_card(Some("V4L2 Kamera & İşlemler"), true);
        let crow = GtkBox::new(Orientation::Horizontal, 8);
        crow.append(&Label::new(Some("Kamera:")));
        let cam_dd = DropDown::from_strings(&["auto"]);
        cam_dd.set_hexpand(true);
        crow.append(&cam_dd);

        let user_entry = Entry::new();
        user_entry.set_text(&current_username());
        user_entry.set_width_chars(14);
        crow.append(&Label::new(Some("Kullanıcı:")));
        crow.append(&user_entry);
        cin.append(&crow);

        let arow = GtkBox::new(Orientation::Horizontal, 8);
        let btn_snap = make_btn("Önizleme Yakala", "default");
        let btn_enroll = make_btn("Yüzü Kaydet (12 Örnek)", "primary");
        let btn_test = make_btn("Canlı Doğrula (2.5sn)", "ok");
        arow.append(&btn_snap);
        arow.append(&btn_enroll);
        arow.append(&btn_test);
        cin.append(&arow);

        let preview_pic = Picture::new();
        preview_pic.set_size_request(480, 270);
        preview_pic.set_hexpand(true);
        preview_pic.set_vexpand(true);
        let status_lbl = make_muted("V4L2 kamera bekleniyor. Önizleme yakalayabilir veya doğrudan yüz kaydedebilirsiniz.");
        cin.append(&preview_pic);
        cin.append(&status_lbl);
        p_cap.append(&ccard);
        layout.stack.add_named(&wrap_scroll(&p_cap), Some("capture"));

        // ---- Tab 2: Models ----
        let p_mod = make_page_box();
        let mhdr = GtkBox::new(Orientation::Horizontal, 8);
        mhdr.append(&make_heading("Kayıtlı Kullanıcı Modelleri (/var/lib/boru-face)"));
        let msp = GtkBox::new(Orientation::Horizontal, 0);
        msp.set_hexpand(true);
        mhdr.append(&msp);
        let btn_ref_models = make_btn("Yenile", "default");
        mhdr.append(&btn_ref_models);
        p_mod.append(&mhdr);
        let models_box = GtkBox::new(Orientation::Vertical, 8);
        p_mod.append(&models_box);
        layout.stack.add_named(&wrap_scroll(&p_mod), Some("models"));

        // ---- Tab 3: PAM & Config ----
        let p_pam = make_page_box();
        p_pam.append(&make_heading("PAM Servis Politikası (/etc/boru-os/face.json)"));
        let (pcard, pin) = make_card(Some("Yüz Tanıma İzinleri"), true);

        let mk_sw = |lbl: &str, init: bool| -> (GtkBox, Switch) {
            let row = GtkBox::new(Orientation::Horizontal, 10);
            let l = Label::new(Some(lbl));
            l.set_xalign(0.0);
            l.set_hexpand(true);
            let sw = Switch::new();
            sw.set_active(init);
            row.append(&l);
            row.append(&sw);
            (row, sw)
        };

        let cur = cfg.borrow().clone();
        let (r_en, sw_en) = mk_sw("BörüYüz Etkin", cur.enabled);
        let (r_lk, sw_lk) = mk_sw("BörüKilit (boru-lock)", *cur.pam_services.get("boru-lock").unwrap_or(&true));
        let (r_gr, sw_gr) = mk_sw("Giriş Ekranı (greetd)", *cur.pam_services.get("greetd").unwrap_or(&true));
        let (r_su, sw_su) = mk_sw("Yetkili Terminal (sudo)", *cur.pam_services.get("sudo").unwrap_or(&true));
        let (r_pk, sw_pk) = mk_sw("Polkit Yetkilendirme (polkit)", *cur.pam_services.get("polkit").unwrap_or(&true));
        pin.append(&r_en);
        pin.append(&r_lk);
        pin.append(&r_gr);
        pin.append(&r_su);
        pin.append(&r_pk);
        let btn_save_cfg = make_btn("Ayarları Kaydet", "primary");
        pin.append(&btn_save_cfg);
        p_pam.append(&pcard);
        layout.stack.add_named(&wrap_scroll(&p_pam), Some("pam"));

        let populate_cams = {
            let devices = devices.clone();
            let cam_dd = cam_dd.clone();
            Rc::new(move || {
                let devs = devices.borrow();
                let mut labels = vec!["auto (Öncelikli IR/RGB)".to_string()];
                for d in devs.iter() {
                    labels.push(format!(
                        "{} [{}] — {}",
                        d.path,
                        if d.is_ir { "IR" } else { "RGB" },
                        d.name
                    ));
                }
                let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                cam_dd.set_model(Some(&StringList::new(&refs)));
            })
        };

        let selected_dev = {
            let devices = devices.clone();
            let cam_dd = cam_dd.clone();
            Rc::new(move || -> String {
                let idx = cam_dd.selected() as usize;
                if idx == 0 {
                    "auto".into()
                } else {
                    devices
                        .borrow()
                        .get(idx - 1)
                        .map(|d| d.path.clone())
                        .unwrap_or_else(|| "auto".into())
                }
            })
        };

        let refresh_models: RefreshSlot = Rc::new(RefCell::new(None));
        {
            let models_box = models_box.clone();
            let shell_win = shell_win.clone();
            let self_ref = refresh_models.clone();
            let cb: Rc<dyn Fn()> = Rc::new(move || {
                clear_box(&models_box);
                let items = list_models(None, None);
                if items.is_empty() {
                    models_box.append(&make_empty_state(
                        "Kayıtlı Yüz Modeli Yok",
                        "Kamera & Yüz Kaydı sekmesinden yüzünüzü kaydedebilirsiniz.",
                    ));
                    return;
                }
                for (m, path) in items {
                    let (card, cin) = make_card(None, true);
                    let row = GtkBox::new(Orientation::Horizontal, 8);
                    row.append(&make_heading(&m.username));
                    row.append(&make_badge(&format!("{} örnek", m.samples), "ok"));
                    row.append(&make_badge(&format!("v{}", m.version), "info"));
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    row.append(&sp);
                    let btn_del = make_btn("Sil", "danger");
                    let uname = m.username.clone();
                    let sw = shell_win.clone();
                    let r_cb = self_ref.clone();
                    btn_del.connect_clicked(move |_| {
                        let ok = clear_user_model(&uname, None);
                        sw.show_toast(
                            if ok { "Yüz modeli silindi." } else { "Silinemedi." },
                            if ok { "ok" } else { "warn" },
                        );
                        if let Some(f) = r_cb.borrow().as_ref() {
                            f();
                        }
                    });
                    row.append(&btn_del);
                    cin.append(&row);
                    cin.append(&make_kv_row("Aygıt", &m.device, true));
                    cin.append(&make_kv_row("Dosya", &path.display().to_string(), true));
                    models_box.append(&card);
                }
            });
            *refresh_models.borrow_mut() = Some(cb);
        }

        {
            let devices = devices.clone();
            let pop = populate_cams.clone();
            let sw = shell_win.clone();
            btn_rescan.connect_clicked(move |_| {
                *devices.borrow_mut() = list_v4l2_devices();
                pop();
                sw.show_toast(&format!("{} V4L2 aygıt bulundu.", devices.borrow().len()), "info");
            });
        }
        {
            let rf = refresh_models.clone();
            btn_ref_models.connect_clicked(move |_| {
                if let Some(f) = rf.borrow().as_ref() {
                    f();
                }
            });
        }
        {
            let sel = selected_dev.clone();
            let pic = preview_pic.clone();
            let st = status_lbl.clone();
            let sw = shell_win.clone();
            btn_snap.connect_clicked(move |_| {
                let dev = sel();
                st.set_label("Kameradan kare alınıyor...");
                let pic2 = pic.clone();
                let st2 = st.clone();
                let sw2 = sw.clone();
                spawn_bg(
                    move || -> Result<(String, u32, u32, Vec<u8>), String> {
                        let dev_path = resolve_camera_device(&dev)
                            .ok_or_else(|| "V4L2 kamera bulunamadı.".to_string())?;
                        let mut cam = V4l2Camera::open(&dev_path, 640, 480)?;
                        for _ in 0..8 {
                            if let Ok(frame) = cam.grab(640, 480) {
                                return Ok((dev_path, frame.width, frame.height, frame.rgba));
                            }
                            std::thread::sleep(Duration::from_millis(35));
                        }
                        Err("Kare okunamadı.".into())
                    },
                    move |res| match res {
                        Ok((dev_path, w, h, rgba)) => {
                            let bytes = glib::Bytes::from_owned(rgba);
                            let tex = gdk::MemoryTexture::new(
                                w as i32,
                                h as i32,
                                gdk::MemoryFormat::R8g8b8a8,
                                &bytes,
                                (w as usize) * 4,
                            );
                            pic2.set_paintable(Some(&tex));
                            st2.set_label(&format!("Canlı kare alındı: {dev_path} ({w}×{h})"));
                        }
                        Err(e) => {
                            st2.set_label(&e);
                            sw2.show_toast(&e, "warn");
                        }
                    },
                );
            });
        }
        {
            let sel = selected_dev.clone();
            let ue = user_entry.clone();
            let st = status_lbl.clone();
            let sw = shell_win.clone();
            let rf = refresh_models.clone();
            btn_enroll.connect_clicked(move |_| {
                let dev = sel();
                let user = ue.text().trim().to_string();
                st.set_label("Yüz kaydı alınıyor, kameraya bakın...");
                let st2 = st.clone();
                let sw2 = sw.clone();
                let rf2 = rf.clone();
                spawn_bg(
                    move || enroll_live(&user, &dev, 12, 15.0, None),
                    move |res| match res {
                        Ok((mp, used, cnt)) => {
                            let msg = format!("Kaydedildi: {cnt} örnek ({used}) -> {}", mp.display());
                            st2.set_label(&msg);
                            sw2.show_toast(&msg, "ok");
                            if let Some(f) = rf2.borrow().as_ref() {
                                f();
                            }
                        }
                        Err(e) => {
                            st2.set_label(&e);
                            sw2.show_toast(&e, "warn");
                        }
                    },
                );
            });
        }
        {
            let sel = selected_dev.clone();
            let ue = user_entry.clone();
            let cfg = cfg.clone();
            let st = status_lbl.clone();
            let sw = shell_win.clone();
            btn_test.connect_clicked(move |_| {
                let dev = sel();
                let user = ue.text().trim().to_string();
                let th = cfg.borrow().threshold;
                let tm = cfg.borrow().timeout_sec;
                st.set_label("Yüz doğrulanıyor...");
                let st2 = st.clone();
                let sw2 = sw.clone();
                spawn_bg(
                    move || verify_live(&user, &dev, tm, th, None),
                    move |(ok, _sc, msg)| {
                        st2.set_label(&msg);
                        sw2.show_toast(&msg, if ok { "ok" } else { "warn" });
                    },
                );
            });
        }
        {
            let cfg = cfg.clone();
            let sel = selected_dev.clone();
            let sw = shell_win.clone();
            btn_save_cfg.connect_clicked(move |_| {
                let mut c = cfg.borrow_mut();
                c.enabled = sw_en.is_active();
                c.device = sel();
                c.pam_services.insert("boru-lock".into(), sw_lk.is_active());
                c.pam_services.insert("greetd".into(), sw_gr.is_active());
                c.pam_services.insert("sudo".into(), sw_su.is_active());
                c.pam_services.insert("polkit".into(), sw_pk.is_active());
                match save_face_config(&c, None) {
                    Ok(p) => sw.show_toast(&format!("Kaydedildi: {}", p.display()), "ok"),
                    Err(e) => sw.show_toast(&e, "danger"),
                }
            });
        }

        populate_cams();
        if let Some(f) = refresh_models.borrow().as_ref() {
            f();
        }
        layout.set_active("capture");
        shell_win.set_body(&layout.root);
        shell_win.present();
    });

    if app.run_with_args::<&str>(&[]) == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub fn run_self_check() -> Result<(), String> {
    let mut face_a = [0.0f64; 48 * 48];
    let mut face_a_shift = [0.0f64; 48 * 48];
    let mut face_b = [0.0f64; 48 * 48];

    for r in 0..48 {
        for c in 0..48 {
            let dr = r as isize - 24;
            let dc = c as isize - 24;
            let base = ((dr * dr + dc * dc) % 200) as f64;
            let eye = if (12..=18).contains(&r) && ((12..=18).contains(&c) || (30..=36).contains(&c)) {
                55.0
            } else {
                0.0
            };
            face_a[r * 48 + c] = base + eye;
        }
    }
    for r in 0..48 {
        let sr = (r + 1).min(47);
        for c in 0..48 {
            face_a_shift[r * 48 + c] = face_a[sr * 48 + c] + 2.5;
            face_b[r * 48 + c] = 255.0 - face_a[(47 - r) * 48 + (47 - c)];
        }
    }

    let d_a = extract_descriptor_v2(&face_a);
    let d_a2 = extract_descriptor_v2(&face_a_shift);
    let d_b = extract_descriptor_v2(&face_b);
    if d_a.len() != DESCRIPTOR_DIM_V2 {
        return Err(format!("Beklenen boyut 320, bulunan {}", d_a.len()));
    }
    let sim_same = compare_descriptors(&d_a, &d_a2);
    let sim_diff = compare_descriptors(&d_a, &d_b);
    if !(sim_same > 0.72 && sim_same > sim_diff) {
        return Err(format!(
            "Beklenmeyen benzerlik skorları: same={sim_same:.4}, diff={sim_diff:.4}"
        ));
    }

    let td = env::temp_dir().join(format!("boru-face-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&td);
    fs::create_dir_all(&td).map_err(|e| e.to_string())?;
    let mp = save_user_model("boru", &[d_a], "/dev/video0", Some(&td))?;
    let loaded = load_user_model("boru", Some(&td))
        .ok_or_else(|| "Kaydedilen yüz modeli okunamadı.".to_string())?;
    let (hit, _) = match_against_model(&d_a2, &loaded, 0.72);
    let (miss, _) = match_against_model(&d_b, &loaded, 0.72);
    let _ = fs::remove_dir_all(&td);
    if !mp.ends_with("boru.json") || !hit || miss {
        return Err("Model kayıt/eşleştirme doğrulaması başarısız.".into());
    }

    let mut cfg = FaceConfig::default();
    cfg.pam_services.insert("sudo".into(), false);
    if !is_service_allowed(&cfg, "boru-lock") || is_service_allowed(&cfg, "sudo") {
        return Err("PAM servis politikası doğrulaması başarısız.".into());
    }

    let _ = list_v4l2_devices();
    println!("[boru-face] self-check OK (C11 V4L2 + Rust 320-dim LBP/DCT)");
    Ok(())
}

fn print_help() {
    println!(
        "boru-face — BörüYüz: Saf C11 V4L2 & Rust LBP/DCT Yüz Tanıma Yöneticisi\n\
         \n\
         Kullanım:\n\
           boru-face                                GTK4 BörüYüz arayüzünü açar\n\
           boru-face --check                        Sentetik LBP/DCT & V4L2 duman testi\n\
           boru-face enroll [user] [--device ...] [--samples 12] [--timeout 15] [--json]\n\
           boru-face test [user] [--device ...] [--timeout 2.5] [--json]\n\
           boru-face list [user] [--json]\n\
           boru-face clear [user] [--json]\n\
           boru-face devices [--json]\n\
           boru-face preview-frame <out.png> [--device ...] [--json]\n\
           boru-face config [--enabled on|off] [--device ...] [--boru-lock|--greetd|--sudo|--polkit on|off] [--json]"
    );
}

fn devices_to_json(devs: &[V4l2Device]) -> Value {
    let arr: Vec<Value> = devs
        .iter()
        .map(|d| {
            json!({
                "device": d.path,
                "index": d.index,
                "name": d.name,
                "driver": d.driver,
                "bus_info": d.bus_info,
                "kind": if d.is_ir { "IR" } else { "RGB" },
                "is_ir": d.is_ir,
                "has_grey": d.has_grey,
                "has_yuyv": d.has_yuyv,
            })
        })
        .collect();
    json!({ "devices": arr, "v4l2_native": true })
}

pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--check") {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-face] HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let Some(cmd) = args.first().map(String::as_str) else {
        return launch_gui();
    };
    let rest = &args[1..];
    let as_json = rest.iter().any(|a| a == "--json");

    match cmd {
        "devices" => {
            let devs = list_v4l2_devices();
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&devices_to_json(&devs)).unwrap_or_default()
                );
            } else if devs.is_empty() {
                println!("[boru-face] V4L2 kamera bulunamadı.");
            } else {
                for d in devs {
                    println!(
                        "{:<14} | {:<3} | {}",
                        d.path,
                        if d.is_ir { "IR" } else { "RGB" },
                        d.name
                    );
                }
            }
            ExitCode::SUCCESS
        }
        "list" => {
            let filter = rest.first().filter(|a| !a.starts_with('-')).map(String::as_str);
            let items = list_models(filter, None);
            if as_json {
                let arr: Vec<Value> = items
                    .iter()
                    .map(|(m, p)| {
                        json!({
                            "username": m.username,
                            "samples": m.samples,
                            "device": m.device,
                            "updated_at": m.updated_at,
                            "model_path": p.display().to_string(),
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"models": arr, "count": arr.len()}))
                        .unwrap_or_default()
                );
            } else if items.is_empty() {
                println!("[boru-face] Henüz kayıtlı yüz modeli yok.");
            } else {
                for (m, _) in items {
                    println!(
                        "{:<16} | {} örnek | {} | {}",
                        m.username, m.samples, m.device, m.updated_at
                    );
                }
            }
            ExitCode::SUCCESS
        }
        "clear" => {
            let user = rest
                .first()
                .filter(|a| !a.starts_with('-'))
                .cloned()
                .unwrap_or_else(current_username);
            let removed = clear_user_model(&user, None);
            if as_json {
                println!(
                    "{}",
                    json!({"ok": true, "username": user, "removed": removed})
                );
            } else if removed {
                println!("[boru-face] Yüz modeli temizlendi: {user}");
            } else {
                println!("[boru-face] Kayıt bulunamadı: {user}");
            }
            ExitCode::SUCCESS
        }
        "enroll" => {
            let mut user = current_username();
            let mut device = String::from("auto");
            let mut samples = 12usize;
            let mut timeout = 15.0f64;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--device" => {
                        if let Some(v) = rest.get(i + 1) {
                            device = v.clone();
                            i += 1;
                        }
                    }
                    "--samples" => {
                        if let Some(v) = rest.get(i + 1).and_then(|s| s.parse().ok()) {
                            samples = v;
                            i += 1;
                        }
                    }
                    "--timeout" => {
                        if let Some(v) = rest.get(i + 1).and_then(|s| s.parse().ok()) {
                            timeout = v;
                            i += 1;
                        }
                    }
                    "--json" => {}
                    arg if !arg.starts_with('-') => user = arg.to_string(),
                    _ => {}
                }
                i += 1;
            }
            match enroll_live(&user, &device, samples, timeout, None) {
                Ok((mp, dev, cnt)) => {
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({
                                "ok": true,
                                "username": user,
                                "device": dev,
                                "samples": cnt,
                                "model": mp.display().to_string(),
                            }))
                            .unwrap_or_default()
                        );
                    } else {
                        println!(
                            "[boru-face] Yüz modeli kaydedildi: {user} ({cnt} örnek, {dev}) -> {}",
                            mp.display()
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    if as_json {
                        println!("{}", json!({"ok": false, "error": e}));
                    } else {
                        eprintln!("[boru-face] Hata: {e}");
                    }
                    ExitCode::FAILURE
                }
            }
        }
        "test" => {
            let mut user = current_username();
            let mut device = String::from("auto");
            let mut timeout = 2.5f64;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--device" => {
                        if let Some(v) = rest.get(i + 1) {
                            device = v.clone();
                            i += 1;
                        }
                    }
                    "--timeout" => {
                        if let Some(v) = rest.get(i + 1).and_then(|s| s.parse().ok()) {
                            timeout = v;
                            i += 1;
                        }
                    }
                    "--json" => {}
                    arg if !arg.starts_with('-') => user = arg.to_string(),
                    _ => {}
                }
                i += 1;
            }
            let cfg = load_face_config(None);
            let dev = if device != "auto" { device } else { cfg.device };
            let (ok, score, msg) = verify_live(&user, &dev, timeout.min(2.5), cfg.threshold, None);
            if as_json {
                println!("{}", json!({"ok": ok, "score": score, "message": msg}));
            } else if ok {
                println!("[boru-face] {msg}");
            } else {
                eprintln!("[boru-face] {msg}");
            }
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        "preview-frame" => {
            let mut out_path = String::new();
            let mut device = String::from("auto");
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--device" => {
                        if let Some(v) = rest.get(i + 1) {
                            device = v.clone();
                            i += 1;
                        }
                    }
                    "--json" => {}
                    arg if !arg.starts_with('-') && out_path.is_empty() => out_path = arg.into(),
                    _ => {}
                }
                i += 1;
            }
            if out_path.is_empty() {
                eprintln!("[boru-face] Hedef PNG yolu belirtilmedi.");
                return ExitCode::FAILURE;
            }
            match capture_preview_png(&device, Path::new(&out_path)) {
                Ok((dev, faces)) => {
                    if as_json {
                        println!("{}", json!({"ok": true, "faces": faces, "detail": dev}));
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    if as_json {
                        println!("{}", json!({"ok": false, "faces": 0, "detail": e}));
                    } else {
                        eprintln!("[boru-face] {e}");
                    }
                    ExitCode::FAILURE
                }
            }
        }
        "config" => {
            let mut cfg = load_face_config(None);
            let mut changed = false;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--device" => {
                        if let Some(v) = rest.get(i + 1) {
                            cfg.device = v.clone();
                            changed = true;
                            i += 1;
                        }
                    }
                    "--enabled" => {
                        if let Some(v) = rest.get(i + 1) {
                            cfg.enabled = v == "on";
                            changed = true;
                            i += 1;
                        }
                    }
                    "--boru-lock" => {
                        if let Some(v) = rest.get(i + 1) {
                            cfg.pam_services.insert("boru-lock".into(), v == "on");
                            changed = true;
                            i += 1;
                        }
                    }
                    "--greetd" => {
                        if let Some(v) = rest.get(i + 1) {
                            cfg.pam_services.insert("greetd".into(), v == "on");
                            changed = true;
                            i += 1;
                        }
                    }
                    "--sudo" => {
                        if let Some(v) = rest.get(i + 1) {
                            cfg.pam_services.insert("sudo".into(), v == "on");
                            changed = true;
                            i += 1;
                        }
                    }
                    "--polkit" => {
                        if let Some(v) = rest.get(i + 1) {
                            cfg.pam_services.insert("polkit".into(), v == "on");
                            changed = true;
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            if changed {
                if let Err(e) = save_face_config(&cfg, None) {
                    eprintln!("[boru-face] {e}");
                    return ExitCode::FAILURE;
                }
            }
            if as_json || !changed {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&cfg.to_json()).unwrap_or_default()
                );
            } else {
                println!("[boru-face] Yapılandırma güncellendi.");
            }
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("[boru-face] Bilinmeyen alt komut: {other}");
            print_help();
            ExitCode::FAILURE
        }
    }
}
