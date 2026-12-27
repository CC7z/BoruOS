//! Kullanılabilirlik, WCAG AA kontrast (>= 4.5:1), Tek Kaynak Tasarım Token Paritesi
//! (`design-tokens.json` v2.0.0 ↔ boru-ui-rs, sistem CSS, Gecko CSS, Quickshell QML, Android),
//! 26 SVG ikon & `.desktop` bütünlüğü, CLI ergonomi, Türkçe/mojibake ve 0 anti-kalıp taraması.

use std::collections::BTreeSet;
use std::path::Path;

use boru_audit::{
    airootfs_dir, android_dir, apps_desktop_dir, apps_dir, bin_dir, contrast_ratio,
    discover_c_sources, discover_desktop_files, discover_kotlin_files, discover_qml_files,
    discover_rust_sources, etc_dir, gecko_dir, icons_dir, pam_dir, parse_ini_strict, qs_dir,
    read_text, repo_root, run_timed, theme_dir, tokens_file, validate_xml_well_formed, walk_files,
    wayfire_dir, TempMulticallDir, ALLOWED_SVG_COLORS, REQUIRED_26_SVGS,
};
use regex::Regex;
use serde_json::Value;

const CORE_COLOR_KEYS: &[&str] = &[
    "canvas",
    "surface",
    "input",
    "textPrimary",
    "textSecondary",
    "accent",
    "accentContrast",
    "ok",
    "warn",
    "danger",
    "info",
];

fn load_tokens() -> Value {
    let raw = read_text(&tokens_file());
    serde_json::from_str(&raw).expect("design-tokens.json geçersiz JSON")
}

fn assert_hexes(label: &str, text: &str, hexes: &[String]) {
    let low = text.to_lowercase();
    let missing: Vec<&String> = hexes.iter().filter(|h| !low.contains(&h.to_lowercase())).collect();
    assert!(
        missing.is_empty(),
        "[{label}] Eksik hex renk tokenları: {missing:?}"
    );
}

fn assert_tokens(label: &str, text: &str, tokens: &[&str]) {
    let missing: Vec<&&str> = tokens.iter().filter(|t| !text.contains(**t)).collect();
    assert!(
        missing.is_empty(),
        "[{label}] Eksik tasarım tokenları: {missing:?}"
    );
}

#[test]
fn wcag_aa_contrast_ratios_light_and_dark() {
    let data = load_tokens();
    let pairs: &[(&str, &str, f64)] = &[
        ("textPrimary", "canvas", 4.5),
        ("textPrimary", "surface", 4.5),
        ("textPrimary", "input", 4.5),
        ("textSecondary", "canvas", 4.5),
        ("textSecondary", "surface", 4.5),
        ("textSecondary", "input", 4.5),
        ("accentContrast", "accent", 4.5),
        ("ok", "surface", 4.5),
        ("warn", "surface", 4.5),
        ("danger", "surface", 4.5),
        ("info", "surface", 4.5),
    ];

    let mut failures = Vec::new();
    for mode in ["light", "dark"] {
        let colors = &data["themes"][mode]["colors"];
        for (fg, bg, min_ratio) in pairs {
            let fg_hex = colors[*fg]["hex"].as_str().expect("fg hex eksik");
            let bg_hex = colors[*bg]["hex"].as_str().expect("bg hex eksik");
            let ratio = contrast_ratio(fg_hex, bg_hex);
            if ratio < *min_ratio {
                failures.push(format!(
                    "{mode}: {fg}({fg_hex}) / {bg}({bg_hex}) = {ratio:.2}:1 (< {min_ratio}:1)"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "WCAG AA kontrast yetersizlikleri:\n  {}",
        failures.join("\n  ")
    );

    assert_eq!(
        data["themes"]["light"]["colors"]["textSecondary"]["hex"].as_str(),
        Some("#575E63")
    );
    assert_eq!(
        data["themes"]["dark"]["colors"]["danger"]["hex"].as_str(),
        Some("#E6938C")
    );

    // Live boru-theme script must write WCAG AA colors, never legacy #5C6368 / #D97A73
    let boru_theme = read_text(&bin_dir().join("boru-theme"));
    assert!(boru_theme.contains("#575E63"), "boru-theme içinde #575E63 eksik");
    assert!(boru_theme.contains("#E6938C"), "boru-theme içinde #E6938C eksik");
    assert!(
        !boru_theme.to_uppercase().contains("5C6368")
            && !boru_theme.to_uppercase().contains("D97A73"),
        "boru-theme içinde eski WCAG-dışı renk (#5C6368 veya #D97A73) kalıntısı var!"
    );
}

#[test]
fn single_source_design_token_parity_all_surfaces() {
    let data = load_tokens();

    // Schema lock
    assert_eq!(data["version"].as_str(), Some("2.0.0"));
    assert_eq!(data["translucency"]["shellAlpha"].as_f64(), Some(0.82));
    assert_eq!(data["translucency"]["sheetAlpha"].as_f64(), Some(0.96));
    assert_eq!(
        data["translucency"]["compositorBlurPlanned"].as_str(),
        Some("wayfire")
    );
    assert_eq!(data["controls"]["slider"]["height"].as_str(), Some("12px"));
    assert_eq!(data["controls"]["slider"]["radius"].as_str(), Some("9999px"));
    assert_eq!(data["controls"]["slider"]["knobless"].as_bool(), Some(true));
    assert_eq!(data["borders"]["width"].as_str(), Some("0px"));
    for (k, exp) in [
        ("window", "20px"),
        ("sheet", "20px"),
        ("card", "16px"),
        ("row", "12px"),
        ("pill", "9999px"),
    ] {
        assert_eq!(
            data["borders"]["radius"][k].as_str(),
            Some(exp),
            "design-tokens.json radius[{k}] beklenenden farklı"
        );
    }

    let light_hex: Vec<String> = CORE_COLOR_KEYS
        .iter()
        .map(|k| data["themes"]["light"]["colors"][*k]["hex"].as_str().unwrap().to_string())
        .collect();
    let dark_hex: Vec<String> = CORE_COLOR_KEYS
        .iter()
        .map(|k| data["themes"]["dark"]["colors"][*k]["hex"].as_str().unwrap().to_string())
        .collect();
    let ctrl_hex: Vec<String> = ["minimize", "maximize", "close"]
        .iter()
        .map(|k| data["windowDecoration"]["controls"][*k].as_str().unwrap().to_string())
        .collect();
    let mut all_hex = Vec::new();
    all_hex.extend(light_hex.iter().cloned());
    all_hex.extend(dark_hex.iter().cloned());
    all_hex.extend(ctrl_hex.iter().cloned());

    // 1. Rust boru-ui-rs (source + runtime API)
    let tokens_rs = read_text(&apps_dir().join("boru-ui-rs").join("src").join("tokens.rs"));
    let css_rs = read_text(&apps_dir().join("boru-ui-rs").join("src").join("css.rs"));
    let combined_rs = format!("{tokens_rs}\n{css_rs}");
    assert_hexes("boru-ui-rs", &combined_rs, &all_hex);
    assert_tokens(
        "boru-ui-rs",
        &combined_rs,
        &[
            "0.82",
            "0.96",
            "IBM Plex Sans",
            "JetBrains Mono",
            "20px",
            "16px",
            "12px",
            "9999px",
            "min-height: 12px",
            "border: none",
        ],
    );
    assert_eq!(boru_ui_rs::Palette::light().muted, "#575E63");
    assert_eq!(boru_ui_rs::Palette::dark().danger, "#E6938C");

    // 2. System CSS (boru-theme.css + boru-gtk3.css)
    let theme_css = read_text(&theme_dir().join("boru-theme.css"));
    let gtk3_css = read_text(&theme_dir().join("boru-gtk3.css"));
    assert_hexes("boru-theme.css", &theme_css, &all_hex);
    assert_tokens(
        "boru-theme.css",
        &theme_css,
        &["IBM Plex Sans", "JetBrains Mono", "0.82", "0.96", "20px", "16px", "12px", "9999px"],
    );
    let mut gtk3_hex = vec![
        "#F2E6D8".to_string(),
        "#2B3033".to_string(),
        "#E8DAC9".to_string(),
        "#31373B".to_string(),
    ];
    gtk3_hex.extend(ctrl_hex.iter().cloned());
    assert_hexes("boru-gtk3.css", &gtk3_css, &gtk3_hex);
    assert_tokens("boru-gtk3.css", &gtk3_css, &["0.82", "0.96", "20px", "12px", "9999px"]);

    // 3. Gecko CSS (userChrome.css + boru-palette.css)
    let gecko_css = read_text(&gecko_dir().join("chrome").join("userChrome.css"));
    let palette_css = read_text(&gecko_dir().join("chrome").join("boru-palette.css"));
    let combined_gecko = format!("{gecko_css}\n{palette_css}");
    let mut gecko_hex = vec![
        "#F2E6D8".to_string(),
        "#2B3033".to_string(),
        "#E8DAC9".to_string(),
        "#31373B".to_string(),
        "#575E63".to_string(),
        "#BDB3A7".to_string(),
        "#E6938C".to_string(),
    ];
    gecko_hex.extend(ctrl_hex.iter().cloned());
    assert_hexes("Gecko CSS", &combined_gecko, &gecko_hex);
    assert_tokens(
        "Gecko CSS",
        &combined_gecko,
        &["0.82", "0.96", "20px", "14px", "IBM Plex Sans"],
    );

    // 4. Quickshell (Theme.qml + FlatSlider.qml + all QML files)
    let theme_qml = read_text(&qs_dir().join("Theme.qml"));
    assert_hexes("Theme.qml", &theme_qml, &all_hex);
    assert_tokens(
        "Theme.qml",
        &theme_qml,
        &[
            "0.82",
            "0.96",
            "radiusWindow: 20",
            "radiusSheet: 20",
            "radiusCard: 16",
            "radiusRow: 12",
            "radiusPill: 9999",
            "sliderHeight: 12",
            "titleBarHeight: 20",
            "ctrlSize: 14",
            "IBM Plex Sans",
            "JetBrains Mono",
        ],
    );

    let slider_qml = read_text(&qs_dir().join("components").join("FlatSlider.qml"));
    assert!(slider_qml.contains("height: 12"), "FlatSlider.qml height: 12 eksik");
    let knob_rx = Regex::new(r"\bid\s*:\s*(handle|knob)\b").unwrap();
    assert!(!knob_rx.is_match(&slider_qml), "FlatSlider.qml topuzsuz olmalıdır");

    let border_rx = Regex::new(r"border\.width\s*:\s*([^\n]+)").unwrap();
    let qml_files = discover_qml_files();
    assert!(qml_files.len() >= 19, "En az 19 Quickshell QML dosyası bekleniyor, bulunan: {}", qml_files.len());
    for qml in &qml_files {
        let qtxt = read_text(qml);
        for cap in border_rx.captures_iter(&qtxt) {
            assert_eq!(
                cap[1].trim(),
                "0",
                "Sıfır dışı border.width bulundu: {} -> {}",
                qml.display(),
                cap[1].trim()
            );
        }
    }

    // 5. Android (ThemePalette.kt + colors.xml + build.gradle.kts + launcher icon)
    let kt_dir = android_dir()
        .join("app")
        .join("src")
        .join("main")
        .join("java")
        .join("com")
        .join("boruos")
        .join("kopru");
    let kt_txt = read_text(&kt_dir.join("ThemePalette.kt"));
    assert_hexes("ThemePalette.kt", &kt_txt, &all_hex);
    assert_tokens(
        "ThemePalette.kt",
        &kt_txt,
        &[
            "makeFloatingSheet",
            "pal.surface, 20",
            "radiusDp: Int = 16",
            "makeKnoblessProgressBar",
            "dp(ctx, 12)",
            "9999",
        ],
    );
    assert!(
        !kt_txt.contains("setStroke("),
        "ThemePalette.kt içinde yasaklı setStroke( çağrısı bulundu"
    );

    let colors_xml = read_text(
        &android_dir()
            .join("app")
            .join("src")
            .join("main")
            .join("res")
            .join("values")
            .join("colors.xml"),
    );
    assert!(colors_xml.contains("#575E63"), "Android colors.xml içinde #575E63 eksik");

    let gradle = read_text(&android_dir().join("app").join("build.gradle.kts"));
    assert_tokens("app/build.gradle.kts", &gradle, &["versionCode = 3", "versionName = \"2.0\""]);

    let fg_xml = read_text(
        &android_dir()
            .join("app")
            .join("src")
            .join("main")
            .join("res")
            .join("drawable")
            .join("ic_launcher_foreground.xml"),
    );
    assert_hexes(
        "ic_launcher_foreground.xml",
        &fg_xml,
        &[
            "#C84B31".to_string(),
            "#5E8B7E".to_string(),
            "#F2E6D8".to_string(),
            "#2B3033".to_string(),
        ],
    );
}

#[test]
fn svg_icons_and_desktop_entries_complete() {
    let idx_theme = airootfs_dir()
        .join("usr")
        .join("share")
        .join("icons")
        .join("BoruOS")
        .join("index.theme");
    assert!(
        idx_theme.is_file() && read_text(&idx_theme).contains("Name=BoruOS"),
        "BoruOS index.theme eksik veya geçersiz"
    );

    for ver in ["gtk-3.0", "gtk-4.0"] {
        let ini = read_text(&etc_dir().join(ver).join("settings.ini"));
        assert!(
            ini.contains("gtk-icon-theme-name=BoruOS"),
            "etc/{ver}/settings.ini içinde gtk-icon-theme-name=BoruOS eksik"
        );
    }

    let hex_rx = Regex::new(r"#[0-9A-Fa-f]{6}\b").unwrap();
    let allowed: BTreeSet<&str> = ALLOWED_SVG_COLORS.iter().copied().collect();

    for svg_name in REQUIRED_26_SVGS {
        let sp = icons_dir().join(svg_name);
        assert!(sp.is_file(), "Eksik BoruOS SVG ikonu: {}", sp.display());
        let txt = read_text(&sp);
        validate_xml_well_formed(&txt)
            .unwrap_or_else(|e| panic!("Bozuk SVG {svg_name}: {e}"));
        assert!(
            txt.contains(r#"viewBox="0 0 128 128""#),
            "{svg_name} `viewBox=\"0 0 128 128\"` içermelidir"
        );
        for m in hex_rx.find_iter(&txt) {
            let upper = m.as_str().to_uppercase();
            assert!(
                allowed.contains(upper.as_str()),
                "{svg_name} içinde izin verilmeyen palet rengi: {upper}"
            );
        }
    }

    let has_validator = Path::new("/usr/bin/desktop-file-validate").is_file();
    let mut issues = Vec::new();
    for df in discover_desktop_files() {
        let fname = df.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let stem = df.file_stem().and_then(|n| n.to_str()).unwrap_or("");
        let (secs, _) = parse_ini_strict(&read_text(&df));
        let Some(sec) = secs.get("Desktop Entry") else {
            issues.push(format!("{fname}: [Desktop Entry] eksik"));
            continue;
        };
        for req in ["Name", "Exec", "Icon", "Categories", "Comment"] {
            if sec.get(req).map(|s| s.trim().is_empty()).unwrap_or(true) {
                issues.push(format!("{fname}: {req} boş/eksik"));
            }
        }
        if let Some(icon) = sec.get("Icon").map(|s| s.trim()) {
            if !icons_dir().join(format!("{icon}.svg")).is_file() {
                issues.push(format!("{fname}: eşleşen SVG ikonu yok ({icon}.svg)"));
            }
        }
        if sec.get("Terminal").map(|s| s.eq_ignore_ascii_case("true")).unwrap_or(false)
            && stem != "boru-terminal"
        {
            issues.push(format!("{fname}: GUI uygulamasında Terminal=true"));
        }
        if has_validator {
            let p_str = df.to_string_lossy();
            let res = run_timed(Path::new("/usr/bin/desktop-file-validate"), &[&p_str], None);
            if !res.success() {
                issues.push(format!("{fname}: desktop-file-validate hatası: {} {}", res.stdout, res.stderr));
            }
        }
    }

    assert!(
        issues.is_empty(),
        ".desktop UX/ikon sorunları:\n  {}",
        issues.join("\n  ")
    );
}

#[test]
fn cli_unknown_args_turkish_json_and_sifre_ergonomics() {
    let mc = TempMulticallDir::new("ux-cli");
    let boru = mc.link_applet("boru", "boru-core");
    let wf_ipc = mc.link_applet("boru-wf-ipc", "boru-core");

    // Unknown args fail cleanly without panic/traceback
    let bad_cases: &[(&Path, &[&str])] = &[
        (&boru, &["olmayan-komut"]),
        (&boru, &["gizli", "gecersiz-eylem"]),
        (&boru, &["gamer", "gecersiz-eylem"]),
        (&boru, &["yayin", "gecersiz-eylem"]),
        (&wf_ipc, &["bilinmeyen-eylem"]),
    ];
    for (prog, args) in bad_cases {
        let res = run_timed(prog, args, None);
        assert!(
            !res.success(),
            "Geçersiz komut {:?} 0 döndürdü",
            args
        );
        assert!(
            !res.stderr.contains("panicked at") && !res.stderr.contains("Traceback"),
            "Geçersiz komut {:?} ham panic/traceback bastı: {}",
            args,
            res.stderr
        );
    }

    // Valid Turkish JSON outputs
    for args in [
        &["checkup", "--json"][..],
        &["doktor", "--json"][..],
        &["gizli", "durum", "--json"][..],
        &["gizli", "ac", "--dry-run", "--json"][..],
        &["gamer", "durum", "--json"][..],
    ] {
        let res = run_timed(&boru, args, None);
        assert!(res.success(), "boru {:?} başarısız: {}", args, res.stderr);
        let parsed: Value = serde_json::from_str(&res.stdout)
            .unwrap_or_else(|e| panic!("boru {:?} geçersiz JSON: {e}", args));
        assert!(parsed.is_object(), "boru {:?} JSON nesnesi dönmeli", args);
    }

    // `boru help` mojibake check
    let help = run_timed(&boru, &["help"], None);
    assert!(help.success());
    for bad in ["Ã¶", "Ã¼", "Ã§", "Ä±", "ÄŸ", "ÅŸ"] {
        assert!(
            !help.stdout.contains(bad),
            "boru help çıktısında mojibake tespit edildi: {bad}"
        );
    }
    assert!(
        help.stdout.contains("Wi-Fi") && help.stdout.contains("KAPATMADAN"),
        "boru help çıktısında Wi-Fi/KAPATMADAN açıklaması eksik"
    );

    // Non-interactive `boru sifre` must not hang
    let sifre = run_timed(&boru, &["sifre"], Some(""));
    assert!(sifre.success(), "boru sifre başarısız: {}", sifre.stderr);
    assert!(
        sifre.elapsed_ms < 2000.0,
        "boru sifre yavaş/takılma eğilimli: {:.1} ms",
        sifre.elapsed_ms
    );
    let low = sifre.stdout.to_lowercase();
    assert!(
        low.contains("kullanım") || low.contains("kullanim") || low.contains("usage"),
        "boru sifre kullanım metni basmadı: {}",
        sifre.stdout
    );
}

#[test]
fn quickshell_slider_borulock_wayfire_and_readme_ux() {
    // FlatSlider >= 20px hit target + wheel support
    let slider = read_text(&qs_dir().join("components").join("FlatSlider.qml"));
    let h_rx = Regex::new(r"implicitHeight\s*:\s*(\d+)").unwrap();
    let h_val: u32 = h_rx
        .captures(&slider)
        .and_then(|c| c[1].parse().ok())
        .unwrap_or(0);
    assert!(h_val >= 20, "FlatSlider.qml tıklama alanı dar: {h_val}px (< 20px)");
    assert!(slider.contains("onWheel"), "FlatSlider.qml fare tekerleği desteğinden yoksun");

    // BoruLock UX essentials
    let lock = read_text(&qs_dir().join("BoruLock.qml"));
    assert!(
        lock.contains("SystemClock") || lock.contains("Date()"),
        "BoruLock.qml canlı saat eksik"
    );
    assert!(lock.contains("currentUser"), "BoruLock.qml aktif kullanıcı adı eksik");
    assert!(lock.contains("cooldownRemaining"), "BoruLock.qml bekleme sayacı eksik");
    assert!(lock.contains("kbLayout"), "BoruLock.qml klavye düzeni göstergesi eksik");
    let caps_rx = Regex::new(r"(?i)caps\s*lock|capslock").unwrap();
    assert!(caps_rx.is_match(&lock), "BoruLock.qml Caps Lock göstergesi eksik");

    // Wayfire blur & tile exclusions
    let (secs, _) = parse_ini_strict(&read_text(&wayfire_dir().join("wayfire.ini")));
    let blur_expr = secs
        .get("blur")
        .and_then(|m| m.get("blur_by_default"))
        .map(String::as_str)
        .unwrap_or("");
    for excluded in ["steam_app_", "wine", "umu-", "mpv", "waydroid"] {
        assert!(
            blur_expr.contains(excluded),
            "wayfire.ini blur muafiyetinde `{excluded}` eksik"
        );
    }
    let tile_expr = secs
        .get("simple-tile")
        .and_then(|m| m.get("tile_by_default"))
        .map(String::as_str)
        .unwrap_or("");
    for popup in ["org.boruos.sozluk", "polkit-gnome-authentication-agent-1"] {
        assert!(
            tile_expr.contains(popup),
            "wayfire.ini simple-tile muafiyetinde `{popup}` eksik"
        );
    }

    // README.md completeness
    let readme = read_text(&repo_root().join("README.md"));
    let required_readme = [
        "boru sifre",
        "boru gizli",
        "boru gamer",
        "boru yayin",
        "boru hardstop",
        "boru doktor",
        "boru checkup",
        "boru kilit",
        "BORU_KEYSTORE_BASE64",
        "BORU_KEYSTORE_PASS",
        "BORU_KEY_ALIAS",
        "BORU_KEY_PASS",
        "boru-audit",
        "cargo test --manifest-path apps/Cargo.toml",
        "#575E63",
        "#E6938C",
        "320",
        "38",
        "12",
    ];
    let missing: Vec<&str> = required_readme
        .iter()
        .copied()
        .filter(|tok| !readme.contains(tok))
        .collect();
    assert!(
        missing.is_empty(),
        "README.md içinde eksik belgelenen öğeler: {missing:?}"
    );
}

#[test]
fn zero_design_anti_patterns_across_all_surfaces() {
    let common_rules: Vec<(&str, Regex)> = vec![
        ("box-shadow", Regex::new(r"(?i)box-shadow").unwrap()),
        ("drop-shadow", Regex::new(r"(?i)drop-shadow").unwrap()),
        ("feDropShadow", Regex::new(r"(?i)feDropShadow").unwrap()),
        ("linear-gradient", Regex::new(r"(?i)linear-gradient").unwrap()),
        ("radial-gradient", Regex::new(r"(?i)radial-gradient").unwrap()),
        ("backdrop-filter", Regex::new(r"(?i)backdrop-filter").unwrap()),
        ("backdrop-blur", Regex::new(r"(?i)backdrop-blur").unwrap()),
        ("chromium", Regex::new(r"(?i)\bchromium\b").unwrap()),
        (
            "banned-font",
            Regex::new(r"\b(Inter|Roboto|Open Sans|Plus Jakarta Sans)\b").unwrap(),
        ),
        (
            "nonzero-solid-border",
            Regex::new(r"(?i)\b[1-9]\d*px\s+solid\b").unwrap(),
        ),
    ];

    let qml_extra_rules: Vec<(&str, Regex)> = vec![
        ("DropShadow", Regex::new(r"\bDropShadow\b").unwrap()),
        ("MultiEffect", Regex::new(r"\bMultiEffect\b").unwrap()),
        ("LinearGradient", Regex::new(r"\bLinearGradient\b").unwrap()),
        ("RadialGradient", Regex::new(r"\bRadialGradient\b").unwrap()),
    ];

    let mut targets = Vec::new();
    targets.extend(discover_rust_sources(false));
    targets.extend(discover_c_sources());
    targets.extend(discover_qml_files());
    targets.extend(discover_kotlin_files());
    targets.extend(discover_desktop_files());
    targets.push(theme_dir().join("boru-theme.css"));
    targets.push(theme_dir().join("boru-gtk3.css"));
    targets.push(gecko_dir().join("chrome").join("userChrome.css"));
    targets.push(gecko_dir().join("chrome").join("boru-palette.css"));
    targets.push(wayfire_dir().join("wayfire.ini"));
    targets.push(wayfire_dir().join("idle.conf"));
    for svg in REQUIRED_26_SVGS {
        targets.push(icons_dir().join(svg));
    }
    for p in walk_files(&pam_dir(), &[]) {
        targets.push(p);
    }
    for x in walk_files(&android_dir().join("app/src/main/res"), &[]) {
        if x.extension().and_then(|e| e.to_str()) == Some("xml") {
            targets.push(x);
        }
    }
    for d in walk_files(&apps_desktop_dir(), &[]) {
        if d.extension().and_then(|e| e.to_str()) == Some("desktop") && !targets.contains(&d) {
            targets.push(d);
        }
    }

    let root = repo_root();
    let mut violations = Vec::new();
    for path in &targets {
        let txt = read_text(path);
        let rel = path.strip_prefix(&root).unwrap_or(path);
        for (label, rx) in &common_rules {
            for m in rx.find_iter(&txt) {
                let line = txt[..m.start()].matches('\n').count() + 1;
                violations.push(format!("{}:{line} [{label}] -> {:?}", rel.display(), m.as_str()));
            }
        }
        if path.extension().and_then(|e| e.to_str()) == Some("qml") {
            for (label, rx) in &qml_extra_rules {
                for m in rx.find_iter(&txt) {
                    let line = txt[..m.start()].matches('\n').count() + 1;
                    violations.push(format!("{}:{line} [{label}] -> {:?}", rel.display(), m.as_str()));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Börü OS v2.0 tasarım anti-kalıp ihlalleri ({} adet):\n  {}",
        violations.len(),
        violations.join("\n  ")
    );
}
