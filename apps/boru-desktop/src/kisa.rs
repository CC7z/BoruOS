//! boru-kisa — BörüKısa: Wayfire IPC & System Automation Rules Studio.

use std::cell::RefCell;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use boru_ui_rs::{send_to_borudrop, spawn_detached, BoruWindowShell, ThemeController};
use chrono::Utc;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, DropDown, Entry, Grid, Label, Orientation, TextView,
};
use serde_json::{json, Value};

use crate::ui_common::{
    clear_box, make_badge, make_btn, make_card, make_empty_state, make_heading, make_kv_row,
    make_page_box, run_cmd_status, split_cmd_args, wrap_scroll, write_atomic, xdg_config_dir,
    xdg_data_dir, RefreshSlot, V2ShellLayout,
};

const TRIGGER_TYPES: &[(&str, &str)] = &[
    ("window_open", "Pencere Açılınca (Wayfire IPC)"),
    ("window_close", "Pencere Kapanınca (Wayfire IPC)"),
    ("power_state", "Güç / Priz Değişince (boru-power)"),
    ("folder_watch", "Klasöre Dosya Düşünce"),
    ("network_device", "Ağ / Cihaz Değişince"),
    ("timer", "Zamanlayıcı (sn)"),
    ("hotkey", "Kısayol / El ile Tetikleme"),
];

const ACTION_TYPES: &[(&str, &str)] = &[
    ("power_set", "Güç Profili (boru-power set)"),
    ("node_ctrl", "Sunucu Düğümü (boru-node)"),
    ("vault_run", "Hesap Kasası (boru-vault run)"),
    ("wayfire_ipc", "Wayfire IPC Makrosu (boru-wf-ipc)"),
    ("borudrop_add", "BörüDrop Rafına Aktar"),
    ("exec_cmd", "Doğrudan Komut Çalıştır"),
    ("notify", "Sistem Bildirimi (notify-send)"),
];

#[derive(Clone, Debug)]
pub struct KisaAction {
    pub kind: String,
    pub arg: String,
}

#[derive(Clone, Debug)]
pub struct KisaRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger_type: String,
    pub trigger_match: String,
    pub actions: Vec<KisaAction>,
}

pub fn rules_file_path() -> PathBuf {
    if let Ok(p) = env::var("BORU_KISA_RULES") {
        let t = p.trim();
        if !t.is_empty() {
            return PathBuf::from(t);
        }
    }
    xdg_config_dir().join("boru-os").join("kisa-rules.json")
}

pub fn events_log_path() -> PathBuf {
    xdg_data_dir().join("boru-kisa").join("events.log")
}

pub fn default_rules() -> Vec<KisaRule> {
    vec![
        KisaRule {
            id: "oyun-turbo-ornek".into(),
            name: "Steam Açılınca Turbo Güç".into(),
            enabled: false,
            trigger_type: "window_open".into(),
            trigger_match: "steam".into(),
            actions: vec![
                KisaAction {
                    kind: "power_set".into(),
                    arg: "turbo".into(),
                },
                KisaAction {
                    kind: "notify".into(),
                    arg: "Oyun algılandı: Turbo güç profili etkin".into(),
                },
            ],
        },
        KisaRule {
            id: "indirme-drop-ornek".into(),
            name: "BörüDrop Klasör İzleme".into(),
            enabled: false,
            trigger_type: "folder_watch".into(),
            trigger_match: "~/Downloads/OtoDrop".into(),
            actions: vec![
                KisaAction {
                    kind: "borudrop_add".into(),
                    arg: "$BORU_TRIGGER_FILE".into(),
                },
                KisaAction {
                    kind: "notify".into(),
                    arg: "Yeni dosya BörüDrop rafına eklendi".into(),
                },
            ],
        },
    ]
}

pub fn load_rules(path: Option<&Path>) -> Vec<KisaRule> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(rules_file_path);
    let Ok(raw) = fs::read_to_string(&fp) else {
        return default_rules();
    };
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) else {
        return default_rules();
    };
    arr.into_iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            let trig = obj.get("trigger").and_then(Value::as_object);
            let acts = obj
                .get("actions")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            let ao = x.as_object()?;
                            Some(KisaAction {
                                kind: ao.get("type").and_then(Value::as_str).unwrap_or("notify").into(),
                                arg: ao.get("arg").and_then(Value::as_str).unwrap_or("").into(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(KisaRule {
                id: obj.get("id").and_then(Value::as_str).unwrap_or("r0").into(),
                name: obj.get("name").and_then(Value::as_str).unwrap_or("Kural").into(),
                enabled: obj.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                trigger_type: trig
                    .and_then(|t| t.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("window_open")
                    .into(),
                trigger_match: trig
                    .and_then(|t| t.get("match"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                actions: acts,
            })
        })
        .collect()
}

pub fn save_rules(rules: &[KisaRule], path: Option<&Path>) -> Result<(), String> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(rules_file_path);
    let arr: Vec<Value> = rules
        .iter()
        .map(|r| {
            let acts: Vec<Value> = r
                .actions
                .iter()
                .map(|a| json!({"type": a.kind, "arg": a.arg}))
                .collect();
            json!({
                "id": r.id,
                "name": r.name,
                "enabled": r.enabled,
                "trigger": {
                    "type": r.trigger_type,
                    "match": r.trigger_match,
                },
                "actions": acts,
            })
        })
        .collect();
    let text = serde_json::to_string_pretty(&Value::Array(arr)).map_err(|e| e.to_string())? + "\n";
    write_atomic(&fp, &text)
}

pub fn append_event_log(msg: &str, log_path: Option<&Path>) {
    let lp = log_path
        .map(Path::to_path_buf)
        .unwrap_or_else(events_log_path);
    if let Some(p) = lp.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&lp) {
        let ts = Utc::now().format("%Y-%m-%d %H:%M:%S");
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

pub fn match_rule_event(rule: &KisaRule, event_type: &str, payload: &str) -> bool {
    if !rule.enabled {
        return false;
    }
    if !rule.trigger_type.eq_ignore_ascii_case(event_type.trim()) {
        return false;
    }
    let m = rule.trigger_match.trim();
    if m.is_empty() || m == "*" {
        return true;
    }
    payload
        .to_ascii_lowercase()
        .contains(&m.to_ascii_lowercase())
}

pub fn execute_rule(rule: &KisaRule) -> (bool, String) {
    let mut last_msg = String::from("Çalıştırıldı");
    let mut all_ok = true;

    for act in &rule.actions {
        let res: Result<String, String> = match act.kind.as_str() {
            "power_set" => {
                let (rc, _, err) = run_cmd_status("boru-power", &["set", act.arg.trim()]);
                if rc == 0 {
                    Ok(format!("Güç profili: {}", act.arg.trim()))
                } else {
                    Err(err.trim().to_string())
                }
            }
            "wayfire_ipc" => {
                let tokens = split_cmd_args(&act.arg);
                let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
                let (rc, out, err) = run_cmd_status("boru-wf-ipc", &refs);
                if rc == 0 {
                    Ok(out.trim().to_string())
                } else {
                    Err(err.trim().to_string())
                }
            }
            "node_ctrl" => {
                let tokens = split_cmd_args(&act.arg);
                let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
                let (rc, out, err) = run_cmd_status("boru-node", &refs);
                if rc == 0 {
                    Ok(out.trim().to_string())
                } else {
                    Err(err.trim().to_string())
                }
            }
            "vault_run" => {
                let tokens = split_cmd_args(&act.arg);
                spawn_detached("boru-vault", &tokens, None)
                    .map(|()| "boru-vault tetiklendi".into())
            }
            "borudrop_add" => {
                let p = PathBuf::from(act.arg.trim());
                send_to_borudrop(&[p], "boru-kisa")
            }
            "exec_cmd" | "shell_cmd" => {
                let tokens = split_cmd_args(&act.arg);
                if let Some((prog, rest)) = tokens.split_first() {
                    spawn_detached(prog, rest, None).map(|()| format!("{prog} başlatıldı"))
                } else {
                    Err("Boş komut".into())
                }
            }
            "notify" => {
                let (rc, _, err) = run_cmd_status("notify-send", &["BörüKısa", act.arg.trim()]);
                if rc == 0 {
                    Ok("Bildirim gönderildi".into())
                } else {
                    Err(err.trim().to_string())
                }
            }
            other => Err(format!("Bilinmeyen aksiyon: {other}")),
        };
        match res {
            Ok(m) => {
                last_msg = if m.is_empty() { "Tamamlandı".into() } else { m };
            }
            Err(e) => {
                all_ok = false;
                last_msg = if e.is_empty() { "Aksiyon başarısız".into() } else { e };
            }
        }
    }
    append_event_log(&format!("{} -> {} ({})", rule.name, if all_ok { "OK" } else { "HATA" }, last_msg), None);
    (all_ok, last_msg)
}

fn gen_rule_id() -> String {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("k{:07x}", (ns as u32) ^ std::process::id())
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.kisa")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüKısa",
            "Wayfire IPC Otomasyon & Makro Stüdyosu",
            1120,
            720,
            true,
        );

        let rules = Rc::new(RefCell::new(load_rules(None)));

        let footer = GtkBox::new(Orientation::Vertical, 6);
        let btn_daemon = make_btn("Servisi Başlat (boru-kisad)", "ok");
        let btn_ref_log = make_btn("Günlüğü Yenile", "default");
        footer.append(&btn_daemon);
        footer.append(&btn_ref_log);

        let layout = V2ShellLayout::new(
            &[
                ("rules", "Otomasyon Kuralları"),
                ("log", "Çalışma Günlüğü"),
            ],
            "BörüKısa",
            "Wayfire Otomasyon",
            Some(footer.upcast_ref()),
            216,
            None,
        );

        // ---- Tab 1: Rules ----
        let p_rules = make_page_box();
        p_rules.append(&make_heading("Otomasyon Kuralları"));

        let (bcard, bin_box) = make_card(Some("Yeni Otomasyon Kuralı Oluştur"), true);
        let g = Grid::new();
        g.set_row_spacing(8);
        g.set_column_spacing(8);

        let r_name = Entry::new();
        r_name.set_placeholder_text(Some("Kural adı (örn: Steam Açılınca Turbo)"));
        r_name.set_hexpand(true);

        let trig_labels: Vec<&str> = TRIGGER_TYPES.iter().map(|(_, l)| *l).collect();
        let r_trig = DropDown::from_strings(&trig_labels);
        let r_match = Entry::new();
        r_match.set_placeholder_text(Some("Eşleşme (örn: steam, ac, ~/Downloads, 60)"));
        r_match.set_hexpand(true);

        let act_labels: Vec<&str> = ACTION_TYPES.iter().map(|(_, l)| *l).collect();
        let r_act = DropDown::from_strings(&act_labels);
        let r_arg = Entry::new();
        r_arg.set_placeholder_text(Some("Argüman (örn: turbo, toggle-expo, Merhaba)"));
        r_arg.set_hexpand(true);

        g.attach(&Label::new(Some("Ad:")), 0, 0, 1, 1);
        g.attach(&r_name, 1, 0, 1, 1);
        g.attach(&Label::new(Some("Tetikleyici:")), 2, 0, 1, 1);
        g.attach(&r_trig, 3, 0, 1, 1);
        g.attach(&Label::new(Some("Koşul:")), 0, 1, 1, 1);
        g.attach(&r_match, 1, 1, 1, 1);
        g.attach(&Label::new(Some("Aksiyon:")), 2, 1, 1, 1);
        g.attach(&r_act, 3, 1, 1, 1);
        g.attach(&Label::new(Some("Argüman:")), 0, 2, 1, 1);
        g.attach(&r_arg, 1, 2, 3, 1);
        bin_box.append(&g);

        let arow = GtkBox::new(Orientation::Horizontal, 8);
        arow.set_halign(Align::End);
        let btn_add = make_btn("Kural Ekle", "primary");
        arow.append(&btn_add);
        bin_box.append(&arow);
        p_rules.append(&bcard);

        let rules_box = GtkBox::new(Orientation::Vertical, 8);
        p_rules.append(&wrap_scroll(&rules_box));
        layout.stack.add_named(&p_rules, Some("rules"));

        // ---- Tab 2: Log ----
        let p_log = make_page_box();
        p_log.append(&make_heading("Çalışma Günlüğü"));
        let (lcard, lin) = make_card(Some("Son Olay Kayıtları"), true);
        lcard.set_vexpand(true);
        let log_tv = TextView::new();
        log_tv.set_editable(false);
        log_tv.set_monospace(true);
        lin.append(&wrap_scroll(&log_tv));
        p_log.append(&lcard);
        layout.stack.add_named(&p_log, Some("log"));

        let refresh_log = {
            let log_tv = log_tv.clone();
            Rc::new(move || {
                let lp = events_log_path();
                if let Ok(raw) = fs::read_to_string(&lp) {
                    let lines: Vec<&str> = raw.lines().collect();
                    let tail = &lines[lines.len().saturating_sub(80)..];
                    log_tv.buffer().set_text(&tail.join("\n"));
                } else {
                    log_tv.buffer().set_text("Henüz olay kaydı yok.");
                }
            })
        };

        let render_rules: RefreshSlot = Rc::new(RefCell::new(None));
        {
            let rb = rules_box.clone();
            let rules_ref = rules.clone();
            let sw = shell_win.clone();
            let rlog = refresh_log.clone();
            let self_ref = render_rules.clone();
            let cb: Rc<dyn Fn()> = Rc::new(move || {
                clear_box(&rb);
                let items = rules_ref.borrow().clone();
                if items.is_empty() {
                    rb.append(&make_empty_state(
                        "Kural Yok",
                        "Yukarıdan tetikleyici ve aksiyon seçerek otomasyon ekleyin.",
                    ));
                    return;
                }
                for (idx, r) in items.iter().enumerate() {
                    let (card, cin) = make_card(None, true);
                    let top = GtkBox::new(Orientation::Horizontal, 8);
                    top.append(&make_heading(&r.name));
                    top.append(&make_badge(&r.trigger_type, "info"));
                    top.append(&make_badge(
                        if r.enabled { "AKTİF" } else { "PASİF" },
                        if r.enabled { "ok" } else { "neutral" },
                    ));
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    top.append(&sp);

                    let b_tog = make_btn("Aç/Kapat", "default");
                    let b_run = make_btn("Şimdi Çalıştır", "primary");
                    let b_del = make_btn("Sil", "danger");

                    {
                        let rr = rules_ref.clone();
                        let rcb = self_ref.clone();
                        b_tog.connect_clicked(move |_| {
                            {
                                let mut list = rr.borrow_mut();
                                if let Some(item) = list.get_mut(idx) {
                                    item.enabled = !item.enabled;
                                    let _ = save_rules(&list, None);
                                }
                            }
                            if let Some(f) = rcb.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    {
                        let r_clone = r.clone();
                        let sw1 = sw.clone();
                        let rl1 = rlog.clone();
                        b_run.connect_clicked(move |_| {
                            let (ok, msg) = execute_rule(&r_clone);
                            sw1.show_toast(&msg, if ok { "ok" } else { "danger" });
                            rl1();
                        });
                    }
                    {
                        let rr = rules_ref.clone();
                        let rcb = self_ref.clone();
                        b_del.connect_clicked(move |_| {
                            {
                                let mut list = rr.borrow_mut();
                                if idx < list.len() {
                                    list.remove(idx);
                                    let _ = save_rules(&list, None);
                                }
                            }
                            if let Some(f) = rcb.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    top.append(&b_tog);
                    top.append(&b_run);
                    top.append(&b_del);
                    cin.append(&top);
                    cin.append(&make_kv_row(
                        "Koşul",
                        if r.trigger_match.is_empty() { "*" } else { &r.trigger_match },
                        true,
                    ));
                    let acts_str: Vec<String> = r
                        .actions
                        .iter()
                        .map(|a| format!("{}({})", a.kind, a.arg))
                        .collect();
                    cin.append(&make_kv_row("Aksiyonlar", &acts_str.join(", "), true));
                    rb.append(&card);
                }
            });
            *render_rules.borrow_mut() = Some(cb);
        }

        {
            let rr = rules.clone();
            let sw = shell_win.clone();
            let rcb = render_rules.clone();
            btn_add.connect_clicked(move |_| {
                let name = r_name.text().trim().to_string();
                if name.is_empty() {
                    sw.show_toast("Kural adı boş olamaz.", "warn");
                    return;
                }
                let t_key = TRIGGER_TYPES
                    .get(r_trig.selected() as usize)
                    .map(|(k, _)| *k)
                    .unwrap_or("window_open");
                let a_key = ACTION_TYPES
                    .get(r_act.selected() as usize)
                    .map(|(k, _)| *k)
                    .unwrap_or("notify");
                let rule = KisaRule {
                    id: gen_rule_id(),
                    name: name.clone(),
                    enabled: true,
                    trigger_type: t_key.into(),
                    trigger_match: r_match.text().trim().to_string(),
                    actions: vec![KisaAction {
                        kind: a_key.into(),
                        arg: r_arg.text().trim().to_string(),
                    }],
                };
                rr.borrow_mut().push(rule);
                let _ = save_rules(&rr.borrow(), None);
                r_name.set_text("");
                r_match.set_text("");
                r_arg.set_text("");
                if let Some(f) = rcb.borrow().as_ref() {
                    f();
                }
                sw.show_toast(&format!("Kural eklendi: {name}"), "ok");
            });
        }
        {
            let sw = shell_win.clone();
            btn_daemon.connect_clicked(move |_| {
                let _ = run_cmd_status("pkill", &["-x", "boru-kisad"]);
                match spawn_detached("boru-kisad", &[], None) {
                    Ok(()) => sw.show_toast("boru-kisad başlatıldı.", "ok"),
                    Err(e) => sw.show_toast(&e, "danger"),
                }
            });
        }
        {
            let rl = refresh_log.clone();
            btn_ref_log.connect_clicked(move |_| rl());
        }

        if let Some(f) = render_rules.borrow().as_ref() {
            f();
        }
        refresh_log();
        layout.set_active("rules");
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
    let td = env::temp_dir().join(format!("boru-kisa-check-{}", std::process::id()));
    let _ = fs::create_dir_all(&td);
    let fp = td.join("kisa-rules.json");
    let mut rules = default_rules();
    rules[0].enabled = true;
    save_rules(&rules, Some(&fp))?;
    let loaded = load_rules(Some(&fp));
    let _ = fs::remove_dir_all(&td);
    if loaded.len() < 2 || !match_rule_event(&loaded[0], "window_open", "steam_app_123") {
        return Err("BörüKısa kural eşleştirme/kayıt testi başarısız.".into());
    }
    println!("[boru-kisa] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-kisa — BörüKısa: Wayfire IPC Otomasyon & Makro Stüdyosu\n\
         \n\
         Kullanım:\n\
           boru-kisa             GTK4 otomasyon kuralı düzenleyicisini açar\n\
           boru-kisa --check     Kural eşleştirme duman testi\n\
           boru-kisa --help      Bu yardım metnini gösterir"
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
                    eprintln!("[boru-kisa] HATA: {e}");
                    ExitCode::FAILURE
                }
            },
            other => {
                eprintln!("[boru-kisa] Bilinmeyen argüman: {other}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui()
}
