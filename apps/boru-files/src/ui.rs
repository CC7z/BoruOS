//! Native Rust + GTK4 BörüFiles v2.0 UI (Oxygen Labs translucent shell + 20px floating sheet + connected active tab).

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::helpers::{copy_text_to_clipboard, format_bytes, send_to_borudrop, spawn_detached};
use boru_ui_rs::BoruWindowShell;
use chrono::{DateTime, Local, TimeZone};
use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Application, Box as GtkBox, Button, ContentFit, DragSource, DropDown,
    DropTarget, Entry, EventControllerKey, FlowBox, FlowBoxChild, GestureClick, Image, Label,
    ListBox, ListBoxRow, Orientation, Overflow, Picture, PolicyType, Popover, Revealer,
    RevealerTransitionType, Scale, ScrolledWindow, SelectionMode, Stack, StringList,
};

use crate::fs_ops::{
    copy_or_move_paths, detect_preview_kind, home_dir, list_directory_entries, move_to_trash,
    open_file_smart, parse_uri_list, trash_files_dir, DirWatcher, FileEntry, PreviewKind,
    SortField, SortOrder,
};
use crate::preview::render_quick_preview;
use crate::thumbnails::ThumbLoader;
use crate::win_bridge::{fetch_boru_win_sidebar, mount_dual_boot, WinSidebarData};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewMode {
    List,
    Grid,
}

struct TabState {
    current_dir: PathBuf,
    history: Vec<PathBuf>,
    history_idx: usize,
    entries: Vec<FileEntry>,
    filtered: Vec<FileEntry>,
    selected_paths: Vec<PathBuf>,
}

impl TabState {
    fn new(path: PathBuf) -> Self {
        let resolved = if path.is_dir() {
            fs::canonicalize(&path).unwrap_or(path)
        } else {
            home_dir()
        };
        Self {
            history: vec![resolved.clone()],
            history_idx: 0,
            current_dir: resolved,
            entries: Vec::new(),
            filtered: Vec::new(),
            selected_paths: Vec::new(),
        }
    }
}

struct AppData {
    tabs: Vec<TabState>,
    active_idx: usize,
    view_mode: ViewMode,
    sort_field: SortField,
    sort_order: SortOrder,
    grid_size: i32,
    show_hidden: bool,
    search_query: String,
    clipboard_paths: Vec<PathBuf>,
    clipboard_cut: bool,
    preview_open: bool,
    path_edit_mode: bool,
    win_data: WinSidebarData,
    watcher: DirWatcher,
    thumbs: ThumbLoader,
    suppress_selection_cb: bool,
}

#[derive(Clone)]
struct FilesController {
    app: Application,
    shell: BoruWindowShell,
    data: Rc<RefCell<AppData>>,

    sidebar_box: GtkBox,
    tab_strip: GtkBox,
    breadcrumb_box: GtkBox,
    path_stack: Stack,
    path_entry: Entry,
    search_entry: Entry,
    btn_back: Button,
    btn_fwd: Button,
    btn_hidden: Button,
    btn_list_mode: Button,
    btn_grid_mode: Button,
    btn_sort_dir: Button,
    sort_dd: DropDown,
    size_scale: Scale,

    content_stack: Stack,
    list_box: ListBox,
    flow_box: FlowBox,
    col_hdr_name: Button,
    col_hdr_kind: Button,
    col_hdr_size: Button,
    col_hdr_mtime: Button,

    action_revealer: Revealer,
    action_count_lbl: Label,
    action_rename_btn: Button,
    preview_panel: GtkBox,
    status_lbl: Label,
    sel_lbl: Label,
}

pub fn build_and_present(app: &Application, start_dirs: Vec<PathBuf>) {
    let shell = BoruWindowShell::new(
        app,
        "Dizin",
        "Börü OS",
        1280,
        800,
        true,
    );

    let initial_dirs = if start_dirs.is_empty() {
        vec![home_dir()]
    } else {
        start_dirs
    };
    let tabs: Vec<TabState> = initial_dirs.into_iter().map(TabState::new).collect();
    let initial_dir = tabs[0].current_dir.clone();

    let mut watcher = DirWatcher::new();
    watcher.watch(&initial_dir);

    let data = Rc::new(RefCell::new(AppData {
        tabs,
        active_idx: 0,
        view_mode: ViewMode::List,
        sort_field: SortField::Name,
        sort_order: SortOrder::Asc,
        grid_size: 112,
        show_hidden: false,
        search_query: String::new(),
        clipboard_paths: Vec::new(),
        clipboard_cut: false,
        preview_open: false,
        path_edit_mode: false,
        win_data: fetch_boru_win_sidebar(),
        watcher,
        thumbs: ThumbLoader::new(),
        suppress_selection_cb: false,
    }));

    // Root horizontal layout: translucent sidebar | floating 20px rounded sheet
    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    let side_scroll = ScrolledWindow::new();
    side_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    side_scroll.set_size_request(176, -1);
    side_scroll.set_hexpand(false);
    side_scroll.add_css_class("boru-sidebar");
    let sidebar_box = GtkBox::new(Orientation::Vertical, 4);
    side_scroll.set_child(Some(&sidebar_box));
    root.append(&side_scroll);

    // Floating 20px rounded content sheet
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.add_css_class("dizin");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);
    sheet.set_overflow(Overflow::Hidden);

    // Tabs share the navigation row. The editable path lives in the header.
    let tab_scroll = ScrolledWindow::new();
    tab_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
    tab_scroll.set_hexpand(true);
    let tab_strip = GtkBox::new(Orientation::Horizontal, 4);
    tab_scroll.set_child(Some(&tab_strip));
    let btn_new_tab = Button::from_icon_name("tab-new-symbolic");
    btn_new_tab.add_css_class("boru-btn-flat");
    btn_new_tab.set_tooltip_text(Some("Yeni Sekme (Ctrl+T)"));

    // Flat matte capsule segmented view selector
    let seg_box = GtkBox::new(Orientation::Horizontal, 2);
    seg_box.add_css_class("boru-segmented");
    let btn_list_mode = Button::from_icon_name("view-list-symbolic");
    btn_list_mode.add_css_class("boru-seg-btn");
    btn_list_mode.add_css_class("boru-seg-btn-active");
    let btn_grid_mode = Button::from_icon_name("view-grid-symbolic");
    btn_grid_mode.add_css_class("boru-seg-btn");
    seg_box.append(&btn_list_mode);
    seg_box.append(&btn_grid_mode);

    let btn_hidden = Button::with_label("Gizli");
    btn_hidden.add_css_class("boru-btn-flat");
    btn_hidden.set_tooltip_text(Some("Gizli Dosyalar (Ctrl+H)"));
    let btn_preview = Button::with_label("Önizle");
    btn_preview.add_css_class("boru-btn");
    btn_preview.set_tooltip_text(Some("Hızlı Önizleme (Space)"));

    let subbar = GtkBox::new(Orientation::Horizontal, 4);
    subbar.add_css_class("boru-files-subbar");

    let btn_back = Button::from_icon_name("go-previous-symbolic");
    btn_back.add_css_class("boru-btn-flat");
    btn_back.set_tooltip_text(Some("Geri (Alt+Sol)"));
    let btn_fwd = Button::from_icon_name("go-next-symbolic");
    btn_fwd.add_css_class("boru-btn-flat");
    btn_fwd.set_tooltip_text(Some("İleri (Alt+Sağ)"));
    let btn_up = Button::from_icon_name("go-up-symbolic");
    btn_up.add_css_class("boru-btn-flat");
    btn_up.set_tooltip_text(Some("Üst Klasör (Alt+Yukarı)"));
    let btn_refresh = Button::from_icon_name("view-refresh-symbolic");
    btn_refresh.add_css_class("boru-btn-flat");
    btn_refresh.set_tooltip_text(Some("Yenile (F5)"));
    subbar.append(&btn_back);
    subbar.append(&btn_fwd);
    subbar.append(&btn_up);
    subbar.append(&btn_refresh);

    let path_stack = Stack::new();
    path_stack.set_hexpand(true);
    let bc_wrap = GtkBox::new(Orientation::Horizontal, 2);
    bc_wrap.add_css_class("boru-files-breadcrumb");
    let bc_scroll = ScrolledWindow::new();
    bc_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
    bc_scroll.set_hexpand(true);
    let breadcrumb_box = GtkBox::new(Orientation::Horizontal, 2);
    bc_scroll.set_child(Some(&breadcrumb_box));
    let btn_edit_path = Button::from_icon_name("document-edit-symbolic");
    btn_edit_path.add_css_class("boru-btn-flat");
    btn_edit_path.set_tooltip_text(Some("Yolu Düzenle (Ctrl+L)"));
    bc_wrap.append(&bc_scroll);
    bc_wrap.append(&btn_edit_path);
    path_stack.add_named(&bc_wrap, Some("crumbs"));

    let path_entry = Entry::new();
    path_entry.set_hexpand(true);
    path_entry.set_placeholder_text(Some("Klasör yolu girin..."));
    path_stack.add_named(&path_entry, Some("entry"));
    shell.header_content.append(&path_stack);
    subbar.append(&tab_scroll);
    subbar.append(&btn_new_tab);

    let search_entry = Entry::new();
    search_entry.set_placeholder_text(Some("Klasörde ara..."));
    search_entry.set_width_chars(16);
    subbar.append(&search_entry);

    let sort_model = StringList::new(&["İsim", "Tür", "Boyut", "Tarih"]);
    let sort_dd = DropDown::new(Some(sort_model), None::<gtk4::Expression>);
    sort_dd.set_tooltip_text(Some("Sıralama ölçütü"));
    subbar.append(&sort_dd);

    let btn_sort_dir = Button::with_label("↑");
    btn_sort_dir.add_css_class("boru-btn-flat");
    btn_sort_dir.set_tooltip_text(Some("Artan / Azalan"));
    subbar.append(&btn_sort_dir);

    // 12px knobless full-capsule bar slider (Grid thumbnail size)
    let adj = Adjustment::new(112.0, 72.0, 180.0, 4.0, 16.0, 0.0);
    let size_scale = Scale::new(Orientation::Horizontal, Some(&adj));
    size_scale.set_draw_value(false);
    size_scale.set_size_request(96, -1);
    size_scale.set_valign(Align::Center);
    size_scale.set_tooltip_text(Some("Izgara boyutu"));
    size_scale.set_visible(false);


    let btn_drop = Button::with_label("BörüDrop");
    btn_drop.add_css_class("boru-btn-primary");
    btn_drop.set_tooltip_text(Some("Seçimi BörüDrop'a Gönder (Ctrl+D)"));
    let btn_term = Button::with_label("Terminal");
    btn_term.add_css_class("boru-btn");
    btn_term.set_tooltip_text(Some("Burada Terminal Aç"));
    btn_list_mode.set_tooltip_text(Some("Liste"));
    btn_grid_mode.set_tooltip_text(Some("Izgara"));
    subbar.append(&seg_box);
    let extra = GtkBox::new(Orientation::Vertical, 4);
    for button in [&btn_hidden, &btn_preview, &btn_term, &btn_drop] {
        extra.append(button);
    }
    extra.append(&size_scale);
    let popover = Popover::new();
    popover.set_child(Some(&extra));
    let menu = gtk4::MenuButton::new();
    menu.set_icon_name("view-more-symbolic");
    menu.set_tooltip_text(Some("Diğer işlemler"));
    menu.set_popover(Some(&popover));
    subbar.append(&menu);
    sheet.append(&subbar);

    // Main content row: Stack (List / Grid) | Space Quick Preview Drawer
    let body_row = GtkBox::new(Orientation::Horizontal, 0);
    body_row.set_hexpand(true);
    body_row.set_vexpand(true);

    let content_stack = Stack::new();
    content_stack.set_hexpand(true);
    content_stack.set_vexpand(true);

    // List view with sortable column headers
    let list_page = GtkBox::new(Orientation::Vertical, 0);
    let col_hdr = GtkBox::new(Orientation::Horizontal, 10);
    col_hdr.add_css_class("boru-files-col-header");
    let col_hdr_name = make_col_button("İsim ↑", true, 0);
    let col_hdr_kind = make_col_button("Tür", false, 78);
    let col_hdr_size = make_col_button("Boyut", false, 92);
    let col_hdr_mtime = make_col_button("Değiştirilme", false, 138);
    col_hdr.append(&col_hdr_name);
    col_hdr.append(&col_hdr_kind);
    col_hdr.append(&col_hdr_size);
    col_hdr.append(&col_hdr_mtime);
    list_page.append(&col_hdr);

    let list_scroll = ScrolledWindow::new();
    list_scroll.set_hexpand(true);
    list_scroll.set_vexpand(true);
    let list_box = ListBox::new();
    list_box.set_selection_mode(SelectionMode::Multiple);
    list_box.set_activate_on_single_click(false);
    list_box.set_margin_start(18);
    list_box.set_margin_end(18);
    list_box.set_margin_bottom(14);
    list_scroll.set_child(Some(&list_box));
    list_page.append(&list_scroll);
    content_stack.add_named(&list_page, Some("list"));

    // Grid view
    let grid_scroll = ScrolledWindow::new();
    grid_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    grid_scroll.set_hexpand(true);
    grid_scroll.set_vexpand(true);
    let flow_box = FlowBox::new();
    flow_box.set_selection_mode(SelectionMode::Multiple);
    flow_box.set_homogeneous(true);
    flow_box.set_activate_on_single_click(false);
    flow_box.set_column_spacing(12);
    flow_box.set_row_spacing(12);
    flow_box.set_min_children_per_line(2);
    flow_box.set_max_children_per_line(12);
    flow_box.set_margin_start(18);
    flow_box.set_margin_end(18);
    flow_box.set_margin_top(4);
    flow_box.set_margin_bottom(14);
    flow_box.set_valign(Align::Start);
    grid_scroll.set_child(Some(&flow_box));
    content_stack.add_named(&grid_scroll, Some("grid"));

    body_row.append(&content_stack);

    // Space Quick Preview Drawer
    let preview_panel = GtkBox::new(Orientation::Vertical, 10);
    preview_panel.add_css_class("boru-files-preview");
    preview_panel.set_size_request(340, -1);
    preview_panel.set_visible(false);
    body_row.append(&preview_panel);

    sheet.append(&body_row);

    // Contextual floating bottom selection bar (no permanent 3rd toolbar clutter)
    let action_revealer = Revealer::new();
    action_revealer.set_transition_type(RevealerTransitionType::SlideUp);
    action_revealer.set_transition_duration(180);
    action_revealer.set_reveal_child(false);

    let act_bar = GtkBox::new(Orientation::Horizontal, 8);
    act_bar.add_css_class("boru-files-actionbar");
    act_bar.set_halign(Align::Center);
    let action_count_lbl = Label::new(Some(""));
    action_count_lbl.add_css_class("boru-mono");
    action_count_lbl.add_css_class("boru-caption");
    act_bar.append(&action_count_lbl);

    let act_open = Button::with_label("Aç");
    let act_drop = Button::with_label("BörüDrop");
    act_drop.add_css_class("boru-btn-primary");
    let act_copy = Button::with_label("Kopyala");
    let act_cut = Button::with_label("Kes");
    let action_rename_btn = Button::with_label("Adlandır");
    let act_trash = Button::with_label("Çöpe At");
    act_trash.add_css_class("boru-btn-danger");
    let act_clear = Button::with_label("Temizle");
    act_clear.add_css_class("boru-btn-flat");

    for b in [
        &act_open,
        &act_drop,
        &act_copy,
        &act_cut,
        &action_rename_btn,
        &act_trash,
        &act_clear,
    ] {
        act_bar.append(b);
    }
    action_revealer.set_child(Some(&act_bar));
    sheet.append(&action_revealer);

    root.append(&sheet);
    shell.set_body(&root);

    // Statusbar
    let sb = GtkBox::new(Orientation::Horizontal, 12);
    let status_lbl = Label::new(Some("Hazır"));
    status_lbl.set_xalign(0.0);
    status_lbl.set_hexpand(true);
    status_lbl.add_css_class("boru-mono");
    let sel_lbl = Label::new(Some(""));
    sel_lbl.add_css_class("boru-mono");
    sb.append(&status_lbl);
    sb.append(&sel_lbl);
    shell.set_statusbar(Some(&sb));

    let ctrl = FilesController {
        app: app.clone(),
        shell: shell.clone(),
        data,
        sidebar_box,
        tab_strip,
        breadcrumb_box,
        path_stack,
        path_entry,
        search_entry,
        btn_back,
        btn_fwd,
        btn_hidden,
        btn_list_mode,
        btn_grid_mode,
        btn_sort_dir,
        sort_dd,
        size_scale,
        content_stack,
        list_box,
        flow_box,
        col_hdr_name,
        col_hdr_kind,
        col_hdr_size,
        col_hdr_mtime,
        action_revealer,
        action_count_lbl,
        action_rename_btn,
        preview_panel,
        status_lbl,
        sel_lbl,
    };

    // Wire viewport drop target & empty-space context menu
    ctrl.attach_viewport_interactions(&list_scroll);
    ctrl.attach_viewport_interactions(&grid_scroll);

    // Wire toolbar buttons
    {
        let c = ctrl.clone();
        btn_new_tab.connect_clicked(move |_| c.add_tab(c.current_dir()));
    }
    {
        let c = ctrl.clone();
        ctrl.btn_back.connect_clicked(move |_| c.go_back());
    }
    {
        let c = ctrl.clone();
        ctrl.btn_fwd.connect_clicked(move |_| c.go_forward());
    }
    {
        let c = ctrl.clone();
        btn_up.connect_clicked(move |_| c.go_up());
    }
    {
        let c = ctrl.clone();
        btn_refresh.connect_clicked(move |_| c.reload_current());
    }
    {
        let c = ctrl.clone();
        btn_edit_path.connect_clicked(move |_| c.toggle_path_edit(Some(true)));
    }
    {
        let c = ctrl.clone();
        ctrl.path_entry.connect_activate(move |e| c.on_path_activate(&e.text()));
    }
    {
        let c = ctrl.clone();
        ctrl.search_entry.connect_changed(move |e| {
            c.data.borrow_mut().search_query = e.text().to_string();
            c.render_entries();
        });
    }
    {
        let c = ctrl.clone();
        ctrl.btn_hidden.connect_clicked(move |_| c.toggle_hidden());
    }
    {
        let c = ctrl.clone();
        btn_preview.connect_clicked(move |_| c.toggle_preview(None));
    }
    {
        let c = ctrl.clone();
        btn_drop.connect_clicked(move |_| c.send_selection_to_drop());
    }
    {
        let c = ctrl.clone();
        btn_term.connect_clicked(move |_| c.open_in_terminal());
    }
    {
        let c = ctrl.clone();
        ctrl.btn_list_mode
            .connect_clicked(move |_| c.set_view_mode(ViewMode::List));
    }
    {
        let c = ctrl.clone();
        ctrl.btn_grid_mode
            .connect_clicked(move |_| c.set_view_mode(ViewMode::Grid));
    }
    {
        let c = ctrl.clone();
        ctrl.sort_dd.connect_selected_notify(move |dd| {
            let field = match dd.selected() {
                1 => SortField::Kind,
                2 => SortField::Size,
                3 => SortField::Modified,
                _ => SortField::Name,
            };
            c.set_sort_field(field, false);
        });
    }
    {
        let c = ctrl.clone();
        ctrl.btn_sort_dir
            .connect_clicked(move |_| c.toggle_sort_order());
    }
    {
        let c = ctrl.clone();
        ctrl.size_scale.connect_value_changed(move |s| {
            let val = s.value().round() as i32;
            c.data.borrow_mut().grid_size = val;
            if c.data.borrow().view_mode == ViewMode::Grid {
                c.render_entries();
            }
        });
    }

    // Column headers
    for (btn, fld) in [
        (&ctrl.col_hdr_name, SortField::Name),
        (&ctrl.col_hdr_kind, SortField::Kind),
        (&ctrl.col_hdr_size, SortField::Size),
        (&ctrl.col_hdr_mtime, SortField::Modified),
    ] {
        let c = ctrl.clone();
        btn.connect_clicked(move |_| c.set_sort_field(fld, true));
    }

    // Contextual bottom action bar buttons
    {
        let c = ctrl.clone();
        act_open.connect_clicked(move |_| c.open_selection());
    }
    {
        let c = ctrl.clone();
        act_drop.connect_clicked(move |_| c.send_selection_to_drop());
    }
    {
        let c = ctrl.clone();
        act_copy.connect_clicked(move |_| c.copy_selection(false));
    }
    {
        let c = ctrl.clone();
        act_cut.connect_clicked(move |_| c.copy_selection(true));
    }
    {
        let c = ctrl.clone();
        ctrl.action_rename_btn
            .connect_clicked(move |_| c.prompt_rename());
    }
    {
        let c = ctrl.clone();
        act_trash.connect_clicked(move |_| c.trash_selection());
    }
    {
        let c = ctrl.clone();
        act_clear.connect_clicked(move |_| c.clear_selection());
    }

    // Selection & activation handlers
    {
        let c = ctrl.clone();
        ctrl.list_box
            .connect_selected_rows_changed(move |_| c.on_list_selection_changed());
    }
    {
        let c = ctrl.clone();
        ctrl.list_box.connect_row_activated(move |_, row| {
            let idx = row.index();
            if idx >= 0 {
                c.activate_index(idx as usize);
            }
        });
    }
    {
        let c = ctrl.clone();
        ctrl.flow_box
            .connect_selected_children_changed(move |_| c.on_grid_selection_changed());
    }
    {
        let c = ctrl.clone();
        ctrl.flow_box.connect_child_activated(move |_, child| {
            let idx = child.index();
            if idx >= 0 {
                c.activate_index(idx as usize);
            }
        });
    }

    // Keyboard shortcuts
    ctrl.bind_shortcuts();

    // Live filesystem watcher timer
    {
        let c = ctrl.clone();
        glib::timeout_add_local(Duration::from_millis(380), move || {
            let mut changed = false;
            while c.data.borrow().watcher.rx.try_recv().is_ok() {
                changed = true;
            }
            if changed {
                c.reload_current();
            }
            glib::ControlFlow::Continue
        });
    }

    ctrl.rebuild_sidebar();
    ctrl.load_directory(initial_dir, false);
    shell.present();
}

fn make_col_button(label: &str, expand: bool, min_width: i32) -> Button {
    let b = Button::with_label(label);
    b.add_css_class("boru-btn-flat");
    if expand {
        b.set_hexpand(true);
    }
    if min_width > 0 {
        b.set_size_request(min_width, -1);
    }
    if let Some(child) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
        child.set_xalign(if expand { 0.0 } else { 1.0 });
        child.add_css_class("boru-section-label");
    }
    b
}

impl FilesController {
    fn current_dir(&self) -> PathBuf {
        let d = self.data.borrow();
        d.tabs[d.active_idx].current_dir.clone()
    }

    fn bind_shortcuts(&self) {
        let ctrl = EventControllerKey::new();
        let c = self.clone();
        ctrl.connect_key_pressed(move |_, keyval, _, state| {
            let is_ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            let is_alt = state.contains(gdk::ModifierType::ALT_MASK);
            let is_shift = state.contains(gdk::ModifierType::SHIFT_MASK);

            if is_ctrl && is_shift && matches!(keyval, gdk::Key::N | gdk::Key::n) {
                c.prompt_new_folder();
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::t | gdk::Key::T) {
                c.add_tab(c.current_dir());
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::w | gdk::Key::W) {
                c.close_current_tab();
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::l | gdk::Key::L) {
                c.toggle_path_edit(Some(true));
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::f | gdk::Key::F) {
                c.search_entry.grab_focus();
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::h | gdk::Key::H) {
                c.toggle_hidden();
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::d | gdk::Key::D) {
                c.send_selection_to_drop();
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::c | gdk::Key::C) {
                c.copy_selection(false);
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::x | gdk::Key::X) {
                c.copy_selection(true);
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::v | gdk::Key::V) {
                c.paste_clipboard();
                return glib::Propagation::Stop;
            }
            if is_ctrl && matches!(keyval, gdk::Key::a | gdk::Key::A) && !c.entry_focused() {
                c.select_all();
                return glib::Propagation::Stop;
            }
            if is_ctrl && keyval == gdk::Key::_1 {
                c.set_view_mode(ViewMode::List);
                return glib::Propagation::Stop;
            }
            if is_ctrl && keyval == gdk::Key::_2 {
                c.set_view_mode(ViewMode::Grid);
                return glib::Propagation::Stop;
            }
            if is_alt && keyval == gdk::Key::Left {
                c.go_back();
                return glib::Propagation::Stop;
            }
            if is_alt && keyval == gdk::Key::Right {
                c.go_forward();
                return glib::Propagation::Stop;
            }
            if is_alt && keyval == gdk::Key::Up {
                c.go_up();
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::F5 {
                c.reload_current();
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::F2 {
                c.prompt_rename();
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::Delete && !c.entry_focused() {
                c.trash_selection();
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::Escape {
                if c.data.borrow().preview_open {
                    c.toggle_preview(Some(false));
                    return glib::Propagation::Stop;
                }
                if c.data.borrow().path_edit_mode {
                    c.toggle_path_edit(Some(false));
                    return glib::Propagation::Stop;
                }
                c.clear_selection();
                return glib::Propagation::Stop;
            }
            if keyval == gdk::Key::space && !c.entry_focused() {
                c.toggle_preview(None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.shell.window.add_controller(ctrl);
    }

    fn entry_focused(&self) -> bool {
        if let Some(focus) = gtk4::prelude::GtkWindowExt::focus(&self.shell.window) {
            focus.is::<Entry>() || focus.is::<gtk4::Text>() || focus.is::<gtk4::TextView>()
        } else {
            false
        }
    }

    fn add_tab(&self, path: PathBuf) {
        {
            let mut d = self.data.borrow_mut();
            d.tabs.push(TabState::new(path.clone()));
            d.active_idx = d.tabs.len() - 1;
        }
        self.load_directory(path, false);
    }

    fn close_current_tab(&self) {
        let active = self.data.borrow().active_idx;
        self.close_tab_at(active);
    }

    fn close_tab_at(&self, idx: usize) {
        let target = {
            let mut d = self.data.borrow_mut();
            if d.tabs.len() <= 1 {
                drop(d);
                self.shell.close();
                return;
            }
            if idx < d.tabs.len() {
                d.tabs.remove(idx);
            }
            if d.active_idx >= d.tabs.len() {
                d.active_idx = d.tabs.len() - 1;
            }
            d.tabs[d.active_idx].current_dir.clone()
        };
        self.load_directory(target, false);
    }

    fn switch_tab(&self, idx: usize) {
        let target = {
            let mut d = self.data.borrow_mut();
            if idx >= d.tabs.len() {
                return;
            }
            d.active_idx = idx;
            d.tabs[idx].current_dir.clone()
        };
        self.load_directory(target, false);
    }

    fn rebuild_tab_strip(&self) {
        self.tab_strip.set_visible(self.data.borrow().tabs.len() > 1);
        while let Some(c) = self.tab_strip.first_child() {
            self.tab_strip.remove(&c);
        }
        let (items, active_idx, count): (Vec<String>, usize, usize) = {
            let d = self.data.borrow();
            let labels = d
                .tabs
                .iter()
                .map(|t| {
                    t.current_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("/")
                        .to_string()
                })
                .collect();
            (labels, d.active_idx, d.tabs.len())
        };

        for (idx, lbl) in items.into_iter().enumerate() {
            let chip = GtkBox::new(Orientation::Horizontal, 2);
            chip.add_css_class(if idx == active_idx {
                "boru-files-tab-chip-active"
            } else {
                "boru-files-tab-chip"
            });
            let btn = Button::with_label(&lbl);
            btn.add_css_class("boru-tab");
            if idx == active_idx {
                btn.add_css_class("boru-tab-active");
            }
            let c_sw = self.clone();
            btn.connect_clicked(move |_| c_sw.switch_tab(idx));

            // Middle-click to close tab
            let mid = GestureClick::new();
            mid.set_button(2);
            let c_mid = self.clone();
            mid.connect_pressed(move |_, _, _, _| c_mid.close_tab_at(idx));
            btn.add_controller(mid);

            chip.append(&btn);
            if count > 1 {
                let x = Button::with_label("×");
                x.add_css_class("boru-btn-flat");
                let c_x = self.clone();
                x.connect_clicked(move |_| c_x.close_tab_at(idx));
                chip.append(&x);
            }
            self.tab_strip.append(&chip);
        }
    }

    fn rebuild_sidebar(&self) {
        while let Some(c) = self.sidebar_box.first_child() {
            self.sidebar_box.remove(&c);
        }
        let cur_dir = self.current_dir();
        let home = home_dir();

        self.append_sidebar_section("KONUMLAR");
        let places = [
            ("Başlangıç", home.clone(), "user-home"),
            ("BörüDrop", home.join("BoruDrop"), "folder-download"),
            ("Masaüstü", home.join("Desktop"), "user-desktop"),
            ("Belgeler", home.join("Documents"), "folder-documents"),
            ("İndirilenler", home.join("Downloads"), "folder-download"),
            ("Resimler", home.join("Pictures"), "folder-pictures"),
            ("Videolar", home.join("Videos"), "folder-videos"),
            ("Çöp Kutusu", trash_files_dir(), "user-trash"),
            ("Sistem Kökü (/)", PathBuf::from("/"), "drive-harddisk"),
        ];
        for (lbl, target, icon) in places {
            if target.exists() || matches!(lbl, "Başlangıç" | "BörüDrop" | "Çöp Kutusu" | "Sistem Kökü (/)") {
                self.append_sidebar_item(lbl, target, icon, &cur_dir, true);
            }
        }

        // Sanal C:\ (BörüWin)
        let win_hdr = GtkBox::new(Orientation::Horizontal, 4);
        win_hdr.set_margin_top(10);
        let wl = Label::new(Some("SANAL C:\\"));
        wl.add_css_class("boru-section-label");
        wl.set_xalign(0.0);
        wl.set_hexpand(true);
        let wr = Button::with_label("↻");
        wr.add_css_class("boru-btn-flat");
        wr.set_tooltip_text(Some("Sanal C:\\ ve Dual-Boot disklerini yenile"));
        wr.set_margin_end(8);
        let c_ref = self.clone();
        wr.connect_clicked(move |_| {
            c_ref.data.borrow_mut().win_data = fetch_boru_win_sidebar();
            c_ref.rebuild_sidebar();
        });
        win_hdr.append(&wl);
        win_hdr.append(&wr);
        self.sidebar_box.append(&win_hdr);

        let win_data = self.data.borrow().win_data.clone();
        if win_data.virtual_c.is_empty() {
            let m = Label::new(Some("BörüWin yolu algılanmadı."));
            m.add_css_class("boru-caption");
            m.set_xalign(0.0);
            m.set_margin_start(14);
            self.sidebar_box.append(&m);
        } else {
            for vc in &win_data.virtual_c {
                let lbl = if vc.exists {
                    vc.label.clone()
                } else {
                    format!("{} (boş)", vc.label)
                };
                self.append_sidebar_item(&lbl, vc.path.clone(), "folder-wine", &cur_dir, false);
            }
        }

        // Dual-Boot Windows (C:)
        self.append_sidebar_section("DUAL-BOOT WİNDOWS");
        if win_data.dual_boot.is_empty() {
            let m = Label::new(Some("NTFS bölümü algılanmadı."));
            m.add_css_class("boru-caption");
            m.set_xalign(0.0);
            m.set_margin_start(14);
            self.sidebar_box.append(&m);
        } else {
            for part in &win_data.dual_boot {
                let dev_name = Path::new(&part.device)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&part.device);
                if part.mounted {
                    if let Some(ref mp) = part.mountpoint {
                        self.append_sidebar_item(
                            &format!("{} ({dev_name})", part.label),
                            mp.clone(),
                            "drive-harddisk",
                            &cur_dir,
                            true,
                        );
                        for u in &part.users {
                            if let Some(ref docs) = u.documents {
                                self.append_sidebar_item(
                                    &format!("↳ {}: Belgeler", u.name),
                                    docs.clone(),
                                    "folder-documents",
                                    &cur_dir,
                                    true,
                                );
                            }
                            if let Some(ref ad) = u.appdata {
                                self.append_sidebar_item(
                                    &format!("↳ {}: AppData", u.name),
                                    ad.clone(),
                                    "folder",
                                    &cur_dir,
                                    true,
                                );
                            }
                        }
                    }
                } else {
                    let row = GtkBox::new(Orientation::Horizontal, 6);
                    row.set_margin_start(12);
                    row.set_margin_end(10);
                    let dl = Label::new(Some(&format!("{} ({dev_name})", part.label)));
                    dl.add_css_class("boru-caption");
                    dl.set_xalign(0.0);
                    dl.set_hexpand(true);
                    dl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    let mb = Button::with_label("Bağla");
                    mb.add_css_class("boru-btn-ok");
                    let dev = part.device.clone();
                    let c_m = self.clone();
                    mb.connect_clicked(move |_| match mount_dual_boot(&dev) {
                        Ok(mp) => {
                            c_m.shell
                                .show_toast(&format!("Windows bağlandı: {}", mp.display()), "ok");
                            c_m.data.borrow_mut().win_data = fetch_boru_win_sidebar();
                            c_m.load_directory(mp, true);
                        }
                        Err(e) => c_m.shell.show_toast(&e, "danger"),
                    });
                    row.append(&dl);
                    row.append(&mb);
                    self.sidebar_box.append(&row);
                }
            }
        }

        // Removable drives
        if !win_data.removable.is_empty() {
            self.append_sidebar_section("ÇIKARILABİLİR DİSKLER");
            for rm in &win_data.removable {
                self.append_sidebar_item(
                    &rm.label,
                    rm.path.clone(),
                    "drive-removable-media",
                    &cur_dir,
                    true,
                );
            }
        }
    }

    fn append_sidebar_section(&self, text: &str) {
        let lbl = Label::new(Some(text));
        lbl.add_css_class("boru-section-label");
        lbl.set_xalign(0.0);
        lbl.set_margin_top(10);
        self.sidebar_box.append(&lbl);
    }

    fn append_sidebar_item(
        &self,
        label: &str,
        target: PathBuf,
        icon_name: &str,
        cur_dir: &Path,
        is_direct: bool,
    ) {
        let is_active = fs::canonicalize(&target).ok().as_deref() == Some(cur_dir) || target == cur_dir;
        let btn = Button::new();
        btn.add_css_class("boru-nav-item");
        if is_active {
            btn.add_css_class("boru-nav-item-active");
        }
        btn.set_tooltip_text(Some(&target.display().to_string()));

        let inner = GtkBox::new(Orientation::Horizontal, 8);
        let ico = Image::from_icon_name(icon_name);
        ico.set_pixel_size(20);
        let l = Label::new(Some(label));
        l.set_xalign(0.0);
        l.set_hexpand(true);
        l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        inner.append(&ico);
        inner.append(&l);
        btn.set_child(Some(&inner));

        let c_click = self.clone();
        let t_click = target.clone();
        let lbl_owned = label.to_string();
        btn.connect_clicked(move |_| {
            if is_direct {
                c_click.navigate_to(t_click.clone());
            } else {
                c_click.open_virtual_c_path(t_click.clone(), &lbl_owned);
            }
        });

        // Sidebar drop target: move dropped files into this sidebar folder (or send to BörüDrop!)
        let is_drop_shelf = label == "BörüDrop";
        let dt = DropTarget::new(
            gdk::FileList::static_type(),
            gdk::DragAction::COPY | gdk::DragAction::MOVE,
        );
        dt.set_types(&[gdk::FileList::static_type(), String::static_type()]);
        let b_hl = btn.clone();
        dt.connect_enter(move |_, _, _| {
            b_hl.add_css_class("boru-drop-hover");
            gdk::DragAction::MOVE
        });
        let b_ul = btn.clone();
        dt.connect_leave(move |_| b_ul.remove_css_class("boru-drop-hover"));
        let b_dr = btn.clone();
        let c_dr = self.clone();
        let t_dr = target.clone();
        dt.connect_drop(move |_, value, _, _| {
            b_dr.remove_css_class("boru-drop-hover");
            let paths = extract_dropped_paths(value);
            if paths.is_empty() {
                return false;
            }
            if is_drop_shelf {
                match send_to_borudrop(&paths, "boru-files") {
                    Ok(m) => c_dr.shell.show_toast(&m, "ok"),
                    Err(e) => c_dr.shell.show_toast(&e, "danger"),
                }
                return true;
            }
            match copy_or_move_paths(&paths, &t_dr, true) {
                Ok(m) => {
                    c_dr.shell.show_toast(&m, "ok");
                    c_dr.reload_current();
                    true
                }
                Err(e) => {
                    c_dr.shell.show_toast(&e, "danger");
                    false
                }
            }
        });
        btn.add_controller(dt);
        self.sidebar_box.append(&btn);
    }

    fn open_virtual_c_path(&self, path: PathBuf, label: &str) {
        if path.is_dir() {
            self.navigate_to(path);
            return;
        }
        for anc in path.ancestors().skip(1) {
            if anc.is_dir() {
                self.shell.show_toast(
                    &format!("{label} henüz oluşturulmadı; üst klasör açıldı."),
                    "warn",
                );
                self.navigate_to(anc.to_path_buf());
                return;
            }
        }
        self.shell
            .show_toast(&format!("{label} henüz oluşturulmamış."), "warn");
    }

    fn navigate_to(&self, path: PathBuf) {
        if !path.is_dir() {
            if path == trash_files_dir() {
                let _ = fs::create_dir_all(&path);
            } else {
                self.shell
                    .show_toast(&format!("Klasör bulunamadı: {}", path.display()), "danger");
                return;
            }
        }
        self.load_directory(path, true);
    }

    fn load_directory(&self, dir: PathBuf, push_history: bool) {
        let resolved = fs::canonicalize(&dir).unwrap_or(dir);
        let (show_hidden, sort_field, sort_order) = {
            let mut d = self.data.borrow_mut();
            let idx = d.active_idx;
            if push_history {
                let tab = &mut d.tabs[idx];
                if tab.history.get(tab.history_idx) != Some(&resolved) {
                    let keep = tab.history_idx + 1;
                    tab.history.truncate(keep);
                    tab.history.push(resolved.clone());
                    tab.history_idx = tab.history.len() - 1;
                }
            }
            d.tabs[idx].current_dir = resolved.clone();
            d.tabs[idx].selected_paths.clear();
            d.watcher.watch(&resolved);
            (d.show_hidden, d.sort_field, d.sort_order)
        };

        self.shell
            .set_header_title("Dizin", &resolved.display().to_string());
        self.path_entry.set_text(&resolved.display().to_string());
        self.rebuild_tab_strip();
        self.rebuild_breadcrumbs();
        self.rebuild_sidebar();

        match list_directory_entries(&resolved, show_hidden, sort_field, sort_order) {
            Ok(entries) => {
                let mut d = self.data.borrow_mut();
                let idx = d.active_idx;
                d.tabs[idx].entries = entries;
                drop(d);
                self.render_entries();
            }
            Err(e) => {
                let mut d = self.data.borrow_mut();
                let idx = d.active_idx;
                d.tabs[idx].entries.clear();
                d.tabs[idx].filtered.clear();
                drop(d);
                self.clear_views();
                let err_lbl = Label::new(Some(&format!("Klasör okunamadı: {e}")));
                err_lbl.add_css_class("boru-danger-text");
                err_lbl.add_css_class("boru-error-state");
                self.list_box.append(&err_lbl);
                self.status_lbl.set_label(&format!("Hata: {e}"));
            }
        }
        self.update_nav_sensitivity();
    }

    fn clear_views(&self) {
        while let Some(c) = self.list_box.first_child() {
            self.list_box.remove(&c);
        }
        while let Some(c) = self.flow_box.first_child() {
            self.flow_box.remove(&c);
        }
    }

    fn render_entries(&self) {
        let (filtered, view_mode, grid_size, search_empty): (Vec<FileEntry>, ViewMode, i32, bool) = {
            let mut d = self.data.borrow_mut();
            let q = d.search_query.trim().to_lowercase();
            let sf = d.sort_field;
            let so = d.sort_order;
            let idx = d.active_idx;
            let mut list: Vec<FileEntry> = d.tabs[idx]
                .entries
                .iter()
                .filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q))
                .cloned()
                .collect();
            crate::fs_ops::sort_entries(&mut list, sf, so);
            d.tabs[idx].filtered = list.clone();
            d.thumbs.next_generation();
            (list, d.view_mode, d.grid_size, q.is_empty())
        };

        self.data.borrow_mut().suppress_selection_cb = true;
        self.clear_views();

        if filtered.is_empty() {
            let msg = if search_empty {
                "Bu klasör boş."
            } else {
                "Aramayla eşleşen dosya veya klasör yok."
            };
            let empty_l = Label::new(Some(msg));
            empty_l.add_css_class("boru-empty-state");
            empty_l.add_css_class("boru-muted");
            self.list_box.append(&empty_l);

            let empty_g = Label::new(Some(msg));
            empty_g.add_css_class("boru-empty-state");
            empty_g.add_css_class("boru-muted");
            self.flow_box.insert(&empty_g, -1);
        } else if view_mode == ViewMode::List {
            for entry in &filtered {
                let row = self.make_list_row(entry);
                self.list_box.append(&row);
            }
        } else {
            for entry in &filtered {
                let tile = self.make_grid_tile(entry, grid_size);
                self.flow_box.insert(&tile, -1);
            }
        }
        self.data.borrow_mut().suppress_selection_cb = false;

        let dir_cnt = filtered.iter().filter(|e| e.is_dir).count();
        let file_cnt = filtered.len() - dir_cnt;
        let total_sz: u64 = filtered.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
        self.status_lbl.set_label(&format!(
            "{dir_cnt} klasör, {file_cnt} dosya • {}",
            format_bytes(total_sz)
        ));
        self.update_selection_ui(&[]);
        self.update_sort_headers();
    }

    fn make_list_row(&self, entry: &FileEntry) -> ListBoxRow {
        let row = ListBoxRow::new();
        let box_h = GtkBox::new(Orientation::Horizontal, 10);

        let ico = Image::from_icon_name(entry.icon_name);
        ico.set_pixel_size(24);
        box_h.append(&ico);

        let display_name = if entry.is_symlink {
            format!("{} ↗", entry.name)
        } else {
            entry.name.clone()
        };
        let name_lbl = Label::new(Some(&display_name));
        name_lbl.set_xalign(0.0);
        name_lbl.set_hexpand(true);
        name_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        if entry.is_dir {
            name_lbl.add_css_class("boru-heading");
        }
        box_h.append(&name_lbl);

        let kind_lbl = Label::new(Some(&entry.ext_upper));
        kind_lbl.add_css_class("boru-badge");
        if entry.is_dir {
            kind_lbl.add_css_class("boru-badge-info");
        }
        kind_lbl.set_size_request(72, -1);
        box_h.append(&kind_lbl);

        let sz_txt = if entry.is_dir {
            "—".into()
        } else {
            format_bytes(entry.size)
        };
        let sz_lbl = Label::new(Some(&sz_txt));
        sz_lbl.add_css_class("boru-mono");
        sz_lbl.add_css_class("boru-muted");
        sz_lbl.set_xalign(1.0);
        sz_lbl.set_size_request(88, -1);
        box_h.append(&sz_lbl);

        let dt_txt = if entry.mtime_secs > 0 {
            Local
                .timestamp_opt(entry.mtime_secs, 0)
                .single()
                .map(|dt: DateTime<Local>| dt.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let dt_lbl = Label::new(Some(&dt_txt));
        dt_lbl.add_css_class("boru-mono");
        dt_lbl.add_css_class("boru-caption");
        dt_lbl.set_xalign(1.0);
        dt_lbl.set_size_request(132, -1);
        box_h.append(&dt_lbl);

        row.set_child(Some(&box_h));
        self.attach_item_interactions(&row, entry);
        row
    }

    fn make_grid_tile(&self, entry: &FileEntry, size: i32) -> FlowBoxChild {
        let child = FlowBoxChild::new();
        let vbox = GtkBox::new(Orientation::Vertical, 6);
        vbox.set_halign(Align::Center);
        vbox.set_size_request(size + 24, size + 44);

        if !entry.is_dir && detect_preview_kind(&entry.path) == PreviewKind::Image {
            let pic = Picture::new();
            pic.set_size_request(size, size - 16);
            pic.set_can_shrink(true);
            pic.set_content_fit(ContentFit::Contain);
            pic.set_halign(Align::Center);
            pic.set_valign(Align::Center);
            self.data
                .borrow()
                .thumbs
                .request(entry.path.clone(), pic.clone());
            vbox.append(&pic);
        } else {
            let ico = Image::from_icon_name(entry.icon_name);
            ico.set_pixel_size((size / 2).clamp(36, 72));
            ico.set_size_request(size, size - 16);
            ico.set_valign(Align::Center);
            ico.set_halign(Align::Center);
            vbox.append(&ico);
        }

        let name_lbl = Label::new(Some(&entry.name));
        name_lbl.set_wrap(true);
        name_lbl.set_lines(2);
        name_lbl.set_max_width_chars(18);
        name_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        name_lbl.set_justify(gtk4::Justification::Center);
        if entry.is_dir {
            name_lbl.add_css_class("boru-heading");
        }
        vbox.append(&name_lbl);

        child.set_child(Some(&vbox));
        self.attach_item_interactions(&child, entry);
        child
    }

    fn attach_item_interactions(&self, widget: &impl IsA<gtk4::Widget>, entry: &FileEntry) {
        // Drag source (intra-app & external FileList)
        let ds = DragSource::new();
        ds.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
        let c_prep = self.clone();
        let entry_path = entry.path.clone();
        ds.connect_prepare(move |_, _, _| {
            let mut paths = c_prep.selected_paths();
            if !paths.contains(&entry_path) {
                paths = vec![entry_path.clone()];
            }
            let files: Vec<gio::File> = paths.iter().map(gio::File::for_path).collect();
            let fl = gdk::FileList::from_array(&files);
            Some(gdk::ContentProvider::for_value(&fl.to_value()))
        });
        widget.add_controller(ds);

        // Drop target on folders (move dropped items into folder)
        if entry.is_dir {
            let dt = DropTarget::new(
                gdk::FileList::static_type(),
                gdk::DragAction::COPY | gdk::DragAction::MOVE,
            );
            dt.set_types(&[gdk::FileList::static_type(), String::static_type()]);
            let w_hl = widget.clone();
            dt.connect_enter(move |_, _, _| {
                w_hl.add_css_class("boru-drop-hover");
                gdk::DragAction::MOVE
            });
            let w_ul = widget.clone();
            dt.connect_leave(move |_| w_ul.remove_css_class("boru-drop-hover"));
            let w_dr = widget.clone();
            let dest = entry.path.clone();
            let c_dr = self.clone();
            dt.connect_drop(move |_, val, _, _| {
                w_dr.remove_css_class("boru-drop-hover");
                let paths = extract_dropped_paths(val);
                if paths.is_empty() {
                    return false;
                }
                match copy_or_move_paths(&paths, &dest, true) {
                    Ok(m) => {
                        c_dr.shell.show_toast(&m, "ok");
                        c_dr.reload_current();
                        true
                    }
                    Err(e) => {
                        c_dr.shell.show_toast(&e, "danger");
                        false
                    }
                }
            });
            widget.add_controller(dt);
        }

        // Right-click context menu
        let rclick = GestureClick::new();
        rclick.set_button(3);
        let c_rc = self.clone();
        let e_clone = entry.clone();
        let w_anc = widget.clone();
        rclick.connect_pressed(move |g, _, x, y| {
            g.set_state(gtk4::EventSequenceState::Claimed);
            c_rc.show_item_context_menu(&w_anc, &e_clone, x, y);
        });
        widget.add_controller(rclick);
    }

    fn attach_viewport_interactions(&self, scroll: &ScrolledWindow) {
        // Drop onto empty viewport copies/moves into current_dir
        let dt = DropTarget::new(
            gdk::FileList::static_type(),
            gdk::DragAction::COPY | gdk::DragAction::MOVE,
        );
        dt.set_types(&[gdk::FileList::static_type(), String::static_type()]);
        let c_dr = self.clone();
        dt.connect_drop(move |_, val, _, _| {
            let paths = extract_dropped_paths(val);
            if paths.is_empty() {
                return false;
            }
            let dest = c_dr.current_dir();
            match copy_or_move_paths(&paths, &dest, true) {
                Ok(m) => {
                    c_dr.shell.show_toast(&m, "ok");
                    c_dr.reload_current();
                    true
                }
                Err(e) => {
                    c_dr.shell.show_toast(&e, "danger");
                    false
                }
            }
        });
        scroll.add_controller(dt);

        // Right-click on empty viewport
        let rclick = GestureClick::new();
        rclick.set_button(3);
        let c_rc = self.clone();
        let s_anc = scroll.clone();
        rclick.connect_pressed(move |_, _, x, y| {
            c_rc.show_background_context_menu(&s_anc, x, y);
        });
        scroll.add_controller(rclick);
    }

    fn show_item_context_menu(&self, anchor: &impl IsA<gtk4::Widget>, entry: &FileEntry, x: f64, y: f64) {
        let pop = Popover::new();
        pop.set_has_arrow(false);
        let menu = GtkBox::new(Orientation::Vertical, 4);
        menu.set_size_request(196, -1);

        let add = |lbl: &str, cls: &str, pop_ref: &Popover, cb: Box<dyn Fn()>| {
            let b = Button::with_label(lbl);
            b.add_css_class(cls);
            if let Some(l) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
                l.set_xalign(0.0);
            }
            let pr = pop_ref.clone();
            b.connect_clicked(move |_| {
                pr.popdown();
                cb();
            });
            menu.append(&b);
        };

        let p = entry.path.clone();
        let is_dir = entry.is_dir;
        let c1 = self.clone();
        add("Aç", "boru-btn-flat", &pop, Box::new(move || {
            if is_dir {
                c1.navigate_to(p.clone());
            } else {
                open_file_smart(&p);
            }
        }));
        if is_dir {
            let pt = entry.path.clone();
            let c_tab = self.clone();
            add("Yeni Sekmede Aç", "boru-btn-flat", &pop, Box::new(move || {
                c_tab.add_tab(pt.clone());
            }));
        }
        for (action, label) in [("--pack", "ZIP olarak sıkıştır"), ("--unpack", "Yeni klasöre çıkar")] {
            if action == "--unpack" && (is_dir || !matches!(detect_preview_kind(&entry.path), PreviewKind::Archive)) {
                continue;
            }
            let path = entry.path.clone();
            let shell = self.shell.clone();
            add(label, "boru-btn-flat", &pop, Box::new(move || {
                let path = path.clone();
                let shell = shell.clone();
                shell.show_toast("Arşiv işleniyor…", "info");
                glib::spawn_future_local(async move {
                    let result = gio::spawn_blocking(move ||
                        std::process::Command::new("boru-archive").arg(action).arg(path).output()
                    ).await;
                    match result {
                        Ok(Ok(out)) if out.status.success() => shell.show_toast("Arşiv işlemi tamamlandı", "ok"),
                        Ok(Ok(out)) => shell.show_toast(String::from_utf8_lossy(&out.stderr).trim(), "warn"),
                        _ => shell.show_toast("Arşiv işlemi başlatılamadı", "danger"),
                    }
                });
            }));
        }
        let pd = entry.path.clone();
        let c_drop = self.clone();
        add("BörüDrop'a Gönder", "boru-btn-flat", &pop, Box::new(move || {
            match send_to_borudrop(std::slice::from_ref(&pd), "boru-files") {
                Ok(m) => c_drop.shell.show_toast(&m, "ok"),
                Err(e) => c_drop.shell.show_toast(&e, "danger"),
            }
        }));
        let pc = entry.path.clone();
        let c_cp = self.clone();
        add("Kopyala", "boru-btn-flat", &pop, Box::new(move || {
            c_cp.set_clipboard(vec![pc.clone()], false);
        }));
        let px = entry.path.clone();
        let c_ct = self.clone();
        add("Kes", "boru-btn-flat", &pop, Box::new(move || {
            c_ct.set_clipboard(vec![px.clone()], true);
        }));
        let py = entry.path.clone();
        let c_yp = self.clone();
        add("Yolu Kopyala", "boru-btn-flat", &pop, Box::new(move || {
            let _ = copy_text_to_clipboard(&py.display().to_string());
            c_yp.shell.show_toast("Dosya yolu panoya kopyalandı.", "info");
        }));
        let prn = entry.path.clone();
        let c_rn = self.clone();
        add("Yeniden Adlandır", "boru-btn-flat", &pop, Box::new(move || {
            c_rn.prompt_rename_path(prn.clone());
        }));
        let ptr = entry.path.clone();
        let c_tr = self.clone();
        add("Çöpe At", "boru-btn-danger", &pop, Box::new(move || {
            match move_to_trash(std::slice::from_ref(&ptr)) {
                Ok(m) => {
                    c_tr.shell.show_toast(&m, "ok");
                    c_tr.reload_current();
                }
                Err(e) => c_tr.shell.show_toast(&e, "danger"),
            }
        }));

        pop.set_child(Some(&menu));
        pop.set_parent(anchor);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        pop.connect_closed(|p| p.unparent());
        pop.popup();
    }

    fn show_background_context_menu(&self, anchor: &impl IsA<gtk4::Widget>, x: f64, y: f64) {
        let pop = Popover::new();
        pop.set_has_arrow(false);
        let menu = GtkBox::new(Orientation::Vertical, 4);
        menu.set_size_request(196, -1);

        let add = |lbl: &str, pop_ref: &Popover, cb: Box<dyn Fn()>| {
            let b = Button::with_label(lbl);
            b.add_css_class("boru-btn-flat");
            if let Some(l) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
                l.set_xalign(0.0);
            }
            let pr = pop_ref.clone();
            b.connect_clicked(move |_| {
                pr.popdown();
                cb();
            });
            menu.append(&b);
        };

        let c1 = self.clone();
        add("Yeni Klasör", &pop, Box::new(move || c1.prompt_new_folder()));
        let c2 = self.clone();
        add("Yapıştır", &pop, Box::new(move || c2.paste_clipboard()));
        let c3 = self.clone();
        let h_lbl = if self.data.borrow().show_hidden {
            "Gizli Dosyaları Gizle"
        } else {
            "Gizli Dosyaları Göster"
        };
        add(h_lbl, &pop, Box::new(move || c3.toggle_hidden()));
        let c4 = self.clone();
        add("Terminal Burada Aç", &pop, Box::new(move || c4.open_in_terminal()));
        let c5 = self.clone();
        add("Yenile", &pop, Box::new(move || c5.reload_current()));

        pop.set_child(Some(&menu));
        pop.set_parent(anchor);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        pop.connect_closed(|p| p.unparent());
        pop.popup();
    }

    fn rebuild_breadcrumbs(&self) {
        while let Some(c) = self.breadcrumb_box.first_child() {
            self.breadcrumb_box.remove(&c);
        }
        let cur = self.current_dir();
        let mut accum = PathBuf::new();
        let comps: Vec<_> = cur.components().collect();
        for (idx, comp) in comps.iter().enumerate() {
            accum.push(comp.as_os_str());
            let target = accum.clone();
            let text = if idx == 0 {
                "/".to_string()
            } else {
                comp.as_os_str().to_string_lossy().to_string()
            };
            let btn = Button::with_label(&text);
            btn.add_css_class("boru-btn-flat");
            let c_nav = self.clone();
            btn.connect_clicked(move |_| c_nav.navigate_to(target.clone()));
            self.breadcrumb_box.append(&btn);
            if idx + 1 < comps.len() {
                let sep = Label::new(Some("›"));
                sep.add_css_class("boru-muted");
                self.breadcrumb_box.append(&sep);
            }
        }
    }

    fn toggle_path_edit(&self, force: Option<bool>) {
        let next = force.unwrap_or_else(|| !self.data.borrow().path_edit_mode);
        self.data.borrow_mut().path_edit_mode = next;
        if next {
            self.path_entry.set_text(&self.current_dir().display().to_string());
            self.path_stack.set_visible_child_name("entry");
            self.path_entry.grab_focus();
            self.path_entry.select_region(0, -1);
        } else {
            self.path_stack.set_visible_child_name("crumbs");
        }
    }

    fn on_path_activate(&self, raw: &str) {
        let trimmed = raw.trim();
        let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
            home_dir().join(rest)
        } else if trimmed == "~" {
            home_dir()
        } else {
            PathBuf::from(trimmed)
        };
        self.toggle_path_edit(Some(false));
        if expanded.is_dir() {
            self.navigate_to(expanded);
        } else if expanded.is_file() {
            if let Some(parent) = expanded.parent() {
                self.navigate_to(parent.to_path_buf());
            }
            open_file_smart(&expanded);
        } else {
            self.shell
                .show_toast(&format!("Yol bulunamadı: {trimmed}"), "danger");
        }
    }

    fn go_back(&self) {
        let target = {
            let mut d = self.data.borrow_mut();
            let idx = d.active_idx;
            if d.tabs[idx].history_idx > 0 {
                d.tabs[idx].history_idx -= 1;
                Some(d.tabs[idx].history[d.tabs[idx].history_idx].clone())
            } else {
                None
            }
        };
        if let Some(p) = target {
            self.load_directory(p, false);
        }
    }

    fn go_forward(&self) {
        let target = {
            let mut d = self.data.borrow_mut();
            let idx = d.active_idx;
            if d.tabs[idx].history_idx + 1 < d.tabs[idx].history.len() {
                d.tabs[idx].history_idx += 1;
                Some(d.tabs[idx].history[d.tabs[idx].history_idx].clone())
            } else {
                None
            }
        };
        if let Some(p) = target {
            self.load_directory(p, false);
        }
    }

    fn go_up(&self) {
        let cur = self.current_dir();
        if let Some(parent) = cur.parent() {
            if parent != cur {
                self.navigate_to(parent.to_path_buf());
            }
        }
    }

    fn reload_current(&self) {
        let cur = self.current_dir();
        self.load_directory(cur, false);
    }

    fn toggle_hidden(&self) {
        let show = {
            let mut d = self.data.borrow_mut();
            d.show_hidden = !d.show_hidden;
            d.show_hidden
        };
        self.btn_hidden
            .set_label(if show { "Gizli (Açık)" } else { "Gizli" });
        self.reload_current();
    }

    fn set_view_mode(&self, mode: ViewMode) {
        self.data.borrow_mut().view_mode = mode;
        if mode == ViewMode::List {
            self.btn_list_mode.add_css_class("boru-seg-btn-active");
            self.btn_grid_mode.remove_css_class("boru-seg-btn-active");
            self.content_stack.set_visible_child_name("list");
            self.size_scale.set_visible(false);
        } else {
            self.btn_grid_mode.add_css_class("boru-seg-btn-active");
            self.btn_list_mode.remove_css_class("boru-seg-btn-active");
            self.content_stack.set_visible_child_name("grid");
            self.size_scale.set_visible(true);
        }
        self.render_entries();
    }

    fn set_sort_field(&self, field: SortField, toggle_if_same: bool) {
        let dd_idx = {
            let mut d = self.data.borrow_mut();
            if d.sort_field == field && toggle_if_same {
                d.sort_order = if d.sort_order == SortOrder::Asc {
                    SortOrder::Desc
                } else {
                    SortOrder::Asc
                };
            } else {
                d.sort_field = field;
            }
            match d.sort_field {
                SortField::Name => 0,
                SortField::Kind => 1,
                SortField::Size => 2,
                SortField::Modified => 3,
            }
        };
        if self.sort_dd.selected() != dd_idx {
            self.sort_dd.set_selected(dd_idx);
        }
        self.render_entries();
    }

    fn toggle_sort_order(&self) {
        {
            let mut d = self.data.borrow_mut();
            d.sort_order = if d.sort_order == SortOrder::Asc {
                SortOrder::Desc
            } else {
                SortOrder::Asc
            };
        }
        self.render_entries();
    }

    fn update_sort_headers(&self) {
        let (sf, so) = {
            let d = self.data.borrow();
            (d.sort_field, d.sort_order)
        };
        let arrow = if so == SortOrder::Asc { "↑" } else { "↓" };
        self.btn_sort_dir.set_label(arrow);
        let mark = |base: &str, f: SortField| {
            if sf == f {
                format!("{base} {arrow}")
            } else {
                base.to_string()
            }
        };
        self.col_hdr_name.set_label(&mark("İsim", SortField::Name));
        self.col_hdr_kind.set_label(&mark("Tür", SortField::Kind));
        self.col_hdr_size.set_label(&mark("Boyut", SortField::Size));
        self.col_hdr_mtime
            .set_label(&mark("Değiştirilme", SortField::Modified));
    }

    fn update_nav_sensitivity(&self) {
        let d = self.data.borrow();
        let tab = &d.tabs[d.active_idx];
        self.btn_back.set_sensitive(tab.history_idx > 0);
        self.btn_fwd
            .set_sensitive(tab.history_idx + 1 < tab.history.len());
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        let d = self.data.borrow();
        d.tabs[d.active_idx].selected_paths.clone()
    }

    fn on_list_selection_changed(&self) {
        if self.data.borrow().suppress_selection_cb {
            return;
        }
        let rows = self.list_box.selected_rows();
        let entries: Vec<FileEntry> = {
            let mut d = self.data.borrow_mut();
            let idx = d.active_idx;
            let chosen: Vec<FileEntry> = rows
                .into_iter()
                .filter_map(|r| {
                    let ri = r.index();
                    if ri >= 0 {
                        d.tabs[idx].filtered.get(ri as usize).cloned()
                    } else {
                        None
                    }
                })
                .collect();
            d.tabs[idx].selected_paths = chosen.iter().map(|e| e.path.clone()).collect();
            chosen
        };
        self.update_selection_ui(&entries);
    }

    fn on_grid_selection_changed(&self) {
        if self.data.borrow().suppress_selection_cb {
            return;
        }
        let children = self.flow_box.selected_children();
        let entries: Vec<FileEntry> = {
            let mut d = self.data.borrow_mut();
            let idx = d.active_idx;
            let chosen: Vec<FileEntry> = children
                .into_iter()
                .filter_map(|ch| {
                    let ci = ch.index();
                    if ci >= 0 {
                        d.tabs[idx].filtered.get(ci as usize).cloned()
                    } else {
                        None
                    }
                })
                .collect();
            d.tabs[idx].selected_paths = chosen.iter().map(|e| e.path.clone()).collect();
            chosen
        };
        self.update_selection_ui(&entries);
    }

    fn update_selection_ui(&self, entries: &[FileEntry]) {
        if entries.is_empty() {
            self.sel_lbl.set_label("");
            self.action_revealer.set_reveal_child(false);
        } else {
            let sz: u64 = entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            let txt = format!("Seçili: {} ({})", entries.len(), format_bytes(sz));
            self.sel_lbl.set_label(&txt);
            self.action_count_lbl.set_label(&txt);
            self.action_rename_btn.set_visible(entries.len() == 1);
            self.action_revealer.set_reveal_child(true);
        }
        if self.data.borrow().preview_open {
            self.render_preview();
        }
    }

    fn clear_selection(&self) {
        self.list_box.unselect_all();
        self.flow_box.unselect_all();
        {
            let mut d = self.data.borrow_mut();
            let idx = d.active_idx;
            d.tabs[idx].selected_paths.clear();
        }
        self.update_selection_ui(&[]);
    }

    fn select_all(&self) {
        if self.data.borrow().view_mode == ViewMode::List {
            self.list_box.select_all();
        } else {
            self.flow_box.select_all();
        }
    }

    fn activate_index(&self, row_idx: usize) {
        let entry = {
            let d = self.data.borrow();
            d.tabs[d.active_idx].filtered.get(row_idx).cloned()
        };
        if let Some(e) = entry {
            if e.is_dir {
                self.navigate_to(e.path);
            } else {
                open_file_smart(&e.path);
            }
        }
    }

    fn open_selection(&self) {
        let sel = self.selected_paths();
        if let Some(first) = sel.first() {
            if first.is_dir() {
                self.navigate_to(first.clone());
            } else {
                for p in sel {
                    open_file_smart(&p);
                }
            }
        }
    }

    fn toggle_preview(&self, force: Option<bool>) {
        let next = force.unwrap_or_else(|| !self.data.borrow().preview_open);
        self.data.borrow_mut().preview_open = next;
        self.preview_panel.set_visible(next);
        if next {
            self.render_preview();
        }
    }

    fn render_preview(&self) {
        let target = self.selected_paths().into_iter().next();
        let show_hidden = self.data.borrow().show_hidden;
        let c_close = self.clone();
        let c_nav = self.clone();
        let c_drop = self.clone();
        render_quick_preview(
            &self.preview_panel,
            target.as_deref(),
            show_hidden,
            Rc::new(move || c_close.toggle_preview(Some(false))),
            Rc::new(move |p| c_nav.navigate_to(p)),
            Rc::new(move |paths| match send_to_borudrop(&paths, "boru-files") {
                Ok(m) => c_drop.shell.show_toast(&m, "ok"),
                Err(e) => c_drop.shell.show_toast(&e, "danger"),
            }),
        );
    }

    fn send_selection_to_drop(&self) {
        let sel = self.selected_paths();
        if sel.is_empty() {
            self.shell
                .show_toast("BörüDrop'a göndermek için dosya/klasör seçin.", "warn");
            return;
        }
        match send_to_borudrop(&sel, "boru-files") {
            Ok(m) => self.shell.show_toast(&m, "ok"),
            Err(e) => self.shell.show_toast(&e, "danger"),
        }
    }

    fn set_clipboard(&self, paths: Vec<PathBuf>, cut: bool) {
        let cnt = paths.len();
        let txt = paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let _ = copy_text_to_clipboard(&txt);
        let mut d = self.data.borrow_mut();
        d.clipboard_paths = paths;
        d.clipboard_cut = cut;
        drop(d);
        let verb = if cut { "kesildi" } else { "kopyalandı" };
        self.shell.show_toast(&format!("{cnt} öğe {verb}."), "info");
    }

    fn copy_selection(&self, cut: bool) {
        let sel = self.selected_paths();
        if !sel.is_empty() {
            self.set_clipboard(sel, cut);
        }
    }

    fn paste_clipboard(&self) {
        let (paths, cut) = {
            let d = self.data.borrow();
            (d.clipboard_paths.clone(), d.clipboard_cut)
        };
        if paths.is_empty() {
            self.shell.show_toast("Yapıştırılacak öğe yok.", "warn");
            return;
        }
        let dest = self.current_dir();
        match copy_or_move_paths(&paths, &dest, cut) {
            Ok(m) => {
                if cut {
                    let mut d = self.data.borrow_mut();
                    d.clipboard_paths.clear();
                    d.clipboard_cut = false;
                }
                self.shell.show_toast(&m, "ok");
                self.reload_current();
            }
            Err(e) => self.shell.show_toast(&e, "danger"),
        }
    }

    fn trash_selection(&self) {
        let sel = self.selected_paths();
        if sel.is_empty() {
            return;
        }
        match move_to_trash(&sel) {
            Ok(m) => {
                self.shell.show_toast(&m, "ok");
                self.reload_current();
            }
            Err(e) => self.shell.show_toast(&e, "danger"),
        }
    }

    fn open_in_terminal(&self) {
        let cur = self.current_dir();
        let cstr = cur.display().to_string();
        if spawn_detached("boru-terminal", &["--cwd".into(), cstr.clone()], Some(&cur)).is_err() {
            let _ = spawn_detached("foot", &["--working-directory".into(), cstr], Some(&cur));
        }
    }

    fn prompt_new_folder(&self) {
        let c = self.clone();
        let cur = self.current_dir();
        self.prompt_dialog("Yeni Klasör", "Klasör adı:", "", move |name| {
            let clean = name.trim();
            if clean.is_empty() || clean.contains('/') {
                c.shell.show_toast("Geçersiz klasör adı.", "danger");
                return;
            }
            match fs::create_dir(cur.join(clean)) {
                Ok(_) => {
                    c.shell
                        .show_toast(&format!("Klasör oluşturuldu: {clean}"), "ok");
                    c.reload_current();
                }
                Err(e) => c.shell.show_toast(&format!("Oluşturulamadı: {e}"), "danger"),
            }
        });
    }

    fn prompt_rename(&self) {
        let sel = self.selected_paths();
        if sel.len() != 1 {
            self.shell
                .show_toast("Yeniden adlandırmak için tek öğe seçin.", "warn");
            return;
        }
        self.prompt_rename_path(sel[0].clone());
    }

    fn prompt_rename_path(&self, old_path: PathBuf) {
        let initial = old_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        let c = self.clone();
        self.prompt_dialog("Yeniden Adlandır", "Yeni ad:", &initial, move |new_name| {
            let clean = new_name.trim();
            if clean.is_empty() || clean.contains('/') {
                c.shell.show_toast("Geçersiz dosya adı.", "danger");
                return;
            }
            let target = old_path.with_file_name(clean);
            match fs::rename(&old_path, &target) {
                Ok(_) => {
                    c.shell.show_toast(&format!("Ad değiştirildi: {clean}"), "ok");
                    c.reload_current();
                }
                Err(e) => c.shell.show_toast(&format!("Değiştirilemedi: {e}"), "danger"),
            }
        });
    }

    fn prompt_dialog<F: Fn(String) + 'static>(&self, title: &str, label: &str, initial: &str, on_submit: F) {
        let dlg = BoruWindowShell::new(&self.app, title, "", 420, 170, false);
        let sheet = GtkBox::new(Orientation::Vertical, 10);
        sheet.add_css_class("boru-sheet");
    sheet.add_css_class("dizin");
        sheet.set_margin_start(10);
        sheet.set_margin_end(10);
        sheet.set_margin_top(4);
        sheet.set_margin_bottom(10);
        let inner = GtkBox::new(Orientation::Vertical, 10);
        inner.set_margin_start(16);
        inner.set_margin_end(16);
        inner.set_margin_top(16);
        inner.set_margin_bottom(16);

        let lbl = Label::new(Some(label));
        lbl.add_css_class("boru-section-label");
        lbl.set_xalign(0.0);
        let ent = Entry::new();
        ent.set_text(initial);

        let btns = GtkBox::new(Orientation::Horizontal, 8);
        btns.set_halign(Align::End);
        let cancel = Button::with_label("İptal");
        cancel.add_css_class("boru-btn");
        let dlg_c = dlg.clone();
        cancel.connect_clicked(move |_| dlg_c.close());
        let ok = Button::with_label("Tamam");
        ok.add_css_class("boru-btn-primary");

        let on_sub = Rc::new(on_submit);
        {
            let dlg_o = dlg.clone();
            let ent_o = ent.clone();
            let sub = on_sub.clone();
            ok.connect_clicked(move |_| {
                let txt = ent_o.text().to_string();
                dlg_o.close();
                sub(txt);
            });
        }
        {
            let dlg_e = dlg.clone();
            let sub = on_sub;
            ent.connect_activate(move |e| {
                let txt = e.text().to_string();
                dlg_e.close();
                sub(txt);
            });
        }
        btns.append(&cancel);
        btns.append(&ok);
        inner.append(&lbl);
        inner.append(&ent);
        inner.append(&btns);
        sheet.append(&inner);
        dlg.set_body(&sheet);
        dlg.present();
        ent.grab_focus();
    }
}

fn extract_dropped_paths(value: &glib::Value) -> Vec<PathBuf> {
    if let Ok(fl) = value.get::<gdk::FileList>() {
        let out: Vec<PathBuf> = fl.files().into_iter().filter_map(|f| f.path()).collect();
        if !out.is_empty() {
            return out;
        }
    }
    if let Ok(raw) = value.get::<String>() {
        return parse_uri_list(&raw);
    }
    Vec::new()
}
