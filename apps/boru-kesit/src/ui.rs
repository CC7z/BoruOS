//! Börü OS v2.0 GTK4 UI for BörüKesit:
//! Wayfire multi-protocol capture, async countdown, full Cairo annotation editor,
//! focused HEX/RGB 10x magnifier color picker with persistent swatches, gallery, and BörüDrop control.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use boru_ui_rs::{
    copy_text_to_clipboard, format_bytes, send_text_to_borudrop, send_to_borudrop, spawn_detached,
    BoruWindowShell, ThemeController,
};
use gtk4::cairo;
use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, Button, ContentFit, DrawingArea, Entry, EventControllerKey,
    EventControllerMotion, FileDialog, GestureDrag, Label, Orientation, Picture,
    PolicyType, PropagationPhase, Revealer, RevealerTransitionType, Scale, ScrolledWindow, Stack,
    Switch,
};
use image::RgbaImage;

use crate::capture::{
    capture_screenshot, copy_image_to_clipboard, list_recent_screenshots, pick_screen_color,
    save_rgba_image, unique_screenshot_path, CaptureMode, ColorPickResult,
};
use crate::config::{
    load_config, save_config, screenshots_dir, ColorSample, KesitConfig, OutputFormat,
};
use crate::editor::{
    bake_image, draw_annotations_cairo, rgba_to_cairo_argb32, Annotation, EditorDoc, StrokeColor,
    ToolKind, PRESET_COLORS,
};
use crate::wayfire_ipc::detect_active_protocol_label;

enum CaptureMsg {
    ScreenshotDone(Result<(PathBuf, RgbaImage), String>),
    ColorDone(Result<ColorPickResult, String>),
}

#[derive(Clone, Copy, Debug)]
struct ViewTransform {
    scale: f64,
    ox: f64,
    oy: f64,
    img_w: f64,
    img_h: f64,
}

impl ViewTransform {
    fn compute(area_w: f64, area_h: f64, img_w: u32, img_h: u32) -> Self {
        let iw = (img_w.max(1)) as f64;
        let ih = (img_h.max(1)) as f64;
        let pad = 16.0;
        let avail_w = (area_w - pad * 2.0).max(1.0);
        let avail_h = (area_h - pad * 2.0).max(1.0);
        let scale = (avail_w / iw).min(avail_h / ih).min(4.0);
        let draw_w = iw * scale;
        let draw_h = ih * scale;
        Self {
            scale,
            ox: (area_w - draw_w) / 2.0,
            oy: (area_h - draw_h) / 2.0,
            img_w: iw,
            img_h: ih,
        }
    }

    fn widget_to_img(&self, wx: f64, wy: f64) -> (f64, f64) {
        (
            ((wx - self.ox) / self.scale).clamp(0.0, self.img_w),
            ((wy - self.oy) / self.scale).clamp(0.0, self.img_h),
        )
    }
}

struct KesitState {
    shell: BoruWindowShell,
    _theme: ThemeController,
    config: KesitConfig,
    active_nav: String,

    // Capture & countdown
    countdown_gen: u64,
    countdown_rem: u32,
    busy_capture: bool,

    // Editor state
    doc: Option<EditorDoc>,
    cached_base_bgra: Option<(Vec<u8>, u32, u32)>,
    current_path: Option<PathBuf>,
    last_transform: ViewTransform,
    active_tool: ToolKind,
    active_color: StrokeColor,
    stroke_width: f64,
    drag_start: Option<(f64, f64)>,
    drag_cur: Option<(f64, f64)>,
    freehand_pts: Vec<(f64, f64)>,
    pending_crop: Option<(f64, f64, f64, f64)>,
    hover_img_pos: Option<(i32, i32)>,

    // Color picker state
    current_color: ColorSample,
    current_patch: Option<RgbaImage>,

    // Widgets
    nav_buttons: Vec<(String, Button)>,
    stack: Stack,
    countdown_rev: Revealer,
    countdown_lbl: Label,
    canvas: DrawingArea,
    empty_rev: Revealer,
    text_rev: Revealer,
    text_entry: Entry,
    crop_rev: Revealer,
    btn_copy_img: Button,
    btn_save: Button,
    btn_save_as: Button,
    btn_open_kg: Button,
    btn_drop_img: Button,
    btn_drop_color: Button,
    swatch_area: DrawingArea,
    loupe_area: DrawingArea,
    hex_lbl: Label,
    rgb_lbl: Label,
    hist_box: GtkBox,
    gallery_box: GtkBox,
    save_dir_lbl: Label,
}

impl KesitState {
    fn sync_actions(&self) {
        let has_doc = self.doc.is_some();
        let drop_on = self.config.borudrop_enabled;
        self.btn_copy_img.set_sensitive(has_doc);
        self.btn_save.set_sensitive(has_doc);
        self.btn_save_as.set_sensitive(has_doc);
        self.btn_open_kg.set_sensitive(has_doc);
        self.btn_drop_img.set_visible(drop_on);
        self.btn_drop_img.set_sensitive(drop_on && has_doc);
        self.btn_drop_color.set_visible(drop_on);
        self.btn_drop_color.set_sensitive(drop_on);
        self.empty_rev.set_reveal_child(!has_doc);
    }

    fn set_document(&mut self, img: RgbaImage, path: Option<PathBuf>) {
        let bgra = rgba_to_cairo_argb32(&img);
        self.cached_base_bgra = Some((bgra, img.width(), img.height()));
        self.doc = Some(EditorDoc::new(img));
        self.current_path = path;
        self.pending_crop = None;
        self.crop_rev.set_reveal_child(false);
        self.sync_actions();
        self.canvas.queue_draw();
    }

    fn refresh_cached_base(&mut self) {
        if let Some(ref doc) = self.doc {
            let bgra = rgba_to_cairo_argb32(&doc.base);
            self.cached_base_bgra = Some((bgra, doc.base.width(), doc.base.height()));
        } else {
            self.cached_base_bgra = None;
        }
    }

    fn set_color(&mut self, sample: ColorSample, patch: Option<RgbaImage>, persist: bool) {
        self.hex_lbl.set_label(&sample.hex);
        self.rgb_lbl.set_label(&sample.rgb);
        self.current_color = sample.clone();
        if patch.is_some() {
            self.current_patch = patch;
        }
        if persist {
            self.config.push_color(sample);
            let _ = save_config(&self.config);
        }
        self.swatch_area.queue_draw();
        self.loupe_area.queue_draw();
    }
}

pub fn launch_window(app: &Application, initial_image: Option<PathBuf>) {
    let theme = ThemeController::install();
    let config = load_config();
    let shell = BoruWindowShell::new(
        app,
        "Kesit",
        "Wayfire • Yakalama, Düzenleme & Renk Seçici",
        1220,
        740,
        true,
    );

    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // ---- LEFT TRANSLUCENT SIDEBAR ----
    let sidebar = GtkBox::new(Orientation::Vertical, 6);
    sidebar.add_css_class("boru-sidebar");
    sidebar.set_size_request(248, -1);
    sidebar.set_vexpand(true);

    sidebar.append(&section_lbl("MODÜLLER"));
    let mut nav_buttons = Vec::new();
    for (id, label) in [
        ("editor", "Yakala & Düzenle"),
        ("picker", "Renk Seçici"),
        ("gallery", "Kesit Galerisi"),
        ("settings", "Ayarlar"),
    ] {
        let b = Button::with_label(label);
        b.add_css_class("boru-nav-item");
        if id == "editor" {
            b.add_css_class("boru-nav-item-active");
        }
        b.set_focusable(false);
        if let Some(l) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
            l.set_xalign(0.0);
        }
        sidebar.append(&b);
        nav_buttons.push((id.to_string(), b));
    }

    let sec_q = section_lbl("HIZLI YAKALA");
    sec_q.set_margin_top(14);
    sidebar.append(&sec_q);

    let btn_cap_area = make_side_btn("Bölgesel Kesit", "boru-btn-primary");
    let btn_cap_full = make_side_btn("Tam Ekran", "boru-btn");
    let btn_cap_win = make_side_btn("Pencere (Wayfire)", "boru-btn");
    let btn_cap_mon = make_side_btn("Monitör Seç", "boru-btn");
    let btn_cap_col = make_side_btn("Ekrandan Renk Seç", "boru-btn-ok");
    for b in [
        &btn_cap_area,
        &btn_cap_full,
        &btn_cap_win,
        &btn_cap_mon,
        &btn_cap_col,
    ] {
        sidebar.append(b);
    }

    // 12px knobless delay slider (0..=15s)
    let delay_card = GtkBox::new(Orientation::Vertical, 4);
    delay_card.set_margin_top(10);
    delay_card.set_margin_end(10);
    let delay_hdr = GtkBox::new(Orientation::Horizontal, 6);
    let delay_t = caption_lbl("Gecikme");
    delay_t.set_hexpand(true);
    let delay_val = Label::new(Some(&format!("{} sn", config.delay_sec)));
    delay_val.add_css_class("boru-caption");
    delay_val.add_css_class("boru-mono");
    delay_hdr.append(&delay_t);
    delay_hdr.append(&delay_val);
    let delay_scale = Scale::with_range(Orientation::Horizontal, 0.0, 15.0, 1.0);
    delay_scale.set_value(config.delay_sec as f64);
    delay_scale.set_draw_value(false);
    delay_card.append(&delay_hdr);
    delay_card.append(&delay_scale);
    sidebar.append(&delay_card);

    let side_sp = GtkBox::new(Orientation::Vertical, 0);
    side_sp.set_vexpand(true);
    sidebar.append(&side_sp);

    let proto_pill = Label::new(Some(detect_active_protocol_label()));
    proto_pill.add_css_class("boru-kesit-proto-pill");
    proto_pill.set_halign(Align::Start);
    proto_pill.set_margin_start(6);
    sidebar.append(&proto_pill);

    // ---- RIGHT FLOATING 20px SHEET ----
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);

    // Countdown banner
    let countdown_rev = Revealer::new();
    countdown_rev.set_transition_type(RevealerTransitionType::SlideDown);
    countdown_rev.set_reveal_child(false);
    let cd_box = GtkBox::new(Orientation::Horizontal, 10);
    cd_box.add_css_class("boru-kesit-countdown");
    cd_box.set_margin_start(14);
    cd_box.set_margin_end(14);
    cd_box.set_margin_top(10);
    let countdown_lbl = Label::new(Some(""));
    countdown_lbl.set_hexpand(true);
    countdown_lbl.set_xalign(0.0);
    let btn_cd_cancel = make_btn("İptal", "boru-btn");
    cd_box.append(&countdown_lbl);
    cd_box.append(&btn_cd_cancel);
    countdown_rev.set_child(Some(&cd_box));

    let stack = Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    // ---- PAGE 1: EDITOR ----
    let editor_page = GtkBox::new(Orientation::Vertical, 8);
    editor_page.set_margin_start(14);
    editor_page.set_margin_end(14);
    editor_page.set_margin_top(12);
    editor_page.set_margin_bottom(12);

    let tools_bar = GtkBox::new(Orientation::Horizontal, 6);
    let tool_seg = GtkBox::new(Orientation::Horizontal, 2);
    tool_seg.add_css_class("boru-segmented");
    let tool_defs = [
        (ToolKind::Crop, "Kırp"),
        (ToolKind::Arrow, "Ok"),
        (ToolKind::Rect, "Kutu"),
        (ToolKind::Line, "Çizgi"),
        (ToolKind::Freehand, "Kalem"),
        (ToolKind::StepBadge, "Adım"),
        (ToolKind::Text, "Metin"),
        (ToolKind::Blur, "Sansür"),
        (ToolKind::Eyedropper, "Damlalık"),
    ];
    let mut tool_btns = Vec::new();
    for (tk, lbl) in tool_defs {
        let b = make_seg_btn(lbl, tk == ToolKind::Arrow);
        tool_seg.append(&b);
        tool_btns.push((tk, b));
    }
    tools_bar.append(&tool_seg);

    // Stroke color dots
    let color_row = GtkBox::new(Orientation::Horizontal, 4);
    color_row.set_valign(Align::Center);
    let mut color_btns: Vec<(StrokeColor, Button)> = Vec::new();
    let mut css_dots = CssProviderHelper::new();
    for (idx, (hex, col)) in PRESET_COLORS.iter().enumerate() {
        let b = Button::new();
        b.add_css_class("boru-kesit-color-dot");
        let cls = format!("boru-dot-{idx}");
        b.add_css_class(&cls);
        if idx == 0 {
            b.add_css_class("boru-kesit-color-dot-active");
        }
        b.set_tooltip_text(Some(hex));
        b.set_focusable(false);
        css_dots.add_dot_color(&cls, hex);
        color_row.append(&b);
        color_btns.push((*col, b));
    }
    css_dots.install();
    tools_bar.append(&color_row);

    // 12px knobless stroke width slider
    let width_box = GtkBox::new(Orientation::Horizontal, 6);
    width_box.set_valign(Align::Center);
    width_box.set_size_request(110, -1);
    let width_lbl = Label::new(Some("4 px"));
    width_lbl.add_css_class("boru-caption");
    width_lbl.add_css_class("boru-mono");
    let width_scale = Scale::with_range(Orientation::Horizontal, 2.0, 16.0, 1.0);
    width_scale.set_value(4.0);
    width_scale.set_draw_value(false);
    width_scale.set_hexpand(true);
    width_box.append(&width_scale);
    width_box.append(&width_lbl);
    tools_bar.append(&width_box);

    let tb_sp = GtkBox::new(Orientation::Horizontal, 0);
    tb_sp.set_hexpand(true);
    tools_bar.append(&tb_sp);

    let btn_undo = make_btn("Geri Al", "boru-btn-flat");
    let btn_redo = make_btn("Yinele", "boru-btn-flat");
    let btn_clear_ann = make_btn("Temizle", "boru-btn-flat");
    tools_bar.append(&btn_undo);
    tools_bar.append(&btn_redo);
    tools_bar.append(&btn_clear_ann);
    editor_page.append(&tools_bar);

    // Inline text tool input
    let text_rev = Revealer::new();
    text_rev.set_reveal_child(false);
    let text_row = GtkBox::new(Orientation::Horizontal, 8);
    let text_entry = Entry::builder()
        .placeholder_text("Tuvale eklemek için metin yazıp görsele tıklayın...")
        .hexpand(true)
        .build();
    text_row.append(&caption_lbl("Metin:"));
    text_row.append(&text_entry);
    text_rev.set_child(Some(&text_row));
    editor_page.append(&text_rev);

    // Crop action strip
    let crop_rev = Revealer::new();
    crop_rev.set_reveal_child(false);
    let crop_row = GtkBox::new(Orientation::Horizontal, 8);
    crop_row.add_css_class("boru-arc-info-banner");
    let crop_lbl = Label::new(Some("Kırpma alanı seçildi. Uygulamak için Enter veya butona tıklayın."));
    crop_lbl.set_hexpand(true);
    crop_lbl.set_xalign(0.0);
    let btn_crop_apply = make_btn("Kırpmayı Uygula", "boru-btn-primary");
    let btn_crop_cancel = make_btn("Vazgeç", "boru-btn");
    crop_row.append(&crop_lbl);
    crop_row.append(&btn_crop_apply);
    crop_row.append(&btn_crop_cancel);
    crop_rev.set_child(Some(&crop_row));
    editor_page.append(&crop_rev);

    // Interactive Canvas
    let canvas_wrap = GtkBox::new(Orientation::Vertical, 0);
    canvas_wrap.add_css_class("boru-kesit-canvas");
    canvas_wrap.set_hexpand(true);
    canvas_wrap.set_vexpand(true);

    let empty_rev = Revealer::new();
    empty_rev.set_reveal_child(true);
    let empty_box = GtkBox::new(Orientation::Vertical, 6);
    empty_box.set_halign(Align::Center);
    empty_box.set_valign(Align::Center);
    empty_box.set_margin_top(28);
    let empty_t = Label::new(Some("Henüz Kesit Alınmadı"));
    empty_t.add_css_class("boru-heading");
    let empty_d = Label::new(Some(
        "Sol menüden Bölgesel, Tam Ekran, Wayfire Pencere veya Monitör yakalayın ya da bir görseli sürükleyip bırakın.",
    ));
    empty_d.add_css_class("boru-muted");
    empty_d.set_wrap(true);
    empty_box.append(&empty_t);
    empty_box.append(&empty_d);
    empty_rev.set_child(Some(&empty_box));
    canvas_wrap.append(&empty_rev);

    let canvas = DrawingArea::new();
    canvas.set_hexpand(true);
    canvas.set_vexpand(true);
    canvas_wrap.append(&canvas);
    editor_page.append(&canvas_wrap);

    // Bottom export strip
    let export_row = GtkBox::new(Orientation::Horizontal, 8);
    let exp_seg = GtkBox::new(Orientation::Horizontal, 2);
    exp_seg.add_css_class("boru-segmented");
    let mut exp_fmt_btns = Vec::new();
    for fmt in [OutputFormat::Png, OutputFormat::Jpeg, OutputFormat::Webp] {
        let b = make_seg_btn(fmt.label(), fmt == config.output_format);
        exp_seg.append(&b);
        exp_fmt_btns.push((fmt, b));
    }
    let btn_copy_img = make_btn("Panoya Kopyala", "boru-btn");
    let btn_save = make_btn("Kaydet", "boru-btn-primary");
    let btn_save_as = make_btn("Farklı Kaydet...", "boru-btn");
    let btn_open_kg = make_btn("KurtGözü'nde Aç", "boru-btn-flat");
    let exp_sp = GtkBox::new(Orientation::Horizontal, 0);
    exp_sp.set_hexpand(true);
    let btn_drop_img = make_btn("BörüDrop", "boru-btn");
    export_row.append(&exp_seg);
    export_row.append(&btn_copy_img);
    export_row.append(&btn_save);
    export_row.append(&btn_save_as);
    export_row.append(&btn_open_kg);
    export_row.append(&exp_sp);
    export_row.append(&btn_drop_img);
    editor_page.append(&export_row);

    // ---- PAGE 2: COLOR PICKER (HEX & RGB ONLY + 10x LOUPE + PERSISTENT SWATCHES) ----
    let picker_page = GtkBox::new(Orientation::Vertical, 14);
    picker_page.set_margin_start(18);
    picker_page.set_margin_end(18);
    picker_page.set_margin_top(16);
    picker_page.set_margin_bottom(16);

    let p_title = Label::new(Some("Renk Seçici"));
    p_title.add_css_class("boru-display");
    p_title.set_xalign(0.0);
    picker_page.append(&p_title);

    let p_top = GtkBox::new(Orientation::Horizontal, 14);

    let swatch_card = GtkBox::new(Orientation::Vertical, 10);
    swatch_card.add_css_class("boru-card");
    swatch_card.set_hexpand(true);
    let swatch_area = DrawingArea::new();
    swatch_area.add_css_class("boru-kesit-swatch");
    swatch_area.set_content_height(140);
    swatch_card.append(&swatch_area);

    let hex_lbl = Label::new(Some("#2B3033"));
    hex_lbl.add_css_class("boru-display");
    hex_lbl.add_css_class("boru-mono");
    hex_lbl.set_xalign(0.0);
    hex_lbl.set_selectable(true);

    let rgb_lbl = Label::new(Some("rgb(43, 48, 51)"));
    rgb_lbl.add_css_class("boru-heading");
    rgb_lbl.add_css_class("boru-mono");
    rgb_lbl.set_xalign(0.0);
    rgb_lbl.set_selectable(true);

    swatch_card.append(&hex_lbl);
    swatch_card.append(&rgb_lbl);

    let c_btns = GtkBox::new(Orientation::Horizontal, 8);
    let btn_pick_screen = make_btn("Ekrandan Renk Seç", "boru-btn-primary");
    let btn_copy_hex = make_btn("HEX Kopyala", "boru-btn");
    let btn_copy_rgb = make_btn("RGB Kopyala", "boru-btn");
    let btn_drop_color = make_btn("BörüDrop'a At", "boru-btn-flat");
    c_btns.append(&btn_pick_screen);
    c_btns.append(&btn_copy_hex);
    c_btns.append(&btn_copy_rgb);
    c_btns.append(&btn_drop_color);
    swatch_card.append(&c_btns);

    let loupe_card = GtkBox::new(Orientation::Vertical, 8);
    loupe_card.add_css_class("boru-card");
    loupe_card.set_size_request(230, -1);
    loupe_card.append(&section_lbl("10× PİKSEL BÜYÜTECİ"));
    let loupe_area = DrawingArea::new();
    loupe_area.add_css_class("boru-kesit-loupe");
    loupe_area.set_content_width(180);
    loupe_area.set_content_height(180);
    loupe_area.set_halign(Align::Center);
    loupe_card.append(&loupe_area);

    p_top.append(&swatch_card);
    p_top.append(&loupe_card);
    picker_page.append(&p_top);

    let hist_card = GtkBox::new(Orientation::Vertical, 8);
    hist_card.add_css_class("boru-card");
    hist_card.set_vexpand(true);
    let hist_hdr = GtkBox::new(Orientation::Horizontal, 8);
    let h_lbl = section_lbl("KALICI RENK GEÇMİŞİ");
    h_lbl.set_hexpand(true);
    let btn_clear_hist = make_btn("Geçmişi Temizle", "boru-btn-flat");
    hist_hdr.append(&h_lbl);
    hist_hdr.append(&btn_clear_hist);
    hist_card.append(&hist_hdr);

    let hist_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .vexpand(true)
        .build();
    let hist_box = GtkBox::new(Orientation::Vertical, 4);
    hist_scroll.set_child(Some(&hist_box));
    hist_card.append(&hist_scroll);
    picker_page.append(&hist_card);

    // ---- PAGE 3: GALLERY ----
    let gallery_page = GtkBox::new(Orientation::Vertical, 12);
    gallery_page.set_margin_start(18);
    gallery_page.set_margin_end(18);
    gallery_page.set_margin_top(16);
    gallery_page.set_margin_bottom(16);

    let g_hdr = GtkBox::new(Orientation::Horizontal, 8);
    let g_title = Label::new(Some("Kesit Galerisi"));
    g_title.add_css_class("boru-display");
    g_title.set_xalign(0.0);
    g_title.set_hexpand(true);
    let btn_gal_refresh = make_btn("Yenile", "boru-btn");
    let btn_gal_open_dir = make_btn("Klasörü Aç (Klasörler)", "boru-btn-primary");
    g_hdr.append(&g_title);
    g_hdr.append(&btn_gal_refresh);
    g_hdr.append(&btn_gal_open_dir);
    gallery_page.append(&g_hdr);

    let gal_scroll = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .vexpand(true)
        .build();
    let gallery_box = GtkBox::new(Orientation::Vertical, 8);
    gal_scroll.set_child(Some(&gallery_box));
    gallery_page.append(&gal_scroll);

    // ---- PAGE 4: SETTINGS ----
    let settings_page = GtkBox::new(Orientation::Vertical, 12);
    settings_page.set_margin_start(18);
    settings_page.set_margin_end(18);
    settings_page.set_margin_top(16);
    settings_page.set_margin_bottom(16);

    let s_title = Label::new(Some("Ayarlar ve Wayfire Protokolü"));
    s_title.add_css_class("boru-display");
    s_title.set_xalign(0.0);
    settings_page.append(&s_title);

    let s_card = GtkBox::new(Orientation::Vertical, 12);
    s_card.add_css_class("boru-card");

    let (row_drop, sw_drop) = make_switch_row(
        "BörüDrop Entegrasyonu (kapalıyken butonlar gizlenir ve devre dışı kalır)",
        config.borudrop_enabled,
    );
    let (row_hide, sw_hide) = make_switch_row(
        "Yakalama anında Kesit penceresini otomatik gizle",
        config.hide_window_on_capture,
    );
    let (row_clip, sw_clip) = make_switch_row(
        "Yakalanan kesiti otomatik panoya kopyala",
        config.auto_copy_clipboard,
    );
    s_card.append(&row_drop);
    s_card.append(&row_hide);
    s_card.append(&row_clip);

    let q_hdr = GtkBox::new(Orientation::Horizontal, 6);
    let q_lbl = caption_lbl("JPEG / WebP Çıktı Kalitesi");
    q_lbl.set_hexpand(true);
    let q_val = Label::new(Some(&format!("{}%", config.quality)));
    q_val.add_css_class("boru-caption");
    q_val.add_css_class("boru-mono");
    q_hdr.append(&q_lbl);
    q_hdr.append(&q_val);
    let q_scale = Scale::with_range(Orientation::Horizontal, 50.0, 100.0, 1.0);
    q_scale.set_value(config.quality as f64);
    q_scale.set_draw_value(false);
    s_card.append(&q_hdr);
    s_card.append(&q_scale);

    let dir_row = GtkBox::new(Orientation::Horizontal, 8);
    let save_dir_lbl = Label::new(Some(&screenshots_dir(&config).display().to_string()));
    save_dir_lbl.add_css_class("boru-mono");
    save_dir_lbl.add_css_class("boru-caption");
    save_dir_lbl.set_hexpand(true);
    save_dir_lbl.set_xalign(0.0);
    let btn_pick_dir = make_btn("Klasör Seç...", "boru-btn");
    dir_row.append(&caption_lbl("Kayıt Dizini:"));
    dir_row.append(&save_dir_lbl);
    dir_row.append(&btn_pick_dir);
    s_card.append(&dir_row);
    settings_page.append(&s_card);

    let proto_card = GtkBox::new(Orientation::Vertical, 6);
    proto_card.add_css_class("boru-card");
    proto_card.append(&section_lbl("WAYFIRE / WAYLAND YAKALAMA PROTOKOLÜ"));
    let diag = Label::new(Some(&format!(
        "Etkin Backend: {}\n• Pencere/Monitör Listeleme: Wayfire Unix Socket IPC ($WAYFIRE_SOCKET → window-rules/list-views & list-outputs)\n• Alan ve Piksel Okuma: wlroots (grim + slurp)\n• Evrensel Yedek: XDG Desktop Portal D-Bus (org.freedesktop.portal.Screenshot & PickColor)",
        detect_active_protocol_label()
    )));
    diag.add_css_class("boru-muted");
    diag.set_wrap(true);
    diag.set_xalign(0.0);
    proto_card.append(&diag);
    settings_page.append(&proto_card);

    stack.add_named(&editor_page, Some("editor"));
    stack.add_named(&picker_page, Some("picker"));
    stack.add_named(&gallery_page, Some("gallery"));
    stack.add_named(&settings_page, Some("settings"));
    stack.set_visible_child_name("editor");

    sheet.append(&countdown_rev);
    sheet.append(&stack);
    root.append(&sidebar);
    root.append(&sheet);
    shell.set_body(&root);

    let initial_color = config
        .color_history
        .first()
        .cloned()
        .unwrap_or_else(|| ColorSample::from_rgb(0x2B, 0x30, 0x33));
    hex_lbl.set_label(&initial_color.hex);
    rgb_lbl.set_label(&initial_color.rgb);

    let state = Rc::new(RefCell::new(KesitState {
        shell: shell.clone(),
        _theme: theme,
        config,
        active_nav: "editor".into(),
        countdown_gen: 0,
        countdown_rem: 0,
        busy_capture: false,
        doc: None,
        cached_base_bgra: None,
        current_path: None,
        last_transform: ViewTransform {
            scale: 1.0,
            ox: 0.0,
            oy: 0.0,
            img_w: 1.0,
            img_h: 1.0,
        },
        active_tool: ToolKind::Arrow,
        active_color: PRESET_COLORS[0].1,
        stroke_width: 4.0,
        drag_start: None,
        drag_cur: None,
        freehand_pts: Vec::new(),
        pending_crop: None,
        hover_img_pos: None,
        current_color: initial_color,
        current_patch: None,
        nav_buttons,
        stack,
        countdown_rev,
        countdown_lbl,
        canvas: canvas.clone(),
        empty_rev,
        text_rev,
        text_entry: text_entry.clone(),
        crop_rev,
        btn_copy_img: btn_copy_img.clone(),
        btn_save: btn_save.clone(),
        btn_save_as: btn_save_as.clone(),
        btn_open_kg: btn_open_kg.clone(),
        btn_drop_img: btn_drop_img.clone(),
        btn_drop_color: btn_drop_color.clone(),
        swatch_area: swatch_area.clone(),
        loupe_area: loupe_area.clone(),
        hex_lbl,
        rgb_lbl,
        hist_box,
        gallery_box,
        save_dir_lbl,
    }));

    state.borrow().sync_actions();
    rebuild_color_history(&state);
    rebuild_gallery(&state);

    // Draw funcs
    {
        let st = state.clone();
        canvas.set_draw_func(move |_, cr, w, h| {
            draw_editor_canvas(&st, cr, w as f64, h as f64);
        });
    }
    {
        let st = state.clone();
        swatch_area.set_draw_func(move |_, cr, w, h| {
            let c = st.borrow().current_color.clone();
            cr.set_source_rgb(c.r as f64 / 255.0, c.g as f64 / 255.0, c.b as f64 / 255.0);
            cr.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = cr.fill();
        });
    }
    {
        let st = state.clone();
        loupe_area.set_draw_func(move |_, cr, w, h| {
            draw_magnifier_loupe(&st, cr, w as f64, h as f64);
        });
    }

    // Sidebar nav
    let navs = state.borrow().nav_buttons.clone();
    for (id, b) in navs {
        let st = state.clone();
        b.connect_clicked(move |_| {
            switch_nav(&st, &id);
            if id == "gallery" {
                rebuild_gallery(&st);
            }
        });
    }

    // Capture buttons
    for (btn, mode) in [
        (&btn_cap_area, CaptureMode::Area),
        (&btn_cap_full, CaptureMode::Full),
        (&btn_cap_win, CaptureMode::Window),
        (&btn_cap_mon, CaptureMode::Monitor(None)),
    ] {
        let st = state.clone();
        btn.connect_clicked(move |_| start_capture_with_delay(&st, mode.clone()));
    }
    {
        let st = state.clone();
        btn_cap_col.connect_clicked(move |_| start_color_pick(&st));
        let st = state.clone();
        btn_pick_screen.connect_clicked(move |_| start_color_pick(&st));
    }
    {
        let st = state.clone();
        btn_cd_cancel.connect_clicked(move |_| cancel_countdown(&st));
    }
    {
        let st = state.clone();
        let lbl = delay_val.clone();
        delay_scale.connect_value_changed(move |sc| {
            let v = sc.value().round().clamp(0.0, 15.0) as u32;
            lbl.set_label(&format!("{v} sn"));
            let mut s = st.borrow_mut();
            s.config.delay_sec = v;
            let _ = save_config(&s.config);
        });
    }

    // Tool selector & color dots
    for (tk, b) in &tool_btns {
        let st = state.clone();
        let all = tool_btns.clone();
        let target_t = *tk;
        b.connect_clicked(move |_| {
            for (t_i, b_i) in &all {
                if *t_i == target_t {
                    b_i.add_css_class("boru-seg-btn-active");
                } else {
                    b_i.remove_css_class("boru-seg-btn-active");
                }
            }
            let mut s = st.borrow_mut();
            s.active_tool = target_t;
            s.text_rev.set_reveal_child(target_t == ToolKind::Text);
            if target_t != ToolKind::Crop {
                s.pending_crop = None;
                s.crop_rev.set_reveal_child(false);
            }
            s.canvas.queue_draw();
        });
    }

    for (col, b) in &color_btns {
        let st = state.clone();
        let all = color_btns.clone();
        let c_val = *col;
        b.connect_clicked(move |clicked| {
            for (_, b_i) in &all {
                b_i.remove_css_class("boru-kesit-color-dot-active");
            }
            clicked.add_css_class("boru-kesit-color-dot-active");
            st.borrow_mut().active_color = c_val;
        });
    }

    {
        let st = state.clone();
        let lbl = width_lbl.clone();
        width_scale.connect_value_changed(move |sc| {
            let w = sc.value().round().clamp(2.0, 16.0);
            lbl.set_label(&format!("{w:.0} px"));
            st.borrow_mut().stroke_width = w;
        });
    }

    // Canvas gestures (Drag, Click, Motion)
    {
        let drag = GestureDrag::new();
        let st_b = state.clone();
        drag.connect_drag_begin(move |_, x, y| {
            let mut s = st_b.borrow_mut();
            if s.doc.is_none() {
                return;
            }
            let p = s.last_transform.widget_to_img(x, y);
            match s.active_tool {
                ToolKind::StepBadge => {
                    let num = s.doc.as_ref().map(|d| d.next_step_number()).unwrap_or(1);
                    let col = s.active_color;
                    let r = (s.stroke_width * 3.2).max(13.0);
                    if let Some(ref mut d) = s.doc {
                        d.push_annotation(Annotation::StepBadge {
                            x: p.0,
                            y: p.1,
                            number: num,
                            color: col,
                            radius: r,
                        });
                    }
                    s.canvas.queue_draw();
                }
                ToolKind::Text => {
                    let txt = s.text_entry.text().trim().to_string();
                    if !txt.is_empty() {
                        let col = s.active_color;
                        let fs = (s.stroke_width * 4.5).max(16.0);
                        if let Some(ref mut d) = s.doc {
                            d.push_annotation(Annotation::Text {
                                x: p.0,
                                y: p.1,
                                text: txt,
                                color: col,
                                font_size: fs,
                            });
                        }
                        s.canvas.queue_draw();
                    }
                }
                ToolKind::Eyedropper => {
                    let res = s
                        .doc
                        .as_ref()
                        .and_then(|d| d.sample_patch_at(p.0 as i32, p.1 as i32));
                    if let Some(cp) = res {
                        let _ = copy_text_to_clipboard(&cp.sample.hex);
                        let msg = format!("Renk alındı: {} ({})", cp.sample.hex, cp.sample.rgb);
                        s.set_color(cp.sample, cp.patch, true);
                        s.shell.show_toast(&msg, "ok");
                        drop(s);
                        rebuild_color_history(&st_b);
                    }
                }
                ToolKind::Freehand => {
                    s.drag_start = Some(p);
                    s.drag_cur = Some(p);
                    s.freehand_pts = vec![p];
                }
                _ => {
                    s.drag_start = Some(p);
                    s.drag_cur = Some(p);
                }
            }
        });
        let st_u = state.clone();
        drag.connect_drag_update(move |g, ox, oy| {
            let Some((bx, by)) = g.start_point() else {
                return;
            };
            let mut s = st_u.borrow_mut();
            if s.drag_start.is_none() {
                return;
            }
            let p = s.last_transform.widget_to_img(bx + ox, by + oy);
            s.drag_cur = Some(p);
            if s.active_tool == ToolKind::Freehand {
                s.freehand_pts.push(p);
            }
            s.canvas.queue_draw();
        });
        let st_e = state.clone();
        drag.connect_drag_end(move |_, _, _| {
            let mut s = st_e.borrow_mut();
            let (Some(p1), Some(p2)) = (s.drag_start.take(), s.drag_cur.take()) else {
                return;
            };
            let col = s.active_color;
            let lw = s.stroke_width;
            match s.active_tool {
                ToolKind::Arrow => {
                    if let Some(ref mut d) = s.doc {
                        d.push_annotation(Annotation::Arrow {
                            x1: p1.0,
                            y1: p1.1,
                            x2: p2.0,
                            y2: p2.1,
                            color: col,
                            width: lw,
                        });
                    }
                }
                ToolKind::Line => {
                    if let Some(ref mut d) = s.doc {
                        d.push_annotation(Annotation::Line {
                            x1: p1.0,
                            y1: p1.1,
                            x2: p2.0,
                            y2: p2.1,
                            color: col,
                            width: lw,
                        });
                    }
                }
                ToolKind::Rect => {
                    if let Some(ref mut d) = s.doc {
                        d.push_annotation(Annotation::Rect {
                            x: p1.0,
                            y: p1.1,
                            w: p2.0 - p1.0,
                            h: p2.1 - p1.1,
                            color: col,
                            width: lw,
                        });
                    }
                }
                ToolKind::Blur => {
                    if let Some(ref mut d) = s.doc {
                        d.push_annotation(Annotation::Blur {
                            x: p1.0,
                            y: p1.1,
                            w: p2.0 - p1.0,
                            h: p2.1 - p1.1,
                            block_size: (lw * 3.0).max(10.0) as u32,
                        });
                    }
                }
                ToolKind::Freehand => {
                    let pts = std::mem::take(&mut s.freehand_pts);
                    if pts.len() >= 2 {
                        if let Some(ref mut d) = s.doc {
                            d.push_annotation(Annotation::Freehand {
                                points: pts,
                                color: col,
                                width: lw,
                            });
                        }
                    }
                }
                ToolKind::Crop => {
                    let w = (p2.0 - p1.0).abs();
                    let h = (p2.1 - p1.1).abs();
                    if w >= 8.0 && h >= 8.0 {
                        s.pending_crop = Some((p1.0, p1.1, p2.0 - p1.0, p2.1 - p1.1));
                        s.crop_rev.set_reveal_child(true);
                    }
                }
                _ => {}
            }
            s.canvas.queue_draw();
        });
        canvas.add_controller(drag);

        let motion = EventControllerMotion::new();
        let st_m = state.clone();
        motion.connect_motion(move |_, x, y| {
            let mut s = st_m.borrow_mut();
            if s.active_tool == ToolKind::Eyedropper && s.doc.is_some() {
                let p = s.last_transform.widget_to_img(x, y);
                s.hover_img_pos = Some((p.0 as i32, p.1 as i32));
                if let Some(cp) = s.doc.as_ref().and_then(|d| d.sample_patch_at(p.0 as i32, p.1 as i32)) {
                    s.current_patch = cp.patch;
                    s.loupe_area.queue_draw();
                }
                s.canvas.queue_draw();
            }
        });
        canvas.add_controller(motion);
    }

    // Undo / Redo / Clear / Crop
    {
        let st = state.clone();
        btn_undo.connect_clicked(move |_| do_undo(&st));
        let st = state.clone();
        btn_redo.connect_clicked(move |_| do_redo(&st));
        let st = state.clone();
        btn_clear_ann.connect_clicked(move |_| {
            let mut s = st.borrow_mut();
            if let Some(ref mut d) = s.doc {
                d.clear_annotations();
            }
            s.canvas.queue_draw();
        });
        let st = state.clone();
        btn_crop_apply.connect_clicked(move |_| apply_pending_crop(&st));
        let st = state.clone();
        btn_crop_cancel.connect_clicked(move |_| {
            let mut s = st.borrow_mut();
            s.pending_crop = None;
            s.crop_rev.set_reveal_child(false);
            s.canvas.queue_draw();
        });
    }

    // Export format selector
    for (fmt, b) in &exp_fmt_btns {
        let st = state.clone();
        let all = exp_fmt_btns.clone();
        let f_val = *fmt;
        b.connect_clicked(move |_| {
            for (fi, bi) in &all {
                if *fi == f_val {
                    bi.add_css_class("boru-seg-btn-active");
                } else {
                    bi.remove_css_class("boru-seg-btn-active");
                }
            }
            let mut s = st.borrow_mut();
            s.config.output_format = f_val;
            let _ = save_config(&s.config);
        });
    }

    // Export buttons
    {
        let st = state.clone();
        btn_copy_img.connect_clicked(move |_| copy_current_image(&st));
        let st = state.clone();
        btn_save.connect_clicked(move |_| save_current_image(&st, false));
        let st = state.clone();
        btn_save_as.connect_clicked(move |_| save_current_image(&st, true));
        let st = state.clone();
        btn_open_kg.connect_clicked(move |_| {
            if let Some(p) = save_baked_to_path(&st, None) {
                let _ = spawn_detached("boru-kurtgozu", &[p.to_string_lossy().into_owned()], None);
            }
        });
        let st = state.clone();
        btn_drop_img.connect_clicked(move |_| {
            let enabled = st.borrow().config.borudrop_enabled;
            if !enabled {
                return;
            }
            if let Some(p) = save_baked_to_path(&st, None) {
                match send_to_borudrop(&[p], "boru-kesit") {
                    Ok(m) => st.borrow().shell.show_toast(&m, "ok"),
                    Err(e) => st.borrow().shell.show_toast(&e, "danger"),
                }
            }
        });
    }

    // Color picker actions
    {
        let st = state.clone();
        btn_copy_hex.connect_clicked(move |_| {
            let hx = st.borrow().current_color.hex.clone();
            let _ = copy_text_to_clipboard(&hx);
            st.borrow().shell.show_toast(&format!("Kopyalandı: {hx}"), "ok");
        });
        let st = state.clone();
        btn_copy_rgb.connect_clicked(move |_| {
            let rgb = st.borrow().current_color.rgb.clone();
            let _ = copy_text_to_clipboard(&rgb);
            st.borrow().shell.show_toast(&format!("Kopyalandı: {rgb}"), "ok");
        });
        let st = state.clone();
        btn_drop_color.connect_clicked(move |_| {
            if !st.borrow().config.borudrop_enabled {
                return;
            }
            let hx = st.borrow().current_color.hex.clone();
            match send_text_to_borudrop(&hx, "boru-kesit") {
                Ok(m) => st.borrow().shell.show_toast(&m, "ok"),
                Err(e) => st.borrow().shell.show_toast(&e, "danger"),
            }
        });
        let st = state.clone();
        btn_clear_hist.connect_clicked(move |_| {
            {
                let mut s = st.borrow_mut();
                s.config.color_history.clear();
                let _ = save_config(&s.config);
            }
            rebuild_color_history(&st);
        });
    }

    // Gallery buttons
    {
        let st = state.clone();
        btn_gal_refresh.connect_clicked(move |_| rebuild_gallery(&st));
        let st = state.clone();
        btn_gal_open_dir.connect_clicked(move |_| {
            let d = screenshots_dir(&st.borrow().config);
            let _ = std::fs::create_dir_all(&d);
            let _ = spawn_detached("boru-files", &[d.to_string_lossy().into_owned()], None);
        });
    }

    // Settings handlers
    {
        let st = state.clone();
        sw_drop.connect_state_set(move |_, active| {
            let mut s = st.borrow_mut();
            s.config.borudrop_enabled = active;
            let _ = save_config(&s.config);
            s.sync_actions();
            glib::Propagation::Proceed
        });
        let st = state.clone();
        sw_hide.connect_state_set(move |_, active| {
            let mut s = st.borrow_mut();
            s.config.hide_window_on_capture = active;
            let _ = save_config(&s.config);
            glib::Propagation::Proceed
        });
        let st = state.clone();
        sw_clip.connect_state_set(move |_, active| {
            let mut s = st.borrow_mut();
            s.config.auto_copy_clipboard = active;
            let _ = save_config(&s.config);
            glib::Propagation::Proceed
        });
        let st = state.clone();
        let lbl = q_val.clone();
        q_scale.connect_value_changed(move |sc| {
            let v = sc.value().round().clamp(50.0, 100.0) as u8;
            lbl.set_label(&format!("{v}%"));
            let mut s = st.borrow_mut();
            s.config.quality = v;
            let _ = save_config(&s.config);
        });
        let st = state.clone();
        btn_pick_dir.connect_clicked(move |_| {
            let win = st.borrow().shell.window.clone();
            let dlg = FileDialog::builder().title("Kesit Kayıt Klasörü").build();
            let st_cb = st.clone();
            dlg.select_folder(Some(&win), None::<&gio::Cancellable>, move |res| {
                if let Ok(f) = res {
                    if let Some(p) = f.path() {
                        let p_str = p.display().to_string();
                        let mut s = st_cb.borrow_mut();
                        s.config.save_dir = Some(p_str.clone());
                        s.save_dir_lbl.set_label(&p_str);
                        let _ = save_config(&s.config);
                    }
                }
            });
        });
    }

    // Window shortcuts
    {
        let kc = EventControllerKey::new();
        kc.set_propagation_phase(PropagationPhase::Capture);
        let st = state.clone();
        kc.connect_key_pressed(move |_, key, _, mods| {
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
            if key == gdk::Key::Escape {
                let mut s = st.borrow_mut();
                if s.countdown_rem > 0 {
                    drop(s);
                    cancel_countdown(&st);
                    return glib::Propagation::Stop;
                }
                if s.pending_crop.is_some() {
                    s.pending_crop = None;
                    s.crop_rev.set_reveal_child(false);
                    s.canvas.queue_draw();
                    return glib::Propagation::Stop;
                }
            }
            if key == gdk::Key::Return && st.borrow().pending_crop.is_some() {
                apply_pending_crop(&st);
                return glib::Propagation::Stop;
            }
            if ctrl {
                match key {
                    gdk::Key::z | gdk::Key::Z => {
                        if shift { do_redo(&st); } else { do_undo(&st); }
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::y | gdk::Key::Y => {
                        do_redo(&st);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::c | gdk::Key::C if st.borrow().active_nav == "editor" && st.borrow().doc.is_some() => {
                        copy_current_image(&st);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::s | gdk::Key::S if st.borrow().doc.is_some() => {
                        save_current_image(&st, shift);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::n | gdk::Key::N => {
                        start_capture_with_delay(&st, CaptureMode::Area);
                        return glib::Propagation::Stop;
                    }
                    _ => {}
                }
            }
            glib::Propagation::Proceed
        });
        shell.window.add_controller(kc);
    }

    if let Some(p) = initial_image {
        if let Ok(dyn_i) = image::open(&p) {
            state.borrow_mut().set_document(dyn_i.to_rgba8(), Some(p));
        }
    }

    shell.present();
}

fn switch_nav(state: &Rc<RefCell<KesitState>>, target: &str) {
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

fn cancel_countdown(state: &Rc<RefCell<KesitState>>) {
    let mut s = state.borrow_mut();
    s.countdown_gen = s.countdown_gen.wrapping_add(1);
    s.countdown_rem = 0;
    s.countdown_rev.set_reveal_child(false);
}

fn start_capture_with_delay(state: &Rc<RefCell<KesitState>>, mode: CaptureMode) {
    let (delay, gen) = {
        let mut s = state.borrow_mut();
        if s.busy_capture {
            return;
        }
        s.countdown_gen = s.countdown_gen.wrapping_add(1);
        let d = s.config.delay_sec;
        s.countdown_rem = d;
        (d, s.countdown_gen)
    };
    switch_nav(state, "editor");
    if delay == 0 {
        execute_capture_async(state, mode);
        return;
    }

    {
        let s = state.borrow();
        s.countdown_lbl
            .set_label(&format!("{delay} sn içinde yakalanıyor..."));
        s.countdown_rev.set_reveal_child(true);
    }
    let weak = Rc::downgrade(state);
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let Some(st) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let next = {
            let mut s = st.borrow_mut();
            if s.countdown_gen != gen {
                return glib::ControlFlow::Break;
            }
            if s.countdown_rem <= 1 {
                s.countdown_rem = 0;
                s.countdown_rev.set_reveal_child(false);
                0
            } else {
                s.countdown_rem -= 1;
                s.countdown_lbl
                    .set_label(&format!("{} sn içinde yakalanıyor...", s.countdown_rem));
                s.countdown_rem
            }
        };
        if next == 0 {
            execute_capture_async(&st, mode.clone());
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

fn execute_capture_async(state: &Rc<RefCell<KesitState>>, mode: CaptureMode) {
    let (win, hide, dir, fmt, quality, copy_clip) = {
        let mut s = state.borrow_mut();
        if s.busy_capture {
            return;
        }
        s.busy_capture = true;
        (
            s.shell.window.clone(),
            s.config.hide_window_on_capture,
            screenshots_dir(&s.config),
            s.config.output_format,
            s.config.quality,
            s.config.auto_copy_clipboard,
        )
    };

    if hide {
        win.set_visible(false);
    }
    let st_go = state.clone();
    glib::timeout_add_local_once(Duration::from_millis(if hide { 220 } else { 20 }), move || {
        let (tx, rx) = mpsc::channel::<CaptureMsg>();
        thread::spawn(move || {
            let res = capture_screenshot(mode, &dir, fmt, quality, copy_clip);
            let _ = tx.send(CaptureMsg::ScreenshotDone(res));
        });
        attach_capture_poller(st_go, rx);
    });
}

fn start_color_pick(state: &Rc<RefCell<KesitState>>) {
    let (win, hide) = {
        let mut s = state.borrow_mut();
        if s.busy_capture {
            return;
        }
        s.busy_capture = true;
        (s.shell.window.clone(), s.config.hide_window_on_capture)
    };
    if hide {
        win.set_visible(false);
    }
    let st_go = state.clone();
    glib::timeout_add_local_once(Duration::from_millis(if hide { 220 } else { 20 }), move || {
        let (tx, rx) = mpsc::channel::<CaptureMsg>();
        thread::spawn(move || {
            let _ = tx.send(CaptureMsg::ColorDone(pick_screen_color()));
        });
        attach_capture_poller(st_go, rx);
    });
}

fn attach_capture_poller(state: Rc<RefCell<KesitState>>, rx: mpsc::Receiver<CaptureMsg>) {
    glib::timeout_add_local(Duration::from_millis(40), move || {
        let Ok(msg) = rx.try_recv() else {
            return glib::ControlFlow::Continue;
        };
        let win = state.borrow().shell.window.clone();
        win.set_visible(true);
        win.present();
        state.borrow_mut().busy_capture = false;

        match msg {
            CaptureMsg::ScreenshotDone(res) => match res {
                Ok((path, img)) => {
                    let msg_txt = format!("Kesit alındı: {}", path.file_name().and_then(|n| n.to_str()).unwrap_or("dosya"));
                    state.borrow_mut().set_document(img, Some(path));
                    state.borrow().shell.show_toast(&msg_txt, "ok");
                    switch_nav(&state, "editor");
                    rebuild_gallery(&state);
                }
                Err(err) => {
                    state.borrow().shell.show_toast(&err, "warn");
                }
            },
            CaptureMsg::ColorDone(res) => match res {
                Ok(cp) => {
                    let msg_txt = format!("Renk seçildi & kopyalandı: {} ({})", cp.sample.hex, cp.sample.rgb);
                    state.borrow_mut().set_color(cp.sample, cp.patch, true);
                    state.borrow().shell.show_toast(&msg_txt, "ok");
                    switch_nav(&state, "picker");
                    rebuild_color_history(&state);
                }
                Err(err) => {
                    state.borrow().shell.show_toast(&err, "warn");
                }
            },
        }
        glib::ControlFlow::Break
    });
}

fn do_undo(state: &Rc<RefCell<KesitState>>) {
    let mut s = state.borrow_mut();
    if let Some(ref mut d) = s.doc {
        if d.undo() {
            s.refresh_cached_base();
            s.canvas.queue_draw();
        }
    }
}

fn do_redo(state: &Rc<RefCell<KesitState>>) {
    let mut s = state.borrow_mut();
    if let Some(ref mut d) = s.doc {
        if d.redo() {
            s.refresh_cached_base();
            s.canvas.queue_draw();
        }
    }
}

fn apply_pending_crop(state: &Rc<RefCell<KesitState>>) {
    let mut s = state.borrow_mut();
    let Some((x, y, w, h)) = s.pending_crop.take() else {
        return;
    };
    s.crop_rev.set_reveal_child(false);
    if let Some(ref mut d) = s.doc {
        if let Err(e) = d.apply_crop(x, y, w, h) {
            s.shell.show_toast(&e, "warn");
            return;
        }
    }
    s.refresh_cached_base();
    s.canvas.queue_draw();
    s.shell.show_toast("Kırpma uygulandı", "ok");
}

fn copy_current_image(state: &Rc<RefCell<KesitState>>) {
    let doc_opt = state.borrow().doc.clone();
    let Some(doc) = doc_opt else {
        return;
    };
    match bake_image(&doc) {
        Ok(baked) => {
            if copy_image_to_clipboard(&baked) {
                state.borrow().shell.show_toast("Düzenlenmiş kesit panoya kopyalandı", "ok");
            } else {
                state.borrow().shell.show_toast("Panoya kopyalanamadı (wl-copy)", "warn");
            }
        }
        Err(e) => state.borrow().shell.show_toast(&e, "danger"),
    }
}

fn save_baked_to_path(state: &Rc<RefCell<KesitState>>, override_path: Option<PathBuf>) -> Option<PathBuf> {
    let (doc_opt, cur_path, dir, fmt, quality) = {
        let s = state.borrow();
        (
            s.doc.clone(),
            s.current_path.clone(),
            screenshots_dir(&s.config),
            s.config.output_format,
            s.config.quality,
        )
    };
    let doc = doc_opt?;
    let baked = match bake_image(&doc) {
        Ok(img) => img,
        Err(e) => {
            state.borrow().shell.show_toast(&e, "danger");
            return None;
        }
    };
    let out_path = override_path
        .or(cur_path)
        .unwrap_or_else(|| unique_screenshot_path(&dir, fmt));
    let save_fmt = out_path
        .extension()
        .and_then(|e| e.to_str())
        .map(OutputFormat::from_str)
        .unwrap_or(fmt);
    match save_rgba_image(&baked, &out_path, save_fmt, quality) {
        Ok(()) => {
            state.borrow_mut().current_path = Some(out_path.clone());
            Some(out_path)
        }
        Err(e) => {
            state.borrow().shell.show_toast(&e, "danger");
            None
        }
    }
}

fn save_current_image(state: &Rc<RefCell<KesitState>>, save_as: bool) {
    if save_as {
        let (win, fmt) = {
            let s = state.borrow();
            (s.shell.window.clone(), s.config.output_format)
        };
        let dlg = FileDialog::builder()
            .title("Kesiti Kaydet")
            .initial_name(format!("kesit.{}", fmt.extension()))
            .build();
        let st_cb = state.clone();
        dlg.save(Some(&win), None::<&gio::Cancellable>, move |res| {
            if let Ok(f) = res {
                if let Some(p) = f.path() {
                    if let Some(saved) = save_baked_to_path(&st_cb, Some(p)) {
                        st_cb
                            .borrow()
                            .shell
                            .show_toast(&format!("Kaydedildi: {}", saved.display()), "ok");
                        rebuild_gallery(&st_cb);
                    }
                }
            }
        });
    } else if let Some(saved) = save_baked_to_path(state, None) {
        state
            .borrow()
            .shell
            .show_toast(&format!("Kaydedildi: {}", saved.display()), "ok");
        rebuild_gallery(state);
    }
}

fn draw_editor_canvas(state: &Rc<RefCell<KesitState>>, cr: &cairo::Context, aw: f64, ah: f64) {
    let mut s = state.borrow_mut();
    let (buf_copy, iw, ih) = match s.cached_base_bgra {
        Some((ref bgra, w, h)) => (bgra.clone(), w, h),
        None => return,
    };
    let tf = ViewTransform::compute(aw, ah, iw, ih);
    s.last_transform = tf;
    if let Ok(surf) = cairo::ImageSurface::create_for_data(
        buf_copy,
        cairo::Format::ARgb32,
        iw as i32,
        ih as i32,
        (iw * 4) as i32,
    ) {
        let _ = cr.save();
        cr.translate(tf.ox, tf.oy);
        cr.scale(tf.scale, tf.scale);
        let _ = cr.set_source_surface(&surf, 0.0, 0.0);
        cr.paint().ok();
        let _ = cr.restore();
    }

    if let Some(ref doc) = s.doc {
        draw_annotations_cairo(cr, &doc.annotations, tf.scale, tf.ox, tf.oy);
        // Preview active mosaic blur boxes lightly while editing
        for ann in &doc.annotations {
            if let Annotation::Blur { x, y, w, h, .. } = ann {
                cr.set_source_rgba(0.169, 0.188, 0.200, 0.55);
                cr.rectangle(
                    tf.ox + x.min(x + w) * tf.scale,
                    tf.oy + y.min(y + h) * tf.scale,
                    w.abs() * tf.scale,
                    h.abs() * tf.scale,
                );
                let _ = cr.fill();
            }
        }
    }

    // Active drag preview
    if let (Some(p1), Some(p2)) = (s.drag_start, s.drag_cur) {
        let tmp = match s.active_tool {
            ToolKind::Arrow => Some(Annotation::Arrow {
                x1: p1.0, y1: p1.1, x2: p2.0, y2: p2.1,
                color: s.active_color, width: s.stroke_width,
            }),
            ToolKind::Line => Some(Annotation::Line {
                x1: p1.0, y1: p1.1, x2: p2.0, y2: p2.1,
                color: s.active_color, width: s.stroke_width,
            }),
            ToolKind::Rect => Some(Annotation::Rect {
                x: p1.0, y: p1.1, w: p2.0 - p1.0, h: p2.1 - p1.1,
                color: s.active_color, width: s.stroke_width,
            }),
            ToolKind::Freehand => Some(Annotation::Freehand {
                points: s.freehand_pts.clone(),
                color: s.active_color, width: s.stroke_width,
            }),
            ToolKind::Blur | ToolKind::Crop => {
                cr.set_source_rgba(0.831, 0.608, 0.208, 0.35);
                cr.rectangle(
                    tf.ox + p1.0.min(p2.0) * tf.scale,
                    tf.oy + p1.1.min(p2.1) * tf.scale,
                    (p2.0 - p1.0).abs() * tf.scale,
                    (p2.1 - p1.1).abs() * tf.scale,
                );
                let _ = cr.fill();
                None
            }
            _ => None,
        };
        if let Some(a) = tmp {
            draw_annotations_cairo(cr, &[a], tf.scale, tf.ox, tf.oy);
        }
    }

    // Pending crop box highlight
    if let Some((cx, cy, cw, ch)) = s.pending_crop {
        cr.set_source_rgba(0.980, 0.957, 0.925, 0.22);
        cr.rectangle(
            tf.ox + cx.min(cx + cw) * tf.scale,
            tf.oy + cy.min(cy + ch) * tf.scale,
            cw.abs() * tf.scale,
            ch.abs() * tf.scale,
        );
        let _ = cr.fill();
    }
}

fn draw_magnifier_loupe(state: &Rc<RefCell<KesitState>>, cr: &cairo::Context, aw: f64, ah: f64) {
    let s = state.borrow();
    let Some(ref patch) = s.current_patch else {
        cr.set_source_rgb(0.169, 0.188, 0.200);
        cr.rectangle(0.0, 0.0, aw, ah);
        let _ = cr.fill();
        return;
    };
    let pw = patch.width().max(1) as f64;
    let ph = patch.height().max(1) as f64;
    let cell_w = aw / pw;
    let cell_h = ah / ph;
    for (x, y, px) in patch.enumerate_pixels() {
        cr.set_source_rgb(px[0] as f64 / 255.0, px[1] as f64 / 255.0, px[2] as f64 / 255.0);
        cr.rectangle(x as f64 * cell_w, y as f64 * cell_h, cell_w + 0.5, cell_h + 0.5);
        let _ = cr.fill();
    }
    // Highlight center pixel
    let cx = (patch.width() / 2) as f64 * cell_w;
    let cy = (patch.height() / 2) as f64 * cell_h;
    cr.set_source_rgb(0.980, 0.957, 0.925);
    cr.set_line_width(2.0);
    cr.rectangle(cx, cy, cell_w, cell_h);
    let _ = cr.stroke();
}

fn rebuild_color_history(state: &Rc<RefCell<KesitState>>) {
    let (container, hist) = {
        let s = state.borrow();
        (s.hist_box.clone(), s.config.color_history.clone())
    };
    clear_box(&container);
    if hist.is_empty() {
        let empty = Label::new(Some("Henüz seçilmiş renk yok."));
        empty.add_css_class("boru-muted");
        empty.set_xalign(0.0);
        container.append(&empty);
        return;
    }
    for sample in hist {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.add_css_class("boru-card-tight");
        let dot = DrawingArea::new();
        dot.set_content_width(22);
        dot.set_content_height(22);
        let (r, g, b) = (sample.r, sample.g, sample.b);
        dot.set_draw_func(move |_, cr, w, h| {
            cr.set_source_rgb(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
            cr.arc(w as f64 / 2.0, h as f64 / 2.0, (w.min(h) as f64) / 2.0, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        });
        let lbl = Label::new(Some(&format!("{}   •   {}", sample.hex, sample.rgb)));
        lbl.add_css_class("boru-mono");
        lbl.set_hexpand(true);
        lbl.set_xalign(0.0);
        let btn_pick = make_btn("Kopyala", "boru-btn-flat");
        let st_c = state.clone();
        let samp_cl = sample.clone();
        btn_pick.connect_clicked(move |_| {
            let _ = copy_text_to_clipboard(&samp_cl.hex);
            st_c.borrow_mut().set_color(samp_cl.clone(), None, false);
            st_c.borrow()
                .shell
                .show_toast(&format!("Seçildi & kopyalandı: {}", samp_cl.hex), "ok");
        });
        row.append(&dot);
        row.append(&lbl);
        row.append(&btn_pick);
        container.append(&row);
    }
}

fn rebuild_gallery(state: &Rc<RefCell<KesitState>>) {
    let (container, dir, drop_enabled) = {
        let s = state.borrow();
        (
            s.gallery_box.clone(),
            screenshots_dir(&s.config),
            s.config.borudrop_enabled,
        )
    };
    clear_box(&container);
    let shots = list_recent_screenshots(&dir);
    if shots.is_empty() {
        let empty = Label::new(Some("Ekran görüntüleri klasörü boş."));
        empty.add_css_class("boru-muted");
        empty.set_xalign(0.0);
        container.append(&empty);
        return;
    }

    for p in shots.into_iter().take(40) {
        let card = GtkBox::new(Orientation::Horizontal, 12);
        card.add_css_class("boru-kesit-gallery-card");
        let pic = Picture::for_filename(&p);
        pic.set_content_fit(ContentFit::Cover);
        pic.set_size_request(128, 72);
        pic.set_can_shrink(true);
        card.append(&pic);

        let info_col = GtkBox::new(Orientation::Vertical, 4);
        info_col.set_hexpand(true);
        info_col.set_valign(Align::Center);
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("kesit");
        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let nl = Label::new(Some(name));
        nl.add_css_class("boru-mono");
        nl.set_xalign(0.0);
        let sl = Label::new(Some(&format_bytes(size)));
        sl.add_css_class("boru-caption");
        sl.add_css_class("boru-mono");
        sl.set_xalign(0.0);
        info_col.append(&nl);
        info_col.append(&sl);
        card.append(&info_col);

        let btn_edit = make_btn("Düzenle", "boru-btn-primary");
        let st_e = state.clone();
        let pe = p.clone();
        btn_edit.connect_clicked(move |_| {
            if let Ok(d) = image::open(&pe) {
                st_e.borrow_mut().set_document(d.to_rgba8(), Some(pe.clone()));
                switch_nav(&st_e, "editor");
            }
        });
        card.append(&btn_edit);

        let btn_cp = make_btn("Kopyala", "boru-btn");
        let pc = p.clone();
        let st_cp = state.clone();
        btn_cp.connect_clicked(move |_| {
            if let Ok(d) = image::open(&pc) {
                let ok = copy_image_to_clipboard(&d.to_rgba8());
                st_cp.borrow().shell.show_toast(
                    if ok { "Panoya kopyalandı" } else { "Panoya kopyalanamadı" },
                    if ok { "ok" } else { "warn" },
                );
            }
        });
        card.append(&btn_cp);

        if drop_enabled {
            let btn_dr = make_btn("BörüDrop", "boru-btn-flat");
            let pd = p.clone();
            let st_dr = state.clone();
            btn_dr.connect_clicked(move |_| match send_to_borudrop(std::slice::from_ref(&pd), "boru-kesit") {
                Ok(m) => st_dr.borrow().shell.show_toast(&m, "ok"),
                Err(e) => st_dr.borrow().shell.show_toast(&e, "danger"),
            });
            card.append(&btn_dr);
        }

        let btn_del = make_btn("Sil", "boru-btn-danger");
        let pdel = p.clone();
        let st_del = state.clone();
        btn_del.connect_clicked(move |_| {
            let _ = std::fs::remove_file(&pdel);
            rebuild_gallery(&st_del);
        });
        card.append(&btn_del);

        container.append(&card);
    }
}

struct CssProviderHelper {
    rules: String,
}

impl CssProviderHelper {
    fn new() -> Self {
        Self { rules: String::new() }
    }

    fn add_dot_color(&mut self, class_name: &str, hex: &str) {
        self.rules.push_str(&format!(
            "button.{class_name} {{ background-color: {hex}; }}\n"
        ));
    }

    fn install(&self) {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&self.rules);
        if let Some(display) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
    }
}

fn make_btn(label: &str, cls: &str) -> Button {
    let b = Button::with_label(label);
    b.add_css_class(cls);
    b.set_focusable(false);
    b
}

fn make_side_btn(label: &str, cls: &str) -> Button {
    let b = make_btn(label, cls);
    b.set_margin_end(10);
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

fn make_switch_row(label: &str, active: bool) -> (GtkBox, Switch) {
    let row = GtkBox::new(Orientation::Horizontal, 10);
    let lbl = Label::new(Some(label));
    lbl.set_hexpand(true);
    lbl.set_xalign(0.0);
    let sw = Switch::new();
    sw.set_active(active);
    sw.set_focusable(false);
    row.append(&lbl);
    row.append(&sw);
    (row, sw)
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

fn clear_box(b: &GtkBox) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}
