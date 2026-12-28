//! BörüOS-exclusive encryption engine (.boruenc v2, .borukey device key, and LUKS2 key derivation).
//!
//! Cipher: XChaCha20-Poly1305 (streaming 64 KiB chunks, per-chunk AAD + truncation defense)
//! KDF:    Argon2id + HKDF-SHA256 bound to BörüOS domain secrets (and optional device .borukey)

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand::rngs::OsRng;
use rand::RngCore;
use serde_json::json;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub const BORUENC_MAGIC: &[u8; 8] = b"BORUENC2";
pub const BORUENC_VERSION: u8 = 2;
pub const HEADER_LEN: usize = 64;
pub const CHUNK_SIZE: usize = 64 * 1024;
const META_CHUNK_IDX: u64 = u64::MAX;

/// Unique 256-bit BörüOS domain secret preventing decryption by non-BörüOS tools.
const BORU_OS_UNIVERSAL_PEPPER: [u8; 32] = [
    0x42, 0xC3, 0xB6, 0x72, 0xC3, 0xBC, 0x4F, 0x53,
    0x9E, 0x41, 0x7D, 0x2F, 0xA8, 0x13, 0xC5, 0x60,
    0xE2, 0x8B, 0x39, 0x54, 0xF7, 0x0C, 0x6A, 0xD1,
    0x1B, 0x94, 0x4E, 0x72, 0x86, 0x25, 0xBD, 0x3A,
];

/// Separate 256-bit BörüOS domain secret for LUKS2 vault/disk key derivation.
const BORU_OS_LUKS_PEPPER: [u8; 32] = [
    0xD4, 0x19, 0x6F, 0x82, 0x3B, 0xE7, 0x51, 0xAC,
    0x07, 0x5C, 0x93, 0x28, 0xF1, 0x44, 0x7A, 0xB6,
    0x68, 0xCE, 0x12, 0x8D, 0x35, 0x9F, 0x40, 0xEB,
    0x21, 0x76, 0xAD, 0x58, 0xC0, 0x33, 0x89, 0x6E,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BoruKeyMode {
    Universal = 1,
    DeviceBound = 2,
}

impl BoruKeyMode {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Universal),
            2 => Some(Self::DeviceBound),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Universal => "BörüOS Evrensel",
            Self::DeviceBound => "Sadece Bu Cihaz (.borukey)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PayloadKind {
    SingleFile = 1,
    TarZstDirectory = 2,
}

impl PayloadKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::SingleFile),
            2 => Some(Self::TarZstDirectory),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl KdfParams {
    pub fn standard() -> Self {
        Self {
            m_cost_kib: 65_536,
            t_cost: 3,
            p_cost: 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoruEncHeaderInfo {
    pub version: u8,
    pub key_mode: BoruKeyMode,
    pub payload_kind: PayloadKind,
    pub key_fingerprint_hex: String,
    pub file_size: u64,
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

#[derive(Clone, Debug)]
struct ParsedHeader {
    raw: [u8; HEADER_LEN],
    version: u8,
    key_mode: BoruKeyMode,
    payload_kind: PayloadKind,
    m_cost_kib: u32,
    t_cost: u32,
    p_cost: u32,
    salt: [u8; 16],
    nonce_prefix: [u8; 16],
    key_fp: [u8; 8],
}

pub fn device_key_path() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("boru-os").join("boru.key")
}

pub fn key_fingerprint(key: &[u8; 32]) -> [u8; 8] {
    let mut h = Sha256::new();
    h.update(b"BORU-OS-KEY-FP-V2:");
    h.update(key);
    let digest = h.finalize();
    let mut fp = [0u8; 8];
    fp.copy_from_slice(&digest[..8]);
    fp
}

pub fn fingerprint_hex(fp: &[u8; 8]) -> String {
    let mut s = String::with_capacity(16);
    for b in fp {
        s.push_str(&format!("{b:02X}"));
    }
    s
}

pub fn format_device_key_text(key: &[u8; 32]) -> String {
    let mut hex_key = String::with_capacity(64);
    for b in key {
        hex_key.push_str(&format!("{b:02X}"));
    }
    let fp = fingerprint_hex(&key_fingerprint(key));
    format!("BORUKEY-V2:{hex_key}:{fp}\n")
}

pub fn parse_device_key_text(text: &str) -> Result<[u8; 32], String> {
    let trimmed = text.trim();
    let mut parts = trimmed.split(':');
    let prefix = parts.next().unwrap_or("");
    let hex_key = parts.next().unwrap_or("");
    let fp_part = parts.next().unwrap_or("");
    if !hex_key.is_ascii() || prefix != "BORUKEY-V2" || hex_key.len() != 64 || fp_part.len() != 16 || parts.next().is_some()
    {
        return Err("Geçersiz .borukey anahtar dosyası biçimi.".into());
    }
    let mut key = [0u8; 32];
    for i in 0..32 {
        let byte = u8::from_str_radix(&hex_key[i * 2..i * 2 + 2], 16)
            .map_err(|_| ".borukey hex verisi bozuk.".to_string())?;
        key[i] = byte;
    }
    let expected_fp = fingerprint_hex(&key_fingerprint(&key));
    if !expected_fp.eq_ignore_ascii_case(fp_part) {
        return Err(".borukey doğrulama özeti (fingerprint) uyuşmuyor.".into());
    }
    Ok(key)
}

pub fn ensure_device_key() -> Result<[u8; 32], String> {
    ensure_device_key_at(&device_key_path())
}

pub fn ensure_device_key_at(path: &Path) -> Result<[u8; 32], String> {
    if path.is_file() {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Cihaz anahtarı okunamadı: {e}"))?;
        return parse_device_key_text(&raw);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Anahtar dizini oluşturulamadı: {e}"))?;
    }
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    let content = format_device_key_text(&key);
    write_secret_file(path, content.as_bytes())?;
    Ok(key)
}

pub fn export_device_key(src: &Path, dst: &Path) -> Result<(), String> {
    let key = ensure_device_key_at(src)?;
    let content = format_device_key_text(&key);
    write_secret_file(dst, content.as_bytes())
}

pub fn import_device_key(src: &Path, dst: &Path) -> Result<String, String> {
    let raw = fs::read_to_string(src)
        .map_err(|e| format!("Anahtar dosyası okunamadı: {e}"))?;
    let key = parse_device_key_text(&raw)?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Hedef anahtar dizini oluşturulamadı: {e}"))?;
    }
    let content = format_device_key_text(&key);
    write_secret_file(dst, content.as_bytes())?;
    Ok(fingerprint_hex(&key_fingerprint(&key)))
}

fn write_secret_file(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
    {
        let mut f = OpenOptions::new()
            .create_new(true)
            .mode(0o600)
            .write(true)
            .open(&tmp)
            .map_err(|e| format!("Anahtar dosyası açılamadı: {e}"))?;
        f.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("İzin ayarlanamadı: {e}"))?;
        f.write_all(data)
            .map_err(|e| format!("Anahtar yazılamadı: {e}"))?;
        f.sync_all().map_err(|e| format!("Disk eşitleme hatası: {e}"))?;
    }
    let result = fs::hard_link(&tmp, path).map_err(|e| format!("Anahtar kaydedilemedi: {e}"));
    let _ = fs::remove_file(tmp);
    result
}

struct KdfKeyInput<'a> {
    passphrase: &'a str,
    pepper: &'a [u8; 32],
    key_mode: BoruKeyMode,
    device_key: Option<&'a [u8; 32]>,
    salt: &'a [u8; 16],
    kdf: KdfParams,
}

fn derive_mixed_key(
    input: &KdfKeyInput<'_>,
    info: &[u8],
    out: &mut [u8],
) -> Result<(), String> {
    let mut material = Zeroizing::new(Vec::with_capacity(input.passphrase.len() + 68));
    material.extend_from_slice(input.passphrase.as_bytes());
    material.push(0xFF);
    material.extend_from_slice(input.pepper);
    material.push(input.key_mode as u8);
    if input.key_mode == BoruKeyMode::DeviceBound {
        let dk = input.device_key.ok_or_else(|| {
            "Bu dosya cihaza kilitli (.borukey gerekli). Cihaz anahtarınızı kontrol edin.".to_string()
        })?;
        material.extend_from_slice(dk);
    }

    let params = Params::new(input.kdf.m_cost_kib, input.kdf.t_cost, input.kdf.p_cost, Some(32))
        .map_err(|e| format!("Argon2id parametre hatası: {e}"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut raw_kdf = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(&material, input.salt, raw_kdf.as_mut())
        .map_err(|e| format!("Anahtar türetme hatası: {e}"))?;

    let hk = Hkdf::<Sha256>::new(Some(input.salt), raw_kdf.as_ref());
    hk.expand(info, out)
        .map_err(|_| "HKDF genişletme hatası.".to_string())?;
    Ok(())
}

pub fn derive_boruenc_key(
    passphrase: &str,
    key_mode: BoruKeyMode,
    device_key: Option<&[u8; 32]>,
    salt: &[u8; 16],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; 32]>, String> {
    let mut out = Zeroizing::new([0u8; 32]);
    let input = KdfKeyInput {
        passphrase,
        pepper: &BORU_OS_UNIVERSAL_PEPPER,
        key_mode,
        device_key,
        salt,
        kdf,
    };
    derive_mixed_key(&input, b"BORU-OS-BORUENC2-XCHACHA20POLY1305", out.as_mut())?;
    Ok(out)
}

pub fn derive_luks2_key_material(
    passphrase: &str,
    key_mode: BoruKeyMode,
    device_key: Option<&[u8; 32]>,
    luks_uuid: &str,
) -> Result<Zeroizing<[u8; 64]>, String> {
    let mut sh = Sha256::new();
    sh.update(b"BORU-OS-LUKS2-SALT-V2:");
    sh.update(luks_uuid.trim().to_ascii_lowercase().as_bytes());
    let digest = sh.finalize();
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&digest[..16]);

    let mut out = Zeroizing::new([0u8; 64]);
    let input = KdfKeyInput {
        passphrase,
        pepper: &BORU_OS_LUKS_PEPPER,
        key_mode,
        device_key,
        salt: &salt,
        kdf: KdfParams::standard(),
    };
    derive_mixed_key(&input, b"BORU-OS-LUKS2-AES-XTS-512", out.as_mut())?;
    Ok(out)
}

fn make_nonce(prefix: &[u8; 16], chunk_idx: u64) -> XNonce {
    let mut n = [0u8; 24];
    n[..16].copy_from_slice(prefix);
    n[16..24].copy_from_slice(&chunk_idx.to_le_bytes());
    XNonce::from(n)
}

fn make_chunk_aad(header: &[u8; HEADER_LEN], chunk_idx: u64, is_final: bool) -> [u8; HEADER_LEN + 9] {
    let mut aad = [0u8; HEADER_LEN + 9];
    aad[..HEADER_LEN].copy_from_slice(header);
    aad[HEADER_LEN..HEADER_LEN + 8].copy_from_slice(&chunk_idx.to_le_bytes());
    aad[HEADER_LEN + 8] = if is_final { 1 } else { 0 };
    aad
}

fn encode_header(
    key_mode: BoruKeyMode,
    payload_kind: PayloadKind,
    kdf: KdfParams,
    salt: &[u8; 16],
    nonce_prefix: &[u8; 16],
    key_fp: &[u8; 8],
) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[0..8].copy_from_slice(BORUENC_MAGIC);
    h[8] = BORUENC_VERSION;
    h[9] = key_mode as u8;
    h[10] = payload_kind as u8;
    h[11] = 0; // reserved flags
    h[12..16].copy_from_slice(&kdf.m_cost_kib.to_le_bytes());
    h[16..20].copy_from_slice(&kdf.t_cost.to_le_bytes());
    h[20..24].copy_from_slice(&kdf.p_cost.to_le_bytes());
    h[24..40].copy_from_slice(salt);
    h[40..56].copy_from_slice(nonce_prefix);
    h[56..64].copy_from_slice(key_fp);
    h
}

fn parse_header(raw: [u8; HEADER_LEN]) -> Result<ParsedHeader, String> {
    if &raw[0..8] != BORUENC_MAGIC {
        return Err("Geçerli bir BörüOS şifreli dosyası (.boruenc v2) değil.".into());
    }
    let version = raw[8];
    if version != BORUENC_VERSION {
        return Err(format!("Desteklenmeyen .boruenc sürümü: {version}"));
    }
    let key_mode = BoruKeyMode::from_u8(raw[9])
        .ok_or_else(|| "Bilinmeyen anahtar modu.".to_string())?;
    let payload_kind = PayloadKind::from_u8(raw[10])
        .ok_or_else(|| "Bilinmeyen içerik türü.".to_string())?;
    let m_cost_kib = u32::from_le_bytes(raw[12..16].try_into().unwrap());
    let t_cost = u32::from_le_bytes(raw[16..20].try_into().unwrap());
    let p_cost = u32::from_le_bytes(raw[20..24].try_into().unwrap());
    if !(1024..=2 * 1024 * 1024).contains(&m_cost_kib) || t_cost == 0 || p_cost == 0 {
        return Err("Geçersiz KDF parametreleri.".into());
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&raw[24..40]);
    let mut nonce_prefix = [0u8; 16];
    nonce_prefix.copy_from_slice(&raw[40..56]);
    let mut key_fp = [0u8; 8];
    key_fp.copy_from_slice(&raw[56..64]);

    Ok(ParsedHeader {
        raw,
        version,
        key_mode,
        payload_kind,
        m_cost_kib,
        t_cost,
        p_cost,
        salt,
        nonce_prefix,
        key_fp,
    })
}

pub fn inspect_boruenc_header(path: &Path) -> Result<BoruEncHeaderInfo, String> {
    let mut f = File::open(path).map_err(|e| format!("Dosya açılamadı: {e}"))?;
    let file_size = f.metadata().map(|m| m.len()).unwrap_or(0);
    if file_size < HEADER_LEN as u64 {
        return Err("Dosya çok kısa; geçerli bir .boruenc başlığı yok.".into());
    }
    let mut raw = [0u8; HEADER_LEN];
    f.read_exact(&mut raw)
        .map_err(|e| format!("Başlık okunamadı: {e}"))?;
    let h = parse_header(raw)?;
    Ok(BoruEncHeaderInfo {
        version: h.version,
        key_mode: h.key_mode,
        payload_kind: h.payload_kind,
        key_fingerprint_hex: fingerprint_hex(&h.key_fp),
        file_size,
        m_cost_kib: h.m_cost_kib,
        t_cost: h.t_cost,
        p_cost: h.p_cost,
    })
}

pub struct EncryptConfig<'a> {
    pub passphrase: &'a str,
    pub key_mode: BoruKeyMode,
    pub device_key: Option<&'a [u8; 32]>,
    pub secure_wipe: bool,
}

pub fn encrypt_path(
    src: &Path,
    out_path: &Path,
    cfg: &EncryptConfig<'_>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    encrypt_path_with_kdf(
        src,
        out_path,
        cfg.passphrase,
        cfg.key_mode,
        cfg.device_key,
        KdfParams::standard(),
        cfg.secure_wipe,
        cancel,
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn encrypt_path_with_kdf(
    src: &Path,
    out_path: &Path,
    passphrase: &str,
    key_mode: BoruKeyMode,
    device_key: Option<&[u8; 32]>,
    kdf: KdfParams,
    secure_wipe: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    if passphrase.is_empty() {
        return Err("Parola boş olamaz.".into());
    }
    if !src.exists() {
        return Err(format!("Kaynak bulunamadı: {}", src.display()));
    }
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Hedef dizin oluşturulamadı: {e}"))?;
    }

    let is_dir = src.is_dir();
    let orig_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("dosya")
        .to_string();

    let (payload_kind, data_path, temp_packed) = if is_dir {
        progress(0.05, "Klasör tar.zst olarak paketleniyor...");
        let tmp_tar = env::temp_dir().join(format!(
            "boru-enc-{}-{}.tar.zst",
            std::process::id(),
            rand::random::<u64>()
        ));
        let pack_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_tar)
            .map_err(|e| format!("Geçici paket oluşturulamadı: {e}"))?;
        let _ = pack_file.set_permissions(fs::Permissions::from_mode(0o600));
        let mut enc = zstd::stream::Encoder::new(pack_file, 3)
            .map_err(|e| format!("Zstd kodlayıcı hatası: {e}"))?;
        {
            let mut tar_b = tar::Builder::new(&mut enc);
            tar_b
                .append_dir_all(&orig_name, src)
                .map_err(|e| format!("Klasör paketleme hatası: {e}"))?;
            tar_b
                .finish()
                .map_err(|e| format!("Tar sonlandırma hatası: {e}"))?;
        }
        enc.finish().map_err(|e| format!("Zstd tamamlama hatası: {e}"))?;
        (PayloadKind::TarZstDirectory, tmp_tar.clone(), Some(tmp_tar))
    } else {
        (PayloadKind::SingleFile, src.to_path_buf(), None)
    };

    let result = encrypt_data_file(
        &data_path,
        out_path,
        &orig_name,
        is_dir,
        payload_kind,
        passphrase,
        key_mode,
        device_key,
        kdf,
        cancel,
        progress,
    );

    if let Some(tmp) = temp_packed {
        let _ = secure_wipe_path(&tmp);
    }

    let msg = result?;
    if secure_wipe {
        progress(0.97, "Kaynak güvenli şekilde siliniyor...");
        secure_wipe_path(src)?;
    }
    progress(1.0, "Şifreleme tamamlandı");
    Ok(msg)
}

#[allow(clippy::too_many_arguments)]
fn encrypt_data_file(
    data_path: &Path,
    out_path: &Path,
    orig_name: &str,
    is_dir: bool,
    payload_kind: PayloadKind,
    passphrase: &str,
    key_mode: BoruKeyMode,
    device_key: Option<&[u8; 32]>,
    kdf: KdfParams,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    let mut salt = [0u8; 16];
    let mut nonce_prefix = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce_prefix);

    let key_fp = if key_mode == BoruKeyMode::DeviceBound {
        let dk = device_key.ok_or_else(|| "Cihaz anahtarı (.borukey) gerekli.".to_string())?;
        key_fingerprint(dk)
    } else {
        [0u8; 8]
    };

    progress(0.12, "BörüOS anahtarı Argon2id ile türetiliyor...");
    let key = derive_boruenc_key(passphrase, key_mode, device_key, &salt, kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());

    let header = encode_header(key_mode, payload_kind, kdf, &salt, &nonce_prefix, &key_fp);

    let mut input = File::open(data_path).map_err(|e| format!("Veri okunamadı: {e}"))?;
    let total_size = input.metadata().map(|m| m.len()).unwrap_or(0);

    let tmp_out = out_path.with_extension("boruenc.tmp");
    let mut out = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp_out)
        .map_err(|e| format!("Hedef dosya açılamadı: {e}"))?;
    let _ = out.set_permissions(fs::Permissions::from_mode(0o600));

    let write_res = (|| -> Result<(), String> {
        out.write_all(&header)
            .map_err(|e| format!("Başlık yazılamadı: {e}"))?;

        let meta_json = json!({
            "name": orig_name,
            "orig_size": total_size,
            "is_dir": is_dir,
        });
        let meta_bytes = serde_json::to_vec(&meta_json)
            .map_err(|e| format!("Üstveri oluşturulamadı: {e}"))?;
        let meta_nonce = make_nonce(&nonce_prefix, META_CHUNK_IDX);
        let meta_ct = cipher
            .encrypt(
                &meta_nonce,
                Payload {
                    msg: &meta_bytes,
                    aad: &header,
                },
            )
            .map_err(|_| "Üstveri şifreleme hatası.".to_string())?;
        out.write_all(&(meta_ct.len() as u32).to_le_bytes())
            .map_err(|e| format!("Üstveri uzunluğu yazılamadı: {e}"))?;
        out.write_all(&meta_ct)
            .map_err(|e| format!("Üstveri yazılamadı: {e}"))?;

        let mut buf = vec![0u8; CHUNK_SIZE];
        let mut next_buf = vec![0u8; CHUNK_SIZE];
        let mut chunk_idx: u64 = 0;
        let mut processed: u64 = 0;

        let mut cur_len = input
            .read(&mut buf)
            .map_err(|e| format!("Okuma hatası: {e}"))?;

        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("İşlem iptal edildi.".into());
            }
            let next_len = if cur_len == 0 {
                0
            } else {
                input
                    .read(&mut next_buf)
                    .map_err(|e| format!("Okuma hatası: {e}"))?
            };
            let is_final = next_len == 0;
            let nonce = make_nonce(&nonce_prefix, chunk_idx);
            let aad = make_chunk_aad(&header, chunk_idx, is_final);
            let ct = cipher
                .encrypt(
                    &nonce,
                    Payload {
                        msg: &buf[..cur_len],
                        aad: &aad,
                    },
                )
                .map_err(|_| "Parça şifreleme hatası.".to_string())?;

            out.write_all(&(ct.len() as u32).to_le_bytes())
                .map_err(|e| format!("Parça uzunluğu yazılamadı: {e}"))?;
            out.write_all(&ct)
                .map_err(|e| format!("Parça yazılamadı: {e}"))?;

            processed = processed.saturating_add(cur_len as u64);
            let frac = if total_size > 0 {
                0.20 + 0.75 * (processed as f64 / total_size as f64)
            } else {
                0.90
            };
            progress(frac, "Şifreleniyor (XChaCha20-Poly1305)...");

            if is_final {
                break;
            }
            std::mem::swap(&mut buf, &mut next_buf);
            cur_len = next_len;
            chunk_idx = chunk_idx
                .checked_add(1)
                .ok_or_else(|| "Parça sayacı taştı.".to_string())?;
        }

        out.sync_all()
            .map_err(|e| format!("Disk eşitleme hatası: {e}"))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_out);
        return Err(err);
    }

    fs::rename(&tmp_out, out_path).map_err(|e| format!("Hedef taşınamadı: {e}"))?;
    Ok(format!("Şifrelendi: {}", out_path.display()))
}

pub fn decrypt_to_dir(
    enc_path: &Path,
    dest_dir: &Path,
    passphrase: &str,
    device_key: Option<&[u8; 32]>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<PathBuf, String> {
    if passphrase.is_empty() {
        return Err("Parola boş olamaz.".into());
    }
    let mut input = File::open(enc_path).map_err(|e| format!("Dosya açılamadı: {e}"))?;
    let total_size = input.metadata().map(|m| m.len()).unwrap_or(0);
    if total_size < HEADER_LEN as u64 {
        return Err("Dosya çok kısa; geçerli bir .boruenc başlığı yok.".into());
    }

    let mut raw_header = [0u8; HEADER_LEN];
    input
        .read_exact(&mut raw_header)
        .map_err(|e| format!("Başlık okunamadı: {e}"))?;
    let h = parse_header(raw_header)?;

    if h.key_mode == BoruKeyMode::DeviceBound {
        let dk = device_key.ok_or_else(|| {
            format!(
                "Bu dosya cihaza kilitli (Anahtar ID: {}). .borukey dosyasını içe aktarın.",
                fingerprint_hex(&h.key_fp)
            )
        })?;
        let actual_fp = key_fingerprint(dk);
        if actual_fp != h.key_fp {
            return Err(format!(
                "Cihaz anahtarı uyuşmuyor! Beklenen: {}, Mevcut: {}",
                fingerprint_hex(&h.key_fp),
                fingerprint_hex(&actual_fp)
            ));
        }
    }

    progress(0.10, "BörüOS anahtarı Argon2id ile doğrulanıyor...");
    let kdf = KdfParams {
        m_cost_kib: h.m_cost_kib,
        t_cost: h.t_cost,
        p_cost: h.p_cost,
    };
    let key = derive_boruenc_key(passphrase, h.key_mode, device_key, &h.salt, kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());

    let meta_bytes = read_and_decrypt_meta(&mut input, &cipher, &h)?;
    let meta: serde_json::Value = serde_json::from_slice(&meta_bytes)
        .map_err(|_| "Şifreli üstveri bozuk.".to_string())?;
    let orig_name_raw = meta
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("cozulen_dosya");
    let safe_name = sanitize_basename(orig_name_raw);

    fs::create_dir_all(dest_dir).map_err(|e| format!("Hedef klasör oluşturulamadı: {e}"))?;

    let (target_file, final_path, is_tar_zst) = match h.payload_kind {
        PayloadKind::SingleFile => {
            let p = dest_dir.join(&safe_name);
            (p.clone(), p, false)
        }
        PayloadKind::TarZstDirectory => {
            let tmp = env::temp_dir().join(format!(
                "boru-dec-{}-{}.tar.zst",
                std::process::id(),
                rand::random::<u64>()
            ));
            (tmp, dest_dir.join(&safe_name), true)
        }
    };

    let mut out = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&target_file)
        .map_err(|e| format!("Çıktı dosyası açılamadı: {e}"))?;
    let _ = out.set_permissions(fs::Permissions::from_mode(0o600));

    let dec_res = decrypt_chunks(
        &mut input,
        Some(&mut out),
        &cipher,
        &h,
        total_size,
        cancel,
        progress,
    );
    if let Err(err) = dec_res {
        let _ = fs::remove_file(&target_file);
        return Err(err);
    }
    let _ = out.sync_all();
    drop(out);

    if is_tar_zst {
        progress(0.92, "Klasör arşivi güvenle açılıyor...");
        let unpack_res = unpack_safe_tar_zst(&target_file, dest_dir);
        let _ = secure_wipe_path(&target_file);
        unpack_res?;
    }

    progress(1.0, "Şifre çözme tamamlandı");
    Ok(final_path)
}

pub fn verify_boruenc_integrity(
    enc_path: &Path,
    passphrase: &str,
    device_key: Option<&[u8; 32]>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<String, String> {
    if passphrase.is_empty() {
        return Err("Doğrulama için parola gerekli.".into());
    }
    let mut input = File::open(enc_path).map_err(|e| format!("Dosya açılamadı: {e}"))?;
    let total_size = input.metadata().map(|m| m.len()).unwrap_or(0);
    if total_size < HEADER_LEN as u64 {
        return Err("Dosya çok kısa; geçerli bir .boruenc başlığı yok.".into());
    }

    let mut raw_header = [0u8; HEADER_LEN];
    input
        .read_exact(&mut raw_header)
        .map_err(|e| format!("Başlık okunamadı: {e}"))?;
    let h = parse_header(raw_header)?;

    if h.key_mode == BoruKeyMode::DeviceBound {
        let dk = device_key.ok_or_else(|| {
            format!(
                "Cihaza kilitli dosya (Anahtar ID: {}).",
                fingerprint_hex(&h.key_fp)
            )
        })?;
        if key_fingerprint(dk) != h.key_fp {
            return Err("Cihaz anahtarı (.borukey) uyuşmuyor.".into());
        }
    }

    let kdf = KdfParams {
        m_cost_kib: h.m_cost_kib,
        t_cost: h.t_cost,
        p_cost: h.p_cost,
    };
    let key = derive_boruenc_key(passphrase, h.key_mode, device_key, &h.salt, kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let _meta = read_and_decrypt_meta(&mut input, &cipher, &h)?;
    let verified_bytes = decrypt_chunks(
        &mut input,
        None,
        &cipher,
        &h,
        total_size,
        cancel,
        progress,
    )?;
    Ok(format!(
        "Bütünlük doğrulandı: {verified_bytes} bayt Poly1305 imzası sağlam."
    ))
}

fn read_and_decrypt_meta(
    input: &mut File,
    cipher: &XChaCha20Poly1305,
    h: &ParsedHeader,
) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 4];
    input
        .read_exact(&mut len_buf)
        .map_err(|_| "Üstveri uzunluğu okunamadı (dosya kesilmiş).".to_string())?;
    let meta_len = u32::from_le_bytes(len_buf) as usize;
    if !(16..=64 * 1024).contains(&meta_len) {
        return Err("Geçersiz üstveri boyutu.".into());
    }
    let mut meta_ct = vec![0u8; meta_len];
    input
        .read_exact(&mut meta_ct)
        .map_err(|_| "Üstveri bloğu okunamadı (dosya kesilmiş).".to_string())?;
    let nonce = make_nonce(&h.nonce_prefix, META_CHUNK_IDX);
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &meta_ct,
                aad: &h.raw,
            },
        )
        .map_err(|_| "Parola yanlış, dosya değiştirilmiş veya BörüOS anahtarı uyuşmuyor.".to_string())
}

fn decrypt_chunks(
    input: &mut File,
    mut out: Option<&mut File>,
    cipher: &XChaCha20Poly1305,
    h: &ParsedHeader,
    total_size: u64,
    cancel: &AtomicBool,
    progress: &dyn Fn(f64, &str),
) -> Result<u64, String> {
    let mut chunk_idx: u64 = 0;
    let mut read_enc: u64 = HEADER_LEN as u64;
    let mut total_plain: u64 = 0;
    let mut len_buf = [0u8; 4];

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("İşlem iptal edildi.".into());
        }
        input
            .read_exact(&mut len_buf)
            .map_err(|_| "Şifreli dosya beklenmeden sona erdi (kesilmiş dosya).".to_string())?;
        let ct_len = u32::from_le_bytes(len_buf) as usize;
        if !(16..=CHUNK_SIZE + 64).contains(&ct_len) {
            return Err("Geçersiz şifreli parça boyutu.".into());
        }
        let mut ct = vec![0u8; ct_len];
        input
            .read_exact(&mut ct)
            .map_err(|_| "Şifreli parça eksik (kesilmiş dosya).".to_string())?;
        read_enc = read_enc.saturating_add(4 + ct_len as u64);

        let nonce = make_nonce(&h.nonce_prefix, chunk_idx);
        let aad_non_final = make_chunk_aad(&h.raw, chunk_idx, false);
        let (pt, is_final) = match cipher.decrypt(
            &nonce,
            Payload {
                msg: &ct,
                aad: &aad_non_final,
            },
        ) {
            Ok(data) => (data, false),
            Err(_) => {
                let aad_final = make_chunk_aad(&h.raw, chunk_idx, true);
                let data = cipher
                    .decrypt(
                        &nonce,
                        Payload {
                            msg: &ct,
                            aad: &aad_final,
                        },
                    )
                    .map_err(|_| {
                        "Doğrulama başarısız: şifreli veri kurcalanmış veya bozulmuş.".to_string()
                    })?;
                (data, true)
            }
        };

        if let Some(ref mut writer) = out {
            writer
                .write_all(&pt)
                .map_err(|e| format!("Çıktı yazma hatası: {e}"))?;
        }
        total_plain = total_plain.saturating_add(pt.len() as u64);

        let frac = if total_size > 0 {
            0.20 + 0.72 * (read_enc as f64 / total_size as f64).min(1.0)
        } else {
            0.90
        };
        progress(frac, "Çözülüyor ve Poly1305 doğrulanıyor...");

        if is_final {
            // Reject trailing unexpected bytes after final chunk
            let mut extra = [0u8; 1];
            if input.read(&mut extra).unwrap_or(0) != 0 {
                return Err("Son parça sonrası beklenmeyen veri tespit edildi (bütünlük ihlali).".into());
            }
            break;
        }
        chunk_idx = chunk_idx
            .checked_add(1)
            .ok_or_else(|| "Parça sayacı taştı.".to_string())?;
    }

    Ok(total_plain)
}

fn sanitize_basename(name: &str) -> String {
    let clean = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("cozulen_dosya");
    if clean.is_empty() || clean == "." || clean == ".." {
        "cozulen_dosya".into()
    } else {
        clean.to_string()
    }
}

fn unpack_safe_tar_zst(tar_zst_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = File::open(tar_zst_path).map_err(|e| format!("Paket açılamadı: {e}"))?;
    let dec = zstd::stream::Decoder::new(file)
        .map_err(|e| format!("Zstd çözücü hatası: {e}"))?;
    let mut archive = tar::Archive::new(dec);
    let dest_canon = fs::canonicalize(dest_dir)
        .map_err(|e| format!("Hedef dizin çözümlenemedi: {e}"))?;

    for entry_res in archive
        .entries()
        .map_err(|e| format!("Tar girişi okunamadı: {e}"))?
    {
        let mut entry = entry_res.map_err(|e| format!("Tar öğe hatası: {e}"))?;
        let rel = entry
            .path()
            .map_err(|e| format!("Tar yolu hatası: {e}"))?
            .into_owned();
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
        {
            return Err(format!("Güvensiz tar yolu engellendi: {}", rel.display()));
        }
        if entry.header().entry_type().is_symlink() || entry.header().entry_type().is_hard_link() {
            return Err(format!("Güvenlik gereği bağlantı atlandı/engellendi: {}", rel.display()));
        }
        let target = dest_canon.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Dizin oluşturulamadı: {e}"))?;
        }
        if !target.starts_with(&dest_canon) {
            return Err(format!("Hedef dışına taşma engellendi: {}", rel.display()));
        }
        entry
            .unpack(&target)
            .map_err(|e| format!("Çıkarma hatası: {e}"))?;
    }
    Ok(())
}

/// Overwrite file contents with CSPRNG bytes, then zeros, sync, and unlink.
pub fn secure_wipe_path(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| format!("Dizin okunamadı: {e}"))? {
            let child = entry.map_err(|e| format!("Öğe okunamadı: {e}"))?.path();
            secure_wipe_path(&child)?;
        }
        fs::remove_dir(path).map_err(|e| format!("Dizin silinemedi: {e}"))?;
        return Ok(());
    }

    let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len > 0 {
        if let Ok(mut f) = OpenOptions::new().write(true).open(path) {
            let mut buf = vec![0u8; 64 * 1024];
            let mut rem = len;
            while rem > 0 {
                let n = (rem.min(buf.len() as u64)) as usize;
                OsRng.fill_bytes(&mut buf[..n]);
                let _ = f.write_all(&buf[..n]);
                rem -= n as u64;
            }
            let _ = f.sync_all();
            let _ = std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(0));
            buf.fill(0);
            rem = len;
            while rem > 0 {
                let n = (rem.min(buf.len() as u64)) as usize;
                let _ = f.write_all(&buf[..n]);
                rem -= n as u64;
            }
            let _ = f.sync_all();
        }
    }
    fs::remove_file(path).map_err(|e| format!("Dosya silinemedi: {e}"))?;
    Ok(())
}

/// Compute simple password strength score (0..=100) and Turkish label.
pub fn evaluate_password_strength(pw: &str) -> (u8, &'static str) {
    if pw.is_empty() {
        return (0, "Parola girilmedi");
    }
    let mut score: u16 = 0;
    let len = pw.chars().count();
    score += (len.min(16) as u16) * 4;
    if pw.chars().any(|c| c.is_ascii_lowercase()) {
        score += 10;
    }
    if pw.chars().any(|c| c.is_ascii_uppercase()) {
        score += 10;
    }
    if pw.chars().any(|c| c.is_ascii_digit()) {
        score += 10;
    }
    if pw.chars().any(|c| !c.is_alphanumeric()) {
        score += 16;
    }
    if len >= 14 {
        score += 10;
    }
    let clamped = score.min(100) as u8;
    let label = match clamped {
        0..=39 => "Zayıf",
        40..=69 => "Orta",
        70..=89 => "Güçlü",
        _ => "Çok Güçlü",
    };
    (clamped, label)
}
