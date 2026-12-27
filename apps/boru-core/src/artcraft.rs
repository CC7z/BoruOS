//! `boru-artcraft` — ArtCraft native Linux creative suite package manager & CI `stage-repo`.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::common::{has_help_flag, home_dir, is_executable_file, run_cmd, run_status, which};
use crate::ffi;

fn artcraft_dir() -> PathBuf {
    env::var("BORU_ARTCRAFT_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/opt/artcraft"))
}

fn appimage_bin_dir() -> PathBuf {
    env::var("BORU_ARTCRAFT_BIN_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/opt/artcraft/bin"))
}

fn applications_dir() -> PathBuf {
    env::var("BORU_ARTCRAFT_APPLICATIONS_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/share/applications"))
}

pub fn load_registry() -> Result<Vec<Value>, String> {
    let reg_path = artcraft_dir().join("registry.json");
    if !reg_path.is_file() {
        return Err(format!(
            "ArtCraft kayıt dosyası bulunamadı: {}",
            reg_path.display()
        ));
    }
    let raw = fs::read_to_string(&reg_path)
        .map_err(|e| format!("registry.json okunamadı: {e}"))?;
    let data: Value =
        serde_json::from_str(&raw).map_err(|e| format!("Geçersiz registry.json: {e}"))?;
    let apps = data
        .get("apps")
        .and_then(Value::as_array)
        .ok_or_else(|| "Geçersiz registry.json yapısı".to_string())?;
    Ok(apps.clone())
}

fn find_app<'a>(apps: &'a [Value], slug: &str) -> Option<&'a Value> {
    apps.iter()
        .find(|a| a.get("slug").and_then(Value::as_str) == Some(slug))
}

fn find_installed_binary(app: &Value) -> (Option<String>, Option<String>) {
    let slug = app.get("slug").and_then(Value::as_str).unwrap_or("");
    let binary = app.get("binary").and_then(Value::as_str).unwrap_or(slug);

    for cand in [
        PathBuf::from("/usr/bin").join(binary),
        PathBuf::from("/usr/local/bin").join(binary),
    ] {
        if is_executable_file(&cand) {
            return (Some(cand.to_string_lossy().into_owned()), Some("pacman".into()));
        }
    }

    let appimg = appimage_bin_dir().join(slug);
    if is_executable_file(&appimg) {
        return (
            Some(appimg.to_string_lossy().into_owned()),
            Some("appimage".into()),
        );
    }

    if let Some(found) = which(binary) {
        let cur_exe = env::current_exe().ok().and_then(|p| fs::canonicalize(p).ok());
        let found_canon = fs::canonicalize(&found).ok();
        if cur_exe.is_none() || cur_exe != found_canon {
            let fs_str = found.to_string_lossy().into_owned();
            let src = if fs_str.contains(&appimage_bin_dir().to_string_lossy().into_owned()) {
                "appimage"
            } else {
                "system"
            };
            return (Some(fs_str), Some(src.into()));
        }
    }
    (None, None)
}

fn find_desktop_file(app: &Value) -> Option<String> {
    let slug = app.get("slug").and_then(Value::as_str).unwrap_or("");
    let desktop_id = app
        .get("desktop_id")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("ai.storyteller.{slug}.desktop"));
    let user_apps = home_dir().join(".local/share/applications");
    let app_dir = applications_dir();
    for cand in [
        app_dir.join(&desktop_id),
        app_dir.join(format!("boru-artcraft-{slug}.desktop")),
        user_apps.join(&desktop_id),
        user_apps.join(format!("boru-artcraft-{slug}.desktop")),
    ] {
        if cand.is_file() {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

fn enrich_apps(apps: &[Value]) -> Vec<Value> {
    apps.iter()
        .map(|app| {
            let (bin_path, source) = find_installed_binary(app);
            let desktop_path = find_desktop_file(app);
            let mut obj = app.as_object().cloned().unwrap_or_default();
            obj.insert("installed".into(), Value::Bool(bin_path.is_some()));
            obj.insert("source".into(), json!(source));
            obj.insert("binary_path".into(), json!(bin_path));
            obj.insert("desktop_path".into(), json!(desktop_path));
            Value::Object(obj)
        })
        .collect()
}

fn validate_https_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err(format!("Yalnızca HTTPS URL desteklenir: {url}"));
    }
    Ok(())
}

fn fetch_latest_release(repo: &str) -> Result<Value, String> {
    let api_url = format!("https://api.github.com/repos/{repo}/releases/latest");
    validate_https_url(&api_url)?;

    if which("curl").is_some() {
        let mut args = vec![
            "-fsSL".to_string(),
            "--max-time".to_string(),
            "20".to_string(),
            "-H".to_string(),
            "Accept: application/vnd.github+json".to_string(),
            "-H".to_string(),
            "User-Agent: boru-artcraft/2.0".to_string(),
        ];
        if let Ok(tok) = env::var("GITHUB_TOKEN").or_else(|_| env::var("GH_TOKEN")) {
            if !tok.trim().is_empty() {
                args.push("-H".to_string());
                args.push(format!("Authorization: Bearer {}", tok.trim()));
            }
        }
        args.push(api_url.clone());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let (rc, out, _) = run_cmd("curl", &refs, None, Duration::from_secs(25));
        if rc == 0 && !out.trim().is_empty() {
            if let Ok(val) = serde_json::from_str::<Value>(&out) {
                return Ok(val);
            }
        }
    }

    if which("gh").is_some() {
        let ep = format!("repos/{repo}/releases/latest");
        let (rc, out, _) = run_cmd("gh", &["api", &ep], None, Duration::from_secs(25));
        if rc == 0 && !out.trim().is_empty() {
            if let Ok(val) = serde_json::from_str::<Value>(&out) {
                return Ok(val);
            }
        }
    }
    Err(format!("GitHub Release alınamadı ({repo})"))
}

pub fn select_release_asset<'a>(
    release: &'a Value,
    prefer: &str,
) -> Option<(&'a Value, &'static str)> {
    let assets = release.get("assets")?.as_array()?;
    let pkg = assets.iter().find(|a| {
        a.get("name")
            .and_then(Value::as_str)
            .map(|n| n.ends_with("linux-x86_64.pkg.tar.zst"))
            .unwrap_or(false)
    });
    let appimage = assets.iter().find(|a| {
        a.get("name")
            .and_then(Value::as_str)
            .map(|n| n.ends_with("linux-x86_64.AppImage"))
            .unwrap_or(false)
    });

    if prefer == "appimage" {
        appimage.map(|a| (a, "appimage")).or_else(|| pkg.map(|a| (a, "pkg")))
    } else {
        pkg.map(|a| (a, "pkg")).or_else(|| appimage.map(|a| (a, "appimage")))
    }
}

fn download_asset(
    url: &str,
    dest: &Path,
    repo: Option<&str>,
    tag: Option<&str>,
    asset_name: Option<&str>,
) -> Result<(), String> {
    validate_https_url(url)?;
    if which("curl").is_some() {
        let mut args = vec![
            "-fsSL".to_string(),
            "--max-time".to_string(),
            "180".to_string(),
            "-H".to_string(),
            "User-Agent: boru-artcraft/2.0".to_string(),
        ];
        if let Ok(tok) = env::var("GITHUB_TOKEN").or_else(|_| env::var("GH_TOKEN")) {
            if !tok.trim().is_empty() {
                args.push("-H".to_string());
                args.push(format!("Authorization: Bearer {}", tok.trim()));
            }
        }
        args.push("-o".to_string());
        args.push(dest.to_string_lossy().into_owned());
        args.push(url.to_string());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let (rc, _, _) = run_cmd("curl", &refs, None, Duration::from_secs(190));
        if rc == 0 && dest.is_file() {
            return Ok(());
        }
    }

    if let (Some(r), Some(t), Some(a)) = (repo, tag, asset_name) {
        if which("gh").is_some() {
            let dest_s = dest.to_string_lossy().into_owned();
            let (rc, _, _) = run_cmd(
                "gh",
                &[
                    "release",
                    "download",
                    t,
                    "-R",
                    r,
                    "--pattern",
                    a,
                    "--output",
                    &dest_s,
                    "--clobber",
                ],
                None,
                Duration::from_secs(190),
            );
            if rc == 0 && dest.is_file() {
                return Ok(());
            }
        }
    }
    Err(format!("Asset indirilemedi ({url})"))
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = fs::File::open(path).map_err(|e| format!("Dosya açılamadı: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("Okuma hatası: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

fn verify_release_sha256(
    release: &Value,
    repo: &str,
    asset_name: &str,
    file_path: &Path,
) -> (bool, String) {
    let actual = match sha256_file(file_path) {
        Ok(h) => h,
        Err(e) => return (false, e),
    };
    let sums_asset = release
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .find(|a| a.get("name").and_then(Value::as_str) == Some("SHA256SUMS.txt"))
        });
    let Some(sums_asset) = sums_asset else {
        return (true, format!("sha256={}... (SHA256SUMS.txt yok)", &actual[..12]));
    };
    let tmp = env::temp_dir().join(format!("boru-sha-{}.txt", std::process::id()));
    let url = sums_asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .unwrap_or("");
    let tag = release.get("tag_name").and_then(Value::as_str);
    if let Err(e) = download_asset(url, &tmp, Some(repo), tag, Some("SHA256SUMS.txt")) {
        let _ = fs::remove_file(&tmp);
        return (
            true,
            format!("sha256={}... (SHA256SUMS kontrol atlandı: {e})", &actual[..12]),
        );
    }
    let content = fs::read_to_string(&tmp).unwrap_or_default();
    let _ = fs::remove_file(&tmp);
    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let fname = Path::new(parts[parts.len() - 1].trim_start_matches('*'))
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if fname == asset_name {
                let expected = parts[0].to_ascii_lowercase();
                if expected != actual {
                    return (
                        false,
                        format!("SHA256 uyuşmuyor! beklenen={expected} gerçek={actual}"),
                    );
                }
                return (true, format!("SHA256 doğrulandı ({}...)", &actual[..12]));
            }
        }
    }
    (
        true,
        format!("sha256={}... (dosya SHA256SUMS listesinde yok)", &actual[..12]),
    )
}

fn read_pkginfo(pkg_path: &Path) -> (Option<String>, Option<String>, Vec<String>) {
    let p_str = pkg_path.to_string_lossy().into_owned();
    let mut out = String::new();
    for (prog, args) in [
        ("tar", vec!["--zstd", "-xOf", &p_str, ".PKGINFO"]),
        ("bsdtar", vec!["-xOf", &p_str, ".PKGINFO"]),
    ] {
        if which(prog).is_some() {
            let (rc, o, _) = run_cmd(prog, &args, None, Duration::from_secs(10));
            if rc == 0 && !o.is_empty() {
                out = o;
                break;
            }
        }
    }
    let mut pkgname = None;
    let mut pkgver = None;
    let mut depends = Vec::new();
    for line in out.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "pkgname" => pkgname = Some(v.trim().to_string()),
                "pkgver" => pkgver = Some(v.trim().to_string()),
                "depend" => depends.push(v.trim().to_string()),
                _ => {}
            }
        }
    }
    (pkgname, pkgver, depends)
}

fn write_appimage_desktop(app: &Value, desktop_dir: &Path, exec_path: &str) -> Result<PathBuf, String> {
    let slug = app.get("slug").and_then(Value::as_str).unwrap_or("app");
    let name = app.get("name").and_then(Value::as_str).unwrap_or(slug);
    let cat = app.get("category").and_then(Value::as_str).unwrap_or("Creative");
    let summary = app.get("summary").and_then(Value::as_str).unwrap_or("");
    let cats = app
        .get("desktop_categories")
        .and_then(Value::as_str)
        .unwrap_or("Graphics;");
    fs::create_dir_all(desktop_dir).map_err(|e| e.to_string())?;
    let target = desktop_dir.join(format!("boru-artcraft-{slug}.desktop"));
    let content = format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={name}\n\
         GenericName=ArtCraft {cat}\nComment={summary}\nExec={exec_path} %F\n\
         TryExec={exec_path}\nTerminal=false\nCategories={cats}\n\
         StartupNotify=true\nStartupWMClass=ai.storyteller.{slug}\n"
    );
    fs::write(&target, content).map_err(|e| e.to_string())?;
    Ok(target)
}

fn run_privileged(program: &str, args: &[String]) -> i32 {
    if ffi::get_euid() != 0 && which("sudo").is_some() {
        let mut full = Vec::with_capacity(args.len() + 1);
        full.push(program.to_string());
        full.extend(args.iter().cloned());
        run_status("sudo", &full)
    } else {
        run_status(program, args)
    }
}

fn install_single_app(app: &Value, prefer: &str, dry_run: bool) -> (bool, String) {
    let slug = app.get("slug").and_then(Value::as_str).unwrap_or("");
    let name = app.get("name").and_then(Value::as_str).unwrap_or(slug);
    let repo = app.get("repo").and_then(Value::as_str).unwrap_or("");

    let release = match fetch_latest_release(repo) {
        Ok(r) => r,
        Err(e) => return (false, e),
    };
    let tag = release
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("latest");
    let Some((asset, kind)) = select_release_asset(&release, prefer) else {
        return (
            false,
            format!("{name} ({repo} {tag}) için Linux x86_64 paketi bulunamadı."),
        );
    };
    let asset_name = asset.get("name").and_then(Value::as_str).unwrap_or("");
    let dl_url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .unwrap_or("");
    let size_mb = asset.get("size").and_then(Value::as_u64).unwrap_or(0) as f64 / (1024.0 * 1024.0);

    if dry_run {
        let target = if kind == "pkg" {
            format!("pacman -U ({asset_name})")
        } else {
            format!("{} ({asset_name})", appimage_bin_dir().join(slug).display())
        };
        return (
            true,
            format!("[DRY-RUN] {name} {tag} -> {kind} | {asset_name} ({size_mb:.1} MB) | Hedef: {target}"),
        );
    }

    let tmp_dir = env::temp_dir().join(format!("boru-artcraft-{slug}-{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp_dir);
    let dl_path = tmp_dir.join(asset_name);
    if let Err(e) = download_asset(dl_url, &dl_path, Some(repo), Some(tag), Some(asset_name)) {
        let _ = fs::remove_dir_all(&tmp_dir);
        return (false, e);
    }
    let (ok_sha, sha_msg) = verify_release_sha256(&release, repo, asset_name, &dl_path);
    if !ok_sha {
        let _ = fs::remove_dir_all(&tmp_dir);
        return (false, format!("{name}: {sha_msg}"));
    }

    let res = if kind == "pkg" {
        if which("pacman").is_none() {
            (
                false,
                "pacman bulunamadı; .pkg.tar.zst yalnızca Arch tabanlı sistemde kurulabilir."
                    .to_string(),
            )
        } else {
            let rc = run_privileged(
                "pacman",
                &["-U".into(), "--noconfirm".into(), dl_path.to_string_lossy().into_owned()],
            );
            if rc != 0 {
                (false, format!("pacman -U başarısız oldu ({asset_name}, kod={rc})."))
            } else {
                (true, format!("{name} {tag} pacman ile kuruldu ({sha_msg})."))
            }
        }
    } else {
        let dest_bin = appimage_bin_dir().join(slug);
        if ffi::get_euid() != 0 && which("sudo").is_some() {
            let _ = run_privileged(
                "mkdir",
                &["-p".into(), appimage_bin_dir().to_string_lossy().into_owned()],
            );
            let rc = run_privileged(
                "install",
                &[
                    "-m".into(),
                    "755".into(),
                    dl_path.to_string_lossy().into_owned(),
                    dest_bin.to_string_lossy().into_owned(),
                ],
            );
            if rc != 0 {
                (false, format!("AppImage kurulamadı ({}).", dest_bin.display()))
            } else {
                if let Ok(tmp_desk) =
                    write_appimage_desktop(app, &tmp_dir, &dest_bin.to_string_lossy())
                {
                    let _ = run_privileged(
                        "mkdir",
                        &["-p".into(), applications_dir().to_string_lossy().into_owned()],
                    );
                    let target_desk = applications_dir()
                        .join(tmp_desk.file_name().unwrap_or_default());
                    let _ = run_privileged(
                        "install",
                        &[
                            "-m".into(),
                            "644".into(),
                            tmp_desk.to_string_lossy().into_owned(),
                            target_desk.to_string_lossy().into_owned(),
                        ],
                    );
                }
                (
                    true,
                    format!(
                        "{name} {tag} AppImage olarak kuruldu -> {} ({sha_msg}).",
                        dest_bin.display()
                    ),
                )
            }
        } else {
            let _ = fs::create_dir_all(appimage_bin_dir());
            if let Err(e) = fs::copy(&dl_path, &dest_bin) {
                (false, format!("Kopyalama hatası: {e}"))
            } else {
                let _ = fs::set_permissions(&dest_bin, fs::Permissions::from_mode(0o755));
                let _ = write_appimage_desktop(app, &applications_dir(), &dest_bin.to_string_lossy());
                (
                    true,
                    format!(
                        "{name} {tag} AppImage olarak kuruldu -> {} ({sha_msg}).",
                        dest_bin.display()
                    ),
                )
            }
        }
    };

    let _ = fs::remove_dir_all(&tmp_dir);
    res
}

fn cmd_stage_repo(
    repo_dir: &Path,
    appimage_dir: &Path,
    desktop_dir: &Path,
    packages_out: &Path,
    apps_csv: Option<&str>,
) -> i32 {
    let mut apps = match load_registry() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("[boru-artcraft] Hata: {e}");
            return 1;
        }
    };
    if let Some(csv) = apps_csv {
        let wanted: BTreeSet<&str> = csv.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        apps.retain(|a| {
            a.get("slug")
                .and_then(Value::as_str)
                .map(|s| wanted.contains(s))
                .unwrap_or(false)
        });
    }

    let _ = fs::create_dir_all(repo_dir);
    let _ = fs::create_dir_all(appimage_dir);
    let _ = fs::create_dir_all(desktop_dir);
    if let Some(parent) = packages_out.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let mut pkgnames: Vec<String> = Vec::new();
    let mut failures = 0usize;

    for app in &apps {
        let slug = app.get("slug").and_then(Value::as_str).unwrap_or("");
        let name = app.get("name").and_then(Value::as_str).unwrap_or(slug);
        let repo = app.get("repo").and_then(Value::as_str).unwrap_or("");
        let release = match fetch_latest_release(repo) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[boru-artcraft] Hata ({slug}): {e}");
                failures += 1;
                continue;
            }
        };
        let tag = release.get("tag_name").and_then(Value::as_str).unwrap_or("latest");
        let Some((asset, kind)) = select_release_asset(&release, "pkg") else {
            eprintln!("[boru-artcraft] Uyarı ({slug} {tag}): Linux x86_64 paketi bulunamadı.");
            failures += 1;
            continue;
        };
        let asset_name = asset.get("name").and_then(Value::as_str).unwrap_or("");
        let dl_url = asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .unwrap_or("");
        let size_mb =
            asset.get("size").and_then(Value::as_u64).unwrap_or(0) as f64 / (1024.0 * 1024.0);

        if kind == "pkg" {
            let dest = repo_dir.join(asset_name);
            if let Err(e) = download_asset(dl_url, &dest, Some(repo), Some(tag), Some(asset_name)) {
                eprintln!("[boru-artcraft] Hata ({slug}): {e}");
                failures += 1;
                continue;
            }
            let (ok_sha, sha_msg) = verify_release_sha256(&release, repo, asset_name, &dest);
            if !ok_sha {
                eprintln!("[boru-artcraft] Hata ({slug}): {sha_msg}");
                failures += 1;
                continue;
            }
            let (pn, _, deps) = read_pkginfo(&dest);
            let pkgname = pn.unwrap_or_else(|| slug.to_string());
            let deps_preview = if deps.is_empty() {
                "none".to_string()
            } else {
                deps.join(", ")
            };
            println!(
                "[boru-artcraft] [PKG] {name} {tag} -> {asset_name} ({size_mb:.1} MB) | {sha_msg} | pkgname={pkgname} | deps={deps_preview}"
            );
            pkgnames.push(pkgname);
        } else {
            let dest_bin = appimage_dir.join(slug);
            if let Err(e) =
                download_asset(dl_url, &dest_bin, Some(repo), Some(tag), Some(asset_name))
            {
                eprintln!("[boru-artcraft] Hata ({slug}): {e}");
                failures += 1;
                continue;
            }
            let (ok_sha, sha_msg) = verify_release_sha256(&release, repo, asset_name, &dest_bin);
            if !ok_sha {
                eprintln!("[boru-artcraft] Hata ({slug}): {sha_msg}");
                failures += 1;
                continue;
            }
            let _ = fs::set_permissions(&dest_bin, fs::Permissions::from_mode(0o755));
            let _ = write_appimage_desktop(app, desktop_dir, &format!("/opt/artcraft/bin/{slug}"));
            println!(
                "[boru-artcraft] [APPIMAGE] {name} {tag} -> {} ({size_mb:.1} MB) | {sha_msg}",
                dest_bin.display()
            );
        }
    }

    let out_txt = if pkgnames.is_empty() {
        String::new()
    } else {
        format!("{}\n", pkgnames.join("\n"))
    };
    if let Err(e) = fs::write(packages_out, out_txt) {
        eprintln!("[boru-artcraft] packages_out yazılamadı: {e}");
        return 1;
    }
    println!(
        "[boru-artcraft] Stage özeti: {} .pkg.tar.zst paketi hazırlandı -> {}",
        pkgnames.len(),
        packages_out.display()
    );
    if failures == 0 { 0 } else { 1 }
}

pub fn run_self_check() -> i32 {
    let mock_rel = json!({
        "tag_name": "v2.0.0",
        "assets": [
            {"name": "photocraft-linux-x86_64.pkg.tar.zst", "browser_download_url": "https://example.invalid/a"},
            {"name": "photocraft-linux-x86_64.AppImage", "browser_download_url": "https://example.invalid/b"}
        ]
    });
    if select_release_asset(&mock_rel, "pkg").map(|(_, k)| k) != Some("pkg")
        || select_release_asset(&mock_rel, "appimage").map(|(_, k)| k) != Some("appimage")
    {
        return 1;
    }
    if validate_https_url("http://insecure.example").is_ok() {
        return 1;
    }
    println!("[boru-artcraft] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-artcraft <komut> [seçenekler]

Börü OS ArtCraft Yerel Linux Uygulama Kurucu ve Yöneticisi (17 Rust Aracı)

Komutlar:
  list [--json]
  status [--json]
  install [slug] [--all] [--prefer pkg|appimage] [--dry-run]
  stage-repo --repo-dir D --appimage-dir D --desktop-dir D --packages-out F [--apps CSV]
  launch <slug> [args...]
  remove <slug>

Seçenekler:
  --check      Asset seçici ve HTTPS doğrulama öz-denetimi
  -h, --help   Bu yardım metnini göster"
    );
}

fn flag_val<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    for i in 0..args.len() {
        if args[i] == key {
            return args.get(i + 1).map(String::as_str);
        }
        if let Some(v) = args[i].strip_prefix(&prefix) {
            return Some(v);
        }
    }
    None
}

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || has_help_flag(args) {
        print_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_self_check();
    }

    let rest = &args[1..];
    let as_json = rest.iter().any(|a| a == "--json");

    match args[0].as_str() {
        "list" => match load_registry() {
            Ok(apps) => {
                let enriched = enrich_apps(&apps);
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&enriched).unwrap_or_else(|_| "[]".into())
                    );
                } else {
                    for a in &enriched {
                        let st = if a["installed"].as_bool().unwrap_or(false) {
                            format!(
                                "kurulu ({}: {})",
                                a["source"].as_str().unwrap_or("?"),
                                a["binary_path"].as_str().unwrap_or("")
                            )
                        } else {
                            "kurulu değil".to_string()
                        };
                        println!(
                            "{:<16} | {:<15} | {:<20} | {st}",
                            a["slug"].as_str().unwrap_or(""),
                            a["name"].as_str().unwrap_or(""),
                            a["category"].as_str().unwrap_or("")
                        );
                    }
                }
                0
            }
            Err(e) => {
                eprintln!("[boru-artcraft] Hata: {e}");
                1
            }
        },
        "status" => match load_registry() {
            Ok(apps) => {
                let enriched = enrich_apps(&apps);
                let pacman_cnt = enriched
                    .iter()
                    .filter(|a| a["source"].as_str() == Some("pacman"))
                    .count();
                let appimage_cnt = enriched
                    .iter()
                    .filter(|a| a["source"].as_str() == Some("appimage"))
                    .count();
                let installed_cnt = enriched
                    .iter()
                    .filter(|a| a["installed"].as_bool().unwrap_or(false))
                    .count();
                let summary_apps: Vec<Value> = enriched
                    .iter()
                    .map(|a| {
                        json!({
                            "slug": a["slug"],
                            "installed": a["installed"],
                            "source": a["source"],
                            "binary_path": a["binary_path"],
                            "desktop_path": a["desktop_path"],
                        })
                    })
                    .collect();
                let payload = json!({
                    "total_apps": enriched.len(),
                    "installed_count": installed_cnt,
                    "pacman_count": pacman_cnt,
                    "appimage_count": appimage_cnt,
                    "missing_count": enriched.len().saturating_sub(installed_cnt),
                    "apps": summary_apps,
                });
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".into())
                    );
                } else {
                    println!("Toplam ArtCraft Aracı : {}", enriched.len());
                    println!(
                        "Kurulu Yerel Araç     : {installed_cnt} (pacman: {pacman_cnt}, AppImage: {appimage_cnt})"
                    );
                    println!(
                        "Kurulu Olmayan        : {}",
                        enriched.len().saturating_sub(installed_cnt)
                    );
                }
                0
            }
            Err(e) => {
                eprintln!("[boru-artcraft] Hata: {e}");
                1
            }
        },
        "install" => {
            let apps = match load_registry() {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("[boru-artcraft] Hata: {e}");
                    return 1;
                }
            };
            let install_all = rest.iter().any(|a| a == "--all");
            let dry_run = rest.iter().any(|a| a == "--dry-run");
            let prefer = flag_val(rest, "--prefer").unwrap_or("pkg");
            let mut target: Option<&str> = None;
            let mut i = 0;
            while i < rest.len() {
                if rest[i] == "--prefer" {
                    i += 2;
                    continue;
                }
                if !rest[i].starts_with('-') && target.is_none() {
                    target = Some(rest[i].as_str());
                }
                i += 1;
            }
            let targets: Vec<Value> = if install_all {
                apps
            } else if let Some(slug) = target {
                match find_app(&apps, slug) {
                    Some(a) => vec![a.clone()],
                    None => {
                        eprintln!("[boru-artcraft] Hata: Bilinmeyen araç '{slug}'.");
                        return 2;
                    }
                }
            } else {
                eprintln!("[boru-artcraft] Hata: Araç slug'ı veya --all belirtilmelidir.");
                return 2;
            };
            let mut failures = 0;
            for app in &targets {
                let (ok, msg) = install_single_app(app, prefer, dry_run);
                if ok {
                    println!("[boru-artcraft] {msg}");
                } else {
                    eprintln!("[boru-artcraft] {msg}");
                    failures += 1;
                }
            }
            if failures == 0 { 0 } else { 1 }
        }
        "stage-repo" => {
            let Some(repo_dir) = flag_val(rest, "--repo-dir") else {
                eprintln!("[boru-artcraft] --repo-dir gerekli");
                return 2;
            };
            let Some(appimage_dir) = flag_val(rest, "--appimage-dir") else {
                eprintln!("[boru-artcraft] --appimage-dir gerekli");
                return 2;
            };
            let Some(desktop_dir) = flag_val(rest, "--desktop-dir") else {
                eprintln!("[boru-artcraft] --desktop-dir gerekli");
                return 2;
            };
            let Some(packages_out) = flag_val(rest, "--packages-out") else {
                eprintln!("[boru-artcraft] --packages-out gerekli");
                return 2;
            };
            cmd_stage_repo(
                Path::new(repo_dir),
                Path::new(appimage_dir),
                Path::new(desktop_dir),
                Path::new(packages_out),
                flag_val(rest, "--apps"),
            )
        }
        "launch" => {
            let Some(slug) = rest.first() else {
                eprintln!("[boru-artcraft] Hata: Araç slug'ı belirtilmedi.");
                return 2;
            };
            let apps = match load_registry() {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("[boru-artcraft] Hata: {e}");
                    return 1;
                }
            };
            let Some(app) = find_app(&apps, slug) else {
                eprintln!("[boru-artcraft] Hata: Bilinmeyen araç '{slug}'.");
                return 2;
            };
            let (Some(bin_path), _) = find_installed_binary(app) else {
                eprintln!(
                    "[boru-artcraft] Hata: {} kurulu değil. Kurmak için: boru-artcraft install {slug}",
                    app.get("name").and_then(Value::as_str).unwrap_or(slug)
                );
                return 1;
            };
            let err = Command::new(&bin_path).args(&rest[1..]).exec();
            eprintln!("[boru-artcraft] Başlatma hatası ({bin_path}): {err}");
            1
        }
        "remove" => {
            let Some(slug) = rest.first() else {
                eprintln!("[boru-artcraft] Hata: Araç slug'ı belirtilmedi.");
                return 2;
            };
            let apps = match load_registry() {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("[boru-artcraft] Hata: {e}");
                    return 1;
                }
            };
            let Some(app) = find_app(&apps, slug) else {
                eprintln!("[boru-artcraft] Hata: Bilinmeyen araç '{slug}'.");
                return 2;
            };
            let name = app.get("name").and_then(Value::as_str).unwrap_or(slug);
            let mut removed = false;
            if which("pacman").is_some() {
                let (rc_q, _, _) = run_cmd("pacman", &["-Qq", slug], None, Duration::from_secs(5));
                if rc_q == 0 {
                    let rc = run_privileged("pacman", &["-Rns".into(), "--noconfirm".into(), slug.clone()]);
                    if rc != 0 {
                        return rc;
                    }
                    println!("[boru-artcraft] {name} pacman paketinden kaldırıldı.");
                    removed = true;
                }
            }
            for f in [
                appimage_bin_dir().join(slug),
                applications_dir().join(format!("boru-artcraft-{slug}.desktop")),
            ] {
                if f.exists() {
                    if ffi::get_euid() != 0 && which("sudo").is_some() {
                        let _ = run_privileged("rm", &["-f".into(), f.to_string_lossy().into_owned()]);
                    } else {
                        let _ = fs::remove_file(&f);
                    }
                    removed = true;
                }
            }
            if !removed {
                println!("[boru-artcraft] {name} zaten kurulu değil.");
            } else {
                println!("[boru-artcraft] {name} kaldırıldı.");
            }
            0
        }
        other => {
            eprintln!("[boru-artcraft] Bilinmeyen komut: '{other}'. Yardım için: boru-artcraft --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artcraft_asset_selection_sha256_and_desktop() {
        assert_eq!(run_self_check(), 0);
        let tmp = env::temp_dir().join(format!("boru-art-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let f = tmp.join("sample.bin");
        fs::write(&f, b"boru-os").unwrap();
        let h = sha256_file(&f).unwrap();
        assert_eq!(h.len(), 64);

        let app = json!({
            "slug": "photocraft",
            "name": "PhotoCraft",
            "category": "Gorsel",
            "summary": "Rust editor",
            "desktop_categories": "Graphics;"
        });
        let desk = write_appimage_desktop(&app, &tmp, "/opt/artcraft/bin/photocraft").unwrap();
        let content = fs::read_to_string(&desk).unwrap();
        assert!(content.contains("Name=PhotoCraft"));
        assert!(content.contains("Terminal=false"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
