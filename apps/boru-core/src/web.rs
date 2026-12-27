//! `boru-web` — Gecko Firefox browserless web application container launcher.

use std::env;
use std::fs;
use std::net::Ipv4Addr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{
    config_home, data_home, has_help_flag, is_valid_safe_name, read_trimmed, runtime_dir,
    shell_join, url_encode_query, which,
};

fn template_dir() -> PathBuf {
    env::var("BORU_GECKO_TEMPLATE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/etc/boru-os/gecko-app"))
}

fn has_uri_scheme(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once(':') else {
        return false;
    };
    let bytes = scheme.as_bytes();
    !bytes.is_empty()
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
}

fn looks_like_host_or_ipv4(candidate: &str) -> bool {
    let host_port = candidate.split('/').next().unwrap_or("");
    let host = match host_port.split_once(':') {
        Some((h, p)) => {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            h
        }
        None => host_port,
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    if let Some((prefix, tld)) = host.rsplit_once('.') {
        if !prefix.is_empty()
            && tld.len() >= 2
            && tld.bytes().all(|b| b.is_ascii_alphabetic())
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        {
            return true;
        }
    }
    false
}

pub fn resolve_target(terms: &[String]) -> String {
    let joined = terms
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.is_empty() {
        return "https://duckduckgo.com/".to_string();
    }
    if terms.len() == 1 || !joined.contains(' ') {
        if has_uri_scheme(&joined) {
            return joined;
        }
        if looks_like_host_or_ipv4(&joined) {
            return format!("https://{joined}");
        }
    }
    format!("https://duckduckgo.com/?q={}", url_encode_query(&joined))
}

pub fn read_active_theme() -> String {
    for path in [
        config_home().join("boru-os").join("theme"),
        PathBuf::from("/etc/boru-os/theme/default-theme"),
    ] {
        if let Some(raw) = read_trimmed(&path) {
            let low = raw.to_ascii_lowercase();
            if low == "light" || low == "dark" {
                return low;
            }
        }
    }
    "light".to_string()
}

pub fn palette_css_for(mode: &str) -> &'static str {
    if mode == "dark" {
        ":root {\n\
         \x20 color-scheme: dark;\n\
         \x20 --boru-canvas: #2B3033;\n\
         \x20 --boru-surface: #383E42;\n\
         \x20 --boru-border: #4A5156;\n\
         \x20 --boru-surface-subtle: #4A5156;\n\
         \x20 --boru-text: #F2E6D8;\n\
         \x20 --boru-text-muted: #BDB3A7;\n\
         \x20 --boru-ctrl-min: #5E8B7E;\n\
         \x20 --boru-ctrl-max: #D49B35;\n\
         \x20 --boru-ctrl-close: #C84B31;\n\
         }\n"
    } else {
        ":root {\n\
         \x20 color-scheme: light;\n\
         \x20 --boru-canvas: #F2E6D8;\n\
         \x20 --boru-surface: #FAF4EC;\n\
         \x20 --boru-border: #E5D5C3;\n\
         \x20 --boru-surface-subtle: #E5D5C3;\n\
         \x20 --boru-text: #2B3033;\n\
         \x20 --boru-text-muted: #575E63;\n\
         \x20 --boru-ctrl-min: #5E8B7E;\n\
         \x20 --boru-ctrl-max: #D49B35;\n\
         \x20 --boru-ctrl-close: #C84B31;\n\
         }\n"
    }
}

pub fn resolve_profile_dir(profile_name: Option<&str>, isolated: bool) -> Result<PathBuf, String> {
    if isolated {
        return Ok(runtime_dir().join(format!("boru-web-isolated-{}", std::process::id())));
    }
    let base = data_home().join("boru-os");
    match profile_name {
        None => Ok(base.join("gecko-app")),
        Some(name) => {
            if !is_valid_safe_name(name) {
                return Err(format!("Geçersiz profil adı: {name}"));
            }
            Ok(base.join(format!("gecko-app-{name}")))
        }
    }
}

fn stage_profile(profile_dir: &Path) -> Result<(), String> {
    let chrome_dir = profile_dir.join("chrome");
    fs::create_dir_all(&chrome_dir).map_err(|e| format!("Profil dizini oluşturulamadı: {e}"))?;
    let tpl = template_dir();
    let src_user_js = tpl.join("user.js");
    if src_user_js.is_file() {
        let _ = fs::copy(&src_user_js, profile_dir.join("user.js"));
    }
    let src_chrome = tpl.join("chrome").join("userChrome.css");
    if src_chrome.is_file() {
        let _ = fs::copy(&src_chrome, chrome_dir.join("userChrome.css"));
    }
    let mode = read_active_theme();
    fs::write(chrome_dir.join("boru-palette.css"), palette_css_for(&mode))
        .map_err(|e| format!("Palet CSS yazılamadı: {e}"))
}

#[derive(Clone, Copy, PartialEq)]
enum OpenMode {
    Tab,
    Window,
}

fn build_firefox_cmd(
    profile_dir: &Path,
    target_url: &str,
    isolated: bool,
    mode: OpenMode,
) -> Vec<String> {
    let firefox_bin = which("firefox")
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "firefox".to_string());
    let mut cmd = vec![
        firefox_bin,
        "--class".into(),
        "boru-web".into(),
        "--name".into(),
        "boru-web".into(),
        "--profile".into(),
        profile_dir.to_string_lossy().into_owned(),
    ];
    if isolated {
        cmd.extend(["--no-remote".into(), "--new-instance".into()]);
    } else if !profile_dir.join(".parentlock").exists()
        && profile_dir.join("lock").symlink_metadata().is_err()
    {
        cmd.push("--new-instance".into());
    }
    let flag = match mode {
        OpenMode::Tab => "--new-tab",
        OpenMode::Window => "--new-window",
    };
    cmd.extend([flag.into(), target_url.into()]);
    cmd
}

pub fn run_self_check() -> i32 {
    if resolve_target(&[]) != "https://duckduckgo.com/"
        || resolve_target(&["example.com".into()]) != "https://example.com"
        || resolve_target(&["https://archlinux.org".into()]) != "https://archlinux.org"
        || !resolve_target(&["boru".into(), "os".into()]).starts_with("https://duckduckgo.com/?q=")
    {
        return 1;
    }
    if resolve_profile_dir(Some("../bad"), false).is_ok() {
        return 1;
    }
    println!("[boru-web] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-web [seçenekler] [hedef...]

Börü OS Gecko (Firefox) Web Kapsayıcısı (sekmeli pencere, DuckDuckGo varsayılan)

Seçenekler:
  --profile <ad>    Opsiyonel adlandırılmış izole profil
  --new-tab         Hedefi yeni sekmede aç (bağlantılar için varsayılan)
  --new-window      Yeni pencere aç (hedef yoksa varsayılan)
  --isolated        Bu pencere için geçici izole profil oluştur
  --resolve-only    Yalnızca hedef URL'yi çöz ve yazdır
  --dry-run         Profili hazırla ve komutu çalıştırmadan yazdır
  --check           URL çözümleyici ve profil öz-denetimi
  -h, --help        Bu yardım metnini göster"
    );
}

pub fn run(args: &[String]) -> i32 {
    if has_help_flag(args) {
        print_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_self_check();
    }

    let mut profile_name: Option<String> = None;
    let mut mode = None;
    let mut isolated = false;
    let mut resolve_only = false;
    let mut dry_run = false;
    let mut targets: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--new-tab" | "--new-window" => {
                let requested = if args[i] == "--new-tab" {
                    OpenMode::Tab
                } else {
                    OpenMode::Window
                };
                if mode.is_some_and(|m| m != requested) {
                    eprintln!("[boru-web] --new-tab ve --new-window birlikte kullanılamaz.");
                    return 2;
                }
                mode = Some(requested);
            }
            "--isolated" => isolated = true,
            "--resolve-only" => resolve_only = true,
            "--dry-run" => dry_run = true,
            "--profile" => {
                let Some(p) = args.get(i + 1).filter(|p| !p.starts_with('-')) else {
                    eprintln!("[boru-web] --profile için bir ad gerekiyor.");
                    return 2;
                };
                profile_name = Some(p.clone());
                i += 1;
            }
            s if s.starts_with("--profile=") => {
                profile_name = s.strip_prefix("--profile=").map(ToString::to_string);
            }
            s => targets.push(s.to_string()),
        }
        i += 1;
    }

    let target_url = resolve_target(&targets);
    if resolve_only {
        println!("{target_url}");
        return 0;
    }

    let profile_dir = match resolve_profile_dir(profile_name.as_deref(), isolated) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("[boru-web] Hata: {e}");
            return 2;
        }
    };
    if let Err(e) = stage_profile(&profile_dir) {
        eprintln!("[boru-web] Hata: {e}");
        return 1;
    }
    let mode = mode.unwrap_or(if targets.is_empty() || isolated {
        OpenMode::Window
    } else {
        OpenMode::Tab
    });
    let cmd = build_firefox_cmd(&profile_dir, &target_url, isolated, mode);
    if dry_run {
        println!("MOZ_ENABLE_WAYLAND=1 {}", shell_join(&cmd));
        return 0;
    }
    if which("firefox").is_none() {
        eprintln!("[boru-web] Hata: sistemde 'firefox' (Gecko motoru) bulunamadı.");
        return 1;
    }
    let mut proc = Command::new(&cmd[0]);
    proc.args(&cmd[1..]);
    if env::var("MOZ_ENABLE_WAYLAND").is_err() {
        proc.env("MOZ_ENABLE_WAYLAND", "1");
    }
    if env::var("MOZ_GTK_TITLEBAR_DECORATION").is_err() {
        proc.env("MOZ_GTK_TITLEBAR_DECORATION", "client");
    }
    let err = proc.exec();
    eprintln!("[boru-web] Firefox başlatılamadı: {err}");
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_url_resolution_and_palette() {
        assert_eq!(run_self_check(), 0);
        assert!(palette_css_for("light").contains("#575E63"));
        assert!(palette_css_for("dark").contains("#2B3033"));
    }
}
