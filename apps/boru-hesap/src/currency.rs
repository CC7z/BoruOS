//! Currency converter with TCMB XML primary feed, Frankfurter/ECB fallback,
//! 6-hour JSON cache under `~/.cache/boru-hesap/rates.json`, offline fallback,
//! and persistent manual rate overrides.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

pub const CURRENCIES: &[(&str, &str)] = &[
    ("TRY", "Türk Lirası"),
    ("USD", "ABD Doları"),
    ("EUR", "Euro"),
    ("GBP", "İngiliz Sterlini"),
    ("CHF", "İsviçre Frangı"),
    ("JPY", "Japon Yeni"),
    ("CAD", "Kanada Doları"),
    ("AUD", "Avustralya Doları"),
    ("CNY", "Çin Yuanı"),
    ("SAR", "Suudi Riyali"),
    ("AZN", "Azerbaycan Manatı"),
];

const CACHE_TTL_SECS: u64 = 6 * 3600;

#[derive(Clone, Debug)]
pub struct CurrencyState {
    /// TRY value of 1 unit of each currency (`rates["TRY"] = 1.0`).
    pub rates_in_try: HashMap<String, f64>,
    pub manual_overrides: HashMap<String, f64>,
    pub source_label: String,
    pub updated_at_epoch: u64,
}

impl Default for CurrencyState {
    fn default() -> Self {
        Self {
            rates_in_try: baseline_rates_in_try(),
            manual_overrides: HashMap::new(),
            source_label: "Yerleşik (Çevrimdışı)".into(),
            updated_at_epoch: 0,
        }
    }
}

pub fn baseline_rates_in_try() -> HashMap<String, f64> {
    let mut m = HashMap::new();
    for (code, val) in [
        ("TRY", 1.0),
        ("USD", 35.0),
        ("EUR", 38.0),
        ("GBP", 44.5),
        ("CHF", 39.8),
        ("JPY", 0.23),
        ("CAD", 25.0),
        ("AUD", 22.8),
        ("CNY", 4.85),
        ("SAR", 9.33),
        ("AZN", 20.59),
    ] {
        m.insert(code.to_string(), val);
    }
    m
}

pub fn rates_cache_path() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("boru-hesap").join("rates.json");
        }
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/boru"));
    home.join(".cache").join("boru-hesap").join("rates.json")
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load_currency_cache() -> CurrencyState {
    let mut state = CurrencyState::default();
    let fp = rates_cache_path();
    let Ok(raw) = fs::read_to_string(&fp) else {
        return state;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return state;
    };
    if let Some(obj) = val.get("rates_in_try").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(f) = v.as_f64() {
                if f > 0.0 && f.is_finite() {
                    state.rates_in_try.insert(k.clone(), f);
                }
            }
        }
        state.rates_in_try.insert("TRY".into(), 1.0);
    }
    if let Some(obj) = val.get("manual_overrides").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(f) = v.as_f64() {
                if f > 0.0 && f.is_finite() {
                    state.manual_overrides.insert(k.clone(), f);
                }
            }
        }
    }
    if let Some(src) = val.get("source_label").and_then(|v| v.as_str()) {
        state.source_label = src.to_string();
    }
    if let Some(ts) = val.get("updated_at_epoch").and_then(|v| v.as_u64()) {
        state.updated_at_epoch = ts;
    }
    state
}

pub fn save_currency_cache(state: &CurrencyState) -> Result<(), String> {
    let fp = rates_cache_path();
    if let Some(parent) = fp.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let payload = json!({
        "rates_in_try": state.rates_in_try,
        "manual_overrides": state.manual_overrides,
        "source_label": state.source_label,
        "updated_at_epoch": state.updated_at_epoch,
    });
    let tmp = fp.with_file_name(format!("rates.json.tmp.{}", std::process::id()));
    let s = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
    fs::write(&tmp, format!("{s}\n")).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &fp).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn is_cache_fresh(state: &CurrencyState) -> bool {
    state.updated_at_epoch > 0 && now_epoch().saturating_sub(state.updated_at_epoch) < CACHE_TTL_SECS
}

/// Pure-Rust parser for TCMB `today.xml`, dividing `ForexSelling` / `BanknoteSelling` by `<Unit>`.
pub fn parse_tcmb_xml(xml: &str) -> HashMap<String, f64> {
    let mut rates = HashMap::new();
    rates.insert("TRY".into(), 1.0);

    let extract_tag = |block: &str, tag: &str| -> Option<String> {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let s = block.find(&open)? + open.len();
        let e = block[s..].find(&close)? + s;
        Some(block[s..e].trim().to_string())
    };

    let mut pos = 0usize;
    while let Some(rel) = xml[pos..].find("<Currency ") {
        let start = pos + rel;
        let Some(end_rel) = xml[start..].find("</Currency>") else {
            break;
        };
        let block = &xml[start..start + end_rel];
        pos = start + end_rel + 11;

        let code = block
            .find("CurrencyCode=\"")
            .and_then(|i| {
                let r = &block[i + 14..];
                let e = r.find('"')?;
                Some(r[..e].trim().to_ascii_uppercase())
            })
            .unwrap_or_default();
        if code.is_empty() || !CURRENCIES.iter().any(|(c, _)| *c == code) {
            continue;
        }
        let unit = extract_tag(block, "Unit")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|&u| u > 0.0)
            .unwrap_or(1.0);
        let sell = extract_tag(block, "ForexSelling")
            .filter(|s| !s.is_empty())
            .or_else(|| extract_tag(block, "BanknoteSelling"))
            .or_else(|| extract_tag(block, "ForexBuying"))
            .and_then(|s| s.replace(',', ".").parse::<f64>().ok());
        if let Some(val) = sell {
            if val > 0.0 {
                rates.insert(code, val / unit);
            }
        }
    }
    rates
}

/// Parses Frankfurter/ECB JSON (`{"base":"TRY","rates":{"USD":0.0285,...}}`) into TRY value per 1 unit.
pub fn parse_frankfurter_json(raw: &str) -> HashMap<String, f64> {
    let mut rates = HashMap::new();
    rates.insert("TRY".into(), 1.0);
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return rates;
    };
    if let Some(obj) = val.get("rates").and_then(|v| v.as_object()) {
        for (code, v) in obj {
            let up = code.to_ascii_uppercase();
            if let Some(try_to_cur) = v.as_f64() {
                if try_to_cur > 0.0 && try_to_cur.is_finite() {
                    rates.insert(up, 1.0 / try_to_cur);
                }
            }
        }
    }
    rates
}

fn curl_get(url: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "6", url])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl çalıştırılamadı: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err("Ağ isteği başarısız".into())
    }
}

pub fn fetch_live_rates(current: &CurrencyState) -> Result<CurrencyState, String> {
    let mut next = current.clone();
    if let Ok(xml) = curl_get("https://www.tcmb.gov.tr/kurlar/today.xml") {
        let parsed = parse_tcmb_xml(&xml);
        if parsed.len() >= 4 {
            for (k, v) in parsed {
                next.rates_in_try.insert(k, v);
            }
            next.source_label = "TCMB XML".into();
            next.updated_at_epoch = now_epoch();
            let _ = save_currency_cache(&next);
            return Ok(next);
        }
    }
    if let Ok(js) = curl_get("https://api.frankfurter.app/latest?from=TRY") {
        let parsed = parse_frankfurter_json(&js);
        if parsed.len() >= 4 {
            for (k, v) in parsed {
                next.rates_in_try.insert(k, v);
            }
            next.source_label = "Frankfurter / ECB".into();
            next.updated_at_epoch = now_epoch();
            let _ = save_currency_cache(&next);
            return Ok(next);
        }
    }
    Err("Canlı kurlar alınamadı; önbellekteki veya yerleşik kurlar kullanılıyor.".into())
}

pub fn effective_rate_in_try(state: &CurrencyState, code: &str) -> f64 {
    if code == "TRY" {
        return 1.0;
    }
    state
        .manual_overrides
        .get(code)
        .copied()
        .or_else(|| state.rates_in_try.get(code).copied())
        .unwrap_or(1.0)
}

pub fn convert_currency(state: &CurrencyState, amount: f64, from_code: &str, to_code: &str) -> f64 {
    let try_amount = amount * effective_rate_in_try(state, from_code);
    let to_rate = effective_rate_in_try(state, to_code);
    if to_rate > 0.0 {
        try_amount / to_rate
    } else {
        amount
    }
}

pub fn set_manual_rate(state: &mut CurrencyState, code: &str, try_per_unit: f64) {
    if code != "TRY" && try_per_unit > 0.0 && try_per_unit.is_finite() {
        state.manual_overrides.insert(code.to_string(), try_per_unit);
        let _ = save_currency_cache(state);
    }
}

pub fn clear_manual_overrides(state: &mut CurrencyState) {
    state.manual_overrides.clear();
    let _ = save_currency_cache(state);
}
