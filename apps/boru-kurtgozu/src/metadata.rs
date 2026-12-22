//! Pure-Rust binary metadata/EXIF/GPS/ISO-BMFF parser with optional ffprobe enrichment.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

use chrono::{DateTime, Local};
use serde_json::{json, Value};

use crate::formats::{classify_ext, ext_lower, is_heif_ext, is_raw_ext, MediaItem};

#[derive(Clone, Debug, Default)]
pub struct MediaMetadata {
    pub path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub format_label: String,
    pub is_video: bool,
    pub is_apple: bool,
    pub is_raw: bool,
    pub is_live_photo: bool,
    pub live_video_path: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub frame_count: Option<u32>,
    pub modified_str: String,

    // Camera / EXIF
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub software: Option<String>,
    pub date_taken: Option<String>,
    pub exposure: Option<String>,
    pub aperture: Option<String>,
    pub iso: Option<String>,
    pub focal_length: Option<String>,
    pub orientation: Option<u16>,
    pub has_gps: bool,
    pub gps_summary: Option<String>,

    // Video / Color / HDR
    pub duration_secs: Option<f64>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub pixel_format: Option<String>,
    pub bitrate_kbps: Option<u64>,
    pub color_space: Option<String>,
    pub hdr_format: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<u32>,
    pub audio_sample_rate: Option<u32>,
}

impl MediaMetadata {
    pub fn to_json_value(&self) -> Value {
        json!({
            "path": self.path,
            "file_name": self.file_name,
            "size_bytes": self.size_bytes,
            "format_label": self.format_label,
            "is_video": self.is_video,
            "is_apple": self.is_apple,
            "is_raw": self.is_raw,
            "is_live_photo": self.is_live_photo,
            "live_video_path": self.live_video_path,
            "width": self.width,
            "height": self.height,
            "frame_count": self.frame_count,
            "modified_str": self.modified_str,
            "make": self.make,
            "model": self.model,
            "lens": self.lens,
            "software": self.software,
            "date_taken": self.date_taken,
            "exposure": self.exposure,
            "aperture": self.aperture,
            "iso": self.iso,
            "focal_length": self.focal_length,
            "orientation": self.orientation,
            "has_gps": self.has_gps,
            "gps_summary": self.gps_summary,
            "duration_secs": self.duration_secs,
            "fps": self.fps,
            "video_codec": self.video_codec,
            "pixel_format": self.pixel_format,
            "bitrate_kbps": self.bitrate_kbps,
            "color_space": self.color_space,
            "hdr_format": self.hdr_format,
            "audio_codec": self.audio_codec,
            "audio_channels": self.audio_channels,
            "audio_sample_rate": self.audio_sample_rate,
        })
    }
}

pub fn read_metadata(item: &MediaItem, use_ffprobe: bool) -> MediaMetadata {
    read_metadata_path(&item.path, item.live_video.as_deref(), use_ffprobe)
}

pub fn read_metadata_path(path: &Path, live_video: Option<&Path>, use_ffprobe: bool) -> MediaMetadata {
    let ext = ext_lower(path);
    let kind = classify_ext(&ext);
    let is_video = kind.map(|k| k.is_video()).unwrap_or(false);
    let is_raw = is_raw_ext(&ext);
    let mut is_apple = matches!(ext.as_str(), "heic" | "heif" | "hif" | "icns" | "mov" | "m4v")
        || live_video.is_some();

    let fs_meta = fs::metadata(path).ok();
    let size_bytes = fs_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified_str = fs_meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| DateTime::from_timestamp(d.as_secs() as i64, 0))
        .map(|dt| dt.with_timezone(&Local).format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_else(|| "—".into());

    let mut meta = MediaMetadata {
        path: path.display().to_string(),
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        size_bytes,
        format_label: ext.to_ascii_uppercase(),
        is_video,
        is_apple,
        is_raw,
        is_live_photo: live_video.is_some(),
        live_video_path: live_video.map(|p| p.display().to_string()),
        modified_str,
        ..Default::default()
    };

    // Fast pure-Rust binary header parsing (read at most 512 KiB for headers)
    if let Ok(raw) = read_prefix(path, 512 * 1024) {
        let mut is_dng_tag = false;
        match ext.as_str() {
            "png" | "apng" => parse_png_header(&raw, &mut meta),
            "jpg" | "jpeg" => parse_jpeg_header(&raw, &mut meta, &mut is_dng_tag),
            "webp" => parse_webp_header(&raw, &mut meta, &mut is_dng_tag),
            "gif" => parse_gif_header(path, &raw, &mut meta),
            "bmp" => parse_bmp_header(&raw, &mut meta),
            "icns" => {
                is_apple = true;
                parse_icns_header(&raw, &mut meta);
            }
            "svg" | "svgz" => parse_svg_header(&raw, &mut meta),
            "tif" | "tiff" | "dng" | "cr2" | "nef" | "nrw" | "arw" | "orf" | "rw2" | "pef"
            | "srw" | "3fr" | "rwl" | "iiq" => {
                parse_tiff_exif(&raw, &mut meta, &mut is_dng_tag);
                if ext == "dng" || is_dng_tag {
                    let apple_make = meta
                        .make
                        .as_deref()
                        .map(|m| m.to_ascii_lowercase().contains("apple"))
                        .unwrap_or(false);
                    if apple_make {
                        meta.is_apple = true;
                        meta.format_label = "Apple ProRAW (DNG)".into();
                    } else if ext == "dng" {
                        meta.format_label = "DNG RAW".into();
                    }
                }
            }
            "heic" | "heif" | "hif" | "avif" | "mp4" | "m4v" | "mov" => {
                parse_isobmff_header(&raw, &mut meta, &mut is_dng_tag);
            }
            _ => {
                if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
                    parse_png_header(&raw, &mut meta);
                } else if raw.starts_with(b"\xff\xd8") {
                    parse_jpeg_header(&raw, &mut meta, &mut is_dng_tag);
                } else if raw.len() >= 12 && &raw[4..8] == b"ftyp" {
                    parse_isobmff_header(&raw, &mut meta, &mut is_dng_tag);
                }
            }
        }
        if is_apple || is_heif_ext(&ext) {
            meta.is_apple = true;
        }
    }

    if use_ffprobe {
        enrich_with_ffprobe(&mut meta, path);
    }

    // Refine readable Apple/RAW format label
    if meta.is_live_photo && !meta.format_label.contains("Live") {
        meta.format_label = format!("{} • Live Photo", meta.format_label);
    }
    meta
}

fn read_prefix(path: &Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

fn u16_be(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(off)?, *b.get(off + 1)?]))
}

fn u32_be(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(off)?,
        *b.get(off + 1)?,
        *b.get(off + 2)?,
        *b.get(off + 3)?,
    ]))
}

fn u16_le(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(off)?, *b.get(off + 1)?]))
}

fn u32_le(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(off)?,
        *b.get(off + 1)?,
        *b.get(off + 2)?,
        *b.get(off + 3)?,
    ]))
}

fn u16_en(b: &[u8], off: usize, le: bool) -> Option<u16> {
    if le { u16_le(b, off) } else { u16_be(b, off) }
}

fn u32_en(b: &[u8], off: usize, le: bool) -> Option<u32> {
    if le { u32_le(b, off) } else { u32_be(b, off) }
}

fn parse_png_header(raw: &[u8], meta: &mut MediaMetadata) {
    if raw.len() >= 24 && &raw[..8] == b"\x89PNG\r\n\x1a\n" && &raw[12..16] == b"IHDR" {
        meta.width = u32_be(raw, 16);
        meta.height = u32_be(raw, 20);
        // Check for APNG acTL chunk in prefix
        if raw.windows(4).any(|w| w == b"acTL") {
            meta.format_label = "APNG".into();
        }
    }
}

fn parse_bmp_header(raw: &[u8], meta: &mut MediaMetadata) {
    if raw.len() >= 26 && &raw[..2] == b"BM" {
        if let (Some(w), Some(h_raw)) = (u32_le(raw, 18), u32_le(raw, 22)) {
            meta.width = Some(w);
            meta.height = Some((h_raw as i32).unsigned_abs());
        }
    }
}

fn parse_gif_header(path: &Path, raw: &[u8], meta: &mut MediaMetadata) {
    if raw.len() >= 10 && (&raw[..6] == b"GIF87a" || &raw[..6] == b"GIF89a") {
        meta.width = u16_le(raw, 6).map(|v| v as u32);
        meta.height = u16_le(raw, 8).map(|v| v as u32);
        // Count image descriptors (0x2C) safely on small files
        if meta.size_bytes <= 16 * 1024 * 1024 {
            if let Ok(full) = fs::read(path) {
                let count = count_gif_frames(&full);
                if count > 0 {
                    meta.frame_count = Some(count);
                }
            }
        }
    }
}

fn count_gif_frames(data: &[u8]) -> u32 {
    if data.len() < 13 {
        return 0;
    }
    let packed = data[10];
    let mut i = 13usize;
    if packed & 0x80 != 0 {
        let gct_size = 3 * (1usize << ((packed & 0x07) + 1));
        i = i.saturating_add(gct_size);
    }
    let mut frames = 0u32;
    while i < data.len() {
        match data[i] {
            0x2C => {
                // Image Descriptor
                frames += 1;
                if i + 10 > data.len() {
                    break;
                }
                let lp = data[i + 9];
                i += 10;
                if lp & 0x80 != 0 {
                    i = i.saturating_add(3 * (1usize << ((lp & 0x07) + 1)));
                }
                if i >= data.len() {
                    break;
                }
                i += 1; // LZW min code size
                while i < data.len() {
                    let sub = data[i] as usize;
                    i += 1;
                    if sub == 0 {
                        break;
                    }
                    i = i.saturating_add(sub);
                }
            }
            0x21 => {
                // Extension
                i += 2;
                while i < data.len() {
                    let sub = data[i] as usize;
                    i += 1;
                    if sub == 0 {
                        break;
                    }
                    i = i.saturating_add(sub);
                }
            }
            0x3B => break,
            _ => break,
        }
    }
    frames
}

fn parse_webp_header(raw: &[u8], meta: &mut MediaMetadata, is_dng: &mut bool) {
    if raw.len() < 16 || &raw[..4] != b"RIFF" || &raw[8..12] != b"WEBP" {
        return;
    }
    let mut pos = 12usize;
    while pos + 8 <= raw.len() {
        let fourcc = &raw[pos..pos + 4];
        let Some(chunk_len) = u32_le(raw, pos + 4).map(|v| v as usize) else {
            break;
        };
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(chunk_len).min(raw.len());
        let payload = &raw[payload_start..payload_end];

        if fourcc == b"VP8X" && payload.len() >= 10 {
            let flags = payload[0];
            if flags & 0x02 != 0 {
                meta.frame_count = Some(meta.frame_count.unwrap_or(2).max(2));
            }
            let w = 1u32 + (payload[4] as u32) + ((payload[5] as u32) << 8) + ((payload[6] as u32) << 16);
            let h = 1u32 + (payload[7] as u32) + ((payload[8] as u32) << 8) + ((payload[9] as u32) << 16);
            meta.width = Some(w);
            meta.height = Some(h);
        } else if fourcc == b"VP8L" && payload.len() >= 5 && payload[0] == 0x2F && meta.width.is_none() {
            let b = u32_le(payload, 1).unwrap_or(0);
            meta.width = Some((b & 0x3FFF) + 1);
            meta.height = Some(((b >> 14) & 0x3FFF) + 1);
        } else if fourcc == b"VP8 " && payload.len() >= 10 && meta.width.is_none() {
            if payload[3] == 0x9D && payload[4] == 0x01 && payload[5] == 0x2A {
                meta.width = u16_le(payload, 6).map(|v| (v & 0x3FFF) as u32);
                meta.height = u16_le(payload, 8).map(|v| (v & 0x3FFF) as u32);
            }
        } else if fourcc == b"ANIM" {
            meta.frame_count = Some(meta.frame_count.unwrap_or(2).max(2));
        } else if fourcc == b"EXIF" && !payload.is_empty() {
            let slice = if payload.starts_with(b"Exif\0\0") {
                &payload[6..]
            } else {
                payload
            };
            parse_tiff_exif(slice, meta, is_dng);
        }
        let padded = chunk_len + (chunk_len & 1);
        pos = payload_start.saturating_add(padded);
    }
}

pub fn has_animated_webp(path: &Path) -> bool {
    let Ok(raw) = read_prefix(path, 65536) else {
        return false;
    };
    if raw.len() < 16 || &raw[..4] != b"RIFF" || &raw[8..12] != b"WEBP" {
        return false;
    }
    let mut pos = 12usize;
    while pos + 8 <= raw.len() {
        let fourcc = &raw[pos..pos + 4];
        let Some(chunk_len) = u32_le(&raw, pos + 4).map(|v| v as usize) else {
            break;
        };
        if fourcc == b"VP8X" && pos + 9 <= raw.len() && (raw[pos + 8] & 0x02 != 0) {
            return true;
        }
        if fourcc == b"ANIM" {
            return true;
        }
        pos = pos + 8 + chunk_len + (chunk_len & 1);
    }
    false
}

fn parse_jpeg_header(raw: &[u8], meta: &mut MediaMetadata, is_dng: &mut bool) {
    if raw.len() < 4 || raw[0] != 0xFF || raw[1] != 0xD8 {
        return;
    }
    let mut i = 2usize;
    while i + 4 <= raw.len() {
        if raw[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < raw.len() && raw[i] == 0xFF {
            i += 1;
        }
        if i >= raw.len() {
            break;
        }
        let marker = raw[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x00 || marker == 0xD8 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        let Some(seg_len) = u16_be(raw, i).map(|v| v as usize) else {
            break;
        };
        if seg_len < 2 || i + seg_len > raw.len() {
            break;
        }
        let seg = &raw[i + 2..i + seg_len];
        if matches!(marker, 0xC0 | 0xC1 | 0xC2 | 0xC3) && seg.len() >= 5 {
            meta.height = u16_be(seg, 1).map(|v| v as u32);
            meta.width = u16_be(seg, 3).map(|v| v as u32);
        } else if marker == 0xE1 && seg.len() > 6 && &seg[..6] == b"Exif\0\0" {
            parse_tiff_exif(&seg[6..], meta, is_dng);
        }
        i += seg_len;
    }
}

fn parse_icns_header(raw: &[u8], meta: &mut MediaMetadata) {
    if raw.len() < 8 || &raw[..4] != b"icns" {
        return;
    }
    let mut best = 0u32;
    let mut pos = 8usize;
    while pos + 8 <= raw.len() {
        let typ = &raw[pos..pos + 4];
        let Some(len) = u32_be(raw, pos + 4).map(|v| v as usize) else {
            break;
        };
        if len < 8 {
            break;
        }
        let px = match typ {
            b"ic10" => 1024,
            b"ic09" | b"ic14" => 512,
            b"ic08" | b"ic13" => 256,
            b"ic07" => 128,
            b"ic12" | b"icp6" => 64,
            b"ic11" | b"icp5" => 32,
            b"icp4" => 16,
            _ => 0,
        };
        if px > best {
            best = px;
        }
        pos = pos.saturating_add(len);
    }
    if best > 0 {
        meta.width = Some(best);
        meta.height = Some(best);
    }
}

fn parse_svg_header(raw: &[u8], meta: &mut MediaMetadata) {
    let text = String::from_utf8_lossy(raw);
    let extract_attr = |attr: &str| -> Option<u32> {
        let needle = format!("{attr}=\"");
        let idx = text.find(&needle)?;
        let rest = &text[idx + needle.len()..];
        let end = rest.find('"')?;
        let val = rest[..end].trim();
        let digits: String = val
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        digits.parse::<f64>().ok().map(|f| f.round() as u32)
    };
    if let (Some(w), Some(h)) = (extract_attr("width"), extract_attr("height")) {
        if w > 0 && h > 0 {
            meta.width = Some(w);
            meta.height = Some(h);
            return;
        }
    }
    if let Some(idx) = text.find("viewBox=\"") {
        let rest = &text[idx + 9..];
        if let Some(end) = rest.find('"') {
            let parts: Vec<f64> = rest[..end]
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if parts.len() == 4 && parts[2] > 0.0 && parts[3] > 0.0 {
                meta.width = Some(parts[2].round() as u32);
                meta.height = Some(parts[3].round() as u32);
            }
        }
    }
}

/// Parses ISO-BMFF boxes (`ftyp`, `meta` -> `iprp`/`ipco`/`ispe`/`irot`/`colr`, `Exif` fallback)
/// for Apple HEIC/HEIF, AVIF, MOV, MP4, and M4V files.
fn parse_isobmff_header(raw: &[u8], meta: &mut MediaMetadata, is_dng: &mut bool) {
    if raw.len() < 12 || &raw[4..8] != b"ftyp" {
        return;
    }
    let mut pos = 0usize;
    while pos + 8 <= raw.len() {
        let Some(sz32) = u32_be(raw, pos) else { break };
        let typ = &raw[pos + 4..pos + 8];
        let (box_size, header_len) = if sz32 == 1 {
            if pos + 16 > raw.len() {
                break;
            }
            let sz64 = u64::from_be_bytes([
                raw[pos + 8],
                raw[pos + 9],
                raw[pos + 10],
                raw[pos + 11],
                raw[pos + 12],
                raw[pos + 13],
                raw[pos + 14],
                raw[pos + 15],
            ]);
            (sz64 as usize, 16usize)
        } else if sz32 == 0 {
            (raw.len() - pos, 8usize)
        } else {
            (sz32 as usize, 8usize)
        };
        if box_size < header_len {
            break;
        }
        let end = pos.saturating_add(box_size).min(raw.len());
        let body = &raw[pos + header_len..end];

        if typ == b"ftyp" && body.len() >= 4 {
            let brand = &body[..4];
            if matches!(brand, b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis") {
                meta.is_apple = true;
                meta.format_label = "HEIC".into();
            } else if matches!(brand, b"mif1" | b"msf1" | b"heif") {
                meta.is_apple = true;
                meta.format_label = "HEIF".into();
            } else if matches!(brand, b"avif" | b"avis") {
                meta.format_label = "AVIF".into();
            } else if brand == b"qt  " {
                meta.is_apple = true;
                meta.format_label = "MOV (QuickTime)".into();
            }
        } else if typ == b"meta" && body.len() >= 4 {
            // `meta` is a FullBox (4 bytes version/flags) containing nested boxes
            parse_isobmff_meta_children(&body[4..], meta);
        }
        pos = end;
    }

    // Also opportunistically scan for embedded `Exif\0\0` payload inside container headers
    if let Some(exif_off) = raw.windows(6).position(|w| w == b"Exif\0\0") {
        let candidate = &raw[exif_off + 6..];
        if candidate.len() >= 8
            && (candidate.starts_with(b"II*\0") || candidate.starts_with(b"MM\0*"))
        {
            parse_tiff_exif(candidate, meta, is_dng);
        }
    }
}

fn parse_isobmff_meta_children(data: &[u8], meta: &mut MediaMetadata) {
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let Some(sz) = u32_be(data, pos).map(|v| v as usize) else { break };
        if sz < 8 || pos + sz > data.len() {
            break;
        }
        let typ = &data[pos + 4..pos + 8];
        let body = &data[pos + 8..pos + sz];
        if typ == b"iprp" || typ == b"ipco" {
            parse_isobmff_meta_children(body, meta);
        } else if typ == b"ispe" && body.len() >= 12 {
            // FullBox: 4 bytes version/flags + 4 bytes width + 4 bytes height
            let w = u32_be(body, 4);
            let h = u32_be(body, 8);
            if let (Some(wv), Some(hv)) = (w, h) {
                if wv > meta.width.unwrap_or(0) || hv > meta.height.unwrap_or(0) {
                    meta.width = Some(wv);
                    meta.height = Some(hv);
                }
            }
        } else if typ == b"irot" && !body.is_empty() && meta.orientation.is_none() {
            let deg = (body[0] & 0x03) as u16;
            meta.orientation = Some(match deg {
                1 => 8,
                2 => 3,
                3 => 6,
                _ => 1,
            });
        } else if typ == b"colr" && body.len() >= 10 && &body[..4] == b"nclx" {
            let trc = u16_be(body, 6).unwrap_or(0);
            match trc {
                16 => meta.hdr_format = Some("HDR10 / PQ".into()),
                18 => meta.hdr_format = Some("HLG".into()),
                _ => {}
            }
        }
        pos += sz;
    }
}

/// Shared TIFF/IFD0 + ExifIFD + GPSInfoIFD parser used by JPEG, WebP, TIFF/DNG/RAW, and HEIC.
pub fn parse_tiff_exif(data: &[u8], meta: &mut MediaMetadata, is_dng: &mut bool) {
    if data.len() < 8 {
        return;
    }
    let le = match &data[..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return,
    };
    let Some(ifd0_off) = u32_en(data, 4, le).map(|v| v as usize) else {
        return;
    };
    let mut exif_ifd_off: Option<usize> = None;
    let mut gps_ifd_off: Option<usize> = None;
    parse_ifd(data, ifd0_off, le, meta, is_dng, &mut exif_ifd_off, &mut gps_ifd_off);
    if let Some(off) = exif_ifd_off {
        let mut dummy_e = None;
        let mut dummy_g = None;
        parse_ifd(data, off, le, meta, is_dng, &mut dummy_e, &mut dummy_g);
    }
    if let Some(off) = gps_ifd_off {
        parse_gps_ifd(data, off, le, meta);
    }
}

fn read_tiff_ascii(data: &[u8], count: usize, val_off: usize, raw_val_pos: usize) -> Option<String> {
    if count == 0 || count > 256 {
        return None;
    }
    let start = if count <= 4 { raw_val_pos } else { val_off };
    let end = start.checked_add(count)?;
    if end > data.len() {
        return None;
    }
    let slice = &data[start..end];
    let trimmed = slice
        .split(|&b| b == 0)
        .next()
        .unwrap_or(slice);
    let s = String::from_utf8_lossy(trimmed).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn read_tiff_short_or_long(
    data: &[u8],
    field_type: u16,
    raw_val_pos: usize,
    le: bool,
) -> Option<u32> {
    match field_type {
        3 => u16_en(data, raw_val_pos, le).map(|v| v as u32),
        4 => u32_en(data, raw_val_pos, le),
        _ => None,
    }
}

fn read_tiff_rational(data: &[u8], offset: usize, le: bool) -> Option<(u32, u32)> {
    let num = u32_en(data, offset, le)?;
    let den = u32_en(data, offset + 4, le)?;
    if den == 0 { None } else { Some((num, den)) }
}

fn parse_ifd(
    data: &[u8],
    offset: usize,
    le: bool,
    meta: &mut MediaMetadata,
    is_dng: &mut bool,
    exif_ifd: &mut Option<usize>,
    gps_ifd: &mut Option<usize>,
) {
    if offset + 2 > data.len() {
        return;
    }
    let Some(count) = u16_en(data, offset, le).map(|v| v as usize) else {
        return;
    };
    let count = count.min(256);
    for idx in 0..count {
        let entry = offset + 2 + idx * 12;
        if entry + 12 > data.len() {
            break;
        }
        let Some(tag) = u16_en(data, entry, le) else { break };
        let Some(ftyp) = u16_en(data, entry + 2, le) else { break };
        let Some(cnt) = u32_en(data, entry + 4, le).map(|v| v as usize) else { break };
        let raw_val_pos = entry + 8;
        let val_off = u32_en(data, raw_val_pos, le).unwrap_or(0) as usize;

        match tag {
            0x0100 => {
                if let Some(v) = read_tiff_short_or_long(data, ftyp, raw_val_pos, le) {
                    if v > meta.width.unwrap_or(0) {
                        meta.width = Some(v);
                    }
                }
            }
            0x0101 => {
                if let Some(v) = read_tiff_short_or_long(data, ftyp, raw_val_pos, le) {
                    if v > meta.height.unwrap_or(0) {
                        meta.height = Some(v);
                    }
                }
            }
            0x010F => {
                if meta.make.is_none() {
                    meta.make = read_tiff_ascii(data, cnt, val_off, raw_val_pos);
                }
            }
            0x0110 => {
                if meta.model.is_none() {
                    meta.model = read_tiff_ascii(data, cnt, val_off, raw_val_pos);
                }
            }
            0x0112 => {
                if meta.orientation.is_none() {
                    meta.orientation = u16_en(data, raw_val_pos, le);
                }
            }
            0x0131 => {
                if meta.software.is_none() {
                    meta.software = read_tiff_ascii(data, cnt, val_off, raw_val_pos);
                }
            }
            0x0132 | 0x9003 => {
                if meta.date_taken.is_none() || tag == 0x9003 {
                    if let Some(s) = read_tiff_ascii(data, cnt, val_off, raw_val_pos) {
                        meta.date_taken = Some(s);
                    }
                }
            }
            0x829A => {
                if ftyp == 5 {
                    if let Some((n, d)) = read_tiff_rational(data, val_off, le) {
                        let val = n as f64 / d as f64;
                        if val > 0.0 && val < 0.5 {
                            meta.exposure = Some(format!("1/{:.0} sn", (1.0 / val).round()));
                        } else {
                            meta.exposure = Some(format!("{val:.2} sn"));
                        }
                    }
                }
            }
            0x829D => {
                if ftyp == 5 {
                    if let Some((n, d)) = read_tiff_rational(data, val_off, le) {
                        meta.aperture = Some(format!("f/{:.1}", n as f64 / d as f64));
                    }
                }
            }
            0x8827 => {
                if let Some(v) = read_tiff_short_or_long(data, ftyp, raw_val_pos, le) {
                    meta.iso = Some(format!("ISO {v}"));
                }
            }
            0x920A => {
                if ftyp == 5 {
                    if let Some((n, d)) = read_tiff_rational(data, val_off, le) {
                        meta.focal_length = Some(format!("{:.1} mm", n as f64 / d as f64));
                    }
                }
            }
            0xA002 => {
                if let Some(v) = read_tiff_short_or_long(data, ftyp, raw_val_pos, le) {
                    if v > 0 {
                        meta.width = Some(v);
                    }
                }
            }
            0xA003 => {
                if let Some(v) = read_tiff_short_or_long(data, ftyp, raw_val_pos, le) {
                    if v > 0 {
                        meta.height = Some(v);
                    }
                }
            }
            0xA434 => {
                if meta.lens.is_none() {
                    meta.lens = read_tiff_ascii(data, cnt, val_off, raw_val_pos);
                }
            }
            0xC612 => {
                *is_dng = true;
            }
            0x8769 => {
                if val_off > 0 && val_off < data.len() {
                    *exif_ifd = Some(val_off);
                }
            }
            0x8825 => {
                if val_off > 0 && val_off < data.len() {
                    *gps_ifd = Some(val_off);
                }
            }
            _ => {}
        }
    }
}

fn parse_gps_ifd(data: &[u8], offset: usize, le: bool, meta: &mut MediaMetadata) {
    if offset + 2 > data.len() {
        return;
    }
    let Some(count) = u16_en(data, offset, le).map(|v| v as usize) else {
        return;
    };
    let mut lat_ref = "N".to_string();
    let mut lon_ref = "E".to_string();
    let mut lat: Option<f64> = None;
    let mut lon: Option<f64> = None;

    for idx in 0..count.min(64) {
        let entry = offset + 2 + idx * 12;
        if entry + 12 > data.len() {
            break;
        }
        let Some(tag) = u16_en(data, entry, le) else { break };
        let Some(ftyp) = u16_en(data, entry + 2, le) else { break };
        let Some(cnt) = u32_en(data, entry + 4, le).map(|v| v as usize) else { break };
        let raw_val_pos = entry + 8;
        let val_off = u32_en(data, raw_val_pos, le).unwrap_or(0) as usize;

        match tag {
            1 => {
                if let Some(s) = read_tiff_ascii(data, cnt, val_off, raw_val_pos) {
                    lat_ref = s;
                }
            }
            2 if ftyp == 5 && cnt == 3 => {
                lat = read_dms(data, val_off, le);
            }
            3 => {
                if let Some(s) = read_tiff_ascii(data, cnt, val_off, raw_val_pos) {
                    lon_ref = s;
                }
            }
            4 if ftyp == 5 && cnt == 3 => {
                lon = read_dms(data, val_off, le);
            }
            _ => {}
        }
    }

    if let (Some(la), Some(lo)) = (lat, lon) {
        let signed_lat = if lat_ref.eq_ignore_ascii_case("S") { -la } else { la };
        let signed_lon = if lon_ref.eq_ignore_ascii_case("W") { -lo } else { lo };
        meta.has_gps = true;
        meta.gps_summary = Some(format!("{signed_lat:.5}, {signed_lon:.5}"));
    } else if count > 0 {
        meta.has_gps = true;
        meta.gps_summary = Some("GPS verisi mevcut".into());
    }
}

fn read_dms(data: &[u8], off: usize, le: bool) -> Option<f64> {
    let (d_n, d_d) = read_tiff_rational(data, off, le)?;
    let (m_n, m_d) = read_tiff_rational(data, off + 8, le)?;
    let (s_n, s_d) = read_tiff_rational(data, off + 16, le)?;
    Some((d_n as f64 / d_d as f64) + (m_n as f64 / m_d as f64) / 60.0 + (s_n as f64 / s_d as f64) / 3600.0)
}

pub fn enrich_with_ffprobe(meta: &mut MediaMetadata, path: &Path) {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            &path.display().to_string(),
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(out) = out else { return };
    if !out.status.success() {
        return;
    }
    let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) else {
        return;
    };

    if let Some(fmt) = val.get("format") {
        if let Some(dur) = fmt.get("duration").and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok()) {
            meta.duration_secs = Some(dur);
        }
        if let Some(br) = fmt.get("bit_rate").and_then(|v| v.as_str()).and_then(|s| s.parse::<u64>().ok()) {
            meta.bitrate_kbps = Some(br / 1000);
        }
        if let Some(tags) = fmt.get("tags") {
            if tags.get("location").is_some() || tags.get("com.apple.quicktime.location.ISO6709").is_some() {
                meta.has_gps = true;
                if meta.gps_summary.is_none() {
                    let s = tags
                        .get("com.apple.quicktime.location.ISO6709")
                        .or_else(|| tags.get("location"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("GPS verisi mevcut");
                    meta.gps_summary = Some(s.to_string());
                }
            }
            if meta.make.is_none() {
                meta.make = tags
                    .get("com.apple.quicktime.make")
                    .and_then(|v| v.as_str())
                    .map(String::from);
            }
            if meta.model.is_none() {
                meta.model = tags
                    .get("com.apple.quicktime.model")
                    .and_then(|v| v.as_str())
                    .map(String::from);
            }
        }
    }

    if let Some(streams) = val.get("streams").and_then(|v| v.as_array()) {
        for st in streams {
            let ctype = st.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
            if ctype == "video" && meta.video_codec.is_none() {
                meta.video_codec = st.get("codec_name").and_then(|v| v.as_str()).map(|s| s.to_ascii_uppercase());
                meta.pixel_format = st.get("pix_fmt").and_then(|v| v.as_str()).map(String::from);
                if let Some(w) = st.get("width").and_then(|v| v.as_u64()) {
                    meta.width = Some(w as u32);
                }
                if let Some(h) = st.get("height").and_then(|v| v.as_u64()) {
                    meta.height = Some(h as u32);
                }
                if let Some(rfr) = st.get("r_frame_rate").and_then(|v| v.as_str()) {
                    if let Some((n, d)) = rfr.split_once('/') {
                        if let (Ok(nv), Ok(dv)) = (n.parse::<f64>(), d.parse::<f64>()) {
                            if dv > 0.0 {
                                meta.fps = Some(nv / dv);
                            }
                        }
                    }
                }
                if let Some(cs) = st.get("color_space").and_then(|v| v.as_str()) {
                    meta.color_space = Some(cs.to_string());
                }
                let trc = st.get("color_transfer").and_then(|v| v.as_str()).unwrap_or("");
                let has_dovi = st
                    .get("side_data_list")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter().any(|sd| {
                            sd.get("side_data_type")
                                .and_then(|t| t.as_str())
                                .map(|s| s.to_ascii_lowercase().contains("dovi"))
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false);
                meta.hdr_format = Some(if has_dovi {
                    "Dolby Vision".into()
                } else if trc.eq_ignore_ascii_case("smpte2084") {
                    "HDR10 / PQ".into()
                } else if trc.eq_ignore_ascii_case("arib-std-b67") {
                    "HLG".into()
                } else {
                    "SDR".into()
                });
                if let Some(codec) = &meta.video_codec {
                    if codec.contains("PRORES") {
                        meta.is_apple = true;
                    }
                }
            } else if ctype == "audio" && meta.audio_codec.is_none() {
                meta.audio_codec = st.get("codec_name").and_then(|v| v.as_str()).map(|s| s.to_ascii_uppercase());
                meta.audio_channels = st.get("channels").and_then(|v| v.as_u64()).map(|v| v as u32);
                meta.audio_sample_rate = st
                    .get("sample_rate")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u32>().ok());
            }
        }
    }
}

/// Scans a RAW / DNG file for the largest embedded JPEG preview block (`FF D8 .. FF D9`, >= 16 KiB).
pub fn extract_embedded_raw_jpeg(path: &Path) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    // Cap scan to 24 MiB to stay ultra-fast even on 100 MP ProRAW files.
    let read_len = len.min(24 * 1024 * 1024) as usize;
    f.seek(SeekFrom::Start(0)).ok()?;
    let mut buf = vec![0u8; read_len];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);

    let mut best: Option<&[u8]> = None;
    let mut i = 0usize;
    while i + 4 < buf.len() {
        if buf[i] == 0xFF && buf[i + 1] == 0xD8 && buf[i + 2] == 0xFF {
            let start = i;
            if let Some(end_rel) = find_jpeg_end(&buf[start..]) {
                let slice = &buf[start..start + end_rel];
                if slice.len() >= 16 * 1024 && best.map(|b| slice.len() > b.len()).unwrap_or(true) {
                    best = Some(slice);
                }
                i = start + end_rel;
                continue;
            }
        }
        i += 1;
    }
    best.map(|s| s.to_vec())
}

fn find_jpeg_end(buf: &[u8]) -> Option<usize> {
    let mut pos = 2usize;
    let max_scan = buf.len().min(12 * 1024 * 1024);
    while pos + 1 < max_scan {
        if buf[pos] == 0xFF && buf[pos + 1] == 0xD9 {
            return Some(pos + 2);
        }
        pos += 1;
    }
    None
}
