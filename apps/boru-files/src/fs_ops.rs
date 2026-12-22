//! Core filesystem operations, sorting, archive preview, XDG Trash, smart launch & live watcher.

use std::cmp::Ordering;
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::UNIX_EPOCH;

use boru_ui_rs::helpers::{format_bytes, run_cmd_capture, spawn_detached};
use chrono::Local;
use flate2::read::GzDecoder;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tar::Archive;
use zip::ZipArchive;

pub const IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "svg", "svgz", "bmp", "gif", "ico", "icns", "apng", "heic",
    "heif", "hif", "avif", "jxl", "tif", "tiff", "dng", "cr2", "cr3", "nef", "nrw", "arw", "orf",
    "rw2", "raf", "pef", "srw", "tga", "qoi", "hdr", "exr", "ppm", "pgm", "pbm",
];
pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "ts", "m2ts", "mts", "flv", "wmv", "ogv", "3gp",
    "3g2", "mpg", "mpeg", "vob", "mxf", "f4v", "asf",
];
pub const AUDIO_EXTS: &[&str] = &["ogg", "mp3", "flac", "wav", "opus", "m4a"];
pub const ARCHIVE_EXTS: &[&str] = &[
    "zip", "7z", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "rar",
    "iso", "deb", "rpm", "cab", "boruenc", "boruvault",
];
pub const TEXT_EXTS: &[&str] = &[
    "txt", "md", "py", "sh", "bash", "zsh", "js", "ts", "json", "yaml", "yml", "toml", "ini",
    "conf", "css", "qml", "lua", "c", "cpp", "h", "hpp", "rs", "go", "html", "xml", "desktop",
    "service", "log", "csv",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortField {
    Name,
    Kind,
    Size,
    Modified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Directory,
    Image,
    Video,
    Audio,
    Archive,
    Text,
    Binary,
}

impl PreviewKind {
    pub fn label(self) -> &'static str {
        match self {
            PreviewKind::Directory => "KLASÖR",
            PreviewKind::Image => "GÖRSEL",
            PreviewKind::Video => "VİDEO",
            PreviewKind::Audio => "SES",
            PreviewKind::Archive => "ARŞİV",
            PreviewKind::Text => "METİN",
            PreviewKind::Binary => "İKİLİ",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub mtime_secs: i64,
    pub ext_upper: String,
    pub icon_name: &'static str,
}

fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn icon_name_for_path(path: &Path, is_dir: bool) -> &'static str {
    if is_dir {
        return "folder";
    }
    let low = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz"]
        .iter()
        .any(|s| low.ends_with(s))
    {
        return "package-x-generic";
    }
    let ext = ext_lower(path);
    if IMAGE_EXTS.contains(&ext.as_str()) {
        "image-x-generic"
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        "video-x-generic"
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        "audio-x-generic"
    } else if ARCHIVE_EXTS.contains(&ext.as_str()) {
        "package-x-generic"
    } else if TEXT_EXTS.contains(&ext.as_str()) {
        "text-x-generic"
    } else if ext == "exe" || ext == "msi" || ext == "appimage" {
        "application-x-executable"
    } else if ext == "pdf" {
        "application-pdf"
    } else {
        "text-x-preview"
    }
}

pub fn list_directory_entries(
    dir: &Path,
    show_hidden: bool,
    sort_field: SortField,
    sort_order: SortOrder,
) -> Result<Vec<FileEntry>, String> {
    let rd = fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().to_string();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = item.path();
        let sym_meta = fs::symlink_metadata(&path).ok();
        let is_symlink = sym_meta.as_ref().map(|m| m.file_type().is_symlink()).unwrap_or(false);
        let follow_meta = fs::metadata(&path).ok().or_else(|| sym_meta.clone());
        let is_dir = follow_meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = if is_dir {
            0
        } else {
            follow_meta.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        let mtime_secs = follow_meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let ext_upper = if is_dir {
            "KLASÖR".into()
        } else {
            let e = ext_lower(&path);
            if e.is_empty() {
                "DOSYA".into()
            } else {
                e.to_ascii_uppercase().chars().take(6).collect()
            }
        };
        let icon_name = icon_name_for_path(&path, is_dir);
        entries.push(FileEntry {
            name,
            path,
            is_dir,
            is_symlink,
            size,
            mtime_secs,
            ext_upper,
            icon_name,
        });
    }
    sort_entries(&mut entries, sort_field, sort_order);
    Ok(entries)
}

pub fn sort_entries(entries: &mut [FileEntry], field: SortField, order: SortOrder) {
    entries.sort_by(|a, b| {
        // Directories always grouped before files
        match b.is_dir.cmp(&a.is_dir) {
            Ordering::Equal => {
                let cmp = match field {
                    SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                    SortField::Kind => a
                        .ext_upper
                        .cmp(&b.ext_upper)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                    SortField::Size => a
                        .size
                        .cmp(&b.size)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                    SortField::Modified => a
                        .mtime_secs
                        .cmp(&b.mtime_secs)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                };
                match order {
                    SortOrder::Asc => cmp,
                    SortOrder::Desc => cmp.reverse(),
                }
            }
            other => other,
        }
    });
}

pub fn detect_preview_kind(path: &Path) -> PreviewKind {
    if path.is_dir() {
        return PreviewKind::Directory;
    }
    let low = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz"]
        .iter()
        .any(|s| low.ends_with(s))
    {
        return PreviewKind::Archive;
    }
    let ext = ext_lower(path);
    if IMAGE_EXTS.contains(&ext.as_str()) {
        return PreviewKind::Image;
    }
    if VIDEO_EXTS.contains(&ext.as_str()) {
        return PreviewKind::Video;
    }
    if AUDIO_EXTS.contains(&ext.as_str()) {
        return PreviewKind::Audio;
    }
    if ARCHIVE_EXTS.contains(&ext.as_str()) {
        return PreviewKind::Archive;
    }
    if TEXT_EXTS.contains(&ext.as_str()) {
        return PreviewKind::Text;
    }
    if let Ok(mut fh) = File::open(path) {
        let mut buf = [0u8; 2048];
        if let Ok(n) = fh.read(&mut buf) {
            if !buf[..n].contains(&0u8) {
                return PreviewKind::Text;
            }
        }
    }
    PreviewKind::Binary
}

pub fn read_archive_preview_lines(path: &Path, limit: usize) -> Vec<String> {
    let low = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if low.ends_with(".zip") {
        if let Ok(f) = File::open(path) {
            if let Ok(mut zf) = ZipArchive::new(f) {
                let mut lines = Vec::new();
                for i in 0..zf.len().min(limit) {
                    if let Ok(entry) = zf.by_index(i) {
                        lines.push(format!("{} ({})", entry.name(), format_bytes(entry.size())));
                    }
                }
                if !lines.is_empty() {
                    return lines;
                }
            }
        }
    } else if low.ends_with(".tar.gz") || low.ends_with(".tgz") {
        if let Ok(f) = File::open(path) {
            let dec = GzDecoder::new(f);
            let mut ar = Archive::new(dec);
            if let Ok(entries) = ar.entries() {
                let lines: Vec<String> = entries
                    .flatten()
                    .take(limit)
                    .map(|e| {
                        let p = e.path().map(|x| x.display().to_string()).unwrap_or_default();
                        format!("{p} ({})", format_bytes(e.size()))
                    })
                    .collect();
                if !lines.is_empty() {
                    return lines;
                }
            }
        }
    } else if low.ends_with(".tar") {
        if let Ok(f) = File::open(path) {
            let mut ar = Archive::new(f);
            if let Ok(entries) = ar.entries() {
                let lines: Vec<String> = entries
                    .flatten()
                    .take(limit)
                    .map(|e| {
                        let p = e.path().map(|x| x.display().to_string()).unwrap_or_default();
                        format!("{p} ({})", format_bytes(e.size()))
                    })
                    .collect();
                if !lines.is_empty() {
                    return lines;
                }
            }
        }
    }

    let pstr = path.display().to_string();
    if let Ok(out) = run_cmd_capture("7z", &["l", "-ba", &pstr]) {
        let lines: Vec<String> = out.lines().take(limit).map(String::from).collect();
        if !lines.is_empty() {
            return lines;
        }
    }
    if low.ends_with(".tar.zst") {
        if let Ok(out) = run_cmd_capture("tar", &["--zstd", "-tf", &pstr]) {
            let lines: Vec<String> = out.lines().take(limit).map(String::from).collect();
            if !lines.is_empty() {
                return lines;
            }
        }
    }
    vec!["Arşiv içeriği önizlenemedi; Arşiv Yöneticisi ile açabilirsiniz.".into()]
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn trash_files_dir() -> PathBuf {
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"));
    data.join("Trash").join("files")
}

pub fn move_to_trash(paths: &[PathBuf]) -> Result<String, String> {
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"));
    let t_files = data.join("Trash").join("files");
    let t_info = data.join("Trash").join("info");
    fs::create_dir_all(&t_files).map_err(|e| e.to_string())?;
    fs::create_dir_all(&t_info).map_err(|e| e.to_string())?;

    let mut moved = 0usize;
    for p in paths {
        if !p.exists() && !p.is_symlink() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Geçersiz dosya adı".to_string())?;
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        let mut target = t_files.join(name);
        let mut counter = 1usize;
        while target.exists() {
            let candidate = if ext.is_empty() {
                format!("{stem}_{counter}")
            } else {
                format!("{stem}_{counter}.{ext}")
            };
            target = t_files.join(candidate);
            counter += 1;
        }
        let final_name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(name)
            .to_string();
        if let Err(_rename_err) = fs::rename(p, &target) {
            copy_recursive(p, &target)?;
            if p.is_dir() && !p.is_symlink() {
                fs::remove_dir_all(p).map_err(|e| e.to_string())?;
            } else {
                fs::remove_file(p).map_err(|e| e.to_string())?;
            }
        }
        let encoded_path = percent_encode_path(&p.display().to_string());
        let stamp = Local::now().format("%Y-%m-%dT%H:%M:%S");
        let info_txt = format!("[Trash Info]\nPath={encoded_path}\nDeletionDate={stamp}\n");
        let info_path = t_info.join(format!("{final_name}.trashinfo"));
        let _ = fs::write(info_path, info_txt);
        moved += 1;
    }
    Ok(format!("{moved} öğe çöp kutusuna taşındı."))
}

pub fn copy_or_move_paths(srcs: &[PathBuf], dest_dir: &Path, cut: bool) -> Result<String, String> {
    if !dest_dir.is_dir() {
        return Err("Hedef klasör bulunamadı.".into());
    }
    let dest_canon = fs::canonicalize(dest_dir).unwrap_or_else(|_| dest_dir.to_path_buf());
    let mut done = 0usize;

    for src in srcs {
        if !src.exists() && !src.is_symlink() {
            continue;
        }
        let src_canon = fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
        if src_canon.is_dir() && (dest_canon == src_canon || dest_canon.starts_with(&src_canon)) {
            return Err(format!(
                "'{}' kendi içine kopyalanamaz veya taşınamaz.",
                src.file_name().and_then(|n| n.to_str()).unwrap_or("klasör")
            ));
        }

        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Geçersiz kaynak adı".to_string())?;
        if cut && src.parent().map(|p| fs::canonicalize(p).ok()) == Some(Some(dest_canon.clone())) {
            continue;
        }

        let mut target = dest_dir.join(name);
        if target.exists() {
            let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("");
            let mut idx = 1usize;
            while target.exists() {
                let candidate = if ext.is_empty() {
                    format!("{stem}_kopya{idx}")
                } else {
                    format!("{stem}_kopya{idx}.{ext}")
                };
                target = dest_dir.join(candidate);
                idx += 1;
            }
        }

        if cut {
            if fs::rename(src, &target).is_err() {
                copy_recursive(src, &target)?;
                if src.is_dir() && !src.is_symlink() {
                    fs::remove_dir_all(src).map_err(|e| e.to_string())?;
                } else {
                    fs::remove_file(src).map_err(|e| e.to_string())?;
                }
            }
        } else {
            copy_recursive(src, &target)?;
        }
        done += 1;
    }

    let verb = if cut { "taşındı" } else { "kopyalandı" };
    Ok(format!("{done} öğe {verb}."))
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        let link = fs::read_link(src).map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(link, dst).map_err(|e| e.to_string())?;
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            copy_recursive(&child_src, &child_dst)?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ()).map_err(|e| e.to_string())
    }
}

pub fn open_file_smart(path: &Path) {
    let pstr = path.display().to_string();
    let low = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = ext_lower(path);

    let (bin, args): (&str, Vec<String>) = if IMAGE_EXTS.contains(&ext.as_str()) || VIDEO_EXTS.contains(&ext.as_str()) {
        ("boru-kurtgozu", vec![pstr])
    } else if ARCHIVE_EXTS.contains(&ext.as_str())
        || [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"]
            .iter()
            .any(|s| low.ends_with(s))
    {
        ("boru-archive", vec![pstr])
    } else if TEXT_EXTS.contains(&ext.as_str()) {
        ("boru-pad", vec![pstr])
    } else if ext == "exe" {
        ("boru-win", vec!["run".into(), pstr])
    } else if ext == "msi" {
        ("boru-win", vec!["install".into(), pstr])
    } else {
        ("xdg-open", vec![pstr])
    };
    let _ = spawn_detached(bin, &args, None);
}

pub fn parse_uri_list(raw: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        if let Some(rest) = s.strip_prefix("file://") {
            let clean = rest.strip_prefix("localhost").unwrap_or(rest);
            let decoded = percent_decode(clean);
            out.push(PathBuf::from(decoded));
        } else if s.starts_with('/') {
            out.push(PathBuf::from(s));
        }
    }
    out
}

fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub struct DirWatcher {
    watcher: Option<RecommendedWatcher>,
    watched: Option<PathBuf>,
    pub rx: Receiver<()>,
}

impl DirWatcher {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            if res.is_ok() {
                let _ = tx.send(());
            }
        })
        .ok();
        Self {
            watcher,
            watched: None,
            rx,
        }
    }

    pub fn watch(&mut self, dir: &Path) {
        let Some(ref mut w) = self.watcher else {
            return;
        };
        if let Some(prev) = self.watched.take() {
            let _ = w.unwatch(&prev);
        }
        if dir.is_dir() && w.watch(dir, RecursiveMode::NonRecursive).is_ok() {
            self.watched = Some(dir.to_path_buf());
        }
    }
}

impl Default for DirWatcher {
    fn default() -> Self {
        Self::new()
    }
}
