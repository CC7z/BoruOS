//! Göze çarpan sorunlar (Glaring Issues) denetim testleri — Wayfire 0.11 doğrulama,
//! CLI ↔ bash_completion paritesi, boru-lock/boru-idle dosya+flock kontrolü,
//! sıfır v1.0 & Hyprland kalıntısı, TopBar 0px, mimeapps.list, profiledef.sh ölü girdi yok,
//! 38 multicall sembolik bağ & build-iso.yml sırası, kırık symlink yok ve /etc yol bütünlüğü.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use boru_audit::{
    airootfs_dir, all_multicall_mappings, apps_dir, bin_dir, discover_desktop_files,
    discover_packages, etc_dir, iso_dir, parse_ini_strict, qs_dir, read_text, repo_root,
    run_timed, walk_files, wayfire_dir, workflow_file, TempMulticallDir, PURE_BASH_SCRIPTS,
    RUST_BINARIES,
};
use regex::Regex;

#[test]
fn wayfire_ini_no_legacy_options_orphans_or_keybinding_collisions() {
    let wf_txt = read_text(&wayfire_dir().join("wayfire.ini"));
    let (secs, dups) = parse_ini_strict(&wf_txt);
    assert!(dups.is_empty(), "wayfire.ini çift anahtarlar: {dups:?}");

    let blur = secs.get("blur").expect("wayfire.ini [blur] bölümü eksik");
    assert!(
        blur.contains_key("kawase_iterations"),
        "wayfire.ini [blur] kawase_iterations eksik"
    );
    assert!(
        !blur.contains_key("kawase_passes"),
        "wayfire.ini [blur] içinde geçersiz/eski `kawase_passes` anahtarı var"
    );

    let core_plugins: BTreeSet<&str> = secs
        .get("core")
        .and_then(|c| c.get("plugins"))
        .map(|s| s.split_whitespace().collect())
        .unwrap_or_default();
    let builtins: BTreeSet<&str> = ["core", "input", "output", "command", "autostart"]
        .into_iter()
        .collect();
    let orphans: Vec<&String> = secs
        .keys()
        .filter(|s| !builtins.contains(s.as_str()) && !core_plugins.contains(s.as_str()))
        .collect();
    assert!(
        orphans.is_empty(),
        "wayfire.ini [core] plugins listesinde olmayan yetim bölümler: {orphans:?}"
    );

    // Check keybinding collisions
    let bind_key_rx = Regex::new(
        r"^(binding_|repeatable_binding_|with_win_|slot_|key_|toggle$|toggle_all$|toggle_fullscreen$|toggle_maximize$|minimize$|restore$|close_top_view$|activate$)",
    )
    .unwrap();
    let mut bindings: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (sec, kv) in &secs {
        for (k, v) in kv {
            if v.is_empty() || !bind_key_rx.is_match(k) {
                continue;
            }
            let mut toks: Vec<&str> = v.split_whitespace().collect();
            toks.sort_unstable();
            let norm = toks.join(" ");
            bindings
                .entry(norm)
                .or_default()
                .push(format!("[{sec}] {k}={v}"));
        }
    }
    let collisions: Vec<String> = bindings
        .into_iter()
        .filter(|(_, entries)| entries.len() > 1)
        .map(|(k, entries)| format!("{k}: {entries:?}"))
        .collect();
    assert!(
        collisions.is_empty(),
        "Wayfire kısayol çakışmaları:\n  {}",
        collisions.join("\n  ")
    );

    for tok in ["boru-lock", "boru-idle", "boru-hosgeldin --if-first-boot"] {
        assert!(wf_txt.contains(tok), "wayfire.ini içinde `{tok}` bağlantısı eksik");
    }
}

#[test]
fn wayfire_command_and_autostart_binaries_exist() {
    let wf_txt = read_text(&wayfire_dir().join("wayfire.ini"));
    let (secs, _) = parse_ini_strict(&wf_txt);

    let pkgs: BTreeSet<String> = discover_packages().into_iter().collect();
    let mut known_bins: BTreeSet<String> = BTreeSet::new();
    for b in PURE_BASH_SCRIPTS {
        known_bins.insert((*b).to_string());
    }
    for b in RUST_BINARIES {
        known_bins.insert((*b).to_string());
    }
    for (applet, _) in all_multicall_mappings() {
        known_bins.insert(applet.to_string());
    }

    let pkg_provides: BTreeMap<&str, &str> = [
        ("qs", "quickshell"),
        ("quickshell", "quickshell"),
        ("pamixer", "pamixer"),
        ("brightnessctl", "brightnessctl"),
        ("playerctl", "playerctl"),
        ("foot", "foot"),
        ("wl-paste", "wl-clipboard"),
        ("cliphist", "cliphist"),
        ("dbus-update-activation-environment", "dbus"),
        ("systemctl", "base"),
    ]
    .into_iter()
    .collect();

    let mut missing = Vec::new();
    for sec in ["command", "autostart"] {
        let Some(kv) = secs.get(sec) else {
            continue;
        };
        for (k, val) in kv {
            if sec == "command" && !k.starts_with("command_") {
                continue;
            }
            if k == "autostart_wf_shell" {
                continue;
            }
            let exe = val.split_whitespace().next().unwrap_or("");
            if exe.is_empty() {
                continue;
            }
            if let Some(stripped) = exe.strip_prefix('/') {
                if !airootfs_dir().join(stripped).exists() && !exe.contains("polkit-gnome") {
                    missing.push(format!("[{sec}] {k} -> {exe}"));
                }
                continue;
            }
            if known_bins.contains(exe) {
                continue;
            }
            let mapped = pkg_provides.get(exe).copied().unwrap_or(exe);
            if mapped == "dbus" || pkgs.contains(mapped) {
                continue;
            }
            missing.push(format!("[{sec}] {k} -> {exe} (paket={mapped})"));
        }
    }

    assert!(
        missing.is_empty(),
        "wayfire.ini içinde tanımsız komut/autostart ikilileri:\n  {}",
        missing.join("\n  ")
    );
}

#[test]
fn bash_completion_and_boru_core_cli_parity() {
    let comp_txt = read_text(&etc_dir().join("bash_completion.d").join("boru"));
    let cli_rs = read_text(&apps_dir().join("boru-core").join("src").join("cli.rs"));

    let top_rx = Regex::new(r#"top_cmds="([^"]+)""#).unwrap();
    let cap = top_rx
        .captures(&comp_txt)
        .expect("bash_completion.d/boru içinde top_cmds bulunamadı");
    let comp_cmds: Vec<&str> = cap[1].split_whitespace().collect();
    assert!(!comp_cmds.is_empty());

    let mut missing = Vec::new();
    for cmd in &comp_cmds {
        if !cli_rs.contains(&format!("\"{cmd}\"")) {
            missing.push(*cmd);
        }
    }
    assert!(
        missing.is_empty(),
        "bash_completion.d/boru komutları apps/boru-core/src/cli.rs içinde eksik: {missing:?}"
    );

    // Verify `odak durum` parity both statically and dynamically
    let odak_comp_rx = Regex::new(r"(?s)odak\).*?durum").unwrap();
    assert!(
        odak_comp_rx.is_match(&comp_txt),
        "bash_completion.d/boru `odak durum` tamamlaması içermelidir"
    );
    let odak_fn_start = cli_rs
        .find("fn cmd_odak(")
        .expect("cli.rs içinde cmd_odak fonksiyonu eksik");
    assert!(
        cli_rs[odak_fn_start..].contains("\"durum\""),
        "cli.rs cmd_odak `durum` alt komutunu işlemelidir"
    );

    let mc = TempMulticallDir::new("glaring-odak");
    let boru = mc.link_applet("boru", "boru-core");
    let res = run_timed(&boru, &["odak", "durum"], None);
    assert!(
        res.success(),
        "boru odak durum başarısız (kod={:?}): stderr={}",
        res.code,
        res.stderr
    );
}

#[test]
fn boru_lock_and_idle_validate_real_files_and_use_flock() {
    let lock_path = bin_dir().join("boru-lock");
    let idle_path = bin_dir().join("boru-idle");
    let lock_txt = read_text(&lock_path);
    let idle_txt = read_text(&idle_path);

    let check_rx = Regex::new(r"(?s)--check\)(.*?);;").unwrap();
    let lock_check_body = check_rx
        .captures(&lock_txt)
        .map(|c| c[1].to_string())
        .unwrap_or_default();
    assert!(
        lock_check_body.contains("-f") && lock_check_body.contains("BoruLock.qml"),
        "boru-lock --check gerçek BoruLock.qml dosyasını (-f) doğrulamalıdır"
    );
    assert!(
        !lock_txt.contains(r#"pgrep -f "BoruLock.qml""#),
        "boru-lock --status `pgrep -f BoruLock.qml` yerine `flock` kullanmalıdır"
    );
    assert!(
        lock_txt.contains("flock"),
        "boru-lock --status flock durum kontrolü kullanmalıdır"
    );

    let idle_check_body = check_rx
        .captures(&idle_txt)
        .map(|c| c[1].to_string())
        .unwrap_or_default();
    assert!(
        idle_check_body.contains("-f") && idle_check_body.contains("idle.conf"),
        "boru-idle --check gerçek idle.conf dosyasını (-f) doğrulamalıdır"
    );

    let p_lock = run_timed(&lock_path, &["--check"], None);
    assert!(
        p_lock.success(),
        "boru-lock --check başarısız: stdout={} stderr={}",
        p_lock.stdout,
        p_lock.stderr
    );
    let p_idle = run_timed(&idle_path, &["--check"], None);
    assert!(
        p_idle.success(),
        "boru-idle --check başarısız: stdout={} stderr={}",
        p_idle.stdout,
        p_idle.stderr
    );
}

#[test]
fn zero_stale_v1_and_hyprland_references() {
    let root = repo_root();
    let v1_rx = Regex::new(r"\b(BoruOS v1\.0|Börü OS v1\.0|BörüKöprü v1\.0)\b").unwrap();
    let hypr_rx = Regex::new(&format!(
        r"(?i)\b({0}land|{0}ctl|{0}idle|{0}lock|{1}Bridge)\b",
        "hypr", "Hypr"
    ))
    .unwrap();

    let skip_exts = ["png", "apk", "ogg", "pyc", "lock"];
    let mut v1_hits = Vec::new();
    let mut hypr_hits = Vec::new();

    for p in walk_files(
        &root,
        &[".git", "target", "build", ".gradle", "__pycache__", "boru-audit"],
    ) {
        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if skip_exts.contains(&ext) {
                continue;
            }
        }
        let Ok(txt) = fs::read_to_string(&p) else {
            continue;
        };
        let rel = p.strip_prefix(&root).unwrap_or(&p);

        for m in v1_rx.find_iter(&txt) {
            let line = txt[..m.start()].matches('\n').count() + 1;
            v1_hits.push(format!("{}:{line} -> {:?}", rel.display(), m.as_str()));
        }

        if p.file_name().and_then(|n| n.to_str()) == Some("wayfire-migration.md") {
            continue;
        }
        for m in hypr_rx.find_iter(&txt) {
            let line = txt[..m.start()].matches('\n').count() + 1;
            hypr_hits.push(format!("{}:{line} -> {:?}", rel.display(), m.as_str()));
        }
    }

    assert!(
        v1_hits.is_empty(),
        "Eski v1.0 sürüm etiketleri bulundu:\n  {}",
        v1_hits.join("\n  ")
    );
    assert!(
        hypr_hits.is_empty(),
        "Repo genelinde eski Hyprland/hyprlock kalıntıları bulundu:\n  {}",
        hypr_hits.join("\n  ")
    );
}

#[test]
fn topbar_has_zero_1px_border_divider() {
    let topbar = read_text(&qs_dir().join("TopBar.qml"));
    let divider_rx = Regex::new(r"height\s*:\s*1\s*\n\s*color\s*:\s*Theme\.border").unwrap();
    assert!(
        !divider_rx.is_match(&topbar),
        "TopBar.qml alt kenarda 1px Theme.border çizgisi kullanıyor (0px çerçevesiz anayasa ihlali)"
    );
}

#[test]
fn mimeapps_list_valid_and_covers_core_mimes() {
    let raw = read_text(&etc_dir().join("xdg").join("mimeapps.list"));
    let (secs, dups) = parse_ini_strict(&raw);
    assert!(dups.is_empty(), "mimeapps.list çift anahtarlar: {dups:?}");

    let defaults = secs
        .get("Default Applications")
        .expect("mimeapps.list [Default Applications] bölümü eksik");

    let desktop_names: BTreeSet<String> = discover_desktop_files()
        .into_iter()
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
        .collect();

    let broken: Vec<String> = defaults
        .iter()
        .filter(|(_, v)| !desktop_names.contains(*v))
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    assert!(
        broken.is_empty(),
        "mimeapps.list geçersiz .desktop hedefleri: {broken:?}"
    );

    let required_mimes = [
        "inode/directory",
        "text/plain",
        "image/png",
        "image/jpeg",
        "application/zip",
        "application/x-tar",
    ];
    let missing: Vec<&str> = required_mimes
        .iter()
        .copied()
        .filter(|m| !defaults.contains_key(*m))
        .collect();
    assert!(
        missing.is_empty(),
        "mimeapps.list temel MIME eşleşmeleri eksik: {missing:?}"
    );
}

#[test]
fn profiledef_zero_dangling_entries_and_exact_permissions() {
    let prof = read_text(&iso_dir().join("profiledef.sh"));
    let entry_rx = Regex::new(r#"\["/usr/local/bin/([^"]+)"\]="0:0:755""#).unwrap();

    let actual: BTreeSet<String> = entry_rx
        .captures_iter(&prof)
        .map(|c| c[1].to_string())
        .collect();

    let mut expected: BTreeSet<String> = BTreeSet::new();
    for s in PURE_BASH_SCRIPTS {
        expected.insert((*s).to_string());
    }
    for b in RUST_BINARIES {
        expected.insert((*b).to_string());
    }
    expected.insert("ryzenadj".to_string());

    let missing: Vec<&String> = expected.difference(&actual).collect();
    let dangling: Vec<&String> = actual.difference(&expected).collect();

    assert!(
        missing.is_empty(),
        "profiledef.sh içinde eksik 0:0:755 girdileri: {missing:?}"
    );
    assert!(
        dangling.is_empty(),
        "profiledef.sh içinde ölü/fazladan `/usr/local/bin/*` girdileri: {dangling:?}"
    );
    assert!(
        prof.contains(r#"["/opt/microsoft/powershell/7/pwsh"]="0:0:755""#),
        "profiledef.sh içinde pwsh 0:0:755 girdisi eksik"
    );
}

#[test]
fn customize_airootfs_and_ci_create_all_38_multicall_symlinks_in_correct_order() {
    let cust = read_text(&airootfs_dir().join("root").join("customize_airootfs.sh"));
    let wf = read_text(&workflow_file());

    // Zero legacy Python / py_compile remnants in customize_airootfs.sh and build-iso.yml
    for (label, txt) in [("customize_airootfs.sh", &cust), ("build-iso.yml", &wf)] {
        assert!(!txt.contains("py_compile"), "{label} içinde py_compile kalıntısı var");
        assert!(!txt.contains("/usr/lib/boru-os"), "{label} içinde /usr/lib/boru-os kalıntısı var");
        assert!(!txt.contains("python-opencv"), "{label} içinde python-opencv kalıntısı var");
        assert!(!txt.contains("python-gobject"), "{label} içinde python-gobject kalıntısı var");
        assert!(!txt.contains("python-requests"), "{label} içinde python-requests kalıntısı var");
        assert!(!txt.contains("verify-all.py"), "{label} içinde verify-all.py kalıntısı var");
    }

    // Verify all 38 multicall symlinks are present in both customize_airootfs.sh and build-iso.yml
    let mappings = all_multicall_mappings();
    assert_eq!(mappings.len(), 38, "Toplam 38 multicall symlink bekleniyor");
    // Check the target within each loop. Independent substring searches
    // would accept swapping the targets of two complete suites.
    let expected = mappings.into_iter().collect::<BTreeMap<_, _>>();
    let loops = Regex::new(r"for applet in\s+([^;]+);\s*do\s+ln -sf (\S+)\s+").unwrap();
    for (label, source) in [("customize_airootfs.sh", &cust), ("build-iso.yml", &wf)] {
        let mut actual = BTreeMap::new();
        for block in loops.captures_iter(source) {
            let target = block.get(2).unwrap().as_str();
            for applet in block.get(1).unwrap().as_str().split_whitespace() {
                if applet != "\\" {
                    assert!(actual.insert(applet, target).is_none(), "{label}: duplicate {applet}");
                }
            }
        }
        assert_eq!(actual, expected, "{label}: incorrect multicall symlinks");
    }

    // Verify lofi .ogg generation is preserved in customize_airootfs.sh
    for ogg in [
        "01-kum-beji-huzur.ogg",
        "02-gece-yagmuru-doku.ogg",
        "03-derin-odak-analog.ogg",
    ] {
        assert!(
            cust.contains(ogg),
            "customize_airootfs.sh içinde lofi parçası `{ogg}` üretimi/kontrolü eksik"
        );
    }

    // Verify critical order in build-iso.yml: cargo build --release + boru-artcraft symlink BEFORE stage-repo, and clippy+test before mkarchiso
    let build_pos = wf
        .find("cargo build --release")
        .expect("build-iso.yml cargo build --release eksik");
    let stage_pos = wf
        .find("boru-artcraft\" stage-repo")
        .expect("build-iso.yml boru-artcraft stage-repo eksik");
    let clippy_pos = wf
        .find("cargo clippy")
        .expect("build-iso.yml cargo clippy eksik");
    let test_pos = wf
        .find("cargo test")
        .expect("build-iso.yml cargo test eksik");
    let mkarchiso_pos = wf
        .find("mkarchiso -v")
        .expect("build-iso.yml mkarchiso eksik");

    assert!(
        build_pos < stage_pos,
        "KRİTİK SIRA İHLALİ: build-iso.yml'de `cargo build --release` adımının `boru-artcraft stage-repo` öncesinde olması gerekir"
    );
    assert!(
        clippy_pos < mkarchiso_pos && test_pos < mkarchiso_pos,
        "build-iso.yml'de `cargo clippy` ve `cargo test` `mkarchiso` öncesinde çalışmalıdır"
    );
}

#[test]
fn zero_broken_symlinks_and_referenced_etc_paths_exist() {
    let root = repo_root();
    let mut dangling_links = Vec::new();
    let mut stack = vec![iso_dir()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                if !p.exists() {
                    dangling_links.push(p.strip_prefix(&root).unwrap_or(&p).display().to_string());
                }
            } else if meta.file_type().is_dir() {
                stack.push(p);
            }
        }
    }
    assert!(
        dangling_links.is_empty(),
        "iso-profile içinde kırık sembolik bağlar: {dangling_links:?}"
    );

    // Every /etc/boru-os/... and /etc/pam.d/... file referenced in scripts/QML/Wayfire must exist in airootfs
    let ref_rx = Regex::new(r"(/etc/(?:boru-os|pam\.d)/[A-Za-z0-9_./-]+)").unwrap();
    let mut missing_etc: BTreeSet<String> = BTreeSet::new();
    for dir in [bin_dir(), qs_dir(), wayfire_dir()] {
        for p in walk_files(&dir, &[]) {
            let Ok(txt) = fs::read_to_string(&p) else {
                continue;
            };
            let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("?");
            for cap in ref_rx.captures_iter(&txt) {
                let raw_ref = cap[1].trim_end_matches(['.', ',', ';', ':', '\'', '"', ')']);
                if raw_ref.ends_with('/') || raw_ref.contains('*') {
                    continue;
                }
                let rel = raw_ref.trim_start_matches('/');
                if !airootfs_dir().join(rel).exists() {
                    missing_etc.insert(format!("{fname} -> {raw_ref}"));
                }
            }
        }
    }
    assert!(
        missing_etc.is_empty(),
        "iso-profile/airootfs içinde bulunmayan referans edilen `/etc/` yolları:\n  {}",
        missing_etc.into_iter().collect::<Vec<_>>().join("\n  ")
    );

    // Quick sanity check that /etc/boru-os/release mentions BoruOS v2.0
    let rel_file = airootfs_dir().join("etc").join("boru-os").join("release");
    assert!(
        Path::new(&rel_file).is_file() && read_text(&rel_file).contains("BoruOS v2.0"),
        "/etc/boru-os/release dosyası `BoruOS v2.0` içermelidir"
    );
}
