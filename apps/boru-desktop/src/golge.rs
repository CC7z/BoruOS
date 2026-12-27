//! boru-golge — BörüGölge: Compact 20px Floating Sheet Instant Replay Buffer Manager (`boru-golged`).

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::{format_bytes, send_to_borudrop, spawn_detached, BoruWindowShell, ThemeController};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Application, Box as GtkBox, CheckButton, Label, Orientation, SpinButton};
use serde_json::{json, Value};

use crate::ui_common::{
    clear_box, home_dir, make_badge, make_btn, make_card, make_empty_state, make_floating_sheet,
    make_heading, make_kv_row, run_cmd_status, which_exists, wrap_scroll, write_atomic,
    xdg_config_dir, xdg_runtime_dir,
};

#[derive(Clone, Debug)]
pub struct GolgeConfig {
    pub duration_seconds: u32,
    pub segment_seconds: u32,
    pub fps: u32,
    pub audio: bool,
    pub encoder: String,
    pub auto_drop: bool,
}

impl Default for GolgeConfig {
    fn default() -> Self {
        Self {
            duration_seconds: 60,
            segment_seconds: 5,
            fps: 60,
            audio: true,
            encoder: "auto".into(),
            auto_drop: true,
        }
    }
}

pub fn config_path() -> PathBuf {
    xdg_config_dir().join("boru-os").join("golge.json")
}

pub fn runtime_dir() -> PathBuf {
    xdg_runtime_dir().join("boru-golge")
}

pub fn segments_dir() -> PathBuf {
    runtime_dir().join("segments")
}

pub fn pid_file_path() -> PathBuf {
    runtime_dir().join("golged.pid")
}

pub fn videos_dir() -> PathBuf {
    if let Ok(p) = env::var("BORU_GOLGE_DIR") {
        let t = p.trim();
        if !t.is_empty() {
            return PathBuf::from(t);
        }
    }
    home_dir().join("Videos").join("BoruGolge")
}

pub fn load_config(path: Option<&Path>) -> GolgeConfig {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(config_path);
    let mut cfg = GolgeConfig::default();
    if let Ok(raw) = fs::read_to_string(&fp) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(n) = v.get("duration_seconds").and_then(Value::as_u64) {
                cfg.duration_seconds = n.clamp(15, 300) as u32;
            }
            if let Some(n) = v.get("segment_seconds").and_then(Value::as_u64) {
                cfg.segment_seconds = n.clamp(2, 10) as u32;
            }
            if let Some(n) = v.get("fps").and_then(Value::as_u64) {
                cfg.fps = n.clamp(30, 144) as u32;
            }
            if let Some(b) = v.get("audio").and_then(Value::as_bool) {
                cfg.audio = b;
            }
            if let Some(s) = v.get("encoder").and_then(Value::as_str) {
                cfg.encoder = s.to_string();
            }
            if let Some(b) = v.get("auto_drop").and_then(Value::as_bool) {
                cfg.auto_drop = b;
            }
        }
    }
    cfg
}

pub fn save_config(cfg: &GolgeConfig, path: Option<&Path>) -> Result<(), String> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(config_path);
    let text = serde_json::to_string_pretty(&json!({
        "duration_seconds": cfg.duration_seconds,
        "segment_seconds": cfg.segment_seconds,
        "fps": cfg.fps,
        "audio": cfg.audio,
        "encoder": cfg.encoder,
        "auto_drop": cfg.auto_drop,
    }))
    .map_err(|e| e.to_string())?
        + "\n";
    write_atomic(&fp, &text)
}

pub fn detect_hw_encoder(preferred: &str) -> String {
    match preferred {
        "h264_vaapi" | "vaapi" => return "h264_vaapi".into(),
        "h264_nvenc" | "nvenc" => return "h264_nvenc".into(),
        "libx264" | "cpu" => return "libx264".into(),
        _ => {}
    }
    let has_vaapi = fs::read_dir("/dev/dri")
        .map(|rd| {
            rd.flatten().any(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with("renderD"))
            })
        })
        .unwrap_or(false);
    let has_nvidia = Path::new("/dev/nvidia0").exists() || which_exists("nvidia-smi");
    let enc_txt = if which_exists("ffmpeg") {
        run_cmd_status("ffmpeg", &["-hide_banner", "-encoders"]).1
    } else {
        String::new()
    }
    .to_ascii_lowercase();

    if has_vaapi && enc_txt.contains("h264_vaapi") {
        "h264_vaapi".into()
    } else if has_nvidia && enc_txt.contains("h264_nvenc") {
        "h264_nvenc".into()
    } else {
        "libx264".into()
    }
}

fn count_ring_segments() -> usize {
    let Ok(rd) = fs::read_dir(segments_dir()) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("seg_") && n.ends_with(".ts"))
        })
        .count()
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.golge")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "Gölge",
            "Son 60 Saniye Anlık Tekrar Kayıt Aracı",
            980,
            640,
            true,
        );

        let cfg = Rc::new(RefCell::new(load_config(None)));

        let root = GtkBox::new(Orientation::Vertical, 12);

        let (scard, sin) = make_card(Some("Döngüsel RAM Tamponu & Donanım Kodlayıcı (boru-golged)"), true);
        let row = GtkBox::new(Orientation::Horizontal, 8);
        let st_badge = make_badge("Beklemede", "neutral");
        let enc_badge = make_badge("Kodlayıcı: —", "info");
        let sp = GtkBox::new(Orientation::Horizontal, 0);
        sp.set_hexpand(true);
        let btn_start = make_btn("Tamponu Başlat", "ok");
        let btn_stop = make_btn("Durdur", "danger");
        let btn_save_clip = make_btn("Son 60 Saniyeyi Kaydet (Alt+F10)", "primary");
        row.append(&st_badge);
        row.append(&enc_badge);
        row.append(&sp);
        row.append(&btn_start);
        row.append(&btn_stop);
        row.append(&btn_save_clip);
        sin.append(&row);

        let cur = cfg.borrow().clone();
        let crow = GtkBox::new(Orientation::Horizontal, 10);
        crow.append(&Label::new(Some("Tampon Süresi (sn):")));
        let dur_spin = SpinButton::with_range(15.0, 300.0, 15.0);
        dur_spin.set_value(f64::from(cur.duration_seconds));
        crow.append(&dur_spin);

        crow.append(&Label::new(Some("FPS:")));
        let fps_spin = SpinButton::with_range(30.0, 120.0, 15.0);
        fps_spin.set_value(f64::from(cur.fps));
        crow.append(&fps_spin);

        let audio_chk = CheckButton::with_label("Sistem Sesi Dahil");
        audio_chk.set_active(cur.audio);
        crow.append(&audio_chk);

        let btn_save_cfg = make_btn("Ayarları Kaydet", "default");
        crow.append(&btn_save_cfg);
        sin.append(&crow);
        root.append(&scard);

        let hdr = GtkBox::new(Orientation::Horizontal, 8);
        hdr.append(&make_heading("Kaydedilen Gölge Klipleri (~/Videos/BoruGolge)"));
        let hsp = GtkBox::new(Orientation::Horizontal, 0);
        hsp.set_hexpand(true);
        let btn_open_dir = make_btn("Klasörü Aç", "default");
        let btn_ref_clips = make_btn("Yenile", "flat");
        hdr.append(&hsp);
        hdr.append(&btn_open_dir);
        hdr.append(&btn_ref_clips);
        root.append(&hdr);

        let clips_box = GtkBox::new(Orientation::Vertical, 8);
        root.append(&wrap_scroll(&clips_box));

        let refresh_status = {
            let st_b = st_badge.clone();
            let enc_b = enc_badge.clone();
            let cfg_r = cfg.clone();
            Rc::new(move || {
                let enc = detect_hw_encoder(&cfg_r.borrow().encoder);
                enc_b.set_label(&format!("Kodlayıcı: {enc}"));
                let segs = count_ring_segments();
                let running = pid_file_path().is_file();
                st_b.set_label(&if running {
                    format!("Aktif • {segs} segment")
                } else {
                    "Beklemede".into()
                });
            })
        };

        let refresh_clips = {
            let cb = clips_box.clone();
            let sw = shell_win.clone();
            Rc::new(move || {
                clear_box(&cb);
                let vdir = videos_dir();
                let mut clips: Vec<PathBuf> = fs::read_dir(&vdir)
                    .map(|rd| {
                        rd.flatten()
                            .map(|e| e.path())
                            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("mp4"))
                            .collect()
                    })
                    .unwrap_or_default();
                clips.sort();
                clips.reverse();

                if clips.is_empty() {
                    cb.append(&make_empty_state(
                        "Henüz Kaydedilmiş Klip Yok",
                        "Tamponu başlatın ve Alt+F10 veya yukarıdaki düğmeyle son 60 saniyeyi yakalayın.",
                    ));
                    return;
                }
                for clip in clips.into_iter().take(40) {
                    let (card, cin) = make_card(None, true);
                    let row = GtkBox::new(Orientation::Horizontal, 8);
                    let fname = clip
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("clip.mp4");
                    let sz = fs::metadata(&clip).map(|m| m.len()).unwrap_or(0);
                    row.append(&make_kv_row(fname, &format_bytes(sz), true));
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    row.append(&sp);
                    let b_play = make_btn("KurtGözü ile İzle", "default");
                    let b_drop = make_btn("BörüDrop'a At", "primary");

                    let c1 = clip.display().to_string();
                    b_play.connect_clicked(move |_| {
                        let _ = spawn_detached("boru-kurtgozu", std::slice::from_ref(&c1), None);
                    });
                    let c2 = clip.clone();
                    let sw2 = sw.clone();
                    b_drop.connect_clicked(move |_| {
                        match send_to_borudrop(std::slice::from_ref(&c2), "boru-golge") {
                            Ok(m) => sw2.show_toast(&m, "ok"),
                            Err(e) => sw2.show_toast(&e, "danger"),
                        }
                    });
                    row.append(&b_play);
                    row.append(&b_drop);
                    cin.append(&row);
                    cb.append(&card);
                }
            })
        };

        {
            let sw = shell_win.clone();
            let rs = refresh_status.clone();
            btn_start.connect_clicked(move |_| {
                let _ = run_cmd_status("pkill", &["-x", "boru-golged"]);
                match spawn_detached("boru-golged", &["start".into()], None) {
                    Ok(()) => sw.show_toast("Gölge tamponu başlatıldı.", "ok"),
                    Err(e) => sw.show_toast(&e, "danger"),
                }
                let rs2 = rs.clone();
                glib::timeout_add_local_once(Duration::from_millis(600), move || rs2());
            });
        }
        {
            let sw = shell_win.clone();
            let rs = refresh_status.clone();
            btn_stop.connect_clicked(move |_| {
                let _ = run_cmd_status("boru-golged", &["stop"]);
                let _ = run_cmd_status("pkill", &["-x", "boru-golged"]);
                sw.show_toast("Gölge tamponu durduruldu.", "info");
                rs();
            });
        }
        {
            let sw = shell_win.clone();
            let rc = refresh_clips.clone();
            btn_save_clip.connect_clicked(move |_| {
                let (code, out, err) = run_cmd_status("boru-golged", &["save"]);
                let msg = if !out.trim().is_empty() {
                    out.trim().to_string()
                } else if !err.trim().is_empty() {
                    err.trim().to_string()
                } else if code == 0 {
                    "Gölge klibi kaydedildi.".into()
                } else {
                    "Tampon aktif değil veya segment yok.".into()
                };
                sw.show_toast(&msg, if code == 0 { "ok" } else { "warn" });
                rc();
            });
        }
        {
            let cfg_r = cfg.clone();
            let sw = shell_win.clone();
            btn_save_cfg.connect_clicked(move |_| {
                {
                    let mut c = cfg_r.borrow_mut();
                    c.duration_seconds = dur_spin.value() as u32;
                    c.fps = fps_spin.value() as u32;
                    c.audio = audio_chk.is_active();
                    let _ = save_config(&c, None);
                }
                sw.show_toast("Gölge yapılandırması kaydedildi.", "ok");
            });
        }
        btn_open_dir.connect_clicked(|_| {
            let d = videos_dir();
            let _ = fs::create_dir_all(&d);
            let _ = spawn_detached("boru-files", &[d.display().to_string()], None);
        });
        {
            let rc = refresh_clips.clone();
            btn_ref_clips.connect_clicked(move |_| rc());
        }

        refresh_status();
        refresh_clips();
        {
            let rs = refresh_status.clone();
            glib::timeout_add_local(Duration::from_millis(3000), move || {
                rs();
                glib::ControlFlow::Continue
            });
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
    let td = env::temp_dir().join(format!("boru-golge-check-{}", std::process::id()));
    let _ = fs::create_dir_all(&td);
    let fp = td.join("golge.json");
    let cfg = GolgeConfig {
        duration_seconds: 90,
        fps: 60,
        ..GolgeConfig::default()
    };
    save_config(&cfg, Some(&fp))?;
    let loaded = load_config(Some(&fp));
    let _ = fs::remove_dir_all(&td);
    if loaded.duration_seconds != 90 || detect_hw_encoder("cpu") != "libx264" {
        return Err("Gölge yapılandırma/kodlayıcı doğrulaması başarısız.".into());
    }
    println!("[boru-golge] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-golge — BörüGölge: Son 60 Saniye Anlık Tekrar Kayıt Yöneticisi\n\
         \n\
         Kullanım:\n\
           boru-golge             GTK4 anlık tekrar arayüzünü açar\n\
           boru-golge --check     Yapılandırma ve kodlayıcı duman testi\n\
           boru-golge --help      Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    if let Some(arg) = args.first() {
        return match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                ExitCode::SUCCESS
            }
            "--check" => match run_self_check() {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("[boru-golge] HATA: {e}");
                    ExitCode::FAILURE
                }
            },
            other => {
                eprintln!("[boru-golge] Bilinmeyen argüman: {other}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui()
}
