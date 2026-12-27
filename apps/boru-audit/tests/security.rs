//! Güvenlik denetim testleri — sızdırılmış gizli anahtar yok, boru-kur sertleştirme &
//! enjeksiyon reddi, boru gizli radyo koruması & nftables drop, PAM fail-closed,
//! BoruLock backoff, boru hardstop, Polkit, tmpfiles/customize 2775 wheel izinleri,
//! Rust sh/bash + unsafe denetimi, Android TLS SHA-256 sabitleme, Gecko gizlilik ve CI güvenliği.

use std::fs;

use boru_audit::{
    airootfs_dir, android_dir, apps_dir, discover_rust_sources, etc_dir, gecko_dir, iso_dir,
    pam_dir, qs_dir, read_text, repo_root, run_timed, walk_files, workflow_file, TempMulticallDir,
};
use regex::Regex;
use serde_json::Value;

#[test]
fn no_hardcoded_secrets_or_private_keys() {
    let p_priv = Regex::new(concat!(
        "-----BEGIN ",
        "(RSA |EC |OPENSSH |DSA )?",
        "PRIVATE KEY-----"
    ))
    .unwrap();
    let p_gh = Regex::new(r"\b(ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b").unwrap();
    let p_aws = Regex::new(r"\bAKIA[0-9A-Z]{16}\b").unwrap();
    let p_gcp = Regex::new(r"\bAIza[0-9A-Za-z\-_]{35}\b").unwrap();

    let patterns: &[(&str, &Regex)] = &[
        ("private-key", &p_priv),
        ("github-token", &p_gh),
        ("aws-key", &p_aws),
        ("google-api-key", &p_gcp),
    ];

    let skip_exts = ["png", "ogg", "apk", "pyc", "svg", "lock"];
    let roots = [
        iso_dir(),
        apps_dir(),
        android_dir(),
        repo_root().join(".github"),
    ];
    let mut hits = Vec::new();
    let root = repo_root();

    for base in &roots {
        for p in walk_files(base, &["target", "build", ".gradle", "boru-audit"]) {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if skip_exts.contains(&ext) {
                    continue;
                }
            }
            let Ok(txt) = fs::read_to_string(&p) else {
                continue;
            };
            for (label, rx) in patterns {
                for m in rx.find_iter(&txt) {
                    let line = txt[..m.start()].matches('\n').count() + 1;
                    let rel = p.strip_prefix(&root).unwrap_or(&p);
                    hits.push(format!("{}:{line} [{label}]", rel.display()));
                }
            }
        }
    }

    assert!(
        hits.is_empty(),
        "Sızdırılmış gizli anahtar/token şüphesi:\n  {}",
        hits.join("\n  ")
    );
}

#[test]
fn boru_kur_hardening_injection_and_empty_password_rejection() {
    let mc = TempMulticallDir::new("sec-kur");
    let kur = mc.link_applet("boru-kur", "boru-desktop");

    let dry = run_timed(
        &kur,
        &["--dry-run", "--mode", "dual-boot", "--user", "kaan", "--json"],
        None,
    );
    assert!(
        dry.success(),
        "boru-kur --dry-run başarısız: stderr={}",
        dry.stderr
    );
    assert!(
        !dry.stdout.contains("boruos123"),
        "boru-kur zayıf varsayılan parola (`boruos123`) içeriyor!"
    );
    assert!(
        !dry.stdout.contains("NOPASSWD"),
        "boru-kur hedef sisteme NOPASSWD sudoers bırakıyor!"
    );
    for required in [
        "%wheel ALL=(ALL:ALL) ALL",
        "<REDACTED_PASSWORD>",
        "wayfire.ini",
        "BoruOS v2.0",
        "\"subvolumes\"",
    ] {
        assert!(
            dry.stdout.contains(required),
            "boru-kur --dry-run çıktısında `{required}` eksik"
        );
    }

    // Hostile username injection must be rejected
    let hostile_user = run_timed(
        &kur,
        &[
            "--dry-run",
            "--mode",
            "dual-boot",
            "--user",
            "kaan;id",
            "--json",
        ],
        None,
    );
    assert!(
        !hostile_user.success(),
        "boru-kur kötü niyetli kullanıcı adını (`kaan;id`) reddetmedi!"
    );

    // Hostile hostname injection must be rejected
    let hostile_host = run_timed(
        &kur,
        &[
            "--dry-run",
            "--mode",
            "dual-boot",
            "--user",
            "kaan",
            "--hostname",
            "pc$(whoami)",
            "--json",
        ],
        None,
    );
    assert!(
        !hostile_host.success(),
        "boru-kur kötü niyetli hostname'i (`pc$(whoami)`) reddetmedi!"
    );

    // Empty --password-stdin on --install must be rejected
    let empty_pw = run_timed(
        &kur,
        &[
            "--install",
            "--mode",
            "dual-boot",
            "--user",
            "kaan",
            "--password-stdin",
        ],
        Some("\n"),
    );
    assert!(
        !empty_pw.success(),
        "boru-kur boş --password-stdin girdisini reddetmedi!"
    );
}

#[test]
fn boru_gizli_keeps_radios_on_and_uses_drop_policy() {
    let cli_rs = read_text(&apps_dir().join("boru-core").join("src").join("cli.rs"));

    let forbidden = [
        Regex::new(r#"(?i)rfkill["']?\s*,\s*["']?block"#).unwrap(),
        Regex::new(r#"(?i)radio["']?\s*,\s*["']?wifi["']?\s*,\s*["']?off"#).unwrap(),
        Regex::new(r#"(?i)bluetoothctl["']?\s*,\s*["']?power["']?\s*,\s*["']?off"#).unwrap(),
    ];
    for rx in &forbidden {
        assert!(
            !rx.is_match(&cli_rs),
            "apps/boru-core/src/cli.rs yasaklı radyo kapatma komutu içeriyor: {}",
            rx.as_str()
        );
    }

    assert!(
        cli_rs.contains("policy drop;"),
        "boru gizli nftables ruleset 'policy drop;' içermiyor"
    );
    assert!(
        cli_rs.contains("cloned-mac-address") && cli_rs.contains("random"),
        "boru gizli rastgele MAC ayarı eksik"
    );
    assert!(
        cli_rs.contains("dhcp-send-hostname") && cli_rs.contains("ip6-privacy"),
        "boru gizli DHCP hostname / IPv6 privacy ayarı eksik"
    );

    let mc = TempMulticallDir::new("sec-gizli");
    let boru = mc.link_applet("boru", "boru-core");
    let out = run_timed(&boru, &["gizli", "ac", "--dry-run", "--json"], None);
    assert!(
        out.success(),
        "boru gizli ac --dry-run --json başarısız: {}",
        out.stderr
    );
    let data: Value = serde_json::from_str(&out.stdout).expect("geçersiz gizli JSON");
    let plan = data.get("plan").expect("plan alanı eksik");
    assert_eq!(plan.get("radios_kept_on").and_then(Value::as_bool), Some(true));
    assert_eq!(
        plan.get("wifi_radio_disabled").and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        plan.get("bt_radio_disabled").and_then(Value::as_bool),
        Some(false)
    );
}

#[test]
fn pam_configs_fail_closed_and_permissions_locked() {
    let legacy_pam = pam_dir().join(concat!("hypr", "lock"));
    assert!(
        !legacy_pam.exists(),
        "Eski /etc/pam.d kilit dosyası kaldırılmış olmalıdır"
    );

    for name in ["boru-lock", "greetd", "sudo", "polkit-1"] {
        let p = pam_dir().join(name);
        assert!(p.is_file(), "Eksik PAM yapılandırması: {}", p.display());
        let txt = read_text(&p);
        assert!(
            !txt.contains("pam_permit.so"),
            "PAM {name} tehlikeli pam_permit.so kullanıyor"
        );
        assert!(
            !txt.contains("nullok"),
            "PAM {name} boş parolaya izin veren nullok içeriyor"
        );
        assert!(
            txt.contains("auth")
                && txt.contains("sufficient")
                && txt.contains("pam_exec.so")
                && txt.contains("/usr/local/bin/boru-face-auth"),
            "PAM {name} geçerli BörüYüz pam_exec girdisi içermiyor"
        );
    }

    for entry in fs::read_dir(pam_dir()).expect("pam.d okunamadı").flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let txt = read_text(&p);
        assert!(!txt.contains("pam_permit.so"), "{}: pam_permit.so yasak", p.display());
        assert!(!txt.contains("nullok"), "{}: nullok yasak", p.display());
    }

    let prof = read_text(&iso_dir().join("profiledef.sh"));
    assert!(prof.contains(r#"["/etc/shadow"]="0:0:400""#));
    assert!(prof.contains(r#"["/etc/sudoers.d/10-boru-wheel"]="0:0:440""#));
    assert!(prof.contains(r#"["/usr/local/bin/boru-core"]="0:0:755""#));
}

#[test]
fn borulock_qml_fail_closed_and_backoff() {
    let lock = read_text(&qs_dir().join("BoruLock.qml"));
    for tok in [
        "WlSessionLock",
        "WlSessionLockSurface",
        "PamContext",
        "\"boru-lock\"",
        "cooldownRemaining",
        "failCount >= 3",
    ] {
        assert!(lock.contains(tok), "BoruLock.qml içinde `{tok}` eksik");
    }

    let unlock_lines: Vec<&str> = lock
        .lines()
        .map(str::trim)
        .filter(|l| l.contains("locked = false") || l.contains("Qt.quit()"))
        .collect();
    assert!(
        unlock_lines.len() <= 3,
        "BoruLock.qml içinde beklenmedik kilit açma/çıkış noktaları: {unlock_lines:?}"
    );
}

#[test]
fn boru_hardstop_rejects_empty_and_wrong_passwords() {
    let mc = TempMulticallDir::new("sec-hardstop");
    let boru = mc.link_applet("boru", "boru-core");

    let p_empty = run_timed(&boru, &["hardstop", "--dry-run"], Some("\n"));
    assert!(
        !p_empty.success(),
        "boru hardstop boş parolayı reddetmedi!"
    );

    let p_arg = run_timed(&boru, &["hardstop", "wrong-secret", "--dry-run"], None);
    assert!(
        !p_arg.success(),
        "boru hardstop yanlış parolayı reddetmedi!"
    );
    let err_low = p_arg.stderr.to_lowercase();
    assert!(
        err_low.contains("geçmiş") || err_low.contains("gecmis") || err_low.contains("uyarı") || err_low.contains("uyari"),
        "boru hardstop CLI parola argümanında geçmiş uyarısı vermedi: stderr={}",
        p_arg.stderr
    );
}

#[test]
fn polkit_tmpfiles_and_customize_permissions_hardened() {
    let pol = read_text(
        &airootfs_dir()
            .join("usr")
            .join("share")
            .join("polkit-1")
            .join("actions")
            .join("org.boruos.netctl.policy"),
    );
    let allow_yes = Regex::new(r"<allow_active>\s*yes\s*</allow_active>").unwrap();
    assert!(
        !allow_yes.is_match(&pol),
        "org.boruos.netctl.policy içinde parolasız `<allow_active>yes</allow_active>` bulundu!"
    );

    let world_writable_rx = Regex::new(r"\b(0?777|1777)\b").unwrap();

    let tmpf = read_text(&etc_dir().join("tmpfiles.d").join("boru-os.conf"));
    let bad_tmpf: Vec<&str> = tmpf
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && world_writable_rx.is_match(l))
        .collect();
    assert!(
        bad_tmpf.is_empty(),
        "tmpfiles.d/boru-os.conf içinde herkese yazılabilir (1777/0777) izin bulundu: {bad_tmpf:?}"
    );
    assert!(
        tmpf.contains("2775 root wheel"),
        "tmpfiles.d/boru-os.conf `2775 root wheel` kullanmalıdır"
    );

    let cust = read_text(&airootfs_dir().join("root").join("customize_airootfs.sh"));
    let bad_cust: Vec<&str> = cust
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && world_writable_rx.is_match(l))
        .collect();
    assert!(
        bad_cust.is_empty(),
        "customize_airootfs.sh içinde herkese yazılabilir (1777/0777) izin bulundu: {bad_cust:?}"
    );
    assert!(
        cust.contains("chgrp wheel") && cust.contains("chmod 2775"),
        "customize_airootfs.sh paylaşılan dizinlerde `chgrp wheel` + `chmod 2775` kullanmalıdır"
    );
}

#[test]
fn rust_sources_zero_shell_command_and_bounded_unsafe() {
    let sh_rx = Regex::new(r#"Command::new\(["'](sh|bash)["']\)"#).unwrap();
    let unsafe_rx = Regex::new(r"\bunsafe\b").unwrap();

    let mut sh_hits = Vec::new();
    let mut unsafe_count = 0usize;
    let apps = apps_dir();

    for rs in discover_rust_sources(true) {
        let txt = read_text(&rs);
        let rel = rs.strip_prefix(&apps).unwrap_or(&rs);
        if !rel.starts_with("boru-audit") {
            unsafe_count += unsafe_rx.find_iter(&txt).count();
        }
        for m in sh_rx.find_iter(&txt) {
            let line = txt[..m.start()].matches('\n').count() + 1;
            sh_hits.push(format!("{}:{line}", rel.display()));
        }
    }

    assert!(
        sh_hits.is_empty(),
        "Rust kaynaklarında doğrudan `Command::new(\"sh\"|\"bash\")` çağrısı bulundu:\n  {}",
        sh_hits.join("\n  ")
    );
    assert!(
        unsafe_count < 80,
        "Rust kod tabanında yüksek unsafe yoğunluğu: {unsafe_count} (hedef < 80)"
    );

    // boru-powerd socket permission must be 0o660 (never 0o666)
    let power_rs = read_text(&apps_dir().join("boru-core").join("src").join("power.rs"));
    assert!(
        !power_rs.contains("0o666"),
        "boru-powerd soketi dünya-yazılabilir 0o666 kullanmamalıdır"
    );
}

#[test]
fn android_manifest_network_security_and_tls_pinning() {
    let manifest = read_text(
        &android_dir()
            .join("app")
            .join("src")
            .join("main")
            .join("AndroidManifest.xml"),
    );
    assert!(
        manifest.contains(r#"android:allowBackup="false""#),
        "AndroidManifest.xml içinde `android:allowBackup=\"false\"` eksik"
    );
    assert!(
        manifest.contains(r#"android:usesCleartextTraffic="false""#),
        "AndroidManifest.xml içinde `android:usesCleartextTraffic=\"false\"` eksik"
    );
    assert!(
        manifest.contains(".ClipboardSyncService"),
        "AndroidManifest.xml içinde .ClipboardSyncService eksik"
    );
    assert!(
        !manifest.contains("hardware.sensor.gyroscope"),
        "AndroidManifest.xml içinde kaldırılmış jiroskop sensör referansı var"
    );

    let nsc = read_text(
        &android_dir()
            .join("app")
            .join("src")
            .join("main")
            .join("res")
            .join("xml")
            .join("network_security_config.xml"),
    );
    assert!(
        nsc.contains(r#"cleartextTrafficPermitted="false""#),
        "network_security_config.xml içinde `cleartextTrafficPermitted=\"false\"` eksik"
    );
    assert!(
        !nsc.contains(r#"cleartextTrafficPermitted="true""#),
        "network_security_config.xml düz metin trafiğe izin veriyor!"
    );

    let kt_dir = android_dir()
        .join("app")
        .join("src")
        .join("main")
        .join("java")
        .join("com")
        .join("boruos")
        .join("kopru");
    assert!(
        !kt_dir.join("GamepadGyroView.kt").exists(),
        "Kaldırılmış GamepadGyroView.kt hâlâ mevcut"
    );
    let client_kt = read_text(&kt_dir.join("KopruClient.kt"));
    assert!(
        client_kt.contains("SHA-256")
            && client_kt.contains("X509TrustManager")
            && client_kt.contains("https://")
            && client_kt.contains("wss://"),
        "KopruClient.kt içinde fail-closed TLS SHA-256 parmak izi sabitleme eksik"
    );
}

#[test]
fn gecko_privacy_policies_enabled() {
    let raw = read_text(&gecko_dir().join("policies.json"));
    let parsed: Value = serde_json::from_str(&raw).expect("policies.json geçersiz JSON");
    let pol = parsed.get("policies").expect("policies anahtarı eksik");
    assert_eq!(pol.get("DisableTelemetry").and_then(Value::as_bool), Some(true));
    assert_eq!(
        pol.get("DisableFirefoxStudies").and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(pol.get("DisablePocket").and_then(Value::as_bool), Some(true));
}

#[test]
fn github_workflow_security_hygiene() {
    let wf = read_text(&workflow_file());
    assert!(
        wf.contains("contents: read"),
        "build-iso.yml en az yetki (`contents: read`) tanımlamalıdır"
    );
    assert!(
        wf.contains("secrets.BORU_KEYSTORE_BASE64"),
        "build-iso.yml içinde BORU_KEYSTORE_BASE64 eksik"
    );

    let mut bad_interp = Vec::new();
    let mut in_run = false;
    for (idx, line) in wf.lines().enumerate() {
        let stripped = line.trim_start();
        if stripped.starts_with("run:") {
            in_run = true;
            if line.contains("${{") {
                bad_interp.push(format!("build-iso.yml:{} {stripped}", idx + 1));
            }
        } else if in_run && (line.starts_with("      -") || line.starts_with("    ")) {
            if !line.starts_with("        ") && !stripped.starts_with('|') {
                in_run = false;
            }
        } else if in_run && line.contains("${{") {
            bad_interp.push(format!("build-iso.yml:{} {stripped}", idx + 1));
        }
    }
    assert!(
        bad_interp.is_empty(),
        "GitHub Actions `run:` içinde doğrudan `${{{{ ... }}}}` kullanımı (script injection riski):\n  {}",
        bad_interp.join("\n  ")
    );
}
