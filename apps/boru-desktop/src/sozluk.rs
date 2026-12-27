//! boru-sozluk — BörüSözlük: Compact 20px Floating Sheet Offline/Online EN ↔ TR Dictionary (`--popup`).

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use boru_ui_rs::{copy_text_to_clipboard, BoruWindowShell, ThemeController};
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Application, Box as GtkBox, Entry, EventControllerKey, Label, Orientation};
use serde_json::Value;

use crate::ui_common::{
    clear_box, make_badge, make_btn, make_card, make_floating_sheet, make_kv_row, run_cmd_status,
    which_exists, wrap_scroll,
};

const SYSTEM_DICT_PATH: &str = "/usr/share/boru-os/sozluk/core-dict.json";

pub fn resolve_dict_path() -> PathBuf {
    if let Ok(p) = env::var("BORU_SOZLUK_DICT") {
        let t = p.trim();
        if !t.is_empty() && Path::new(t).is_file() {
            return PathBuf::from(t);
        }
    }
    let sys = PathBuf::from(SYSTEM_DICT_PATH);
    if sys.is_file() {
        return sys;
    }
    // Repo-relative candidates (from exe, manifest dir, or cwd)
    let rel_tail = Path::new("iso-profile/airootfs/usr/share/boru-os/sozluk/core-dict.json");
    if let Ok(cwd) = env::current_dir() {
        let mut cur = cwd.as_path();
        for _ in 0..5 {
            let cand = cur.join(rel_tail);
            if cand.is_file() {
                return cand;
            }
            let Some(p) = cur.parent() else { break };
            cur = p;
        }
    }
    let manifest_cand = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel_tail);
    if manifest_cand.is_file() {
        return manifest_cand;
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("../share/boru-os/sozluk/core-dict.json");
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    sys
}

pub fn load_core_dict(path: Option<&Path>) -> BTreeMap<String, String> {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(resolve_dict_path);
    let mut map = BTreeMap::new();
    let Ok(raw) = fs::read_to_string(&fp) else {
        return map;
    };
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&raw) else {
        return map;
    };
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            map.insert(k.to_lowercase(), s.to_string());
        }
    }
    map
}

pub fn lookup_offline(query: &str, dict: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(String, String)> = Vec::new();
    if let Some(v) = dict.get(&q) {
        hits.push((q.clone(), v.clone()));
    }

    // Token-by-token matches for multi-word queries
    for raw_tok in q.replace(['-', '_'], " ").split_whitespace() {
        let clean = raw_tok.trim_matches(|c: char| ".,;:!?()[]{}\"'".contains(c));
        if let Some(v) = dict.get(clean) {
            if !hits.iter().any(|(k, _)| k == clean) {
                hits.push((clean.to_string(), v.clone()));
            }
        }
    }

    // Partial & reverse TR -> EN matches
    if hits.len() < 6 && q.chars().count() >= 2 {
        for (k, v) in dict {
            if (k.contains(&q) || v.to_lowercase().contains(&q))
                && !hits.iter().any(|(hk, _)| hk == k)
            {
                hits.push((k.clone(), v.clone()));
                if hits.len() >= 10 {
                    break;
                }
            }
        }
    }
    hits
}

fn capture_primary_selection() -> String {
    if !which_exists("wl-paste") {
        return String::new();
    }
    let (rc, out, _) = run_cmd_status("wl-paste", &["--primary", "--no-newline"]);
    if rc == 0 && !out.trim().is_empty() {
        return out.trim().chars().take(300).collect();
    }
    let (rc2, out2, _) = run_cmd_status("wl-paste", &["--no-newline"]);
    if rc2 == 0 && !out2.trim().is_empty() {
        return out2.trim().chars().take(300).collect();
    }
    String::new()
}

fn launch_gui(initial_text: String, popup: bool) -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.sozluk")
        .build();
    app.connect_activate(move |a| {
        let _theme = ThemeController::install();
        let (w, h) = if popup { (480, 340) } else { (640, 460) };
        let shell_win = BoruWindowShell::new(a, "BörüSözlük", "EN ↔ TR • Hızlı Kapsül", w, h, true);

        let core_dict = Rc::new(load_core_dict(None));

        let root = GtkBox::new(Orientation::Vertical, 10);
        let bar = GtkBox::new(Orientation::Horizontal, 6);
        let entry = Entry::new();
        entry.set_placeholder_text(Some("Kelime veya ifade yazın (EN ↔ TR)..."));
        entry.set_hexpand(true);
        let btn_tr = make_btn("Ara", "primary");
        let btn_copy = make_btn("Kopyala", "default");
        bar.append(&entry);
        bar.append(&btn_tr);
        bar.append(&btn_copy);
        root.append(&bar);

        let (top_card, top_in) = make_card(Some("En İyi Eşleşme"), true);
        let best_lbl = Label::new(Some("Kelime yazın veya metin seçip --popup ile çağırın."));
        best_lbl.set_xalign(0.0);
        best_lbl.set_wrap(true);
        best_lbl.set_selectable(true);
        best_lbl.add_css_class("boru-heading");
        top_in.append(&best_lbl);
        root.append(&top_card);

        let (dcard, din) = make_card(
            Some(&format!("Yerel Çekirdek Sözlük ({} kayıt)", core_dict.len())),
            true,
        );
        dcard.set_vexpand(true);
        let dict_inner = GtkBox::new(Orientation::Vertical, 6);
        din.append(&wrap_scroll(&dict_inner));
        root.append(&dcard);

        let do_lookup = {
            let entry = entry.clone();
            let dict = core_dict.clone();
            let best_lbl = best_lbl.clone();
            let dict_inner = dict_inner.clone();
            Rc::new(move || {
                clear_box(&dict_inner);
                let q = entry.text().trim().to_string();
                if q.is_empty() {
                    best_lbl.set_label("Metin seçip Super+T ile çağırın veya kelime yazın.");
                    return;
                }
                let hits = lookup_offline(&q, &dict);
                if hits.is_empty() {
                    best_lbl.set_label("Yerel sözlükte eşleşme bulunamadı.");
                    dict_inner.append(&make_badge("Doğrudan eşleşme yok", "neutral"));
                } else {
                    best_lbl.set_label(&format!("{} → {}", hits[0].0, hits[0].1));
                    for (k, v) in hits {
                        dict_inner.append(&make_kv_row(&k, &v, false));
                    }
                }
            })
        };

        {
            let dl = do_lookup.clone();
            entry.connect_activate(move |_| dl());
            let dl2 = do_lookup.clone();
            entry.connect_changed(move |_| dl2());
            let dl3 = do_lookup.clone();
            btn_tr.connect_clicked(move |_| dl3());
        }
        {
            let bl = best_lbl.clone();
            let sw = shell_win.clone();
            btn_copy.connect_clicked(move |_| {
                let txt = bl.text().to_string();
                if !txt.trim().is_empty() {
                    let _ = copy_text_to_clipboard(&txt);
                    sw.show_toast("Çeviri panoya kopyalandı.", "ok");
                }
            });
        }

        // Escape closes popup cleanly
        let key_ctrl = EventControllerKey::new();
        let sw_esc = shell_win.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                sw_esc.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        shell_win.window.add_controller(key_ctrl);

        let seed = if !initial_text.is_empty() {
            initial_text.clone()
        } else if popup {
            capture_primary_selection()
        } else {
            String::new()
        };
        if !seed.is_empty() {
            entry.set_text(&seed);
            do_lookup();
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
    let dict = load_core_dict(None);
    if dict.len() < 200 {
        return Err(format!(
            "core-dict.json yüklenemedi veya yetersiz ({} kayıt, yol: {}).",
            dict.len(),
            resolve_dict_path().display()
        ));
    }
    let hits = lookup_offline("kernel", &dict);
    if hits.is_empty() || !hits[0].1.contains("çekirdek") {
        return Err("EN->TR 'kernel' araması başarısız.".into());
    }
    let rev = lookup_offline("çekirdek", &dict);
    if rev.is_empty() {
        return Err("TR->EN 'çekirdek' ters araması başarısız.".into());
    }
    println!("[boru-sozluk] self-check OK ({} kayıt)", dict.len());
    Ok(())
}

fn print_help() {
    println!(
        "boru-sozluk — BörüSözlük: EN ↔ TR Hızlı Çevrimdışı Sözlük & Kapsül\n\
         \n\
         Kullanım:\n\
           boru-sozluk [kelime...]    Sözlük penceresini açar\n\
           boru-sozluk --popup        Seçili metni yakalayıp kompakt kapsül açar\n\
           boru-sozluk --check        core-dict.json okuma ve arama duman testi\n\
           boru-sozluk --help         Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut popup = false;
    let mut words = Vec::new();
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
                        eprintln!("[boru-sozluk] HATA: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--popup" => popup = true,
            other => words.push(other.to_string()),
        }
    }
    launch_gui(words.join(" ").trim().to_string(), popup)
}
