//! Headless utility helpers for Börü OS Rust applications.

use std::env;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else if val >= 100.0 {
        format!("{val:.0} {}", UNITS[idx])
    } else {
        format!("{val:.1} {}", UNITS[idx])
    }
}

pub fn spawn_detached(program: &str, args: &[String], cwd: Option<&Path>) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("{program}: {e}"))
}

pub fn run_cmd_capture(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if !err.is_empty() { err } else { stdout })
    }
}

pub fn copy_text_to_clipboard(text: &str) -> bool {
    let Ok(mut child) = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

pub fn refresh_quickshell_drop() {
    if env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let qml = Path::new("/etc/boru-os/quickshell/shell.qml");
    if qml.is_file() {
        let args = vec![
            "ipc".into(),
            "-p".into(),
            qml.display().to_string(),
            "call".into(),
            "boru".into(),
            "refreshDrop".into(),
        ];
        let _ = spawn_detached("qs", &args, None);
    }
}

pub fn send_to_borudrop(paths: &[PathBuf], source: &str) -> Result<String, String> {
    if paths.is_empty() {
        return Err("Eklenecek öğe seçilmedi.".into());
    }
    let dropd = if Path::new("/usr/local/bin/boru-dropd").is_file() {
        "/usr/local/bin/boru-dropd"
    } else {
        "boru-dropd"
    };
    let mut args: Vec<String> = vec!["add-file".into()];
    for p in paths {
        args.push(p.display().to_string());
    }
    args.push("--source".into());
    args.push(source.into());

    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let res = run_cmd_capture(dropd, &refs)?;
    refresh_quickshell_drop();
    let msg = res.trim();
    if msg.is_empty() {
        Ok(format!("{} öğe BörüDrop rafına eklendi.", paths.len()))
    } else {
        Ok(msg.to_string())
    }
}

pub fn send_text_to_borudrop(text: &str, source: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("Eklenecek metin boş.".into());
    }
    let dropd = if Path::new("/usr/local/bin/boru-dropd").is_file() {
        "/usr/local/bin/boru-dropd"
    } else {
        "boru-dropd"
    };
    let res = run_cmd_capture(dropd, &["add-text", text, "--source", source])?;
    refresh_quickshell_drop();
    let msg = res.trim();
    if msg.is_empty() {
        Ok("Metin BörüDrop rafına eklendi.".into())
    } else {
        Ok(msg.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::build_gtk4_css;

    #[test]
    fn formats_sizes_cleanly() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(15 * 1024 * 1024), "15.0 MB");
    }

    #[test]
    fn generates_v2_css_with_knobless_slider_and_rounded_tabs() {
        for mode in ["light", "dark"] {
            let css = build_gtk4_css(mode);
            assert!(css.contains("border: none;"));
            assert!(css.contains("border-radius: 20px;"));
            assert!(css.contains("border-radius: 16px;"));
            assert!(css.contains("border-radius: 9999px;"));
            let active = css.split_once("button.boru-nav-item-active {").unwrap().1.split('}').next().unwrap();
            assert!(active.contains("border-radius: 8px;"));
            assert!(!css.contains("9999px 0px 0px 9999px"));
            assert!(css.contains("min-height: 12px;"));
            assert!(css.contains("min-width: 0px;"));
            assert!(css.contains("rgba("));
            assert!(css.contains("IBM Plex Sans"));
            assert!(css.contains("JetBrains Mono"));
        }
    }
}
