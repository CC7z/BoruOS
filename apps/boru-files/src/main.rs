//! boru-files - Börü OS Klasörler (Native Rust + GTK4, v2.0 design system).

mod fs_ops;
mod preview;
mod thumbnails;
mod ui;
mod win_bridge;

use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use boru_ui_rs::{build_gtk4_css, ThemeController};
use gtk4::gio;
use gtk4::prelude::*;
use gtk4::Application;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::fs_ops::{
    copy_or_move_paths, detect_preview_kind, list_directory_entries, parse_uri_list,
    read_archive_preview_lines, PreviewKind, SortField, SortOrder,
};
use crate::win_bridge::{fetch_boru_win_sidebar, parse_boru_win_paths, to_json_value};

fn print_help() {
    println!(
        "boru-files - Börü OS Klasörler (Rust + GTK4 Dosya Yöneticisi v2.0)\n\n\
         Kullanım:\n  boru-files [seçenekler] [klasör...]\n\n\
         Seçenekler:\n  \
           --check      GTK4 başlatmadan çevrimdışı duman testi çalıştır\n  \
           --win-json   Sanal C:\\, Dual-Boot Windows ve çıkarılabilir diskleri JSON yazdır\n  \
           --help, -h   Bu yardım metnini göster"
    );
}

fn run_self_check() -> Result<(), String> {
    let base = env::temp_dir().join(format!("boru-files-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(base.join("klasor")).map_err(|e| e.to_string())?;
    fs::write(base.join("notes.md"), "# Başlık\nMerhaba\n").map_err(|e| e.to_string())?;
    fs::write(base.join("pic.png"), b"\x89PNG\r\n\x1a\n").map_err(|e| e.to_string())?;
    fs::write(base.join(".hidden"), "x").map_err(|e| e.to_string())?;

    let entries = list_directory_entries(&base, false, SortField::Name, SortOrder::Asc)?;
    if entries.len() != 3 || !entries[0].is_dir || entries[0].name != "klasor" {
        return Err(format!("Beklenen sıralama/sayı hatalı: {:?}", entries));
    }
    let by_size = list_directory_entries(&base, false, SortField::Size, SortOrder::Desc)?;
    if !by_size[0].is_dir || by_size[1].name != "notes.md" {
        return Err("Boyut sıralaması hatalı".into());
    }
    if detect_preview_kind(&base.join("notes.md")) != PreviewKind::Text {
        return Err("Metin önizleme türü hatalı".into());
    }
    if detect_preview_kind(&base.join("pic.png")) != PreviewKind::Image {
        return Err("Görsel önizleme türü hatalı".into());
    }
    if detect_preview_kind(&base.join("klasor")) != PreviewKind::Directory {
        return Err("Klasör önizleme türü hatalı".into());
    }

    let zpath = base.join("test.zip");
    {
        let f = fs::File::create(&zpath).map_err(|e| e.to_string())?;
        let mut zw = ZipWriter::new(f);
        zw.start_file("ic/dosya.txt", SimpleFileOptions::default())
            .map_err(|e| e.to_string())?;
        zw.write_all(b"selam").map_err(|e| e.to_string())?;
        zw.finish().map_err(|e| e.to_string())?;
    }
    if detect_preview_kind(&zpath) != PreviewKind::Archive {
        return Err("Arşiv türü algılanamadı".into());
    }
    let lines = read_archive_preview_lines(&zpath, 10);
    if !lines.iter().any(|l| l.contains("ic/dosya.txt")) {
        return Err(format!("Zip önizlemesi eksik: {:?}", lines));
    }

    // Copy + collision + self-guard
    let dest = base.join("hedef");
    fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    copy_or_move_paths(&[base.join("notes.md")], &dest, false)?;
    if !dest.join("notes.md").is_file() {
        return Err("Kopyalama başarısız".into());
    }
    if copy_or_move_paths(&[base.join("klasor")], &base.join("klasor"), true).is_ok() {
        return Err("Klasörü kendi içine taşıma engellenmeliydi".into());
    }

    // URI list parsing
    let uris = parse_uri_list("file:///tmp/merhaba%20dunya.txt\n# comment\n/tmp/a.txt\n");
    if uris.len() != 2 || uris[0] != std::path::Path::new("/tmp/merhaba dunya.txt") {
        return Err(format!("URI ayrıştırma hatalı: {:?}", uris));
    }

    // boru-win JSON parsing
    let sample = serde_json::json!({
        "virtual_c": {
            "paths": {
                "drive_c": "/var/lib/boru-win/prefixes/default/drive_c",
                "appdata": "/tmp/appdata"
            },
            "exists": { "drive_c": true, "appdata": false }
        },
        "dual_boot_windows": [{
            "device": "/dev/nvme0n1p3",
            "label": "Windows",
            "mounted": false
        }]
    });
    let parsed = parse_boru_win_paths(Some(&sample));
    if parsed.virtual_c.len() != 2 || parsed.dual_boot.len() != 1 {
        return Err("boru-win JSON ayrıştırma hatalı".into());
    }

    // Verify v2.0 stylesheet tokens
    for mode in ["light", "dark"] {
        let css = build_gtk4_css(mode);
        if !css.contains("border: none;")
            || !css.contains("border-radius: 20px;")
            || !css.contains("min-height: 12px;")
            || !css.contains("9999px 0px 0px 9999px")
        {
            return Err(format!("CSS v2.0 token eksik ({mode})"));
        }
    }

    let _ = fs::remove_dir_all(&base);
    println!("[boru-files] self-check OK");
    Ok(())
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let mut initial_paths: Vec<PathBuf> = Vec::new();

    for arg in &raw_args {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                return match run_self_check() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-files] self-check FAILED: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--win-json" => {
                let data = fetch_boru_win_sidebar();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&to_json_value(&data)).unwrap_or_else(|_| "{}".into())
                );
                return ExitCode::SUCCESS;
            }
            other if !other.starts_with('-') => {
                let p = PathBuf::from(other);
                initial_paths.push(if p.is_dir() {
                    p
                } else {
                    p.parent().map(PathBuf::from).unwrap_or_else(crate::fs_ops::home_dir)
                });
            }
            _ => {}
        }
    }

    let app = Application::builder()
        .application_id("org.boruos.files")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    let paths_clone = initial_paths;
    app.connect_startup(|_| {
        let _theme = ThemeController::install();
        std::mem::forget(_theme);
    });
    app.connect_activate(move |a| {
        ui::build_and_present(a, paths_clone.clone());
    });

    // Empty slice passed so GTK doesn't choke on custom flags
    let exit = app.run_with_args::<&str>(&[]);
    if exit == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_check_passes() {
        run_self_check().expect("boru-files self-check must succeed");
    }
}
