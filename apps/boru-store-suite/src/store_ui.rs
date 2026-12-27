//! BörüStore v2.0 GTK4 UI (`boru-ui-rs` BoruWindowShell + 20px floating sheet + connected sidebar)
//! and complete CLI subcommands (`maintain`, `daemon`, `search`, `apps`, `protondb`, `proton`, `--check`, `--help`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use boru_ui_rs::{
    format_bytes, get_active_theme, load_palette, spawn_detached, BoruWindowShell, ThemeController,
};
use gtk4::gdk;
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, Button, CssProvider, Entry, FlowBox, Label, Orientation,
    Overflow, Picture, PolicyType, ScrolledWindow, SelectionMode, Stack, StackTransitionType,
    Switch,
};

use crate::catalog::{
    self, ArtCraftApp, CatalogApp, InstalledProton, ProtonRelease, APP_CATEGORIES, APP_SOURCES,
};
use crate::games::{
    self, GameCard, WatchlistItem, GAME_STORES, PROTON_FILTERS,
};
use crate::http_cache::{
    self, default_fx_rates, fetch_fx_rates_try, fetch_image_cached, format_try,
    render_fallback_logo_svg, validate_https_url, FxRatesInfo,
};
use crate::maintainer::{
    self, MaintConfig, MaintenanceRecord,
};

/// Build supplemental v2.0 0px-borderless CSS for BörüStore & BörüApps widgets.
pub fn build_suite_extra_css(mode: &str) -> String {
    let p = load_palette(mode);
    let sheet_bg = p.sheet_rgba();
    format!(
        r#"/* BoruStore & BoruApps v2.0 Supplemental Matte CSS (0px borderless) */
.boru-store-sidebar {{
  background-color: transparent;
  background-image: none;
  border: none;
  border-radius: 0px;
  padding: 12px 0px 10px 10px;
}}

.boru-store-topbar {{
  background-color: transparent;
  background-image: none;
  border: none;
  padding: 14px 20px 8px 20px;
}}

.boru-store-viewport {{
  background-color: transparent;
  border: none;
  padding: 10px 20px 20px 20px;
}}

.boru-store-hero {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 18px 20px;
}}

.boru-store-card {{
  background-color: {canvas};
  background-image: none;
  border: none;
  border-radius: 16px;
  padding: 14px 16px;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

.boru-store-card:hover {{
  background-color: {hover};
}}

.boru-store-card-title {{
  font-family: "IBM Plex Sans", "Liberation Sans", sans-serif;
  font-size: 15px;
  font-weight: 700;
  color: {text};
}}

.boru-store-desc {{
  font-family: "IBM Plex Sans", "Liberation Sans", sans-serif;
  font-size: 13px;
  font-weight: 400;
  color: {muted};
}}

.boru-store-price {{
  font-family: "JetBrains Mono", monospace;
  font-size: 20px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  color: {text};
}}

.boru-store-price-old {{
  font-family: "JetBrains Mono", monospace;
  font-size: 12px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  color: {muted};
}}

.boru-store-status-card {{
  background-color: {input};
  border: none;
  border-radius: 16px;
  padding: 10px 12px;
  margin-right: 10px;
}}

entry.boru-store-search {{
  min-height: 36px;
  padding: 6px 16px;
  font-size: 14px;
  background-color: {input};
  color: {text};
  border: none;
  border-radius: 9999px;
}}

entry.boru-store-search:focus {{
  background-color: {hover};
  border: none;
}}

button.boru-store-pill {{
  min-height: 30px;
  padding: 4px 14px;
  background-color: {input};
  background-image: none;
  color: {text};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 600;
  transition: background-color 140ms cubic-bezier(0.22, 1.0, 0.36, 1.0);
}}

button.boru-store-pill:hover {{
  background-color: {hover};
}}

button.boru-store-pill-active {{
  background-color: {accent};
  color: {accent_c};
  border: none;
  font-weight: 700;
}}

button.boru-store-pill-active:hover {{
  background-color: {accent};
  color: {accent_c};
  opacity: 0.92;
}}

button.boru-store-nav-sub {{
  min-height: 28px;
  padding: 4px 12px;
  margin-right: 10px;
  background-color: transparent;
  background-image: none;
  color: {muted};
  border: none;
  border-radius: 9999px;
  font-size: 12px;
  font-weight: 500;
  transition: background-color 120ms cubic-bezier(0.16, 1.0, 0.3, 1.0);
}}

button.boru-store-nav-sub:hover {{
  background-color: {input};
  color: {text};
}}

button.boru-store-nav-sub-active {{
  margin-right: 0px;
  padding-right: 22px;
  background-color: {sheet_bg};
  color: {text};
  font-weight: 700;
  border: none;
  border-radius: 9999px 0px 0px 9999px;
}}

.boru-proton-native,
.boru-proton-platinum {{
  background-color: {input};
  color: {ok};
  border: none;
}}

.boru-proton-gold {{
  background-color: {input};
  color: {info};
  border: none;
}}

.boru-proton-silver,
.boru-proton-bronze {{
  background-color: {input};
  color: {warn};
  border: none;
}}

.boru-proton-borked {{
  background-color: {input};
  color: {danger};
  border: none;
}}

.boru-proton-pending {{
  background-color: {input};
  color: {muted};
  border: none;
}}
"#,
        canvas = p.canvas,
        hover = p.surface_hover,
        text = p.text,
        muted = p.muted,
        input = p.input,
        accent = p.accent,
        accent_c = p.accent_contrast,
        ok = p.ok,
        info = p.info,
        warn = p.warn,
        danger = p.danger,
        sheet_bg = sheet_bg,
    )
}

pub fn install_suite_css(theme: &ThemeController) {
    let provider = CssProvider::new();
    let initial = theme.mode();
    provider.load_from_string(&build_suite_extra_css(&initial));
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
    let last_mode = Rc::new(RefCell::new(initial));
    let theme_ref = theme.clone();
    glib::timeout_add_local(Duration::from_millis(950), move || {
        let cur = theme_ref.mode();
        if *last_mode.borrow() != cur {
            *last_mode.borrow_mut() = cur.clone();
            provider.load_from_string(&build_suite_extra_css(&cur));
        }
        glib::ControlFlow::Continue
    });
}

// --- Shared small widget builders ---

pub fn clear_box(container: &GtkBox) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn clear_flowbox(fb: &FlowBox) {
    while let Some(child) = fb.first_child() {
        fb.remove(&child);
    }
}

pub fn make_heading(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-heading");
    l.set_xalign(0.0);
    l
}

pub fn make_section(text: &str) -> Label {
    let l = Label::new(Some(&text.to_uppercase()));
    l.add_css_class("boru-section-label");
    l.set_xalign(0.0);
    l
}

pub fn make_muted(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-muted");
    l.add_css_class("boru-caption");
    l.set_xalign(0.0);
    l.set_wrap(true);
    l
}

pub fn make_badge(text: &str, kind: &str) -> Label {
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

pub fn make_btn(label: &str, style: &str) -> Button {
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

pub fn make_nav_btn(label: &str) -> Button {
    let btn = Button::new();
    btn.add_css_class("boru-nav-item");
    let lbl = Label::new(Some(label));
    lbl.set_xalign(0.0);
    lbl.set_ellipsize(pango::EllipsizeMode::End);
    btn.set_child(Some(&lbl));
    btn
}

pub fn make_empty_state(title: &str, detail: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 6);
    card.add_css_class("boru-empty-state");
    let t = make_heading(title);
    let d = make_muted(detail);
    card.append(&t);
    card.append(&d);
    card
}

pub fn make_error_state(title: &str, detail: &str) -> GtkBox {
    let card = GtkBox::new(Orientation::Vertical, 6);
    card.add_css_class("boru-error-state");
    let t = make_heading(title);
    t.add_css_class("boru-danger-text");
    let d = make_muted(detail);
    card.append(&t);
    card.append(&d);
    card
}

fn spawn_bg<T: Send + 'static, F: FnOnce() -> T + Send + 'static, C: FnOnce(T) + 'static>(
    work: F,
    on_done: C,
) {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    let mut cb_opt = Some(on_done);
    glib::timeout_add_local(Duration::from_millis(50), move || match rx.try_recv() {
        Ok(res) => {
            if let Some(cb) = cb_opt.take() {
                cb(res);
            }
            glib::ControlFlow::Break
        }
        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
    });
}

fn card_image(name: &str, source: &str, url: &str, mode: &str, online: bool, cover: bool) -> Picture {
    let pic = Picture::new();
    let (w, h) = if cover { (128, 64) } else { (48, 48) };
    pic.set_size_request(w, h);
    pic.set_can_shrink(true);
    pic.set_valign(Align::Center);
    pic.set_alternative_text(Some(name));
    if let Ok(path) = render_fallback_logo_svg(name, source, mode, w as u32, h as u32, None) {
        pic.set_filename(Some(path));
    }
    if let Ok(url) = validate_https_url(url) {
        let weak = pic.downgrade();
        glib::spawn_future_local(async move {
            let image = gtk4::gio::spawn_blocking(move || {
                fetch_image_cached(&url, online, 1_500_000, 6, None)
            }).await;
            if let (Some(pic), Ok(Some(path))) = (weak.upgrade(), image) {
                if let Ok(texture) = gdk::Texture::from_filename(path) {
                    pic.set_paintable(Some(&texture));
                }
            }
        });
    }
    pic
}

fn progress_label(done: u64, total: u64, phase: &str) -> String {
    if phase != "İndiriliyor" {
        return phase.to_owned();
    }
    if total == 0 {
        return format!("{phase} • {}", format_bytes(done));
    }
    let percent = (done.min(total) as u128 * 100) / total as u128;
    format!("{phase} • %{percent}")
}

// --- BörüStore Window State ---

#[derive(Clone)]
struct StoreCtx {
    shell: BoruWindowShell,
    _theme: ThemeController,
    stack: Stack,
    status_lbl: Label,
    nav_btns: Rc<RefCell<HashMap<String, Button>>>,
    side_maint_lbl: Label,
    side_maint_sw: Switch,
    side_fx_lbl: Label,
    updating_maint: Rc<Cell<bool>>,
    maint_cfg: Rc<RefCell<MaintConfig>>,
    fx_info: Rc<RefCell<FxRatesInfo>>,
    // Discover
    discover_games_box: FlowBox,
    discover_artcraft_box: FlowBox,
    discover_apps_box: FlowBox,
    // Games
    games_search: Entry,
    games_store_filter: Rc<RefCell<String>>,
    games_proton_filter: Rc<RefCell<String>>,
    games_sort: Rc<RefCell<String>>,
    games_store_pills: Rc<RefCell<HashMap<String, Button>>>,
    games_proton_pills: Rc<RefCell<HashMap<String, Button>>>,
    games_flow: FlowBox,
    // ArtCraft
    artcraft_search: Entry,
    artcraft_cat_filter: Rc<RefCell<String>>,
    artcraft_cat_pills: Rc<RefCell<HashMap<String, Button>>>,
    artcraft_flow: FlowBox,
    // Apps & System
    apps_search: Entry,
    apps_source_filter: Rc<RefCell<String>>,
    apps_cat_filter: Rc<RefCell<String>>,
    apps_source_pills: Rc<RefCell<HashMap<String, Button>>>,
    apps_cat_pills: Rc<RefCell<HashMap<String, Button>>>,
    apps_flow: FlowBox,
    // Watchlist
    watchlist_box: GtkBox,
    // Proton
    proton_local_box: GtkBox,
    proton_remote_box: GtkBox,
    // Maintain
    maint_master_sw: Switch,
    maint_repair_sw: Switch,
    maint_update_sw: Switch,
    maint_watch_sw: Switch,
    maint_results_box: GtkBox,
    maint_history_box: GtkBox,
}

impl StoreCtx {
    fn set_status(&self, msg: &str) {
        self.status_lbl.set_label(msg);
    }

    fn switch_tab(&self, key: &str) {
        let target = if key == "system" {
            *self.apps_cat_filter.borrow_mut() = "Sistem".into();
            *self.apps_source_filter.borrow_mut() = "all".into();
            self.sync_app_pills();
            self.refresh_apps(false);
            "apps"
        } else {
            key
        };
        self.stack.set_visible_child_name(target);
        for (k, btn) in self.nav_btns.borrow().iter() {
            let active = (k == key) || (key == "system" && k == "system");
            if active {
                btn.add_css_class("boru-nav-item-active");
            } else {
                btn.remove_css_class("boru-nav-item-active");
            }
        }
    }

    fn sync_game_pills(&self) {
        let sf = self.games_store_filter.borrow().clone();
        for (k, b) in self.games_store_pills.borrow().iter() {
            if *k == sf {
                b.add_css_class("boru-store-pill-active");
            } else {
                b.remove_css_class("boru-store-pill-active");
            }
        }
        let pf = self.games_proton_filter.borrow().clone();
        for (k, b) in self.games_proton_pills.borrow().iter() {
            if *k == pf {
                b.add_css_class("boru-store-pill-active");
            } else {
                b.remove_css_class("boru-store-pill-active");
            }
        }
    }

    fn sync_app_pills(&self) {
        let sf = self.apps_source_filter.borrow().clone();
        for (k, b) in self.apps_source_pills.borrow().iter() {
            if *k == sf {
                b.add_css_class("boru-store-pill-active");
            } else {
                b.remove_css_class("boru-store-pill-active");
            }
        }
        let cf = self.apps_cat_filter.borrow().clone();
        for (k, b) in self.apps_cat_pills.borrow().iter() {
            if *k == cf {
                b.add_css_class("boru-store-pill-active");
            } else {
                b.remove_css_class("boru-store-pill-active");
            }
        }
    }

    fn sync_maint_switches(&self) {
        self.updating_maint.set(true);
        let cfg = self.maint_cfg.borrow().clone();
        self.side_maint_sw.set_active(cfg.auto_maintain_enabled);
        self.maint_master_sw.set_active(cfg.auto_maintain_enabled);
        self.maint_repair_sw.set_active(cfg.auto_repair_enabled);
        self.maint_update_sw.set_active(cfg.auto_update_enabled);
        self.maint_watch_sw.set_active(cfg.auto_check_watchlist);
        self.side_maint_lbl.remove_css_class("boru-ok-text");
        self.side_maint_lbl.remove_css_class("boru-warn-text");
        if cfg.auto_maintain_enabled {
            self.side_maint_lbl.set_label("AKTİF");
            self.side_maint_lbl.add_css_class("boru-ok-text");
        } else {
            self.side_maint_lbl.set_label("DURAKLATILDI");
            self.side_maint_lbl.add_css_class("boru-warn-text");
        }
        self.updating_maint.set(false);
    }

    fn persist_maint_cfg(&self) {
        if self.updating_maint.get() {
            return;
        }
        let updated = {
            let mut cfg = self.maint_cfg.borrow_mut();
            cfg.auto_maintain_enabled = self.maint_master_sw.is_active();
            cfg.auto_repair_enabled = self.maint_repair_sw.is_active();
            cfg.auto_update_enabled = self.maint_update_sw.is_active();
            cfg.auto_check_watchlist = self.maint_watch_sw.is_active();
            cfg.clone()
        };
        match maintainer::save_maint_config(&updated, None) {
            Ok(saved) => {
                *self.maint_cfg.borrow_mut() = saved;
                self.sync_maint_switches();
                self.shell.show_toast("Otomatik bakım ayarları kaydedildi.", "ok");
            }
            Err(e) => self.shell.show_toast(&format!("Kayıt hatası: {e}"), "danger"),
        }
    }

    fn refresh_games(&self, allow_network: bool) {
        let query = self.games_search.text().to_string();
        let sf = self.games_store_filter.borrow().clone();
        let pf = self.games_proton_filter.borrow().clone();
        let sort = self.games_sort.borrow().clone();
        self.set_status("Oyun fiyatları ve ProtonDB uyumluluğu güncelleniyor...");
        let ctx = self.clone();
        spawn_bg(
            move || games::search_game_deals(&query, &sort, &sf, &pf, allow_network),
            move |res| {
                let usd = res.fx.rates.get("USD").copied().unwrap_or(38.5);
                let eur = res.fx.rates.get("EUR").copied().unwrap_or(41.8);
                ctx.side_fx_lbl
                    .set_label(&format!("$ ₺{usd:.2} | € ₺{eur:.2}"));
                *ctx.fx_info.borrow_mut() = res.fx;
                ctx.render_games(&res.cards, allow_network);
                if ctx.games_search.text().trim().is_empty() {
                    ctx.render_discover_games(&res.cards, allow_network);
                }
                ctx.set_status(&format!(
                    "{} oyun kartı yüklendi ({}).",
                    res.cards.len(),
                    if res.offline_fallback {
                        "çevrimdışı vitrin"
                    } else {
                        "canlı mağaza + ProtonDB"
                    }
                ));
            },
        );
    }

    fn render_discover_games(&self, cards: &[GameCard], allow_network: bool) {
        clear_flowbox(&self.discover_games_box);
        for card in cards.iter().take(6) {
            self.discover_games_box.insert(&self.build_game_card(card, allow_network), -1);
        }
    }

    fn render_games(&self, cards: &[GameCard], allow_network: bool) {
        clear_flowbox(&self.games_flow);
        if cards.is_empty() {
            self.games_flow.insert(
                &make_empty_state(
                    "Eşleşen oyun bulunamadı",
                    "Arama terimini, mağaza filtresini veya ProtonDB uyumluluk eşiğini genişletin.",
                ),
                -1,
            );
            return;
        }
        for card in cards {
            self.games_flow.insert(&self.build_game_card(card, allow_network), -1);
        }
    }

    fn build_game_card(&self, card: &GameCard, allow_network: bool) -> GtkBox {
        let box_card = GtkBox::new(Orientation::Vertical, 8);
        box_card.add_css_class("boru-store-card");
        box_card.set_size_request(290, -1);

        let top = GtkBox::new(Orientation::Horizontal, 8);
        top.append(&card_image(
            &card.title, &card.best_store, &card.cover_url, &self._theme.mode(), allow_network, true,
        ));
        let title = Label::new(Some(&card.title));
        title.add_css_class("boru-store-card-title");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_ellipsize(pango::EllipsizeMode::End);
        top.append(&title);

        let pdb_badge = Label::new(Some(&card.protondb.badge_text));
        pdb_badge.set_valign(Align::Center);
        pdb_badge.add_css_class("boru-badge");
        pdb_badge.add_css_class(&card.protondb.css_class);
        pdb_badge.set_tooltip_text(Some(&card.protondb.detail));
        top.append(&pdb_badge);
        box_card.append(&top);

        let desc = Label::new(Some(&card.description));
        desc.add_css_class("boru-store-desc");
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        desc.set_lines(2);
        desc.set_ellipsize(pango::EllipsizeMode::End);
        box_card.append(&desc);

        let price_row = GtkBox::new(Orientation::Horizontal, 8);
        let price_lbl = Label::new(Some(&format_try(Some(card.best_price_try))));
        price_lbl.add_css_class("boru-store-price");
        price_row.append(&price_lbl);

        if card.discount_pct > 0 {
            price_row.append(&make_badge(&format!("-{}%", card.discount_pct), "ok"));
        }
        let store_lbl = make_badge(&card.best_store, "info");
        price_row.append(&store_lbl);
        box_card.append(&price_row);

        let meta_txt = if card.offers.len() > 1 {
            let others: Vec<String> = card
                .offers
                .iter()
                .take(3)
                .map(|o| format!("{}: {}", o.store, format_try(Some(o.price_try))))
                .collect();
            others.join(" • ")
        } else {
            card.developer.clone()
        };
        box_card.append(&make_muted(&meta_txt));

        let actions = GtkBox::new(Orientation::Horizontal, 8);
        let btn_open = make_btn("Mağazada Aç", "primary");
        {
            let url = card.best_url.clone();
            let shell = self.shell.clone();
            btn_open.connect_clicked(move |_| match validate_https_url(&url) {
                Ok(safe_url) => {
                    if let Err(e) = spawn_detached("xdg-open", &[safe_url], None) {
                        shell.show_toast(&format!("Tarayıcı açılamadı: {e}"), "warn");
                    }
                }
                Err(e) => shell.show_toast(&e, "danger"),
            });
        }
        let btn_watch = make_btn("Fiyat Takibi", "default");
        {
            let card_clone = card.clone();
            let ctx = self.clone();
            btn_watch.connect_clicked(move |_| {
                let target = (card_clone.best_price_try * 0.85).max(1.0);
                match games::add_watchlist_item(&card_clone, target, None) {
                    Ok(_) => {
                        ctx.refresh_watchlist();
                        ctx.shell.show_toast(
                            &format!(
                                "{} takibe alındı (hedef: {})",
                                card_clone.title,
                                format_try(Some(target))
                            ),
                            "ok",
                        );
                    }
                    Err(e) => ctx.shell.show_toast(&e, "danger"),
                }
            });
        }
        actions.append(&btn_open);
        actions.append(&btn_watch);
        box_card.append(&actions);
        box_card
    }

    fn refresh_artcraft(&self) {
        let q = self.artcraft_search.text().to_string().to_ascii_lowercase();
        let cat = self.artcraft_cat_filter.borrow().clone();
        let all = catalog::load_artcraft_registry(None);

        clear_flowbox(&self.discover_artcraft_box);
        for ac in all.iter().take(6) {
            self.discover_artcraft_box
                .insert(&self.build_artcraft_card(ac), -1);
        }

        let filtered: Vec<ArtCraftApp> = all
            .into_iter()
            .filter(|a| {
                let cat_ok = cat == "Tümü" || a.category.eq_ignore_ascii_case(&cat);
                let q_ok = q.is_empty()
                    || format!("{} {} {} {}", a.name, a.slug, a.summary, a.category)
                        .to_ascii_lowercase()
                        .contains(&q);
                cat_ok && q_ok
            })
            .collect();

        clear_flowbox(&self.artcraft_flow);
        if filtered.is_empty() {
            self.artcraft_flow.insert(
                &make_empty_state(
                    "ArtCraft aracı bulunamadı",
                    "Kategori veya arama filtresini temizleyin.",
                ),
                -1,
            );
            return;
        }
        for ac in &filtered {
            self.artcraft_flow.insert(&self.build_artcraft_card(ac), -1);
        }
    }

    fn build_artcraft_card(&self, ac: &ArtCraftApp) -> GtkBox {
        let card = GtkBox::new(Orientation::Vertical, 8);
        card.add_css_class("boru-store-card");
        card.set_size_request(280, -1);

        let top = GtkBox::new(Orientation::Horizontal, 8);
        let t = Label::new(Some(&ac.name));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        t.set_hexpand(true);
        top.append(&t);
        top.append(&make_badge(&ac.category, "info"));
        if ac.installed {
            top.append(&make_badge("Kurulu", "ok"));
        }
        card.append(&top);

        let desc = Label::new(Some(&ac.summary));
        desc.add_css_class("boru-store-desc");
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        card.append(&desc);

        card.append(&make_muted(&format!("GitHub: {}", ac.repo)));

        let actions = GtkBox::new(Orientation::Horizontal, 8);
        let catalog_item = catalog::make_catalog_app(
            "artcraft",
            "artcraft",
            &ac.slug,
            &ac.name,
            "Yaratıcı",
            &ac.summary,
        );
        if ac.installed {
            let b_run = make_btn("Başlat", "primary");
            let item_c = catalog_item.clone();
            let ctx = self.clone();
            b_run.connect_clicked(move |_| ctx.run_app_action(item_c.clone(), "launch"));
            actions.append(&b_run);

            let b_rm = make_btn("Kaldır", "danger");
            let item_c2 = catalog_item.clone();
            let ctx2 = self.clone();
            b_rm.connect_clicked(move |_| ctx2.run_app_action(item_c2.clone(), "remove"));
            actions.append(&b_rm);
        } else {
            let b_inst = make_btn("Kur (ArtCraft)", "primary");
            let item_c = catalog_item;
            let ctx = self.clone();
            b_inst.connect_clicked(move |_| ctx.run_app_action(item_c.clone(), "install"));
            actions.append(&b_inst);
        }
        card.append(&actions);
        card
    }

    fn refresh_apps(&self, allow_network: bool) {
        let query = self.apps_search.text().to_string();
        let sf = self.apps_source_filter.borrow().clone();
        let cf = self.apps_cat_filter.borrow().clone();
        self.set_status("Birleşik Linux/Flathub/AUR/AppImage/ArtCraft kataloğu taranıyor...");
        let ctx = self.clone();
        spawn_bg(
            move || catalog::search_unified_packages(&query, &sf, &cf, allow_network),
            move |items| {
                ctx.render_apps(&items, allow_network);
                if ctx.apps_search.text().trim().is_empty()
                    && *ctx.apps_source_filter.borrow() == "all"
                {
                    clear_flowbox(&ctx.discover_apps_box);
                    for it in items.iter().filter(|a| a.source != "artcraft").take(6) {
                        ctx.discover_apps_box.insert(&ctx.build_app_card(it, allow_network), -1);
                    }
                }
                ctx.set_status(&format!("{} uygulama listelendi.", items.len()));
            },
        );
    }

    fn render_apps(&self, items: &[CatalogApp], allow_network: bool) {
        clear_flowbox(&self.apps_flow);
        if items.is_empty() {
            self.apps_flow.insert(
                &make_empty_state(
                    "Uygulama bulunamadı",
                    "Depo kaynağını 'Tümü' yapın veya farklı bir anahtar kelime deneyin.",
                ),
                -1,
            );
            return;
        }
        for app in items {
            self.apps_flow.insert(&self.build_app_card(app, allow_network), -1);
        }
    }

    fn build_app_card(&self, app: &CatalogApp, allow_network: bool) -> GtkBox {
        let card = GtkBox::new(Orientation::Vertical, 8);
        card.add_css_class("boru-store-card");
        card.set_size_request(290, -1);

        let top = GtkBox::new(Orientation::Horizontal, 8);
        top.append(&card_image(
            &app.name, &app.source, &app.icon_url, &self._theme.mode(), allow_network, false,
        ));

        let t = Label::new(Some(&app.name));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        t.set_hexpand(true);
        t.set_ellipsize(pango::EllipsizeMode::End);
        top.append(&t);
        top.append(&make_badge(&app.repo_label, "info"));
        if app.installed {
            top.append(&make_badge("Kurulu", "ok"));
        }
        card.append(&top);

        let desc = Label::new(Some(&app.summary));
        desc.add_css_class("boru-store-desc");
        desc.set_xalign(0.0);
        desc.set_wrap(true);
        desc.set_lines(2);
        desc.set_ellipsize(pango::EllipsizeMode::End);
        card.append(&desc);

        let meta = format!("{} • {} • {}", app.id, app.category, app.platform);
        card.append(&make_muted(&meta));

        let actions = GtkBox::new(Orientation::Horizontal, 8);
        if app.installed {
            if matches!(app.source.as_str(), "flatpak" | "artcraft" | "waydroid" | "appimage") {
                let b_launch = make_btn("Başlat", "primary");
                let app_c = app.clone();
                let ctx = self.clone();
                b_launch.connect_clicked(move |_| ctx.run_app_action(app_c.clone(), "launch"));
                actions.append(&b_launch);
            }
            if app.source != "appimage" {
                let b_rm = make_btn("Kaldır", "danger");
                let app_c = app.clone();
                let ctx = self.clone();
                b_rm.connect_clicked(move |_| ctx.run_app_action(app_c.clone(), "remove"));
                actions.append(&b_rm);
            }
        } else {
            let b_inst = make_btn("Kur", "primary");
            let app_c = app.clone();
            let ctx = self.clone();
            b_inst.connect_clicked(move |_| ctx.run_app_action(app_c.clone(), "install"));
            actions.append(&b_inst);
        }
        if !app.store_url.is_empty() {
            let b_web = make_btn("Sayfa", "flat");
            let url = app.store_url.clone();
            let shell = self.shell.clone();
            b_web.connect_clicked(move |_| match validate_https_url(&url) {
                Ok(safe) => {
                    let _ = spawn_detached("xdg-open", &[safe], None);
                }
                Err(e) => shell.show_toast(&e, "danger"),
            });
            actions.append(&b_web);
        }
        card.append(&actions);
        card
    }

    fn run_app_action(&self, item: CatalogApp, action: &str) {
        let act = action.to_string();
        self.set_status(&format!("{} ({act}) yürütülüyor...", item.name));
        let ctx = self.clone();
        spawn_bg(
            move || catalog::execute_app_action(&item, &act),
            move |res| match res {
                Ok(msg) => {
                    ctx.shell.show_toast(&msg, "ok");
                    ctx.set_status(&msg);
                    ctx.refresh_apps(false);
                    ctx.refresh_artcraft();
                }
                Err(err) => {
                    ctx.shell.show_toast(&err, "danger");
                    ctx.set_status(&format!("Hata: {err}"));
                }
            },
        );
    }

    fn refresh_watchlist(&self) {
        let items = games::load_watchlist(None);
        clear_box(&self.watchlist_box);
        if items.is_empty() {
            self.watchlist_box.append(&make_empty_state(
                "Fiyat takip listeniz boş",
                "Oyunlar / ProtonDB sekmesindeki herhangi bir oyundan 'Fiyat Takibi' düğmesiyle alarm oluşturabilirsiniz.",
            ));
            return;
        }
        for item in items {
            self.watchlist_box.append(&self.build_watchlist_row(&item));
        }
    }

    fn build_watchlist_row(&self, item: &WatchlistItem) -> GtkBox {
        let row = GtkBox::new(Orientation::Horizontal, 12);
        row.add_css_class("boru-store-card");

        let info = GtkBox::new(Orientation::Vertical, 4);
        info.set_hexpand(true);
        let t = Label::new(Some(&item.title));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        info.append(&t);

        let sub = format!(
            "Güncel: {} ({}) • Hedef: {}",
            format_try(Some(item.last_price_try)),
            item.last_store,
            format_try(Some(item.target_price_try))
        );
        info.append(&make_muted(&sub));
        row.append(&info);

        if item.last_price_try <= item.target_price_try {
            row.append(&make_badge("HEDEFE ULAŞTI", "ok"));
        }

        let b_rm = make_btn("Sil", "danger");
        let gid = item.game_id.clone();
        let ctx = self.clone();
        b_rm.connect_clicked(move |_| {
            let _ = games::remove_watchlist_item(&gid, None);
            ctx.refresh_watchlist();
            ctx.shell.show_toast("Takip listesinden kaldırıldı.", "info");
        });
        row.append(&b_rm);
        row
    }

    fn refresh_proton_local(&self) {
        let installed = catalog::list_installed_protons(None, None);
        clear_box(&self.proton_local_box);
        if installed.is_empty() {
            self.proton_local_box.append(&make_empty_state(
                "Yerel GE-Proton kurulu değil",
                "Aşağıdaki 'Sürümleri Getir' düğmesiyle GloriousEggroll sürümlerini SHA-512 doğrulamalı olarak kurabilirsiniz.",
            ));
            return;
        }
        for p in installed {
            self.proton_local_box.append(&self.build_proton_local_row(&p));
        }
    }

    fn build_proton_local_row(&self, p: &InstalledProton) -> GtkBox {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.add_css_class("boru-store-card");
        let info = GtkBox::new(Orientation::Vertical, 2);
        info.set_hexpand(true);
        let title = Label::new(Some(&p.name));
        title.add_css_class("boru-store-card-title");
        title.set_xalign(0.0);
        info.append(&title);
        info.append(&make_muted(&p.path));
        row.append(&info);

        if p.is_default {
            row.append(&make_badge("Varsayılan (PROTONPATH)", "ok"));
        } else {
            let b_def = make_btn("Varsayılan Yap", "primary");
            let name = p.name.clone();
            let path = PathBuf::from(&p.path);
            let ctx = self.clone();
            b_def.connect_clicked(move |_| {
                match catalog::set_default_proton(&name, &path, None, None) {
                    Ok(_) => {
                        ctx.refresh_proton_local();
                        ctx.shell
                            .show_toast(&format!("Varsayılan GE-Proton: {name}"), "ok");
                    }
                    Err(e) => ctx.shell.show_toast(&e, "danger"),
                }
            });
            row.append(&b_def);
        }

        let b_rm = make_btn("Kaldır", "danger");
        let name = p.name.clone();
        let ctx = self.clone();
        b_rm.connect_clicked(move |_| match catalog::remove_installed_proton(&name, None) {
            Ok(msg) => {
                ctx.refresh_proton_local();
                ctx.shell.show_toast(&msg, "ok");
            }
            Err(e) => ctx.shell.show_toast(&e, "danger"),
        });
        row.append(&b_rm);
        row
    }

    fn fetch_proton_releases_ui(&self) {
        self.set_status("GloriousEggroll GE-Proton sürümleri HTTPS üzerinden çekiliyor...");
        let ctx = self.clone();
        spawn_bg(
            || catalog::fetch_proton_ge_releases(12),
            move |res| {
                clear_box(&ctx.proton_remote_box);
                match res {
                    Ok(list) if !list.is_empty() => {
                        for rel in list {
                            ctx.proton_remote_box
                                .append(&ctx.build_proton_release_row(&rel));
                        }
                        ctx.set_status("GE-Proton sürümleri yüklendi.");
                    }
                    Ok(_) => {
                        ctx.proton_remote_box.append(&make_empty_state(
                            "Sürüm bulunamadı",
                            "GitHub sürüm listesi boş döndü.",
                        ));
                    }
                    Err(e) => {
                        ctx.proton_remote_box
                            .append(&make_error_state("GE-Proton sürümleri alınamadı", &e));
                        ctx.set_status(&format!("Proton-GE hata: {e}"));
                    }
                }
            },
        );
    }

    fn build_proton_release_row(&self, rel: &ProtonRelease) -> GtkBox {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.add_css_class("boru-store-card");

        let info = GtkBox::new(Orientation::Vertical, 2);
        info.set_hexpand(true);
        let t = Label::new(Some(&rel.tag_name));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        info.append(&t);
        let sub = format!(
            "Yayın: {} • Boyut: {} • SHA-512: {}",
            rel.published_at,
            format_bytes(rel.size),
            if rel.checksum_url.is_empty() {
                "Yok"
            } else {
                "Doğrulamalı"
            }
        );
        info.append(&make_muted(&sub));
        row.append(&info);

        let b_inst = make_btn("İndir & Kur", "primary");
        let rel_c = rel.clone();
        let ctx = self.clone();
        b_inst.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            ctx.set_status(&format!("{} indiriliyor ve güvenle açılıyor...", rel_c.tag_name));
            let rel_bg = rel_c.clone();
            let ctx2 = ctx.clone();
            let btn_c = btn.clone();
            // Coalesce chunk callbacks so a fast download cannot flood GTK.
            let latest = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
            let reader = latest.clone();
            let indicator = btn.clone();
            btn.set_label("Bağlanıyor…");
            let timer = glib::timeout_add_local(Duration::from_millis(100), move || {
                if let Some(label) = reader.lock().unwrap().take() {
                    indicator.set_label(&label);
                }
                glib::ControlFlow::Continue
            });
            spawn_bg(
                move || {
                    catalog::install_proton_ge_release(&rel_bg, None, Some(|done, total, phase: &str| {
                        *latest.lock().unwrap() = Some(progress_label(done, total, phase));
                    }))
                },
                move |res| {
                    timer.remove();
                    btn_c.set_label("İndir & Kur");
                    btn_c.set_sensitive(true);
                    match res {
                        Ok((msg, _)) => {
                            ctx2.refresh_proton_local();
                            ctx2.shell.show_toast(&msg, "ok");
                            ctx2.set_status(&msg);
                        }
                        Err(err) => {
                            ctx2.shell.show_toast(&err, "danger");
                            ctx2.set_status(&format!("Kurulum hatası: {err}"));
                        }
                    }
                },
            );
        });
        row.append(&b_inst);
        row
    }

    fn run_maintenance_ui(&self, dry_run: bool) {
        self.set_status(if dry_run {
            "Bakım ön izlemesi (dry-run) çalışıyor..."
        } else {
            "Otomatik onarım & güncelleme yürütülüyor..."
        });
        let ctx = self.clone();
        spawn_bg(
            move || maintainer::run_maintenance_cycle(dry_run, false, true, None, None),
            move |rec| {
                ctx.render_maint_result(&rec);
                ctx.refresh_maint_history();
                ctx.set_status(&format!(
                    "Bakım tamamlandı: {} onarım, {} güncelleme.",
                    rec.repair.repaired_count, rec.update.updated_count
                ));
                ctx.shell.show_toast("Bakım taraması tamamlandı.", "ok");
            },
        );
    }

    fn render_maint_result(&self, rec: &MaintenanceRecord) {
        clear_box(&self.maint_results_box);
        for chk in &rec.repair.checks {
            let row = GtkBox::new(Orientation::Horizontal, 10);
            row.add_css_class("boru-card-tight");
            let info = GtkBox::new(Orientation::Vertical, 2);
            info.set_hexpand(true);
            let n = Label::new(Some(&chk.name));
            n.add_css_class("boru-store-card-title");
            n.set_xalign(0.0);
            info.append(&n);
            info.append(&make_muted(&chk.detail));
            row.append(&info);
            let kind = match chk.status.as_str() {
                "ok" | "repaired" => "ok",
                "warn" => "warn",
                _ => "info",
            };
            row.append(&make_badge(&chk.status.to_uppercase(), kind));
            self.maint_results_box.append(&row);
        }
        for act in &rec.update.actions {
            let row = GtkBox::new(Orientation::Horizontal, 10);
            row.add_css_class("boru-card-tight");
            let info = GtkBox::new(Orientation::Vertical, 2);
            info.set_hexpand(true);
            let n = Label::new(Some(&act.name));
            n.add_css_class("boru-store-card-title");
            n.set_xalign(0.0);
            info.append(&n);
            info.append(&make_muted(&act.detail));
            row.append(&info);
            let kind = match act.status.as_str() {
                "ok" | "updated" => "ok",
                "warn" => "warn",
                _ => "info",
            };
            row.append(&make_badge(&act.status.to_uppercase(), kind));
            self.maint_results_box.append(&row);
        }
    }

    fn refresh_maint_history(&self) {
        let log = maintainer::load_maintenance_log(None);
        clear_box(&self.maint_history_box);
        if log.is_empty() {
            self.maint_history_box.append(&make_muted(
                "Henüz kaydedilmiş otomatik bakım geçmişi yok.",
            ));
            return;
        }
        for rec in log.iter().take(8) {
            let line = format!(
                "{} • {} onarım • {} güncelleme",
                rec.timestamp, rec.repair.repaired_count, rec.update.updated_count
            );
            self.maint_history_box.append(&make_muted(&line));
        }
    }
}

fn make_scroll_viewport(child: &impl IsA<gtk4::Widget>) -> ScrolledWindow {
    let sc = ScrolledWindow::new();
    sc.set_policy(PolicyType::Never, PolicyType::Automatic);
    sc.set_hexpand(true);
    sc.set_vexpand(true);
    sc.set_child(Some(child));
    sc
}

fn make_flowbox() -> FlowBox {
    let fb = FlowBox::new();
    fb.set_selection_mode(SelectionMode::None);
    fb.set_row_spacing(14);
    fb.set_column_spacing(14);
    fb.set_homogeneous(false);
    fb.set_min_children_per_line(1);
    fb.set_max_children_per_line(3);
    fb.set_valign(Align::Start);
    fb
}

pub fn launch_gui(initial_tab: &str) -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.store")
        .build();
    let start_tab = initial_tab.to_string();
    app.connect_activate(move |a| {
        build_and_present(a, &start_tab);
    });
    let code = app.run_with_args::<&str>(&[]);
    if code == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn build_and_present(app: &Application, start_tab: &str) {
    let theme = ThemeController::install();
    install_suite_css(&theme);

    let shell = BoruWindowShell::new(
        app,
        "BörüStore",
        "Oyunlar (₺ • ProtonDB) • ArtCraft • Flathub/AUR/AppImage • Otomatik Bakım",
        1300,
        820,
        true,
    );

    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // --- Left Translucent Sidebar with Connected Active Tabs ---
    let side = GtkBox::new(Orientation::Vertical, 10);
    side.add_css_class("boru-store-sidebar");
    side.set_size_request(248, -1);
    side.set_vexpand(true);

    let brand = GtkBox::new(Orientation::Vertical, 2);
    brand.set_margin_start(8);
    brand.set_margin_end(8);
    let b_title = Label::new(Some("BörüStore"));
    b_title.add_css_class("boru-heading");
    b_title.set_xalign(0.0);
    let b_sub = Label::new(Some("v2.0 Saf Rust • ProtonDB • ArtCraft"));
    b_sub.add_css_class("boru-caption");
    b_sub.set_xalign(0.0);
    brand.append(&b_title);
    brand.append(&b_sub);
    side.append(&brand);

    let nav_inner = GtkBox::new(Orientation::Vertical, 4);
    nav_inner.append(&make_section("Bölümler"));
    let nav_btns: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    let nav_specs = [
        ("discover", "Keşfet"),
        ("games", "Oyunlar / ProtonDB"),
        ("artcraft", "Yaratıcı / ArtCraft"),
        ("apps", "Uygulamalar & Depolar"),
        ("system", "Sistem Paketleri"),
        ("watchlist", "Fiyat Takibi"),
        ("proton", "Proton-GE & UMU"),
        ("maintain", "Bakım & Onarım"),
    ];
    for (k, lbl) in nav_specs {
        let btn = make_nav_btn(lbl);
        nav_btns.borrow_mut().insert(k.into(), btn.clone());
        nav_inner.append(&btn);
    }
    let nav_scroll = make_scroll_viewport(&nav_inner);
    side.append(&nav_scroll);

    // Pinned bottom opt-out status card
    let scard = GtkBox::new(Orientation::Vertical, 6);
    scard.add_css_class("boru-store-status-card");
    let srow = GtkBox::new(Orientation::Horizontal, 6);
    let stxt = GtkBox::new(Orientation::Vertical, 1);
    stxt.set_hexpand(true);
    let shead = make_section("Otomatik Bakım");
    let side_maint_lbl = Label::new(Some("AKTİF"));
    side_maint_lbl.set_xalign(0.0);
    side_maint_lbl.add_css_class("boru-caption");
    side_maint_lbl.add_css_class("boru-ok-text");
    stxt.append(&shead);
    stxt.append(&side_maint_lbl);
    srow.append(&stxt);

    let side_maint_sw = Switch::new();
    side_maint_sw.set_valign(Align::Center);
    srow.append(&side_maint_sw);
    scard.append(&srow);

    let side_fx_lbl = Label::new(Some("$ ₺38.50 | € ₺41.80"));
    side_fx_lbl.set_xalign(0.0);
    side_fx_lbl.add_css_class("boru-mono");
    side_fx_lbl.add_css_class("boru-caption");
    scard.append(&side_fx_lbl);
    side.append(&scard);

    root.append(&side);

    // --- Right 20px Floating Content Sheet ---
    let right = GtkBox::new(Orientation::Vertical, 0);
    right.add_css_class("boru-sheet");
    right.set_hexpand(true);
    right.set_vexpand(true);
    right.set_overflow(Overflow::Hidden);

    let stack = Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(140);

    // 1. Discover Tab
    let disc_outer = GtkBox::new(Orientation::Vertical, 18);
    disc_outer.add_css_class("boru-store-viewport");
    let hero = GtkBox::new(Orientation::Vertical, 10);
    hero.add_css_class("boru-store-hero");
    let hero_title = Label::new(Some("BörüStore — Tek Çatıda Oyun, ArtCraft ve Linux"));
    hero_title.add_css_class("boru-display");
    hero_title.set_xalign(0.0);
    let hero_sub = make_muted("Steam TR, Epic, GOG, Humble, Fanatical fiyatları (₺), ProtonDB uyumluluğu, 17 ArtCraft yaratıcı aracı, Flathub/AUR/AppImage ve otomatik sistem onarımı.");
    let discover_search = Entry::new();
    discover_search.add_css_class("boru-store-search");
    discover_search.set_placeholder_text(Some("Uygulama veya oyun ara (Enter ile ara)..."));
    hero.append(&hero_title);
    hero.append(&hero_sub);
    hero.append(&discover_search);
    disc_outer.append(&hero);

    disc_outer.append(&make_heading("Öne Çıkan Linux & ProtonDB Oyunları"));
    let discover_games_box = make_flowbox();
    disc_outer.append(&discover_games_box);

    disc_outer.append(&make_heading("ArtCraft Yaratıcı Paket"));
    let discover_artcraft_box = make_flowbox();
    disc_outer.append(&discover_artcraft_box);

    disc_outer.append(&make_heading("Popüler Linux & Flatpak Uygulamaları"));
    let discover_apps_box = make_flowbox();
    disc_outer.append(&discover_apps_box);
    stack.add_named(&make_scroll_viewport(&disc_outer), Some("discover"));

    // 2. Games / ProtonDB Tab
    let games_page = GtkBox::new(Orientation::Vertical, 10);
    games_page.add_css_class("boru-store-viewport");
    let g_top = GtkBox::new(Orientation::Horizontal, 10);
    let games_search = Entry::new();
    games_search.add_css_class("boru-store-search");
    games_search.set_hexpand(true);
    games_search.set_placeholder_text(Some("Oyun ara (örn. Cyberpunk, Witcher, Hollow Knight)..."));
    let g_search_btn = make_btn("Ara", "primary");
    let g_live_btn = make_btn("Canlı Fiyatları Çek", "default");
    g_top.append(&games_search);
    g_top.append(&g_search_btn);
    g_top.append(&g_live_btn);
    games_page.append(&g_top);

    let g_store_bar = GtkBox::new(Orientation::Horizontal, 6);
    let games_store_pills: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    for (slug, lbl) in GAME_STORES {
        let b = Button::with_label(lbl);
        b.add_css_class("boru-store-pill");
        games_store_pills.borrow_mut().insert((*slug).into(), b.clone());
        g_store_bar.append(&b);
    }
    games_page.append(&g_store_bar);

    let g_pdb_bar = GtkBox::new(Orientation::Horizontal, 6);
    let games_proton_pills: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    for (slug, lbl) in PROTON_FILTERS {
        let b = Button::with_label(lbl);
        b.add_css_class("boru-store-pill");
        games_proton_pills.borrow_mut().insert((*slug).into(), b.clone());
        g_pdb_bar.append(&b);
    }
    games_page.append(&g_pdb_bar);

    let stack_info = games::detect_gaming_stack();
    let stack_bar = GtkBox::new(Orientation::Horizontal, 6);
    for (lbl, ok) in [
        ("Steam", stack_info.steam),
        ("Wine", stack_info.wine),
        ("UMU", stack_info.umu),
        ("GameMode", stack_info.gamemode),
        ("MangoHud", stack_info.mangohud),
        ("Waydroid", stack_info.waydroid),
        ("BörüWin", stack_info.boru_win),
        ("BörüVault", stack_info.boru_vault),
    ] {
        stack_bar.append(&make_badge(lbl, if ok { "ok" } else { "neutral" }));
    }
    stack_bar.append(&make_badge(
        &format!("GE-Proton: {}", stack_info.proton_ge_count),
        if stack_info.proton_ge_count > 0 { "ok" } else { "info" },
    ));
    games_page.append(&stack_bar);

    let games_flow = make_flowbox();
    games_page.append(&make_scroll_viewport(&games_flow));
    stack.add_named(&games_page, Some("games"));

    // 3. ArtCraft Tab
    let ac_page = GtkBox::new(Orientation::Vertical, 10);
    ac_page.add_css_class("boru-store-viewport");
    let ac_top = GtkBox::new(Orientation::Horizontal, 10);
    let artcraft_search = Entry::new();
    artcraft_search.add_css_class("boru-store-search");
    artcraft_search.set_hexpand(true);
    artcraft_search.set_placeholder_text(Some("ArtCraft aracı ara (PhotoCraft, VectorCraft, FilmCraft...)"));
    ac_top.append(&artcraft_search);
    ac_page.append(&ac_top);

    let ac_cat_bar = GtkBox::new(Orientation::Horizontal, 6);
    let artcraft_cat_pills: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    for cat in [
        "Tümü",
        "Görsel & Piksel",
        "Vektör & Tasarım",
        "Video & Hareket",
        "3D & Materyal",
        "Ses",
        "Belge & Ofis",
        "Mühendislik & Veri",
    ] {
        let b = Button::with_label(cat);
        b.add_css_class("boru-store-pill");
        if cat == "Tümü" {
            b.add_css_class("boru-store-pill-active");
        }
        artcraft_cat_pills.borrow_mut().insert(cat.into(), b.clone());
        ac_cat_bar.append(&b);
    }
    ac_page.append(&ac_cat_bar);

    let artcraft_flow = make_flowbox();
    ac_page.append(&make_scroll_viewport(&artcraft_flow));
    stack.add_named(&ac_page, Some("artcraft"));

    // 4. Apps & System Tab
    let apps_page = GtkBox::new(Orientation::Vertical, 10);
    apps_page.add_css_class("boru-store-viewport");
    let a_top = GtkBox::new(Orientation::Horizontal, 10);
    let apps_search = Entry::new();
    apps_search.add_css_class("boru-store-search");
    apps_search.set_hexpand(true);
    apps_search.set_placeholder_text(Some("Flathub, pacman, AUR, AppImage, ArtCraft veya Waydroid paketi ara..."));
    let a_search_btn = make_btn("Ara", "primary");
    let a_live_btn = make_btn("Çevrimiçi Ara", "default");
    a_top.append(&apps_search);
    a_top.append(&a_search_btn);
    a_top.append(&a_live_btn);
    apps_page.append(&a_top);

    let a_src_bar = GtkBox::new(Orientation::Horizontal, 6);
    let apps_source_pills: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    for (src, lbl) in APP_SOURCES.iter().take(9) {
        let b = Button::with_label(lbl);
        b.add_css_class("boru-store-pill");
        apps_source_pills.borrow_mut().insert((*src).into(), b.clone());
        a_src_bar.append(&b);
    }
    apps_page.append(&a_src_bar);

    let a_cat_bar = GtkBox::new(Orientation::Horizontal, 6);
    let apps_cat_pills: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
    for cat in APP_CATEGORIES.iter().take(8) {
        let b = Button::with_label(cat);
        b.add_css_class("boru-store-pill");
        apps_cat_pills.borrow_mut().insert((*cat).into(), b.clone());
        a_cat_bar.append(&b);
    }
    apps_page.append(&a_cat_bar);

    let apps_flow = make_flowbox();
    apps_page.append(&make_scroll_viewport(&apps_flow));
    stack.add_named(&apps_page, Some("apps"));

    // 5. Watchlist Tab
    let wl_page = GtkBox::new(Orientation::Vertical, 12);
    wl_page.add_css_class("boru-store-viewport");
    let wl_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let wl_h = make_heading("Oyun Fiyat Takibi (₺)");
    wl_h.set_hexpand(true);
    let wl_check_btn = make_btn("Fiyatları Şimdi Kontrol Et", "primary");
    wl_hdr.append(&wl_h);
    wl_hdr.append(&wl_check_btn);
    wl_page.append(&wl_hdr);
    let watchlist_box = GtkBox::new(Orientation::Vertical, 10);
    wl_page.append(&make_scroll_viewport(&watchlist_box));
    stack.add_named(&wl_page, Some("watchlist"));

    // 6. Proton-GE Tab
    let pr_page = GtkBox::new(Orientation::Vertical, 12);
    pr_page.add_css_class("boru-store-viewport");
    let pr_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let pr_h = make_heading("Proton-GE & UMU Yönetimi");
    pr_h.set_hexpand(true);
    let pr_fetch_btn = make_btn("GitHub Sürümlerini Getir", "primary");
    pr_hdr.append(&pr_h);
    pr_hdr.append(&pr_fetch_btn);
    pr_page.append(&pr_hdr);
    pr_page.append(&make_section("Kurulu Sürümler"));
    let proton_local_box = GtkBox::new(Orientation::Vertical, 8);
    pr_page.append(&proton_local_box);
    pr_page.append(&make_section("İndirilebilir GloriousEggroll Sürümleri (HTTPS + SHA-512)"));
    let proton_remote_box = GtkBox::new(Orientation::Vertical, 8);
    pr_page.append(&make_scroll_viewport(&proton_remote_box));
    stack.add_named(&pr_page, Some("proton"));

    // 7. Maintain Tab
    let m_page = GtkBox::new(Orientation::Vertical, 12);
    m_page.add_css_class("boru-store-viewport");
    let m_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let m_h = make_heading("Otomatik Onarım & Sistem Bakımı");
    m_h.set_hexpand(true);
    let m_dry_btn = make_btn("Kontrol Et (Dry-Run)", "default");
    let m_run_btn = make_btn("Onar & Güncelle", "primary");
    m_hdr.append(&m_h);
    m_hdr.append(&m_dry_btn);
    m_hdr.append(&m_run_btn);
    m_page.append(&m_hdr);

    let sw_card = GtkBox::new(Orientation::Vertical, 8);
    sw_card.add_css_class("boru-card");
    let make_sw_row = |title: &str, subtitle: &str| -> (GtkBox, Switch) {
        let r = GtkBox::new(Orientation::Horizontal, 10);
        let l = GtkBox::new(Orientation::Vertical, 2);
        l.set_hexpand(true);
        let t = Label::new(Some(title));
        t.add_css_class("boru-store-card-title");
        t.set_xalign(0.0);
        l.append(&t);
        l.append(&make_muted(subtitle));
        let sw = Switch::new();
        sw.set_valign(Align::Center);
        r.append(&l);
        r.append(&sw);
        (r, sw)
    };
    let (r1, maint_master_sw) = make_sw_row(
        "Otomatik Bakım (Opt-Out)",
        "Arka planda $XDG_RUNTIME_DIR/boru-store-pause yoksa periyodik bakım yürütülür.",
    );
    let (r2, maint_repair_sw) = make_sw_row(
        "Otomatik Onarım",
        "Bozuk JSON önbellekleri, PROTONPATH, Flatpak ve pacman bütünlüğünü onarır.",
    );
    let (r3, maint_update_sw) = make_sw_row(
        "Otomatik Güncelleme",
        "Flatpak, pacman ve Waydroid uygulamalarını güncel tutar.",
    );
    let (r4, maint_watch_sw) = make_sw_row(
        "Otomatik Fiyat Takibi",
        "Hedef TL fiyatına düşen oyunları masaüstü ve BörüDrop üzerinden bildirir.",
    );
    sw_card.append(&r1);
    sw_card.append(&r2);
    sw_card.append(&r3);
    sw_card.append(&r4);
    m_page.append(&sw_card);

    let maint_results_box = GtkBox::new(Orientation::Vertical, 6);
    m_page.append(&maint_results_box);
    m_page.append(&make_section("Bakım Geçmişi"));
    let maint_history_box = GtkBox::new(Orientation::Vertical, 4);
    m_page.append(&maint_history_box);
    stack.add_named(&make_scroll_viewport(&m_page), Some("maintain"));

    right.append(&stack);
    root.append(&right);

    let status_lbl = Label::new(Some("BörüStore v2.0 hazır • HTTPS-only güvenlik etkin."));
    status_lbl.set_xalign(0.0);
    status_lbl.add_css_class("boru-mono");
    shell.set_statusbar(Some(&status_lbl));
    shell.set_body(&root);

    let ctx = StoreCtx {
        shell: shell.clone(),
        _theme: theme,
        stack,
        status_lbl,
        nav_btns: nav_btns.clone(),
        side_maint_lbl,
        side_maint_sw: side_maint_sw.clone(),
        side_fx_lbl,
        updating_maint: Rc::new(Cell::new(false)),
        maint_cfg: Rc::new(RefCell::new(maintainer::load_maint_config(None))),
        fx_info: Rc::new(RefCell::new(FxRatesInfo::default())),
        discover_games_box,
        discover_artcraft_box,
        discover_apps_box,
        games_search: games_search.clone(),
        games_store_filter: Rc::new(RefCell::new("all".into())),
        games_proton_filter: Rc::new(RefCell::new("all".into())),
        games_sort: Rc::new(RefCell::new("best_price".into())),
        games_store_pills: games_store_pills.clone(),
        games_proton_pills: games_proton_pills.clone(),
        games_flow,
        artcraft_search: artcraft_search.clone(),
        artcraft_cat_filter: Rc::new(RefCell::new("Tümü".into())),
        artcraft_cat_pills: artcraft_cat_pills.clone(),
        artcraft_flow,
        apps_search: apps_search.clone(),
        apps_source_filter: Rc::new(RefCell::new("all".into())),
        apps_cat_filter: Rc::new(RefCell::new("Tüm Kategoriler".into())),
        apps_source_pills: apps_source_pills.clone(),
        apps_cat_pills: apps_cat_pills.clone(),
        apps_flow,
        watchlist_box,
        proton_local_box,
        proton_remote_box,
        maint_master_sw: maint_master_sw.clone(),
        maint_repair_sw: maint_repair_sw.clone(),
        maint_update_sw: maint_update_sw.clone(),
        maint_watch_sw: maint_watch_sw.clone(),
        maint_results_box,
        maint_history_box,
    };

    // Wire navigation buttons
    for (k, btn) in nav_btns.borrow().iter() {
        let key = k.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| c.switch_tab(&key));
    }

    // Wire discover global search
    {
        let c = ctx.clone();
        discover_search.connect_activate(move |entry| {
            let txt = entry.text().to_string();
            c.apps_search.set_text(&txt);
            c.switch_tab("apps");
            c.refresh_apps(false);
        });
    }

    // Wire games controls
    {
        let c = ctx.clone();
        games_search.connect_activate(move |_| c.refresh_games(false));
        let c2 = ctx.clone();
        g_search_btn.connect_clicked(move |_| c2.refresh_games(false));
        let c3 = ctx.clone();
        g_live_btn.connect_clicked(move |_| c3.refresh_games(true));
    }
    for (slug, btn) in games_store_pills.borrow().iter() {
        let sl = slug.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| {
            *c.games_store_filter.borrow_mut() = sl.clone();
            c.sync_game_pills();
            c.refresh_games(false);
        });
    }
    for (slug, btn) in games_proton_pills.borrow().iter() {
        let sl = slug.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| {
            *c.games_proton_filter.borrow_mut() = sl.clone();
            c.sync_game_pills();
            c.refresh_games(false);
        });
    }

    // Wire ArtCraft controls
    {
        let c = ctx.clone();
        artcraft_search.connect_changed(move |_| c.refresh_artcraft());
    }
    for (cat, btn) in artcraft_cat_pills.borrow().iter() {
        let cat_s = cat.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| {
            *c.artcraft_cat_filter.borrow_mut() = cat_s.clone();
            for (k, b) in c.artcraft_cat_pills.borrow().iter() {
                if *k == cat_s {
                    b.add_css_class("boru-store-pill-active");
                } else {
                    b.remove_css_class("boru-store-pill-active");
                }
            }
            c.refresh_artcraft();
        });
    }

    // Wire Apps controls
    {
        let c = ctx.clone();
        apps_search.connect_activate(move |_| c.refresh_apps(false));
        let c2 = ctx.clone();
        a_search_btn.connect_clicked(move |_| c2.refresh_apps(false));
        let c3 = ctx.clone();
        a_live_btn.connect_clicked(move |_| c3.refresh_apps(true));
    }
    for (src, btn) in apps_source_pills.borrow().iter() {
        let s = src.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| {
            *c.apps_source_filter.borrow_mut() = s.clone();
            c.sync_app_pills();
            c.refresh_apps(false);
        });
    }
    for (cat, btn) in apps_cat_pills.borrow().iter() {
        let cat_s = cat.clone();
        let c = ctx.clone();
        btn.connect_clicked(move |_| {
            *c.apps_cat_filter.borrow_mut() = cat_s.clone();
            c.sync_app_pills();
            c.refresh_apps(false);
        });
    }

    // Wire Watchlist & Proton & Maintenance controls
    {
        let c = ctx.clone();
        wl_check_btn.connect_clicked(move |_| {
            c.set_status("Fiyat takip listesi canlı kontrol ediliyor...");
            let c2 = c.clone();
            spawn_bg(
                || games::check_watchlist_live(true, None),
                move |alerts| {
                    c2.refresh_watchlist();
                    c2.shell
                        .show_toast(&format!("{} fiyat alarmı tetiklendi.", alerts.len()), "ok");
                },
            );
        });
        let c = ctx.clone();
        pr_fetch_btn.connect_clicked(move |_| c.fetch_proton_releases_ui());
        let c = ctx.clone();
        m_dry_btn.connect_clicked(move |_| c.run_maintenance_ui(true));
        let c = ctx.clone();
        m_run_btn.connect_clicked(move |_| c.run_maintenance_ui(false));
    }

    // Wire maintenance switches
    {
        let c = ctx.clone();
        side_maint_sw.connect_state_set(move |_, state| {
            if !c.updating_maint.get() {
                c.maint_master_sw.set_active(state);
            }
            glib::Propagation::Proceed
        });
        for sw in [
            &maint_master_sw,
            &maint_repair_sw,
            &maint_update_sw,
            &maint_watch_sw,
        ] {
            let c = ctx.clone();
            sw.connect_state_set(move |_, _| {
                if !c.updating_maint.get() {
                    let c2 = c.clone();
                    glib::idle_add_local_once(move || c2.persist_maint_cfg());
                }
                glib::Propagation::Proceed
            });
        }
    }

    // Initial data population
    ctx.sync_game_pills();
    ctx.sync_app_pills();
    ctx.sync_maint_switches();
    ctx.switch_tab(start_tab);
    ctx.refresh_games(false);
    ctx.refresh_artcraft();
    ctx.refresh_apps(false);
    ctx.refresh_watchlist();
    ctx.refresh_proton_local();
    ctx.refresh_maint_history();
    shell.present();
}

// --- CLI & Headless Self-Check ---

pub fn print_help() {
    println!(
        "boru-store — Börü OS v2.0 BörüStore (Saf Rust + GTK4)\n\
         \n\
         Kullanım:\n\
           boru-store [--tab <sekme>]                      BörüStore penceresini açar\n\
           boru-store --check                              GTK4 başlatmadan çevrimdışı duman testi\n\
           boru-store --help                               Bu yardım metnini gösterir\n\
           boru-store search [sorgu...] [--store S] [--proton P] [--offline] [--json]\n\
           boru-store apps [sorgu...] [--source S] [--category C] [--offline] [--json]\n\
           boru-store protondb <steam_app_id> [--offline] [--json]\n\
           boru-store check-alerts [--json]\n\
           boru-store proton list [--json]\n\
           boru-store proton set-default <ad>\n\
           boru-store maintain [--dry-run] [--repair-only] [--force] [--json]\n\
           boru-store maintain-config [--enable|--disable] [--interval N] [--exclude PKG] [--json]\n\
           boru-store daemon [--once]\n\
         \n\
         Sekmeler: discover | games | artcraft | apps | system | watchlist | proton | maintain"
    );
}

pub fn run_self_check() -> Result<(), String> {
    // 1. HTTPS-only URL enforcement
    if validate_https_url("http://example.com").is_ok()
        || validate_https_url("file:///etc/passwd").is_ok()
    {
        return Err("HTTPS-only doğrulayıcı güvensiz şemayı reddetmedi.".into());
    }
    validate_https_url("https://flathub.org/api/v2/search")?;

    // 2. FX & Turkish formatting
    let rates = default_fx_rates();
    let fx = fetch_fx_rates_try(None, false, false);
    if fx.rates.get("USD").copied().unwrap_or(0.0) <= 1.0 {
        return Err("FX varsayılan kur geçersiz.".into());
    }
    if format_try(Some(http_cache::convert_to_try(10.0, "USD", Some(&rates)))) != "₺385,00" {
        return Err("TL dönüşüm biçimlendirmesi beklenenden farklı.".into());
    }

    // 3. Curated catalog + ArtCraft + Games + ProtonDB
    let apps = catalog::search_unified_packages("", "all", "Tüm Kategoriler", false);
    if apps.is_empty() {
        return Err("Birleşik katalog boş döndü.".into());
    }
    let ac = catalog::load_artcraft_registry(None);
    if ac.len() < 10 {
        return Err("ArtCraft kataloğu beklenenden az öğe içeriyor.".into());
    }
    let deals = games::search_game_deals("", "best_price", "all", "linux_ready", false);
    if deals.cards.is_empty() {
        return Err("Oyun vitrini boş döndü.".into());
    }

    // 4. Maintain dry-run defaults & repair checks
    let td = http_cache::TempDirGuard::new("boru-store-check")?;
    let cfg_file = td.path().join("store-config.json");
    let log_file = td.path().join("store-log.json");
    let rec = maintainer::run_maintenance_cycle(true, false, false, Some(&cfg_file), Some(&log_file));
    if !rec.config.auto_maintain_enabled
        || !rec.config.auto_repair_enabled
        || !rec.config.auto_update_enabled
        || rec.repair.checks.is_empty()
    {
        return Err("maintain --dry-run varsayılanları veya checks listesi geçersiz.".into());
    }

    // 5. v2.0 CSS anti-pattern sanity (without embedding literal forbidden tokens)
    let forbidden_shadow = ["box", "shadow"].join("-");
    let forbidden_grad = ["linear", "gradient"].join("-");
    for mode in ["light", "dark"] {
        let css = build_suite_extra_css(mode);
        if !css.contains("border: none;")
            || !css.contains("border-radius: 16px;")
            || !css.contains("9999px 0px 0px 9999px")
            || css.contains(&forbidden_shadow)
            || css.contains(&forbidden_grad)
        {
            return Err(format!("CSS v2.0 anayasa denetimi başarısız ({mode})."));
        }
    }

    let _ = get_active_theme();
    println!("[boru-store] self-check OK");
    Ok(())
}

pub fn run_cli(args: &[String]) -> ExitCode {
    if args.is_empty() {
        return launch_gui("discover");
    }

    match args[0].as_str() {
        "--help" | "-h" => {
            print_help();
            ExitCode::SUCCESS
        }
        "--check" => match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-store] self-check HATA: {e}");
                ExitCode::FAILURE
            }
        },
        "--tab" => {
            let tab = args.get(1).map(String::as_str).unwrap_or("discover");
            launch_gui(tab)
        }
        "search" => cli_search(&args[1..]),
        "apps" => cli_apps(&args[1..]),
        "protondb" => cli_protondb(&args[1..]),
        "check-alerts" => cli_check_alerts(&args[1..]),
        "proton" => cli_proton(&args[1..]),
        "maintain" => cli_maintain(&args[1..]),
        "maintain-config" => cli_maintain_config(&args[1..]),
        "daemon" => cli_daemon(&args[1..]),
        other => {
            eprintln!("[boru-store] Bilinmeyen argüman: {other}");
            print_help();
            ExitCode::FAILURE
        }
    }
}

fn cli_search(args: &[String]) -> ExitCode {
    let mut query_parts = Vec::new();
    let mut store = "all".to_string();
    let mut proton = "all".to_string();
    let mut as_json = false;
    let mut allow_net = true;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--store" => {
                if let Some(v) = args.get(i + 1) {
                    store = v.clone();
                    i += 1;
                }
            }
            "--proton" => {
                if let Some(v) = args.get(i + 1) {
                    proton = v.clone();
                    i += 1;
                }
            }
            "--offline" => allow_net = false,
            "--json" => as_json = true,
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            other => query_parts.push(other.to_string()),
        }
        i += 1;
    }
    let res = games::search_game_deals(&query_parts.join(" "), "best_price", &store, &proton, allow_net);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
    } else {
        for c in res.cards.iter().take(20) {
            println!(
                "{} | {} | {} (-%{}) | {}",
                c.title,
                c.best_store,
                format_try(Some(c.best_price_try)),
                c.discount_pct,
                c.protondb.label
            );
        }
    }
    ExitCode::SUCCESS
}

fn cli_apps(args: &[String]) -> ExitCode {
    let mut query_parts = Vec::new();
    let mut source = "all".to_string();
    let mut category = "Tüm Kategoriler".to_string();
    let mut as_json = false;
    let mut allow_net = true;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--source" => {
                if let Some(v) = args.get(i + 1) {
                    source = v.clone();
                    i += 1;
                }
            }
            "--category" => {
                if let Some(v) = args.get(i + 1) {
                    category = v.clone();
                    i += 1;
                }
            }
            "--offline" => allow_net = false,
            "--json" => as_json = true,
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            other => query_parts.push(other.to_string()),
        }
        i += 1;
    }
    let items = catalog::search_unified_packages(&query_parts.join(" "), &source, &category, allow_net);
    if as_json {
        let payload = serde_json::json!({"items": items, "count": items.len()});
        println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
    } else {
        for it in items.iter().take(40) {
            println!("[{}] {} ({}) — {}", it.repo_label, it.name, it.id, it.platform);
        }
    }
    ExitCode::SUCCESS
}

fn cli_protondb(args: &[String]) -> ExitCode {
    let mut app_id = String::new();
    let mut as_json = false;
    let mut allow_net = true;
    for a in args {
        match a.as_str() {
            "--json" => as_json = true,
            "--offline" => allow_net = false,
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            other if app_id.is_empty() => app_id = other.to_string(),
            _ => {}
        }
    }
    if app_id.is_empty() {
        eprintln!("[boru-store] Kullanım: boru-store protondb <steam_app_id> [--json]");
        return ExitCode::FAILURE;
    }
    let res = games::fetch_protondb_summary(Some(&app_id), false, None, allow_net);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
    } else {
        println!("{app_id}: {} — {}", res.badge_text, res.detail);
    }
    ExitCode::SUCCESS
}

fn cli_check_alerts(args: &[String]) -> ExitCode {
    let as_json = args.iter().any(|a| a == "--json");
    let alerts = games::check_watchlist_live(true, None);
    if as_json {
        let payload = serde_json::json!({"alerts": alerts});
        println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
    } else {
        println!("[boru-store] {} fiyat düşüşü bildirildi.", alerts.len());
    }
    ExitCode::SUCCESS
}

fn cli_proton(args: &[String]) -> ExitCode {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    if sub == "set-default" {
        let Some(name) = args.get(1) else {
            eprintln!("[boru-store] Kullanım: boru-store proton set-default <ad>");
            return ExitCode::FAILURE;
        };
        let target = http_cache::proton_tools_dir().join(name);
        if !target.is_dir() {
            eprintln!("[boru-store] Hata: Proton dizini bulunamadı: {}", target.display());
            return ExitCode::FAILURE;
        }
        return match catalog::set_default_proton(name, &target, None, None) {
            Ok(_) => {
                println!("[boru-store] Varsayılan GE-Proton ayarlandı: {name} ({})", target.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("[boru-store] Hata: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let as_json = args.iter().any(|a| a == "--json");
    let items = catalog::list_installed_protons(None, None);
    if as_json {
        let payload = serde_json::json!({"protons": items});
        println!("{}", serde_json::to_string_pretty(&payload).unwrap_or_default());
    } else {
        for p in items {
            let mark = if p.is_default { " *" } else { "" };
            println!("{}{mark} -> {}", p.name, p.path);
        }
    }
    ExitCode::SUCCESS
}

fn cli_maintain(args: &[String]) -> ExitCode {
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let repair_only = args.iter().any(|a| a == "--repair-only");
    let force = args.iter().any(|a| a == "--force");
    let as_json = args.iter().any(|a| a == "--json");
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }
    let rec = maintainer::run_maintenance_cycle(dry_run, repair_only, force, None, None);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&rec).unwrap_or_default());
    } else {
        println!(
            "[boru-store] Bakım özeti: {} onarım, {} güncelleme (dry_run={dry_run})",
            rec.repair.repaired_count, rec.update.updated_count
        );
    }
    ExitCode::SUCCESS
}

fn cli_maintain_config(args: &[String]) -> ExitCode {
    let mut cfg = maintainer::load_maint_config(None);
    let mut dirty = false;
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--enable" => {
                cfg.auto_maintain_enabled = true;
                dirty = true;
            }
            "--disable" => {
                cfg.auto_maintain_enabled = false;
                dirty = true;
            }
            "--interval" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                    cfg.interval_minutes = v.clamp(15, 720);
                    dirty = true;
                    i += 1;
                }
            }
            "--exclude" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.excluded_apps.push(v.clone());
                    dirty = true;
                    i += 1;
                }
            }
            "--json" => as_json = true,
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
        i += 1;
    }
    if dirty {
        match maintainer::save_maint_config(&cfg, None) {
            Ok(saved) => cfg = saved,
            Err(e) => {
                eprintln!("[boru-store] Yapılandırma kaydedilemedi: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&cfg).unwrap_or_default());
    } else {
        println!(
            "[boru-store] Otomatik bakım: {} (aralık: {} dk)",
            if cfg.auto_maintain_enabled { "AÇIK" } else { "KAPALI" },
            cfg.interval_minutes
        );
    }
    ExitCode::SUCCESS
}

fn cli_daemon(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return ExitCode::SUCCESS;
    }
    let once = args.iter().any(|a| a == "--once");
    let code = maintainer::run_daemon(once, 45);
    if code == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_handles_unknown_length_and_phase_changes() {
        assert_eq!(progress_label(2048, 0, "İndiriliyor"), "İndiriliyor • 2.0 KB");
        assert_eq!(progress_label(1, 1, "SHA-512 doğrulanıyor"), "SHA-512 doğrulanıyor");
    }

    #[test]
    fn progress_is_bounded_without_overflow() {
        assert_eq!(progress_label(1, 4, "İndiriliyor"), "İndiriliyor • %25");
        assert_eq!(progress_label(u64::MAX, 3, "İndiriliyor"), "İndiriliyor • %100");
    }
}
