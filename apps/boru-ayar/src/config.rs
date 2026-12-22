//! Configuration persistence, native theme writer, XDG mimeapps.list, BörüYüz models,
//! and Turkish-insensitive global settings search index.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

pub fn xdg_config_home() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg);
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/root".into());
    PathBuf::from(home).join(".config")
}

pub fn xdg_data_home() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg);
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/root".into());
    PathBuf::from(home).join(".local").join("share")
}

pub fn boru_config_dir() -> PathBuf {
    xdg_config_home().join("boru-os")
}

fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Dizin oluşturulamadı: {e}"))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("Dosya oluşturulamadı: {e}"))?;
        f.write_all(content.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("Atomik taşıma hatası: {e}"))?;
    Ok(())
}

/* ---------------- Persistent BörüAyar Preferences ---------------- */

#[derive(Clone, Debug)]
pub struct BoruSettings {
    pub font_size_pt: u32,
    pub icon_theme: String,
    pub cursor_theme: String,
    pub wallpaper_path: String,
    pub over_amplify: bool,
    pub idle_dim_secs: u32,
    pub idle_lock_secs: u32,
    pub idle_suspend_secs: u32,
    pub lid_action: String,
    pub camera_locked: bool,
    pub mic_locked: bool,
    pub dnd_enabled: bool,
    pub notif_sound: bool,
    pub notif_lock_preview: bool,
    pub a11y_large_text: bool,
    pub a11y_reduce_motion: bool,
    pub a11y_high_contrast: bool,
    pub clock_24h: bool,
    pub locale: String,
    pub proxy_mode: String,
    pub proxy_host: String,
    pub proxy_port: String,
    pub night_light_enabled: bool,
    pub night_light_temp_k: u32,
    pub night_light_schedule: String,
}

impl Default for BoruSettings {
    fn default() -> Self {
        Self {
            font_size_pt: 10,
            icon_theme: "BoruOS".into(),
            cursor_theme: "default".into(),
            wallpaper_path: String::new(),
            over_amplify: false,
            idle_dim_secs: 180,
            idle_lock_secs: 300,
            idle_suspend_secs: 900,
            lid_action: "suspend".into(),
            camera_locked: false,
            mic_locked: false,
            dnd_enabled: false,
            notif_sound: true,
            notif_lock_preview: true,
            a11y_large_text: false,
            a11y_reduce_motion: false,
            a11y_high_contrast: false,
            clock_24h: true,
            locale: "tr_TR.UTF-8".into(),
            proxy_mode: "none".into(),
            proxy_host: String::new(),
            proxy_port: "8080".into(),
            night_light_enabled: false,
            night_light_temp_k: 4200,
            night_light_schedule: "sunset".into(),
        }
    }
}

impl BoruSettings {
    pub fn load() -> Self {
        let mut s = Self::default();
        let path = boru_config_dir().join("settings.json");
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                s.font_size_pt = v.get("font_size_pt").and_then(|x| x.as_u64()).unwrap_or(10).clamp(8, 18) as u32;
                if let Some(x) = v.get("icon_theme").and_then(|x| x.as_str()) { s.icon_theme = x.into(); }
                if let Some(x) = v.get("cursor_theme").and_then(|x| x.as_str()) { s.cursor_theme = x.into(); }
                if let Some(x) = v.get("wallpaper_path").and_then(|x| x.as_str()) { s.wallpaper_path = x.into(); }
                if let Some(x) = v.get("over_amplify").and_then(|x| x.as_bool()) { s.over_amplify = x; }
                if let Some(x) = v.get("idle_dim_secs").and_then(|x| x.as_u64()) { s.idle_dim_secs = x as u32; }
                if let Some(x) = v.get("idle_lock_secs").and_then(|x| x.as_u64()) { s.idle_lock_secs = x as u32; }
                if let Some(x) = v.get("idle_suspend_secs").and_then(|x| x.as_u64()) { s.idle_suspend_secs = x as u32; }
                if let Some(x) = v.get("lid_action").and_then(|x| x.as_str()) { s.lid_action = x.into(); }
                if let Some(x) = v.get("camera_locked").and_then(|x| x.as_bool()) { s.camera_locked = x; }
                if let Some(x) = v.get("mic_locked").and_then(|x| x.as_bool()) { s.mic_locked = x; }
                if let Some(x) = v.get("dnd_enabled").and_then(|x| x.as_bool()) { s.dnd_enabled = x; }
                if let Some(x) = v.get("notif_sound").and_then(|x| x.as_bool()) { s.notif_sound = x; }
                if let Some(x) = v.get("notif_lock_preview").and_then(|x| x.as_bool()) { s.notif_lock_preview = x; }
                if let Some(x) = v.get("a11y_large_text").and_then(|x| x.as_bool()) { s.a11y_large_text = x; }
                if let Some(x) = v.get("a11y_reduce_motion").and_then(|x| x.as_bool()) { s.a11y_reduce_motion = x; }
                if let Some(x) = v.get("a11y_high_contrast").and_then(|x| x.as_bool()) { s.a11y_high_contrast = x; }
                if let Some(x) = v.get("clock_24h").and_then(|x| x.as_bool()) { s.clock_24h = x; }
                if let Some(x) = v.get("locale").and_then(|x| x.as_str()) { s.locale = x.into(); }
                if let Some(x) = v.get("proxy_mode").and_then(|x| x.as_str()) { s.proxy_mode = x.into(); }
                if let Some(x) = v.get("proxy_host").and_then(|x| x.as_str()) { s.proxy_host = x.into(); }
                if let Some(x) = v.get("proxy_port").and_then(|x| x.as_str()) { s.proxy_port = x.into(); }
            }
        }
        let disp_path = boru_config_dir().join("display.json");
        if let Ok(raw) = fs::read_to_string(&disp_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(x) = v.get("night_light_enabled").and_then(|x| x.as_bool()) {
                    s.night_light_enabled = x;
                }
                if let Some(x) = v.get("night_light_temp_k").and_then(|x| x.as_u64()) {
                    s.night_light_temp_k = x.clamp(2700, 6500) as u32;
                }
                if let Some(x) = v.get("night_light_schedule").and_then(|x| x.as_str()) {
                    s.night_light_schedule = x.into();
                }
            }
        }
        s
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = boru_config_dir();
        let val = json!({
            "font_size_pt": self.font_size_pt,
            "icon_theme": self.icon_theme,
            "cursor_theme": self.cursor_theme,
            "wallpaper_path": self.wallpaper_path,
            "over_amplify": self.over_amplify,
            "idle_dim_secs": self.idle_dim_secs,
            "idle_lock_secs": self.idle_lock_secs,
            "idle_suspend_secs": self.idle_suspend_secs,
            "lid_action": self.lid_action,
            "camera_locked": self.camera_locked,
            "mic_locked": self.mic_locked,
            "dnd_enabled": self.dnd_enabled,
            "notif_sound": self.notif_sound,
            "notif_lock_preview": self.notif_lock_preview,
            "a11y_large_text": self.a11y_large_text,
            "a11y_reduce_motion": self.a11y_reduce_motion,
            "a11y_high_contrast": self.a11y_high_contrast,
            "clock_24h": self.clock_24h,
            "locale": self.locale,
            "proxy_mode": self.proxy_mode,
            "proxy_host": self.proxy_host,
            "proxy_port": self.proxy_port,
        });
        atomic_write(&dir.join("settings.json"), &serde_json::to_string_pretty(&val).unwrap())?;

        let disp = json!({
            "night_light_enabled": self.night_light_enabled,
            "night_light_temp_k": self.night_light_temp_k,
            "night_light_schedule": self.night_light_schedule,
        });
        atomic_write(&dir.join("display.json"), &serde_json::to_string_pretty(&disp).unwrap())?;
        atomic_write(
            &dir.join("idle.conf"),
            &format!(
                "dim_seconds={}\nlock_seconds={}\nsuspend_seconds={}\nlid_action={}\n",
                self.idle_dim_secs, self.idle_lock_secs, self.idle_suspend_secs, self.lid_action
            ),
        )?;
        Ok(())
    }
}

/* ---------------- Native Theme Writer (Zero subprocesses) ---------------- */

pub fn apply_system_theme(mode: &str, settings: &BoruSettings) -> Result<(), String> {
    let clean_mode = if mode == "dark" { "dark" } else { "light" };
    let cfg_home = xdg_config_home();
    let state_dir = cfg_home.join("boru-os");

    atomic_write(&state_dir.join("theme"), &format!("{clean_mode}\n"))?;
    write_gecko_palette(clean_mode, &state_dir.join("gecko-palette.css"))?;

    let gecko_root = xdg_data_home().join("boru-os");
    if let Ok(entries) = fs::read_dir(&gecko_root) {
        for ent in entries.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with("gecko-app") && ent.path().is_dir() {
                let _ = write_gecko_palette(clean_mode, &ent.path().join("chrome/boru-palette.css"));
            }
        }
    }

    sync_gtk_settings(clean_mode, settings, &cfg_home)?;
    sync_foot_theme(clean_mode, &cfg_home)?;
    Ok(())
}

pub fn sync_gtk_settings(mode: &str, settings: &BoruSettings, cfg_home: &Path) -> Result<(), String> {
    let prefer_dark = if mode == "dark" { "1" } else { "0" };
    let eff_pt = if settings.a11y_large_text {
        settings.font_size_pt.saturating_add(3).min(20)
    } else {
        settings.font_size_pt.clamp(8, 18)
    };
    let anim = if settings.a11y_reduce_motion { "0" } else { "1" };
    let content = format!(
        "[Settings]\ngtk-font-name=IBM Plex Sans {eff_pt}\ngtk-icon-theme-name={}\ngtk-cursor-theme-name={}\ngtk-decoration-layout=:minimize,maximize,close\ngtk-application-prefer-dark-theme={prefer_dark}\ngtk-enable-animations={anim}\n",
        settings.icon_theme, settings.cursor_theme
    );
    for ver in ["gtk-3.0", "gtk-4.0"] {
        atomic_write(&cfg_home.join(ver).join("settings.ini"), &content)?;
    }
    Ok(())
}

fn write_gecko_palette(mode: &str, target: &Path) -> Result<(), String> {
    let css = if mode == "dark" {
        ":root {\n  color-scheme: dark;\n  --boru-canvas: #2B3033;\n  --boru-surface: #383E42;\n  --boru-input: #31373B;\n  --boru-border: #31373B;\n  --boru-surface-subtle: #31373B;\n  --boru-text: #F2E6D8;\n  --boru-text-muted: #BDB3A7;\n  --boru-ctrl-min: #5E8B7E;\n  --boru-ctrl-max: #D49B35;\n  --boru-ctrl-close: #C84B31;\n}\n"
    } else {
        ":root {\n  color-scheme: light;\n  --boru-canvas: #F2E6D8;\n  --boru-surface: #FAF4EC;\n  --boru-input: #E8DAC9;\n  --boru-border: #E8DAC9;\n  --boru-surface-subtle: #E8DAC9;\n  --boru-text: #2B3033;\n  --boru-text-muted: #5C6368;\n  --boru-ctrl-min: #5E8B7E;\n  --boru-ctrl-max: #D49B35;\n  --boru-ctrl-close: #C84B31;\n}\n"
    };
    atomic_write(target, css)
}

fn sync_foot_theme(mode: &str, cfg_home: &Path) -> Result<(), String> {
    let body = if mode == "dark" {
        "[main]\nterm=xterm-256color\nfont=JetBrains Mono:size=10.5\npad=10x10 center\nbold-text-in-bright=no\n\n[colors]\nalpha=1.0\nbackground=2B3033\nforeground=F2E6D8\ncursor=2B3033 F2E6D8\nselection-foreground=2B3033\nselection-background=F2E6D8\n"
    } else {
        "[main]\nterm=xterm-256color\nfont=JetBrains Mono:size=10.5\npad=10x10 center\nbold-text-in-bright=no\n\n[colors]\nalpha=1.0\nbackground=F2E6D8\nforeground=2B3033\ncursor=FAF4EC 2B3033\nselection-foreground=FAF4EC\nselection-background=2B3033\n"
    };
    atomic_write(&cfg_home.join("foot/foot.ini"), body)
}

/* ---------------- XDG mimeapps.list (Default Apps) ---------------- */

pub const DEFAULT_APP_SLOTS: &[(&str, &str, &str)] = &[
    ("x-scheme-handler/http", "Web Tarayıcısı", "boru-web.desktop"),
    ("inode/directory", "Dosya Yöneticisi", "boru-files.desktop"),
    ("x-scheme-handler/terminal", "Terminal", "boru-terminal.desktop"),
    ("text/plain", "Metin Düzenleyici", "boru-pad.desktop"),
    ("image/png", "Görsel Görüntüleyici", "boru-kurtgozu.desktop"),
    ("video/mp4", "Video Oynatıcı", "boru-kurtgozu.desktop"),
    ("application/zip", "Arşiv Yöneticisi", "boru-archive.desktop"),
];

pub fn parse_mimeapps(content: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut in_default = false;
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_default = t == "[Default Applications]";
            continue;
        }
        if !in_default || t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

pub fn render_mimeapps(map: &BTreeMap<String, String>) -> String {
    let mut out = String::from("[Default Applications]\n");
    for (k, v) in map {
        out.push_str(k);
        out.push('=');
        out.push_str(v);
        out.push('\n');
    }
    out
}

pub fn load_default_apps() -> BTreeMap<String, String> {
    let path = xdg_config_home().join("mimeapps.list");
    let raw = fs::read_to_string(&path).unwrap_or_default();
    let mut map = parse_mimeapps(&raw);
    for (mime, _, fallback) in DEFAULT_APP_SLOTS {
        map.entry((*mime).to_string())
            .or_insert_with(|| (*fallback).to_string());
    }
    map
}

pub fn save_default_app(mime: &str, desktop_file: &str) -> Result<(), String> {
    let path = xdg_config_home().join("mimeapps.list");
    let raw = fs::read_to_string(&path).unwrap_or_default();
    let mut map = parse_mimeapps(&raw);
    map.insert(mime.to_string(), desktop_file.to_string());
    if mime == "x-scheme-handler/http" {
        map.insert("x-scheme-handler/https".to_string(), desktop_file.to_string());
    }
    atomic_write(&path, &render_mimeapps(&map))
}

pub fn scan_desktop_apps() -> Vec<(String, String)> {
    let mut apps = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in [
        PathBuf::from("/usr/share/applications"),
        xdg_data_home().join("applications"),
    ] {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let fname = ent.file_name().to_string_lossy().to_string();
            if !fname.ends_with(".desktop") || seen.contains(&fname) {
                continue;
            }
            if let Ok(txt) = fs::read_to_string(ent.path()) {
                let mut name = String::new();
                let mut nodisp = false;
                let mut in_entry = false;
                for line in txt.lines() {
                    let t = line.trim();
                    if t == "[Desktop Entry]" {
                        in_entry = true;
                        continue;
                    }
                    if t.starts_with('[') {
                        in_entry = false;
                    }
                    if !in_entry {
                        continue;
                    }
                    if let Some(rest) = t.strip_prefix("Name=") {
                        if name.is_empty() {
                            name = rest.trim().to_string();
                        }
                    } else if t == "NoDisplay=true" {
                        nodisp = true;
                    }
                }
                if !nodisp && !name.is_empty() {
                    seen.insert(fname.clone());
                    apps.push((fname, name));
                }
            }
        }
    }
    apps.sort_by(|a, b| a.1.cmp(&b.1));
    apps
}

/* ---------------- BörüYüz Config & Models ---------------- */

#[derive(Clone, Debug)]
pub struct FaceConfig {
    pub enabled: bool,
    pub device: String,
    pub lock_screen: bool,
    pub greetd: bool,
    pub sudo_polkit: bool,
}

impl Default for FaceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            device: "auto".into(),
            lock_screen: true,
            greetd: true,
            sudo_polkit: true,
        }
    }
}

pub fn load_face_config() -> FaceConfig {
    let mut cfg = FaceConfig::default();
    let candidates = [
        boru_config_dir().join("face.json"),
        PathBuf::from("/etc/boru-os/face.json"),
    ];
    for p in candidates {
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                cfg.enabled = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(true);
                cfg.device = v
                    .get("device")
                    .and_then(|s| s.as_str())
                    .unwrap_or("auto")
                    .to_string();
                if let Some(svcs) = v.get("pam_services").and_then(|x| x.as_object()) {
                    cfg.lock_screen = svcs
                        .get("screenlock")
                        .or_else(|| svcs.get("borulock"))
                        .or_else(|| svcs.get("hyprlock"))
                        .and_then(|b| b.as_bool())
                        .unwrap_or(true);
                    cfg.greetd = svcs.get("greetd").and_then(|b| b.as_bool()).unwrap_or(true);
                    cfg.sudo_polkit = svcs.get("sudo").and_then(|b| b.as_bool()).unwrap_or(true)
                        || svcs.get("polkit").and_then(|b| b.as_bool()).unwrap_or(true);
                }
                break;
            }
        }
    }
    cfg
}

pub fn face_config_to_json(cfg: &FaceConfig) -> String {
    let val = json!({
        "enabled": cfg.enabled,
        "device": cfg.device,
        "timeout_sec": 2.5,
        "threshold": 0.72,
        "pam_services": {
            "screenlock": cfg.lock_screen,
            "hyprlock": cfg.lock_screen,
            "greetd": cfg.greetd,
            "sudo": cfg.sudo_polkit,
            "polkit": cfg.sudo_polkit,
        }
    });
    serde_json::to_string_pretty(&val).unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct FaceModelInfo {
    pub username: String,
    pub samples: usize,
    pub device: String,
}

pub fn list_face_models() -> Vec<FaceModelInfo> {
    let mut out = Vec::new();
    let root = Path::new("/var/lib/boru-face");
    let Ok(entries) = fs::read_dir(root) else {
        return out;
    };
    for ent in entries.flatten() {
        let model_file = ent.path().join("model.json");
        if !model_file.is_file() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&model_file) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                let user = v
                    .get("username")
                    .and_then(|s| s.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| ent.file_name().to_string_lossy().to_string());
                let samples = v
                    .get("samples")
                    .and_then(|a| a.as_array())
                    .map(|a| a.len())
                    .or_else(|| v.get("descriptors").and_then(|a| a.as_array()).map(|a| a.len()))
                    .unwrap_or(0);
                let device = v
                    .get("device")
                    .and_then(|s| s.as_str())
                    .unwrap_or("auto")
                    .to_string();
                out.push(FaceModelInfo {
                    username: user,
                    samples,
                    device,
                });
            }
        }
    }
    out
}

/* ---------------- Turkish-Insensitive Search Index ---------------- */

pub fn turkish_fold(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            'İ' | 'I' | 'ı' | 'i' => out.push('i'),
            'Ş' | 'ş' => out.push('s'),
            'Ğ' | 'ğ' => out.push('g'),
            'Ü' | 'ü' => out.push('u'),
            'Ö' | 'ö' => out.push('o'),
            'Ç' | 'ç' => out.push('c'),
            _ => {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub struct SearchItem {
    pub tab: &'static str,
    pub tab_title: &'static str,
    pub title: &'static str,
    pub keywords: &'static str,
}

pub const SEARCH_INDEX: &[SearchItem] = &[
    SearchItem { tab: "overview", tab_title: "Genel Bakış", title: "Canlı Sistem Özeti & Hızlı Ayarlar", keywords: "genel bakis ozet cpu batarya hizli ayarlar durum" },
    SearchItem { tab: "appearance", tab_title: "Görünüm & Wayfire", title: "Kum Beji & RAL 7016 Tema Seçici", keywords: "tema aydinlik karanlik kum beji ral 7016 gorunum renk" },
    SearchItem { tab: "appearance", tab_title: "Görünüm & Wayfire", title: "IBM Plex Sans Yazı Tipi Boyutu", keywords: "yazi tipi font boyut tipografi olcek" },
    SearchItem { tab: "appearance", tab_title: "Görünüm & Wayfire", title: "Simge & İmleç Teması", keywords: "simge ikon imlec cursor tema" },
    SearchItem { tab: "appearance", tab_title: "Görünüm & Wayfire", title: "Duvar Kağıdı", keywords: "duvar kagidi arkaplan wallpaper" },
    SearchItem { tab: "appearance", tab_title: "Görünüm & Wayfire", title: "Wayfire Blur (Kawase) & Köşe Yumuşatma", keywords: "wayfire blur kawase seffaflik kose yaricap animasyon efekt" },
    SearchItem { tab: "display", tab_title: "Ekran & Monitör", title: "Çözünürlük, Hz, Ölçek ve Döndürme", keywords: "ekran monitor cozunurluk hz yenileme olcek dondurme edid drm" },
    SearchItem { tab: "display", tab_title: "Ekran & Monitör", title: "Ekran Parlaklığı (Kernel Backlight)", keywords: "parlaklik isik backlight aydinlatma" },
    SearchItem { tab: "display", tab_title: "Ekran & Monitör", title: "Gece Işığı (Renk Sıcaklığı)", keywords: "gece isigi mavi isik sicaklik kelvin 2700k zamanlayici" },
    SearchItem { tab: "audio", tab_title: "Ses (PipeWire)", title: "Ana Ses & %150 Yükseltme & Denge", keywords: "ses hoparlor kulaklik yukseltme denge sol sag test pcm" },
    SearchItem { tab: "audio", tab_title: "Ses (PipeWire)", title: "Mikrofon & Giriş Aygıtı", keywords: "mikrofon giris kayit sessize al" },
    SearchItem { tab: "audio", tab_title: "Ses (PipeWire)", title: "Uygulama Bazlı Ses Mikseri", keywords: "uygulama mikser ses seviyesi pipewire pulse" },
    SearchItem { tab: "audio", tab_title: "Ses (PipeWire)", title: "Ses Kartı Profilleri", keywords: "ses karti profil stereo surround hdmi" },
    SearchItem { tab: "network", tab_title: "Ağ & Bluetooth", title: "Uçak Modu (RFKill)", keywords: "ucak modu rfkill radyo kapat" },
    SearchItem { tab: "network", tab_title: "Ağ & Bluetooth", title: "Wi-Fi Tarama, Bağlantı ve Kayıtlı Ağlar", keywords: "wifi kablosuz ag sifre tara baglan unut networkmanager" },
    SearchItem { tab: "network", tab_title: "Ağ & Bluetooth", title: "Ethernet, IPv4, Gateway, DNS & Vekil", keywords: "ethernet kablolu ip ipv4 dns gateway proxy mac hiz" },
    SearchItem { tab: "network", tab_title: "Ağ & Bluetooth", title: "Bluetooth Cihaz Eşleştirme & Pil", keywords: "bluetooth bluez eslestir kulaklik pil cihaz" },
    SearchItem { tab: "power", tab_title: "Güç & Termal", title: "ARM / Balanced / Turbo Güç Profilleri", keywords: "guc profil arm balanced turbo performans tasarruf watt" },
    SearchItem { tab: "power", tab_title: "Güç & Termal", title: "Batarya Sağlığı & %60–%100 Şarj Sınırı", keywords: "batarya pil saglik dongu sarj siniri 80 koruma" },
    SearchItem { tab: "power", tab_title: "Güç & Termal", title: "CPU Governor & ACPI Platform Profili", keywords: "cpu governor frekans cekirdek acpi platform" },
    SearchItem { tab: "power", tab_title: "Güç & Termal", title: "Termal Sensörler & Fan Hızı", keywords: "sicaklik termal fan rpm hwmon isinma" },
    SearchItem { tab: "power", tab_title: "Güç & Termal", title: "Uyku, Karartma ve Kapak Davranışı", keywords: "uyku ekran karartma kilit kapak lid suspend" },
    SearchItem { tab: "input", tab_title: "Klavye & Fare", title: "Türkçe Q / F / İngilizce Klavye Düzeni", keywords: "klavye duzen tr us turkce tekrar hizi gecikme" },
    SearchItem { tab: "input", tab_title: "Klavye & Fare", title: "Fare & Dokunmatik Yüzey (Touchpad)", keywords: "fare mouse touchpad dokunmatik dogal kaydirma tiklama ivme" },
    SearchItem { tab: "input", tab_title: "Klavye & Fare", title: "Wayfire Kısayol Yöneticisi", keywords: "kisayol tus atama shortcut wayfire super" },
    SearchItem { tab: "security", tab_title: "Güvenlik & BörüYüz", title: "BörüYüz Kamera (V4L2) & Canlı Önizleme", keywords: "yuz tanima boruyuz kamera ir rgb v4l2 onizleme kaydet test" },
    SearchItem { tab: "security", tab_title: "Güvenlik & BörüYüz", title: "PAM Politikaları & Gizlilik Kilitleri", keywords: "pam kilit greetd sudo polkit kamera mikrofon gizlilik" },
    SearchItem { tab: "security", tab_title: "Güvenlik & BörüYüz", title: "Güvenlik Duvarı (nftables) & Çekirdek Ağ", keywords: "guvenlik duvari nftables sysctl syn cookies icmp ipv6 aslr" },
    SearchItem { tab: "security", tab_title: "Güvenlik & BörüYüz", title: "Şifreli Kasa & BörüArchive", keywords: "sifreleme kasa boruarchive borukey luks2" },
    SearchItem { tab: "storage", tab_title: "Depolama & Dual-Boot", title: "Bağlı Disk Bölümleri & Kullanım", keywords: "depolama disk bolum doluluk ssd hdd nvme statvfs" },
    SearchItem { tab: "storage", tab_title: "Depolama & Dual-Boot", title: "Dual-Boot Windows NTFS & USB Çıkar", keywords: "dual boot windows ntfs usb cikar bagla udisks" },
    SearchItem { tab: "locale", tab_title: "Tarih, Dil & Kullanıcı", title: "Saat, Saat Dilimi & NTP Eşitleme", keywords: "tarih saat dilimi istanbul ntp 24 saat rtc timedate" },
    SearchItem { tab: "locale", tab_title: "Tarih, Dil & Kullanıcı", title: "Sistem Dili & Bölge Ayarları", keywords: "dil turkce ingilizce locale bolge" },
    SearchItem { tab: "locale", tab_title: "Tarih, Dil & Kullanıcı", title: "Kullanıcı Hesabı & Bilgisayar Adı", keywords: "kullanici hesap yonetici bilgisayar adi hostname" },
    SearchItem { tab: "system", tab_title: "Uygulama & Sistem", title: "Varsayılan Uygulamalar (mimeapps)", keywords: "varsayilan uygulama tarayici dosya terminal mime" },
    SearchItem { tab: "system", tab_title: "Uygulama & Sistem", title: "Bildirimler & Rahatsız Etme", keywords: "bildirim rahatsiz etme dnd ses" },
    SearchItem { tab: "system", tab_title: "Uygulama & Sistem", title: "Erişilebilirlik (Büyük Metin / Hareketi Azalt)", keywords: "erisilebilirlik buyuk metin hareketi azalt kontrast" },
    SearchItem { tab: "system", tab_title: "Uygulama & Sistem", title: "Wayfire Başlangıç Uygulamaları (autostart)", keywords: "baslangic autostart servis acilis" },
    SearchItem { tab: "system", tab_title: "Uygulama & Sistem", title: "Donanım Bilgisi & Btrfs OTA Geri Dönüş", keywords: "sistem cekirdek bios gpu dmi ota btrfs snapshot geri donus" },
];

pub fn search_settings(query: &str) -> Vec<&'static SearchItem> {
    let q = turkish_fold(query.trim());
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    SEARCH_INDEX
        .iter()
        .filter(|item| {
            let hay = turkish_fold(&format!("{} {} {}", item.tab_title, item.title, item.keywords));
            terms.iter().all(|t| hay.contains(t))
        })
        .collect()
}

pub fn normalize_tab_key(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().as_str() {
        "overview" | "genel" | "home" => "overview",
        "appearance" | "theme" | "gorunum" | "tema" => "appearance",
        "display" | "monitor" | "ekran" => "display",
        "audio" | "sound" | "ses" => "audio",
        "network" | "wifi" | "bluetooth" | "ag" => "network",
        "power" | "battery" | "thermal" | "guc" | "batarya" => "power",
        "input" | "keyboard" | "mouse" | "touchpad" | "klavye" | "fare" => "input",
        "security" | "face" | "privacy" | "guvenlik" | "yuz" => "security",
        "storage" | "disk" | "depolama" | "dualboot" => "storage",
        "locale" | "datetime" | "users" | "date" | "dil" | "saat" | "kullanici" => "locale",
        "system" | "ota" | "apps" | "notifications" | "accessibility" | "sistem" => "system",
        _ => "overview",
    }
}
