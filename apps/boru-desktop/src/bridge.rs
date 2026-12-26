use super::*;
use qrcode::{Color, QrCode};
fn qr(parent: &Panel, data: &str) {
    let Ok(code) = QrCode::new(data) else {
        label(parent, "QR oluşturulamadı.");
        return;
    };
    let view = gtk::DrawingArea::builder()
        .content_width(220)
        .content_height(220)
        .build();
    view.set_draw_func(move |_, ctx, w, h| {
        let n = code.width();
        let size = (w.min(h) as f64 / (n + 8) as f64).floor();
        ctx.translate(
            ((w as f64 - size * n as f64) / 2.).floor(),
            ((h as f64 - size * n as f64) / 2.).floor(),
        );
        ctx.set_source_rgb(1., 1., 1.);
        ctx.rectangle(
            -4. * size,
            -4. * size,
            (n + 8) as f64 * size,
            (n + 8) as f64 * size,
        );
        let _ = ctx.fill();
        ctx.set_source_rgb(0., 0., 0.);
        for y in 0..n {
            for x in 0..n {
                if code[(x, y)] == Color::Dark {
                    ctx.rectangle(x as f64 * size, y as f64 * size, size, size)
                }
            }
        }
        let _ = ctx.fill();
    });
    parent.append(&view);
    label(parent, data);
}
pub fn panel(p: &Panel, args: &[String]) {
    let c = card(p, "Telefon eşleştirme");
    let r = row(&c);
    let msg = label(&c, "");
    open(&r, &msg, "Servisi başlat", &["boru-koprud"]);
    open(&r, &msg, "Çizim katmanını aç", &["boru-kopru-overlay"]);
    let controls = row(&c);
    for (title, kind) in [
        ("Geri al", "undo"),
        ("Temizle", "clear"),
        ("Katmanı kapat", "close"),
    ] {
        let l = msg.clone();
        button(&controls, title, move || {
            show(&l, overlay_message(json!({"type":kind})))
        });
    }
    let sync = tick(&controls, "Kaydırmayı izle", false);
    let l = msg.clone();
    sync.connect_toggled(move |b| {
        show(
            &l,
            overlay_message(json!({"type":"set_scroll_sync","enabled":b.is_active()})),
        )
    });
    let path = config("kopru-config.json");
    match read(&path, json!({})) {
        Ok(cfg) => {
            let b = tick(&r, "Otomatik pano", cfg["auto_clipboard"] != false);
            let l = msg.clone();
            b.connect_toggled(move |b| {
                show(&l, update(&path, json!({"auto_clipboard":b.is_active()})))
            });
        }
        Err(e) => msg.set_label(&e),
    }
    if args.first().is_some_and(|a| a == "--pair") {
        if let Some(uri) = args.get(1) {
            label(&c, uri);
        }
    }
    let codes = row(&c);
    let archive = card(p, "Aktarım geçmişi");
    let info = label(&archive, "");
    button(&archive, "Telefona paylaşılacak dosya seç", move || {
        let info = info.clone();
        gtk::FileDialog::new().open(
            None::<&gtk::Window>,
            None::<&gio::Cancellable>,
            move |result| {
                if let Some(path) = result.ok().and_then(|f| f.path()) {
                    show(&info, share(&path))
                }
            },
        );
    });
    let list = column(&archive);
    button(&r, "Yenile", move || {
        clear(&codes);
        clear(&list);
        let ip = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| {
            s.connect("192.0.2.1:80")?;
            s.local_addr()
        });
        match (ip, fs::read_to_string(config("kopru-pin"))) {
            (Ok(addr), Ok(pin)) if pin.trim().len() >= 4 => {
                let host = addr.ip();
                qr(
                    &card(&codes, "BörüKöprü"),
                    &format!("borukopru://{host}:8765?pin={}&udp=8766", pin.trim()),
                );
                qr(
                    &card(&codes, "Android APK"),
                    &format!("http://{host}:8765/download/boru-kopru.apk"),
                );
            }
            _ => {
                label(
                    &codes,
                    "Yerel ağı ve Köprü servisini kontrol edip yenileyin.",
                );
            }
        }
        match read(
            &glib::user_data_dir().join("boru-kopru/archive.json"),
            json!([]),
        ) {
            Ok(v) => {
                let entries = v.as_array().unwrap();
                if entries.is_empty() {
                    label(&list, "Henüz aktarım yok.");
                }
                for item in entries.iter().take(100) {
                    if let Some(s) = item["path"].as_str().or_else(|| item["text"].as_str()) {
                        let l = label(&list, s);
                        let b = row(&list);
                        button(&b, "Kopyala", move || l.clipboard().set_text(&l.text()));
                    }
                }
            }
            Err(e) => {
                label(&list, &e);
            }
        }
    })
    .emit_clicked();
}

fn share(path: &Path) -> Result<String> {
    let size = path.metadata().map_err(|e| e.to_string())?.len();
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Dosya adı okunamadı")?;
    let timestamp = glib::DateTime::now_utc()
        .and_then(|t| t.format_iso8601())
        .map_err(|e| e.to_string())?;
    let id = glib::uuid_string_random().replace('-', "");
    let rec = json!({"id":&id[..10],"name":name,"kind":"file","size":size,"size_human":boru_ui_rs::format_bytes(size),"path":path,"direction":"pc->phone","timestamp":timestamp.as_str()});
    tools::change_list(
        &glib::user_data_dir().join("boru-kopru/archive.json"),
        |items| {
            items.insert(0, rec);
            items.truncate(200)
        },
    )?;
    Ok(format!("{name} arşive eklendi."))
}
fn overlay_message(msg: Value) -> Result<String> {
    use std::os::unix::net::UnixDatagram;
    let path = glib::user_runtime_dir().join("boru-kopru/overlay.sock");
    let socket = UnixDatagram::unbound().map_err(|e| e.to_string())?;
    socket.set_nonblocking(true).map_err(|e| e.to_string())?;
    socket
        .send_to(msg.to_string().as_bytes(), path)
        .map_err(|e| format!("Çizim katmanına ulaşılamadı • {e}"))?;
    Ok("Katman güncellendi".into())
}
