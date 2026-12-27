//! Multi-format archive engine with O(1)/metadata pre-extraction size detection,
//! Zip-Slip/symlink/Zip-Bomb security gates, selective extraction, AES-256 ZIP/7z, and multi-parent tar.zst.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use tar::{Archive, Builder};
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::crypto::{inspect_boruenc_header, BoruKeyMode};
use crate::tree::{normalize_rel_path, ArchiveEntry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarBz2,
    TarXz,
    TarZst,
    Gz,
    Bz2,
    Xz,
    Zst,
    Iso,
    Deb,
    Rpm,
    Cab,
    BoruEnc,
    BoruVault,
    Unknown,
}

impl ArchiveFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::SevenZ => "7Z",
            Self::Rar => "RAR",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarBz2 => "TAR.BZ2",
            Self::TarXz => "TAR.XZ",
            Self::TarZst => "TAR.ZST",
            Self::Gz => "GZ",
            Self::Bz2 => "BZ2",
            Self::Xz => "XZ",
            Self::Zst => "ZST",
            Self::Iso => "ISO",
            Self::Deb => "DEB",
            Self::Rpm => "RPM",
            Self::Cab => "CAB",
            Self::BoruEnc => "BORUENC",
            Self::BoruVault => "BORUVAULT",
            Self::Unknown => "BİLİNMEYEN",
        }
    }

    pub fn detect(path: &Path) -> Self {
        let low = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        for (ext, fmt) in [
            (".tar.gz", Self::TarGz),
            (".tgz", Self::TarGz),
            (".tar.bz2", Self::TarBz2),
            (".tbz2", Self::TarBz2),
            (".tar.xz", Self::TarXz),
            (".txz", Self::TarXz),
            (".tar.zst", Self::TarZst),
            (".tzst", Self::TarZst),
            (".boruenc", Self::BoruEnc),
            (".boruvault", Self::BoruVault),
            (".tar", Self::Tar),
            (".zip", Self::Zip),
            (".7z", Self::SevenZ),
            (".rar", Self::Rar),
            (".gz", Self::Gz),
            (".bz2", Self::Bz2),
            (".xz", Self::Xz),
            (".zst", Self::Zst),
            (".iso", Self::Iso),
            (".deb", Self::Deb),
            (".rpm", Self::Rpm),
            (".cab", Self::Cab),
        ] {
            if low.ends_with(ext) {
                return fmt;
            }
        }
        Self::Unknown
    }

    pub fn supports_modify(self) -> bool {
        matches!(
            self,
            Self::Zip | Self::SevenZ | Self::Tar | Self::TarGz | Self::TarZst
        )
    }
}

#[derive(Clone, Debug)]
pub struct ArchiveSummary {
    pub path: PathBuf,
    pub format: ArchiveFormat,
    pub archive_size: u64,
    pub uncompressed_size: Option<u64>,
    pub savings_percent: Option<f64>,
    pub entry_count: usize,
    pub file_count: usize,
    pub is_encrypted: bool,
    pub zip_bomb_warning: Option<String>,
    pub entries: Vec<ArchiveEntry>,
}

/// Strictly reject path traversal (`..`), absolute paths, NUL bytes, and Windows drive prefixes.
pub fn validate_entry_path(raw: &str) -> Result<PathBuf, String> {
    if raw.contains('\0') {
        return Err("Güvensiz arşiv yolu (NUL bayt) engellendi.".into());
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("Mutlak arşiv yolu engellendi: {raw}"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!("Windows sürücü önekli yol engellendi: {raw}"));
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(part) => clean.push(part),
            Component::ParentDir => {
                return Err(format!("Güvensiz dizin aşma yolu (..) engellendi: {raw}"));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("Güvensiz kök yolu engellendi: {raw}"));
            }
        }
    }
    Ok(clean)
}

/// Detect potential decompression bombs before extraction.
pub fn check_zip_bomb(archive_size: u64, uncompressed: u64, entry_count: usize) -> Option<String> {
    const MB100: u64 = 100 * 1024 * 1024;
    const GB50: u64 = 50 * 1024 * 1024 * 1024;

    if archive_size > 0 && uncompressed >= MB100 {
        let ratio = uncompressed / archive_size;
        if ratio >= 100 {
            return Some(format!(
                "Zip-Bomb uyarısı: Sıkıştırma oranı yaklaşık {ratio}x (Açık boyut çok yüksek)."
            ));
        }
    }
    if uncompressed >= GB50 {
        return Some("Zip-Bomb uyarısı: Toplam açık boyut 50 GB sınırını aşıyor.".into());
    }
    if entry_count >= 200_000 {
        return Some(format!(
            "Zip-Bomb uyarısı: Arşivde aşırı sayıda öğe var ({entry_count})."
        ));
    }
    None
}

/// Pure-Rust O(1) Zstd frame header parser returning exact uncompressed content size when recorded.
pub fn read_zstd_content_size(path: &Path) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).ok()?;
    if u32::from_le_bytes(magic) != 0xFD2F_B528 {
        return None;
    }
    let mut fhd = [0u8; 1];
    f.read_exact(&mut fhd).ok()?;
    let d = fhd[0];
    let fcs_flag = (d >> 6) & 0x03;
    let single_segment = ((d >> 5) & 0x01) != 0;
    let dict_flag = d & 0x03;

    if !single_segment {
        let mut wd = [0u8; 1];
        f.read_exact(&mut wd).ok()?;
    }
    let dict_bytes = match dict_flag {
        0 => 0usize,
        1 => 1usize,
        2 => 2usize,
        _ => 4usize,
    };
    if dict_bytes > 0 {
        f.seek(SeekFrom::Current(dict_bytes as i64)).ok()?;
    }
    match fcs_flag {
        0 => {
            if single_segment {
                let mut b = [0u8; 1];
                f.read_exact(&mut b).ok()?;
                Some(b[0] as u64)
            } else {
                None
            }
        }
        1 => {
            let mut b = [0u8; 2];
            f.read_exact(&mut b).ok()?;
            Some(u16::from_le_bytes(b) as u64 + 256)
        }
        2 => {
            let mut b = [0u8; 4];
            f.read_exact(&mut b).ok()?;
            Some(u32::from_le_bytes(b) as u64)
        }
        _ => {
            let mut b = [0u8; 8];
            f.read_exact(&mut b).ok()?;
            Some(u64::from_le_bytes(b))
        }
    }
}

/// O(1) GZIP ISIZE trailer reader (exact uncompressed size modulo 2^32, verified by stream if < 16 MiB).
pub fn read_gzip_uncompressed_size(path: &Path) -> Option<u64> {
    let meta = fs::metadata(path).ok()?;
    let file_len = meta.len();
    if file_len < 18 {
        return None;
    }
    if file_len <= 16 * 1024 * 1024 {
        if let Ok(f) = File::open(path) {
            let mut dec = GzDecoder::new(f);
            let mut buf = [0u8; 32 * 1024];
            let mut total = 0u64;
            let mut ok = true;
            loop {
                match dec.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => total = total.saturating_add(n as u64),
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                return Some(total);
            }
        }
    }
    let mut f = File::open(path).ok()?;
    f.seek(SeekFrom::End(-4)).ok()?;
    let mut isize_b = [0u8; 4];
    f.read_exact(&mut isize_b).ok()?;
    Some(u32::from_le_bytes(isize_b) as u64)
}

fn read_xz_uncompressed_size(path: &Path) -> Option<u64> {
    let out = Command::new("xz")
        .args(["--robot", "--list"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    for line in txt.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if (cols.first() == Some(&"totals") || cols.first() == Some(&"file")) && cols.len() >= 5 {
            if let Ok(val) = cols[4].parse::<u64>() {
                return Some(val);
            }
        }
    }
    None
}

fn has_tool(name: &str) -> bool {
    Command::new("which")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        || Path::new(&format!("/usr/bin/{name}")).is_file()
        || Path::new(&format!("/usr/local/bin/{name}")).is_file()
}

fn sevenz_bin() -> Option<&'static str> {
    if has_tool("7z") {
        Some("7z")
    } else if has_tool("7zz") {
        Some("7zz")
    } else {
        None
    }
}

pub fn inspect_archive(path: &Path, password: Option<&str>) -> Result<ArchiveSummary, String> {
    if !path.is_file() {
        return Err(format!("Dosya bulunamadı: {}", path.display()));
    }
    let format = ArchiveFormat::detect(path);
    let archive_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    let (entries, known_uncompressed, is_encrypted) = match format {
        ArchiveFormat::BoruEnc => {
            let info = inspect_boruenc_header(path)?;
            let mode_txt = match info.key_mode {
                BoruKeyMode::Universal => "Evrensel",
                BoruKeyMode::DeviceBound => "Cihaza Kilitli",
            };
            let entry = ArchiveEntry {
                name: format!(
                    "{} ({mode_txt})",
                    path.file_name().and_then(|n| n.to_str()).unwrap_or("şifreli")
                ),
                size: info.file_size,
                packed: info.file_size,
                is_dir: false,
                is_symlink: false,
                is_encrypted: true,
                modified: format!("ID:{}", &info.key_fingerprint_hex[..8]),
            };
            (vec![entry], Some(info.file_size), true)
        }
        ArchiveFormat::Zip => list_zip(path)?,
        ArchiveFormat::Tar => list_tar_stream(File::open(path).map_err(|e| e.to_string())?)?,
        ArchiveFormat::TarGz => {
            let f = File::open(path).map_err(|e| e.to_string())?;
            list_tar_stream(GzDecoder::new(f))?
        }
        ArchiveFormat::TarZst => {
            let f = File::open(path).map_err(|e| e.to_string())?;
            let dec = zstd::stream::Decoder::new(f).map_err(|e| format!("Zstd hatası: {e}"))?;
            list_tar_stream(dec)?
        }
        ArchiveFormat::TarBz2 => list_tar_cli(path, &["-jtvf"])?,
        ArchiveFormat::TarXz => list_tar_cli(path, &["-Jtvf"])?,
        ArchiveFormat::SevenZ
        | ArchiveFormat::Iso
        | ArchiveFormat::Deb
        | ArchiveFormat::Rpm
        | ArchiveFormat::Cab => list_7z(path, password)?,
        ArchiveFormat::Rar => {
            if sevenz_bin().is_some() {
                match list_7z(path, password) {
                    Ok(res) => res,
                    Err(_) if has_tool("unrar") => list_unrar_lt(path, password)?,
                    Err(e) => return Err(e),
                }
            } else if has_tool("unrar") {
                list_unrar_lt(path, password)?
            } else {
                return Err("RAR dosyaları için 7z veya unrar kurulu değil.".into());
            }
        }
        ArchiveFormat::Zst => {
            let u = read_zstd_content_size(path).or_else(|| read_zstd_cli_size(path));
            let base = strip_single_ext(path, ".zst");
            let e = ArchiveEntry {
                name: base,
                size: u.unwrap_or(0),
                packed: archive_size,
                is_dir: false,
                is_symlink: false,
                is_encrypted: false,
                modified: String::new(),
            };
            (vec![e], u, false)
        }
        ArchiveFormat::Gz => {
            let u = read_gzip_uncompressed_size(path);
            let base = strip_single_ext(path, ".gz");
            let e = ArchiveEntry {
                name: base,
                size: u.unwrap_or(0),
                packed: archive_size,
                is_dir: false,
                is_symlink: false,
                is_encrypted: false,
                modified: String::new(),
            };
            (vec![e], u, false)
        }
        ArchiveFormat::Xz => {
            let u = read_xz_uncompressed_size(path);
            let base = strip_single_ext(path, ".xz");
            let e = ArchiveEntry {
                name: base,
                size: u.unwrap_or(0),
                packed: archive_size,
                is_dir: false,
                is_symlink: false,
                is_encrypted: false,
                modified: String::new(),
            };
            (vec![e], u, false)
        }
        ArchiveFormat::Bz2 => {
            let u = read_bz2_bounded_size(path);
            let base = strip_single_ext(path, ".bz2");
            let e = ArchiveEntry {
                name: base,
                size: u.unwrap_or(0),
                packed: archive_size,
                is_dir: false,
                is_symlink: false,
                is_encrypted: false,
                modified: String::new(),
            };
            (vec![e], u, false)
        }
        ArchiveFormat::BoruVault => {
            return Err("Bu bir BörüOS şifreli disk kasası (.boruvault). Sol menüden 'Disk & Kasa' sekmesinde açın.".into());
        }
        ArchiveFormat::Unknown => {
            // Try 7z fallback for unknown extensions
            if sevenz_bin().is_some() {
                list_7z(path, password)?
            } else {
                return Err(format!("Desteklenmeyen arşiv biçimi: {}", path.display()));
            }
        }
    };

    let file_count = entries.iter().filter(|e| !e.is_dir).count();

    let uncompressed_size = known_uncompressed.or_else(|| {
        if entries.is_empty() {
            Some(0)
        } else {
            let sum: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            Some(sum)
        }
    });

    let savings_percent = uncompressed_size.and_then(|u| {
        if u == 0 {
            None
        } else {
            Some(((1.0 - (archive_size as f64 / u as f64)) * 100.0).clamp(-999.0, 99.9))
        }
    });

    let zip_bomb_warning = uncompressed_size
        .and_then(|u| check_zip_bomb(archive_size, u, entries.len()));

    Ok(ArchiveSummary {
        path: path.to_path_buf(),
        format,
        archive_size,
        uncompressed_size,
        savings_percent,
        entry_count: entries.len(),
        file_count,
        is_encrypted,
        zip_bomb_warning,
        entries,
    })
}

fn strip_single_ext(path: &Path, ext: &str) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("dosya");
    let low = name.to_ascii_lowercase();
    if low.ends_with(ext) && name.len() > ext.len() {
        name[..name.len() - ext.len()].to_string()
    } else {
        format!("{name}.out")
    }
}

fn read_zstd_cli_size(path: &Path) -> Option<u64> {
    let out = Command::new("zstd")
        .args(["-lv"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    for line in txt.lines() {
        if line.contains("Decompressed Size:") {
            let digits: String = line.chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(v) = digits.parse::<u64>() {
                return Some(v);
            }
        }
    }
    None
}

fn read_bz2_bounded_size(path: &Path) -> Option<u64> {
    let len = fs::metadata(path).ok()?.len();
    if len > 16 * 1024 * 1024 || !has_tool("bzip2") {
        return None;
    }
    let mut child = Command::new("bzip2")
        .args(["-dc"])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    while let Ok(n) = stdout.read(&mut buf) {
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
    }
    let status = child.wait().ok()?;
    if status.success() {
        Some(total)
    } else {
        None
    }
}

fn list_zip(path: &Path) -> Result<(Vec<ArchiveEntry>, Option<u64>, bool), String> {
    let file = File::open(path).map_err(|e| format!("ZIP açılamadı: {e}"))?;
    let mut za = ZipArchive::new(file).map_err(|e| format!("ZIP okunamadı: {e}"))?;
    let mut entries = Vec::with_capacity(za.len());
    let mut total_uncomp = 0u64;
    let mut any_enc = false;

    for i in 0..za.len() {
        let info = za
            .by_index_raw(i)
            .map_err(|e| format!("ZIP öğe hatası: {e}"))?;
        let name = normalize_rel_path(info.name());
        if name.is_empty() {
            continue;
        }
        let is_dir = info.is_dir();
        let is_sym = info
            .unix_mode()
            .map(|m| (m & 0o170000) == 0o120000)
            .unwrap_or(false);
        let enc = info.encrypted();
        if enc {
            any_enc = true;
        }
        let modified = info
            .last_modified()
            .map(|dt| {
                format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    dt.year(),
                    dt.month(),
                    dt.day(),
                    dt.hour(),
                    dt.minute()
                )
            })
            .unwrap_or_default();
        if !is_dir {
            total_uncomp = total_uncomp.saturating_add(info.size());
        }
        entries.push(ArchiveEntry {
            name,
            size: info.size(),
            packed: info.compressed_size(),
            is_dir,
            is_symlink: is_sym,
            is_encrypted: enc,
            modified,
        });
    }
    Ok((entries, Some(total_uncomp), any_enc))
}

fn list_tar_stream<R: Read>(reader: R) -> Result<(Vec<ArchiveEntry>, Option<u64>, bool), String> {
    let mut ar = Archive::new(reader);
    let mut entries = Vec::new();
    let mut total_uncomp = 0u64;

    for item in ar.entries().map_err(|e| format!("TAR okunamadı: {e}"))? {
        let entry = item.map_err(|e| format!("TAR girişi hatası: {e}"))?;
        let raw_path = entry
            .path()
            .map_err(|e| format!("TAR yolu hatası: {e}"))?
            .to_string_lossy()
            .into_owned();
        let name = normalize_rel_path(&raw_path);
        if name.is_empty() {
            continue;
        }
        let header = entry.header();
        let etype = header.entry_type();
        let is_dir = etype.is_dir();
        let is_sym = etype.is_symlink() || etype.is_hard_link();
        let size = header.size().unwrap_or(0);
        let modified = header
            .mtime()
            .ok()
            .and_then(|ts| chrono::DateTime::from_timestamp(ts as i64, 0))
            .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        if !is_dir {
            total_uncomp = total_uncomp.saturating_add(size);
        }
        entries.push(ArchiveEntry {
            name,
            size,
            packed: size,
            is_dir,
            is_symlink: is_sym,
            is_encrypted: false,
            modified,
        });
    }
    Ok((entries, Some(total_uncomp), false))
}

fn list_tar_cli(path: &Path, flags: &[&str]) -> Result<(Vec<ArchiveEntry>, Option<u64>, bool), String> {
    let mut cmd = Command::new("tar");
    for f in flags {
        cmd.arg(f);
    }
    let out = cmd
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("tar çalıştırılamadı: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    let mut entries = Vec::new();
    let mut total_uncomp = 0u64;
    for line in txt.lines() {
        let parts: Vec<&str> = line.splitn(6, char::is_whitespace)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.len() >= 6 {
            let mode = parts[0];
            let size = parts[2].parse::<u64>().unwrap_or(0);
            let is_dir = mode.starts_with('d');
            let is_sym = mode.starts_with('l');
            let modified = format!("{} {}", parts[3], parts[4]);
            let name_raw = parts[5].split(" -> ").next().unwrap_or(parts[5]);
            let name = normalize_rel_path(name_raw);
            if !name.is_empty() {
                if !is_dir {
                    total_uncomp = total_uncomp.saturating_add(size);
                }
                entries.push(ArchiveEntry {
                    name,
                    size,
                    packed: size,
                    is_dir,
                    is_symlink: is_sym,
                    is_encrypted: false,
                    modified,
                });
            }
        }
    }
    Ok((entries, Some(total_uncomp), false))
}

fn list_7z(path: &Path, password: Option<&str>) -> Result<(Vec<ArchiveEntry>, Option<u64>, bool), String> {
    let bin = sevenz_bin().ok_or_else(|| "7zip (7z) kurulu değil.".to_string())?;
    let mut cmd = Command::new(bin);
    cmd.args(["l", "-slt", "-y"]);
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
    cmd.arg(path).stdin(Stdio::null());
    let out = cmd.output().map_err(|e| format!("7z çalıştırılamadı: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        let low_err = stderr.to_ascii_lowercase();
        if low_err.contains("wrong password") || low_err.contains("password") {
            return Err("Şifreli arşiv: açmak için doğru parolayı girin.".into());
        }
        return Err(stderr.trim().to_string());
    }

    let archive_path_str = path.to_string_lossy();
    let mut entries = Vec::new();
    let mut total_uncomp = 0u64;
    let mut any_enc = false;

    let mut in_entries = false;
    let mut cur_name = String::new();
    let mut cur_size = 0u64;
    let mut cur_packed = 0u64;
    let mut cur_dir = false;
    let mut cur_sym = false;
    let mut cur_enc = false;
    let mut cur_mod = String::new();

    for line in stdout.lines().chain(std::iter::once("")) {
        let s = line.trim();
        if s.starts_with("----------") {
            in_entries = true;
            continue;
        }
        if !in_entries {
            continue;
        }
        if s.is_empty() {
            if !cur_name.is_empty() && cur_name != archive_path_str {
                let norm = normalize_rel_path(&cur_name);
                if !norm.is_empty() {
                    if !cur_dir {
                        total_uncomp = total_uncomp.saturating_add(cur_size);
                    }
                    if cur_enc {
                        any_enc = true;
                    }
                    entries.push(ArchiveEntry {
                        name: norm,
                        size: cur_size,
                        packed: cur_packed,
                        is_dir: cur_dir,
                        is_symlink: cur_sym,
                        is_encrypted: cur_enc,
                        modified: cur_mod.clone(),
                    });
                }
            }
            cur_name.clear();
            cur_size = 0;
            cur_packed = 0;
            cur_dir = false;
            cur_sym = false;
            cur_enc = false;
            cur_mod.clear();
            continue;
        }
        if let Some((k, v)) = s.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            match key {
                "Path" => cur_name = val.to_string(),
                "Size" => cur_size = val.parse::<u64>().unwrap_or(0),
                "Packed Size" => cur_packed = val.parse::<u64>().unwrap_or(0),
                "Folder" => cur_dir = val == "+",
                "Encrypted" => cur_enc = val == "+",
                "Symbolic Link" => cur_sym = !val.is_empty(),
                "Modified" => cur_mod = val.chars().take(16).collect(),
                _ => {}
            }
        }
    }

    Ok((entries, Some(total_uncomp), any_enc))
}

fn list_unrar_lt(path: &Path, password: Option<&str>) -> Result<(Vec<ArchiveEntry>, Option<u64>, bool), String> {
    let mut cmd = Command::new("unrar");
    cmd.arg("lt");
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p-");
    }
    cmd.arg(path).stdin(Stdio::null());
    let out = cmd.output().map_err(|e| format!("unrar çalıştırılamadı: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    let mut entries = Vec::new();
    let mut total_uncomp = 0u64;
    let mut any_enc = false;

    let mut cur_name = String::new();
    let mut cur_size = 0u64;
    let mut cur_packed = 0u64;
    let mut cur_dir = false;
    let mut cur_enc = false;
    let mut cur_mod = String::new();

    for line in txt.lines().chain(std::iter::once("")) {
        let s = line.trim();
        if s.is_empty() {
            if !cur_name.is_empty() {
                let norm = normalize_rel_path(&cur_name);
                if !norm.is_empty() {
                    if !cur_dir {
                        total_uncomp = total_uncomp.saturating_add(cur_size);
                    }
                    if cur_enc {
                        any_enc = true;
                    }
                    entries.push(ArchiveEntry {
                        name: norm,
                        size: cur_size,
                        packed: cur_packed,
                        is_dir: cur_dir,
                        is_symlink: false,
                        is_encrypted: cur_enc,
                        modified: cur_mod.clone(),
                    });
                }
            }
            cur_name.clear();
            cur_size = 0;
            cur_packed = 0;
            cur_dir = false;
            cur_enc = false;
            cur_mod.clear();
            continue;
        }
        if let Some((k, v)) = s.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            match key {
                "Name" => cur_name = val.to_string(),
                "Type" => cur_dir = val.eq_ignore_ascii_case("Directory"),
                "Size" => cur_size = val.parse::<u64>().unwrap_or(0),
                "Packed size" => cur_packed = val.parse::<u64>().unwrap_or(0),
                "mtime" => cur_mod = val.chars().take(16).collect(),
                "Flags" => cur_enc = val.to_ascii_lowercase().contains("encrypted"),
                _ => {}
            }
        }
    }
    Ok((entries, Some(total_uncomp), any_enc))
}

fn compute_target_dir(archive_path: &Path, dest_dir: &Path, entries: &[ArchiveEntry], smart_subdir: bool) -> PathBuf {
    if !smart_subdir || entries.is_empty() {
        return dest_dir.to_path_buf();
    }
    let mut tops = HashSet::new();
    for e in entries {
        let norm = normalize_rel_path(&e.name);
        if let Some(first) = norm.split('/').next().filter(|s| !s.is_empty()) {
            tops.insert(first.to_string());
        }
    }
    if tops.len() > 1 || (entries.len() == 1 && !entries[0].is_dir) {
        let stem = strip_archive_stem(archive_path);
        dest_dir.join(stem)
    } else {
        dest_dir.to_path_buf()
    }
}

pub fn strip_archive_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("arsiv");
    let low = name.to_ascii_lowercase();
    for ext in [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".txz", ".tzst", ".zip",
        ".7z", ".rar", ".tar", ".iso", ".deb", ".rpm", ".cab", ".gz", ".bz2", ".xz", ".zst",
    ] {
        if low.ends_with(ext) && name.len() > ext.len() {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("arsiv")
        .to_string()
}

fn matches_selection(entry_name: &str, selected: Option<&HashSet<String>>) -> bool {
    let Some(sel) = selected else {
        return true;
    };
    let norm = normalize_rel_path(entry_name);
    if sel.contains(&norm) {
        return true;
    }
    for prefix in sel {
        let p = normalize_rel_path(prefix);
        if !p.is_empty() && norm.starts_with(&format!("{p}/")) {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
pub fn extract_archive(
    archive_path: &Path,
    dest_dir: &Path,
    smart_subdir: bool,
    selected_entries: Option<&[String]>,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<PathBuf, String> {
    let summary = inspect_archive(archive_path, password)?;
    // Pre-extraction security check across ALL entries
    for e in &summary.entries {
        validate_entry_path(&e.name)?;
    }

    let sel_set: Option<HashSet<String>> = selected_entries.map(|slice| {
        slice.iter().map(|s| normalize_rel_path(s)).collect()
    });
    let target_dir = if sel_set.is_some() {
        dest_dir.to_path_buf()
    } else {
        compute_target_dir(archive_path, dest_dir, &summary.entries, smart_subdir)
    };
    fs::create_dir_all(&target_dir).map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;
    let target_canon = fs::canonicalize(&target_dir)
        .map_err(|e| format!("Hedef yol çözümlenemedi: {e}"))?;

    match summary.format {
        ArchiveFormat::Zip => extract_zip_safe(
            archive_path,
            &target_canon,
            sel_set.as_ref(),
            password,
            cancel,
            progress,
        )?,
        ArchiveFormat::Tar => extract_tar_stream(
            File::open(archive_path).map_err(|e| e.to_string())?,
            &target_canon,
            sel_set.as_ref(),
            cancel,
            progress,
        )?,
        ArchiveFormat::TarGz => {
            let f = File::open(archive_path).map_err(|e| e.to_string())?;
            extract_tar_stream(
                GzDecoder::new(f),
                &target_canon,
                sel_set.as_ref(),
                cancel,
                progress,
            )?
        }
        ArchiveFormat::TarZst => {
            let f = File::open(archive_path).map_err(|e| e.to_string())?;
            let dec = zstd::stream::Decoder::new(f).map_err(|e| format!("Zstd hatası: {e}"))?;
            extract_tar_stream(dec, &target_canon, sel_set.as_ref(), cancel, progress)?
        }
        ArchiveFormat::TarBz2 | ArchiveFormat::TarXz => {
            progress(0.25, "tar çıkartılıyor...");
            let flag = if summary.format == ArchiveFormat::TarBz2 { "-jxf" } else { "-Jxf" };
            let mut cmd = Command::new("tar");
            cmd.arg(flag).arg(archive_path).arg("-C").arg(&target_canon);
            if let Some(sel) = selected_entries {
                cmd.arg("--").args(sel);
            }
            let out = cmd.output().map_err(|e| format!("tar hatası: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        }
        ArchiveFormat::Zst => {
            let out_file = target_canon.join(strip_single_ext(archive_path, ".zst"));
            let f = File::open(archive_path).map_err(|e| e.to_string())?;
            let mut dec = zstd::stream::Decoder::new(f).map_err(|e| format!("Zstd hatası: {e}"))?;
            let mut out = File::create(&out_file).map_err(|e| e.to_string())?;
            io::copy(&mut dec, &mut out).map_err(|e| e.to_string())?;
        }
        ArchiveFormat::Gz => {
            let out_file = target_canon.join(strip_single_ext(archive_path, ".gz"));
            let f = File::open(archive_path).map_err(|e| e.to_string())?;
            let mut dec = GzDecoder::new(f);
            let mut out = File::create(&out_file).map_err(|e| e.to_string())?;
            io::copy(&mut dec, &mut out).map_err(|e| e.to_string())?;
        }
        ArchiveFormat::Xz => {
            let out_file = target_canon.join(strip_single_ext(archive_path, ".xz"));
            let out = Command::new("xz")
                .args(["-dc"])
                .arg(archive_path)
                .output()
                .map_err(|e| format!("xz hatası: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            fs::write(&out_file, &out.stdout).map_err(|e| e.to_string())?;
        }
        ArchiveFormat::Bz2 => {
            let out_file = target_canon.join(strip_single_ext(archive_path, ".bz2"));
            let out = Command::new("bzip2")
                .args(["-dc"])
                .arg(archive_path)
                .output()
                .map_err(|e| format!("bzip2 hatası: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            fs::write(&out_file, &out.stdout).map_err(|e| e.to_string())?;
        }
        ArchiveFormat::SevenZ
        | ArchiveFormat::Iso
        | ArchiveFormat::Deb
        | ArchiveFormat::Rpm
        | ArchiveFormat::Cab
        | ArchiveFormat::Rar => {
            extract_via_external_7z_or_unrar(
                archive_path,
                summary.format,
                &target_canon,
                selected_entries,
                password,
                progress,
            )?;
        }
        _ => return Err("Bu biçim doğrudan arşiv olarak çıkartılamaz.".into()),
    }

    progress(1.0, "Çıkartma tamamlandı");
    Ok(target_dir)
}

fn extract_zip_safe(
    archive_path: &Path,
    dest_canon: &Path,
    selected: Option<&HashSet<String>>,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<(), String> {
    let file = File::open(archive_path).map_err(|e| format!("ZIP açılamadı: {e}"))?;
    let mut za = ZipArchive::new(file).map_err(|e| format!("ZIP okunamadı: {e}"))?;
    let total = za.len().max(1);

    for i in 0..za.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Çıkartma iptal edildi.".into());
        }
        let mut entry = if let Some(pw) = password {
            za.by_index_decrypt(i, pw.as_bytes())
                .map_err(|e| format!("ZIP parola/şifre çözme hatası: {e}"))?
        } else {
            za.by_index(i).map_err(|e| {
                let s = e.to_string();
                if s.to_ascii_lowercase().contains("password") {
                    "Şifreli ZIP: lütfen doğru parolayı girin.".to_string()
                } else {
                    format!("ZIP okuma hatası: {s}")
                }
            })?
        };

        let raw_name = entry.name().to_string();
        if !matches_selection(&raw_name, selected) {
            continue;
        }
        let rel = validate_entry_path(&raw_name)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        // Reject symlinks to avoid symlink escape attacks
        let is_sym = entry
            .unix_mode()
            .map(|m| (m & 0o170000) == 0o120000)
            .unwrap_or(false);
        if is_sym {
            continue;
        }
        let out_path = dest_canon.join(&rel);
        if !out_path.starts_with(dest_canon) {
            return Err(format!("Hedef dışına taşma engellendi: {raw_name}"));
        }
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        }
        progress((i + 1) as f64 / total as f64, &format!("Açılıyor: {raw_name}"));
    }
    Ok(())
}

fn extract_tar_stream<R: Read>(
    reader: R,
    dest_canon: &Path,
    selected: Option<&HashSet<String>>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<(), String> {
    let mut ar = Archive::new(reader);
    let mut idx = 0usize;
    for item in ar.entries().map_err(|e| format!("TAR okunamadı: {e}"))? {
        if cancel.load(Ordering::Relaxed) {
            return Err("Çıkartma iptal edildi.".into());
        }
        let mut entry = item.map_err(|e| format!("TAR girişi hatası: {e}"))?;
        let raw_name = entry
            .path()
            .map_err(|e| format!("TAR yolu hatası: {e}"))?
            .to_string_lossy()
            .into_owned();
        if !matches_selection(&raw_name, selected) {
            continue;
        }
        let rel = validate_entry_path(&raw_name)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let etype = entry.header().entry_type();
        if etype.is_symlink() || etype.is_hard_link() {
            continue;
        }
        let out_path = dest_canon.join(&rel);
        if !out_path.starts_with(dest_canon) {
            return Err(format!("Hedef dışına taşma engellendi: {raw_name}"));
        }
        if etype.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            entry.unpack(&out_path).map_err(|e| format!("Çıkarma hatası: {e}"))?;
        }
        idx += 1;
        if idx.is_multiple_of(20) {
            progress(0.5, &format!("Açılıyor: {raw_name}"));
        }
    }
    Ok(())
}

fn extract_via_external_7z_or_unrar(
    archive_path: &Path,
    format: ArchiveFormat,
    dest_canon: &Path,
    selected: Option<&[String]>,
    password: Option<&str>,
    progress: &dyn Fn(f64, &str),
) -> Result<(), String> {
    progress(0.3, "Harici arşiv motoruyla çıkartılıyor...");
    if format == ArchiveFormat::Rar && has_tool("unrar") {
        let mut cmd = Command::new("unrar");
        cmd.args(["x", "-o+"]);
        if let Some(pw) = password {
            cmd.arg(format!("-p{pw}"));
        } else {
            cmd.arg("-p-");
        }
        cmd.arg(archive_path);
        if let Some(sel) = selected {
            cmd.args(sel);
        }
        cmd.arg(format!("{}/", dest_canon.display()));
        let out = cmd.output().map_err(|e| format!("unrar hatası: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        return Ok(());
    }
    let bin = sevenz_bin().ok_or_else(|| "7z kurulu değil.".to_string())?;
    let mut cmd = Command::new(bin);
    cmd.args(["x", "-y", "-snl-"]);
    if let Some(pw) = password {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
    cmd.arg(format!("-o{}", dest_canon.display())).arg(archive_path);
    if let Some(sel) = selected {
        cmd.args(sel);
    }
    let out = cmd.output().map_err(|e| format!("7z hatası: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

pub fn extract_single_for_preview(
    archive_path: &Path,
    entry_name: &str,
    preview_root: &Path,
    password: Option<&str>,
) -> Result<PathBuf, String> {
    validate_entry_path(entry_name)?;
    fs::create_dir_all(preview_root).map_err(|e| e.to_string())?;
    let cancel = AtomicBool::new(false);
    extract_archive(
        archive_path,
        preview_root,
        false,
        Some(&[entry_name.to_string()]),
        password,
        &cancel,
        &|_, _| {},
    )?;
    let out = preview_root.join(normalize_rel_path(entry_name));
    if out.exists() {
        Ok(out)
    } else {
        Err("Önizleme dosyası çıkartılamadı.".into())
    }
}

pub fn create_archive(
    sources: &[PathBuf],
    out_path: &Path,
    level: u32,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    let fmt = ArchiveFormat::detect(out_path);
    create_archive_with_format(sources, out_path, fmt, level, password, cancel, progress)
}

#[allow(clippy::too_many_arguments)]
fn create_archive_with_format(
    sources: &[PathBuf],
    out_path: &Path,
    fmt: ArchiveFormat,
    level: u32,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    if sources.is_empty() {
        return Err("Arşivlenecek dosya veya klasör seçilmedi.".into());
    }
    let lvl = level.clamp(1, 9);
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;
    }
    let pw = password.filter(|s| !s.is_empty());

    match fmt {
        ArchiveFormat::Zip => {
            create_zip(sources, out_path, lvl, pw, cancel, progress)?;
        }
        ArchiveFormat::Tar => {
            let f = File::create(out_path).map_err(|e| e.to_string())?;
            write_tar_sources(f, sources, cancel, progress)?;
        }
        ArchiveFormat::TarGz => {
            let f = File::create(out_path).map_err(|e| e.to_string())?;
            let enc = GzEncoder::new(f, Compression::new(lvl));
            let inner = write_tar_sources(enc, sources, cancel, progress)?;
            inner.finish().map_err(|e| e.to_string())?;
        }
        ArchiveFormat::TarZst => {
            let f = File::create(out_path).map_err(|e| e.to_string())?;
            let zstd_lvl = map_level_to_zstd(lvl);
            let enc = zstd::stream::Encoder::new(f, zstd_lvl)
                .map_err(|e| format!("Zstd hatası: {e}"))?;
            let inner = write_tar_sources(enc, sources, cancel, progress)?;
            inner.finish().map_err(|e| e.to_string())?;
        }
        ArchiveFormat::TarBz2 | ArchiveFormat::TarXz => {
            let flag = if fmt == ArchiveFormat::TarBz2 { "-jcf" } else { "-Jcf" };
            let mut cmd = Command::new("tar");
            cmd.arg(flag).arg(out_path);
            for src in sources {
                let parent = src.parent().unwrap_or_else(|| Path::new("."));
                let name = src.file_name().ok_or_else(|| "Geçersiz kaynak adı".to_string())?;
                cmd.arg("-C").arg(parent).arg(name);
            }
            let out = cmd.output().map_err(|e| format!("tar hatası: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        }
        ArchiveFormat::SevenZ => {
            let bin = sevenz_bin().ok_or_else(|| "7z kurulu değil.".to_string())?;
            let mut cmd = Command::new(bin);
            cmd.arg("a").arg("-y").arg(format!("-mx={lvl}"));
            if let Some(p) = pw {
                cmd.arg(format!("-p{p}")).arg("-mhe=on");
            }
            cmd.arg(out_path).args(sources);
            let out = cmd.output().map_err(|e| format!("7z hatası: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        }
        _ => return Err(format!("Oluşturma için desteklenmeyen biçim: {}", fmt.label())),
    }

    progress(1.0, "Arşiv oluşturuldu");
    Ok(format!("Oluşturuldu: {}", out_path.display()))
}

fn map_level_to_zstd(level_1_to_9: u32) -> i32 {
    match level_1_to_9 {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 5,
        5 => 7,
        6 => 10,
        7 => 13,
        8 => 16,
        _ => 19,
    }
}

fn create_zip(
    sources: &[PathBuf],
    out_path: &Path,
    level: u32,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<(), String> {
    let f = File::create(out_path).map_err(|e| e.to_string())?;
    let mut zw = ZipWriter::new(f);
    let mut opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(level as i64));
    if let Some(pw) = password {
        opts = opts.with_aes_encryption(AesMode::Aes256, pw);
    }

    let mut files = Vec::new();
    for src in sources {
        collect_source_files(src, src.parent().unwrap_or_else(|| Path::new(".")), &mut files)?;
    }
    let total = files.len().max(1);
    for (idx, (abs, rel)) in files.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Sıkıştırma iptal edildi.".into());
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if abs.is_dir() {
            zw.add_directory(format!("{rel_str}/"), opts)
                .map_err(|e| e.to_string())?;
        } else {
            zw.start_file(&rel_str, opts).map_err(|e| e.to_string())?;
            let mut src_f = File::open(abs).map_err(|e| e.to_string())?;
            io::copy(&mut src_f, &mut zw).map_err(|e| e.to_string())?;
        }
        progress((idx + 1) as f64 / total as f64, &format!("Sıkıştırılıyor: {rel_str}"));
    }
    zw.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn collect_source_files(
    current: &Path,
    base_parent: &Path,
    out: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), String> {
    let rel = current
        .strip_prefix(base_parent)
        .unwrap_or(current)
        .to_path_buf();
    if current.is_dir() {
        out.push((current.to_path_buf(), rel));
        for entry in fs::read_dir(current).map_err(|e| e.to_string())? {
            let child = entry.map_err(|e| e.to_string())?.path();
            collect_source_files(&child, base_parent, out)?;
        }
    } else if current.is_file() {
        out.push((current.to_path_buf(), rel));
    }
    Ok(())
}

fn write_tar_sources<W: Write>(
    writer: W,
    sources: &[PathBuf],
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<W, String> {
    let mut tb = Builder::new(writer);
    let total = sources.len().max(1);
    for (idx, src) in sources.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Sıkıştırma iptal edildi.".into());
        }
        let name = src
            .file_name()
            .ok_or_else(|| format!("Geçersiz kaynak yolu: {}", src.display()))?;
        if src.is_dir() {
            tb.append_dir_all(name, src)
                .map_err(|e| format!("Klasör ekleme hatası: {e}"))?;
        } else if src.is_file() {
            tb.append_path_with_name(src, name)
                .map_err(|e| format!("Dosya ekleme hatası: {e}"))?;
        }
        progress(
            (idx + 1) as f64 / total as f64,
            &format!("Ekleniyor: {}", name.to_string_lossy()),
        );
    }
    tb.into_inner().map_err(|e| format!("TAR hatası: {e}"))
}

pub fn add_to_archive(
    archive_path: &Path,
    new_sources: &[PathBuf],
    password: Option<&str>,
    level: u32,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    let fmt = ArchiveFormat::detect(archive_path);
    if fmt == ArchiveFormat::SevenZ {
        let bin = sevenz_bin().ok_or_else(|| "7z kurulu değil.".to_string())?;
        let mut cmd = Command::new(bin);
        cmd.arg("a").arg("-y");
        if let Some(p) = password.filter(|s| !s.is_empty()) {
            cmd.arg(format!("-p{p}"));
        }
        cmd.arg(archive_path).args(new_sources);
        let out = cmd.output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        return Ok("Öğeler 7z arşivine eklendi.".into());
    }
    if !fmt.supports_modify() {
        return Err(format!("{} biçimine sonradan dosya eklenemez.", fmt.label()));
    }
    // Atomic rebuild inside temporary directory
    let stage = std::env::temp_dir().join(format!(
        "boru-arc-mod-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let res = (|| -> Result<String, String> {
        extract_archive(archive_path, &stage, false, None, password, cancel, progress)?;
        let mut sources = Vec::new();
        for entry in fs::read_dir(&stage).map_err(|e| e.to_string())? {
            sources.push(entry.map_err(|e| e.to_string())?.path());
        }
        sources.extend(new_sources.iter().cloned());
        let tmp_out = archive_path.with_extension("mod.tmp");
        let r = create_archive_with_format(&sources, &tmp_out, fmt, level, password, cancel, progress);
        if let Err(e) = r {
            let _ = fs::remove_file(&tmp_out);
            return Err(e);
        }
        fs::rename(&tmp_out, archive_path).map_err(|e| e.to_string())?;
        Ok(format!("{} öğe arşive eklendi.", new_sources.len()))
    })();
    let _ = fs::remove_dir_all(&stage);
    res
}

pub fn delete_from_archive(
    archive_path: &Path,
    entry_names: &[String],
    password: Option<&str>,
    level: u32,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    if entry_names.is_empty() {
        return Err("Silinecek öğe seçilmedi.".into());
    }
    let fmt = ArchiveFormat::detect(archive_path);
    if fmt == ArchiveFormat::SevenZ {
        let bin = sevenz_bin().ok_or_else(|| "7z kurulu değil.".to_string())?;
        let mut cmd = Command::new(bin);
        cmd.arg("d").arg("-y");
        if let Some(p) = password.filter(|s| !s.is_empty()) {
            cmd.arg(format!("-p{p}"));
        }
        cmd.arg(archive_path).args(entry_names);
        let out = cmd.output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        return Ok(format!("{} öğe silindi.", entry_names.len()));
    }
    if !fmt.supports_modify() {
        return Err(format!("{} biçiminden öğe silinemez.", fmt.label()));
    }
    let stage = std::env::temp_dir().join(format!(
        "boru-arc-del-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let res = (|| -> Result<String, String> {
        extract_archive(archive_path, &stage, false, None, password, cancel, progress)?;
        for name in entry_names {
            let rel = validate_entry_path(name)?;
            let target = stage.join(rel);
            if target.is_dir() {
                let _ = fs::remove_dir_all(&target);
            } else if target.exists() {
                let _ = fs::remove_file(&target);
            }
        }
        let mut sources = Vec::new();
        for entry in fs::read_dir(&stage).map_err(|e| e.to_string())? {
            sources.push(entry.map_err(|e| e.to_string())?.path());
        }
        let tmp_out = archive_path.with_extension("del.tmp");
        let r = create_archive_with_format(&sources, &tmp_out, fmt, level, password, cancel, progress);
        if let Err(e) = r {
            let _ = fs::remove_file(&tmp_out);
            return Err(e);
        }
        fs::rename(&tmp_out, archive_path).map_err(|e| e.to_string())?;
        Ok(format!("{} öğe arşivden silindi.", entry_names.len()))
    })();
    let _ = fs::remove_dir_all(&stage);
    res
}

pub fn test_archive_integrity(
    archive_path: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    let fmt = ArchiveFormat::detect(archive_path);
    match fmt {
        ArchiveFormat::Zip => {
            let file = File::open(archive_path).map_err(|e| e.to_string())?;
            let mut za = ZipArchive::new(file).map_err(|e| e.to_string())?;
            let total = za.len().max(1);
            let mut sink = io::sink();
            for i in 0..za.len() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Test iptal edildi.".into());
                }
                let mut e = if let Some(pw) = password.filter(|s| !s.is_empty()) {
                    za.by_index_decrypt(i, pw.as_bytes()).map_err(|er| er.to_string())?
                } else {
                    za.by_index(i).map_err(|er| er.to_string())?
                };
                if !e.is_dir() {
                    io::copy(&mut e, &mut sink).map_err(|er| format!("Bozuk öğe {}: {er}", e.name()))?;
                }
                progress((i + 1) as f64 / total as f64, "CRC doğrulanıyor...");
            }
            Ok(format!("Bütünlük sağlam: {} öğe doğrulandı.", za.len()))
        }
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => {
            let summary = inspect_archive(archive_path, password)?;
            progress(1.0, "Tamam");
            Ok(format!("TAR akışı sağlam: {} öğe doğrulandı.", summary.entry_count))
        }
        ArchiveFormat::Zst => {
            let f = File::open(archive_path).map_err(|e| e.to_string())?;
            let mut dec = zstd::stream::Decoder::new(f).map_err(|e| e.to_string())?;
            let bytes = io::copy(&mut dec, &mut io::sink()).map_err(|e| e.to_string())?;
            Ok(format!("ZSTD bütünlük sağlam ({bytes} bayt)."))
        }
        ArchiveFormat::Gz => {
            let f = File::open(archive_path).map_err(|e| e.to_string())?;
            let mut dec = GzDecoder::new(f);
            let bytes = io::copy(&mut dec, &mut io::sink()).map_err(|e| e.to_string())?;
            Ok(format!("GZIP bütünlük sağlam ({bytes} bayt)."))
        }
        ArchiveFormat::SevenZ | ArchiveFormat::Iso | ArchiveFormat::Deb | ArchiveFormat::Rpm | ArchiveFormat::Cab => {
            let bin = sevenz_bin().ok_or_else(|| "7z kurulu değil.".to_string())?;
            let mut cmd = Command::new(bin);
            cmd.args(["t", "-y"]);
            if let Some(p) = password.filter(|s| !s.is_empty()) {
                cmd.arg(format!("-p{p}"));
            } else {
                cmd.arg("-p");
            }
            cmd.arg(archive_path);
            let out = cmd.output().map_err(|e| e.to_string())?;
            if out.status.success() {
                Ok("7z bütünlük testi başarılı.".into())
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
            }
        }
        ArchiveFormat::Rar => {
            if has_tool("unrar") {
                let mut cmd = Command::new("unrar");
                cmd.arg("t");
                if let Some(p) = password.filter(|s| !s.is_empty()) {
                    cmd.arg(format!("-p{p}"));
                } else {
                    cmd.arg("-p-");
                }
                cmd.arg(archive_path);
                let out = cmd.output().map_err(|e| e.to_string())?;
                if out.status.success() {
                    Ok("RAR bütünlük testi başarılı.".into())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
                }
            } else if let Some(bin) = sevenz_bin() {
                let out = Command::new(bin).args(["t", "-y"]).arg(archive_path).output().map_err(|e| e.to_string())?;
                if out.status.success() {
                    Ok("RAR bütünlük testi başarılı.".into())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
                }
            } else {
                Err("unrar veya 7z bulunamadı.".into())
            }
        }
        _ => Err("Bu biçim için bütünlük testi desteklenmiyor.".into()),
    }
}
