//! boru-yedek — BörüYedek: Compact 20px Floating Sheet Btrfs Snapshot & `boru-ota` Rollback Manager.

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use boru_ui_rs::{BoruWindowShell, ThemeController};
use chrono::{DateTime, Local};
use gtk4::prelude::*;
use gtk4::{Application, Box as GtkBox, DropDown, Entry, Label, Orientation, SpinButton, Switch};
use serde_json::{json, Value};

use crate::ui_common::{
    clear_box, make_badge, make_btn, make_card, make_empty_state, make_floating_sheet,
    make_heading, make_kv_row, run_cmd_status, which_exists, wrap_scroll, write_atomic,
    xdg_config_dir, RefreshSlot,
};

#[derive(Clone, Debug)]
pub struct YedekSchedule {
    pub enabled: bool,
    pub cadence: String,
    pub keep_count: u32,
    pub pre_update: bool,
}

impl Default for YedekSchedule {
    fn default() -> Self {
        Self {
            enabled: true,
            cadence: "günlük".into(),
            keep_count: 7,
            pre_update: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SnapshotItem {
    pub name: String,
    pub path: String,
    pub created: String,
    pub info: String,
}

pub fn snapshot_root() -> PathBuf {
    if let Ok(p) = env::var("BORU_SNAPSHOT_ROOT") {
        let t = p.trim();
        if !t.is_empty() {
            return PathBuf::from(t);
        }
    }
    PathBuf::from("/.snapshots")
}

pub fn schedule_file_path() -> PathBuf {
    xdg_config_dir().join("boru-os").join("yedek-schedule.json")
}

pub fn load_schedule(path: Option<&Path>) -> YedekSchedule {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(schedule_file_path);
    let mut cfg = YedekSchedule::default();
    if let Ok(raw) = fs::read_to_string(&fp) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(b) = v.get("enabled").and_then(Value::as_bool) {
                cfg.enabled = b;
            }
            if let Some(s) = v.get("cadence").and_then(Value::as_str) {
                cfg.cadence = s.to_string();
            }
            if let Some(n) = v.get("keep_count").and_then(Value::as_u64) {
                cfg.keep_count = n.clamp(2, 30) as u32;
            }
            if let Some(b) = v.get("pre_update").and_then(Value::as_bool) {
                cfg.pre_update = b;
            }
        }
    }
    cfg
}

pub fn save_schedule(cfg: &YedekSchedule, path: Option<&Path>) -> Result<(), String> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(schedule_file_path);
    let text = serde_json::to_string_pretty(&json!({
        "enabled": cfg.enabled,
        "cadence": cfg.cadence,
        "keep_count": cfg.keep_count,
        "pre_update": cfg.pre_update,
    }))
    .map_err(|e| e.to_string())?
        + "\n";
    write_atomic(&fp, &text)
}

pub fn list_btrfs_snapshots(snap_root: Option<&Path>) -> (bool, Vec<SnapshotItem>) {
    let root = snap_root.map(Path::to_path_buf).unwrap_or_else(snapshot_root);
    let (rc, fstype, _) = run_cmd_status("findmnt", &["-n", "-o", "FSTYPE", "/"]);
    let is_btrfs = rc == 0 && fstype.trim() == "btrfs";

    let mut snaps = Vec::new();
    let Ok(rd) = fs::read_dir(&root) else {
        return (is_btrfs, snaps);
    };
    let mut entries: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    entries.reverse();

    for entry in entries {
        let name = entry
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("snapshot")
            .to_string();
        let created = fs::metadata(&entry)
            .and_then(|m| m.modified())
            .map(|t| {
                let dt: DateTime<Local> = DateTime::from(t);
                dt.format("%Y-%m-%d %H:%M").to_string()
            })
            .unwrap_or_default();
        let mut info = String::from("Btrfs Subvolume");
        if is_btrfs && which_exists("btrfs") {
            let p_str = entry.display().to_string();
            let (rc_q, out_q, _) = run_cmd_status("btrfs", &["qgroup", "show", &p_str]);
            if rc_q == 0 {
                if let Some(last) = out_q.lines().rev().find(|l| !l.trim().is_empty()) {
                    info = last.trim().to_string();
                }
            }
        }
        snaps.push(SnapshotItem {
            name,
            path: entry.display().to_string(),
            created,
            info,
        });
    }
    (is_btrfs, snaps)
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.yedek")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüYedek",
            "Btrfs Anlık Görüntü & boru-ota Geri Dönüş",
            1000,
            660,
            true,
        );

        let sched = Rc::new(RefCell::new(load_schedule(None)));

        let root = GtkBox::new(Orientation::Vertical, 12);

        let (tcard, tin) = make_card(Some("Btrfs Sistem Anlık Görüntü & Otomatik Zamanlama"), true);
        let top_row = GtkBox::new(Orientation::Horizontal, 8);
        let fs_badge = make_badge("Btrfs Kontrolü", "info");
        let snap_name_e = Entry::new();
        snap_name_e.set_placeholder_text(Some("Snapshot adı (boş = otomatik tarihli)"));
        snap_name_e.set_hexpand(true);
        let btn_take = make_btn("Yeni Snapshot Al (pkexec)", "primary");
        let btn_refresh = make_btn("Yenile", "default");
        top_row.append(&fs_badge);
        top_row.append(&snap_name_e);
        top_row.append(&btn_take);
        top_row.append(&btn_refresh);
        tin.append(&top_row);

        let cur = sched.borrow().clone();
        let srow = GtkBox::new(Orientation::Horizontal, 10);
        srow.append(&Label::new(Some("Otomatik Snapshot:")));
        let sched_sw = Switch::new();
        sched_sw.set_active(cur.enabled);
        srow.append(&sched_sw);

        let cadences = ["saatlik", "günlük", "haftalık"];
        let cad_dd = DropDown::from_strings(&cadences);
        if let Some(pos) = cadences.iter().position(|&c| c == cur.cadence) {
            cad_dd.set_selected(pos as u32);
        }
        srow.append(&cad_dd);

        srow.append(&Label::new(Some("Saklama Sayısı:")));
        let keep_spin = SpinButton::with_range(2.0, 30.0, 1.0);
        keep_spin.set_value(f64::from(cur.keep_count));
        srow.append(&keep_spin);

        let btn_save_sched = make_btn("Zamanlamayı Kaydet", "default");
        srow.append(&btn_save_sched);
        tin.append(&srow);
        root.append(&tcard);

        root.append(&make_heading("Mevcut Btrfs Sistem Snapshot'ları (/.snapshots)"));
        let snaps_box = GtkBox::new(Orientation::Vertical, 8);
        root.append(&wrap_scroll(&snaps_box));

        let refresh: RefreshSlot = Rc::new(RefCell::new(None));
        {
            let sb = snaps_box.clone();
            let fb = fs_badge.clone();
            let sw = shell_win.clone();
            let self_ref = refresh.clone();
            let cb: Rc<dyn Fn()> = Rc::new(move || {
                let (is_btrfs, snaps) = list_btrfs_snapshots(None);
                fb.set_label(if is_btrfs {
                    "Btrfs Kök Aktif (@ / @snapshots)"
                } else {
                    "Live / Non-Btrfs Ortam"
                });
                clear_box(&sb);
                if snaps.is_empty() {
                    sb.append(&make_empty_state(
                        "Snapshot Bulunamadı",
                        "Sistem Btrfs kurulumunda anlık görüntüler burada listelenir; yukarıdan yeni snapshot alabilirsiniz.",
                    ));
                    return;
                }
                for s in snaps {
                    let (card, cin) = make_card(None, true);
                    let row = GtkBox::new(Orientation::Horizontal, 8);
                    row.append(&make_heading(&s.name));
                    if !s.created.is_empty() {
                        row.append(&make_badge(&s.created, "info"));
                    }
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    row.append(&sp);

                    let b_rb = make_btn("Geri Dön (Rollback)", "default");
                    let b_del = make_btn("Sil", "danger");

                    let nm = s.name.clone();
                    let sw1 = sw.clone();
                    b_rb.connect_clicked(move |_| {
                        let (rc, out, err) =
                            run_cmd_status("pkexec", &["/usr/local/bin/boru-ota", "rollback", &nm]);
                        let msg = if !out.trim().is_empty() {
                            out.trim().to_string()
                        } else if !err.trim().is_empty() {
                            err.trim().to_string()
                        } else {
                            format!("Çıkış: {rc}")
                        };
                        sw1.show_toast(&msg, if rc == 0 { "ok" } else { "danger" });
                    });

                    let spath = s.path.clone();
                    let sw2 = sw.clone();
                    let rcb = self_ref.clone();
                    b_del.connect_clicked(move |_| {
                        let (rc, out, err) =
                            run_cmd_status("pkexec", &["btrfs", "subvolume", "delete", &spath]);
                        let msg = if !out.trim().is_empty() {
                            out.trim().to_string()
                        } else if !err.trim().is_empty() {
                            err.trim().to_string()
                        } else {
                            format!("Çıkış: {rc}")
                        };
                        sw2.show_toast(&msg, if rc == 0 { "ok" } else { "danger" });
                        if let Some(f) = rcb.borrow().as_ref() {
                            f();
                        }
                    });

                    row.append(&b_rb);
                    row.append(&b_del);
                    cin.append(&row);
                    cin.append(&make_kv_row("Yol", &s.path, true));
                    cin.append(&make_kv_row("Bilgi", &s.info, true));
                    sb.append(&card);
                }
            });
            *refresh.borrow_mut() = Some(cb);
        }

        {
            let sw = shell_win.clone();
            let rf = refresh.clone();
            btn_take.connect_clicked(move |_| {
                let nm = snap_name_e.text().trim().to_string();
                let mut args = vec!["/usr/local/bin/boru-ota", "snapshot"];
                if !nm.is_empty() {
                    args.push(&nm);
                }
                let (rc, out, err) = run_cmd_status("pkexec", &args);
                let msg = if !out.trim().is_empty() {
                    out.trim().to_string()
                } else if !err.trim().is_empty() {
                    err.trim().to_string()
                } else {
                    format!("Çıkış: {rc}")
                };
                sw.show_toast(&msg, if rc == 0 { "ok" } else { "danger" });
                if let Some(f) = rf.borrow().as_ref() {
                    f();
                }
            });
        }
        {
            let rf = refresh.clone();
            btn_refresh.connect_clicked(move |_| {
                if let Some(f) = rf.borrow().as_ref() {
                    f();
                }
            });
        }
        {
            let sc_r = sched.clone();
            let sw = shell_win.clone();
            btn_save_sched.connect_clicked(move |_| {
                {
                    let mut c = sc_r.borrow_mut();
                    c.enabled = sched_sw.is_active();
                    c.cadence = cadences
                        .get(cad_dd.selected() as usize)
                        .copied()
                        .unwrap_or("günlük")
                        .into();
                    c.keep_count = keep_spin.value() as u32;
                    let _ = save_schedule(&c, None);
                }
                sw.show_toast("Btrfs otomatik snapshot zamanlaması kaydedildi.", "ok");
            });
        }

        if let Some(f) = refresh.borrow().as_ref() {
            f();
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
    let td = env::temp_dir().join(format!("boru-yedek-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&td);
    let snap = td.join("boru-pre-update-1");
    fs::create_dir_all(&snap).map_err(|e| e.to_string())?;
    let (_is_btrfs, snaps) = list_btrfs_snapshots(Some(&td));
    let sp = td.join("sched.json");
    let sc = YedekSchedule {
        keep_count: 5,
        ..YedekSchedule::default()
    };
    save_schedule(&sc, Some(&sp))?;
    let loaded = load_schedule(Some(&sp));
    let _ = fs::remove_dir_all(&td);
    if snaps.len() != 1 || snaps[0].name != "boru-pre-update-1" || loaded.keep_count != 5 {
        return Err("BörüYedek snapshot/zamanlama doğrulaması başarısız.".into());
    }
    println!("[boru-yedek] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-yedek — BörüYedek: Btrfs Anlık Görüntü & boru-ota Yedekleme Yöneticisi\n\
         \n\
         Kullanım:\n\
           boru-yedek             GTK4 yedekleme ve snapshot aracını açar\n\
           boru-yedek --check     Snapshot listeleme ve zamanlama duman testi\n\
           boru-yedek --help      Bu yardım metnini gösterir"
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
                    eprintln!("[boru-yedek] HATA: {e}");
                    ExitCode::FAILURE
                }
            },
            other => {
                eprintln!("[boru-yedek] Bilinmeyen argüman: {other}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui()
}
