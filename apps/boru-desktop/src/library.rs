use super::*;
fn query(args: &[&str], key: &str) -> Result<Vec<Value>> {
    let raw = call(args)?;
    let mut v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    v[key]
        .as_array_mut()
        .map(std::mem::take)
        .ok_or("Yanıt biçimi tanınmadı".into())
}
fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
pub fn apps(p: &Panel) {
    let c = card(p, "Uygulamalarım");
    let r = row(&c);
    let q = entry(&r, "Ad veya kaynak ara");
    let hud = tick(&r, "HUD", false);
    let turbo = tick(&r, "Turbo", false);
    let msg = label(&c, "");
    let form = gtk::Expander::new(Some("Özel uygulama ekle"));
    c.append(&form);
    let fields = Panel::new(Orientation::Vertical, 10);
    form.set_child(Some(&fields));
    let line = row(&fields);
    let name = entry(&line, "Ad");
    let exe = entry(&line, "Çalıştırılabilir dosya, .exe veya .msi");
    let args = entry(&line, "Argümanlar");
    let line = row(&fields);
    let engine = choice(&line, &["umu", "wine", "ge-proton"]);
    let prefix = entry(&line, "Windows ortamı");
    let vault = entry(&line, "Kasa adı");
    let note = label(&fields, "");
    button(&line, "Kaydet", move || {
        if name.text().trim().is_empty() || !Path::new(exe.text().as_str()).is_file() {
            return note.set_label("Ad ve mevcut bir dosya gerekli.");
        }
        let path = std::env::var_os("BORU_APPS_LIBRARY")
            .map(PathBuf::from)
            .unwrap_or_else(|| config("apps-library.json"));
        let item = json!({"id":format!("custom:{}",glib::uuid_string_random()),"source":"custom","name":name.text().as_str(),"badge":"Özel","kind":"app","engine":(["umu","wine","ge-proton"][engine.selected() as usize]),"exe_path":exe.text().as_str(),"extra_args":args.text().as_str(),"vault_name":vault.text().as_str(),"prefix":prefix.text().as_str()});
        show(
            &note,
            tools::change_list(&path, |arr| arr.insert(0, item))
                .map(|_| "Kaydedildi. Listeyi yenileyin.".into()),
        )
    });
    let list = column(p);
    let results = column(&list);
    let data = std::rc::Rc::new(std::cell::RefCell::new(Vec::<Value>::new()));
    let items = data.clone();
    q.connect_changed(move |entry| {
        clear(&results);
        let term = entry.text().to_lowercase();
        for e in items.borrow().iter().filter(|v| {
            format!("{} {}", field(v, "name"), field(v, "source"))
                .to_lowercase()
                .contains(&term)
        }) {
            let r = row(&results);
            label(
                &r,
                &format!("{}  ·  {}", field(e, "name"), field(e, "badge")),
            );
            let id = field(e, "id").to_string();
            let l = label(&r, "");
            let hud = hud.clone();
            let turbo = turbo.clone();
            button(&r, "Başlat", move || {
                let mut args = vec!["boru-apps", "launch", &id];
                if hud.is_active() {
                    args.push("--hud")
                }
                if turbo.is_active() {
                    args.push("--turbo")
                }
                show(&l, launch(&args))
            });
        }
        if results.first_child().is_none() {
            label(&results, "Eşleşen uygulama yok.");
        }
    });
    open(
        &r,
        &msg,
        "Gelişmiş yönetim",
        &["/usr/local/lib/boru-v1/boru-apps"],
    );
    button(&r, "Yenile", move || {
        msg.set_label("Kütüphane taranıyor…");
        let msg = msg.clone();
        let q = q.clone();
        let data = data.clone();
        background(
            || query(&[&legacy("boru-apps"), "list", "--json"], "entries"),
            move |res| match res {
                Err(e) => msg.set_label(&e),
                Ok(items) => {
                    msg.set_label(&format!("{} uygulama", items.len()));
                    data.replace(items);
                    q.emit_by_name::<()>("changed", &[])
                }
            },
        )
    })
    .emit_clicked();
}
fn package_action(source: &str, id: &str, remove: bool) -> Result<String> {
    if id.is_empty()
        || id.starts_with('-')
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
    {
        return Err("Geçersiz paket adı".into());
    }
    match source {
        "pacman" | "core" | "extra" | "multilib" => call(&[
            "pkexec",
            "/usr/bin/pacman",
            if remove { "-R" } else { "-S" },
            "--noconfirm",
            "--",
            id,
        ]),
        "flatpak" if remove => call(&["flatpak", "uninstall", "-y", id]),
        "flatpak" => call(&["flatpak", "install", "-y", "flathub", id]),
        _ => Err("Bu kaynak için gelişmiş mağazayı kullanın.".into()),
    }
}
fn render_store(list: &Panel, records: Vec<Value>, games: bool) {
    clear(list);
    if records.is_empty() {
        label(list, "Sonuç bulunamadı.");
    }
    for item in records {
        if games {
            let c = card(list, field(&item, "title"));
            label(
                &c,
                &format!(
                    "{} ₺   ·   {}   ·   {}",
                    item["best_price_try"],
                    field(&item, "best_store"),
                    field(&item["protondb"], "label")
                ),
            );
            let r = row(&c);
            for off in item["offers"].as_array().into_iter().flatten().take(5) {
                let url = field(off, "url").to_string();
                if url.starts_with("https://") {
                    let l = label(&r, "");
                    button(&r, field(off, "store"), move || {
                        show(&l, launch(&["boru-web", &url]))
                    });
                }
            }
        } else {
            let c = card(list, field(&item, "name"));
            label(&c, field(&item, "description"));
            let r = row(&c);
            let id = field(&item, "id").to_string();
            let src = field(&item, "source").to_string();
            let installed = item["installed"] == true;
            let msg = label(&r, &format!("{src}  ·  {id}"));
            let title = if installed { "Kaldır" } else { "Yükle" };
            if matches!(
                src.as_str(),
                "pacman" | "core" | "extra" | "multilib" | "flatpak"
            ) {
                button(&r, title, move || {
                    let d = gtk::AlertDialog::builder()
                        .message(format!("{title} • {id}"))
                        .detail(format!("Paket kaynağı • {src}"))
                        .buttons(["İptal", "Devam et"])
                        .default_button(0)
                        .cancel_button(0)
                        .build();
                    let id = id.clone();
                    let src = src.clone();
                    let l = msg.clone();
                    d.choose(
                        None::<&gtk::Window>,
                        None::<&gio::Cancellable>,
                        move |answer| {
                            if answer.ok() == Some(1) {
                                task(&l, move || package_action(&src, &id, installed))
                            }
                        },
                    );
                });
            } else {
                open(
                    &r,
                    &msg,
                    "Kaynak yönetimi",
                    &["/usr/local/lib/boru-v1/boru-store", "--tab", "apps"],
                );
            }
        }
    }
}
pub fn store(p: &Panel, args: &[String]) {
    let tab = args
        .windows(2)
        .find(|a| a[0] == "--tab")
        .map(|a| a[1].as_str())
        .unwrap_or("discover");
    let c = card(p, "BörüStore");
    let r = row(&c);
    let kind = choice(&r, &["Uygulamalar", "Oyunlar"]);
    kind.set_selected((tab == "games") as u32);
    let q = entry(&r, "Uygulama veya oyun adı");
    let m = row(&c);
    let msg = label(&c, "");
    let list = column(p);
    action(&m, &msg, "Fiyat uyarıları", &["boru-store", "check-alerts"]);
    action(
        &m,
        &msg,
        "Proton sürümleri",
        &["boru-store", "proton", "list"],
    );
    action(
        &m,
        &msg,
        "Bakımı denetle",
        &["boru-store", "maintain", "--dry-run"],
    );
    let selected = tab.to_owned();
    let l = msg.clone();
    button(&m, "Gelişmiş mağaza", move || {
        show(&l, launch(&[&legacy("boru-store"), "--tab", &selected]))
    });
    let search = Button::with_label("Ara");
    search.add_css_class("boru-btn-primary");
    r.append(&search);
    let b = search.downgrade();
    q.connect_activate(move |_| {
        if let Some(b) = b.upgrade() {
            b.emit_clicked()
        }
    });
    let status = msg.clone();
    search.connect_clicked(move |b| {
        let games = kind.selected() == 1;
        let query_text = q.text().to_string();
        if query_text.starts_with('-') {
            return msg.set_label("Geçersiz arama.");
        }
        let list = list.clone();
        let l = msg.clone();
        l.set_label("Aranıyor…");
        let b = b.clone();
        b.set_sensitive(false);
        background(
            move || {
                query(
                    &[
                        &legacy("boru-store"),
                        if games { "search" } else { "apps" },
                        "--json",
                        &query_text,
                    ],
                    if games { "cards" } else { "items" },
                )
            },
            move |res| {
                b.set_sensitive(true);
                match res {
                    Ok(items) => {
                        l.set_label(&format!("{} sonuç", items.len()));
                        render_store(&list, items, games)
                    }
                    Err(e) => l.set_label(&e),
                }
            },
        );
    });
    match tab {
        "proton" => task(&status, || call(&["boru-store", "proton", "list"])),
        "maintain" => task(&status, || call(&["boru-store", "maintain-config"])),
        "watchlist" => task(&status, || call(&["boru-store", "check-alerts"])),
        _ => status.set_label("Paket arayın veya oyun fiyatlarını karşılaştırın."),
    }
}
pub fn case(p: &Panel) {
    let c = card(p, "Hesap kasaları");
    let r = row(&c);
    let name = entry(&r, "Kasa adı");
    let offline = tick(&r, "Çevrimdışı", false);
    let cmd = entry(&r, "Uygulama komutu");
    let r = row(&c);
    let l = label(&c, "");
    action(&r, &l, "Listele", &["boru-vault", "list"]);
    open(
        &r,
        &l,
        "Profil yönetimi",
        &["/usr/local/lib/boru-v1/boru-case"],
    );
    for (title, run) in [("Oluştur", false), ("Çalıştır", true)] {
        let name = name.clone();
        let cmd = cmd.clone();
        let offline = offline.clone();
        let l = l.clone();
        button(&r, title, move || {
            let name = name.text().to_string();
            if name.is_empty() || name.starts_with('-') {
                return l.set_label("Kasa adı gerekli.");
            }
            let mut args = vec!["boru-vault", if run { "run" } else { "create" }, &name];
            if offline.is_active() {
                args.push("--no-net")
            }
            if run {
                let Ok(parts) = glib::shell_parse_argv(cmd.text()) else {
                    return l.set_label("Komutu kontrol edin.");
                };
                args.push("--");
                args.extend(parts.iter().filter_map(|s| s.to_str()));
                show(&l, launch(&args))
            } else {
                let offline = offline.is_active();
                let command = cmd.text().to_string();
                task(&l, move || {
                    let mut args = vec!["boru-vault", "create", &name];
                    if offline {
                        args.push("--no-net")
                    }
                    let result = call(&args)?;
                    update(
                        &config("case-profiles.json"),
                        json!({(name):{"category":"Genel / Özel","launch_cmd":command,"no_net":offline}}),
                    )?;
                    Ok(result)
                })
            }
        });
    }
    let c = card(p, "Windows ortamları");
    let r = row(&c);
    let l = label(&c, "");
    action(&r, &l, "Ortamlar", &["boru-win", "prefixes"]);
    let prefix = entry(&r, "Ortam adı");
    button(&r, "Dizinleri göster", move || {
        let key = prefix.text().to_string();
        task(&l, move || call(&["boru-win", "paths", "--prefix", &key]))
    });
}
pub fn server(p: &Panel) {
    let c = card(p, "Sunucu kaynakları");
    let r = row(&c);
    let n = entry(&r, "Sunucu adı");
    let cpus = entry(&r, "Çekirdekler (0-3)");
    let ram = number(&r, "RAM (GiB)", 4., 16., 4.);
    let cmd = entry(&c, "Sunucu komutu");
    let r = row(&c);
    let out = label(&c, "");
    out.add_css_class("boru-mono");
    action(&r, &out, "Durum", &["boru-node", "status", "--user-scope"]);
    for (title, op) in [
        ("Plan", "plan"),
        ("Başlat", "start"),
        ("Günlük", "logs"),
        ("Durdur", "stop"),
    ] {
        let n = n.clone();
        let cpus = cpus.clone();
        let ram = ram.clone();
        let cmd = cmd.clone();
        let l = out.clone();
        button(&r, title, move || {
            let name = n.text().to_string();
            let cpu = cpus.text().to_string();
            let gb = ram.value_as_int().to_string();
            let cmd = cmd.text().to_string();
            if name.trim().is_empty() {
                return l.set_label("Sunucu adı gerekli.");
            }
            task(&l, move || match op {
                "plan" | "start" => {
                    let mut args = vec![
                        "boru-node",
                        "start",
                        &name,
                        "--cpus",
                        &cpu,
                        "--ram",
                        &gb,
                        "--cmd",
                        &cmd,
                        "--user-scope",
                    ];
                    if op == "plan" {
                        args.push("--dry-run")
                    }
                    call(&args)
                }
                _ => call(&["boru-node", op, &name, "--user-scope"]),
            });
        });
    }
    open(
        &r,
        &out,
        "Tünel ve webhook",
        &["/usr/local/lib/boru-v1/boru-serv"],
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_package_flags() {
        for id in ["--help", "-R", "a/b", "pkg;echo", ""] {
            assert!(package_action("pacman", id, false).is_err())
        }
    }
}
