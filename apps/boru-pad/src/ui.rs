//! BörüPad GTK4 v2.0 UI — translucent sidebar with connected active tab, floating 20px sheet,
//! line-number gutter, pure-Rust syntax highlighting, Turkish-insensitive Find & Replace,
//! interactive 3-mode Markdown preview with task toggling, smart debounced autosave,
//! closed-tab undo, drag-and-drop open, external file change watcher, and Focus Mode.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::helpers::{copy_text_to_clipboard, send_text_to_borudrop, send_to_borudrop};
use boru_ui_rs::tokens::get_active_theme;
use boru_ui_rs::BoruWindowShell;
use chrono::Local;
use gtk4::gdk::{self, Key, ModifierType};
use gtk4::gio;
use gtk4::glib;
use gtk4::pango::{EllipsizeMode, Style as PangoStyle};
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Application, Box as GtkBox, Button, CheckButton, CssProvider, DrawingArea,
    DropTarget, Entry, EventControllerKey, FileDialog, Grid, Label, ListBox, ListBoxRow,
    Orientation, Paned, PolicyType, Revealer, RevealerTransitionType, Scale, ScrolledWindow,
    SelectionMode, Separator, TextBuffer, TextTag, TextView, WrapMode,
};

use crate::markdown::{
    export_markdown_to_html, parse_markdown, spans_to_pango, toggle_task_on_line, MdBlock,
};
use crate::search::{contains_tr_query, find_all_matches, replace_all, SearchMatch, SearchOptions};
use crate::session::{
    read_file_fingerprint, save_document_to_disk, Document, PadSessionStore, SavePrefs,
};
use crate::syntax::{detect_language, palette_color_for_token, tokenize, Language, TokenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarFilter {
    All,
    Pinned,
    Drafts,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewMode {
    Edit,
    Split,
    Preview,
}

struct AppState {
    store: PadSessionStore,
    docs: Vec<Document>,
    active_idx: usize,
    closed_stack: Vec<Document>,
    recent_files: Vec<PathBuf>,

    sidebar_filter: SidebarFilter,
    sidebar_query: String,
    view_mode: ViewMode,
    font_size: f64,
    word_wrap: bool,
    show_line_numbers: bool,
    fmt_bar_visible: bool,
    fmt_user_override: Option<bool>,
    find_visible: bool,
    replace_visible: bool,
    focus_mode: bool,

    // Search state
    search_opts: SearchOptions,
    search_matches: Vec<SearchMatch>,
    active_match_idx: Option<usize>,

    // Runtime guards & debouncing
    loading_buffer: bool,
    session_dirty: bool,
    autosave_gen: u64,
    refresh_gen: u64,
    scroll_sync_guard: bool,
    last_theme_mode: String,
    last_tab_sig: String,
}

#[derive(Clone)]
struct UiRefs {
    shell: BoruWindowShell,
    state: Rc<RefCell<AppState>>,
    editor_css: CssProvider,

    sidebar: GtkBox,
    nav_all: Button,
    nav_pinned: Button,
    nav_drafts: Button,
    nav_files: Button,
    cnt_all: Label,
    cnt_pinned: Label,
    cnt_drafts: Label,
    cnt_files: Label,
    sidebar_search: Entry,
    sidebar_list: ListBox,
    recent_box: GtkBox,

    tab_strip: GtkBox,
    btn_reopen: Button,
    mode_edit: Button,
    mode_split: Button,
    mode_preview: Button,

    btn_fmt_toggle: Button,
    btn_wrap_toggle: Button,
    btn_ln_toggle: Button,
    btn_focus_toggle: Button,
    font_scale: Scale,
    font_lbl: Label,
    font_guard: Rc<Cell<bool>>,

    fmt_revealer: Revealer,
    find_revealer: Revealer,
    find_entry: Entry,
    lbl_match_count: Label,
    btn_opt_tr: Button,
    btn_opt_case: Button,
    btn_opt_regex: Button,
    replace_row: GtkBox,
    replace_entry: Entry,

    reload_revealer: Revealer,
    lbl_reload_msg: Label,

    paned: Paned,
    editor_wrap: GtkBox,
    gutter: DrawingArea,
    editor_scroll: ScrolledWindow,
    text_view: TextView,
    buffer: TextBuffer,
    preview_scroll: ScrolledWindow,
    preview_box: GtkBox,

    lbl_cursor: Label,
    lbl_stats: Label,
    lbl_lang: Label,
    lbl_save_state: Label,

    // Syntax & search tags
    tag_active_line: TextTag,
    tag_match: TextTag,
    tag_match_active: TextTag,
    syntax_tags: Vec<(TokenKind, TextTag)>,
}

impl UiRefs {
    fn active_doc_lang(&self) -> Language {
        let st = self.state.borrow();
        let Some(doc) = st.docs.get(st.active_idx) else {
            return Language::Markdown;
        };
        detect_language(doc.file_path.as_deref(), &doc.title, &doc.content)
    }

    fn apply_editor_font(&self, pt: f64) {
        let clamped = pt.clamp(10.0, 28.0);
        let css = format!(
            "textview.boru-pad-editor, textview.boru-pad-editor text {{ font-size: {clamped:.0}pt; line-height: 1.45; }}"
        );
        self.editor_css.load_from_string(&css);
        self.font_lbl.set_label(&format!("{clamped:.0}pt"));
        self.gutter.queue_draw();
    }

    fn apply_theme_to_tags(&self, mode: &str) {
        let dark = mode == "dark";
        for (kind, tag) in &self.syntax_tags {
            let color = palette_color_for_token(*kind, dark);
            tag.set_foreground(Some(color));
            match kind {
                TokenKind::Heading | TokenKind::Bold => tag.set_weight(700),
                TokenKind::Italic => tag.set_style(PangoStyle::Italic),
                _ => {}
            }
        }
        let line_bg = if dark { "#3F464B" } else { "#EFE3D3" };
        let match_bg = if dark { "#574931" } else { "#EBD3A7" };
        let active_bg = if dark { "#8C5A2B" } else { "#D9A76A" };
        let active_fg = if dark { "#F2E6D8" } else { "#2B3033" };
        self.tag_active_line.set_background(Some(line_bg));
        self.tag_match.set_background(Some(match_bg));
        self.tag_match_active.set_background(Some(active_bg));
        self.tag_match_active.set_foreground(Some(active_fg));
        self.gutter.queue_draw();
    }

    fn sync_active_from_buffer(&self) {
        let (s, e) = self.buffer.bounds();
        let text = self.buffer.text(&s, &e, true).to_string();
        let mut st = self.state.borrow_mut();
        let idx = st.active_idx;
        if let Some(doc) = st.docs.get_mut(idx) {
            doc.content = text;
        }
    }

    fn load_active_into_editor(&self) {
        let (title, path_opt, content, ext_changed, lang, fmt_override) = {
            let mut st = self.state.borrow_mut();
            st.loading_buffer = true;
            let idx = st.active_idx.min(st.docs.len().saturating_sub(1));
            st.active_idx = idx;
            let doc = &st.docs[idx];
            let lang = detect_language(doc.file_path.as_deref(), &doc.title, &doc.content);
            (
                doc.title.clone(),
                doc.file_path.clone(),
                doc.content.clone(),
                doc.external_changed,
                lang,
                st.fmt_user_override,
            )
        };

        self.buffer.set_text(&content);
        let start = self.buffer.start_iter();
        self.buffer.place_cursor(&start);
        self.state.borrow_mut().loading_buffer = false;

        let subtitle = path_opt
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| title.clone());
        self.shell.set_header_title("Pad", &subtitle);
        self.lbl_lang.set_label(lang.label());
        self.reload_revealer.set_reveal_child(ext_changed);
        if ext_changed {
            self.lbl_reload_msg
                .set_label(&format!("“{title}” diskte dışarıdan değiştirildi."));
        }

        // Auto-show formatting bar for Markdown/drafts unless user explicitly toggled it
        let show_fmt = fmt_override.unwrap_or(lang.is_markdown());
        self.state.borrow_mut().fmt_bar_visible = show_fmt;
        self.fmt_revealer.set_reveal_child(show_fmt);
        if show_fmt {
            self.btn_fmt_toggle.add_css_class("boru-seg-btn-active");
        } else {
            self.btn_fmt_toggle.remove_css_class("boru-seg-btn-active");
        }

        self.rebuild_tabs(true);
        self.rebuild_sidebar_list();
        self.update_stats_and_cursor();
        self.run_syntax_highlight();
        self.update_active_line_highlight();
        if self.state.borrow().find_visible {
            self.rerun_search(false);
        }
        if self.state.borrow().view_mode != ViewMode::Edit {
            self.render_markdown_preview();
        }
        self.gutter.queue_draw();
    }

    fn tab_signature(&self) -> String {
        let st = self.state.borrow();
        let mut s = format!("{}:{}", st.active_idx, st.closed_stack.len());
        for d in &st.docs {
            s.push('|');
            s.push_str(&d.id);
            s.push(':');
            s.push_str(&d.title);
            s.push(if d.dirty { '1' } else { '0' });
            s.push(if d.pinned { 'P' } else { '-' });
            s.push(if d.external_changed { '!' } else { '.' });
        }
        s
    }

    fn rebuild_tabs(&self, force: bool) {
        let sig = self.tab_signature();
        if !force && self.state.borrow().last_tab_sig == sig {
            return;
        }
        self.state.borrow_mut().last_tab_sig = sig;

        while let Some(c) = self.tab_strip.first_child() {
            self.tab_strip.remove(&c);
        }
        let (items, active_idx, can_reopen) = {
            let st = self.state.borrow();
            let list: Vec<(usize, String, bool, bool)> = st
                .docs
                .iter()
                .enumerate()
                .map(|(i, d)| (i, d.title.clone(), d.dirty, d.pinned))
                .collect();
            (list, st.active_idx, !st.closed_stack.is_empty())
        };
        self.btn_reopen.set_sensitive(can_reopen);

        for (idx, title, dirty, pinned) in items {
            let chip = GtkBox::new(Orientation::Horizontal, 2);
            chip.add_css_class(if idx == active_idx {
                "boru-files-tab-chip-active"
            } else {
                "boru-files-tab-chip"
            });
            let pin = if pinned { "★ " } else { "" };
            let dot = if dirty { " •" } else { "" };
            let btn = Button::with_label(&format!("{pin}{title}{dot}"));
            btn.add_css_class("boru-btn-flat");
            let u = self.clone();
            btn.connect_clicked(move |_| u.switch_doc(idx));
            let close_b = Button::with_label("×");
            close_b.add_css_class("boru-btn-flat");
            close_b.set_tooltip_text(Some("Sekmeyi kapat (Ctrl+W)"));
            let u2 = self.clone();
            close_b.connect_clicked(move |_| u2.close_doc(idx));
            chip.append(&btn);
            chip.append(&close_b);
            self.tab_strip.append(&chip);
        }
    }

    fn rebuild_sidebar_list(&self) {
        let (filter, query, active_idx, all_n, pin_n, dr_n, fl_n, entries, recents) = {
            let st = self.state.borrow();
            let all_n = st.docs.len();
            let pin_n = st.docs.iter().filter(|d| d.pinned).count();
            let dr_n = st.docs.iter().filter(|d| d.is_draft()).count();
            let fl_n = st.docs.iter().filter(|d| !d.is_draft()).count();
            let q = st.sidebar_query.clone();

            let mut list: Vec<(usize, String, String, bool, bool, String)> = st
                .docs
                .iter()
                .enumerate()
                .filter(|(_, d)| match st.sidebar_filter {
                    SidebarFilter::All => true,
                    SidebarFilter::Pinned => d.pinned,
                    SidebarFilter::Drafts => d.is_draft(),
                    SidebarFilter::Files => !d.is_draft(),
                })
                .filter(|(_, d)| {
                    q.trim().is_empty()
                        || contains_tr_query(&d.title, &q)
                        || contains_tr_query(&d.content, &q)
                })
                .map(|(i, d)| {
                    let lang = detect_language(d.file_path.as_deref(), &d.title, &d.content);
                    let snippet = d
                        .content
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("Boş not")
                        .chars()
                        .take(38)
                        .collect::<String>();
                    (i, d.title.clone(), snippet, d.dirty, d.pinned, lang.label().to_string())
                })
                .collect();
            // Show pinned documents first inside sidebar
            list.sort_by(|a, b| b.4.cmp(&a.4).then_with(|| a.0.cmp(&b.0)));
            (
                st.sidebar_filter,
                q,
                st.active_idx,
                all_n,
                pin_n,
                dr_n,
                fl_n,
                list,
                st.recent_files.iter().take(6).cloned().collect::<Vec<_>>(),
            )
        };
        let _ = query;

        self.cnt_all.set_label(&all_n.to_string());
        self.cnt_pinned.set_label(&pin_n.to_string());
        self.cnt_drafts.set_label(&dr_n.to_string());
        self.cnt_files.set_label(&fl_n.to_string());

        for (btn, active) in [
            (&self.nav_all, filter == SidebarFilter::All),
            (&self.nav_pinned, filter == SidebarFilter::Pinned),
            (&self.nav_drafts, filter == SidebarFilter::Drafts),
            (&self.nav_files, filter == SidebarFilter::Files),
        ] {
            if active {
                btn.add_css_class("boru-nav-item-active");
            } else {
                btn.remove_css_class("boru-nav-item-active");
            }
        }

        while let Some(c) = self.sidebar_list.first_child() {
            self.sidebar_list.remove(&c);
        }
        if entries.is_empty() {
            let empty = Label::new(Some("Eşleşen not yok"));
            empty.add_css_class("boru-caption");
            empty.set_margin_top(12);
            empty.set_margin_bottom(12);
            let row = ListBoxRow::new();
            row.set_selectable(false);
            row.set_child(Some(&empty));
            self.sidebar_list.append(&row);
        } else {
            for (idx, title, snippet, dirty, pinned, lang_lbl) in entries {
                let row = ListBoxRow::new();
                row.add_css_class("boru-pad-sidebar-doc");
                if idx == active_idx {
                    row.add_css_class("boru-pad-sidebar-doc-active");
                }
                let outer = GtkBox::new(Orientation::Vertical, 3);
                let top = GtkBox::new(Orientation::Horizontal, 4);
                let dot = if dirty { " •" } else { "" };
                let tl = Label::new(Some(&format!("{title}{dot}")));
                tl.set_xalign(0.0);
                tl.set_hexpand(true);
                tl.set_ellipsize(EllipsizeMode::End);
                if idx == active_idx {
                    tl.add_css_class("boru-heading");
                }
                let pin_btn = Button::with_label(if pinned { "★" } else { "☆" });
                pin_btn.add_css_class("boru-pad-mini");
                pin_btn.set_tooltip_text(Some(if pinned { "Sabitlemeyi kaldır" } else { "Sabitle" }));
                let u_pin = self.clone();
                pin_btn.connect_clicked(move |_| u_pin.toggle_pin(idx));
                top.append(&tl);
                top.append(&pin_btn);

                let bot = GtkBox::new(Orientation::Horizontal, 6);
                let sn = Label::new(Some(&snippet));
                sn.add_css_class("boru-caption");
                sn.set_xalign(0.0);
                sn.set_hexpand(true);
                sn.set_ellipsize(EllipsizeMode::End);
                let lb = Label::new(Some(&lang_lbl));
                lb.add_css_class("boru-badge");
                bot.append(&sn);
                bot.append(&lb);

                outer.append(&top);
                outer.append(&bot);
                row.set_child(Some(&outer));

                let click = gtk4::GestureClick::new();
                let u_sw = self.clone();
                click.connect_released(move |_, _, _, _| {
                    u_sw.switch_doc(idx);
                });
                outer.add_controller(click);
                self.sidebar_list.append(&row);
            }
        }

        while let Some(c) = self.recent_box.first_child() {
            self.recent_box.remove(&c);
        }
        for rp in recents {
            let name = rp
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let b = Button::with_label(&name);
            b.add_css_class("boru-btn-flat");
            if let Some(l) = b.child().and_then(|c| c.downcast::<Label>().ok()) {
                l.set_xalign(0.0);
                l.set_ellipsize(EllipsizeMode::Middle);
            }
            b.set_tooltip_text(Some(&rp.display().to_string()));
            let u = self.clone();
            b.connect_clicked(move |_| u.open_path(&rp));
            self.recent_box.append(&b);
        }
    }

    fn new_doc(&self) {
        self.sync_active_from_buffer();
        {
            let mut st = self.state.borrow_mut();
            let n = st.docs.len() + 1;
            st.docs.push(Document::new_draft(format!("Not {n}"), String::new()));
            st.active_idx = st.docs.len() - 1;
            st.session_dirty = true;
        }
        self.load_active_into_editor();
        self.schedule_autosave();
    }

    fn switch_doc(&self, idx: usize) {
        let cur = self.state.borrow().active_idx;
        let len = self.state.borrow().docs.len();
        if idx == cur || idx >= len {
            return;
        }
        self.sync_active_from_buffer();
        self.state.borrow_mut().active_idx = idx;
        self.load_active_into_editor();
        self.schedule_autosave();
    }

    fn toggle_pin(&self, idx: usize) {
        {
            let mut st = self.state.borrow_mut();
            if let Some(d) = st.docs.get_mut(idx) {
                d.pinned = !d.pinned;
                st.session_dirty = true;
            }
        }
        self.rebuild_tabs(true);
        self.rebuild_sidebar_list();
        self.schedule_autosave();
    }

    fn close_doc(&self, idx: usize) {
        self.sync_active_from_buffer();
        let closed_title = {
            let mut st = self.state.borrow_mut();
            if idx >= st.docs.len() {
                return;
            }
            let removed = st.docs.remove(idx);
            let title = removed.title.clone();
            st.closed_stack.push(removed);
            if st.closed_stack.len() > 20 {
                st.closed_stack.remove(0);
            }
            if st.docs.is_empty() {
                st.docs.push(Document::new_draft("Not 1".into(), String::new()));
                st.active_idx = 0;
            } else if st.active_idx >= st.docs.len() {
                st.active_idx = st.docs.len() - 1;
            }
            st.session_dirty = true;
            title
        };
        self.load_active_into_editor();
        self.schedule_autosave();
        self.shell.show_toast(
            &format!("“{closed_title}” kapatıldı (Geri Al: Ctrl+Shift+T)."),
            "warn",
        );
    }

    fn reopen_closed_doc(&self) {
        self.sync_active_from_buffer();
        let ok = {
            let mut st = self.state.borrow_mut();
            if let Some(doc) = st.closed_stack.pop() {
                st.docs.push(doc);
                st.active_idx = st.docs.len() - 1;
                st.session_dirty = true;
                true
            } else {
                false
            }
        };
        if ok {
            self.load_active_into_editor();
            self.schedule_autosave();
            self.shell.show_toast("Kapatılan sekme geri getirildi.", "ok");
        }
    }

    fn open_path(&self, path: &Path) {
        self.sync_active_from_buffer();
        let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        // Deduplicate already-open files by focusing existing tab
        let existing = {
            let st = self.state.borrow();
            st.docs.iter().position(|d| {
                d.file_path
                    .as_ref()
                    .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == target)
                    .unwrap_or(false)
            })
        };
        if let Some(idx) = existing {
            self.switch_doc(idx);
            self.shell.show_toast("Açık sekmeye geçildi.", "info");
            return;
        }
        match Document::from_file(path) {
            Ok(doc) => {
                {
                    let mut st = self.state.borrow_mut();
                    st.docs.push(doc);
                    st.active_idx = st.docs.len() - 1;
                    st.recent_files.retain(|r| r != path);
                    st.recent_files.insert(0, path.to_path_buf());
                    st.recent_files.truncate(20);
                    st.session_dirty = true;
                }
                self.load_active_into_editor();
                self.schedule_autosave();
            }
            Err(e) => self.shell.show_toast(&e, "danger"),
        }
    }

    fn save_current(&self, save_as: bool) {
        self.sync_active_from_buffer();
        let (path_opt, title, content) = {
            let st = self.state.borrow();
            let d = &st.docs[st.active_idx];
            (d.file_path.clone(), d.title.clone(), d.content.clone())
        };
        if let Some(fp) = path_opt {
            if !save_as {
                match save_document_to_disk(&fp, &content) {
                    Ok((mt, sz)) => {
                        {
                            let mut st = self.state.borrow_mut();
                            let idx = st.active_idx;
                            if let Some(d) = st.docs.get_mut(idx) {
                                d.dirty = false;
                                d.disk_mtime_nanos = Some(mt);
                                d.disk_size = Some(sz);
                                d.external_changed = false;
                            }
                            st.session_dirty = true;
                        }
                        self.reload_revealer.set_reveal_child(false);
                        self.rebuild_tabs(true);
                        self.rebuild_sidebar_list();
                        self.schedule_autosave();
                        self.shell.show_toast(
                            &format!("Kaydedildi: {}", fp.file_name().and_then(|s| s.to_str()).unwrap_or("")),
                            "ok",
                        );
                    }
                    Err(e) => self.shell.show_toast(&e, "danger"),
                }
                return;
            }
        }

        let initial_name = if title.contains('.') {
            title
        } else {
            format!("{title}.md")
        };
        let dlg = FileDialog::builder()
            .title("Dosyayı Kaydet")
            .initial_name(&initial_name)
            .build();
        let ui = self.clone();
        dlg.save(Some(&self.shell.window), gio::Cancellable::NONE, move |res| {
            if let Ok(file) = res {
                if let Some(dest) = file.path() {
                    let cur_content = {
                        let st = ui.state.borrow();
                        st.docs[st.active_idx].content.clone()
                    };
                    match save_document_to_disk(&dest, &cur_content) {
                        Ok((mt, sz)) => {
                            let name = dest
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("dosya")
                                .to_string();
                            {
                                let mut st = ui.state.borrow_mut();
                                let idx = st.active_idx;
                                if let Some(d) = st.docs.get_mut(idx) {
                                    d.file_path = Some(dest.clone());
                                    d.title = name.clone();
                                    d.dirty = false;
                                    d.disk_mtime_nanos = Some(mt);
                                    d.disk_size = Some(sz);
                                    d.external_changed = false;
                                }
                                st.recent_files.retain(|r| r != &dest);
                                st.recent_files.insert(0, dest.clone());
                                st.recent_files.truncate(20);
                                st.session_dirty = true;
                            }
                            ui.shell.set_header_title("Pad", &dest.display().to_string());
                            ui.lbl_lang.set_label(ui.active_doc_lang().label());
                            ui.reload_revealer.set_reveal_child(false);
                            ui.rebuild_tabs(true);
                            ui.rebuild_sidebar_list();
                            ui.run_syntax_highlight();
                            ui.schedule_autosave();
                            ui.shell.show_toast(&format!("Kaydedildi: {name}"), "ok");
                        }
                        Err(e) => ui.shell.show_toast(&e, "danger"),
                    }
                }
            }
        });
    }

    fn export_html(&self) {
        self.sync_active_from_buffer();
        let (title, content) = {
            let st = self.state.borrow();
            let d = &st.docs[st.active_idx];
            (d.title.clone(), d.content.clone())
        };
        let dark = get_active_theme() == "dark";
        let html_doc = export_markdown_to_html(&title, &content, dark);
        let stem = title.rsplit_once('.').map(|(a, _)| a).unwrap_or(&title);
        let dlg = FileDialog::builder()
            .title("HTML Olarak Dışa Aktar")
            .initial_name(format!("{stem}.html"))
            .build();
        let ui = self.clone();
        dlg.save(Some(&self.shell.window), gio::Cancellable::NONE, move |res| {
            if let Ok(file) = res {
                if let Some(dest) = file.path() {
                    match save_document_to_disk(&dest, &html_doc) {
                        Ok(_) => ui.shell.show_toast("HTML dışa aktarıldı.", "ok"),
                        Err(e) => ui.shell.show_toast(&e, "danger"),
                    }
                }
            }
        });
    }

    fn schedule_autosave(&self) {
        let gen = {
            let mut st = self.state.borrow_mut();
            st.autosave_gen = st.autosave_gen.wrapping_add(1);
            st.autosave_gen
        };
        let ui = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(600), move || {
            let should = {
                let st = ui.state.borrow();
                st.autosave_gen == gen && st.session_dirty
            };
            if !should {
                return;
            }
            ui.flush_session_now();
        });
    }

    fn flush_session_now(&self) {
        self.sync_active_from_buffer();
        let res = {
            let mut st = self.state.borrow_mut();
            let prefs = SavePrefs {
                font_size: st.font_size,
                word_wrap: st.word_wrap,
                show_line_numbers: st.show_line_numbers,
            };
            let active = st.active_idx;
            let docs = st.docs.clone();
            let recents = st.recent_files.clone();
            let r = st.store.save_session(&docs, active, &recents, &prefs);
            if r.is_ok() {
                st.session_dirty = false;
            }
            r
        };
        if res.is_ok() {
            let now = Local::now().format("%H:%M:%S");
            self.lbl_save_state
                .set_label(&format!("Taslak güncel • {now}"));
        }
    }

    fn schedule_edit_refresh(&self) {
        let gen = {
            let mut st = self.state.borrow_mut();
            st.refresh_gen = st.refresh_gen.wrapping_add(1);
            st.refresh_gen
        };
        let ui = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(120), move || {
            if ui.state.borrow().refresh_gen != gen {
                return;
            }
            ui.run_syntax_highlight();
            if ui.state.borrow().find_visible {
                ui.rerun_search(false);
            }
            if ui.state.borrow().view_mode != ViewMode::Edit {
                ui.render_markdown_preview();
            }
            ui.rebuild_sidebar_list();
            ui.gutter.queue_draw();
        });
    }

    fn update_stats_and_cursor(&self) {
        let (s, e) = self.buffer.bounds();
        let text = self.buffer.text(&s, &e, true).to_string();
        let lines = if text.is_empty() { 0 } else { text.matches('\n').count() + 1 };
        let words = text.split_whitespace().count();
        let chars = text.chars().count();
        self.lbl_stats
            .set_label(&format!("{lines} satır • {words} kelime • {chars} karakter"));

        let ins = self.buffer.iter_at_mark(&self.buffer.get_insert());
        let ln = ins.line() + 1;
        let col = ins.line_offset() + 1;
        self.lbl_cursor.set_label(&format!("Satır {ln}, Sütun {col}"));
    }

    fn update_active_line_highlight(&self) {
        let (s, e) = self.buffer.bounds();
        self.buffer.remove_tag(&self.tag_active_line, &s, &e);
        let mut ls = self.buffer.iter_at_mark(&self.buffer.get_insert());
        ls.set_line_offset(0);
        let mut le = ls;
        if !le.ends_line() {
            le.forward_to_line_end();
        }
        le.forward_char();
        self.buffer.apply_tag(&self.tag_active_line, &ls, &le);
        self.gutter.queue_draw();
    }

    fn run_syntax_highlight(&self) {
        let (s, e) = self.buffer.bounds();
        for (_, tag) in &self.syntax_tags {
            self.buffer.remove_tag(tag, &s, &e);
        }
        let lang = self.active_doc_lang();
        let text = self.buffer.text(&s, &e, true).to_string();
        let spans = tokenize(&text, lang);
        for sp in spans {
            if let Some((_, tag)) = self.syntax_tags.iter().find(|(k, _)| *k == sp.kind) {
                let it_s = self.buffer.iter_at_offset(sp.char_start as i32);
                let it_e = self.buffer.iter_at_offset(sp.char_end as i32);
                self.buffer.apply_tag(tag, &it_s, &it_e);
            }
        }
    }

    fn set_view_mode(&self, mode: ViewMode) {
        self.state.borrow_mut().view_mode = mode;
        for (btn, active) in [
            (&self.mode_edit, mode == ViewMode::Edit),
            (&self.mode_split, mode == ViewMode::Split),
            (&self.mode_preview, mode == ViewMode::Preview),
        ] {
            if active {
                btn.add_css_class("boru-seg-btn-active");
            } else {
                btn.remove_css_class("boru-seg-btn-active");
            }
        }
        match mode {
            ViewMode::Edit => {
                self.editor_wrap.set_visible(true);
                self.preview_scroll.set_visible(false);
            }
            ViewMode::Split => {
                self.editor_wrap.set_visible(true);
                self.preview_scroll.set_visible(true);
                self.render_markdown_preview();
                let w = self.paned.width();
                self.paned.set_position(if w > 200 { w / 2 } else { 460 });
            }
            ViewMode::Preview => {
                self.editor_wrap.set_visible(false);
                self.preview_scroll.set_visible(true);
                self.render_markdown_preview();
            }
        }
    }

    fn render_markdown_preview(&self) {
        while let Some(c) = self.preview_box.first_child() {
            self.preview_box.remove(&c);
        }
        let (s, e) = self.buffer.bounds();
        let src = self.buffer.text(&s, &e, true).to_string();
        let blocks = parse_markdown(&src);
        if blocks.is_empty() {
            let empty = Label::new(Some("Markdown önizleme burada canlı güncellenir."));
            empty.add_css_class("boru-caption");
            empty.set_xalign(0.0);
            self.preview_box.append(&empty);
            return;
        }

        for blk in blocks {
            match blk {
                MdBlock::Hr => {
                    let sep = Separator::new(Orientation::Horizontal);
                    sep.set_margin_top(6);
                    sep.set_margin_bottom(6);
                    self.preview_box.append(&sep);
                }
                MdBlock::Heading { level, spans } => {
                    let lbl = Label::new(None);
                    lbl.set_xalign(0.0);
                    lbl.set_wrap(true);
                    lbl.set_selectable(true);
                    lbl.set_markup(&spans_to_pango(&spans));
                    lbl.add_css_class(if level == 1 { "boru-display" } else { "boru-heading" });
                    lbl.set_margin_top(if level == 1 { 6 } else { 10 });
                    self.preview_box.append(&lbl);
                }
                MdBlock::Paragraph { spans } => {
                    let lbl = Label::new(None);
                    lbl.set_xalign(0.0);
                    lbl.set_wrap(true);
                    lbl.set_selectable(true);
                    lbl.set_markup(&spans_to_pango(&spans));
                    self.preview_box.append(&lbl);
                }
                MdBlock::BlockQuote { spans } => {
                    let lbl = Label::new(None);
                    lbl.set_xalign(0.0);
                    lbl.set_wrap(true);
                    lbl.set_selectable(true);
                    lbl.add_css_class("boru-pad-quote");
                    lbl.set_markup(&spans_to_pango(&spans));
                    self.preview_box.append(&lbl);
                }
                MdBlock::CodeBlock { lang, code } => {
                    let wrap = GtkBox::new(Orientation::Vertical, 6);
                    wrap.add_css_class("boru-pad-code-block");
                    let hdr = GtkBox::new(Orientation::Horizontal, 6);
                    let badge = Label::new(Some(if lang.is_empty() { "kod" } else { &lang }));
                    badge.add_css_class("boru-badge");
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    let copy_b = Button::with_label("Kopyala");
                    copy_b.add_css_class("boru-pad-mini");
                    let code_c = code.clone();
                    let sh = self.shell.clone();
                    copy_b.connect_clicked(move |_| {
                        if copy_text_to_clipboard(&code_c) {
                            sh.show_toast("Kod panoya kopyalandı.", "ok");
                        } else {
                            sh.show_toast("wl-copy bulunamadı.", "warn");
                        }
                    });
                    hdr.append(&badge);
                    hdr.append(&sp);
                    hdr.append(&copy_b);

                    let cl = Label::new(Some(&code));
                    cl.add_css_class("boru-mono");
                    cl.set_xalign(0.0);
                    cl.set_wrap(true);
                    cl.set_selectable(true);
                    wrap.append(&hdr);
                    wrap.append(&cl);
                    self.preview_box.append(&wrap);
                }
                MdBlock::ListItem {
                    ordered,
                    number,
                    indent,
                    task,
                    line_idx,
                    spans,
                } => {
                    let row = GtkBox::new(Orientation::Horizontal, 6);
                    row.set_margin_start((indent * 20) as i32);
                    if let Some(done) = task {
                        let chk = CheckButton::new();
                        chk.add_css_class("boru-pad-check");
                        chk.set_active(done);
                        chk.set_valign(Align::Center);
                        let u = self.clone();
                        chk.connect_toggled(move |b| {
                            u.toggle_preview_task(line_idx, b.is_active());
                        });
                        let lbl = Label::new(None);
                        lbl.set_xalign(0.0);
                        lbl.set_wrap(true);
                        lbl.set_hexpand(true);
                        lbl.set_selectable(true);
                        let mk = spans_to_pango(&spans);
                        if done {
                            lbl.set_markup(&format!("<s>{mk}</s>"));
                            lbl.add_css_class("boru-muted");
                        } else {
                            lbl.set_markup(&mk);
                        }
                        row.append(&chk);
                        row.append(&lbl);
                    } else {
                        let prefix = if ordered {
                            format!("{number}.")
                        } else {
                            "•".into()
                        };
                        let pl = Label::new(Some(&prefix));
                        pl.add_css_class("boru-mono");
                        pl.add_css_class("boru-muted");
                        pl.set_valign(Align::Start);
                        let lbl = Label::new(None);
                        lbl.set_xalign(0.0);
                        lbl.set_wrap(true);
                        lbl.set_hexpand(true);
                        lbl.set_selectable(true);
                        lbl.set_markup(&spans_to_pango(&spans));
                        row.append(&pl);
                        row.append(&lbl);
                    }
                    self.preview_box.append(&row);
                }
                MdBlock::Table { headers, rows } => {
                    let grid = Grid::new();
                    grid.set_column_spacing(6);
                    grid.set_row_spacing(6);
                    grid.set_margin_top(6);
                    grid.set_margin_bottom(6);
                    for (ci, h_spans) in headers.iter().enumerate() {
                        let hl = Label::new(None);
                        hl.set_xalign(0.0);
                        hl.set_hexpand(true);
                        hl.set_wrap(true);
                        hl.add_css_class("boru-pad-th");
                        hl.set_markup(&spans_to_pango(h_spans));
                        grid.attach(&hl, ci as i32, 0, 1, 1);
                    }
                    for (ri, r_cells) in rows.iter().enumerate() {
                        for (ci, c_spans) in r_cells.iter().enumerate() {
                            let cl = Label::new(None);
                            cl.set_xalign(0.0);
                            cl.set_hexpand(true);
                            cl.set_wrap(true);
                            cl.add_css_class("boru-pad-td");
                            cl.set_markup(&spans_to_pango(c_spans));
                            grid.attach(&cl, ci as i32, (ri + 1) as i32, 1, 1);
                        }
                    }
                    self.preview_box.append(&grid);
                }
            }
        }
    }

    fn toggle_preview_task(&self, line_idx: usize, checked: bool) {
        let (s, e) = self.buffer.bounds();
        let src = self.buffer.text(&s, &e, true).to_string();
        if let Some(updated) = toggle_task_on_line(&src, line_idx, checked) {
            let cur_off = self.buffer.iter_at_mark(&self.buffer.get_insert()).offset();
            self.buffer.set_text(&updated);
            let safe_off = cur_off.min(self.buffer.char_count());
            let it = self.buffer.iter_at_offset(safe_off);
            self.buffer.place_cursor(&it);
            self.render_markdown_preview();
        }
    }

    // ---- Search & Replace (Turkish-insensitive by default) ----

    fn open_find_bar(&self, show_replace: bool) {
        self.state.borrow_mut().find_visible = true;
        self.state.borrow_mut().replace_visible = show_replace;
        self.find_revealer.set_reveal_child(true);
        self.replace_row.set_visible(show_replace);

        // Pre-fill query with selected text if short
        if let Some((ss, se)) = self.buffer.selection_bounds() {
            let sel = self.buffer.text(&ss, &se, false).to_string();
            if !sel.is_empty() && !sel.contains('\n') && sel.chars().count() < 80 {
                self.find_entry.set_text(&sel);
            }
        }
        self.find_entry.grab_focus();
        self.rerun_search(false);
    }

    fn close_find_bar(&self) {
        self.state.borrow_mut().find_visible = false;
        self.find_revealer.set_reveal_child(false);
        let (s, e) = self.buffer.bounds();
        self.buffer.remove_tag(&self.tag_match, &s, &e);
        self.buffer.remove_tag(&self.tag_match_active, &s, &e);
        self.text_view.grab_focus();
    }

    fn rerun_search(&self, jump_to_first: bool) {
        let query = self.find_entry.text().to_string();
        let (s, e) = self.buffer.bounds();
        self.buffer.remove_tag(&self.tag_match, &s, &e);
        self.buffer.remove_tag(&self.tag_match_active, &s, &e);

        if query.is_empty() {
            self.state.borrow_mut().search_matches.clear();
            self.state.borrow_mut().active_match_idx = None;
            self.lbl_match_count.set_label("0 / 0");
            return;
        }

        let text = self.buffer.text(&s, &e, true).to_string();
        let opts = self.state.borrow().search_opts;
        match find_all_matches(&text, &query, opts) {
            Ok(matches) => {
                for m in &matches {
                    let ms = self.buffer.iter_at_offset(m.char_start as i32);
                    let me = self.buffer.iter_at_offset(m.char_end as i32);
                    self.buffer.apply_tag(&self.tag_match, &ms, &me);
                }
                let count = matches.len();
                let next_idx = if count == 0 {
                    None
                } else if jump_to_first {
                    Some(0)
                } else {
                    let cur = self.state.borrow().active_match_idx.unwrap_or(0);
                    Some(cur.min(count - 1))
                };
                self.state.borrow_mut().search_matches = matches;
                self.state.borrow_mut().active_match_idx = next_idx;
                self.highlight_active_match(jump_to_first);
            }
            Err(err) => {
                self.lbl_match_count.set_label("Hata");
                self.shell.show_toast(&err, "danger");
            }
        }
    }

    fn step_search(&self, delta: isize) {
        let len = self.state.borrow().search_matches.len();
        if len == 0 {
            self.rerun_search(true);
            return;
        }
        let next = {
            let cur = self.state.borrow().active_match_idx.unwrap_or(0) as isize;
            (cur + delta).rem_euclid(len as isize) as usize
        };
        self.state.borrow_mut().active_match_idx = Some(next);
        self.highlight_active_match(true);
    }

    fn highlight_active_match(&self, scroll: bool) {
        let (s, e) = self.buffer.bounds();
        self.buffer.remove_tag(&self.tag_match_active, &s, &e);
        let (total, idx_opt, m_opt) = {
            let st = self.state.borrow();
            let i = st.active_match_idx;
            let m = i.and_then(|idx| st.search_matches.get(idx).copied());
            (st.search_matches.len(), i, m)
        };
        if let (Some(idx), Some(m)) = (idx_opt, m_opt) {
            self.lbl_match_count
                .set_label(&format!("{} / {total}", idx + 1));
            let mut ms = self.buffer.iter_at_offset(m.char_start as i32);
            let me = self.buffer.iter_at_offset(m.char_end as i32);
            self.buffer.apply_tag(&self.tag_match_active, &ms, &me);
            if scroll {
                self.buffer.select_range(&ms, &me);
                self.text_view.scroll_to_iter(&mut ms, 0.2, false, 0.0, 0.0);
            }
        } else {
            self.lbl_match_count.set_label("0 / 0");
        }
    }

    fn replace_current(&self) {
        let m_opt = {
            let st = self.state.borrow();
            st.active_match_idx
                .and_then(|i| st.search_matches.get(i).copied())
        };
        let Some(m) = m_opt else {
            self.step_search(1);
            return;
        };
        let repl = self.replace_entry.text().to_string();
        let mut ms = self.buffer.iter_at_offset(m.char_start as i32);
        let mut me = self.buffer.iter_at_offset(m.char_end as i32);
        self.buffer.begin_user_action();
        self.buffer.delete(&mut ms, &mut me);
        self.buffer.insert(&mut ms, &repl);
        self.buffer.end_user_action();
        self.rerun_search(false);
    }

    fn replace_all_matches(&self) {
        let query = self.find_entry.text().to_string();
        let repl = self.replace_entry.text().to_string();
        let (s, e) = self.buffer.bounds();
        let src = self.buffer.text(&s, &e, true).to_string();
        let opts = self.state.borrow().search_opts;
        match replace_all(&src, &query, &repl, opts) {
            Ok((updated, count)) => {
                if count > 0 {
                    self.buffer.begin_user_action();
                    self.buffer.set_text(&updated);
                    self.buffer.end_user_action();
                    self.shell
                        .show_toast(&format!("{count} eşleşme değiştirildi."), "ok");
                } else {
                    self.shell.show_toast("Eşleşme bulunamadı.", "warn");
                }
                self.rerun_search(false);
            }
            Err(err) => self.shell.show_toast(&err, "danger"),
        }
    }

    // ---- Formatting helpers ----

    fn wrap_selection(&self, left: &str, right: &str, placeholder: &str) {
        self.buffer.begin_user_action();
        if let Some((mut ss, mut se)) = self.buffer.selection_bounds() {
            let sel = self.buffer.text(&ss, &se, false).to_string();
            let inserted = format!("{left}{sel}{right}");
            self.buffer.delete(&mut ss, &mut se);
            self.buffer.insert(&mut ss, &inserted);
        } else {
            let mut ins = self.buffer.iter_at_mark(&self.buffer.get_insert());
            let inserted = format!("{left}{placeholder}{right}");
            self.buffer.insert(&mut ins, &inserted);
        }
        self.buffer.end_user_action();
        self.text_view.grab_focus();
    }

    fn prefix_current_line(&self, prefix: &str) {
        self.buffer.begin_user_action();
        let mut ls = self.buffer.iter_at_mark(&self.buffer.get_insert());
        ls.set_line_offset(0);
        self.buffer.insert(&mut ls, prefix);
        self.buffer.end_user_action();
        self.text_view.grab_focus();
    }

    fn handle_smart_enter(&self) -> bool {
        let mut ins = self.buffer.iter_at_mark(&self.buffer.get_insert());
        let mut ls = ins;
        ls.set_line_offset(0);
        let before = self.buffer.text(&ls, &ins, false).to_string();
        let lead: String = before.chars().take_while(|&c| c == ' ' || c == '\t').collect();
        let rest = &before[lead.len()..];

        // Clear empty list/task marker on second Enter
        if matches!(rest, "- " | "* " | "+ " | "- [ ] " | "- [x] " | "- [X] ") {
            self.buffer.begin_user_action();
            self.buffer.delete(&mut ls, &mut ins);
            self.buffer.end_user_action();
            return true;
        }

        let cont = if rest.starts_with("- [ ] ") || rest.starts_with("- [x] ") || rest.starts_with("- [X] ") {
            format!("\n{lead}- [ ] ")
        } else if rest.starts_with("- ") {
            format!("\n{lead}- ")
        } else if rest.starts_with("* ") {
            format!("\n{lead}* ")
        } else if rest.starts_with("> ") {
            format!("\n{lead}> ")
        } else if let Some((digits, _)) = rest.split_once(". ") {
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                let next_n = digits.parse::<usize>().unwrap_or(1) + 1;
                format!("\n{lead}{next_n}. ")
            } else if !lead.is_empty() {
                format!("\n{lead}")
            } else {
                return false;
            }
        } else if !lead.is_empty() {
            format!("\n{lead}")
        } else {
            return false;
        };

        self.buffer.begin_user_action();
        self.buffer.insert_at_cursor(&cont);
        self.buffer.end_user_action();
        true
    }

    fn handle_indent(&self, unindent: bool) {
        let (mut ss, mut se) = self
            .buffer
            .selection_bounds()
            .unwrap_or_else(|| {
                let i = self.buffer.iter_at_mark(&self.buffer.get_insert());
                (i, i)
            });
        let start_line = ss.line();
        let end_line = se.line();
        self.buffer.begin_user_action();
        for ln in (start_line..=end_line).rev() {
            let Some(mut ls) = self.buffer.iter_at_line(ln) else {
                continue;
            };
            if unindent {
                let mut le = ls;
                let mut spaces = 0;
                for _ in 0..4 {
                    if le.char() == ' ' {
                        le.forward_char();
                        spaces += 1;
                    } else if spaces == 0 && le.char() == '\t' {
                        le.forward_char();
                        break;
                    } else {
                        break;
                    }
                }
                self.buffer.delete(&mut ls, &mut le);
            } else {
                self.buffer.insert(&mut ls, "  ");
            }
        }
        self.buffer.end_user_action();
        let _ = (&mut ss, &mut se);
    }

    fn toggle_focus_mode(&self) {
        let next = {
            let mut st = self.state.borrow_mut();
            st.focus_mode = !st.focus_mode;
            st.focus_mode
        };
        self.sidebar.set_visible(!next);
        if next {
            self.shell.window.fullscreen();
            self.btn_focus_toggle.add_css_class("boru-seg-btn-active");
        } else {
            self.shell.window.unfullscreen();
            self.btn_focus_toggle.remove_css_class("boru-seg-btn-active");
        }
    }
}

fn make_nav_item(title: &str) -> (Button, Label) {
    let btn = Button::new();
    btn.add_css_class("boru-nav-item");
    let row = GtkBox::new(Orientation::Horizontal, 8);
    let lbl = Label::new(Some(title));
    lbl.set_xalign(0.0);
    lbl.set_hexpand(true);
    let cnt = Label::new(Some("0"));
    cnt.add_css_class("boru-badge");
    row.append(&lbl);
    row.append(&cnt);
    btn.set_child(Some(&row));
    (btn, cnt)
}

pub fn build_and_present(app: &Application, initial_files: Vec<PathBuf>) {
    let mut store = PadSessionStore::new(None);
    let loaded = store.load_session();
    let mode_now = get_active_theme();

    let shell = BoruWindowShell::new(app, "Pad", "Otomatik Kayıtlı", 1240, 780, true);
    let editor_css = CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &editor_css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }

    let mut docs = loaded.docs;
    let mut active_idx = loaded.active_index;
    let mut recent_files = loaded.recent_files;

    for fp in initial_files {
        let canon = std::fs::canonicalize(&fp).unwrap_or_else(|_| fp.clone());
        if let Some(pos) = docs.iter().position(|d| {
            d.file_path
                .as_ref()
                .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canon)
                .unwrap_or(false)
        }) {
            active_idx = pos;
        } else if let Ok(doc) = Document::from_file(&fp) {
            docs.push(doc);
            active_idx = docs.len() - 1;
            recent_files.retain(|r| r != &fp);
            recent_files.insert(0, fp);
            recent_files.truncate(20);
        }
    }
    if docs.is_empty() {
        docs.push(Document::new_draft("Not 1".into(), String::new()));
        active_idx = 0;
    }

    let state = Rc::new(RefCell::new(AppState {
        store,
        docs,
        active_idx,
        closed_stack: Vec::new(),
        recent_files,
        sidebar_filter: SidebarFilter::All,
        sidebar_query: String::new(),
        view_mode: ViewMode::Edit,
        font_size: loaded.font_size,
        word_wrap: loaded.word_wrap,
        show_line_numbers: loaded.show_line_numbers,
        fmt_bar_visible: true,
        fmt_user_override: None,
        find_visible: false,
        replace_visible: false,
        focus_mode: false,
        search_opts: SearchOptions::default(),
        search_matches: Vec::new(),
        active_match_idx: None,
        loading_buffer: false,
        session_dirty: false,
        autosave_gen: 0,
        refresh_gen: 0,
        scroll_sync_guard: false,
        last_theme_mode: mode_now.clone(),
        last_tab_sig: String::new(),
    }));

    // Outer shell: translucent sidebar + floating 20px sheet
    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // ---- Sidebar ----
    let sidebar = GtkBox::new(Orientation::Vertical, 6);
    sidebar.add_css_class("boru-sidebar");
    sidebar.set_size_request(248, -1);

    let brand = Label::new(Some("BörüPad"));
    brand.add_css_class("boru-heading");
    brand.set_xalign(0.0);
    brand.set_margin_start(12);
    brand.set_margin_top(4);
    brand.set_margin_bottom(4);
    sidebar.append(&brand);

    let (nav_all, cnt_all) = make_nav_item("Tümü");
    let (nav_pinned, cnt_pinned) = make_nav_item("Sabitlenenler");
    let (nav_drafts, cnt_drafts) = make_nav_item("Taslaklar");
    let (nav_files, cnt_files) = make_nav_item("Dosyalar");
    for b in [&nav_all, &nav_pinned, &nav_drafts, &nav_files] {
        sidebar.append(b);
    }

    let sidebar_search = Entry::new();
    sidebar_search.add_css_class("boru-entry");
    sidebar_search.set_placeholder_text(Some("Notlarda ara (TR)…"));
    sidebar_search.set_margin_top(6);
    sidebar_search.set_margin_end(12);
    sidebar.append(&sidebar_search);

    let sb_actions = GtkBox::new(Orientation::Horizontal, 6);
    sb_actions.set_margin_end(12);
    let btn_sb_new = Button::with_label("+ Yeni");
    btn_sb_new.add_css_class("boru-btn-primary");
    btn_sb_new.set_hexpand(true);
    let btn_sb_open = Button::with_label("Aç…");
    sb_actions.append(&btn_sb_new);
    sb_actions.append(&btn_sb_open);
    sidebar.append(&sb_actions);

    let notes_lbl = Label::new(Some("NOTLAR & BELGELER"));
    notes_lbl.add_css_class("boru-section-label");
    notes_lbl.set_xalign(0.0);
    notes_lbl.set_margin_top(6);
    sidebar.append(&notes_lbl);

    let sb_scroll = ScrolledWindow::new();
    sb_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    sb_scroll.set_vexpand(true);
    sb_scroll.set_margin_end(10);
    let sidebar_list = ListBox::new();
    sidebar_list.set_selection_mode(SelectionMode::None);
    sb_scroll.set_child(Some(&sidebar_list));
    sidebar.append(&sb_scroll);

    let rec_lbl = Label::new(Some("SON DOSYALAR"));
    rec_lbl.add_css_class("boru-section-label");
    rec_lbl.set_xalign(0.0);
    sidebar.append(&rec_lbl);
    let recent_box = GtkBox::new(Orientation::Vertical, 2);
    recent_box.set_margin_end(12);
    sidebar.append(&recent_box);
    root.append(&sidebar);

    // ---- Floating 20px Sheet ----
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);

    // Row 1: Compact tab strip + 3-way view mode capsule selector
    let tabbar = GtkBox::new(Orientation::Horizontal, 8);
    tabbar.add_css_class("boru-pad-tabbar");
    let tab_scroll = ScrolledWindow::new();
    tab_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
    tab_scroll.set_hexpand(true);
    let tab_strip = GtkBox::new(Orientation::Horizontal, 4);
    tab_scroll.set_child(Some(&tab_strip));
    let btn_tab_new = Button::with_label("+");
    btn_tab_new.add_css_class("boru-btn");
    btn_tab_new.set_tooltip_text(Some("Yeni not (Ctrl+N)"));
    let btn_reopen = Button::with_label("Geri Al");
    btn_reopen.add_css_class("boru-btn");
    btn_reopen.set_tooltip_text(Some("Kapatılan sekmeyi geri aç (Ctrl+Shift+T)"));
    btn_reopen.set_sensitive(false);

    let mode_seg = GtkBox::new(Orientation::Horizontal, 2);
    mode_seg.add_css_class("boru-segmented");
    let mode_edit = Button::with_label("Düzenle");
    mode_edit.add_css_class("boru-seg-btn");
    mode_edit.add_css_class("boru-seg-btn-active");
    let mode_split = Button::with_label("Bölünmüş");
    mode_split.add_css_class("boru-seg-btn");
    let mode_preview = Button::with_label("Önizleme");
    mode_preview.add_css_class("boru-seg-btn");
    mode_seg.append(&mode_edit);
    mode_seg.append(&mode_split);
    mode_seg.append(&mode_preview);

    tabbar.append(&tab_scroll);
    tabbar.append(&btn_tab_new);
    tabbar.append(&btn_reopen);
    tabbar.append(&mode_seg);
    sheet.append(&tabbar);

    // Row 2: Actions, view toggles & 12px knobless font size slider
    let toolbar = GtkBox::new(Orientation::Horizontal, 6);
    toolbar.add_css_class("boru-pad-toolbar");
    let btn_open = Button::with_label("Aç");
    let btn_save = Button::with_label("Kaydet");
    btn_save.add_css_class("boru-btn-primary");
    let btn_save_as = Button::with_label("Farklı");
    let btn_html = Button::with_label("HTML");
    btn_html.set_tooltip_text(Some("HTML olarak dışa aktar"));
    let btn_drop = Button::with_label("BörüDrop");

    let tb_sp = GtkBox::new(Orientation::Horizontal, 0);
    tb_sp.set_hexpand(true);

    let btn_fmt_toggle = Button::with_label("Biçim");
    btn_fmt_toggle.add_css_class("boru-seg-btn");
    let btn_wrap_toggle = Button::with_label("Kaydır");
    btn_wrap_toggle.add_css_class("boru-seg-btn");
    if loaded.word_wrap {
        btn_wrap_toggle.add_css_class("boru-seg-btn-active");
    }
    let btn_ln_toggle = Button::with_label("Satır No");
    btn_ln_toggle.add_css_class("boru-seg-btn");
    if loaded.show_line_numbers {
        btn_ln_toggle.add_css_class("boru-seg-btn-active");
    }
    let btn_find_toggle = Button::with_label("Bul");
    btn_find_toggle.set_tooltip_text(Some("Türkçe duyarsız arama (Ctrl+F)"));
    let btn_focus_toggle = Button::with_label("Odak");
    btn_focus_toggle.add_css_class("boru-seg-btn");
    btn_focus_toggle.set_tooltip_text(Some("Odak modu (F11)"));

    let font_adj = Adjustment::new(loaded.font_size, 10.0, 28.0, 1.0, 2.0, 0.0);
    let font_scale = Scale::new(Orientation::Horizontal, Some(&font_adj));
    font_scale.set_draw_value(false);
    font_scale.set_size_request(100, 12);
    font_scale.set_valign(Align::Center);
    font_scale.set_tooltip_text(Some("Yazı boyutu (10–28pt)"));
    let font_lbl = Label::new(Some(&format!("{:.0}pt", loaded.font_size)));
    font_lbl.add_css_class("boru-mono");
    font_lbl.set_width_chars(4);
    font_lbl.set_xalign(1.0);

    for w in [
        btn_open.upcast_ref::<gtk4::Widget>(),
        btn_save.upcast_ref(),
        btn_save_as.upcast_ref(),
        btn_html.upcast_ref(),
        btn_drop.upcast_ref(),
        tb_sp.upcast_ref(),
        btn_fmt_toggle.upcast_ref(),
        btn_wrap_toggle.upcast_ref(),
        btn_ln_toggle.upcast_ref(),
        btn_find_toggle.upcast_ref(),
        btn_focus_toggle.upcast_ref(),
        font_scale.upcast_ref(),
        font_lbl.upcast_ref(),
    ] {
        toolbar.append(w);
    }
    sheet.append(&toolbar);

    // Row 3: Collapsible Markdown formatting bar
    let fmt_revealer = Revealer::new();
    fmt_revealer.set_transition_type(RevealerTransitionType::SlideDown);
    fmt_revealer.set_transition_duration(140);
    let fmt_bar = GtkBox::new(Orientation::Horizontal, 4);
    fmt_bar.add_css_class("boru-pad-fmtbar");
    let btn_f_bold = Button::with_label("B");
    let btn_f_ital = Button::with_label("I");
    let btn_f_h1 = Button::with_label("H1");
    let btn_f_h2 = Button::with_label("H2");
    let btn_f_code = Button::with_label("Kod");
    let btn_f_list = Button::with_label("• Liste");
    let btn_f_task = Button::with_label("☑ Görev");
    let btn_f_link = Button::with_label("Bağlantı");
    let btn_f_quote = Button::with_label("Alıntı");
    let btn_f_table = Button::with_label("Tablo");
    let btn_f_hr = Button::with_label("—");
    for b in [
        &btn_f_bold,
        &btn_f_ital,
        &btn_f_h1,
        &btn_f_h2,
        &btn_f_code,
        &btn_f_list,
        &btn_f_task,
        &btn_f_link,
        &btn_f_quote,
        &btn_f_table,
        &btn_f_hr,
    ] {
        b.add_css_class("boru-pad-mini");
        fmt_bar.append(b);
    }
    fmt_revealer.set_child(Some(&fmt_bar));
    sheet.append(&fmt_revealer);

    // Row 4: Collapsible Turkish-insensitive Find & Replace bar
    let find_revealer = Revealer::new();
    find_revealer.set_transition_type(RevealerTransitionType::SlideDown);
    find_revealer.set_transition_duration(140);
    let find_card = GtkBox::new(Orientation::Vertical, 6);
    find_card.add_css_class("boru-pad-findbar");

    let find_row = GtkBox::new(Orientation::Horizontal, 6);
    let find_entry = Entry::new();
    find_entry.add_css_class("boru-entry");
    find_entry.set_placeholder_text(Some("Bul (TR duyarsız: ı/i, ğ/g, ş/s, ü/u, ö/o, ç/c)…"));
    find_entry.set_hexpand(true);
    let lbl_match_count = Label::new(Some("0 / 0"));
    lbl_match_count.add_css_class("boru-mono");
    lbl_match_count.set_width_chars(7);
    let btn_find_prev = Button::with_label("◀");
    let btn_find_next = Button::with_label("▶");

    let opts_seg = GtkBox::new(Orientation::Horizontal, 2);
    opts_seg.add_css_class("boru-segmented");
    let btn_opt_tr = Button::with_label("TR");
    btn_opt_tr.add_css_class("boru-seg-btn");
    btn_opt_tr.add_css_class("boru-seg-btn-active");
    btn_opt_tr.set_tooltip_text(Some("Türkçe karakter duyarsızlığı"));
    let btn_opt_case = Button::with_label("Aa");
    btn_opt_case.add_css_class("boru-seg-btn");
    btn_opt_case.set_tooltip_text(Some("Büyük/küçük harf duyarlı"));
    let btn_opt_regex = Button::with_label(".*");
    btn_opt_regex.add_css_class("boru-seg-btn");
    btn_opt_regex.set_tooltip_text(Some("Düzenli ifade (Regex)"));
    opts_seg.append(&btn_opt_tr);
    opts_seg.append(&btn_opt_case);
    opts_seg.append(&btn_opt_regex);

    let btn_toggle_repl = Button::with_label("Değiştir");
    let btn_close_find = Button::with_label("×");
    btn_close_find.add_css_class("boru-btn-flat");
    for w in [
        find_entry.upcast_ref::<gtk4::Widget>(),
        lbl_match_count.upcast_ref(),
        btn_find_prev.upcast_ref(),
        btn_find_next.upcast_ref(),
        opts_seg.upcast_ref(),
        btn_toggle_repl.upcast_ref(),
        btn_close_find.upcast_ref(),
    ] {
        find_row.append(w);
    }

    let replace_row = GtkBox::new(Orientation::Horizontal, 6);
    replace_row.set_visible(false);
    let replace_entry = Entry::new();
    replace_entry.add_css_class("boru-entry");
    replace_entry.set_placeholder_text(Some("Bununla değiştir…"));
    replace_entry.set_hexpand(true);
    let btn_repl_one = Button::with_label("Değiştir");
    let btn_repl_all = Button::with_label("Tümünü Değiştir");
    btn_repl_all.add_css_class("boru-btn-primary");
    replace_row.append(&replace_entry);
    replace_row.append(&btn_repl_one);
    replace_row.append(&btn_repl_all);

    find_card.append(&find_row);
    find_card.append(&replace_row);
    find_revealer.set_child(Some(&find_card));
    sheet.append(&find_revealer);

    // Row 5: Collapsible external disk change banner
    let reload_revealer = Revealer::new();
    reload_revealer.set_transition_type(RevealerTransitionType::SlideDown);
    let reload_bar = GtkBox::new(Orientation::Horizontal, 8);
    reload_bar.add_css_class("boru-pad-reloadbar");
    let lbl_reload_msg = Label::new(Some("Bu dosya diskte dışarıdan değiştirildi."));
    lbl_reload_msg.set_xalign(0.0);
    lbl_reload_msg.set_hexpand(true);
    let btn_reload_disk = Button::with_label("Yeniden Yükle");
    btn_reload_disk.add_css_class("boru-btn-primary");
    let btn_dismiss_reload = Button::with_label("Yoksay");
    reload_bar.append(&lbl_reload_msg);
    reload_bar.append(&btn_reload_disk);
    reload_bar.append(&btn_dismiss_reload);
    reload_revealer.set_child(Some(&reload_bar));
    sheet.append(&reload_revealer);

    // Main split: Editor (with line-number gutter) + Markdown preview
    let paned = Paned::new(Orientation::Horizontal);
    paned.set_hexpand(true);
    paned.set_vexpand(true);

    let editor_wrap = GtkBox::new(Orientation::Horizontal, 0);
    editor_wrap.add_css_class("boru-pad-editor-wrap");
    editor_wrap.set_hexpand(true);
    editor_wrap.set_vexpand(true);

    let gutter = DrawingArea::new();
    gutter.set_content_width(48);
    gutter.set_visible(loaded.show_line_numbers);

    let editor_scroll = ScrolledWindow::new();
    editor_scroll.set_hexpand(true);
    editor_scroll.set_vexpand(true);
    let text_view = TextView::new();
    text_view.add_css_class("boru-pad-editor");
    text_view.add_css_class("boru-mono");
    text_view.set_monospace(true);
    text_view.set_wrap_mode(if loaded.word_wrap {
        WrapMode::WordChar
    } else {
        WrapMode::None
    });
    text_view.set_left_margin(12);
    text_view.set_right_margin(16);
    text_view.set_top_margin(12);
    text_view.set_bottom_margin(18);
    let buffer = text_view.buffer();
    editor_scroll.set_child(Some(&text_view));
    editor_wrap.append(&gutter);
    editor_wrap.append(&editor_scroll);
    paned.set_start_child(Some(&editor_wrap));

    let preview_scroll = ScrolledWindow::new();
    preview_scroll.set_hexpand(true);
    preview_scroll.set_vexpand(true);
    preview_scroll.set_visible(false);
    let preview_box = GtkBox::new(Orientation::Vertical, 8);
    preview_box.add_css_class("boru-pad-preview-wrap");
    preview_scroll.set_child(Some(&preview_box));
    paned.set_end_child(Some(&preview_scroll));
    sheet.append(&paned);
    root.append(&sheet);
    shell.set_body(&root);

    // Status bar
    let sb = GtkBox::new(Orientation::Horizontal, 14);
    let lbl_cursor = Label::new(Some("Satır 1, Sütun 1"));
    lbl_cursor.add_css_class("boru-mono");
    let lbl_stats = Label::new(Some("0 satır • 0 kelime • 0 karakter"));
    lbl_stats.add_css_class("boru-mono");
    lbl_stats.set_hexpand(true);
    lbl_stats.set_xalign(0.0);
    let lbl_lang = Label::new(Some("Markdown"));
    lbl_lang.add_css_class("boru-badge");
    let lbl_enc = Label::new(Some("UTF-8"));
    lbl_enc.add_css_class("boru-badge");
    let lbl_save_state = Label::new(Some("Akıllı taslak koruması aktif"));
    lbl_save_state.add_css_class("boru-caption");
    for w in [
        lbl_cursor.upcast_ref::<gtk4::Widget>(),
        lbl_stats.upcast_ref(),
        lbl_lang.upcast_ref(),
        lbl_enc.upcast_ref(),
        lbl_save_state.upcast_ref(),
    ] {
        sb.append(w);
    }
    shell.set_statusbar(Some(&sb));

    // Create text tags
    let tag_active_line = buffer.create_tag(Some("active-line"), &[]).unwrap();
    let tag_match = buffer.create_tag(Some("search-match"), &[]).unwrap();
    let tag_match_active = buffer.create_tag(Some("search-active"), &[]).unwrap();
    let kinds = [
        TokenKind::Keyword,
        TokenKind::StringLit,
        TokenKind::Comment,
        TokenKind::Number,
        TokenKind::Heading,
        TokenKind::Bold,
        TokenKind::Italic,
        TokenKind::Code,
        TokenKind::Link,
        TokenKind::Key,
    ];
    let syntax_tags: Vec<(TokenKind, TextTag)> = kinds
        .iter()
        .map(|&k| (k, buffer.create_tag(None, &[]).unwrap()))
        .collect();

    let ui = UiRefs {
        shell: shell.clone(),
        state,
        editor_css,
        sidebar,
        nav_all,
        nav_pinned,
        nav_drafts,
        nav_files,
        cnt_all,
        cnt_pinned,
        cnt_drafts,
        cnt_files,
        sidebar_search,
        sidebar_list,
        recent_box,
        tab_strip,
        btn_reopen,
        mode_edit,
        mode_split,
        mode_preview,
        btn_fmt_toggle,
        btn_wrap_toggle,
        btn_ln_toggle,
        btn_focus_toggle,
        font_scale,
        font_lbl,
        font_guard: Rc::new(Cell::new(false)),
        fmt_revealer,
        find_revealer,
        find_entry,
        lbl_match_count,
        btn_opt_tr,
        btn_opt_case,
        btn_opt_regex,
        replace_row,
        replace_entry,
        reload_revealer,
        lbl_reload_msg,
        paned,
        editor_wrap,
        gutter,
        editor_scroll,
        text_view,
        buffer,
        preview_scroll,
        preview_box,
        lbl_cursor,
        lbl_stats,
        lbl_lang,
        lbl_save_state,
        tag_active_line,
        tag_match,
        tag_match_active,
        syntax_tags,
    };

    ui.apply_editor_font(loaded.font_size);
    ui.apply_theme_to_tags(&mode_now);

    // Line-number gutter draw function (pixel-exact alignment via TextView::line_yrange)
    {
        let u = ui.clone();
        ui.gutter.set_draw_func(move |_da, cr, width, height| {
            let dark = get_active_theme() == "dark";
            let bg = if dark { (0.192, 0.216, 0.231) } else { (0.910, 0.855, 0.788) };
            let fg_norm = if dark { (0.741, 0.702, 0.655) } else { (0.361, 0.388, 0.408) };
            let fg_act = if dark { (0.949, 0.902, 0.847) } else { (0.169, 0.188, 0.200) };

            cr.set_source_rgb(bg.0, bg.1, bg.2);
            cr.rectangle(0.0, 0.0, width as f64, height as f64);
            let _ = cr.fill();

            let font_sz = (u.state.borrow().font_size * 0.88).clamp(9.0, 22.0);
            cr.select_font_face("JetBrains Mono", gtk4::cairo::FontSlant::Normal, gtk4::cairo::FontWeight::Normal);
            cr.set_font_size(font_sz);

            let vscroll = u.editor_scroll.vadjustment().value();
            let active_line = u.buffer.iter_at_mark(&u.buffer.get_insert()).line();
            let (mut iter, _) = u.text_view.line_at_y(vscroll as i32);
            let max_y = vscroll as i32 + height + 64;

            loop {
                let (y, line_h) = u.text_view.line_yrange(&iter);
                let draw_y = (y as f64) - vscroll + ((line_h as f64) * 0.72);
                if iter.line() == active_line {
                    cr.set_source_rgb(fg_act.0, fg_act.1, fg_act.2);
                } else {
                    cr.set_source_rgb(fg_norm.0, fg_norm.1, fg_norm.2);
                }
                let num = format!("{:>3}", iter.line() + 1);
                cr.move_to(6.0, draw_y);
                let _ = cr.show_text(&num);

                if y > max_y || !iter.forward_line() {
                    break;
                }
            }
        });
    }

    // ---- Signal Wiring ----
    { let u = ui.clone(); ui.nav_all.connect_clicked(move |_| { u.state.borrow_mut().sidebar_filter = SidebarFilter::All; u.rebuild_sidebar_list(); }); }
    { let u = ui.clone(); ui.nav_pinned.connect_clicked(move |_| { u.state.borrow_mut().sidebar_filter = SidebarFilter::Pinned; u.rebuild_sidebar_list(); }); }
    { let u = ui.clone(); ui.nav_drafts.connect_clicked(move |_| { u.state.borrow_mut().sidebar_filter = SidebarFilter::Drafts; u.rebuild_sidebar_list(); }); }
    { let u = ui.clone(); ui.nav_files.connect_clicked(move |_| { u.state.borrow_mut().sidebar_filter = SidebarFilter::Files; u.rebuild_sidebar_list(); }); }
    {
        let u = ui.clone();
        ui.sidebar_search.connect_changed(move |e| {
            u.state.borrow_mut().sidebar_query = e.text().to_string();
            u.rebuild_sidebar_list();
        });
    }

    let open_dlg = {
        let u = ui.clone();
        Rc::new(move || {
            let dlg = FileDialog::builder().title("Dosya Aç").build();
            let u2 = u.clone();
            dlg.open(Some(&u.shell.window), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(p) = file.path() {
                        u2.open_path(&p);
                    }
                }
            });
        })
    };
    { let u = ui.clone(); btn_sb_new.connect_clicked(move |_| u.new_doc()); }
    { let u = ui.clone(); btn_tab_new.connect_clicked(move |_| u.new_doc()); }
    { let f = open_dlg.clone(); btn_sb_open.connect_clicked(move |_| f()); }
    { let f = open_dlg.clone(); btn_open.connect_clicked(move |_| f()); }
    { let u = ui.clone(); ui.btn_reopen.connect_clicked(move |_| u.reopen_closed_doc()); }

    { let u = ui.clone(); ui.mode_edit.connect_clicked(move |_| u.set_view_mode(ViewMode::Edit)); }
    { let u = ui.clone(); ui.mode_split.connect_clicked(move |_| u.set_view_mode(ViewMode::Split)); }
    { let u = ui.clone(); ui.mode_preview.connect_clicked(move |_| u.set_view_mode(ViewMode::Preview)); }

    { let u = ui.clone(); btn_save.connect_clicked(move |_| u.save_current(false)); }
    { let u = ui.clone(); btn_save_as.connect_clicked(move |_| u.save_current(true)); }
    { let u = ui.clone(); btn_html.connect_clicked(move |_| u.export_html()); }
    {
        let u = ui.clone();
        btn_drop.connect_clicked(move |_| {
            u.sync_active_from_buffer();
            let (fp, dirty, content) = {
                let st = u.state.borrow();
                let d = &st.docs[st.active_idx];
                (d.file_path.clone(), d.dirty, d.content.clone())
            };
            let res = if let Some(p) = fp.filter(|p| !dirty && p.is_file()) {
                send_to_borudrop(&[p], "boru-pad")
            } else {
                let snippet: String = content.chars().take(4096).collect();
                send_text_to_borudrop(&snippet, "boru-pad")
            };
            match res {
                Ok(m) => u.shell.show_toast(&m, "ok"),
                Err(e) => u.shell.show_toast(&e, "danger"),
            }
        });
    }

    // View toggles & 12px knobless font slider
    {
        let u = ui.clone();
        ui.btn_fmt_toggle.connect_clicked(move |_| {
            let next = !u.state.borrow().fmt_bar_visible;
            u.state.borrow_mut().fmt_bar_visible = next;
            u.state.borrow_mut().fmt_user_override = Some(next);
            u.fmt_revealer.set_reveal_child(next);
            if next {
                u.btn_fmt_toggle.add_css_class("boru-seg-btn-active");
            } else {
                u.btn_fmt_toggle.remove_css_class("boru-seg-btn-active");
            }
        });
    }
    {
        let u = ui.clone();
        ui.btn_wrap_toggle.connect_clicked(move |_| {
            let next = {
                let mut st = u.state.borrow_mut();
                st.word_wrap = !st.word_wrap;
                st.session_dirty = true;
                st.word_wrap
            };
            u.text_view.set_wrap_mode(if next {
                WrapMode::WordChar
            } else {
                WrapMode::None
            });
            if next {
                u.btn_wrap_toggle.add_css_class("boru-seg-btn-active");
            } else {
                u.btn_wrap_toggle.remove_css_class("boru-seg-btn-active");
            }
            u.schedule_autosave();
        });
    }
    {
        let u = ui.clone();
        ui.btn_ln_toggle.connect_clicked(move |_| {
            let next = {
                let mut st = u.state.borrow_mut();
                st.show_line_numbers = !st.show_line_numbers;
                st.session_dirty = true;
                st.show_line_numbers
            };
            u.gutter.set_visible(next);
            if next {
                u.btn_ln_toggle.add_css_class("boru-seg-btn-active");
            } else {
                u.btn_ln_toggle.remove_css_class("boru-seg-btn-active");
            }
            u.schedule_autosave();
        });
    }
    { let u = ui.clone(); btn_find_toggle.connect_clicked(move |_| u.open_find_bar(false)); }
    { let u = ui.clone(); ui.btn_focus_toggle.connect_clicked(move |_| u.toggle_focus_mode()); }
    {
        let u = ui.clone();
        ui.font_scale.connect_value_changed(move |sc| {
            if u.font_guard.get() {
                return;
            }
            let sz = sc.value().round().clamp(10.0, 28.0);
            {
                let mut st = u.state.borrow_mut();
                st.font_size = sz;
                st.session_dirty = true;
            }
            u.apply_editor_font(sz);
            u.schedule_autosave();
        });
    }

    // Formatting actions
    { let u = ui.clone(); btn_f_bold.connect_clicked(move |_| u.wrap_selection("**", "**", "kalın")); }
    { let u = ui.clone(); btn_f_ital.connect_clicked(move |_| u.wrap_selection("*", "*", "italik")); }
    { let u = ui.clone(); btn_f_h1.connect_clicked(move |_| u.prefix_current_line("# ")); }
    { let u = ui.clone(); btn_f_h2.connect_clicked(move |_| u.prefix_current_line("## ")); }
    { let u = ui.clone(); btn_f_code.connect_clicked(move |_| u.wrap_selection("`", "`", "kod")); }
    { let u = ui.clone(); btn_f_list.connect_clicked(move |_| u.prefix_current_line("- ")); }
    { let u = ui.clone(); btn_f_task.connect_clicked(move |_| u.prefix_current_line("- [ ] ")); }
    { let u = ui.clone(); btn_f_link.connect_clicked(move |_| u.wrap_selection("[", "](https://)", "bağlantı")); }
    { let u = ui.clone(); btn_f_quote.connect_clicked(move |_| u.prefix_current_line("> ")); }
    {
        let u = ui.clone();
        btn_f_table.connect_clicked(move |_| {
            u.buffer.begin_user_action();
            u.buffer.insert_at_cursor("\n| Başlık 1 | Başlık 2 |\n| --- | --- |\n| Değer 1 | Değer 2 |\n");
            u.buffer.end_user_action();
            u.text_view.grab_focus();
        });
    }
    {
        let u = ui.clone();
        btn_f_hr.connect_clicked(move |_| {
            u.buffer.begin_user_action();
            u.buffer.insert_at_cursor("\n---\n");
            u.buffer.end_user_action();
            u.text_view.grab_focus();
        });
    }

    // Find & Replace wiring
    { let u = ui.clone(); ui.find_entry.connect_changed(move |_| u.rerun_search(true)); }
    { let u = ui.clone(); ui.find_entry.connect_activate(move |_| u.step_search(1)); }
    { let u = ui.clone(); btn_find_prev.connect_clicked(move |_| u.step_search(-1)); }
    { let u = ui.clone(); btn_find_next.connect_clicked(move |_| u.step_search(1)); }
    {
        let u = ui.clone();
        ui.btn_opt_tr.connect_clicked(move |_| {
            let next = {
                let mut st = u.state.borrow_mut();
                st.search_opts.tr_insensitive = !st.search_opts.tr_insensitive;
                st.search_opts.tr_insensitive
            };
            if next { u.btn_opt_tr.add_css_class("boru-seg-btn-active"); } else { u.btn_opt_tr.remove_css_class("boru-seg-btn-active"); }
            u.rerun_search(true);
        });
    }
    {
        let u = ui.clone();
        ui.btn_opt_case.connect_clicked(move |_| {
            let next = {
                let mut st = u.state.borrow_mut();
                st.search_opts.case_sensitive = !st.search_opts.case_sensitive;
                st.search_opts.case_sensitive
            };
            if next { u.btn_opt_case.add_css_class("boru-seg-btn-active"); } else { u.btn_opt_case.remove_css_class("boru-seg-btn-active"); }
            u.rerun_search(true);
        });
    }
    {
        let u = ui.clone();
        ui.btn_opt_regex.connect_clicked(move |_| {
            let next = {
                let mut st = u.state.borrow_mut();
                st.search_opts.use_regex = !st.search_opts.use_regex;
                st.search_opts.use_regex
            };
            if next { u.btn_opt_regex.add_css_class("boru-seg-btn-active"); } else { u.btn_opt_regex.remove_css_class("boru-seg-btn-active"); }
            u.rerun_search(true);
        });
    }
    {
        let u = ui.clone();
        btn_toggle_repl.connect_clicked(move |_| {
            let next = !u.state.borrow().replace_visible;
            u.state.borrow_mut().replace_visible = next;
            u.replace_row.set_visible(next);
        });
    }
    { let u = ui.clone(); btn_close_find.connect_clicked(move |_| u.close_find_bar()); }
    { let u = ui.clone(); btn_repl_one.connect_clicked(move |_| u.replace_current()); }
    { let u = ui.clone(); btn_repl_all.connect_clicked(move |_| u.replace_all_matches()); }

    // External change reload / dismiss
    {
        let u = ui.clone();
        btn_reload_disk.connect_clicked(move |_| {
            let fp_opt = {
                let st = u.state.borrow();
                st.docs[st.active_idx].file_path.clone()
            };
            if let Some(fp) = fp_opt {
                if let Ok(reloaded) = Document::from_file(&fp) {
                    {
                        let mut st = u.state.borrow_mut();
                        let idx = st.active_idx;
                        let pinned = st.docs[idx].pinned;
                        let id = st.docs[idx].id.clone();
                        st.docs[idx] = reloaded;
                        st.docs[idx].id = id;
                        st.docs[idx].pinned = pinned;
                        st.session_dirty = true;
                    }
                    u.load_active_into_editor();
                    u.shell.show_toast("Dosya diskten yeniden yüklendi.", "ok");
                }
            }
        });
    }
    {
        let u = ui.clone();
        btn_dismiss_reload.connect_clicked(move |_| {
            {
                let mut st = u.state.borrow_mut();
                let idx = st.active_idx;
                if let Some(d) = st.docs.get_mut(idx) {
                    d.external_changed = false;
                    if let Some(fp) = d.file_path.as_deref().and_then(read_file_fingerprint) {
                        d.disk_mtime_nanos = Some(fp.0);
                        d.disk_size = Some(fp.1);
                    }
                }
            }
            u.reload_revealer.set_reveal_child(false);
            u.rebuild_tabs(true);
        });
    }

    // Buffer change & cursor tracking
    {
        let u = ui.clone();
        ui.buffer.connect_changed(move |_| {
            if u.state.borrow().loading_buffer {
                return;
            }
            let was_dirty = {
                let mut st = u.state.borrow_mut();
                let idx = st.active_idx;
                let prev = st.docs[idx].dirty;
                st.docs[idx].dirty = true;
                st.session_dirty = true;
                prev
            };
            if !was_dirty {
                u.rebuild_tabs(false);
            }
            u.update_stats_and_cursor();
            u.schedule_edit_refresh();
            u.schedule_autosave();
        });
    }
    {
        let u = ui.clone();
        ui.buffer.connect_mark_set(move |_, _, mark| {
            if mark.name().as_deref() == Some("insert") {
                u.update_stats_and_cursor();
                u.update_active_line_highlight();
            }
        });
    }

    // Scroll sync (editor -> gutter redraw + preview ratio in Split mode)
    {
        let u = ui.clone();
        ui.editor_scroll.vadjustment().connect_value_changed(move |adj| {
            u.gutter.queue_draw();
            if u.state.borrow().view_mode != ViewMode::Split || u.state.borrow().scroll_sync_guard {
                return;
            }
            let max_src = (adj.upper() - adj.page_size()).max(1.0);
            let ratio = (adj.value() / max_src).clamp(0.0, 1.0);
            let p_adj = u.preview_scroll.vadjustment();
            let max_dst = (p_adj.upper() - p_adj.page_size()).max(0.0);
            u.state.borrow_mut().scroll_sync_guard = true;
            p_adj.set_value(ratio * max_dst);
            u.state.borrow_mut().scroll_sync_guard = false;
        });
    }

    // Drag & Drop file open
    {
        let drop = DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let u = ui.clone();
        drop.connect_drop(move |_, val, _, _| {
            if let Ok(fl) = val.get::<gdk::FileList>() {
                let mut opened = false;
                for f in fl.files() {
                    if let Some(p) = f.path() {
                        if p.is_file() {
                            u.open_path(&p);
                            opened = true;
                        }
                    }
                }
                return opened;
            }
            false
        });
        root.add_controller(drop);
    }

    // Smart Enter & Tab/Shift+Tab inside editor TextView
    {
        let tv_key = EventControllerKey::new();
        let u = ui.clone();
        tv_key.connect_key_pressed(move |_, key, _, mods| {
            let shift = mods.contains(ModifierType::SHIFT_MASK);
            let ctrl = mods.contains(ModifierType::CONTROL_MASK);
            if !ctrl
                && !shift
                && matches!(key, Key::Return | Key::KP_Enter)
                && u.handle_smart_enter()
            {
                return glib::Propagation::Stop;
            }
            if !ctrl && (key == Key::Tab || key == Key::ISO_Left_Tab) {
                let has_sel = u.buffer.selection_bounds().is_some();
                if has_sel || shift || key == Key::ISO_Left_Tab {
                    u.handle_indent(shift || key == Key::ISO_Left_Tab);
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        ui.text_view.add_controller(tv_key);
    }

    // Global keyboard shortcuts
    {
        let key_ctrl = EventControllerKey::new();
        let u = ui.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, mods| {
            let ctrl = mods.contains(ModifierType::CONTROL_MASK);
            let shift = mods.contains(ModifierType::SHIFT_MASK);
            match key {
                Key::F11 => { u.toggle_focus_mode(); glib::Propagation::Stop }
                Key::Escape => {
                    if u.state.borrow().find_visible {
                        u.close_find_bar();
                        glib::Propagation::Stop
                    } else if u.state.borrow().focus_mode {
                        u.toggle_focus_mode();
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
                Key::n | Key::N if ctrl => { u.new_doc(); glib::Propagation::Stop }
                Key::o | Key::O if ctrl => { open_dlg(); glib::Propagation::Stop }
                Key::s | Key::S if ctrl => { u.save_current(shift); glib::Propagation::Stop }
                Key::w | Key::W if ctrl => { let i = u.state.borrow().active_idx; u.close_doc(i); glib::Propagation::Stop }
                Key::t | Key::T if ctrl && shift => { u.reopen_closed_doc(); glib::Propagation::Stop }
                Key::f | Key::F if ctrl => { u.open_find_bar(false); glib::Propagation::Stop }
                Key::h | Key::H if ctrl => { u.open_find_bar(true); glib::Propagation::Stop }
                Key::m | Key::M if ctrl => {
                    let next = match u.state.borrow().view_mode {
                        ViewMode::Edit => ViewMode::Split,
                        ViewMode::Split => ViewMode::Preview,
                        ViewMode::Preview => ViewMode::Edit,
                    };
                    u.set_view_mode(next);
                    glib::Propagation::Stop
                }
                Key::b | Key::B if ctrl => { u.wrap_selection("**", "**", "kalın"); glib::Propagation::Stop }
                Key::i | Key::I if ctrl => { u.wrap_selection("*", "*", "italik"); glib::Propagation::Stop }
                Key::k | Key::K if ctrl => { u.wrap_selection("[", "](https://)", "bağlantı"); glib::Propagation::Stop }
                Key::plus | Key::equal | Key::KP_Add if ctrl => {
                    let next = (u.state.borrow().font_size + 1.0).clamp(10.0, 28.0);
                    u.font_guard.set(true);
                    u.font_scale.set_value(next);
                    u.font_guard.set(false);
                    u.state.borrow_mut().font_size = next;
                    u.state.borrow_mut().session_dirty = true;
                    u.apply_editor_font(next);
                    u.schedule_autosave();
                    glib::Propagation::Stop
                }
                Key::minus | Key::KP_Subtract if ctrl => {
                    let next = (u.state.borrow().font_size - 1.0).clamp(10.0, 28.0);
                    u.font_guard.set(true);
                    u.font_scale.set_value(next);
                    u.font_guard.set(false);
                    u.state.borrow_mut().font_size = next;
                    u.state.borrow_mut().session_dirty = true;
                    u.apply_editor_font(next);
                    u.schedule_autosave();
                    glib::Propagation::Stop
                }
                Key::_0 | Key::KP_0 if ctrl => {
                    u.font_guard.set(true);
                    u.font_scale.set_value(13.0);
                    u.font_guard.set(false);
                    u.state.borrow_mut().font_size = 13.0;
                    u.state.borrow_mut().session_dirty = true;
                    u.apply_editor_font(13.0);
                    u.schedule_autosave();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        shell.window.add_controller(key_ctrl);
    }

    // Periodic theme sync & external disk change monitor (2s)
    {
        let u = ui.clone();
        glib::timeout_add_local(Duration::from_secs(2), move || {
            let cur_mode = get_active_theme();
            if cur_mode != u.state.borrow().last_theme_mode {
                u.state.borrow_mut().last_theme_mode = cur_mode.clone();
                u.apply_theme_to_tags(&cur_mode);
            }
            let mut active_flagged = false;
            {
                let mut st = u.state.borrow_mut();
                let active_idx = st.active_idx;
                for (i, d) in st.docs.iter_mut().enumerate() {
                    if let Some(fp) = d.file_path.as_deref() {
                        if let Some((mt, sz)) = read_file_fingerprint(fp) {
                            if let (Some(old_m), Some(old_s)) = (d.disk_mtime_nanos, d.disk_size) {
                                if (mt != old_m || sz != old_s) && !d.external_changed {
                                    d.external_changed = true;
                                    if i == active_idx {
                                        active_flagged = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if active_flagged {
                let title = u.state.borrow().docs[u.state.borrow().active_idx].title.clone();
                u.lbl_reload_msg
                    .set_label(&format!("“{title}” diskte dışarıdan değiştirildi."));
                u.reload_revealer.set_reveal_child(true);
                u.rebuild_tabs(true);
            }
            glib::ControlFlow::Continue
        });
    }

    // Flush unsaved draft changes on close
    {
        let u = ui.clone();
        shell.window.connect_close_request(move |_| {
            u.flush_session_now();
            glib::Propagation::Proceed
        });
    }

    ui.load_active_into_editor();
    shell.present();
}
