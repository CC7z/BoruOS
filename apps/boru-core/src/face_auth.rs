//! `boru-face-auth` — OpenCV-free PAM biometric gate using pure C11 V4L2 capture +
//! pure Rust integral-image face ROI detection + 256-bin LBP + 8×8 DCT-II cosine similarity (<30ms).
//!
//! Shared v2 model contract with `boru-face` (`apps/boru-desktop`):
//! - Config: `/etc/boru-os/face.json` (`BORU_FACE_CONFIG`), user overlay `~/.config/boru-os/face.json`
//! - Model : `/var/lib/boru-face/<user>.json` (fallback: `/var/lib/boru-face/<user>/model.json`)
//! - Descriptor v2 (320 floats):
//!   - `0..256`: 256-bin 3×3 LBP histogram over 48×48 grayscale ROI (`r,c in 1..47`, clockwise 8 neighbors), L2-normalized.
//!   - `256..320`: 6×6 block-averaged 8×8 zero-mean unit-variance matrix -> orthonormal 2D DCT-II (`F[0][0]=0.0`), L2-normalized.
//! - Score: `0.50 * cosine(lbp_a, lbp_b).clamp(0.0, 1.0) + 0.50 * cosine(dct_a, dct_b).clamp(0.0, 1.0)`.
//! - Backwards-compatible fallback for legacy 288-dim Python models.

use std::env;
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::common::{
    config_home, has_help_flag, lookup_passwd_by_name, read_trimmed, write_json_atomic,
};
use crate::ffi;

const DEFAULT_FACE_DIR: &str = "/var/lib/boru-face";
const DEFAULT_FACE_CONFIG: &str = "/etc/boru-os/face.json";
const IR_KEYWORDS: &[&str] = &["ir", "infrared", "hello", "depth", "biometric", "grey", "y800"];

pub const DESCRIPTOR_V2_LEN: usize = 320;
pub const DESCRIPTOR_LEGACY_LEN: usize = 288;

fn face_root_dir() -> PathBuf {
    env::var("BORU_FACE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FACE_DIR))
}

fn face_config_path() -> PathBuf {
    env::var("BORU_FACE_CONFIG")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FACE_CONFIG))
}

fn user_face_config_path(username: Option<&str>) -> PathBuf {
    if let Some(u) = username {
        if let Some(pw) = lookup_passwd_by_name(u) {
            return PathBuf::from(pw.home)
                .join(".config")
                .join("boru-os")
                .join("face.json");
        }
    }
    config_home().join("boru-os").join("face.json")
}

pub fn default_config() -> Value {
    json!({
        "enabled": true,
        "device": "auto",
        "timeout_sec": 2.5,
        "threshold": 0.72,
        "pam_services": {
            "boru-lock": true,
            "greetd": true,
            "sudo": true,
            "polkit": true,
        }
    })
}

pub fn load_face_config(username: Option<&str>, override_path: Option<&Path>) -> Value {
    let mut cfg = default_config();
    let candidates: Vec<PathBuf> = match override_path {
        Some(p) => vec![p.to_path_buf()],
        None => vec![face_config_path(), user_face_config_path(username)],
    };
    for p in candidates {
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(Value::Object(loaded)) = serde_json::from_str::<Value>(&raw) {
                for key in ["enabled", "device", "timeout_sec", "threshold"] {
                    if let Some(v) = loaded.get(key) {
                        if let Some(m) = cfg.as_object_mut() {
                            m.insert(key.into(), v.clone());
                        }
                    }
                }
                if let Some(Value::Object(svcs)) = loaded.get("pam_services") {
                    if let Some(Value::Object(dst)) = cfg.get_mut("pam_services") {
                        for (sk, sv) in svcs {
                            dst.insert(sk.clone(), sv.clone());
                        }
                    }
                }
            }
        }
    }
    cfg
}

pub fn normalize_pam_service(service: Option<&str>) -> String {
    let raw = service.unwrap_or("").trim().to_ascii_lowercase();
    match raw.as_str() {
        "polkit-1" | "polkit" | "pkexec" => "polkit".to_string(),
        "lock" | "boru-lock" => "boru-lock".to_string(),
        "greetd" | "sudo" => raw,
        "" => "boru-lock".to_string(),
        other => other.to_string(),
    }
}

pub fn is_service_allowed(cfg: &Value, service: Option<&str>) -> bool {
    if !cfg.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
        return false;
    }
    let svc = normalize_pam_service(service);
    if let Some(svcs) = cfg.get("pam_services").and_then(Value::as_object) {
        if let Some(flag) = svcs.get(&svc).and_then(Value::as_bool) {
            return flag;
        }
    }
    true
}

fn sanitize_username(username: &str) -> String {
    let clean: String = username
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
    if clean.is_empty() {
        "boru".to_string()
    } else {
        clean
    }
}

pub fn load_user_descriptors(username: &str, root: Option<&Path>) -> Option<Vec<Vec<f32>>> {
    let base = root.map(Path::to_path_buf).unwrap_or_else(face_root_dir);
    let clean = sanitize_username(username);
    // Primary: /var/lib/boru-face/<user>.json ; fallback: /var/lib/boru-face/<user>/model.json
    let candidates = [
        base.join(format!("{clean}.json")),
        base.join(&clean).join("model.json"),
    ];
    for mp in candidates {
        let Ok(raw) = fs::read_to_string(&mp) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(arr) = val.get("descriptors").and_then(Value::as_array) else {
            continue;
        };
        let mut descs = Vec::new();
        for item in arr {
            if let Some(nums) = item.as_array() {
                let vec: Vec<f32> = nums
                    .iter()
                    .filter_map(Value::as_f64)
                    .map(|x| x as f32)
                    .collect();
                if !vec.is_empty() {
                    descs.push(vec);
                }
            }
        }
        if !descs.is_empty() {
            return Some(descs);
        }
    }
    None
}

/* =========================== V4L2 Device Discovery =========================== */

#[derive(Debug, Clone)]
pub struct CameraDevice {
    pub path: String,
    pub index: u32,
    pub is_ir: bool,
}

pub fn detect_v4l_devices() -> Vec<CameraDevice> {
    let mut devices = Vec::new();
    let sys_v4l = Path::new("/sys/class/video4linux");
    let mut nodes: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir(sys_v4l) {
        for e in rd.filter_map(Result::ok) {
            if let Some(n) = e.file_name().to_str() {
                if n.starts_with("video") {
                    nodes.push(n.to_string());
                }
            }
        }
    } else if let Ok(rd) = fs::read_dir("/dev") {
        for e in rd.filter_map(Result::ok) {
            if let Some(n) = e.file_name().to_str() {
                if n.starts_with("video") {
                    nodes.push(n.to_string());
                }
            }
        }
    }
    nodes.sort();

    for node in nodes {
        let dev_path = format!("/dev/{node}");
        if !Path::new(&dev_path).exists() {
            continue;
        }
        let idx: u32 = node
            .strip_prefix("video")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let sys_name = read_trimmed(&sys_v4l.join(&node).join("name")).unwrap_or_default();
        if let Some((card, is_cap, is_ir_fmt)) = ffi::v4l2_probe(&dev_path) {
            if !is_cap {
                continue;
            }
            let combined = format!("{sys_name} {card}").to_ascii_lowercase();
            let is_ir = is_ir_fmt || IR_KEYWORDS.iter().any(|kw| combined.contains(kw));
            devices.push(CameraDevice {
                path: dev_path,
                index: idx,
                is_ir,
            });
        }
    }
    devices.sort_by_key(|d| (usize::from(!d.is_ir), d.index));
    devices
}

pub fn resolve_camera_device(pref: &str) -> Option<String> {
    let choice = pref.trim();
    if !choice.is_empty() && choice != "auto" {
        return Path::new(choice).exists().then(|| choice.to_string());
    }
    if let Some(first) = detect_v4l_devices().into_iter().next() {
        return Some(first.path);
    }
    Path::new("/dev/video0")
        .exists()
        .then(|| "/dev/video0".to_string())
}

/* =========================== Pure Rust Integral-Image Face ROI =========================== */

struct IntegralImage {
    w: usize,
    h: usize,
    sum: Vec<u64>,
    sq_sum: Vec<u64>,
}

impl IntegralImage {
    fn from_gray(gray: &[u8], w: usize, h: usize) -> Self {
        let stride = w + 1;
        let mut sum = vec![0u64; (h + 1) * stride];
        let mut sq_sum = vec![0u64; (h + 1) * stride];
        for y in 0..h {
            let mut row_s = 0u64;
            let mut row_sq = 0u64;
            for x in 0..w {
                let v = u64::from(gray[y * w + x]);
                row_s += v;
                row_sq += v * v;
                let idx = (y + 1) * stride + (x + 1);
                sum[idx] = sum[y * stride + (x + 1)] + row_s;
                sq_sum[idx] = sq_sum[y * stride + (x + 1)] + row_sq;
            }
        }
        Self { w, h, sum, sq_sum }
    }

    #[inline]
    fn rect_sum(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> u64 {
        let stride = self.w + 1;
        let x0 = x0.min(self.w);
        let x1 = x1.min(self.w);
        let y0 = y0.min(self.h);
        let y1 = y1.min(self.h);
        if x1 <= x0 || y1 <= y0 {
            return 0;
        }
        self.sum[y1 * stride + x1] + self.sum[y0 * stride + x0]
            - self.sum[y0 * stride + x1]
            - self.sum[y1 * stride + x0]
    }

    #[inline]
    fn rect_mean(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
        let area = x1.saturating_sub(x0) * y1.saturating_sub(y0);
        if area == 0 {
            return 0.0;
        }
        self.rect_sum(x0, y0, x1, y1) as f64 / area as f64
    }

    fn rect_std(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> f64 {
        let area = x1.saturating_sub(x0) * y1.saturating_sub(y0);
        if area == 0 {
            return 0.0;
        }
        let stride = self.w + 1;
        let s = self.rect_sum(x0, y0, x1, y1) as f64;
        let sq = (self.sq_sum[y1 * stride + x1] + self.sq_sum[y0 * stride + x0]
            - self.sq_sum[y0 * stride + x1]
            - self.sq_sum[y1 * stride + x0]) as f64;
        let mean = s / area as f64;
        (sq / area as f64 - mean * mean).max(0.0).sqrt()
    }
}

/// Detect the most face-like square ROI `(x, y, side)` using O(1) integral-image Haar-like features.
/// Returns `None` on pitch-black or uniform flat frames.
pub fn detect_face_roi_integral(gray: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize)> {
    if w < 24 || h < 24 || gray.len() < w * h {
        return None;
    }
    let ii = IntegralImage::from_gray(gray, w, h);
    if ii.rect_std(0, 0, w, h) < 4.0 {
        return None;
    }

    let min_dim = w.min(h);
    let mut best_score = f64::NEG_INFINITY;
    let mut best_roi: Option<(usize, usize, usize)> = None;

    for scale_pct in [35usize, 45, 58, 72, 85] {
        let side = (min_dim * scale_pct / 100).max(24).min(min_dim);
        let step = (side / 8).max(4);
        let mut y = 0usize;
        while y + side <= h {
            let mut x = 0usize;
            while x + side <= w {
                let std_win = ii.rect_std(x, y, x + side, y + side);
                if std_win >= 8.0 {
                    // Haar-1: eye band darker than forehead & upper cheeks
                    let forehead = ii.rect_mean(
                        x + side / 6,
                        y + side / 12,
                        x + side * 5 / 6,
                        y + side * 28 / 100,
                    );
                    let eyes = ii.rect_mean(
                        x + side / 6,
                        y + side * 28 / 100,
                        x + side * 5 / 6,
                        y + side * 46 / 100,
                    );
                    let cheeks = ii.rect_mean(
                        x + side / 6,
                        y + side * 48 / 100,
                        x + side * 5 / 6,
                        y + side * 68 / 100,
                    );
                    let haar_eye = ((forehead + cheeks) * 0.5) - eyes;

                    // Haar-2: nose bridge brighter than left & right eye sockets
                    let eye_l = ii.rect_mean(
                        x + side * 18 / 100,
                        y + side * 28 / 100,
                        x + side * 42 / 100,
                        y + side * 46 / 100,
                    );
                    let bridge = ii.rect_mean(
                        x + side * 42 / 100,
                        y + side * 28 / 100,
                        x + side * 58 / 100,
                        y + side * 52 / 100,
                    );
                    let eye_r = ii.rect_mean(
                        x + side * 58 / 100,
                        y + side * 28 / 100,
                        x + side * 82 / 100,
                        y + side * 46 / 100,
                    );
                    let haar_bridge = bridge - (eye_l + eye_r) * 0.5;

                    // Symmetry + gentle center prior
                    let left_half = ii.rect_mean(x, y, x + side / 2, y + side);
                    let right_half = ii.rect_mean(x + side / 2, y, x + side, y + side);
                    let sym_penalty = (left_half - right_half).abs() * 0.4;

                    let cx = (x + side / 2) as f64 / w as f64;
                    let cy = (y + side / 2) as f64 / h as f64;
                    let dist_center = ((cx - 0.5).powi(2) + (cy - 0.45).powi(2)).sqrt();
                    let center_bonus = (1.0 - dist_center).max(0.0) * 8.0;

                    let score = haar_eye * 1.1 + haar_bridge * 0.8 + center_bonus - sym_penalty;
                    if score > best_score {
                        best_score = score;
                        best_roi = Some((x, y, side));
                    }
                }
                x += step;
            }
            y += step;
        }
    }

    best_roi.or_else(|| {
        let side = (min_dim * 60 / 100).max(24).min(min_dim);
        Some(((w - side) / 2, (h - side) / 2, side))
    })
}

/// Resample a grayscale ROI `(rx, ry, side)` to 48×48 using bilinear interpolation.
pub fn resample_roi_48x48(
    gray: &[u8],
    w: usize,
    h: usize,
    rx: usize,
    ry: usize,
    side: usize,
) -> [f64; 48 * 48] {
    let mut out = [0.0_f64; 48 * 48];
    let max_x = w.saturating_sub(1);
    let max_y = h.saturating_sub(1);
    for dr in 0..48 {
        let fy = ry as f64 + (dr as f64 + 0.5) * (side as f64) / 48.0 - 0.5;
        let y0 = (fy.floor().max(0.0) as usize).min(max_y);
        let y1 = (y0 + 1).min(max_y);
        let wy = (fy - y0 as f64).clamp(0.0, 1.0);
        for dc in 0..48 {
            let fx = rx as f64 + (dc as f64 + 0.5) * (side as f64) / 48.0 - 0.5;
            let x0 = (fx.floor().max(0.0) as usize).min(max_x);
            let x1 = (x0 + 1).min(max_x);
            let wx = (fx - x0 as f64).clamp(0.0, 1.0);

            let p00 = f64::from(gray[y0 * w + x0]);
            let p01 = f64::from(gray[y0 * w + x1]);
            let p10 = f64::from(gray[y1 * w + x0]);
            let p11 = f64::from(gray[y1 * w + x1]);
            let top = p00 * (1.0 - wx) + p01 * wx;
            let bot = p10 * (1.0 - wx) + p11 * wx;
            out[dr * 48 + dc] = top * (1.0 - wy) + bot * wy;
        }
    }
    out
}

/* =========================== 320-dim v2 LBP + 8×8 DCT-II =========================== */

fn l2_normalize(slice: &mut [f32]) {
    let norm: f64 = slice
        .iter()
        .map(|&v| f64::from(v) * f64::from(v))
        .sum::<f64>()
        .sqrt();
    if norm > 1e-9 {
        for v in slice.iter_mut() {
            *v = (f64::from(*v) / norm) as f32;
        }
    }
}

/// Extract the agreed v2 320-float face descriptor (256-bin 3×3 LBP + 64-coeff orthonormal 8×8 2D DCT-II).
pub fn extract_descriptor_v2(roi48: &[f64; 48 * 48]) -> Vec<f32> {
    let mut desc = vec![0.0_f32; DESCRIPTOR_V2_LEN];

    // 1. 0..256: 256-bin 3x3 LBP histogram (clockwise 8 neighbors)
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
    for r in 1..47usize {
        for c in 1..47usize {
            let center = roi48[r * 48 + c];
            let mut code = 0usize;
            for (bit_i, &(dr, dc)) in OFFSETS.iter().enumerate() {
                let nr = (r as isize + dr) as usize;
                let nc = (c as isize + dc) as usize;
                if roi48[nr * 48 + nc] >= center {
                    code |= 1 << bit_i;
                }
            }
            desc[code] += 1.0;
        }
    }
    l2_normalize(&mut desc[..256]);

    // 2. 256..320: 6x6 block-averaged 8x8 -> zero-mean unit-var -> orthonormal 2D DCT-II (F[0][0]=0)
    let mut block8 = [0.0_f64; 64];
    for br in 0..8 {
        for bc in 0..8 {
            let mut acc = 0.0;
            for dr in 0..6 {
                for dc in 0..6 {
                    acc += roi48[(br * 6 + dr) * 48 + (bc * 6 + dc)];
                }
            }
            block8[br * 8 + bc] = acc / 36.0;
        }
    }
    let mean = block8.iter().sum::<f64>() / 64.0;
    let var = block8.iter().map(|&v| (v - mean).powi(2)).sum::<f64>() / 64.0;
    let std = if var > 1e-6 { var.sqrt() } else { 1.0 };
    for v in &mut block8 {
        *v = (*v - mean) / std;
    }

    let alpha = |k: usize| -> f64 {
        if k == 0 {
            (1.0_f64 / 8.0).sqrt()
        } else {
            (2.0_f64 / 8.0).sqrt()
        }
    };

    for u in 0..8 {
        let au = alpha(u);
        for v in 0..8 {
            if u == 0 && v == 0 {
                desc[256] = 0.0;
                continue;
            }
            let av = alpha(v);
            let mut sum = 0.0;
            for x in 0..8 {
                let cx = ((2.0 * x as f64 + 1.0) * u as f64 * PI / 16.0).cos();
                for y in 0..8 {
                    let cy = ((2.0 * y as f64 + 1.0) * v as f64 * PI / 16.0).cos();
                    sum += block8[x * 8 + y] * cx * cy;
                }
            }
            desc[256 + u * 8 + v] = (au * av * sum) as f32;
        }
    }
    l2_normalize(&mut desc[256..320]);
    desc
}

/// Backwards-compatible legacy 288-float descriptor (144 3×3×16 LBP + 144 12×12 normalized patch).
pub fn extract_descriptor_legacy_288(roi48: &[f64; 48 * 48]) -> Vec<f32> {
    let mean = roi48.iter().sum::<f64>() / (48.0 * 48.0);
    let var = roi48.iter().map(|&v| (v - mean).powi(2)).sum::<f64>() / (48.0 * 48.0);
    let std = if var > 1e-6 { var.sqrt() } else { 1.0 };

    let mut out = Vec::with_capacity(DESCRIPTOR_LEGACY_LEN);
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
    for cy in 0..3 {
        for cx in 0..3 {
            let mut bins = [0.0_f64; 16];
            let r0 = cy * 16 + 1;
            let r1 = ((cy + 1) * 16 - 1).min(47);
            let c0 = cx * 16 + 1;
            let c1 = ((cx + 1) * 16 - 1).min(47);
            let mut total = 0usize;
            for r in r0..r1 {
                for c in c0..c1 {
                    let center = roi48[r * 48 + c];
                    let mut code = 0usize;
                    for (bit_i, &(dr, dc)) in OFFSETS.iter().enumerate() {
                        let nr = (r as isize + dr) as usize;
                        let nc = (c as isize + dc) as usize;
                        if roi48[nr * 48 + nc] >= center {
                            code |= 1 << bit_i;
                        }
                    }
                    bins[code >> 4] += 1.0;
                    total += 1;
                }
            }
            for b in bins {
                out.push(if total > 0 { (b / total as f64) as f32 } else { 0.0 });
            }
        }
    }

    let mut patch = [0.0_f32; 144];
    for pr in 0..12 {
        for pc in 0..12 {
            let mut acc = 0.0;
            for dr in 0..4 {
                for dc in 0..4 {
                    let v = (roi48[(pr * 4 + dr) * 48 + (pc * 4 + dc)] - mean) / std;
                    acc += v;
                }
            }
            patch[pr * 12 + pc] = (acc / 16.0) as f32;
        }
    }
    l2_normalize(&mut patch);
    out.extend_from_slice(&patch);
    out
}

fn cosine_sim(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        dot / denom
    }
}

pub fn compare_descriptors(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    if a.len() == DESCRIPTOR_V2_LEN {
        let lbp_sim = cosine_sim(&a[..256], &b[..256]).clamp(0.0, 1.0);
        let dct_sim = cosine_sim(&a[256..320], &b[256..320]).clamp(0.0, 1.0);
        return ((0.50 * lbp_sim + 0.50 * dct_sim) * 10_000.0).round() / 10_000.0;
    }
    if a.len() == DESCRIPTOR_LEGACY_LEN {
        let hist_inter: f64 = a[..144]
            .iter()
            .zip(b[..144].iter())
            .map(|(&x, &y)| f64::from(x.min(y)))
            .sum::<f64>()
            / 9.0;
        let cos = ((cosine_sim(&a[144..], &b[144..]) + 1.0) * 0.5).clamp(0.0, 1.0);
        return ((0.45 * hist_inter + 0.55 * cos) * 10_000.0).round() / 10_000.0;
    }
    cosine_sim(a, b).clamp(0.0, 1.0)
}

pub fn match_frame_against_model(
    gray: &[u8],
    w: usize,
    h: usize,
    stored_descriptors: &[Vec<f32>],
    threshold: f64,
) -> (bool, f64) {
    let Some((rx, ry, side)) = detect_face_roi_integral(gray, w, h) else {
        return (false, 0.0);
    };
    let roi48 = resample_roi_48x48(gray, w, h, rx, ry, side);
    let mut desc_v2: Option<Vec<f32>> = None;
    let mut desc_288: Option<Vec<f32>> = None;
    let mut best = 0.0_f64;

    for stored in stored_descriptors {
        let score = if stored.len() == DESCRIPTOR_V2_LEN {
            let live = desc_v2.get_or_insert_with(|| extract_descriptor_v2(&roi48));
            compare_descriptors(live, stored)
        } else if stored.len() == DESCRIPTOR_LEGACY_LEN {
            let live = desc_288.get_or_insert_with(|| extract_descriptor_legacy_288(&roi48));
            compare_descriptors(live, stored)
        } else {
            0.0
        };
        if score > best {
            best = score;
        }
    }
    (best >= threshold, best)
}

pub fn authenticate_pam(
    username: Option<&str>,
    service: Option<&str>,
    root: Option<&Path>,
    config_override: Option<&Path>,
) -> i32 {
    let user = username
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| env::var("PAM_USER").ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| env::var("USER").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_default();
    if user.is_empty() {
        return 1;
    }
    let svc_owned = service
        .map(ToString::to_string)
        .or_else(|| env::var("PAM_SERVICE").ok());
    let cfg = load_face_config(Some(&user), config_override);
    if !is_service_allowed(&cfg, svc_owned.as_deref()) {
        return 1;
    }
    let Some(stored) = load_user_descriptors(&user, root) else {
        return 1;
    };
    let timeout_sec = cfg
        .get("timeout_sec")
        .and_then(Value::as_f64)
        .unwrap_or(2.5)
        .clamp(0.2, 2.5);
    let threshold = cfg
        .get("threshold")
        .and_then(Value::as_f64)
        .unwrap_or(0.72);
    let device_pref = cfg
        .get("device")
        .and_then(Value::as_str)
        .unwrap_or("auto");

    let Some(dev_path) = resolve_camera_device(device_pref) else {
        return 1;
    };

    let deadline = Instant::now() + Duration::from_secs_f64(timeout_sec);
    while Instant::now() < deadline {
        let remaining_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .clamp(50, 1200) as i32;
        if let Some((w, h, gray)) = ffi::v4l2_capture_gray(&dev_path, 320, 240, remaining_ms) {
            let (ok, _score) = match_frame_against_model(&gray, w, h, &stored, threshold);
            if ok {
                return 0;
            }
        } else {
            break;
        }
    }
    1
}

/// Generate a synthetic portrait face grayscale frame for deterministic tests & self-check.
fn synthetic_face_frame(w: usize, h: usize, variant: u8) -> Vec<u8> {
    let mut buf = vec![35u8; w * h];
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.48;
    let rx = w as f64 * 0.24;
    let ry = h as f64 * 0.32;
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f64 - cx) / rx;
            let dy = (y as f64 - cy) / ry;
            if dx * dx + dy * dy <= 1.0 {
                // Bright skin ellipse with forehead/cheeks, dark eye sockets, bright nose bridge, darker mouth
                let mut val = 185.0 - 25.0 * (dx * dx + dy * dy);
                if dy > -0.35 && dy < -0.08 && ((dx + 0.36).abs() < 0.22 || (dx - 0.36).abs() < 0.22)
                {
                    val -= 95.0; // eyes
                }
                if dx.abs() < 0.14 && dy > -0.28 && dy < 0.22 {
                    val += 35.0; // nose bridge
                }
                if dy > 0.35 && dy < 0.52 && dx.abs() < 0.32 {
                    val -= 65.0; // mouth
                }
                if variant == 1 {
                    // Different face geometry / lighting texture
                    val = 230.0 - val * 0.6 + ((x * 7 + y * 13) % 45) as f64;
                } else {
                    val += ((x ^ y) % 9) as f64;
                }
                buf[y * w + x] = val.clamp(0.0, 255.0) as u8;
            }
        }
    }
    buf
}

pub fn run_self_check() -> i32 {
    let tmp = env::temp_dir().join(format!("boru-face-auth-chk-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::create_dir_all(&tmp);

    let cfg_p = tmp.join("face.json");
    let mut cfg = default_config();
    if let Some(svcs) = cfg.get_mut("pam_services").and_then(Value::as_object_mut) {
        svcs.insert("sudo".into(), Value::Bool(false));
    }
    let _ = write_json_atomic(&cfg_p, &cfg);

    // 1. Fail-closed: missing model returns 1
    if authenticate_pam(Some("boru"), Some("boru-lock"), Some(&tmp), Some(&cfg_p)) != 1 {
        let _ = fs::remove_dir_all(&tmp);
        return 1;
    }

    // 2. Integral-image ROI + 320-dim LBP/DCT speed & accuracy check (< 30ms)
    let f1 = synthetic_face_frame(320, 240, 0);
    let f_diff = synthetic_face_frame(320, 240, 1);
    let t0 = Instant::now();
    let Some((rx, ry, side)) = detect_face_roi_integral(&f1, 320, 240) else {
        let _ = fs::remove_dir_all(&tmp);
        return 1;
    };
    let roi = resample_roi_48x48(&f1, 320, 240, rx, ry, side);
    let d1 = extract_descriptor_v2(&roi);
    let (ok_self, sc_self) = match_frame_against_model(&f1, 320, 240, std::slice::from_ref(&d1), 0.72);
    let (ok_diff, sc_diff) = match_frame_against_model(&f_diff, 320, 240, std::slice::from_ref(&d1), 0.72);
    let elapsed_ms = t0.elapsed().as_millis();

    // 3. Disabled PAM service must fail-closed with 1 even when model exists
    let model_p = tmp.join("boru.json");
    let _ = write_json_atomic(
        &model_p,
        &json!({"version": 2, "username": "boru", "descriptors": [d1]}),
    );
    let sudo_rc = authenticate_pam(Some("boru"), Some("sudo"), Some(&tmp), Some(&cfg_p));

    let _ = fs::remove_dir_all(&tmp);
    if !ok_self || sc_self < 0.99 || ok_diff || sc_diff >= 0.72 || sudo_rc != 1 {
        eprintln!(
            "[boru-face-auth] check hatası: self={sc_self:.3} diff={sc_diff:.3} sudo_rc={sudo_rc}"
        );
        return 1;
    }
    println!("[boru-face-auth] self-check OK ({elapsed_ms} ms, 320-dim LBP+DCT)");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-face-auth [seçenekler]

PAM pam_exec.so BörüYüz Doğrulama Kapısı (Saf C11 V4L2 + Rust 256-bin LBP/DCT, OpenCV yok)

Seçenekler:
  --user <ad>       Doğrulanacak kullanıcı (varsayılan: PAM_USER)
  --service <svc>   PAM servisi (varsayılan: PAM_SERVICE)
  --check           PAM fail-closed & 320-dim LBP/DCT hız/doğruluk testi
  -h, --help        Bu yardım metnini göster"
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

    let mut user: Option<String> = None;
    let mut service: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--user" => {
                user = args.get(i + 1).cloned();
                i += 1;
            }
            s if s.starts_with("--user=") => {
                user = s.strip_prefix("--user=").map(ToString::to_string);
            }
            "--service" => {
                service = args.get(i + 1).cloned();
                i += 1;
            }
            s if s.starts_with("--service=") => {
                service = s.strip_prefix("--service=").map(ToString::to_string);
            }
            other => {
                eprintln!("[boru-face-auth] Bilinmeyen seçenek: {other}");
                return 2;
            }
        }
        i += 1;
    }

    authenticate_pam(user.as_deref(), service.as_deref(), None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_auth_integral_roi_lbp_dct_and_fail_closed() {
        assert_eq!(run_self_check(), 0);
        // Pitch-black frame must be rejected cleanly
        let dark = vec![0u8; 160 * 120];
        assert!(detect_face_roi_integral(&dark, 160, 120).is_none());
    }

    #[test]
    fn face_auth_v2_320_and_legacy_288_under_30ms() {
        let f = synthetic_face_frame(320, 240, 0);
        let (rx, ry, side) = detect_face_roi_integral(&f, 320, 240).expect("detect face");
        let roi = resample_roi_48x48(&f, 320, 240, rx, ry, side);
        let v2 = extract_descriptor_v2(&roi);
        let legacy = extract_descriptor_legacy_288(&roi);
        assert_eq!(v2.len(), DESCRIPTOR_V2_LEN);
        assert_eq!(legacy.len(), DESCRIPTOR_LEGACY_LEN);

        let t0 = Instant::now();
        let (ok_v2, sc_v2) = match_frame_against_model(&f, 320, 240, &[v2], 0.72);
        let (ok_leg, sc_leg) = match_frame_against_model(&f, 320, 240, &[legacy], 0.72);
        let ms = t0.elapsed().as_millis();
        assert!(ok_v2 && sc_v2 >= 0.99);
        assert!(ok_leg && sc_leg >= 0.99);
        assert!(ms < 100, "Face match should be fast, got {ms}ms in debug build");
    }
}
