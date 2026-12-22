//! boru-pad - BörüPad: Otomatik Kayıtlı, Türkçe Duyarsız Aramalı & Canlı Markdown Editörü
//! (Native Rust + GTK4, Börü OS v2.0 design system).

mod markdown;
mod search;
mod session;
mod syntax;
mod ui;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use boru_ui_rs::{build_gtk4_css, ThemeController};
use gtk4::gio;
use gtk4::prelude::*;
use gtk4::Application;

use crate::markdown::{export_markdown_to_html, parse_markdown, toggle_task_on_line, MdBlock};
use crate::search::{contains_tr_query, find_all_matches, replace_all, SearchOptions};
use crate::session::{Document, PadSessionStore, SavePrefs};
use crate::syntax::{detect_language, tokenize, Language};

fn print_help() {
    println!(
        "boru-pad - Börü OS Pad (Rust + GTK4 Not, Kod & Markdown Editörü v2.0)\n\n\
         Kullanım:\n  boru-pad [dosya...]\n\n\
         Seçenekler:\n  \
           --check      GTK4 başlatmadan çevrimdışı duman testi çalıştır\n  \
           --help, -h   Bu yardım metnini göster"
    );
}

fn run_self_check() -> Result<(), String> {
    // 1. Session store: save, load, pinned, orphan cleanup & legacy compatibility
    let base = env::temp_dir().join(format!("boru-pad-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let mut store = PadSessionStore::new(Some(base.clone()));
    let mut d1 = Document::new_draft("Not 1".into(), "# Merhaba\n**kalin** ve `kod`".into());
    d1.dirty = true;
    d1.pinned = true;
    let prefs = SavePrefs {
        font_size: 14.0,
        word_wrap: true,
        show_line_numbers: true,
    };
    store.save_session(&[d1.clone()], 0, &[], &prefs)?;
    // Drop an orphan draft and ensure next save removes it
    fs::write(store.drafts_dir.join("orphan.txt"), "eski").map_err(|e| e.to_string())?;
    store.save_session(&[d1], 0, &[], &prefs)?;
    if store.drafts_dir.join("orphan.txt").exists() {
        return Err("Yetim taslak dosyası temizlenemedi".into());
    }
    let mut store2 = PadSessionStore::new(Some(base.clone()));
    let loaded = store2.load_session();
    if loaded.docs.len() != 1 || !loaded.docs[0].dirty || !loaded.docs[0].pinned {
        return Err("Oturum geri yükleme hatalı".into());
    }
    if (loaded.font_size - 14.0).abs() > 0.01 {
        return Err("Tercih font boyutu kaydedilmedi".into());
    }

    // Legacy v1.0 JSON compatibility
    let legacy_json = r#"{
        "schema_version": "1.0",
        "active_index": 0,
        "documents": [{"id": "leg1", "title": "Eski", "file_path": null, "dirty": false}]
    }"#;
    fs::write(&store.session_file, legacy_json).map_err(|e| e.to_string())?;
    fs::write(store.drafts_dir.join("leg1.txt"), "eski içerik").map_err(|e| e.to_string())?;
    let mut store3 = PadSessionStore::new(Some(base.clone()));
    let leg = store3.load_session();
    if leg.docs.len() != 1 || leg.docs[0].content != "eski içerik" {
        return Err("v1.0 eski oturum uyumluluğu başarısız".into());
    }
    let _ = fs::remove_dir_all(&base);

    // 2. Turkish-character-insensitive search & replace
    let hay = "İstanbul'da ÖĞRENCİ olmak, Çiçek ve Şişe ile Gök altında yaşamak güzel.";
    let tr_opts = SearchOptions::default();
    for (q, expected) in [
        ("istanbul", "İstanbul"),
        ("ogrenci", "ÖĞRENCİ"),
        ("cicek", "Çiçek"),
        ("sise", "Şişe"),
        ("gok", "Gök"),
    ] {
        let m = find_all_matches(hay, q, tr_opts)?;
        if m.len() != 1 || &hay[m[0].byte_start..m[0].byte_end] != expected {
            return Err(format!("TR arama hatalı ({q} -> {expected}): {m:?}"));
        }
    }
    // Combining dot above `i\u{0307}`
    let comb = "I\u{0307}stanbul";
    let cm = find_all_matches(comb, "istanbul", tr_opts)?;
    if cm.len() != 1 || &comb[cm[0].byte_start..cm[0].byte_end] != "I\u{0307}stanbul" {
        return Err(format!("Birleşik nokta TR eşleştirme hatalı: {cm:?}"));
    }
    // Case-sensitive TR mode
    let cs_tr = SearchOptions {
        tr_insensitive: true,
        case_sensitive: true,
        use_regex: false,
    };
    if find_all_matches("Çiçek çiçek", "Cicek", cs_tr)?.len() != 1 {
        return Err("Büyük/küçük duyarlı TR arama hatalı".into());
    }
    // Regex + replace_all
    let rx_opts = SearchOptions {
        tr_insensitive: true,
        case_sensitive: false,
        use_regex: true,
    };
    let rx_m = find_all_matches("İstanbul 2026 ve istanbul 2027", r"istanbul\s+\d{4}", rx_opts)?;
    if rx_m.len() != 2 {
        return Err(format!("TR regex arama hatalı: {rx_m:?}"));
    }
    let (replaced, rc) = replace_all("Şişe ve sise", "sise", "bardak", tr_opts)?;
    if rc != 2 || replaced != "bardak ve bardak" {
        return Err(format!("TR replace_all hatalı: {replaced} ({rc})"));
    }
    if !contains_tr_query("Türkçe Notlar", "turkce") {
        return Err("contains_tr_query başarısız".into());
    }

    // 3. Syntax highlighter across languages
    if detect_language(None, "Not 1", "") != Language::Markdown {
        return Err("Taslak dili Markdown olmalı".into());
    }
    if tokenize("fn main() { let x = 42; // hi\n}", Language::Rust).is_empty() {
        return Err("Rust sözdizimi renklendirme boş döndü".into());
    }
    if tokenize("def f():\n    return \"ok\"\n", Language::Python).is_empty() {
        return Err("Python sözdizimi renklendirme boş döndü".into());
    }
    if tokenize("{\"a\": true, \"n\": 12}", Language::Json).is_empty() {
        return Err("JSON sözdizimi renklendirme boş döndü".into());
    }

    // 4. Full Markdown AST, task toggle & standalone HTML export
    let md = "# Başlık\n\n- [ ] Görev 1\n- [x] Görev 2\n1. Sıralı\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n~~eski~~ [Börü](https://example.com)\n```rs\nfn hi() {}\n```\n";
    let blocks = parse_markdown(md);
    if !blocks.iter().any(|b| matches!(b, MdBlock::Heading { level: 1, .. }))
        || !blocks.iter().any(|b| matches!(b, MdBlock::Table { .. }))
        || !blocks.iter().any(|b| matches!(b, MdBlock::ListItem { task: Some(false), .. }))
        || !blocks.iter().any(|b| matches!(b, MdBlock::ListItem { ordered: true, number: 1, .. }))
        || !blocks.iter().any(|b| matches!(b, MdBlock::CodeBlock { .. }))
    {
        return Err(format!("Markdown AST blokları eksik: {blocks:?}"));
    }
    let toggled = toggle_task_on_line(md, 2, true).ok_or("Görev değiştirme başarısız")?;
    if !toggled.contains("- [x] Görev 1") {
        return Err("Görev satırı [x] olarak güncellenmedi".into());
    }
    let html_out = export_markdown_to_html("Test", md, false);
    if !html_out.contains("<table>") || !html_out.contains("IBM Plex Sans") || !html_out.contains("<del>eski</del>") {
        return Err("HTML dışa aktarım içeriği eksik".into());
    }

    // 5. Verify Börü OS v2.0 CSS tokens
    for mode in ["light", "dark"] {
        let css = build_gtk4_css(mode);
        for tok in [
            "border: none;",
            "border-radius: 20px;",
            "min-height: 12px;",
            "9999px 0px 0px 9999px",
            ".boru-pad-editor-wrap",
            ".boru-pad-findbar",
        ] {
            if !css.contains(tok) {
                return Err(format!("CSS v2.0 token eksik ({mode}): {tok}"));
            }
        }
    }

    println!("[boru-pad] self-check OK");
    Ok(())
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let mut initial_files = Vec::new();
    for arg in &raw_args {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                return match run_self_check() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-pad] self-check FAILED: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            other if !other.starts_with('-') => initial_files.push(PathBuf::from(other)),
            _ => {}
        }
    }

    let app = Application::builder()
        .application_id("org.boruos.pad")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    app.connect_startup(|_| {
        let _theme = ThemeController::install();
        std::mem::forget(_theme);
    });
    app.connect_activate(move |a| {
        ui::build_and_present(a, initial_files.clone());
    });

    let exit = app.run_with_args::<&str>(&[]);
    if exit == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_check_passes() {
        run_self_check().expect("boru-pad self-check must succeed");
    }

    #[test]
    fn turkish_dotted_dotless_toggle() {
        // When TR mode is OFF, 'I' / 'ı' must NOT match 'İ' / 'i'.
        let strict = SearchOptions {
            tr_insensitive: false,
            case_sensitive: false,
            use_regex: false,
        };
        let hay = "Işık ile İstanbul";
        assert_eq!(find_all_matches(hay, "isik", strict).unwrap().len(), 0);
        assert_eq!(find_all_matches(hay, "ışık", strict).unwrap().len(), 1);
        assert_eq!(find_all_matches(hay, "istanbul", strict).unwrap().len(), 1);
    }
}
