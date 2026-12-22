//! In-sheet Space Quick Preview drawer for images, text, archives, media metadata & directories.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use boru_ui_rs::helpers::{format_bytes, run_cmd_capture};
use gtk4::prelude::*;
use gtk4::{
    Align, Box as GtkBox, Button, ContentFit, Label, Orientation, Picture, ScrolledWindow, TextView,
};
use serde_json::Value;

use crate::fs_ops::{detect_preview_kind, list_directory_entries, open_file_smart, read_archive_preview_lines, PreviewKind, SortField, SortOrder};

pub fn render_quick_preview(
    panel: &GtkBox,
    target: Option<&Path>,
    show_hidden: bool,
    on_close: Rc<dyn Fn()>,
    on_navigate: Rc<dyn Fn(PathBuf)>,
    on_send_drop: Rc<dyn Fn(Vec<PathBuf>)>,
) {
    while let Some(c) = panel.first_child() {
        panel.remove(&c);
    }

    let hdr = GtkBox::new(Orientation::Horizontal, 8);
    let sec = Label::new(Some("HIZLI ÖNİZLEME (SPACE)"));
    sec.add_css_class("boru-section-label");
    sec.set_xalign(0.0);
    sec.set_hexpand(true);
    let close_btn = Button::with_label("×");
    close_btn.add_css_class("boru-btn-flat");
    let cb_close = on_close.clone();
    close_btn.connect_clicked(move |_| cb_close());
    hdr.append(&sec);
    hdr.append(&close_btn);
    panel.append(&hdr);

    let Some(path) = target else {
        let empty = Label::new(Some("Önizlemek için bir dosya veya klasör seçip Space tuşuna basın."));
        empty.add_css_class("boru-muted");
        empty.set_wrap(true);
        empty.set_xalign(0.0);
        panel.append(&empty);
        return;
    };

    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Öğe");
    let title = Label::new(Some(name));
    title.add_css_class("boru-heading");
    title.set_xalign(0.0);
    title.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    panel.append(&title);

    let kind = detect_preview_kind(path);
    let badge = Label::new(Some(kind.label()));
    badge.add_css_class("boru-badge");
    badge.add_css_class("boru-badge-info");
    badge.set_halign(Align::Start);
    panel.append(&badge);

    match kind {
        PreviewKind::Image => {
            let pic = Picture::for_filename(path);
            pic.set_can_shrink(true);
            pic.set_vexpand(true);
            pic.set_content_fit(ContentFit::Contain);
            panel.append(&pic);
            if let Ok(m) = fs::metadata(path) {
                panel.append(&kv_row("Boyut", &format_bytes(m.len())));
            }
        }
        PreviewKind::Text => {
            let mut text = String::new();
            match File::open(path) {
                Ok(mut f) => {
                    let mut buf = vec![0u8; 65536];
                    if let Ok(n) = f.read(&mut buf) {
                        text = String::from_utf8_lossy(&buf[..n]).to_string();
                    }
                }
                Err(e) => text = format!("Okunamadı: {e}"),
            }
            let tv = TextView::new();
            tv.set_editable(false);
            tv.set_monospace(true);
            tv.add_css_class("boru-mono");
            tv.buffer().set_text(&text);
            let sc = ScrolledWindow::new();
            sc.set_vexpand(true);
            sc.set_child(Some(&tv));
            panel.append(&sc);
        }
        PreviewKind::Archive => {
            let lines = read_archive_preview_lines(path, 90);
            let tv = TextView::new();
            tv.set_editable(false);
            tv.set_monospace(true);
            tv.add_css_class("boru-mono");
            tv.buffer().set_text(&lines.join("\n"));
            let sc = ScrolledWindow::new();
            sc.set_vexpand(true);
            sc.set_child(Some(&tv));
            panel.append(&sc);
        }
        PreviewKind::Video | PreviewKind::Audio => {
            let pstr = path.display().to_string();
            if let Ok(raw) = run_cmd_capture(
                "ffprobe",
                &[
                    "-v",
                    "quiet",
                    "-print_format",
                    "json",
                    "-show_format",
                    "-show_streams",
                    &pstr,
                ],
            ) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    if let Some(dur) = val
                        .pointer("/format/duration")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<f64>().ok())
                    {
                        panel.append(&kv_row("Süre", &format!("{dur:.1} sn")));
                    }
                    if let Some(sz) = val
                        .pointer("/format/size")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        panel.append(&kv_row("Boyut", &format_bytes(sz)));
                    }
                    if let Some(streams) = val.get("streams").and_then(|v| v.as_array()) {
                        for st in streams {
                            if st.get("codec_type").and_then(|v| v.as_str()) == Some("video") {
                                let w = st.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                                let h = st.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
                                let c = st.get("codec_name").and_then(|v| v.as_str()).unwrap_or("");
                                if w > 0 && h > 0 {
                                    panel.append(&kv_row("Çözünürlük", &format!("{w}×{h}")));
                                }
                                if !c.is_empty() {
                                    panel.append(&kv_row("Codec", c));
                                }
                                break;
                            }
                        }
                    }
                }
            }
            let open_btn = Button::with_label("KurtGözü'nde Aç");
            open_btn.add_css_class("boru-btn-primary");
            let pb = path.to_path_buf();
            open_btn.connect_clicked(move |_| open_file_smart(&pb));
            panel.append(&open_btn);
        }
        PreviewKind::Directory => {
            match list_directory_entries(path, show_hidden, SortField::Name, SortOrder::Asc) {
                Ok(items) => {
                    panel.append(&kv_row("Öğe Sayısı", &items.len().to_string()));
                    let enter_btn = Button::with_label("Klasöre Gir");
                    enter_btn.add_css_class("boru-btn-primary");
                    let pb = path.to_path_buf();
                    let nav = on_navigate.clone();
                    enter_btn.connect_clicked(move |_| nav(pb.clone()));
                    panel.append(&enter_btn);
                }
                Err(e) => {
                    let el = Label::new(Some(&format!("Okunamadı: {e}")));
                    el.add_css_class("boru-danger-text");
                    el.set_wrap(true);
                    el.set_xalign(0.0);
                    panel.append(&el);
                }
            }
        }
        PreviewKind::Binary => {
            if let Ok(m) = fs::metadata(path) {
                panel.append(&kv_row("Boyut", &format_bytes(m.len())));
            }
            let note = Label::new(Some("İkili dosya (metin önizlemesi yok)."));
            note.add_css_class("boru-muted");
            note.set_xalign(0.0);
            panel.append(&note);
        }
    }

    let path_row = kv_row("Konum", &path.display().to_string());
    panel.append(&path_row);

    let sp = GtkBox::new(Orientation::Vertical, 0);
    sp.set_vexpand(true);
    panel.append(&sp);

    let act = GtkBox::new(Orientation::Horizontal, 8);
    let btn_open = Button::with_label("Aç");
    btn_open.add_css_class("boru-btn");
    let po = path.to_path_buf();
    btn_open.connect_clicked(move |_| open_file_smart(&po));

    let btn_drop = Button::with_label("BörüDrop");
    btn_drop.add_css_class("boru-btn-primary");
    let pd = path.to_path_buf();
    let sd = on_send_drop.clone();
    btn_drop.connect_clicked(move |_| sd(vec![pd.clone()]));
    act.append(&btn_open);
    act.append(&btn_drop);
    panel.append(&act);
}

fn kv_row(key: &str, val: &str) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 8);
    let k = Label::new(Some(key));
    k.add_css_class("boru-caption");
    k.set_xalign(0.0);
    let v = Label::new(Some(val));
    v.add_css_class("boru-mono");
    v.add_css_class("boru-caption");
    v.set_xalign(1.0);
    v.set_hexpand(true);
    v.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    row.append(&k);
    row.append(&v);
    row
}
