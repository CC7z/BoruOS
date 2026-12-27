//! boru-qr — BörüQR: Compact 20px Floating Sheet QR Generator (`qrcode` + Cairo) & Reader (`zbarimg`).

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::{
    copy_text_to_clipboard, send_text_to_borudrop, send_to_borudrop, spawn_detached,
    BoruWindowShell, ThemeController,
};
use chrono::Local;
use gtk4::cairo;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Application, Box as GtkBox, DrawingArea, Entry, FileDialog, Orientation, TextView, WrapMode,
};
use qrcode::{Color, QrCode};

use crate::ui_common::{
    home_dir, make_badge, make_btn, make_card, make_floating_sheet, parse_hex_rgb, run_cmd_status,
    which_exists, wrap_scroll, write_cairo_surface_png,
};

pub fn classify_qr_payload(payload: &str) -> &'static str {
    let low = payload.trim().to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        "url"
    } else if low.starts_with("borukopru://") {
        "borukopru"
    } else if low.starts_with("wifi:") {
        "wifi"
    } else {
        "text"
    }
}

pub fn decode_qr_file(img_path: &Path) -> Result<String, String> {
    if !img_path.is_file() {
        return Err(format!("Dosya bulunamadı: {}", img_path.display()));
    }
    if !which_exists("zbarimg") {
        return Err("zbarimg (zbar paketi) kurulu değil.".into());
    }
    let path_str = img_path.display().to_string();
    let (rc, out, err) = run_cmd_status("zbarimg", &["--raw", "-q", &path_str]);
    let txt = out.trim().to_string();
    if rc == 0 && !txt.is_empty() {
        let _ = copy_text_to_clipboard(&txt);
        let _ = send_text_to_borudrop(&txt, "boru-qr");
        Ok(txt)
    } else {
        Err(if !err.trim().is_empty() {
            err.trim().to_string()
        } else {
            "Görselde QR kodu bulunamadı.".into()
        })
    }
}

pub fn scan_screen_qr() -> Result<String, String> {
    if !which_exists("slurp") || !which_exists("grim") {
        return Err("Ekran tarama için slurp ve grim gerekli.".into());
    }
    let (rc, geom, _) = run_cmd_status("slurp", &["-b", "#2B303344", "-c", "#FAF4ECFF"]);
    let geom = geom.trim();
    if rc != 0 || geom.is_empty() {
        return Err("Alan seçimi iptal edildi.".into());
    }
    let tmp_png = env::temp_dir().join(format!("boru-qr-screen-{}.png", std::process::id()));
    let tmp_str = tmp_png.display().to_string();
    let (rc2, _, err2) = run_cmd_status("grim", &["-g", geom, &tmp_str]);
    if rc2 != 0 {
        let _ = fs::remove_file(&tmp_png);
        return Err(if !err2.trim().is_empty() {
            err2.trim().to_string()
        } else {
            "grim başarısız.".into()
        });
    }
    let res = decode_qr_file(&tmp_png);
    let _ = fs::remove_file(&tmp_png);
    res
}

pub fn scan_clipboard_qr() -> Result<String, String> {
    if !which_exists("wl-paste") {
        return Err("wl-paste bulunamadı.".into());
    }
    let out = Command::new("wl-paste")
        .args(["--type", "image/png"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("wl-paste: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("Panoda PNG görseli yok.".into());
    }
    let tmp_png = env::temp_dir().join(format!("boru-qr-clip-{}.png", std::process::id()));
    fs::write(&tmp_png, &out.stdout).map_err(|e| e.to_string())?;
    let res = decode_qr_file(&tmp_png);
    let _ = fs::remove_file(&tmp_png);
    res
}

pub fn render_qr_cairo(cr: &cairo::Context, text: &str, width: f64, height: f64) -> Result<(), String> {
    let (br, bg, bb) = parse_hex_rgb("#FAF4EC");
    let (fr, fg, fb) = parse_hex_rgb("#2B3033");

    cr.set_source_rgb(br, bg, bb);
    cr.rectangle(0.0, 0.0, width, height);
    let _ = cr.fill();

    if text.trim().is_empty() {
        return Ok(());
    }
    let code = QrCode::new(text.as_bytes()).map_err(|e| format!("QR üretilemedi: {e}"))?;
    let modules = code.width();
    let quiet = 4usize;
    let total = modules + quiet * 2;
    let side = width.min(height);
    let cell = (side / (total as f64)).floor().max(1.0);
    let qr_px = cell * (total as f64);
    let ox = (width - qr_px) * 0.5;
    let oy = (height - qr_px) * 0.5;

    cr.set_source_rgb(fr, fg, fb);
    for y in 0..modules {
        for x in 0..modules {
            if code[(x, y)] == Color::Dark {
                cr.rectangle(
                    ox + ((x + quiet) as f64) * cell,
                    oy + ((y + quiet) as f64) * cell,
                    cell,
                    cell,
                );
            }
        }
    }
    let _ = cr.fill();
    Ok(())
}

pub fn export_qr_png(text: &str, out_path: &Path, size: i32) -> Result<(), String> {
    let mut surf = cairo::ImageSurface::create(cairo::Format::ARgb32, size, size)
        .map_err(|e| e.to_string())?;
    {
        let cr = cairo::Context::new(&surf).map_err(|e| e.to_string())?;
        render_qr_cairo(&cr, text, f64::from(size), f64::from(size))?;
    }
    write_cairo_surface_png(&mut surf, out_path)
}

fn launch_gui(initial_file: Option<String>) -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.qr")
        .build();
    app.connect_activate(move |a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüQR",
            "QR Kod Üretici & Okuyucu",
            720,
            520,
            true,
        );

        let last_payload = Rc::new(RefCell::new(String::new()));
        let qr_source = Rc::new(RefCell::new(String::from("https://boruos.org")));

        let root = GtkBox::new(Orientation::Vertical, 12);

        // Top action bar (Scan via zbarimg)
        let tb = GtkBox::new(Orientation::Horizontal, 8);
        let btn_screen = make_btn("Ekrandan QR Tara", "primary");
        let btn_clip = make_btn("Panodan Oku", "default");
        let btn_file = make_btn("Dosyadan Seç", "default");
        tb.append(&btn_screen);
        tb.append(&btn_clip);
        tb.append(&btn_file);
        root.append(&tb);

        // Two-column compact workspace: Left = QR Generator (qrcode + Cairo), Right = Decoded Result
        let cols = GtkBox::new(Orientation::Horizontal, 12);
        cols.set_vexpand(true);

        // Left: Generator
        let (gcard, gin) = make_card(Some("QR Oluştur (Cairo)"), true);
        gcard.set_hexpand(true);
        let gen_entry = Entry::new();
        gen_entry.set_placeholder_text(Some("QR metni veya URL yazın..."));
        gen_entry.set_text("https://boruos.org");
        gin.append(&gen_entry);

        let qr_area = DrawingArea::new();
        qr_area.set_content_width(220);
        qr_area.set_content_height(220);
        qr_area.set_hexpand(true);
        qr_area.set_vexpand(true);
        {
            let src = qr_source.clone();
            qr_area.set_draw_func(move |_, cr, w, h| {
                let txt = src.borrow().clone();
                let _ = render_qr_cairo(cr, &txt, f64::from(w), f64::from(h));
            });
        }
        gin.append(&qr_area);

        let btn_export_png = make_btn("PNG Kaydet → BörüDrop", "ok");
        gin.append(&btn_export_png);
        cols.append(&gcard);

        // Right: Reader
        let (rcard, rin) = make_card(Some("Çözülen İçerik (zbarimg)"), true);
        rcard.set_hexpand(true);
        let kind_badge = make_badge("HAZIR", "info");
        rin.append(&kind_badge);

        let tv = TextView::new();
        tv.set_editable(false);
        tv.set_wrap_mode(WrapMode::Char);
        tv.set_monospace(true);
        rin.append(&wrap_scroll(&tv));

        let arow = GtkBox::new(Orientation::Horizontal, 6);
        let btn_copy = make_btn("Kopyala", "default");
        let btn_drop = make_btn("BörüDrop", "default");
        let btn_web = make_btn("BörüWeb", "primary");
        btn_web.set_visible(false);
        let btn_kopru = make_btn("BörüKöprü", "ok");
        btn_kopru.set_visible(false);
        arow.append(&btn_copy);
        arow.append(&btn_drop);
        arow.append(&btn_web);
        arow.append(&btn_kopru);
        rin.append(&arow);
        cols.append(&rcard);

        root.append(&cols);

        // Generator reactive update
        {
            let src = qr_source.clone();
            let area = qr_area.clone();
            gen_entry.connect_changed(move |e| {
                *src.borrow_mut() = e.text().to_string();
                area.queue_draw();
            });
        }
        {
            let src = qr_source.clone();
            let sw = shell_win.clone();
            btn_export_png.connect_clicked(move |_| {
                let txt = src.borrow().clone();
                if txt.trim().is_empty() {
                    sw.show_toast("Önce QR metni girin.", "warn");
                    return;
                }
                let out_dir = home_dir().join("Pictures").join("BoruQR");
                let ts = Local::now().format("%Y%m%d-%H%M%S");
                let out_p = out_dir.join(format!("qr-{ts}.png"));
                match export_qr_png(&txt, &out_p, 512) {
                    Ok(()) => {
                        let msg = send_to_borudrop(std::slice::from_ref(&out_p), "boru-qr")
                            .unwrap_or_else(|_| format!("Kaydedildi: {}", out_p.display()));
                        sw.show_toast(&msg, "ok");
                    }
                    Err(e) => sw.show_toast(&e, "danger"),
                }
            });
        }

        let apply_result = {
            let lp = last_payload.clone();
            let badge = kind_badge.clone();
            let tv = tv.clone();
            let bw = btn_web.clone();
            let bk = btn_kopru.clone();
            let sw = shell_win.clone();
            let ge = gen_entry.clone();
            Rc::new(move |res: Result<String, String>| match res {
                Ok(payload) => {
                    let kind = classify_qr_payload(&payload);
                    *lp.borrow_mut() = payload.clone();
                    badge.set_label(&kind.to_ascii_uppercase());
                    tv.buffer().set_text(&payload);
                    ge.set_text(&payload);
                    bw.set_visible(kind == "url");
                    bk.set_visible(kind == "borukopru");
                    sw.show_toast("QR çözüldü ve panoya kopyalandı.", "ok");
                }
                Err(msg) => {
                    badge.set_label("BULUNAMADI");
                    sw.show_toast(&msg, "warn");
                }
            })
        };

        {
            let sw = shell_win.clone();
            let ar = apply_result.clone();
            btn_screen.connect_clicked(move |_| {
                sw.window.set_visible(false);
                let sw2 = sw.clone();
                let ar2 = ar.clone();
                glib::timeout_add_local_once(Duration::from_millis(220), move || {
                    let res = scan_screen_qr();
                    sw2.window.set_visible(true);
                    sw2.present();
                    ar2(res);
                });
            });
        }
        {
            let ar = apply_result.clone();
            btn_clip.connect_clicked(move |_| ar(scan_clipboard_qr()));
        }
        {
            let sw = shell_win.clone();
            let ar = apply_result.clone();
            btn_file.connect_clicked(move |_| {
                let dlg = FileDialog::builder().title("QR Görseli Seç").build();
                let ar2 = ar.clone();
                dlg.open(Some(&sw.window), None::<&gtk4::gio::Cancellable>, move |res| {
                    if let Ok(file) = res {
                        if let Some(path) = file.path() {
                            ar2(decode_qr_file(&path));
                        }
                    }
                });
            });
        }
        {
            let lp = last_payload.clone();
            let sw = shell_win.clone();
            btn_copy.connect_clicked(move |_| {
                let p = lp.borrow().clone();
                if !p.is_empty() {
                    let _ = copy_text_to_clipboard(&p);
                    sw.show_toast("Panoya kopyalandı.", "ok");
                }
            });
        }
        {
            let lp = last_payload.clone();
            let sw = shell_win.clone();
            btn_drop.connect_clicked(move |_| {
                let p = lp.borrow().clone();
                if !p.is_empty() {
                    match send_text_to_borudrop(&p, "boru-qr") {
                        Ok(m) => sw.show_toast(&m, "ok"),
                        Err(e) => sw.show_toast(&e, "danger"),
                    }
                }
            });
        }
        {
            let lp = last_payload.clone();
            btn_web.connect_clicked(move |_| {
                let p = lp.borrow().clone();
                if !p.is_empty() {
                    let _ = spawn_detached("boru-web", &[p], None);
                }
            });
        }
        {
            let lp = last_payload.clone();
            btn_kopru.connect_clicked(move |_| {
                let p = lp.borrow().clone();
                if !p.is_empty() {
                    let _ = spawn_detached("boru-kopru", &["--pair".into(), p], None);
                }
            });
        }

        if let Some(ref fpath) = initial_file {
            apply_result(decode_qr_file(Path::new(fpath)));
        }

        shell_win.set_body(&make_floating_sheet(&root, 14));
        shell_win.present();
    });

    if app.run_with_args::<&str>(&[]) == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub fn run_self_check() -> Result<(), String> {
    if classify_qr_payload("https://boruos.local/test") != "url"
        || classify_qr_payload("borukopru://192.168.1.10:8765?pin=123456") != "borukopru"
        || classify_qr_payload("WIFI:T:WPA;S:Boru;;") != "wifi"
        || classify_qr_payload("merhaba") != "text"
    {
        return Err("QR içerik sınıflandırması hatalı.".into());
    }
    let tmp_png = env::temp_dir().join(format!("boru-qr-check-{}.png", std::process::id()));
    export_qr_png("https://boruos.org", &tmp_png, 256)?;
    let ok_size = fs::metadata(&tmp_png).map(|m| m.len() > 200).unwrap_or(false);
    let _ = fs::remove_file(&tmp_png);
    if !ok_size {
        return Err("Cairo QR PNG üretimi başarısız.".into());
    }
    println!("[boru-qr] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-qr — BörüQR: QR Kod Üretici (qrcode+Cairo) & Okuyucu (zbarimg)\n\
         \n\
         Kullanım:\n\
           boru-qr [görsel.png]    GTK4 QR aracını açar\n\
           boru-qr --screen        Doğrudan ekrandan QR tarar\n\
           boru-qr --check         QR üretim & sınıflandırma duman testi\n\
           boru-qr --help          Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut screen = false;
    let mut image: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                return match run_self_check() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-qr] HATA: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--screen" => screen = true,
            other if !other.starts_with('-') => image = Some(other.to_string()),
            other => {
                eprintln!("[boru-qr] Bilinmeyen argüman: {other}");
                return ExitCode::FAILURE;
            }
        }
    }
    if screen {
        return match scan_screen_qr() {
            Ok(p) => {
                println!("{p}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui(image)
}
