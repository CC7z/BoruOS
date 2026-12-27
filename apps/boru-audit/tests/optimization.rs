//! Optimizasyon denetim testleri — release profili, sıfır Python paket hijyeni,
//! GTK4'süz boru-core, QML timer aralıkları, SVG/CSS boyutları, ISO zstd sıkıştırma,
//! Android R8 küçültme ve CI Cargo+Gradle önbellekleri.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use boru_audit::{
    android_dir, apps_dir, discover_packages, discover_qml_files, gecko_dir, icons_dir, iso_dir,
    read_text, theme_dir, workflow_file,
};
use regex::Regex;

#[test]
fn rust_workspace_has_release_profile_optimizations() {
    let cargo_toml = read_text(&apps_dir().join("Cargo.toml"));
    assert!(
        cargo_toml.contains("[profile.release]"),
        "apps/Cargo.toml içinde [profile.release] eksik"
    );
    let release_section = cargo_toml
        .split("[profile.release]")
        .nth(1)
        .unwrap_or_default();

    for req in [
        "opt-level",
        "lto",
        "strip",
        "codegen-units",
        "panic = \"abort\"",
    ] {
        assert!(
            release_section.contains(req),
            "apps/Cargo.toml [profile.release] içinde `{req}` eksik"
        );
    }
}

#[test]
fn packages_zero_duplicates_zero_python_zero_conflicts() {
    let pkgs = discover_packages();
    assert!(!pkgs.is_empty(), "packages.x86_64 boş olamaz");

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &pkgs {
        *counts.entry(p.as_str()).or_insert(0) += 1;
    }
    let dups: Vec<&str> = counts
        .iter()
        .filter_map(|(k, v)| if *v > 1 { Some(*k) } else { None })
        .collect();
    assert!(dups.is_empty(), "packages.x86_64 yinelenen paketler: {dups:?}");

    let python_pkgs: Vec<&String> = pkgs
        .iter()
        .filter(|p| p.as_str() == "python" || p.starts_with("python-") || p.starts_with("python3"))
        .collect();
    assert!(
        python_pkgs.is_empty(),
        "packages.x86_64 içinde yasaklı Python paketleri bulundu (Sıfır Python ihlali): {python_pkgs:?}"
    );

    let pkg_set: BTreeSet<&str> = pkgs.iter().map(String::as_str).collect();
    let forbidden_legacy = [
        "chromium",
        "hyprland",
        "hyprlock",
        "hypridle",
        "xdg-desktop-portal-hyprland",
    ];
    let found_legacy: Vec<&str> = forbidden_legacy
        .iter()
        .copied()
        .filter(|p| pkg_set.contains(p))
        .collect();
    assert!(
        found_legacy.is_empty(),
        "packages.x86_64 içinde eski/yasaklı paketler bulundu: {found_legacy:?}"
    );

    let heavy_des = ["gnome", "plasma", "xfce4", "lxqt", "mate", "cinnamon"];
    let found_des: Vec<&str> = heavy_des
        .iter()
        .copied()
        .filter(|p| pkg_set.contains(p))
        .collect();
    assert!(
        found_des.is_empty(),
        "packages.x86_64 içinde ağır masaüstü ortamı bulundu: {found_des:?}"
    );
}

#[test]
fn boru_core_has_no_gtk4_dependency() {
    let core_toml = read_text(&apps_dir().join("boru-core").join("Cargo.toml"));
    let (sections, _) = boru_audit::parse_ini_strict(&core_toml);
    let deps = sections
        .get("dependencies")
        .expect("apps/boru-core/Cargo.toml [dependencies] bölümü eksik");
    assert!(
        !deps.keys().any(|k| k.to_lowercase().contains("gtk")),
        "apps/boru-core/Cargo.toml [dependencies] içinde `gtk*` bağımlılığı olmamalıdır: {:?}",
        deps.keys().collect::<Vec<_>>()
    );
    assert!(
        !deps.contains_key("boru-ui-rs"),
        "apps/boru-core/Cargo.toml `boru-ui-rs` (GTK4) bağımlılığı taşımamalıdır"
    );
}

#[test]
fn quickshell_timers_respect_battery_friendly_intervals() {
    let timer_rx = Regex::new(r"(?s)Timer\s*\{([^}]*)\}").unwrap();
    let repeat_rx = Regex::new(r"repeat\s*:\s*true").unwrap();
    let interval_rx = Regex::new(r"interval\s*:\s*(\d+)").unwrap();

    let mut general_offenders = Vec::new();
    let mut process_offenders = Vec::new();

    for qml in discover_qml_files() {
        let txt = read_text(&qml);
        let has_process = txt.contains("Process {");
        let name = qml.file_name().and_then(|n| n.to_str()).unwrap_or("?");

        for cap in timer_rx.captures_iter(&txt) {
            let body = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            if !repeat_rx.is_match(body) {
                continue;
            }
            if let Some(iv_cap) = interval_rx.captures(body) {
                let iv: u64 = iv_cap[1].parse().unwrap_or(0);
                let line = txt[..cap.get(0).unwrap().start()].matches('\n').count() + 1;
                if iv < 500 {
                    general_offenders.push(format!("{name}:{line} interval={iv}ms (< 500ms)"));
                }
                if has_process && iv < 1000 {
                    process_offenders.push(format!(
                        "{name}:{line} interval={iv}ms (< 1000ms, Process içeren dosyada)"
                    ));
                }
            }
        }
    }

    assert!(
        general_offenders.is_empty(),
        "Agresif QML Timer'ları (< 500ms):\n  {}",
        general_offenders.join("\n  ")
    );
    assert!(
        process_offenders.is_empty(),
        "Process içeren QML dosyalarında sık polling Timer'ları (< 1000ms):\n  {}",
        process_offenders.join("\n  ")
    );
}

#[test]
fn svg_icons_compact_and_pure_vector() {
    let mut svgs: Vec<_> = fs::read_dir(icons_dir())
        .expect("SVG ikon dizini okunamadı")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("svg"))
        .collect();
    svgs.sort();

    assert!(
        svgs.len() >= 26,
        "En az 26 BoruOS SVG ikonu bekleniyor, bulunan: {}",
        svgs.len()
    );

    let mut issues = Vec::new();
    for svg in svgs {
        let name = svg.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let size = fs::metadata(&svg).map(|m| m.len()).unwrap_or(0);
        if size > 16_384 {
            issues.push(format!("{name}: {size} bayt (> 16KB)"));
        }
        let txt = read_text(&svg);
        if txt.contains("data:image/") || txt.contains("<image") {
            issues.push(format!("{name}: gömülü raster görsel içeriyor"));
        }
    }
    assert!(
        issues.is_empty(),
        "SVG optimizasyon sorunları:\n  {}",
        issues.join("\n  ")
    );
}

#[test]
fn css_files_are_compact() {
    let targets = [
        theme_dir().join("boru-theme.css"),
        theme_dir().join("boru-gtk3.css"),
        gecko_dir().join("chrome").join("userChrome.css"),
        gecko_dir().join("chrome").join("boru-palette.css"),
    ];
    for css in targets {
        let sz = fs::metadata(&css)
            .unwrap_or_else(|e| panic!("CSS bulunamadı {}: {e}", css.display()))
            .len();
        assert!(
            sz < 24_576,
            "{} beklenenden büyük: {sz} bayt (hedef < 24576)",
            css.display()
        );
    }
}

#[test]
fn iso_compression_uses_zstd_and_squashfs() {
    let prof = read_text(&iso_dir().join("profiledef.sh"));
    assert!(prof.contains("zstd"), "profiledef.sh içinde zstd sıkıştırma eksik");
    assert!(
        prof.contains(r#"airootfs_image_type="squashfs""#),
        "profiledef.sh içinde squashfs airootfs_image_type eksik"
    );
}

#[test]
fn android_release_build_enables_minify_and_shrink() {
    let gradle = read_text(&android_dir().join("app").join("build.gradle.kts"));
    let minify_true = Regex::new(r"isMinifyEnabled\s*=\s*true").unwrap();
    let shrink_true = Regex::new(r"isShrinkResources\s*=\s*true").unwrap();
    assert!(
        minify_true.is_match(&gradle),
        "Android app/build.gradle.kts içinde `isMinifyEnabled = true` eksik"
    );
    assert!(
        shrink_true.is_match(&gradle),
        "Android app/build.gradle.kts içinde `isShrinkResources = true` eksik"
    );
}

#[test]
fn ci_workflow_caches_cargo_and_gradle() {
    let wf = read_text(&workflow_file());
    assert!(
        wf.contains("setup-gradle"),
        "CI workflow'unda Gradle önbelleği (setup-gradle) eksik"
    );
    assert!(
        wf.contains("actions/cache@v4")
            && wf.contains("~/.cargo/registry")
            && wf.contains("~/.cargo/git")
            && wf.contains("apps/target"),
        "CI workflow'unda Rust/Cargo actions/cache@v4 (~/.cargo/registry, ~/.cargo/git, apps/target) eksik"
    );
}
