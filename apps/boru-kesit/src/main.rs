//! boru-kesit - Börü OS v2.0 Wayfire Ekran Yakalama, İşaretleme Editörü & Renk Seçici (Rust + GTK4).

mod capture;
mod config;
mod editor;
mod ui;
mod wayfire_ipc;

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use boru_ui_rs::{build_gtk4_css, send_text_to_borudrop, send_to_borudrop};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::Application;
use image::{Rgba, RgbaImage};

use crate::capture::{
    capture_screenshot, parse_ppm_image, parse_ppm_pixel, pick_screen_color, save_rgba_image,
    unique_screenshot_path, CaptureMode,
};
use crate::config::{load_config, load_config_from, save_config_to, ColorSample, KesitConfig, OutputFormat};
use crate::editor::{bake_image, Annotation, EditorDoc, StrokeColor};
use crate::wayfire_ipc::{
    decode_file_uri, encode_wayfire_frame, list_wayfire_outputs_at, list_wayfire_views_at,
};

fn print_help() {
    println!(
        "boru-kesit - Börü OS v2.0 Wayfire Kesit: Ekran Yakalama, Düzenleme & Renk Seçici\n\n\
         Kullanım:\n  \
           boru-kesit [GORSEL]\n  \
           boru-kesit --area|--full|--window|--monitor [AD] [--delay SN] [--format png|jpeg|webp] [--drop]\n  \
           boru-kesit --color [--drop]\n\n\
         Seçenekler:\n  \
           --area              Doğrudan bölgesel kesit al\n  \
           --full              Doğrudan tam ekran kesiti al\n  \
           --window            Wayfire IPC ile pencere seçip yakala\n  \
           --monitor [AD]      Wayfire monitör çıktısı yakala\n  \
           --color             Ekrandan 10x büyüteçle HEX/RGB renk seç\n  \
           --delay <sn>        Yakalama gecikmesi (0-15 sn)\n  \
           --format <fmt>      Çıktı biçimi: png, jpeg veya webp\n  \
           --drop              Yakalanan kesiti/rengi BörüDrop'a gönder\n  \
           --check             GTK4 başlatmadan kapsamlı çevrimdışı duman testi çalıştır\n  \
           --help, -h          Bu yardım metnini göster"
    );
}

fn find_flag_val(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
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
                eprintln!("[boru-kesit] self-check FAIL: {e}");
                ExitCode::from(1)
            }
        };
    }

    let cfg = load_config();
    let delay = find_flag_val(&args, "--delay")
        .and_then(|s| s.parse::<u64>().ok())
        .map(|d| d.min(15))
        .unwrap_or(0);
    let fmt = find_flag_val(&args, "--format")
        .map(|s| OutputFormat::from_str(&s))
        .unwrap_or(cfg.output_format);
    let drop_flag = args.iter().any(|a| a == "--drop") && cfg.borudrop_enabled;

    let want_area = args.iter().any(|a| a == "--area");
    let want_full = args.iter().any(|a| a == "--full");
    let want_window = args.iter().any(|a| a == "--window");
    let want_monitor = args.iter().any(|a| a == "--monitor");
    let want_color = args.iter().any(|a| a == "--color");

    if want_area || want_full || want_window || want_monitor {
        if delay > 0 {
            thread::sleep(Duration::from_secs(delay));
        }
        let mode = if want_area {
            CaptureMode::Area
        } else if want_window {
            CaptureMode::Window
        } else if want_monitor {
            let name = find_flag_val(&args, "--monitor").filter(|s| !s.starts_with('-'));
            CaptureMode::Monitor(name)
        } else {
            CaptureMode::Full
        };
        let dir = crate::config::screenshots_dir(&cfg);
        return match capture_screenshot(mode, &dir, fmt, cfg.quality, cfg.auto_copy_clipboard) {
            Ok((path, _)) => {
                if drop_flag {
                    let _ = send_to_borudrop(std::slice::from_ref(&path), "boru-kesit");
                }
                println!("{}", path.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[boru-kesit] Hata: {e}");
                ExitCode::from(1)
            }
        };
    }

    if want_color {
        return match pick_screen_color() {
            Ok(cp) => {
                if drop_flag {
                    let _ = send_text_to_borudrop(&cp.sample.hex, "boru-kesit");
                }
                println!("{} ({})", cp.sample.hex, cp.sample.rgb);
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[boru-kesit] Hata: {e}");
                ExitCode::from(1)
            }
        };
    }

    let initial_image = args
        .first()
        .filter(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .filter(|p| p.is_file());

    if gtk4::init().is_err() {
        eprintln!("[boru-kesit] Hata: GTK4 başlatılamadı.");
        return ExitCode::from(1);
    }

    let app = Application::builder()
        .flags(if initial_image.is_some() { gtk4::gio::ApplicationFlags::NON_UNIQUE } else { gtk4::gio::ApplicationFlags::empty() })
        .application_id("org.boruos.kesit")
        .build();

    app.connect_activate(move |app| {
        if let Some(win) = app.active_window() {
            win.present();
        } else {
            ui::launch_window(app, initial_image.clone());
        }
    });

    if app.run_with_args::<&str>(&[]) == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn run_self_check() -> Result<(), String> {
    let base = env::temp_dir().join(format!("boru-kesit-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;

    let result = (|| -> Result<(), String> {
        // 1. PPM P6 (1x1 and 3x3 patch) & P3 parsing + HEX/RGB formatting
        let ppm_p6 = b"P6\n1 1\n255\n\xfa\xf4\xec";
        let (r, g, b) = parse_ppm_pixel(ppm_p6)?;
        let s1 = ColorSample::from_rgb(r, g, b);
        if s1.hex != "#FAF4EC" || s1.rgb != "rgb(250, 244, 236)" {
            return Err(format!("P6 renk hatası: {s1:?}"));
        }
        let ppm_p3 = b"P3\n# comment\n1 1\n255\n43 48 51\n";
        let (r2, g2, b2) = parse_ppm_pixel(ppm_p3)?;
        let s2 = ColorSample::from_rgb(r2, g2, b2);
        if s2.hex != "#2B3033" || s2.rgb != "rgb(43, 48, 51)" {
            return Err(format!("P3 renk hatası: {s2:?}"));
        }
        let mut p6_3x3 = b"P6\n3 3\n255\n".to_vec();
        p6_3x3.extend(std::iter::repeat_n(0x88u8, 27));
        let patch = parse_ppm_image(&p6_3x3)?;
        if patch.dimensions() != (3, 3) {
            return Err("P6 3x3 yama boyut hatası".into());
        }

        // 2. Wayfire Unix-Socket IPC round-trip test
        let sock_path = base.join("wayfire-test.sock");
        let listener = UnixListener::bind(&sock_path).map_err(|e| e.to_string())?;
        let srv = thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut len_b = [0u8; 4];
                    if stream.read_exact(&mut len_b).is_err() {
                        break;
                    }
                    let req_len = u32::from_le_bytes(len_b) as usize;
                    let mut req_b = vec![0u8; req_len];
                    let _ = stream.read_exact(&mut req_b);
                    let req_s = String::from_utf8_lossy(&req_b);
                    let resp = if req_s.contains("list-outputs") {
                        r#"[{"name":"eDP-1","geometry":{"x":0,"y":0,"width":1920,"height":1080}}]"#
                    } else {
                        r#"[{"id":7,"title":"Terminal","app-id":"org.boruos.terminal","type":"toplevel","mapped":true,"minimized":false,"activated":true,"geometry":{"x":40,"y":60,"width":800,"height":500}}]"#
                    };
                    let frame = encode_wayfire_frame(resp.as_bytes());
                    let _ = stream.write_all(&frame);
                }
            }
        });
        let views = list_wayfire_views_at(&sock_path)?;
        let outputs = list_wayfire_outputs_at(&sock_path)?;
        let _ = srv.join();
        if views.len() != 1 || views[0].slurp_rect() != "40,60 800x500" || !views[0].focused {
            return Err(format!("Wayfire list-views hatası: {views:?}"));
        }
        if outputs.len() != 1 || outputs[0].name != "eDP-1" || outputs[0].slurp_rect() != "0,0 1920x1080" {
            return Err(format!("Wayfire list-outputs hatası: {outputs:?}"));
        }

        // 3. file:// URI decoder
        let dec = decode_file_uri("file:///tmp/B%C3%B6r%C3%BC%20Kesit.png")
            .ok_or_else(|| "URI çözümlenemedi".to_string())?;
        if dec != std::path::Path::new("/tmp/Börü Kesit.png") {
            return Err(format!("Beklenmeyen URI çözümü: {dec:?}"));
        }

        // 4. Collision-free filename generation
        let p_a = unique_screenshot_path(&base, OutputFormat::Png);
        fs::write(&p_a, b"x").map_err(|e| e.to_string())?;
        let p_b = unique_screenshot_path(&base, OutputFormat::Png);
        if p_a == p_b {
            return Err("Çakışmasız dosya adlandırma başarısız".into());
        }

        // 5. Full editor baking + Undo/Redo + Crop + PNG/JPEG/WebP save
        let mut base_img = RgbaImage::from_pixel(120, 80, Rgba([242, 230, 216, 255]));
        base_img.put_pixel(10, 10, Rgba([200, 75, 49, 255]));
        let mut doc = EditorDoc::new(base_img);
        let col = StrokeColor::from_hex_rgb(0xC8, 0x4B, 0x31);
        doc.push_annotation(Annotation::Arrow { x1: 10.0, y1: 10.0, x2: 60.0, y2: 50.0, color: col, width: 3.0 });
        doc.push_annotation(Annotation::Rect { x: 20.0, y: 20.0, w: 40.0, h: 30.0, color: col, width: 2.0 });
        doc.push_annotation(Annotation::Line { x1: 0.0, y1: 70.0, x2: 100.0, y2: 70.0, color: col, width: 2.0 });
        doc.push_annotation(Annotation::Freehand { points: vec![(5.0, 5.0), (15.0, 18.0), (25.0, 12.0)], color: col, width: 2.0 });
        doc.push_annotation(Annotation::StepBadge { x: 90.0, y: 25.0, number: doc.next_step_number(), color: col, radius: 12.0 });
        doc.push_annotation(Annotation::Text { x: 10.0, y: 40.0, text: "Test".into(), color: col, font_size: 14.0 });
        doc.push_annotation(Annotation::Blur { x: 5.0, y: 5.0, w: 20.0, h: 20.0, block_size: 8 });
        if !doc.undo() || !doc.redo() {
            return Err("Undo/Redo başarısız".into());
        }
        doc.apply_crop(4.0, 4.0, 100.0, 64.0)?;
        if doc.sample_patch_at(10, 10).is_none() {
            return Err("15x15 kanvas örnekleme başarısız".into());
        }
        let baked = bake_image(&doc)?;
        for fmt in [OutputFormat::Png, OutputFormat::Jpeg, OutputFormat::Webp] {
            let out = base.join(format!("out.{}", fmt.extension()));
            save_rgba_image(&baked, &out, fmt, 88)?;
            if !out.is_file() || fs::metadata(&out).map(|m| m.len()).unwrap_or(0) == 0 {
                return Err(format!("{} dışa aktarma başarısız", fmt.label()));
            }
        }

        // 6. Config round-trip
        let cfg_p = base.join("kesit.json");
        let mut cfg = KesitConfig {
            borudrop_enabled: false,
            delay_sec: 7,
            quality: 82,
            output_format: OutputFormat::Webp,
            ..Default::default()
        };
        cfg.push_color(s1);
        cfg.push_color(s2);
        save_config_to(&cfg, &cfg_p)?;
        let loaded = load_config_from(&cfg_p);
        if loaded != cfg {
            return Err("KesitConfig round-trip başarısız".into());
        }

        // 7. Börü OS v2.0 CSS check
        for mode in ["light", "dark"] {
            let css = build_gtk4_css(mode);
            for tok in [
                ".boru-kesit-canvas",
                ".boru-kesit-loupe",
                ".boru-kesit-countdown",
                ".boru-kesit-proto-pill",
            ] {
                if !css.contains(tok) {
                    return Err(format!("Eksik CSS belirteci ({mode}): {tok}"));
                }
            }
        }

        Ok(())
    })();

    let _ = fs::remove_dir_all(&base);
    result?;
    println!("[boru-kesit] self-check OK");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_self_check_passes() {
        run_self_check().expect("boru-kesit self-check must pass");
    }

    #[test]
    fn test_color_history_dedup_and_cap() {
        let mut cfg = KesitConfig::default();
        for i in 0..30u8 {
            cfg.push_color(ColorSample::from_rgb(i, 10, 20));
        }
        assert_eq!(cfg.color_history.len(), 24);
        let first = ColorSample::from_rgb(29, 10, 20);
        assert_eq!(cfg.color_history[0].hex, first.hex);
        cfg.push_color(ColorSample::from_rgb(10, 10, 20));
        assert_eq!(cfg.color_history.len(), 24);
        assert_eq!(cfg.color_history[0].hex, "#0A0A14");
    }
}
