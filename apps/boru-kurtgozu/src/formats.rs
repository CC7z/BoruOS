//! Universal photo, video, Apple & RAW format classification, natural sorting,
//! Live Photo pairing, and runtime codec tool discovery.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const STANDARD_IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "ico", "tif", "tiff", "svg", "svgz", "tga", "qoi",
    "pnm", "ppm", "pgm", "pbm", "hdr", "exr", "avif", "jxl",
];

pub const ANIMATED_IMAGE_EXTS: &[&str] = &["gif", "apng"];

pub const APPLE_IMAGE_EXTS: &[&str] = &["heic", "heif", "hif", "icns"];

pub const RAW_IMAGE_EXTS: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "nrw", "arw", "orf", "rw2", "raf", "pef", "srw", "3fr", "rwl",
    "iiq", "mrw",
];

pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "ts", "m2ts", "mts", "flv", "wmv", "ogv", "3gp",
    "3g2", "mpg", "mpeg", "vob", "mxf", "f4v", "asf",
];

pub const LIVE_PHOTO_STILL_EXTS: &[&str] = &["heic", "heif", "hif", "jpg", "jpeg"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    AnimatedImage,
    RawImage,
    AppleImage,
    Video,
}

impl MediaKind {
    pub fn is_video(self) -> bool {
        matches!(self, MediaKind::Video)
    }

    pub fn is_photo(self) -> bool {
        !self.is_video()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarFilter {
    All,
    Photos,
    Videos,
    AppleAndRaw,
}

impl SidebarFilter {
    pub fn matches(self, item: &MediaItem) -> bool {
        match self {
            SidebarFilter::All => true,
            SidebarFilter::Photos => item.kind.is_photo(),
            SidebarFilter::Videos => item.kind.is_video(),
            SidebarFilter::AppleAndRaw => {
                item.is_apple || item.is_raw || item.live_video.is_some()
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct MediaItem {
    pub path: PathBuf,
    pub name: String,
    pub ext_upper: String,
    pub kind: MediaKind,
    pub is_apple: bool,
    pub is_raw: bool,
    pub live_video: Option<PathBuf>,
}

impl MediaItem {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = ext_lower(path);
        let kind = classify_ext(&ext)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let is_raw = matches!(kind, MediaKind::RawImage);
        let is_apple = matches!(kind, MediaKind::AppleImage)
            || matches!(ext.as_str(), "mov" | "m4v" | "dng" | "heic" | "heif" | "hif" | "icns");
        Some(Self {
            path: path.to_path_buf(),
            name,
            ext_upper: ext.to_ascii_uppercase(),
            kind,
            is_apple,
            is_raw,
            live_video: None,
        })
    }

    pub fn is_live_photo(&self) -> bool {
        self.live_video.is_some()
    }
}

pub fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn stem_lower(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn classify_ext(ext: &str) -> Option<MediaKind> {
    if APPLE_IMAGE_EXTS.contains(&ext) {
        Some(MediaKind::AppleImage)
    } else if RAW_IMAGE_EXTS.contains(&ext) {
        Some(MediaKind::RawImage)
    } else if ANIMATED_IMAGE_EXTS.contains(&ext) {
        Some(MediaKind::AnimatedImage)
    } else if STANDARD_IMAGE_EXTS.contains(&ext) {
        Some(MediaKind::Image)
    } else if VIDEO_EXTS.contains(&ext) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

pub fn is_supported_media(path: &Path) -> bool {
    classify_ext(&ext_lower(path)).is_some()
}

pub fn is_heif_ext(ext: &str) -> bool {
    matches!(ext, "heic" | "heif" | "hif")
}

pub fn is_raw_ext(ext: &str) -> bool {
    RAW_IMAGE_EXTS.contains(&ext)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NatToken {
    Num(u128),
    Text(String),
}

impl PartialOrd for NatToken {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for NatToken {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (NatToken::Num(a), NatToken::Num(b)) => a.cmp(b),
            (NatToken::Text(a), NatToken::Text(b)) => a.cmp(b),
            (NatToken::Num(_), NatToken::Text(_)) => Ordering::Less,
            (NatToken::Text(_), NatToken::Num(_)) => Ordering::Greater,
        }
    }
}

pub fn natural_sort_key(text: &str) -> Vec<NatToken> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_ascii_digit() {
            let mut num = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() {
                    num.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            let val = num.parse::<u128>().unwrap_or(u128::MAX);
            tokens.push(NatToken::Num(val));
        } else {
            let mut seg = String::new();
            while let Some(&c) = chars.peek() {
                if !c.is_ascii_digit() {
                    seg.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(NatToken::Text(seg.to_lowercase()));
        }
    }
    tokens
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural_sort_key(a)
        .cmp(&natural_sort_key(b))
        .then_with(|| a.cmp(b))
}

/// Discovers supported media in `target` (or its parent directory if `target` is a file).
/// Automatically pairs Apple Live Photo `.heic/.heif/.hif/.jpg/.jpeg` + `.mov` files with the
/// same case-insensitive stem into a single gallery item so filmstrips stay clean.
pub fn discover_media(target: &Path) -> (PathBuf, Vec<MediaItem>, Option<usize>) {
    let (folder, requested_file) = if target.is_dir() {
        (target.to_path_buf(), None)
    } else {
        let parent = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        (parent, Some(target.to_path_buf()))
    };

    let Ok(rd) = fs::read_dir(&folder) else {
        return (folder, Vec::new(), None);
    };

    let mut all_paths: Vec<PathBuf> = Vec::new();
    let mut mov_by_stem: HashMap<String, PathBuf> = HashMap::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = ext_lower(&path);
        if classify_ext(&ext).is_none() {
            continue;
        }
        if ext == "mov" {
            let st = stem_lower(&path);
            mov_by_stem.entry(st).or_insert_with(|| path.clone());
        }
        all_paths.push(path);
    }

    // Track stems that actually paired with a still photo so their `.mov` twin is hidden.
    // Prefer HEIC/HEIF/HIF over JPG when both share a stem with a `.mov`.
    let mut preferred_still: HashMap<String, (u8, PathBuf)> = HashMap::new();
    for p in &all_paths {
        let ext = ext_lower(p);
        if !LIVE_PHOTO_STILL_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let st = stem_lower(p);
        if !mov_by_stem.contains_key(&st) {
            continue;
        }
        let priority = if is_heif_ext(&ext) { 2 } else { 1 };
        match preferred_still.get(&st) {
            Some((cur_p, _)) if *cur_p >= priority => {}
            _ => {
                preferred_still.insert(st, (priority, p.clone()));
            }
        }
    }

    let paired_movs: HashSet<PathBuf> = preferred_still
        .keys()
        .filter_map(|st| mov_by_stem.get(st).cloned())
        .collect();

    let mut items: Vec<MediaItem> = Vec::new();
    for p in all_paths {
        if paired_movs.contains(&p) {
            continue;
        }
        let Some(mut item) = MediaItem::from_path(&p) else {
            continue;
        };
        let st = stem_lower(&p);
        if let Some((_, still_path)) = preferred_still.get(&st) {
            if still_path == &p {
                if let Some(mov_path) = mov_by_stem.get(&st) {
                    item.live_video = Some(mov_path.clone());
                    item.is_apple = true;
                }
            }
        }
        items.push(item);
    }

    items.sort_by(|a, b| natural_cmp(&a.name, &b.name));

    let selected_idx = requested_file.and_then(|req| {
        let req_canon = fs::canonicalize(&req).unwrap_or_else(|_| req.clone());
        items.iter().position(|it| {
            let it_canon = fs::canonicalize(&it.path).unwrap_or_else(|_| it.path.clone());
            if it_canon == req_canon {
                return true;
            }
            if let Some(lv) = &it.live_video {
                let lv_canon = fs::canonicalize(lv).unwrap_or_else(|_| lv.clone());
                if lv_canon == req_canon {
                    return true;
                }
            }
            false
        })
    });

    (folder, items, selected_idx)
}

#[derive(Clone, Debug, Default)]
pub struct CodecCapabilities {
    pub has_heif_dec: bool,
    pub has_heif_enc: bool,
    pub has_avif_dec: bool,
    pub has_jxl_dec: bool,
    pub has_raw_dec: bool,
    pub has_ffmpeg: bool,
    pub has_exiftool: bool,
    pub has_mpv: bool,
    pub heif_dec_bin: Option<&'static str>,
    pub raw_dec_bin: Option<&'static str>,
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn first_available(candidates: &[&'static str]) -> Option<&'static str> {
    candidates.iter().copied().find(|c| find_in_path(c).is_some())
}

pub fn codec_capabilities() -> CodecCapabilities {
    let heif_dec_bin = first_available(&["heif-dec", "heif-convert"]);
    let raw_dec_bin = first_available(&["dcraw_emu", "simple_dcraw", "dcraw"]);
    let has_ffmpeg = find_in_path("ffmpeg").is_some();
    let has_heif_enc = find_in_path("heif-enc").is_some();
    CodecCapabilities {
        has_heif_dec: heif_dec_bin.is_some() || has_ffmpeg,
        has_heif_enc,
        has_avif_dec: find_in_path("avifdec").is_some() || heif_dec_bin.is_some() || has_ffmpeg,
        has_jxl_dec: find_in_path("djxl").is_some() || has_ffmpeg,
        has_raw_dec: raw_dec_bin.is_some() || has_ffmpeg,
        has_ffmpeg,
        has_exiftool: find_in_path("exiftool").is_some(),
        has_mpv: find_in_path("mpv").is_some(),
        heif_dec_bin,
        raw_dec_bin,
    }
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/boru"))
}

pub fn cache_root_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("boru-kurtgozu");
        }
    }
    home_dir().join(".cache").join("boru-kurtgozu")
}

pub fn file_cache_key(path: &Path, extra: &str) -> String {
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let meta = fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let payload = format!("{}|{size}|{mtime}|{extra}", canon.display());
    // 64-bit FNV-1a
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in payload.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".into();
    }
    let total = secs.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
