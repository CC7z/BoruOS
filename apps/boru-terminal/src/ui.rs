//! Börü OS v2.0 GTK4 UI for BörüTerminal (hover-triggered drawer, split panes, SU toggle, BörüWin C:\).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::{spawn_detached, BoruWindowShell, ThemeController};
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, Button, DropTarget, Entry, EventControllerFocus,
    EventControllerKey, EventControllerMotion, GestureClick, Label, Orientation, Overlay, Paned,
    PolicyType, Popover, PropagationPhase, Revealer, RevealerTransitionType, Scale,
    ScrolledWindow, Stack, Switch, ToggleButton, Widget,
};

use crate::proc_inspect::{
    build_tr_pcre2_pattern, decode_osc7_uri, is_pid_tree_root, read_cwd_for_pid, shell_quote_path,
};
use crate::profiles::{
    build_term_env, builtin_profiles, load_config, resolve_profile_argv, resolve_shell_command,
    save_config, su_escalate_command, vte_colors_for_mode, CursorShape, TermProfile,
    TerminalConfig,
};
use crate::vte_ffi::VteTerminalWidget;

struct PaneEntry {
    id: u64,
    vte: VteTerminalWidget,
    container: GtkBox,
    indicator: GtkBox,
    pid: i32,
    is_win: bool,
    is_root: bool,
    custom_title: String,
    last_cwd: PathBuf,
}

struct TabEntry {
    id: u64,
    title: String,
    manual_title: Option<String>,
    root_box: GtkBox,
    active_pane_id: u64,
    panes: Vec<u64>,
    renaming: bool,
}

struct AppState {
    shell: BoruWindowShell,
    theme: ThemeController,
    config: TerminalConfig,
    is_dark_applied: bool,
    next_tab_id: u64,
    next_pane_id: u64,
    tabs: Vec<TabEntry>,
    panes: HashMap<u64, PaneEntry>,
    active_tab_idx: usize,
    default_cwd: PathBuf,

    // Top UI controls
    stack: Stack,
    tab_strip: GtkBox,
    su_pill: GtkBox,
    su_switch: Switch,
    root_revealer: Revealer,
    search_revealer: Revealer,
    search_entry: Entry,
    search_tr_btn: ToggleButton,
    search_case_btn: ToggleButton,
    search_regex_btn: ToggleButton,
    search_status: Label,
    settings_revealer: Revealer,

    // Hover sidebar drawer
    drawer_revealer: Revealer,
    drawer_custom_box: GtkBox,
    drawer_tabs_box: GtkBox,
    drawer_form_rev: Revealer,
    drawer_hovered: bool,
    edge_hovered: bool,
    drawer_form_focused: bool,
    drawer_close_gen: u64,
    sidebar_pinned: bool,

    // Reentrancy guard
    su_syncing: Rc<Cell<bool>>,
    fullscreen: bool,
}

impl AppState {
    fn active_tab(&self) -> Option<&TabEntry> {
        self.tabs.get(self.active_tab_idx)
    }

    fn active_pane_id(&self) -> Option<u64> {
        self.active_tab().map(|t| t.active_pane_id)
    }

    fn effective_is_dark(&self) -> bool {
        self.config.always_dark || self.theme.mode() == "dark"
    }

    fn active_pane_cwd(&self) -> PathBuf {
        if let Some(pid_key) = self.active_pane_id() {
            if let Some(pane) = self.panes.get(&pid_key) {
                if let Some(uri) = pane.vte.current_directory_uri() {
                    if let Some(p) = decode_osc7_uri(&uri) {
                        if p.is_dir() {
                            return p;
                        }
                    }
                }
                if pane.pid > 0 {
                    if let Some(p) = read_cwd_for_pid(pane.pid) {
                        return p;
                    }
                }
                if pane.last_cwd.is_dir() {
                    return pane.last_cwd.clone();
                }
            }
        }
        if self.default_cwd.is_dir() {
            self.default_cwd.clone()
        } else {
            PathBuf::from("/")
        }
    }

    fn apply_visuals_to_pane(&self, pane: &PaneEntry) {
        let colors = vte_colors_for_mode(self.effective_is_dark());
        pane.vte.set_font("JetBrains Mono", self.config.font_size);
        pane.vte.set_colors(&colors, self.config.opacity);
        pane.vte.set_cursor_shape(self.config.cursor_shape);
        pane.vte.set_scrollback(self.config.scrollback_lines);
    }

    fn apply_visuals_all(&mut self) {
        let is_dark = self.effective_is_dark();
        self.is_dark_applied = is_dark;
        let colors = vte_colors_for_mode(is_dark);
        for pane in self.panes.values() {
            pane.vte.set_font("JetBrains Mono", self.config.font_size);
            pane.vte.set_colors(&colors, self.config.opacity);
            pane.vte.set_cursor_shape(self.config.cursor_shape);
            pane.vte.set_scrollback(self.config.scrollback_lines);
        }
    }

    fn sync_indicators_and_header(&self) {
        let active_pane_id = self.active_pane_id();
        let mut active_is_root = false;
        let mut active_subtitle = String::from("Börü OS • VTE4");

        for pane in self.panes.values() {
            pane.indicator
                .remove_css_class("boru-term-pane-indicator-active");
            pane.indicator
                .remove_css_class("boru-term-pane-indicator-root");
            if Some(pane.id) == active_pane_id {
                pane.indicator
                    .add_css_class("boru-term-pane-indicator-active");
                if pane.is_root {
                    pane.indicator
                        .add_css_class("boru-term-pane-indicator-root");
                    active_is_root = true;
                }
                let cwd_str = pane.last_cwd.to_string_lossy();
                let short_cwd = abbreviate_home(&cwd_str);
                active_subtitle = if pane.is_root {
                    format!("ROOT • {short_cwd}")
                } else if pane.is_win {
                    format!("C:\\ • {short_cwd}")
                } else {
                    short_cwd
                };
            }
        }

        self.su_syncing.set(true);
        self.su_switch.set_active(active_is_root);
        self.su_syncing.set(false);

        if active_is_root {
            self.su_pill.add_css_class("boru-term-su-pill-root");
        } else {
            self.su_pill.remove_css_class("boru-term-su-pill-root");
        }
        self.root_revealer.set_reveal_child(active_is_root);

        if let Some(tab) = self.active_tab() {
            let tab_title = tab.manual_title.as_deref().unwrap_or(&tab.title);
            self.shell
                .set_header_title(&format!("Terminal — {tab_title}"), &active_subtitle);
        } else {
            self.shell.set_header_title("Terminal", "Börü OS • VTE4");
        }
    }

    fn tab_has_root(&self, tab: &TabEntry) -> bool {
        tab.panes
            .iter()
            .filter_map(|id| self.panes.get(id))
            .any(|p| p.is_root)
    }

    fn tab_has_win(&self, tab: &TabEntry) -> bool {
        tab.panes
            .iter()
            .filter_map(|id| self.panes.get(id))
            .any(|p| p.is_win)
    }
}

#[derive(Clone)]
struct SpawnRequest {
    title: String,
    cwd: PathBuf,
    argv: Vec<String>,
    is_win: bool,
    is_root: bool,
}

pub fn launch_window(
    app: &Application,
    start_cwd: PathBuf,
    start_win: bool,
    start_win_cmd: bool,
    start_su: bool,
    exec_cmd: Vec<String>,
) {
    let theme = ThemeController::install();
    let config = load_config();
    let shell = BoruWindowShell::new(app, "Terminal", "Börü OS • VTE4", 1140, 690, true);

    let su_syncing = Rc::new(Cell::new(false));
    let is_dark_initial = config.always_dark || theme.mode() == "dark";
    if config.always_dark {
        theme.apply("dark");
    }

    // Main floating sheet
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.add_css_class("boru-term-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);

    // Top capsule bar
    let topbar = GtkBox::new(Orientation::Horizontal, 6);
    topbar.add_css_class("boru-term-topbar");
    topbar.set_hexpand(true);

    let tab_strip = GtkBox::new(Orientation::Horizontal, 4);
    tab_strip.set_valign(Align::Center);
    let tab_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Automatic)
        .vscrollbar_policy(PolicyType::Never)
        .hexpand(true)
        .build();
    tab_scroll.set_child(Some(&tab_strip));
    topbar.append(&tab_scroll);

    let btn_new_bash = make_flat_btn("+ Bash", "Yeni Linux kabuk sekmesi (Ctrl+Shift+T)");
    let btn_new_win = Button::with_label("+ Win (C:\\)");
    btn_new_win.add_css_class("boru-btn-primary");
    btn_new_win.set_tooltip_text(Some("Sanal C:\\ (PowerShell) sekmesi aç"));
    btn_new_win.set_focusable(false);

    // SU toggle pill
    let su_pill = GtkBox::new(Orientation::Horizontal, 6);
    su_pill.add_css_class("boru-term-su-pill");
    su_pill.set_valign(Align::Center);
    su_pill.set_tooltip_text(Some("Aktif panelde Root (SU) oturumunu aç / kapat"));
    let su_lbl = Label::new(Some("SU"));
    su_lbl.add_css_class("boru-term-su-label");
    let su_switch = Switch::new();
    su_switch.add_css_class("boru-su-switch");
    su_switch.set_valign(Align::Center);
    su_switch.set_focusable(false);
    su_pill.append(&su_lbl);
    su_pill.append(&su_switch);

    let btn_split_v = make_flat_btn("Dikey", "Paneli dikey böl (Ctrl+Shift+D)");
    let btn_split_h = make_flat_btn("Yatay", "Paneli yatay böl (Ctrl+Shift+E)");
    let btn_search = make_flat_btn("Ara", "Terminal içinde Türkçe duyarsız arama (Ctrl+Shift+F)");
    let btn_settings = make_flat_btn("Ayarlar", "Görünüm, opaklık, font ve imleç ayarları");
    let btn_full = make_flat_btn("⛶", "Tam ekran (F11)");

    topbar.append(&btn_new_bash);
    topbar.append(&btn_new_win);
    topbar.append(&su_pill);
    topbar.append(&btn_split_v);
    topbar.append(&btn_split_h);
    topbar.append(&btn_search);
    topbar.append(&btn_settings);
    topbar.append(&btn_full);

    // Root warning banner
    let root_revealer = Revealer::new();
    root_revealer.set_transition_type(RevealerTransitionType::SlideDown);
    root_revealer.set_transition_duration(160);
    root_revealer.set_reveal_child(false);

    let root_banner = GtkBox::new(Orientation::Horizontal, 10);
    root_banner.add_css_class("boru-term-root-banner");
    let root_text = Label::new(Some(
        "ROOT / SU OTURUMU AKTİF — Yönetici yetkisiyle çalışıyorsunuz",
    ));
    root_text.set_xalign(0.0);
    root_text.set_hexpand(true);
    let btn_exit_root = Button::with_label("Normal Kullanıcıya Dön");
    btn_exit_root.add_css_class("boru-btn");
    btn_exit_root.set_focusable(false);
    root_banner.append(&root_text);
    root_banner.append(&btn_exit_root);
    root_revealer.set_child(Some(&root_banner));

    // Search bar
    let search_revealer = Revealer::new();
    search_revealer.set_transition_type(RevealerTransitionType::SlideDown);
    search_revealer.set_transition_duration(160);
    search_revealer.set_reveal_child(false);

    let search_bar = GtkBox::new(Orientation::Horizontal, 6);
    search_bar.add_css_class("boru-term-searchbar");
    let search_entry = Entry::builder()
        .placeholder_text("Terminalde ara (Türkçe duyarsız)...")
        .hexpand(true)
        .build();
    let btn_prev = make_flat_btn("◀", "Önceki eşleşme (Shift+Enter)");
    let btn_next = make_flat_btn("▶", "Sonraki eşleşme (Enter)");
    let search_tr_btn = make_toggle_pill("TR", "Türkçe karakter duyarsızlığı (i/ı/İ, g/ğ, u/ü, s/ş, o/ö, c/ç)", true);
    let search_case_btn = make_toggle_pill("Aa", "Büyük/küçük harf duyarlı", false);
    let search_regex_btn = make_toggle_pill(".*", "Düzenli ifade (PCRE2)", false);
    let search_status = Label::new(Some(""));
    search_status.add_css_class("boru-caption");
    search_status.add_css_class("boru-mono");
    let btn_search_close = make_flat_btn("×", "Aramayı kapat (Esc)");

    search_bar.append(&search_entry);
    search_bar.append(&search_status);
    search_bar.append(&btn_prev);
    search_bar.append(&btn_next);
    search_bar.append(&search_tr_btn);
    search_bar.append(&search_case_btn);
    search_bar.append(&search_regex_btn);
    search_bar.append(&btn_search_close);
    search_revealer.set_child(Some(&search_bar));

    // Settings drawer
    let settings_revealer = Revealer::new();
    settings_revealer.set_transition_type(RevealerTransitionType::SlideDown);
    settings_revealer.set_transition_duration(160);
    settings_revealer.set_reveal_child(false);

    let settings_box = GtkBox::new(Orientation::Vertical, 10);
    settings_box.add_css_class("boru-term-settings");

    let row_sliders = GtkBox::new(Orientation::Horizontal, 16);

    // Font size 12px knobless slider
    let font_col = GtkBox::new(Orientation::Vertical, 4);
    font_col.set_hexpand(true);
    let font_hdr = GtkBox::new(Orientation::Horizontal, 6);
    let font_lbl = Label::new(Some("Yazı Boyutu"));
    font_lbl.add_css_class("boru-caption");
    font_lbl.set_hexpand(true);
    font_lbl.set_xalign(0.0);
    let font_val_lbl = Label::new(Some(&format!("{:.0} pt", config.font_size)));
    font_val_lbl.add_css_class("boru-caption");
    font_val_lbl.add_css_class("boru-mono");
    font_hdr.append(&font_lbl);
    font_hdr.append(&font_val_lbl);
    let font_scale = Scale::with_range(Orientation::Horizontal, 8.0, 28.0, 1.0);
    font_scale.set_value(config.font_size);
    font_scale.set_draw_value(false);
    font_scale.set_hexpand(true);
    font_col.append(&font_hdr);
    font_col.append(&font_scale);

    // Opacity 12px knobless slider
    let op_col = GtkBox::new(Orientation::Vertical, 4);
    op_col.set_hexpand(true);
    let op_hdr = GtkBox::new(Orientation::Horizontal, 6);
    let op_lbl = Label::new(Some("Terminal Opaklığı"));
    op_lbl.add_css_class("boru-caption");
    op_lbl.set_hexpand(true);
    op_lbl.set_xalign(0.0);
    let op_val_lbl = Label::new(Some(&format!("{:.0}%", config.opacity * 100.0)));
    op_val_lbl.add_css_class("boru-caption");
    op_val_lbl.add_css_class("boru-mono");
    op_hdr.append(&op_lbl);
    op_hdr.append(&op_val_lbl);
    let op_scale = Scale::with_range(Orientation::Horizontal, 55.0, 100.0, 1.0);
    op_scale.set_value(config.opacity * 100.0);
    op_scale.set_draw_value(false);
    op_scale.set_hexpand(true);
    op_col.append(&op_hdr);
    op_col.append(&op_scale);

    row_sliders.append(&font_col);
    row_sliders.append(&op_col);

    let row_opts = GtkBox::new(Orientation::Horizontal, 14);
    row_opts.set_valign(Align::Center);

    let dark_wrap = GtkBox::new(Orientation::Horizontal, 8);
    dark_wrap.set_valign(Align::Center);
    let dark_lbl = Label::new(Some("Her Zaman Koyu (RAL 7016)"));
    dark_lbl.add_css_class("boru-caption");
    let dark_switch = Switch::new();
    dark_switch.set_active(config.always_dark);
    dark_switch.set_focusable(false);
    dark_wrap.append(&dark_lbl);
    dark_wrap.append(&dark_switch);

    let cursor_wrap = GtkBox::new(Orientation::Horizontal, 8);
    cursor_wrap.set_valign(Align::Center);
    let cursor_lbl = Label::new(Some("İmleç"));
    cursor_lbl.add_css_class("boru-caption");
    let seg_box = GtkBox::new(Orientation::Horizontal, 2);
    seg_box.add_css_class("boru-segmented");
    let btn_cur_block = make_seg_btn("Blok", config.cursor_shape == CursorShape::Block);
    let btn_cur_beam = make_seg_btn("Çizgi", config.cursor_shape == CursorShape::IBeam);
    let btn_cur_under = make_seg_btn("Alt Çizgi", config.cursor_shape == CursorShape::Underline);
    seg_box.append(&btn_cur_block);
    seg_box.append(&btn_cur_beam);
    seg_box.append(&btn_cur_under);
    cursor_wrap.append(&cursor_lbl);
    cursor_wrap.append(&seg_box);

    let spacer_opt = GtkBox::new(Orientation::Horizontal, 0);
    spacer_opt.set_hexpand(true);
    let btn_clear_term = make_flat_btn("Ekranı Temizle / Sıfırla", "Aktif panel geçmişini temizle (Ctrl+Shift+K)");

    row_opts.append(&dark_wrap);
    row_opts.append(&cursor_wrap);
    row_opts.append(&spacer_opt);
    row_opts.append(&btn_clear_term);

    settings_box.append(&row_sliders);
    settings_box.append(&row_opts);
    settings_revealer.set_child(Some(&settings_box));

    // Tab stack
    let stack = Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.set_margin_start(6);
    stack.set_margin_end(6);
    stack.set_margin_bottom(6);

    sheet.append(&topbar);
    sheet.append(&root_revealer);
    sheet.append(&search_revealer);
    sheet.append(&settings_revealer);
    sheet.append(&stack);

    // Overlay with hover-triggered left translucent drawer
    let overlay = Overlay::new();
    overlay.set_child(Some(&sheet));

    let hover_edge = GtkBox::new(Orientation::Vertical, 0);
    hover_edge.add_css_class("boru-term-hover-edge");
    hover_edge.set_size_request(10, -1);
    hover_edge.set_halign(Align::Start);
    hover_edge.set_valign(Align::Fill);
    hover_edge.set_vexpand(true);
    let edge_handle = GtkBox::new(Orientation::Vertical, 0);
    edge_handle.add_css_class("boru-term-edge-handle");
    edge_handle.set_valign(Align::Center);
    edge_handle.set_halign(Align::Start);
    let edge_top_sp = GtkBox::new(Orientation::Vertical, 0);
    edge_top_sp.set_vexpand(true);
    let edge_bot_sp = GtkBox::new(Orientation::Vertical, 0);
    edge_bot_sp.set_vexpand(true);
    hover_edge.append(&edge_top_sp);
    hover_edge.append(&edge_handle);
    hover_edge.append(&edge_bot_sp);
    overlay.add_overlay(&hover_edge);

    let drawer_revealer = Revealer::new();
    drawer_revealer.set_transition_type(RevealerTransitionType::SlideRight);
    drawer_revealer.set_transition_duration(180);
    drawer_revealer.set_reveal_child(false);
    drawer_revealer.set_halign(Align::Start);
    drawer_revealer.set_valign(Align::Fill);
    drawer_revealer.set_vexpand(true);

    let drawer = GtkBox::new(Orientation::Vertical, 10);
    drawer.add_css_class("boru-term-drawer");
    drawer.set_size_request(256, -1);
    drawer.set_vexpand(true);

    let drawer_hdr = GtkBox::new(Orientation::Horizontal, 6);
    drawer_hdr.set_margin_end(10);
    let drawer_title = Label::new(Some("Profiller ve Sekmeler"));
    drawer_title.add_css_class("boru-heading");
    drawer_title.set_xalign(0.0);
    drawer_title.set_hexpand(true);
    let drawer_pin_btn = ToggleButton::with_label("Sabitle");
    drawer_pin_btn.add_css_class("boru-tab");
    drawer_pin_btn.set_focusable(false);
    drawer_pin_btn.set_tooltip_text(Some("Yan paneli açık tut"));
    drawer_hdr.append(&drawer_title);
    drawer_hdr.append(&drawer_pin_btn);
    drawer.append(&drawer_hdr);

    let drawer_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .vexpand(true)
        .build();
    let drawer_inner = GtkBox::new(Orientation::Vertical, 12);

    let sec_builtin = Label::new(Some("HIZLI PROFİLLER"));
    sec_builtin.add_css_class("boru-section-label");
    sec_builtin.set_xalign(0.0);
    drawer_inner.append(&sec_builtin);

    let drawer_builtin_box = GtkBox::new(Orientation::Vertical, 4);
    drawer_inner.append(&drawer_builtin_box);

    let custom_hdr = GtkBox::new(Orientation::Horizontal, 6);
    custom_hdr.set_margin_end(10);
    let sec_custom = Label::new(Some("ÖZEL PROFİLLER"));
    sec_custom.add_css_class("boru-section-label");
    sec_custom.set_xalign(0.0);
    sec_custom.set_hexpand(true);
    let btn_toggle_custom_form = make_flat_btn("+ Ekle", "Yeni özel SSH veya komut profili oluştur");
    custom_hdr.append(&sec_custom);
    custom_hdr.append(&btn_toggle_custom_form);
    drawer_inner.append(&custom_hdr);

    // Inline custom profile form
    let drawer_form_rev = Revealer::new();
    drawer_form_rev.set_transition_type(RevealerTransitionType::SlideDown);
    drawer_form_rev.set_transition_duration(140);
    drawer_form_rev.set_reveal_child(false);
    let form_card = GtkBox::new(Orientation::Vertical, 6);
    form_card.add_css_class("boru-card-tight");
    form_card.set_margin_end(10);
    let entry_prof_name = Entry::builder().placeholder_text("Profil adı (ör. Sunucu SSH)").build();
    let entry_prof_cmd = Entry::builder().placeholder_text("Komut (ör. ssh user@host)").build();
    let entry_prof_cwd = Entry::builder().placeholder_text("Başlangıç dizini (opsiyonel)").build();
    let form_btns = GtkBox::new(Orientation::Horizontal, 6);
    let btn_prof_save = Button::with_label("Kaydet");
    btn_prof_save.add_css_class("boru-btn-primary");
    let btn_prof_cancel = make_flat_btn("Vazgeç", "Formu kapat");
    form_btns.append(&btn_prof_save);
    form_btns.append(&btn_prof_cancel);
    form_card.append(&entry_prof_name);
    form_card.append(&entry_prof_cmd);
    form_card.append(&entry_prof_cwd);
    form_card.append(&form_btns);
    drawer_form_rev.set_child(Some(&form_card));
    drawer_inner.append(&drawer_form_rev);

    let drawer_custom_box = GtkBox::new(Orientation::Vertical, 4);
    drawer_inner.append(&drawer_custom_box);

    let sec_tabs = Label::new(Some("AÇIK SEKMELER"));
    sec_tabs.add_css_class("boru-section-label");
    sec_tabs.set_xalign(0.0);
    drawer_inner.append(&sec_tabs);

    let drawer_tabs_box = GtkBox::new(Orientation::Vertical, 4);
    drawer_inner.append(&drawer_tabs_box);

    drawer_scroll.set_child(Some(&drawer_inner));
    drawer.append(&drawer_scroll);
    drawer_revealer.set_child(Some(&drawer));
    overlay.add_overlay(&drawer_revealer);

    shell.set_body(&overlay);

    let state = Rc::new(RefCell::new(AppState {
        shell: shell.clone(),
        theme,
        config,
        is_dark_applied: is_dark_initial,
        next_tab_id: 1,
        next_pane_id: 1,
        tabs: Vec::new(),
        panes: HashMap::new(),
        active_tab_idx: 0,
        default_cwd: if start_cwd.is_dir() {
            start_cwd.clone()
        } else {
            glib::home_dir()
        },
        stack,
        tab_strip,
        su_pill,
        su_switch: su_switch.clone(),
        root_revealer,
        search_revealer: search_revealer.clone(),
        search_entry: search_entry.clone(),
        search_tr_btn: search_tr_btn.clone(),
        search_case_btn: search_case_btn.clone(),
        search_regex_btn: search_regex_btn.clone(),
        search_status,
        settings_revealer: settings_revealer.clone(),
        drawer_revealer: drawer_revealer.clone(),
        drawer_custom_box,
        drawer_tabs_box,
        drawer_form_rev: drawer_form_rev.clone(),
        drawer_hovered: false,
        edge_hovered: false,
        drawer_form_focused: false,
        drawer_close_gen: 0,
        sidebar_pinned: false,
        su_syncing,
        fullscreen: false,
    }));

    // Build built-in profiles in drawer
    for prof in builtin_profiles() {
        let btn = Button::new();
        btn.add_css_class("boru-nav-item");
        btn.set_focusable(false);
        let row = GtkBox::new(Orientation::Horizontal, 6);
        let lbl = Label::new(Some(&prof.name));
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        row.append(&lbl);
        if prof.is_win {
            let b = Label::new(Some("C:\\"));
            b.add_css_class("boru-term-badge-win");
            row.append(&b);
        } else if prof.is_root {
            let b = Label::new(Some("SU"));
            b.add_css_class("boru-term-badge-root");
            row.append(&b);
        }
        btn.set_child(Some(&row));
        let st = state.clone();
        let prof_cl = prof.clone();
        btn.connect_clicked(move |_| {
            let cwd = prof_cl
                .cwd
                .as_ref()
                .map(|c| expand_tilde(c))
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| st.borrow().active_pane_cwd());
            let argv = resolve_profile_argv(&prof_cl);
            let req = SpawnRequest {
                title: prof_cl.name.clone(),
                cwd,
                argv,
                is_win: prof_cl.is_win,
                is_root: prof_cl.is_root,
            };
            add_tab(&st, req);
            maybe_schedule_drawer_close(&st);
        });
        drawer_builtin_box.append(&btn);
    }

    // Hover triggers for left translucent drawer
    {
        let m_edge = EventControllerMotion::new();
        let st_in = state.clone();
        m_edge.connect_enter(move |_, _, _| {
            let mut s = st_in.borrow_mut();
            s.edge_hovered = true;
            s.drawer_close_gen = s.drawer_close_gen.wrapping_add(1);
            s.drawer_revealer.set_reveal_child(true);
        });
        let st_out = state.clone();
        m_edge.connect_leave(move |_| {
            st_out.borrow_mut().edge_hovered = false;
            maybe_schedule_drawer_close(&st_out);
        });
        hover_edge.add_controller(m_edge);

        let m_draw = EventControllerMotion::new();
        let st_in = state.clone();
        m_draw.connect_enter(move |_, _, _| {
            let mut s = st_in.borrow_mut();
            s.drawer_hovered = true;
            s.drawer_close_gen = s.drawer_close_gen.wrapping_add(1);
            s.drawer_revealer.set_reveal_child(true);
        });
        let st_out = state.clone();
        m_draw.connect_leave(move |_| {
            st_out.borrow_mut().drawer_hovered = false;
            maybe_schedule_drawer_close(&st_out);
        });
        drawer.add_controller(m_draw);
    }

    // Pin button
    {
        let st = state.clone();
        drawer_pin_btn.connect_toggled(move |tb| {
            let pinned = tb.is_active();
            let mut s = st.borrow_mut();
            s.sidebar_pinned = pinned;
            if pinned {
                s.drawer_close_gen = s.drawer_close_gen.wrapping_add(1);
                s.drawer_revealer.set_reveal_child(true);
            } else {
                drop(s);
                maybe_schedule_drawer_close(&st);
            }
        });
    }

    // Track focus inside custom profile form entries so drawer never collapses while typing
    for ent in [&entry_prof_name, &entry_prof_cmd, &entry_prof_cwd] {
        let fc = EventControllerFocus::new();
        let st_in = state.clone();
        fc.connect_enter(move |_| {
            let mut s = st_in.borrow_mut();
            s.drawer_form_focused = true;
            s.drawer_close_gen = s.drawer_close_gen.wrapping_add(1);
        });
        let st_out = state.clone();
        fc.connect_leave(move |_| {
            st_out.borrow_mut().drawer_form_focused = false;
            maybe_schedule_drawer_close(&st_out);
        });
        ent.add_controller(fc);
    }

    {
        let st = state.clone();
        let name_e = entry_prof_name.clone();
        btn_toggle_custom_form.connect_clicked(move |_| {
            let show = !st.borrow().drawer_form_rev.reveals_child();
            st.borrow().drawer_form_rev.set_reveal_child(show);
            if show {
                name_e.grab_focus();
            } else {
                maybe_schedule_drawer_close(&st);
            }
        });
    }

    {
        let st = state.clone();
        btn_prof_cancel.connect_clicked(move |_| {
            st.borrow().drawer_form_rev.set_reveal_child(false);
            st.borrow_mut().drawer_form_focused = false;
            maybe_schedule_drawer_close(&st);
        });
    }

    {
        let st = state.clone();
        let ne = entry_prof_name.clone();
        let ce = entry_prof_cmd.clone();
        let de = entry_prof_cwd.clone();
        btn_prof_save.connect_clicked(move |_| {
            let name = ne.text().trim().to_string();
            let command = ce.text().trim().to_string();
            let cwd_txt = de.text().trim().to_string();
            if name.is_empty() || command.is_empty() {
                st.borrow()
                    .shell
                    .show_toast("Profil adı ve komut boş olamaz", "warn");
                return;
            }
            let id = format!(
                "custom-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
            let prof = TermProfile {
                id,
                name,
                command,
                cwd: if cwd_txt.is_empty() {
                    None
                } else {
                    Some(cwd_txt)
                },
                is_win: false,
                is_root: false,
                builtin: false,
            };
            {
                let mut s = st.borrow_mut();
                s.config.custom_profiles.push(prof);
                if let Err(err) = save_config(&s.config) {
                    s.shell.show_toast(&err, "danger");
                } else {
                    s.shell.show_toast("Özel profil kaydedildi", "ok");
                }
                s.drawer_form_rev.set_reveal_child(false);
                s.drawer_form_focused = false;
            }
            ne.set_text("");
            ce.set_text("");
            de.set_text("");
            rebuild_custom_profiles(&st);
        });
    }

    // Top bar actions
    {
        let st = state.clone();
        btn_new_bash.connect_clicked(move |_| {
            let cwd = st.borrow().active_pane_cwd();
            add_tab(
                &st,
                SpawnRequest {
                    title: "bash".into(),
                    cwd,
                    argv: resolve_shell_command(false, false, false, &[]),
                    is_win: false,
                    is_root: false,
                },
            );
        });
    }

    {
        let st = state.clone();
        btn_new_win.connect_clicked(move |_| {
            let cwd = st.borrow().active_pane_cwd();
            add_tab(
                &st,
                SpawnRequest {
                    title: "BörüWin (C:\\)".into(),
                    cwd,
                    argv: resolve_shell_command(true, false, false, &[]),
                    is_win: true,
                    is_root: false,
                },
            );
        });
    }

    {
        let st = state.clone();
        su_switch.connect_state_set(move |_sw, want_root| {
            let syncing = st.borrow().su_syncing.get();
            if !syncing {
                toggle_su_in_active_pane(&st, want_root);
            }
            glib::Propagation::Proceed
        });
    }

    {
        let st = state.clone();
        btn_exit_root.connect_clicked(move |_| {
            toggle_su_in_active_pane(&st, false);
        });
    }

    {
        let st = state.clone();
        btn_split_v.connect_clicked(move |_| split_active_pane(&st, Orientation::Horizontal));
    }
    {
        let st = state.clone();
        btn_split_h.connect_clicked(move |_| split_active_pane(&st, Orientation::Vertical));
    }

    {
        let st = state.clone();
        btn_search.connect_clicked(move |_| toggle_search(&st, None));
    }
    {
        let st = state.clone();
        btn_search_close.connect_clicked(move |_| toggle_search(&st, Some(false)));
    }
    {
        let st = state.clone();
        btn_settings.connect_clicked(move |_| {
            let rev = st.borrow().settings_revealer.clone();
            rev.set_reveal_child(!rev.reveals_child());
        });
    }
    {
        let st = state.clone();
        btn_full.connect_clicked(move |_| toggle_fullscreen(&st));
    }

    // Search signals
    {
        let st = state.clone();
        search_entry.connect_changed(move |_| {
            update_search_regex(&st);
        });
        let st = state.clone();
        search_entry.connect_activate(move |_| {
            search_step(&st, true);
        });
        let ek = EventControllerKey::new();
        let st_k = state.clone();
        ek.connect_key_pressed(move |_, key, _, mods| {
            if key == gdk::Key::Escape {
                toggle_search(&st_k, Some(false));
                return glib::Propagation::Stop;
            }
            if (key == gdk::Key::Return || key == gdk::Key::KP_Enter)
                && mods.contains(gdk::ModifierType::SHIFT_MASK)
            {
                search_step(&st_k, false);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        search_entry.add_controller(ek);

        let st = state.clone();
        btn_prev.connect_clicked(move |_| search_step(&st, false));
        let st = state.clone();
        btn_next.connect_clicked(move |_| search_step(&st, true));
        for tb in [&search_tr_btn, &search_case_btn, &search_regex_btn] {
            let st = state.clone();
            tb.connect_toggled(move |_| update_search_regex(&st));
        }
    }

    // Settings controls
    {
        let st = state.clone();
        let lbl = font_val_lbl.clone();
        font_scale.connect_value_changed(move |sc| {
            let v = sc.value().round().clamp(8.0, 28.0);
            lbl.set_label(&format!("{v:.0} pt"));
            let mut s = st.borrow_mut();
            s.config.font_size = v;
            s.apply_visuals_all();
            let _ = save_config(&s.config);
        });
    }
    {
        let st = state.clone();
        let lbl = op_val_lbl.clone();
        op_scale.connect_value_changed(move |sc| {
            let pct = sc.value().round().clamp(55.0, 100.0);
            lbl.set_label(&format!("{pct:.0}%"));
            let mut s = st.borrow_mut();
            s.config.opacity = pct / 100.0;
            s.apply_visuals_all();
            let _ = save_config(&s.config);
        });
    }
    {
        let st = state.clone();
        dark_switch.connect_state_set(move |_, active| {
            let mut s = st.borrow_mut();
            s.config.always_dark = active;
            if active {
                s.theme.apply("dark");
            } else {
                let m = s.theme.mode();
                s.theme.apply(&m);
            }
            s.apply_visuals_all();
            let _ = save_config(&s.config);
            glib::Propagation::Proceed
        });
    }
    {
        let buttons = [
            (btn_cur_block.clone(), CursorShape::Block),
            (btn_cur_beam.clone(), CursorShape::IBeam),
            (btn_cur_under.clone(), CursorShape::Underline),
        ];
        for (btn, shape) in &buttons {
            let st = state.clone();
            let all_btns = buttons.clone();
            let sh = *shape;
            btn.connect_clicked(move |_| {
                for (b, s_item) in &all_btns {
                    if *s_item == sh {
                        b.add_css_class("boru-seg-btn-active");
                    } else {
                        b.remove_css_class("boru-seg-btn-active");
                    }
                }
                let mut s = st.borrow_mut();
                s.config.cursor_shape = sh;
                s.apply_visuals_all();
                let _ = save_config(&s.config);
            });
        }
    }
    {
        let st = state.clone();
        btn_clear_term.connect_clicked(move |_| reset_active_pane(&st));
    }

    // Window-level shortcuts (Capture phase so VTE doesn't swallow Ctrl+Shift combos)
    {
        let key_ctrl = EventControllerKey::new();
        key_ctrl.set_propagation_phase(PropagationPhase::Capture);
        let st = state.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, mods| {
            handle_window_key(&st, key, mods)
        });
        shell.window.add_controller(key_ctrl);
    }

    // Populate custom profiles & launch initial tab
    rebuild_custom_profiles(&state);

    let init_title = if !exec_cmd.is_empty() {
        exec_cmd
            .first()
            .and_then(|s| Path::new(s).file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "komut".into())
    } else if start_win_cmd {
        "BörüWin CMD".into()
    } else if start_win {
        "BörüWin (C:\\)".into()
    } else if start_su {
        "Root (SU)".into()
    } else {
        "bash".into()
    };

    let init_argv = resolve_shell_command(start_win, start_win_cmd, start_su, &exec_cmd);
    let init_cwd = if start_cwd.is_dir() {
        start_cwd
    } else {
        glib::home_dir()
    };
    add_tab(
        &state,
        SpawnRequest {
            title: init_title,
            cwd: init_cwd,
            argv: init_argv,
            is_win: start_win || start_win_cmd,
            is_root: start_su,
        },
    );

    // Periodic 700ms polling for live theme sync, root (uid=0) detection, and CWD subtitle
    {
        let weak = Rc::downgrade(&state);
        glib::timeout_add_local(Duration::from_millis(700), move || {
            let Some(st_rc) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            poll_live_state(&st_rc);
            glib::ControlFlow::Continue
        });
    }

    shell.present();
}

fn make_flat_btn(label: &str, tooltip: &str) -> Button {
    let b = Button::with_label(label);
    b.add_css_class("boru-btn-flat");
    b.set_tooltip_text(Some(tooltip));
    b.set_focusable(false);
    b
}

fn make_toggle_pill(label: &str, tooltip: &str, active: bool) -> ToggleButton {
    let tb = ToggleButton::with_label(label);
    tb.add_css_class("boru-tab");
    tb.set_tooltip_text(Some(tooltip));
    tb.set_active(active);
    tb.set_focusable(false);
    if active {
        tb.add_css_class("boru-tab-active");
    }
    tb.connect_toggled(|b| {
        if b.is_active() {
            b.add_css_class("boru-tab-active");
        } else {
            b.remove_css_class("boru-tab-active");
        }
    });
    tb
}

fn make_seg_btn(label: &str, active: bool) -> Button {
    let b = Button::with_label(label);
    b.add_css_class("boru-seg-btn");
    b.set_focusable(false);
    if active {
        b.add_css_class("boru-seg-btn-active");
    }
    b
}

fn expand_tilde(path_str: &str) -> PathBuf {
    if let Some(rest) = path_str.strip_prefix("~/") {
        glib::home_dir().join(rest)
    } else if path_str == "~" {
        glib::home_dir()
    } else {
        PathBuf::from(path_str)
    }
}

fn abbreviate_home(path: &str) -> String {
    let home = glib::home_dir();
    let home_s = home.to_string_lossy();
    if !home_s.is_empty() {
        if let Some(rest) = path.strip_prefix(home_s.as_ref()) {
            if rest.is_empty() {
                return "~".into();
            }
            return format!("~{rest}");
        }
    }
    path.to_string()
}

fn maybe_schedule_drawer_close(state: &Rc<RefCell<AppState>>) {
    let gen = {
        let mut s = state.borrow_mut();
        if s.sidebar_pinned || s.drawer_hovered || s.edge_hovered || s.drawer_form_focused || s.drawer_form_rev.reveals_child() {
            return;
        }
        s.drawer_close_gen = s.drawer_close_gen.wrapping_add(1);
        s.drawer_close_gen
    };
    let weak = Rc::downgrade(state);
    glib::timeout_add_local_once(Duration::from_millis(280), move || {
        let Some(st_rc) = weak.upgrade() else {
            return;
        };
        let s = st_rc.borrow();
        if s.drawer_close_gen == gen
            && !s.sidebar_pinned
            && !s.drawer_hovered
            && !s.edge_hovered
            && !s.drawer_form_focused
            && !s.drawer_form_rev.reveals_child()
        {
            s.drawer_revealer.set_reveal_child(false);
        }
    });
}

fn create_pane(state: &Rc<RefCell<AppState>>, tab_id: u64, req: &SpawnRequest) -> u64 {
    let pane_id = {
        let mut s = state.borrow_mut();
        let id = s.next_pane_id;
        s.next_pane_id += 1;
        id
    };

    let vte = VteTerminalWidget::new();
    vte.setup_url_matches();

    let indicator = GtkBox::new(Orientation::Horizontal, 0);
    indicator.add_css_class("boru-term-pane-indicator");

    let container = GtkBox::new(Orientation::Vertical, 0);
    container.add_css_class("boru-term-pane");
    container.set_hexpand(true);
    container.set_vexpand(true);
    container.append(&indicator);
    container.append(vte.widget());

    let entry = PaneEntry {
        id: pane_id,
        vte: vte.clone(),
        container: container.clone(),
        indicator,
        pid: -1,
        is_win: req.is_win,
        is_root: req.is_root,
        custom_title: req.title.clone(),
        last_cwd: req.cwd.clone(),
    };

    {
        let mut s = state.borrow_mut();
        s.apply_visuals_to_pane(&entry);
        s.panes.insert(pane_id, entry);
    }

    // Focus tracking
    {
        let fc = EventControllerFocus::new();
        let st = state.clone();
        // GTK emits enter synchronously during tab and split mutations.
        // Wait for those borrows to end and ignore already superseded focus.
        fc.connect_enter(move |focus| {
            let state = st.clone();
            let focus = focus.clone();
            glib::idle_add_local_once(move || {
                if focus.contains_focus() {
                    set_active_pane(&state, tab_id, pane_id);
                }
            });
        });
        vte.widget().add_controller(fc);
    }

    // Click handler: focus + Ctrl+Click link opening
    {
        let click = GestureClick::new();
        click.set_button(1);
        click.set_propagation_phase(PropagationPhase::Capture);
        let st = state.clone();
        let vte_cl = vte.clone();
        click.connect_pressed(move |g, _n, x, y| {
            set_active_pane(&st, tab_id, pane_id);
            let mods = g.current_event_state();
            if mods.contains(gdk::ModifierType::CONTROL_MASK) {
                if let Some(raw_link) = vte_cl.check_link_at(x, y) {
                    let target = normalize_link_target(&raw_link, &st, pane_id);
                    if let Some(url) = target {
                        let _ = spawn_detached("xdg-open", &[url], None);
                        g.set_state(gtk4::EventSequenceState::Claimed);
                    }
                }
            }
        });
        vte.widget().add_controller(click);
    }

    // Right-click context menu popover
    {
        let rclick = GestureClick::new();
        rclick.set_button(3);
        rclick.set_propagation_phase(PropagationPhase::Capture);
        let st = state.clone();
        let vte_cl = vte.clone();
        rclick.connect_pressed(move |g, _n, x, y| {
            set_active_pane(&st, tab_id, pane_id);
            show_context_menu(&st, &vte_cl, x, y);
            g.set_state(gtk4::EventSequenceState::Claimed);
        });
        vte.widget().add_controller(rclick);
    }

    // Drag & Drop file paths (single-quoted safely)
    {
        let drop_files = DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let vte_cl = vte.clone();
        drop_files.connect_drop(move |_, val, _, _| {
            if let Ok(list) = val.get::<gdk::FileList>() {
                let mut parts = Vec::new();
                for file in list.files() {
                    if let Some(path) = file.path() {
                        parts.push(shell_quote_path(&path));
                    }
                }
                if !parts.is_empty() {
                    vte_cl.feed_child(&format!("{} ", parts.join(" ")));
                    return true;
                }
            }
            false
        });
        vte.widget().add_controller(drop_files);
    }

    // Title changed callback
    {
        let st = state.clone();
        let vte_cl = vte.clone();
        vte.connect_title_changed(move || {
            let Some(new_t) = vte_cl.window_title() else {
                return;
            };
            let short = truncate_title(&new_t, 28);
            let mut changed = false;
            {
                let mut s = st.borrow_mut();
                if let Some(p) = s.panes.get_mut(&pane_id) {
                    p.custom_title = short.clone();
                }
                if let Some(t) = s.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if t.active_pane_id == pane_id && t.manual_title.is_none() {
                        t.title = short;
                        changed = true;
                    }
                }
                if changed {
                    s.sync_indicators_and_header();
                }
            }
            if changed {
                rebuild_tabs(&st);
            }
        });
    }

    // Child exited callback
    {
        let st = state.clone();
        vte.connect_child_exited(move |_status| {
            let st_cl = st.clone();
            glib::idle_add_local_once(move || {
                close_pane(&st_cl, tab_id, pane_id);
            });
        });
    }

    // Spawn shell asynchronously
    let envv = build_term_env();
    let cwd_str = req.cwd.to_string_lossy().into_owned();
    let st_spawn = state.clone();
    vte.spawn_async(Some(&cwd_str), &req.argv, &envv, move |pid, err_msg| {
        if let Some(err) = err_msg {
            st_spawn
                .borrow()
                .shell
                .show_toast(&format!("Kabuk başlatılamadı: {err}"), "danger");
            return;
        }
        if let Some(pane) = st_spawn.borrow_mut().panes.get_mut(&pane_id) {
            pane.pid = pid;
        }
    });

    pane_id
}

fn normalize_link_target(raw: &str, state: &Rc<RefCell<AppState>>, pane_id: u64) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("ftp://")
        || trimmed.starts_with("file://")
    {
        return Some(trimmed.to_string());
    }
    let p = Path::new(trimmed);
    if p.exists() {
        return Some(trimmed.to_string());
    }
    if let Some(pane) = state.borrow().panes.get(&pane_id) {
        let joined = pane.last_cwd.join(trimmed);
        if joined.exists() {
            return Some(joined.to_string_lossy().into_owned());
        }
    }
    None
}

fn truncate_title(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn add_tab(state: &Rc<RefCell<AppState>>, req: SpawnRequest) {
    let tab_id = {
        let mut s = state.borrow_mut();
        let id = s.next_tab_id;
        s.next_tab_id += 1;
        id
    };
    let pane_id = create_pane(state, tab_id, &req);
    let root_box = GtkBox::new(Orientation::Vertical, 0);
    root_box.set_hexpand(true);
    root_box.set_vexpand(true);

    let pane_widget = {
        let s = state.borrow();
        s.panes.get(&pane_id).map(|p| p.container.clone())
    };
    let Some(pw) = pane_widget else {
        return;
    };
    root_box.append(&pw);

    let page_name = format!("tab_{tab_id}");
    {
        let mut s = state.borrow_mut();
        s.stack.add_named(&root_box, Some(&page_name));
        s.tabs.push(TabEntry {
            id: tab_id,
            title: req.title,
            manual_title: None,
            root_box: root_box.clone(),
            active_pane_id: pane_id,
            panes: vec![pane_id],
            renaming: false,
        });
        s.active_tab_idx = s.tabs.len() - 1;
        s.stack.set_visible_child(&root_box);
        s.sync_indicators_and_header();
        if let Some(p) = s.panes.get(&pane_id) {
            p.vte.grab_focus();
        }
    }
    rebuild_tabs(state);
}

fn set_active_pane(state: &Rc<RefCell<AppState>>, tab_id: u64, pane_id: u64) {
    let mut s = state.borrow_mut();
    if let Some(idx) = s.tabs.iter().position(|t| t.id == tab_id) {
        s.active_tab_idx = idx;
        if s.tabs[idx].panes.contains(&pane_id) {
            s.tabs[idx].active_pane_id = pane_id;
        }
        s.sync_indicators_and_header();
    }
}

fn switch_tab(state: &Rc<RefCell<AppState>>, idx: usize) {
    {
        let mut s = state.borrow_mut();
        if idx >= s.tabs.len() {
            return;
        }
        s.active_tab_idx = idx;
        let root = s.tabs[idx].root_box.clone();
        let active_p = s.tabs[idx].active_pane_id;
        s.stack.set_visible_child(&root);
        s.sync_indicators_and_header();
        if let Some(p) = s.panes.get(&active_p) {
            p.vte.grab_focus();
        }
    }
    rebuild_tabs(state);
}

fn close_tab(state: &Rc<RefCell<AppState>>, idx: usize) {
    let should_close_window = {
        let mut s = state.borrow_mut();
        if idx >= s.tabs.len() {
            return;
        }
        let tab = s.tabs.remove(idx);
        for pid in tab.panes {
            s.panes.remove(&pid);
        }
        s.stack.remove(&tab.root_box);
        if s.tabs.is_empty() {
            true
        } else {
            if s.active_tab_idx >= s.tabs.len() {
                s.active_tab_idx = s.tabs.len() - 1;
            }
            let root = s.tabs[s.active_tab_idx].root_box.clone();
            let active_p = s.tabs[s.active_tab_idx].active_pane_id;
            s.stack.set_visible_child(&root);
            s.sync_indicators_and_header();
            if let Some(p) = s.panes.get(&active_p) {
                p.vte.grab_focus();
            }
            false
        }
    };
    if should_close_window {
        state.borrow().shell.close();
        return;
    }
    rebuild_tabs(state);
}

fn split_active_pane(state: &Rc<RefCell<AppState>>, orientation: Orientation) {
    let (tab_id, old_pane_id, old_container, is_win, cwd) = {
        let s = state.borrow();
        let Some(tab) = s.active_tab() else {
            return;
        };
        let Some(old) = s.panes.get(&tab.active_pane_id) else {
            return;
        };
        (
            tab.id,
            old.id,
            old.container.clone(),
            old.is_win,
            s.active_pane_cwd(),
        )
    };

    let req = SpawnRequest {
        title: if is_win {
            "BörüWin (C:\\)".into()
        } else {
            "bash".into()
        },
        cwd,
        argv: resolve_shell_command(is_win, false, false, &[]),
        is_win,
        is_root: false,
    };

    let new_pane_id = create_pane(state, tab_id, &req);
    let new_container = {
        let s = state.borrow();
        s.panes.get(&new_pane_id).map(|p| p.container.clone())
    };
    let Some(new_c) = new_container else {
        return;
    };

    let paned = Paned::new(orientation);
    paned.add_css_class("boru-term-paned");
    paned.set_wide_handle(false);
    paned.set_resize_start_child(true);
    paned.set_resize_end_child(true);
    paned.set_shrink_start_child(false);
    paned.set_shrink_end_child(false);
    paned.set_hexpand(true);
    paned.set_vexpand(true);

    let parent_opt = old_container.parent();
    if let Some(parent) = parent_opt {
        let pos = if orientation == Orientation::Horizontal {
            (parent.width() / 2).max(160)
        } else {
            (parent.height() / 2).max(120)
        };
        if let Ok(parent_paned) = parent.clone().downcast::<Paned>() {
            let is_start = parent_paned.start_child().as_ref() == Some(old_container.upcast_ref::<Widget>());
            if is_start {
                parent_paned.set_start_child(None::<&Widget>);
                paned.set_start_child(Some(&old_container));
                paned.set_end_child(Some(&new_c));
                paned.set_position(pos);
                parent_paned.set_start_child(Some(&paned));
            } else {
                parent_paned.set_end_child(None::<&Widget>);
                paned.set_start_child(Some(&old_container));
                paned.set_end_child(Some(&new_c));
                paned.set_position(pos);
                parent_paned.set_end_child(Some(&paned));
            }
        } else if let Ok(parent_box) = parent.downcast::<GtkBox>() {
            parent_box.remove(&old_container);
            paned.set_start_child(Some(&old_container));
            paned.set_end_child(Some(&new_c));
            paned.set_position(pos);
            parent_box.append(&paned);
        }
    }

    {
        let mut s = state.borrow_mut();
        if let Some(tab) = s.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.panes.push(new_pane_id);
            tab.active_pane_id = new_pane_id;
        }
        let _ = old_pane_id;
        s.sync_indicators_and_header();
        if let Some(p) = s.panes.get(&new_pane_id) {
            p.vte.grab_focus();
        }
    }
    rebuild_tabs(state);
}

fn close_pane(state: &Rc<RefCell<AppState>>, tab_id: u64, pane_id: u64) {
    let tab_idx_opt = state.borrow().tabs.iter().position(|t| t.id == tab_id);
    let Some(tab_idx) = tab_idx_opt else {
        return;
    };
    let is_last_pane = state.borrow().tabs[tab_idx].panes.len() <= 1;
    if is_last_pane {
        close_tab(state, tab_idx);
        return;
    }

    let container_opt = state.borrow().panes.get(&pane_id).map(|p| p.container.clone());
    if let Some(container) = container_opt {
        if let Some(parent) = container.parent() {
            if let Ok(parent_paned) = parent.clone().downcast::<Paned>() {
                let start_child = parent_paned.start_child();
                let end_child = parent_paned.end_child();
                let sibling = if start_child.as_ref() == Some(container.upcast_ref::<Widget>()) {
                    end_child
                } else {
                    start_child
                };
                parent_paned.set_start_child(None::<&Widget>);
                parent_paned.set_end_child(None::<&Widget>);

                if let (Some(sib), Some(grand)) = (sibling, parent_paned.parent()) {
                    if let Ok(grand_paned) = grand.clone().downcast::<Paned>() {
                        if grand_paned.start_child().as_ref()
                            == Some(parent_paned.upcast_ref::<Widget>())
                        {
                            grand_paned.set_start_child(Some(&sib));
                        } else {
                            grand_paned.set_end_child(Some(&sib));
                        }
                    } else if let Ok(grand_box) = grand.downcast::<GtkBox>() {
                        grand_box.remove(&parent_paned);
                        grand_box.append(&sib);
                    }
                }
            } else if let Ok(parent_box) = parent.downcast::<GtkBox>() {
                parent_box.remove(&container);
            }
        }
    }

    {
        let mut s = state.borrow_mut();
        s.panes.remove(&pane_id);
        if let Some(tab) = s.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.panes.retain(|&id| id != pane_id);
            if tab.active_pane_id == pane_id {
                if let Some(&next_id) = tab.panes.first() {
                    tab.active_pane_id = next_id;
                }
            }
            let active_p = tab.active_pane_id;
            if let Some(p) = s.panes.get(&active_p) {
                p.vte.grab_focus();
            }
        }
        s.sync_indicators_and_header();
    }
    rebuild_tabs(state);
}

fn toggle_su_in_active_pane(state: &Rc<RefCell<AppState>>, want_root: bool) {
    let (vte_opt, cur_root) = {
        let s = state.borrow();
        let Some(pid) = s.active_pane_id() else {
            return;
        };
        let Some(pane) = s.panes.get(&pid) else {
            return;
        };
        (Some(pane.vte.clone()), pane.is_root)
    };
    let Some(vte) = vte_opt else {
        return;
    };
    if want_root && !cur_root {
        vte.feed_child(su_escalate_command());
        vte.grab_focus();
        state
            .borrow()
            .shell
            .show_toast("Root (SU) geçiş komutu gönderildi — parola gerekebilir", "warn");
    } else if !want_root && cur_root {
        vte.feed_child("exit\n");
        vte.grab_focus();
        state
            .borrow()
            .shell
            .show_toast("Normal kullanıcıya dönüş komutu gönderildi", "ok");
    }
}

fn toggle_search(state: &Rc<RefCell<AppState>>, force: Option<bool>) {
    let (rev, entry, vte_opt) = {
        let s = state.borrow();
        let vte = s
            .active_pane_id()
            .and_then(|id| s.panes.get(&id))
            .map(|p| p.vte.clone());
        (s.search_revealer.clone(), s.search_entry.clone(), vte)
    };
    let target = force.unwrap_or(!rev.reveals_child());
    rev.set_reveal_child(target);
    if target {
        entry.grab_focus();
        entry.select_region(0, -1);
    } else if let Some(vte) = vte_opt {
        vte.grab_focus();
    }
}

fn update_search_regex(state: &Rc<RefCell<AppState>>) {
    let (query, tr_on, case_on, rx_on, vte_opt, status_lbl) = {
        let s = state.borrow();
        let vte = s
            .active_pane_id()
            .and_then(|id| s.panes.get(&id))
            .map(|p| p.vte.clone());
        (
            s.search_entry.text().to_string(),
            s.search_tr_btn.is_active(),
            s.search_case_btn.is_active(),
            s.search_regex_btn.is_active(),
            vte,
            s.search_status.clone(),
        )
    };
    let Some(vte) = vte_opt else {
        return;
    };
    if query.is_empty() {
        vte.search_set_pattern("", false);
        status_lbl.set_label("");
        return;
    }
    let pattern = build_tr_pcre2_pattern(&query, tr_on, case_on, rx_on);
    let ok = vte.search_set_pattern(&pattern, case_on);
    if !ok {
        status_lbl.set_label("Regex hatası");
        return;
    }
    let found = vte.search_find_prev();
    status_lbl.set_label(if found { "Bulundu" } else { "Yok" });
}

fn search_step(state: &Rc<RefCell<AppState>>, forward: bool) {
    let (vte_opt, status_lbl) = {
        let s = state.borrow();
        let vte = s
            .active_pane_id()
            .and_then(|id| s.panes.get(&id))
            .map(|p| p.vte.clone());
        (vte, s.search_status.clone())
    };
    let Some(vte) = vte_opt else {
        return;
    };
    let found = if forward {
        vte.search_find_next()
    } else {
        vte.search_find_prev()
    };
    status_lbl.set_label(if found { "Bulundu" } else { "Yok" });
}

fn reset_active_pane(state: &Rc<RefCell<AppState>>) {
    if let Some(pid) = state.borrow().active_pane_id() {
        if let Some(p) = state.borrow().panes.get(&pid) {
            p.vte.reset(true);
            p.vte.grab_focus();
        }
    }
}

fn toggle_fullscreen(state: &Rc<RefCell<AppState>>) {
    let mut s = state.borrow_mut();
    s.fullscreen = !s.fullscreen;
    if s.fullscreen {
        s.shell.window.fullscreen();
    } else {
        s.shell.window.unfullscreen();
    }
}

fn show_context_menu(state: &Rc<RefCell<AppState>>, vte: &VteTerminalWidget, x: f64, y: f64) {
    let pop = Popover::new();
    pop.set_parent(vte.widget());
    pop.set_has_arrow(false);
    pop.add_css_class("boru-term-popover");
    let rect = gdk::Rectangle::new(x as i32, y as i32, 1, 1);
    pop.set_pointing_to(Some(&rect));

    let menu = GtkBox::new(Orientation::Vertical, 2);
    let add_item = |label: &str, f: Box<dyn Fn()>| {
        let b = Button::with_label(label);
        b.set_halign(Align::Fill);
        if let Some(child) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
            child.set_xalign(0.0);
        }
        let pop_cl = pop.clone();
        b.connect_clicked(move |_| {
            pop_cl.popdown();
            f();
        });
        menu.append(&b);
    };

    let v_copy = vte.clone();
    add_item("Kopyala  (Ctrl+Shift+C)", Box::new(move || v_copy.copy()));
    let v_paste = vte.clone();
    add_item("Yapıştır  (Ctrl+Shift+V)", Box::new(move || v_paste.paste()));

    let st_dv = state.clone();
    add_item(
        "Dikey Böl  (Ctrl+Shift+D)",
        Box::new(move || split_active_pane(&st_dv, Orientation::Horizontal)),
    );
    let st_dh = state.clone();
    add_item(
        "Yatay Böl  (Ctrl+Shift+E)",
        Box::new(move || split_active_pane(&st_dh, Orientation::Vertical)),
    );

    let st_win = state.clone();
    add_item(
        "Yeni BörüWin (C:\\) Sekmesi",
        Box::new(move || {
            let cwd = st_win.borrow().active_pane_cwd();
            add_tab(
                &st_win,
                SpawnRequest {
                    title: "BörüWin (C:\\)".into(),
                    cwd,
                    argv: resolve_shell_command(true, false, false, &[]),
                    is_win: true,
                    is_root: false,
                },
            );
        }),
    );

    let is_root = state
        .borrow()
        .active_pane_id()
        .and_then(|id| state.borrow().panes.get(&id).map(|p| p.is_root))
        .unwrap_or(false);
    let st_su = state.clone();
    add_item(
        if is_root {
            "SU Kapat (Normal Kullanıcı)"
        } else {
            "SU Aç (Root Kabuğu)"
        },
        Box::new(move || toggle_su_in_active_pane(&st_su, !is_root)),
    );

    let st_srch = state.clone();
    add_item(
        "Terminalde Ara  (Ctrl+Shift+F)",
        Box::new(move || toggle_search(&st_srch, Some(true))),
    );
    let st_clr = state.clone();
    add_item(
        "Ekranı Temizle  (Ctrl+Shift+K)",
        Box::new(move || reset_active_pane(&st_clr)),
    );

    pop.set_child(Some(&menu));
    pop.connect_closed(|p| {
        p.unparent();
    });
    pop.popup();
}

fn handle_window_key(
    state: &Rc<RefCell<AppState>>,
    key: gdk::Key,
    mods: gdk::ModifierType,
) -> glib::Propagation {
    let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
    let alt = mods.contains(gdk::ModifierType::ALT_MASK);

    if key == gdk::Key::F11 {
        toggle_fullscreen(state);
        return glib::Propagation::Stop;
    }

    if key == gdk::Key::Escape {
        let s = state.borrow();
        if s.search_revealer.reveals_child() {
            drop(s);
            toggle_search(state, Some(false));
            return glib::Propagation::Stop;
        }
        if s.settings_revealer.reveals_child() {
            s.settings_revealer.set_reveal_child(false);
            return glib::Propagation::Stop;
        }
    }

    // Tab cycling: Ctrl+Tab / Ctrl+Shift+Tab
    if ctrl && (key == gdk::Key::Tab || key == gdk::Key::ISO_Left_Tab) {
        let (len, cur) = {
            let s = state.borrow();
            (s.tabs.len(), s.active_tab_idx)
        };
        if len > 1 {
            let next = if shift || key == gdk::Key::ISO_Left_Tab {
                (cur + len - 1) % len
            } else {
                (cur + 1) % len
            };
            switch_tab(state, next);
            return glib::Propagation::Stop;
        }
    }

    // Alt+1..9 tab switching
    if alt && !ctrl {
        let idx_opt = match key {
            gdk::Key::_1 => Some(0),
            gdk::Key::_2 => Some(1),
            gdk::Key::_3 => Some(2),
            gdk::Key::_4 => Some(3),
            gdk::Key::_5 => Some(4),
            gdk::Key::_6 => Some(5),
            gdk::Key::_7 => Some(6),
            gdk::Key::_8 => Some(7),
            gdk::Key::_9 => Some(8),
            _ => None,
        };
        if let Some(i) = idx_opt {
            if i < state.borrow().tabs.len() {
                switch_tab(state, i);
                return glib::Propagation::Stop;
            }
        }
    }

    // Ctrl+Shift shortcuts
    if ctrl && shift {
        match key {
            gdk::Key::T | gdk::Key::t | gdk::Key::N | gdk::Key::n => {
                let cwd = state.borrow().active_pane_cwd();
                add_tab(
                    state,
                    SpawnRequest {
                        title: "bash".into(),
                        cwd,
                        argv: resolve_shell_command(false, false, false, &[]),
                        is_win: false,
                        is_root: false,
                    },
                );
                return glib::Propagation::Stop;
            }
            gdk::Key::B | gdk::Key::b => {
                let cwd = state.borrow().active_pane_cwd();
                add_tab(
                    state,
                    SpawnRequest {
                        title: "BörüWin (C:\\)".into(),
                        cwd,
                        argv: resolve_shell_command(true, false, false, &[]),
                        is_win: true,
                        is_root: false,
                    },
                );
                return glib::Propagation::Stop;
            }
            gdk::Key::W | gdk::Key::w => {
                let idx = state.borrow().active_tab_idx;
                close_tab(state, idx);
                return glib::Propagation::Stop;
            }
            gdk::Key::D | gdk::Key::d => {
                split_active_pane(state, Orientation::Horizontal);
                return glib::Propagation::Stop;
            }
            gdk::Key::E | gdk::Key::e => {
                split_active_pane(state, Orientation::Vertical);
                return glib::Propagation::Stop;
            }
            gdk::Key::X | gdk::Key::x => {
                let pair = {
                    let s = state.borrow();
                    s.active_tab().map(|t| (t.id, t.active_pane_id))
                };
                if let Some((tid, pid)) = pair {
                    close_pane(state, tid, pid);
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::C | gdk::Key::c => {
                if let Some(pid) = state.borrow().active_pane_id() {
                    if let Some(p) = state.borrow().panes.get(&pid) {
                        p.vte.copy();
                    }
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::V | gdk::Key::v => {
                if let Some(pid) = state.borrow().active_pane_id() {
                    if let Some(p) = state.borrow().panes.get(&pid) {
                        p.vte.paste();
                    }
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::F | gdk::Key::f => {
                toggle_search(state, Some(true));
                return glib::Propagation::Stop;
            }
            gdk::Key::R | gdk::Key::r => {
                let cur_root = state
                    .borrow()
                    .active_pane_id()
                    .and_then(|id| state.borrow().panes.get(&id).map(|p| p.is_root))
                    .unwrap_or(false);
                toggle_su_in_active_pane(state, !cur_root);
                return glib::Propagation::Stop;
            }
            gdk::Key::K | gdk::Key::k => {
                reset_active_pane(state);
                return glib::Propagation::Stop;
            }
            _ => {}
        }
    }

    // Font zoom: Ctrl + / - / 0
    if ctrl && !shift {
        let delta = match key {
            gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => Some(1.0),
            gdk::Key::minus | gdk::Key::KP_Subtract => Some(-1.0),
            gdk::Key::_0 | gdk::Key::KP_0 => Some(0.0),
            _ => None,
        };
        if let Some(d) = delta {
            let mut s = state.borrow_mut();
            s.config.font_size = if d == 0.0 {
                11.0
            } else {
                (s.config.font_size + d).clamp(8.0, 28.0)
            };
            s.apply_visuals_all();
            let _ = save_config(&s.config);
            return glib::Propagation::Stop;
        }
    }

    glib::Propagation::Proceed
}

fn rebuild_tabs(state: &Rc<RefCell<AppState>>) {
    let (strip, drawer_tabs) = {
        let s = state.borrow();
        (s.tab_strip.clone(), s.drawer_tabs_box.clone())
    };
    while let Some(c) = strip.first_child() {
        strip.remove(&c);
    }
    while let Some(c) = drawer_tabs.first_child() {
        drawer_tabs.remove(&c);
    }

    struct TabSnapshot {
        idx: usize,
        tab_id: u64,
        title: String,
        is_active: bool,
        has_root: bool,
        has_win: bool,
        pane_count: usize,
        renaming: bool,
    }

    let snapshot: Vec<TabSnapshot> = {
        let s = state.borrow();
        s.tabs
            .iter()
            .enumerate()
            .map(|(idx, t)| {
                let display_title = t
                    .manual_title
                    .as_deref()
                    .unwrap_or(&t.title)
                    .to_string();
                TabSnapshot {
                    idx,
                    tab_id: t.id,
                    title: display_title,
                    is_active: idx == s.active_tab_idx,
                    has_root: s.tab_has_root(t),
                    has_win: s.tab_has_win(t),
                    pane_count: t.panes.len(),
                    renaming: t.renaming,
                }
            })
            .collect()
    };

    for TabSnapshot {
        idx,
        tab_id,
        title,
        is_active,
        has_root,
        has_win,
        pane_count,
        renaming,
    } in snapshot
    {
        // Top capsule tab pill
        let pill = GtkBox::new(Orientation::Horizontal, 4);
        pill.add_css_class("boru-term-tab-pill");
        if is_active {
            pill.add_css_class("boru-term-tab-pill-active");
        }
        pill.set_valign(Align::Center);

        if renaming {
            let ent = Entry::new();
            ent.set_text(&title);
            ent.set_width_chars(14);
            let st_done = state.clone();
            ent.connect_activate(move |e| {
                let txt = e.text().trim().to_string();
                {
                    let mut s = st_done.borrow_mut();
                    if let Some(t) = s.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.manual_title = if txt.is_empty() { None } else { Some(txt) };
                        t.renaming = false;
                    }
                    s.sync_indicators_and_header();
                }
                rebuild_tabs(&st_done);
            });
            let ek = EventControllerKey::new();
            let st_esc = state.clone();
            ek.connect_key_pressed(move |_, k, _, _| {
                if k == gdk::Key::Escape {
                    if let Some(t) = st_esc.borrow_mut().tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.renaming = false;
                    }
                    rebuild_tabs(&st_esc);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            ent.add_controller(ek);
            pill.append(&ent);
            let ent_f = ent.clone();
            glib::idle_add_local_once(move || {
                ent_f.grab_focus();
                ent_f.select_region(0, -1);
            });
        } else {
            let btn = Button::with_label(&title);
            btn.add_css_class("boru-term-tab-btn");
            btn.set_focusable(false);
            let st_sw = state.clone();
            btn.connect_clicked(move |_| switch_tab(&st_sw, idx));
            // Double-click inline rename
            let dbl = GestureClick::new();
            dbl.set_button(1);
            let st_ren = state.clone();
            dbl.connect_pressed(move |_, n_press, _, _| {
                if n_press == 2 {
                    if let Some(t) = st_ren.borrow_mut().tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.renaming = true;
                    }
                    rebuild_tabs(&st_ren);
                }
            });
            btn.add_controller(dbl);
            pill.append(&btn);
        }

        if has_root {
            let badge = Label::new(Some("ROOT"));
            badge.add_css_class("boru-term-badge-root");
            pill.append(&badge);
        } else if has_win {
            let badge = Label::new(Some("C:\\"));
            badge.add_css_class("boru-term-badge-win");
            pill.append(&badge);
        }

        let x_btn = Button::with_label("×");
        x_btn.add_css_class("boru-term-tab-close");
        x_btn.set_focusable(false);
        let st_cl = state.clone();
        x_btn.connect_clicked(move |_| close_tab(&st_cl, idx));
        pill.append(&x_btn);
        strip.append(&pill);

        // Mirror tab in hover-triggered drawer
        let nav_btn = Button::new();
        nav_btn.add_css_class("boru-nav-item");
        if is_active {
            nav_btn.add_css_class("boru-nav-item-active");
        }
        nav_btn.set_focusable(false);
        let nav_row = GtkBox::new(Orientation::Horizontal, 6);
        let lbl_txt = if pane_count > 1 {
            format!("{title} ({pane_count})")
        } else {
            title
        };
        let nav_lbl = Label::new(Some(&lbl_txt));
        nav_lbl.set_xalign(0.0);
        nav_lbl.set_hexpand(true);
        nav_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        nav_row.append(&nav_lbl);
        if has_root {
            let b = Label::new(Some("SU"));
            b.add_css_class("boru-term-badge-root");
            nav_row.append(&b);
        } else if has_win {
            let b = Label::new(Some("C:\\"));
            b.add_css_class("boru-term-badge-win");
            nav_row.append(&b);
        }
        nav_btn.set_child(Some(&nav_row));
        let st_nav = state.clone();
        nav_btn.connect_clicked(move |_| {
            switch_tab(&st_nav, idx);
            maybe_schedule_drawer_close(&st_nav);
        });
        drawer_tabs.append(&nav_btn);
    }
}

fn rebuild_custom_profiles(state: &Rc<RefCell<AppState>>) {
    let (container, profiles) = {
        let s = state.borrow();
        (s.drawer_custom_box.clone(), s.config.custom_profiles.clone())
    };
    while let Some(c) = container.first_child() {
        container.remove(&c);
    }
    if profiles.is_empty() {
        let empty = Label::new(Some("Henüz özel profil yok"));
        empty.add_css_class("boru-caption");
        empty.set_xalign(0.0);
        empty.set_margin_start(10);
        container.append(&empty);
        return;
    }

    for prof in profiles {
        let row = GtkBox::new(Orientation::Horizontal, 4);
        row.set_margin_end(8);
        let btn = Button::with_label(&prof.name);
        btn.add_css_class("boru-nav-item");
        btn.set_hexpand(true);
        btn.set_focusable(false);
        if let Some(lbl) = btn.child().and_then(|w| w.downcast::<Label>().ok()) {
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        }
        let st_run = state.clone();
        let prof_cl = prof.clone();
        btn.connect_clicked(move |_| {
            let cwd = prof_cl
                .cwd
                .as_ref()
                .map(|c| expand_tilde(c))
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| st_run.borrow().active_pane_cwd());
            let argv = resolve_profile_argv(&prof_cl);
            add_tab(
                &st_run,
                SpawnRequest {
                    title: prof_cl.name.clone(),
                    cwd,
                    argv,
                    is_win: prof_cl.is_win,
                    is_root: prof_cl.is_root,
                },
            );
            maybe_schedule_drawer_close(&st_run);
        });

        let del = make_flat_btn("×", "Özel profili sil");
        let st_del = state.clone();
        let id_del = prof.id.clone();
        del.connect_clicked(move |_| {
            {
                let mut s = st_del.borrow_mut();
                s.config.custom_profiles.retain(|p| p.id != id_del);
                let _ = save_config(&s.config);
            }
            rebuild_custom_profiles(&st_del);
        });

        row.append(&btn);
        row.append(&del);
        container.append(&row);
    }
}

fn poll_live_state(state: &Rc<RefCell<AppState>>) {
    let mut needs_rebuild_tabs = false;
    let mut theme_changed = false;
    let mut header_dirty = false;

    let (check_dark, cur_applied, active_pid_key, all_pids) = {
        let s = state.borrow();
        let want_dark = s.effective_is_dark();
        let list: Vec<(u64, i32, bool, PathBuf, Option<String>)> = s
            .panes
            .values()
            .map(|p| {
                (
                    p.id,
                    p.pid,
                    p.is_root,
                    p.last_cwd.clone(),
                    p.vte.current_directory_uri(),
                )
            })
            .collect();
        (want_dark, s.is_dark_applied, s.active_pane_id(), list)
    };

    if check_dark != cur_applied {
        theme_changed = true;
    }

    // Perform /proc inspection without holding RefCell borrow
    let mut updates: Vec<(u64, bool, Option<PathBuf>)> = Vec::with_capacity(all_pids.len());
    for (pane_id, pid, old_root, old_cwd, uri_opt) in all_pids {
        let new_root = if pid > 0 { is_pid_tree_root(pid) } else { old_root };
        let new_cwd = uri_opt
            .as_deref()
            .and_then(decode_osc7_uri)
            .filter(|p| p.is_dir())
            .or_else(|| if pid > 0 { read_cwd_for_pid(pid) } else { None });
        let cwd_changed = new_cwd
            .as_ref()
            .map(|p| p != &old_cwd)
            .unwrap_or(false);
        if new_root != old_root || cwd_changed {
            updates.push((pane_id, new_root, new_cwd));
        }
    }

    {
        let mut s = state.borrow_mut();
        if theme_changed {
            s.apply_visuals_all();
        }
        for (pane_id, new_root, new_cwd) in updates {
            if let Some(p) = s.panes.get_mut(&pane_id) {
                if p.is_root != new_root {
                    p.is_root = new_root;
                    needs_rebuild_tabs = true;
                    header_dirty = true;
                }
                if let Some(c) = new_cwd {
                    if p.last_cwd != c {
                        p.last_cwd = c;
                        if Some(pane_id) == active_pid_key {
                            header_dirty = true;
                        }
                    }
                }
            }
        }
        if header_dirty {
            s.sync_indicators_and_header();
        }
    }

    if needs_rebuild_tabs {
        rebuild_tabs(state);
    }
}
