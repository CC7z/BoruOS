//! boru-hosgeldin — BörüHoşgeldin: First-Boot Onboarding Wizard (`--if-first-boot`,
//! Kum Beji / RAL 7016 theme, keyboard layout, BörüYüz, BörüKöprü, BörüStore, Waydroid).

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use boru_ui_rs::{get_active_theme, spawn_detached, BoruWindowShell, ThemeController};
use gtk4::prelude::*;
use gtk4::{Application, Box as GtkBox, DropDown, Label, Orientation};
use serde_json::Value;

use crate::ffi::list_v4l2_devices;
use crate::ui_common::{
    current_username, make_btn, make_card, make_heading, make_kv_row, make_metric_card, make_muted,
    make_page_box, run_cmd_status, run_json_cmd, set_active_theme_file, spawn_bg, which_exists,
    wrap_scroll, xdg_config_dir, V2ShellLayout,
};

pub fn first_boot_marker_path() -> PathBuf {
    xdg_config_dir().join("boru-os").join("first-boot-pending")
}

struct OnboardingTelemetry {
    drm: String,
    power_profile: String,
    cameras: Vec<String>,
    apps_count: u64,
    waydroid_ready: bool,
    theme: String,
}

fn collect_telemetry() -> OnboardingTelemetry {
    let drm = if which_exists("boru-session") {
        let (rc, out, _) = run_cmd_status("boru-session", &["--detect-drm-only"]);
        if rc == 0 && !out.trim().is_empty() {
            out.trim().to_string()
        } else {
            "WLR_DRM_DEVICES=auto".into()
        }
    } else {
        "WLR_DRM_DEVICES=auto".into()
    };

    let power_profile = run_json_cmd("boru-power", &["status", "--json"])
        .and_then(|v| v.get("profile").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "balanced".into())
        .to_ascii_uppercase();

    let cameras = list_v4l2_devices()
        .into_iter()
        .map(|d| format!("{} ({})", d.path, if d.is_ir { "IR" } else { "RGB" }))
        .collect();

    let apps_count = run_json_cmd("boru-apps", &["list", "--json"])
        .and_then(|v| v.get("count").and_then(Value::as_u64))
        .unwrap_or(0);

    OnboardingTelemetry {
        drm,
        power_profile,
        cameras,
        apps_count,
        waydroid_ready: PathBuf::from("/var/lib/waydroid/images").is_dir(),
        theme: get_active_theme(),
    }
}

fn apply_keyboard_layout(layout: &str) -> Result<String, String> {
    let wf_path = xdg_config_dir().join("wayfire.ini");
    if let Ok(raw) = fs::read_to_string(&wf_path) {
        let mut found = false;
        let mut out_lines = Vec::new();
        for line in raw.lines() {
            if line.trim_start().starts_with("xkb_layout") {
                out_lines.push(format!("xkb_layout = {layout}"));
                found = true;
            } else {
                out_lines.push(line.to_string());
            }
        }
        if !found {
            out_lines.push(format!("\n[input]\nxkb_layout = {layout}"));
        }
        let _ = fs::write(&wf_path, out_lines.join("\n") + "\n");
    }
    if which_exists("boru-wf-ipc") {
        let _ = run_cmd_status("boru-wf-ipc", &["set-option", "input/xkb_layout", layout]);
    }
    Ok(format!("Klavye düzeni uygulandı: {layout}"))
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.hosgeldin")
        .build();
    app.connect_activate(|a| {
        let theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüHoşgeldin",
            "BoruOS v2.0 • İlk Açılış & Donanım Hazırlık Sihirbazı",
            1080,
            720,
            true,
        );

        let tel = collect_telemetry();

        let footer = GtkBox::new(Orientation::Vertical, 6);
        let btn_finish = make_btn("Kurulumu Tamamla", "ok");
        footer.append(&btn_finish);

        let layout = V2ShellLayout::new(
            &[
                ("welcome", "Hoş Geldiniz"),
                ("theme", "Tema, Klavye & Güç"),
                ("security", "BörüYüz & Kilit"),
                ("tools", "BörüKöprü & BörüStore"),
            ],
            "BörüHoşgeldin",
            "BoruOS v2.0 • Wayfire",
            Some(footer.upcast_ref()),
            216,
            None,
        );

        // ---- Tab 1: Welcome ----
        let p_welcome = make_page_box();
        p_welcome.append(&make_heading("BoruOS v2.0'a Hoş Geldiniz"));
        p_welcome.append(&make_muted(
            "Wayfire 0.11, Kum Beji / RAL 7016 mat arayüzü ve özel BörüKilit ile sisteminizi günlük kullanıma hazırlamak için soldaki adımları kullanabilirsiniz.",
        ));

        let mrow = GtkBox::new(Orientation::Horizontal, 10);
        let drm_short = tel
            .drm
            .replace("WLR_DRM_DEVICES=", "")
            .replace("AQ_DRM_DEVICES=", "");
        let (c1, _, _) = make_metric_card(
            "HİBRİT GPU SIRASI",
            if drm_short.is_empty() { "Oto" } else { &drm_short },
            "iGPU öncelikli",
        );
        let (c2, m_pwr, _) = make_metric_card("GÜÇ PROFİLİ", &tel.power_profile, "boru-powerd");
        let (c3, _, _) = make_metric_card(
            "KÜTÜPHANE",
            &format!("{} Başlık", tel.apps_count),
            &format!("Aktif tema: {}", tel.theme),
        );
        mrow.append(&c1);
        mrow.append(&c2);
        mrow.append(&c3);
        p_welcome.append(&mrow);

        let (acard, ain) = make_card(Some("Hızlı Başlangıç Kısayolları"), true);
        let arow = GtkBox::new(Orientation::Horizontal, 8);
        let b_store = make_btn("BörüStore Aç", "primary");
        let b_apps = make_btn("Otağ Aç", "default");
        let b_ayar = make_btn("Sistem Ayarları", "default");
        b_store.connect_clicked(|_| {
            let _ = spawn_detached("boru-store", &[], None);
        });
        b_apps.connect_clicked(|_| {
            let _ = spawn_detached("boru-apps", &[], None);
        });
        b_ayar.connect_clicked(|_| {
            let _ = spawn_detached("boru-ayar", &[], None);
        });
        arow.append(&b_store);
        arow.append(&b_apps);
        arow.append(&b_ayar);
        ain.append(&arow);
        p_welcome.append(&acard);
        layout.stack.add_named(&wrap_scroll(&p_welcome), Some("welcome"));

        // ---- Tab 2: Theme, Keyboard & Power ----
        let p_theme = make_page_box();
        p_theme.append(&make_heading("Tema, Klavye Düzeni & Güç Profili"));
        let (tcard, tin) = make_card(Some("Görünüm & Güç"), true);
        tin.append(&make_kv_row("DRM Önceliği", &tel.drm, true));

        let trow = GtkBox::new(Orientation::Horizontal, 8);
        let btn_light = make_btn("Kum Beji (Aydınlık)", "default");
        let btn_dark = make_btn("RAL 7016 (Karanlık)", "primary");
        let btn_bal = make_btn("Güç: Balanced", "default");
        let btn_trb = make_btn("Güç: Turbo", "ok");
        trow.append(&btn_light);
        trow.append(&btn_dark);
        trow.append(&btn_bal);
        trow.append(&btn_trb);
        tin.append(&trow);

        let krow = GtkBox::new(Orientation::Horizontal, 8);
        krow.append(&Label::new(Some("Klavye Düzeni:")));
        let layouts = ["tr", "tr,us", "us", "de"];
        let kb_dd = DropDown::from_strings(&["Türkçe Q (tr)", "Türkçe Q + US (tr,us)", "İngilizce (us)", "Almanca (de)"]);
        let btn_kb = make_btn("Klavyeyi Uygula", "default");
        krow.append(&kb_dd);
        krow.append(&btn_kb);
        tin.append(&krow);
        p_theme.append(&tcard);
        layout.stack.add_named(&wrap_scroll(&p_theme), Some("theme"));

        // ---- Tab 3: Security & BörüYüz ----
        let p_sec = make_page_box();
        p_sec.append(&make_heading("BörüYüz & BörüKilit"));
        let (fcard, fin) = make_card(Some("Yüz Tanıma ile Oturum & Kilit Açma"), true);
        let cam_txt = if tel.cameras.is_empty() {
            "Kamera bulunamadı (şifre varsayılan)".into()
        } else {
            tel.cameras.join(", ")
        };
        fin.append(&make_kv_row("Tespit Edilen Kameralar", &cam_txt, true));
        let frow = GtkBox::new(Orientation::Horizontal, 8);
        let btn_enroll = make_btn("Yüzümü Hemen Kaydet", "primary");
        let btn_face_ui = make_btn("BörüYüz Yöneticisini Aç", "default");
        let btn_face_ayar = make_btn("BörüAyar → BörüYüz", "default");
        btn_face_ui.connect_clicked(|_| {
            let _ = spawn_detached("boru-ayar", &["--tab".into(), "security".into()], None);
        });
        btn_face_ayar.connect_clicked(|_| {
            let _ = spawn_detached("boru-ayar", &["--tab".into(), "security".into()], None);
        });
        frow.append(&btn_enroll);
        frow.append(&btn_face_ui);
        frow.append(&btn_face_ayar);
        fin.append(&frow);
        p_sec.append(&fcard);
        layout.stack.add_named(&wrap_scroll(&p_sec), Some("security"));

        // ---- Tab 4: BörüKöprü, Waydroid & Store ----
        let p_tools = make_page_box();
        p_tools.append(&make_heading("BörüKöprü, BörüStore & Waydroid"));
        let (wcard, win_box) = make_card(Some("Telefon Eşleştirme & Android Ortamı"), true);
        win_box.append(&make_kv_row(
            "Waydroid İmaj Durumu",
            if tel.waydroid_ready {
                "Kurulu ve Hazır"
            } else {
                "Henüz İndirilmedi (Tek tıkla kurulabilir)"
            },
            false,
        ));
        let wrow = GtkBox::new(Orientation::Horizontal, 8);
        let btn_kopru = make_btn("BörüKöprü Eşleştirme Aç", "ok");
        let btn_store2 = make_btn("BörüStore Aç", "default");
        let btn_waydroid = make_btn("Waydroid Kur (pkexec)", "primary");
        btn_kopru.connect_clicked(|_| {
            let _ = spawn_detached("boru-kopru", &[], None);
        });
        btn_store2.connect_clicked(|_| {
            let _ = spawn_detached("boru-store", &[], None);
        });
        wrow.append(&btn_kopru);
        wrow.append(&btn_store2);
        wrow.append(&btn_waydroid);
        win_box.append(&wrow);
        p_tools.append(&wcard);
        layout.stack.add_named(&wrap_scroll(&p_tools), Some("tools"));

        // Actions wiring
        {
            let th = theme.clone();
            let sw = shell_win.clone();
            btn_light.connect_clicked(move |_| {
                let _ = set_active_theme_file("light");
                th.apply("light");
                sw.show_toast("Kum Beji (aydınlık) tema uygulandı.", "ok");
            });
        }
        {
            let th = theme.clone();
            let sw = shell_win.clone();
            btn_dark.connect_clicked(move |_| {
                let _ = set_active_theme_file("dark");
                th.apply("dark");
                sw.show_toast("RAL 7016 (karanlık) tema uygulandı.", "ok");
            });
        }
        {
            let lbl = m_pwr.clone();
            let sw = shell_win.clone();
            btn_bal.connect_clicked(move |_| {
                let (rc, _, err) = run_cmd_status("boru-power", &["set", "balanced"]);
                if rc == 0 {
                    lbl.set_label("BALANCED");
                    sw.show_toast("Güç profili: BALANCED", "ok");
                } else {
                    sw.show_toast(err.trim(), "warn");
                }
            });
        }
        {
            let lbl = m_pwr.clone();
            let sw = shell_win.clone();
            btn_trb.connect_clicked(move |_| {
                let (rc, _, err) = run_cmd_status("boru-power", &["set", "turbo"]);
                if rc == 0 {
                    lbl.set_label("TURBO");
                    sw.show_toast("Güç profili: TURBO", "ok");
                } else {
                    sw.show_toast(err.trim(), "warn");
                }
            });
        }
        {
            let sw = shell_win.clone();
            btn_kb.connect_clicked(move |_| {
                let idx = kb_dd.selected() as usize;
                let code = layouts.get(idx).copied().unwrap_or("tr");
                match apply_keyboard_layout(code) {
                    Ok(m) => sw.show_toast(&m, "ok"),
                    Err(e) => sw.show_toast(&e, "warn"),
                }
            });
        }
        {
            let sw = shell_win.clone();
            btn_enroll.connect_clicked(move |_| {
                sw.show_toast("Kameradan yüz kaydı alınıyor...", "info");
                let sw2 = sw.clone();
                spawn_bg(
                    move || crate::face::enroll_live(&current_username(), "auto", 12, 15.0, None),
                    move |res| match res {
                        Ok((_, dev, n)) => {
                            sw2.show_toast(&format!("Yüz kaydedildi ({n} örnek, {dev})."), "ok")
                        }
                        Err(e) => sw2.show_toast(&e, "warn"),
                    },
                );
            });
        }
        {
            let sw = shell_win.clone();
            btn_waydroid.connect_clicked(move |_| {
                sw.show_toast("Waydroid kurulumu başlatılıyor...", "info");
                let sw2 = sw.clone();
                spawn_bg(
                    || run_cmd_status("pkexec", &["waydroid", "init", "-s", "GAPPS"]),
                    move |(rc, _, err)| {
                        sw2.show_toast(
                            if rc == 0 {
                                "Waydroid kurulumu tamamlandı!"
                            } else if !err.trim().is_empty() {
                                err.trim()
                            } else {
                                "Waydroid kurulamadı."
                            },
                            if rc == 0 { "ok" } else { "danger" },
                        );
                    },
                );
            });
        }
        {
            let sw = shell_win.clone();
            btn_finish.connect_clicked(move |_| {
                let mp = first_boot_marker_path();
                if mp.is_file() {
                    let _ = fs::remove_file(mp);
                }
                sw.close();
            });
        }

        layout.set_active("welcome");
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
    let mp = first_boot_marker_path();
    if mp.file_name().and_then(|s| s.to_str()) != Some("first-boot-pending") {
        return Err("first-boot marker yolu geçersiz.".into());
    }
    println!("[boru-hosgeldin] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-hosgeldin — BörüHoşgeldin: BoruOS v2.0 İlk Açılış Sihirbazı\n\
         \n\
         Kullanım:\n\
           boru-hosgeldin                   İlk açılış sihirbazını açar\n\
           boru-hosgeldin --if-first-boot   Yalnızca ilk kurulum sonrası açılışta çalışır\n\
           boru-hosgeldin --check           GTK4 başlatmadan duman testi\n\
           boru-hosgeldin --help            Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut if_first_boot = false;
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
                        eprintln!("[boru-hosgeldin] HATA: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--if-first-boot" => if_first_boot = true,
            other => {
                eprintln!("[boru-hosgeldin] Bilinmeyen argüman: {other}");
                return ExitCode::FAILURE;
            }
        }
    }
    if if_first_boot && std::path::Path::new("/run/archiso/bootmnt").is_dir() {
        return crate::kur::run(&[]);
    }
    if if_first_boot && !first_boot_marker_path().is_file() {
        return ExitCode::SUCCESS;
    }
    launch_gui()
}
