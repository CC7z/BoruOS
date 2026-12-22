//! Single and batch media converter for photos, videos, Apple Live Photos, HDR→SDR,
//! EXIF preservation, GPS stripping, and audio extraction.

use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use image::codecs::jpeg::JpegEncoder;
use image::{imageops, DynamicImage, ImageFormat};

use crate::decoder::decode_image_full;
use crate::formats::{cache_root_dir, codec_capabilities, ext_lower};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvertCategory {
    Photo,
    Video,
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvertTarget {
    Png,
    Jpeg,
    Webp,
    Avif,
    Heic,
    Tiff,
    Mp4H264,
    MkvHevc,
    WebmVp9,
    MovProRes,
    Gif,
    Mp3,
    Flac,
    OggOpus,
}

impl ConvertTarget {
    pub fn category(self) -> ConvertCategory {
        match self {
            ConvertTarget::Png
            | ConvertTarget::Jpeg
            | ConvertTarget::Webp
            | ConvertTarget::Avif
            | ConvertTarget::Heic
            | ConvertTarget::Tiff => ConvertCategory::Photo,
            ConvertTarget::Mp4H264
            | ConvertTarget::MkvHevc
            | ConvertTarget::WebmVp9
            | ConvertTarget::MovProRes
            | ConvertTarget::Gif => ConvertCategory::Video,
            ConvertTarget::Mp3 | ConvertTarget::Flac | ConvertTarget::OggOpus => {
                ConvertCategory::Audio
            }
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            ConvertTarget::Png => "png",
            ConvertTarget::Jpeg => "jpg",
            ConvertTarget::Webp => "webp",
            ConvertTarget::Avif => "avif",
            ConvertTarget::Heic => "heic",
            ConvertTarget::Tiff => "tiff",
            ConvertTarget::Mp4H264 => "mp4",
            ConvertTarget::MkvHevc => "mkv",
            ConvertTarget::WebmVp9 => "webm",
            ConvertTarget::MovProRes => "mov",
            ConvertTarget::Gif => "gif",
            ConvertTarget::Mp3 => "mp3",
            ConvertTarget::Flac => "flac",
            ConvertTarget::OggOpus => "ogg",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ConvertTarget::Png => "PNG",
            ConvertTarget::Jpeg => "JPEG",
            ConvertTarget::Webp => "WebP",
            ConvertTarget::Avif => "AVIF",
            ConvertTarget::Heic => "HEIC",
            ConvertTarget::Tiff => "TIFF",
            ConvertTarget::Mp4H264 => "MP4 (H.264)",
            ConvertTarget::MkvHevc => "MKV (HEVC)",
            ConvertTarget::WebmVp9 => "WebM (VP9)",
            ConvertTarget::MovProRes => "MOV (ProRes)",
            ConvertTarget::Gif => "GIF",
            ConvertTarget::Mp3 => "MP3",
            ConvertTarget::Flac => "FLAC",
            ConvertTarget::OggOpus => "OGG (Opus)",
        }
    }

    pub fn from_cli(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            "avif" => Some(Self::Avif),
            "heic" | "heif" => Some(Self::Heic),
            "tif" | "tiff" => Some(Self::Tiff),
            "mp4" | "h264" => Some(Self::Mp4H264),
            "mkv" | "hevc" | "h265" => Some(Self::MkvHevc),
            "webm" | "vp9" => Some(Self::WebmVp9),
            "mov" | "prores" => Some(Self::MovProRes),
            "gif" => Some(Self::Gif),
            "mp3" => Some(Self::Mp3),
            "flac" => Some(Self::Flac),
            "ogg" | "opus" => Some(Self::OggOpus),
            _ => None,
        }
    }

    pub fn targets_for(cat: ConvertCategory) -> &'static [ConvertTarget] {
        match cat {
            ConvertCategory::Photo => &[
                Self::Png,
                Self::Jpeg,
                Self::Webp,
                Self::Avif,
                Self::Heic,
                Self::Tiff,
            ],
            ConvertCategory::Video => &[
                Self::Mp4H264,
                Self::MkvHevc,
                Self::WebmVp9,
                Self::MovProRes,
                Self::Gif,
            ],
            ConvertCategory::Audio => &[Self::Mp3, Self::Flac, Self::OggOpus],
        }
    }
}

#[derive(Clone, Debug)]
pub struct ConvertOptions {
    pub target: ConvertTarget,
    pub quality: u8,
    pub max_width: Option<u32>,
    pub preserve_exif: bool,
    pub strip_gps: bool,
    pub hdr_to_sdr: bool,
    pub output_dir: Option<PathBuf>,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            target: ConvertTarget::Png,
            quality: 90,
            max_width: None,
            preserve_exif: true,
            strip_gps: false,
            hdr_to_sdr: false,
            output_dir: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ConvertResult {
    pub input: PathBuf,
    pub output: PathBuf,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub backend_used: String,
}

/// Computes a collision-safe output path beside `src` (or inside `output_dir`).
/// Never returns `src` itself and never overwrites an existing file.
pub fn resolve_collision_safe_output(
    src: &Path,
    target: ConvertTarget,
    output_dir: Option<&Path>,
) -> PathBuf {
    let dir = output_dir
        .filter(|d| !d.as_os_str().is_empty())
        .map(PathBuf::from)
        .or_else(|| src.parent().filter(|p| !p.as_os_str().is_empty()).map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("medya");
    let ext = target.ext();
    let src_canon = fs::canonicalize(src).ok();

    let first = dir.join(format!("{stem}.{ext}"));
    let first_is_src = src_canon
        .as_ref()
        .and_then(|sc| fs::canonicalize(&first).ok().map(|fc| fc == *sc))
        .unwrap_or(first == src);
    if !first.exists() && !first_is_src {
        return first;
    }

    let second = dir.join(format!("{stem}_donusmus.{ext}"));
    if !second.exists() {
        return second;
    }

    for idx in 2..10_000u32 {
        let cand = dir.join(format!("{stem}_donusmus_{idx}.{ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{stem}_donusmus_{}.{}", std::process::id(), ext))
}

fn find_live_mov_companion(src: &Path) -> Option<PathBuf> {
    let ext = ext_lower(src);
    if !matches!(ext.as_str(), "heic" | "heif" | "hif" | "jpg" | "jpeg") {
        return None;
    }
    let parent = src.parent()?;
    let stem = src.file_stem()?.to_str()?;
    for e in ["mov", "MOV", "Mov"] {
        let cand = parent.join(format!("{stem}.{e}"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub fn quality_to_crf(quality: u8) -> u8 {
    let q = quality.clamp(1, 100) as f32;
    // 100 -> 14, 90 -> 18, 75 -> 23, 50 -> 28, 1 -> 40
    let crf = 40.0 - (q - 1.0) * (26.0 / 99.0);
    crf.round().clamp(14.0, 40.0) as u8
}

pub fn convert_single(
    src: &Path,
    opts: &ConvertOptions,
    explicit_out: Option<&Path>,
) -> Result<ConvertResult, String> {
    if !src.is_file() {
        return Err(format!("Kaynak dosya bulunamadı: {}", src.display()));
    }

    // Apple Live Photo: exporting a still paired with `.mov` to Video/Audio/GIF uses the `.mov`
    let effective_src = if !matches!(opts.target.category(), ConvertCategory::Photo) {
        find_live_mov_companion(src).unwrap_or_else(|| src.to_path_buf())
    } else {
        src.to_path_buf()
    };

    let out = match explicit_out {
        Some(p) => p.to_path_buf(),
        None => resolve_collision_safe_output(src, opts.target, opts.output_dir.as_deref()),
    };
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }

    let input_bytes = fs::metadata(&effective_src).map(|m| m.len()).unwrap_or(0);
    let backend = match opts.target.category() {
        ConvertCategory::Photo => convert_photo(&effective_src, &out, opts)?,
        ConvertCategory::Video => convert_video(&effective_src, &out, opts)?,
        ConvertCategory::Audio => extract_audio(&effective_src, &out, opts)?,
    };

    if opts.strip_gps && out.is_file() {
        strip_gps_if_possible(&out);
    }

    let output_bytes = fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    Ok(ConvertResult {
        input: effective_src,
        output: out,
        input_bytes,
        output_bytes,
        backend_used: backend,
    })
}

fn convert_photo(src: &Path, out: &Path, opts: &ConvertOptions) -> Result<String, String> {
    let caps = codec_capabilities();
    let q = opts.quality.clamp(1, 100);

    // Special Apple HEIC / AVIF encoding paths
    if opts.target == ConvertTarget::Heic {
        return encode_via_temp_png(src, out, opts, "heic");
    }
    if opts.target == ConvertTarget::Avif {
        return encode_via_temp_png(src, out, opts, "avif");
    }

    // Prefer ffmpeg when EXIF preservation is requested and ffmpeg is available
    if opts.preserve_exif && caps.has_ffmpeg {
        if let Ok(()) = ffmpeg_convert_photo(src, out, opts) {
            return Ok("FFmpeg".into());
        }
    }

    // Reliable pure-Rust decode + encode fallback for PNG / JPEG / WebP / TIFF
    let decoded = decode_image_full(src)?;
    let mut img = decoded.image;
    if let Some(max_w) = opts.max_width {
        if img.width() > max_w {
            let new_h = ((img.height() as f64) * (max_w as f64 / img.width() as f64)).round() as u32;
            img = DynamicImage::ImageRgba8(imageops::resize(
                &img,
                max_w,
                new_h.max(1),
                imageops::FilterType::Lanczos3,
            ));
        }
    }
    write_image_native(&img, out, opts.target, q)?;
    Ok(format!("Rust ({})", decoded.source_label))
}

fn encode_via_temp_png(
    src: &Path,
    out: &Path,
    opts: &ConvertOptions,
    fmt: &str,
) -> Result<String, String> {
    let caps = codec_capabilities();
    let tmp_dir = cache_root_dir().join("tmp");
    let _ = fs::create_dir_all(&tmp_dir);
    let tmp_png = tmp_dir.join(format!("conv-{}-{}.png", std::process::id(), fmt));

    let decoded = decode_image_full(src)?;
    let mut img = decoded.image;
    if let Some(max_w) = opts.max_width {
        if img.width() > max_w {
            let new_h = ((img.height() as f64) * (max_w as f64 / img.width() as f64)).round() as u32;
            img = DynamicImage::ImageRgba8(imageops::resize(
                &img,
                max_w,
                new_h.max(1),
                imageops::FilterType::Lanczos3,
            ));
        }
    }
    img.save_with_format(&tmp_png, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    let q = opts.quality.clamp(1, 100);

    let result = if fmt == "heic" {
        if caps.has_heif_enc
            && Command::new("heif-enc")
                .args([
                    "-q",
                    &q.to_string(),
                    &tmp_png.display().to_string(),
                    "-o",
                    &out.display().to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            && out.is_file()
        {
            Ok("libheif (heif-enc)".into())
        } else {
            Err("HEIC dönüştürmek için libheif (heif-enc) paketi gerekli.".into())
        }
    } else if fmt == "avif" {
        if Command::new("avifenc")
            .args([
                "--min",
                "0",
                "--max",
                "63",
                "-q",
                &q.to_string(),
                &tmp_png.display().to_string(),
                &out.display().to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            && out.is_file()
        {
            Ok("libavif (avifenc)".into())
        } else if caps.has_heif_enc
            && Command::new("heif-enc")
                .args([
                    "--avif",
                    "-q",
                    &q.to_string(),
                    &tmp_png.display().to_string(),
                    "-o",
                    &out.display().to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            && out.is_file()
        {
            Ok("libheif (--avif)".into())
        } else if caps.has_ffmpeg {
            let crf = quality_to_crf(q);
            run_ffmpeg(&[
                "-y",
                "-v",
                "error",
                "-i",
                &tmp_png.display().to_string(),
                "-c:v",
                "libaom-av1",
                "-crf",
                &crf.to_string(),
                "-still-picture",
                "1",
                &out.display().to_string(),
            ])
            .map(|_| "FFmpeg (AV1)".into())
        } else {
            Err("AVIF dönüştürmek için libavif (avifenc), libheif veya ffmpeg gerekli.".into())
        }
    } else {
        Err("Desteklenmeyen hedef format".into())
    };

    let _ = fs::remove_file(&tmp_png);
    result
}

fn write_image_native(
    img: &DynamicImage,
    out: &Path,
    target: ConvertTarget,
    quality: u8,
) -> Result<(), String> {
    match target {
        ConvertTarget::Jpeg => {
            let f = fs::File::create(out).map_err(|e| e.to_string())?;
            let mut enc = JpegEncoder::new_with_quality(BufWriter::new(f), quality);
            let rgb = img.to_rgb8();
            enc.encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| e.to_string())
        }
        ConvertTarget::Png => img
            .save_with_format(out, ImageFormat::Png)
            .map_err(|e| e.to_string()),
        ConvertTarget::Webp => img
            .save_with_format(out, ImageFormat::WebP)
            .map_err(|e| e.to_string()),
        ConvertTarget::Tiff => img
            .save_with_format(out, ImageFormat::Tiff)
            .map_err(|e| e.to_string()),
        _ => Err("Bu hedef format yerel kodlayıcıyla desteklenmiyor.".into()),
    }
}

fn ffmpeg_convert_photo(src: &Path, out: &Path, opts: &ConvertOptions) -> Result<(), String> {
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        src.display().to_string(),
    ];
    if opts.preserve_exif {
        args.extend(["-map_metadata".into(), "0".into()]);
    } else {
        args.extend(["-map_metadata".into(), "-1".into()]);
    }
    if opts.strip_gps {
        args.extend([
            "-metadata".into(),
            "location=".into(),
            "-metadata".into(),
            "location-eng=".into(),
            "-metadata".into(),
            "com.apple.quicktime.location.ISO6709=".into(),
        ]);
    }
    if let Some(max_w) = opts.max_width {
        args.extend(["-vf".into(), format!("scale='min({max_w},iw)':-1")]);
    }
    match opts.target {
        ConvertTarget::Jpeg => {
            let qscale = ((100 - opts.quality.clamp(1, 100)) as f32 / 100.0 * 29.0 + 2.0)
                .round()
                .clamp(2.0, 31.0) as u8;
            args.extend(["-q:v".into(), qscale.to_string()]);
        }
        ConvertTarget::Webp => {
            args.extend(["-q:v".into(), opts.quality.clamp(1, 100).to_string()]);
        }
        _ => {}
    }
    args.extend(["-frames:v".into(), "1".into(), out.display().to_string()]);
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_ffmpeg(&refs)
}

fn convert_video(src: &Path, out: &Path, opts: &ConvertOptions) -> Result<String, String> {
    if !codec_capabilities().has_ffmpeg {
        return Err("Video dönüştürme için ffmpeg paketi gerekli.".into());
    }
    let crf = quality_to_crf(opts.quality);
    let mut base_args: Vec<String> = vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        src.display().to_string(),
    ];
    if opts.preserve_exif {
        base_args.extend(["-map_metadata".into(), "0".into()]);
    } else {
        base_args.extend(["-map_metadata".into(), "-1".into()]);
    }
    if opts.strip_gps {
        base_args.extend([
            "-metadata".into(),
            "location=".into(),
            "-metadata".into(),
            "location-eng=".into(),
            "-metadata".into(),
            "com.apple.quicktime.location.ISO6709=".into(),
        ]);
    }

    let try_run = |use_tonemap: bool| -> Result<(), String> {
        let mut args = base_args.clone();
        match opts.target {
            ConvertTarget::Gif => {
                let vf = "fps=15,scale='min(720,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse";
                args.extend(["-filter_complex".into(), vf.into()]);
            }
            ConvertTarget::Mp4H264 => {
                if use_tonemap {
                    args.extend([
                        "-vf".into(),
                        "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p".into(),
                    ]);
                } else {
                    args.extend(["-pix_fmt".into(), "yuv420p".into()]);
                }
                args.extend([
                    "-c:v".into(),
                    "libx264".into(),
                    "-crf".into(),
                    crf.to_string(),
                    "-preset".into(),
                    "medium".into(),
                    "-c:a".into(),
                    "aac".into(),
                    "-b:a".into(),
                    "192k".into(),
                    "-movflags".into(),
                    "+faststart".into(),
                ]);
            }
            ConvertTarget::MkvHevc => {
                if use_tonemap {
                    args.extend([
                        "-vf".into(),
                        "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p".into(),
                    ]);
                }
                args.extend([
                    "-c:v".into(),
                    "libx265".into(),
                    "-crf".into(),
                    crf.to_string(),
                    "-c:a".into(),
                    "aac".into(),
                    "-b:a".into(),
                    "192k".into(),
                ]);
            }
            ConvertTarget::WebmVp9 => {
                if use_tonemap {
                    args.extend([
                        "-vf".into(),
                        "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p".into(),
                    ]);
                }
                args.extend([
                    "-c:v".into(),
                    "libvpx-vp9".into(),
                    "-crf".into(),
                    crf.to_string(),
                    "-b:v".into(),
                    "0".into(),
                    "-c:a".into(),
                    "libopus".into(),
                    "-b:a".into(),
                    "160k".into(),
                ]);
            }
            ConvertTarget::MovProRes => {
                args.extend([
                    "-c:v".into(),
                    "prores_ks".into(),
                    "-profile:v".into(),
                    "3".into(),
                    "-pix_fmt".into(),
                    "yuv422p10le".into(),
                    "-c:a".into(),
                    "pcm_s16le".into(),
                ]);
            }
            _ => return Err("Geçersiz video hedefi".into()),
        }
        args.push(out.display().to_string());
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run_ffmpeg(&refs)
    };

    if opts.hdr_to_sdr && !matches!(opts.target, ConvertTarget::Gif | ConvertTarget::MovProRes) {
        if try_run(true).is_ok() {
            return Ok("FFmpeg (HDR→SDR)".into());
        }
        // Fallback if ffmpeg lacks libzimg
        try_run(false)?;
        return Ok("FFmpeg (SDR yedek)".into());
    }
    try_run(false)?;
    Ok("FFmpeg".into())
}

fn extract_audio(src: &Path, out: &Path, opts: &ConvertOptions) -> Result<String, String> {
    if !codec_capabilities().has_ffmpeg {
        return Err("Ses çıkarma için ffmpeg paketi gerekli.".into());
    }
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-v".into(),
        "error".into(),
        "-i".into(),
        src.display().to_string(),
        "-vn".into(),
    ];
    match opts.target {
        ConvertTarget::Mp3 => args.extend(["-c:a".into(), "libmp3lame".into(), "-q:a".into(), "0".into()]),
        ConvertTarget::Flac => args.extend(["-c:a".into(), "flac".into()]),
        ConvertTarget::OggOpus => {
            args.extend(["-c:a".into(), "libopus".into(), "-b:a".into(), "192k".into()])
        }
        _ => return Err("Geçersiz ses hedefi".into()),
    }
    args.push(out.display().to_string());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_ffmpeg(&refs)?;
    Ok("FFmpeg (Ses)".into())
}

fn strip_gps_if_possible(path: &Path) {
    if codec_capabilities().has_exiftool {
        let _ = Command::new("exiftool")
            .args(["-overwrite_original", "-gps:all=", &path.display().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn run_ffmpeg(args: &[&str]) -> Result<(), String> {
    let out = Command::new("ffmpeg")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg çalıştırılamadı: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            "ffmpeg hata ile sonlandı".into()
        } else {
            err
        })
    }
}
