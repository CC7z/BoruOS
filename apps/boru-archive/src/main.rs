//! On-demand archive operations for Dizin and the terminal.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use boru_archive::archive_engine::{
    add_to_archive, check_zip_bomb, create_archive, delete_from_archive, extract_archive,
    inspect_archive, read_gzip_uncompressed_size, read_zstd_content_size, test_archive_integrity,
    validate_entry_path,
};
use boru_archive::config::{load_config_from, save_config_to, ArchiveConfig};
use boru_archive::crypto::{
    decrypt_to_dir, encrypt_path_with_kdf, ensure_device_key,
    ensure_device_key_at, evaluate_password_strength, inspect_boruenc_header,
    parse_device_key_text, secure_wipe_path, verify_boruenc_integrity, BoruKeyMode, KdfParams,
};
use boru_archive::disk_vault::{is_protected_device, parse_lsblk_json};
use boru_archive::tree::{turkish_contains, ArchiveEntry, ArchiveTree};

fn print_help() {
    println!(
        "boru-archive - Börü OS v2.0 Arşiv işlemleri\n\
         Dizin sağ tık menüsünden de kullanılabilir.\n\n\
         Kullanım:\n  \
           boru-archive [--pack | --unpack] DOSYA\n  \
           boru-archive --list <arşiv>\n  \
           boru-archive --extract <arşiv> --to <dizin>\n  \
           boru-archive --compress <kaynaklar...> --out <arşiv> [--level 1-9]\n  \
           boru-archive --encrypt <kaynak> --out <dosya.boruenc> --password <parola> [--device-key]\n  \
           boru-archive --decrypt <dosya.boruenc> --to <dizin> --password <parola>\n  \
           boru-archive --verify <dosya> [--password <parola>]\n\n\
         Seçenekler:\n  \
           --check      GTK4 başlatmadan kapsamlı çevrimdışı duman testi çalıştır\n  \
           --help, -h   Bu yardım metnini göster"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--check") {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-archive] self-check FAIL: {e}");
                ExitCode::from(1)
            }
        };
    }

    if let Some(code) = try_cli_mode(&args) {
        return code;
    }

    let (path, pack) = match args.as_slice() {
        [] => { print_help(); return ExitCode::SUCCESS; }
        [path] if !path.starts_with('-') => (path, false),
        [op, path] if op == "--pack" || op == "--unpack" => (path, op == "--pack"),
        _ => { print_help(); return ExitCode::from(2); }
    };
    match adjacent(Path::new(path), pack) {
        Ok(path) => { println!("{}", path.display()); ExitCode::SUCCESS }
        Err(e) => { eprintln!("{e}"); ExitCode::FAILURE }
    }
}

// A context action never merges with an existing folder or overwrites a previous ZIP.
fn adjacent(path: &Path, pack: bool) -> Result<PathBuf, String> {
    let cancel = AtomicBool::new(false);
    let parent = path.parent().ok_or("Üst dizin yok")?;
    if pack {
        let mut name = path.file_name().ok_or("Geçersiz dosya adı")?.to_owned();
        name.push(".zip");
        let out = parent.join(name);
        let tmp = parent.join(format!(".boru-{}.zip", rand::random::<u64>()));
        fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
        let result = create_archive(&[path.to_owned()], &tmp, 6, None, &cancel, &|_, _| {})
            .and_then(|_| fs::hard_link(&tmp, &out).map_err(|e| format!("ZIP oluşturulamadı: {e}")));
        let _ = fs::remove_file(tmp);
        result.map(|_| out)
    } else {
        let stem = boru_archive::archive_engine::strip_archive_stem(path);
        let out = parent.join(format!("{stem} (çıkarılan)"));
        fs::create_dir(&out).map_err(|e| format!("Yeni klasör oluşturulamadı: {e}"))?;
        let result = extract_archive(path, &out, false, None, None, &cancel, &|_, _| {});
        if result.is_err() { let _ = fs::remove_dir(&out); }
        result
    }
}

fn find_flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

fn try_cli_mode(args: &[String]) -> Option<ExitCode> {
    let cancel = AtomicBool::new(false);

    if let Some(path) = find_flag_value(args, "--list") {
        let pw = find_flag_value(args, "--password");
        return Some(match inspect_archive(Path::new(&path), pw.as_deref()) {
            Ok(sum) => {
                for e in sum.entries {
                    println!("{:>12}  {}", e.size, e.name);
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[boru-archive] Hata: {e}");
                ExitCode::from(1)
            }
        });
    }

    if let Some(path) = find_flag_value(args, "--extract") {
        let dest = find_flag_value(args, "--to").unwrap_or_else(|| ".".into());
        let pw = find_flag_value(args, "--password");
        return Some(
            match extract_archive(
                Path::new(&path),
                Path::new(&dest),
                true,
                None,
                pw.as_deref(),
                &cancel,
                &|_, _| {},
            ) {
                Ok(out) => {
                    println!("Çıkartıldı: {}", out.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[boru-archive] Hata: {e}");
                    ExitCode::from(1)
                }
            },
        );
    }

    if let Some(pos) = args.iter().position(|a| a == "--compress") {
        let mut sources = Vec::new();
        for a in &args[pos + 1..] {
            if a.starts_with("--") {
                break;
            }
            sources.push(PathBuf::from(a));
        }
        let Some(out) = find_flag_value(args, "--out") else {
            eprintln!("[boru-archive] Hata: --out gerekli");
            return Some(ExitCode::from(2));
        };
        let level = find_flag_value(args, "--level")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(6);
        let pw = find_flag_value(args, "--password");
        return Some(
            match create_archive(&sources, Path::new(&out), level, pw.as_deref(), &cancel, &|_, _| {}) {
                Ok(msg) => {
                    println!("{msg}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[boru-archive] Hata: {e}");
                    ExitCode::from(1)
                }
            },
        );
    }

    if let Some(src) = find_flag_value(args, "--encrypt") {
        let Some(out) = find_flag_value(args, "--out") else {
            eprintln!("[boru-archive] Hata: --out gerekli");
            return Some(ExitCode::from(2));
        };
        let Some(pw) = find_flag_value(args, "--password") else {
            eprintln!("[boru-archive] Hata: --password gerekli");
            return Some(ExitCode::from(2));
        };
        let km = if args.iter().any(|a| a == "--device-key") {
            BoruKeyMode::DeviceBound
        } else {
            BoruKeyMode::Universal
        };
        let dk = if km == BoruKeyMode::DeviceBound {
            match ensure_device_key() {
                Ok(k) => Some(k),
                Err(e) => {
                    eprintln!("[boru-archive] Hata: {e}");
                    return Some(ExitCode::from(1));
                }
            }
        } else {
            None
        };
        return Some(
            match boru_archive::crypto::encrypt_path(
                Path::new(&src),
                Path::new(&out),
                &boru_archive::crypto::EncryptConfig {
                    passphrase: &pw,
                    key_mode: km,
                    device_key: dk.as_ref(),
                    secure_wipe: false,
                },
                &cancel,
                &|_, _| {},
            ) {
                Ok(msg) => {
                    println!("{msg}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[boru-archive] Hata: {e}");
                    ExitCode::from(1)
                }
            },
        );
    }

    if let Some(src) = find_flag_value(args, "--decrypt") {
        let dest = find_flag_value(args, "--to").unwrap_or_else(|| ".".into());
        let Some(pw) = find_flag_value(args, "--password") else {
            eprintln!("[boru-archive] Hata: --password gerekli");
            return Some(ExitCode::from(2));
        };
        let dk = ensure_device_key().ok();
        return Some(
            match decrypt_to_dir(Path::new(&src), Path::new(&dest), &pw, dk.as_ref(), &cancel, &|_, _| {}) {
                Ok(p) => {
                    println!("Çözüldü: {}", p.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[boru-archive] Hata: {e}");
                    ExitCode::from(1)
                }
            },
        );
    }

    if let Some(path) = find_flag_value(args, "--verify") {
        let pw = find_flag_value(args, "--password");
        let p = Path::new(&path);
        return Some(if boru_archive::archive_engine::ArchiveFormat::detect(p) == boru_archive::archive_engine::ArchiveFormat::BoruEnc {
            let dk = ensure_device_key().ok();
            match verify_boruenc_integrity(p, pw.as_deref().unwrap_or(""), dk.as_ref(), &cancel, &|_, _| {}) {
                Ok(m) => {
                    println!("{m}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[boru-archive] Hata: {e}");
                    ExitCode::from(1)
                }
            }
        } else {
            match test_archive_integrity(p, pw.as_deref(), &cancel, &|_, _| {}) {
                Ok(m) => {
                    println!("{m}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("[boru-archive] Hata: {e}");
                    ExitCode::from(1)
                }
            }
        });
    }

    None
}

fn run_self_check() -> Result<(), String> {
    let base = env::temp_dir().join(format!("boru-archive-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    let result = (|| -> Result<(), String> {
        let cancel = AtomicBool::new(false);
        let dir_a = base.join("a");
        let dir_b = base.join("b");
        fs::create_dir_all(&dir_a).map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir_b).map_err(|e| e.to_string())?;
        let f1 = dir_a.join("alfa.txt");
        let f2 = dir_b.join("beta.txt");
        let payload = "Börü OS arşiv testi — İstanbul Öğrenci\n".repeat(40);
        fs::write(&f1, &payload).map_err(|e| e.to_string())?;
        fs::write(&f2, "ikinci dosya").map_err(|e| e.to_string())?;

        // 1. Multi-parent tar.zst + pre-extraction size + integrity + selective extract + modify
        let tzst = base.join("multi.tar.zst");
        create_archive(&[f1.clone(), f2.clone()], &tzst, 6, None, &cancel, &|_, _| {})?;
        let sum_zst = inspect_archive(&tzst, None)?;
        if sum_zst.file_count != 2 || sum_zst.uncompressed_size != Some((payload.len() + 12) as u64) {
            return Err(format!("tar.zst boyut/öğe uyuşmazlığı: {sum_zst:?}"));
        }
        test_archive_integrity(&tzst, None, &cancel, &|_, _| {})?;
        let sel_out = base.join("sel_out");
        extract_archive(&tzst, &sel_out, false, Some(&["beta.txt".into()]), None, &cancel, &|_, _| {})?;
        if !sel_out.join("beta.txt").is_file() || sel_out.join("alfa.txt").exists() {
            return Err("Seçili öğe çıkartma başarısız".into());
        }

        // 2. ZIP plain + AES-256 encrypted + add/delete
        let z_plain = base.join("plain.zip");
        create_archive(std::slice::from_ref(&f1), &z_plain, 6, None, &cancel, &|_, _| {})?;
        add_to_archive(&z_plain, std::slice::from_ref(&f2), None, 6, &cancel, &|_, _| {})?;
        let s_add = inspect_archive(&z_plain, None)?;
        if s_add.file_count != 2 {
            return Err("ZIP ekleme başarısız".into());
        }
        delete_from_archive(&z_plain, &["beta.txt".into()], None, 6, &cancel, &|_, _| {})?;
        let s_del = inspect_archive(&z_plain, None)?;
        if s_del.file_count != 1 {
            return Err("ZIP silme başarısız".into());
        }

        let z_enc = base.join("enc.zip");
        create_archive(std::slice::from_ref(&f1), &z_enc, 6, Some("BoruPass#1"), &cancel, &|_, _| {})?;
        let s_enc = inspect_archive(&z_enc, None)?;
        if !s_enc.is_encrypted {
            return Err("AES-256 ZIP şifreli bayrağı algılanmadı".into());
        }
        let z_out = base.join("zip_enc_out");
        extract_archive(&z_enc, &z_out, false, None, Some("BoruPass#1"), &cancel, &|_, _| {})?;
        if fs::read_to_string(z_out.join("alfa.txt")).map_err(|e| e.to_string())? != payload {
            return Err("AES-256 ZIP içerik uyuşmazlığı".into());
        }

        // 3. Single-file .zst frame header & .gz ISIZE pre-extraction size detection
        let single_zst = base.join("tek.txt.zst");
        {
            let out_f = fs::File::create(&single_zst).map_err(|e| e.to_string())?;
            let mut enc = zstd::stream::Encoder::new(out_f, 3).map_err(|e| e.to_string())?;
            enc.set_pledged_src_size(Some(payload.len() as u64)).map_err(|e| e.to_string())?;
            enc.write_all(payload.as_bytes()).map_err(|e| e.to_string())?;
            enc.finish().map_err(|e| e.to_string())?;
        }
        if read_zstd_content_size(&single_zst) != Some(payload.len() as u64) {
            return Err("Zstd frame header O(1) boyut algılama başarısız".into());
        }

        let single_gz = base.join("tek.txt.gz");
        {
            let out_f = fs::File::create(&single_gz).map_err(|e| e.to_string())?;
            let mut enc = flate2::write::GzEncoder::new(out_f, flate2::Compression::default());
            enc.write_all(payload.as_bytes()).map_err(|e| e.to_string())?;
            enc.finish().map_err(|e| e.to_string())?;
        }
        if read_gzip_uncompressed_size(&single_gz) != Some(payload.len() as u64) {
            return Err("Gzip açık boyut algılama başarısız".into());
        }

        // 4. Security guards: Zip-Slip & Zip-Bomb
        for bad in ["../../evil.txt", "/etc/evil", "C:\\Windows\\evil.dll", "a/../../b"] {
            if validate_entry_path(bad).is_ok() {
                return Err(format!("Güvensiz yol engellenmedi: {bad}"));
            }
        }
        if check_zip_bomb(1024, 500 * 1024 * 1024, 10).is_none() {
            return Err("Zip-Bomb uyarısı tetiklenmedi".into());
        }

        // 5. Folder tree (>1500 entries, proving zero 500-item limit!) + Turkish-insensitive search
        let mut many = Vec::with_capacity(1600);
        for i in 0..1600usize {
            many.push(ArchiveEntry {
                name: format!("proje/modul_{}/dosya_{i}.rs", i % 5),
                size: 100,
                packed: 40,
                is_dir: false,
                is_symlink: false,
                is_encrypted: false,
                modified: String::new(),
            });
        }
        let tree = ArchiveTree::build(&many);
        if tree.node("").unwrap().total_files != 1600
            || tree.node("").unwrap().total_uncompressed != 160_000
            || tree.dir_count() != 6
        {
            return Err("Sanal klasör ağacı toplamları hatalı".into());
        }
        if !turkish_contains("İstanbul_Öğrenci_Listesi", "istanbul_ogrenci") {
            return Err("Türkçe duyarsız arama başarısız".into());
        }

        // 6. BörüOS Exclusive Encryption (.boruenc v2) + tamper + truncation + .borukey
        let fast_kdf = KdfParams {
            m_cost_kib: 4096,
            t_cost: 1,
            p_cost: 1,
        };
        let enc_u = base.join("alfa.boruenc");
        encrypt_path_with_kdf(
            &f1,
            &enc_u,
            "SüperGizli!99",
            BoruKeyMode::Universal,
            None,
            fast_kdf,
            false,
            &cancel,
            &|_, _| {},
        )?;
        let hdr = inspect_boruenc_header(&enc_u)?;
        if hdr.key_mode != BoruKeyMode::Universal || hdr.version != 2 {
            return Err("BörüEnc başlık bilgisi hatalı".into());
        }
        verify_boruenc_integrity(&enc_u, "SüperGizli!99", None, &cancel, &|_, _| {})?;
        if decrypt_to_dir(&enc_u, &base.join("bad_pw"), "yanlis", None, &cancel, &|_, _| {}).is_ok() {
            return Err("Yanlış parola reddedilmeliydi".into());
        }
        // 1-bit tamper test
        let mut tampered = fs::read(&enc_u).map_err(|e| e.to_string())?;
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        let enc_bad = base.join("tampered.boruenc");
        fs::write(&enc_bad, &tampered).map_err(|e| e.to_string())?;
        if verify_boruenc_integrity(&enc_bad, "SüperGizli!99", None, &cancel, &|_, _| {}).is_ok() {
            return Err("1-bit kurcalama Poly1305 tarafından yakalanmalıydı".into());
        }
        // Truncation test
        let enc_trunc = base.join("trunc.boruenc");
        fs::write(&enc_trunc, &tampered[..tampered.len() / 2]).map_err(|e| e.to_string())?;
        if verify_boruenc_integrity(&enc_trunc, "SüperGizli!99", None, &cancel, &|_, _| {}).is_ok() {
            return Err("Kesilmiş dosya reddedilmeliydi".into());
        }
        // Device-bound .borukey test + directory encryption
        let key_p = base.join("dev.borukey");
        let dk = ensure_device_key_at(&key_p)?;
        let parsed_dk = parse_device_key_text(&fs::read_to_string(&key_p).map_err(|e| e.to_string())?)?;
        if dk != parsed_dk {
            return Err(".borukey ayrıştırma uyuşmazlığı".into());
        }
        let enc_dir = base.join("dir_a.boruenc");
        encrypt_path_with_kdf(
            &dir_a,
            &enc_dir,
            "KlasorSifre#2",
            BoruKeyMode::DeviceBound,
            Some(&dk),
            fast_kdf,
            false,
            &cancel,
            &|_, _| {},
        )?;
        let wrong_dk = [0xAAu8; 32];
        if decrypt_to_dir(&enc_dir, &base.join("wrong_k"), "KlasorSifre#2", Some(&wrong_dk), &cancel, &|_, _| {}).is_ok() {
            return Err("Yanlış cihaz anahtarı reddedilmeliydi".into());
        }
        let dir_dec_out = base.join("dir_dec_out");
        decrypt_to_dir(&enc_dir, &dir_dec_out, "KlasorSifre#2", Some(&dk), &cancel, &|_, _| {})?;
        if fs::read_to_string(dir_dec_out.join("a").join("alfa.txt")).map_err(|e| e.to_string())? != payload {
            return Err("Klasör şifre çözme içerik uyuşmazlığı".into());
        }

        // Secure wipe test
        let wipe_f = base.join("wipe_me.txt");
        fs::write(&wipe_f, "secret bytes").map_err(|e| e.to_string())?;
        secure_wipe_path(&wipe_f)?;
        if wipe_f.exists() {
            return Err("Güvenli silme dosyayı kaldırmadı".into());
        }

        // Password strength
        let (weak_s, _) = evaluate_password_strength("1234");
        let (strong_s, _) = evaluate_password_strength("BörüOS!2026#GüvenliKasa");
        if !(weak_s < 40 && strong_s >= 70) {
            return Err(format!("Parola gücü aralığı hatalı: {weak_s} / {strong_s}"));
        }

        // 7. System disk protection guard
        let sample_lsblk = r#"{
            "blockdevices": [
                {"name":"nvme0n1","path":"/dev/nvme0n1","size":512000000000,"type":"disk","rm":false,"pkname":null,"mountpoint":null},
                {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","size":511000000000,"type":"part","rm":false,"pkname":"nvme0n1","mountpoint":"/"},
                {"name":"sdb","path":"/dev/sdb","size":32000000000,"type":"disk","rm":true,"pkname":null,"mountpoint":null},
                {"name":"sdb1","path":"/dev/sdb1","size":31000000000,"type":"part","rm":true,"pkname":"sdb","mountpoint":null}
            ]
        }"#;
        let devs = parse_lsblk_json(sample_lsblk)?;
        if !is_protected_device("/dev/nvme0n1", &devs) || !is_protected_device("/dev/nvme0n1p2", &devs) {
            return Err("Sistem diski koruması başarısız".into());
        }
        if is_protected_device("/dev/sdb1", &devs) {
            return Err("Bağlı olmayan harici USB bölümü yanlışlıkla kilitlendi".into());
        }

        // 8. Config round-trip
        let cfg_p = base.join("archive.json");
        let mut cfg = ArchiveConfig {
            borudrop_enabled: false,
            ..Default::default()
        };
        cfg.record_recent(&tzst);
        cfg.record_vault("TestKasa", &base.join("test.boruvault"));
        save_config_to(&cfg, &cfg_p)?;
        let loaded = load_config_from(&cfg_p);
        if loaded != cfg {
            return Err("ArchiveConfig round-trip başarısız".into());
        }

        Ok(())
    })();

    let _ = fs::remove_dir_all(&base);
    result?;
    println!("[boru-archive] self-check OK");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_self_check_passes() {
        run_self_check().expect("boru-archive self-check must pass");
    }

    #[test]
    fn test_luks2_key_derivation_uniqueness() {
        use boru_archive::crypto::derive_luks2_key_material;
        let dk1 = [0x11u8; 32];
        let dk2 = [0x22u8; 32];
        let k_a = derive_luks2_key_material("pw", BoruKeyMode::Universal, None, "uuid-1").unwrap();
        let k_b = derive_luks2_key_material("pw", BoruKeyMode::Universal, None, "uuid-1").unwrap();
        let k_c = derive_luks2_key_material("pw", BoruKeyMode::Universal, None, "uuid-2").unwrap();
        let k_d = derive_luks2_key_material("pw", BoruKeyMode::DeviceBound, Some(&dk1), "uuid-1").unwrap();
        let k_e = derive_luks2_key_material("pw", BoruKeyMode::DeviceBound, Some(&dk2), "uuid-1").unwrap();

        assert_eq!(k_a.as_ref(), k_b.as_ref());
        assert_ne!(k_a.as_ref(), k_c.as_ref());
        assert_ne!(k_a.as_ref(), k_d.as_ref());
        assert_ne!(k_d.as_ref(), k_e.as_ref());
    }
}
