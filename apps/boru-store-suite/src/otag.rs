//! Full-screen launcher. Hiding is a presentation preference, not an OS access control.
use crate::{apps_ui::*, catalog, http_cache::config_dir, store_ui::clear_flowbox};
use argon2::{password_hash::SaltString, Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use gtk4::{
    gdk, glib, prelude::*, Align, Application, ApplicationWindow, Box as Row, Button, DropDown,
    Entry, FlowBox, Image, Label, Orientation::*, ScrolledWindow,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    rc::Rc,
};
use zeroize::Zeroizing;

#[derive(Default, Clone, Serialize, Deserialize)]
struct Hidden {
    hash: String,
    ids: BTreeSet<String>,
}

impl Hidden {
    fn read() -> Result<Self, String> {
        match fs::read(config_dir().join("otag.json")) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|_| "Gizlilik ayarları okunamadı".into())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn save(&self) -> Result<(), String> {
        let dir = config_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let tmp = dir.join(format!(".otag-{}", rand::random::<u64>()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        let result = file
            .write_all(&serde_json::to_vec(self).map_err(|e| e.to_string())?)
            .and_then(|_| file.sync_all())
            .and_then(|_| fs::rename(&tmp, dir.join("otag.json")));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.map_err(|e| e.to_string())
    }
    fn authorize(&mut self, password: &str, creating: bool) -> Result<(), String> {
        if self.hash.is_empty() && creating {
            if password.chars().count() < 6 {
                return Err("En az 6 karakter kullanın".into());
            }
            let salt = SaltString::generate(&mut rand::rngs::OsRng);
            self.hash = Argon2::default()
                .hash_password(password.as_bytes(), &salt)
                .map_err(|e| e.to_string())?
                .to_string();
            return Ok(());
        }
        let hash = PasswordHash::new(&self.hash).map_err(|_| "Parola ayarlanmamış")?;
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .map_err(|_| "Parola yanlış".into())
    }
}

pub fn visible_library() -> Vec<LibraryEntry> {
    let Ok(hidden) = Hidden::read() else {
        return Vec::new();
    };
    collect_unified_library(true, None, None, None, None)
        .into_iter()
        .filter(|e| !hidden.ids.contains(&e.id))
        .collect()
}

#[derive(Clone)]
struct Launcher {
    window: ApplicationWindow,
    search: Entry,
    grid: FlowBox,
    filter: DropDown,
    sort: DropDown,
    message: Label,
    items: Rc<RefCell<Vec<LibraryEntry>>>,
    hidden: Rc<RefCell<Hidden>>,
    unlocked: Rc<Cell<bool>>,
    pending: Rc<RefCell<Option<String>>>,
}

fn folded(s: &str) -> String {
    s.replace('İ', "i").replace('I', "ı").to_lowercase()
}

impl Launcher {
    fn secret(&self, id: Option<String>) {
        let first = self.hidden.borrow().hash.is_empty();
        self.pending.replace(id);
        self.search.set_visibility(false);
        self.search.set_input_purpose(gtk4::InputPurpose::Password);
        self.search.set_placeholder_text(Some(if first {
            "Yeni parola · en az 6 karakter"
        } else {
            "Parolayı girip Enter’a basın"
        }));
        self.search.set_text("");
        self.message.set_label("İptal için Esc");
        self.search.grab_focus();
    }
    fn reset(&self, unlocked: bool) {
        self.unlocked.set(unlocked);
        self.pending.replace(None);
        self.search.set_text("");
        self.search.set_visibility(true);
        self.search.set_input_purpose(gtk4::InputPurpose::FreeForm);
        self.search.set_placeholder_text(Some(if unlocked {
            "Gizli uygulamalarda ara"
        } else {
            "Uygulama ara"
        }));
        self.filter.set_selected(0);
        self.render();
    }
    fn submit(&self) {
        let mut hidden = self.hidden.borrow().clone();
        if !self.search.is_editable()
            || self.unlocked.get()
            || (hidden.hash.is_empty() && self.pending.borrow().is_none())
        {
            return;
        }
        let password = Zeroizing::new(self.search.text().to_string());
        let id = self.pending.borrow().clone();
        let opening = id.is_none();
        self.search.set_text("");
        self.search.set_editable(false);
        self.grid.set_sensitive(false);
        let ctx = self.clone();
        spawn_bg(
            move || {
                hidden.authorize(&password, !opening)?;
                if let Some(id) = id {
                    hidden.ids.insert(id);
                    hidden.save()?;
                }
                Ok::<_, String>(hidden)
            },
            move |result| {
                ctx.search.set_editable(true);
                ctx.grid.set_sensitive(true);
                match result {
                    Ok(data) => {
                        ctx.hidden.replace(data);
                        ctx.reset(opening);
                    }
                    Err(e) => ctx.message.set_label(&e),
                }
                ctx.search.grab_focus();
            },
        );
    }
    fn render(&self) {
        if !EntryExt::is_visible(&self.search) {
            return;
        }
        clear_flowbox(&self.grid);
        let query = folded(&self.search.text());
        let unlocked = self.unlocked.get();
        let hidden = self.hidden.borrow();
        let items = self.items.borrow();
        let mut shown: Vec<_> = items
            .iter()
            .filter(|e| {
                hidden.ids.contains(&e.id) == unlocked
                    && folded(&e.name).contains(&query)
                    && match self.filter.selected() {
                        1 => e.kind != "game",
                        2 => e.kind == "game",
                        3 => e.source == "android",
                        4 => e.source == "boruwin",
                        _ => true,
                    }
            })
            .collect();
        shown.sort_by_cached_key(|e| folded(&e.name));
        match self.sort.selected() {
            1 => shown.reverse(),
            2 => shown.sort_by_key(|e| std::cmp::Reverse(e.launch_count)),
            3 => shown.sort_by_key(|e| std::cmp::Reverse(e.last_played_at.clone())),
            _ => {}
        }
        self.message.set_label(if shown.is_empty() {
            "Uygulama bulunamadı"
        } else if unlocked {
            "Gizli uygulamalar · Kilitlemek için Esc"
        } else {
            ""
        });
        for e in shown {
            let tile = Button::new();
            tile.add_css_class("tile");
            tile.set_has_frame(false);
            let col = Row::new(Vertical, 12);
            let icon = if e.icon.is_empty() {
                e.package_name.as_deref().unwrap_or("")
            } else {
                &e.icon
            };
            let theme = gtk4::IconTheme::for_display(&WidgetExt::display(&self.window));
            let bundled =
                Path::new("/usr/share/icons/BoruOS/scalable/apps").join(format!("{icon}.svg"));
            let image = if icon.starts_with("boru-") && !icon.contains('/') && bundled.is_file() {
                Image::from_file(bundled)
            } else if Path::new(icon).is_absolute() {
                Image::from_file(icon)
            } else if theme.has_icon(icon) {
                Image::from_icon_name(icon)
            } else {
                Image::from_icon_name(if e.kind == "game" {
                    "applications-games"
                } else {
                    "application-x-executable"
                })
            };
            image.set_pixel_size(68);
            col.append(&image);
            let title = Label::new(Some(&e.name));
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            title.set_width_chars(13);
            title.set_max_width_chars(16);
            col.append(&title);
            tile.set_child(Some(&col));
            tile.set_tooltip_text(Some(&e.name));
            let entry = e.clone();
            let ctx = self.clone();
            tile.connect_clicked(move |_| {
                let proton = catalog::load_default_proton(None);
                let path = (!proton.proton_path.is_empty()).then_some(proton.proton_path.as_str());
                let plan = build_launch_plan(&entry, None, None, path);
                match execute_launch_plan(&entry, &plan) {
                    Ok(_) => ctx.window.close(),
                    Err(e) => ctx.message.set_label(&e),
                }
            });
            let gesture = gtk4::GestureClick::new();
            gesture.set_button(3);
            let ctx = self.clone();
            let id = e.id.clone();
            gesture.connect_pressed(move |g, _, _, _| {
                let pop = gtk4::Popover::new();
                pop.set_parent(&g.widget().unwrap());
                pop.connect_closed(|p| p.unparent());
                let action = Button::with_label(if unlocked {
                    "Gizlemeyi kaldır"
                } else {
                    "Gizle"
                });
                let id = id.clone();
                let ctx = ctx.clone();
                let weak = pop.downgrade();
                action.connect_clicked(move |_| {
                    if let Some(p) = weak.upgrade() {
                        p.popdown();
                    }
                    if unlocked {
                        let mut h = ctx.hidden.borrow().clone();
                        h.ids.remove(&id);
                        match h.save() {
                            Ok(()) => {
                                ctx.hidden.replace(h);
                                ctx.render();
                            }
                            Err(e) => ctx.message.set_label(&e),
                        }
                    } else {
                        ctx.secret(Some(id.clone()));
                    }
                });
                pop.set_child(Some(&action));
                pop.popup();
            });
            tile.add_controller(gesture);
            self.grid.insert(&tile, -1);
        }
    }
}

pub fn present(app: &Application) {
    let _theme = boru_ui_rs::ThemeController::install();
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Otağ")
        .decorated(false)
        .default_width(1200)
        .default_height(800)
        .build();
    window.add_css_class("boru-window");
    window.add_css_class("otag");
    let root = Row::new(Vertical, 12);
    root.set_margin_top(44);
    root.set_margin_start(60);
    root.set_margin_end(60);
    let bar = Row::new(Horizontal, 10);
    bar.add_css_class("controls");
    bar.set_halign(Align::Center);
    let search = Entry::new();
    search.set_width_chars(26);
    search.set_placeholder_text(Some("Uygulama ara"));
    search.set_enable_undo(false);
    let lock = Button::from_icon_name("changes-prevent-symbolic");
    lock.set_tooltip_text(Some("Parolayla ara / kilitle"));
    let filter = DropDown::from_strings(&["Tümü", "Uygulamalar", "Oyunlar", "Android", "Windows"]);
    let sort = DropDown::from_strings(&["A–Z", "Z–A", "Sık kullanılan", "Son açılan"]);
    let close = Button::from_icon_name("window-close-symbolic");
    bar.append(&search);
    bar.append(&lock);
    bar.append(&Label::new(Some("Filtrele")));
    bar.append(&filter);
    bar.append(&Label::new(Some("Sırala")));
    bar.append(&sort);
    bar.append(&close);
    root.append(&bar);
    let message = Label::new(Some("Uygulamalar yükleniyor…"));
    root.append(&message);
    let scroll = ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_vexpand(true);
    let grid = FlowBox::new();
    grid.set_homogeneous(true);
    grid.set_selection_mode(gtk4::SelectionMode::None);
    grid.set_valign(Align::Start);
    grid.set_column_spacing(16);
    grid.set_row_spacing(14);
    scroll.set_child(Some(&grid));
    root.append(&scroll);
    window.set_child(Some(&root));
    close.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    let keys = gtk4::EventControllerKey::new();
    window.add_controller(keys.clone());
    window.fullscreen();
    window.present();
    search.grab_focus();
    let hidden = match Hidden::read() {
        Ok(h) => h,
        Err(e) => {
            message.set_label(&e);
            return;
        }
    };
    let ctx = Launcher {
        window,
        search,
        grid,
        filter,
        sort,
        message,
        hidden: Rc::new(RefCell::new(hidden)),
        items: Default::default(),
        unlocked: Default::default(),
        pending: Default::default(),
    };
    let c = ctx.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            if !EntryExt::is_visible(&c.search) || c.unlocked.get() {
                c.reset(false);
            } else {
                c.window.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    let c = ctx.clone();
    lock.connect_clicked(move |_| {
        if c.unlocked.get() || !EntryExt::is_visible(&c.search) {
            c.reset(false)
        } else if !c.hidden.borrow().hash.is_empty() {
            c.secret(None)
        } else {
            c.message
                .set_label("Gizlemek için bir uygulamaya sağ tıklayın")
        }
    });
    let c = ctx.clone();
    ctx.search.connect_changed(move |_| c.render());
    let c = ctx.clone();
    ctx.search.connect_activate(move |_| c.submit());
    for dd in [&ctx.filter, &ctx.sort] {
        let c = ctx.clone();
        dd.connect_selected_notify(move |_| c.render());
    }
    spawn_bg(
        || collect_unified_library(true, None, None, None, None),
        move |items| {
            ctx.items.replace(items);
            ctx.render();
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hiding_requires_a_password_and_rejects_the_wrong_one() {
        let mut h = Hidden::default();
        assert!(h.authorize("short", true).is_err());
        h.authorize("demo-12345", true).unwrap();
        assert!(!h.hash.contains("demo-12345"));
        assert!(h.authorize("incorrect", false).is_err());
        h.authorize("demo-12345", false).unwrap();
    }
}
