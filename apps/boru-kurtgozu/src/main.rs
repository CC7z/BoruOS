//! boru-kurtgozu - Görü: Evrensel Fotoğraf, Video, Apple Medya Görüntüleyici & Dönüştürücü
//! (Native Rust + GTK4, Börü OS v2.0 design system).

mod converter;
mod decoder;
mod formats;
mod metadata;
mod ui;
mod gallery;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use boru_ui_rs::{build_gtk4_css, ThemeController};
use gtk4::gio;
use gtk4::prelude::*;
use gtk4::Application;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

use crate::converter::{convert_single, resolve_collision_safe_output, ConvertOptions, ConvertTarget};
use crate::decoder::{decode_image_full, save_transformed_image, ImageTransform};
use crate::formats::discover_media;
use crate::metadata::read_metadata_path;

fn print_help() {
    println!(
        "boru-kurtgozu - Görü (Rust + GTK4 Evrensel Medya Görüntüleyici & Dönüştürücü v2.0)\n\n\
         Kullanım:\n  \
           boru-kurtgozu [dosya_veya_klasör]\n  \
           boru-kurtgozu --meta <dosya>\n  \
           boru-kurtgozu convert <girdi> --to <format> [--out <yol>] [--quality <1-100>] [--hdr-to-sdr] [--strip-gps] [--no-exif]\n\n\
         Seçenekler:\n  \
           --check      GTK4 başlatmadan çevrimdışı duman testi çalıştır\n  \
           --meta       Dosyanın EXIF/ISO-BMFF/ffprobe meta verilerini JSON yazdır\n  \
           --help, -h   Bu yardım metnini göster"
    );
}

fn build_synthetic_exif_jpeg_with_gps() -> Vec<u8> {
    // Build a minimal TIFF little-endian block with Make="Apple", Model="iPhone 15 Pro",
    // Orientation=1, and a GPSInfoIFD pointer (tag 0x8825).
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II*\0");
    tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset

    // IFD0: 4 entries (Make, Model, Orientation, GPSInfoIFD)
    tiff.extend_from_slice(&4u16.to_le_bytes());
    let data_base: u32 = 8 + 2 + 4 * 12 + 4; // 62
    let make_bytes = b"Apple\0";
    let model_bytes = b"iPhone 15 Pro\0";
    let make_off = data_base;
    let model_off = make_off + make_bytes.len() as u32;
    let gps_off = model_off + model_bytes.len() as u32;

    // 0x010F Make (ASCII)
    tiff.extend_from_slice(&0x010Fu16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&(make_bytes.len() as u32).to_le_bytes());
    tiff.extend_from_slice(&make_off.to_le_bytes());
    // 0x0110 Model (ASCII)
    tiff.extend_from_slice(&0x0110u16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&(model_bytes.len() as u32).to_le_bytes());
    tiff.extend_from_slice(&model_off.to_le_bytes());
    // 0x0112 Orientation (SHORT)
    tiff.extend_from_slice(&0x0112u16.to_le_bytes());
    tiff.extend_from_slice(&3u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0u16.to_le_bytes());
    // 0x8825 GPSInfoIFD (LONG)
    tiff.extend_from_slice(&0x8825u16.to_le_bytes());
    tiff.extend_from_slice(&4u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&gps_off.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD

    tiff.extend_from_slice(make_bytes);
    tiff.extend_from_slice(model_bytes);

    // GPS IFD: 1 dummy entry (GPSLatitudeRef = 'N')
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0001u16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&2u32.to_le_bytes());
    tiff.extend_from_slice(b"N\0\0\0");
    tiff.extend_from_slice(&0u32.to_le_bytes());

    let mut jpg = Vec::new();
    jpg.extend_from_slice(&[0xFF, 0xD8]);
    // APP1 EXIF segment
    let app1_len = (2 + 6 + tiff.len()) as u16;
    jpg.extend_from_slice(&[0xFF, 0xE1]);
    jpg.extend_from_slice(&app1_len.to_be_bytes());
    jpg.extend_from_slice(b"Exif\0\0");
    jpg.extend_from_slice(&tiff);
    // SOF0 segment: 1280x720
    jpg.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x02, 0xD0, 0x05, 0x00, 0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9,
    ]);
    jpg
}

fn run_self_check() -> Result<(), String> {
    let base = env::temp_dir().join(format!("boru-kurtgozu-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    // 1. Real PNG (16x10)
    let img2 = base.join("img2.png");
    let raw_img = RgbaImage::from_fn(16, 10, |x, y| {
        Rgba([(x * 15) as u8, (y * 20) as u8, 120, 255])
    });
    DynamicImage::ImageRgba8(raw_img)
        .save_with_format(&img2, ImageFormat::Png)
        .map_err(|e| e.to_string())?;

    // 2. Synthetic JPEG with EXIF + GPS + 1280x720 SOF0
    let img10 = base.join("img10.jpg");
    fs::write(&img10, build_synthetic_exif_jpeg_with_gps()).map_err(|e| e.to_string())?;

    // 3. Synthetic Apple Live Photo pair (.heic + .mov)
    let lp_heic = base.join("IMG_0010.heic");
    let lp_mov = base.join("IMG_0010.mov");
    fs::write(&lp_heic, b"\x00\x00\x00\x18ftypheic\x00\x00\x00\x00heicmif1").map_err(|e| e.to_string())?;
    fs::write(&lp_mov, b"\x00\x00\x00\x14ftypqt  \x00\x00\x00\x00qt  ").map_err(|e| e.to_string())?;

    // Verify natural sorting & Live Photo pairing (duplicate .mov hidden!)
    let (_, items, sel) = discover_media(&img2);
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    if names != vec!["img2.png", "img10.jpg", "IMG_0010.heic"] {
        return Err(format!("Doğal sıralama veya Live Photo eşleştirme hatalı: {names:?}"));
    }
    if sel != Some(0) {
        return Err("İlk öğe indeksi hatalı".into());
    }
    if !items[2].is_live_photo() || !items[2].is_apple {
        return Err("Apple Live Photo çifti algılanamadı".into());
    }
    // Opening the companion .mov selects the paired Live Photo item
    let (_, _, mov_sel) = discover_media(&lp_mov);
    if mov_sel != Some(2) {
        return Err("Eşlik eden .mov dosyası Live Photo öğesine bağlanmadı".into());
    }

    // Verify pure-Rust PNG & JPEG+EXIF+GPS parsing
    let m1 = read_metadata_path(&img2, None, false);
    if m1.width != Some(16) || m1.height != Some(10) {
        return Err(format!("PNG boyut ayrıştırma hatalı: {:?}x{:?}", m1.width, m1.height));
    }
    let m2 = read_metadata_path(&img10, None, false);
    if m2.width != Some(1280)
        || m2.height != Some(720)
        || m2.make.as_deref() != Some("Apple")
        || m2.model.as_deref() != Some("iPhone 15 Pro")
        || !m2.has_gps
    {
        return Err(format!("JPEG EXIF/GPS ayrıştırma hatalı: {:?}", m2.to_json_value()));
    }

    // Verify pure-Rust decode + rotate/flip transform + atomic save
    let dec = decode_image_full(&img2)?;
    let mut tf = ImageTransform::default();
    tf.rotate_cw();
    tf.toggle_flip_h();
    let rot_out = base.join("rotated.png");
    save_transformed_image(&dec.image, tf, &rot_out, 90)?;
    let m_rot = read_metadata_path(&rot_out, None, false);
    if m_rot.width != Some(10) || m_rot.height != Some(16) {
        return Err(format!("Döndürülmüş boyut 10x16 bekleniyordu, alınan: {:?}x{:?}", m_rot.width, m_rot.height));
    }

    // Verify collision-safe naming
    let same_target = resolve_collision_safe_output(&img2, ConvertTarget::Png, None);
    if same_target == img2 {
        return Err("Çakışmasız isimlendirme kaynak dosyanın üzerine yazmaya çalıştı".into());
    }

    // Verify real photo conversions (PNG -> JPEG, PNG -> TIFF)
    let jpg_res = convert_single(
        &img2,
        &ConvertOptions {
            target: ConvertTarget::Jpeg,
            quality: 85,
            preserve_exif: false,
            ..Default::default()
        },
        None,
    )?;
    if !jpg_res.output.is_file() || jpg_res.output_bytes == 0 {
        return Err("PNG -> JPEG dönüşümü başarısız".into());
    }
    let tiff_res = convert_single(
        &img2,
        &ConvertOptions {
            target: ConvertTarget::Tiff,
            preserve_exif: false,
            ..Default::default()
        },
        None,
    )?;
    if !tiff_res.output.is_file() || tiff_res.output_bytes == 0 {
        return Err("PNG -> TIFF dönüşümü başarısız".into());
    }

    // Verify Börü OS v2.0 stylesheet tokens
    for mode in ["light", "dark"] {
        let css = build_gtk4_css(mode);
        for tok in [
            "border: none;",
            "border-radius: 20px;",
            "min-height: 12px;",
            "border-radius: 8px;",
            ".boru-kg-stage",
            ".boru-kg-filmstrip",
            ".boru-kg-live-pill",
        ] {
            if !css.contains(tok) {
                return Err(format!("CSS v2.0 token eksik ({mode}): {tok}"));
            }
        }
    }

    let _ = fs::remove_dir_all(&base);
    println!("[boru-kurtgozu] self-check OK");
    Ok(())
}

fn run_cli_convert(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("Kullanım: boru-kurtgozu convert <girdi> --to <format> [--out <yol>] [--quality <1-100>] [--hdr-to-sdr] [--strip-gps] [--no-exif]".into());
    }
    let input = PathBuf::from(&args[0]);
    let mut target: Option<ConvertTarget> = None;
    let mut explicit_out: Option<PathBuf> = None;
    let mut opts = ConvertOptions::default();

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--to" => {
                let v = args.get(i + 1).ok_or("--to değeri eksik")?;
                target = Some(ConvertTarget::from_cli(v).ok_or_else(|| format!("Geçersiz format: {v}"))?);
                i += 2;
            }
            "--out" => {
                let v = args.get(i + 1).ok_or("--out değeri eksik")?;
                explicit_out = Some(PathBuf::from(v));
                i += 2;
            }
            "--quality" => {
                let v = args.get(i + 1).ok_or("--quality değeri eksik")?;
                opts.quality = v.parse::<u8>().map_err(|_| "Kalite 1-100 arası olmalı")?.clamp(1, 100);
                i += 2;
            }
            "--hdr-to-sdr" => {
                opts.hdr_to_sdr = true;
                i += 1;
            }
            "--strip-gps" => {
                opts.strip_gps = true;
                i += 1;
            }
            "--no-exif" => {
                opts.preserve_exif = false;
                i += 1;
            }
            other => return Err(format!("Bilinmeyen seçenek: {other}")),
        }
    }
    opts.target = target.ok_or("--to <format> belirtilmeli")?;
    let res = convert_single(&input, &opts, explicit_out.as_deref())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "input": res.input.display().to_string(),
            "output": res.output.display().to_string(),
            "input_bytes": res.input_bytes,
            "output_bytes": res.output_bytes,
            "backend": res.backend_used,
        }))
        .unwrap_or_else(|_| "{}".into())
    );
    Ok(())
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    if let Some(first) = raw_args.first() {
        match first.as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                return match run_self_check() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-kurtgozu] self-check FAILED: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--meta" => {
                let Some(path_str) = raw_args.get(1) else {
                    eprintln!("Kullanım: boru-kurtgozu --meta <dosya>");
                    return ExitCode::FAILURE;
                };
                let meta = read_metadata_path(&PathBuf::from(path_str), None, true);
                println!(
                    "{}",
                    serde_json::to_string_pretty(&meta.to_json_value())
                        .unwrap_or_else(|_| "{}".into())
                );
                return ExitCode::SUCCESS;
            }
            "convert" => {
                return match run_cli_convert(&raw_args[1..]) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-kurtgozu] convert FAILED: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            _ => {}
        }
    }

    let initial_path = raw_args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from);

    let app = Application::builder()
        .application_id("org.boruos.kurtgozu")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    app.connect_startup(|_| {
        let _theme = ThemeController::install();
        std::mem::forget(_theme);
    });
    app.connect_activate(move |a| {
        ui::build_and_present(a, initial_path.clone());
    });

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
    use crate::converter::quality_to_crf;
    use crate::formats::{format_duration, natural_cmp};

    #[test]
    fn self_check_passes() {
        run_self_check().expect("boru-kurtgozu self-check must succeed");
    }

    #[test]
    fn natural_sorting_and_duration() {
        let mut arr = ["img10.jpg", "img2.png", "img1.heic"];
        arr.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(arr, ["img1.heic", "img2.png", "img10.jpg"]);
        assert_eq!(format_duration(65.0), "1:05");
        assert_eq!(format_duration(3661.0), "1:01:01");
        assert!(quality_to_crf(100) < quality_to_crf(50));
    }
}
