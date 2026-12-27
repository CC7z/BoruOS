//! Universal photo decoder (native, Apple HEIC/ProRAW/ICNS, AVIF, JXL, camera RAW two-stage,
//! animated GIF/WebP), non-destructive transforms, atomic saves, thumbnails, and video fallback.

use std::fs;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPDecoder;
use image::{imageops, AnimationDecoder, DynamicImage, ImageFormat, RgbaImage};

use crate::formats::{
    cache_root_dir, codec_capabilities, ext_lower, file_cache_key, is_heif_ext, is_raw_ext,
    MediaItem,
};
use crate::metadata::{extract_embedded_raw_jpeg, has_animated_webp, read_metadata_path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageTransform {
    pub rotation_deg: i32,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl ImageTransform {
    pub fn rotate_cw(&mut self) {
        self.rotation_deg = (self.rotation_deg + 90).rem_euclid(360);
    }

    pub fn rotate_ccw(&mut self) {
        self.rotation_deg = (self.rotation_deg - 90).rem_euclid(360);
    }

    pub fn toggle_flip_h(&mut self) {
        self.flip_h = !self.flip_h;
    }

    pub fn toggle_flip_v(&mut self) {
        self.flip_v = !self.flip_v;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_identity(self) -> bool {
        self.rotation_deg.rem_euclid(360) == 0 && !self.flip_h && !self.flip_v
    }

    pub fn apply(self, img: &DynamicImage) -> DynamicImage {
        let mut out = match self.rotation_deg.rem_euclid(360) {
            90 => img.rotate90(),
            180 => img.rotate180(),
            270 => img.rotate270(),
            _ => img.clone(),
        };
        if self.flip_h {
            out = out.fliph();
        }
        if self.flip_v {
            out = out.flipv();
        }
        out
    }
}

#[derive(Clone)]
pub struct DecodedImage {
    pub image: DynamicImage,
    pub is_preview: bool,
    pub source_label: String,
    pub frames: Option<Vec<(RgbaImage, u32)>>,
}

fn ensure_subdir(name: &str) -> PathBuf {
    let dir = cache_root_dir().join(name);
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn decode_fast_preview(path: &Path) -> Option<DecodedImage> {
    let ext = ext_lower(path);
    if is_raw_ext(&ext) {
        if let Some(bytes) = extract_embedded_raw_jpeg(path) {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let oriented = apply_exif_orientation(path, img);
                return Some(DecodedImage {
                    image: oriented,
                    is_preview: true,
                    source_label: "RAW Önizleme".into(),
                    frames: None,
                });
            }
        }
        if let Some(raw_bin) = codec_capabilities().raw_dec_bin {
            let cache_dir = ensure_subdir("decode");
            let key = file_cache_key(path, "raw-thumb");
            let out_jpg = cache_dir.join(format!("{key}.thumb.jpg"));
            if !out_jpg.is_file() {
                let status = Command::new(raw_bin)
                    .args(["-e", "-Z", &out_jpg.display().to_string(), &path.display().to_string()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = status;
            }
            if out_jpg.is_file() {
                if let Ok(img) = image::open(&out_jpg) {
                    return Some(DecodedImage {
                        image: img,
                        is_preview: true,
                        source_label: "RAW Önizleme".into(),
                        frames: None,
                    });
                }
            }
        }
    }
    None
}

pub fn decode_image_full(path: &Path) -> Result<DecodedImage, String> {
    let ext = ext_lower(path);
    if ext == "icns" {
        return decode_icns(path);
    }
    if ext == "svg" || ext == "svgz" {
        return decode_svg(path);
    }
    if ext == "gif" {
        return decode_animated_gif(path);
    }
    if ext == "webp" && has_animated_webp(path) {
        if let Ok(anim) = decode_animated_webp(path) {
            return Ok(anim);
        }
    }
    if is_heif_ext(&ext) {
        return decode_heif(path);
    }
    if ext == "avif" {
        return decode_avif(path);
    }
    if ext == "jxl" {
        return decode_jxl(path);
    }
    if is_raw_ext(&ext) {
        return decode_raw_full(path);
    }

    // Standard formats via pure-Rust `image` crate (PNG, JPEG, WebP, BMP, ICO, TIFF, TGA, QOI, PNM, HDR, EXR)
    match image::open(path) {
        Ok(img) => {
            let oriented = if matches!(ext.as_str(), "jpg" | "jpeg" | "tif" | "tiff") {
                apply_exif_orientation(path, img)
            } else {
                img
            };
            Ok(DecodedImage {
                image: oriented,
                is_preview: false,
                source_label: "Yerel".into(),
                frames: None,
            })
        }
        Err(first_err) => {
            // Fallback to ffmpeg if exotic variant (e.g. CMYK JPEG, APNG, multi-page TIFF)
            if let Ok(png) = decode_via_ffmpeg(path, "fallback") {
                if let Ok(img) = image::open(&png) {
                    return Ok(DecodedImage {
                        image: img,
                        is_preview: false,
                        source_label: "FFmpeg".into(),
                        frames: None,
                    });
                }
            }
            Err(format!("Görsel çözümlenemedi ({}): {first_err}", ext.to_ascii_uppercase()))
        }
    }
}

fn apply_exif_orientation(path: &Path, img: DynamicImage) -> DynamicImage {
    let meta = read_metadata_path(path, None, false);
    match meta.orientation.unwrap_or(1) {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

fn decode_icns(path: &Path) -> Result<DecodedImage, String> {
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    if raw.len() >= 8 && &raw[..4] == b"icns" {
        let mut best: Option<(u32, &[u8])> = None;
        let mut pos = 8usize;
        while pos + 8 <= raw.len() {
            let typ = &raw[pos..pos + 4];
            let len = u32::from_be_bytes([raw[pos + 4], raw[pos + 5], raw[pos + 6], raw[pos + 7]])
                as usize;
            if len < 8 || pos + len > raw.len() {
                break;
            }
            let payload = &raw[pos + 8..pos + len];
            let score = match typ {
                b"ic10" => 1024,
                b"ic09" | b"ic14" => 512,
                b"ic08" | b"ic13" => 256,
                b"ic07" => 128,
                b"ic12" | b"icp6" => 64,
                b"ic11" | b"icp5" => 32,
                b"icp4" => 16,
                _ => 0,
            };
            let is_img = payload.starts_with(b"\x89PNG\r\n\x1a\n") || payload.starts_with(b"\xff\xd8");
            if is_img && score >= best.map(|(s, _)| s).unwrap_or(0) {
                best = Some((score, payload));
            }
            pos += len;
        }
        if let Some((_, bytes)) = best {
            if let Ok(img) = image::load_from_memory(bytes) {
                return Ok(DecodedImage {
                    image: img,
                    is_preview: false,
                    source_label: "Apple ICNS".into(),
                    frames: None,
                });
            }
        }
    }
    let png = decode_via_ffmpeg(path, "icns")?;
    let img = image::open(&png).map_err(|e| e.to_string())?;
    Ok(DecodedImage {
        image: img,
        is_preview: false,
        source_label: "FFmpeg".into(),
        frames: None,
    })
}

fn decode_svg(path: &Path) -> Result<DecodedImage, String> {
    let cache = ensure_subdir("decode").join(format!("{}.png", file_cache_key(path, "svg-2048")));
    if !cache.is_file() {
        let status = Command::new("rsvg-convert")
            .args([
                "-w",
                "2048",
                "--keep-aspect-ratio",
                &path.display().to_string(),
                "-o",
                &cache.display().to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("SVG dönüştürücü bulunamadı: {e}"))?;
        if !status.success() || !cache.is_file() {
            return Err("SVG rsvg-convert ile işlenemedi".into());
        }
    }
    let img = image::open(&cache).map_err(|e| e.to_string())?;
    Ok(DecodedImage {
        image: img,
        is_preview: false,
        source_label: "SVG".into(),
        frames: None,
    })
}

fn cap_frame(img: DynamicImage, max_dim: u32) -> RgbaImage {
    if img.width() > max_dim || img.height() > max_dim {
        img.resize(max_dim, max_dim, imageops::FilterType::Triangle).to_rgba8()
    } else {
        img.to_rgba8()
    }
}

fn decode_animated_gif(path: &Path) -> Result<DecodedImage, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let dec = GifDecoder::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    let mut frames_out = Vec::new();
    for frame_res in dec.into_frames().take(180) {
        let frame = frame_res.map_err(|e| e.to_string())?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = num.checked_div(den).map_or(80, |v| v.max(20));
        let rgba = cap_frame(DynamicImage::ImageRgba8(frame.into_buffer()), 1080);
        frames_out.push((rgba, ms));
    }
    if frames_out.is_empty() {
        let img = image::open(path).map_err(|e| e.to_string())?;
        return Ok(DecodedImage {
            image: img,
            is_preview: false,
            source_label: "GIF".into(),
            frames: None,
        });
    }
    let first = DynamicImage::ImageRgba8(frames_out[0].0.clone());
    let frames = if frames_out.len() > 1 {
        Some(frames_out)
    } else {
        None
    };
    Ok(DecodedImage {
        image: first,
        is_preview: false,
        source_label: "GIF".into(),
        frames,
    })
}

fn decode_animated_webp(path: &Path) -> Result<DecodedImage, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let dec = WebPDecoder::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    let mut frames_out = Vec::new();
    for frame_res in dec.into_frames().take(180) {
        let frame = frame_res.map_err(|e| e.to_string())?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = num.checked_div(den).map_or(80, |v| v.max(20));
        let rgba = cap_frame(DynamicImage::ImageRgba8(frame.into_buffer()), 1080);
        frames_out.push((rgba, ms));
    }
    if frames_out.is_empty() {
        return Err("WebP karesi bulunamadı".into());
    }
    let first = DynamicImage::ImageRgba8(frames_out[0].0.clone());
    let frames = if frames_out.len() > 1 {
        Some(frames_out)
    } else {
        None
    };
    Ok(DecodedImage {
        image: first,
        is_preview: false,
        source_label: "WebP Anim".into(),
        frames,
    })
}

fn decode_heif(path: &Path) -> Result<DecodedImage, String> {
    let cache = ensure_subdir("decode").join(format!("{}.png", file_cache_key(path, "heif")));
    if cache.is_file() {
        if let Ok(img) = image::open(&cache) {
            return Ok(DecodedImage {
                image: img,
                is_preview: false,
                source_label: "Apple HEIF".into(),
                frames: None,
            });
        }
    }
    let caps = codec_capabilities();
    if let Some(bin) = caps.heif_dec_bin {
        let status = Command::new(bin)
            .args([&path.display().to_string(), &cache.display().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.map(|s| s.success()).unwrap_or(false) && cache.is_file() {
            let img = image::open(&cache).map_err(|e| e.to_string())?;
            return Ok(DecodedImage {
                image: img,
                is_preview: false,
                source_label: "libheif".into(),
                frames: None,
            });
        }
    }
    if caps.has_ffmpeg {
        let png = decode_via_ffmpeg(path, "heif")?;
        let img = image::open(&png).map_err(|e| e.to_string())?;
        return Ok(DecodedImage {
            image: img,
            is_preview: false,
            source_label: "FFmpeg".into(),
            frames: None,
        });
    }
    Err("HEIC/HEIF çözmek için libheif (heif-dec) veya ffmpeg gerekli.".into())
}

fn decode_avif(path: &Path) -> Result<DecodedImage, String> {
    let cache = ensure_subdir("decode").join(format!("{}.png", file_cache_key(path, "avif")));
    if cache.is_file() {
        if let Ok(img) = image::open(&cache) {
            return Ok(DecodedImage {
                image: img,
                is_preview: false,
                source_label: "AVIF".into(),
                frames: None,
            });
        }
    }
    let caps = codec_capabilities();
    if Command::new("avifdec")
        .args([&path.display().to_string(), &cache.display().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        && cache.is_file()
    {
        let img = image::open(&cache).map_err(|e| e.to_string())?;
        return Ok(DecodedImage {
            image: img,
            is_preview: false,
            source_label: "libavif".into(),
            frames: None,
        });
    }
    if let Some(bin) = caps.heif_dec_bin {
        if Command::new(bin)
            .args([&path.display().to_string(), &cache.display().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && cache.is_file()
        {
            let img = image::open(&cache).map_err(|e| e.to_string())?;
            return Ok(DecodedImage {
                image: img,
                is_preview: false,
                source_label: "libheif".into(),
                frames: None,
            });
        }
    }
    if caps.has_ffmpeg {
        let png = decode_via_ffmpeg(path, "avif")?;
        let img = image::open(&png).map_err(|e| e.to_string())?;
        return Ok(DecodedImage {
            image: img,
            is_preview: false,
            source_label: "FFmpeg".into(),
            frames: None,
        });
    }
    Err("AVIF çözmek için libavif (avifdec), libheif veya ffmpeg gerekli.".into())
}

fn decode_jxl(path: &Path) -> Result<DecodedImage, String> {
    let cache = ensure_subdir("decode").join(format!("{}.png", file_cache_key(path, "jxl")));
    if cache.is_file() {
        if let Ok(img) = image::open(&cache) {
            return Ok(DecodedImage {
                image: img,
                is_preview: false,
                source_label: "libjxl".into(),
                frames: None,
            });
        }
    }
    if Command::new("djxl")
        .args([&path.display().to_string(), &cache.display().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        && cache.is_file()
    {
        let img = image::open(&cache).map_err(|e| e.to_string())?;
        return Ok(DecodedImage {
            image: img,
            is_preview: false,
            source_label: "libjxl".into(),
            frames: None,
        });
    }
    let png = decode_via_ffmpeg(path, "jxl")
        .map_err(|_| "JXL çözmek için libjxl (djxl) veya ffmpeg gerekli.".to_string())?;
    let img = image::open(&png).map_err(|e| e.to_string())?;
    Ok(DecodedImage {
        image: img,
        is_preview: false,
        source_label: "FFmpeg".into(),
        frames: None,
    })
}

fn decode_raw_full(path: &Path) -> Result<DecodedImage, String> {
    let cache_dir = ensure_subdir("decode");
    let key = file_cache_key(path, "raw-full");
    let tiff_cache = cache_dir.join(format!("{key}.tiff"));
    if tiff_cache.is_file() {
        if let Ok(img) = image::open(&tiff_cache) {
            return Ok(DecodedImage {
                image: img,
                is_preview: false,
                source_label: "Tam RAW".into(),
                frames: None,
            });
        }
    }

    let caps = codec_capabilities();
    if let Some(bin) = caps.raw_dec_bin {
        let ok = if bin == "dcraw_emu" {
            Command::new(bin)
                .args([
                    "-w",
                    "-T",
                    "-o",
                    "1",
                    "-Z",
                    &tiff_cache.display().to_string(),
                    &path.display().to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        } else {
            let out_bytes = Command::new(bin)
                .args(["-w", "-T", "-c", &path.display().to_string()])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output();
            if let Ok(o) = out_bytes {
                if o.status.success() && !o.stdout.is_empty() {
                    fs::write(&tiff_cache, &o.stdout).is_ok()
                } else {
                    false
                }
            } else {
                false
            }
        };
        if ok && tiff_cache.is_file() {
            if let Ok(img) = image::open(&tiff_cache) {
                return Ok(DecodedImage {
                    image: img,
                    is_preview: false,
                    source_label: "Tam RAW".into(),
                    frames: None,
                });
            }
        }
    }

    if caps.has_ffmpeg {
        let png = decode_via_ffmpeg(path, "raw-ff")?;
        if let Ok(img) = image::open(&png) {
            return Ok(DecodedImage {
                image: img,
                is_preview: false,
                source_label: "FFmpeg RAW".into(),
                frames: None,
            });
        }
    }

    if let Some(prev) = decode_fast_preview(path) {
        return Ok(prev);
    }
    Err("RAW / ProRAW çözmek için libraw (dcraw_emu) veya ffmpeg gerekli.".into())
}

fn decode_via_ffmpeg(path: &Path, tag: &str) -> Result<PathBuf, String> {
    let cache = ensure_subdir("decode").join(format!("{}.png", file_cache_key(path, tag)));
    if cache.is_file() {
        return Ok(cache);
    }
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-i",
            &path.display().to_string(),
            "-frames:v",
            "1",
            &cache.display().to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("ffmpeg bulunamadı: {e}"))?;
    if status.success() && cache.is_file() {
        Ok(cache)
    } else {
        Err("ffmpeg ile tek kare çözülemedi".into())
    }
}

pub fn generate_thumbnail(item: &MediaItem) -> Option<PathBuf> {
    let thumb = ensure_subdir("thumbs").join(format!("{}.png", file_cache_key(&item.path, "t144")));
    if thumb.is_file() {
        return Some(thumb);
    }
    if item.kind.is_video() {
        for ts in ["00:00:01", "00:00:00"] {
            let status = Command::new("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-ss",
                    ts,
                    "-i",
                    &item.path.display().to_string(),
                    "-frames:v",
                    "1",
                    "-vf",
                    "scale=144:-1:force_original_aspect_ratio=decrease",
                    &thumb.display().to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.map(|s| s.success()).unwrap_or(false) && thumb.is_file() {
                return Some(thumb);
            }
        }
        return None;
    }

    let decoded = decode_fast_preview(&item.path).or_else(|| decode_image_full(&item.path).ok())?;
    let small = decoded.image.thumbnail(144, 108);
    small.save_with_format(&thumb, ImageFormat::Png).ok()?;
    Some(thumb)
}

/// Atomically writes a transformed image to `dest` (writes a sibling temp file, then renames).
pub fn save_transformed_image(
    img: &DynamicImage,
    transform: ImageTransform,
    dest: &Path,
    quality: u8,
) -> Result<(), String> {
    let transformed = transform.apply(img);
    let ext = ext_lower(dest);
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let stem = dest.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
    let tmp = parent.join(format!(".{stem}.boru-tmp-{}.{}", std::process::id(), if ext.is_empty() { "png" } else { &ext }));

    let write_res: Result<(), String> = match ext.as_str() {
        "jpg" | "jpeg" => {
            let f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
            let mut enc = JpegEncoder::new_with_quality(BufWriter::new(f), quality.clamp(1, 100));
            let rgb = transformed.to_rgb8();
            enc.encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| e.to_string())
        }
        "png" => transformed
            .save_with_format(&tmp, ImageFormat::Png)
            .map_err(|e| e.to_string()),
        "webp" => transformed
            .save_with_format(&tmp, ImageFormat::WebP)
            .map_err(|e| e.to_string()),
        "tif" | "tiff" => transformed
            .save_with_format(&tmp, ImageFormat::Tiff)
            .map_err(|e| e.to_string()),
        "bmp" => transformed
            .save_with_format(&tmp, ImageFormat::Bmp)
            .map_err(|e| e.to_string()),
        "tga" => transformed
            .save_with_format(&tmp, ImageFormat::Tga)
            .map_err(|e| e.to_string()),
        "qoi" => transformed
            .save_with_format(&tmp, ImageFormat::Qoi)
            .map_err(|e| e.to_string()),
        "heic" | "heif" => {
            let tmp_png = parent.join(format!(".{stem}.boru-src-{}.png", std::process::id()));
            transformed
                .save_with_format(&tmp_png, ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            let ok = Command::new("heif-enc")
                .args([
                    "-q",
                    &quality.clamp(1, 100).to_string(),
                    &tmp_png.display().to_string(),
                    "-o",
                    &tmp.display().to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            let _ = fs::remove_file(&tmp_png);
            if ok && tmp.is_file() {
                Ok(())
            } else {
                Err("HEIC kaydetmek için heif-enc gerekli.".into())
            }
        }
        "avif" => {
            let tmp_png = parent.join(format!(".{stem}.boru-src-{}.png", std::process::id()));
            transformed
                .save_with_format(&tmp_png, ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            let ok = Command::new("avifenc")
                .args([&tmp_png.display().to_string(), &tmp.display().to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            let _ = fs::remove_file(&tmp_png);
            if ok && tmp.is_file() {
                Ok(())
            } else {
                Err("AVIF kaydetmek için avifenc gerekli.".into())
            }
        }
        _ => transformed
            .save_with_format(&tmp, ImageFormat::Png)
            .map_err(|e| e.to_string()),
    };

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Transcodes exotic video codecs (or non-1x speed previews) into a cached H.264/AAC MP4
/// playable by GTK4 `MediaFile` / GStreamer.
pub fn transcode_video_preview(src: &Path, speed: f64) -> Result<PathBuf, String> {
    let sp = speed.clamp(0.25, 4.0);
    let tag = format!("preview-{sp:.2}x");
    let out = ensure_subdir("preview").join(format!("{}.mp4", file_cache_key(src, &tag)));
    if out.is_file() {
        return Ok(out);
    }
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        src.display().to_string(),
    ];
    if (sp - 1.0).abs() > 0.01 {
        let setpts = format!("setpts={}*PTS", 1.0 / sp);
        args.extend(["-filter:v".into(), setpts]);
        let atempo = build_atempo_chain(sp);
        args.extend(["-filter:a".into(), atempo]);
    }
    args.extend([
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "ultrafast".into(),
        "-crf".into(),
        "23".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "128k".into(),
        "-movflags".into(),
        "+faststart".into(),
        out.display().to_string(),
    ]);

    let status = Command::new("ffmpeg")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("ffmpeg başlatılamadı: {e}"))?;
    if status.success() && out.is_file() {
        Ok(out)
    } else {
        Err("Video önizleme dönüştürmesi başarısız (mpv ile açmayı deneyin).".into())
    }
}

fn build_atempo_chain(speed: f64) -> String {
    let mut s = speed;
    let mut parts = Vec::new();
    while s > 2.0 {
        parts.push("atempo=2.0".to_string());
        s /= 2.0;
    }
    while s < 0.5 {
        parts.push("atempo=0.5".to_string());
        s /= 0.5;
    }
    parts.push(format!("atempo={s:.3}"));
    parts.join(",")
}
