//! boru-game — BörüGame: Game Launcher, Minimal MangoHud Config, GameMode, FSR & Auto-Turbo Profiles.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use boru_ui_rs::{copy_text_to_clipboard, spawn_detached, BoruWindowShell, ThemeController};
use gtk4::prelude::*;
use gtk4::{
    Application, Box as GtkBox, CheckButton, DropDown, Entry, Grid, Label, Orientation, SpinButton,
    Switch,
};
use serde_json::{json, Value};

use crate::ui_common::{
    clear_box, make_badge, make_btn, make_card, make_empty_state, make_heading, make_kv_row,
    make_page_box, run_cmd_status, run_json_cmd, split_cmd_args, which_exists, wrap_scroll,
    write_atomic, xdg_config_dir, RefreshSlot, V2ShellLayout,
};

const DEFAULT_SYSTEM_MANGOHUD: &str = "/etc/boru-os/mangohud/MangoHud.conf";

#[derive(Clone, Debug)]
pub struct HudSettings {
    pub enabled: bool,
    pub position: String,
    pub font_size: u32,
    pub opacity: f64,
    pub toggle_key: String,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top-left".into(),
            font_size: 16,
            opacity: 0.82,
            toggle_key: "Shift_R+F12".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct GameProfile {
    pub id: String,
    pub name: String,
    pub command: String,
    pub fps_limit: u32,
    pub fsr_enabled: bool,
    pub fsr_strength: u32,
    pub auto_turbo: bool,
    pub mangohud: bool,
    pub gamemode: bool,
    pub extra_env: String,
}

pub fn user_mangohud_path() -> PathBuf {
    xdg_config_dir().join("MangoHud").join("MangoHud.conf")
}

pub fn game_profiles_path() -> PathBuf {
    if let Ok(p) = env::var("BORU_GAME_PROFILES") {
        let t = p.trim();
        if !t.is_empty() {
            return PathBuf::from(t);
        }
    }
    xdg_config_dir().join("boru-os").join("game-profiles.json")
}

pub fn load_hud_settings(conf_path: Option<&Path>) -> HudSettings {
    let mut cfg = HudSettings::default();
    let cand = conf_path
        .map(Path::to_path_buf)
        .unwrap_or_else(user_mangohud_path);
    let fp = if cand.is_file() {
        cand
    } else {
        PathBuf::from(DEFAULT_SYSTEM_MANGOHUD)
    };
    if let Ok(raw) = fs::read_to_string(&fp) {
        for line in raw.lines() {
            let s = line.trim();
            if s == "no_display" {
                cfg.enabled = false;
            } else if let Some(v) = s.strip_prefix("position=") {
                cfg.position = v.trim().to_string();
            } else if let Some(v) = s.strip_prefix("font_size=") {
                if let Ok(n) = v.trim().parse::<u32>() {
                    cfg.font_size = n;
                }
            } else if let Some(v) = s.strip_prefix("background_alpha=") {
                if let Ok(a) = v.trim().parse::<f64>() {
                    cfg.opacity = a;
                }
            } else if let Some(v) = s.strip_prefix("toggle_hud=") {
                cfg.toggle_key = v.trim().to_string();
            }
        }
    }
    cfg
}

pub fn render_mangohud_conf(cfg: &HudSettings, fps_limit: u32) -> String {
    let fsz = cfg.font_size.clamp(12, 28);
    let alpha = cfg.opacity.clamp(0.0, 1.0);
    let mut lines = vec![
        "# BörüGame Minimal Yatay Köşe HUD".to_string(),
        "legacy_layout=0".into(),
        "horizontal".into(),
        "horizontal_stretch=0".into(),
        "hud_no_margin".into(),
        format!("position={}", cfg.position),
        "offset_x=10".into(),
        "offset_y=10".into(),
        "round_corners=0".into(),
        format!("font_size={fsz}"),
        format!("background_alpha={alpha:.2}"),
        "background_color=2B3033".into(),
        "text_color=F2E6D8".into(),
        "fps_color=F2E6D8".into(),
        "gpu_color=7FB39E".into(),
        "cpu_color=88AEC7".into(),
        "frametime=0".into(),
        "fps".into(),
        "gpu_stats".into(),
        "gpu_text=GPU".into(),
        "cpu_stats".into(),
        "cpu_text=CPU".into(),
        "no_small_font".into(),
        format!("toggle_hud={}", cfg.toggle_key),
    ];
    if !cfg.enabled {
        lines.push("no_display".into());
    }
    if fps_limit > 0 {
        lines.push(format!("fps_limit={fps_limit}"));
    }
    lines.join("\n") + "\n"
}

pub fn save_hud_settings(cfg: &HudSettings, conf_path: Option<&Path>) -> Result<PathBuf, String> {
    let fp = conf_path
        .map(Path::to_path_buf)
        .unwrap_or_else(user_mangohud_path);
    write_atomic(&fp, &render_mangohud_conf(cfg, 0))?;
    Ok(fp)
}

pub fn load_game_profiles(path: Option<&Path>) -> Vec<GameProfile> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(game_profiles_path);
    let Ok(raw) = fs::read_to_string(&fp) else {
        return Vec::new();
    };
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    arr.into_iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            Some(GameProfile {
                id: obj.get("id").and_then(Value::as_str).unwrap_or("g0").into(),
                name: obj.get("name").and_then(Value::as_str).unwrap_or("Oyun").into(),
                command: obj.get("command").and_then(Value::as_str).unwrap_or("").into(),
                fps_limit: obj.get("fps_limit").and_then(Value::as_u64).unwrap_or(0) as u32,
                fsr_enabled: obj.get("fsr_enabled").and_then(Value::as_bool).unwrap_or(false),
                fsr_strength: obj.get("fsr_strength").and_then(Value::as_u64).unwrap_or(2) as u32,
                auto_turbo: obj.get("auto_turbo").and_then(Value::as_bool).unwrap_or(true),
                mangohud: obj.get("mangohud").and_then(Value::as_bool).unwrap_or(true),
                gamemode: obj.get("gamemode").and_then(Value::as_bool).unwrap_or(true),
                extra_env: obj.get("extra_env").and_then(Value::as_str).unwrap_or("").into(),
            })
        })
        .collect()
}

pub fn save_game_profiles(items: &[GameProfile], path: Option<&Path>) -> Result<(), String> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(game_profiles_path);
    let arr: Vec<Value> = items
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "command": p.command,
                "fps_limit": p.fps_limit,
                "fsr_enabled": p.fsr_enabled,
                "fsr_strength": p.fsr_strength,
                "auto_turbo": p.auto_turbo,
                "mangohud": p.mangohud,
                "gamemode": p.gamemode,
                "extra_env": p.extra_env,
            })
        })
        .collect();
    let text = serde_json::to_string_pretty(&Value::Array(arr)).map_err(|e| e.to_string())? + "\n";
    write_atomic(&fp, &text)
}

pub fn build_launch_plan(
    prof: &GameProfile,
    hud: &HudSettings,
) -> (BTreeMap<String, String>, Vec<String>) {
    let mut env_map = BTreeMap::new();
    if prof.fsr_enabled {
        env_map.insert("WINE_FULLSCREEN_FSR".into(), "1".into());
        env_map.insert(
            "WINE_FULLSCREEN_FSR_STRENGTH".into(),
            prof.fsr_strength.to_string(),
        );
    }
    if prof.fps_limit > 0 {
        env_map.insert("DXVK_FRAME_RATE".into(), prof.fps_limit.to_string());
    }
    for tok in split_cmd_args(&prof.extra_env) {
        if let Some((k, v)) = tok.split_once('=') {
            env_map.insert(k.to_string(), v.to_string());
        }
    }

    let mut wrapper = Vec::new();
    if prof.gamemode && which_exists("gamemoderun") {
        wrapper.push("gamemoderun".into());
    }
    if prof.mangohud && hud.enabled {
        env_map.insert("MANGOHUD".into(), "1".into());
        env_map.insert(
            "MANGOHUD_CONFIG".into(),
            render_mangohud_conf(hud, prof.fps_limit).replace('\n', ","),
        );
        wrapper.push("mangohud".into());
    }
    (env_map, wrapper)
}

fn cmd_launch(profile_key: &str, extra_cmd: &[String]) -> ExitCode {
    let profiles = load_game_profiles(None);
    let prof = profiles
        .into_iter()
        .find(|p| p.id == profile_key || p.name == profile_key)
        .unwrap_or(GameProfile {
            id: profile_key.into(),
            name: profile_key.into(),
            command: String::new(),
            fps_limit: 0,
            fsr_enabled: false,
            fsr_strength: 2,
            auto_turbo: true,
            mangohud: true,
            gamemode: true,
            extra_env: String::new(),
        });

    let raw_cmd: Vec<String> = if !extra_cmd.is_empty() {
        extra_cmd.to_vec()
    } else {
        split_cmd_args(&prof.command)
    };
    if raw_cmd.is_empty() {
        eprintln!("[boru-game] Hata: Çalıştırılacak oyun komutu belirtilmedi.");
        return ExitCode::from(2);
    }

    let prev_profile = if prof.auto_turbo {
        let prev = run_json_cmd("boru-power", &["status", "--json"])
            .and_then(|v| v.get("profile").and_then(Value::as_str).map(str::to_string));
        let _ = run_cmd_status("boru-power", &["set", "turbo"]);
        prev
    } else {
        None
    };

    let hud = load_hud_settings(None);
    let (env_map, mut full_cmd) = build_launch_plan(&prof, &hud);
    full_cmd.extend(raw_cmd);

    let status = Command::new(&full_cmd[0])
        .args(&full_cmd[1..])
        .envs(&env_map)
        .status();

    if prof.auto_turbo {
        if let Some(prev) = prev_profile {
            if prev != "turbo" {
                let _ = run_cmd_status("boru-power", &["set", &prev]);
            }
        }
    }

    match status {
        Ok(st) if st.success() => ExitCode::SUCCESS,
        Ok(st) => ExitCode::from(st.code().unwrap_or(1) as u8),
        Err(e) => {
            eprintln!("[boru-game] Başlatma hatası: {e}");
            ExitCode::FAILURE
        }
    }
}

fn gen_short_id() -> String {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:08x}", (ns as u32) ^ std::process::id())
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.game")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüGame",
            "Minimal HUD • GameMode • FSR • Steam/BörüWin Profilleri",
            1060,
            690,
            true,
        );

        let hud_cfg = Rc::new(RefCell::new(load_hud_settings(None)));
        let profiles = Rc::new(RefCell::new(load_game_profiles(None)));

        let layout = V2ShellLayout::new(
            &[
                ("profiles", "Oyun Profilleri"),
                ("hud", "Köşe Performans HUD"),
            ],
            "BörüGame",
            "MangoHud • GameMode",
            None,
            210,
            None,
        );

        // ---- Tab 1: Profiles ----
        let p_box = make_page_box();
        let (pcard, pin) = make_card(
            Some("Oyun Bazlı Profil Ekle (FPS Kilidi • GameMode • FSR • Otomatik Turbo)"),
            true,
        );
        let g = Grid::new();
        g.set_row_spacing(8);
        g.set_column_spacing(8);

        let g_name = Entry::new();
        g_name.set_placeholder_text(Some("Oyun Adı (örn: Cyberpunk 2077)"));
        g_name.set_hexpand(true);
        let g_cmd = Entry::new();
        g_cmd.set_placeholder_text(Some("Komut veya .exe (örn: boru-win run /yol/oyun.exe)"));
        g_cmd.set_hexpand(true);
        let g_fps = SpinButton::with_range(0.0, 360.0, 5.0);
        g_fps.set_value(60.0);
        let g_env = Entry::new();
        g_env.set_placeholder_text(Some("Ek Env (örn: MANGOHUD_DLSYM=1)"));
        g_env.set_hexpand(true);

        g.attach(&Label::new(Some("Oyun:")), 0, 0, 1, 1);
        g.attach(&g_name, 1, 0, 1, 1);
        g.attach(&Label::new(Some("FPS Sınırı (0=Sınırsız):")), 2, 0, 1, 1);
        g.attach(&g_fps, 3, 0, 1, 1);
        g.attach(&Label::new(Some("Komut:")), 0, 1, 1, 1);
        g.attach(&g_cmd, 1, 1, 1, 1);
        g.attach(&Label::new(Some("Ek Env:")), 2, 1, 1, 1);
        g.attach(&g_env, 3, 1, 1, 1);
        pin.append(&g);

        let prow = GtkBox::new(Orientation::Horizontal, 10);
        let g_fsr = CheckButton::with_label("FSR Ölçekleme");
        let g_gm = CheckButton::with_label("GameMode");
        g_gm.set_active(true);
        let g_turbo = CheckButton::with_label("Oto Turbo");
        g_turbo.set_active(true);
        let psp = GtkBox::new(Orientation::Horizontal, 0);
        psp.set_hexpand(true);
        let btn_add = make_btn("Profil Ekle", "primary");
        prow.append(&g_fsr);
        prow.append(&g_gm);
        prow.append(&g_turbo);
        prow.append(&psp);
        prow.append(&btn_add);
        pin.append(&prow);
        p_box.append(&pcard);

        p_box.append(&make_heading("Kayıtlı Oyun Profilleri"));
        let prof_list = GtkBox::new(Orientation::Vertical, 8);
        p_box.append(&prof_list);
        layout.stack.add_named(&wrap_scroll(&p_box), Some("profiles"));

        // ---- Tab 2: HUD ----
        let h_box = make_page_box();
        let (hcard, hin) = make_card(Some("Köşe Performans HUD (MangoHud — Minimal Yatay Şerit)"), true);
        let preview = GtkBox::new(Orientation::Horizontal, 14);
        for (txt, cls) in [
            ("FPS 144", "boru-mono"),
            ("GPU: 58%", "boru-ok-text"),
            ("CPU: 24%", "boru-info-text"),
        ] {
            let lbl = Label::new(Some(txt));
            lbl.add_css_class("boru-mono");
            lbl.add_css_class(cls);
            preview.append(&lbl);
        }
        hin.append(&preview);

        let cur_hud = hud_cfg.borrow().clone();
        let hrow = GtkBox::new(Orientation::Horizontal, 10);
        hrow.append(&Label::new(Some("HUD Etkin:")));
        let hud_sw = Switch::new();
        hud_sw.set_active(cur_hud.enabled);
        hrow.append(&hud_sw);

        hrow.append(&Label::new(Some("Köşe:")));
        let positions = ["top-left", "top-right", "bottom-left", "bottom-right"];
        let pos_dd = DropDown::from_strings(&positions);
        if let Some(pos_idx) = positions.iter().position(|&p| p == cur_hud.position) {
            pos_dd.set_selected(pos_idx as u32);
        }
        hrow.append(&pos_dd);

        hrow.append(&Label::new(Some("Font (px):")));
        let fsz_spin = SpinButton::with_range(12.0, 28.0, 1.0);
        fsz_spin.set_value(f64::from(cur_hud.font_size));
        hrow.append(&fsz_spin);

        let hsp = GtkBox::new(Orientation::Horizontal, 0);
        hsp.set_hexpand(true);
        hrow.append(&hsp);
        let btn_save_hud = make_btn("HUD Ayarını Kaydet", "primary");
        hrow.append(&btn_save_hud);
        hin.append(&hrow);
        hin.append(&make_kv_row(
            "Oyun İçi Aç/Kapat Kısayolu",
            &cur_hud.toggle_key,
            true,
        ));
        h_box.append(&hcard);
        layout.stack.add_named(&wrap_scroll(&h_box), Some("hud"));

        let render_profiles: RefreshSlot = Rc::new(RefCell::new(None));
        {
            let pl = prof_list.clone();
            let profs = profiles.clone();
            let sw = shell_win.clone();
            let self_ref = render_profiles.clone();
            let cb: Rc<dyn Fn()> = Rc::new(move || {
                clear_box(&pl);
                let items = profs.borrow().clone();
                if items.is_empty() {
                    pl.append(&make_empty_state(
                        "Oyun Profili Yok",
                        "Yukarıdan Steam veya BörüWin oyun profili ekleyin.",
                    ));
                    return;
                }
                for (idx, p) in items.iter().enumerate() {
                    let (card, cin) = make_card(None, true);
                    let top = GtkBox::new(Orientation::Horizontal, 8);
                    top.append(&make_heading(&p.name));
                    top.append(&make_badge(
                        &if p.fps_limit > 0 {
                            format!("{} FPS", p.fps_limit)
                        } else {
                            "Limitsiz FPS".into()
                        },
                        "info",
                    ));
                    if p.fsr_enabled {
                        top.append(&make_badge("FSR", "ok"));
                    }
                    if p.gamemode {
                        top.append(&make_badge("GAMEMODE", "ok"));
                    }
                    if p.auto_turbo {
                        top.append(&make_badge("OTO TURBO", "warn"));
                    }
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    top.append(&sp);

                    let steam_opt = format!("boru-game launch {} -- %command%", p.id);
                    let b_copy = make_btn("Steam Komutu", "default");
                    let b_run = make_btn("Başlat", "primary");
                    let b_del = make_btn("Sil", "danger");

                    let sw1 = sw.clone();
                    b_copy.connect_clicked(move |_| {
                        let _ = copy_text_to_clipboard(&steam_opt);
                        sw1.show_toast(&format!("Kopyalandı: {steam_opt}"), "ok");
                    });
                    let pid = p.id.clone();
                    let sw2 = sw.clone();
                    b_run.connect_clicked(move |_| {
                        let _ = spawn_detached("boru-game", &["launch".into(), pid.clone()], None);
                        sw2.show_toast("Oyun profili başlatıldı.", "ok");
                    });
                    let profs_d = profs.clone();
                    let rcb = self_ref.clone();
                    b_del.connect_clicked(move |_| {
                        {
                            let mut list = profs_d.borrow_mut();
                            if idx < list.len() {
                                list.remove(idx);
                                let _ = save_game_profiles(&list, None);
                            }
                        }
                        if let Some(f) = rcb.borrow().as_ref() {
                            f();
                        }
                    });
                    top.append(&b_copy);
                    top.append(&b_run);
                    top.append(&b_del);
                    cin.append(&top);
                    if !p.command.is_empty() {
                        cin.append(&make_kv_row("Komut", &p.command, true));
                    }
                    pl.append(&card);
                }
            });
            *render_profiles.borrow_mut() = Some(cb);
        }

        {
            let profs = profiles.clone();
            let sw = shell_win.clone();
            let rp = render_profiles.clone();
            btn_add.connect_clicked(move |_| {
                let name = g_name.text().trim().to_string();
                if name.is_empty() {
                    sw.show_toast("Oyun adı girin.", "warn");
                    return;
                }
                let p = GameProfile {
                    id: gen_short_id(),
                    name: name.clone(),
                    command: g_cmd.text().trim().to_string(),
                    fps_limit: g_fps.value() as u32,
                    fsr_enabled: g_fsr.is_active(),
                    fsr_strength: 2,
                    auto_turbo: g_turbo.is_active(),
                    mangohud: true,
                    gamemode: g_gm.is_active(),
                    extra_env: g_env.text().trim().to_string(),
                };
                profs.borrow_mut().push(p);
                let _ = save_game_profiles(&profs.borrow(), None);
                g_name.set_text("");
                g_cmd.set_text("");
                g_env.set_text("");
                if let Some(f) = rp.borrow().as_ref() {
                    f();
                }
                sw.show_toast(&format!("Oyun profili kaydedildi: {name}"), "ok");
            });
        }
        {
            let hcfg = hud_cfg.clone();
            let sw = shell_win.clone();
            btn_save_hud.connect_clicked(move |_| {
                let mut c = hcfg.borrow_mut();
                c.enabled = hud_sw.is_active();
                c.position = positions
                    .get(pos_dd.selected() as usize)
                    .copied()
                    .unwrap_or("top-left")
                    .into();
                c.font_size = fsz_spin.value() as u32;
                match save_hud_settings(&c, None) {
                    Ok(p) => sw.show_toast(&format!("MangoHud kaydedildi: {}", p.display()), "ok"),
                    Err(e) => sw.show_toast(&e, "danger"),
                }
            });
        }

        if let Some(f) = render_profiles.borrow().as_ref() {
            f();
        }
        layout.set_active("profiles");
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
    let hud = HudSettings::default();
    let conf = render_mangohud_conf(&hud, 120);
    if !conf.contains("horizontal\n")
        || !conf.contains("fps\n")
        || !conf.contains("gpu_stats\n")
        || !conf.contains("fps_limit=120\n")
    {
        return Err("MangoHud yapılandırması eksik.".into());
    }
    let td = env::temp_dir().join(format!("boru-game-check-{}", std::process::id()));
    let _ = fs::create_dir_all(&td);
    let fp = td.join("game-profiles.json");
    let sample = vec![GameProfile {
        id: "g1".into(),
        name: "Test".into(),
        command: "steam".into(),
        fps_limit: 60,
        fsr_enabled: true,
        fsr_strength: 2,
        auto_turbo: true,
        mangohud: true,
        gamemode: false,
        extra_env: String::new(),
    }];
    save_game_profiles(&sample, Some(&fp))?;
    let loaded = load_game_profiles(Some(&fp));
    let _ = fs::remove_dir_all(&td);
    let (env_m, wrap) = build_launch_plan(&loaded[0], &hud);
    if env_m.get("WINE_FULLSCREEN_FSR").map(String::as_str) != Some("1")
        || !wrap.iter().any(|w| w == "mangohud")
    {
        return Err("Oyun başlatma planı doğrulaması başarısız.".into());
    }
    println!("[boru-game] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-game — BörüGame: Minimal MangoHud, GameMode & Oyun Profil Yöneticisi\n\
         \n\
         Kullanım:\n\
           boru-game                          GTK4 oyun yöneticisini açar\n\
           boru-game --check                  MangoHud ve profil duman testi\n\
           boru-game hud <on|off|status>      MangoHud durumunu yönetir\n\
           boru-game launch <profil> [-- cmd] Oyun profiliyle başlatır\n\
           boru-game --help                   Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--check") {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-game] HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match args.first().map(String::as_str) {
        Some("hud") => {
            let state = args.get(1).map(String::as_str).unwrap_or("status");
            let mut cfg = load_hud_settings(None);
            match state {
                "status" => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "enabled": cfg.enabled,
                            "position": cfg.position,
                            "font_size": cfg.font_size,
                            "opacity": cfg.opacity,
                            "toggle_key": cfg.toggle_key,
                        }))
                        .unwrap_or_default()
                    );
                    ExitCode::SUCCESS
                }
                "on" | "off" => {
                    cfg.enabled = state == "on";
                    match save_hud_settings(&cfg, None) {
                        Ok(fp) => {
                            println!(
                                "[boru-game] HUD {} -> {}",
                                if cfg.enabled { "acik" } else { "kapali" },
                                fp.display()
                            );
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("[boru-game] {e}");
                            ExitCode::FAILURE
                        }
                    }
                }
                other => {
                    eprintln!("[boru-game] Bilinmeyen hud durumu: {other}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("launch") => {
            let Some(prof) = args.get(1) else {
                eprintln!("[boru-game] Profil adı/ID gerekli.");
                return ExitCode::FAILURE;
            };
            let tail: Vec<String> = args[2..]
                .iter()
                .filter(|s| s.as_str() != "--")
                .cloned()
                .collect();
            cmd_launch(prof, &tail)
        }
        None => launch_gui(),
        Some(other) => {
            eprintln!("[boru-game] Bilinmeyen argüman: {other}");
            ExitCode::FAILURE
        }
    }
}
