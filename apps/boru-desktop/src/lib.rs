use boru_ui_rs::{BoruWindowShell, ThemeController};
use gtk4::{self as gtk, gio, glib, prelude::*, Box as Panel, Button, Entry, Label, Orientation};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
mod bridge;
mod canvas;
mod library;
mod system;
mod tools;
type Result<T> = std::result::Result<T, String>;

fn config(file: &str) -> PathBuf {
    glib::user_config_dir().join("boru-os").join(file)
}
fn read(path: &Path, default: Value) -> Result<Value> {
    match fs::read(path) {
        Ok(bytes) => {
            let val: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if (val.is_array() && default.is_array()) || (val.is_object() && default.is_object()) {
                Ok(val)
            } else {
                Err("Beklenmeyen dosya biçimi".into())
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(default),
        Err(e) => Err(e.to_string()),
    }
}
fn save(path: &Path, data: &[u8]) -> Result<String> {
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let dir = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(data)?;
        tmp.persist(path)?;
        Ok(())
    };
    write().map_err(|e| e.to_string())?;
    Ok("Kaydedildi".into())
}
fn update(path: &Path, changes: Value) -> Result<String> {
    let mut data = read(path, json!({}))?;
    for (k, v) in changes.as_object().unwrap() {
        data[k] = v.clone();
    }
    save(path, data.to_string().as_bytes())
}
fn output(cmd: &mut Command) -> Result<Vec<u8>> {
    let out = cmd
        .output()
        .map_err(|e| format!("{} • {e}", cmd.get_program().to_string_lossy()))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let mut msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if msg.is_empty() {
            msg = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        }
        Err(if msg.is_empty() {
            format!("İşlem başarısız ({})", out.status)
        } else {
            msg
        })
    }
}
fn call(args: &[&str]) -> Result<String> {
    let bytes = output(Command::new(args[0]).args(&args[1..]))?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}
fn launch(args: &[&str]) -> Result<String> {
    let program = args[0]
        .strip_prefix("/usr/local/lib/boru-v1/")
        .map(legacy)
        .unwrap_or_else(|| args[0].to_string());
    let mut child = Command::new(program)
        .args(&args[1..])
        .spawn()
        .map_err(|e| format!("{} • {e}", args[0]))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok("Başlatıldı".into())
}
fn background<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
    done: impl FnOnce(Result<T>) + 'static,
) {
    glib::spawn_future_local(async move {
        done(
            gio::spawn_blocking(job)
                .await
                .unwrap_or_else(|_| Err("Görev tamamlanamadı".into())),
        )
    });
}
fn row(parent: &Panel) -> Panel {
    let p = Panel::new(Orientation::Horizontal, 10);
    parent.append(&p);
    p
}
fn column(parent: &Panel) -> Panel {
    let p = Panel::new(Orientation::Vertical, 10);
    parent.append(&p);
    p
}
fn clear(p: &Panel) {
    while let Some(w) = p.first_child() {
        p.remove(&w)
    }
}
fn label(parent: &Panel, text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_wrap(true);
    l.set_xalign(0.);
    l.set_selectable(true);
    l.set_hexpand(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    parent.append(&l);
    l
}
fn card(parent: &Panel, title: &str) -> Panel {
    let p = column(parent);
    p.add_css_class("boru-card");
    let heading = label(&p, title);
    heading.set_selectable(false);
    heading.add_css_class("boru-heading");
    p
}
fn entry(parent: &Panel, hint: &str) -> Entry {
    let e = Entry::builder()
        .placeholder_text(hint)
        .hexpand(true)
        .build();
    parent.append(&e);
    e
}
fn tick(parent: &Panel, name: &str, state: bool) -> gtk::CheckButton {
    let c = gtk::CheckButton::with_label(name);
    c.set_active(state);
    parent.append(&c);
    c
}
fn choice(parent: &Panel, items: &[&str]) -> gtk::DropDown {
    let d = gtk::DropDown::from_strings(items);
    parent.append(&d);
    d
}
fn number(parent: &Panel, name: &str, min: f64, max: f64, val: f64) -> gtk::SpinButton {
    label(parent, name);
    let s = gtk::SpinButton::with_range(min, max, 1.);
    s.set_value(val);
    parent.append(&s);
    s
}
fn button(p: &Panel, title: &str, f: impl Fn() + 'static) -> Button {
    let b = Button::with_label(title);
    b.add_css_class("boru-btn");
    b.connect_clicked(move |_| f());
    p.append(&b);
    b
}
fn show(l: &Label, result: Result<String>) {
    l.remove_css_class("boru-danger-text");
    match result {
        Err(e) => {
            l.add_css_class("boru-danger-text");
            l.set_label(&e)
        }
        Ok(s) => l.set_label(if s.is_empty() { "Tamamlandı" } else { &s }),
    }
}
fn task(l: &Label, f: impl FnOnce() -> Result<String> + Send + 'static) {
    l.set_label("İşleniyor…");
    let l = l.clone();
    background(f, move |r| show(&l, r))
}
fn action(p: &Panel, l: &Label, title: &str, args: &'static [&'static str]) {
    let l = l.clone();
    button(p, title, move || task(&l, move || call(args)));
}
fn open(p: &Panel, l: &Label, title: &str, args: &'static [&'static str]) {
    let l = l.clone();
    button(p, title, move || show(&l, launch(args)));
}
fn legacy(name: &str) -> String {
    let installed = format!("/usr/local/lib/boru-v1/{name}");
    #[cfg(debug_assertions)]
    if !Path::new(&installed).is_file() {
        // Allow a developer to run an uninstalled checkout without modifying /usr.
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../iso-profile/airootfs/usr/local/bin")
            .join(name);
        if source.is_file() {
            return source.to_string_lossy().into_owned();
        }
    }
    installed
}
fn app_id(name: &str) -> String {
    format!(
        "org.boruos.{}",
        name.trim_start_matches("boru-").replace('-', "")
    )
}
pub fn run(name: &'static str) {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let first = args.first().map(String::as_str).unwrap_or("");
    if first == "--check" {
        let app_id = app_id(name);
        assert!(gio::Application::id_is_valid(&app_id));
        for mode in ["light", "dark"] {
            let css = boru_ui_rs::build_gtk4_css(mode);
            assert!(css.contains(".boru-sheet") && css.contains(".boru-titlebar"));
        }
        if matches!(name, "boru-apps" | "boru-kur" | "boru-face" | "boru-store") {
            match call(&[&legacy(name), "--check"]) {
                Ok(report) => println!("{report}"),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1)
                }
            }
        }
        println!("{app_id} • GTK4 • {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if matches!(first, "--help" | "-h")
        && !matches!(name, "boru-apps" | "boru-kur" | "boru-face" | "boru-store")
    {
        let usage = match name {
            "boru-qr" => "[--screen | GÖRSEL]",
            "boru-sozluk" => "[--popup] [METİN]",
            "boru-kalem" => "[GÖRSEL]",
            "boru-game" => "[hud on|off|status | launch PROFİL [-- KOMUT]]",
            "boru-kopru" => "[--pair URI]",
            "boru-hosgeldin" => "[--if-first-boot]",
            _ => "",
        };
        println!("{name} {usage} [--check]");
        return;
    }
    if name == "boru-hosgeldin"
        && first == "--if-first-boot"
        && !config("first-boot-pending").exists()
    {
        return;
    }
    if name == "boru-game" && !first.is_empty() {
        std::process::exit(tools::game_cli(&args).unwrap_or_else(|e| {
            eprintln!("{e}");
            1
        }))
    }
    if !first.is_empty()
        && (matches!(name, "boru-face" | "boru-apps" | "boru-kur")
            || (name == "boru-store" && first != "--tab"))
    {
        use std::os::unix::process::CommandExt;
        let err = Command::new(legacy(name)).args(&args).exec();
        eprintln!("{err}");
        std::process::exit(1)
    }
    glib::set_prgname(Some(app_id(name)));
    let app = gtk::Application::builder()
        .application_id(app_id(name))
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        let _theme = ThemeController::install();
        if name == "boru-kopru-overlay" {
            canvas::overlay(app);
            return;
        }
        let title = match name {
            "boru-qr" => "BörüQR",
            "boru-sozluk" => "BörüSözlük",
            "boru-kalem" => "BörüKalem",
            "boru-kisa" => "BörüKısa",
            "boru-golge" => "Gölge",
            "boru-game" => "BörüGame",
            "boru-kopru" => "BörüKöprü",
            "boru-nabiz" => "Sistem Nabız",
            "boru-yedek" => "BörüYedek",
            "boru-sounds" => "BörüSounds",
            "boru-hosgeldin" => "BörüHoşgeldin",
            "boru-kur" => "BörüKur",
            "boru-face" => "BörüYüz",
            "boru-store" => "BörüStore",
            "boru-apps" => "BörüApps",
            "boru-case" => "BörüCase",
            "boru-serv" => "BörüServ",
            _ => unreachable!(),
        };
        let small = name == "boru-sozluk" && args.iter().any(|a| a == "--popup");
        let shell = BoruWindowShell::new(
            app,
            title,
            "",
            if small { 560 } else { 920 },
            if small { 330 } else { 680 },
            true,
        );
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hexpand(true)
            .build();
        let body = Panel::new(Orientation::Vertical, 20);
        body.add_css_class("boru-sheet");
        body.add_css_class("boru-utilities");
        for set in [
            Panel::set_margin_start,
            Panel::set_margin_end,
            Panel::set_margin_top,
            Panel::set_margin_bottom,
        ] {
            set(&body, 10)
        }
        scroll.set_child(Some(&body));
        shell.set_body(&scroll);
        match name {
            "boru-qr" => tools::qr(&body, &args),
            "boru-sozluk" => tools::dictionary(&body, &args),
            "boru-kalem" => canvas::draw(&body, &args),
            "boru-kisa" => tools::rules(&body),
            "boru-golge" => tools::replay(&body),
            "boru-game" => tools::game(&body),
            "boru-kopru" => bridge::panel(&body, &args),
            "boru-nabiz" => system::monitor(&body),
            "boru-yedek" => system::backup(&body),
            "boru-sounds" => system::sound(&body),
            "boru-hosgeldin" => system::welcome(&body, &shell.window),
            "boru-kur" => system::install(&body),
            "boru-face" => system::face(&body),
            "boru-store" => library::store(&body, &args),
            "boru-apps" => library::apps(&body),
            "boru-case" => library::case(&body),
            "boru-serv" => library::server(&body),
            _ => unreachable!(),
        }
        shell.present();
    });
    app.run_with_args(&[name]);
}
