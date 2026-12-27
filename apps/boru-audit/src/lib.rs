//! Shared repository discovery, WCAG contrast, QML brace/comment parser,
//! JSON duplicate-key validator, XML well-formedness checker, multicall temp
//! symlink helper, and timing utilities for BoruOS v2.0 `boru-audit`.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use regex::Regex;
use serde_json::Value;

pub const RUST_CRATES: &[&str] = &[
    "boru-ui-rs",
    "boru-files",
    "boru-kurtgozu",
    "boru-pad",
    "boru-hesap",
    "boru-terminal",
    "boru-archive",
    "boru-kesit",
    "boru-ayar",
    "boru-core",
    "boru-kopru-suite",
    "boru-store-suite",
    "boru-desktop",
    "boru-audit",
];

pub const RUST_BINARIES: &[&str] = &[
    "boru-files",
    "boru-kurtgozu",
    "boru-pad",
    "boru-hesap",
    "boru-terminal",
    "boru-archive",
    "boru-kesit",
    "boru-ayar",
    "boru-core",
    "boru-desktop",
    "boru-store-suite",
    "boru-kopru-suite",
];

pub const PURE_BASH_SCRIPTS: &[&str] = &[
    "boru-build-ryzenadj",
    "boru-compat-init",
    "boru-dontpress",
    "boru-idle",
    "boru-lock",
    "boru-ota",
    "boru-session",
    "boru-shot",
    "boru-stage-pwsh",
    "boru-theme",
];

pub const MULTICALL_CORE: &[&str] = &[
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

pub const MULTICALL_DESKTOP: &[&str] = &[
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

pub const MULTICALL_STORE: &[&str] = &["boru-store", "boru-apps"];

pub const MULTICALL_KOPRU: &[&str] = &["boru-koprud", "boru-kopru", "boru-kopru-overlay"];

pub const REQUIRED_26_SVGS: &[&str] = &[
    "boru-kurtgozu.svg",
    "boru-nabiz.svg",
    "boru-kesit.svg",
    "boru-archive.svg",
    "boru-case.svg",
    "boru-game.svg",
    "boru-sounds.svg",
    "boru-serv.svg",
    "boru-kopru.svg",
    "boru-files.svg",
    "boru-pad.svg",
    "boru-hesap.svg",
    "boru-terminal.svg",
    "boru-ayar.svg",
    "boru-kisa.svg",
    "boru-golge.svg",
    "boru-yedek.svg",
    "boru-sozluk.svg",
    "boru-qr.svg",
    "boru-store.svg",
    "boru-apps.svg",
    "boru-kalem.svg",
    "boru-web.svg",
    "boru-os.svg",
    "boru-kur.svg",
    "boru-hosgeldin.svg",
];

pub const ALLOWED_SVG_COLORS: &[&str] = &[
    "#2B3033", "#383E42", "#31373B", "#F2E6D8", "#FAF4EC", "#E8DAC9", "#C84B31", "#D49B35",
    "#5E8B7E",
];

pub fn all_multicall_mappings() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::with_capacity(38);
    for a in MULTICALL_CORE {
        out.push((*a, "boru-core"));
    }
    for a in MULTICALL_DESKTOP {
        out.push((*a, "boru-desktop"));
    }
    for a in MULTICALL_STORE {
        out.push((*a, "boru-store-suite"));
    }
    for a in MULTICALL_KOPRU {
        out.push((*a, "boru-kopru-suite"));
    }
    out
}

pub fn repo_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("apps/boru-audit must sit two levels below repo root")
        .to_path_buf()
}

pub fn iso_dir() -> PathBuf {
    repo_root().join("iso-profile")
}

pub fn airootfs_dir() -> PathBuf {
    iso_dir().join("airootfs")
}

pub fn etc_dir() -> PathBuf {
    airootfs_dir().join("etc")
}

pub fn boru_etc_dir() -> PathBuf {
    etc_dir().join("boru-os")
}

pub fn qs_dir() -> PathBuf {
    boru_etc_dir().join("quickshell")
}

pub fn wayfire_dir() -> PathBuf {
    boru_etc_dir().join("wayfire")
}

pub fn theme_dir() -> PathBuf {
    boru_etc_dir().join("theme")
}

pub fn gecko_dir() -> PathBuf {
    boru_etc_dir().join("gecko-app")
}

pub fn pam_dir() -> PathBuf {
    etc_dir().join("pam.d")
}

pub fn systemd_dir() -> PathBuf {
    etc_dir().join("systemd").join("system")
}

pub fn bin_dir() -> PathBuf {
    airootfs_dir().join("usr").join("local").join("bin")
}

pub fn apps_desktop_dir() -> PathBuf {
    airootfs_dir()
        .join("usr")
        .join("share")
        .join("applications")
}

pub fn icons_dir() -> PathBuf {
    airootfs_dir()
        .join("usr")
        .join("share")
        .join("icons")
        .join("BoruOS")
        .join("scalable")
        .join("apps")
}

pub fn apps_dir() -> PathBuf {
    repo_root().join("apps")
}

pub fn android_dir() -> PathBuf {
    repo_root().join("android").join("boru-kopru-app")
}

pub fn workflow_file() -> PathBuf {
    repo_root()
        .join(".github")
        .join("workflows")
        .join("build-iso.yml")
}

pub fn tokens_file() -> PathBuf {
    theme_dir().join("design-tokens.json")
}

pub fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("Dosya okunamadı {}: {e}", path.display()))
}

pub fn is_executable_file(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(meta) => meta.is_file() && (meta.permissions().mode() & 0o111 != 0),
        Err(_) => false,
    }
}

/// Locate a compiled Rust workspace binary, preferring the freshest build among
/// the active cargo target profile, `apps/target/release`, `apps/target/debug`,
/// and staged `airootfs/usr/local/bin`.
pub fn find_rust_binary(name: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(profile_dir) = exe.parent().and_then(Path::parent) {
            candidates.push(profile_dir.join(name));
        }
    }
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let td = PathBuf::from(target_dir);
        candidates.push(td.join("release").join(name));
        candidates.push(td.join("debug").join(name));
    }
    candidates.push(apps_dir().join("target").join("release").join(name));
    candidates.push(apps_dir().join("target").join("debug").join(name));
    candidates.push(bin_dir().join(name));

    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for cand in candidates {
        if !is_executable_file(&cand) {
            continue;
        }
        let mtime = fs::metadata(&cand)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        match &best {
            Some((prev_t, _)) if mtime <= *prev_t => {}
            _ => best = Some((mtime, cand)),
        }
    }
    best.map(|(_, p)| p)
}

pub fn require_rust_binary(name: &str) -> PathBuf {
    find_rust_binary(name).unwrap_or_else(|| {
        panic!(
            "Derlenmiş Rust ikilisi bulunamadı: `{name}`. Önce `cargo build --manifest-path apps/Cargo.toml` çalıştırın."
        )
    })
}

/// RAII temporary directory holding multicall applet symlinks (`argv[0]` dispatch).
pub struct TempMulticallDir {
    dir: PathBuf,
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

impl TempMulticallDir {
    pub fn new(prefix: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "boru-audit-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("geçici multicall dizini oluşturulamadı");
        Self { dir }
    }

    pub fn link(&self, binary: &Path, applet_name: &str) -> PathBuf {
        let link_path = self.dir.join(applet_name);
        if link_path.exists() || link_path.symlink_metadata().is_ok() {
            let _ = fs::remove_file(&link_path);
        }
        symlink(binary, &link_path).unwrap_or_else(|e| {
            panic!(
                "Multicall sembolik bağı oluşturulamadı ({} -> {}): {e}",
                link_path.display(),
                binary.display()
            )
        });
        link_path
    }

    pub fn link_applet(&self, applet_name: &str, suite_binary: &str) -> PathBuf {
        let bin = require_rust_binary(suite_binary);
        self.link(&bin, applet_name)
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempMulticallDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, Clone)]
pub struct CmdOutcome {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub elapsed_ms: f64,
}

impl CmdOutcome {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

pub fn run_timed(program: &Path, args: &[&str], stdin_text: Option<&str>) -> CmdOutcome {
    run_timed_with_env(program, args, stdin_text, &[])
}

pub fn run_timed_with_env(
    program: &Path,
    args: &[&str],
    stdin_text: Option<&str>,
    envs: &[(&str, &str)],
) -> CmdOutcome {
    let start = Instant::now();
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if stdin_text.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    for (k, v) in envs {
        cmd.env(k, v);
    }

    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("Komut başlatılamadı ({}): {e}", program.display()));

    if let Some(input) = stdin_text {
        if let Some(mut sin) = child.stdin.take() {
            let _ = sin.write_all(input.as_bytes());
        }
    }

    let out = child
        .wait_with_output()
        .unwrap_or_else(|e| panic!("Komut beklenemedi ({}): {e}", program.display()));
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

    CmdOutcome {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        elapsed_ms,
    }
}

pub fn relative_luminance(hex_color: &str) -> f64 {
    let clean = hex_color.trim().trim_start_matches('#');
    assert_eq!(
        clean.len(),
        6,
        "Geçersiz 6 haneli hex renk kodu: {hex_color}"
    );
    let r = u8::from_str_radix(&clean[0..2], 16).expect("geçersiz R hex") as f64 / 255.0;
    let g = u8::from_str_radix(&clean[2..4], 16).expect("geçersiz G hex") as f64 / 255.0;
    let b = u8::from_str_radix(&clean[4..6], 16).expect("geçersiz B hex") as f64 / 255.0;

    let lin = |c: f64| {
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

pub fn contrast_ratio(hex_a: &str, hex_b: &str) -> f64 {
    let la = relative_luminance(hex_a);
    let lb = relative_luminance(hex_b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// String- and comment-aware QML stripper (preserves newlines for accurate line numbers).
pub fn strip_qml_comments_and_strings(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;

    while i < n {
        let ch = chars[i];
        // Line comment
        if ch == '/' && i + 1 < n && chars[i + 1] == '/' {
            i += 2;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // Block comment
        if ch == '/' && i + 1 < n && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < n && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(n);
            continue;
        }
        // Quoted strings ("...", '...', `...`)
        if ch == '"' || ch == '\'' || ch == '`' {
            let quote = ch;
            out.push(quote);
            i += 1;
            while i < n {
                let c = chars[i];
                if c == '\\' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if c == '\n' {
                    out.push('\n');
                }
                if c == quote {
                    out.push(quote);
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Check balanced `{` and `}` in QML source using string- and comment-aware lexing.
pub fn check_qml_braces(src: &str) -> Result<(), String> {
    let stripped = strip_qml_comments_and_strings(src);
    let mut depth: i64 = 0;
    let mut opens = 0usize;
    let mut closes = 0usize;
    for (line_idx, line) in stripped.lines().enumerate() {
        for ch in line.chars() {
            match ch {
                '{' => {
                    opens += 1;
                    depth += 1;
                }
                '}' => {
                    closes += 1;
                    depth -= 1;
                    if depth < 0 {
                        return Err(format!(
                            "satır {}: eşleşmeyen fazladan `}}`",
                            line_idx + 1
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    if depth != 0 {
        return Err(format!(
            "dengesiz süslü parantez: {{={opens}, }}={closes} (kalan derinlik={depth})"
        ));
    }
    Ok(())
}

/// Recursively walk regular files under `root`, skipping directory names in `skip_dirs`.
pub fn walk_files(root: &Path, skip_dirs: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk_recursive(root, skip_dirs, &mut out);
    out.sort();
    out
}

fn walk_recursive(dir: &Path, skip_dirs: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut sorted: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    sorted.sort();
    for path in sorted {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if meta.file_type().is_dir() {
            if skip_dirs.contains(&name) {
                continue;
            }
            walk_recursive(&path, skip_dirs, out);
        } else if meta.file_type().is_file() {
            out.push(path);
        }
    }
}

pub fn discover_bash_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut push_if_file = |p: PathBuf| {
        if p.is_file() && seen.insert(p.clone()) {
            files.push(p);
        }
    };

    if let Ok(entries) = fs::read_dir(bin_dir()) {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.is_file() {
                push_if_file(p);
            }
        }
    }
    push_if_file(iso_dir().join("profiledef.sh"));
    push_if_file(airootfs_dir().join("root").join("customize_airootfs.sh"));
    push_if_file(etc_dir().join("profile.d").join("boru-win-shell.sh"));
    push_if_file(etc_dir().join("bash_completion.d").join("boru"));
    files
}

pub fn discover_qml_files() -> Vec<PathBuf> {
    walk_files(&qs_dir(), &[])
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("qml"))
        .collect()
}

pub fn discover_rust_sources(include_audit: bool) -> Vec<PathBuf> {
    let skip: &[&str] = if include_audit {
        &["target"]
    } else {
        &["target", "boru-audit"]
    };
    walk_files(&apps_dir(), skip)
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("rs"))
        .collect()
}

pub fn discover_c_sources() -> Vec<PathBuf> {
    walk_files(&apps_dir(), &["target"])
        .into_iter()
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("c" | "h")))
        .collect()
}

pub fn discover_kotlin_files() -> Vec<PathBuf> {
    walk_files(&android_dir(), &["build", ".gradle"])
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("kt"))
        .collect()
}

pub fn discover_desktop_files() -> Vec<PathBuf> {
    walk_files(&apps_desktop_dir(), &[])
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("desktop"))
        .collect()
}

pub fn discover_packages() -> Vec<String> {
    let raw = read_text(&iso_dir().join("packages.x86_64"));
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(String::from)
        .collect()
}

/// Parse an INI file into `section -> {key: value}`, also returning any duplicate
/// `(line_number, section, key)` occurrences inside the same section.
pub fn parse_ini_strict(
    content: &str,
) -> (BTreeMap<String, BTreeMap<String, String>>, Vec<String>) {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut duplicates: Vec<String> = Vec::new();
    let mut current = String::new();

    for (idx, raw) in content.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].trim().to_string();
            sections.entry(current.clone()).or_default();
        } else if let Some((k, v)) = line.split_once('=') {
            if current.is_empty() {
                duplicates.push(format!("satır {}: bölüm dışı anahtar `{}`", idx + 1, k.trim()));
                continue;
            }
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            let entry = sections.entry(current.clone()).or_default();
            if entry.contains_key(&key) {
                duplicates.push(format!(
                    "satır {} [{current}] yinelenen anahtar: {key}",
                    idx + 1
                ));
            }
            entry.insert(key, val);
        }
    }
    (sections, duplicates)
}

/// Parse JSON via `serde_json` and additionally verify zero duplicate object keys at any nesting level.
pub fn parse_json_no_duplicate_keys(raw: &str) -> Result<Value, String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|e| format!("Geçersiz JSON sözdizimi: {e}"))?;

    let bytes = raw.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut stack: Vec<Option<HashSet<String>>> = Vec::new(); // Some(keys) for object, None for array
    let mut expect_key_stack: Vec<bool> = Vec::new();

    let skip_ws = |idx: &mut usize| {
        while *idx < n && bytes[*idx].is_ascii_whitespace() {
            *idx += 1;
        }
    };

    while i < n {
        skip_ws(&mut i);
        if i >= n {
            break;
        }
        match bytes[i] {
            b'{' => {
                stack.push(Some(HashSet::new()));
                expect_key_stack.push(true);
                i += 1;
            }
            b'[' => {
                stack.push(None);
                expect_key_stack.push(false);
                i += 1;
            }
            b'}' | b']' => {
                stack.pop();
                expect_key_stack.pop();
                i += 1;
            }
            b',' => {
                if let (Some(Some(_)), Some(expect_key)) = (stack.last(), expect_key_stack.last_mut())
                {
                    *expect_key = true;
                }
                i += 1;
            }
            b':' => {
                if let Some(expect_key) = expect_key_stack.last_mut() {
                    *expect_key = false;
                }
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < n {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                let raw_str = &raw[start..i];
                let decoded: String = serde_json::from_str(raw_str)
                    .map_err(|e| format!("JSON string çözümlenemedi: {e}"))?;
                if matches!(expect_key_stack.last(), Some(true)) {
                    if let Some(Some(keys)) = stack.last_mut() {
                        if !keys.insert(decoded.clone()) {
                            return Err(format!("Yinelenen JSON anahtarı: `{decoded}`"));
                        }
                    }
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    Ok(value)
}

/// Lightweight strict XML well-formedness validator (verifies comments, CDATA,
/// prologs, quoted attributes, and balanced open/close element tags).
pub fn validate_xml_well_formed(raw: &str) -> Result<(), String> {
    let bytes = raw.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut tag_stack: Vec<String> = Vec::new();
    let mut saw_root = false;

    while i < n {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if raw[i..].starts_with("<!--") {
            let Some(end) = raw[i + 4..].find("-->") else {
                return Err("Kapanmamış XML yorumu (`<!--`)".into());
            };
            i += 4 + end + 3;
            continue;
        }
        if raw[i..].starts_with("<![CDATA[") {
            let Some(end) = raw[i + 9..].find("]]>") else {
                return Err("Kapanmamış XML CDATA bloğu".into());
            };
            i += 9 + end + 3;
            continue;
        }
        if raw[i..].starts_with("<?") {
            let Some(end) = raw[i + 2..].find("?>") else {
                return Err("Kapanmamış XML bildirim etiketi (`<?`)".into());
            };
            i += 2 + end + 2;
            continue;
        }
        if raw[i..].starts_with("<!") {
            let Some(end) = raw[i + 2..].find('>') else {
                return Err("Kapanmamış DOCTYPE/XML bildirimi".into());
            };
            i += 2 + end + 1;
            continue;
        }

        // Parse tag end respecting quoted attribute strings
        let mut j = i + 1;
        let mut quote: Option<u8> = None;
        while j < n {
            let b = bytes[j];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                quote = Some(b);
            } else if b == b'>' {
                break;
            }
            j += 1;
        }
        if j >= n || quote.is_some() {
            return Err("Kapanmamış XML etiketi veya öznitelik tırnağı".into());
        }

        let inner = raw[i + 1..j].trim();
        if inner.is_empty() {
            return Err("Boş XML etiketi `<>`".into());
        }
        if let Some(closing) = inner.strip_prefix('/') {
            let close_name = closing.split_whitespace().next().unwrap_or("");
            match tag_stack.pop() {
                Some(open_name) if open_name == close_name => {}
                Some(open_name) => {
                    return Err(format!(
                        "Eşleşmeyen XML kapanış etiketi: `<{open_name}>` yerine `</{close_name}>`"
                    ));
                }
                None => {
                    return Err(format!("Açılmadan kapatılan XML etiketi: `</{close_name}>`"));
                }
            }
        } else {
            let self_closing = inner.ends_with('/');
            let name_part = inner.trim_end_matches('/').trim();
            let tag_name = name_part
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            if tag_name.is_empty() {
                return Err("İsimsiz XML etiketi".into());
            }
            saw_root = true;
            if !self_closing {
                tag_stack.push(tag_name.to_string());
            }
        }
        i = j + 1;
    }

    if !saw_root {
        return Err("XML kök etiketi bulunamadı".into());
    }
    if !tag_stack.is_empty() {
        return Err(format!("Kapanmamış XML etiketleri: {:?}", tag_stack));
    }
    Ok(())
}

/// Build BoruOS v2.0 GTK4 CSS via `boru-ui-rs` for the requested theme mode (`light` / `dark`).
pub fn build_ui_css(mode: &str) -> String {
    boru_ui_rs::build_gtk4_css(mode)
}

/// Return both light (Kum Beji) and dark (RAL 7016) `boru-ui-rs` palettes.
pub fn ui_palette_pair() -> (boru_ui_rs::Palette, boru_ui_rs::Palette) {
    (boru_ui_rs::Palette::light(), boru_ui_rs::Palette::dark())
}

/// Scan `text` for every match of `rx`, returning `(1_based_line, matched_str)` tuples.
pub fn scan_regex_matches<'a>(text: &'a str, rx: &Regex) -> Vec<(usize, &'a str)> {
    rx.find_iter(text)
        .map(|m| {
            let line = text[..m.start()].matches('\n').count() + 1;
            (line, m.as_str())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wcag_contrast_math_matches_known_values() {
        let bw = contrast_ratio("#000000", "#FFFFFF");
        assert!((bw - 21.0).abs() < 0.01);
        let (light, dark) = ui_palette_pair();
        assert!(contrast_ratio(&light.muted, &light.input) >= 4.5);
        assert!(contrast_ratio(&dark.danger, &dark.surface) >= 4.5);
        assert!(!build_ui_css("light").is_empty());
        assert!(!build_ui_css("dark").is_empty());
    }

    #[test]
    fn qml_brace_checker_ignores_braces_in_strings_and_comments() {
        let sample = r#"
            // comment with {{{
            Item {
                property string s: "hello { world"
                /* block comment }}} */
                property string t: 'single }'
            }
        "#;
        assert!(check_qml_braces(sample).is_ok());
        assert!(check_qml_braces("Item { Text { }").is_err());
    }

    #[test]
    fn json_duplicate_key_detector_catches_duplicates() {
        assert!(parse_json_no_duplicate_keys(r#"{"a": 1, "b": {"a": 2}}"#).is_ok());
        assert!(parse_json_no_duplicate_keys(r#"{"a": 1, "a": 2}"#).is_err());
    }

    #[test]
    fn xml_validator_checks_balance() {
        assert!(validate_xml_well_formed(r#"<?xml version="1.0"?><root><a k="1"/></root>"#).is_ok());
        assert!(validate_xml_well_formed(r#"<root><a></b></root>"#).is_err());
        let rx = Regex::new(r"foo").unwrap();
        assert_eq!(scan_regex_matches("a\nfoo\nb", &rx), vec![(2, "foo")]);
    }
}
