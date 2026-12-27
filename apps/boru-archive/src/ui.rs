//! Börü OS v2.0 GTK4 UI for BörüArchive:
//! Virtualized ListView (no 500-item limit), Folder Tree with recursive sizes,
//! pre-extraction size & Zip-Bomb detection, BörüDrop disable switch,
//! .boruenc v2 BörüOS-exclusive encryption, and LUKS2 virtual vaults & external disks.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use boru_ui_rs::{format_bytes, send_to_borudrop, spawn_detached, BoruWindowShell, ThemeController};
use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, Button, CheckButton, DropTarget, Entry, FileDialog, Label,
    ListItem, ListView, MultiSelection, Orientation, Paned, PasswordEntry, PolicyType,
    ProgressBar, Revealer, RevealerTransitionType, Scale, ScrolledWindow, SignalListItemFactory,
    Stack, Switch, ToggleButton,
};

use crate::archive_engine::{
    add_to_archive, create_archive, delete_from_archive, extract_archive,
    extract_single_for_preview, inspect_archive, test_archive_integrity, ArchiveFormat,
    ArchiveSummary,
};
use crate::config::{load_config, save_config, ArchiveConfig};
use crate::crypto::{
    decrypt_to_dir, device_key_path, encrypt_path, ensure_device_key,
    evaluate_password_strength, export_device_key, fingerprint_hex, import_device_key,
    inspect_boruenc_header, key_fingerprint, verify_boruenc_integrity, BoruKeyMode, EncryptConfig,
};
use crate::disk_vault::{
    create_virtual_vault, encrypt_physical_partition, list_block_devices, unlock_and_mount_luks,
    unmount_and_lock_luks, BlockDeviceInfo,
};
use crate::tree::{turkish_contains, ArchiveTree};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortCol {
    Name,
    Size,
    Packed,
    Ratio,
    Modified,
}

#[derive(Clone, Debug)]
struct DisplayRow {
    is_folder: bool,
    full_path: String,
    display_name: String,
    size: u64,
    packed: u64,
    savings: Option<f64>,
    modified: String,
    is_encrypted: bool,
    is_symlink: bool,
    file_count: usize,
}

enum BgEvent {
    Progress(f64, String),
    Inspected(Result<ArchiveSummary, String>),
    Done(Result<String, String>, Option<PathBuf>),
    DoneOpen(Result<String, String>, Option<PathBuf>),
}

struct UiState {
    shell: BoruWindowShell,
    _theme: ThemeController,
    config: ArchiveConfig,
    active_nav: String,
    preview_root: PathBuf,

    // Worker coordination
    cancel_flag: Arc<AtomicBool>,
    busy: bool,

    // Browser data
    summary: Option<ArchiveSummary>,
    tree: Option<ArchiveTree>,
    current_folder: String,
    archive_password: Option<String>,
    sort_col: SortCol,
    sort_asc: bool,
    search_global: bool,
    search_tr: bool,
    selected_format_new: String,
    new_sources: Vec<PathBuf>,
    enc_mode: String, // "encrypt" | "decrypt" | "verify"
    enc_key_mode: BoruKeyMode,
    vault_key_mode: BoruKeyMode,

    // Widgets
    nav_buttons: Vec<(String, Button)>,
    stack: Stack,
    recent_box: GtkBox,
    fp_badge: Label,

    // Browser widgets
    btn_extract_here: Button,
    btn_extract_to: Button,
    btn_extract_sel: Button,
    btn_add_items: Button,
    btn_del_items: Button,
    btn_test_arc: Button,
    btn_borudrop: Button,
    m_fmt: Label,
    m_cnt: Label,
    m_cnt_sub: Label,
    m_uncomp: Label,
    m_arc: Label,
    m_arc_sub: Label,
    warn_rev: Revealer,
    warn_lbl: Label,
    pw_rev: Revealer,
    pw_entry: PasswordEntry,
    prog_rev: Revealer,
    prog_bar: ProgressBar,
    prog_lbl: Label,
    tree_box: GtkBox,
    crumb_box: GtkBox,
    search_entry: Entry,
    store: gio::ListStore,
    selection: MultiSelection,
    empty_rev: Revealer,
    empty_title: Label,
    empty_desc: Label,

    // New Archive widgets
    new_src_box: GtkBox,
    new_out_entry: Entry,
    new_pw_entry: PasswordEntry,
    new_level: u32,

    // Encrypt widgets
    enc_src_entry: Entry,
    enc_out_entry: Entry,
    enc_info_lbl: Label,
    enc_pw_entry: PasswordEntry,
    enc_pw2_entry: PasswordEntry,
    enc_wipe_switch: Switch,
    enc_status_lbl: Label,

    // Disk & Vault widgets
    vault_list_box: GtkBox,
    disk_list_box: GtkBox,
    vault_size_mb: u64,
    vault_name_entry: Entry,
    vault_dir_entry: Entry,
    vault_pw_entry: PasswordEntry,
    disk_pw_entry: PasswordEntry,
    disk_confirm_entry: Entry,
    disk_confirm_chk: CheckButton,
    disk_selected_dev: Option<String>,
    disk_target_lbl: Label,
    disk_status_lbl: Label,
    cached_devices: Vec<BlockDeviceInfo>,

    // Settings widgets
    settings_fp_lbl: Label,
}

impl UiState {
    fn sync_borudrop_button(&self) {
        let enabled = self.config.borudrop_enabled;
        let has_arc = self.summary.is_some();
        self.btn_borudrop.set_visible(enabled);
        self.btn_borudrop.set_sensitive(enabled && has_arc);
    }

    fn sync_action_buttons(&self) {
        let has_arc = self.summary.is_some();
        let can_mod = self
            .summary
            .as_ref()
            .map(|s| s.format.supports_modify())
            .unwrap_or(false);
        self.btn_extract_here.set_sensitive(has_arc && !self.busy);
        self.btn_extract_to.set_sensitive(has_arc && !self.busy);
        self.btn_extract_sel.set_sensitive(has_arc && !self.busy);
        self.btn_test_arc.set_sensitive(has_arc && !self.busy);
        self.btn_add_items.set_sensitive(has_arc && can_mod && !self.busy);
        self.btn_del_items.set_sensitive(has_arc && can_mod && !self.busy);
        self.sync_borudrop_button();
    }

    fn selected_entry_names(&self) -> Vec<String> {
        let bitset = self.selection.selection();
        let mut out = Vec::new();
        for i in 0..self.store.n_items() {
            if bitset.contains(i) {
                if let Some(obj) = self.store.item(i).and_then(|o| o.downcast::<glib::BoxedAnyObject>().ok()) {
                    let row = obj.borrow::<DisplayRow>();
                    if !row.full_path.is_empty() {
                        out.push(row.full_path.clone());
                    }
                }
            }
        }
        out
    }
}

pub fn launch_window(app: &Application, initial_path: Option<PathBuf>) {
    let theme = ThemeController::install();
    let config = load_config();
    let shell = BoruWindowShell::new(
        app,
        "Arşiv Yöneticisi",
        ".zip • .7z • .tar.zst • .rar • .boruenc • LUKS2",
        1240,
        740,
        true,
    );

    let preview_root = std::env::temp_dir().join(format!("boru-archive-preview-{}", std::process::id()));
    let fp_hex = ensure_device_key()
        .map(|k| fingerprint_hex(&key_fingerprint(&k))[..8].to_string())
        .unwrap_or_else(|_| "YOK".into());

    // Root horizontal split: Left translucent sidebar + Right floating 20px sheet
    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // Sidebar
    let sidebar = GtkBox::new(Orientation::Vertical, 6);
    sidebar.add_css_class("boru-sidebar");
    sidebar.set_size_request(248, -1);
    sidebar.set_vexpand(true);

    let sec_nav = section_lbl("MODÜLLER");
    sidebar.append(&sec_nav);

    let nav_defs = [
        ("browser", "Arşiv Tarayıcı"),
        ("create", "Yeni Arşiv"),
        ("encrypt", "Dosya Şifrele (.boruenc)"),
        ("disk", "Disk & Kasa (LUKS2)"),
        ("settings", "Ayarlar & Anahtar"),
    ];
    let mut nav_buttons = Vec::new();
    for (id, label) in nav_defs {
        let b = Button::with_label(label);
        b.add_css_class("boru-nav-item");
        if id == "browser" {
            b.add_css_class("boru-nav-item-active");
        }
        b.set_focusable(false);
        if let Some(lbl) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
            lbl.set_xalign(0.0);
        }
        sidebar.append(&b);
        nav_buttons.push((id.to_string(), b));
    }

    let sec_rec = section_lbl("SON ARŞİVLER");
    sec_rec.set_margin_top(14);
    sidebar.append(&sec_rec);

    let recent_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .vexpand(true)
        .build();
    let recent_box = GtkBox::new(Orientation::Vertical, 3);
    recent_scroll.set_child(Some(&recent_box));
    sidebar.append(&recent_scroll);

    let fp_badge = Label::new(Some(&format!("BörüOS Anahtar: {fp_hex}")));
    fp_badge.add_css_class("boru-bluebook-pill");
    fp_badge.set_halign(Align::Start);
    fp_badge.set_margin_start(6);
    fp_badge.set_margin_top(6);
    sidebar.append(&fp_badge);

    // Floating 20px sheet
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);

    // Shared progress strip at top of sheet
    let prog_rev = Revealer::new();
    prog_rev.set_transition_type(RevealerTransitionType::SlideDown);
    prog_rev.set_reveal_child(false);
    let prog_wrap = GtkBox::new(Orientation::Horizontal, 10);
    prog_wrap.add_css_class("boru-arc-info-banner");
    prog_wrap.add_css_class("boru-arc-progress");
    prog_wrap.set_margin_start(14);
    prog_wrap.set_margin_end(14);
    prog_wrap.set_margin_top(10);
    let prog_col = GtkBox::new(Orientation::Vertical, 4);
    prog_col.set_hexpand(true);
    let prog_lbl = Label::new(Some("Hazır"));
    prog_lbl.set_xalign(0.0);
    prog_lbl.add_css_class("boru-caption");
    let prog_bar = ProgressBar::new();
    prog_col.append(&prog_lbl);
    prog_col.append(&prog_bar);
    let btn_cancel = Button::with_label("İptal");
    btn_cancel.add_css_class("boru-btn-danger");
    btn_cancel.set_focusable(false);
    prog_wrap.append(&prog_col);
    prog_wrap.append(&btn_cancel);
    prog_rev.set_child(Some(&prog_wrap));

    let stack = Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    // ---- PAGE 1: BROWSER ----
    let browser_page = GtkBox::new(Orientation::Vertical, 10);
    browser_page.set_margin_start(14);
    browser_page.set_margin_end(14);
    browser_page.set_margin_top(12);
    browser_page.set_margin_bottom(12);

    let tb = GtkBox::new(Orientation::Horizontal, 6);
    let btn_open = make_btn("Arşiv Aç", "boru-btn");
    let btn_extract_here = make_btn("Buraya Çıkart", "boru-btn-primary");
    let btn_extract_to = make_btn("Klasöre...", "boru-btn");
    let btn_extract_sel = make_btn("Seçiliyi Çıkart", "boru-btn");
    let btn_add_items = make_btn("+ Ekle", "boru-btn-ok");
    let btn_del_items = make_btn("Sil", "boru-btn-danger");
    let btn_test_arc = make_btn("Test Et", "boru-btn");
    let tb_spacer = GtkBox::new(Orientation::Horizontal, 0);
    tb_spacer.set_hexpand(true);
    let btn_borudrop = make_btn("BörüDrop", "boru-btn");
    btn_borudrop.set_tooltip_text(Some("Açık arşivi BörüDrop rafına gönder"));

    for w in [
        &btn_open,
        &btn_extract_here,
        &btn_extract_to,
        &btn_extract_sel,
        &btn_add_items,
        &btn_del_items,
        &btn_test_arc,
    ] {
        tb.append(w);
    }
    tb.append(&tb_spacer);
    tb.append(&btn_borudrop);
    browser_page.append(&tb);

    // 4 Metric cards
    let metrics_row = GtkBox::new(Orientation::Horizontal, 10);
    let (c_fmt, m_fmt, _) = make_metric_card("Biçim", "—", "");
    let (c_cnt, m_cnt, m_cnt_sub) = make_metric_card("Öğe / Klasör", "0", "0 klasör");
    let (c_uncomp, m_uncomp, _) = make_metric_card("Açık Boyut", "0 B", "Açmadan hesaplandı");
    let (c_arc, m_arc, m_arc_sub) = make_metric_card("Arşiv Boyutu", "0 B", "Tasarruf: —");
    for c in [c_fmt, c_cnt, c_uncomp, c_arc] {
        metrics_row.append(&c);
    }
    browser_page.append(&metrics_row);

    // Security / Zip-Bomb banner
    let warn_rev = Revealer::new();
    warn_rev.set_reveal_child(false);
    let warn_box = GtkBox::new(Orientation::Horizontal, 8);
    warn_box.add_css_class("boru-arc-warn-banner");
    let warn_lbl = Label::new(Some(""));
    warn_lbl.set_xalign(0.0);
    warn_lbl.set_wrap(true);
    warn_box.append(&warn_lbl);
    warn_rev.set_child(Some(&warn_box));
    browser_page.append(&warn_rev);

    // Password prompt banner for encrypted archives
    let pw_rev = Revealer::new();
    pw_rev.set_reveal_child(false);
    let pw_box = GtkBox::new(Orientation::Horizontal, 8);
    pw_box.add_css_class("boru-arc-info-banner");
    let pw_lbl = Label::new(Some("Şifreli arşiv parolası:"));
    let pw_entry = PasswordEntry::new();
    pw_entry.set_hexpand(true);
    pw_entry.set_show_peek_icon(true);
    let btn_pw_apply = make_btn("Kilidi Aç", "boru-btn-primary");
    pw_box.append(&pw_lbl);
    pw_box.append(&pw_entry);
    pw_box.append(&btn_pw_apply);
    pw_rev.set_child(Some(&pw_box));
    browser_page.append(&pw_rev);

    // Paned: Folder Tree | Breadcrumb + Search + Virtualized ListView
    let paned = Paned::new(Orientation::Horizontal);
    paned.add_css_class("boru-arc-paned");
    paned.set_hexpand(true);
    paned.set_vexpand(true);
    paned.set_position(252);

    let tree_card = GtkBox::new(Orientation::Vertical, 6);
    tree_card.add_css_class("boru-arc-tree");
    let tree_hdr = section_lbl("KLASÖR AĞACI");
    tree_card.append(&tree_hdr);
    let tree_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Automatic)
        .vscrollbar_policy(PolicyType::Automatic)
        .vexpand(true)
        .build();
    let tree_box = GtkBox::new(Orientation::Vertical, 2);
    tree_scroll.set_child(Some(&tree_box));
    tree_card.append(&tree_scroll);
    paned.set_start_child(Some(&tree_card));

    let right_col = GtkBox::new(Orientation::Vertical, 8);
    right_col.set_margin_start(8);
    right_col.set_hexpand(true);
    right_col.set_vexpand(true);

    let nav_row = GtkBox::new(Orientation::Horizontal, 8);
    let crumb_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Automatic)
        .vscrollbar_policy(PolicyType::Never)
        .hexpand(true)
        .build();
    let crumb_box = GtkBox::new(Orientation::Horizontal, 4);
    crumb_scroll.set_child(Some(&crumb_box));
    let search_entry = Entry::builder()
        .placeholder_text("Arşivde ara (Türkçe duyarsız)...")
        .width_chars(24)
        .build();
    let btn_search_tr = make_toggle_pill("TR", "Türkçe karakter duyarsız arama", true);
    let btn_search_global = make_toggle_pill("Tümü", "Tüm klasörlerde ara", true);
    nav_row.append(&crumb_scroll);
    nav_row.append(&search_entry);
    nav_row.append(&btn_search_tr);
    nav_row.append(&btn_search_global);
    right_col.append(&nav_row);

    // Sort header strip
    let sort_row = GtkBox::new(Orientation::Horizontal, 4);
    let btn_sort_name = make_btn("Ad ▲", "boru-btn-flat");
    let btn_sort_size = make_btn("Açık Boyut", "boru-btn-flat");
    let btn_sort_packed = make_btn("Sıkıştırılmış", "boru-btn-flat");
    let btn_sort_ratio = make_btn("Tasarruf %", "boru-btn-flat");
    let btn_sort_mod = make_btn("Tarih", "boru-btn-flat");
    for b in [
        &btn_sort_name,
        &btn_sort_size,
        &btn_sort_packed,
        &btn_sort_ratio,
        &btn_sort_mod,
    ] {
        sort_row.append(b);
    }
    right_col.append(&sort_row);

    // Empty / Error banner
    let empty_rev = Revealer::new();
    empty_rev.set_reveal_child(true);
    let empty_card = GtkBox::new(Orientation::Vertical, 6);
    empty_card.add_css_class("boru-card");
    empty_card.set_valign(Align::Center);
    empty_card.set_halign(Align::Center);
    empty_card.set_margin_top(24);
    let empty_title = Label::new(Some("Arşiv Seçilmedi"));
    empty_title.add_css_class("boru-heading");
    let empty_desc = Label::new(Some(
        "Açmak için 'Arşiv Aç' tıklayın veya dosyaları bu pencereye sürükleyip bırakın (.zip, .7z, .tar.zst, .rar, .zst, .iso, .boruenc).",
    ));
    empty_desc.add_css_class("boru-muted");
    empty_desc.set_wrap(true);
    empty_desc.set_max_width_chars(54);
    empty_card.append(&empty_title);
    empty_card.append(&empty_desc);
    empty_rev.set_child(Some(&empty_card));
    right_col.append(&empty_rev);

    // Virtualized ListView (NO 500-item limit!)
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let selection = MultiSelection::new(Some(store.clone()));
    let factory = SignalListItemFactory::new();
    factory.connect_setup(|_, obj| {
        let item = obj.downcast_ref::<ListItem>().unwrap();
        let row = GtkBox::new(Orientation::Horizontal, 8);
        row.set_hexpand(true);
        let badge = Label::new(Some(""));
        badge.add_css_class("boru-caption");
        badge.add_css_class("boru-mono");
        badge.set_width_chars(7);
        badge.set_xalign(0.0);
        let name = Label::new(Some(""));
        name.set_hexpand(true);
        name.set_xalign(0.0);
        name.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        name.add_css_class("boru-mono");
        let sz = Label::new(Some(""));
        sz.add_css_class("boru-mono");
        sz.set_width_chars(10);
        sz.set_xalign(1.0);
        let pk = Label::new(Some(""));
        pk.add_css_class("boru-mono");
        pk.set_width_chars(10);
        pk.set_xalign(1.0);
        let ratio = Label::new(Some(""));
        ratio.add_css_class("boru-mono");
        ratio.set_width_chars(7);
        ratio.set_xalign(1.0);
        let mod_lbl = Label::new(Some(""));
        mod_lbl.add_css_class("boru-caption");
        mod_lbl.add_css_class("boru-mono");
        mod_lbl.set_width_chars(16);
        mod_lbl.set_xalign(1.0);
        row.append(&badge);
        row.append(&name);
        row.append(&sz);
        row.append(&pk);
        row.append(&ratio);
        row.append(&mod_lbl);
        item.set_child(Some(&row));
    });
    factory.connect_bind(|_, obj| {
        let item = obj.downcast_ref::<ListItem>().unwrap();
        let Some(boxed) = item.item().and_then(|o| o.downcast::<glib::BoxedAnyObject>().ok()) else {
            return;
        };
        let dr = boxed.borrow::<DisplayRow>();
        let Some(row) = item.child().and_then(|w| w.downcast::<GtkBox>().ok()) else {
            return;
        };
        let Some(badge) = row.first_child().and_then(|w| w.downcast::<Label>().ok()) else { return };
        let Some(name) = badge.next_sibling().and_then(|w| w.downcast::<Label>().ok()) else { return };
        let Some(sz) = name.next_sibling().and_then(|w| w.downcast::<Label>().ok()) else { return };
        let Some(pk) = sz.next_sibling().and_then(|w| w.downcast::<Label>().ok()) else { return };
        let Some(ratio) = pk.next_sibling().and_then(|w| w.downcast::<Label>().ok()) else { return };
        let Some(mod_lbl) = ratio.next_sibling().and_then(|w| w.downcast::<Label>().ok()) else { return };

        let pk_txt = if dr.packed > 0 {
            format_bytes(dr.packed)
        } else {
            "—".to_string()
        };
        if dr.is_folder {
            badge.set_label("KLASÖR");
            name.set_label(&format!("{} ({} öğe)", dr.display_name, dr.file_count));
            sz.set_label(&format_bytes(dr.size));
            pk.set_label(&pk_txt);
            ratio.set_label("—");
            mod_lbl.set_label("");
        } else {
            badge.set_label(if dr.is_encrypted {
                "ŞİFRELİ"
            } else if dr.is_symlink {
                "BAĞ"
            } else {
                "DOSYA"
            });
            name.set_label(&dr.display_name);
            sz.set_label(&format_bytes(dr.size));
            pk.set_label(&pk_txt);
            if let Some(sv) = dr.savings {
                ratio.set_label(&format!("{sv:.0}%"));
            } else {
                ratio.set_label("—");
            }
            mod_lbl.set_label(&dr.modified);
        }
    });

    let list_view = ListView::new(Some(selection.clone()), Some(factory));
    list_view.add_css_class("boru-arc-listview");
    let list_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Automatic)
        .vscrollbar_policy(PolicyType::Automatic)
        .vexpand(true)
        .hexpand(true)
        .build();
    list_scroll.set_child(Some(&list_view));
    right_col.append(&list_scroll);
    paned.set_end_child(Some(&right_col));
    browser_page.append(&paned);

    // ---- PAGE 2: CREATE NEW ARCHIVE ----
    let create_page = GtkBox::new(Orientation::Vertical, 12);
    create_page.set_margin_start(18);
    create_page.set_margin_end(18);
    create_page.set_margin_top(16);
    create_page.set_margin_bottom(16);

    let c_title = Label::new(Some("Yeni Arşiv Oluştur"));
    c_title.add_css_class("boru-display");
    c_title.set_xalign(0.0);
    create_page.append(&c_title);

    let c_card = GtkBox::new(Orientation::Vertical, 10);
    c_card.add_css_class("boru-card");
    let c_btn_row = GtkBox::new(Orientation::Horizontal, 8);
    let btn_add_files = make_btn("+ Dosya Ekle", "boru-btn");
    let btn_add_dir = make_btn("+ Klasör Ekle", "boru-btn");
    let btn_clear_srcs = make_btn("Listeyi Temizle", "boru-btn-flat");
    c_btn_row.append(&btn_add_files);
    c_btn_row.append(&btn_add_dir);
    c_btn_row.append(&btn_clear_srcs);
    c_card.append(&c_btn_row);

    let new_src_scroll = ScrolledWindow::builder()
        .min_content_height(130)
        .max_content_height(210)
        .build();
    let new_src_box = GtkBox::new(Orientation::Vertical, 4);
    new_src_scroll.set_child(Some(&new_src_box));
    c_card.append(&new_src_scroll);
    create_page.append(&c_card);

    let c_opts = GtkBox::new(Orientation::Vertical, 10);
    c_opts.add_css_class("boru-card");
    let fmt_row = GtkBox::new(Orientation::Horizontal, 8);
    let fmt_lbl = Label::new(Some("Biçim:"));
    fmt_lbl.add_css_class("boru-caption");
    let fmt_seg = GtkBox::new(Orientation::Horizontal, 2);
    fmt_seg.add_css_class("boru-segmented");
    let fmt_choices = ["tar.zst", "zip", "7z", "tar.gz", "tar.xz", "tar"];
    let mut fmt_btns = Vec::new();
    for fc in fmt_choices {
        let b = make_seg_btn(fc, fc == config.default_format);
        fmt_seg.append(&b);
        fmt_btns.push((fc.to_string(), b));
    }
    fmt_row.append(&fmt_lbl);
    fmt_row.append(&fmt_seg);
    c_opts.append(&fmt_row);

    // 12px knobless compression level slider
    let lvl_hdr = GtkBox::new(Orientation::Horizontal, 6);
    let lvl_lbl = Label::new(Some("Sıkıştırma Seviyesi (1: Hızlı • 9: En Küçük)"));
    lvl_lbl.add_css_class("boru-caption");
    lvl_lbl.set_hexpand(true);
    lvl_lbl.set_xalign(0.0);
    let lvl_val = Label::new(Some(&format!("Seviye {}", config.default_level)));
    lvl_val.add_css_class("boru-mono");
    lvl_val.add_css_class("boru-caption");
    lvl_hdr.append(&lvl_lbl);
    lvl_hdr.append(&lvl_val);
    let lvl_scale = Scale::with_range(Orientation::Horizontal, 1.0, 9.0, 1.0);
    lvl_scale.set_value(config.default_level as f64);
    lvl_scale.set_draw_value(false);
    c_opts.append(&lvl_hdr);
    c_opts.append(&lvl_scale);

    let out_row = GtkBox::new(Orientation::Horizontal, 8);
    let new_out_entry = Entry::builder()
        .placeholder_text("Hedef arşiv yolu (ör. /home/.../yedek.tar.zst)")
        .hexpand(true)
        .build();
    let btn_pick_out = make_btn("Konum Seç...", "boru-btn");
    out_row.append(&new_out_entry);
    out_row.append(&btn_pick_out);
    c_opts.append(&out_row);

    let new_pw_row = GtkBox::new(Orientation::Horizontal, 8);
    let new_pw_lbl = Label::new(Some("Parola (ZIP AES-256 / 7z):"));
    new_pw_lbl.add_css_class("boru-caption");
    let new_pw_entry = PasswordEntry::new();
    new_pw_entry.set_hexpand(true);
    new_pw_entry.set_show_peek_icon(true);
    new_pw_row.append(&new_pw_lbl);
    new_pw_row.append(&new_pw_entry);
    c_opts.append(&new_pw_row);

    let btn_create_go = make_btn("Arşivi Oluştur", "boru-btn-primary");
    btn_create_go.set_halign(Align::Start);
    c_opts.append(&btn_create_go);
    create_page.append(&c_opts);

    // ---- PAGE 3: BORUOS EXCLUSIVE ENCRYPTION (.boruenc) ----
    let enc_page = GtkBox::new(Orientation::Vertical, 12);
    enc_page.set_margin_start(18);
    enc_page.set_margin_end(18);
    enc_page.set_margin_top(16);
    enc_page.set_margin_bottom(16);

    let e_title = Label::new(Some("BörüOS Özel Şifreleme (.boruenc)"));
    e_title.add_css_class("boru-display");
    e_title.set_xalign(0.0);
    enc_page.append(&e_title);

    let e_sub = Label::new(Some(
        "XChaCha20-Poly1305 + Argon2id + HKDF-SHA256 • Yalnızca BörüOS tarafından çözülebilir.",
    ));
    e_sub.add_css_class("boru-muted");
    e_sub.set_xalign(0.0);
    enc_page.append(&e_sub);

    let e_card = GtkBox::new(Orientation::Vertical, 10);
    e_card.add_css_class("boru-card");

    let e_mode_seg = GtkBox::new(Orientation::Horizontal, 2);
    e_mode_seg.add_css_class("boru-segmented");
    e_mode_seg.set_halign(Align::Start);
    let em_enc = make_seg_btn("Şifrele", true);
    let em_dec = make_seg_btn("Şifre Çöz", false);
    let em_ver = make_seg_btn("Doğrula", false);
    e_mode_seg.append(&em_enc);
    e_mode_seg.append(&em_dec);
    e_mode_seg.append(&em_ver);
    e_card.append(&e_mode_seg);

    let e_src_row = GtkBox::new(Orientation::Horizontal, 8);
    let enc_src_entry = Entry::builder()
        .placeholder_text("Kaynak dosya veya klasör...")
        .hexpand(true)
        .build();
    let btn_enc_src_file = make_btn("Dosya...", "boru-btn");
    let btn_enc_src_dir = make_btn("Klasör...", "boru-btn");
    e_src_row.append(&enc_src_entry);
    e_src_row.append(&btn_enc_src_file);
    e_src_row.append(&btn_enc_src_dir);
    e_card.append(&e_src_row);

    let enc_info_lbl = Label::new(Some(""));
    enc_info_lbl.add_css_class("boru-caption");
    enc_info_lbl.add_css_class("boru-mono");
    enc_info_lbl.set_xalign(0.0);
    e_card.append(&enc_info_lbl);

    let e_out_row = GtkBox::new(Orientation::Horizontal, 8);
    let enc_out_entry = Entry::builder()
        .placeholder_text("Hedef çıktı yolu (ör. dosya.boruenc veya hedef klasör)")
        .hexpand(true)
        .build();
    let btn_enc_out = make_btn("Hedef...", "boru-btn");
    e_out_row.append(&enc_out_entry);
    e_out_row.append(&btn_enc_out);
    e_card.append(&e_out_row);

    let km_row = GtkBox::new(Orientation::Horizontal, 8);
    let km_lbl = Label::new(Some("Anahtar Kapsamı:"));
    km_lbl.add_css_class("boru-caption");
    let km_seg = GtkBox::new(Orientation::Horizontal, 2);
    km_seg.add_css_class("boru-segmented");
    let km_univ = make_seg_btn("BörüOS Evrensel", true);
    let km_dev = make_seg_btn("Sadece Bu Cihaz (.borukey)", false);
    km_seg.append(&km_univ);
    km_seg.append(&km_dev);
    km_row.append(&km_lbl);
    km_row.append(&km_seg);
    e_card.append(&km_row);

    let enc_pw_entry = PasswordEntry::new();
    enc_pw_entry.set_show_peek_icon(true);
    let enc_pw2_entry = PasswordEntry::new();
    enc_pw2_entry.set_show_peek_icon(true);
    let pw_grid = GtkBox::new(Orientation::Horizontal, 8);
    let pw1_col = GtkBox::new(Orientation::Vertical, 4);
    pw1_col.set_hexpand(true);
    pw1_col.append(&caption_lbl("Parola"));
    pw1_col.append(&enc_pw_entry);
    let pw2_col = GtkBox::new(Orientation::Vertical, 4);
    pw2_col.set_hexpand(true);
    pw2_col.append(&caption_lbl("Parola (Tekrar)"));
    pw2_col.append(&enc_pw2_entry);
    pw_grid.append(&pw1_col);
    pw_grid.append(&pw2_col);
    e_card.append(&pw_grid);

    let (str_wrap, str_fill, str_lbl) = make_strength_meter();
    e_card.append(&str_wrap);

    let wipe_row = GtkBox::new(Orientation::Horizontal, 10);
    let enc_wipe_switch = Switch::new();
    enc_wipe_switch.set_active(config.secure_wipe_default);
    let wipe_lbl = Label::new(Some(
        "Kaynağı güvenli sil (şifreleme sonrası rastgele veri + sıfır ile üzerine yaz)",
    ));
    wipe_lbl.add_css_class("boru-caption");
    wipe_row.append(&enc_wipe_switch);
    wipe_row.append(&wipe_lbl);
    e_card.append(&wipe_row);

    let btn_enc_run = make_btn("Şifrelemeyi Başlat", "boru-btn-primary");
    btn_enc_run.set_halign(Align::Start);
    e_card.append(&btn_enc_run);

    let enc_status_lbl = Label::new(Some(""));
    enc_status_lbl.add_css_class("boru-caption");
    enc_status_lbl.set_xalign(0.0);
    enc_status_lbl.set_wrap(true);
    e_card.append(&enc_status_lbl);

    enc_page.append(&e_card);

    // ---- PAGE 4: DISK & VAULT (LUKS2) ----
    let disk_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .build();
    let disk_page = GtkBox::new(Orientation::Vertical, 12);
    disk_page.set_margin_start(18);
    disk_page.set_margin_end(18);
    disk_page.set_margin_top(16);
    disk_page.set_margin_bottom(16);

    let d_title = Label::new(Some("Disk & Şifreli Kasa (LUKS2 • BörüOS Özel)"));
    d_title.add_css_class("boru-display");
    d_title.set_xalign(0.0);
    disk_page.append(&d_title);

    let vault_card = GtkBox::new(Orientation::Vertical, 10);
    vault_card.add_css_class("boru-card");
    vault_card.append(&section_lbl("SANAL ŞİFRELİ KASA (.boruvault)"));

    let v_row1 = GtkBox::new(Orientation::Horizontal, 8);
    let vault_name_entry = Entry::builder().placeholder_text("Kasa adı (ör. OzelKasa)").hexpand(true).build();
    let vault_dir_default = glib::home_dir().to_string_lossy().into_owned();
    let vault_dir_entry = Entry::builder()
        .text(vault_dir_default.as_str())
        .hexpand(true)
        .build();
    let btn_vault_dir = make_btn("Dizin...", "boru-btn");
    v_row1.append(&vault_name_entry);
    v_row1.append(&vault_dir_entry);
    v_row1.append(&btn_vault_dir);
    vault_card.append(&v_row1);

    let v_sz_hdr = GtkBox::new(Orientation::Horizontal, 6);
    let v_sz_lbl = Label::new(Some("Kasa Boyutu"));
    v_sz_lbl.add_css_class("boru-caption");
    v_sz_lbl.set_hexpand(true);
    v_sz_lbl.set_xalign(0.0);
    let v_sz_val = Label::new(Some("512 MB"));
    v_sz_val.add_css_class("boru-mono");
    v_sz_val.add_css_class("boru-caption");
    v_sz_hdr.append(&v_sz_lbl);
    v_sz_hdr.append(&v_sz_val);
    let v_sz_scale = Scale::with_range(Orientation::Horizontal, 64.0, 8192.0, 64.0);
    v_sz_scale.set_value(512.0);
    v_sz_scale.set_draw_value(false);
    vault_card.append(&v_sz_hdr);
    vault_card.append(&v_sz_scale);

    let v_key_seg = GtkBox::new(Orientation::Horizontal, 2);
    v_key_seg.add_css_class("boru-segmented");
    v_key_seg.set_halign(Align::Start);
    let vk_univ = make_seg_btn("BörüOS Evrensel", true);
    let vk_dev = make_seg_btn("Sadece Bu Cihaz (.borukey)", false);
    v_key_seg.append(&vk_univ);
    v_key_seg.append(&vk_dev);
    vault_card.append(&v_key_seg);

    let v_pw_row = GtkBox::new(Orientation::Horizontal, 8);
    let vault_pw_entry = PasswordEntry::new();
    vault_pw_entry.set_hexpand(true);
    vault_pw_entry.set_show_peek_icon(true);
    let btn_create_vault = make_btn("Kasa Oluştur", "boru-btn-primary");
    let btn_open_vault_file = make_btn("Mevcut .boruvault Aç", "boru-btn");
    v_pw_row.append(&vault_pw_entry);
    v_pw_row.append(&btn_create_vault);
    v_pw_row.append(&btn_open_vault_file);
    vault_card.append(&v_pw_row);

    let vault_list_box = GtkBox::new(Orientation::Vertical, 4);
    vault_card.append(&vault_list_box);
    disk_page.append(&vault_card);

    let phys_card = GtkBox::new(Orientation::Vertical, 10);
    phys_card.add_css_class("boru-card");
    let phys_hdr = GtkBox::new(Orientation::Horizontal, 8);
    let p_lbl = section_lbl("HARİCİ DİSKLER VE BÖLÜMLER (SİSTEM DİSKİ OTOMATİK KORUMALI)");
    p_lbl.set_hexpand(true);
    let btn_refresh_disks = make_btn("Yenile", "boru-btn");
    phys_hdr.append(&p_lbl);
    phys_hdr.append(&btn_refresh_disks);
    phys_card.append(&phys_hdr);

    let disk_list_box = GtkBox::new(Orientation::Vertical, 6);
    phys_card.append(&disk_list_box);

    let disk_target_lbl = Label::new(Some("Şifrelemek için aşağıdan korumasız harici bir bölüm seçin."));
    disk_target_lbl.add_css_class("boru-caption");
    disk_target_lbl.set_xalign(0.0);
    phys_card.append(&disk_target_lbl);

    let disk_pw_entry = PasswordEntry::new();
    disk_pw_entry.set_show_peek_icon(true);
    let disk_confirm_entry = Entry::builder()
        .placeholder_text("Çift onay: bölüm yolunu aynen yazın (ör. /dev/sdb1)")
        .build();
    let disk_confirm_chk = CheckButton::with_label(
        "Seçili bölümdeki TÜM verilerin silineceğini ve yalnızca BörüOS anahtarıyla açılabileceğini onaylıyorum.",
    );
    let btn_encrypt_disk = make_btn("Bölümü LUKS2 ile Şifrele (pkexec)", "boru-btn-danger");
    btn_encrypt_disk.set_halign(Align::Start);
    let disk_status_lbl = Label::new(Some(""));
    disk_status_lbl.add_css_class("boru-caption");
    disk_status_lbl.set_xalign(0.0);
    disk_status_lbl.set_wrap(true);

    phys_card.append(&caption_lbl("Disk Parolası"));
    phys_card.append(&disk_pw_entry);
    phys_card.append(&disk_confirm_entry);
    phys_card.append(&disk_confirm_chk);
    phys_card.append(&btn_encrypt_disk);
    phys_card.append(&disk_status_lbl);
    disk_page.append(&phys_card);
    disk_scroll.set_child(Some(&disk_page));

    // ---- PAGE 5: SETTINGS & BORUOS KEY ----
    let settings_page = GtkBox::new(Orientation::Vertical, 12);
    settings_page.set_margin_start(18);
    settings_page.set_margin_end(18);
    settings_page.set_margin_top(16);
    settings_page.set_margin_bottom(16);

    let s_title = Label::new(Some("Ayarlar ve BörüOS Anahtar Yönetimi"));
    s_title.add_css_class("boru-display");
    s_title.set_xalign(0.0);
    settings_page.append(&s_title);

    let s_card = GtkBox::new(Orientation::Vertical, 12);
    s_card.add_css_class("boru-card");

    let drop_row = GtkBox::new(Orientation::Horizontal, 10);
    let drop_lbl = Label::new(Some("BörüDrop Entegrasyonu (kapalıyken buton gizlenir ve devre dışı kalır)"));
    drop_lbl.set_hexpand(true);
    drop_lbl.set_xalign(0.0);
    let settings_drop_switch = Switch::new();
    settings_drop_switch.set_active(config.borudrop_enabled);
    drop_row.append(&drop_lbl);
    drop_row.append(&settings_drop_switch);
    s_card.append(&drop_row);

    let smart_row = GtkBox::new(Orientation::Horizontal, 10);
    let smart_lbl = Label::new(Some("Akıllı Alt Klasör (Anti-Tarbomb koruması)"));
    smart_lbl.set_hexpand(true);
    smart_lbl.set_xalign(0.0);
    let settings_smart_switch = Switch::new();
    settings_smart_switch.set_active(config.smart_subdir);
    smart_row.append(&smart_lbl);
    smart_row.append(&settings_smart_switch);
    s_card.append(&smart_row);

    settings_page.append(&s_card);

    let k_card = GtkBox::new(Orientation::Vertical, 10);
    k_card.add_css_class("boru-card");
    k_card.append(&section_lbl("BÖRÜOS CİHAZ ANAHTARI (.borukey)"));
    let settings_fp_lbl = Label::new(Some(&format!(
        "Aktif Anahtar Parmak İzi: {fp_hex} • Konum: {}",
        device_key_path().display()
    )));
    settings_fp_lbl.add_css_class("boru-mono");
    settings_fp_lbl.add_css_class("boru-caption");
    settings_fp_lbl.set_xalign(0.0);
    k_card.append(&settings_fp_lbl);

    let k_btn_row = GtkBox::new(Orientation::Horizontal, 8);
    let btn_export_key = make_btn("Anahtarı Dışa Aktar (.borukey)", "boru-btn-primary");
    let btn_import_key = make_btn("Anahtar İçe Aktar (.borukey)", "boru-btn");
    k_btn_row.append(&btn_export_key);
    k_btn_row.append(&btn_import_key);
    k_card.append(&k_btn_row);

    let k_spec = Label::new(Some(
        "Şifreleme Mimarisi: XChaCha20-Poly1305 (256-bit AEAD, 64 KiB akış parçaları + kesilme koruması) • Argon2id (64 MiB, t=3, p=4) + HKDF-SHA256 • LUKS2 aes-xts-plain64 512-bit.",
    ));
    k_spec.add_css_class("boru-muted");
    k_spec.set_wrap(true);
    k_spec.set_xalign(0.0);
    k_card.append(&k_spec);
    settings_page.append(&k_card);

    stack.add_named(&browser_page, Some("browser"));
    stack.add_named(&create_page, Some("create"));
    stack.add_named(&enc_page, Some("encrypt"));
    stack.add_named(&disk_scroll, Some("disk"));
    stack.add_named(&settings_page, Some("settings"));
    stack.set_visible_child_name("browser");

    sheet.append(&prog_rev);
    sheet.append(&stack);
    root.append(&sidebar);
    root.append(&sheet);
    shell.set_body(&root);

    let state = Rc::new(RefCell::new(UiState {
        shell: shell.clone(),
        _theme: theme,
        config,
        active_nav: "browser".into(),
        preview_root: preview_root.clone(),
        cancel_flag: Arc::new(AtomicBool::new(false)),
        busy: false,
        summary: None,
        tree: None,
        current_folder: String::new(),
        archive_password: None,
        sort_col: SortCol::Name,
        sort_asc: true,
        search_global: true,
        search_tr: true,
        selected_format_new: "tar.zst".into(),
        new_sources: Vec::new(),
        enc_mode: "encrypt".into(),
        enc_key_mode: BoruKeyMode::Universal,
        vault_key_mode: BoruKeyMode::Universal,
        nav_buttons,
        stack,
        recent_box,
        fp_badge,
        btn_extract_here: btn_extract_here.clone(),
        btn_extract_to: btn_extract_to.clone(),
        btn_extract_sel: btn_extract_sel.clone(),
        btn_add_items: btn_add_items.clone(),
        btn_del_items: btn_del_items.clone(),
        btn_test_arc: btn_test_arc.clone(),
        btn_borudrop: btn_borudrop.clone(),
        m_fmt,
        m_cnt,
        m_cnt_sub,
        m_uncomp,
        m_arc,
        m_arc_sub,
        warn_rev,
        warn_lbl,
        pw_rev,
        pw_entry: pw_entry.clone(),
        prog_rev,
        prog_bar,
        prog_lbl,
        tree_box,
        crumb_box,
        search_entry: search_entry.clone(),
        store,
        selection,
        empty_rev,
        empty_title,
        empty_desc,
        new_src_box,
        new_out_entry: new_out_entry.clone(),
        new_pw_entry: new_pw_entry.clone(),
        new_level: 6,
        enc_src_entry: enc_src_entry.clone(),
        enc_out_entry: enc_out_entry.clone(),
        enc_info_lbl,
        enc_pw_entry: enc_pw_entry.clone(),
        enc_pw2_entry: enc_pw2_entry.clone(),
        enc_wipe_switch: enc_wipe_switch.clone(),
        enc_status_lbl,
        vault_list_box,
        disk_list_box,
        vault_size_mb: 512,
        vault_name_entry: vault_name_entry.clone(),
        vault_dir_entry: vault_dir_entry.clone(),
        vault_pw_entry: vault_pw_entry.clone(),
        disk_pw_entry: disk_pw_entry.clone(),
        disk_confirm_entry: disk_confirm_entry.clone(),
        disk_confirm_chk: disk_confirm_chk.clone(),
        disk_selected_dev: None,
        disk_target_lbl,
        disk_status_lbl,
        cached_devices: Vec::new(),
        settings_fp_lbl,
    }));

    // Initial UI sync
    {
        let st = state.borrow();
        st.sync_action_buttons();
    }
    rebuild_recent(&state);
    rebuild_vaults(&state);

    // Cleanup temp preview folder on close
    shell.window.connect_close_request(move |_| {
        let _ = std::fs::remove_dir_all(&preview_root);
        glib::Propagation::Proceed
    });

    // Sidebar navigation
    let nav_list = state.borrow().nav_buttons.clone();
    for (id, btn) in nav_list {
        let st = state.clone();
        btn.connect_clicked(move |_| {
            switch_nav(&st, &id);
            if id == "disk" {
                refresh_disks(&st);
            }
        });
    }

    // Cancel running job
    {
        let st = state.clone();
        btn_cancel.connect_clicked(move |_| {
            st.borrow().cancel_flag.store(true, Ordering::Relaxed);
            st.borrow().prog_lbl.set_label("İptal ediliyor...");
        });
    }

    // Browser actions
    {
        let st = state.clone();
        btn_open.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Arşiv veya Şifreli Dosya Aç").build();
            let st_cb = st.clone();
            dlg.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(file) = res {
                    if let Some(p) = file.path() {
                        route_opened_path(&st_cb, p);
                    }
                }
            });
        });
    }

    {
        let st = state.clone();
        btn_pw_apply.connect_clicked(move |_| {
            let pw = st.borrow().pw_entry.text().to_string();
            let path = st.borrow().summary.as_ref().map(|s| s.path.clone());
            st.borrow_mut().archive_password = if pw.is_empty() { None } else { Some(pw) };
            if let Some(p) = path {
                load_archive_async(&st, p);
            }
        });
    }

    {
        let st = state.clone();
        btn_extract_here.connect_clicked(move |_| {
            let info = {
                let s = st.borrow();
                s.summary.as_ref().map(|a| {
                    (
                        a.path.clone(),
                        a.path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf(),
                        s.config.smart_subdir,
                        s.archive_password.clone(),
                    )
                })
            };
            if let Some((arc, dest, smart, pw)) = info {
                run_extract_bg(&st, arc, dest, smart, None, pw);
            }
        });
    }

    {
        let st = state.clone();
        btn_extract_to.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Hedef Klasör Seç").build();
            let st_cb = st.clone();
            dlg.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(folder) = res {
                    if let Some(dest) = folder.path() {
                        let info = {
                            let s = st_cb.borrow();
                            s.summary.as_ref().map(|a| {
                                (a.path.clone(), s.config.smart_subdir, s.archive_password.clone())
                            })
                        };
                        if let Some((arc, smart, pw)) = info {
                            run_extract_bg(&st_cb, arc, dest, smart, None, pw);
                        }
                    }
                }
            });
        });
    }

    {
        let st = state.clone();
        btn_extract_sel.connect_clicked(move |_| {
            let sel = st.borrow().selected_entry_names();
            if sel.is_empty() {
                st.borrow().shell.show_toast("Çıkartmak için listeden öğe seçin.", "warn");
                return;
            }
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Seçili Öğeler İçin Klasör").build();
            let st_cb = st.clone();
            dlg.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(folder) = res {
                    if let Some(dest) = folder.path() {
                        let info = {
                            let s = st_cb.borrow();
                            s.summary.as_ref().map(|a| (a.path.clone(), s.archive_password.clone()))
                        };
                        if let Some((arc, pw)) = info {
                            run_extract_bg(&st_cb, arc, dest, false, Some(sel), pw);
                        }
                    }
                }
            });
        });
    }

    {
        let st = state.clone();
        btn_add_items.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Arşive Eklenecek Dosyalar").build();
            let st_cb = st.clone();
            dlg.open_multiple(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(list) = res {
                    let mut paths = Vec::new();
                    for i in 0..list.n_items() {
                        if let Some(f) = list.item(i).and_then(|o| o.downcast::<gio::File>().ok()) {
                            if let Some(p) = f.path() {
                                paths.push(p);
                            }
                        }
                    }
                    if paths.is_empty() {
                        return;
                    }
                    let info = {
                        let s = st_cb.borrow();
                        s.summary
                            .as_ref()
                            .map(|a| (a.path.clone(), s.archive_password.clone(), s.config.default_level))
                    };
                    if let Some((arc, pw, lvl)) = info {
                        run_bg_job(&st_cb, "Arşive ekleniyor...", move |cancel, tx| {
                            let r = add_to_archive(&arc, &paths, pw.as_deref(), lvl, &cancel, &|f, m| {
                                let _ = tx.send(BgEvent::Progress(f, m.into()));
                            });
                            let _ = tx.send(BgEvent::DoneOpen(r, Some(arc)));
                        });
                    }
                }
            });
        });
    }

    {
        let st = state.clone();
        btn_del_items.connect_clicked(move |_| {
            let sel = st.borrow().selected_entry_names();
            if sel.is_empty() {
                st.borrow().shell.show_toast("Silmek için listeden öğe seçin.", "warn");
                return;
            }
            let info = {
                let s = st.borrow();
                s.summary
                    .as_ref()
                    .map(|a| (a.path.clone(), s.archive_password.clone(), s.config.default_level))
            };
            if let Some((arc, pw, lvl)) = info {
                run_bg_job(&st, "Öğeler siliniyor...", move |cancel, tx| {
                    let r = delete_from_archive(&arc, &sel, pw.as_deref(), lvl, &cancel, &|f, m| {
                        let _ = tx.send(BgEvent::Progress(f, m.into()));
                    });
                    let _ = tx.send(BgEvent::DoneOpen(r, Some(arc)));
                });
            }
        });
    }

    {
        let st = state.clone();
        btn_test_arc.connect_clicked(move |_| {
            let info = {
                let s = st.borrow();
                s.summary.as_ref().map(|a| (a.path.clone(), s.archive_password.clone()))
            };
            if let Some((arc, pw)) = info {
                run_bg_job(&st, "Bütünlük testi çalışıyor...", move |cancel, tx| {
                    let r = test_archive_integrity(&arc, pw.as_deref(), &cancel, &|f, m| {
                        let _ = tx.send(BgEvent::Progress(f, m.into()));
                    });
                    let _ = tx.send(BgEvent::Done(r, None));
                });
            }
        });
    }

    {
        let st = state.clone();
        btn_borudrop.connect_clicked(move |_| {
            let s = st.borrow();
            if !s.config.borudrop_enabled {
                s.shell.show_toast("BörüDrop entegrasyonu ayarlardan devre dışı.", "warn");
                return;
            }
            let Some(arc) = s.summary.as_ref().map(|a| a.path.clone()) else {
                s.shell.show_toast("Önce bir arşiv açın.", "warn");
                return;
            };
            match send_to_borudrop(&[arc], "boru-archive") {
                Ok(msg) => s.shell.show_toast(&msg, "ok"),
                Err(err) => s.shell.show_toast(&err, "danger"),
            }
        });
    }

    // Search & sort
    {
        let st = state.clone();
        search_entry.connect_changed(move |_| render_browser_list(&st));
        let st = state.clone();
        btn_search_tr.connect_toggled(move |tb| {
            st.borrow_mut().search_tr = tb.is_active();
            render_browser_list(&st);
        });
        let st = state.clone();
        btn_search_global.connect_toggled(move |tb| {
            st.borrow_mut().search_global = tb.is_active();
            render_browser_list(&st);
        });
    }
    for (btn, col) in [
        (&btn_sort_name, SortCol::Name),
        (&btn_sort_size, SortCol::Size),
        (&btn_sort_packed, SortCol::Packed),
        (&btn_sort_ratio, SortCol::Ratio),
        (&btn_sort_mod, SortCol::Modified),
    ] {
        let st = state.clone();
        btn.connect_clicked(move |_| {
            {
                let mut s = st.borrow_mut();
                if s.sort_col == col {
                    s.sort_asc = !s.sort_asc;
                } else {
                    s.sort_col = col;
                    s.sort_asc = col == SortCol::Name;
                }
            }
            render_browser_list(&st);
        });
    }

    // Double-click activate in ListView (folder -> navigate, file -> safe preview)
    {
        let st = state.clone();
        list_view.connect_activate(move |_, pos| {
            let item = st.borrow().store.item(pos);
            let Some(boxed) = item.and_then(|o| o.downcast::<glib::BoxedAnyObject>().ok()) else {
                return;
            };
            let row = boxed.borrow::<DisplayRow>().clone();
            if row.is_folder {
                st.borrow_mut().current_folder = row.full_path;
                rebuild_tree_and_crumbs(&st);
                render_browser_list(&st);
            } else {
                let info = {
                    let s = st.borrow();
                    s.summary
                        .as_ref()
                        .map(|a| (a.path.clone(), s.preview_root.clone(), s.archive_password.clone()))
                };
                if let Some((arc, proot, pw)) = info {
                    run_bg_job(&st, "Önizleme hazırlanıyor...", move |_cancel, tx| {
                        let res = extract_single_for_preview(&arc, &row.full_path, &proot, pw.as_deref());
                        match res {
                            Ok(p) => {
                                let _ = spawn_detached("xdg-open", &[p.to_string_lossy().into_owned()], None);
                                let _ = tx.send(BgEvent::Done(Ok(format!("Önizleme açıldı: {}", row.display_name)), None));
                            }
                            Err(e) => {
                                let _ = tx.send(BgEvent::Done(Err(e), None));
                            }
                        }
                    });
                }
            }
        });
    }

    // Create archive handlers
    {
        let st = state.clone();
        btn_add_files.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Dosya Seç").build();
            let st_cb = st.clone();
            dlg.open_multiple(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(list) = res {
                    let mut s = st_cb.borrow_mut();
                    for i in 0..list.n_items() {
                        if let Some(f) = list.item(i).and_then(|o| o.downcast::<gio::File>().ok()) {
                            if let Some(p) = f.path() {
                                if !s.new_sources.contains(&p) {
                                    s.new_sources.push(p);
                                }
                            }
                        }
                    }
                    drop(s);
                    rebuild_new_sources(&st_cb);
                }
            });
        });
        let st = state.clone();
        btn_add_dir.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Klasör Seç").build();
            let st_cb = st.clone();
            dlg.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(p) = f.path() {
                        let mut s = st_cb.borrow_mut();
                        if !s.new_sources.contains(&p) {
                            s.new_sources.push(p);
                        }
                        drop(s);
                        rebuild_new_sources(&st_cb);
                    }
                }
            });
        });
        let st = state.clone();
        btn_clear_srcs.connect_clicked(move |_| {
            st.borrow_mut().new_sources.clear();
            rebuild_new_sources(&st);
        });
        for (fc, b) in &fmt_btns {
            let st = state.clone();
            let fc_cl = fc.clone();
            let all = fmt_btns.clone();
            b.connect_clicked(move |_| {
                for (name, btn_i) in &all {
                    if name == &fc_cl {
                        btn_i.add_css_class("boru-seg-btn-active");
                    } else {
                        btn_i.remove_css_class("boru-seg-btn-active");
                    }
                }
                let mut s = st.borrow_mut();
                s.selected_format_new = fc_cl.clone();
                s.config.default_format = fc_cl.clone();
                let _ = save_config(&s.config);
            });
        }
        let st = state.clone();
        let lbl = lvl_val.clone();
        lvl_scale.connect_value_changed(move |sc| {
            let v = sc.value().round().clamp(1.0, 9.0) as u32;
            lbl.set_label(&format!("Seviye {v}"));
            let mut s = st.borrow_mut();
            s.new_level = v;
            s.config.default_level = v;
            let _ = save_config(&s.config);
        });
        let st = state.clone();
        btn_pick_out.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let fmt = st.borrow().selected_format_new.clone();
            let default_name = st
                .borrow()
                .new_sources
                .first()
                .and_then(|p| p.file_stem())
                .map(|n| format!("{}.{}", n.to_string_lossy(), fmt))
                .unwrap_or_else(|| format!("arsiv.{fmt}"));
            let dlg = FileDialog::builder()
                .title("Arşiv Konumu Seç")
                .initial_name(&default_name)
                .build();
            let st_cb = st.clone();
            dlg.save(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(p) = f.path() {
                        st_cb.borrow().new_out_entry.set_text(&p.to_string_lossy());
                    }
                }
            });
        });
        let st = state.clone();
        btn_create_go.connect_clicked(move |_| {
            let (sources, out_str, lvl, pw, fmt) = {
                let s = st.borrow();
                (
                    s.new_sources.clone(),
                    s.new_out_entry.text().trim().to_string(),
                    s.new_level,
                    s.new_pw_entry.text().to_string(),
                    s.selected_format_new.clone(),
                )
            };
            if sources.is_empty() {
                st.borrow().shell.show_toast("En az bir dosya veya klasör ekleyin.", "warn");
                return;
            }
            let out_path = if out_str.is_empty() {
                let parent = sources[0].parent().unwrap_or_else(|| Path::new("."));
                let stem = sources[0].file_stem().and_then(|n| n.to_str()).unwrap_or("arsiv");
                parent.join(format!("{stem}.{fmt}"))
            } else {
                PathBuf::from(out_str)
            };
            let pw_opt = if pw.is_empty() { None } else { Some(pw) };
            let out_cl = out_path.clone();
            run_bg_job(&st, "Arşiv oluşturuluyor...", move |cancel, tx| {
                let r = create_archive(&sources, &out_cl, lvl, pw_opt.as_deref(), &cancel, &|f, m| {
                    let _ = tx.send(BgEvent::Progress(f, m.into()));
                });
                let _ = tx.send(BgEvent::DoneOpen(r, Some(out_cl)));
            });
        });
    }

    // Encrypt page handlers
    {
        let mode_btns = [
            ("encrypt", em_enc.clone(), "Şifrelemeyi Başlat"),
            ("decrypt", em_dec.clone(), "Şifreyi Çöz"),
            ("verify", em_ver.clone(), "Bütünlüğü Doğrula"),
        ];
        for (m, b, action_txt) in &mode_btns {
            let st = state.clone();
            let all = mode_btns.clone();
            let m_s = (*m).to_string();
            let a_s = (*action_txt).to_string();
            let run_b = btn_enc_run.clone();
            b.connect_clicked(move |_| {
                for (name, bi, _) in &all {
                    if *name == m_s {
                        bi.add_css_class("boru-seg-btn-active");
                    } else {
                        bi.remove_css_class("boru-seg-btn-active");
                    }
                }
                st.borrow_mut().enc_mode = m_s.clone();
                run_b.set_label(&a_s);
            });
        }

        let st_u = state.clone();
        let ku = km_univ.clone();
        let kd = km_dev.clone();
        ku.clone().connect_clicked(move |_| {
            ku.add_css_class("boru-seg-btn-active");
            kd.remove_css_class("boru-seg-btn-active");
            st_u.borrow_mut().enc_key_mode = BoruKeyMode::Universal;
        });
        let st_d = state.clone();
        let ku2 = km_univ.clone();
        let kd2 = km_dev.clone();
        kd2.clone().connect_clicked(move |_| {
            kd2.add_css_class("boru-seg-btn-active");
            ku2.remove_css_class("boru-seg-btn-active");
            st_d.borrow_mut().enc_key_mode = BoruKeyMode::DeviceBound;
        });

        let st = state.clone();
        enc_pw_entry.connect_changed(move |e| {
            let (score, label) = evaluate_password_strength(&e.text());
            update_strength_meter(&str_fill, &str_lbl, score, label);
            let _ = &st;
        });

        let st = state.clone();
        btn_enc_src_file.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Dosya Seç").build();
            let st_cb = st.clone();
            dlg.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(p) = f.path() {
                        set_enc_source(&st_cb, &p);
                    }
                }
            });
        });
        let st = state.clone();
        btn_enc_src_dir.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Klasör Seç").build();
            let st_cb = st.clone();
            dlg.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(p) = f.path() {
                        set_enc_source(&st_cb, &p);
                    }
                }
            });
        });
        let st = state.clone();
        btn_enc_out.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let mode = st.borrow().enc_mode.clone();
            let st_cb = st.clone();
            if mode == "decrypt" {
                let dlg = FileDialog::builder().title("Çözülecek Hedef Klasör").build();
                dlg.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                    if let Ok(f) = res {
                        if let Some(p) = f.path() {
                            st_cb.borrow().enc_out_entry.set_text(&p.to_string_lossy());
                        }
                    }
                });
            } else {
                let dlg = FileDialog::builder().title("Şifreli Dosya Hedefi").initial_name("gizli.boruenc").build();
                dlg.save(Some(&win), None::<&gio::Cancellable>, move |res| {
                    if let Ok(f) = res {
                        if let Some(p) = f.path() {
                            st_cb.borrow().enc_out_entry.set_text(&p.to_string_lossy());
                        }
                    }
                });
            }
        });

        let st = state.clone();
        btn_enc_run.connect_clicked(move |_| {
            let (mode, src_s, out_s, km, pw, pw2, wipe) = {
                let s = st.borrow();
                (
                    s.enc_mode.clone(),
                    s.enc_src_entry.text().trim().to_string(),
                    s.enc_out_entry.text().trim().to_string(),
                    s.enc_key_mode,
                    s.enc_pw_entry.text().to_string(),
                    s.enc_pw2_entry.text().to_string(),
                    s.enc_wipe_switch.is_active(),
                )
            };
            if src_s.is_empty() {
                st.borrow().shell.show_toast("Kaynak dosya/klasör seçin.", "warn");
                return;
            }
            let src = PathBuf::from(&src_s);
            let dk = if km == BoruKeyMode::DeviceBound || mode != "encrypt" {
                ensure_device_key().ok()
            } else {
                None
            };
            match mode.as_str() {
                "encrypt" => {
                    if pw.is_empty() || pw != pw2 {
                        st.borrow().shell.show_toast("Parolalar boş olamaz ve eşleşmelidir.", "warn");
                        return;
                    }
                    let out_p = if out_s.is_empty() {
                        PathBuf::from(format!("{src_s}.boruenc"))
                    } else {
                        PathBuf::from(&out_s)
                    };
                    run_bg_job(&st, "BörüOS ile şifreleniyor...", move |cancel, tx| {
                        let enc_cfg = EncryptConfig {
                            passphrase: &pw,
                            key_mode: km,
                            device_key: dk.as_ref(),
                            secure_wipe: wipe,
                        };
                        let r = encrypt_path(&src, &out_p, &enc_cfg, &cancel, &|f, m| {
                            let _ = tx.send(BgEvent::Progress(f, m.into()));
                        });
                        let _ = tx.send(BgEvent::Done(r, None));
                    });
                }
                "decrypt" => {
                    if pw.is_empty() {
                        st.borrow().shell.show_toast("Şifre çözmek için parola girin.", "warn");
                        return;
                    }
                    let dest = if out_s.is_empty() {
                        src.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
                    } else {
                        PathBuf::from(&out_s)
                    };
                    run_bg_job(&st, "BörüOS şifresi çözülüyor...", move |cancel, tx| {
                        let r = decrypt_to_dir(&src, &dest, &pw, dk.as_ref(), &cancel, &|f, m| {
                            let _ = tx.send(BgEvent::Progress(f, m.into()));
                        })
                        .map(|p| format!("Çözüldü: {}", p.display()));
                        let _ = tx.send(BgEvent::Done(r, Some(dest)));
                    });
                }
                _ => {
                    if pw.is_empty() {
                        st.borrow().shell.show_toast("Doğrulamak için parola girin.", "warn");
                        return;
                    }
                    run_bg_job(&st, "Poly1305 bütünlük doğrulanıyor...", move |cancel, tx| {
                        let r = verify_boruenc_integrity(&src, &pw, dk.as_ref(), &cancel, &|f, m| {
                            let _ = tx.send(BgEvent::Progress(f, m.into()));
                        });
                        let _ = tx.send(BgEvent::Done(r, None));
                    });
                }
            }
        });
    }

    // Disk & Vault handlers
    {
        let st = state.clone();
        let lbl = v_sz_val.clone();
        v_sz_scale.connect_value_changed(move |sc| {
            let mb = sc.value().round().max(64.0) as u64;
            lbl.set_label(&format!("{mb} MB"));
            st.borrow_mut().vault_size_mb = mb;
        });

        let st_vu = state.clone();
        let vku = vk_univ.clone();
        let vkd = vk_dev.clone();
        vku.clone().connect_clicked(move |_| {
            vku.add_css_class("boru-seg-btn-active");
            vkd.remove_css_class("boru-seg-btn-active");
            st_vu.borrow_mut().vault_key_mode = BoruKeyMode::Universal;
        });
        let st_vd = state.clone();
        let vku2 = vk_univ.clone();
        let vkd2 = vk_dev.clone();
        vkd2.clone().connect_clicked(move |_| {
            vkd2.add_css_class("boru-seg-btn-active");
            vku2.remove_css_class("boru-seg-btn-active");
            st_vd.borrow_mut().vault_key_mode = BoruKeyMode::DeviceBound;
        });

        let st = state.clone();
        btn_vault_dir.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Kasa Dizini Seç").build();
            let st_cb = st.clone();
            dlg.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(p) = f.path() {
                        st_cb.borrow().vault_dir_entry.set_text(&p.to_string_lossy());
                    }
                }
            });
        });

        let st = state.clone();
        btn_create_vault.connect_clicked(move |_| {
            let (name, dir_s, mb, pw, km) = {
                let s = st.borrow();
                (
                    s.vault_name_entry.text().trim().to_string(),
                    s.vault_dir_entry.text().trim().to_string(),
                    s.vault_size_mb,
                    s.vault_pw_entry.text().to_string(),
                    s.vault_key_mode,
                )
            };
            if name.is_empty() || pw.is_empty() {
                st.borrow().shell.show_toast("Kasa adı ve parola gerekli.", "warn");
                return;
            }
            let file_name = if name.ends_with(".boruvault") {
                name.clone()
            } else {
                format!("{name}.boruvault")
            };
            let vp = PathBuf::from(dir_s).join(&file_name);
            let dk = ensure_device_key().ok();
            let vp_cl = vp.clone();
            match create_virtual_vault(&vp, mb, &name, &pw, km, dk.as_ref()) {
                Ok(msg) => {
                    {
                        let mut s = st.borrow_mut();
                        s.config.record_vault(&name, &vp_cl);
                        let _ = save_config(&s.config);
                        s.shell.show_toast(&msg, "ok");
                    }
                    rebuild_vaults(&st);
                }
                Err(err) => {
                    st.borrow().shell.show_toast(&err, "danger");
                    st.borrow().disk_status_lbl.set_label(&err);
                }
            }
        });

        let st = state.clone();
        btn_open_vault_file.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title(".boruvault Dosyası Seç").build();
            let st_cb = st.clone();
            dlg.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(p) = f.path() {
                        let name = p.file_stem().and_then(|n| n.to_str()).unwrap_or("Kasa").to_string();
                        {
                            let mut s = st_cb.borrow_mut();
                            s.config.record_vault(&name, &p);
                            let _ = save_config(&s.config);
                        }
                        rebuild_vaults(&st_cb);
                    }
                }
            });
        });

        let st = state.clone();
        btn_refresh_disks.connect_clicked(move |_| refresh_disks(&st));

        let st = state.clone();
        btn_encrypt_disk.connect_clicked(move |_| {
            let (sel_opt, pw, conf_txt, conf_chk, km) = {
                let s = st.borrow();
                (
                    s.disk_selected_dev.clone(),
                    s.disk_pw_entry.text().to_string(),
                    s.disk_confirm_entry.text().trim().to_string(),
                    s.disk_confirm_chk.is_active(),
                    s.vault_key_mode,
                )
            };
            let Some(dev) = sel_opt else {
                st.borrow().shell.show_toast("Önce korumasız bir bölüm seçin.", "warn");
                return;
            };
            if !conf_chk || conf_txt != dev {
                st.borrow().shell.show_toast(
                    "Çift onay gerekli: kutuyu işaretleyin ve tam bölüm yolunu yazın.",
                    "danger",
                );
                return;
            }
            let dk = ensure_device_key().ok();
            match encrypt_physical_partition(&dev, &pw, km, dk.as_ref(), "BoruDisk") {
                Ok(msg) => {
                    st.borrow().shell.show_toast(&msg, "ok");
                    st.borrow().disk_status_lbl.set_label(&msg);
                    refresh_disks(&st);
                }
                Err(err) => {
                    st.borrow().shell.show_toast(&err, "danger");
                    st.borrow().disk_status_lbl.set_label(&err);
                }
            }
        });
    }

    // Settings handlers
    {
        let st = state.clone();
        settings_drop_switch.connect_state_set(move |_, active| {
            let mut s = st.borrow_mut();
            s.config.borudrop_enabled = active;
            let _ = save_config(&s.config);
            s.sync_borudrop_button();
            glib::Propagation::Proceed
        });
        let st = state.clone();
        settings_smart_switch.connect_state_set(move |_, active| {
            let mut s = st.borrow_mut();
            s.config.smart_subdir = active;
            let _ = save_config(&s.config);
            glib::Propagation::Proceed
        });
        let st = state.clone();
        btn_export_key.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Cihaz Anahtarını Yedekle").initial_name("boru-cihaz.borukey").build();
            let st_cb = st.clone();
            dlg.save(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(dst) = f.path() {
                        match export_device_key(&device_key_path(), &dst) {
                            Ok(()) => st_cb.borrow().shell.show_toast("Anahtar dışa aktarıldı (.borukey).", "ok"),
                            Err(e) => st_cb.borrow().shell.show_toast(&e, "danger"),
                        }
                    }
                }
            });
        });
        let st = state.clone();
        btn_import_key.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title(".borukey İçe Aktar").build();
            let st_cb = st.clone();
            dlg.open(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(src) = f.path() {
                        match import_device_key(&src, &device_key_path()) {
                            Ok(fp) => {
                                let short = &fp[..8];
                                let s = st_cb.borrow();
                                s.fp_badge.set_label(&format!("BörüOS Anahtar: {short}"));
                                s.settings_fp_lbl.set_label(&format!(
                                    "Aktif Anahtar Parmak İzi: {short} • Konum: {}",
                                    device_key_path().display()
                                ));
                                s.shell.show_toast("Cihaz anahtarı içe aktarıldı.", "ok");
                            }
                            Err(e) => st_cb.borrow().shell.show_toast(&e, "danger"),
                        }
                    }
                }
            });
        });
    }

    // Drag & Drop routing onto window
    {
        let drop = DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let st = state.clone();
        drop.connect_drop(move |_, val, _, _| {
            if let Ok(list) = val.get::<gdk::FileList>() {
                let paths: Vec<PathBuf> = list.files().into_iter().filter_map(|f| f.path()).collect();
                if paths.len() == 1 {
                    route_opened_path(&st, paths[0].clone());
                    return true;
                }
                if !paths.is_empty() {
                    {
                        let mut s = st.borrow_mut();
                        for p in paths {
                            if !s.new_sources.contains(&p) {
                                s.new_sources.push(p);
                            }
                        }
                    }
                    rebuild_new_sources(&st);
                    switch_nav(&st, "create");
                    return true;
                }
            }
            false
        });
        sheet.add_controller(drop);
    }

    if let Some(p) = initial_path {
        route_opened_path(&state, p);
    }

    shell.present();
}

fn switch_nav(state: &Rc<RefCell<UiState>>, target: &str) {
    let mut s = state.borrow_mut();
    s.active_nav = target.to_string();
    s.stack.set_visible_child_name(target);
    for (id, b) in &s.nav_buttons {
        if id == target {
            b.add_css_class("boru-nav-item-active");
        } else {
            b.remove_css_class("boru-nav-item-active");
        }
    }
}

fn route_opened_path(state: &Rc<RefCell<UiState>>, path: PathBuf) {
    match ArchiveFormat::detect(&path) {
        ArchiveFormat::BoruEnc => {
            set_enc_source(state, &path);
            switch_nav(state, "encrypt");
        }
        ArchiveFormat::BoruVault => {
            let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("Kasa").to_string();
            {
                let mut s = state.borrow_mut();
                s.config.record_vault(&name, &path);
                let _ = save_config(&s.config);
            }
            rebuild_vaults(state);
            switch_nav(state, "disk");
        }
        ArchiveFormat::Unknown if path.is_file() => {
            load_archive_async(state, path);
            switch_nav(state, "browser");
        }
        _ => {
            load_archive_async(state, path);
            switch_nav(state, "browser");
        }
    }
}

fn set_enc_source(state: &Rc<RefCell<UiState>>, path: &Path) {
    let s = state.borrow();
    s.enc_src_entry.set_text(&path.to_string_lossy());
    if ArchiveFormat::detect(path) == ArchiveFormat::BoruEnc {
        match inspect_boruenc_header(path) {
            Ok(info) => {
                s.enc_info_lbl.set_label(&format!(
                    "v{} • {} • Anahtar ID: {} • Argon2id {} MiB / t={}",
                    info.version,
                    info.key_mode.label(),
                    &info.key_fingerprint_hex[..8],
                    info.m_cost_kib / 1024,
                    info.t_cost
                ));
            }
            Err(e) => s.enc_info_lbl.set_label(&e),
        }
    } else {
        s.enc_info_lbl.set_label("");
        if s.enc_mode == "encrypt" {
            s.enc_out_entry.set_text(&format!("{}.boruenc", path.display()));
        }
    }
}

fn load_archive_async(state: &Rc<RefCell<UiState>>, path: PathBuf) {
    let pw = state.borrow().archive_password.clone();
    {
        let mut s = state.borrow_mut();
        s.config.record_recent(&path);
        let _ = save_config(&s.config);
    }
    rebuild_recent(state);

    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<BgEvent>();
    {
        let mut s = state.borrow_mut();
        s.cancel_flag = cancel;
        s.busy = true;
        s.prog_rev.set_reveal_child(true);
        s.prog_bar.set_fraction(0.2);
        s.prog_lbl.set_label(&format!("İnceleniyor: {}...", path.display()));
        s.sync_action_buttons();
    }

    thread::spawn(move || {
        let res = inspect_archive(&path, pw.as_deref());
        let _ = tx.send(BgEvent::Inspected(res));
    });
    attach_bg_poller(state.clone(), rx);
}

fn run_extract_bg(
    state: &Rc<RefCell<UiState>>,
    arc: PathBuf,
    dest: PathBuf,
    smart: bool,
    selected: Option<Vec<String>>,
    pw: Option<String>,
) {
    run_bg_job(state, "Çıkartılıyor...", move |cancel, tx| {
        let res = extract_archive(
            &arc,
            &dest,
            smart,
            selected.as_deref(),
            pw.as_deref(),
            &cancel,
            &|f, m| {
                let _ = tx.send(BgEvent::Progress(f, m.into()));
            },
        );
        match res {
            Ok(out_dir) => {
                let _ = tx.send(BgEvent::Done(
                    Ok(format!("Çıkartıldı: {}", out_dir.display())),
                    Some(out_dir),
                ));
            }
            Err(err) => {
                let _ = tx.send(BgEvent::Done(Err(err), None));
            }
        }
    });
}

fn run_bg_job<F>(state: &Rc<RefCell<UiState>>, start_label: &str, task: F)
where
    F: FnOnce(Arc<AtomicBool>, mpsc::Sender<BgEvent>) + Send + 'static,
{
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<BgEvent>();
    {
        let mut s = state.borrow_mut();
        if s.busy {
            s.shell.show_toast("Başka bir işlem sürüyor, lütfen bekleyin.", "warn");
            return;
        }
        s.cancel_flag = cancel.clone();
        s.busy = true;
        s.prog_rev.set_reveal_child(true);
        s.prog_bar.set_fraction(0.05);
        s.prog_lbl.set_label(start_label);
        s.sync_action_buttons();
    }
    thread::spawn(move || task(cancel, tx));
    attach_bg_poller(state.clone(), rx);
}

fn attach_bg_poller(state: Rc<RefCell<UiState>>, rx: mpsc::Receiver<BgEvent>) {
    glib::timeout_add_local(Duration::from_millis(60), move || {
        let mut finished = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                BgEvent::Progress(frac, msg) => {
                    let s = state.borrow();
                    s.prog_bar.set_fraction(frac.clamp(0.0, 1.0));
                    s.prog_lbl.set_label(&msg);
                }
                BgEvent::Inspected(res) => {
                    finished = true;
                    {
                        let mut s = state.borrow_mut();
                        s.busy = false;
                        s.prog_rev.set_reveal_child(false);
                        match res {
                            Ok(sum) => {
                                let tree = ArchiveTree::build(&sum.entries);
                                s.m_fmt.set_label(sum.format.label());
                                s.m_cnt.set_label(&sum.file_count.to_string());
                                s.m_cnt_sub.set_label(&format!("{} klasör", tree.dir_count()));
                                s.m_uncomp.set_label(
                                    &sum.uncompressed_size
                                        .map(format_bytes)
                                        .unwrap_or_else(|| "Bilinmiyor".into()),
                                );
                                s.m_arc.set_label(&format_bytes(sum.archive_size));
                                s.m_arc_sub.set_label(
                                    &sum.savings_percent
                                        .map(|p| format!("Tasarruf: {p:.1}%"))
                                        .unwrap_or_else(|| "Tasarruf: —".into()),
                                );
                                if let Some(ref w) = sum.zip_bomb_warning {
                                    s.warn_lbl.set_label(w);
                                    s.warn_rev.set_reveal_child(true);
                                } else {
                                    s.warn_rev.set_reveal_child(false);
                                }
                                s.pw_rev.set_reveal_child(sum.is_encrypted);
                                let title_sub = sum
                                    .path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("Arşiv");
                                s.shell.set_header_title("Arşiv Yöneticisi", title_sub);
                                s.current_folder.clear();
                                s.tree = Some(tree);
                                s.summary = Some(sum);
                                s.empty_rev.set_reveal_child(false);
                            }
                            Err(err) => {
                                s.summary = None;
                                s.tree = None;
                                s.store.remove_all();
                                s.empty_title.set_label("Arşiv Açılamadı");
                                s.empty_desc.set_label(&err);
                                s.empty_rev.set_reveal_child(true);
                                if err.to_ascii_lowercase().contains("parola") {
                                    s.pw_rev.set_reveal_child(true);
                                }
                                s.shell.show_toast(&err, "danger");
                            }
                        }
                        s.sync_action_buttons();
                    }
                    rebuild_tree_and_crumbs(&state);
                    render_browser_list(&state);
                }
                BgEvent::Done(res, open_dir) => {
                    finished = true;
                    let mut s = state.borrow_mut();
                    s.busy = false;
                    s.prog_rev.set_reveal_child(false);
                    match res {
                        Ok(msg) => {
                            s.shell.show_toast(&msg, "ok");
                            s.enc_status_lbl.set_label(&msg);
                            if let Some(dir) = open_dir {
                                let _ = spawn_detached("boru-files", &[dir.to_string_lossy().into_owned()], None);
                            }
                        }
                        Err(err) => {
                            s.shell.show_toast(&err, "danger");
                            s.enc_status_lbl.set_label(&err);
                        }
                    }
                    s.sync_action_buttons();
                }
                BgEvent::DoneOpen(res, arc_opt) => {
                    finished = true;
                    let mut s = state.borrow_mut();
                    s.busy = false;
                    s.prog_rev.set_reveal_child(false);
                    match res {
                        Ok(msg) => {
                            s.shell.show_toast(&msg, "ok");
                            drop(s);
                            if let Some(arc) = arc_opt {
                                switch_nav(&state, "browser");
                                load_archive_async(&state, arc);
                            }
                        }
                        Err(err) => {
                            s.shell.show_toast(&err, "danger");
                            s.sync_action_buttons();
                        }
                    }
                }
            }
        }
        if finished {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

fn rebuild_tree_and_crumbs(state: &Rc<RefCell<UiState>>) {
    let (tree_box, crumb_box, cur_folder, tree_opt) = {
        let s = state.borrow();
        (
            s.tree_box.clone(),
            s.crumb_box.clone(),
            s.current_folder.clone(),
            s.tree.clone(),
        )
    };
    clear_box(&tree_box);
    clear_box(&crumb_box);

    // Breadcrumb
    let root_btn = make_btn("Kök", "boru-arc-breadcrumb");
    let st_r = state.clone();
    root_btn.connect_clicked(move |_| {
        st_r.borrow_mut().current_folder.clear();
        rebuild_tree_and_crumbs(&st_r);
        render_browser_list(&st_r);
    });
    crumb_box.append(&root_btn);

    if !cur_folder.is_empty() {
        let mut accum = String::new();
        for seg in cur_folder.split('/').filter(|s| !s.is_empty()) {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(seg);
            let target = accum.clone();
            let sep = Label::new(Some("/"));
            sep.add_css_class("boru-muted");
            crumb_box.append(&sep);
            let b = make_btn(seg, "boru-arc-breadcrumb");
            let st_c = state.clone();
            b.connect_clicked(move |_| {
                st_c.borrow_mut().current_folder = target.clone();
                rebuild_tree_and_crumbs(&st_c);
                render_browser_list(&st_c);
            });
            crumb_box.append(&b);
        }
    }

    let Some(tree) = tree_opt else {
        return;
    };

    for path in &tree.tree_order {
        let Some(node) = tree.nodes.get(path) else { continue };
        let b = Button::new();
        b.add_css_class("boru-arc-tree-row");
        if path == &cur_folder {
            b.add_css_class("boru-arc-tree-row-active");
        }
        b.set_focusable(false);
        b.set_margin_start((node.depth.min(8) * 12) as i32);
        let row = GtkBox::new(Orientation::Horizontal, 6);
        let nm = Label::new(Some(&node.name));
        nm.set_hexpand(true);
        nm.set_xalign(0.0);
        nm.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let sz = Label::new(Some(&format_bytes(node.total_uncompressed)));
        sz.add_css_class("boru-mono");
        sz.add_css_class("boru-caption");
        row.append(&nm);
        row.append(&sz);
        b.set_child(Some(&row));

        let target = path.clone();
        let st_t = state.clone();
        b.connect_clicked(move |_| {
            st_t.borrow_mut().current_folder = target.clone();
            rebuild_tree_and_crumbs(&st_t);
            render_browser_list(&st_t);
        });
        tree_box.append(&b);
    }
}

fn render_browser_list(state: &Rc<RefCell<UiState>>) {
    let mut rows: Vec<DisplayRow> = Vec::new();
    let (store, empty_rev, empty_title, empty_desc) = {
        let s = state.borrow();
        let query = s.search_entry.text().trim().to_string();
        let (Some(sum), Some(tree)) = (&s.summary, &s.tree) else {
            return;
        };

        if !query.is_empty() && s.search_global {
            let mut seen_dirs = HashSet::new();
            for e in &sum.entries {
                let matched = if s.search_tr {
                    turkish_contains(&e.name, &query)
                } else {
                    e.name.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                };
                if !matched {
                    continue;
                }
                if e.is_dir {
                    seen_dirs.insert(e.name.clone());
                }
                rows.push(DisplayRow {
                    is_folder: e.is_dir,
                    full_path: e.name.clone(),
                    display_name: e.name.clone(),
                    size: e.size,
                    packed: e.packed,
                    savings: e.savings_percent(),
                    modified: e.modified.clone(),
                    is_encrypted: e.is_encrypted,
                    is_symlink: e.is_symlink,
                    file_count: if e.is_dir {
                        tree.node(&e.name).map(|n| n.total_files).unwrap_or(0)
                    } else {
                        1
                    },
                });
            }
            let _ = seen_dirs;
        } else if let Some(node) = tree.node(&s.current_folder) {
            for sub in &node.subfolders {
                if let Some(sub_node) = tree.nodes.get(sub) {
                    let matched = if query.is_empty() {
                        true
                    } else if s.search_tr {
                        turkish_contains(&sub_node.name, &query)
                    } else {
                        sub_node.name.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                    };
                    if matched {
                        rows.push(DisplayRow {
                            is_folder: true,
                            full_path: sub_node.full_path.clone(),
                            display_name: sub_node.name.clone(),
                            size: sub_node.total_uncompressed,
                            packed: sub_node.total_packed,
                            savings: None,
                            modified: String::new(),
                            is_encrypted: false,
                            is_symlink: false,
                            file_count: sub_node.total_files,
                        });
                    }
                }
            }
            for &idx in &node.direct_file_indices {
                if let Some(e) = sum.entries.get(idx) {
                    let matched = if query.is_empty() {
                        true
                    } else if s.search_tr {
                        turkish_contains(e.display_basename(), &query)
                    } else {
                        e.display_basename().to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                    };
                    if matched {
                        rows.push(DisplayRow {
                            is_folder: false,
                            full_path: e.name.clone(),
                            display_name: e.display_basename().to_string(),
                            size: e.size,
                            packed: e.packed,
                            savings: e.savings_percent(),
                            modified: e.modified.clone(),
                            is_encrypted: e.is_encrypted,
                            is_symlink: e.is_symlink,
                            file_count: 1,
                        });
                    }
                }
            }
        }

        let col = s.sort_col;
        let asc = s.sort_asc;
        rows.sort_by(|a, b| {
            let folder_cmp = b.is_folder.cmp(&a.is_folder);
            if folder_cmp != std::cmp::Ordering::Equal {
                return folder_cmp;
            }
            let ord = match col {
                SortCol::Name => a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()),
                SortCol::Size => a.size.cmp(&b.size),
                SortCol::Packed => a.packed.cmp(&b.packed),
                SortCol::Ratio => a.savings.unwrap_or(-999.0).partial_cmp(&b.savings.unwrap_or(-999.0)).unwrap_or(std::cmp::Ordering::Equal),
                SortCol::Modified => a.modified.cmp(&b.modified),
            };
            if asc { ord } else { ord.reverse() }
        });

        (
            s.store.clone(),
            s.empty_rev.clone(),
            s.empty_title.clone(),
            s.empty_desc.clone(),
        )
    };

    store.remove_all();
    let boxed: Vec<glib::BoxedAnyObject> = rows.into_iter().map(glib::BoxedAnyObject::new).collect();
    if boxed.is_empty() {
        empty_title.set_label("Öğe Bulunamadı");
        empty_desc.set_label("Bu klasör boş veya arama filtresiyle eşleşen dosya yok.");
        empty_rev.set_reveal_child(true);
    } else {
        empty_rev.set_reveal_child(false);
        store.splice(0, 0, &boxed);
    }
}

fn rebuild_recent(state: &Rc<RefCell<UiState>>) {
    let (container, recents) = {
        let s = state.borrow();
        (s.recent_box.clone(), s.config.recent_archives.clone())
    };
    clear_box(&container);
    if recents.is_empty() {
        let empty = Label::new(Some("Henüz yok"));
        empty.add_css_class("boru-caption");
        empty.set_xalign(0.0);
        empty.set_margin_start(10);
        container.append(&empty);
        return;
    }
    for p_str in recents {
        let p = PathBuf::from(&p_str);
        let title = p.file_name().and_then(|n| n.to_str()).unwrap_or(&p_str);
        let b = Button::with_label(title);
        b.add_css_class("boru-nav-item");
        b.set_tooltip_text(Some(&p_str));
        b.set_focusable(false);
        if let Some(l) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
            l.set_xalign(0.0);
            l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        }
        let st = state.clone();
        b.connect_clicked(move |_| route_opened_path(&st, p.clone()));
        container.append(&b);
    }
}

fn rebuild_new_sources(state: &Rc<RefCell<UiState>>) {
    let (container, sources) = {
        let s = state.borrow();
        (s.new_src_box.clone(), s.new_sources.clone())
    };
    clear_box(&container);
    if sources.is_empty() {
        let lbl = Label::new(Some("Farklı klasörlerden dosya ve klasör ekleyebilirsiniz."));
        lbl.add_css_class("boru-muted");
        lbl.set_xalign(0.0);
        container.append(&lbl);
        return;
    }
    for (idx, p) in sources.into_iter().enumerate() {
        let row = GtkBox::new(Orientation::Horizontal, 8);
        let nm = Label::new(Some(&p.display().to_string()));
        nm.add_css_class("boru-mono");
        nm.add_css_class("boru-caption");
        nm.set_hexpand(true);
        nm.set_xalign(0.0);
        nm.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        let del = make_btn("×", "boru-btn-flat");
        let st = state.clone();
        del.connect_clicked(move |_| {
            let mut s = st.borrow_mut();
            if idx < s.new_sources.len() {
                s.new_sources.remove(idx);
            }
            drop(s);
            rebuild_new_sources(&st);
        });
        row.append(&nm);
        row.append(&del);
        container.append(&row);
    }
}

fn rebuild_vaults(state: &Rc<RefCell<UiState>>) {
    let (container, vaults) = {
        let s = state.borrow();
        (s.vault_list_box.clone(), s.config.saved_vaults.clone())
    };
    clear_box(&container);
    for v in vaults {
        let row = GtkBox::new(Orientation::Horizontal, 8);
        row.set_margin_top(4);
        let lbl = Label::new(Some(&format!("{}  ({})", v.name, v.path)));
        lbl.add_css_class("boru-mono");
        lbl.add_css_class("boru-caption");
        lbl.set_hexpand(true);
        lbl.set_xalign(0.0);
        lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        let mp = PathBuf::from(format!("/run/media/boru-vault-{}", sanitize_slug(&v.name)));
        let vp = PathBuf::from(&v.path);

        let b_open = make_btn("Kilidi Aç", "boru-btn-primary");
        let st_o = state.clone();
        let vp_o = vp.clone();
        let mp_o = mp.clone();
        b_open.connect_clicked(move |_| {
            let (pw, km) = {
                let s = st_o.borrow();
                (s.vault_pw_entry.text().to_string(), s.vault_key_mode)
            };
            let dk = ensure_device_key().ok();
            match unlock_and_mount_luks(&vp_o, &pw, km, dk.as_ref(), &mp_o) {
                Ok(dir) => {
                    st_o.borrow().shell.show_toast(&format!("Kasa açıldı: {}", dir.display()), "ok");
                    let _ = spawn_detached("boru-files", &[dir.to_string_lossy().into_owned()], None);
                }
                Err(e) => st_o.borrow().shell.show_toast(&e, "danger"),
            }
        });

        let b_lock = make_btn("Kilitle", "boru-btn");
        let st_l = state.clone();
        b_lock.connect_clicked(move |_| match unmount_and_lock_luks(&mp, &vp) {
            Ok(msg) => st_l.borrow().shell.show_toast(&msg, "ok"),
            Err(e) => st_l.borrow().shell.show_toast(&e, "danger"),
        });

        row.append(&lbl);
        row.append(&b_open);
        row.append(&b_lock);
        container.append(&row);
    }
}

fn refresh_disks(state: &Rc<RefCell<UiState>>) {
    let container = state.borrow().disk_list_box.clone();
    clear_box(&container);
    match list_block_devices() {
        Ok(devs) => {
            state.borrow_mut().cached_devices = devs.clone();
            for d in devs {
                if d.dev_type == "loop" {
                    continue;
                }
                let row = GtkBox::new(Orientation::Horizontal, 8);
                row.add_css_class("boru-card-tight");
                let info = Label::new(Some(&format!(
                    "{}  •  {}  •  {}  {}",
                    d.path,
                    format_bytes(d.size),
                    if d.fstype.is_empty() { &d.dev_type } else { &d.fstype },
                    d.model
                )));
                info.add_css_class("boru-mono");
                info.add_css_class("boru-caption");
                info.set_hexpand(true);
                info.set_xalign(0.0);
                row.append(&info);

                if d.is_system_protected {
                    let badge = Label::new(Some("SİSTEM DİSKİ — KORUMALI"));
                    badge.add_css_class("boru-arc-disk-protected");
                    row.append(&badge);
                } else if d.dev_type == "part" {
                    let b_sel = make_btn("Seç", "boru-btn");
                    let st_s = state.clone();
                    let p_sel = d.path.clone();
                    b_sel.connect_clicked(move |_| {
                        let mut s = st_s.borrow_mut();
                        s.disk_selected_dev = Some(p_sel.clone());
                        s.disk_target_lbl.set_label(&format!(
                            "Seçili hedef bölüm: {p_sel} (Çift onay için aşağıya aynı yolu yazın)"
                        ));
                    });
                    row.append(&b_sel);
                }
                container.append(&row);
            }
        }
        Err(e) => {
            let err_l = Label::new(Some(&e));
            err_l.add_css_class("boru-danger-text");
            container.append(&err_l);
        }
    }
}

fn sanitize_slug(s: &str) -> String {
    let out: String = s.chars().filter(|c| c.is_alphanumeric() || *c == '-').take(16).collect();
    if out.is_empty() { "kasa".into() } else { out }
}

fn make_btn(label: &str, cls: &str) -> Button {
    let b = Button::with_label(label);
    b.add_css_class(cls);
    b.set_focusable(false);
    b
}

fn make_seg_btn(label: &str, active: bool) -> Button {
    let b = Button::with_label(label);
    b.add_css_class("boru-seg-btn");
    if active {
        b.add_css_class("boru-seg-btn-active");
    }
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

fn section_lbl(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-section-label");
    l.set_xalign(0.0);
    l
}

fn caption_lbl(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-caption");
    l.set_xalign(0.0);
    l
}

fn make_metric_card(title: &str, value: &str, sub: &str) -> (GtkBox, Label, Label) {
    let card = GtkBox::new(Orientation::Vertical, 2);
    card.add_css_class("boru-card-tight");
    card.set_hexpand(true);
    let t = Label::new(Some(title));
    t.add_css_class("boru-caption");
    t.set_xalign(0.0);
    let v = Label::new(Some(value));
    v.add_css_class("boru-heading");
    v.add_css_class("boru-mono");
    v.set_xalign(0.0);
    let s = Label::new(Some(sub));
    s.add_css_class("boru-caption");
    s.set_xalign(0.0);
    s.set_visible(!sub.is_empty());
    card.append(&t);
    card.append(&v);
    card.append(&s);
    (card, v, s)
}

fn make_strength_meter() -> (GtkBox, GtkBox, Label) {
    let wrap = GtkBox::new(Orientation::Horizontal, 8);
    wrap.set_valign(Align::Center);
    let track = GtkBox::new(Orientation::Horizontal, 0);
    track.add_css_class("boru-arc-strength-track");
    track.set_hexpand(true);
    let fill = GtkBox::new(Orientation::Horizontal, 0);
    fill.add_css_class("boru-arc-strength-fill-weak");
    fill.set_size_request(0, 10);
    track.append(&fill);
    let lbl = Label::new(Some("Parola girilmedi"));
    lbl.add_css_class("boru-caption");
    lbl.add_css_class("boru-mono");
    lbl.set_width_chars(14);
    wrap.append(&track);
    wrap.append(&lbl);
    (wrap, fill, lbl)
}

fn update_strength_meter(fill: &GtkBox, lbl: &Label, score: u8, text: &str) {
    for cls in [
        "boru-arc-strength-fill-weak",
        "boru-arc-strength-fill-mid",
        "boru-arc-strength-fill-strong",
    ] {
        fill.remove_css_class(cls);
    }
    let cls = if score < 40 {
        "boru-arc-strength-fill-weak"
    } else if score < 70 {
        "boru-arc-strength-fill-mid"
    } else {
        "boru-arc-strength-fill-strong"
    };
    fill.add_css_class(cls);
    fill.set_size_request(((score as i32) * 2).max(4), 10);
    lbl.set_label(&format!("{text} ({score}%)"));
}

fn clear_box(b: &GtkBox) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}
