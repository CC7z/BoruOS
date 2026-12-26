use super::*;
fn memory(raw: &str) -> Option<(u64, u64)> {
    let get = |key: &str| {
        raw.lines().find_map(|s| {
            s.strip_prefix(key)?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
    };
    let total = get("MemTotal:")?;
    Some((total.saturating_sub(get("MemAvailable:")?), total))
}
fn cpu(raw: &str) -> Option<(u64, u64)> {
    let mut fields = raw.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let times: Vec<u64> = fields
        .take(8)
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    Some((times.iter().sum(), times.get(3)? + times.get(4)?))
}
pub fn monitor(p: &Panel) {
    let c = card(p, "Sistem Nabız");
    let stats = label(&c, "Ölçülüyor…");
    stats.add_css_class("boru-mono");
    let weak = stats.downgrade();
    let mut prev = None;
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let Some(l) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let cur = fs::read_to_string("/proc/stat").ok().and_then(|s| cpu(&s));
        let mem = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| memory(&s));
        if let (Some((t, i)), Some((used, total))) = (cur, mem) {
            let (last, idle) = prev.unwrap_or((0, 0));
            let load =
                100. * (1. - i.saturating_sub(idle) as f64 / t.saturating_sub(last).max(1) as f64);
            l.set_label(&format!(
                "CPU   %{:.1}        RAM   {:.2} / {:.2} GiB",
                load.clamp(0., 100.),
                used as f64 / 1048576.,
                total as f64 / 1048576.
            ));
            prev = cur;
        } else {
            l.set_label("Sistem ölçümleri okunamadı.")
        }
        glib::ControlFlow::Continue
    });
    let r = row(&c);
    let r2 = row(&c);
    let out = label(&c, "Bir görünüm seçin.");
    out.add_css_class("boru-mono");
    action(
        &r,
        &out,
        "Süreçler",
        &["ps", "-eo", "pid,user,pcpu,pmem,comm", "--sort=-pcpu"],
    );
    action(&r, &out, "Portlar", &["ss", "-tulnp"]);
    action(&r, &out, "Ağ", &["ip", "-s", "link"]);
    action(&r, &out, "Depolama", &["df", "-h"]);
    action(&r, &out, "Güç", &["boru-power", "status"]);
    action(&r2, &out, "Sunucular", &["boru-node", "status"]);
    action(&r2, &out, "Ağ kuralları", &["boru-netctl", "rules"]);
    open(
        &r2,
        &out,
        "Gelişmiş yönetim",
        &["/usr/local/lib/boru-v1/boru-nabiz"],
    );
}
pub fn backup(p: &Panel) {
    let c = card(p, "Anlık görüntü planı");
    let path = config("yedek-schedule.json");
    let cfg = match read(&path, json!({})) {
        Ok(v) => v,
        Err(e) => {
            label(&c, &e);
            return;
        }
    };
    let r = row(&c);
    let active = tick(&r, "Etkin", cfg["enabled"] != false);
    const PERIOD: [&str; 3] = ["saatlik", "günlük", "haftalık"];
    let period = choice(&r, &PERIOD);
    period.set_selected(
        PERIOD
            .iter()
            .position(|k| cfg["cadence"] == *k)
            .unwrap_or(1) as u32,
    );
    let keep = number(
        &r,
        "Saklanacak",
        2.,
        30.,
        cfg["keep_count"].as_f64().unwrap_or(7.),
    );
    let pre = tick(&r, "Güncelleme öncesi", cfg["pre_update"] != false);
    let l = label(&c, "");
    button(&r, "Kaydet", move || {
        show(
            &l,
            update(
                &path,
                json!({"enabled":active.is_active(),"cadence":PERIOD[period.selected() as usize],"keep_count":keep.value_as_int(),"pre_update":pre.is_active()}),
            ),
        )
    });
    let c = card(p, "Btrfs görüntüleri");
    let r = row(&c);
    let l = label(&c, "");
    let list = column(&c);
    action(
        &r,
        &l,
        "Yeni görüntü",
        &["pkexec", "/usr/local/bin/boru-ota", "snapshot"],
    );
    button(&r, "Yenile", move || {
        clear(&list);
        let dir = match fs::read_dir("/.snapshots") {
            Ok(d) => d,
            Err(e) => {
                label(&list, &format!("Görüntü dizini açılamadı • {e}"));
                return;
            }
        };
        for f in dir
            .flatten()
            .filter(|f| f.file_type().is_ok_and(|t| t.is_dir()))
        {
            let Some(name) = f.file_name().to_str().map(String::from) else {
                continue;
            };
            let r = row(&list);
            label(&r, &name);
            for (title, delete) in [("Geri dön", false), ("Sil", true)] {
                let name = name.clone();
                let l = l.clone();
                button(&r, title, move || {
                    let dialog = gtk::AlertDialog::builder()
                        .message(format!("{name} • {title}"))
                        .detail("Sistem verileri değişecek. Devam edilsin mi?")
                        .buttons(["İptal", "Onayla"])
                        .cancel_button(0)
                        .default_button(0)
                        .build();
                    let name = name.clone();
                    let l = l.clone();
                    dialog.choose(
                        None::<&gtk::Window>,
                        None::<&gio::Cancellable>,
                        move |answer| {
                            if answer.ok() == Some(1) {
                                task(&l, move || {
                                    if delete {
                                        call(&[
                                            "pkexec",
                                            "btrfs",
                                            "subvolume",
                                            "delete",
                                            &format!("/.snapshots/{name}"),
                                        ])
                                    } else {
                                        call(&[
                                            "pkexec",
                                            "/usr/local/bin/boru-ota",
                                            "rollback",
                                            &name,
                                        ])
                                    }
                                })
                            }
                        },
                    );
                });
            }
        }
        if list.first_child().is_none() {
            label(&list, "Henüz görüntü yok.");
        }
    })
    .emit_clicked();
}
fn mixer(p: &Panel, msg: &Label, title: &str, id: &str, level: f64, master: bool) {
    let r = row(p);
    label(&r, title);
    let slider = gtk::Scale::with_range(Orientation::Horizontal, 0., 150., 1.);
    slider.set_hexpand(true);
    slider.set_draw_value(true);
    slider.set_digits(0);
    slider.set_value(level);
    r.append(&slider);
    let sid = id.to_string();
    let msg2 = msg.clone();
    let key = if master { "sink" } else { "sink-input" };
    let pending = std::rc::Rc::new(std::cell::RefCell::new(None::<glib::SourceId>));
    slider.connect_value_changed(move |s| {
        if let Some(old) = pending.take() {
            old.remove()
        }
        let pct = format!("{:.0}%", s.value());
        let id = sid.clone();
        let l = msg2.clone();
        let timer = pending.clone();
        pending.replace(Some(glib::timeout_add_local_once(
            Duration::from_millis(90),
            move || {
                timer.take();
                task(&l, move || {
                    call(&["pactl", &format!("set-{key}-volume"), &id, &pct])
                });
            },
        )));
    });
    let id = id.to_string();
    let l = msg.clone();
    button(&r, "Sessiz aç / kapat", move || {
        let id = id.clone();
        task(&l, move || {
            call(&["pactl", &format!("set-{key}-mute"), &id, "toggle"])
        })
    });
}
pub fn sound(p: &Panel) {
    let c = card(p, "PipeWire karıştırıcı");
    let r = row(&c);
    let l = label(&c, "");
    let list = column(&c);
    button(&r, "Akışları yenile", move || {
        let list = list.clone();
        let l = l.clone();
        background(
            || {
                let vol = call(&["pactl", "get-sink-volume", "@DEFAULT_SINK@"])?;
                let pct = vol
                    .split_whitespace()
                    .find_map(|s| s.strip_suffix('%')?.parse::<f64>().ok())
                    .ok_or("Ses düzeyi okunamadı")?;
                let data = call(&["pactl", "-f", "json", "list", "sink-inputs"])?;
                Ok((
                    pct,
                    serde_json::from_str::<Vec<Value>>(&data).map_err(|e| e.to_string())?,
                ))
            },
            move |res| {
                clear(&list);
                match res {
                    Err(e) => l.set_label(&e),
                    Ok((pct, streams)) => {
                        l.set_label("");
                        mixer(&list, &l, "Ana çıkış", "@DEFAULT_SINK@", pct, true);
                        for v in streams {
                            if let Some(index) = v["index"].as_u64() {
                                let name = v["properties"]["application.name"]
                                    .as_str()
                                    .unwrap_or("Uygulama");
                                let level = v["volume"]
                                    .as_object()
                                    .and_then(|v| v.values().next())
                                    .and_then(|v| v["value"].as_f64())
                                    .unwrap_or(65536.)
                                    / 655.36;
                                mixer(&list, &l, name, &index.to_string(), level, false)
                            }
                        }
                    }
                }
            },
        );
    })
    .emit_clicked();
    let c = card(p, "Mikrofon");
    let r = row(&c);
    let l = label(&c, "");
    let file = glib::user_config_dir().join("pipewire/pipewire.conf.d/90-boru-mic-denoise.conf");
    let b = tick(&r, "Gürültü engelleme", file.is_file());
    action(
        &r,
        &l,
        "PipeWire’ı yeniden başlat",
        &[
            "systemctl",
            "--user",
            "restart",
            "pipewire",
            "pipewire-pulse",
            "wireplumber",
        ],
    );
    b.connect_toggled(move |b| {
        show(
            &l,
            if b.is_active() {
                save(&file, include_bytes!("denoise.conf"))
            } else {
                fs::remove_file(&file)
                    .map(|_| "Devre dışı".into())
                    .map_err(|e| e.to_string())
            },
        )
    });
    let c = card(p, "Odak müziği");
    let r = row(&c);
    let file = config("lofi.json");
    let l = label(&c, "");
    let v = match read(&file, json!({})) {
        Ok(v) => v,
        Err(e) => return l.set_label(&e),
    };
    let b = tick(&r, "Etkin", v["enabled"] != false);
    let idle = number(
        &r,
        "Bekleme (sn)",
        5.,
        3600.,
        v["idle_seconds"].as_f64().unwrap_or(60.),
    );
    let vol = number(&r, "Ses %", 0., 100., v["volume"].as_f64().unwrap_or(28.));
    action(&r, &l, "Sonraki", &["boru-lofi-daemon", "--next"]);
    button(&r, "Kaydet", move || {
        show(
            &l,
            update(
                &file,
                json!({"enabled":b.is_active(),"idle_seconds":idle.value_as_int(),"volume":vol.value_as_int()}),
            ),
        )
    });
}
pub fn welcome(p: &Panel, win: &gtk::ApplicationWindow) {
    let c = card(p, "Börü OS’a hoş geldin");
    let l = label(&c, "Güç profilini seçip cihazlarını bağlayabilirsin.");
    let r = row(&c);
    action(&r, &l, "Dengeli", &["boru-power", "set", "balanced"]);
    action(&r, &l, "Turbo", &["boru-power", "set", "turbo"]);
    open(&r, &l, "BörüYüz", &["boru-face"]);
    open(&r, &l, "Telefon bağla", &["boru-kopru"]);
    let r = row(&c);
    open(&r, &l, "Uygulamalar", &["boru-apps"]);
    open(&r, &l, "Mağaza", &["boru-store"]);
    action(
        &r,
        &l,
        "Waydroid kur",
        &["pkexec", "waydroid", "init", "-s", "GAPPS"],
    );
    let win = win.downgrade();
    button(&c, "Tamamla", move || {
        let path = config("first-boot-pending");
        if path.exists() {
            if let Err(e) = fs::remove_file(path) {
                return l.set_label(&e.to_string());
            }
        }
        if let Some(w) = win.upgrade() {
            w.close()
        }
    })
    .add_css_class("boru-btn-primary");
}
pub fn face(p: &Panel) {
    let c = card(p, "Yüz tanıma");
    let r = row(&c);
    let l = label(&c, "Kamera kaydı bu kullanıcı için yapılır.");
    action(&r, &l, "Kameralar", &["boru-face", "devices"]);
    action(&r, &l, "Kayıtlar", &["boru-face", "list"]);
    action(&r, &l, "Yüz kaydet", &["boru-face", "enroll"]);
    action(&r, &l, "Doğrula", &["boru-face", "test"]);
    action(&r, &l, "Yapılandırma", &["boru-face", "config"]);
}
pub fn install(p: &Panel) {
    let c = card(p, "Diskler ve bölümler");
    let l = label(&c, "");
    l.add_css_class("boru-mono");
    action(
        &c,
        &l,
        "Diskleri yenile",
        &["lsblk", "-o", "PATH,SIZE,FSTYPE,LABEL,MOUNTPOINTS"],
    );
    task(&l, || {
        call(&["lsblk", "-o", "PATH,SIZE,FSTYPE,LABEL,MOUNTPOINTS"])
    });
    let c = card(p, "Kurulum önizlemesi");
    let mode = choice(&c, &["Tüm disk • Btrfs", "Çift önyükleme"]);
    let disk = entry(&c, "Hedef disk (/dev/…)");
    let efi = entry(&c, "Mevcut EFI bölümü");
    let root = entry(&c, "Yeni kök bölümü");
    let r = row(&c);
    let l = label(
        &c,
        "Önizleme diski değiştirmez. Kurulum için sihirbazda hedefi yeniden seçip onaylayın.",
    );
    open(
        &r,
        &l,
        "Kurulum sihirbazını aç",
        &["/usr/local/lib/boru-v1/boru-kur"],
    );
    button(&r, "Planı göster", move || {
        let (d, e, t) = (
            disk.text().to_string(),
            efi.text().to_string(),
            root.text().to_string(),
        );
        let dual = mode.selected() == 1;
        task(&l, move || {
            let raw = if dual {
                call(&[
                    &legacy("boru-kur"),
                    "--dry-run",
                    "--json",
                    "--mode",
                    "dual-boot",
                    "--efi-part",
                    &e,
                    "--root-part",
                    &t,
                ])?
            } else {
                call(&[&legacy("boru-kur"), "--dry-run", "--json", "--disk", &d])?
            };
            let v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            Ok(v["steps"]
                .as_array()
                .ok_or("Plan alınamadı")?
                .iter()
                .filter_map(|v| v["title"].as_str())
                .collect::<Vec<_>>()
                .join("\n"))
        })
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn proc_counters() {
        assert_eq!(
            memory("MemTotal: 1024 kB\nMemAvailable: 256 kB"),
            Some((768, 1024))
        );
        assert_eq!(cpu("cpu 10 0 5 80 5 0 0 0 4 0"), Some((100, 85)));
        assert_eq!(cpu("cpu 10"), None);
    }
}
