//! boru-ayar — Börü OS v2.0 Control Center (Rust + C11 + GTK4 + Wayfire + Direct Kernel/D-Bus).

mod config;
mod dbus_services;
mod ffi;
mod power_ipc;
mod privileged;
mod sysfs;
mod ui;
mod wayfire;

use std::env;
use std::path::Path;
use std::process::ExitCode;

use gtk4::prelude::*;
use gtk4::Application;

fn print_help() {
    println!(
        "boru-ayar — Börü OS v2.0 Merkezi Sistem Ayarları (Rust + C11 + GTK4 + Wayfire)\n\
         \n\
         Kullanım:\n\
           boru-ayar [--tab <sekme>]                    Ayarlar penceresini açar\n\
           boru-ayar --apply-sysfs <anahtar> <değer>    Doğrulanmış çekirdek/sysfs yazıcı\n\
           boru-ayar --apply-face-config <dosya.json>   Doğrulanmış BörüYüz yapılandırma yazıcı\n\
           boru-ayar --check                            GTK4 başlatmadan duman testini çalıştırır\n\
           boru-ayar --help                             Bu yardım metnini gösterir\n\
         \n\
         Sekmeler:\n\
           overview | appearance | display | audio | network | power |\n\
           input | security (face) | storage | locale | system"
    );
}

fn run_self_check() -> Result<(), String> {
    // 1. C11 kernel syscalls
    let u = ffi::uname_info();
    if u.sysname.is_empty() || u.release.is_empty() {
        return Err("uname C11 köprüsü boş döndü.".into());
    }
    let st = ffi::statvfs_info("/")?;
    if st.total == 0 {
        return Err("statvfs('/') toplam alanı 0 döndü.".into());
    }

    // 2. Wayfire INI comment-preserving roundtrip
    let sample = "# yorum\n[input]\nxkb_layout = tr\n\n[command]\nbinding_a = <super> KEY_A\ncommand_a = boru-files\n";
    let mut ini = wayfire::WayfireIni::from_str_with_path(sample, Path::new("/tmp/wf.ini").into());
    ini.set("input", "xkb_layout", "tr,us");
    ini.upsert_binding("web", "<super> KEY_B", "boru-web");
    let rendered = ini.render();
    if !rendered.contains("# yorum") || !rendered.contains("xkb_layout = tr,us") || !rendered.contains("binding_web = <super> KEY_B") {
        return Err("Wayfire INI roundtrip doğrulaması başarısız.".into());
    }

    // 3. Turkish-insensitive search index
    let hits = config::search_settings("GÜÇ IŞIĞI");
    let _ = hits;
    let bat_hits = config::search_settings("sarj siniri");
    if bat_hits.is_empty() {
        return Err("Türkçe duyarsız arama indeksi 'sarj siniri' eşleşmesi bulamadı.".into());
    }

    // 4. Privileged sysfs allowlist security check
    if privileged::validate_sysfs_request("../../../etc/passwd", "x").is_ok() {
        return Err("Allowlist geçersiz çekirdek anahtarını reddetmedi.".into());
    }
    if privileged::validate_sysfs_request("battery_limit", "10").is_ok() {
        return Err("battery_limit %60 altını reddetmedi.".into());
    }

    // 5. Hostname validator
    if dbus_services::validate_hostname("-bad host!").is_ok() {
        return Err("Geçersiz hostname kabul edildi.".into());
    }
    if dbus_services::validate_hostname("boru-laptop-01").is_err() {
        return Err("Geçerli hostname reddedildi.".into());
    }

    // 6. EDID parser sanity check
    let mut edid = [0u8; 128];
    edid[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
    edid[8..10].copy_from_slice(&0x0610u16.to_be_bytes()); // APP
    edid[21] = 34;
    edid[22] = 19;
    edid[54..68].copy_from_slice(&[0, 0, 0, 0xFC, 0, b'B', b'o', b'r', b'u', b'D', b'i', b's', b'p', b'\n']);
    let parsed = sysfs::parse_edid(&edid).ok_or_else(|| "EDID ayrıştırıcı başarısız.".to_string())?;
    if parsed.model != "BoruDisp" || parsed.width_mm != 340 {
        return Err(format!("EDID beklenmeyen çıktı: {parsed:?}"));
    }

    // 7. V4L2 device scan does not crash headless
    let _ = ffi::list_v4l2_devices();

    // 8. Audio client degrades cleanly when no PipeWire socket is present
    let _ = ffi::AudioClient::connect();

    println!("[boru-ayar] self-check OK (Rust + C11 + Wayfire + Direct Kernel/D-Bus)");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut start_tab = String::from("overview");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                return match run_self_check() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-ayar] self-check HATA: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--tab" => {
                if let Some(t) = args.get(i + 1) {
                    start_tab = t.clone();
                    i += 1;
                }
            }
            "--apply-sysfs" => {
                let (Some(k), Some(v)) = (args.get(i + 1), args.get(i + 2)) else {
                    eprintln!("[boru-ayar] Kullanım: --apply-sysfs <anahtar> <değer>");
                    return ExitCode::FAILURE;
                };
                return match privileged::apply_sysfs_direct(k, v) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-ayar] {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--apply-face-config" => {
                let Some(path) = args.get(i + 1) else {
                    eprintln!("[boru-ayar] Kullanım: --apply-face-config <dosya.json>");
                    return ExitCode::FAILURE;
                };
                return match privileged::apply_face_config_file(Path::new(path)) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-ayar] {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            other => {
                eprintln!("[boru-ayar] Bilinmeyen argüman: {other}");
                print_help();
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    let app = Application::builder()
        .application_id("org.boruos.ayar")
        .build();
    let tab_clone = start_tab.clone();
    app.connect_activate(move |a| {
        ui::build_and_present(a, &tab_clone);
    });
    let code = app.run_with_args::<&str>(&[]);
    if code == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn wayfire_ini_preserves_comments_and_updates_atomically() {
        let src = "# üst yorum\n[core]\nplugins = alpha blur\n\n[input]\nxkb_layout = tr\n";
        let mut ini = wayfire::WayfireIni::from_str_with_path(src, Path::new("/tmp/test-wf.ini").into());
        assert!(ini.plugin_enabled("blur"));
        ini.set_plugin_enabled("blur", false);
        assert!(!ini.plugin_enabled("blur"));
        ini.set("input", "xkb_layout", "us");
        let out = ini.render();
        assert!(out.contains("# üst yorum"));
        assert!(out.contains("xkb_layout = us"));
        assert!(!out.contains("plugins = alpha blur"));
    }

    #[test]
    fn edid_parser_decodes_vendor_model_and_size() {
        let mut edid = [0u8; 128];
        edid[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
        // PNP 'LEN' = L(12), E(5), N(14) -> (12<<10)|(5<<5)|14 = 0x30AE
        edid[8..10].copy_from_slice(&0x30AEu16.to_be_bytes());
        edid[21] = 31;
        edid[22] = 17;
        edid[54..66].copy_from_slice(&[0, 0, 0, 0xFC, 0, b'T', b'1', b'4', b'G', b'4', b'\n', b' ']);
        let info = sysfs::parse_edid(&edid).expect("valid edid");
        assert_eq!(info.vendor, "LEN");
        assert_eq!(info.model, "T14G4");
        assert_eq!(info.width_mm, 310);
        assert_eq!(info.height_mm, 170);
    }

    #[test]
    fn turkish_folding_and_global_search_work() {
        assert_eq!(config::turkish_fold("GÜÇ IŞIĞI ŞİFRE ÇÖZÜMÜ"), "guc isigi sifre cozumu");
        assert!(!config::search_settings("gece isigi").is_empty());
        assert!(!config::search_settings("ISINMA FAN").is_empty());
        assert!(!config::search_settings("yuz tanima").is_empty());
        assert_eq!(config::normalize_tab_key("face"), "security");
    }

    #[test]
    fn privileged_validator_rejects_traversal_and_invalid_ranges() {
        assert!(privileged::validate_sysfs_request("unknown_key", "1").is_err());
        assert!(privileged::validate_sysfs_request("battery_limit", "40").is_err());
        assert!(privileged::validate_sysfs_request("battery_limit", "105").is_err());
        assert!(privileged::validate_sysfs_request("backlight", "../acpi:5").is_err());
        assert!(privileged::validate_sysfs_request("sysctl_syncookies", "2").is_err());
        assert!(privileged::validate_sysfs_request("sysctl_syncookies", "1").is_ok());
    }

    #[test]
    fn mimeapps_roundtrip_and_hostname_validation() {
        let mut map = BTreeMap::new();
        map.insert("inode/directory".into(), "boru-files.desktop".into());
        map.insert("text/plain".into(), "boru-pad.desktop".into());
        let txt = config::render_mimeapps(&map);
        let parsed = config::parse_mimeapps(&txt);
        assert_eq!(parsed, map);

        assert!(dbus_services::validate_hostname("boru-pc-01").is_ok());
        assert!(dbus_services::validate_hostname("-invalid").is_err());
        assert!(dbus_services::validate_hostname("has space").is_err());
    }

    #[test]
    fn gtk_settings_sync_preserves_font_and_theme() {
        let dir = env::temp_dir().join(format!("boru-ayar-test-{}", std::process::id()));
        let s = config::BoruSettings {
            font_size_pt: 12,
            a11y_reduce_motion: true,
            ..Default::default()
        };
        config::sync_gtk_settings("dark", &s, &dir).expect("sync ok");
        let gtk4_ini = std::fs::read_to_string(dir.join("gtk-4.0/settings.ini")).expect("read ok");
        assert!(gtk4_ini.contains("IBM Plex Sans 12"));
        assert!(gtk4_ini.contains("gtk-application-prefer-dark-theme=1"));
        assert!(gtk4_ini.contains("gtk-enable-animations=0"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn c11_ffi_syscalls_and_headless_audio_are_safe() {
        let u = ffi::uname_info();
        assert!(!u.sysname.is_empty());
        let st = ffi::statvfs_info("/").expect("statvfs /");
        assert!(st.total > 0);
        let _ = ffi::list_v4l2_devices();
        let aud = ffi::AudioClient::connect();
        let _ = aud.snapshot();
    }

    #[test]
    fn wayfire_default_ini_matches_v2_spec() {
        let def = wayfire::DEFAULT_WAYFIRE_INI;
        assert!(def.contains("vwidth = 5"));
        assert!(def.contains("vheight = 1"));
        assert!(def.contains("kawase_iterations = 3"));
        assert!(def.contains("boru-lock"));
        assert!(def.contains("boru-idle"));
        assert!(def.contains("autostart_wf_shell = false"));
    }
}
