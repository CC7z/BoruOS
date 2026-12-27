//! boru-sounds — BörüSounds: PipeWire Per-App Mixer, WebRTC Mic Denoise & Ambient Lofi Mixer.

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::{spawn_detached, BoruWindowShell, ThemeController};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Application, Box as GtkBox, FileDialog, Label, Orientation, SpinButton, Switch,
};
use serde_json::{json, Value};

use crate::ui_common::{
    clear_box, make_badge, make_btn, make_card, make_empty_state, make_heading,
    make_knobless_slider, make_kv_row, make_muted, make_page_box, run_cmd_status, run_json_cmd,
    wrap_scroll, write_atomic, xdg_config_dir, xdg_data_dir, xdg_runtime_dir, V2ShellLayout,
};

const SYSTEM_LOFI_DIR: &str = "/usr/share/boru-os/sounds/lofi";
const AUDIO_EXTS: &[&str] = &["ogg", "opus", "flac", "mp3", "wav", "m4a"];

#[derive(Clone, Debug)]
pub struct AudioStream {
    pub index: u32,
    pub app: String,
    pub media: String,
    pub category: String,
    pub volume: u32,
    pub muted: bool,
}

#[derive(Clone, Debug)]
pub struct LofiConfig {
    pub enabled: bool,
    pub idle_seconds: u32,
    pub volume: u32,
    pub custom_dirs: Vec<String>,
}

impl Default for LofiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_seconds: 60,
            volume: 28,
            custom_dirs: Vec::new(),
        }
    }
}

pub fn mic_denoise_conf_path(cfg_home: Option<&Path>) -> PathBuf {
    let base = cfg_home
        .map(Path::to_path_buf)
        .unwrap_or_else(xdg_config_dir);
    base.join("pipewire")
        .join("pipewire.conf.d")
        .join("90-boru-mic-denoise.conf")
}

pub fn is_mic_denoise_enabled(cfg_home: Option<&Path>) -> bool {
    mic_denoise_conf_path(cfg_home).is_file()
}

pub fn set_mic_denoise_enabled(enabled: bool, cfg_home: Option<&Path>) -> Result<PathBuf, String> {
    let fp = mic_denoise_conf_path(cfg_home);
    if enabled {
        let conf = "# Börü OS Mikrofon Gürültü Engelleme (PipeWire Echo-Cancel / WebRTC)\n\
context.modules = [\n\
  {\n\
    name = libpipewire-module-echo-cancel\n\
    args = {\n\
      library.name = aec/libspa-aec-webrtc\n\
      aec.args = {\n\
        webrtc.noise_suppression = true\n\
        webrtc.gain_control = true\n\
        webrtc.voice_detection = true\n\
      }\n\
      source.props = {\n\
        node.name = \"boru_mic_denoised\"\n\
        node.description = \"Börü OS Gürültü Engelleme Mikrofonu\"\n\
      }\n\
    }\n\
  }\n\
]\n";
        write_atomic(&fp, conf)?;
    } else if fp.is_file() {
        fs::remove_file(&fp).map_err(|e| e.to_string())?;
    }
    Ok(fp)
}

pub fn classify_audio_app(app_name: &str, binary: &str) -> &'static str {
    let joined = format!("{app_name} {binary}").to_ascii_lowercase();
    if ["steam", "wine", "proton", "umu", "lutris", "heroic", "gamescope"]
        .iter()
        .any(|k| joined.contains(k))
    {
        return "Oyun";
    }
    if ["firefox", "boru-web", "zen", "librewolf"]
        .iter()
        .any(|k| joined.contains(k))
    {
        return "Tarayıcı";
    }
    if ["discord", "vesktop", "telegram", "teams", "zoom", "mumble"]
        .iter()
        .any(|k| joined.contains(k))
    {
        return "Sohbet";
    }
    if ["mpv", "vlc", "kurtgozu", "boru-lofi", "spotify"]
        .iter()
        .any(|k| joined.contains(k))
    {
        return "Medya";
    }
    "Sistem"
}

pub fn parse_sink_inputs(raw: &Value) -> Vec<AudioStream> {
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else { continue };
        let props = obj.get("properties").and_then(Value::as_object);
        let app = props
            .and_then(|p| p.get("application.name").or_else(|| p.get("node.name")))
            .and_then(Value::as_str)
            .unwrap_or("Bilinmeyen Uygulama")
            .to_string();
        let media = props
            .and_then(|p| p.get("media.name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let binary = props
            .and_then(|p| p.get("application.process.binary"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut vol_pct = 100u32;
        if let Some(vmap) = obj.get("volume").and_then(Value::as_object) {
            if let Some(first) = vmap.values().next() {
                if let Some(vp) = first.get("value_percent").and_then(Value::as_str) {
                    if let Ok(n) = vp.trim_end_matches('%').trim().parse::<u32>() {
                        vol_pct = n;
                    }
                }
            }
        }
        out.push(AudioStream {
            index: obj.get("index").and_then(Value::as_u64).unwrap_or(0) as u32,
            category: classify_audio_app(&app, binary).into(),
            app,
            media,
            volume: vol_pct,
            muted: obj.get("mute").and_then(Value::as_bool).unwrap_or(false),
        });
    }
    out
}

fn lofi_config_path() -> PathBuf {
    xdg_config_dir().join("boru-os").join("lofi.json")
}

fn user_lofi_dir() -> PathBuf {
    xdg_data_dir().join("boru-sounds").join("lofi")
}

pub fn load_lofi_cfg() -> LofiConfig {
    let mut cfg = LofiConfig::default();
    if let Ok(raw) = fs::read_to_string(lofi_config_path()) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(b) = v.get("enabled").and_then(Value::as_bool) {
                cfg.enabled = b;
            }
            if let Some(n) = v.get("idle_seconds").and_then(Value::as_u64) {
                cfg.idle_seconds = n.clamp(5, 600) as u32;
            }
            if let Some(n) = v.get("volume").and_then(Value::as_u64) {
                cfg.volume = n.clamp(0, 100) as u32;
            }
            if let Some(arr) = v.get("custom_dirs").and_then(Value::as_array) {
                cfg.custom_dirs = arr
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect();
            }
        }
    }
    cfg
}

pub fn save_lofi_cfg(cfg: &LofiConfig) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&json!({
        "enabled": cfg.enabled,
        "idle_seconds": cfg.idle_seconds,
        "volume": cfg.volume,
        "custom_dirs": cfg.custom_dirs,
    }))
    .map_err(|e| e.to_string())?
        + "\n";
    write_atomic(&lofi_config_path(), &text)
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.sounds")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüSounds",
            "PipeWire Uygulama Karıştırıcı & Odaklayıcı Lofi",
            1060,
            690,
            true,
        );

        let lofi_cfg = Rc::new(RefCell::new(load_lofi_cfg()));

        let footer = GtkBox::new(Orientation::Vertical, 6);
        let btn_refresh = make_btn("Yenile", "default");
        footer.append(&btn_refresh);

        let layout = V2ShellLayout::new(
            &[
                ("mixer", "Uygulama Karıştırıcı"),
                ("lofi", "Odaklayıcı Lofi"),
            ],
            "BörüSounds",
            "PipeWire & Lofi",
            Some(footer.upcast_ref()),
            210,
            None,
        );

        // ---- Tab 1: PipeWire Mixer ----
        let p_mix = make_page_box();
        let (mcard, min_box) = make_card(Some("Ana Çıkış & Mikrofon Gürültü Engelleme"), true);
        let mrow = GtkBox::new(Orientation::Horizontal, 10);
        mrow.append(&Label::new(Some("Ana Ses:")));
        let master_scale = make_knobless_slider(0.0, 150.0, 2.0, 80.0);
        let btn_mute = make_btn("Sessiz Aç/Kapat", "default");
        mrow.append(&master_scale);
        mrow.append(&btn_mute);
        min_box.append(&mrow);

        let drow = GtkBox::new(Orientation::Horizontal, 10);
        drow.append(&Label::new(Some("Mikrofon Gürültü Engelleme (PipeWire WebRTC AEC):")));
        let denoise_sw = Switch::new();
        denoise_sw.set_active(is_mic_denoise_enabled(None));
        let dsp = GtkBox::new(Orientation::Horizontal, 0);
        dsp.set_hexpand(true);
        let btn_pw_restart = make_btn("PipeWire Yeniden Başlat", "default");
        drow.append(&denoise_sw);
        drow.append(&dsp);
        drow.append(&btn_pw_restart);
        min_box.append(&drow);
        p_mix.append(&mcard);

        p_mix.append(&make_heading("Uygulama Bazlı Ses Düzeyleri (Oyun • Tarayıcı • Sohbet • Medya)"));
        let streams_box = GtkBox::new(Orientation::Vertical, 8);
        p_mix.append(&streams_box);
        layout.stack.add_named(&wrap_scroll(&p_mix), Some("mixer"));

        // ---- Tab 2: Lofi Ambient Mixer ----
        let p_lofi = make_page_box();
        let (lcard, lin) = make_card(Some("Otomatik Odaklayıcı Lofi Motoru (boru-lofi-daemon)"), true);
        let cur_lofi = lofi_cfg.borrow().clone();

        let trow = GtkBox::new(Orientation::Horizontal, 10);
        trow.append(&Label::new(Some("Otomatik Lofi Aktif:")));
        let lofi_sw = Switch::new();
        lofi_sw.set_active(cur_lofi.enabled);
        let lofi_badge = make_badge("Hazırlanıyor", "info");
        let tsp = GtkBox::new(Orientation::Horizontal, 0);
        tsp.set_hexpand(true);
        let btn_lofi_start = make_btn("Motoru Başlat", "ok");
        let btn_lofi_next = make_btn("Sonraki Parça", "default");
        trow.append(&lofi_sw);
        trow.append(&lofi_badge);
        trow.append(&tsp);
        trow.append(&btn_lofi_start);
        trow.append(&btn_lofi_next);
        lin.append(&trow);

        let srow = GtkBox::new(Orientation::Horizontal, 10);
        srow.append(&Label::new(Some("Boşta Bekleme (sn):")));
        let idle_spin = SpinButton::with_range(5.0, 600.0, 5.0);
        idle_spin.set_value(f64::from(cur_lofi.idle_seconds));
        srow.append(&idle_spin);
        srow.append(&Label::new(Some("Lofi Ses (%):")));
        let lofi_vol = make_knobless_slider(0.0, 100.0, 2.0, f64::from(cur_lofi.volume));
        let btn_lofi_save = make_btn("Ayarları Kaydet", "primary");
        srow.append(&lofi_vol);
        srow.append(&btn_lofi_save);
        lin.append(&srow);
        lin.append(&make_muted(
            "Sistemde medya oynamıyorken yumuşak fade-in ile başlar; oyun/video sesi gelince fade-out ile durur.",
        ));
        p_lofi.append(&lcard);

        let (fcard, fin) = make_card(Some("Parça Klasörleri & Özel Lofi Müzikleri"), true);
        let frow = GtkBox::new(Orientation::Horizontal, 8);
        let btn_add_dir = make_btn("Özel Klasör Ekle...", "primary");
        let btn_open_dir = make_btn("Kişisel Lofi Klasörü", "default");
        frow.append(&btn_add_dir);
        frow.append(&btn_open_dir);
        fin.append(&frow);
        let tracks_box = GtkBox::new(Orientation::Vertical, 4);
        fin.append(&tracks_box);
        p_lofi.append(&fcard);
        layout.stack.add_named(&wrap_scroll(&p_lofi), Some("lofi"));

        // Refresh functions
        let refresh_mixer = {
            let sb = streams_box.clone();
            Rc::new(move || {
                clear_box(&sb);
                let data = run_json_cmd("pactl", &["-f", "json", "list", "sink-inputs"])
                    .unwrap_or(Value::Null);
                let streams = parse_sink_inputs(&data);
                if streams.is_empty() {
                    sb.append(&make_empty_state(
                        "Aktif Ses Akışı Yok",
                        "Şu anda ses çalan bir uygulama algılanmadı.",
                    ));
                    return;
                }
                for st in streams {
                    let (card, cin) = make_card(None, true);
                    let row = GtkBox::new(Orientation::Horizontal, 8);
                    row.append(&make_badge(&st.category, "info"));
                    let title = if st.media.is_empty() {
                        st.app.clone()
                    } else {
                        format!("{} — {}", st.app, st.media)
                    };
                    let lbl = Label::new(Some(&title));
                    lbl.set_xalign(0.0);
                    lbl.set_hexpand(true);
                    row.append(&lbl);

                    let sc = make_knobless_slider(0.0, 150.0, 2.0, f64::from(st.volume));
                    let sid = st.index;
                    sc.connect_value_changed(move |s| {
                        let sid_s = sid.to_string();
                        let vol_s = format!("{}%", s.value() as u32);
                        let _ = run_cmd_status("pactl", &["set-sink-input-volume", &sid_s, &vol_s]);
                    });
                    let bm = make_btn("Aç/Sustur", if st.muted { "danger" } else { "default" });
                    bm.connect_clicked(move |_| {
                        let sid_s = sid.to_string();
                        let _ = run_cmd_status("pactl", &["set-sink-input-mute", &sid_s, "toggle"]);
                    });
                    row.append(&sc);
                    row.append(&bm);
                    cin.append(&row);
                    sb.append(&card);
                }
            })
        };

        let refresh_lofi = {
            let tb = tracks_box.clone();
            let badge = lofi_badge.clone();
            let lcfg = lofi_cfg.clone();
            Rc::new(move || {
                let st_path = xdg_runtime_dir().join("boru-lofi").join("state.json");
                if let Ok(raw) = fs::read_to_string(&st_path) {
                    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        if let Some(txt) = v.get("status_text").and_then(Value::as_str) {
                            badge.set_label(txt);
                        }
                    }
                }
                clear_box(&tb);
                let mut dirs = vec![PathBuf::from(SYSTEM_LOFI_DIR), user_lofi_dir()];
                for d in &lcfg.borrow().custom_dirs {
                    dirs.push(PathBuf::from(d));
                }
                let mut found = 0usize;
                for d in dirs {
                    let Ok(rd) = fs::read_dir(&d) else { continue };
                    let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|x| x.path())).collect();
                    files.sort();
                    for f in files {
                        let ext = f
                            .extension()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .unwrap_or_default();
                        if f.is_file() && AUDIO_EXTS.contains(&ext.as_str()) {
                            found += 1;
                            let fname = f.file_name().and_then(|s| s.to_str()).unwrap_or("track");
                            tb.append(&make_kv_row(fname, &d.display().to_string(), true));
                        }
                    }
                }
                if found == 0 {
                    tb.append(&make_muted(
                        "Henüz parça bulunamadı; boru-lofi-gen ile üretilebilir veya özel klasör eklenebilir.",
                    ));
                }
            })
        };

        // Wiring
        master_scale.connect_value_changed(|s| {
            let vol = format!("{}%", s.value() as u32);
            let _ = run_cmd_status("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &vol]);
        });
        btn_mute.connect_clicked(|_| {
            let _ = run_cmd_status("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
        });
        {
            let sw = shell_win.clone();
            denoise_sw.connect_state_set(move |_, state| {
                match set_mic_denoise_enabled(state, None) {
                    Ok(_) => sw.show_toast(
                        if state {
                            "Mikrofon gürültü engelleme etkinleştirildi."
                        } else {
                            "Mikrofon gürültü engelleme kapatıldı."
                        },
                        "ok",
                    ),
                    Err(e) => sw.show_toast(&e, "danger"),
                }
                glib::Propagation::Proceed
            });
        }
        {
            let sw = shell_win.clone();
            btn_pw_restart.connect_clicked(move |_| {
                let (rc, _, err) = run_cmd_status(
                    "systemctl",
                    &["--user", "restart", "pipewire", "pipewire-pulse", "wireplumber"],
                );
                sw.show_toast(
                    if rc == 0 { "PipeWire yenilendi." } else { err.trim() },
                    if rc == 0 { "ok" } else { "danger" },
                );
            });
        }
        {
            let lcfg = lofi_cfg.clone();
            let sw = shell_win.clone();
            lofi_sw.connect_state_set(move |_, state| {
                lcfg.borrow_mut().enabled = state;
                let _ = save_lofi_cfg(&lcfg.borrow());
                sw.show_toast(
                    if state { "Otomatik Lofi açıldı." } else { "Otomatik Lofi kapatıldı." },
                    "info",
                );
                glib::Propagation::Proceed
            });
        }
        {
            let lcfg = lofi_cfg.clone();
            let sw = shell_win.clone();
            btn_lofi_save.connect_clicked(move |_| {
                {
                    let mut c = lcfg.borrow_mut();
                    c.enabled = lofi_sw.is_active();
                    c.idle_seconds = idle_spin.value() as u32;
                    c.volume = lofi_vol.value() as u32;
                    let _ = save_lofi_cfg(&c);
                }
                sw.show_toast("Lofi ayarları kaydedildi.", "ok");
            });
        }
        {
            let sw = shell_win.clone();
            btn_lofi_start.connect_clicked(move |_| {
                match spawn_detached("boru-lofi-daemon", &[], None) {
                    Ok(()) => sw.show_toast("boru-lofi-daemon başlatıldı.", "ok"),
                    Err(e) => sw.show_toast(&e, "danger"),
                }
            });
        }
        {
            let sw = shell_win.clone();
            btn_lofi_next.connect_clicked(move |_| {
                let (rc, out, _) = run_cmd_status("boru-lofi-daemon", &["--next"]);
                sw.show_toast(
                    if !out.trim().is_empty() {
                        out.trim()
                    } else if rc == 0 {
                        "Sonraki parça"
                    } else {
                        "boru-lofi-daemon yanıt vermedi"
                    },
                    "info",
                );
            });
        }
        {
            let sw = shell_win.clone();
            let lcfg = lofi_cfg.clone();
            let rl = refresh_lofi.clone();
            btn_add_dir.connect_clicked(move |_| {
                let dlg = FileDialog::builder()
                    .title("Özel Lofi Klasörü Seçin")
                    .build();
                let sw2 = sw.clone();
                let lcfg2 = lcfg.clone();
                let rl2 = rl.clone();
                dlg.select_folder(Some(&sw.window), None::<&gtk4::gio::Cancellable>, move |res| {
                    if let Ok(folder) = res {
                        if let Some(path) = folder.path() {
                            let s = path.display().to_string();
                            {
                                let mut c = lcfg2.borrow_mut();
                                if !c.custom_dirs.contains(&s) {
                                    c.custom_dirs.push(s.clone());
                                    let _ = save_lofi_cfg(&c);
                                }
                            }
                            rl2();
                            sw2.show_toast(&format!("Klasör eklendi: {s}"), "ok");
                        }
                    }
                });
            });
        }
        btn_open_dir.connect_clicked(|_| {
            let d = user_lofi_dir();
            let _ = fs::create_dir_all(&d);
            let _ = spawn_detached("boru-files", &[d.display().to_string()], None);
        });
        {
            let rm = refresh_mixer.clone();
            let rl = refresh_lofi.clone();
            btn_refresh.connect_clicked(move |_| {
                rm();
                rl();
            });
        }

        refresh_mixer();
        refresh_lofi();
        {
            let rm = refresh_mixer.clone();
            let rl = refresh_lofi.clone();
            let stack = layout.stack.clone();
            glib::timeout_add_local(Duration::from_millis(2500), move || {
                if stack.visible_child_name().as_deref() == Some("mixer") {
                    rm();
                } else {
                    rl();
                }
                glib::ControlFlow::Continue
            });
        }

        layout.set_active("mixer");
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
    if classify_audio_app("Firefox", "firefox") != "Tarayıcı"
        || classify_audio_app("proton-game", "wine64") != "Oyun"
    {
        return Err("Ses uygulama sınıflandırması hatalı.".into());
    }
    let sample = json!([{
        "index": 17,
        "mute": false,
        "volume": {"front-left": {"value_percent": "74%"}},
        "properties": {"application.name": "Discord", "media.name": "Voice"}
    }]);
    let parsed = parse_sink_inputs(&sample);
    if parsed.len() != 1 || parsed[0].category != "Sohbet" || parsed[0].volume != 74 {
        return Err("PipeWire sink-inputs ayrıştırma hatası.".into());
    }
    let td = env::temp_dir().join(format!("boru-sounds-check-{}", std::process::id()));
    let _ = fs::create_dir_all(&td);
    set_mic_denoise_enabled(true, Some(&td))?;
    let enabled = is_mic_denoise_enabled(Some(&td));
    set_mic_denoise_enabled(false, Some(&td))?;
    let disabled = !is_mic_denoise_enabled(Some(&td));
    let _ = fs::remove_dir_all(&td);
    if !enabled || !disabled {
        return Err("Mikrofon gürültü engelleme yapılandırma testi başarısız.".into());
    }
    println!("[boru-sounds] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-sounds — BörüSounds: PipeWire Uygulama Karıştırıcı & Odaklayıcı Lofi\n\
         \n\
         Kullanım:\n\
           boru-sounds             GTK4 ses mikserini açar\n\
           boru-sounds --check     PipeWire & mikrofon filtresi duman testi\n\
           boru-sounds --help      Bu yardım metnini gösterir"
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
                    eprintln!("[boru-sounds] HATA: {e}");
                    ExitCode::FAILURE
                }
            },
            other => {
                eprintln!("[boru-sounds] Bilinmeyen argüman: {other}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui()
}
