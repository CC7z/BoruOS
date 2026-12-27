//! boru-desktop — Börü OS v2.0 14-Applet Multicall Native Rust + GTK4 + C11 V4L2 Suite.
//!
//! Dispatches via `argv[0]` basename (symlink) or `boru-desktop <applet> [args...]`:
//! Multi-tab (Connected Sidebar + 20px Floating Sheet):
//!   boru-nabiz, boru-kur, boru-hosgeldin, boru-face, boru-serv, boru-case,
//!   boru-game, boru-kisa, boru-sounds
//! Compact (20px Floating Sheet):
//!   boru-sozluk, boru-qr, boru-golge, boru-yedek, boru-kalem

mod case;
mod face;
mod ffi;
mod game;
mod golge;
mod hosgeldin;
mod kalem;
mod kisa;
mod kur;
mod nabiz;
mod qr;
mod serv;
mod sounds;
mod sozluk;
mod ui_common;
mod yedek;

use std::env;
use std::path::Path;
use std::process::ExitCode;

pub const APPLETS: &[&str] = &[
    "boru-nabiz",
    "boru-kur",
    "boru-hosgeldin",
    "boru-face",
    "boru-serv",
    "boru-case",
    "boru-game",
    "boru-kisa",
    "boru-sounds",
    "boru-sozluk",
    "boru-qr",
    "boru-golge",
    "boru-yedek",
    "boru-kalem",
];

pub fn normalize_applet_name(raw: &str) -> Option<&'static str> {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(raw);
    match base {
        "boru-nabiz" | "nabiz" => Some("boru-nabiz"),
        "boru-kur" | "kur" => Some("boru-kur"),
        "boru-hosgeldin" | "hosgeldin" => Some("boru-hosgeldin"),
        "boru-face" | "face" => Some("boru-face"),
        "boru-serv" | "serv" => Some("boru-serv"),
        "boru-case" | "case" => Some("boru-case"),
        "boru-game" | "game" => Some("boru-game"),
        "boru-kisa" | "kisa" => Some("boru-kisa"),
        "boru-sounds" | "sounds" => Some("boru-sounds"),
        "boru-sozluk" | "sozluk" => Some("boru-sozluk"),
        "boru-qr" | "qr" => Some("boru-qr"),
        "boru-golge" | "golge" => Some("boru-golge"),
        "boru-yedek" | "yedek" => Some("boru-yedek"),
        "boru-kalem" | "kalem" => Some("boru-kalem"),
        _ => None,
    }
}

fn dispatch_applet(applet: &str, args: &[String]) -> ExitCode {
    match applet {
        "boru-nabiz" => nabiz::run(args),
        "boru-kur" => kur::run(args),
        "boru-hosgeldin" => hosgeldin::run(args),
        "boru-face" => face::run(args),
        "boru-serv" => serv::run(args),
        "boru-case" => case::run(args),
        "boru-game" => game::run(args),
        "boru-kisa" => kisa::run(args),
        "boru-sounds" => sounds::run(args),
        "boru-sozluk" => sozluk::run(args),
        "boru-qr" => qr::run(args),
        "boru-golge" => golge::run(args),
        "boru-yedek" => yedek::run(args),
        "boru-kalem" => kalem::run(args),
        other => {
            eprintln!("[boru-desktop] Bilinmeyen uygulama: {other}");
            print_help();
            ExitCode::FAILURE
        }
    }
}

type CheckEntry = (&'static str, fn() -> Result<(), String>);

fn run_all_checks() -> ExitCode {
    let checks: &[CheckEntry] = &[
        ("boru-nabiz", nabiz::run_self_check),
        ("boru-kur", kur::run_self_check),
        ("boru-hosgeldin", hosgeldin::run_self_check),
        ("boru-face", face::run_self_check),
        ("boru-serv", serv::run_self_check),
        ("boru-case", case::run_self_check),
        ("boru-game", game::run_self_check),
        ("boru-kisa", kisa::run_self_check),
        ("boru-sounds", sounds::run_self_check),
        ("boru-sozluk", sozluk::run_self_check),
        ("boru-qr", qr::run_self_check),
        ("boru-golge", golge::run_self_check),
        ("boru-yedek", yedek::run_self_check),
        ("boru-kalem", kalem::run_self_check),
    ];

    for (name, check_fn) in checks {
        if let Err(err) = check_fn() {
            eprintln!("[boru-desktop] {name} self-check HATA: {err}");
            return ExitCode::FAILURE;
        }
    }
    println!("[boru-desktop] 14/14 applet self-check OK");
    ExitCode::SUCCESS
}

fn print_help() {
    println!(
        "boru-desktop v2.0.0 — Börü OS 14 Uygulamalı Çoklu-Çağrı (Multicall) GTK4 Masaüstü Paketi\n\
         \n\
         Kullanım:\n\
           boru-desktop <applet> [argümanlar...]   Belirtilen uygulamayı çalıştırır\n\
           boru-desktop --check                    14 uygulamanın tamamında duman testi çalıştırır\n\
           boru-desktop --help                     Bu yardım metnini gösterir\n\
         \n\
         Uygulamalar (argv[0] sembolik bağı veya alt komut):\n\
           Çok Sekmeli (9): boru-nabiz, boru-kur, boru-hosgeldin, boru-face, boru-serv,\n\
                            boru-case, boru-game, boru-kisa, boru-sounds\n\
           Kompakt (5):     boru-sozluk, boru-qr, boru-golge, boru-yedek, boru-kalem"
    );
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().collect();
    let argv0 = raw_args.first().map(String::as_str).unwrap_or("boru-desktop");
    let tail: &[String] = if raw_args.len() > 1 { &raw_args[1..] } else { &[] };

    // 1. Direct symlink invocation via argv[0] basename
    if let Some(applet) = normalize_applet_name(argv0) {
        return dispatch_applet(applet, tail);
    }

    // 2. Explicit multicall invocation: boru-desktop <applet> [args...]
    match tail.first().map(String::as_str) {
        None | Some("--help") | Some("-h") => {
            print_help();
            ExitCode::SUCCESS
        }
        Some("--check") => run_all_checks(),
        Some("--list") => {
            for a in APPLETS {
                println!("{a}");
            }
            ExitCode::SUCCESS
        }
        Some(sub) => {
            if let Some(applet) = normalize_applet_name(sub) {
                dispatch_applet(applet, &tail[1..])
            } else {
                eprintln!("[boru-desktop] Bilinmeyen uygulama veya bayrak: {sub}");
                print_help();
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn multicall_resolves_all_14_applets() {
        assert_eq!(APPLETS.len(), 14);
        for &a in APPLETS {
            assert_eq!(normalize_applet_name(a), Some(a));
            assert_eq!(
                normalize_applet_name(&format!("/usr/local/bin/{a}")),
                Some(a)
            );
        }
        assert_eq!(normalize_applet_name("boru-desktop"), None);
    }

    #[test]
    fn boru_kur_dry_run_json_is_hardened_and_complete() {
        for mode in ["dual-boot", "wipe"] {
            let spec = kur::InstallSpec {
                mode: mode.into(),
                disk: "/dev/nvme0n1".into(),
                efi_part: "/dev/nvme0n1p1".into(),
                root_part: "/dev/nvme0n1p4".into(),
                username: "kaan".into(),
                hostname: "boruos-pc".into(),
                timezone: "Europe/Istanbul".into(),
                keymap: "tr".into(),
                locale: "tr_TR.UTF-8".into(),
                mountpoint: "/mnt/boru-install".into(),
                use_pacstrap: false,
            };
            let plan = kur::build_install_plan(&spec).expect("valid spec must build");
            let json_txt = serde_json::to_string_pretty(&plan).unwrap();

            assert!(
                !json_txt.contains("NOPASSWD"),
                "sudoers must never include NOPASSWD"
            );
            assert!(
                !json_txt.contains("boruos123"),
                "default weak password must never exist"
            );
            assert!(json_txt.contains("%wheel ALL=(ALL:ALL) ALL"));
            assert!(json_txt.contains(kur::REDACTED_PASSWORD));
            assert!(json_txt.contains("wayfire.ini"));
            assert!(json_txt.contains("BoruOS v2.0"));
            assert!(json_txt.contains("swayidle"));

            let subvols: Vec<&str> = plan["subvolumes"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| v.as_str())
                .collect();
            assert_eq!(subvols, vec!["@", "@home", "@snapshots", "@var_log"]);
        }
    }

    #[test]
    fn boru_kur_rejects_injection_and_weak_inputs() {
        assert!(kur::validate_username("kaan;id").is_err());
        assert!(kur::validate_username("kaan$(id)").is_err());
        assert!(kur::validate_username("root").is_err());
        assert!(kur::validate_username("boru").is_err());
        assert!(kur::validate_username("greeter").is_err());
        assert!(kur::validate_username("Kaan").is_err());
        assert!(kur::validate_username("kaan_01").is_ok());

        assert!(kur::validate_hostname("pc$(whoami)").is_err());
        assert!(kur::validate_hostname("pc;rm -rf /").is_err());
        assert!(kur::validate_hostname("-bad").is_err());
        assert!(kur::validate_hostname("boruos-laptop-01").is_ok());

        assert!(kur::validate_password("").is_err());
        assert!(kur::validate_password("123").is_err());
        assert!(kur::validate_password("good\npass").is_err());
        assert!(kur::validate_password("gucLu-Parola!2026").is_ok());

        // Hostile InstallSpec must fail build_install_plan
        let hostile = kur::InstallSpec {
            mode: "dual-boot".into(),
            disk: "/dev/nvme0n1".into(),
            efi_part: "/dev/nvme0n1p1".into(),
            root_part: "/dev/nvme0n1p4".into(),
            username: "kaan;id".into(),
            hostname: "pc$(whoami)".into(),
            timezone: "Europe/Istanbul".into(),
            keymap: "tr".into(),
            locale: "tr_TR.UTF-8".into(),
            mountpoint: "/mnt/boru-install".into(),
            use_pacstrap: false,
        };
        assert!(kur::build_install_plan(&hostile).is_err());
    }

    #[test]
    fn boru_sozluk_reads_core_dict_and_supports_reverse_lookup() {
        let dict = sozluk::load_core_dict(None);
        assert!(
            dict.len() >= 200,
            "expected >=200 entries in core-dict.json, got {}",
            dict.len()
        );
        let en_hits = sozluk::lookup_offline("kernel", &dict);
        assert!(!en_hits.is_empty());
        assert!(en_hits[0].1.contains("çekirdek"));

        let tr_hits = sozluk::lookup_offline("çekirdek", &dict);
        assert!(!tr_hits.is_empty());
        assert!(tr_hits.iter().any(|(k, _)| k == "kernel"));
    }

    #[test]
    fn boru_face_lbp_dct_matching_and_json_schema() {
        let mut face_a = [0.0f64; 48 * 48];
        let mut face_a_shift = [0.0f64; 48 * 48];
        let mut face_b = [0.0f64; 48 * 48];
        for r in 0..48 {
            for c in 0..48 {
                let dr = r as isize - 24;
                let dc = c as isize - 24;
                let base = ((dr * dr + dc * dc) % 200) as f64;
                let eyes = if (12..=18).contains(&r)
                    && ((12..=18).contains(&c) || (30..=36).contains(&c))
                {
                    60.0
                } else {
                    0.0
                };
                face_a[r * 48 + c] = base + eyes;
            }
        }
        for r in 0..48 {
            let sr = (r + 1).min(47);
            for c in 0..48 {
                face_a_shift[r * 48 + c] = face_a[sr * 48 + c] + 2.0;
                face_b[r * 48 + c] = 255.0 - face_a[(47 - r) * 48 + (47 - c)];
            }
        }

        let da = face::extract_descriptor_v2(&face_a);
        let da2 = face::extract_descriptor_v2(&face_a_shift);
        let db = face::extract_descriptor_v2(&face_b);
        assert_eq!(da.len(), face::DESCRIPTOR_DIM_V2);

        let sim_same = face::compare_descriptors(&da, &da2);
        let sim_diff = face::compare_descriptors(&da, &db);
        assert!(sim_same > 0.72, "expected sim_same > 0.72, got {sim_same}");
        assert!(
            sim_same > sim_diff + 0.15,
            "expected clear margin: same={sim_same}, diff={sim_diff}"
        );

        let td = env::temp_dir().join(format!("boru-face-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&td);
        fs::create_dir_all(&td).unwrap();
        let saved = face::save_user_model("kaan", &[da], "/dev/video0", Some(&td)).unwrap();
        assert_eq!(saved, td.join("kaan.json"));

        let loaded = face::load_user_model("kaan", Some(&td)).unwrap();
        assert_eq!(loaded.version, 2);
        assert_eq!(loaded.username, "kaan");
        assert_eq!(loaded.samples, 1);

        let (ok_hit, _) = face::match_against_model(&da2, &loaded, 0.72);
        let (ok_miss, _) = face::match_against_model(&db, &loaded, 0.72);
        assert!(ok_hit);
        assert!(!ok_miss);

        let mut cfg = face::FaceConfig::default();
        cfg.pam_services.insert("sudo".into(), false);
        assert!(face::is_service_allowed(&cfg, "boru-lock"));
        assert!(!face::is_service_allowed(&cfg, "sudo"));

        assert!(face::clear_user_model("kaan", Some(&td)));
        assert!(face::load_user_model("kaan", Some(&td)).is_none());
        let _ = fs::remove_dir_all(&td);
    }

    #[test]
    fn boru_face_integral_roi_and_legacy_288_compat() {
        let mut gray = vec![180u8; 160 * 120];
        for y in 40..60 {
            for x in 50..110 {
                gray[y * 160 + x] = 60;
            }
        }
        let roi = face::extract_face_roi_48x48(&gray, 160, 120).expect("ROI must succeed");
        let desc = face::extract_descriptor_v2(&roi);
        assert_eq!(desc.len(), face::DESCRIPTOR_DIM_V2);

        // Legacy 288-dim model compatibility check
        let mut legacy = vec![0.0f32; 288];
        for (i, v) in legacy.iter_mut().enumerate() {
            *v = if i < 144 { 1.0 / 16.0 } else { 0.1 };
        }
        let sim_self = face::compare_descriptors(&legacy, &legacy);
        assert!(sim_self > 0.99, "legacy self-match must be ~1.0, got {sim_self}");
    }

    #[test]
    fn boru_kur_cli_dry_run_and_injection_exit_codes() {
        let ok_code = kur::run(&[
            "--dry-run".into(),
            "--mode".into(),
            "dual-boot".into(),
            "--user".into(),
            "kaan".into(),
            "--hostname".into(),
            "boruos-pc".into(),
            "--json".into(),
        ]);
        assert_eq!(ok_code, ExitCode::SUCCESS);

        let bad_user = kur::run(&[
            "--dry-run".into(),
            "--mode".into(),
            "dual-boot".into(),
            "--user".into(),
            "kaan;id".into(),
            "--json".into(),
        ]);
        assert_ne!(bad_user, ExitCode::SUCCESS);

        let bad_host = kur::run(&[
            "--dry-run".into(),
            "--mode".into(),
            "wipe".into(),
            "--user".into(),
            "kaan".into(),
            "--hostname".into(),
            "pc$(whoami)".into(),
            "--json".into(),
        ]);
        assert_ne!(bad_host, ExitCode::SUCCESS);

        let bad_pw_flag = kur::run(&[
            "--dry-run".into(),
            "--password".into(),
            "secret".into(),
        ]);
        assert_ne!(bad_pw_flag, ExitCode::SUCCESS);
    }

    #[test]
    fn qr_png_output_has_valid_png_signature_and_safe_tokenizer() {
        let out = env::temp_dir().join(format!("boru-qr-unit-{}.png", std::process::id()));
        qr::export_qr_png("borukopru://10.0.0.1:8765?pin=123456&fp=ABCD", &out, 192).unwrap();
        let bytes = fs::read(&out).unwrap();
        let _ = fs::remove_file(&out);
        assert!(bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]));

        let toks = ui_common::split_cmd_args("boru-win run \"C:\\Program Files\\App.exe\" --flag");
        assert_eq!(
            toks,
            vec!["boru-win", "run", "C:\\Program Files\\App.exe", "--flag"]
        );

        let pct = nabiz::compute_cpu_pct(
            nabiz::CpuTimes { total: 1000, idle: 400 },
            nabiz::CpuTimes { total: 1200, idle: 450 },
        );
        assert!((pct - 75.0).abs() < 0.01);
    }

    #[test]
    fn all_remaining_applets_pass_self_check() {
        nabiz::run_self_check().unwrap();
        hosgeldin::run_self_check().unwrap();
        serv::run_self_check().unwrap();
        case::run_self_check().unwrap();
        game::run_self_check().unwrap();
        kisa::run_self_check().unwrap();
        sounds::run_self_check().unwrap();
        qr::run_self_check().unwrap();
        golge::run_self_check().unwrap();
        yedek::run_self_check().unwrap();
        kalem::run_self_check().unwrap();
    }
}
