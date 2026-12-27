//! boru-terminal - Börü OS v2.0 GPU Terminal (Native Rust + C11 VTE4 + GTK4).

mod proc_inspect;
mod profiles;
mod ui;
mod vte_ffi;

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use boru_ui_rs::build_gtk4_css;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::Application;

use crate::proc_inspect::{
    build_tr_pcre2_pattern, decode_osc7_uri, read_cwd_for_pid, shell_quote_path,
};
use crate::profiles::{
    find_in_path, load_config_from, resolve_shell_command, save_config_to, TermProfile,
    TerminalConfig,
};

fn print_help() {
    println!(
        "boru-terminal - Börü OS v2.0 GPU Terminal (Rust + C11 + VTE4 + GTK4)\n\
         Özellikler: Bölünmüş Paneller • BörüWin (C:\\) • Canlı SU Anahtarı • Türkçe Duyarsız Arama\n\n\
         Kullanım:\n  \
           boru-terminal [SEÇENEKLER] [-e <komut...>]\n\n\
         Seçenekler:\n  \
           --cwd <dizin>     Başlangıç çalışma dizini\n  \
           --win             Sanal C:\\ (PowerShell / börü win) oturumuyla aç\n  \
           --win-cmd         Sanal C:\\ (CMD) oturumuyla aç\n  \
           --su              Root (SU) oturumuyla aç\n  \
           -e, --exec <...>  Kalan argümanları komut olarak çalıştır\n  \
           --check           GTK4 başlatmadan çevrimdışı duman testi çalıştır\n  \
           --help, -h        Bu yardım metnini göster"
    );
}

struct CliArgs {
    cwd: Option<String>,
    win: bool,
    win_cmd: bool,
    su: bool,
    exec_cmd: Vec<String>,
    check: bool,
    help: bool,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut args = CliArgs {
        cwd: None,
        win: false,
        win_cmd: false,
        su: false,
        exec_cmd: Vec::new(),
        check: false,
        help: false,
    };

    let mut it = env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                args.help = true;
                return Ok(args);
            }
            "--check" => args.check = true,
            "--win" => args.win = true,
            "--win-cmd" => args.win_cmd = true,
            "--su" => args.su = true,
            "--cwd" => {
                let Some(val) = it.next() else {
                    return Err("--cwd için dizin yolu belirtilmeli".into());
                };
                args.cwd = Some(val);
            }
            "-e" | "--exec" => {
                args.exec_cmd.extend(it);
                break;
            }
            other if other.starts_with("--cwd=") => {
                args.cwd = Some(other.trim_start_matches("--cwd=").to_string());
            }
            other => {
                return Err(format!("Bilinmeyen seçenek: {other}"));
            }
        }
    }
    Ok(args)
}

fn expand_start_cwd(cwd_arg: Option<&str>) -> PathBuf {
    if let Some(raw) = cwd_arg {
        let expanded = if let Some(rest) = raw.strip_prefix("~/") {
            env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(rest))
                .unwrap_or_else(|| PathBuf::from(raw))
        } else if raw == "~" {
            env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"))
        } else {
            PathBuf::from(raw)
        };
        if expanded.is_dir() {
            return expanded;
        }
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn run_self_check() -> Result<(), String> {
    // 1. Shell resolution
    let bash_cmd = resolve_shell_command(false, false, false, &[]);
    if bash_cmd.is_empty() || !(bash_cmd[0].ends_with("bash") || bash_cmd[0].contains('/')) {
        return Err(format!("Geçersiz varsayılan kabuk: {bash_cmd:?}"));
    }
    let win_cmd = resolve_shell_command(true, false, false, &[]);
    if !matches!(win_cmd.last().map(|s| s.as_str()), Some("win") | Some("pwsh")) {
        return Err(format!("Geçersiz --win komutu: {win_cmd:?}"));
    }
    let wcmd = resolve_shell_command(false, true, false, &[]);
    if wcmd.last().map(|s| s.as_str()) != Some("cmd") {
        return Err(format!("Geçersiz --win-cmd komutu: {wcmd:?}"));
    }
    let su_cmd = resolve_shell_command(false, false, true, &[]);
    if !matches!(su_cmd[0].as_str(), "sudo" | "su") {
        return Err(format!("Geçersiz --su komutu: {su_cmd:?}"));
    }
    let extra = resolve_shell_command(false, false, false, &["htop".into()]);
    if extra != vec!["htop"] {
        return Err(format!("Geçersiz -e komutu: {extra:?}"));
    }

    // 2. Turkish PCRE2 pattern builder
    let p_ist = build_tr_pcre2_pattern("istanbul", true, false, false);
    if p_ist != "[iIıİ][sSşŞ]tanb[uUüÜ]l" {
        return Err(format!("Türkçe desen hatası (istanbul): {p_ist}"));
    }
    let p_ogr = build_tr_pcre2_pattern("ogrenci", true, false, false);
    if p_ogr != "[oOöÖ][gGğĞ]ren[cCçÇ][iIıİ]" {
        return Err(format!("Türkçe desen hatası (ogrenci): {p_ogr}"));
    }
    let p_esc = build_tr_pcre2_pattern("a.b+d?", true, false, false);
    if p_esc != "a\\.b\\+d\\?" {
        return Err(format!("Metakarakter kaçış hatası: {p_esc}"));
    }
    let p_plain = build_tr_pcre2_pattern("a.b+c?", false, false, false);
    if p_plain != "a\\.b\\+c\\?" {
        return Err(format!("Düz kaçış hatası: {p_plain}"));
    }

    // 3. OSC-7 URI decoding
    let dec = decode_osc7_uri("file://boru-pc/home/user/B%C3%B6r%C3%BC%20OS")
        .ok_or_else(|| "OSC-7 çözümleme başarısız".to_string())?;
    if dec != Path::new("/home/user/Börü OS") {
        return Err(format!("Beklenmeyen OSC-7 sonucu: {dec:?}"));
    }

    // 4. Shell quoting
    let q = shell_quote_path(Path::new("/tmp/Börü's Dir/test file.txt"));
    if q != "'/tmp/Börü'\\''s Dir/test file.txt'" {
        return Err(format!("Shell alıntılama hatası: {q}"));
    }

    // 5. Config round-trip
    let tmp_cfg = env::temp_dir().join(format!("boru-term-check-{}.json", std::process::id()));
    let mut cfg = TerminalConfig {
        font_size: 13.0,
        opacity: 0.88,
        always_dark: true,
        ..Default::default()
    };
    cfg.custom_profiles.push(TermProfile {
        id: "t1".into(),
        name: "Test SSH".into(),
        command: "ssh boru@localhost".into(),
        cwd: Some("/tmp".into()),
        is_win: false,
        is_root: false,
        builtin: false,
    });
    save_config_to(&cfg, &tmp_cfg)?;
    let loaded = load_config_from(&tmp_cfg);
    let _ = std::fs::remove_file(&tmp_cfg);
    if loaded != cfg {
        return Err(format!("Config round-trip başarısız: {loaded:?} != {cfg:?}"));
    }

    // 6. /proc self CWD inspection
    let self_pid = std::process::id() as i32;
    if read_cwd_for_pid(self_pid).is_none() {
        return Err("/proc/<self>/cwd okunamadı".into());
    }

    // 7. Börü OS v2.0 CSS tokens
    for mode in ["light", "dark"] {
        let css = build_gtk4_css(mode);
        for tok in [
            ".boru-term-sheet",
            ".boru-term-drawer",
            "switch.boru-su-switch:checked",
            ".boru-term-root-banner",
        ] {
            if !css.contains(tok) {
                return Err(format!("Eksik CSS belirteci ({mode}): {tok}"));
            }
        }
    }

    println!("[boru-terminal] self-check OK");
    Ok(())
}

fn try_foot_fallback(args: &CliArgs) -> Option<i32> {
    let foot = find_in_path("foot")?;
    let mut cmd = Command::new(foot);
    if let Some(cwd) = args.cwd.as_deref() {
        cmd.arg("--working-directory").arg(cwd);
    }
    if args.win || args.win_cmd || args.su || !args.exec_cmd.is_empty() {
        let shell_argv =
            resolve_shell_command(args.win, args.win_cmd, args.su, &args.exec_cmd);
        cmd.args(shell_argv);
    }
    cmd.status().ok().map(|s| s.code().unwrap_or(1))
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("[boru-terminal] Hata: {msg}");
            return ExitCode::from(2);
        }
    };

    if args.help {
        print_help();
        return ExitCode::SUCCESS;
    }

    if args.check {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("[boru-terminal] self-check FAIL: {err}");
                ExitCode::from(1)
            }
        };
    }

    let has_display =
        env::var_os("WAYLAND_DISPLAY").is_some() || env::var_os("DISPLAY").is_some();
    if !has_display {
        if let Some(code) = try_foot_fallback(&args) {
            return ExitCode::from(code as u8);
        }
        eprintln!("[boru-terminal] Grafik oturum (WAYLAND_DISPLAY/DISPLAY) bulunamadı.");
        return ExitCode::from(1);
    }

    if gtk4::init().is_err() {
        if let Some(code) = try_foot_fallback(&args) {
            return ExitCode::from(code as u8);
        }
        eprintln!("[boru-terminal] GTK4 başlatılamadı ve foot yedeği bulunamadı.");
        return ExitCode::from(1);
    }

    let start_cwd = expand_start_cwd(args.cwd.as_deref());
    let start_win = args.win;
    let start_win_cmd = args.win_cmd;
    let start_su = args.su;
    let exec_cmd = args.exec_cmd;

    let app = Application::builder()
        .application_id("org.boruos.terminal")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    app.connect_activate(move |app| {
        ui::launch_window(
            app,
            start_cwd.clone(),
            start_win,
            start_win_cmd,
            start_su,
            exec_cmd.clone(),
        );
    });

    let code = app.run_with_args::<&str>(&[]);
    if code == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::{resolve_profile_argv, split_command_line, CursorShape};

    #[test]
    fn test_self_check_passes() {
        run_self_check().expect("self-check must pass");
    }

    #[test]
    fn test_tr_case_sensitive_and_raw_regex() {
        assert_eq!(
            build_tr_pcre2_pattern("istanbul", true, true, false),
            "[iı][sş]tanb[uü]l"
        );
        assert_eq!(
            build_tr_pcre2_pattern("İstanbul", true, true, false),
            "[Iİ][sş]tanb[uü]l"
        );
        assert_eq!(
            build_tr_pcre2_pattern("^(foo|bar)+$", true, false, true),
            "^(foo|bar)+$"
        );
    }

    #[test]
    fn test_profile_command_splitting() {
        let parts = split_command_line("ssh -p 2222 'user@example host' \"-o StrictHostKeyChecking=no\"");
        assert_eq!(
            parts,
            vec!["ssh", "-p", "2222", "user@example host", "-o StrictHostKeyChecking=no"]
        );

        let pipe_prof = TermProfile {
            id: "p1".into(),
            name: "Pipe".into(),
            command: "dmesg | tail -n 20".into(),
            cwd: None,
            is_win: false,
            is_root: false,
            builtin: false,
        };
        assert_eq!(
            resolve_profile_argv(&pipe_prof),
            vec!["/bin/bash", "-lc", "dmesg | tail -n 20"]
        );
        assert_eq!(CursorShape::from_str("ibeam"), CursorShape::IBeam);
        assert_eq!(CursorShape::from_str("underline"), CursorShape::Underline);
    }
}
