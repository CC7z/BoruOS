use super::*;
use boru_ui_rs::{copy_text_to_clipboard, send_text_to_borudrop};
fn lookup(query: &str, dict: &Value) -> String {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return "Bir kelime veya cümle girin.".into();
    }
    let tokens: Vec<_> = q.split(|c: char| !c.is_alphanumeric()).collect();
    let mut hits = vec![];
    if let Some(obj) = dict.as_object() {
        for (key, val) in obj {
            let k = key.to_lowercase();
            let text = val.as_str().unwrap_or("");
            let rank = if k == q {
                0
            } else if tokens.contains(&k.as_str()) {
                1
            } else if q.chars().count() > 1 && (k.contains(&q) || text.to_lowercase().contains(&q))
            {
                2
            } else {
                continue;
            };
            hits.push((rank, format!("{key}   ·   {text}")));
        }
    }
    hits.sort();
    if hits.is_empty() {
        return "Çevrimdışı sözlükte eşleşme yok.".into();
    }
    hits.into_iter()
        .take(8)
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn dictionary(p: &Panel, args: &[String]) {
    let c = card(p, "İngilizce ↔ Türkçe");
    let q = entry(&c, "Sözlükte ara");
    let r = row(&c);
    let out = label(&c, "");
    let dict = serde_json::from_str(include_str!(
        "../../../iso-profile/airootfs/usr/share/boru-os/sozluk/core-dict.json"
    ))
    .expect("sözlük");
    let l = out.clone();
    q.connect_changed(move |q| l.set_label(&lookup(&q.text(), &dict)));
    q.set_text(
        &args
            .iter()
            .filter(|x| x.as_str() != "--popup")
            .cloned()
            .collect::<Vec<_>>()
            .join(" "),
    );
    if args.iter().any(|x| x == "--popup") && q.text().is_empty() {
        let e = q.clone();
        background(
            || call(&["wl-paste", "--primary", "--no-newline"]),
            move |v| {
                if e.text().is_empty() {
                    e.set_text(&v.unwrap_or_default())
                }
            },
        );
    }
    for (name, pair) in [("Türkçeye çevir", "en|tr"), ("İngilizceye çevir", "tr|en")] {
        let e = q.clone();
        let l = out.clone();
        button(&r, name, move || {
            let s: String = e.text().chars().take(500).collect();
            if s.trim().is_empty() {
                return;
            }
            task(&l, move || {
                let raw = call(&[
                    "curl",
                    "-fsSG",
                    "--max-time",
                    "5",
                    "--data-urlencode",
                    &format!("q={s}"),
                    "--data-urlencode",
                    &format!("langpair={pair}"),
                    "https://api.mymemory.translated.net/get",
                ])?;
                let v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                v["responseData"]["translatedText"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or("Çeviri alınamadı".into())
            })
        })
        .set_tooltip_text(Some("Metni MyMemory hizmetine gönderir"));
    }
    button(&r, "Kopyala", move || out.clipboard().set_text(&out.text()));
    q.grab_focus();
}
fn decode(input: &str) -> Result<String> {
    let tmp = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let path = tmp.path().to_string_lossy();
    let file = match input {
        "--screen" => {
            let area = call(&["slurp"])?;
            call(&["grim", "-g", &area, &path])?;
            &*path
        }
        "--clipboard" => {
            let bytes = output(Command::new("wl-paste").args(["--type", "image/png"]))?;
            fs::write(tmp.path(), bytes).map_err(|e| e.to_string())?;
            &*path
        }
        other => other,
    };
    let file = fs::canonicalize(file).map_err(|e| e.to_string())?;
    let text = call(&["zbarimg", "--raw", "-q", &file.to_string_lossy()])?;
    if text.is_empty() {
        return Err("QR kod bulunamadı".into());
    }
    copy_text_to_clipboard(&text);
    let _ = send_text_to_borudrop(&text, "boru-qr");
    Ok(text)
}
pub fn qr(p: &Panel, args: &[String]) {
    let c = card(p, "QR kodu oku");
    let r = row(&c);
    let path = entry(&r, "Görsel dosyası");
    let actions = row(&c);
    let out = label(&c, "Okunan metin panoya ve BörüDrop’a gönderilir.");
    let msg = label(&c, "");
    let e = path.clone();
    button(&r, "Seç", move || {
        let e = e.clone();
        gtk::FileDialog::new().open(None::<&gtk::Window>, None::<&gio::Cancellable>, move |f| {
            if let Some(p) = f.ok().and_then(|v| v.path()) {
                e.set_text(&p.to_string_lossy());
                e.emit_activate()
            }
        });
    });
    let l = out.clone();
    path.connect_activate(move |e| {
        let file = e.text().to_string();
        task(&l, move || decode(&file))
    });
    if let Some(a) = args.first() {
        path.set_text(a);
        path.emit_activate()
    }
    button(&r, "Oku", move || path.emit_activate());
    for (name, src) in [("Ekrandan", "--screen"), ("Panodan", "--clipboard")] {
        let l = out.clone();
        button(&actions, name, move || task(&l, move || decode(src)));
    }
    button(&actions, "Bağlantıyı aç", move || {
        let s = out.text();
        show(
            &msg,
            if s.starts_with("https://") || s.starts_with("http://") {
                launch(&["boru-web", &s])
            } else if s.starts_with("borukopru://") {
                launch(&["boru-kopru", "--pair", &s])
            } else {
                Err("Desteklenen bir bağlantı yok".into())
            },
        )
    });
}
pub fn replay(p: &Panel) {
    let c = card(p, "Anlık tekrar");
    let r = row(&c);
    let l = label(&c, "");
    let path = config("golge.json");
    let cfg = match read(&path, json!({})) {
        Ok(v) => v,
        Err(e) => return l.set_label(&e),
    };
    let secs = number(
        &r,
        "Saniye",
        15.,
        300.,
        cfg["duration_seconds"].as_f64().unwrap_or(60.),
    );
    let fps = number(&r, "FPS", 30., 144., cfg["fps"].as_f64().unwrap_or(60.));
    let audio = tick(&r, "Sistem sesi", cfg["audio"].as_bool().unwrap_or(true));
    let msg = l.clone();
    button(&r, "Kaydet", move || {
        show(
            &msg,
            update(
                &path,
                json!({"duration_seconds":secs.value_as_int(),"fps":fps.value_as_int(),"audio":audio.is_active()}),
            ),
        )
    });
    let r = row(&c);
    open(&r, &l, "Başlat", &["boru-golged", "run"]);
    let msg = l.clone();
    button(&r, "Durdur", move || {
        task(&msg, || {
            let pid = fs::read_to_string(glib::user_runtime_dir().join("boru-golge/golged.pid"))
                .map_err(|_| "Etkin kayıt yok".to_owned())?;
            let id = pid.trim().parse::<u32>().map_err(|e| e.to_string())?;
            let args = fs::read(format!("/proc/{id}/cmdline")).map_err(|e| e.to_string())?;
            if id <= 1
                || !args
                    .split(|b| *b == 0)
                    .take(2)
                    .any(|a| a.ends_with(b"/boru-golged") || a == b"boru-golged")
            {
                return Err("Kayıt işlemi doğrulanamadı".into());
            }
            call(&["kill", "-TERM", pid.trim()])
        })
    });
    action(&r, &l, "Klibi kaydet", &["boru-golged", "save"]);
    action(&r, &l, "Durum", &["boru-golged", "status"]);
    let dir = std::env::var_os("BORU_GOLGE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| glib::home_dir().join("Videos/BoruGolge"));
    let clips = card(p, "Klipler");
    let list = column(&clips);
    let folder = dir.clone();
    button(&r, "Klasörü aç", move || {
        show(&l, launch(&["boru-files", &folder.to_string_lossy()]))
    });
    button(&r, "Yenile", move || {
        clear(&list);
        let mut files: Vec<_> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
            .collect();
        files.sort();
        if files.is_empty() {
            label(&list, "Henüz klip yok.");
        }
        for file in files.into_iter().rev() {
            let name = file.file_name().unwrap().to_string_lossy().to_string();
            let msg = label(&list, "");
            button(&list, &name, move || {
                show(&msg, launch(&["xdg-open", &file.to_string_lossy()]))
            });
        }
    })
    .emit_clicked();
}
fn rules_path() -> PathBuf {
    std::env::var_os("BORU_KISA_RULES")
        .map(PathBuf::from)
        .unwrap_or_else(|| config("kisa-rules.json"))
}
pub(super) fn change_list(path: &Path, change: impl FnOnce(&mut Vec<Value>)) -> Result<String> {
    let mut v = read(path, json!([]))?;
    change(v.as_array_mut().unwrap());
    save(path, v.to_string().as_bytes())
}
fn render_list(list: &Panel, path: PathBuf, rule: bool) {
    clear(list);
    let data = match read(&path, json!([])) {
        Ok(v) => v,
        Err(e) => {
            label(list, &e);
            return;
        }
    };
    let items = data.as_array().unwrap();
    if items.is_empty() {
        label(list, "Henüz kayıt yok.");
    }
    for item in items {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let c = card(list, item["name"].as_str().unwrap_or(id));
        let r = row(&c);
        label(
            &r,
            &if rule {
                format!(
                    "{} · {} → {}",
                    if item["enabled"] == true {
                        "Açık"
                    } else {
                        "Kapalı"
                    },
                    item["trigger"]["type"],
                    item["actions"][0]["type"]
                )
            } else {
                item["command"].as_str().unwrap_or("").to_string()
            },
        );
        let l = label(&c, "");
        let msg = l.clone();
        let key = id.to_owned();
        button(&r, "Çalıştır", move || {
            show(
                &msg,
                if rule {
                    launch(&["boru-kisad", "--trigger", &key])
                } else {
                    launch(&["boru-game", "launch", &key])
                },
            )
        });
        for (name, remove) in [("Aç / kapat", false), ("Sil", true)] {
            if !remove && !rule {
                continue;
            }
            let list = list.downgrade();
            let path = path.clone();
            let id = id.to_owned();
            let l = l.clone();
            button(&r, name, move || {
                let res = change_list(&path, |items| {
                    if remove {
                        items.retain(|v| v["id"] != id)
                    } else if let Some(v) = items.iter_mut().find(|v| v["id"] == id) {
                        v["enabled"] = json!(v["enabled"] != true)
                    }
                });
                if res.is_err() {
                    show(&l, res)
                } else if let Some(list) = list.upgrade() {
                    render_list(&list, path.clone(), rule)
                }
            });
        }
    }
}
pub fn rules(p: &Panel) {
    const TRIG: [&str; 7] = [
        "hypr_window_open",
        "hypr_window_close",
        "power_state",
        "folder_watch",
        "network_device",
        "timer",
        "hotkey",
    ];
    const ACT: [&str; 7] = [
        "power_set",
        "node_ctrl",
        "vault_run",
        "hypr_dispatch",
        "borudrop_add",
        "shell_cmd",
        "notify",
    ];
    let c = card(p, "Yeni otomasyon");
    let name = entry(&c, "Kural adı");
    let r = row(&c);
    let t = choice(
        &r,
        &[
            "Pencere açıldı",
            "Pencere kapandı",
            "Güç değişti",
            "Klasör",
            "Ağ",
            "Zamanlayıcı",
            "Elle",
        ],
    );
    let m = entry(&r, "Koşul");
    let r = row(&c);
    let a = choice(
        &r,
        &[
            "Güç profili",
            "Sunucu",
            "Kasa",
            "Pencere",
            "BörüDrop",
            "Kabuk komutu",
            "Bildirim",
        ],
    );
    let arg = entry(&r, "Eylem argümanı");
    let r = row(&c);
    let l = label(&c, "");
    open(&r, &l, "Servisi başlat", &["boru-kisad"]);
    let log = glib::user_data_dir().join("boru-kisa/events.log");
    let msg = l.clone();
    button(&r, "Günlük", move || {
        show(&msg, call(&["tail", "-n", "25", &log.to_string_lossy()]))
    });
    let list = column(p);
    render_list(&list, rules_path(), true);
    button(&r, "Kural ekle", move || {
        if name.text().trim().is_empty() || arg.text().trim().is_empty() {
            return l.set_label("Ad ve eylem argümanı gerekli.");
        }
        let v = json!({"name":name.text().as_str(),"id":glib::uuid_string_random().as_str(),"enabled":true,"trigger":{"type":TRIG[t.selected() as usize],"match":m.text().as_str()},"actions":[{"type":ACT[a.selected() as usize],"arg":arg.text().as_str()}]});
        show(&l, change_list(&rules_path(), |items| items.push(v)));
        render_list(&list, rules_path(), true)
    });
}

fn profile_path() -> PathBuf {
    std::env::var_os("BORU_GAME_PROFILES")
        .map(PathBuf::from)
        .unwrap_or_else(|| config("game-profiles.json"))
}
fn hud_path() -> PathBuf {
    glib::user_config_dir().join("MangoHud/MangoHud.conf")
}
fn hud() -> String {
    fs::read_to_string(hud_path()).unwrap_or_else(|_| {
        include_str!("../../../iso-profile/airootfs/etc/boru-os/mangohud/MangoHud.conf").into()
    })
}
fn enabled(h: &str) -> bool {
    !h.lines().any(|s| s.trim() == "no_display")
}
fn toggle(h: &str, on: bool) -> String {
    let mut s = h
        .lines()
        .filter(|s| s.trim() != "no_display")
        .collect::<Vec<_>>()
        .join("\n");
    s.push('\n');
    if !on {
        s.push_str("no_display\n")
    }
    s
}
pub fn game_cli(args: &[String]) -> Result<i32> {
    let h = hud();
    if args[0] == "hud" {
        match args.get(1).map(String::as_str) {
            Some("status") => {
                let mut cfg = json!({"enabled":enabled(&h)});
                for line in h.lines() {
                    if let Some((k, v)) = line.trim().split_once('=') {
                        match k {
                            "position" => cfg["position"] = json!(v),
                            "toggle_hud" => cfg["toggle_key"] = json!(v),
                            "font_size" => cfg["font_size"] = json!(v.parse::<i32>().unwrap_or(16)),
                            "background_alpha" => {
                                cfg["opacity"] = json!(v.parse::<f64>().unwrap_or(0.82))
                            }
                            _ => (),
                        }
                    }
                }
                println!("{cfg}")
            }
            Some("on" | "off") => {
                save(&hud_path(), toggle(&h, args[1] == "on").as_bytes())?;
            }
            _ => return Err("hud on|off|status".into()),
        }
        return Ok(0);
    }
    if args[0] != "launch" || args.len() < 2 {
        return Err("launch PROFİL [-- KOMUT]".into());
    }
    let profiles = read(&profile_path(), json!([]))?;
    let v = profiles
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == args[1] || v["id"] == args[1])
        .unwrap_or(&Value::Null);
    let mut parts: Vec<_> = args[2..].iter().map(std::ffi::OsString::from).collect();
    if parts.first().is_some_and(|a| a == "--") {
        parts.remove(0);
    }
    if parts.is_empty() {
        parts = glib::shell_parse_argv(v["command"].as_str().unwrap_or(""))
            .map_err(|e| e.to_string())?;
    }
    if parts.is_empty() {
        return Err("Komut gerekli".into());
    }
    let mut cmd = if enabled(&h) && v["mangohud"] != false {
        let mut cmd = Command::new("mangohud");
        cmd.args(parts).env("MANGOHUD", "1");
        cmd
    } else {
        let mut cmd = Command::new(&parts[0]);
        cmd.args(&parts[1..]);
        cmd
    };
    if v["fsr_enabled"] == true {
        cmd.env("WINE_FULLSCREEN_FSR", "1").env(
            "WINE_FULLSCREEN_FSR_STRENGTH",
            v["fsr_strength"].as_u64().unwrap_or(2).to_string(),
        );
    }
    if let Some(n) = v["fps_limit"].as_u64().filter(|n| *n > 0) {
        cmd.env("DXVK_FRAME_RATE", n.to_string())
            .env("MANGOHUD_CONFIG", format!("read_cfg,fps_limit={n}"));
    }
    if let Some(extra) = v["extra_env"].as_str().filter(|s| !s.trim().is_empty()) {
        for t in glib::shell_parse_argv(extra).map_err(|e| e.to_string())? {
            if let Some((key, val)) = t.to_string_lossy().split_once('=') {
                cmd.env(key, val);
            }
        }
    }
    let previous = if v["auto_turbo"] != false {
        call(&["boru-power", "status", "--json"])
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v["profile"].as_str().map(String::from))
    } else {
        None
    };
    let restore = previous
        .filter(|s| s != "turbo")
        .filter(|_| call(&["boru-power", "set", "turbo"]).is_ok());
    let result = cmd.status();
    if let Some(old) = restore {
        call(&["boru-power", "set", &old])?;
    }
    result
        .map(|s| s.code().unwrap_or(1))
        .map_err(|e| e.to_string())
}
pub fn game(p: &Panel) {
    let c = card(p, "MangoHud");
    let r = row(&c);
    let h = hud();
    let on = tick(&r, "Performans göstergesi", enabled(&h));
    const POS: [&str; 4] = ["top-left", "top-right", "bottom-left", "bottom-right"];
    let pos = choice(&r, &["Sol üst", "Sağ üst", "Sol alt", "Sağ alt"]);
    pos.set_selected(
        POS.iter()
            .position(|&k| h.contains(&format!("position={k}")))
            .unwrap_or(0) as u32,
    );
    let get = |key: &str| {
        h.lines()
            .find_map(|l| l.strip_prefix(key)?.parse::<f64>().ok())
    };
    let size = number(&r, "Yazı", 12., 28., get("font_size=").unwrap_or(16.));
    let opacity = number(
        &r,
        "Opaklık %",
        0.,
        100.,
        get("background_alpha=").unwrap_or(0.82) * 100.,
    );
    let l = label(&c, "");
    button(&r, "Uygula", move || {
        let mut data = toggle(&hud(), on.is_active())
            .lines()
            .filter(|s| {
                !["position=", "font_size=", "background_alpha="]
                    .iter()
                    .any(|k| s.starts_with(k))
            })
            .collect::<Vec<_>>()
            .join("\n");
        data.push_str(&format!(
            "\nposition={}\nfont_size={}\nbackground_alpha={:.2}\n",
            POS[pos.selected() as usize],
            size.value_as_int(),
            opacity.value() / 100.
        ));
        show(&l, save(&hud_path(), data.as_bytes()))
    });
    let c = card(p, "Oyun profili");
    let r = row(&c);
    let n = entry(&r, "Ad");
    let cmd = entry(&r, "Başlatma komutu");
    let extra = entry(&r, "Ortam (ANAHTAR=değer)");
    let r = row(&c);
    let fps = number(&r, "FPS sınırı", 0., 500., 0.);
    let fsr = tick(&r, "FSR", false);
    let turbo = tick(&r, "Turbo", true);
    let hud = tick(&r, "HUD", true);
    let l = label(&c, "");
    let list = column(p);
    render_list(&list, profile_path(), false);
    button(&r, "Ekle", move || {
        if n.text().trim().is_empty() || glib::shell_parse_argv(cmd.text()).is_err() {
            return l.set_label("Ad ve geçerli komut gerekli.");
        }
        let v = json!({"id":glib::uuid_string_random().as_str(),"name":n.text().as_str(),"command":cmd.text().as_str(),"extra_env":extra.text().as_str(),"fps_limit":fps.value_as_int(),"fsr_enabled":fsr.is_active(),"auto_turbo":turbo.is_active(),"mangohud":hud.is_active()});
        show(&l, change_list(&profile_path(), |items| items.push(v)));
        render_list(&list, profile_path(), false)
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_and_exact() {
        let d = json!({"file":"dosya","files":"dosyalar"});
        assert!(lookup("FILE", &d).starts_with("file "));
        assert!(lookup("dosya", &d).contains("files"));
        assert_eq!(lookup("file file", &d).lines().count(), 1);
    }
    #[test]
    fn hud_round_trip() {
        let h = "fps\nposition=top-left\n";
        assert_eq!(toggle(&toggle(h, false), true), h);
        assert!(!enabled(&toggle(h, false)));
    }
    #[test]
    fn invalid_config_preserved() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        fs::write(tmp.path(), "broken").unwrap();
        assert!(change_list(tmp.path(), |_| {}).is_err());
        assert_eq!(fs::read_to_string(tmp.path()).unwrap(), "broken");
    }
}
