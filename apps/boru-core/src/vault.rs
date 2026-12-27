//! `boru-vault` — BörüVaults: bubblewrap (`bwrap`) isolated account & shared Steam vaults.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::common::{
    current_username, has_help_flag, is_valid_safe_name, now_iso, run_status, runtime_dir,
    shell_join, which, write_json_atomic,
};
use crate::ffi;

fn vaults_root() -> PathBuf {
    env::var("BORU_VAULTS_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/boru-vaults"))
}

fn default_share_dir() -> PathBuf {
    env::var("BORU_SHARED_STEAM_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/srv/boru-shared/SteamLibrary"))
}

pub fn validate_name(name: &str) -> Result<String, String> {
    if !is_valid_safe_name(name) {
        return Err(
            "Geçersiz kasa ismi. Yalnızca harf, rakam, '.', '_' ve '-' kullanılabilir (1-48 karakter)."
                .to_string(),
        );
    }
    Ok(name.to_string())
}

fn vault_dir(name: &str) -> Result<PathBuf, String> {
    Ok(vaults_root().join(validate_name(name)?))
}

fn meta_path(name: &str) -> Result<PathBuf, String> {
    Ok(vault_dir(name)?.join("vault.json"))
}

fn load_vault_meta(name: &str) -> Result<Value, String> {
    let mp = meta_path(name)?;
    if !mp.is_file() {
        return Err(format!("Kasa bulunamadı: {name} ({})", mp.display()));
    }
    let raw = fs::read_to_string(&mp).map_err(|e| format!("Kasa okunamadı: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("Kasa JSON hatası: {e}"))
}

pub fn build_bwrap_command(meta: &Value, command: &[String], force_no_net: bool) -> Vec<String> {
    let name = meta.get("name").and_then(Value::as_str).unwrap_or("vault");
    let home_host = meta
        .get("home_dir")
        .and_then(Value::as_str)
        .unwrap_or("/tmp");
    let tmp_host = meta
        .get("tmp_dir")
        .and_then(Value::as_str)
        .unwrap_or("/tmp");
    let share_dir = meta
        .get("share_dir")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(default_share_dir);
    let no_net = meta.get("no_net").and_then(Value::as_bool).unwrap_or(false) || force_no_net;

    let uid = ffi::get_uid();
    let user_name = current_username();
    let container_home = if user_name != "root" {
        format!("/home/{user_name}")
    } else {
        "/home/boru".to_string()
    };
    let rt_host = runtime_dir();
    let rt_container = format!("/run/user/{uid}");

    let mut cmd: Vec<String> = vec![
        "bwrap".into(),
        "--die-with-parent".into(),
        "--unshare-pid".into(),
        "--unshare-uts".into(),
        "--hostname".into(),
        format!("boru-vault-{name}"),
    ];
    if no_net {
        cmd.push("--unshare-net".into());
    }
    if Path::new("/usr").is_dir() {
        cmd.extend(["--ro-bind".into(), "/usr".into(), "/usr".into()]);
    }
    for sys_entry in ["/bin", "/sbin", "/lib", "/lib64"] {
        let p = Path::new(sys_entry);
        if let Ok(target) = fs::read_link(p) {
            cmd.extend([
                "--symlink".into(),
                target.to_string_lossy().into_owned(),
                sys_entry.into(),
            ]);
        } else if p.is_dir() {
            cmd.extend(["--ro-bind".into(), sys_entry.into(), sys_entry.into()]);
        }
    }
    for ro_dir in ["/etc", "/opt"] {
        if Path::new(ro_dir).is_dir() {
            cmd.extend(["--ro-bind".into(), ro_dir.into(), ro_dir.into()]);
        }
    }
    if !no_net && Path::new("/run/systemd/resolve").is_dir() {
        cmd.extend([
            "--ro-bind".into(),
            "/run/systemd/resolve".into(),
            "/run/systemd/resolve".into(),
        ]);
    }
    cmd.extend(["--proc".into(), "/proc".into(), "--dev".into(), "/dev".into()]);
    if Path::new("/sys").is_dir() {
        cmd.extend(["--ro-bind".into(), "/sys".into(), "/sys".into()]);
    }
    if Path::new("/dev/dri").exists() {
        cmd.extend(["--dev-bind".into(), "/dev/dri".into(), "/dev/dri".into()]);
    }
    if let Ok(rd) = fs::read_dir("/dev") {
        let mut nvs: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("nvidia"))
                    .unwrap_or(false)
            })
            .collect();
        nvs.sort();
        for nv in nvs {
            let s = nv.to_string_lossy().into_owned();
            cmd.extend(["--dev-bind".into(), s.clone(), s]);
        }
    }

    cmd.extend(["--bind".into(), tmp_host.into(), "/tmp".into()]);
    cmd.extend(["--dir".into(), "/home".into()]);
    cmd.extend(["--bind".into(), home_host.into(), container_home.clone()]);

    if share_dir.exists() {
        if let Some(parent) = share_dir.parent() {
            let ps = parent.to_string_lossy();
            if ps != "/" && ps != "/tmp" && ps != "/home" {
                cmd.extend(["--dir".into(), ps.into_owned()]);
            }
        }
        let ss = share_dir.to_string_lossy().into_owned();
        cmd.extend(["--bind".into(), ss.clone(), ss]);
    }

    cmd.extend(["--tmpfs".into(), rt_container.clone()]);
    if let Ok(wd) = env::var("WAYLAND_DISPLAY") {
        if !wd.is_empty() {
            let wl_sock = rt_host.join(&wd);
            if wl_sock.exists() {
                cmd.extend([
                    "--ro-bind".into(),
                    wl_sock.to_string_lossy().into_owned(),
                    format!("{rt_container}/{wd}"),
                ]);
            }
        }
    }
    let pw_sock = rt_host.join("pipewire-0");
    if pw_sock.exists() {
        cmd.extend([
            "--ro-bind".into(),
            pw_sock.to_string_lossy().into_owned(),
            format!("{rt_container}/pipewire-0"),
        ]);
    }
    let pulse_sock = rt_host.join("pulse").join("native");
    if pulse_sock.exists() {
        cmd.extend(["--dir".into(), format!("{rt_container}/pulse")]);
        cmd.extend([
            "--ro-bind".into(),
            pulse_sock.to_string_lossy().into_owned(),
            format!("{rt_container}/pulse/native"),
        ]);
    }
    if let Ok(xd) = env::var("DISPLAY") {
        if let Some(rest) = xd.strip_prefix(':') {
            let num = rest.split('.').next().unwrap_or("0");
            let x_sock = PathBuf::from(format!("/tmp/.X11-unix/X{num}"));
            if x_sock.exists() {
                cmd.extend(["--dir".into(), "/tmp/.X11-unix".into()]);
                let xs = x_sock.to_string_lossy().into_owned();
                cmd.extend(["--ro-bind".into(), xs.clone(), xs]);
            }
        }
    }

    cmd.extend([
        "--chdir".into(),
        container_home.clone(),
        "--setenv".into(),
        "HOME".into(),
        container_home.clone(),
        "--setenv".into(),
        "USER".into(),
        user_name,
        "--setenv".into(),
        "XDG_CONFIG_HOME".into(),
        format!("{container_home}/.config"),
        "--setenv".into(),
        "XDG_DATA_HOME".into(),
        format!("{container_home}/.local/share"),
        "--setenv".into(),
        "XDG_STATE_HOME".into(),
        format!("{container_home}/.local/state"),
        "--setenv".into(),
        "XDG_CACHE_HOME".into(),
        format!("{container_home}/.cache"),
        "--setenv".into(),
        "XDG_RUNTIME_DIR".into(),
        rt_container,
        "--setenv".into(),
        "BORU_VAULT_NAME".into(),
        name.to_string(),
        "--setenv".into(),
        "BORU_SHARED_STEAM_DIR".into(),
        share_dir.to_string_lossy().into_owned(),
    ]);
    if let Ok(wd) = env::var("WAYLAND_DISPLAY") {
        if !wd.is_empty() {
            cmd.extend(["--setenv".into(), "WAYLAND_DISPLAY".into(), wd]);
        }
    }
    if let Ok(xd) = env::var("DISPLAY") {
        if !xd.is_empty() {
            cmd.extend(["--setenv".into(), "DISPLAY".into(), xd]);
        }
    }
    cmd.push("--".into());
    cmd.extend(command.iter().cloned());
    cmd
}

fn cmd_create(name: &str, no_net: bool, share_dir: Option<&str>, as_json: bool) -> i32 {
    let vdir = match vault_dir(name) {
        Ok(d) => d,
        Err(e) => {
            if as_json {
                println!("{}", json!({"ok": false, "error": e}));
            } else {
                eprintln!("[boru-vault] Hata: {e}");
            }
            return 2;
        }
    };
    if vdir.exists() {
        let msg = format!("Kasa zaten mevcut: {name}");
        if as_json {
            println!("{}", json!({"ok": false, "error": msg}));
        } else {
            eprintln!("[boru-vault] Hata: {msg}");
        }
        return 1;
    }
    let home_dir = vdir.join("home");
    let tmp_dir = vdir.join("tmp");
    for sub in [
        home_dir.clone(),
        tmp_dir.clone(),
        home_dir.join(".config"),
        home_dir.join(".local/share"),
        home_dir.join(".local/state"),
        home_dir.join(".cache"),
    ] {
        if let Err(e) = fs::create_dir_all(&sub) {
            eprintln!("[boru-vault] Dizin oluşturulamadı ({}): {e}", sub.display());
            return 1;
        }
    }
    let _ = fs::set_permissions(&tmp_dir, fs::Permissions::from_mode(0o700));
    let resolved_share = share_dir
        .map(PathBuf::from)
        .unwrap_or_else(default_share_dir);
    let _ = fs::create_dir_all(&resolved_share);

    let meta = json!({
        "name": name,
        "no_net": no_net,
        "share_dir": resolved_share.to_string_lossy(),
        "home_dir": home_dir.to_string_lossy(),
        "tmp_dir": tmp_dir.to_string_lossy(),
        "created_at": now_iso(),
    });
    if let Err(e) = write_json_atomic(&vdir.join("vault.json"), &meta) {
        eprintln!("[boru-vault] Meta yazılamadı: {e}");
        return 1;
    }

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"ok": true, "vault": meta}))
                .unwrap_or_else(|_| "{}".into())
        );
    } else {
        let net_label = if no_net {
            "Kapalı (--unshare-net)"
        } else {
            "Açık"
        };
        println!("[boru-vault] Kasa oluşturuldu: {name}");
        println!("  İzole HOME : {}", home_dir.display());
        println!("  İzole /tmp : {}", tmp_dir.display());
        println!("  Ortak Oyun : {}", resolved_share.display());
        println!("  Ağ Politik : {net_label}");
    }
    0
}

fn cmd_run(tokens: &[String]) -> i32 {
    let mut name: Option<String> = None;
    let mut no_net = false;
    let mut dry_run = false;
    let mut command: Vec<String> = Vec::new();
    let mut idx = 0;

    while idx < tokens.len() {
        let tok = &tokens[idx];
        if tok == "--" {
            command = tokens[idx + 1..].to_vec();
            break;
        }
        if tok == "-h" || tok == "--help" {
            print_help();
            return 0;
        }
        if tok == "--no-net" {
            no_net = true;
            idx += 1;
            continue;
        }
        if tok == "--dry-run" {
            dry_run = true;
            idx += 1;
            continue;
        }
        if name.is_none() && !tok.starts_with('-') {
            name = Some(tok.clone());
            idx += 1;
            continue;
        }
        if name.is_none() {
            eprintln!("[boru-vault] Hata: Bilinmeyen run parametresi: {tok}");
            return 2;
        }
        command = tokens[idx..].to_vec();
        break;
    }
    let Some(vname) = name else {
        eprintln!("[boru-vault] Hata: Kasa ismi belirtilmedi.");
        return 2;
    };
    if command.is_empty() {
        eprintln!("[boru-vault] Hata: Çalıştırılacak komut belirtilmedi.");
        return 2;
    }
    let meta = match load_vault_meta(&vname) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("[boru-vault] Hata: {e}");
            return 1;
        }
    };
    let bwrap_cmd = build_bwrap_command(&meta, &command, no_net);
    if dry_run {
        println!("{}", shell_join(&bwrap_cmd));
        return 0;
    }
    if which("bwrap").is_none() {
        eprintln!("[boru-vault] Hata: 'bubblewrap' (bwrap) paketi kurulu değil.");
        return 1;
    }
    run_status(&bwrap_cmd[0], &bwrap_cmd[1..])
}

fn cmd_list(as_json: bool) -> i32 {
    let mut vaults = Vec::new();
    let root = vaults_root();
    if let Ok(rd) = fs::read_dir(&root) {
        let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for entry in entries {
            let mp = entry.join("vault.json");
            if mp.is_file() {
                if let Ok(raw) = fs::read_to_string(&mp) {
                    if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                        vaults.push(val);
                    }
                }
            }
        }
    }
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({"vaults": vaults, "count": vaults.len()}))
                .unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    if vaults.is_empty() {
        println!("[boru-vault] Henüz oluşturulmuş kasa yok.");
        return 0;
    }
    for v in &vaults {
        let net = if v.get("no_net").and_then(Value::as_bool).unwrap_or(false) {
            "no-net"
        } else {
            "net"
        };
        println!(
            "{:<20} | {:<7} | {}",
            v.get("name").and_then(Value::as_str).unwrap_or("?"),
            net,
            v.get("home_dir").and_then(Value::as_str).unwrap_or("")
        );
    }
    0
}

fn cmd_inspect(name: &str, as_json: bool) -> i32 {
    match load_vault_meta(name) {
        Ok(meta) => {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({"ok": true, "vault": meta}))
                        .unwrap_or_else(|_| "{}".into())
                );
            } else if let Some(obj) = meta.as_object() {
                for (k, v) in obj {
                    println!("{k:<12}: {v}");
                }
            }
            0
        }
        Err(e) => {
            if as_json {
                println!("{}", json!({"ok": false, "error": e}));
            } else {
                eprintln!("[boru-vault] Hata: {e}");
            }
            1
        }
    }
}

fn cmd_delete(name: &str, as_json: bool) -> i32 {
    let vdir = match vault_dir(name) {
        Ok(d) => d,
        Err(e) => {
            if as_json {
                println!("{}", json!({"ok": false, "error": e}));
            } else {
                eprintln!("[boru-vault] Hata: {e}");
            }
            return 2;
        }
    };
    if !vdir.exists() {
        let msg = format!("Kasa bulunamadı: {name}");
        if as_json {
            println!("{}", json!({"ok": false, "error": msg}));
        } else {
            eprintln!("[boru-vault] Hata: {msg}");
        }
        return 1;
    }
    if let Err(e) = fs::remove_dir_all(&vdir) {
        eprintln!("[boru-vault] Silme hatası: {e}");
        return 1;
    }
    if as_json {
        println!("{}", json!({"ok": true, "deleted": name}));
    } else {
        println!("[boru-vault] Kasa silindi: {name}");
    }
    0
}

pub fn run_self_check() -> i32 {
    if validate_name("oyun-1").is_err() || validate_name("../bad").is_ok() {
        return 1;
    }
    let meta = json!({
        "name": "test",
        "no_net": true,
        "home_dir": "/tmp/vhome",
        "tmp_dir": "/tmp/vtmp",
        "share_dir": "/srv/boru-shared/SteamLibrary"
    });
    let cmd = build_bwrap_command(&meta, &["id".to_string()], false);
    if !cmd.iter().any(|c| c == "--unshare-net") || !cmd.iter().any(|c| c == "--die-with-parent") {
        return 1;
    }
    println!("[boru-vault] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-vault <komut> [seçenekler]

Börü OS BörüVaults — bubblewrap (bwrap) İzole Hesap Kasaları

Komutlar:
  create <ad> [--no-net] [--share-dir DIR] [--json]   Yeni izole hesap kasası oluştur
  run <ad> [--no-net] [--dry-run] [--] <komut...>     Komutu kasa izolasyonu içinde çalıştır
  list [--json]                                       Mevcut kasaları listele
  inspect <ad> [--json]                               Kasa ayrıntılarını göster
  delete <ad> [--force] [--json]                      Kasayı ve izole verilerini sil

Seçenekler:
  --check                                             Kasa ve bwrap komutu öz-denetimi
  -h, --help                                          Bu yardım metnini göster"
    );
}

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() || has_help_flag(args) {
        print_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_self_check();
    }
    let as_json = args.iter().any(|a| a == "--json");
    match args[0].as_str() {
        "create" => {
            let mut name: Option<&str> = None;
            let mut no_net = false;
            let mut share_dir: Option<&str> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--no-net" => no_net = true,
                    "--json" => {}
                    "--share-dir" => {
                        share_dir = args.get(i + 1).map(String::as_str);
                        i += 1;
                    }
                    s if s.starts_with("--share-dir=") => {
                        share_dir = s.strip_prefix("--share-dir=");
                    }
                    s if !s.starts_with('-') && name.is_none() => name = Some(s),
                    _ => {}
                }
                i += 1;
            }
            let Some(n) = name else {
                eprintln!("[boru-vault] Hata: Kasa ismi belirtilmedi.");
                return 2;
            };
            cmd_create(n, no_net, share_dir, as_json)
        }
        "run" => cmd_run(&args[1..]),
        "list" => cmd_list(as_json),
        "inspect" => {
            let Some(n) = args[1..].iter().find(|a| !a.starts_with('-')) else {
                eprintln!("[boru-vault] Hata: Kasa ismi belirtilmedi.");
                return 2;
            };
            cmd_inspect(n, as_json)
        }
        "delete" => {
            let Some(n) = args[1..].iter().find(|a| !a.starts_with('-')) else {
                eprintln!("[boru-vault] Hata: Kasa ismi belirtilmedi.");
                return 2;
            };
            cmd_delete(n, as_json)
        }
        other => {
            eprintln!("[boru-vault] Bilinmeyen komut: '{other}'. Yardım için: boru-vault --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_bwrap_generation() {
        assert_eq!(run_self_check(), 0);
    }
}
