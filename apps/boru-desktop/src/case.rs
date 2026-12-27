//! boru-case — BörüCase: BörüVaults Isolated Account Vaults & Virtual C:\ / BörüWin Manager.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use boru_ui_rs::{spawn_detached, BoruWindowShell, ThemeController};
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Application, Box as GtkBox, CheckButton, DropDown, Entry, FileDialog, Grid, Label, Orientation,
};
use serde_json::{json, Value};

use crate::ui_common::{
    clear_box, make_badge, make_btn, make_card, make_empty_state, make_heading, make_kv_row,
    make_page_box, run_json_cmd, split_cmd_args, wrap_scroll, write_atomic, xdg_config_dir,
    xdg_data_dir, RefreshSlot, V2ShellLayout,
};

const PLATFORM_PRESETS: &[(&str, &str)] = &[
    ("Genel / Özel", ""),
    ("Steam", "steam"),
    ("Epic Games (Heroic)", "heroic"),
    ("GOG / Oyun", "lutris"),
    ("Riot / BörüWin", "boru-win run"),
    ("BörüWeb Tarayıcı", "boru-web"),
    ("Çalışma Profili", "boru-terminal"),
];

#[derive(Clone, Debug)]
pub struct CaseMeta {
    pub category: String,
    pub launch_cmd: String,
    pub no_net: bool,
}

pub fn case_profiles_path() -> PathBuf {
    if let Ok(p) = env::var("BORU_CASE_PROFILES") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    xdg_config_dir().join("boru-os").join("case-profiles.json")
}

pub fn load_case_profiles(path: Option<&Path>) -> BTreeMap<String, CaseMeta> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(case_profiles_path);
    let mut out = BTreeMap::new();
    let Ok(raw) = fs::read_to_string(&fp) else {
        return out;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return out;
    };
    if let Some(obj) = val.as_object() {
        for (k, v) in obj {
            out.insert(
                k.clone(),
                CaseMeta {
                    category: v
                        .get("category")
                        .and_then(Value::as_str)
                        .unwrap_or("İzole Kasa")
                        .to_string(),
                    launch_cmd: v
                        .get("launch_cmd")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    no_net: v.get("no_net").and_then(Value::as_bool).unwrap_or(false),
                },
            );
        }
    }
    out
}

pub fn save_case_profiles(
    data: &BTreeMap<String, CaseMeta>,
    path: Option<&Path>,
) -> Result<(), String> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(case_profiles_path);
    let mut map = serde_json::Map::new();
    for (k, v) in data {
        map.insert(
            k.clone(),
            json!({
                "category": v.category,
                "launch_cmd": v.launch_cmd,
                "no_net": v.no_net,
            }),
        );
    }
    let text = serde_json::to_string_pretty(&Value::Object(map)).map_err(|e| e.to_string())? + "\n";
    write_atomic(&fp, &text)
}

fn list_installed_windows_apps() -> Vec<(String, String)> {
    let apps_dir = xdg_data_dir().join("applications");
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(&apps_dir) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|x| x.path())).collect();
    paths.sort();
    for p in paths {
        if p.extension().and_then(|s| s.to_str()) != Some("desktop") {
            continue;
        }
        let Ok(txt) = fs::read_to_string(&p) else {
            continue;
        };
        if !txt.contains("boru-win") {
            continue;
        }
        let mut name = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("App")
            .to_string();
        let mut exec_cmd = String::new();
        for line in txt.lines() {
            if let Some(rest) = line.strip_prefix("Name=") {
                name = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("Exec=") {
                exec_cmd = rest.trim().to_string();
            }
        }
        if !exec_cmd.is_empty() {
            out.push((name, exec_cmd));
        }
    }
    out
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.case")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüCase",
            "BörüVaults Çoklu Hesap Kasaları & Sanal C:\\",
            1100,
            700,
            true,
        );

        let meta_map = Rc::new(RefCell::new(load_case_profiles(None)));

        let footer = GtkBox::new(Orientation::Vertical, 6);
        let btn_refresh = make_btn("Yenile", "default");
        footer.append(&btn_refresh);

        let layout = V2ShellLayout::new(
            &[
                ("vaults", "Hesap Kasaları"),
                ("win", "Sanal C:\\ & BörüWin"),
            ],
            "BörüCase",
            "İzole Kasalar & Wine",
            Some(footer.upcast_ref()),
            210,
            None,
        );

        // ---- Tab 1: Vaults ----
        let p_vaults = make_page_box();
        let (ccard, cin) = make_card(
            Some("Yeni İzole Hesap Kasası Oluştur (Steam, Epic, GOG, Riot, Tarayıcı, İş)"),
            true,
        );
        let g = Grid::new();
        g.set_row_spacing(8);
        g.set_column_spacing(8);

        let v_name = Entry::new();
        v_name.set_placeholder_text(Some("Kasa adı (örn: epic-ana, tarayici-is)"));
        v_name.set_hexpand(true);

        let preset_labels: Vec<&str> = PLATFORM_PRESETS.iter().map(|(l, _)| *l).collect();
        let v_platform = DropDown::from_strings(&preset_labels);

        let v_cmd = Entry::new();
        v_cmd.set_placeholder_text(Some("Başlatma komutu (örn: steam, boru-web)"));
        v_cmd.set_hexpand(true);

        let v_share = Entry::new();
        v_share.set_placeholder_text(Some("Paylaşımlı klasör (örn: /srv/boru-shared/SteamLibrary)"));
        v_share.set_hexpand(true);

        let v_nonet = CheckButton::with_label("Ağ Kilidi (--no-net)");

        g.attach(&Label::new(Some("Ad:")), 0, 0, 1, 1);
        g.attach(&v_name, 1, 0, 1, 1);
        g.attach(&Label::new(Some("Kategori:")), 2, 0, 1, 1);
        g.attach(&v_platform, 3, 0, 1, 1);
        g.attach(&Label::new(Some("Komut:")), 0, 1, 1, 1);
        g.attach(&v_cmd, 1, 1, 1, 1);
        g.attach(&Label::new(Some("Paylaşım:")), 2, 1, 1, 1);
        g.attach(&v_share, 3, 1, 1, 1);
        cin.append(&g);

        let brow = GtkBox::new(Orientation::Horizontal, 8);
        brow.append(&v_nonet);
        let bsp = GtkBox::new(Orientation::Horizontal, 0);
        bsp.set_hexpand(true);
        brow.append(&bsp);
        let btn_create = make_btn("Kasa Oluştur", "primary");
        brow.append(&btn_create);
        cin.append(&brow);
        p_vaults.append(&ccard);

        let vault_list = GtkBox::new(Orientation::Vertical, 8);
        p_vaults.append(&wrap_scroll(&vault_list));
        layout.stack.add_named(&p_vaults, Some("vaults"));

        // ---- Tab 2: Virtual C:\ & BörüWin ----
        let p_win = make_page_box();
        let act = GtkBox::new(Orientation::Horizontal, 8);
        let btn_exe = make_btn(".exe Çalıştır (boru-win)", "primary");
        let btn_msi = make_btn(".msi Kur (boru-win)", "ok");
        let btn_term = make_btn("Sanal C:\\ Terminal", "default");
        btn_term.connect_clicked(|_| {
            let _ = spawn_detached("boru-terminal", &["--win".into()], None);
        });
        act.append(&btn_exe);
        act.append(&btn_msi);
        act.append(&btn_term);
        p_win.append(&act);

        let win_box = GtkBox::new(Orientation::Vertical, 10);
        p_win.append(&wrap_scroll(&win_box));
        layout.stack.add_named(&p_win, Some("win"));

        {
            let vc = v_cmd.clone();
            v_platform.connect_selected_notify(move |dd| {
                if let Some(&(_, cmd)) = PLATFORM_PRESETS.get(dd.selected() as usize) {
                    if !cmd.is_empty() {
                        vc.set_text(cmd);
                    }
                }
            });
        }

        let refresh_vaults: RefreshSlot = Rc::new(RefCell::new(None));
        {
            let vl = vault_list.clone();
            let mm = meta_map.clone();
            let sw = shell_win.clone();
            let self_ref = refresh_vaults.clone();
            let cb: Rc<dyn Fn()> = Rc::new(move || {
                clear_box(&vl);
                let vaults = run_json_cmd("boru-vault", &["list", "--json"])
                    .and_then(|v| v.get("vaults").and_then(Value::as_array).cloned())
                    .unwrap_or_default();
                if vaults.is_empty() {
                    vl.append(&make_empty_state(
                        "Henüz Kasa Yok",
                        "Yukarıdan Steam, Epic, GOG, Riot, tarayıcı veya iş profili kasası oluşturun.",
                    ));
                    return;
                }
                for v in vaults {
                    let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    let home = v.get("home").and_then(Value::as_str).unwrap_or("—").to_string();
                    let share_dir = v.get("share_dir").and_then(Value::as_str).unwrap_or("");
                    let meta = mm.borrow().get(&name).cloned();
                    let no_net = meta
                        .as_ref()
                        .map(|m| m.no_net)
                        .unwrap_or_else(|| v.get("no_net").and_then(Value::as_bool).unwrap_or(false));
                    let launch_cmd = meta.as_ref().map(|m| m.launch_cmd.clone()).unwrap_or_default();
                    let cat = meta
                        .as_ref()
                        .map(|m| m.category.clone())
                        .unwrap_or_else(|| "İzole Kasa".into());

                    let (card, cin) = make_card(None, true);
                    let top = GtkBox::new(Orientation::Horizontal, 8);
                    top.append(&make_heading(&name));
                    top.append(&make_badge(&cat, "info"));
                    top.append(&make_badge(
                        if no_net { "Ağ Kapalı (--no-net)" } else { "Ağ Açık" },
                        if no_net { "warn" } else { "ok" },
                    ));
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    top.append(&sp);

                    let b_net = make_btn("Ağ Kilidi", "default");
                    let b_files = make_btn("Klasör", "default");
                    let b_run = make_btn("Başlat", "primary");
                    let b_del = make_btn("Sil", "danger");

                    {
                        let mm1 = mm.clone();
                        let nm1 = name.clone();
                        let sw1 = sw.clone();
                        let rcb = self_ref.clone();
                        b_net.connect_clicked(move |_| {
                            {
                                let mut map = mm1.borrow_mut();
                                let entry = map.entry(nm1.clone()).or_insert(CaseMeta {
                                    category: "İzole Kasa".into(),
                                    launch_cmd: String::new(),
                                    no_net: false,
                                });
                                entry.no_net = !entry.no_net;
                                let _ = save_case_profiles(&map, None);
                            }
                            sw1.show_toast(&format!("{nm1}: ağ kilidi güncellendi."), "info");
                            if let Some(f) = rcb.borrow().as_ref() {
                                f();
                            }
                        });
                    }
                    {
                        let h1 = home.clone();
                        b_files.connect_clicked(move |_| {
                            let _ = spawn_detached("boru-files", std::slice::from_ref(&h1), None);
                        });
                    }
                    {
                        let nm1 = name.clone();
                        let lc1 = launch_cmd.clone();
                        let sw1 = sw.clone();
                        b_run.connect_clicked(move |_| {
                            let tokens = if lc1.trim().is_empty() {
                                vec!["boru-terminal".into()]
                            } else {
                                split_cmd_args(&lc1)
                            };
                            let mut argv = vec!["run".into(), nm1.clone()];
                            if no_net {
                                argv.push("--no-net".into());
                            }
                            argv.push("--".into());
                            argv.extend(tokens);
                            match spawn_detached("boru-vault", &argv, None) {
                                Ok(()) => sw1.show_toast(&format!("{nm1} başlatıldı."), "ok"),
                                Err(e) => sw1.show_toast(&e, "danger"),
                            }
                        });
                    }
                    {
                        let nm1 = name.clone();
                        let mm1 = mm.clone();
                        let sw1 = sw.clone();
                        let rcb = self_ref.clone();
                        b_del.connect_clicked(move |_| {
                            let res = run_json_cmd("boru-vault", &["delete", &nm1, "--json"]);
                            if res.as_ref().and_then(|v| v.get("ok").and_then(Value::as_bool)) == Some(true) {
                                mm1.borrow_mut().remove(&nm1);
                                let _ = save_case_profiles(&mm1.borrow(), None);
                                sw1.show_toast(&format!("Kasa silindi: {nm1}"), "ok");
                                if let Some(f) = rcb.borrow().as_ref() {
                                    f();
                                }
                            } else {
                                sw1.show_toast("Kasa silinemedi.", "danger");
                            }
                        });
                    }

                    top.append(&b_net);
                    top.append(&b_files);
                    top.append(&b_run);
                    top.append(&b_del);
                    cin.append(&top);
                    cin.append(&make_kv_row("İzole HOME", &home, true));
                    if !share_dir.is_empty() {
                        cin.append(&make_kv_row("Paylaşımlı Klasör", share_dir, true));
                    }
                    if !launch_cmd.is_empty() {
                        cin.append(&make_kv_row("Başlatma Komutu", &launch_cmd, true));
                    }
                    vl.append(&card);
                }
            });
            *refresh_vaults.borrow_mut() = Some(cb);
        }

        let refresh_prefixes = {
            let wb = win_box.clone();
            let sw = shell_win.clone();
            Rc::new(move || {
                clear_box(&wb);
                let prefixes = run_json_cmd("boru-win", &["prefixes", "--json"])
                    .and_then(|v| v.get("prefixes").and_then(Value::as_array).cloned())
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| vec![json!({"name": "default"})]);

                for pfx in prefixes {
                    let pname = pfx.get("name").and_then(Value::as_str).unwrap_or("default");
                    let (card, cin) = make_card(Some(&format!("Sanal C:\\ Prefix: {pname}")), true);
                    let vmap = run_json_cmd("boru-win", &["paths", "--prefix", pname, "--json"])
                        .unwrap_or(Value::Null);
                    for (k, lbl) in [
                        ("drive_c", "Sanal C:\\"),
                        ("appdata", "%APPDATA%"),
                        ("localappdata", "%LOCALAPPDATA%"),
                        ("program_files", "Program Files"),
                        ("documents", "Belgeler"),
                    ] {
                        let p_str = vmap
                            .pointer(&format!("/virtual_c/paths/{k}"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if p_str.is_empty() {
                            continue;
                        }
                        let exists = vmap
                            .pointer(&format!("/virtual_c/exists/{k}"))
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let row = GtkBox::new(Orientation::Horizontal, 8);
                        row.append(&make_badge(
                            if exists { "HAZIR" } else { "BOŞ" },
                            if exists { "ok" } else { "neutral" },
                        ));
                        let kl = Label::new(Some(&format!("{lbl}: {p_str}")));
                        kl.set_xalign(0.0);
                        kl.set_hexpand(true);
                        kl.set_ellipsize(pango::EllipsizeMode::Middle);
                        kl.add_css_class("boru-mono");
                        let bo = make_btn("Aç", "default");
                        let ps = p_str.to_string();
                        bo.connect_clicked(move |_| {
                            let _ = spawn_detached("boru-files", std::slice::from_ref(&ps), None);
                        });
                        row.append(&kl);
                        row.append(&bo);
                        cin.append(&row);
                    }
                    wb.append(&card);
                }

                let (icard, iin) = make_card(Some("Kurulu Windows Uygulamaları (.msi / .exe)"), true);
                let win_apps = list_installed_windows_apps();
                if win_apps.is_empty() {
                    iin.append(&make_empty_state(
                        "Kurulu Windows Uygulaması Yok",
                        "Yukarıdan .msi veya .exe seçerek BörüWin ile kurabilirsiniz.",
                    ));
                } else {
                    for (name, exec_str) in win_apps {
                        let row = GtkBox::new(Orientation::Horizontal, 8);
                        let lbl = Label::new(Some(&name));
                        lbl.set_xalign(0.0);
                        lbl.set_hexpand(true);
                        let br = make_btn("Çalıştır", "primary");
                        let sw1 = sw.clone();
                        br.connect_clicked(move |_| {
                            let tokens = split_cmd_args(&exec_str);
                            if let Some((prog, rest)) = tokens.split_first() {
                                if let Err(e) = spawn_detached(prog, rest, None) {
                                    sw1.show_toast(&e, "danger");
                                }
                            }
                        });
                        row.append(&lbl);
                        row.append(&br);
                        iin.append(&row);
                    }
                }
                wb.append(&icard);
            })
        };

        {
            let sw = shell_win.clone();
            let mm = meta_map.clone();
            let rv = refresh_vaults.clone();
            btn_create.connect_clicked(move |_| {
                let name = v_name.text().trim().to_string();
                if name.is_empty() {
                    sw.show_toast("Kasa adı boş olamaz.", "warn");
                    return;
                }
                let mut args: Vec<String> = vec!["create".into(), name.clone()];
                if v_nonet.is_active() {
                    args.push("--no-net".into());
                }
                let sh = v_share.text().trim().to_string();
                if !sh.is_empty() {
                    args.push("--share-dir".into());
                    args.push(sh);
                }
                args.push("--json".into());
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                let res = run_json_cmd("boru-vault", &refs);
                if res.as_ref().and_then(|v| v.get("ok").and_then(Value::as_bool)) == Some(true) {
                    let cat = PLATFORM_PRESETS
                        .get(v_platform.selected() as usize)
                        .map(|(l, _)| (*l).to_string())
                        .unwrap_or_else(|| "Genel / Özel".into());
                    mm.borrow_mut().insert(
                        name.clone(),
                        CaseMeta {
                            category: cat,
                            launch_cmd: v_cmd.text().trim().to_string(),
                            no_net: v_nonet.is_active(),
                        },
                    );
                    let _ = save_case_profiles(&mm.borrow(), None);
                    v_name.set_text("");
                    sw.show_toast(&format!("Kasa oluşturuldu: {name}"), "ok");
                    if let Some(f) = rv.borrow().as_ref() {
                        f();
                    }
                } else {
                    sw.show_toast("Kasa oluşturulamadı.", "danger");
                }
            });
        }

        let wire_pick = |btn: &gtk4::Button, action: &'static str| {
            let sw = shell_win.clone();
            btn.connect_clicked(move |_| {
                let dlg = FileDialog::builder()
                    .title("Windows .exe veya .msi Seçin")
                    .build();
                let sw2 = sw.clone();
                dlg.open(Some(&sw.window), None::<&gtk4::gio::Cancellable>, move |res| {
                    if let Ok(file) = res {
                        if let Some(path) = file.path() {
                            let _ = spawn_detached(
                                "boru-win",
                                &[action.into(), path.display().to_string()],
                                None,
                            );
                            sw2.show_toast(&format!("boru-win {action} başlatıldı."), "ok");
                        }
                    }
                });
            });
        };
        wire_pick(&btn_exe, "run");
        wire_pick(&btn_msi, "install");

        {
            let rv = refresh_vaults.clone();
            let rp = refresh_prefixes.clone();
            btn_refresh.connect_clicked(move |_| {
                if let Some(f) = rv.borrow().as_ref() {
                    f();
                }
                rp();
            });
        }

        if let Some(f) = refresh_vaults.borrow().as_ref() {
            f();
        }
        refresh_prefixes();
        layout.set_active("vaults");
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
    let td = env::temp_dir().join(format!("boru-case-check-{}", std::process::id()));
    let _ = fs::create_dir_all(&td);
    let fp = td.join("case.json");
    let mut map = BTreeMap::new();
    map.insert(
        "epic".into(),
        CaseMeta {
            category: "Epic Games".into(),
            launch_cmd: "heroic".into(),
            no_net: false,
        },
    );
    save_case_profiles(&map, Some(&fp))?;
    let loaded = load_case_profiles(Some(&fp));
    let _ = fs::remove_dir_all(&td);
    if loaded.get("epic").map(|m| m.launch_cmd.as_str()) != Some("heroic") {
        return Err("case-profiles roundtrip başarısız.".into());
    }
    println!("[boru-case] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-case — BörüCase: BörüVaults Hesap Kasaları & Sanal C:\\ Yöneticisi\n\
         \n\
         Kullanım:\n\
           boru-case             GTK4 kasa yöneticisini açar\n\
           boru-case --check     Kasa profili duman testi\n\
           boru-case --help      Bu yardım metnini gösterir"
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
                    eprintln!("[boru-case] HATA: {e}");
                    ExitCode::FAILURE
                }
            },
            other => {
                eprintln!("[boru-case] Bilinmeyen argüman: {other}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui()
}
