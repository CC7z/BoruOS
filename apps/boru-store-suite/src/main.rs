//! boru-store-suite — Börü OS v2.0 saf Rust + GTK4 çoklu-çağrı (multicall) crate'i.
//! `argv[0]` dosya adı veya `boru-store-suite <applet>` üzerinden:
//!   - `boru-store` (BörüStore: Oyunlar/ProtonDB, ArtCraft, Flathub/AUR/AppImage/Waydroid, Proton-GE, Otomatik Bakım)
//!   - `boru-apps`  (Otağ: Kurulu Uygulamalar, Proton-GE Yönetimi, ArtCraft, Flatpak/BörüWin)

mod apps_ui;
mod otag;
mod catalog;
mod games;
mod http_cache;
mod maintainer;
mod store_ui;

use std::env;
use std::path::Path;
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
enum DispatchTarget {
    Store,
    Apps,
    CheckAll,
    Help,
    Unknown(String),
}

fn resolve_dispatch(argv0: &str, rest: &[String]) -> (DispatchTarget, usize) {
    let base = Path::new(argv0)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(argv0);

    match base {
        "boru-store" => (DispatchTarget::Store, 0),
        "boru-apps" => (DispatchTarget::Apps, 0),
        _ => match rest.first().map(String::as_str) {
            Some("boru-store" | "store") => (DispatchTarget::Store, 1),
            Some("boru-apps" | "apps") => (DispatchTarget::Apps, 1),
            Some("--check") => (DispatchTarget::CheckAll, 1),
            Some("--help" | "-h" | "help") | None => (DispatchTarget::Help, 1),
            Some(other) => (DispatchTarget::Unknown(other.to_string()), 1),
        },
    }
}

fn print_suite_help() {
    println!(
        "boru-store-suite — Börü OS v2.0 Çoklu-Çağrı Mağaza & Uygulama Paketi (Rust + GTK4)\n\
         \n\
         Kullanım:\n\
           boru-store [argümanlar...]              (veya boru-store-suite boru-store ...)\n\
           boru-apps [argümanlar...]               (veya boru-store-suite boru-apps ...)\n\
           boru-store-suite --check                Her iki uygulamanın duman testini çalıştırır\n\
           boru-store-suite --help                 Bu yardım metnini gösterir\n\
         \n\
         Ayrıntılı yardım:\n\
           boru-store-suite boru-store --help\n\
           boru-store-suite boru-apps --help"
    );
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().collect();
    let argv0 = raw_args
        .first()
        .map(String::as_str)
        .unwrap_or("boru-store-suite");
    let rest = if raw_args.len() > 1 {
        &raw_args[1..]
    } else {
        &[]
    };

    let (target, skip) = resolve_dispatch(argv0, rest);
    let applet_args = if skip <= rest.len() {
        &rest[skip..]
    } else {
        &[]
    };

    match target {
        DispatchTarget::Store => store_ui::run_cli(applet_args),
        DispatchTarget::Apps => apps_ui::run_cli(applet_args),
        DispatchTarget::CheckAll => {
            if let Err(e) = store_ui::run_self_check() {
                eprintln!("[boru-store] self-check HATA: {e}");
                return ExitCode::FAILURE;
            }
            if let Err(e) = apps_ui::run_self_check() {
                eprintln!("[boru-apps] self-check HATA: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        DispatchTarget::Help => {
            print_suite_help();
            ExitCode::SUCCESS
        }
        DispatchTarget::Unknown(name) => {
            eprintln!("[boru-store-suite] Bilinmeyen alt uygulama: {name}");
            print_suite_help();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multicall_dispatch_resolves_argv0_and_subcommand() {
        assert_eq!(
            resolve_dispatch("/usr/local/bin/boru-store", &["--check".into()]),
            (DispatchTarget::Store, 0)
        );
        assert_eq!(
            resolve_dispatch("/usr/local/bin/boru-apps", &["list".into()]),
            (DispatchTarget::Apps, 0)
        );
        assert_eq!(
            resolve_dispatch(
                "boru-store-suite",
                &["boru-store".into(), "maintain".into(), "--dry-run".into()]
            ),
            (DispatchTarget::Store, 1)
        );
        assert_eq!(
            resolve_dispatch("boru-store-suite", &["boru-apps".into(), "--check".into()]),
            (DispatchTarget::Apps, 1)
        );
        assert_eq!(
            resolve_dispatch("boru-store-suite", &["--check".into()]),
            (DispatchTarget::CheckAll, 1)
        );
        assert_eq!(
            resolve_dispatch("boru-store-suite", &[]),
            (DispatchTarget::Help, 1)
        );
    }

    #[test]
    fn store_self_check_passes_headless() {
        store_ui::run_self_check().expect("boru-store self-check must pass");
    }
}
