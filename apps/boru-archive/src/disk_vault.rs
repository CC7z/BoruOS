//! LUKS2 virtual vault (.boruvault) & physical external disk encryption with BörüOS-exclusive keys.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rand::rngs::OsRng;
use rand::RngCore;
use serde_json::Value;

use crate::crypto::{derive_luks2_key_material, fingerprint_hex, key_fingerprint, BoruKeyMode};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockDeviceInfo {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub dev_type: String,
    pub fstype: String,
    pub label: String,
    pub mountpoint: String,
    pub removable: bool,
    pub transport: String,
    pub model: String,
    pub pkname: String,
    pub uuid: String,
    pub is_system_protected: bool,
    pub is_luks: bool,
    pub boru_key_mode: Option<BoruKeyMode>,
    pub boru_key_fp: Option<String>,
}

pub fn format_boru_luks_label(mode: BoruKeyMode, fp_hex: &str) -> String {
    match mode {
        BoruKeyMode::Universal => "BORU_U_V2".into(),
        BoruKeyMode::DeviceBound => {
            let short: String = fp_hex.chars().take(8).collect();
            format!("BORU_D_{short}")
        }
    }
}

pub fn parse_boru_luks_label(label: &str) -> Option<(BoruKeyMode, Option<String>)> {
    let trimmed = label.trim();
    if trimmed == "BORU_U_V2" {
        return Some((BoruKeyMode::Universal, None));
    }
    if let Some(rest) = trimmed.strip_prefix("BORU_D_") {
        return Some((BoruKeyMode::DeviceBound, Some(rest.to_string())));
    }
    None
}

pub fn generate_uuid_v4() -> String {
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

pub fn parse_lsblk_json(raw: &str) -> Result<Vec<BlockDeviceInfo>, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("lsblk JSON hatası: {e}"))?;
    let Some(arr) = val.get("blockdevices").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    let mut devices = Vec::new();
    let mut protected_names: HashSet<String> = HashSet::new();

    for item in arr {
        let name = str_field(item, "name");
        let path = str_field(item, "path");
        let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let dev_type = str_field(item, "type");
        let fstype = str_field(item, "fstype");
        let label = str_field(item, "label");
        let mountpoint = str_field(item, "mountpoint");
        let removable = item
            .get("rm")
            .and_then(|v| v.as_bool().or_else(|| v.as_u64().map(|n| n != 0)))
            .unwrap_or(false);
        let transport = str_field(item, "tran");
        let model = str_field(item, "model");
        let pkname = str_field(item, "pkname");
        let uuid = str_field(item, "uuid");

        if is_critical_mount(&mountpoint) {
            protected_names.insert(name.clone());
            if !pkname.is_empty() {
                protected_names.insert(pkname.clone());
            }
        }
        let is_luks = fstype.eq_ignore_ascii_case("crypto_LUKS");
        let (boru_key_mode, boru_key_fp) = if let Some((m, fp)) = parse_boru_luks_label(&label) {
            (Some(m), fp)
        } else {
            (None, None)
        };

        devices.push(BlockDeviceInfo {
            name,
            path,
            size,
            dev_type,
            fstype,
            label,
            mountpoint,
            removable,
            transport,
            model,
            pkname,
            uuid,
            is_system_protected: false,
            is_luks,
            boru_key_mode,
            boru_key_fp,
        });
    }

    // Propagate protection upward to parent disks and downward to sibling partitions
    let parents_to_protect: HashSet<String> = protected_names.clone();
    for d in &mut devices {
        if parents_to_protect.contains(&d.name)
            || (!d.pkname.is_empty() && parents_to_protect.contains(&d.pkname))
            || !d.mountpoint.is_empty()
        {
            d.is_system_protected = true;
        }
    }
    Ok(devices)
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn is_critical_mount(mp: &str) -> bool {
    matches!(mp, "/" | "/boot" | "/boot/efi" | "/home" | "/var" | "[SWAP]")
}

pub fn list_block_devices() -> Result<Vec<BlockDeviceInfo>, String> {
    let out = Command::new("lsblk")
        .args([
            "-J", "-b", "-l", "-o",
            "NAME,PATH,SIZE,TYPE,FSTYPE,LABEL,MOUNTPOINT,RM,TRAN,MODEL,PKNAME,UUID",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("lsblk çalıştırılamadı: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    parse_lsblk_json(&String::from_utf8_lossy(&out.stdout))
}

pub fn is_protected_device(dev_path: &str, devices: &[BlockDeviceInfo]) -> bool {
    let Some(dev) = devices.iter().find(|d| d.path == dev_path) else {
        return true; // Unknown device -> fail closed
    };
    if dev.is_system_protected || !dev.mountpoint.is_empty() {
        return true;
    }
    // Also reject whole disk if any child partition is protected or mounted
    devices
        .iter()
        .any(|c| c.pkname == dev.name && (c.is_system_protected || !c.mountpoint.is_empty()))
}

pub fn has_luks_toolchain() -> Result<(), String> {
    for tool in ["cryptsetup", "pkexec"] {
        let ok = Command::new("which")
            .arg(tool)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            || Path::new(&format!("/usr/sbin/{tool}")).is_file()
            || Path::new(&format!("/usr/bin/{tool}")).is_file();
        if !ok {
            return Err(format!(
                "'{tool}' aracı bu ortamda bulunamadı. LUKS2 işlemleri için Börü OS üzerinde cryptsetup ve polkit/pkexec gerekir."
            ));
        }
    }
    Ok(())
}

/// Pipe 64-byte key material over stdin into `pkexec sh` using an ephemeral 0600 tmpfs keyfile.
fn run_pkexec_with_key(script: &str, args: &[&str], key_bytes: &[u8]) -> Result<String, String> {
    let mut cmd = Command::new("pkexec");
    cmd.arg("sh")
        .arg("-c")
        .arg(script)
        .arg("_")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("pkexec başlatılamadı: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(key_bytes)
            .map_err(|e| format!("Anahtar akışı hatası: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("pkexec bekleme hatası: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            "Yetkili LUKS2 işlemi başarısız oldu veya iptal edildi.".into()
        } else {
            err
        })
    }
}

pub fn create_virtual_vault(
    vault_path: &Path,
    size_mb: u64,
    label_name: &str,
    passphrase: &str,
    key_mode: BoruKeyMode,
    device_key: Option<&[u8; 32]>,
) -> Result<String, String> {
    has_luks_toolchain()?;
    if size_mb < 32 {
        return Err("Sanal kasa boyutu en az 32 MB olmalıdır.".into());
    }
    if passphrase.is_empty() {
        return Err("Parola boş olamaz.".into());
    }
    let uuid = generate_uuid_v4();
    let fp = device_key
        .map(|dk| fingerprint_hex(&key_fingerprint(dk)))
        .unwrap_or_default();
    let luks_label = format_boru_luks_label(key_mode, &fp);
    let key = derive_luks2_key_material(passphrase, key_mode, device_key, &uuid)?;

    let mapper_name = format!(
        "boru_vault_{}",
        &uuid.replace('-', "")[..12]
    );
    let fs_label: String = label_name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .take(16)
        .collect();
    let safe_fs_label = if fs_label.is_empty() { "BoruKasa" } else { &fs_label };

    let script = r#"
set -eu
umask 077
VP="$1"; SZ="$2"; UUID="$3"; LLABEL="$4"; MNAME="$5"; FLABEL="$6"
KF=$(mktemp /run/boru-kf.XXXXXX)
trap 'cryptsetup close "$MNAME" >/dev/null 2>&1 || true; rm -f "$KF"' EXIT
cat > "$KF"
fallocate -l "${SZ}M" "$VP" || dd if=/dev/zero of="$VP" bs=1M count="$SZ" status=none
chmod 600 "$VP"
cryptsetup luksFormat --type luks2 --batch-mode --uuid "$UUID" --label "$LLABEL" --cipher aes-xts-plain64 --key-size 512 "$VP" "$KF"
cryptsetup open --type luks2 --key-file "$KF" "$VP" "$MNAME"
mkfs.ext4 -q -L "$FLABEL" "/dev/mapper/$MNAME"
cryptsetup close "$MNAME"
"#;
    let sz_str = size_mb.to_string();
    let vp_str = vault_path.to_string_lossy().into_owned();
    run_pkexec_with_key(
        script,
        &[&vp_str, &sz_str, &uuid, &luks_label, &mapper_name, safe_fs_label],
        key.as_ref(),
    )?;
    Ok(format!("BörüOS şifreli kasa oluşturuldu: {}", vault_path.display()))
}

pub fn unlock_and_mount_luks(
    target_path: &Path,
    passphrase: &str,
    key_mode: BoruKeyMode,
    device_key: Option<&[u8; 32]>,
    mount_dir: &Path,
) -> Result<PathBuf, String> {
    has_luks_toolchain()?;
    if passphrase.is_empty() {
        return Err("Parola boş olamaz.".into());
    }
    let tp_str = target_path.to_string_lossy().into_owned();
    let uuid_out = Command::new("cryptsetup")
        .args(["luksUUID", &tp_str])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("UUID okunamadı: {e}"))?;
    let uuid = if uuid_out.status.success() {
        String::from_utf8_lossy(&uuid_out.stdout).trim().to_string()
    } else {
        // Fallback via pkexec when device header isn't world-readable
        let out = Command::new("pkexec")
            .args(["cryptsetup", "luksUUID", &tp_str])
            .output()
            .map_err(|e| format!("pkexec luksUUID hatası: {e}"))?;
        if !out.status.success() {
            return Err("LUKS2 UUID okunamadı.".into());
        }
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    let key = derive_luks2_key_material(passphrase, key_mode, device_key, &uuid)?;
    let mapper_name = format!("boru_luks_{}", &uuid.replace('-', "").chars().take(12).collect::<String>());
    let mp_str = mount_dir.to_string_lossy().into_owned();

    let script = r#"
set -eu
umask 077
TP="$1"; MNAME="$2"; MP="$3"
KF=$(mktemp /run/boru-kf.XXXXXX)
trap 'rm -f "$KF"' EXIT
cat > "$KF"
cryptsetup open --type luks2 --key-file "$KF" "$TP" "$MNAME"
mkdir -p "$MP"
mount "/dev/mapper/$MNAME" "$MP"
"#;
    run_pkexec_with_key(script, &[&tp_str, &mapper_name, &mp_str], key.as_ref())?;
    Ok(mount_dir.to_path_buf())
}

pub fn unmount_and_lock_luks(mount_dir: &Path, target_path: &Path) -> Result<String, String> {
    has_luks_toolchain()?;
    let mp_str = mount_dir.to_string_lossy().into_owned();
    let tp_str = target_path.to_string_lossy().into_owned();
    let script = r#"
set -eu
MP="$1"; TP="$2"
SRC=$(findmnt -no SOURCE "$MP" 2>/dev/null || true)
umount "$MP" 2>/dev/null || true
if [ -n "$SRC" ]; then
  MNAME=$(basename "$SRC")
  cryptsetup close "$MNAME" 2>/dev/null || true
fi
UUID=$(cryptsetup luksUUID "$TP" 2>/dev/null || true)
if [ -n "$UUID" ]; then
  M2="boru_luks_$(echo "$UUID" | tr -d '-' | cut -c1-12)"
  cryptsetup close "$M2" 2>/dev/null || true
fi
"#;
    run_pkexec_with_key(script, &[&mp_str, &tp_str], b"")?;
    Ok("Kasa/disk kilitlendi.".into())
}

pub fn encrypt_physical_partition(
    dev_path: &str,
    passphrase: &str,
    key_mode: BoruKeyMode,
    device_key: Option<&[u8; 32]>,
    fs_label: &str,
) -> Result<String, String> {
    has_luks_toolchain()?;
    let devices = list_block_devices()?;
    if is_protected_device(dev_path, &devices) {
        return Err(
            "GÜVENLİK ENGELİ: Sistem diski veya bağlı bir bölüm şifrelenemez!".into(),
        );
    }
    if passphrase.is_empty() {
        return Err("Parola boş olamaz.".into());
    }
    let uuid = generate_uuid_v4();
    let fp = device_key
        .map(|dk| fingerprint_hex(&key_fingerprint(dk)))
        .unwrap_or_default();
    let luks_label = format_boru_luks_label(key_mode, &fp);
    let key = derive_luks2_key_material(passphrase, key_mode, device_key, &uuid)?;
    let mapper_name = format!("boru_disk_{}", &uuid.replace('-', "")[..12]);
    let safe_label: String = fs_label
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .take(16)
        .collect();
    let final_label = if safe_label.is_empty() { "BoruDisk" } else { &safe_label };

    let script = r#"
set -eu
umask 077
DEV="$1"; UUID="$2"; LLABEL="$3"; MNAME="$4"; FLABEL="$5"
KF=$(mktemp /run/boru-kf.XXXXXX)
trap 'cryptsetup close "$MNAME" >/dev/null 2>&1 || true; rm -f "$KF"' EXIT
cat > "$KF"
cryptsetup luksFormat --type luks2 --batch-mode --uuid "$UUID" --label "$LLABEL" --cipher aes-xts-plain64 --key-size 512 "$DEV" "$KF"
cryptsetup open --type luks2 --key-file "$KF" "$DEV" "$MNAME"
mkfs.ext4 -q -L "$FLABEL" "/dev/mapper/$MNAME"
cryptsetup close "$MNAME"
"#;
    run_pkexec_with_key(
        script,
        &[dev_path, &uuid, &luks_label, &mapper_name, final_label],
        key.as_ref(),
    )?;
    Ok(format!("Bölüm BörüOS LUKS2 ile şifrelendi: {dev_path}"))
}
