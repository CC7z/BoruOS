//! `boru-kopru` — BörüKöprü v2.0 GTK4 Control Center (boru-ui-rs + Cairo QR + TLS Fingerprint).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::env;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use boru_ui_rs::{copy_text_to_clipboard, spawn_detached, BoruWindowShell, ThemeController};
use gtk4::cairo;
use gtk4::gio;
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, Button, DrawingArea, FileDialog, Label, Orientation,
    PolicyType, ScrolledWindow, Stack, StackTransitionType, Switch,
};
use qrcode::{Color as QrColor, QrCode};
use serde_json::json;

use crate::common::{
    append_archive_record, build_apk_url, build_pairing_uri, data_dir, detect_lan_ip,
    forward_to_overlay, get_or_create_pin, is_auto_clipboard_enabled, load_archive,
    make_overlay_cmd, set_auto_clipboard_enabled, which_program, APK_SYSTEM_PATH,
    DEFAULT_HTTP_PORT, DEFAULT_UDP_PORT,
};
use crate::daemon;
use crate::tls::{format_fingerprint_grouped, TlsIdentity};

/// Pre-encoded QR matrix suitable for crisp Cairo vector rendering on a `DrawingArea`.
#[derive(Clone, Debug)]
pub struct QrMatrix {
    pub width: usize,
    pub dark: Vec<bool>,
}

impl QrMatrix {
    pub fn encode(data: &str) -> Result<Self, String> {
        let code = QrCode::new(data.as_bytes())
            .map_err(|e| format!("QR kodu üretilemedi: {e}"))?;
        let width = code.width();
        let dark = code
            .into_colors()
            .into_iter()
            .map(|c| c == QrColor::Dark)
            .collect();
        Ok(Self { width, dark })
    }
}

fn draw_qr_cairo(cr: &cairo::Context, width: i32, height: i32, matrix: Option<&QrMatrix>) {
    let w = width.max(1) as f64;
    let h = height.max(1) as f64;

    // Kum Beji light matte surface background for reliable camera scanning on both themes
    cr.set_source_rgb(0xFA as f64 / 255.0, 0xF4 as f64 / 255.0, 0xEC as f64 / 255.0);
    let _ = cr.paint();

    let Some(qr) = matrix else {
        return;
    };
    if qr.width == 0 {
        return;
    }

    let quiet = 2usize;
    let total_modules = qr.width + quiet * 2;
    let side = w.min(h);
    let cell = (side / total_modules as f64).floor().max(1.0);
    let rendered_size = cell * total_modules as f64;
    let ox = ((w - rendered_size) / 2.0).floor();
    let oy = ((h - rendered_size) / 2.0).floor();

    // RAL 7016 matte ink modules
    cr.set_source_rgb(0x2B as f64 / 255.0, 0x30 as f64 / 255.0, 0x33 as f64 / 255.0);
    for row in 0..qr.width {
        for col in 0..qr.width {
            if qr.dark[row * qr.width + col] {
                let x = ox + (col + quiet) as f64 * cell;
                let y = oy + (row + quiet) as f64 * cell;
                cr.rectangle(x, y, cell, cell);
            }
        }
    }
    let _ = cr.fill();
}

fn clear_box(b: &GtkBox) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

fn make_heading(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-heading");
    l.set_xalign(0.0);
    l
}

fn make_section(text: &str) -> Label {
    let l = Label::new(Some(&text.to_uppercase()));
    l.add_css_class("boru-section-label");
    l.set_xalign(0.0);
    l
}

fn make_muted(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-muted");
    l.add_css_class("boru-caption");
    l.set_xalign(0.0);
    l.set_wrap(true);
    l
}

fn make_badge(text: &str, kind: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-badge");
    match kind {
        "ok" => l.add_css_class("boru-badge-ok"),
        "warn" => l.add_css_class("boru-badge-warn"),
        "danger" => l.add_css_class("boru-badge-danger"),
        "info" => l.add_css_class("boru-badge-info"),
        _ => {}
    }
    l.set_valign(Align::Center);
    l
}

fn make_btn(label: &str, style: &str) -> Button {
    let b = Button::with_label(label);
    b.add_css_class("boru-btn");
    match style {
        "primary" => b.add_css_class("boru-btn-primary"),
        "ok" => b.add_css_class("boru-btn-ok"),
        "danger" => b.add_css_class("boru-btn-danger"),
        "flat" => b.add_css_class("boru-btn-flat"),
        _ => {}
    }
    b.set_valign(Align::Center);
    b
}

fn make_card(title: &str) -> (GtkBox, GtkBox) {
    let outer = GtkBox::new(Orientation::Vertical, 10);
    outer.add_css_class("boru-card");
    if !title.is_empty() {
        let h = make_heading(title);
        outer.append(&h);
    }
    let inner = GtkBox::new(Orientation::Vertical, 8);
    outer.append(&inner);
    (outer, inner)
}

fn make_kv_row(key: &str, val: &str, selectable: bool) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 10);
    let k = Label::new(Some(key));
    k.add_css_class("boru-muted");
    k.set_xalign(0.0);
    k.set_hexpand(true);
    k.set_ellipsize(pango::EllipsizeMode::End);

    let v = Label::new(Some(val));
    v.add_css_class("boru-mono");
    v.set_xalign(1.0);
    v.set_selectable(selectable);
    v.set_ellipsize(pango::EllipsizeMode::Middle);

    row.append(&k);
    row.append(&v);
    row
}

fn wrap_scroll(widget: &GtkBox) -> ScrolledWindow {
    widget.set_margin_start(20);
    widget.set_margin_end(20);
    widget.set_margin_top(18);
    widget.set_margin_bottom(22);
    let sc = ScrolledWindow::new();
    sc.set_policy(PolicyType::Never, PolicyType::Automatic);
    sc.set_hexpand(true);
    sc.set_vexpand(true);
    sc.set_child(Some(widget));
    sc
}

fn spawn_applet(applet: &str, extra_args: &[String]) -> Result<(), String> {
    if which_program(applet).is_some() {
        spawn_detached(applet, extra_args, None)
    } else if let Ok(exe) = env::current_exe() {
        let mut args = vec![applet.to_string()];
        args.extend(extra_args.iter().cloned());
        spawn_detached(&exe.display().to_string(), &args, None)
    } else {
        spawn_detached(applet, extra_args, None)
    }
}

fn pkill_process(pattern: &str) {
    let _ = Command::new("pkill")
        .args(["-f", pattern])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[derive(Clone)]
struct UiCtx {
    shell: BoruWindowShell,
    _theme: ThemeController,
    http_port: u16,
    udp_port: u16,
    pair_info_box: GtkBox,
    qr_pair_area: DrawingArea,
    qr_apk_area: DrawingArea,
    qr_pair_matrix: Rc<RefCell<Option<QrMatrix>>>,
    qr_apk_matrix: Rc<RefCell<Option<QrMatrix>>>,
    pair_uri_val: Rc<RefCell<String>>,
    apk_url_val: Rc<RefCell<String>>,
    tls_fp_val: Rc<RefCell<String>>,
    pair_uri_label: Label,
    apk_url_label: Label,
    arch_box: GtkBox,
    auto_clip_badge: Label,
    click_through: Rc<Cell<bool>>,
    scroll_sync: Rc<Cell<bool>>,
}

impl UiCtx {
    fn update_auto_clip_badge(&self, enabled: bool) {
        self.auto_clip_badge.remove_css_class("boru-badge-ok");
        self.auto_clip_badge.remove_css_class("boru-badge-warn");
        if enabled {
            self.auto_clip_badge.set_label("AÇIK • GERÇEK ZAMANLI");
            self.auto_clip_badge.add_css_class("boru-badge-ok");
        } else {
            self.auto_clip_badge.set_label("KAPALI");
            self.auto_clip_badge.add_css_class("boru-badge-warn");
        }
    }

    fn refresh_pair(&self) {
        clear_box(&self.pair_info_box);
        let ip = detect_lan_ip();
        let pin = get_or_create_pin(None);
        let tls_fp = match TlsIdentity::load_or_create(&data_dir()) {
            Ok(id) => id.fingerprint,
            Err(e) => {
                self.shell
                    .show_toast(&format!("TLS sertifika hatası: {e}"), "danger");
                String::new()
            }
        };
        let pair_uri = build_pairing_uri(&ip, self.http_port, self.udp_port, &pin, &tls_fp);
        let apk_url = build_apk_url(&ip, self.http_port);
        let apk_ok = Path::new(APK_SYSTEM_PATH).is_file();
        let fp_grouped = if tls_fp.is_empty() {
            "Üretilemedi".to_string()
        } else {
            format_fingerprint_grouped(&tls_fp)
        };

        self.pair_info_box.append(&make_kv_row(
            "Yerel Ağ IP / Port",
            &format!("{ip}:{} (HTTPS/WSS, UDP {})", self.http_port, self.udp_port),
            true,
        ));
        self.pair_info_box
            .append(&make_kv_row("Eşleştirme PIN", &pin, true));
        self.pair_info_box.append(&make_kv_row(
            "TLS Sertifika Parmak İzi (SHA-256)",
            &fp_grouped,
            true,
        ));
        self.pair_info_box.append(&make_kv_row(
            "mDNS Servis",
            "_borukopru._tcp.local (TLS)",
            false,
        ));
        let apk_status = if apk_ok {
            format!("Hazır ({APK_SYSTEM_PATH})")
        } else {
            "ISO derlemesinde gömülecek".to_string()
        };
        self.pair_info_box
            .append(&make_kv_row("Gömülü Android APK", &apk_status, false));

        *self.pair_uri_val.borrow_mut() = pair_uri.clone();
        *self.apk_url_val.borrow_mut() = apk_url.clone();
        *self.tls_fp_val.borrow_mut() = tls_fp;

        *self.qr_pair_matrix.borrow_mut() = QrMatrix::encode(&pair_uri).ok();
        *self.qr_apk_matrix.borrow_mut() = QrMatrix::encode(&apk_url).ok();
        self.pair_uri_label.set_label(&pair_uri);
        self.apk_url_label.set_label(&apk_url);
        self.qr_pair_area.queue_draw();
        self.qr_apk_area.queue_draw();
    }

    fn refresh_archive(&self) {
        clear_box(&self.arch_box);
        let items = load_archive(None);
        if items.is_empty() {
            let empty = GtkBox::new(Orientation::Vertical, 6);
            empty.add_css_class("boru-empty-state");
            empty.append(&make_heading("Aktarım Arşivi Boş"));
            empty.append(&make_muted(
                "Telefondan veya PC'den gönderilen dosyalar ve panolar burada listelenir.",
            ));
            self.arch_box.append(&empty);
            return;
        }
        for it in items.into_iter().take(50) {
            let card = GtkBox::new(Orientation::Vertical, 4);
            card.add_css_class("boru-card-tight");
            let row = GtkBox::new(Orientation::Horizontal, 8);
            row.append(&make_badge(&it.direction, "info"));
            let name_lbl = make_heading(&it.name);
            name_lbl.set_ellipsize(pango::EllipsizeMode::End);
            row.append(&name_lbl);
            row.append(&make_badge(&it.size_human, "neutral"));

            let sp = GtkBox::new(Orientation::Horizontal, 0);
            sp.set_hexpand(true);
            row.append(&sp);

            if !it.path.is_empty() && Path::new(&it.path).is_file() {
                if let Some(parent) = Path::new(&it.path).parent() {
                    let parent_str = parent.display().to_string();
                    let open_btn = make_btn("Klasörlerde Aç", "default");
                    open_btn.connect_clicked(move |_| {
                        let _ = spawn_detached("boru-files", std::slice::from_ref(&parent_str), None);
                    });
                    row.append(&open_btn);
                }
            }
            card.append(&row);
            self.arch_box.append(&card);
        }
    }
}

fn build_and_present(app: &Application, init_pair: Option<&str>) {
    let theme = ThemeController::install();
    let shell = BoruWindowShell::new(
        app,
        "BörüKöprü",
        "PC ↔ Android Güvenli TLS Köprüsü",
        1120,
        740,
        true,
    );

    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // Translucent left sidebar (224px) with connected active navigation tab
    let sidebar = GtkBox::new(Orientation::Vertical, 4);
    sidebar.add_css_class("boru-sidebar");
    sidebar.set_size_request(224, -1);

    sidebar.append(&make_section("BörüKöprü"));
    let sub = make_muted("Android v2.0 TLS Köprü");
    sub.set_margin_start(8);
    sub.set_margin_bottom(8);
    sidebar.append(&sub);

    let stack = Stack::new();
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(140);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let nav_items = [
        ("pair", "Eşleştirme & APK"),
        ("sync", "Ortak Pano & Arşiv"),
        ("draw", "Canlı Çizim & Kaydırma"),
    ];
    let nav_btns: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));

    for (key, title) in nav_items {
        let btn = Button::with_label(title);
        btn.add_css_class("boru-nav-item");
        btn.set_halign(Align::Fill);
        if let Some(child) = btn.child() {
            if let Ok(lbl) = child.downcast::<Label>() {
                lbl.set_xalign(0.0);
            }
        }
        let k_owned = key.to_string();
        let stack_c = stack.clone();
        let btns_c = nav_btns.clone();
        btn.connect_clicked(move |_| {
            stack_c.set_visible_child_name(&k_owned);
            for (k, b) in btns_c.borrow().iter() {
                if k == &k_owned {
                    b.add_css_class("boru-nav-item-active");
                } else {
                    b.remove_css_class("boru-nav-item-active");
                }
            }
        });
        nav_btns.borrow_mut().insert(key.to_string(), btn.clone());
        sidebar.append(&btn);
    }

    let side_spacer = GtkBox::new(Orientation::Vertical, 0);
    side_spacer.set_vexpand(true);
    sidebar.append(&side_spacer);

    let tls_pill = make_badge("TLS 1.3 • ECDSA P-256", "ok");
    tls_pill.set_margin_start(8);
    tls_pill.set_margin_bottom(6);
    tls_pill.set_halign(Align::Start);
    sidebar.append(&tls_pill);

    let btn_start_daemon = make_btn("Servisi Başlat", "ok");
    btn_start_daemon.set_margin_start(8);
    btn_start_daemon.set_margin_end(10);
    btn_start_daemon.set_margin_bottom(6);
    sidebar.append(&btn_start_daemon);

    // Floating 20px sheet on the right
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);
    sheet.append(&stack);

    root.append(&sidebar);
    root.append(&sheet);
    shell.set_body(&root);

    // Shared UI handles
    let pair_info_box = GtkBox::new(Orientation::Vertical, 6);
    let qr_pair_matrix: Rc<RefCell<Option<QrMatrix>>> = Rc::new(RefCell::new(None));
    let qr_apk_matrix: Rc<RefCell<Option<QrMatrix>>> = Rc::new(RefCell::new(None));
    let pair_uri_val = Rc::new(RefCell::new(String::new()));
    let apk_url_val = Rc::new(RefCell::new(String::new()));
    let tls_fp_val = Rc::new(RefCell::new(String::new()));

    let qr_pair_area = DrawingArea::new();
    qr_pair_area.set_content_width(220);
    qr_pair_area.set_content_height(220);
    qr_pair_area.set_halign(Align::Center);
    {
        let mat = qr_pair_matrix.clone();
        qr_pair_area.set_draw_func(move |_area, cr, w, h| {
            draw_qr_cairo(cr, w, h, mat.borrow().as_ref());
        });
    }

    let qr_apk_area = DrawingArea::new();
    qr_apk_area.set_content_width(220);
    qr_apk_area.set_content_height(220);
    qr_apk_area.set_halign(Align::Center);
    {
        let mat = qr_apk_matrix.clone();
        qr_apk_area.set_draw_func(move |_area, cr, w, h| {
            draw_qr_cairo(cr, w, h, mat.borrow().as_ref());
        });
    }

    let pair_uri_label = Label::new(Some(""));
    pair_uri_label.add_css_class("boru-mono");
    pair_uri_label.add_css_class("boru-caption");
    pair_uri_label.set_xalign(0.0);
    pair_uri_label.set_selectable(true);
    pair_uri_label.set_ellipsize(pango::EllipsizeMode::Middle);

    let apk_url_label = Label::new(Some(""));
    apk_url_label.add_css_class("boru-mono");
    apk_url_label.add_css_class("boru-caption");
    apk_url_label.set_xalign(0.0);
    apk_url_label.set_selectable(true);
    apk_url_label.set_ellipsize(pango::EllipsizeMode::Middle);

    let arch_box = GtkBox::new(Orientation::Vertical, 6);
    let auto_clip_badge = make_badge("AÇIK • GERÇEK ZAMANLI", "ok");

    let ctx = UiCtx {
        shell: shell.clone(),
        _theme: theme,
        http_port: DEFAULT_HTTP_PORT,
        udp_port: DEFAULT_UDP_PORT,
        pair_info_box: pair_info_box.clone(),
        qr_pair_area: qr_pair_area.clone(),
        qr_apk_area: qr_apk_area.clone(),
        qr_pair_matrix,
        qr_apk_matrix,
        pair_uri_val: pair_uri_val.clone(),
        apk_url_val: apk_url_val.clone(),
        tls_fp_val: tls_fp_val.clone(),
        pair_uri_label: pair_uri_label.clone(),
        apk_url_label: apk_url_label.clone(),
        arch_box: arch_box.clone(),
        auto_clip_badge: auto_clip_badge.clone(),
        click_through: Rc::new(Cell::new(true)),
        scroll_sync: Rc::new(Cell::new(true)),
    };

    // --- Tab 1: Pair & APK ---
    let pair_page = GtkBox::new(Orientation::Vertical, 14);
    let (info_card, info_in) = make_card("Yerel Ağ (Wi-Fi / mDNS) & TLS Sertifika Bilgileri");
    info_in.append(&pair_info_box);
    let info_actions = GtkBox::new(Orientation::Horizontal, 8);
    let btn_copy_fp = make_btn("TLS Parmak İzini Kopyala", "default");
    {
        let c = ctx.clone();
        btn_copy_fp.connect_clicked(move |_| {
            let fp = c.tls_fp_val.borrow().clone();
            if !fp.is_empty() && copy_text_to_clipboard(&fp) {
                c.shell.show_toast("TLS SHA-256 parmak izi kopyalandı.", "ok");
            }
        });
    }
    let btn_refresh_pair = make_btn("Bilgileri Yenile", "default");
    {
        let c = ctx.clone();
        btn_refresh_pair.connect_clicked(move |_| {
            c.refresh_pair();
            c.shell.show_toast("Eşleştirme ve TLS bilgileri yenilendi.", "info");
        });
    }
    info_actions.append(&btn_copy_fp);
    info_actions.append(&btn_refresh_pair);
    info_in.append(&info_actions);
    pair_page.append(&info_card);

    let qrs_row = GtkBox::new(Orientation::Horizontal, 14);
    let (q1_card, q1_in) = make_card("1. BörüKöprü Eşleştirme QR (TLS Sabitlemeli)");
    q1_card.set_hexpand(true);
    q1_in.append(&qr_pair_area);
    q1_in.append(&pair_uri_label);
    let btn_copy_uri = make_btn("URI Kopyala", "primary");
    {
        let c = ctx.clone();
        btn_copy_uri.connect_clicked(move |_| {
            let uri = c.pair_uri_val.borrow().clone();
            if copy_text_to_clipboard(&uri) {
                c.shell.show_toast("Eşleştirme URI panoya kopyalandı.", "ok");
            }
        });
    }
    q1_in.append(&btn_copy_uri);

    let (q2_card, q2_in) = make_card("2. Android APK Wi-Fi Kurulum QR (HTTPS)");
    q2_card.set_hexpand(true);
    q2_in.append(&qr_apk_area);
    q2_in.append(&apk_url_label);
    let btn_copy_apk = make_btn("URL Kopyala", "default");
    {
        let c = ctx.clone();
        btn_copy_apk.connect_clicked(move |_| {
            let url = c.apk_url_val.borrow().clone();
            if copy_text_to_clipboard(&url) {
                c.shell.show_toast("HTTPS APK indirme URL'si kopyalandı.", "ok");
            }
        });
    }
    q2_in.append(&btn_copy_apk);

    qrs_row.append(&q1_card);
    qrs_row.append(&q2_card);
    pair_page.append(&qrs_row);
    stack.add_named(&wrap_scroll(&pair_page), Some("pair"));

    // --- Tab 2: Auto-Clipboard & Archive ---
    let sync_page = GtkBox::new(Orientation::Vertical, 14);
    let (clip_card, clip_in) =
        make_card("Daima Açık / Kapalı Otomatik Pano Senkronizasyonu (SHA-256 Döngü Korumalı)");
    let clip_row = GtkBox::new(Orientation::Horizontal, 10);
    let clip_lbl = Label::new(Some("Otomatik Pano Senkronizasyonu (PC ↔ Android):"));
    clip_lbl.set_xalign(0.0);
    clip_lbl.set_hexpand(true);
    clip_row.append(&clip_lbl);
    clip_row.append(&auto_clip_badge);

    let auto_clip_sw = Switch::new();
    let initial_clip = is_auto_clipboard_enabled(None);
    auto_clip_sw.set_active(initial_clip);
    ctx.update_auto_clip_badge(initial_clip);
    {
        let c = ctx.clone();
        auto_clip_sw.connect_state_set(move |_sw, state| {
            let enabled = set_auto_clipboard_enabled(state, None);
            c.update_auto_clip_badge(enabled);
            let port = c.http_port;
            let pin = get_or_create_pin(None);
            let fp = c.tls_fp_val.borrow().clone();
            if !fp.is_empty() {
                thread::spawn(move || {
                    let _ = daemon::post_local_clipboard_sync(port, &pin, &fp, enabled);
                });
            }
            c.shell.show_toast(
                if enabled {
                    "Otomatik pano senkronizasyonu açıldı."
                } else {
                    "Otomatik pano senkronizasyonu kapatıldı."
                },
                if enabled { "ok" } else { "info" },
            );
            glib::Propagation::Proceed
        });
    }
    clip_row.append(&auto_clip_sw);
    clip_in.append(&clip_row);
    clip_in.append(&make_muted(
        "Açıkken PC'de (wl-paste --watch) veya Android'de kopyalanan metinler TLS + SHA-256 yankı korumasıyla gerçek zamanlı aktarılır. Kapalıyken hiçbir pano verisi gönderilmez.",
    ));

    let fbar = GtkBox::new(Orientation::Horizontal, 8);
    let btn_send_file = make_btn("Dosya Gönder...", "primary");
    {
        let c = ctx.clone();
        btn_send_file.connect_clicked(move |_| {
            let dlg = FileDialog::builder()
                .title("Telefona Paylaşılacak Dosyayı Seç")
                .build();
            let c2 = c.clone();
            dlg.open(Some(&c.shell.window), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        let name = path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("dosya")
                            .to_string();
                        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        append_archive_record(
                            &name,
                            "file",
                            size,
                            &path.display().to_string(),
                            "pc->phone",
                            None,
                        );
                        c2.refresh_archive();
                        c2.shell.show_toast(
                            &format!("Dosya arşive eklendi (telefondan indirilebilir): {name}"),
                            "ok",
                        );
                    }
                }
            });
        });
    }
    let btn_refresh_arch = make_btn("Arşivi Yenile", "default");
    {
        let c = ctx.clone();
        btn_refresh_arch.connect_clicked(move |_| c.refresh_archive());
    }
    fbar.append(&btn_send_file);
    fbar.append(&btn_refresh_arch);
    clip_in.append(&fbar);
    sync_page.append(&clip_card);

    sync_page.append(&make_heading("Aktarım Arşivi (~/BoruDrop/BoruKopru)"));
    sync_page.append(&arch_box);
    stack.add_named(&wrap_scroll(&sync_page), Some("sync"));

    // --- Tab 3: Live Drawing & Scroll Sync ---
    let draw_page = GtkBox::new(Orientation::Vertical, 14);
    let (draw_card, draw_in) =
        make_card("Şeffaf Ekran Üzeri Canlı Çizim Katmanı (boru-kopru-overlay)");
    let drow = GtkBox::new(Orientation::Horizontal, 8);
    let btn_start_ov = make_btn("Çizim Katmanını Başlat", "ok");
    {
        let c = ctx.clone();
        btn_start_ov.connect_clicked(move |_| {
            pkill_process("boru-kopru-overlay");
            match spawn_applet("boru-kopru-overlay", &[]) {
                Ok(()) => c.shell.show_toast("Canlı çizim katmanı başlatıldı.", "ok"),
                Err(e) => c.shell.show_toast(&e, "danger"),
            }
        });
    }
    let btn_stop_ov = make_btn("Katmanı Kapat", "danger");
    {
        let c = ctx.clone();
        btn_stop_ov.connect_clicked(move |_| {
            pkill_process("boru-kopru-overlay");
            c.shell.show_toast("Çizim katmanı kapatıldı.", "info");
        });
    }
    let btn_clear_ov = make_btn("Çizimleri Temizle", "default");
    btn_clear_ov.connect_clicked(|_| forward_to_overlay(&make_overlay_cmd("clear")));
    let btn_undo_ov = make_btn("Geri Al", "default");
    btn_undo_ov.connect_clicked(|_| forward_to_overlay(&make_overlay_cmd("undo")));
    drow.append(&btn_start_ov);
    drow.append(&btn_stop_ov);
    drow.append(&btn_clear_ov);
    drow.append(&btn_undo_ov);
    draw_in.append(&drow);

    let trow = GtkBox::new(Orientation::Horizontal, 12);
    trow.append(&Label::new(Some("Tıklamayı Arkaya Geçir (Click-Through):")));
    let ct_sw = Switch::new();
    ct_sw.set_active(true);
    {
        let c = ctx.clone();
        ct_sw.connect_state_set(move |_sw, state| {
            c.click_through.set(state);
            forward_to_overlay(&json!({"type": "set_mode", "click_through": state}));
            c.shell.show_toast(
                if state {
                    "Click-Through açıldı."
                } else {
                    "Katman odak/kaydırma moduna geçti."
                },
                "info",
            );
            glib::Propagation::Proceed
        });
    }
    trow.append(&ct_sw);

    trow.append(&Label::new(Some("Akıllı Sayfa Kaydırma Takibi:")));
    let ss_sw = Switch::new();
    ss_sw.set_active(true);
    {
        let c = ctx.clone();
        ss_sw.connect_state_set(move |_sw, state| {
            c.scroll_sync.set(state);
            forward_to_overlay(&json!({"type": "set_scroll_sync", "enabled": state}));
            glib::Propagation::Proceed
        });
    }
    trow.append(&ss_sw);
    draw_in.append(&trow);
    draw_in.append(&make_muted(
        "Click-Through etkinken PC fare ve klavyeniz normal çalışmaya devam eder; telefondaki S Pen/dokunmatik çizimler ekrana anlık işlenir ve içerik kaydırıldığında akıllı kaydırma senkronuyla sayfayı takip eder.",
    ));
    draw_page.append(&draw_card);
    stack.add_named(&wrap_scroll(&draw_page), Some("draw"));

    // Start daemon action from sidebar
    {
        let c = ctx.clone();
        btn_start_daemon.connect_clicked(move |_| {
            pkill_process("boru-koprud");
            let args = vec![
                "--port".into(),
                c.http_port.to_string(),
                "--udp-port".into(),
                c.udp_port.to_string(),
            ];
            match spawn_applet("boru-koprud", &args) {
                Ok(()) => c.shell.show_toast("boru-koprud (TLS) başlatıldı.", "ok"),
                Err(e) => c.shell.show_toast(&e, "danger"),
            }
            let c2 = c.clone();
            glib::timeout_add_local_once(Duration::from_millis(600), move || {
                c2.refresh_pair();
            });
        });
    }

    // Select initial tab & populate state
    stack.set_visible_child_name("pair");
    if let Some(first_btn) = nav_btns.borrow().get("pair") {
        first_btn.add_css_class("boru-nav-item-active");
    }
    ctx.refresh_pair();
    ctx.refresh_archive();

    if let Some(uri) = init_pair {
        shell.show_toast(&format!("Eşleştirme URI: {uri}"), "info");
    }

    shell.present();
}

pub fn run_self_check() -> Result<(), String> {
    daemon::run_self_check()?;
    let sample_fp = "0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF";
    let pair_uri = build_pairing_uri("192.168.1.42", DEFAULT_HTTP_PORT, DEFAULT_UDP_PORT, "654321", sample_fp);
    let qr = QrMatrix::encode(&pair_uri)?;
    if qr.width < 29 || qr.dark.len() != qr.width * qr.width {
        return Err("QR matris boyutları beklenenden küçük".into());
    }
    let apk_url = build_apk_url("192.168.1.42", DEFAULT_HTTP_PORT);
    if !apk_url.starts_with("https://") {
        return Err(format!("APK URL HTTPS değil: {apk_url}"));
    }
    let _ = QrMatrix::encode(&apk_url)?;
    println!("[boru-kopru] self-check OK (QR {}x{}, TLS fp pinning)", qr.width, qr.width);
    Ok(())
}

pub fn print_help() {
    println!(
        "boru-kopru — BörüKöprü v2.0 Kontrol Merkezi (Rust + GTK4 + boru-ui-rs + TLS QR)\n\
         \n\
         Kullanım:\n\
           boru-kopru [--pair <uri>]  BörüKöprü kontrol merkezini açar\n\
           boru-kopru --check         GTK4 başlatmadan QR ve TLS duman testi çalıştırır\n\
           boru-kopru --help          Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut pair_uri: Option<String> = None;
    let mut check = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                check = true;
            }
            "--pair" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("[boru-kopru] --pair için URI gerekli");
                    return ExitCode::FAILURE;
                };
                pair_uri = Some(val.clone());
                i += 1;
            }
            other => {
                eprintln!("[boru-kopru] Bilinmeyen argüman: {other}");
                print_help();
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    if check {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-kopru] self-check HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let app = Application::builder()
        .application_id("org.boruos.kopru")
        .build();
    let init_pair = pair_uri.clone();
    app.connect_activate(move |a| {
        build_and_present(a, init_pair.as_deref());
    });
    let code = app.run_with_args::<&str>(&[]);
    if code == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
