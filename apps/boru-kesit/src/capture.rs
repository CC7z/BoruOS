//! Multi-protocol Wayfire/Wayland screenshot capture, PPM magnifier patch parsing,
//! collision-free saving (PNG/JPEG/WebP), and wl-copy clipboard integration.

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use boru_ui_rs::copy_text_to_clipboard;
use chrono::Local;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

use crate::config::{ColorSample, OutputFormat};
use crate::wayfire_ipc::{
    get_wayfire_focused_view, has_cli_tool, list_wayfire_outputs, list_wayfire_views,
    portal_pick_color, portal_screenshot,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    Area,
    Full,
    Window,
    Monitor(Option<String>),
}

#[derive(Clone, Debug)]
pub struct ColorPickResult {
    pub sample: ColorSample,
    pub patch: Option<RgbaImage>,
}

/// Generate a collision-free screenshot file path with millisecond timestamp + counter suffix.
pub fn unique_screenshot_path(dir: &Path, fmt: OutputFormat) -> PathBuf {
    let ext = fmt.extension();
    let stamp = Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let first = dir.join(format!("kesit-{stamp}.{ext}"));
    if !first.exists() {
        return first;
    }
    let mut n = 2u32;
    loop {
        let cand = dir.join(format!("kesit-{stamp}-{n}.{ext}"));
        if !cand.exists() {
            return cand;
        }
        n += 1;
    }
}

/// Parse binary P6 or ASCII P3 PPM bytes (with `#` comments) into an `RgbaImage`.
pub fn parse_ppm_image(raw: &[u8]) -> Result<RgbaImage, String> {
    if raw.len() < 7 {
        return Err("Geçersiz PPM verisi (çok kısa).".into());
    }
    let is_p6 = raw.starts_with(b"P6");
    let is_p3 = raw.starts_with(b"P3");
    if !is_p6 && !is_p3 {
        return Err("Desteklenmeyen PPM başlığı.".into());
    }

    let mut idx = 2usize;
    let n = raw.len();
    let mut tokens: Vec<String> = Vec::with_capacity(3);
    while tokens.len() < 3 && idx < n {
        while idx < n && matches!(raw[idx], b' ' | b'\t' | b'\r' | b'\n') {
            idx += 1;
        }
        if idx < n && raw[idx] == b'#' {
            while idx < n && raw[idx] != b'\n' {
                idx += 1;
            }
            continue;
        }
        let start = idx;
        while idx < n && !matches!(raw[idx], b' ' | b'\t' | b'\r' | b'\n' | b'#') {
            idx += 1;
        }
        if idx > start {
            tokens.push(String::from_utf8_lossy(&raw[start..idx]).into_owned());
        }
    }
    if tokens.len() < 3 {
        return Err("PPM başlık alanları eksik.".into());
    }
    let width: u32 = tokens[0]
        .parse()
        .map_err(|_| "PPM genişlik hatası.".to_string())?;
    let height: u32 = tokens[1]
        .parse()
        .map_err(|_| "PPM yükseklik hatası.".to_string())?;
    let maxval: u32 = tokens[2]
        .parse()
        .map_err(|_| "PPM maxval hatası.".to_string())?;
    if width == 0 || height == 0 || maxval == 0 || maxval > 255 {
        return Err("Geçersiz PPM boyut veya maxval değeri.".into());
    }

    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "PPM boyut taşması.".to_string())?;
    let mut img = RgbaImage::new(width, height);

    if is_p6 {
        if idx < n && matches!(raw[idx], b' ' | b'\t' | b'\r' | b'\n') {
            idx += 1;
        }
        let need = pixel_count * 3;
        if idx + need > n {
            return Err("PPM P6 piksel verisi eksik.".into());
        }
        for i in 0..pixel_count {
            let r = scale_chan(raw[idx + i * 3], maxval);
            let g = scale_chan(raw[idx + i * 3 + 1], maxval);
            let b = scale_chan(raw[idx + i * 3 + 2], maxval);
            let x = (i as u32) % width;
            let y = (i as u32) / width;
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    } else {
        let mut vals: Vec<u8> = Vec::with_capacity(pixel_count * 3);
        let rest = String::from_utf8_lossy(&raw[idx..]);
        for line in rest.lines() {
            let clean = match line.find('#') {
                Some(pos) => &line[..pos],
                None => line,
            };
            for tok in clean.split_whitespace() {
                if let Ok(v) = tok.parse::<u32>() {
                    vals.push(scale_chan(v.min(255) as u8, maxval));
                }
            }
        }
        if vals.len() < pixel_count * 3 {
            return Err("PPM P3 piksel verisi eksik.".into());
        }
        for i in 0..pixel_count {
            let x = (i as u32) % width;
            let y = (i as u32) / width;
            img.put_pixel(
                x,
                y,
                Rgba([vals[i * 3], vals[i * 3 + 1], vals[i * 3 + 2], 255]),
            );
        }
    }

    Ok(img)
}

fn scale_chan(v: u8, maxval: u32) -> u8 {
    if maxval == 255 {
        v
    } else {
        (((v as u32) * 255) / maxval).min(255) as u8
    }
}

pub fn parse_ppm_pixel(raw: &[u8]) -> Result<(u8, u8, u8), String> {
    let img = parse_ppm_image(raw)?;
    let p = img.get_pixel(img.width() / 2, img.height() / 2);
    Ok((p[0], p[1], p[2]))
}

fn run_slurp(args: &[&str], stdin_data: Option<&str>) -> Result<String, String> {
    let mut cmd = Command::new("slurp");
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("slurp başlatılamadı: {e}"))?;
    if let Some(text) = stdin_data {
        if let Some(mut sin) = child.stdin.take() {
            let _ = sin.write_all(text.as_bytes());
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("slurp beklenemedi: {e}"))?;
    if !out.status.success() {
        return Err("Seçim iptal edildi.".into());
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        Err("Seçim iptal edildi.".into())
    } else {
        Ok(s)
    }
}

fn run_grim_png(args: &[&str]) -> Result<RgbaImage, String> {
    let out = Command::new("grim")
        .args(args)
        .args(["-t", "png", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("grim başlatılamadı: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "grim ekran görüntüsü alamadı.".into()
        } else {
            err
        });
    }
    let dyn_img = image::load_from_memory_with_format(&out.stdout, ImageFormat::Png)
        .map_err(|e| format!("PNG çözümlenemedi: {e}"))?;
    Ok(dyn_img.to_rgba8())
}

fn load_portal_image(interactive: bool) -> Result<RgbaImage, String> {
    let tmp_path = portal_screenshot(interactive)?;
    let bytes = fs::read(&tmp_path).map_err(|e| format!("Portal görüntüsü okunamadı: {e}"))?;
    let _ = fs::remove_file(&tmp_path);
    let dyn_img =
        image::load_from_memory(&bytes).map_err(|e| format!("Portal görseli çözümlenemedi: {e}"))?;
    Ok(dyn_img.to_rgba8())
}

pub fn capture_screenshot(
    mode: CaptureMode,
    dir: &Path,
    fmt: OutputFormat,
    quality: u8,
    copy_clip: bool,
) -> Result<(PathBuf, RgbaImage), String> {
    let img = match mode {
        CaptureMode::Area => {
            if has_cli_tool("grim") && has_cli_tool("slurp") {
                let geom = run_slurp(
                    &["-b", "#2B303344", "-c", "#FAF4ECFF", "-s", "#E5D5C322", "-w", "1"],
                    None,
                )?;
                run_grim_png(&["-g", &geom])?
            } else {
                load_portal_image(true)?
            }
        }
        CaptureMode::Full => {
            if has_cli_tool("grim") {
                run_grim_png(&[])?
            } else {
                load_portal_image(false)?
            }
        }
        CaptureMode::Window => capture_window_wayfire()?,
        CaptureMode::Monitor(name_opt) => capture_monitor_wayfire(name_opt.as_deref())?,
    };

    fs::create_dir_all(dir).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    let out_path = unique_screenshot_path(dir, fmt);
    save_rgba_image(&img, &out_path, fmt, quality)?;
    if copy_clip {
        let _ = copy_image_to_clipboard(&img);
    }
    Ok((out_path, img))
}

fn capture_window_wayfire() -> Result<RgbaImage, String> {
    if has_cli_tool("grim") {
        if let Ok(views) = list_wayfire_views() {
            if !views.is_empty() && has_cli_tool("slurp") {
                let rects: Vec<String> = views.iter().map(|v| v.slurp_rect()).collect();
                let geom = run_slurp(
                    &["-r", "-b", "#2B303344", "-c", "#FAF4ECFF", "-s", "#E5D5C322", "-w", "1"],
                    Some(&format!("{}\n", rects.join("\n"))),
                )?;
                return run_grim_png(&["-g", &geom]);
            }
            if let Ok(Some(focused)) = get_wayfire_focused_view() {
                return run_grim_png(&["-g", &focused.slurp_rect()]);
            }
        }
        // Fallback when WAYFIRE_SOCKET is not active: XDG Portal interactive -> slurp
        if let Ok(img) = load_portal_image(true) {
            return Ok(img);
        }
        if has_cli_tool("slurp") {
            let geom = run_slurp(
                &["-b", "#2B303344", "-c", "#FAF4ECFF", "-s", "#E5D5C322", "-w", "1"],
                None,
            )?;
            return run_grim_png(&["-g", &geom]);
        }
    }
    load_portal_image(true)
}

fn capture_monitor_wayfire(explicit: Option<&str>) -> Result<RgbaImage, String> {
    if has_cli_tool("grim") {
        if let Some(name) = explicit.filter(|s| !s.trim().is_empty()) {
            return run_grim_png(&["-o", name]);
        }
        if let Ok(outputs) = list_wayfire_outputs() {
            if outputs.len() == 1 {
                return run_grim_png(&["-g", &outputs[0].slurp_rect()]);
            }
            if outputs.len() > 1 && has_cli_tool("slurp") {
                let rects: Vec<String> = outputs.iter().map(|o| o.slurp_rect()).collect();
                let geom = run_slurp(
                    &["-r", "-b", "#2B303344", "-c", "#FAF4ECFF"],
                    Some(&format!("{}\n", rects.join("\n"))),
                )?;
                return run_grim_png(&["-g", &geom]);
            }
        }
        if has_cli_tool("slurp") {
            if let Ok(out_name) = run_slurp(&["-o", "-b", "#2B303344", "-c", "#FAF4ECFF"], None) {
                return run_grim_png(&["-o", &out_name]);
            }
        }
        return run_grim_png(&[]);
    }
    load_portal_image(true)
}

pub fn pick_screen_color() -> Result<ColorPickResult, String> {
    if has_cli_tool("slurp") && has_cli_tool("grim") {
        let pt_raw = run_slurp(&["-p", "-b", "#00000000"], None)?;
        let pt_tok = pt_raw.split_whitespace().next().unwrap_or("");
        if let Some((xs, ys)) = pt_tok.split_once(',') {
            if let (Ok(x), Ok(y)) = (xs.parse::<i32>(), ys.parse::<i32>()) {
                // Capture 15x15 magnifier patch centered on (x, y)
                let px = (x - 7).max(0);
                let py = (y - 7).max(0);
                let patch_out = Command::new("grim")
                    .args(["-g", &format!("{px},{py} 15x15"), "-t", "ppm", "-"])
                    .stdin(Stdio::null())
                    .output();
                if let Ok(out) = patch_out {
                    if out.status.success() {
                        if let Ok(patch) = parse_ppm_image(&out.stdout) {
                            let cx = (x - px).clamp(0, (patch.width() as i32) - 1) as u32;
                            let cy = (y - py).clamp(0, (patch.height() as i32) - 1) as u32;
                            let p = patch.get_pixel(cx, cy);
                            let sample = ColorSample::from_rgb(p[0], p[1], p[2]);
                            let _ = copy_text_to_clipboard(&sample.hex);
                            return Ok(ColorPickResult {
                                sample,
                                patch: Some(patch),
                            });
                        }
                    }
                }
                // Edge fallback: 1x1 pixel
                let one_out = Command::new("grim")
                    .args(["-g", &format!("{x},{y} 1x1"), "-t", "ppm", "-"])
                    .stdin(Stdio::null())
                    .output()
                    .map_err(|e| format!("grim piksel okuyamadı: {e}"))?;
                if one_out.status.success() {
                    let (r, g, b) = parse_ppm_pixel(&one_out.stdout)?;
                    let sample = ColorSample::from_rgb(r, g, b);
                    let _ = copy_text_to_clipboard(&sample.hex);
                    return Ok(ColorPickResult {
                        sample,
                        patch: None,
                    });
                }
            }
        }
    }

    let (r, g, b) = portal_pick_color()?;
    let sample = ColorSample::from_rgb(r, g, b);
    let _ = copy_text_to_clipboard(&sample.hex);
    Ok(ColorPickResult {
        sample,
        patch: None,
    })
}

pub fn save_rgba_image(
    img: &RgbaImage,
    path: &Path,
    fmt: OutputFormat,
    quality: u8,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Dizin oluşturulamadı: {e}"))?;
    }
    match fmt {
        OutputFormat::Png => {
            img.save_with_format(path, ImageFormat::Png)
                .map_err(|e| format!("PNG kaydedilemedi: {e}"))?;
        }
        OutputFormat::Jpeg => {
            let (w, h) = img.dimensions();
            let mut rgb = RgbImage::new(w, h);
            for (x, y, px) in img.enumerate_pixels() {
                let a = px[3] as f32 / 255.0;
                // Alpha flatten onto matte Kum Beji #FAF4EC
                let r = (px[0] as f32 * a + 250.0 * (1.0 - a)).round() as u8;
                let g = (px[1] as f32 * a + 244.0 * (1.0 - a)).round() as u8;
                let b = (px[2] as f32 * a + 236.0 * (1.0 - a)).round() as u8;
                rgb.put_pixel(x, y, Rgb([r, g, b]));
            }
            let file = fs::File::create(path).map_err(|e| format!("Dosya açılamadı: {e}"))?;
            let mut enc = JpegEncoder::new_with_quality(file, quality.clamp(50, 100));
            enc.encode_image(&rgb)
                .map_err(|e| format!("JPEG kaydedilemedi: {e}"))?;
        }
        OutputFormat::Webp => {
            img.save_with_format(path, ImageFormat::WebP)
                .map_err(|e| format!("WebP kaydedilemedi: {e}"))?;
        }
    }
    Ok(())
}

pub fn encode_png_bytes(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, ImageFormat::Png)
        .map_err(|e| format!("PNG kodlanamadı: {e}"))?;
    Ok(cursor.into_inner())
}

pub fn copy_image_to_clipboard(img: &RgbaImage) -> bool {
    let Ok(bytes) = encode_png_bytes(img) else {
        return false;
    };
    let Ok(mut child) = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&bytes);
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

pub fn list_recent_screenshots(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let mt = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        items.push((mt, p));
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.0));
    items.into_iter().map(|(_, p)| p).collect()
}
