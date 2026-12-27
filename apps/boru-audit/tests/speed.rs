//! Hız (Speed & Latency) denetim testleri — 12 saf Rust ikilisi, multicall appletler,
//! `boru` CLI alt komutları, `boru-theme`, `boru-ui-rs` CSS üretimi, `core-dict.json`,
//! `boru-store maintain --dry-run` ve `boru-kur --dry-run`.

use std::time::Instant;

use boru_audit::{
    airootfs_dir, bin_dir, read_text, require_rust_binary, run_timed, TempMulticallDir,
    RUST_BINARIES,
};
use serde_json::Value;

#[test]
fn rust_12_binaries_cold_start_latency() {
    for name in RUST_BINARIES {
        let bin = require_rust_binary(name);

        let help = run_timed(&bin, &["--help"], None);
        assert!(
            help.success(),
            "{name} --help başarısız (kod={:?}): {}",
            help.code,
            help.stderr
        );
        assert!(
            help.elapsed_ms < 150.0,
            "{name} --help yavaş soğuk başlangıç: {:.1} ms (hedef < 150 ms)",
            help.elapsed_ms
        );

        let check = run_timed(&bin, &["--check"], None);
        assert!(
            check.success(),
            "{name} --check başarısız (kod={:?}): stdout={} stderr={}",
            check.code,
            check.stdout,
            check.stderr
        );
        // boru-archive --check runs Argon2id key derivation (slower in unoptimized debug builds)
        let check_budget_ms = if *name == "boru-archive" {
            2000.0
        } else {
            250.0
        };
        assert!(
            check.elapsed_ms < check_budget_ms,
            "{name} --check yavaş: {:.1} ms (hedef < {:.0} ms)",
            check.elapsed_ms,
            check_budget_ms
        );
    }
}

#[test]
fn multicall_applets_cold_start_latency() {
    let mc = TempMulticallDir::new("speed-applets");
    let cases: &[(&str, &str, f64)] = &[
        ("boru", "boru-core", 150.0),
        ("boru-wf-ipc", "boru-core", 150.0),
        ("boru-power", "boru-core", 150.0),
        ("boru-face-auth", "boru-core", 150.0),
        ("boru-kur", "boru-desktop", 250.0),
        ("boru-store", "boru-store-suite", 250.0),
        ("boru-koprud", "boru-kopru-suite", 250.0),
    ];

    for (applet, suite, budget_ms) in cases {
        let link = mc.link_applet(applet, suite);
        for flag in ["--help", "--check"] {
            let res = run_timed(&link, &[flag], None);
            assert!(
                res.success(),
                "{applet} {flag} başarısız (kod={:?}): stdout={} stderr={}",
                res.code,
                res.stdout,
                res.stderr
            );
            assert!(
                res.elapsed_ms < *budget_ms,
                "{applet} {flag} yavaş: {:.1} ms (hedef < {budget_ms:.0} ms)",
                res.elapsed_ms
            );
        }
    }
}

#[test]
fn boru_cli_subcommand_response_times() {
    let mc = TempMulticallDir::new("speed-cli");
    let boru = mc.link_applet("boru", "boru-core");

    let cases: &[(&[&str], f64)] = &[
        (&["kimlik"], 200.0),
        (&["checkup", "--json"], 1000.0),
        (&["doktor", "--json"], 1000.0),
        (&["gizli", "durum", "--json"], 250.0),
        (&["gizli", "ac", "--dry-run", "--json"], 250.0),
        (&["gamer", "durum", "--json"], 250.0),
        (&["yayin", "ac", "--dry-run"], 250.0),
    ];

    for (args, budget_ms) in cases {
        let res = run_timed(&boru, args, None);
        assert!(
            res.success(),
            "boru {} başarısız (kod={:?}): stderr={}",
            args.join(" "),
            res.code,
            res.stderr
        );
        assert!(
            res.elapsed_ms < *budget_ms,
            "boru {} yavaş: {:.1} ms (hedef < {budget_ms:.0} ms)",
            args.join(" "),
            res.elapsed_ms
        );
    }
}

#[test]
fn boru_theme_bash_latency() {
    let script = bin_dir().join("boru-theme");
    assert!(script.is_file(), "boru-theme betiği eksik");

    for args in [&["--help"][..], &["status", "--json"][..]] {
        let res = run_timed(&script, args, None);
        assert!(
            res.success(),
            "boru-theme {:?} başarısız: {}",
            args,
            res.stderr
        );
        assert!(
            res.elapsed_ms < 100.0,
            "boru-theme {:?} yavaş: {:.1} ms (hedef < 100 ms)",
            args,
            res.elapsed_ms
        );
    }
}

#[test]
fn boru_ui_rs_css_generation_speed() {
    let t0 = Instant::now();
    let mut light = String::new();
    let mut dark = String::new();
    for _ in 0..10 {
        light = boru_ui_rs::build_gtk4_css("light");
        dark = boru_ui_rs::build_gtk4_css("dark");
    }
    let avg_ms = (t0.elapsed().as_secs_f64() * 1000.0) / 10.0;
    assert!(!light.is_empty() && !dark.is_empty());
    assert!(
        avg_ms < 50.0,
        "boru-ui-rs build_gtk4_css yavaş: ortalama {avg_ms:.2} ms (hedef < 50 ms)"
    );
}

#[test]
fn core_dict_json_parse_speed() {
    let dict_path = airootfs_dir()
        .join("usr")
        .join("share")
        .join("boru-os")
        .join("sozluk")
        .join("core-dict.json");
    assert!(dict_path.is_file(), "core-dict.json eksik");

    let t0 = Instant::now();
    let raw = read_text(&dict_path);
    let parsed: Value = serde_json::from_str(&raw).expect("core-dict.json geçersiz JSON");
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let count = parsed
        .as_array()
        .map(Vec::len)
        .or_else(|| parsed.as_object().map(serde_json::Map::len))
        .unwrap_or(0);
    assert!(count > 0, "core-dict.json boş");
    assert!(
        elapsed_ms < 150.0,
        "core-dict.json okuma/ayrıştırma yavaş: {elapsed_ms:.1} ms (hedef < 150 ms)"
    );
}

#[test]
fn store_maintain_and_kur_dry_run_speed() {
    let mc = TempMulticallDir::new("speed-dry-run");
    let store = mc.link_applet("boru-store", "boru-store-suite");
    let kur = mc.link_applet("boru-kur", "boru-desktop");

    let p_store = run_timed(&store, &["maintain", "--dry-run", "--json"], None);
    assert!(
        p_store.success(),
        "boru-store maintain --dry-run --json başarısız: stderr={}",
        p_store.stderr
    );
    let v_store: Value = serde_json::from_str(&p_store.stdout)
        .unwrap_or_else(|e| panic!("boru-store JSON hatası: {e}\n{}", p_store.stdout));
    assert!(v_store.is_object(), "boru-store maintain JSON nesne olmalı");
    assert!(
        p_store.elapsed_ms < 1500.0,
        "boru-store maintain --dry-run yavaş: {:.1} ms (hedef < 1500 ms)",
        p_store.elapsed_ms
    );

    let p_kur = run_timed(
        &kur,
        &["--dry-run", "--mode", "dual-boot", "--user", "test", "--json"],
        None,
    );
    assert!(
        p_kur.success(),
        "boru-kur --dry-run başarısız: stderr={}",
        p_kur.stderr
    );
    let v_kur: Value = serde_json::from_str(&p_kur.stdout)
        .unwrap_or_else(|e| panic!("boru-kur JSON hatası: {e}\n{}", p_kur.stdout));
    assert!(v_kur.is_object(), "boru-kur --dry-run JSON nesne olmalı");
    assert!(
        p_kur.elapsed_ms < 1000.0,
        "boru-kur --dry-run yavaş: {:.1} ms (hedef < 1000 ms)",
        p_kur.elapsed_ms
    );
}
