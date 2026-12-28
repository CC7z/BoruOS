//! HTTPS-only HTTP client, ~/.cache/boru-store/ disk cache, TRY FX conversion,
//! unique temporary directories, and flat matte SVG fallback emblems for BörüStore.

use std::collections::BTreeMap;
use std::env;
use std::fs::{self, DirBuilder, File};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const USER_AGENT: &str = "BoruStore/2.0 (+https://boruos.local)";
pub const FX_TTL_SECONDS: u64 = 1800;
pub const STORES_TTL_SECONDS: u64 = 21_600;
pub const MEDIA_TTL_SECONDS: u64 = 7 * 86_400;
const MAX_REDIRECTS: usize = 5;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FxRatesInfo {
    pub rates: BTreeMap<String, f64>,
    pub source: String,
    pub fetched_ts: u64,
    pub updated_at: String,
}

impl Default for FxRatesInfo {
    fn default() -> Self {
        Self {
            rates: default_fx_rates(),
            source: "fallback".into(),
            fetched_ts: unix_now_secs(),
            updated_at: now_iso(),
        }
    }
}

pub fn default_fx_rates() -> BTreeMap<String, f64> {
    let mut m = BTreeMap::new();
    m.insert("USD".into(), 38.50);
    m.insert("EUR".into(), 41.80);
    m.insert("GBP".into(), 48.90);
    m.insert("TRY".into(), 1.0);
    m
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
}

pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("boru-os")
}

pub fn data_dir() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
}

pub fn cache_dir() -> PathBuf {
    env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".cache"))
        .join("boru-store")
}

pub fn media_cache_dir() -> PathBuf {
    cache_dir().join("media")
}

pub fn watchlist_path() -> PathBuf {
    env_path_or("BORU_STORE_WATCHLIST", || {
        config_dir().join("store-watchlist.json")
    })
}

pub fn store_config_path() -> PathBuf {
    env_path_or("BORU_STORE_CONFIG", || {
        config_dir().join("store-config.json")
    })
}

pub fn maintenance_log_path() -> PathBuf {
    env_path_or("BORU_STORE_MAINT_LOG", || {
        config_dir().join("store-maintenance-log.json")
    })
}

pub fn protondb_cache_path() -> PathBuf {
    env_path_or("BORU_STORE_PROTONDB_CACHE", || {
        cache_dir().join("protondb-cache.json")
    })
}

pub fn proton_tools_dir() -> PathBuf {
    env_path_or("BORU_PROTON_TOOLS_DIR", || {
        home_dir()
            .join(".local")
            .join("share")
            .join("Steam")
            .join("compatibilitytools.d")
    })
}

pub fn proton_default_config_path() -> PathBuf {
    env_path_or("BORU_PROTON_CONFIG", || {
        config_dir().join("proton-default.json")
    })
}

pub fn proton_env_dropin_path() -> PathBuf {
    env_path_or("BORU_PROTON_ENV_DROPIN", || {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".config"))
            .join("environment.d")
            .join("60-boru-proton.conf")
    })
}

fn env_path_or<F: FnOnce() -> PathBuf>(key: &str, default_fn: F) -> PathBuf {
    if let Ok(val) = env::var(key) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            if let Some(rest) = trimmed.strip_prefix("~/") {
                return home_dir().join(rest);
            }
            return PathBuf::from(trimmed);
        }
    }
    default_fn()
}

/// RAII unique temporary directory under `std::env::temp_dir()` (PID + timestamp + counter).
/// Never uses predictable or hardcoded `/tmp/...` paths.
pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub fn new(prefix: &str) -> Result<Self, String> {
        let safe_prefix: String = prefix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let safe_prefix = if safe_prefix.is_empty() {
            "boru-store".to_string()
        } else {
            safe_prefix
        };

        let base = env::temp_dir();
        let pid = std::process::id();

        for _ in 0..32 {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let candidate = base.join(format!("{safe_prefix}-{pid}-{nanos:x}-{seq}"));
            let mut builder = DirBuilder::new();
            #[cfg(unix)]
            {
                builder.mode(0o700);
            }
            match builder.create(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    return Err(format!(
                        "Geçici dizin oluşturulamadı ({}): {err}",
                        candidate.display()
                    ));
                }
            }
        }
        Err("Benzersiz geçici dizin oluşturulamadı.".into())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Enforce strict HTTPS-only URLs. Rejects `http://`, `file://`, `ftp://`, empty hosts,
/// embedded credentials, whitespace, and control characters.
pub fn validate_https_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("Boş URL reddedildi.".into());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("URL içinde boşluk veya denetim karakteri bulunamaz.".into());
    }
    if trimmed.len() <= 8 || !trimmed[..8].eq_ignore_ascii_case("https://") {
        return Err(format!(
            "Yalnızca HTTPS bağlantılarına izin verilir (reddedildi: {trimmed})"
        ));
    }

    let rest = &trimmed[8..];
    let authority_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err("URL ana bilgisayar (host) adı eksik.".into());
    }
    if authority.contains('@') {
        return Err("URL içinde kimlik bilgisi (@) kabul edilmez.".into());
    }

    let host = if authority.starts_with('[') {
        let Some(end_bracket) = authority.find(']') else {
            return Err("Geçersiz IPv6 URL biçimi.".into());
        };
        &authority[1..end_bracket]
    } else {
        authority.split(':').next().unwrap_or("")
    };

    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        return Err(format!("Geçersiz HTTPS ana bilgisayar adı: {host}"));
    }

    let normalized = format!("https://{rest}");
    Ok(normalized)
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push_str("%20"),
            b => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

pub fn build_url_with_query(base: &str, params: &[(&str, &str)]) -> Result<String, String> {
    let clean = validate_https_url(base)?;
    if params.is_empty() {
        return Ok(clean);
    }
    let qs: String = params
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let sep = if clean.contains('?') { '&' } else { '?' };
    Ok(format!("{clean}{sep}{qs}"))
}

fn build_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(timeout_secs.min(15)))
        .timeout_read(Duration::from_secs(timeout_secs))
        .timeout_write(Duration::from_secs(timeout_secs))
        .user_agent(USER_AGENT)
        .redirects(0)
        .build()
}

fn resolve_redirect_https(current_url: &str, location: &str) -> Result<String, String> {
    let loc = location.trim();
    if loc.starts_with('/') && !loc.starts_with("//") {
        let rest = &current_url[8..];
        let origin_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let origin = &rest[..origin_end];
        return validate_https_url(&format!("https://{origin}{loc}"));
    }
    if let Some(after_slashes) = loc.strip_prefix("//") {
        return validate_https_url(&format!("https://{after_slashes}"));
    }
    validate_https_url(loc)
}

fn execute_https_get(
    url: &str,
    headers: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<ureq::Response, String> {
    let mut current = validate_https_url(url)?;
    let agent = build_agent(timeout_secs);

    for _hop in 0..=MAX_REDIRECTS {
        let mut req = agent.get(&current);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        match req.call() {
            Ok(resp) => {
                let status = resp.status();
                if matches!(status, 301 | 302 | 303 | 307 | 308) {
                    let Some(loc) = resp.header("location") else {
                        return Err(format!("Yönlendirme hedefi eksik ({status})"));
                    };
                    current = resolve_redirect_https(&current, loc)?;
                    continue;
                }
                return Ok(resp);
            }
            Err(ureq::Error::Status(code, resp)) => {
                if matches!(code, 301 | 302 | 303 | 307 | 308) {
                    if let Some(loc) = resp.header("location") {
                        current = resolve_redirect_https(&current, loc)?;
                        continue;
                    }
                }
                return Err(format!("HTTPS isteği başarısız (HTTP {code}): {current}"));
            }
            Err(ureq::Error::Transport(e)) => {
                return Err(format!("HTTPS aktarım hatası ({current}): {e}"));
            }
        }
    }
    Err(format!("Çok fazla HTTPS yönlendirmesi: {url}"))
}

pub fn http_get_text(
    url: &str,
    headers: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<String, String> {
    let resp = execute_https_get(url, headers, timeout_secs)?;
    resp.into_string()
        .map_err(|e| format!("HTTPS metin okuma hatası: {e}"))
}

pub fn http_get_json(
    url: &str,
    headers: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<Value, String> {
    let mut hdrs: Vec<(&str, &str)> = vec![("Accept", "application/json")];
    hdrs.extend_from_slice(headers);
    let raw = http_get_text(url, &hdrs, timeout_secs)?;
    serde_json::from_str(&raw).map_err(|e| format!("JSON ayrıştırma hatası: {e}"))
}

pub fn http_post_json(
    url: &str,
    payload: &Value,
    headers: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<Value, String> {
    let clean = validate_https_url(url)?;
    let agent = build_agent(timeout_secs);
    let mut req = agent
        .post(&clean)
        .set("Accept", "application/json")
        .set("Content-Type", "application/json");
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let resp = req
        .send_json(payload.clone())
        .map_err(|e| format!("HTTPS POST hatası ({clean}): {e}"))?;
    let raw = resp
        .into_string()
        .map_err(|e| format!("HTTPS yanıt okuma hatası: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("JSON ayrıştırma hatası: {e}"))
}

pub fn http_get_bytes(
    url: &str,
    max_bytes: usize,
    headers: &[(&str, &str)],
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    let resp = execute_https_get(url, headers, timeout_secs)?;
    let mut reader = resp.into_reader().take((max_bytes as u64).saturating_add(1));
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("HTTPS bayt okuma hatası: {e}"))?;
    if buf.len() > max_bytes {
        return Err("Yanıt boyutu sınırı aşıldı.".into());
    }
    Ok(buf)
}

pub fn http_download_file<F>(
    url: &str,
    dest: &Path,
    timeout_secs: u64,
    on_progress: Option<F>,
) -> Result<u64, String>
where
    F: FnMut(u64, u64),
{
    let resp = execute_https_get(url, &[], timeout_secs)?;
    let total = resp
        .header("content-length")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| "Geçersiz Content-Length".to_owned())
        })
        .transpose()?;
    save_download(resp.into_reader(), dest, total, on_progress)
}

fn save_download(
    mut reader: impl Read,
    dest: &Path,
    total: Option<u64>,
    mut on_progress: Option<impl FnMut(u64, u64)>,
) -> Result<u64, String> {
    write_atomic(dest, |file| {
        let mut chunk = [0u8; 65_536];
        let mut done = 0u64;
        loop {
            let n = reader
                .read(&mut chunk)
                .map_err(|e| format!("İndirme okuma hatası: {e}"))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if total.is_some_and(|size| done > size) {
                return Err("İndirme bildirilen dosya boyutunu aştı.".into());
            }
            file.write_all(&chunk[..n])
                .map_err(|e| format!("İndirme yazma hatası: {e}"))?;
            if let Some(cb) = on_progress.as_mut() {
                cb(done, total.unwrap_or(0));
            }
        }
        if let Some(size) = total {
            if done != size {
                return Err(format!("Eksik indirme: {done}/{size} bayt."));
            }
        }
        Ok(done)
    })
}

pub fn sha256_hex(input: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input);
    let bytes = hasher.finalize();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

pub fn write_atomic_bytes(dest: &Path, data: &[u8]) -> Result<(), String> {
    write_atomic(dest, |file| {
        file.write_all(data)
            .map_err(|e| format!("Geçici dosya yazılamadı: {e}"))
    })
}

// Keep partially written responses out of the cache and install path.
fn write_atomic<T>(
    dest: &Path,
    write: impl FnOnce(&mut File) -> Result<T, String>,
) -> Result<T, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Dizin oluşturulamadı ({}): {e}", parent.display()))?;
    }
    let fname = dest.file_name().and_then(|n| n.to_str()).unwrap_or("cache");
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dest.with_file_name(format!(".{fname}.{}.{seq}.tmp", std::process::id()));
    let mut file = File::create_new(&tmp).map_err(|e| format!("Geçici dosya açılamadı: {e}"))?;
    let result = write(&mut file).and_then(|value| {
        file.flush()
            .map_err(|e| format!("Dosya tamamlanamadı: {e}"))?;
        fs::rename(&tmp, dest).map_err(|e| format!("Atomik yeniden adlandırma başarısız: {e}"))?;
        Ok(value)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn write_atomic_json<T: Serialize>(dest: &Path, val: &T) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(val)
        .map_err(|e| format!("JSON serileştirme hatası: {e}"))?;
    text.push('\n');
    write_atomic_bytes(dest, text.as_bytes())
}

#[derive(Serialize, Deserialize)]
struct DiskCacheEnvelope {
    ts: u64,
    url: String,
    data: Value,
}

pub fn read_cached_json(cache_root: &Path, key: &str, ttl_secs: u64) -> Option<Value> {
    let digest = sha256_hex(key.as_bytes());
    let path = cache_root.join(format!("http-{}.json", &digest[..24]));
    let raw = fs::read_to_string(&path).ok()?;
    let env: DiskCacheEnvelope = serde_json::from_str(&raw).ok()?;
    let now = unix_now_secs();
    if now.saturating_sub(env.ts) < ttl_secs {
        Some(env.data)
    } else {
        None
    }
}

pub fn write_cached_json(cache_root: &Path, key: &str, url: &str, data: &Value) -> Result<PathBuf, String> {
    let digest = sha256_hex(key.as_bytes());
    let path = cache_root.join(format!("http-{}.json", &digest[..24]));
    let env = DiskCacheEnvelope {
        ts: unix_now_secs(),
        url: url.to_string(),
        data: data.clone(),
    };
    write_atomic_json(&path, &env)?;
    Ok(path)
}

pub fn http_get_json_cached(
    url: &str,
    ttl_secs: u64,
    headers: &[(&str, &str)],
    timeout_secs: u64,
    cache_root: Option<&Path>,
) -> Result<Value, String> {
    let clean = validate_https_url(url)?;
    let root = cache_root.map(PathBuf::from).unwrap_or_else(cache_dir);
    if let Some(hit) = read_cached_json(&root, &clean, ttl_secs) {
        return Ok(hit);
    }
    let fresh = http_get_json(&clean, headers, timeout_secs)?;
    let _ = write_cached_json(&root, &clean, &clean, &fresh);
    Ok(fresh)
}

pub fn fetch_fx_rates_try(cache_path: Option<&Path>, force: bool, allow_network: bool) -> FxRatesInfo {
    let cpath = cache_path
        .map(PathBuf::from)
        .unwrap_or_else(|| cache_dir().join("fx-cache.json"));
    let now = unix_now_secs();

    if !force && cpath.is_file() {
        if let Ok(raw) = fs::read_to_string(&cpath) {
            if let Ok(cached) = serde_json::from_str::<FxRatesInfo>(&raw) {
                if now.saturating_sub(cached.fetched_ts) < FX_TTL_SECONDS
                    && cached.rates.get("USD").copied().unwrap_or(0.0) > 1.0
                {
                    return cached;
                }
            }
        }
    }

    let mut rates = default_fx_rates();
    let mut source = "fallback".to_string();

    if allow_network {
        if let Ok(data) = http_get_json("https://open.er-api.com/v6/latest/USD", &[], 6) {
            if let Some(parsed) = parse_fx_rates_object(&data) {
                rates = parsed;
                source = "open.er-api.com".into();
            }
        }
        if source == "fallback" {
            if let Ok(url) = build_url_with_query(
                "https://api.frankfurter.app/latest",
                &[("from", "USD"), ("to", "TRY,EUR,GBP")],
            ) {
                if let Ok(data) = http_get_json(&url, &[], 6) {
                    if let Some(parsed) = parse_fx_rates_object(&data) {
                        rates = parsed;
                        source = "frankfurter.app".into();
                    }
                }
            }
        }
    }

    let info = FxRatesInfo {
        rates,
        source: source.clone(),
        fetched_ts: now,
        updated_at: now_iso(),
    };
    if source != "fallback" {
        let _ = write_atomic_json(&cpath, &info);
    }
    info
}

fn parse_fx_rates_object(data: &Value) -> Option<BTreeMap<String, f64>> {
    let raw_rates = data.get("rates")?.as_object()?;
    let try_per_usd = raw_rates.get("TRY")?.as_f64()?;
    if try_per_usd <= 1.0 {
        return None;
    }
    let eur_per_usd = raw_rates
        .get("EUR")
        .and_then(|v| v.as_f64())
        .filter(|v| *v > 0.0)
        .unwrap_or(0.92);
    let gbp_per_usd = raw_rates
        .get("GBP")
        .and_then(|v| v.as_f64())
        .filter(|v| *v > 0.0)
        .unwrap_or(0.79);

    let mut m = BTreeMap::new();
    m.insert("USD".into(), (try_per_usd * 10_000.0).round() / 10_000.0);
    m.insert(
        "EUR".into(),
        ((try_per_usd / eur_per_usd) * 10_000.0).round() / 10_000.0,
    );
    m.insert(
        "GBP".into(),
        ((try_per_usd / gbp_per_usd) * 10_000.0).round() / 10_000.0,
    );
    m.insert("TRY".into(), 1.0);
    Some(m)
}

pub fn convert_to_try(amount: f64, currency: &str, rates: Option<&BTreeMap<String, f64>>) -> f64 {
    if amount <= 0.0 {
        return 0.0;
    }
    let cur = currency.trim().to_ascii_uppercase();
    if cur.is_empty() || cur == "TRY" {
        return (amount * 100.0).round() / 100.0;
    }
    let defaults = default_fx_rates();
    let rmap = rates.unwrap_or(&defaults);
    let factor = rmap
        .get(&cur)
        .copied()
        .or_else(|| rmap.get("USD").copied())
        .unwrap_or(38.50);
    ((amount * factor) * 100.0).round() / 100.0
}

pub fn format_try(amount: Option<f64>) -> String {
    let Some(val) = amount else {
        return "—".into();
    };
    if val <= 0.0 {
        return "Ücretsiz".into();
    }
    let rounded = (val * 100.0).round() as u64;
    let whole = rounded / 100;
    let frac = rounded % 100;
    let whole_str = whole.to_string();
    let mut grouped = String::with_capacity(whole_str.len() + 4);
    for (idx, ch) in whole_str.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    let grouped_fwd: String = grouped.chars().rev().collect();
    format!("₺{grouped_fwd},{frac:02}")
}

pub fn detect_image_ext(raw: &[u8]) -> Option<&'static str> {
    if raw.len() < 12 {
        return None;
    }
    if raw.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(".png");
    }
    if raw.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(".jpg");
    }
    if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        return Some(".gif");
    }
    if &raw[0..4] == b"RIFF" && &raw[8..12] == b"WEBP" {
        return Some(".webp");
    }
    let head = String::from_utf8_lossy(&raw[..raw.len().min(2048)]).to_ascii_lowercase();
    let trimmed = head.trim_start();
    if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg")) {
        return Some(".svg");
    }
    None
}

pub fn fetch_image_cached(
    url: &str,
    allow_network: bool,
    max_bytes: usize,
    timeout_secs: u64,
    cache_root: Option<&Path>,
) -> Option<PathBuf> {
    let clean = validate_https_url(url).ok()?;
    let mroot = cache_root.map(PathBuf::from).unwrap_or_else(media_cache_dir);
    let digest = &sha256_hex(clean.as_bytes())[..24];
    let now = unix_now_secs();

    for ext in [".png", ".jpg", ".webp", ".gif", ".svg"] {
        let cand = mroot.join(format!("{digest}{ext}"));
        if let Ok(meta) = fs::metadata(&cand) {
            if meta.is_file() && meta.len() > 16 && meta.len() <= max_bytes as u64 {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                if now.saturating_sub(mtime) < MEDIA_TTL_SECONDS {
                    return Some(cand);
                }
            }
        }
    }

    if !allow_network {
        return None;
    }
    let raw = http_get_bytes(&clean, max_bytes, &[], timeout_secs).ok()?;
    let ext = detect_image_ext(&raw)?;
    let target = mroot.join(format!("{digest}{ext}"));
    write_atomic_bytes(&target, &raw).ok()?;
    Some(target)
}

fn source_accent(source_key: &str) -> &'static str {
    match source_key.trim().to_ascii_lowercase().as_str() {
        "steam" | "pacman" | "core" | "flatpak" | "aur" => "#35536B",
        "epic" => "#2B3033",
        "gog" | "extra" | "fdroid" | "playstore" | "waydroid" | "artcraft" => "#5E8B7E",
        "humble" | "proton" => "#C84B31",
        "fanatical" | "multilib" | "neostore" | "appimage" => "#D49B35",
        _ => "#35536B",
    }
}

fn monogram(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect();
    if words.is_empty() {
        return "B".into();
    }
    if words.len() == 1 {
        return words[0].chars().take(2).collect::<String>().to_uppercase();
    }
    let a = words[0].chars().next().unwrap_or('B');
    let b = words[1].chars().next().unwrap_or('S');
    format!("{a}{b}").to_uppercase()
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Generate and cache a flat-matte Börü OS v2.0 SVG emblem (0px borders, no shadows/gradients).
pub fn render_fallback_logo_svg(
    name: &str,
    source_key: &str,
    mode: &str,
    width: u32,
    height: u32,
    cache_root: Option<&Path>,
) -> Result<PathBuf, String> {
    let is_dark = mode.trim().eq_ignore_ascii_case("dark");
    let skey = source_key.trim().to_ascii_lowercase();
    let mut accent = source_accent(&skey);
    if is_dark && accent == "#2B3033" {
        accent = "#5E8B7E";
    }
    let bg = if is_dark { "#31373B" } else { "#E8DAC9" };
    let fg = if is_dark { "#F2E6D8" } else { "#2B3033" };
    let label_text = xml_escape(&monogram(name));
    let w = width.max(24);
    let h = height.max(24);

    let key = format!("{skey}|{label_text}|{accent}|{bg}|{fg}|{w}x{h}");
    let digest = &sha256_hex(key.as_bytes())[..16];
    let mroot = cache_root
        .map(PathBuf::from)
        .unwrap_or_else(media_cache_dir)
        .join("fallback");
    let out = mroot.join(format!("emblem-{digest}.svg"));
    if fs::metadata(&out).map(|m| m.len() > 40).unwrap_or(false) {
        return Ok(out);
    }

    let font_size = ((w.min(h) as f32) * 0.38).max(12.0) as u32;
    let bar_h = ((h as f32) * 0.12).max(4.0) as u32;
    let rx = 10u32;

    let svg = if h >= 96 && (w as f32) > (h as f32) * 1.4 {
        let badge_w = ((skey.len() as u32) * 9 + 18).clamp(64, w.saturating_sub(24).max(64));
        let tag_label = xml_escape(&skey.to_uppercase().chars().take(14).collect::<String>());
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
             <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" rx=\"{rx}\" fill=\"{bg}\"/>\
             <rect x=\"0\" y=\"{}\" width=\"{w}\" height=\"{bar_h}\" fill=\"{accent}\"/>\
             <rect x=\"12\" y=\"10\" width=\"{badge_w}\" height=\"20\" rx=\"6\" fill=\"{accent}\"/>\
             <text x=\"{:.1}\" y=\"24\" text-anchor=\"middle\" font-family=\"JetBrains Mono, monospace\" font-size=\"10\" font-weight=\"700\" fill=\"#FAF4EC\">{tag_label}</text>\
             <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"IBM Plex Sans, sans-serif\" font-size=\"{font_size}\" font-weight=\"700\" fill=\"{fg}\">{label_text}</text>\
             </svg>\n",
            h - bar_h,
            12.0 + (badge_w as f32) / 2.0,
            (w as f32) / 2.0,
            (h as f32) * 0.62,
        )
    } else {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\
             <rect x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" rx=\"{rx}\" fill=\"{bg}\"/>\
             <rect x=\"0\" y=\"{}\" width=\"{w}\" height=\"{bar_h}\" fill=\"{accent}\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"IBM Plex Sans, sans-serif\" font-size=\"{font_size}\" font-weight=\"700\" fill=\"{fg}\">{label_text}</text>\
             </svg>\n",
            h - bar_h,
            (w as f32) / 2.0,
            ((h - bar_h) as f32) / 2.0 + (font_size as f32) * 0.36,
        )
    };

    write_atomic_bytes(&out, svg.as_bytes())?;
    Ok(out)
}

/// Pure-Rust PATH executable search (no external `which` or shell needed).
pub fn find_in_path(binary: &str) -> Option<PathBuf> {
    if binary.is_empty() {
        return None;
    }
    let p = Path::new(binary);
    if p.components().count() > 1 {
        return is_executable_file(p).then(|| p.to_path_buf());
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(binary);
        if is_executable_file(&cand) {
            return Some(cand);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Run a direct executable with argv (NEVER invokes `sh` or `bash`).
pub fn run_cmd_args(program: &str, args: &[String]) -> Result<(i32, String, String), String> {
    if matches!(program, "sh" | "bash" | "/bin/sh" | "/bin/bash" | "/usr/bin/sh" | "/usr/bin/bash") {
        return Err("Doğrudan kabuk (sh/bash) çalıştırılması güvenlik nedeniyle yasaktır.".into());
    }
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    Ok((code, stdout, stderr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_reports_written_bytes_and_publishes_only_on_completion() {
        let dir = TempDirGuard::new("boru-progress").unwrap();
        let dest = dir.path().join("package.tar.gz");
        let bytes = vec![42; 131_111];
        let size = bytes.len() as u64;
        for total in [Some(size), None] {
            fs::write(&dest, b"previous").unwrap();
            let mut events = Vec::new();
            let count = save_download(
                &bytes[..],
                &dest,
                total,
                Some(|done, length| {
                    assert_eq!(fs::read(&dest).unwrap(), b"previous");
                    events.push((done, length));
                }),
            )
            .unwrap();
            let reported = total.unwrap_or(0);
            assert_eq!(
                events,
                [(65_536, reported), (131_072, reported), (size, reported)]
            );
            assert_eq!(count, size);
            assert_eq!(fs::read(&dest).unwrap(), bytes);
        }
    }

    #[test]
    fn incomplete_or_oversized_download_preserves_previous_file() {
        let dir = TempDirGuard::new("boru-truncated").unwrap();
        let dest = dir.path().join("package.tar.gz");
        fs::write(&dest, b"previous").unwrap();
        for total in [0, 2, 10] {
            let result = save_download(&b"data"[..], &dest, Some(total), None::<fn(u64, u64)>);
            assert!(result.is_err());
            assert_eq!(fs::read(&dest).unwrap(), b"previous");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn interrupted_download_cleans_up_temporary_file() {
        struct Interrupted;
        impl Read for Interrupted {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::ConnectionReset.into())
            }
        }
        let dir = TempDirGuard::new("boru-interrupted").unwrap();
        let dest = dir.path().join("package.tar.gz");
        let reader = (&b"partial"[..]).chain(Interrupted);
        assert!(save_download(reader, &dest, None, None::<fn(u64, u64)>).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn offline_media_respects_size_limit_and_cache_key() {
        let td = TempDirGuard::new("boru-offline-media").unwrap();
        let url = "https://example.org/cover.svg";
        let path = td.path().join(format!("{}.svg", &sha256_hex(url.as_bytes())[..24]));
        let cached = |limit| fetch_image_cached(url, false, limit, 1, Some(td.path()));
        assert_eq!(cached(512), None);
        fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#).unwrap();
        assert_eq!(cached(20), None);
        assert_eq!(cached(512), Some(path));
    }

    #[test]
    fn fallback_cover_keeps_source_and_theme_separate() {
        let td = TempDirGuard::new("boru-covers").unwrap();
        let logo = |src, mode| {
            render_fallback_logo_svg("Test Game", src, mode, 240, 120, Some(td.path())).unwrap()
        };
        let steam = logo("steam", "light");
        let aur = logo("aur", "light");
        assert_ne!(steam, aur);
        assert_ne!(steam, logo("steam", "dark"));
        assert!(fs::read_to_string(steam).unwrap().contains("STEAM"));
        assert!(fs::read_to_string(aur).unwrap().contains("AUR"));
    }

    #[test]
    fn https_validator_accepts_https_and_rejects_insecure_schemes() {
        assert_eq!(
            validate_https_url("https://flathub.org/api/v2/search").unwrap(),
            "https://flathub.org/api/v2/search"
        );
        assert_eq!(
            validate_https_url("HTTPS://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases").unwrap(),
            "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases"
        );

        // Must reject HTTP, file://, ftp://, data:, empty host, embedded creds, whitespace
        assert!(validate_https_url("http://flathub.org/api/v2/search").is_err());
        assert!(validate_https_url("file:///etc/passwd").is_err());
        assert!(validate_https_url("ftp://example.com/pkg.tar.gz").is_err());
        assert!(validate_https_url("data:text/plain;base64,SGVsbG8=").is_err());
        assert!(validate_https_url("https:///etc/passwd").is_err());
        assert!(validate_https_url("https://user:pass@example.com/x").is_err());
        assert!(validate_https_url("https://example.com/a b").is_err());
        assert!(validate_https_url("").is_err());
    }

    #[test]
    fn http_functions_reject_http_and_file_before_network() {
        assert!(http_get_json("http://example.com/data.json", &[], 2).is_err());
        assert!(http_get_text("file:///etc/hostname", &[], 2).is_err());
        assert!(http_post_json("http://example.com/api", &serde_json::json!({}), &[], 2).is_err());
        let td = TempDirGuard::new("boru-dl-test").expect("temp dir");
        assert!(
            http_download_file::<fn(u64, u64)>("http://example.com/a.tar.gz", &td.path().join("a.tar.gz"), 2, None)
                .is_err()
        );
        assert!(
            http_download_file::<fn(u64, u64)>("file:///etc/passwd", &td.path().join("p"), 2, None)
                .is_err()
        );
    }

    #[test]
    fn redirect_resolver_blocks_protocol_downgrade() {
        assert!(resolve_redirect_https("https://github.com/a", "http://evil.example/a").is_err());
        assert!(resolve_redirect_https("https://github.com/a", "file:///etc/passwd").is_err());
        assert_eq!(
            resolve_redirect_https("https://github.com/a/b", "/c/d").unwrap(),
            "https://github.com/c/d"
        );
        assert_eq!(
            resolve_redirect_https("https://github.com/a", "https://objects.githubusercontent.com/x").unwrap(),
            "https://objects.githubusercontent.com/x"
        );
    }

    #[test]
    fn disk_cache_roundtrip_and_ttl() {
        let td = TempDirGuard::new("boru-cache-test").expect("temp dir");
        let payload = serde_json::json!({"tier": "platinum", "total": 420});
        write_cached_json(td.path(), "https://www.protondb.com/api/v1/reports/summaries/292030.json", "https://www.protondb.com/api/v1/reports/summaries/292030.json", &payload)
            .expect("write cache");
        let hit = read_cached_json(
            td.path(),
            "https://www.protondb.com/api/v1/reports/summaries/292030.json",
            3600,
        )
        .expect("cache hit");
        assert_eq!(hit["tier"], "platinum");
        assert!(read_cached_json(
            td.path(),
            "https://www.protondb.com/api/v1/reports/summaries/292030.json",
            0,
        )
        .is_none());
    }

    #[test]
    fn try_fx_conversion_and_turkish_formatting() {
        let rates = default_fx_rates();
        assert_eq!(convert_to_try(10.0, "USD", Some(&rates)), 385.0);
        assert_eq!(convert_to_try(100.0, "TRY", Some(&rates)), 100.0);
        assert_eq!(format_try(Some(1234.5)), "₺1.234,50");
        assert_eq!(format_try(Some(0.0)), "Ücretsiz");
        assert_eq!(format_try(None), "—");
    }

    #[test]
    fn unique_temp_dirs_are_distinct_and_cleaned_up() {
        let p1: PathBuf;
        let p2: PathBuf;
        {
            let t1 = TempDirGuard::new("boru-uniq").expect("t1");
            let t2 = TempDirGuard::new("boru-uniq").expect("t2");
            assert_ne!(t1.path(), t2.path());
            assert!(t1.path().starts_with(env::temp_dir()));
            assert!(t1.path().is_dir());
            p1 = t1.path().to_path_buf();
            p2 = t2.path().to_path_buf();
        }
        assert!(!p1.exists());
        assert!(!p2.exists());
    }

    #[test]
    fn svg_fallback_logo_is_flat_matte() {
        let td = TempDirGuard::new("boru-svg").expect("temp dir");
        let path = render_fallback_logo_svg("PhotoCraft", "artcraft", "light", 64, 64, Some(td.path()))
            .expect("svg");
        let txt = fs::read_to_string(path).expect("read svg");
        assert!(txt.contains("<svg"));
        assert!(txt.contains("PH"));
        assert!(!txt.contains("gradient"));
        assert!(!txt.contains("shadow"));
    }
}
