//! `boru-core` — GTK4-free ultra-fast (<10ms cold start) Rust + C11 multicall binary
//! providing 19 Börü OS v2.0 CLI and daemon applets via `argv[0]` basename or `boru-core <applet>`.

mod artcraft;
mod cli;
mod common;
mod dropd;
mod face_auth;
mod ffi;
mod golged;
mod kisad;
mod launcher;
mod lofi;
mod netctl;
mod node;
mod power;
mod vault;
mod web;
mod wf_ipc;
mod win;

use std::env;
use std::path::Path;
use std::process::ExitCode;

pub const APPLETS: &[&str] = &[
    "boru",
    "börü",
    "boru-wf-ipc",
    "boru-powerd",
    "boru-power",
    "boru-netctl",
    "boru-vault",
    "boru-node",
    "boru-win",
    "boru-wincmd",
    "boru-artcraft",
    "boru-web",
    "boru-dropd",
    "boru-launcher-index",
    "boru-kisad",
    "boru-golged",
    "boru-lofi-daemon",
    "boru-lofi-gen",
    "boru-face-auth",
];

fn dispatch_applet(name: &str, args: &[String]) -> Option<i32> {
    Some(match name {
        "boru" | "börü" => cli::run(args),
        "boru-wf-ipc" => wf_ipc::run(args),
        "boru-powerd" => power::run_daemon(args),
        "boru-power" => power::run_cli(args),
        "boru-netctl" => netctl::run(args),
        "boru-vault" => vault::run(args),
        "boru-node" => node::run(args),
        "boru-win" => win::run_win(args),
        "boru-wincmd" => win::run_wincmd(args),
        "boru-artcraft" => artcraft::run(args),
        "boru-web" => web::run(args),
        "boru-dropd" => dropd::run(args),
        "boru-launcher-index" => launcher::run(args),
        "boru-kisad" => kisad::run(args),
        "boru-golged" => golged::run(args),
        "boru-lofi-daemon" => lofi::run_daemon(args),
        "boru-lofi-gen" => lofi::run_gen(args),
        "boru-face-auth" => face_auth::run(args),
        _ => return None,
    })
}

fn print_multicall_help() {
    println!(
        "Börü OS v2.0 `boru-core` Çoklu-Çağrı (Multicall) Çekirdek Paketi ({} applet)

Kullanım:
  boru-core <applet> [argümanlar...]
  boru-core --list
  boru-core --check
  <sembolik-bağ-applet> [argümanlar...]

Desteklenen 19 Applet:
  {}",
        APPLETS.len(),
        APPLETS.join(", ")
    );
}

fn run_all_checks() -> i32 {
    let check_arg = vec!["--check".to_string()];
    for &applet in APPLETS {
        let rc = dispatch_applet(applet, &check_arg).unwrap_or(1);
        if rc != 0 {
            eprintln!("[boru-core] {applet} --check başarısız (kod={rc})");
            return rc;
        }
    }
    println!("[boru-core] self-check OK ({} applet)", APPLETS.len());
    0
}

fn run_main() -> i32 {
    let raw_args: Vec<String> = env::args().collect();
    let argv0 = raw_args.first().map(String::as_str).unwrap_or("boru-core");
    let invoked = Path::new(argv0)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("boru-core");
    let rest: &[String] = if raw_args.len() > 1 {
        &raw_args[1..]
    } else {
        &[]
    };

    if let Some(rc) = dispatch_applet(invoked, rest) {
        return rc;
    }

    // Invoked as `boru-core`
    if rest.is_empty() || rest[0] == "--help" || rest[0] == "-h" {
        print_multicall_help();
        return 0;
    }
    if rest[0] == "--list" {
        for &a in APPLETS {
            println!("{a}");
        }
        return 0;
    }
    if rest[0] == "--check" {
        return run_all_checks();
    }

    if let Some(rc) = dispatch_applet(&rest[0], &rest[1..]) {
        return rc;
    }

    eprintln!(
        "[boru-core] Bilinmeyen applet: '{}'. Liste için: boru-core --list",
        rest[0]
    );
    2
}

fn main() -> ExitCode {
    let code = run_main();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_19_applets_support_check_and_help() {
        assert_eq!(APPLETS.len(), 19);
        for &applet in APPLETS {
            assert_eq!(
                dispatch_applet(applet, &["--check".into()]),
                Some(0),
                "{applet} --check failed"
            );
            assert_eq!(
                dispatch_applet(applet, &["--help".into()]),
                Some(0),
                "{applet} --help failed"
            );
        }
    }
}
