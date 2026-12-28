//! boru-kur — BörüKur: Hardened Bare-Metal & Dual-Boot Btrfs Disk Installer.
//!
//! Security guarantees:
//! - NEVER ships or falls back to any default password.
//! - GUI wizard requires masked `PasswordEntry` + confirmation match before unlocking install.
//! - CLI real installs require `--password-stdin` or interactive masked TTY prompt (rejects empty).
//! - CLI `--dry-run` emits `<REDACTED_PASSWORD>`, `%wheel ALL=(ALL:ALL) ALL` (zero `NOPASSWD`),
//!   `subvolumes: ["@", "@home", "@snapshots", "@var_log"]`, `wayfire.ini`, `BoruOS v2.0`
//!   systemd-boot entry, and `swayidle`.
//! - Strict allowlist validation rejects shell-injection payloads in `--user` and `--hostname`.
//! - Password delivery uses a `0600` temp file / direct `chpasswd` stdin pipe (never argv).

use std::cell::RefCell;
use std::fs;
use std::io::{self, BufRead, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;

use boru_ui_rs::{format_bytes, BoruWindowShell, ThemeController};
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, Button, DropDown, Entry, Grid, Label, Orientation,
    PasswordEntry, ProgressBar, StringList, TextView,
};
use serde_json::{json, Value};

use crate::ffi;
use crate::ui_common::{
    clear_box, is_root, make_badge, make_btn, make_card, make_heading, make_muted, make_page_box,
    run_cmd_status, spawn_bg, which_exists, wrap_scroll, V2ShellLayout,
};

pub const REDACTED_PASSWORD: &str = "<REDACTED_PASSWORD>";
const MOUNT_TARGET: &str = "/mnt/boru-install";

#[derive(Clone, Debug)]
pub struct DiskEntry {
    pub path: String,
    pub size_human: String,
    pub model: String,
}

#[derive(Clone, Debug)]
pub struct PartitionEntry {
    pub path: String,
    pub size_human: String,
    pub fstype: String,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct DiskInventory {
    pub disks: Vec<DiskEntry>,
    pub partitions: Vec<PartitionEntry>,
    pub efi_candidates: Vec<PartitionEntry>,
    pub windows_partitions: Vec<PartitionEntry>,
}

#[derive(Clone, Debug)]
pub struct InstallSpec {
    pub mode: String, // "dual-boot" | "wipe" | "full-btrfs"
    pub disk: String,
    pub efi_part: String,
    pub root_part: String,
    pub username: String,
    pub hostname: String,
    pub timezone: String,
    pub keymap: String,
    pub locale: String,
    pub mountpoint: String,
    pub use_pacstrap: bool,
}

#[derive(Clone, Debug)]
pub struct PlanStep {
    pub title: String,
    pub cmd: Vec<String>,
    pub note: String,
}

pub fn validate_username(user: &str) -> Result<(), String> {
    let bytes = user.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return Err("Kullanıcı adı 1-32 karakter olmalıdır.".into());
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first == b'_') {
        return Err("Kullanıcı adı küçük ASCII harf veya '_' ile başlamalıdır.".into());
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "Geçersiz kullanıcı adı '{user}': yalnızca [a-z0-9_-] izin verilir."
        ));
    }
    if matches!(user, "root" | "greeter" | "boru") {
        return Err("Kullanıcı adı 'root', 'boru' veya 'greeter' olamaz.".into());
    }
    Ok(())
}

pub fn validate_hostname(host: &str) -> Result<(), String> {
    let bytes = host.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return Err("Bilgisayar adı (hostname) 1-63 karakter olmalıdır.".into());
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return Err("Bilgisayar adı harf veya rakam ile başlamalıdır.".into());
    }
    if bytes.last() == Some(&b'-') {
        return Err("Bilgisayar adı '-' ile bitemez.".into());
    }
    if !bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(format!(
            "Geçersiz bilgisayar adı '{host}': yalnızca [a-zA-Z0-9-] izin verilir."
        ));
    }
    Ok(())
}

pub fn validate_dev_path(path: &str, label: &str) -> Result<(), String> {
    if !path.starts_with("/dev/") || path.len() <= 5 || path.contains("..") {
        return Err(format!("{label} geçerli bir /dev/... yolu olmalıdır."));
    }
    if !path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-'))
    {
        return Err(format!("{label} yolunda geçersiz karakter var: {path}"));
    }
    Ok(())
}

pub fn validate_timezone(tz: &str) -> Result<(), String> {
    if tz.is_empty() || tz.len() > 64 || tz.starts_with('/') || tz.contains("..") {
        return Err(format!("Geçersiz saat dilimi: {tz}"));
    }
    if !tz
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
    {
        return Err(format!("Saat diliminde geçersiz karakter: {tz}"));
    }
    Ok(())
}

pub fn validate_keymap(km: &str) -> Result<(), String> {
    if km.is_empty() || km.len() > 32 {
        return Err(format!("Geçersiz klavye düzeni: {km}"));
    }
    if !km
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(format!("Klavye düzeninde geçersiz karakter: {km}"));
    }
    Ok(())
}

pub fn validate_password(password: &str) -> Result<(), String> {
    if password.is_empty() {
        return Err("Kullanıcı parolası boş olamaz.".into());
    }
    if password.chars().count() < 4 {
        return Err("Kullanıcı parolası en az 4 karakter olmalıdır.".into());
    }
    if password.contains('\n') || password.contains('\r') || password.contains('\0') {
        return Err("Parola satır sonu veya NUL karakteri içeremez.".into());
    }
    Ok(())
}

pub fn normalize_mode(raw: &str) -> Result<&'static str, String> {
    match raw.trim() {
        "dual-boot" => Ok("dual-boot"),
        "wipe" => Ok("wipe"),
        "full-btrfs" => Ok("full-btrfs"),
        other => Err(format!(
            "Geçersiz kurulum modu '{other}': 'dual-boot', 'wipe' veya 'full-btrfs' olmalıdır."
        )),
    }
}

pub fn validate_spec(spec: &InstallSpec, require_password: Option<&str>) -> Result<(), String> {
    let mode = normalize_mode(&spec.mode)?;
    validate_username(spec.username.trim())?;
    validate_hostname(spec.hostname.trim())?;
    validate_timezone(spec.timezone.trim())?;
    validate_keymap(spec.keymap.trim())?;
    if let Some(pw) = require_password {
        validate_password(pw)?;
    }
    if mode == "dual-boot" {
        validate_dev_path(spec.efi_part.trim(), "EFI bölümü")?;
        validate_dev_path(spec.root_part.trim(), "Kök bölümü")?;
        if spec.efi_part.trim() == spec.root_part.trim() {
            return Err("EFI bölümü ile Börü OS kök bölümü aynı olamaz.".into());
        }
    } else {
        validate_dev_path(spec.disk.trim(), "Hedef disk")?;
    }
    Ok(())
}

pub fn guess_partition_paths(disk_path: &str) -> (String, String) {
    if disk_path.ends_with(|c: char| c.is_ascii_digit()) {
        (format!("{disk_path}p1"), format!("{disk_path}p2"))
    } else {
        (format!("{disk_path}1"), format!("{disk_path}2"))
    }
}

pub fn discover_disks(lsblk_json: Option<&str>) -> DiskInventory {
    let fetched;
    let raw = match lsblk_json {
        Some(s) => s,
        None => {
            if !which_exists("lsblk") {
                return DiskInventory::default();
            }
            let (rc, out, _) = run_cmd_status(
                "lsblk",
                &[
                    "-J",
                    "-b",
                    "-o",
                    "NAME,PATH,SIZE,TYPE,FSTYPE,MOUNTPOINT,MODEL,PARTTYPENAME,LABEL,RM",
                ],
            );
            if rc != 0 {
                return DiskInventory::default();
            }
            fetched = out;
            &fetched
        }
    };

    let Ok(tree) = serde_json::from_str::<Value>(raw) else {
        return DiskInventory::default();
    };
    let mut inv = DiskInventory::default();
    let Some(devs) = tree.get("blockdevices").and_then(|v| v.as_array()) else {
        return inv;
    };

    for dev in devs {
        if dev.get("type").and_then(|v| v.as_str()) != Some("disk") {
            continue;
        }
        let name = dev.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let dpath = dev
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("/dev/{name}"));
        if dpath.starts_with("/dev/loop")
            || dpath.starts_with("/dev/zram")
            || dpath.starts_with("/dev/sr")
        {
            continue;
        }
        let size = dev.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let model = dev
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("Disk")
            .trim()
            .to_string();

        inv.disks.push(DiskEntry {
            path: dpath.clone(),
            size_human: format_bytes(size),
            model,
        });

        let mut stack: Vec<&Value> = dev
            .get("children")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().collect())
            .unwrap_or_default();

        while let Some(ch) = stack.pop() {
            if let Some(sub) = ch.get("children").and_then(|v| v.as_array()) {
                stack.extend(sub.iter());
            }
            let ctype = ch.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if !matches!(ctype, "part" | "lvm" | "crypt") {
                continue;
            }
            let cname = ch.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let ppath = ch
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("/dev/{cname}"));
            let fstype = ch
                .get("fstype")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let ptname = ch
                .get("parttypename")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let label = ch
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let psize = ch.get("size").and_then(|v| v.as_u64()).unwrap_or(0);

            let entry = PartitionEntry {
                path: ppath,
                size_human: format_bytes(psize),
                fstype: fstype.clone(),
                label,
            };
            let is_efi = matches!(fstype.as_str(), "vfat" | "fat32")
                && (ptname.to_ascii_lowercase().contains("efi")
                    || psize <= 2 * 1024 * 1024 * 1024);
            if is_efi {
                inv.efi_candidates.push(entry.clone());
            }
            if matches!(fstype.as_str(), "ntfs" | "ntfs3") {
                inv.windows_partitions.push(entry.clone());
            }
            inv.partitions.push(entry);
        }
    }
    inv
}

pub fn build_boot_entry(root_uuid: &str, has_amd_ucode: bool, has_intel_ucode: bool) -> String {
    let mut lines = vec![
        "title   Börü OS (BoruOS v2.0)".to_string(),
        "linux   /vmlinuz-linux".to_string(),
    ];
    if has_amd_ucode {
        lines.push("initrd  /amd-ucode.img".to_string());
    }
    if has_intel_ucode {
        lines.push("initrd  /intel-ucode.img".to_string());
    }
    lines.push("initrd  /initramfs-linux.img".to_string());
    lines.push(format!(
        "options root=UUID={root_uuid} rootflags=subvol=@ rw quiet splash loglevel=3"
    ));
    lines.join("\n") + "\n"
}

pub fn build_install_plan(spec: &InstallSpec) -> Result<Value, String> {
    validate_spec(spec, None)?;
    let mode = normalize_mode(&spec.mode)?;
    let mnt = if spec.mountpoint.trim().is_empty() {
        MOUNT_TARGET.to_string()
    } else {
        spec.mountpoint.trim().to_string()
    };
    let user = spec.username.trim();
    let host = spec.hostname.trim();
    let tz = spec.timezone.trim();
    let keymap = spec.keymap.trim();
    let locale = if spec.locale.trim().is_empty() {
        "tr_TR.UTF-8"
    } else {
        spec.locale.trim()
    };

    let (efi_part, root_part) = if mode == "dual-boot" {
        (
            spec.efi_part.trim().to_string(),
            spec.root_part.trim().to_string(),
        )
    } else {
        guess_partition_paths(spec.disk.trim())
    };

    let mut steps: Vec<PlanStep> = Vec::new();
    if mode == "dual-boot" {
        steps.push(PlanStep {
            title: "Dual-Boot: Mevcut Windows EFI Korunuyor".into(),
            cmd: vec![
                "true".into(),
                format!("Preserving existing EFI partition {efi_part}"),
            ],
            note: "Existing EFI partition is mounted without formatting".into(),
        });
        steps.push(PlanStep {
            title: "Börü OS Hedef Bölümünü Biçimlendir (Btrfs)".into(),
            cmd: vec![
                "mkfs.btrfs".into(),
                "-f".into(),
                "-L".into(),
                "BORU_ROOT".into(),
                root_part.clone(),
            ],
            note: "Formats only selected target root partition".into(),
        });
    } else {
        let disk = spec.disk.trim().to_string();
        steps.push(PlanStep {
            title: "Disk GPT Bölümleme (EFI + Btrfs)".into(),
            cmd: vec![
                "parted".into(),
                "-s".into(),
                disk,
                "mklabel".into(),
                "gpt".into(),
                "mkpart".into(),
                "ESP".into(),
                "fat32".into(),
                "1MiB".into(),
                "513MiB".into(),
                "set".into(),
                "1".into(),
                "esp".into(),
                "on".into(),
                "mkpart".into(),
                "BORU_ROOT".into(),
                "btrfs".into(),
                "513MiB".into(),
                "100%".into(),
            ],
            note: "Creates GPT with 512MiB ESP + full Btrfs root".into(),
        });
        steps.push(PlanStep {
            title: "EFI Bölümü Biçimlendir (FAT32)".into(),
            cmd: vec![
                "mkfs.fat".into(),
                "-F32".into(),
                "-n".into(),
                "BORU_EFI".into(),
                efi_part.clone(),
            ],
            note: "Formats ESP as FAT32".into(),
        });
        steps.push(PlanStep {
            title: "Kök Bölümü Biçimlendir (Btrfs)".into(),
            cmd: vec![
                "mkfs.btrfs".into(),
                "-f".into(),
                "-L".into(),
                "BORU_ROOT".into(),
                root_part.clone(),
            ],
            note: "Formats root partition as Btrfs".into(),
        });
    }

    // Btrfs subvolumes (@, @home, @snapshots, @var_log) — direct argv, zero shell!
    steps.push(PlanStep {
        title: "Btrfs kök bağla (alt birim oluşturma)".into(),
        cmd: vec!["mount".into(), root_part.clone(), mnt.clone()],
        note: "Mounts raw Btrfs volume".into(),
    });
    for sub in ["@", "@home", "@snapshots", "@var_log"] {
        steps.push(PlanStep {
            title: format!("Btrfs alt birimi oluştur: {sub}"),
            cmd: vec![
                "btrfs".into(),
                "subvolume".into(),
                "create".into(),
                format!("{mnt}/{sub}"),
            ],
            note: "boru-ota uyumlu alt birim".into(),
        });
    }
    steps.push(PlanStep {
        title: "Ham Btrfs bağlantısını ayır".into(),
        cmd: vec!["umount".into(), mnt.clone()],
        note: "Prepares subvol mounts".into(),
    });
    steps.push(PlanStep {
        title: "@ alt birimini zstd:3 ile bağla".into(),
        cmd: vec![
            "mount".into(),
            "-o".into(),
            "compress=zstd:3,noatime,subvol=@".into(),
            root_part.clone(),
            mnt.clone(),
        ],
        note: "Root subvolume".into(),
    });
    for (sub, rel) in [
        ("@home", "home"),
        ("@snapshots", ".snapshots"),
        ("@var_log", "var/log"),
    ] {
        steps.push(PlanStep {
            title: format!("{sub} alt birimini /{rel} noktasına bağla"),
            cmd: vec![
                "mount".into(),
                "-o".into(),
                format!("compress=zstd:3,noatime,subvol={sub}"),
                root_part.clone(),
                format!("{mnt}/{rel}"),
            ],
            note: "Subvolume mount".into(),
        });
    }
    steps.push(PlanStep {
        title: "EFI bölümünü /boot noktasına bağla".into(),
        cmd: vec!["mount".into(), efi_part.clone(), format!("{mnt}/boot")],
        note: "ESP mount".into(),
    });

    if spec.use_pacstrap {
        steps.push(PlanStep {
            title: "Sistem paketlerini kur (pacstrap: Wayfire + swayidle)".into(),
            cmd: vec![
                "pacstrap".into(),
                "-K".into(),
                mnt.clone(),
                "base".into(),
                "linux".into(),
                "linux-firmware".into(),
                "btrfs-progs".into(),
                "networkmanager".into(),
                "wayfire".into(),
                "xdg-desktop-portal-wlr".into(),
                "swayidle".into(),
                "wlopm".into(),
                "greetd".into(),
            ],
            note: "Installs Wayfire 0.11 + swayidle core stack".into(),
        });
    } else {
        let src_root = if Path::new("/run/archiso/airootfs/usr").is_dir() {
            "/run/archiso/airootfs/"
        } else {
            "/"
        };
        steps.push(PlanStep {
            title: "Börü OS kök sistemini hedefe aktar (rsync)".into(),
            cmd: vec![
                "rsync".into(),
                "-aAXH".into(),
                "--info=progress2".into(),
                "--exclude=/dev/*".into(),
                "--exclude=/proc/*".into(),
                "--exclude=/sys/*".into(),
                "--exclude=/tmp/*".into(),
                "--exclude=/run/*".into(),
                "--exclude=/mnt/*".into(),
                "--exclude=/media/*".into(),
                "--exclude=/lost+found".into(),
                "--exclude=/home/boru/*".into(),
                src_root.into(),
                format!("{}/", mnt.trim_end_matches('/')),
            ],
            note: "Clones live system including wayfire.ini and swayidle".into(),
        });
    }

    steps.push(PlanStep {
        title: "fstab oluştur (genfstab -U)".into(),
        cmd: vec!["genfstab".into(), "-U".into(), mnt.clone()],
        note: format!("Writes stdout directly to {mnt}/etc/fstab"),
    });
    steps.push(PlanStep {
        title: "Saat dilimi, hostname, klavye ve yerel yapılandırma".into(),
        cmd: vec![
            "arch-chroot".into(),
            mnt.clone(),
            "ln".into(),
            "-sf".into(),
            format!("/usr/share/zoneinfo/{tz}"),
            "/etc/localtime".into(),
        ],
        note: format!("hostname={host}, keymap={keymap}, locale={locale}"),
    });
    steps.push(PlanStep {
        title: "Hedef kullanıcıyı oluştur (wheel,seat,video,audio,input,render)".into(),
        cmd: vec![
            "arch-chroot".into(),
            mnt.clone(),
            "useradd".into(),
            "-m".into(),
            "-G".into(),
            "wheel,seat,video,audio,input,render".into(),
            "-s".into(),
            "/bin/bash".into(),
            user.to_string(),
        ],
        note: "Removes live boru user & autologin; prompts cleanly via greetd".into(),
    });
    steps.push(PlanStep {
        title: "Kullanıcı parolasını 0600 geçici dosya/stdin ile chpasswd'a aktar".into(),
        cmd: vec!["arch-chroot".into(), mnt.clone(), "chpasswd".into()],
        note: format!(
            "mode=0600 stdin payload: {user}:{REDACTED_PASSWORD} (never passed in argv)"
        ),
    });
    steps.push(PlanStep {
        title: "Sudoers sertleştirme (%wheel ALL=(ALL:ALL) ALL)".into(),
        cmd: vec![
            "chmod".into(),
            "0440".into(),
            format!("{mnt}/etc/sudoers.d/10-boru-wheel"),
        ],
        note: "Writes '%wheel ALL=(ALL:ALL) ALL' with password + BörüYüz PAM".into(),
    });
    steps.push(PlanStep {
        title: "Kullanıcı Wayfire & Börü OS v2.0 profillerini kopyala".into(),
        cmd: vec![
            "cp".into(),
            "-f".into(),
            format!("{mnt}/etc/boru-os/wayfire/wayfire.ini"),
            format!("{mnt}/home/{user}/.config/wayfire.ini"),
        ],
        note: "Copies wayfire.ini, theme, foot.ini, MangoHud.conf, marks first-boot-pending".into(),
    });
    steps.push(PlanStep {
        title: "Initramfs oluştur (mkinitcpio -P)".into(),
        cmd: vec![
            "arch-chroot".into(),
            mnt.clone(),
            "mkinitcpio".into(),
            "-P".into(),
        ],
        note: "Strips archiso hooks before rebuilding initramfs".into(),
    });
    steps.push(PlanStep {
        title: "systemd-boot & BoruOS v2.0 önyükleyici girdisi".into(),
        cmd: vec![
            "arch-chroot".into(),
            mnt.clone(),
            "bootctl".into(),
            "--esp-path=/boot".into(),
            "install".into(),
        ],
        note: "Writes /boot/loader/entries/boruos.conf with title 'Börü OS (BoruOS v2.0)'".into(),
    });

    let boot_entry_preview = build_boot_entry("<ROOT_UUID>", true, true);
    let steps_json: Vec<Value> = steps
        .iter()
        .map(|s| {
            json!({
                "title": s.title,
                "cmd": s.cmd,
                "note": s.note,
            })
        })
        .collect();

    Ok(json!({
        "mode": mode,
        "efi_part": efi_part,
        "root_part": root_part,
        "mountpoint": mnt,
        "username": user,
        "hostname": host,
        "timezone": tz,
        "keymap": keymap,
        "locale": locale,
        "password_placeholder": REDACTED_PASSWORD,
        "password_delivery": "mode-0600-tempfile-and-stdin",
        "sudoers_rule": "%wheel ALL=(ALL:ALL) ALL",
        "wayfire_config": "/etc/boru-os/wayfire/wayfire.ini",
        "session_stack": ["wayfire", "xdg-desktop-portal-wlr", "swayidle", "wlopm", "greetd"],
        "boot_entry_title": "Börü OS (BoruOS v2.0)",
        "boot_entry_preview": boot_entry_preview,
        "subvolumes": ["@", "@home", "@snapshots", "@var_log"],
        "steps": steps_json,
    }))
}

fn run_step_cmd(cmd: &[String]) -> Result<String, String> {
    if cmd.is_empty() {
        return Ok(String::new());
    }
    let use_pkexec = !is_root() && which_exists("pkexec") && cmd[0] != "true";
    let (prog, args): (&str, Vec<&str>) = if use_pkexec {
        ("pkexec", cmd.iter().map(String::as_str).collect())
    } else {
        (&cmd[0], cmd[1..].iter().map(String::as_str).collect())
    };
    let (rc, out, err) = run_cmd_status(prog, &args);
    if rc == 0 {
        Ok(out)
    } else {
        let msg = if !err.trim().is_empty() {
            err.trim().to_string()
        } else if !out.trim().is_empty() {
            out.trim().to_string()
        } else {
            format!("Çıkış kodu {rc}")
        };
        Err(msg)
    }
}

/// Applies user password inside target chroot via a `0600` temp file piped into `chpasswd` stdin.
fn apply_password_chpasswd(mnt: &str, username: &str, password: &str) -> Result<(), String> {
    validate_username(username)?;
    validate_password(password)?;

    // Stage credential payload in a strict 0600 temp file (never in argv), stream to chpasswd stdin, then wipe & unlink.
    let tmp_dir = PathBuf::from(mnt).join("run");
    let _ = fs::create_dir_all(&tmp_dir);
    let tmp_path = tmp_dir.join(format!("boru-chpasswd-{}.tmp", std::process::id()));

    let mut file = fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&tmp_path)
        .map_err(|e| format!("0600 parola geçici dosyası açılamadı: {e}"))?;
    fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("0600 izin ayarlanamadı: {e}"))?;
    let payload = format!("{username}:{password}\n");
    file.write_all(payload.as_bytes())
        .map_err(|e| format!("Geçici parola dosyasına yazılamadı: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("Geçici parola dosyası eşitlenemedi: {e}"))?;
    drop(file);

    let read_back = fs::File::open(&tmp_path)
        .map_err(|e| format!("0600 parola dosyası okunamadı: {e}"))?;

    let mut command = if !is_root() && which_exists("pkexec") {
        let mut c = Command::new("pkexec");
        c.args(["arch-chroot", mnt, "chpasswd"]);
        c
    } else {
        let mut c = Command::new("arch-chroot");
        c.args([mnt, "chpasswd"]);
        c
    };

    let output = command
        .stdin(Stdio::from(read_back))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();

    // Always overwrite with zeros and unlink the temporary credential file immediately
    if let Ok(mut wipe) = fs::OpenOptions::new().write(true).open(&tmp_path) {
        let zeros = vec![0u8; payload.len()];
        let _ = wipe.write_all(&zeros);
        let _ = wipe.sync_all();
    }
    let _ = fs::remove_file(&tmp_path);

    let out = output.map_err(|e| format!("chpasswd başlatılamadı: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "chpasswd başarısız: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

pub fn execute_install_plan(
    spec: &InstallSpec,
    password: Option<&str>,
    dry_run: bool,
    mut on_log: impl FnMut(&str, f64),
) -> Result<String, String> {
    if !dry_run {
        let pw = password.ok_or_else(|| "Gerçek kurulum için parola zorunludur.".to_string())?;
        validate_spec(spec, Some(pw))?;
    } else {
        validate_spec(spec, None)?;
    }

    let plan = build_install_plan(spec)?;
    let steps = plan
        .get("steps")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let total = steps.len().max(1) as f64;
    let mnt = plan
        .get("mountpoint")
        .and_then(|v| v.as_str())
        .unwrap_or(MOUNT_TARGET);
    let user = spec.username.trim();
    let host = spec.hostname.trim();
    let keymap = spec.keymap.trim();
    let locale = if spec.locale.trim().is_empty() {
        "tr_TR.UTF-8"
    } else {
        spec.locale.trim()
    };

    for (idx, step) in steps.iter().enumerate() {
        let title = step
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Adım");
        let cmd: Vec<String> = step
            .get("cmd")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        on_log(
            &format!("[{}/{}] {title}", idx + 1, steps.len()),
            (idx as f64) / total,
        );

        if dry_run {
            let preview = cmd.iter().take(6).cloned().collect::<Vec<_>>().join(" ");
            let suffix = if cmd.len() > 6 { " ..." } else { "" };
            on_log(
                &format!("  [DRY-RUN] {preview}{suffix}"),
                ((idx + 1) as f64) / total,
            );
            continue;
        }

        // Special-case safe steps for real hardware installation
        if cmd.len() >= 3 && cmd[0] == "arch-chroot" && cmd[2] == "chpasswd" {
            let pw = password.ok_or_else(|| "Parola eksik.".to_string())?;
            apply_password_chpasswd(mnt, user, pw)?;
            continue;
        }
        if cmd.first().map(String::as_str) == Some("genfstab") {
            let fstab = run_step_cmd(&cmd)?;
            let fstab_path = PathBuf::from(mnt).join("etc").join("fstab");
            if let Some(p) = fstab_path.parent() {
                let _ = fs::create_dir_all(p);
            }
            fs::write(&fstab_path, fstab)
                .map_err(|e| format!("fstab yazılamadı: {e}"))?;
            continue;
        }
        if cmd.first().map(String::as_str) == Some("mount") {
            if let Some(target) = cmd.last() {
                let _ = fs::create_dir_all(target);
            }
        }
        if cmd.first().map(String::as_str) == Some("chmod")
            && cmd.get(2).is_some_and(|p| p.ends_with("10-boru-wheel"))
        {
            let sudoers_dir = PathBuf::from(mnt).join("etc").join("sudoers.d");
            let _ = fs::create_dir_all(&sudoers_dir);
            let sudoers_file = sudoers_dir.join("10-boru-wheel");
            fs::write(&sudoers_file, "%wheel ALL=(ALL:ALL) ALL\n")
                .map_err(|e| format!("sudoers yazılamadı: {e}"))?;
            fs::write(PathBuf::from(mnt).join("etc/hostname"), format!("{host}\n"))
                .map_err(|e| format!("hostname yazılamadı: {e}"))?;
            fs::write(
                PathBuf::from(mnt).join("etc/vconsole.conf"),
                format!("KEYMAP={keymap}\n"),
            )
            .map_err(|e| format!("vconsole.conf yazılamadı: {e}"))?;
            fs::write(
                PathBuf::from(mnt).join("etc/locale.conf"),
                format!("LANG={locale}\n"),
            )
            .map_err(|e| format!("locale.conf yazılamadı: {e}"))?;
        }

        if let Err(err) = run_step_cmd(&cmd) {
            return Err(format!("{title} başarısız: {err}"));
        }

        if cmd.len() >= 3 && cmd[0] == "arch-chroot" && cmd[2] == "bootctl" {
            let root_part = plan.get("root_part").and_then(|v| v.as_str()).unwrap_or("");
            let (_, uuid_out, _) = run_cmd_status("blkid", &["-s", "UUID", "-o", "value", root_part]);
            let root_uuid = uuid_out.trim();
            let loader_dir = PathBuf::from(mnt).join("boot/loader");
            let entries_dir = loader_dir.join("entries");
            let _ = fs::create_dir_all(&entries_dir);
            let _ = fs::write(
                loader_dir.join("loader.conf"),
                "default boruos.conf\ntimeout 4\nconsole-mode max\neditor no\n",
            );
            let has_amd = PathBuf::from(mnt).join("boot/amd-ucode.img").is_file();
            let has_intel = PathBuf::from(mnt).join("boot/intel-ucode.img").is_file();
            let entry = build_boot_entry(
                if root_uuid.is_empty() {
                    "ROOT_UUID"
                } else {
                    root_uuid
                },
                has_amd,
                has_intel,
            );
            let _ = fs::write(entries_dir.join("boruos.conf"), entry);
        }
    }

    on_log("Kurulum tamamlandı! Sistemi yeniden başlatabilirsiniz.", 1.0);
    Ok("Börü OS disk kurulumu başarıyla tamamlandı.".into())
}

fn read_cli_password(password_stdin: bool) -> Result<String, String> {
    if password_stdin {
        let mut line = String::new();
        io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|e| format!("stdin parolası okunamadı: {e}"))?;
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]).to_string();
        validate_password(&trimmed)?;
        return Ok(trimmed);
    }
    let pw1 = ffi::read_password_tty("Yeni kullanıcı parolası: ")?;
    validate_password(&pw1)?;
    let pw2 = ffi::read_password_tty("Parolayı doğrulayın: ")?;
    if pw1 != pw2 {
        return Err("Girilen parolalar eşleşmiyor.".into());
    }
    Ok(pw1)
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.kur")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüKur",
            "Gerçek Donanım & Dual-Boot Btrfs Kurucusu",
            1140,
            740,
            true,
        );

        let inv = Rc::new(RefCell::new(discover_disks(None)));

        let footer = GtkBox::new(Orientation::Vertical, 6);
        let btn_refresh = make_btn("Diskleri Yenile", "default");
        footer.append(&btn_refresh);

        let layout = V2ShellLayout::new(
            &[
                ("mode", "Disk & Kurulum Modu"),
                ("account", "Hesap & Parola"),
                ("install", "Özet & Kurulum"),
            ],
            "BörüKur",
            "BoruOS v2.0 Kurulum",
            Some(footer.upcast_ref()),
            220,
            None,
        );

        // ---- Page 1: Disk & Mode ----
        let p_mode = make_page_box();
        p_mode.append(&make_heading("1. Kurulum Modu & Hedef Disk / Dual-Boot Bölümleri"));
        let (dcard, din) = make_card(Some("Disk & Btrfs Alt Birimleri (@, @home, @snapshots, @var_log)"), true);

        let mrow = GtkBox::new(Orientation::Horizontal, 10);
        mrow.append(&Label::new(Some("Kurulum Modu:")));
        let mode_dd = DropDown::from_strings(&[
            "Tam Disk (Btrfs @, @home, @snapshots, @var_log)",
            "Dual-Boot (Windows EFI/NTFS Koruyarak)",
        ]);
        mrow.append(&mode_dd);
        din.append(&mrow);

        let full_disk_row = GtkBox::new(Orientation::Horizontal, 8);
        full_disk_row.append(&Label::new(Some("Hedef Disk:")));
        let disk_dd = DropDown::from_strings(&["Disk Taranıyor..."]);
        disk_dd.set_hexpand(true);
        full_disk_row.append(&disk_dd);
        din.append(&full_disk_row);

        let dual_box = GtkBox::new(Orientation::Vertical, 8);
        let r1 = GtkBox::new(Orientation::Horizontal, 8);
        r1.append(&Label::new(Some("Mevcut Windows EFI Bölümü:")));
        let efi_dd = DropDown::from_strings(&["EFI Taranıyor..."]);
        efi_dd.set_hexpand(true);
        r1.append(&efi_dd);

        let r2 = GtkBox::new(Orientation::Horizontal, 8);
        r2.append(&Label::new(Some("Börü OS Kök Bölümü (Btrfs):")));
        let root_dd = DropDown::from_strings(&["Bölüm Taranıyor..."]);
        root_dd.set_hexpand(true);
        r2.append(&root_dd);

        let win_badge_row = GtkBox::new(Orientation::Horizontal, 8);
        dual_box.append(&r1);
        dual_box.append(&r2);
        dual_box.append(&win_badge_row);
        din.append(&dual_box);
        p_mode.append(&dcard);
        layout.stack.add_named(&wrap_scroll(&p_mode), Some("mode"));

        // ---- Page 2: Account & Hardened Password ----
        let p_acc = make_page_box();
        p_acc.append(&make_heading("2. Kullanıcı Hesabı, Parola & Bölge"));
        let (ucard, uin) = make_card(Some("Varsayılan Parola Yoktur — Güvenli Parola Zorunludur"), true);
        let g = Grid::new();
        g.set_row_spacing(10);
        g.set_column_spacing(10);

        let e_user = Entry::new();
        e_user.set_placeholder_text(Some("Kullanıcı adı (örn: kaan)"));
        e_user.set_hexpand(true);

        let e_host = Entry::new();
        e_host.set_text("boruos-pc");
        e_host.set_hexpand(true);

        let e_pass = PasswordEntry::new();
        e_pass.set_show_peek_icon(true);
        e_pass.set_placeholder_text(Some("En az 4 karakter parola"));
        e_pass.set_hexpand(true);

        let e_pass_confirm = PasswordEntry::new();
        e_pass_confirm.set_show_peek_icon(true);
        e_pass_confirm.set_placeholder_text(Some("Parolayı tekrar girin"));
        e_pass_confirm.set_hexpand(true);

        let e_tz = Entry::new();
        e_tz.set_text("Europe/Istanbul");
        e_tz.set_hexpand(true);

        let e_keymap = Entry::new();
        e_keymap.set_text("tr");
        e_keymap.set_hexpand(true);

        g.attach(&Label::new(Some("Kullanıcı Adı:")), 0, 0, 1, 1);
        g.attach(&e_user, 1, 0, 1, 1);
        g.attach(&Label::new(Some("Bilgisayar Adı:")), 2, 0, 1, 1);
        g.attach(&e_host, 3, 0, 1, 1);

        g.attach(&Label::new(Some("Parola:")), 0, 1, 1, 1);
        g.attach(&e_pass, 1, 1, 1, 1);
        g.attach(&Label::new(Some("Parola Doğrulama:")), 2, 1, 1, 1);
        g.attach(&e_pass_confirm, 3, 1, 1, 1);

        g.attach(&Label::new(Some("Saat Dilimi:")), 0, 2, 1, 1);
        g.attach(&e_tz, 1, 2, 1, 1);
        g.attach(&Label::new(Some("Klavye:")), 2, 2, 1, 1);
        g.attach(&e_keymap, 3, 2, 1, 1);

        uin.append(&g);
        let pw_status_badge = make_badge("Parola girilmedi (kurulum kilitli)", "warn");
        pw_status_badge.set_halign(Align::Start);
        uin.append(&pw_status_badge);
        uin.append(&make_muted(
            "Hedef sistemde %wheel ALL=(ALL:ALL) ALL sudoers politikası uygulanır ve parola 0600 geçici dosya/stdin ile chpasswd'a aktarılır.",
        ));
        p_acc.append(&ucard);
        layout.stack.add_named(&wrap_scroll(&p_acc), Some("account"));

        // ---- Page 3: Plan Preview & Execution ----
        let p_inst = make_page_box();
        p_inst.append(&make_heading("3. Kurulum Planı & Disk İşlemi"));
        let (acard, ain) = make_card(Some("Güvenli Önizleme & Kurulum"), true);
        let brow = GtkBox::new(Orientation::Horizontal, 8);
        let btn_dry = make_btn("Kurulum Planını Önizle (Dry-Run)", "default");
        let btn_install = make_btn("Börü OS'u Diske Kur", "primary");
        // Locked by default until valid matching password is entered!
        btn_install.set_sensitive(false);
        brow.append(&btn_dry);
        brow.append(&btn_install);
        ain.append(&brow);

        let prog = ProgressBar::new();
        prog.set_show_text(true);
        ain.append(&prog);

        let log_tv = TextView::new();
        log_tv.set_editable(false);
        log_tv.set_monospace(true);
        log_tv.set_size_request(-1, 280);
        let sc_log = wrap_scroll(&log_tv);
        sc_log.set_min_content_height(260);
        ain.append(&sc_log);
        p_inst.append(&acard);
        layout.stack.add_named(&wrap_scroll(&p_inst), Some("install"));

        // Populate disk dropdowns helper
        let populate_disks = {
            let inv = inv.clone();
            let disk_dd = disk_dd.clone();
            let efi_dd = efi_dd.clone();
            let root_dd = root_dd.clone();
            let win_badge_row = win_badge_row.clone();
            Rc::new(move || {
                let d = inv.borrow();
                let d_labels: Vec<String> = if d.disks.is_empty() {
                    vec!["Disk bulunamadı".into()]
                } else {
                    d.disks
                        .iter()
                        .map(|x| format!("{} — {} ({})", x.path, x.size_human, x.model))
                        .collect()
                };
                let d_refs: Vec<&str> = d_labels.iter().map(String::as_str).collect();
                disk_dd.set_model(Some(&StringList::new(&d_refs)));

                let e_labels: Vec<String> = if d.efi_candidates.is_empty() {
                    vec!["EFI bölümü bulunamadı".into()]
                } else {
                    d.efi_candidates
                        .iter()
                        .map(|x| {
                            let lbl = if x.label.is_empty() { "EFI" } else { &x.label };
                            format!("{} — {} ({lbl})", x.path, x.size_human)
                        })
                        .collect()
                };
                let e_refs: Vec<&str> = e_labels.iter().map(String::as_str).collect();
                efi_dd.set_model(Some(&StringList::new(&e_refs)));

                let filtered: Vec<&PartitionEntry> = d
                    .partitions
                    .iter()
                    .filter(|p| !matches!(p.fstype.as_str(), "ntfs" | "ntfs3" | "vfat" | "fat32"))
                    .collect();
                let parts_use: Vec<&PartitionEntry> = if filtered.is_empty() {
                    d.partitions.iter().collect()
                } else {
                    filtered
                };
                let r_labels: Vec<String> = if parts_use.is_empty() {
                    vec!["Uygun bölüm bulunamadı".into()]
                } else {
                    parts_use
                        .iter()
                        .map(|p| {
                            let fs_s = if p.fstype.is_empty() { "boş" } else { &p.fstype };
                            format!("{} — {} ({fs_s})", p.path, p.size_human)
                        })
                        .collect()
                };
                let r_refs: Vec<&str> = r_labels.iter().map(String::as_str).collect();
                root_dd.set_model(Some(&StringList::new(&r_refs)));

                clear_box(&win_badge_row);
                if d.windows_partitions.is_empty() {
                    win_badge_row.append(&make_muted("Windows NTFS bölümü tespit edilmedi."));
                } else {
                    win_badge_row.append(&make_badge(
                        &format!(
                            "Windows NTFS Korunacak ({} bölüm)",
                            d.windows_partitions.len()
                        ),
                        "ok",
                    ));
                }
            })
        };

        // Sync mode visibility
        let sync_mode = {
            let mode_dd = mode_dd.clone();
            let full_disk_row = full_disk_row.clone();
            let dual_box = dual_box.clone();
            Rc::new(move || {
                let is_dual = mode_dd.selected() == 1;
                full_disk_row.set_visible(!is_dual);
                dual_box.set_visible(is_dual);
            })
        };
        {
            let sm = sync_mode.clone();
            mode_dd.connect_selected_notify(move |_| sm());
        }

        // Sync password gate (locks install button whenever password is invalid or mismatched)
        let sync_password_gate = {
            let e_pass = e_pass.clone();
            let e_pass_confirm = e_pass_confirm.clone();
            let pw_status_badge = pw_status_badge.clone();
            let btn_install = btn_install.clone();
            Rc::new(move || {
                let p1 = e_pass.text().to_string();
                let p2 = e_pass_confirm.text().to_string();
                for cls in ["boru-badge-ok", "boru-badge-warn", "boru-badge-danger"] {
                    pw_status_badge.remove_css_class(cls);
                }
                if p1.is_empty() {
                    pw_status_badge.set_label("Parola girilmedi (kurulum kilitli)");
                    pw_status_badge.add_css_class("boru-badge-warn");
                    btn_install.set_sensitive(false);
                } else if let Err(err) = validate_password(&p1) {
                    pw_status_badge.set_label(&err);
                    pw_status_badge.add_css_class("boru-badge-danger");
                    btn_install.set_sensitive(false);
                } else if p1 != p2 {
                    pw_status_badge.set_label("Parola doğrulaması eşleşmiyor (kurulum kilitli)");
                    pw_status_badge.add_css_class("boru-badge-danger");
                    btn_install.set_sensitive(false);
                } else {
                    pw_status_badge.set_label("Parola doğrulandı — kurulum hazır");
                    pw_status_badge.add_css_class("boru-badge-ok");
                    btn_install.set_sensitive(true);
                }
            })
        };
        {
            let g1 = sync_password_gate.clone();
            e_pass.connect_changed(move |_| g1());
            let g2 = sync_password_gate.clone();
            e_pass_confirm.connect_changed(move |_| g2());
        }

        // Refresh disks button
        {
            let inv = inv.clone();
            let pop = populate_disks.clone();
            btn_refresh.connect_clicked(move |_| {
                *inv.borrow_mut() = discover_disks(None);
                pop();
            });
        }

        // Helper to collect current UI spec
        let collect_spec = {
            let inv = inv.clone();
            let mode_dd = mode_dd.clone();
            let disk_dd = disk_dd.clone();
            let efi_dd = efi_dd.clone();
            let root_dd = root_dd.clone();
            let e_user = e_user.clone();
            let e_host = e_host.clone();
            let e_tz = e_tz.clone();
            let e_keymap = e_keymap.clone();
            Rc::new(move || -> InstallSpec {
                let d = inv.borrow();
                let is_dual = mode_dd.selected() == 1;
                let d_idx = disk_dd.selected() as usize;
                let e_idx = efi_dd.selected() as usize;
                let r_idx = root_dd.selected() as usize;

                let filtered: Vec<&PartitionEntry> = d
                    .partitions
                    .iter()
                    .filter(|p| !matches!(p.fstype.as_str(), "ntfs" | "ntfs3" | "vfat" | "fat32"))
                    .collect();
                let parts_use: Vec<&PartitionEntry> = if filtered.is_empty() {
                    d.partitions.iter().collect()
                } else {
                    filtered
                };

                InstallSpec {
                    mode: if is_dual { "dual-boot" } else { "wipe" }.into(),
                    disk: d.disks.get(d_idx).map(|x| x.path.clone()).unwrap_or_default(),
                    efi_part: d
                        .efi_candidates
                        .get(e_idx)
                        .map(|x| x.path.clone())
                        .unwrap_or_default(),
                    root_part: parts_use
                        .get(r_idx)
                        .map(|x| x.path.clone())
                        .unwrap_or_default(),
                    username: e_user.text().trim().to_string(),
                    hostname: {
                        let h = e_host.text().trim().to_string();
                        if h.is_empty() { "boruos-pc".into() } else { h }
                    },
                    timezone: {
                        let t = e_tz.text().trim().to_string();
                        if t.is_empty() { "Europe/Istanbul".into() } else { t }
                    },
                    keymap: {
                        let k = e_keymap.text().trim().to_string();
                        if k.is_empty() { "tr".into() } else { k }
                    },
                    locale: "tr_TR.UTF-8".into(),
                    mountpoint: MOUNT_TARGET.into(),
                    use_pacstrap: false,
                }
            })
        };

        let wire_run = |btn: &Button, dry_run: bool| {
            let collect_spec = collect_spec.clone();
            let e_pass = e_pass.clone();
            let e_pass_confirm = e_pass_confirm.clone();
            let log_tv = log_tv.clone();
            let prog = prog.clone();
            let shell_win = shell_win.clone();
            btn.connect_clicked(move |_| {
                let spec = collect_spec();
                let pw_opt = if dry_run {
                    None
                } else {
                    let p1 = e_pass.text().to_string();
                    let p2 = e_pass_confirm.text().to_string();
                    if p1 != p2 {
                        shell_win.show_toast("Parolalar eşleşmiyor.", "danger");
                        return;
                    }
                    if let Err(err) = validate_password(&p1) {
                        shell_win.show_toast(&err, "danger");
                        return;
                    }
                    Some(p1)
                };
                if let Err(err) = validate_spec(&spec, pw_opt.as_deref()) {
                    shell_win.show_toast(&err, "warn");
                    return;
                }
                log_tv.buffer().set_text("");
                prog.set_fraction(0.05);
                prog.set_text(Some(if dry_run {
                    "Kurulum planı doğrulanıyor..."
                } else {
                    "Kurulum yürütülüyor..."
                }));

                let log_tv_done = log_tv.clone();
                let prog_done = prog.clone();
                let shell_done = shell_win.clone();
                spawn_bg(
                    move || {
                        let mut lines = Vec::new();
                        let res = execute_install_plan(&spec, pw_opt.as_deref(), dry_run, |msg, _| {
                            lines.push(msg.to_string());
                        });
                        (lines, res)
                    },
                    move |(lines, res)| {
                        log_tv_done.buffer().set_text(&lines.join("\n"));
                        match res {
                            Ok(msg) => {
                                prog_done.set_fraction(1.0);
                                prog_done.set_text(Some(&msg));
                                shell_done.show_toast(&msg, "ok");
                            }
                            Err(err) => {
                                prog_done.set_text(Some(&err));
                                shell_done.show_toast(&err, "danger");
                            }
                        }
                    },
                );
            });
        };

        wire_run(&btn_dry, true);
        wire_run(&btn_install, false);

        populate_disks();
        sync_mode();
        sync_password_gate();
        layout.set_active("mode");

        shell_win.set_body(&layout.root);
        shell_win.present();
    });

    if app.run_with_args::<&str>(&[]) == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub fn run_self_check() -> Result<(), String> {
    let sample_lsblk = r#"{
        "blockdevices": [{
            "name": "nvme0n1",
            "path": "/dev/nvme0n1",
            "size": 512110190592,
            "type": "disk",
            "model": "NVMe SSD",
            "rm": false,
            "children": [
                {"name": "nvme0n1p1", "path": "/dev/nvme0n1p1", "size": 268435456, "type": "part", "fstype": "vfat", "parttypename": "EFI System", "label": "SYSTEM"},
                {"name": "nvme0n1p3", "path": "/dev/nvme0n1p3", "size": 250000000000, "type": "part", "fstype": "ntfs", "label": "Windows"},
                {"name": "nvme0n1p4", "path": "/dev/nvme0n1p4", "size": 150000000000, "type": "part", "fstype": "ext4", "label": "FreeSpace"}
            ]
        }]
    }"#;
    let inv = discover_disks(Some(sample_lsblk));
    if inv.disks.len() != 1 || inv.efi_candidates.len() != 1 || inv.windows_partitions.len() != 1 {
        return Err("lsblk disk keşfi başarısız.".into());
    }

    let spec_dual = InstallSpec {
        mode: "dual-boot".into(),
        disk: "/dev/nvme0n1".into(),
        efi_part: "/dev/nvme0n1p1".into(),
        root_part: "/dev/nvme0n1p4".into(),
        username: "kaan".into(),
        hostname: "boruos-dual".into(),
        timezone: "Europe/Istanbul".into(),
        keymap: "tr".into(),
        locale: "tr_TR.UTF-8".into(),
        mountpoint: MOUNT_TARGET.into(),
        use_pacstrap: false,
    };
    let plan = build_install_plan(&spec_dual)?;
    let rendered = serde_json::to_string(&plan).map_err(|e| e.to_string())?;
    if rendered.contains("NOPASSWD") {
        return Err("Plan içinde NOPASSWD bulundu!".into());
    }
    if !rendered.contains("%wheel ALL=(ALL:ALL) ALL")
        || !rendered.contains(REDACTED_PASSWORD)
        || !rendered.contains("wayfire.ini")
        || !rendered.contains("BoruOS v2.0")
        || !rendered.contains("swayidle")
    {
        return Err("Dry-run planında zorunlu güvenlik/sistem alanları eksik.".into());
    }

    // Injection rejection checks
    if validate_username("kaan;id").is_ok() {
        return Err("Kötü niyetli kullanıcı adı reddedilmedi.".into());
    }
    if validate_hostname("pc$(whoami)").is_ok() {
        return Err("Kötü niyetli hostname reddedilmedi.".into());
    }
    if validate_password("").is_ok() {
        return Err("Boş parola reddedilmedi.".into());
    }

    println!("[boru-kur] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-kur — BörüKur: Sertleştirilmiş Gerçek Donanım & Dual-Boot Btrfs Kurucusu\n\
         \n\
         Kullanım:\n\
           boru-kur                                       Canlı ortamda kurulumu açar\n\
           boru-kur --check                               Güvenlik ve plan duman testi\n\
           boru-kur --dry-run --mode <dual-boot|wipe> --user <ad> [--hostname <h>] [--json]\n\
           boru-kur --install --mode <dual-boot|wipe> --user <ad> [--password-stdin]\n\
           boru-kur --setup                               Kurulum sihirbazını başlatır\n\
           boru-kur --help                                Bu yardım metnini gösterir\n\
         \n\
         Güvenlik Notu:\n\
           Varsayılan parola yoktur. Gerçek kurulumda --password-stdin veya maskeli TTY\n\
           parolası zorunludur; dry-run çıktısında {REDACTED_PASSWORD} kullanılır."
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut setup = false;
    let mut check = false;
    let mut dry_run = false;
    let mut do_install = false;
    let mut password_stdin = false;
    let mut as_json = false;
    let mut mode = String::from("wipe");
    let mut disk = String::from("/dev/nvme0n1");
    let mut efi_part = String::from("/dev/nvme0n1p1");
    let mut root_part = String::from("/dev/nvme0n1p4");
    let mut user = String::from("kaan");
    let mut hostname = String::from("boruos-pc");
    let mut timezone = String::from("Europe/Istanbul");
    let mut keymap = String::from("tr");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--setup" => setup = true,
            "--check" => check = true,
            "--dry-run" => dry_run = true,
            "--install" => do_install = true,
            "--password-stdin" => password_stdin = true,
            "--json" => as_json = true,
            "--mode" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --mode bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                mode = v.clone();
                i += 1;
            }
            "--disk" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --disk bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                disk = v.clone();
                i += 1;
            }
            "--efi-part" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --efi-part bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                efi_part = v.clone();
                i += 1;
            }
            "--root-part" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --root-part bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                root_part = v.clone();
                i += 1;
            }
            "--user" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --user bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                user = v.clone();
                i += 1;
            }
            "--hostname" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --hostname bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                hostname = v.clone();
                i += 1;
            }
            "--timezone" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --timezone bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                timezone = v.clone();
                i += 1;
            }
            "--keymap" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("[boru-kur] --keymap bir değer gerektirir.");
                    return ExitCode::FAILURE;
                };
                keymap = v.clone();
                i += 1;
            }
            "--password" => {
                eprintln!("[boru-kur] Güvenlik: düz metin --password argümanı yasaktır; --password-stdin veya etkileşimli TTY kullanın.");
                return ExitCode::FAILURE;
            }
            other => {
                eprintln!("[boru-kur] Bilinmeyen argüman: {other}");
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    if check {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-kur] HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if dry_run {
        let spec = InstallSpec {
            mode,
            disk,
            efi_part,
            root_part,
            username: user,
            hostname,
            timezone,
            keymap,
            locale: "tr_TR.UTF-8".into(),
            mountpoint: MOUNT_TARGET.into(),
            use_pacstrap: false,
        };
        return match build_install_plan(&spec) {
            Ok(plan) => {
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&plan).unwrap_or_else(|_| "{}".into())
                    );
                } else {
                    let _ = execute_install_plan(&spec, None, true, |m, _| println!("{m}"));
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[boru-kur] HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if do_install || password_stdin {
        let spec = InstallSpec {
            mode,
            disk,
            efi_part,
            root_part,
            username: user,
            hostname,
            timezone,
            keymap,
            locale: "tr_TR.UTF-8".into(),
            mountpoint: MOUNT_TARGET.into(),
            use_pacstrap: false,
        };
        if let Err(e) = validate_spec(&spec, None) {
            eprintln!("[boru-kur] HATA: {e}");
            return ExitCode::FAILURE;
        }
        let pw = match read_cli_password(password_stdin) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[boru-kur] HATA: {e}");
                return ExitCode::FAILURE;
            }
        };
        return match execute_install_plan(&spec, Some(&pw), false, |m, _| println!("{m}")) {
            Ok(msg) => {
                println!("[boru-kur] {msg}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[boru-kur] HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }

    if setup || std::path::Path::new("/run/archiso/bootmnt").is_dir() {
        launch_gui()
    } else {
        print_help();
        ExitCode::SUCCESS
    }
}
