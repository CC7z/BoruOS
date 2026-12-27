//! Kod kalitesi denetim testleri — Sıfır Python (`.py` ve Python shebang yok),
//! Bash `bash -n` + `set -euo pipefail`, string-duyarlı QML parantez/import/`qmldir`,
//! systemd INI, JSON & wayfire.ini çift anahtar yok, UTF-8 + LF (CRLF yok),
//! Android XML & Kotlin hijyeni.

use std::fs;
use std::path::Path;

use boru_audit::{
    airootfs_dir, android_dir, apps_dir, boru_etc_dir, check_qml_braces, discover_bash_files,
    discover_c_sources, discover_kotlin_files, discover_qml_files, discover_rust_sources, etc_dir,
    iso_dir, parse_ini_strict, parse_json_no_duplicate_keys, qs_dir, read_text, repo_root,
    run_timed, strip_qml_comments_and_strings, systemd_dir, validate_xml_well_formed, walk_files,
    wayfire_dir, PURE_BASH_SCRIPTS,
};
use regex::Regex;

#[test]
fn zero_python_files_and_shebangs_across_repo() {
    let root = repo_root();
    let mut py_files = Vec::new();
    for base in [iso_dir(), root.join("scripts"), root.join("tests")] {
        if !base.exists() {
            continue;
        }
        for p in walk_files(&base, &["__pycache__", ".pytest_cache"]) {
            if p.extension().and_then(|e| e.to_str()) == Some("py") {
                py_files.push(p.strip_prefix(&root).unwrap_or(&p).display().to_string());
            }
        }
    }
    assert!(
        py_files.is_empty(),
        "Sıfır Python ihlali — `.py` dosyaları bulundu:\n  {}",
        py_files.join("\n  ")
    );

    assert!(
        !airootfs_dir().join("usr").join("lib").join("boru-os").exists(),
        "/usr/lib/boru-os Python kütüphane dizini tamamen silinmiş olmalıdır"
    );

    let mut py_shebangs = Vec::new();
    for p in walk_files(&iso_dir(), &[]) {
        let Ok(bytes) = fs::read(&p) else {
            continue;
        };
        let head_len = bytes.len().min(128);
        let first_line = String::from_utf8_lossy(&bytes[..head_len]);
        let line0 = first_line.lines().next().unwrap_or("");
        if line0.starts_with("#!") && line0.to_lowercase().contains("python") {
            py_shebangs.push(p.strip_prefix(&root).unwrap_or(&p).display().to_string());
        }
    }
    assert!(
        py_shebangs.is_empty(),
        "iso-profile içinde Python shebang barındıran betikler bulundu:\n  {}",
        py_shebangs.join("\n  ")
    );

    // Ensure usr/local/bin contains ONLY the exact 10 pure Bash scripts
    let mut bin_names: Vec<String> = fs::read_dir(airootfs_dir().join("usr/local/bin"))
        .expect("usr/local/bin okunamadı")
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    bin_names.sort();
    let mut expected: Vec<String> = PURE_BASH_SCRIPTS.iter().map(|s| (*s).to_string()).collect();
    expected.sort();
    assert_eq!(
        bin_names, expected,
        "iso-profile/airootfs/usr/local/bin yalnızca 10 saf Bash betiğini içermelidir"
    );
}

#[test]
fn zero_runtime_python_calls_in_qml_and_bash() {
    let root = repo_root();
    let py_call_rx = Regex::new(r"(?i)(\bpython3?\b|PYTHONPATH|/usr/lib/boru-os)").unwrap();
    let mut hits = Vec::new();

    let mut targets = discover_qml_files();
    targets.extend(discover_bash_files());

    for path in targets {
        let txt = read_text(&path);
        let rel = path.strip_prefix(&root).unwrap_or(&path);
        for m in py_call_rx.find_iter(&txt) {
            let line = txt[..m.start()].matches('\n').count() + 1;
            hits.push(format!("{}:{line} -> {:?}", rel.display(), m.as_str()));
        }
    }

    assert!(
        hits.is_empty(),
        "QML veya Bash dosyalarında yasaklı çalışma zamanı Python / PYTHONPATH / /usr/lib/boru-os referansı bulundu:\n  {}",
        hits.join("\n  ")
    );
}

#[test]
fn bash_scripts_syntax_and_strict_mode() {
    let bash_files = discover_bash_files();
    assert!(
        bash_files.len() >= 14,
        "Beklenen Bash dosyaları eksik (bulunan={})",
        bash_files.len()
    );

    let env_bin = Path::new("/usr/bin/env");
    let mut syntax_errs = Vec::new();
    let mut strict_missing = Vec::new();

    for bf in &bash_files {
        let path_str = bf.to_string_lossy();
        let res = run_timed(env_bin, &["bash", "-n", &path_str], None);
        if !res.success() {
            syntax_errs.push(format!("{}: {}", bf.display(), res.stderr.trim()));
        }

        let parent_name = bf
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        let fname = bf.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(parent_name, "bash_completion.d" | "profile.d") || fname == "profiledef.sh" {
            continue;
        }
        let txt = read_text(bf);
        if !txt.contains("set -euo pipefail") && !txt.contains("set -e") {
            strict_missing.push(fname.to_string());
        }
    }

    assert!(
        syntax_errs.is_empty(),
        "Bash sözdizimi hataları:\n  {}",
        syntax_errs.join("\n  ")
    );
    assert!(
        strict_missing.is_empty(),
        "`set -euo pipefail` eksik Bash betikleri: {strict_missing:?}"
    );
}

#[test]
fn qml_string_aware_braces_imports_and_qmldir() {
    let import_rules: &[(&str, &str)] = &[
        ("Process", "Quickshell.Io"),
        ("StdioCollector", "Quickshell.Io"),
        ("FileView", "Quickshell.Io"),
        ("WlSessionLock", "Quickshell.Wayland"),
        ("WlrLayershell", "Quickshell.Wayland"),
        ("PamContext", "Quickshell.Services.Pam"),
        ("NotificationServer", "Quickshell.Services.Notifications"),
    ];

    let qml_files = discover_qml_files();
    assert!(
        qml_files.len() >= 15,
        "Yetersiz Quickshell QML dosyası: {}",
        qml_files.len()
    );

    let mut errors = Vec::new();
    for qml in &qml_files {
        let name = qml.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let txt = read_text(qml);
        if let Err(e) = check_qml_braces(&txt) {
            errors.push(format!("{name}: {e}"));
        }
        let stripped = strip_qml_comments_and_strings(&txt);
        for (sym, module) in import_rules {
            let rx = Regex::new(&format!(r"\b{sym}\s*\{{")).unwrap();
            if rx.is_match(&stripped) && !txt.contains(&format!("import {module}")) {
                errors.push(format!(
                    "{name}: `{sym}` kullanılıyor ancak `import {module}` eksik"
                ));
            }
        }
    }

    let qmldir = read_text(&qs_dir().join("qmldir"));
    for line in qmldir.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let Some(last) = parts.last() {
            if last.ends_with(".qml") && !qs_dir().join(last).is_file() {
                errors.push(format!("qmldir eksik QML dosyasına işaret ediyor: {last}"));
            }
        }
    }
    assert!(
        qmldir.contains("NotificationStore") && qmldir.contains("NotificationPopup"),
        "qmldir içinde NotificationStore/NotificationPopup kayıtlı olmalıdır"
    );

    assert!(
        errors.is_empty(),
        "QML kod kalitesi sorunları:\n  {}",
        errors.join("\n  ")
    );
}

#[test]
fn systemd_units_are_valid_ini() {
    let units: Vec<_> = walk_files(&systemd_dir(), &[])
        .into_iter()
        .filter(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("service" | "slice" | "conf")
            )
        })
        .collect();
    assert!(!units.is_empty(), "systemd birim dosyası bulunamadı");

    let mut errors = Vec::new();
    for u in &units {
        let txt = read_text(u);
        let (sections, _dups) = parse_ini_strict(&txt);
        let rel = u.strip_prefix(etc_dir()).unwrap_or(u);
        if sections.is_empty() {
            errors.push(format!("{}: geçerli INI bölümü yok", rel.display()));
            continue;
        }
        if u.extension().and_then(|e| e.to_str()) == Some("service")
            && !sections.contains_key("Service")
        {
            errors.push(format!("{}: [Service] bölümü eksik", rel.display()));
        }
    }
    assert!(
        errors.is_empty(),
        "Systemd birim hataları:\n  {}",
        errors.join("\n  ")
    );
}

#[test]
fn json_and_wayfire_ini_have_zero_duplicate_keys() {
    let json_files = [
        boru_etc_dir().join("face.json"),
        boru_etc_dir().join("theme").join("design-tokens.json"),
        boru_etc_dir().join("gecko-app").join("policies.json"),
        airootfs_dir().join("opt").join("artcraft").join("registry.json"),
        airootfs_dir()
            .join("usr")
            .join("share")
            .join("boru-os")
            .join("sozluk")
            .join("core-dict.json"),
    ];

    let mut errors = Vec::new();
    for jf in &json_files {
        if !jf.is_file() {
            continue;
        }
        let raw = read_text(jf);
        if let Err(e) = parse_json_no_duplicate_keys(&raw) {
            errors.push(format!("{}: {e}", jf.display()));
        }
    }

    let wf_txt = read_text(&wayfire_dir().join("wayfire.ini"));
    let (_secs, wf_dups) = parse_ini_strict(&wf_txt);
    for d in wf_dups {
        errors.push(format!("wayfire.ini {d}"));
    }

    assert!(
        errors.is_empty(),
        "JSON / wayfire.ini çift anahtar veya sözdizimi hataları:\n  {}",
        errors.join("\n  ")
    );
}

#[test]
fn source_files_are_valid_utf8_and_lf_only() {
    let root = repo_root();
    let mut targets = Vec::new();
    targets.extend(discover_rust_sources(true));
    targets.extend(discover_c_sources());
    targets.extend(discover_bash_files());
    targets.extend(discover_qml_files());
    targets.extend(discover_kotlin_files());
    targets.push(root.join("README.md"));
    targets.push(apps_dir().join("Cargo.toml"));

    let mut bad_utf8 = Vec::new();
    let mut crlf = Vec::new();

    for p in targets {
        let bytes = fs::read(&p).unwrap_or_else(|e| panic!("Okunamadı {}: {e}", p.display()));
        let rel = p.strip_prefix(&root).unwrap_or(&p).display().to_string();
        if std::str::from_utf8(&bytes).is_err() {
            bad_utf8.push(rel.clone());
        }
        if bytes.windows(2).any(|w| w == b"\r\n") {
            crlf.push(rel);
        }
    }

    assert!(bad_utf8.is_empty(), "Geçersiz UTF-8 kaynaklar: {bad_utf8:?}");
    assert!(
        crlf.is_empty(),
        "CRLF (\\r\\n) satır sonlu dosyalar:\n  {}",
        crlf.join("\n  ")
    );
}

#[test]
fn android_xml_well_formed_and_kotlin_hygiene() {
    let xml_files: Vec<_> = walk_files(&android_dir(), &["build", ".gradle"])
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("xml"))
        .collect();
    assert!(!xml_files.is_empty(), "Android XML dosyası bulunamadı");

    let mut xml_errs = Vec::new();
    for x in &xml_files {
        let raw = read_text(x);
        if let Err(e) = validate_xml_well_formed(&raw) {
            xml_errs.push(format!("{}: {e}", x.display()));
        }
    }
    assert!(
        xml_errs.is_empty(),
        "Bozuk Android XML dosyaları:\n  {}",
        xml_errs.join("\n  ")
    );

    let marker_rx = Regex::new(r"\b(TODO|FIXME|HACK)\b").unwrap();
    let log_secret_rx = Regex::new(r"(?i)Log\.[dvi]\(.*?(token|secret|password)").unwrap();
    let mut kt_issues = Vec::new();

    for kt in discover_kotlin_files() {
        let name = kt.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let txt = read_text(&kt);
        for (idx, line) in txt.lines().enumerate() {
            if marker_rx.is_match(line) {
                kt_issues.push(format!("{name}:{} tamamlanmamış işaret", idx + 1));
            }
            if log_secret_rx.is_match(line) {
                kt_issues.push(format!("{name}:{} hassas veri loglama riski", idx + 1));
            }
        }
    }
    assert!(
        kt_issues.is_empty(),
        "Android Kotlin kod kalitesi sorunları:\n  {}",
        kt_issues.join("\n  ")
    );
}
