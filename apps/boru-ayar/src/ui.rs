//! BörüAyar v2.0 GTK4 Control Center UI (11 views + global Turkish-insensitive search).
//! Built on `boru-ui-rs` with 0px borderless Kum Beji / RAL 7016 geometry, 20px floating sheet,
//! connected active sidebar tab, 12px knobless bar sliders, and flat matte capsule switches.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use boru_ui_rs::{format_bytes, get_active_theme, spawn_detached, BoruWindowShell, ThemeController};
use chrono::Local;
use gtk4::gdk;
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Application, Box as GtkBox, Button, DrawingArea, DropDown, Entry,
    FileDialog, Label, Orientation, Picture, PolicyType, ProgressBar, Revealer,
    RevealerTransitionType, Scale, ScrolledWindow, Stack, StackTransitionType, StringList, Switch,
    TextView,
};

use crate::config::{
    self, BoruSettings, FaceConfig, DEFAULT_APP_SLOTS,
};
use crate::dbus_services as dbus;
use crate::ffi::{self, AudioClient, AudioSnapshot, V4l2DeviceInfo, V4l2Stream};
use crate::power_ipc;
use crate::privileged;
use crate::sysfs::{self, CpuStatSample, NetCounters};
use crate::wayfire::{self, WayfireIni};

const TABS: &[(&str, &str)] = &[
    ("overview", "Genel Bakış"),
    ("appearance", "Görünüm & Wayfire"),
    ("display", "Ekran & Monitör"),
    ("audio", "Ses (PipeWire)"),
    ("network", "Ağ & Bluetooth"),
    ("power", "Güç & Termal"),
    ("input", "Klavye & Fare"),
    ("security", "Güvenlik & BörüYüz"),
    ("storage", "Depolama & Dual-Boot"),
    ("locale", "Tarih, Dil & Kullanıcı"),
    ("system", "Uygulama & Sistem"),
];

const COMMON_TIMEZONES: &[&str] = &[
    "Europe/Istanbul",
    "UTC",
    "Europe/London",
    "Europe/Berlin",
    "Europe/Paris",
    "Europe/Amsterdam",
    "America/New_York",
    "America/Los_Angeles",
    "Asia/Tokyo",
    "Asia/Dubai",
];

struct CameraFrame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

struct RevertState {
    output_name: String,
    prev_mode: String,
    prev_scale: f64,
    prev_transform: String,
    secs_left: u32,
}

#[derive(Clone)]
struct AppCtx {
    shell: BoruWindowShell,
    theme: ThemeController,
    settings: Rc<RefCell<BoruSettings>>,
    wayfire_ini: Rc<RefCell<WayfireIni>>,
    audio: Rc<RefCell<AudioClient>>,
    updating: Rc<Cell<bool>>,
    active_tab: Rc<RefCell<String>>,
    nav_btns: Rc<RefCell<HashMap<String, Button>>>,
    stack: Stack,
    search_entry: Entry,
    search_results_box: GtkBox,
    prev_cpu: Rc<RefCell<Option<CpuStatSample>>>,
    prev_net: Rc<RefCell<HashMap<String, NetCounters>>>,
    cam_stop: Rc<RefCell<Option<Arc<AtomicBool>>>>,
    cam_pic: Picture,
    cam_status: Label,
    cam_toggle_btn: Button,
    cam_dd: DropDown,
    cam_devices: Rc<RefCell<Vec<V4l2DeviceInfo>>>,
    face_models_box: GtkBox,
    face_cfg: Rc<RefCell<FaceConfig>>,
    revert_banner: Revealer,
    revert_label: Label,
    revert_state: Rc<RefCell<Option<RevertState>>>,
    // Overview handles
    ov_cpu_val: Label,
    ov_cpu_bar: ProgressBar,
    ov_temp_val: Label,
    ov_bat_val: Label,
    ov_bat_bar: ProgressBar,
    ov_ram_val: Label,
    ov_ram_bar: ProgressBar,
    ov_vol_scale: Scale,
    ov_vol_lbl: Label,
    ov_bri_scale: Scale,
    ov_bri_lbl: Label,
    ov_air_sw: Switch,
    ov_dnd_sw: Switch,
    ov_pwr_lbl: Label,
    ov_theme_lbl: Label,
    // Appearance handles
    app_light_btn: Button,
    app_dark_btn: Button,
    // Display handles
    disp_canvas: DrawingArea,
    disp_monitors_box: GtkBox,
    disp_bri_scale: Scale,
    disp_bri_lbl: Label,
    // Audio handles
    aud_box: GtkBox,
    aud_status_lbl: Label,
    // Network handles
    net_devices_box: GtkBox,
    net_wifi_box: GtkBox,
    net_saved_box: GtkBox,
    net_bt_box: GtkBox,
    net_wifi_pass: Entry,
    net_air_sw: Switch,
    net_wifi_sw: Switch,
    net_bt_sw: Switch,
    net_bt_disc_sw: Switch,
    net_bt_adapter: Rc<RefCell<Option<String>>>,
    net_throughput_lbl: Label,
    // Power handles
    pwr_info_box: GtkBox,
    pwr_sensor_box: GtkBox,
    pwr_profile_lbl: Label,
    pwr_bat_lim_scale: Scale,
    pwr_bat_lim_lbl: Label,
    // Input handles
    inp_bindings_box: GtkBox,
    inp_kb_search: Entry,
    // Storage handles
    sto_mounts_box: GtkBox,
    sto_blocks_box: GtkBox,
    sto_udisks_box: GtkBox,
    // Locale handles
    loc_clock_lbl: Label,
    loc_date_lbl: Label,
    loc_tz_lbl: Label,
    loc_tz_dd: DropDown,
    loc_ntp_sw: Switch,
    loc_rtc_sw: Switch,
    loc_host_entry: Entry,
    // System handles
    sys_autostart_box: GtkBox,
    sys_ota_view: TextView,
}

fn clear_box(b: &GtkBox) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

fn make_heading(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-heading");
    l.set_xalign(0.0);
    l
}

fn make_section(text: &str) -> Label {
    let l = Label::new(Some(&text.to_uppercase()));
    l.add_css_class("boru-section-label");
    l.set_xalign(0.0);
    l
}

fn make_muted(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-muted");
    l.add_css_class("boru-caption");
    l.set_xalign(0.0);
    l.set_wrap(true);
    l
}

fn make_badge(text: &str, kind: &str) -> Label {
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

fn make_btn(label: &str, style: &str) -> Button {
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

fn make_card(title: &str) -> (GtkBox, GtkBox) {
    let outer = GtkBox::new(Orientation::Vertical, 10);
    outer.add_css_class("boru-card");
    if !title.is_empty() {
        let h = Label::new(Some(title));
        h.add_css_class("boru-heading");
        h.set_xalign(0.0);
        outer.append(&h);
    }
    let inner = GtkBox::new(Orientation::Vertical, 8);
    outer.append(&inner);
    (outer, inner)
}

fn make_kv_row(key: &str, val: &str) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 10);
    row.add_css_class("boru-ayar-row");
    let k = Label::new(Some(key));
    k.add_css_class("boru-muted");
    k.set_xalign(0.0);
    k.set_hexpand(true);
    k.set_ellipsize(pango::EllipsizeMode::End);
    let v = Label::new(Some(val));
    v.add_css_class("boru-mono");
    v.set_xalign(1.0);
    v.set_ellipsize(pango::EllipsizeMode::Middle);
    row.append(&k);
    row.append(&v);
    row
}

fn make_meter(fraction: f64) -> ProgressBar {
    let pb = ProgressBar::new();
    pb.add_css_class("boru-ayar-meter");
    pb.set_fraction(fraction.clamp(0.0, 1.0));
    pb.set_hexpand(true);
    pb
}

fn make_knobless_slider(min: f64, max: f64, step: f64, val: f64) -> Scale {
    let adj = Adjustment::new(val.clamp(min, max), min, max, step, step * 2.0, 0.0);
    let sc = Scale::new(Orientation::Horizontal, Some(&adj));
    sc.set_draw_value(false);
    sc.set_hexpand(true);
    sc.set_valign(Align::Center);
    sc.set_size_request(160, -1);
    sc
}

fn make_switch_row(title: &str, subtitle: &str, active: bool) -> (GtkBox, Switch) {
    let row = GtkBox::new(Orientation::Horizontal, 12);
    row.add_css_class("boru-ayar-row");
    let col = GtkBox::new(Orientation::Vertical, 2);
    col.set_hexpand(true);
    let t = Label::new(Some(title));
    t.set_xalign(0.0);
    col.append(&t);
    if !subtitle.is_empty() {
        col.append(&make_muted(subtitle));
    }
    let sw = Switch::new();
    sw.set_active(active);
    sw.set_valign(Align::Center);
    row.append(&col);
    row.append(&sw);
    (row, sw)
}

fn wrap_scroll(widget: &GtkBox) -> ScrolledWindow {
    widget.set_margin_start(22);
    widget.set_margin_end(22);
    widget.set_margin_top(20);
    widget.set_margin_bottom(24);
    let sc = ScrolledWindow::new();
    sc.set_policy(PolicyType::Never, PolicyType::Automatic);
    sc.set_hexpand(true);
    sc.set_vexpand(true);
    sc.set_child(Some(widget));
    sc
}

fn spawn_bg<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = mpsc::channel::<T>();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    let done_opt = RefCell::new(Some(done));
    glib::timeout_add_local(Duration::from_millis(35), move || {
        match rx.try_recv() {
            Ok(res) => {
                if let Some(cb) = done_opt.borrow_mut().take() {
                    cb(res);
                }
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
}

pub fn build_and_present(app: &Application, start_tab: &str) {
    let theme = ThemeController::install();
    let shell = BoruWindowShell::new(app, "Ayarlar", "Börü OS Kontrol Merkezi", 1180, 760, true);

    let settings = Rc::new(RefCell::new(BoruSettings::load()));
    let wayfire_ini = Rc::new(RefCell::new(WayfireIni::load_default()));
    let audio = Rc::new(RefCell::new(AudioClient::connect()));
    let face_cfg = Rc::new(RefCell::new(config::load_face_config()));
    let updating = Rc::new(Cell::new(false));
    let active_tab = Rc::new(RefCell::new(String::new()));
    let nav_btns = Rc::new(RefCell::new(HashMap::<String, Button>::new()));

    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // Translucent Left Sidebar (256px)
    let sidebar = GtkBox::new(Orientation::Vertical, 3);
    sidebar.add_css_class("boru-sidebar");
    sidebar.set_size_request(256, -1);

    let search_entry = Entry::new();
    search_entry.add_css_class("boru-ayar-sidebar-search");
    search_entry.set_placeholder_text(Some("Ayar ara... (Türkçe uyumlu)"));
    sidebar.append(&search_entry);

    let side_scroll = ScrolledWindow::new();
    side_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    side_scroll.set_vexpand(true);
    let side_list = GtkBox::new(Orientation::Vertical, 2);
    side_list.append(&make_section("Kontrol Merkezi"));

    let stack = Stack::new();
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(140);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    // Right floating 20px sheet
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);

    let revert_banner = Revealer::new();
    revert_banner.set_transition_type(RevealerTransitionType::SlideDown);
    revert_banner.set_reveal_child(false);
    let revert_inner = GtkBox::new(Orientation::Horizontal, 12);
    revert_inner.add_css_class("boru-ayar-revert-banner");
    revert_inner.set_margin_start(20);
    revert_inner.set_margin_end(20);
    revert_inner.set_margin_top(14);
    let revert_label = Label::new(Some("Ekran ayarı değiştirildi. 15sn içinde onaylamazsanız geri alınır."));
    revert_label.set_xalign(0.0);
    revert_label.set_hexpand(true);
    let btn_keep = make_btn("Değişikliği Koru", "primary");
    let btn_revert = make_btn("Geri Al", "default");
    revert_inner.append(&revert_label);
    revert_inner.append(&btn_revert);
    revert_inner.append(&btn_keep);
    revert_banner.set_child(Some(&revert_inner));

    sheet.append(&revert_banner);
    sheet.append(&stack);

    side_scroll.set_child(Some(&side_list));
    sidebar.append(&side_scroll);

    let wf_pill = if wayfire::is_wayfire_active() {
        make_badge("WAYFIRE IPC", "ok")
    } else {
        make_badge("WAYFIRE INI", "info")
    };
    wf_pill.set_margin_start(8);
    wf_pill.set_margin_bottom(6);
    wf_pill.set_margin_top(6);
    wf_pill.set_halign(Align::Start);
    sidebar.append(&wf_pill);

    root.append(&sidebar);
    root.append(&sheet);
    shell.set_body(&root);

    // Build shared widget handles
    let search_results_box = GtkBox::new(Orientation::Vertical, 10);

    let ctx = AppCtx {
        shell: shell.clone(),
        theme: theme.clone(),
        settings,
        wayfire_ini,
        audio,
        updating,
        active_tab,
        nav_btns,
        stack: stack.clone(),
        search_entry: search_entry.clone(),
        search_results_box: search_results_box.clone(),
        prev_cpu: Rc::new(RefCell::new(sysfs::read_cpu_stat_sample())),
        prev_net: Rc::new(RefCell::new(sysfs::read_net_dev_counters())),
        cam_stop: Rc::new(RefCell::new(None)),
        cam_pic: Picture::new(),
        cam_status: make_muted("Önizleme kapalı. Kamera yalnızca bu sekmede ve bellekte çalışır."),
        cam_toggle_btn: make_btn("Canlı Önizlemeyi Aç", "primary"),
        cam_dd: DropDown::from_strings(&["Otomatik (IR Öncelikli)"]),
        cam_devices: Rc::new(RefCell::new(Vec::new())),
        face_models_box: GtkBox::new(Orientation::Vertical, 6),
        face_cfg,
        revert_banner,
        revert_label,
        revert_state: Rc::new(RefCell::new(None)),
        ov_cpu_val: Label::new(Some("—")),
        ov_cpu_bar: make_meter(0.0),
        ov_temp_val: Label::new(Some("—")),
        ov_bat_val: Label::new(Some("—")),
        ov_bat_bar: make_meter(0.0),
        ov_ram_val: Label::new(Some("—")),
        ov_ram_bar: make_meter(0.0),
        ov_vol_scale: make_knobless_slider(0.0, 150.0, 1.0, 70.0),
        ov_vol_lbl: Label::new(Some("%—")),
        ov_bri_scale: make_knobless_slider(1.0, 100.0, 1.0, 80.0),
        ov_bri_lbl: Label::new(Some("%—")),
        ov_air_sw: Switch::new(),
        ov_dnd_sw: Switch::new(),
        ov_pwr_lbl: make_badge("BALANCED", "info"),
        ov_theme_lbl: make_badge(&get_active_theme().to_uppercase(), "info"),
        app_light_btn: Button::with_label("Kum Beji (Aydınlık)"),
        app_dark_btn: Button::with_label("RAL 7016 (Karanlık)"),
        disp_canvas: DrawingArea::new(),
        disp_monitors_box: GtkBox::new(Orientation::Vertical, 12),
        disp_bri_scale: make_knobless_slider(1.0, 100.0, 1.0, 80.0),
        disp_bri_lbl: Label::new(Some("%—")),
        aud_box: GtkBox::new(Orientation::Vertical, 12),
        aud_status_lbl: make_badge("PipeWire", "info"),
        net_devices_box: GtkBox::new(Orientation::Vertical, 8),
        net_wifi_box: GtkBox::new(Orientation::Vertical, 6),
        net_saved_box: GtkBox::new(Orientation::Vertical, 6),
        net_bt_box: GtkBox::new(Orientation::Vertical, 6),
        net_wifi_pass: Entry::new(),
        net_air_sw: Switch::new(),
        net_wifi_sw: Switch::new(),
        net_bt_sw: Switch::new(),
        net_bt_disc_sw: Switch::new(),
        net_bt_adapter: Rc::new(RefCell::new(None)),
        net_throughput_lbl: make_muted("RX: 0 B/s • TX: 0 B/s"),
        pwr_info_box: GtkBox::new(Orientation::Vertical, 6),
        pwr_sensor_box: GtkBox::new(Orientation::Vertical, 6),
        pwr_profile_lbl: make_badge("BALANCED", "info"),
        pwr_bat_lim_scale: make_knobless_slider(60.0, 100.0, 1.0, 80.0),
        pwr_bat_lim_lbl: Label::new(Some("%80")),
        inp_bindings_box: GtkBox::new(Orientation::Vertical, 6),
        inp_kb_search: Entry::new(),
        sto_mounts_box: GtkBox::new(Orientation::Vertical, 8),
        sto_blocks_box: GtkBox::new(Orientation::Vertical, 8),
        sto_udisks_box: GtkBox::new(Orientation::Vertical, 8),
        loc_clock_lbl: Label::new(Some("00:00:00")),
        loc_date_lbl: make_muted("—"),
        loc_tz_lbl: make_badge("Europe/Istanbul", "info"),
        loc_tz_dd: DropDown::from_strings(COMMON_TIMEZONES),
        loc_ntp_sw: Switch::new(),
        loc_rtc_sw: Switch::new(),
        loc_host_entry: Entry::new(),
        sys_autostart_box: GtkBox::new(Orientation::Vertical, 6),
        sys_ota_view: TextView::new(),
    };

    // Wire revert banner buttons
    {
        let c = ctx.clone();
        btn_keep.connect_clicked(move |_| {
            *c.revert_state.borrow_mut() = None;
            c.revert_banner.set_reveal_child(false);
            c.shell.show_toast("Ekran yapılandırması kalıcı olarak onaylandı.", "ok");
        });
    }
    {
        let c = ctx.clone();
        btn_revert.connect_clicked(move |_| revert_display_now(&c));
    }

    // Build all 11 tabs + search view
    let pages: Vec<(&str, GtkBox)> = vec![
        ("overview", build_overview_tab(&ctx)),
        ("appearance", build_appearance_tab(&ctx)),
        ("display", build_display_tab(&ctx)),
        ("audio", build_audio_tab(&ctx)),
        ("network", build_network_tab(&ctx)),
        ("power", build_power_tab(&ctx)),
        ("input", build_input_tab(&ctx)),
        ("security", build_security_tab(&ctx)),
        ("storage", build_storage_tab(&ctx)),
        ("locale", build_locale_tab(&ctx)),
        ("system", build_system_tab(&ctx)),
    ];

    for (key, title) in TABS {
        let btn = Button::with_label(title);
        btn.add_css_class("boru-nav-item");
        if let Some(child) = btn.child() {
            if let Ok(lbl) = child.downcast::<Label>() {
                lbl.set_xalign(0.0);
                lbl.set_ellipsize(pango::EllipsizeMode::End);
            }
        }
        let c = ctx.clone();
        let k_owned = (*key).to_string();
        btn.connect_clicked(move |_| {
            c.search_entry.set_text("");
            select_tab(&c, &k_owned);
        });
        side_list.append(&btn);
        ctx.nav_btns.borrow_mut().insert((*key).to_string(), btn);
    }

    for (key, widget) in pages {
        stack.add_named(&wrap_scroll(&widget), Some(key));
    }
    stack.add_named(&wrap_scroll(&search_results_box), Some("__search__"));

    // Wire Turkish-insensitive global search
    {
        let c = ctx.clone();
        search_entry.connect_changed(move |e| {
            let q = e.text().to_string();
            if q.trim().is_empty() {
                let cur = c.active_tab.borrow().clone();
                let target = if cur.is_empty() { "overview" } else { &cur };
                c.stack.set_visible_child_name(target);
                return;
            }
            render_search_results(&c, &q);
            c.stack.set_visible_child_name("__search__");
        });
    }

    // Stop camera cleanly on window close
    {
        let c = ctx.clone();
        shell.window.connect_close_request(move |_| {
            stop_camera_preview(&c);
            glib::Propagation::Proceed
        });
    }

    // Live 1500ms smart telemetry timer (only updates active visible tab!)
    {
        let c = ctx.clone();
        glib::timeout_add_local(Duration::from_millis(1500), move || {
            tick_live_telemetry(&c);
            glib::ControlFlow::Continue
        });
    }

    // Monitor revert countdown timer (1s)
    {
        let c = ctx.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let should_revert = {
                let mut rs = c.revert_state.borrow_mut();
                if let Some(st) = rs.as_mut() {
                    if st.secs_left <= 1 {
                        true
                    } else {
                        st.secs_left -= 1;
                        c.revert_label.set_label(&format!(
                            "Ekran ayarı değiştirildi ({}). {}sn içinde onaylamazsanız geri alınır.",
                            st.output_name, st.secs_left
                        ));
                        false
                    }
                } else {
                    false
                }
            };
            if should_revert {
                revert_display_now(&c);
            }
            glib::ControlFlow::Continue
        });
    }

    select_tab(&ctx, config::normalize_tab_key(start_tab));
    shell.present();
}

fn select_tab(ctx: &AppCtx, raw_key: &str) {
    let key = config::normalize_tab_key(raw_key);
    if key != "security" {
        stop_camera_preview(ctx);
    }
    *ctx.active_tab.borrow_mut() = key.to_string();
    ctx.stack.set_visible_child_name(key);
    for (k, b) in ctx.nav_btns.borrow().iter() {
        if k == key {
            b.add_css_class("boru-nav-item-active");
        } else {
            b.remove_css_class("boru-nav-item-active");
        }
    }
    match key {
        "overview" => refresh_overview(ctx),
        "display" => refresh_display(ctx),
        "audio" => refresh_audio(ctx),
        "network" => refresh_network_async(ctx),
        "power" => refresh_power(ctx, true),
        "input" => refresh_bindings(ctx),
        "security" => refresh_security(ctx),
        "storage" => refresh_storage(ctx),
        "locale" => refresh_locale(ctx),
        "system" => refresh_system(ctx),
        _ => {}
    }
}

fn render_search_results(ctx: &AppCtx, query: &str) {
    clear_box(&ctx.search_results_box);
    ctx.search_results_box.append(&make_heading(&format!("Arama Sonuçları: \"{query}\"")));
    let hits = config::search_settings(query);
    if hits.is_empty() {
        ctx.search_results_box.append(&make_muted("Eşleşen ayar bulunamadı. Farklı bir anahtar kelime deneyin."));
        return;
    }
    for hit in hits {
        let btn = Button::new();
        btn.add_css_class("boru-ayar-search-hit");
        let row = GtkBox::new(Orientation::Horizontal, 12);
        let col = GtkBox::new(Orientation::Vertical, 2);
        col.set_hexpand(true);
        let t = Label::new(Some(hit.title));
        t.add_css_class("boru-heading");
        t.set_xalign(0.0);
        let s = make_muted(hit.keywords);
        col.append(&t);
        col.append(&s);
        row.append(&col);
        row.append(&make_badge(hit.tab_title, "info"));
        btn.set_child(Some(&row));

        let c = ctx.clone();
        let target = hit.tab;
        btn.connect_clicked(move |_| {
            c.search_entry.set_text("");
            select_tab(&c, target);
        });
        ctx.search_results_box.append(&btn);
    }
}

fn tick_live_telemetry(ctx: &AppCtx) {
    let tab = ctx.active_tab.borrow().clone();
    match tab.as_str() {
        "overview" => refresh_overview_metrics(ctx),
        "power" => refresh_power(ctx, false),
        "locale" => {
            let now = Local::now();
            let fmt = if ctx.settings.borrow().clock_24h { "%H:%M:%S" } else { "%I:%M:%S %p" };
            ctx.loc_clock_lbl.set_label(&now.format(fmt).to_string());
            ctx.loc_date_lbl.set_label(&now.format("%d.%m.%Y").to_string());
        }
        "network" => {
            let cur = sysfs::read_net_dev_counters();
            let mut prev = ctx.prev_net.borrow_mut();
            let mut rx_rate = 0u64;
            let mut tx_rate = 0u64;
            for (iface, val) in &cur {
                if iface == "lo" {
                    continue;
                }
                if let Some(p) = prev.get(iface) {
                    rx_rate = rx_rate.saturating_add(val.rx_bytes.saturating_sub(p.rx_bytes));
                    tx_rate = tx_rate.saturating_add(val.tx_bytes.saturating_sub(p.tx_bytes));
                }
            }
            *prev = cur;
            let rx_s = (rx_rate as f64 / 1.5) as u64;
            let tx_s = (tx_rate as f64 / 1.5) as u64;
            ctx.net_throughput_lbl.set_label(&format!(
                "Canlı Trafik → RX: {}/s • TX: {}/s",
                format_bytes(rx_s),
                format_bytes(tx_s)
            ));
        }
        _ => {}
    }
}

/* ---------------- 1. OVERVIEW TAB ---------------- */

fn build_overview_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 18);
    let hdr = GtkBox::new(Orientation::Horizontal, 10);
    hdr.append(&make_heading("Genel Bakış"));
    let sp = GtkBox::new(Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    hdr.append(&sp);
    let uname = ffi::uname_info();
    hdr.append(&make_badge(&format!("{} {}", uname.sysname, uname.release), "info"));
    box_.append(&hdr);

    // Hero Metric Strip
    let hero = GtkBox::new(Orientation::Horizontal, 14);
    hero.set_homogeneous(true);

    let cpu_card = GtkBox::new(Orientation::Vertical, 6);
    cpu_card.add_css_class("boru-ayar-hero-card");
    cpu_card.append(&make_section("İşlemci & Isı"));
    ctx.ov_cpu_val.add_css_class("boru-ayar-metric-val");
    ctx.ov_cpu_val.set_xalign(0.0);
    cpu_card.append(&ctx.ov_cpu_val);
    cpu_card.append(&ctx.ov_cpu_bar);
    ctx.ov_temp_val.add_css_class("boru-mono");
    ctx.ov_temp_val.add_css_class("boru-caption");
    ctx.ov_temp_val.set_xalign(0.0);
    cpu_card.append(&ctx.ov_temp_val);

    let mem_card = GtkBox::new(Orientation::Vertical, 6);
    mem_card.add_css_class("boru-ayar-hero-card");
    mem_card.append(&make_section("Bellek (RAM)"));
    ctx.ov_ram_val.add_css_class("boru-ayar-metric-val");
    ctx.ov_ram_val.set_xalign(0.0);
    mem_card.append(&ctx.ov_ram_val);
    mem_card.append(&ctx.ov_ram_bar);
    mem_card.append(&make_muted("/proc/meminfo canlı ölçüm"));

    let bat_card = GtkBox::new(Orientation::Vertical, 6);
    bat_card.add_css_class("boru-ayar-hero-card");
    bat_card.append(&make_section("Batarya & Güç"));
    ctx.ov_bat_val.add_css_class("boru-ayar-metric-val");
    ctx.ov_bat_val.set_xalign(0.0);
    bat_card.append(&ctx.ov_bat_val);
    bat_card.append(&ctx.ov_bat_bar);
    bat_card.append(&ctx.ov_pwr_lbl);

    hero.append(&cpu_card);
    hero.append(&mem_card);
    hero.append(&bat_card);
    box_.append(&hero);

    // Quick Controls
    let (qcard, qin) = make_card("Hızlı Sistem Kontrolleri");

    let t_row = GtkBox::new(Orientation::Horizontal, 10);
    t_row.add_css_class("boru-ayar-row");
    let tl = Label::new(Some("Sistem Teması"));
    tl.set_hexpand(true);
    tl.set_xalign(0.0);
    t_row.append(&tl);
    t_row.append(&ctx.ov_theme_lbl);
    let b_light = make_btn("Kum Beji", "default");
    let b_dark = make_btn("RAL 7016", "primary");
    {
        let c = ctx.clone();
        b_light.connect_clicked(move |_| apply_theme_change(&c, "light"));
    }
    {
        let c = ctx.clone();
        b_dark.connect_clicked(move |_| apply_theme_change(&c, "dark"));
    }
    t_row.append(&b_light);
    t_row.append(&b_dark);
    qin.append(&t_row);

    let p_row = GtkBox::new(Orientation::Horizontal, 10);
    p_row.add_css_class("boru-ayar-row");
    let pl = Label::new(Some("Güç Profili (boru-powerd)"));
    pl.set_hexpand(true);
    pl.set_xalign(0.0);
    p_row.append(&pl);
    for (pk, lbl) in [("arm", "ARM"), ("balanced", "Balanced"), ("turbo", "Turbo")] {
        let pb = make_btn(lbl, "default");
        let c = ctx.clone();
        pb.connect_clicked(move |_| {
            match power_ipc::set_power_profile(pk) {
                Ok(msg) => c.shell.show_toast(&msg, "ok"),
                Err(err) => c.shell.show_toast(&err, "warn"),
            }
            refresh_overview_metrics(&c);
        });
        p_row.append(&pb);
    }
    qin.append(&p_row);

    // Master Volume Slider
    let v_row = GtkBox::new(Orientation::Horizontal, 12);
    v_row.add_css_class("boru-ayar-row");
    let vl = Label::new(Some("Ana Ses"));
    vl.set_size_request(110, -1);
    vl.set_xalign(0.0);
    ctx.ov_vol_lbl.add_css_class("boru-mono");
    ctx.ov_vol_lbl.set_size_request(52, -1);
    ctx.ov_vol_lbl.set_xalign(1.0);
    v_row.append(&vl);
    v_row.append(&ctx.ov_vol_scale);
    v_row.append(&ctx.ov_vol_lbl);
    {
        let c = ctx.clone();
        ctx.ov_vol_scale.connect_value_changed(move |sc| {
            if c.updating.get() {
                return;
            }
            let pct = sc.value().round() as u32;
            c.ov_vol_lbl.set_label(&format!("%{pct}"));
            let aud = c.audio.borrow();
            let snap = aud.snapshot();
            if let Some(sink) = snap.sinks.iter().find(|s| s.is_default).or_else(|| snap.sinks.first()) {
                let _ = aud.set_sink_volume(sink.index, pct, sink.balance);
            }
        });
    }
    qin.append(&v_row);

    // Brightness Slider
    let br_row = GtkBox::new(Orientation::Horizontal, 12);
    br_row.add_css_class("boru-ayar-row");
    let bl = Label::new(Some("Parlaklık"));
    bl.set_size_request(110, -1);
    bl.set_xalign(0.0);
    ctx.ov_bri_lbl.add_css_class("boru-mono");
    ctx.ov_bri_lbl.set_size_request(52, -1);
    ctx.ov_bri_lbl.set_xalign(1.0);
    br_row.append(&bl);
    br_row.append(&ctx.ov_bri_scale);
    br_row.append(&ctx.ov_bri_lbl);
    {
        let c = ctx.clone();
        ctx.ov_bri_scale.connect_value_changed(move |sc| {
            if c.updating.get() {
                return;
            }
            let pct = sc.value().round().clamp(1.0, 100.0) as u32;
            c.ov_bri_lbl.set_label(&format!("%{pct}"));
            apply_backlight_percent(&c, pct);
        });
    }
    qin.append(&br_row);

    let air_row = GtkBox::new(Orientation::Horizontal, 12);
    air_row.add_css_class("boru-ayar-row");
    let al = Label::new(Some("Uçak Modu (Doğrudan /dev/rfkill)"));
    al.set_hexpand(true);
    al.set_xalign(0.0);
    ctx.ov_air_sw.set_valign(Align::Center);
    air_row.append(&al);
    air_row.append(&ctx.ov_air_sw);
    {
        let c = ctx.clone();
        ctx.ov_air_sw.connect_state_set(move |_, state| {
            if !c.updating.get() {
                toggle_airplane_mode(&c, state);
            }
            glib::Propagation::Proceed
        });
    }
    qin.append(&air_row);

    let dnd_row = GtkBox::new(Orientation::Horizontal, 12);
    dnd_row.add_css_class("boru-ayar-row");
    let dl = Label::new(Some("Rahatsız Etme (Bildirimleri Sustur)"));
    dl.set_hexpand(true);
    dl.set_xalign(0.0);
    ctx.ov_dnd_sw.set_valign(Align::Center);
    dnd_row.append(&dl);
    dnd_row.append(&ctx.ov_dnd_sw);
    {
        let c = ctx.clone();
        ctx.ov_dnd_sw.connect_state_set(move |_, state| {
            if !c.updating.get() {
                let mut s = c.settings.borrow_mut();
                s.dnd_enabled = state;
                let _ = s.save();
                c.shell.show_toast(
                    if state { "Rahatsız Etme açıldı." } else { "Rahatsız Etme kapatıldı." },
                    "info",
                );
            }
            glib::Propagation::Proceed
        });
    }
    qin.append(&dnd_row);

    box_.append(&qcard);

    // Quick Jumps
    let (jcard, jin) = make_card("Sık Kullanılan Kategoriler");
    let jrow = GtkBox::new(Orientation::Horizontal, 10);
    for (k, lbl) in [
        ("display", "Ekran & Gece Işığı"),
        ("network", "Wi-Fi & Bluetooth"),
        ("security", "BörüYüz & Gizlilik"),
        ("storage", "Dual-Boot NTFS"),
        ("system", "Btrfs OTA"),
    ] {
        let b = make_btn(lbl, "default");
        let c = ctx.clone();
        b.connect_clicked(move |_| select_tab(&c, k));
        jrow.append(&b);
    }
    jin.append(&jrow);
    box_.append(&jcard);

    box_
}

fn refresh_overview(ctx: &AppCtx) {
    refresh_overview_metrics(ctx);
}

fn refresh_overview_metrics(ctx: &AppCtx) {
    let cur_cpu = sysfs::read_cpu_stat_sample();
    let usage = if let (Some(p), Some(c)) = (ctx.prev_cpu.borrow().as_ref(), cur_cpu.as_ref()) {
        sysfs::cpu_usage_pct(p, c)
    } else {
        0.0
    };
    *ctx.prev_cpu.borrow_mut() = cur_cpu;
    ctx.ov_cpu_val.set_label(&format!("%{usage:.0}"));
    ctx.ov_cpu_bar.set_fraction((usage / 100.0).clamp(0.0, 1.0));

    let (temps, _) = sysfs::read_thermals_and_fans();
    if let Some(t) = temps.first() {
        ctx.ov_temp_val.set_label(&format!("{:.1}°C • {}", t.temp_c, t.label));
    } else {
        ctx.ov_temp_val.set_label("Termal sensör bekleniyor");
    }

    let mem = sysfs::read_memory_info();
    ctx.ov_ram_val.set_label(&format_bytes(mem.used_bytes()));
    ctx.ov_ram_bar.set_fraction(mem.used_ratio());

    let bat = sysfs::read_battery_info();
    if bat.present {
        let cap = bat.capacity.unwrap_or(0);
        ctx.ov_bat_val.set_label(&format!("%{cap}"));
        ctx.ov_bat_bar.set_fraction((cap as f64 / 100.0).clamp(0.0, 1.0));
    } else {
        ctx.ov_bat_val.set_label("AC");
        ctx.ov_bat_bar.set_fraction(1.0);
    }

    let pst = power_ipc::get_power_status();
    ctx.ov_pwr_lbl.set_label(&format!(
        "{}{}",
        pst.profile.to_uppercase(),
        pst.watts.map(|w| format!(" • {w:.1}W")).unwrap_or_default()
    ));

    ctx.updating.set(true);
    let max_vol = if ctx.settings.borrow().over_amplify { 150.0 } else { 100.0 };
    ctx.ov_vol_scale.set_range(0.0, max_vol);
    let snap = ctx.audio.borrow().snapshot();
    if let Some(sink) = snap.sinks.iter().find(|s| s.is_default).or_else(|| snap.sinks.first()) {
        ctx.ov_vol_scale.set_value(sink.volume_pct as f64);
        ctx.ov_vol_lbl.set_label(&format!("%{}", sink.volume_pct));
    } else {
        ctx.ov_vol_lbl.set_label("—");
    }

    let bls = sysfs::list_backlights();
    if let Some(bl) = bls.first() {
        ctx.ov_bri_scale.set_sensitive(true);
        ctx.ov_bri_scale.set_value(bl.percent() as f64);
        ctx.ov_bri_lbl.set_label(&format!("%{}", bl.percent()));
    } else {
        ctx.ov_bri_scale.set_sensitive(false);
        ctx.ov_bri_lbl.set_label("Harici");
    }

    ctx.ov_air_sw.set_active(sysfs::is_airplane_mode_active());
    ctx.ov_dnd_sw.set_active(ctx.settings.borrow().dnd_enabled);
    ctx.ov_theme_lbl.set_label(&get_active_theme().to_uppercase());
    ctx.updating.set(false);
}

fn apply_theme_change(ctx: &AppCtx, mode: &str) {
    let settings = ctx.settings.borrow().clone();
    match config::apply_system_theme(mode, &settings) {
        Ok(()) => {
            ctx.theme.apply(mode);
            ctx.ov_theme_lbl.set_label(&mode.to_uppercase());
            let bg = if mode == "dark" { "#2B3033" } else { "#F2E6D8" };
            let _ = wayfire::set_wayfire_option_live("core", "background_color", bg.into());
            if mode == "light" {
                ctx.app_light_btn.add_css_class("boru-ayar-swatch-active");
                ctx.app_dark_btn.remove_css_class("boru-ayar-swatch-active");
            } else {
                ctx.app_dark_btn.add_css_class("boru-ayar-swatch-active");
                ctx.app_light_btn.remove_css_class("boru-ayar-swatch-active");
            }
            ctx.shell.show_toast(&format!("Tema uygulandı: {}", if mode == "dark" { "RAL 7016" } else { "Kum Beji" }), "ok");
        }
        Err(e) => ctx.shell.show_toast(&e, "danger"),
    }
}

/* ---------------- 2. APPEARANCE & WAYFIRE TAB ---------------- */

fn build_appearance_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    box_.append(&make_heading("Görünüm & Wayfire Efektleri"));

    let (tcard, tin) = make_card("Börü OS Yüzey Teması");
    let sw_row = GtkBox::new(Orientation::Horizontal, 14);
    sw_row.set_homogeneous(true);
    ctx.app_light_btn.add_css_class("boru-ayar-swatch-light");
    ctx.app_dark_btn.add_css_class("boru-ayar-swatch-dark");
    {
        let c = ctx.clone();
        ctx.app_light_btn.connect_clicked(move |_| apply_theme_change(&c, "light"));
    }
    {
        let c = ctx.clone();
        ctx.app_dark_btn.connect_clicked(move |_| apply_theme_change(&c, "dark"));
    }
    sw_row.append(&ctx.app_light_btn);
    sw_row.append(&ctx.app_dark_btn);
    tin.append(&sw_row);
    tin.append(&make_muted("Tema değişikliği GTK4, GTK3, Foot, Gecko ve Wayfire arka planına anında yansır."));
    box_.append(&tcard);

    let (fcard, fin) = make_card("Tipografi, Simgeler & Duvar Kağıdı");
    let cur_pt = ctx.settings.borrow().font_size_pt;
    let frow = GtkBox::new(Orientation::Horizontal, 12);
    frow.add_css_class("boru-ayar-row");
    let fl = Label::new(Some("IBM Plex Sans Boyutu"));
    fl.set_size_request(180, -1);
    fl.set_xalign(0.0);
    let fscale = make_knobless_slider(8.0, 18.0, 1.0, cur_pt as f64);
    let fval = Label::new(Some(&format!("{cur_pt}pt")));
    fval.add_css_class("boru-mono");
    fval.set_size_request(46, -1);
    let fsave = make_btn("Kaydet", "primary");
    {
        let fv = fval.clone();
        fscale.connect_value_changed(move |s| fv.set_label(&format!("{}pt", s.value().round() as u32)));
    }
    {
        let c = ctx.clone();
        let fs = fscale.clone();
        fsave.connect_clicked(move |_| {
            let pt = fs.value().round() as u32;
            let snap_s = {
                let mut s = c.settings.borrow_mut();
                s.font_size_pt = pt;
                let _ = s.save();
                s.clone()
            };
            let _ = config::sync_gtk_settings(&get_active_theme(), &snap_s, &config::xdg_config_home());
            c.shell.show_toast(&format!("Yazı boyutu {pt}pt kaydedildi."), "ok");
        });
    }
    frow.append(&fl);
    frow.append(&fscale);
    frow.append(&fval);
    frow.append(&fsave);
    fin.append(&frow);

    let wrow = GtkBox::new(Orientation::Horizontal, 10);
    wrow.add_css_class("boru-ayar-row");
    let wl = Label::new(Some("Duvar Kağıdı"));
    wl.set_size_request(120, -1);
    wl.set_xalign(0.0);
    let wp_entry = Entry::new();
    wp_entry.set_hexpand(true);
    wp_entry.set_placeholder_text(Some("/usr/share/backgrounds/..."));
    wp_entry.set_text(&ctx.settings.borrow().wallpaper_path);
    let wp_pick = make_btn("Seç", "default");
    let wp_apply = make_btn("Uygula", "primary");
    {
        let c = ctx.clone();
        let we = wp_entry.clone();
        wp_pick.connect_clicked(move |_| {
            let dlg = FileDialog::builder().title("Duvar Kağıdı Seç").build();
            let we2 = we.clone();
            let win = c.shell.window.clone();
            dlg.open(Some(&win), gtk4::gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(p) = file.path() {
                        we2.set_text(&p.display().to_string());
                    }
                }
            });
        });
    }
    {
        let c = ctx.clone();
        let we = wp_entry.clone();
        wp_apply.connect_clicked(move |_| {
            let path = we.text().trim().to_string();
            {
                let mut s = c.settings.borrow_mut();
                s.wallpaper_path = path.clone();
                let _ = s.save();
            }
            if !path.is_empty() {
                let mut ini = c.wayfire_ini.borrow_mut();
                ini.set("autostart", "wallpaper", &format!("swaybg -i {path} -m fill"));
                let _ = ini.save_atomic();
            }
            c.shell.show_toast("Duvar kağıdı Wayfire oturumuna kaydedildi.", "ok");
        });
    }
    wrow.append(&wl);
    wrow.append(&wp_entry);
    wrow.append(&wp_pick);
    wrow.append(&wp_apply);
    fin.append(&wrow);

    fin.append(&make_kv_row("Simge Teması", &ctx.settings.borrow().icon_theme));
    fin.append(&make_kv_row("Sans Tipografi", "IBM Plex Sans"));
    fin.append(&make_kv_row("Eşaralıklı Tipografi", "JetBrains Mono"));
    box_.append(&fcard);

    // Wayfire Effects Card
    let (wfcard, wfin) = make_card("Wayfire Kompozitör Efektleri (wayfire.ini)");
    let blur_on = ctx.wayfire_ini.borrow().plugin_enabled("blur");
    let (b_row, b_sw) = make_switch_row(
        "Kawase Mat Bulanıklık (blur)",
        "Yarı saydam kabuk arkasına kompozitör düzeyinde mat bulanıklık ekler.",
        blur_on,
    );
    {
        let c = ctx.clone();
        b_sw.connect_state_set(move |_, st| {
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set_plugin_enabled("blur", st);
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("core", "plugins", ini.get("core", "plugins").unwrap_or("").into());
            c.shell.show_toast(if st { "Wayfire blur açıldı." } else { "Wayfire blur kapatıldı." }, "ok");
            glib::Propagation::Proceed
        });
    }
    wfin.append(&b_row);

    let passes = {
        let wf = ctx.wayfire_ini.borrow();
        wf.get("blur", "kawase_iterations")
            .or_else(|| wf.get("blur", "kawase_passes"))
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(3.0)
    };
    let p_row = GtkBox::new(Orientation::Horizontal, 12);
    p_row.add_css_class("boru-ayar-row");
    p_row.append(&Label::new(Some("Bulanıklık Geçişi (Iterations)")));
    let p_sc = make_knobless_slider(1.0, 6.0, 1.0, passes);
    let p_lbl = Label::new(Some(&format!("{passes:.0}")));
    p_lbl.add_css_class("boru-mono");
    p_row.append(&p_sc);
    p_row.append(&p_lbl);
    {
        let c = ctx.clone();
        let pl = p_lbl.clone();
        p_sc.connect_value_changed(move |s| {
            let v = s.value().round() as i64;
            pl.set_label(&v.to_string());
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set("blur", "kawase_iterations", &v.to_string());
            ini.set("blur", "kawase_passes", &v.to_string());
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("blur", "kawase_iterations", v.into());
        });
    }
    wfin.append(&p_row);

    let rad = ctx.wayfire_ini.borrow().get("decoration", "corner_radius").and_then(|v| v.parse::<f64>().ok()).unwrap_or(20.0);
    let r_row = GtkBox::new(Orientation::Horizontal, 12);
    r_row.add_css_class("boru-ayar-row");
    r_row.append(&Label::new(Some("Pencere Köşe Yarıçapı")));
    let r_sc = make_knobless_slider(0.0, 24.0, 1.0, rad);
    let r_lbl = Label::new(Some(&format!("{rad:.0}px")));
    r_lbl.add_css_class("boru-mono");
    r_row.append(&r_sc);
    r_row.append(&r_lbl);
    {
        let c = ctx.clone();
        let rl = r_lbl.clone();
        r_sc.connect_value_changed(move |s| {
            let v = s.value().round() as i64;
            rl.set_label(&format!("{v}px"));
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set("decoration", "corner_radius", &v.to_string());
            ini.set("decoration", "border_size", "0");
            let _ = ini.save_atomic();
        });
    }
    wfin.append(&r_row);

    let dur_raw = ctx.wayfire_ini.borrow().get("animate", "duration").unwrap_or("200ms").to_string();
    let dur_val: f64 = dur_raw.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(200.0);
    let d_row = GtkBox::new(Orientation::Horizontal, 12);
    d_row.add_css_class("boru-ayar-row");
    d_row.append(&Label::new(Some("Animasyon Süresi (ms)")));
    let d_sc = make_knobless_slider(0.0, 350.0, 10.0, dur_val);
    let d_lbl = Label::new(Some(&format!("{dur_val:.0}ms")));
    d_lbl.add_css_class("boru-mono");
    d_row.append(&d_sc);
    d_row.append(&d_lbl);
    {
        let c = ctx.clone();
        let dl = d_lbl.clone();
        d_sc.connect_value_changed(move |s| {
            let v = s.value().round() as i64;
            dl.set_label(&format!("{v}ms"));
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set("animate", "duration", &format!("{v}ms circle"));
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("animate", "duration", format!("{v}ms circle").into());
        });
    }
    wfin.append(&d_row);

    box_.append(&wfcard);
    box_
}

/* ---------------- 3. DISPLAY & MONITOR TAB ---------------- */

fn build_display_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    let hdr = GtkBox::new(Orientation::Horizontal, 10);
    hdr.append(&make_heading("Ekran & Monitör (DRM/EDID + Wayfire IPC)"));
    let sp = GtkBox::new(Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    hdr.append(&sp);
    let btn_ref = make_btn("Yenile", "default");
    {
        let c = ctx.clone();
        btn_ref.connect_clicked(move |_| refresh_display(&c));
    }
    hdr.append(&btn_ref);
    box_.append(&hdr);

    // Visual Monitor Topology
    ctx.disp_canvas.set_content_height(130);
    ctx.disp_canvas.add_css_class("boru-card-tight");
    let c_draw = ctx.clone();
    ctx.disp_canvas.set_draw_func(move |_, cr, w, h| {
        let is_dark = get_active_theme() == "dark";
        if is_dark {
            cr.set_source_rgb(0.19, 0.215, 0.23);
        } else {
            cr.set_source_rgb(0.91, 0.855, 0.788);
        }
        let _ = cr.paint();

        let outputs = wayfire::list_wayfire_outputs();
        let drms = sysfs::list_drm_connectors();
        let count = if !outputs.is_empty() { outputs.len() } else { drms.len().max(1) };
        let pad = 16.0;
        let box_w = ((w as f64 - pad * (count as f64 + 1.0)) / count as f64).min(240.0);
        let box_h = (h as f64 - 36.0).max(60.0);

        for i in 0..count {
            let x = pad + i as f64 * (box_w + pad);
            let y = (h as f64 - box_h) * 0.5;
            if is_dark {
                cr.set_source_rgb(0.22, 0.243, 0.258);
            } else {
                cr.set_source_rgb(0.98, 0.957, 0.925);
            }
            cr.rectangle(x, y, box_w, box_h);
            let _ = cr.fill();

            if is_dark {
                cr.set_source_rgb(0.949, 0.902, 0.847);
            } else {
                cr.set_source_rgb(0.168, 0.188, 0.2);
            }
            let title = if let Some(o) = outputs.get(i) {
                format!("{} • {}×{}", o.name, o.width, o.height)
            } else if let Some(d) = drms.get(i) {
                d.name.clone()
            } else {
                "Sanal Ekran".into()
            };
            cr.move_to(x + 12.0, y + box_h * 0.5 + 4.0);
            let _ = cr.show_text(&title);
        }
        let _ = &c_draw;
    });
    box_.append(&ctx.disp_canvas);

    box_.append(&ctx.disp_monitors_box);

    // Kernel Backlight & Night Light
    let (lcard, lin) = make_card("Parlaklık & Gece Işığı");
    let brow = GtkBox::new(Orientation::Horizontal, 12);
    brow.add_css_class("boru-ayar-row");
    brow.append(&Label::new(Some("Ekran Parlaklığı")));
    ctx.disp_bri_lbl.add_css_class("boru-mono");
    ctx.disp_bri_lbl.set_size_request(52, -1);
    brow.append(&ctx.disp_bri_scale);
    brow.append(&ctx.disp_bri_lbl);
    {
        let c = ctx.clone();
        ctx.disp_bri_scale.connect_value_changed(move |sc| {
            if c.updating.get() {
                return;
            }
            let pct = sc.value().round().clamp(1.0, 100.0) as u32;
            c.disp_bri_lbl.set_label(&format!("%{pct}"));
            apply_backlight_percent(&c, pct);
        });
    }
    lin.append(&brow);

    let nl_on = ctx.settings.borrow().night_light_enabled;
    let (nl_row, nl_sw) = make_switch_row(
        "Gece Işığı (Renk Sıcaklığı)",
        "Akşam saatlerinde göz yorgunluğunu azaltmak için sıcak renk tonu uygular.",
        nl_on,
    );
    {
        let c = ctx.clone();
        nl_sw.connect_state_set(move |_, st| {
            let mut s = c.settings.borrow_mut();
            s.night_light_enabled = st;
            let _ = s.save();
            c.shell.show_toast(if st { "Gece Işığı etkinleştirildi." } else { "Gece Işığı kapatıldı." }, "info");
            glib::Propagation::Proceed
        });
    }
    lin.append(&nl_row);

    let nl_k = ctx.settings.borrow().night_light_temp_k;
    let k_row = GtkBox::new(Orientation::Horizontal, 12);
    k_row.add_css_class("boru-ayar-row");
    k_row.append(&Label::new(Some("Renk Sıcaklığı (K)")));
    let k_sc = make_knobless_slider(2700.0, 6500.0, 100.0, nl_k as f64);
    let k_lbl = Label::new(Some(&format!("{nl_k}K")));
    k_lbl.add_css_class("boru-mono");
    k_row.append(&k_sc);
    k_row.append(&k_lbl);
    {
        let c = ctx.clone();
        let kl = k_lbl.clone();
        k_sc.connect_value_changed(move |sc| {
            let k = sc.value().round() as u32;
            kl.set_label(&format!("{k}K"));
            let mut s = c.settings.borrow_mut();
            s.night_light_temp_k = k;
            let _ = s.save();
        });
    }
    lin.append(&k_row);

    let sch_row = GtkBox::new(Orientation::Horizontal, 12);
    sch_row.add_css_class("boru-ayar-row");
    let sch_lbl = Label::new(Some("Gece Işığı Zamanlaması"));
    sch_lbl.set_hexpand(true);
    sch_lbl.set_xalign(0.0);
    let sch_items = ["Gün Batımı – Gün Doğumu", "Her Zaman Açık", "El İle"];
    let sch_keys = ["sunset", "always", "manual"];
    let sch_dd = DropDown::from_strings(&sch_items);
    let cur_sch = ctx.settings.borrow().night_light_schedule.clone();
    if let Some(pos) = sch_keys.iter().position(|k| *k == cur_sch) {
        sch_dd.set_selected(pos as u32);
    }
    {
        let c = ctx.clone();
        sch_dd.connect_selected_notify(move |dd| {
            let idx = dd.selected() as usize;
            if let Some(&key) = sch_keys.get(idx) {
                let mut s = c.settings.borrow_mut();
                s.night_light_schedule = key.to_string();
                let _ = s.save();
                c.shell.show_toast(&format!("Gece Işığı zamanlaması: {}", sch_items[idx]), "ok");
            }
        });
    }
    sch_row.append(&sch_lbl);
    sch_row.append(&sch_dd);
    lin.append(&sch_row);

    box_.append(&lcard);
    box_
}

fn apply_backlight_percent(ctx: &AppCtx, pct: u32) {
    let bls = sysfs::list_backlights();
    let Some(bl) = bls.first() else {
        return;
    };
    let val = bl.value_for_percent(pct);
    let payload = format!("{}:{val}", bl.name);
    if let Err(err) = privileged::apply_sysfs_or_pkexec("backlight", &payload) {
        ctx.shell.show_toast(&err, "warn");
    }
}

fn refresh_display(ctx: &AppCtx) {
    ctx.disp_canvas.queue_draw();
    clear_box(&ctx.disp_monitors_box);

    let bls = sysfs::list_backlights();
    ctx.updating.set(true);
    if let Some(bl) = bls.first() {
        ctx.disp_bri_scale.set_sensitive(true);
        ctx.disp_bri_scale.set_value(bl.percent() as f64);
        ctx.disp_bri_lbl.set_label(&format!("%{}", bl.percent()));
    } else {
        ctx.disp_bri_scale.set_sensitive(false);
        ctx.disp_bri_lbl.set_label("Yok");
    }
    ctx.updating.set(false);

    let wf_outs = wayfire::list_wayfire_outputs();
    let drms = sysfs::list_drm_connectors();

    if wf_outs.is_empty() && drms.is_empty() {
        let (ec, ein) = make_card("Monitör Algılanmadı");
        ein.append(&make_muted("Aktif Wayfire çıkışı veya DRM bağlayıcısı bulunamadı (headless ortam)."));
        ctx.disp_monitors_box.append(&ec);
        return;
    }

    let names: Vec<String> = if !wf_outs.is_empty() {
        wf_outs.iter().map(|o| o.name.clone()).collect()
    } else {
        drms.iter().map(|d| d.name.clone()).collect()
    };

    for name in names {
        let drm = drms.iter().find(|d| d.name == name);
        let wf = wf_outs.iter().find(|o| o.name == name);
        let title = if let Some(ed) = drm.and_then(|d| d.edid.as_ref()) {
            format!("{name} • {} {} ({}×{}mm)", ed.vendor, ed.model, ed.width_mm, ed.height_mm)
        } else {
            format!("Monitör: {name}")
        };
        let (card, cin) = make_card(&title);

        let cur_mode = wf
            .map(|o| format!("{}x{}@{:.0}", o.width, o.height, o.refresh_hz))
            .or_else(|| drm.and_then(|d| d.modes.first().cloned()))
            .unwrap_or_else(|| "1920x1080@60".into());
        let cur_scale = wf.map(|o| o.scale).unwrap_or(1.0);
        let cur_tf = wf.map(|o| o.transform.clone()).unwrap_or_else(|| "normal".into());

        cin.append(&make_kv_row("Aktif Mod", &format!("{cur_mode} • Ölçek {cur_scale:.2}× • {cur_tf}")));

        let ctrl = GtkBox::new(Orientation::Horizontal, 10);
        let mode_e = Entry::new();
        mode_e.set_text(&cur_mode);
        mode_e.set_width_chars(16);
        let sc_slider = make_knobless_slider(0.75, 2.0, 0.25, cur_scale);
        let sc_lbl = Label::new(Some(&format!("{cur_scale:.2}×")));
        sc_lbl.add_css_class("boru-mono");
        {
            let sl = sc_lbl.clone();
            sc_slider.connect_value_changed(move |s| sl.set_label(&format!("{:.2}×", s.value())));
        }
        let rot_items = ["normal", "90", "180", "270"];
        let rot_dd = DropDown::from_strings(&rot_items);
        let rot_idx = rot_items.iter().position(|r| *r == cur_tf).unwrap_or(0) as u32;
        rot_dd.set_selected(rot_idx);

        let apply_b = make_btn("Uygula (15sn Korumalı)", "primary");
        {
            let c = ctx.clone();
            let nm = name.clone();
            let pm = cur_mode.clone();
            let ptf = cur_tf.clone();
            let me = mode_e.clone();
            let scs = sc_slider.clone();
            let rdd = rot_dd.clone();
            apply_b.connect_clicked(move |_| {
                let new_mode = me.text().trim().to_string();
                let new_scale = scs.value();
                let new_tf = rot_items[rdd.selected() as usize].to_string();
                {
                    let mut ini = c.wayfire_ini.borrow_mut();
                    ini.set_output_mode(&nm, &new_mode, new_scale, &new_tf, None);
                    let _ = ini.save_atomic();
                }
                let sec = format!("output:{nm}");
                let _ = wayfire::set_wayfire_option_live(&sec, "mode", new_mode.clone().into());
                let _ = wayfire::set_wayfire_option_live(&sec, "scale", new_scale.into());
                let _ = wayfire::set_wayfire_option_live(&sec, "transform", new_tf.into());

                *c.revert_state.borrow_mut() = Some(RevertState {
                    output_name: nm.clone(),
                    prev_mode: pm.clone(),
                    prev_scale: cur_scale,
                    prev_transform: ptf.clone(),
                    secs_left: 15,
                });
                c.revert_label.set_label(&format!(
                    "Ekran ayarı değiştirildi ({nm}). 15sn içinde onaylamazsanız geri alınır."
                ));
                c.revert_banner.set_reveal_child(true);
            });
        }

        ctrl.append(&Label::new(Some("Mod:")));
        ctrl.append(&mode_e);
        ctrl.append(&Label::new(Some("Ölçek:")));
        ctrl.append(&sc_slider);
        ctrl.append(&sc_lbl);
        ctrl.append(&rot_dd);
        ctrl.append(&apply_b);
        cin.append(&ctrl);

        ctx.disp_monitors_box.append(&card);
    }
}

fn revert_display_now(ctx: &AppCtx) {
    let maybe = ctx.revert_state.borrow_mut().take();
    ctx.revert_banner.set_reveal_child(false);
    if let Some(st) = maybe {
        let mut ini = ctx.wayfire_ini.borrow_mut();
        ini.set_output_mode(&st.output_name, &st.prev_mode, st.prev_scale, &st.prev_transform, None);
        let _ = ini.save_atomic();
        let sec = format!("output:{}", st.output_name);
        let _ = wayfire::set_wayfire_option_live(&sec, "mode", st.prev_mode.into());
        let _ = wayfire::set_wayfire_option_live(&sec, "scale", st.prev_scale.into());
        let _ = wayfire::set_wayfire_option_live(&sec, "transform", st.prev_transform.into());
        ctx.shell.show_toast("Ekran ayarı önceki güvenli moda geri alındı.", "warn");
        refresh_display(ctx);
    }
}

/* ---------------- 4. AUDIO (PipeWire / libpulse C11) TAB ---------------- */

fn build_audio_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    let hdr = GtkBox::new(Orientation::Horizontal, 10);
    hdr.append(&make_heading("Ses (PipeWire Doğrudan Soket)"));
    hdr.append(&ctx.aud_status_lbl);
    let sp = GtkBox::new(Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    hdr.append(&sp);
    let btn_ref = make_btn("Yenile", "default");
    {
        let c = ctx.clone();
        btn_ref.connect_clicked(move |_| refresh_audio(&c));
    }
    hdr.append(&btn_ref);
    box_.append(&hdr);

    let (amp_card, amp_in) = make_card("Ses Sınırı & Hoparlör Testi");
    let oa_on = ctx.settings.borrow().over_amplify;
    let (oa_row, oa_sw) = make_switch_row(
        "%150 Ses Yükseltme (Over-Amplification)",
        "Çıkış kaydırıcısını standart %100 yerine %150 tavanına kadar açar.",
        oa_on,
    );
    {
        let c = ctx.clone();
        oa_sw.connect_state_set(move |_, st| {
            {
                let mut s = c.settings.borrow_mut();
                s.over_amplify = st;
                let _ = s.save();
            }
            refresh_audio(&c);
            glib::Propagation::Proceed
        });
    }
    amp_in.append(&oa_row);

    let test_row = GtkBox::new(Orientation::Horizontal, 10);
    for (ch, lbl) in [(0, "Sol Hoparlör Testi"), (1, "Sağ Hoparlör Testi"), (2, "Stereo Test")] {
        let tb = make_btn(lbl, "default");
        let c = ctx.clone();
        tb.connect_clicked(move |_| {
            let sink_name = c.audio.borrow().snapshot().default_sink;
            let res = c.audio.borrow().play_test_tone(&sink_name, ch);
            match res {
                Ok(()) => c.shell.show_toast(&format!("{lbl} oynatıldı (saf PCM)."), "ok"),
                Err(e) => c.shell.show_toast(&e, "warn"),
            }
        });
        test_row.append(&tb);
    }
    amp_in.append(&test_row);
    box_.append(&amp_card);

    box_.append(&ctx.aud_box);
    box_
}

fn refresh_audio(ctx: &AppCtx) {
    clear_box(&ctx.aud_box);
    let snap: AudioSnapshot = ctx.audio.borrow().snapshot();
    if !snap.connected {
        ctx.aud_status_lbl.set_label("BAĞLANTI YOK");
        let (ec, ein) = make_card("PipeWire / PulseAudio Soketi Aktif Değil");
        ein.append(&make_muted("Ses sunucusu çalışmıyor veya erişilemiyor. PipeWire başladığında Yenile'ye basın."));
        ctx.aud_box.append(&ec);
        return;
    }
    ctx.aud_status_lbl.set_label("BAĞLI");
    let max_vol = if ctx.settings.borrow().over_amplify { 150.0 } else { 100.0 };

    // Sinks
    let (scard, sin) = make_card("Çıkış Cihazları (Hoparlör / Kulaklık)");
    for sink in &snap.sinks {
        let col = GtkBox::new(Orientation::Vertical, 6);
        col.add_css_class("boru-ayar-row");
        let top = GtkBox::new(Orientation::Horizontal, 8);
        let nm = Label::new(Some(&sink.description));
        nm.set_hexpand(true);
        nm.set_xalign(0.0);
        top.append(&nm);
        if sink.is_default {
            top.append(&make_badge("VARSAYILAN", "ok"));
        } else {
            let def_b = make_btn("Varsayılan Yap", "primary");
            let c = ctx.clone();
            let sname = sink.name.clone();
            def_b.connect_clicked(move |_| {
                let _ = c.audio.borrow().set_default_sink(&sname);
                refresh_audio(&c);
            });
            top.append(&def_b);
        }
        let mute_b = make_btn(if sink.muted { "Sesi Aç" } else { "Sessiz" }, if sink.muted { "danger" } else { "default" });
        {
            let c = ctx.clone();
            let idx = sink.index;
            let next_m = !sink.muted;
            mute_b.connect_clicked(move |_| {
                let _ = c.audio.borrow().set_sink_mute(idx, next_m);
                refresh_audio(&c);
            });
        }
        top.append(&mute_b);
        col.append(&top);

        let vrow = GtkBox::new(Orientation::Horizontal, 10);
        vrow.append(&make_muted("Ses"));
        let sc = make_knobless_slider(0.0, max_vol, 1.0, sink.volume_pct as f64);
        let vlbl = Label::new(Some(&format!("%{}", sink.volume_pct)));
        vlbl.add_css_class("boru-mono");
        vlbl.set_size_request(48, -1);
        let bal_sc = make_knobless_slider(-1.0, 1.0, 0.05, sink.balance as f64);
        bal_sc.set_size_request(110, -1);
        {
            let c = ctx.clone();
            let idx = sink.index;
            let vl = vlbl.clone();
            let bsc = bal_sc.clone();
            sc.connect_value_changed(move |s| {
                let pct = s.value().round() as u32;
                vl.set_label(&format!("%{pct}"));
                let _ = c.audio.borrow().set_sink_volume(idx, pct, bsc.value() as f32);
            });
        }
        {
            let c = ctx.clone();
            let idx = sink.index;
            let vsc = sc.clone();
            bal_sc.connect_value_changed(move |b| {
                let _ = c.audio.borrow().set_sink_volume(idx, vsc.value().round() as u32, b.value() as f32);
            });
        }
        vrow.append(&sc);
        vrow.append(&vlbl);
        vrow.append(&make_muted("L/R"));
        vrow.append(&bal_sc);
        col.append(&vrow);
        sin.append(&col);
    }
    ctx.aud_box.append(&scard);

    // Sources
    let (mcard, min_box) = make_card("Giriş Cihazları (Mikrofon)");
    if snap.sources.is_empty() {
        min_box.append(&make_muted("Mikrofon aygıtı bulunamadı."));
    }
    for src in &snap.sources {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.add_css_class("boru-ayar-row");
        let lbl = Label::new(Some(&src.description));
        lbl.set_hexpand(true);
        lbl.set_xalign(0.0);
        let sc = make_knobless_slider(0.0, 100.0, 1.0, src.volume_pct as f64);
        sc.set_size_request(140, -1);
        let vl = Label::new(Some(&format!("%{}", src.volume_pct)));
        vl.add_css_class("boru-mono");
        {
            let c = ctx.clone();
            let idx = src.index;
            let vl2 = vl.clone();
            sc.connect_value_changed(move |s| {
                let pct = s.value().round() as u32;
                vl2.set_label(&format!("%{pct}"));
                let _ = c.audio.borrow().set_source_volume(idx, pct);
            });
        }
        let mb = make_btn(if src.muted { "Aç" } else { "Sessiz" }, if src.muted { "danger" } else { "default" });
        {
            let c = ctx.clone();
            let idx = src.index;
            let nm = !src.muted;
            mb.connect_clicked(move |_| {
                let _ = c.audio.borrow().set_source_mute(idx, nm);
                refresh_audio(&c);
            });
        }
        row.append(&lbl);
        row.append(&sc);
        row.append(&vl);
        row.append(&mb);
        if !src.is_default {
            let db = make_btn("Varsayılan", "default");
            let c = ctx.clone();
            let sname = src.name.clone();
            db.connect_clicked(move |_| {
                let _ = c.audio.borrow().set_default_source(&sname);
                refresh_audio(&c);
            });
            row.append(&db);
        }
        min_box.append(&row);
    }
    ctx.aud_box.append(&mcard);

    // Per-App Mixer
    let (acard, ain) = make_card("Uygulama Bazlı Canlı Ses Mikseri");
    if snap.sink_inputs.is_empty() {
        ain.append(&make_muted("Şu an ses oynatan aktif uygulama yok."));
    }
    for si in &snap.sink_inputs {
        let row = GtkBox::new(Orientation::Horizontal, 10);
        row.add_css_class("boru-ayar-row");
        let nm = Label::new(Some(&format!("{} — {}", si.app_name, si.media_name)));
        nm.set_hexpand(true);
        nm.set_xalign(0.0);
        nm.set_ellipsize(pango::EllipsizeMode::End);
        let sc = make_knobless_slider(0.0, max_vol, 1.0, si.volume_pct as f64);
        sc.set_size_request(140, -1);
        let vl = Label::new(Some(&format!("%{}", si.volume_pct)));
        vl.add_css_class("boru-mono");
        {
            let c = ctx.clone();
            let idx = si.index;
            let vl2 = vl.clone();
            sc.connect_value_changed(move |s| {
                let pct = s.value().round() as u32;
                vl2.set_label(&format!("%{pct}"));
                let _ = c.audio.borrow().set_sink_input_volume(idx, pct);
            });
        }
        let mb = make_btn(if si.muted { "Aç" } else { "Sessiz" }, if si.muted { "danger" } else { "default" });
        {
            let c = ctx.clone();
            let idx = si.index;
            let nm_flag = !si.muted;
            mb.connect_clicked(move |_| {
                let _ = c.audio.borrow().set_sink_input_mute(idx, nm_flag);
                refresh_audio(&c);
            });
        }
        row.append(&nm);
        row.append(&sc);
        row.append(&vl);
        row.append(&mb);
        ain.append(&row);
    }
    ctx.aud_box.append(&acard);

    // Card Profiles
    if !snap.cards.is_empty() {
        let (ccard, cin) = make_card("Ses Kartı Profilleri");
        for card in &snap.cards {
            let crow = GtkBox::new(Orientation::Horizontal, 10);
            crow.add_css_class("boru-ayar-row");
            let cl = Label::new(Some(&card.description));
            cl.set_hexpand(true);
            cl.set_xalign(0.0);
            let prof_names: Vec<String> = card.profiles.iter().map(|p| p.name.clone()).collect();
            let prof_labels: Vec<&str> = card.profiles.iter().map(|p| p.description.as_str()).collect();
            if prof_labels.is_empty() {
                continue;
            }
            let dd = DropDown::from_strings(&prof_labels);
            if let Some(pos) = prof_names.iter().position(|n| n == &card.active_profile) {
                dd.set_selected(pos as u32);
            }
            let c = ctx.clone();
            let cid = card.index;
            dd.connect_selected_notify(move |d| {
                let idx = d.selected() as usize;
                if let Some(pname) = prof_names.get(idx) {
                    let _ = c.audio.borrow().set_card_profile(cid, pname);
                }
            });
            crow.append(&cl);
            crow.append(&dd);
            cin.append(&crow);
        }
        ctx.aud_box.append(&ccard);
    }
}

/* ---------------- 5. NETWORK & BLUETOOTH TAB ---------------- */

fn build_network_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    let hdr = GtkBox::new(Orientation::Horizontal, 10);
    hdr.append(&make_heading("Ağ (NetworkManager D-Bus) & Bluetooth (BlueZ D-Bus)"));
    let sp = GtkBox::new(Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    hdr.append(&sp);
    let btn_scan = make_btn("Ağları Tara", "primary");
    {
        let c = ctx.clone();
        btn_scan.connect_clicked(move |_| {
            c.shell.show_toast("Wi-Fi taraması başlatıldı (D-Bus)...", "info");
            let c2 = c.clone();
            spawn_bg(dbus::nm_request_wifi_scan, move |res| {
                if let Err(e) = res {
                    c2.shell.show_toast(&e, "warn");
                }
                refresh_network_async(&c2);
            });
        });
    }
    hdr.append(&btn_scan);
    box_.append(&hdr);

    // Airplane & Wireless toggles
    let (rcard, rin) = make_card("Radyo Anahtarları & Canlı Trafik");
    let arow = GtkBox::new(Orientation::Horizontal, 12);
    arow.add_css_class("boru-ayar-row");
    let al = Label::new(Some("Uçak Modu (/dev/rfkill)"));
    al.set_hexpand(true);
    al.set_xalign(0.0);
    arow.append(&al);
    arow.append(&ctx.net_air_sw);
    {
        let c = ctx.clone();
        ctx.net_air_sw.connect_state_set(move |_, st| {
            if !c.updating.get() {
                toggle_airplane_mode(&c, st);
            }
            glib::Propagation::Proceed
        });
    }
    rin.append(&arow);

    let wrow = GtkBox::new(Orientation::Horizontal, 12);
    wrow.add_css_class("boru-ayar-row");
    let wl = Label::new(Some("Wi-Fi Radyosu (NetworkManager)"));
    wl.set_hexpand(true);
    wl.set_xalign(0.0);
    wrow.append(&wl);
    wrow.append(&ctx.net_wifi_sw);
    {
        let c = ctx.clone();
        ctx.net_wifi_sw.connect_state_set(move |_, st| {
            if !c.updating.get() {
                if let Err(e) = dbus::nm_set_wireless_enabled(st) {
                    c.shell.show_toast(&e, "warn");
                }
                refresh_network_async(&c);
            }
            glib::Propagation::Proceed
        });
    }
    rin.append(&wrow);
    rin.append(&ctx.net_throughput_lbl);
    box_.append(&rcard);

    // Devices & Wi-Fi APs
    let (dcard, din) = make_card("Bağdaştırıcılar (Ethernet / Wi-Fi)");
    din.append(&ctx.net_devices_box);
    box_.append(&dcard);

    let (wfcard, wfin) = make_card("Kablosuz Ağlar (Wi-Fi)");
    ctx.net_wifi_pass.set_placeholder_text(Some("Wi-Fi şifresi (şifreli ağ için)..."));
    ctx.net_wifi_pass.set_visibility(false);
    wfin.append(&ctx.net_wifi_pass);
    wfin.append(&ctx.net_wifi_box);
    box_.append(&wfcard);

    let (svcard, svin) = make_card("Kayıtlı Ağ Profilleri");
    svin.append(&ctx.net_saved_box);
    box_.append(&svcard);

    // Bluetooth
    let (btcard, btin) = make_card("Bluetooth (BlueZ D-Bus)");
    let btop = GtkBox::new(Orientation::Horizontal, 12);
    btop.add_css_class("boru-ayar-row");
    let bl1 = Label::new(Some("Bluetooth"));
    bl1.set_xalign(0.0);
    btop.append(&bl1);
    btop.append(&ctx.net_bt_sw);
    let bl2 = Label::new(Some("Keşfedilebilir"));
    bl2.set_xalign(0.0);
    bl2.set_margin_start(14);
    btop.append(&bl2);
    btop.append(&ctx.net_bt_disc_sw);
    let bsp = GtkBox::new(Orientation::Horizontal, 0);
    bsp.set_hexpand(true);
    btop.append(&bsp);
    let bt_scan = make_btn("Cihaz Ara", "primary");
    {
        let c = ctx.clone();
        bt_scan.connect_clicked(move |_| {
            if let Some(ap) = c.net_bt_adapter.borrow().clone() {
                let _ = dbus::bluez_set_discovery(&ap, true);
                c.shell.show_toast("Bluetooth cihaz taraması başlatıldı.", "info");
                refresh_network_async(&c);
            }
        });
    }
    btop.append(&bt_scan);
    {
        let c = ctx.clone();
        ctx.net_bt_sw.connect_state_set(move |_, st| {
            if !c.updating.get() {
                if let Some(ap) = c.net_bt_adapter.borrow().clone() {
                    let _ = dbus::bluez_set_adapter_bool(&ap, "Powered", st);
                    refresh_network_async(&c);
                }
            }
            glib::Propagation::Proceed
        });
    }
    {
        let c = ctx.clone();
        ctx.net_bt_disc_sw.connect_state_set(move |_, st| {
            if !c.updating.get() {
                if let Some(ap) = c.net_bt_adapter.borrow().clone() {
                    let _ = dbus::bluez_set_adapter_bool(&ap, "Discoverable", st);
                }
            }
            glib::Propagation::Proceed
        });
    }
    btin.append(&btop);
    btin.append(&ctx.net_bt_box);
    box_.append(&btcard);

    // HTTP/SOCKS Proxy
    let (pxcard, pxin) = make_card("Vekil Sunucu (HTTP/SOCKS Proxy)");
    let px_row = GtkBox::new(Orientation::Horizontal, 10);
    px_row.add_css_class("boru-ayar-row");
    let px_modes = ["Kapalı", "El İle"];
    let px_keys = ["none", "manual"];
    let px_dd = DropDown::from_strings(&px_modes);
    let cur_pm = ctx.settings.borrow().proxy_mode.clone();
    if let Some(pos) = px_keys.iter().position(|k| *k == cur_pm) {
        px_dd.set_selected(pos as u32);
    }
    let px_host = Entry::new();
    px_host.set_placeholder_text(Some("Sunucu (örn: 127.0.0.1)"));
    px_host.set_hexpand(true);
    px_host.set_text(&ctx.settings.borrow().proxy_host);
    let px_port = Entry::new();
    px_port.set_placeholder_text(Some("Port"));
    px_port.set_width_chars(7);
    px_port.set_text(&ctx.settings.borrow().proxy_port);
    let px_save = make_btn("Kaydet", "primary");
    {
        let c = ctx.clone();
        let pdd = px_dd.clone();
        let ph = px_host.clone();
        let pp = px_port.clone();
        px_save.connect_clicked(move |_| {
            let mode = px_keys.get(pdd.selected() as usize).copied().unwrap_or("none");
            let mut s = c.settings.borrow_mut();
            s.proxy_mode = mode.to_string();
            s.proxy_host = ph.text().trim().to_string();
            s.proxy_port = pp.text().trim().to_string();
            let _ = s.save();
            c.shell.show_toast("Vekil sunucu tercihleri kaydedildi.", "ok");
        });
    }
    px_row.append(&px_dd);
    px_row.append(&px_host);
    px_row.append(&px_port);
    px_row.append(&px_save);
    pxin.append(&px_row);
    box_.append(&pxcard);

    box_
}

fn toggle_airplane_mode(ctx: &AppCtx, blocked: bool) {
    match ffi::rfkill_set_type(ffi::RFKILL_TYPE_ALL, blocked) {
        Ok(()) => ctx.shell.show_toast(
            if blocked { "Uçak Modu açıldı (RFKill)." } else { "Uçak Modu kapatıldı." },
            "ok",
        ),
        Err(e) => {
            let _ = dbus::nm_set_wireless_enabled(!blocked);
            ctx.shell.show_toast(&format!("Doğrudan rfkill izni yok, D-Bus kullanıldı: {e}"), "warn");
        }
    }
}

fn refresh_network_async(ctx: &AppCtx) {
    let c = ctx.clone();
    spawn_bg(
        || (dbus::nm_get_snapshot(), dbus::bluez_get_snapshot()),
        move |(nm, bt)| {
            c.updating.set(true);
            c.net_air_sw.set_active(sysfs::is_airplane_mode_active());
            c.net_wifi_sw.set_active(nm.wireless_enabled);
            c.net_bt_sw.set_active(bt.powered);
            c.net_bt_disc_sw.set_active(bt.discoverable);
            *c.net_bt_adapter.borrow_mut() = bt.adapter_path.clone();
            c.updating.set(false);

            clear_box(&c.net_devices_box);
            if !nm.available {
                c.net_devices_box.append(&make_muted(nm.error.as_deref().unwrap_or("NetworkManager bağlantısı yok.")));
            } else {
                for dev in &nm.devices {
                    let r = GtkBox::new(Orientation::Vertical, 4);
                    r.add_css_class("boru-ayar-row");
                    let top = GtkBox::new(Orientation::Horizontal, 8);
                    let lbl = Label::new(Some(&format!("{} ({})", dev.iface, dev.kind)));
                    lbl.set_hexpand(true);
                    lbl.set_xalign(0.0);
                    top.append(&lbl);
                    top.append(&make_badge(&dev.state_label, if dev.connected { "ok" } else { "info" }));
                    if dev.connected {
                        let disc = make_btn("Kes", "default");
                        let c2 = c.clone();
                        let dp = dev.path.clone();
                        disc.connect_clicked(move |_| {
                            let _ = dbus::nm_disconnect_device(&dp);
                            refresh_network_async(&c2);
                        });
                        top.append(&disc);
                    }
                    r.append(&top);
                    r.append(&make_muted(&format!(
                        "IPv4: {} • Ağ Geçidi: {} • DNS: {} • MAC: {}",
                        dev.ipv4,
                        dev.gateway,
                        if dev.dns.is_empty() { "—".into() } else { dev.dns.join(", ") },
                        dev.mac
                    )));
                    c.net_devices_box.append(&r);
                }
            }

            clear_box(&c.net_wifi_box);
            if nm.access_points.is_empty() {
                c.net_wifi_box.append(&make_muted("Aktif Wi-Fi erişim noktası listelenmedi."));
            }
            for ap in &nm.access_points {
                let r = GtkBox::new(Orientation::Horizontal, 10);
                r.add_css_class("boru-ayar-row");
                let band = if ap.freq_mhz >= 5000 { "5 GHz" } else { "2.4 GHz" };
                let l = Label::new(Some(&format!(
                    "{} ({}% • {} • {})",
                    ap.ssid,
                    ap.strength,
                    band,
                    if ap.secured { "Korumalı" } else { "Açık" }
                )));
                l.set_hexpand(true);
                l.set_xalign(0.0);
                r.append(&l);
                if ap.active {
                    r.append(&make_badge("BAĞLI", "ok"));
                } else {
                    let cb = make_btn("Bağlan", "primary");
                    let c2 = c.clone();
                    let dp = ap.device_path.clone();
                    let app = ap.path.clone();
                    let ssid = ap.ssid.clone();
                    let sec = ap.secured;
                    cb.connect_clicked(move |_| {
                        let pw = c2.net_wifi_pass.text().to_string();
                        c2.shell.show_toast(&format!("{ssid} ağına bağlanılıyor..."), "info");
                        let c3 = c2.clone();
                        let dp2 = dp.clone();
                        let app2 = app.clone();
                        let ssid2 = ssid.clone();
                        spawn_bg(
                            move || dbus::nm_connect_wifi(&dp2, &app2, &ssid2, &pw, sec),
                            move |res| {
                                match res {
                                    Ok(()) => c3.shell.show_toast("Wi-Fi bağlantısı kuruldu.", "ok"),
                                    Err(e) => c3.shell.show_toast(&e, "danger"),
                                }
                                refresh_network_async(&c3);
                            },
                        );
                    });
                    r.append(&cb);
                }
                c.net_wifi_box.append(&r);
            }

            clear_box(&c.net_saved_box);
            for sc in &nm.saved_connections {
                let r = GtkBox::new(Orientation::Horizontal, 8);
                r.add_css_class("boru-ayar-row");
                let l = Label::new(Some(&format!("{} ({})", sc.id, sc.conn_type)));
                l.set_hexpand(true);
                l.set_xalign(0.0);
                let del = make_btn("Unut", "danger");
                let c2 = c.clone();
                let cp = sc.path.clone();
                del.connect_clicked(move |_| {
                    let _ = dbus::nm_delete_connection(&cp);
                    refresh_network_async(&c2);
                });
                r.append(&l);
                r.append(&del);
                c.net_saved_box.append(&r);
            }

            clear_box(&c.net_bt_box);
            if !bt.available {
                c.net_bt_box.append(&make_muted(bt.error.as_deref().unwrap_or("BlueZ bağlantısı yok.")));
            } else if bt.devices.is_empty() {
                c.net_bt_box.append(&make_muted("Eşleştirilmiş veya algılanan Bluetooth cihazı yok."));
            } else {
                for d in &bt.devices {
                    let r = GtkBox::new(Orientation::Horizontal, 8);
                    r.add_css_class("boru-ayar-row");
                    let bat_txt = d.battery_pct.map(|p| format!(" • Pil %{p}")).unwrap_or_default();
                    let l = Label::new(Some(&format!("{} ({}){bat_txt}", d.name, d.address)));
                    l.set_hexpand(true);
                    l.set_xalign(0.0);
                    r.append(&l);
                    if d.connected {
                        r.append(&make_badge("BAĞLI", "ok"));
                        let db = make_btn("Kes", "default");
                        let c2 = c.clone();
                        let dp = d.path.clone();
                        db.connect_clicked(move |_| {
                            let _ = dbus::bluez_device_action(&dp, "disconnect");
                            refresh_network_async(&c2);
                        });
                        r.append(&db);
                    } else {
                        let cb = make_btn("Bağlan", "primary");
                        let c2 = c.clone();
                        let dp = d.path.clone();
                        cb.connect_clicked(move |_| {
                            let _ = dbus::bluez_device_action(&dp, "connect");
                            refresh_network_async(&c2);
                        });
                        r.append(&cb);
                    }
                    if !d.paired {
                        let pb = make_btn("Eşleştir", "ok");
                        let c2 = c.clone();
                        let dp = d.path.clone();
                        pb.connect_clicked(move |_| {
                            let _ = dbus::bluez_device_action(&dp, "pair");
                            refresh_network_async(&c2);
                        });
                        r.append(&pb);
                    }
                    let rb = make_btn("Sil", "danger");
                    let c2 = c.clone();
                    let dp = d.path.clone();
                    rb.connect_clicked(move |_| {
                        let _ = dbus::bluez_device_action(&dp, "remove");
                        refresh_network_async(&c2);
                    });
                    r.append(&rb);
                    c.net_bt_box.append(&r);
                }
            }
        },
    );
}

/* ---------------- 6. POWER, BATTERY & THERMAL TAB ---------------- */

fn build_power_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    box_.append(&make_heading("Güç, Batarya & Termal (Kernel sysfs + boru-powerd)"));

    let (pcard, pin) = make_card("boru-powerd Performans Profili");
    let prow = GtkBox::new(Orientation::Horizontal, 10);
    for (pk, lbl) in [
        ("arm", "ARM (7.5W Tasarruf)"),
        ("balanced", "Balanced (Dengeli)"),
        ("turbo", "Turbo (Performans)"),
    ] {
        let b = make_btn(lbl, if pk == "balanced" { "primary" } else { "default" });
        let c = ctx.clone();
        b.connect_clicked(move |_| {
            match power_ipc::set_power_profile(pk) {
                Ok(m) => c.shell.show_toast(&m, "ok"),
                Err(e) => c.shell.show_toast(&e, "warn"),
            }
            refresh_power(&c, true);
        });
        prow.append(&b);
    }
    prow.append(&ctx.pwr_profile_lbl);
    pin.append(&prow);

    let (auto_row, auto_sw) = make_switch_row(
        "AC/Batarya Otomatik Profil Geçişi",
        "Adaptör takılıp çıkarıldığında ARM ve Balanced arasında geçiş yapar.",
        true,
    );
    {
        let c = ctx.clone();
        auto_sw.connect_state_set(move |_, st| {
            let _ = power_ipc::set_auto_switch(st);
            c.shell.show_toast(if st { "Otomatik geçiş açık." } else { "Otomatik geçiş kapalı." }, "info");
            glib::Propagation::Proceed
        });
    }
    pin.append(&auto_row);
    pin.append(&ctx.pwr_info_box);
    box_.append(&pcard);

    // Battery Charge Limit
    let (bcard, bin) = make_card("Batarya Şarj Sınırı & Sağlık");
    let lrow = GtkBox::new(Orientation::Horizontal, 12);
    lrow.add_css_class("boru-ayar-row");
    lrow.append(&Label::new(Some("Maksimum Şarj Sınırı (%60–%100)")));
    ctx.pwr_bat_lim_lbl.add_css_class("boru-mono");
    let lapply = make_btn("Uygula", "primary");
    {
        let ll = ctx.pwr_bat_lim_lbl.clone();
        ctx.pwr_bat_lim_scale.connect_value_changed(move |s| ll.set_label(&format!("%{}", s.value().round() as u32)));
    }
    {
        let c = ctx.clone();
        lapply.connect_clicked(move |_| {
            let pct = c.pwr_bat_lim_scale.value().round() as u32;
            match privileged::apply_sysfs_or_pkexec("battery_limit", &pct.to_string()) {
                Ok(()) => c.shell.show_toast(&format!("Batarya şarj sınırı %{pct} ayarlandı."), "ok"),
                Err(e) => c.shell.show_toast(&e, "warn"),
            }
        });
    }
    lrow.append(&ctx.pwr_bat_lim_scale);
    lrow.append(&ctx.pwr_bat_lim_lbl);
    lrow.append(&lapply);
    bin.append(&lrow);
    box_.append(&bcard);

    // Direct CPU Governor & ACPI Platform Profile
    let cpu = sysfs::read_cpu_info();
    let (gcard, gin) = make_card("Doğrudan Kernel CPU Governor & ACPI Profili");
    if !cpu.available_governors.is_empty() {
        let grow = GtkBox::new(Orientation::Horizontal, 8);
        for g in &cpu.available_governors {
            let gb = make_btn(g, if *g == cpu.governor { "primary" } else { "default" });
            let c = ctx.clone();
            let gov = g.clone();
            gb.connect_clicked(move |_| {
                match privileged::apply_sysfs_or_pkexec("cpu_governor", &gov) {
                    Ok(()) => c.shell.show_toast(&format!("CPU governor: {gov}"), "ok"),
                    Err(e) => c.shell.show_toast(&e, "warn"),
                }
                refresh_power(&c, true);
            });
            grow.append(&gb);
        }
        gin.append(&grow);
    } else {
        gin.append(&make_muted("Bu sistemde yazılabilir cpufreq governor listesi yok."));
    }
    if !cpu.available_profiles.is_empty() {
        let arow = GtkBox::new(Orientation::Horizontal, 8);
        for p in &cpu.available_profiles {
            let ab = make_btn(p, if *p == cpu.platform_profile { "primary" } else { "default" });
            let c = ctx.clone();
            let prof = p.clone();
            ab.connect_clicked(move |_| {
                match privileged::apply_sysfs_or_pkexec("platform_profile", &prof) {
                    Ok(()) => c.shell.show_toast(&format!("ACPI profili: {prof}"), "ok"),
                    Err(e) => c.shell.show_toast(&e, "warn"),
                }
            });
            arow.append(&ab);
        }
        gin.append(&arow);
    }
    box_.append(&gcard);

    // Sensors
    let (tcard, tin) = make_card("Termal Sensörler & Fan Hızları (hwmon)");
    tin.append(&ctx.pwr_sensor_box);
    box_.append(&tcard);

    // Idle & Lid
    let (icard, iin) = make_card("Uyku & Kapak Davranışı");
    let s_lock = ctx.settings.borrow().idle_lock_secs;
    let irow = GtkBox::new(Orientation::Horizontal, 12);
    irow.add_css_class("boru-ayar-row");
    irow.append(&Label::new(Some("Ekran Kilidi Zaman Aşımı (sn)")));
    let isc = make_knobless_slider(60.0, 1800.0, 60.0, s_lock as f64);
    let ilbl = Label::new(Some(&format!("{s_lock}sn")));
    ilbl.add_css_class("boru-mono");
    {
        let c = ctx.clone();
        let il = ilbl.clone();
        isc.connect_value_changed(move |s| {
            let v = s.value().round() as u32;
            il.set_label(&format!("{v}sn"));
            let mut st = c.settings.borrow_mut();
            st.idle_lock_secs = v;
            let _ = st.save();
        });
    }
    irow.append(&isc);
    irow.append(&ilbl);
    iin.append(&irow);

    let lid_row = GtkBox::new(Orientation::Horizontal, 12);
    lid_row.add_css_class("boru-ayar-row");
    let lid_lbl = Label::new(Some("Kapak Kapatıldığında"));
    lid_lbl.set_hexpand(true);
    lid_lbl.set_xalign(0.0);
    let lid_items = ["Uyku (Suspend)", "Ekranı Kilitle", "Hiçbir Şey Yapma"];
    let lid_keys = ["suspend", "lock", "ignore"];
    let lid_dd = DropDown::from_strings(&lid_items);
    let cur_lid = ctx.settings.borrow().lid_action.clone();
    if let Some(pos) = lid_keys.iter().position(|k| *k == cur_lid) {
        lid_dd.set_selected(pos as u32);
    }
    {
        let c = ctx.clone();
        lid_dd.connect_selected_notify(move |dd| {
            let idx = dd.selected() as usize;
            if let Some(&key) = lid_keys.get(idx) {
                let mut st = c.settings.borrow_mut();
                st.lid_action = key.to_string();
                let _ = st.save();
                c.shell.show_toast(&format!("Kapak davranışı kaydedildi: {}", lid_items[idx]), "ok");
            }
        });
    }
    lid_row.append(&lid_lbl);
    lid_row.append(&lid_dd);
    iin.append(&lid_row);
    box_.append(&icard);

    box_
}

fn refresh_power(ctx: &AppCtx, sync_limit_slider: bool) {
    let pst = power_ipc::get_power_status();
    let cpu = sysfs::read_cpu_info();
    let bat = sysfs::read_battery_info();
    let (eta_empty, eta_full) = dbus::upower_battery_eta_mins();

    ctx.pwr_profile_lbl.set_label(&pst.profile.to_uppercase());
    clear_box(&ctx.pwr_info_box);
    ctx.pwr_info_box.append(&make_kv_row("Servis Durumu", if pst.daemon_running { "boru-powerd aktif" } else { "Doğrudan sysfs modu" }));
    ctx.pwr_info_box.append(&make_kv_row("İşlemci Modeli", if cpu.model_name.is_empty() { "—" } else { &cpu.model_name }));
    ctx.pwr_info_box.append(&make_kv_row("Çekirdek / Frekans", &format!(
        "{}/{} çekirdek • {}",
        cpu.online_cores,
        cpu.total_cores,
        cpu.cur_mhz.map(|m| format!("{m:.0} MHz")).unwrap_or_else(|| "—".into())
    )));
    ctx.pwr_info_box.append(&make_kv_row("Güç Tüketimi", &bat.watts.map(|w| format!("{w:.2} W")).unwrap_or_else(|| "Ölçüm yok".into())));
    if bat.present {
        ctx.pwr_info_box.append(&make_kv_row("Batarya Durumu", &format!("{} • %{}", bat.status, bat.capacity.unwrap_or(0))));
        if let Some(h) = bat.health_pct {
            ctx.pwr_info_box.append(&make_kv_row("Batarya Sağlığı", &format!("%{h:.1}")));
        }
        if let Some(cyc) = bat.cycle_count {
            ctx.pwr_info_box.append(&make_kv_row("Şarj Döngüsü", &cyc.to_string()));
        }
        if let Some(m) = eta_empty {
            ctx.pwr_info_box.append(&make_kv_row("Tahmini Kalan Süre", &format!("{m} dk")));
        } else if let Some(m) = eta_full {
            ctx.pwr_info_box.append(&make_kv_row("Tam Şarja Kalan", &format!("{m} dk")));
        }
    }

    if sync_limit_slider {
        if let Some(lim) = bat.charge_limit_pct {
            ctx.pwr_bat_lim_scale.set_value(lim as f64);
            ctx.pwr_bat_lim_lbl.set_label(&format!("%{lim}"));
        }
    }

    clear_box(&ctx.pwr_sensor_box);
    let (temps, fans) = sysfs::read_thermals_and_fans();
    if temps.is_empty() && fans.is_empty() {
        ctx.pwr_sensor_box.append(&make_muted("Okunabilir termal sensör veya fan bulunamadı."));
    }
    for t in temps.iter().take(12) {
        ctx.pwr_sensor_box.append(&make_kv_row(&t.label, &format!("{:.1}°C", t.temp_c)));
    }
    for f in fans.iter().take(8) {
        ctx.pwr_sensor_box.append(&make_kv_row(&f.label, &format!("{} RPM", f.rpm)));
    }
}

/* ---------------- 7. KEYBOARD, MOUSE & SHORTCUTS TAB ---------------- */

fn build_input_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    box_.append(&make_heading("Klavye, Fare, Dokunmatik & Wayfire Kısayolları"));

    let (kcard, kin) = make_card("Klavye Düzeni (wayfire.ini + IPC)");
    let krow = GtkBox::new(Orientation::Horizontal, 8);
    for (layout, variant, opts, lbl) in [
        ("tr", "", "", "Türkçe Q (tr)"),
        ("tr", "f", "", "Türkçe F"),
        ("us", "", "", "İngilizce (us)"),
        ("tr,us", "", "grp:alt_shift_toggle", "TR + US (Alt+Shift)"),
    ] {
        let b = make_btn(lbl, if layout == "tr" && variant.is_empty() { "primary" } else { "default" });
        let c = ctx.clone();
        b.connect_clicked(move |_| {
            {
                let mut ini = c.wayfire_ini.borrow_mut();
                ini.set("input", "xkb_layout", layout);
                ini.set("input", "xkb_variant", variant);
                ini.set("input", "xkb_options", opts);
                let _ = ini.save_atomic();
            }
            let _ = wayfire::set_wayfire_option_live("input", "xkb_layout", layout.into());
            let _ = wayfire::set_wayfire_option_live("input", "xkb_variant", variant.into());
            let _ = wayfire::set_wayfire_option_live("input", "xkb_options", opts.into());
            c.shell.show_toast(&format!("Klavye düzeni uygulandı: {lbl}"), "ok");
        });
        krow.append(&b);
    }
    kin.append(&krow);

    let test_e = Entry::new();
    test_e.set_placeholder_text(Some("Klavye test alanı: ğ ü ş ı İ ö ç"));
    kin.append(&test_e);

    let rep_rate = ctx.wayfire_ini.borrow().get("input", "kb_repeat_rate").and_then(|v| v.parse::<f64>().ok()).unwrap_or(35.0);
    let rrow = GtkBox::new(Orientation::Horizontal, 12);
    rrow.add_css_class("boru-ayar-row");
    rrow.append(&Label::new(Some("Tekrar Hızı (tuş/sn)")));
    let rsc = make_knobless_slider(15.0, 60.0, 1.0, rep_rate);
    let rlbl = Label::new(Some(&format!("{rep_rate:.0}")));
    rlbl.add_css_class("boru-mono");
    {
        let c = ctx.clone();
        let rl = rlbl.clone();
        rsc.connect_value_changed(move |s| {
            let v = s.value().round() as i64;
            rl.set_label(&v.to_string());
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set("input", "kb_repeat_rate", &v.to_string());
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("input", "kb_repeat_rate", v.into());
        });
    }
    rrow.append(&rsc);
    rrow.append(&rlbl);
    kin.append(&rrow);
    box_.append(&kcard);

    // Mouse & Touchpad
    let (mcard, min) = make_card("Fare & Dokunmatik Yüzey (Touchpad)");
    let nat = ctx.wayfire_ini.borrow().get("input", "natural_scroll") == Some("true");
    let (ns_row, ns_sw) = make_switch_row("Doğal Kaydırma (Natural Scroll)", "Parmak hareketi ile içerik aynı yönde kayar.", nat);
    {
        let c = ctx.clone();
        ns_sw.connect_state_set(move |_, st| {
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set("input", "natural_scroll", if st { "true" } else { "false" });
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("input", "natural_scroll", st.into());
            glib::Propagation::Proceed
        });
    }
    min.append(&ns_row);

    let tap = ctx.wayfire_ini.borrow().get("input", "tap_to_click").unwrap_or("true") == "true";
    let (tp_row, tp_sw) = make_switch_row("Dokunarak Tıklama (Tap to Click)", "", tap);
    {
        let c = ctx.clone();
        tp_sw.connect_state_set(move |_, st| {
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set("input", "tap_to_click", if st { "true" } else { "false" });
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("input", "tap_to_click", st.into());
            glib::Propagation::Proceed
        });
    }
    min.append(&tp_row);

    let spd = ctx.wayfire_ini.borrow().get("input", "mouse_cursor_speed").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let srow = GtkBox::new(Orientation::Horizontal, 12);
    srow.add_css_class("boru-ayar-row");
    srow.append(&Label::new(Some("Fare Hassasiyeti")));
    let ssc = make_knobless_slider(-1.0, 1.0, 0.05, spd);
    let slbl = Label::new(Some(&format!("{spd:.2}")));
    slbl.add_css_class("boru-mono");
    {
        let c = ctx.clone();
        let sl = slbl.clone();
        ssc.connect_value_changed(move |s| {
            let v = s.value();
            sl.set_label(&format!("{v:.2}"));
            let mut ini = c.wayfire_ini.borrow_mut();
            ini.set("input", "mouse_cursor_speed", &format!("{v:.2}"));
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("input", "mouse_cursor_speed", v.into());
        });
    }
    srow.append(&ssc);
    srow.append(&slbl);
    min.append(&srow);
    box_.append(&mcard);

    // Wayfire Keybindings CRUD
    let (bcard, bin) = make_card("Wayfire Kısayol Yöneticisi ([command])");
    ctx.inp_kb_search.set_placeholder_text(Some("Kısayol veya komut ara..."));
    {
        let c = ctx.clone();
        ctx.inp_kb_search.connect_changed(move |_| refresh_bindings(&c));
    }
    bin.append(&ctx.inp_kb_search);

    let add_row = GtkBox::new(Orientation::Horizontal, 8);
    let e_id = Entry::new();
    e_id.set_placeholder_text(Some("id (örn: web)"));
    e_id.set_width_chars(12);
    let e_combo = Entry::new();
    e_combo.set_placeholder_text(Some("<super> KEY_B"));
    e_combo.set_width_chars(18);
    let e_cmd = Entry::new();
    e_cmd.set_placeholder_text(Some("komut (örn: boru-web)"));
    e_cmd.set_hexpand(true);
    let btn_add = make_btn("Ekle / Güncelle", "primary");
    {
        let c = ctx.clone();
        let eid = e_id.clone();
        let eco = e_combo.clone();
        let ecm = e_cmd.clone();
        btn_add.connect_clicked(move |_| {
            let id = eid.text().trim().to_string();
            let combo = eco.text().trim().to_string();
            let cmd = ecm.text().trim().to_string();
            if id.is_empty() || combo.is_empty() || cmd.is_empty() {
                c.shell.show_toast("Tüm kısayol alanlarını doldurun.", "warn");
                return;
            }
            {
                let mut ini = c.wayfire_ini.borrow_mut();
                ini.upsert_binding(&id, &combo, &cmd);
                let _ = ini.save_atomic();
            }
            eid.set_text("");
            eco.set_text("");
            ecm.set_text("");
            c.shell.show_toast("Wayfire kısayolu kaydedildi.", "ok");
            refresh_bindings(&c);
        });
    }
    add_row.append(&e_id);
    add_row.append(&e_combo);
    add_row.append(&e_cmd);
    add_row.append(&btn_add);
    bin.append(&add_row);
    bin.append(&ctx.inp_bindings_box);
    box_.append(&bcard);

    box_
}

fn refresh_bindings(ctx: &AppCtx) {
    clear_box(&ctx.inp_bindings_box);
    let q = config::turkish_fold(&ctx.inp_kb_search.text());
    let bindings = ctx.wayfire_ini.borrow().list_bindings();
    for b in bindings {
        let hay = config::turkish_fold(&format!("{} {} {}", b.id, b.combo, b.command));
        if !q.trim().is_empty() && !hay.contains(q.trim()) {
            continue;
        }
        let r = GtkBox::new(Orientation::Horizontal, 10);
        r.add_css_class("boru-ayar-row");
        let combo = Label::new(Some(&b.combo));
        combo.add_css_class("boru-mono");
        combo.set_size_request(210, -1);
        combo.set_xalign(0.0);
        let cmd = Label::new(Some(&b.command));
        cmd.set_hexpand(true);
        cmd.set_xalign(0.0);
        cmd.set_ellipsize(pango::EllipsizeMode::End);
        let rm = make_btn("Sil", "danger");
        let c = ctx.clone();
        let bid = b.id.clone();
        rm.connect_clicked(move |_| {
            {
                let mut ini = c.wayfire_ini.borrow_mut();
                ini.remove_binding(&bid);
                let _ = ini.save_atomic();
            }
            refresh_bindings(&c);
        });
        r.append(&combo);
        r.append(&cmd);
        r.append(&rm);
        ctx.inp_bindings_box.append(&r);
    }
}

/* ---------------- 8. SECURITY, PRIVACY & BÖRÜYÜZ TAB ---------------- */

fn build_security_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    box_.append(&make_heading("Güvenlik, Gizlilik & BörüYüz (Saf C11 V4L2)"));

    // V4L2 Face Preview
    let (fcard, fin) = make_card("BörüYüz Kamera & RAM İçi Canlı Önizleme");
    let crow = GtkBox::new(Orientation::Horizontal, 8);
    ctx.cam_dd.set_hexpand(true);
    let btn_scan = make_btn("Kameraları Tara", "default");
    {
        let c = ctx.clone();
        btn_scan.connect_clicked(move |_| refresh_security(&c));
    }
    {
        let c = ctx.clone();
        ctx.cam_toggle_btn.connect_clicked(move |_| toggle_camera_preview(&c));
    }
    crow.append(&ctx.cam_dd);
    crow.append(&btn_scan);
    crow.append(&ctx.cam_toggle_btn);
    fin.append(&crow);

    let frame = GtkBox::new(Orientation::Vertical, 6);
    frame.add_css_class("boru-ayar-cam-frame");
    ctx.cam_pic.set_size_request(440, 240);
    ctx.cam_pic.set_can_shrink(true);
    ctx.cam_pic.set_visible(false);
    frame.append(&ctx.cam_pic);
    frame.append(&ctx.cam_status);
    fin.append(&frame);

    let act_row = GtkBox::new(Orientation::Horizontal, 8);
    for (act, lbl, style) in [
        ("enroll", "Yüz Kaydet (boru-face)", "primary"),
        ("test", "Tanımayı Test Et", "ok"),
        ("clear", "Kayıtlı Yüzü Sil", "danger"),
    ] {
        let ab = make_btn(lbl, style);
        let c = ctx.clone();
        ab.connect_clicked(move |_| {
            let user = std::env::var("USER").unwrap_or_else(|_| "boru".into());
            let dev = selected_cam_path(&c);
            c.shell.show_toast(&format!("BörüYüz ({act}) başlatılıyor..."), "info");
            let c2 = c.clone();
            spawn_bg(
                move || {
                    let args: Vec<&str> = match act {
                        "enroll" => vec!["enroll", &user, "--device", &dev, "--json"],
                        "test" => vec!["test", &user, "--device", &dev, "--json"],
                        _ => vec!["clear", &user, "--json"],
                    };
                    boru_ui_rs::run_cmd_capture("boru-face", &args)
                },
                move |res| {
                    match res {
                        Ok(_) => c2.shell.show_toast(&format!("BörüYüz işlemi tamamlandı: {act}"), "ok"),
                        Err(e) => c2.shell.show_toast(&e, "warn"),
                    }
                    refresh_security(&c2);
                },
            );
        });
        act_row.append(&ab);
    }
    fin.append(&act_row);
    fin.append(&ctx.face_models_box);
    box_.append(&fcard);

    // PAM & Privacy Locks
    let (pcard, pin) = make_card("PAM Kimlik Doğrulama & Donanım Gizlilik Kilitleri");
    let fc = ctx.face_cfg.borrow().clone();
    let (sw_lock_r, sw_lock) = make_switch_row("Kilit Ekranı (BörüKilit / Wayfire)", "", fc.lock_screen);
    let (sw_gr_r, sw_gr) = make_switch_row("Oturum Açma Ekranı (greetd)", "", fc.greetd);
    let (sw_su_r, sw_su) = make_switch_row("Yönetici & Sudo Yetkisi (sudo / polkit-1)", "", fc.sudo_polkit);
    pin.append(&sw_lock_r);
    pin.append(&sw_gr_r);
    pin.append(&sw_su_r);

    let save_pam = make_btn("BörüYüz Politikasını Kaydet", "primary");
    {
        let c = ctx.clone();
        save_pam.connect_clicked(move |_| {
            let mut cfg = c.face_cfg.borrow_mut();
            cfg.device = selected_cam_path(&c);
            cfg.lock_screen = sw_lock.is_active();
            cfg.greetd = sw_gr.is_active();
            cfg.sudo_polkit = sw_su.is_active();
            let js = config::face_config_to_json(&cfg);
            match privileged::save_face_config_with_elevation(&js) {
                Ok(m) => c.shell.show_toast(&m, "ok"),
                Err(e) => c.shell.show_toast(&e, "danger"),
            }
        });
    }
    pin.append(&save_pam);

    let cam_lock = ctx.settings.borrow().camera_locked;
    let (cl_r, cl_sw) = make_switch_row("Kamera Gizlilik Kilidi", "Ayarlar içi kamera önizlemesini ve kullanımını engeller.", cam_lock);
    {
        let c = ctx.clone();
        cl_sw.connect_state_set(move |_, st| {
            {
                let mut s = c.settings.borrow_mut();
                s.camera_locked = st;
                let _ = s.save();
            }
            if st {
                stop_camera_preview(&c);
            }
            glib::Propagation::Proceed
        });
    }
    pin.append(&cl_r);

    let mic_lock = ctx.settings.borrow().mic_locked;
    let (ml_r, ml_sw) = make_switch_row("Mikrofon Gizlilik Kilidi", "Tüm PipeWire giriş aygıtlarını anında sessize alır.", mic_lock);
    {
        let c = ctx.clone();
        ml_sw.connect_state_set(move |_, st| {
            {
                let mut s = c.settings.borrow_mut();
                s.mic_locked = st;
                let _ = s.save();
            }
            let aud = c.audio.borrow();
            for src in aud.snapshot().sources {
                let _ = aud.set_source_mute(src.index, st);
            }
            glib::Propagation::Proceed
        });
    }
    pin.append(&ml_r);
    box_.append(&pcard);

    // Kernel Hardening & Firewall & Vault
    let (ncard, nin) = make_card("Çekirdek Ağ Sertleştirme (sysctl) & Güvenlik Duvarı (nftables)");
    let sec = sysfs::read_security_sysctl();
    for (lbl, key, val) in [
        ("TCP SYN Cookies Koruması", "sysctl_syncookies", sec.syncookies.unwrap_or(true)),
        ("ICMP Ping Yanıtlarını Engelle", "sysctl_icmp_ignore", sec.icmp_ignore_all.unwrap_or(false)),
        ("IPv6 Devre Dışı Bırak", "sysctl_disable_ipv6", sec.disable_ipv6.unwrap_or(false)),
    ] {
        let (r, sw) = make_switch_row(lbl, "", val);
        let c = ctx.clone();
        sw.connect_state_set(move |_, st| {
            let v = if st { "1" } else { "0" };
            if let Err(e) = privileged::apply_sysfs_or_pkexec(key, v) {
                c.shell.show_toast(&e, "warn");
            }
            glib::Propagation::Proceed
        });
        nin.append(&r);
    }
    nin.append(&make_kv_row("ASLR (randomize_va_space)", &sec.aslr_mode.map(|m| m.to_string()).unwrap_or_else(|| "—".into())));
    nin.append(&make_kv_row("nftables Kural Sayısı", &format!("{} satır", sec.nftables_rules.len())));
    let vault_btn = make_btn("BörüArchive Şifreli Kasa & .borukey Yöneticisi", "default");
    vault_btn.connect_clicked(|_| {
        let _ = spawn_detached("boru-archive", &[], None);
    });
    nin.append(&vault_btn);
    box_.append(&ncard);

    box_
}

fn selected_cam_path(ctx: &AppCtx) -> String {
    let idx = ctx.cam_dd.selected() as usize;
    if idx == 0 {
        return "auto".into();
    }
    ctx.cam_devices
        .borrow()
        .get(idx - 1)
        .map(|d| d.path.clone())
        .unwrap_or_else(|| "auto".into())
}

fn refresh_security(ctx: &AppCtx) {
    let devs = ffi::list_v4l2_devices();
    let mut labels = vec!["Otomatik (IR Öncelikli)".to_string()];
    for d in &devs {
        labels.push(format!("{} • {} ({})", d.path, d.kind_label(), d.name));
    }
    let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    ctx.cam_dd.set_model(Some(&StringList::new(&refs)));
    *ctx.cam_devices.borrow_mut() = devs;

    clear_box(&ctx.face_models_box);
    let models = config::list_face_models();
    if models.is_empty() {
        ctx.face_models_box.append(&make_muted("Kayıtlı yüz modeli yok (/var/lib/boru-face)."));
    } else {
        for m in models {
            ctx.face_models_box.append(&make_kv_row(&m.username, &format!("{} örnek • {}", m.samples, m.device)));
        }
    }
}

fn stop_camera_preview(ctx: &AppCtx) {
    if let Some(flag) = ctx.cam_stop.borrow_mut().take() {
        flag.store(true, Ordering::Relaxed);
    }
    ctx.cam_pic.set_visible(false);
    ctx.cam_toggle_btn.set_label("Canlı Önizlemeyi Aç");
    ctx.cam_status.set_label("Önizleme kapalı. Kamera serbest bırakıldı.");
}

fn toggle_camera_preview(ctx: &AppCtx) {
    if ctx.cam_stop.borrow().is_some() {
        stop_camera_preview(ctx);
        return;
    }
    if ctx.settings.borrow().camera_locked {
        ctx.shell.show_toast("Kamera gizlilik kilidi aktif!", "warn");
        return;
    }
    let dev_path = {
        let sel = selected_cam_path(ctx);
        if sel == "auto" {
            let list = ctx.cam_devices.borrow();
            list.iter()
                .find(|d| d.is_ir)
                .or_else(|| list.first())
                .map(|d| d.path.clone())
                .unwrap_or_default()
        } else {
            sel
        }
    };
    if dev_path.is_empty() {
        ctx.cam_status.set_label("V4L2 uyumlu kamera algılanmadı.");
        return;
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    *ctx.cam_stop.borrow_mut() = Some(stop_flag.clone());
    ctx.cam_toggle_btn.set_label("Önizlemeyi Durdur");
    ctx.cam_pic.set_visible(true);
    ctx.cam_status.set_label(&format!("Canlı akış başlatılıyor: {dev_path} (RAM içi, sıfır dosya)"));

    let (tx, rx) = mpsc::channel::<Result<CameraFrame, String>>();
    thread::spawn(move || {
        let mut stream = match V4l2Stream::open(&dev_path, 640, 360) {
            Ok(s) => s,
            Err(e) => {
                let _ = tx.send(Err(e));
                return;
            }
        };
        let mut buf = vec![0u8; 640 * 360 * 4 * 2];
        while !stop_flag.load(Ordering::Relaxed) {
            match stream.grab_rgba(&mut buf) {
                Ok((w, h)) => {
                    let len = (w as usize) * (h as usize) * 4;
                    if len <= buf.len() {
                        let _ = tx.send(Ok(CameraFrame {
                            width: w,
                            height: h,
                            rgba: buf[..len].to_vec(),
                        }));
                    }
                }
                Err(rc) if rc == -libc::EAGAIN => {}
                Err(rc) => {
                    let _ = tx.send(Err(format!("V4L2 kare hatası (errno {})", -rc)));
                    break;
                }
            }
        }
    });

    let c = ctx.clone();
    glib::timeout_add_local(Duration::from_millis(65), move || {
        if c.cam_stop.borrow().is_none() {
            return glib::ControlFlow::Break;
        }
        let mut latest = None;
        while let Ok(item) = rx.try_recv() {
            match item {
                Ok(frame) => latest = Some(frame),
                Err(err) => {
                    c.cam_status.set_label(&err);
                    stop_camera_preview(&c);
                    return glib::ControlFlow::Break;
                }
            }
        }
        if let Some(f) = latest {
            let bytes = glib::Bytes::from_owned(f.rgba);
            let tex = gdk::MemoryTexture::new(
                f.width as i32,
                f.height as i32,
                gdk::MemoryFormat::R8g8b8a8,
                &bytes,
                (f.width * 4) as usize,
            );
            c.cam_pic.set_paintable(Some(&tex));
            c.cam_status.set_label(&format!("Canlı V4L2 akışı: {}×{} (RAM içi)", f.width, f.height));
        }
        glib::ControlFlow::Continue
    });
}

/* ---------------- 9. STORAGE & DUAL-BOOT TAB ---------------- */

fn build_storage_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    let hdr = GtkBox::new(Orientation::Horizontal, 10);
    hdr.append(&make_heading("Depolama & Dual-Boot (statvfs + UDisks2 D-Bus)"));
    let sp = GtkBox::new(Orientation::Horizontal, 0);
    sp.set_hexpand(true);
    hdr.append(&sp);
    let btn_r = make_btn("Yenile", "default");
    {
        let c = ctx.clone();
        btn_r.connect_clicked(move |_| refresh_storage(&c));
    }
    hdr.append(&btn_r);
    box_.append(&hdr);

    let (mcard, min) = make_card("Bağlı Disk Bölümleri");
    min.append(&ctx.sto_mounts_box);
    box_.append(&mcard);

    let (bcard, bin) = make_card("Fiziksel Diskler (/sys/block)");
    bin.append(&ctx.sto_blocks_box);
    box_.append(&bcard);

    let (ucard, uin) = make_card("Dual-Boot Windows (NTFS) & Çıkarılabilir Sürücüler");
    uin.append(&ctx.sto_udisks_box);
    let enc_b = make_btn("Harici Disk & Kasa Şifreleme (BörüArchive)", "default");
    enc_b.connect_clicked(|_| {
        let _ = spawn_detached("boru-archive", &[], None);
    });
    uin.append(&enc_b);
    box_.append(&ucard);

    box_
}

fn refresh_storage(ctx: &AppCtx) {
    clear_box(&ctx.sto_mounts_box);
    for m in sysfs::list_mounts() {
        let col = GtkBox::new(Orientation::Vertical, 6);
        col.add_css_class("boru-ayar-row");
        let top = GtkBox::new(Orientation::Horizontal, 8);
        let title = Label::new(Some(&format!("{} → {} ({})", m.device, m.mountpoint, m.fstype)));
        title.set_hexpand(true);
        title.set_xalign(0.0);
        let usage = Label::new(Some(&format!(
            "{} / {} (%{:.0})",
            format_bytes(m.stats.used()),
            format_bytes(m.stats.total),
            m.stats.used_ratio() * 100.0
        )));
        usage.add_css_class("boru-mono");
        top.append(&title);
        top.append(&usage);
        col.append(&top);
        col.append(&make_meter(m.stats.used_ratio()));
        ctx.sto_mounts_box.append(&col);
    }

    clear_box(&ctx.sto_blocks_box);
    for d in sysfs::list_block_devices() {
        let temp_txt = d.temp_c.map(|t| format!(" • {t:.0}°C")).unwrap_or_default();
        ctx.sto_blocks_box.append(&make_kv_row(
            &format!("{} ({})", d.dev_path, d.model),
            &format!("{} • {}{temp_txt}", format_bytes(d.size_bytes), d.kind),
        ));
    }

    clear_box(&ctx.sto_udisks_box);
    let parts = dbus::udisks_list_partitions();
    if parts.is_empty() {
        ctx.sto_udisks_box.append(&make_muted("UDisks2 üzerinden algılanan harici veya Dual-Boot NTFS bölümü yok."));
    } else {
        for p in parts {
            let r = GtkBox::new(Orientation::Horizontal, 10);
            r.add_css_class("boru-ayar-row");
            let l = Label::new(Some(&format!("{} • {} ({} / {})", p.device, p.label, p.fstype, format_bytes(p.size_bytes))));
            l.set_hexpand(true);
            l.set_xalign(0.0);
            r.append(&l);
            if let Some(mp) = p.mountpoints.first().cloned() {
                r.append(&make_badge("BAĞLI", "ok"));
                let open_b = make_btn("Klasörler'de Aç", "primary");
                open_b.connect_clicked(move |_| {
                    let _ = spawn_detached("boru-files", std::slice::from_ref(&mp), None);
                });
                let um_b = make_btn("Ayır", "default");
                let c = ctx.clone();
                let op = p.object_path.clone();
                um_b.connect_clicked(move |_| {
                    match dbus::udisks_unmount(&op) {
                        Ok(()) => c.shell.show_toast("Birim güvenli şekilde ayrıldı.", "ok"),
                        Err(e) => c.shell.show_toast(&e, "warn"),
                    }
                    refresh_storage(&c);
                });
                r.append(&open_b);
                r.append(&um_b);
            } else {
                let m_b = make_btn("Tek Tıkla Bağla", "primary");
                let c = ctx.clone();
                let op = p.object_path.clone();
                m_b.connect_clicked(move |_| {
                    match dbus::udisks_mount(&op) {
                        Ok(mp) => c.shell.show_toast(&format!("Bağlandı: {mp}"), "ok"),
                        Err(e) => c.shell.show_toast(&e, "warn"),
                    }
                    refresh_storage(&c);
                });
                r.append(&m_b);
            }
            if p.removable && !p.drive_path.is_empty() && p.drive_path != "/" {
                let ej_b = make_btn("Çıkar", "danger");
                let c = ctx.clone();
                let dp = p.drive_path.clone();
                ej_b.connect_clicked(move |_| {
                    let _ = dbus::udisks_power_off(&dp);
                    refresh_storage(&c);
                });
                r.append(&ej_b);
            }
            ctx.sto_udisks_box.append(&r);
        }
    }
}

/* ---------------- 10. LOCALE, DATETIME & USERS TAB ---------------- */

fn build_locale_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    box_.append(&make_heading("Tarih, Saat, Dil & Kullanıcı Hesapları"));

    let (ccard, cin) = make_card("Saat & Saat Dilimi (timedate1 D-Bus)");
    ctx.loc_clock_lbl.add_css_class("boru-ayar-metric-val");
    ctx.loc_clock_lbl.set_xalign(0.0);
    cin.append(&ctx.loc_clock_lbl);
    cin.append(&ctx.loc_date_lbl);

    let tz_row = GtkBox::new(Orientation::Horizontal, 10);
    tz_row.add_css_class("boru-ayar-row");
    tz_row.append(&Label::new(Some("Saat Dilimi:")));
    tz_row.append(&ctx.loc_tz_lbl);
    ctx.loc_tz_dd.set_hexpand(true);
    let tz_btn = make_btn("Uygula", "primary");
    {
        let c = ctx.clone();
        tz_btn.connect_clicked(move |_| {
            let tz = COMMON_TIMEZONES[c.loc_tz_dd.selected() as usize];
            match dbus::timedate_set_timezone(tz) {
                Ok(()) => c.shell.show_toast(&format!("Saat dilimi: {tz}"), "ok"),
                Err(e) => c.shell.show_toast(&e, "warn"),
            }
            refresh_locale(&c);
        });
    }
    tz_row.append(&ctx.loc_tz_dd);
    tz_row.append(&tz_btn);
    cin.append(&tz_row);

    let ntp_row = GtkBox::new(Orientation::Horizontal, 12);
    ntp_row.add_css_class("boru-ayar-row");
    let nl = Label::new(Some("Otomatik Ağ Saati (NTP)"));
    nl.set_hexpand(true);
    nl.set_xalign(0.0);
    ntp_row.append(&nl);
    ntp_row.append(&ctx.loc_ntp_sw);
    {
        let c = ctx.clone();
        ctx.loc_ntp_sw.connect_state_set(move |_, st| {
            if !c.updating.get() {
                if let Err(e) = dbus::timedate_set_ntp(st) {
                    c.shell.show_toast(&e, "warn");
                }
            }
            glib::Propagation::Proceed
        });
    }
    cin.append(&ntp_row);

    let rtc_row = GtkBox::new(Orientation::Horizontal, 12);
    rtc_row.add_css_class("boru-ayar-row");
    let rl = Label::new(Some("Donanım Saatini Yerel Saat Yap (Dual-Boot Windows uyumu)"));
    rl.set_hexpand(true);
    rl.set_xalign(0.0);
    rtc_row.append(&rl);
    rtc_row.append(&ctx.loc_rtc_sw);
    {
        let c = ctx.clone();
        ctx.loc_rtc_sw.connect_state_set(move |_, st| {
            if !c.updating.get() {
                if let Err(e) = dbus::timedate_set_local_rtc(st) {
                    c.shell.show_toast(&e, "warn");
                }
            }
            glib::Propagation::Proceed
        });
    }
    cin.append(&rtc_row);

    let (fmt_r, fmt_sw) = make_switch_row("24 Saat Biçimi", "", ctx.settings.borrow().clock_24h);
    {
        let c = ctx.clone();
        fmt_sw.connect_state_set(move |_, st| {
            let mut s = c.settings.borrow_mut();
            s.clock_24h = st;
            let _ = s.save();
            glib::Propagation::Proceed
        });
    }
    cin.append(&fmt_r);
    box_.append(&ccard);

    // Language & Hostname
    let (hcard, hin) = make_card("Bilgisayar Adı (hostname1 D-Bus) & Dil");
    let hrow = GtkBox::new(Orientation::Horizontal, 10);
    ctx.loc_host_entry.set_hexpand(true);
    let hsave = make_btn("Adı Kaydet", "primary");
    {
        let c = ctx.clone();
        hsave.connect_clicked(move |_| {
            let name = c.loc_host_entry.text().to_string();
            match dbus::hostname_set(&name) {
                Ok(()) => c.shell.show_toast("Bilgisayar adı güncellendi.", "ok"),
                Err(e) => c.shell.show_toast(&e, "warn"),
            }
        });
    }
    hrow.append(&Label::new(Some("Hostname:")));
    hrow.append(&ctx.loc_host_entry);
    hrow.append(&hsave);
    hin.append(&hrow);

    let lang_row = GtkBox::new(Orientation::Horizontal, 8);
    for (code, lbl) in [("tr_TR.UTF-8", "Türkçe (tr_TR)"), ("en_US.UTF-8", "English (en_US)")] {
        let lb = make_btn(lbl, if ctx.settings.borrow().locale == code { "primary" } else { "default" });
        let c = ctx.clone();
        lb.connect_clicked(move |_| {
            let mut s = c.settings.borrow_mut();
            s.locale = code.into();
            let _ = s.save();
            c.shell.show_toast(&format!("Tercih edilen dil kaydedildi: {lbl}"), "ok");
        });
        lang_row.append(&lb);
    }
    hin.append(&lang_row);
    box_.append(&hcard);

    // Local Users
    let (ucard, uin) = make_card("Yerel Kullanıcı Hesapları");
    for u in dbus::list_local_users() {
        uin.append(&make_kv_row(
            &format!("{} ({})", u.real_name, u.username),
            &format!("UID {} • {} • {}", u.uid, if u.is_admin { "Yönetici" } else { "Standart" }, u.shell),
        ));
    }
    box_.append(&ucard);

    box_
}

fn refresh_locale(ctx: &AppCtx) {
    let now = Local::now();
    let fmt = if ctx.settings.borrow().clock_24h { "%H:%M:%S" } else { "%I:%M:%S %p" };
    ctx.loc_clock_lbl.set_label(&now.format(fmt).to_string());
    ctx.loc_date_lbl.set_label(&now.format("%d.%m.%Y").to_string());

    let td = dbus::timedate_get();
    ctx.loc_tz_lbl.set_label(&td.timezone);
    if let Some(pos) = COMMON_TIMEZONES.iter().position(|z| *z == td.timezone) {
        ctx.loc_tz_dd.set_selected(pos as u32);
    }
    ctx.updating.set(true);
    ctx.loc_ntp_sw.set_active(td.ntp);
    ctx.loc_rtc_sw.set_active(td.local_rtc);
    ctx.updating.set(false);

    let hn = dbus::hostname_get();
    ctx.loc_host_entry.set_text(&hn.static_name);
}

/* ---------------- 11. APPS, NOTIFICATIONS, A11Y, AUTOSTART & SYSTEM/OTA ---------------- */

fn build_system_tab(ctx: &AppCtx) -> GtkBox {
    let box_ = GtkBox::new(Orientation::Vertical, 16);
    box_.append(&make_heading("Uygulamalar, Bildirimler, Erişilebilirlik & Sistem/OTA"));

    // Default Apps (mimeapps.list)
    let (acard, ain) = make_card("Varsayılan Uygulamalar (XDG mimeapps.list)");
    let defaults = config::load_default_apps();
    let desktop_apps = config::scan_desktop_apps();
    let mut ids: Vec<String> = desktop_apps.iter().map(|(id, _)| id.clone()).collect();
    let mut labels: Vec<String> = desktop_apps.iter().map(|(id, nm)| format!("{nm} ({id})")).collect();
    if ids.is_empty() {
        for (_, _, fb) in DEFAULT_APP_SLOTS {
            if !ids.iter().any(|x| x == fb) {
                ids.push((*fb).to_string());
                labels.push((*fb).to_string());
            }
        }
    }
    for (mime, slot_name, _) in DEFAULT_APP_SLOTS {
        let r = GtkBox::new(Orientation::Horizontal, 10);
        r.add_css_class("boru-ayar-row");
        let l = Label::new(Some(slot_name));
        l.set_hexpand(true);
        l.set_xalign(0.0);
        let lrefs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let dd = DropDown::from_strings(&lrefs);
        if let Some(cur) = defaults.get(*mime) {
            if let Some(pos) = ids.iter().position(|id| id == cur) {
                dd.set_selected(pos as u32);
            }
        }
        let ids_c = ids.clone();
        let mime_s = (*mime).to_string();
        let c = ctx.clone();
        dd.connect_selected_notify(move |d| {
            if let Some(df) = ids_c.get(d.selected() as usize) {
                match config::save_default_app(&mime_s, df) {
                    Ok(()) => c.shell.show_toast(&format!("Varsayılan kaydedildi: {df}"), "ok"),
                    Err(e) => c.shell.show_toast(&e, "warn"),
                }
            }
        });
        r.append(&l);
        r.append(&dd);
        ain.append(&r);
    }
    box_.append(&acard);

    // Notifications & Accessibility
    let (ncard, nin) = make_card("Bildirimler & Erişilebilirlik");
    let s = ctx.settings.borrow().clone();
    let (r_dnd, sw_dnd) = make_switch_row("Rahatsız Etme Modu", "Açılır bildirim pencerelerini sessize alır.", s.dnd_enabled);
    {
        let c = ctx.clone();
        sw_dnd.connect_state_set(move |_, st| {
            let mut x = c.settings.borrow_mut();
            x.dnd_enabled = st;
            let _ = x.save();
            glib::Propagation::Proceed
        });
    }
    let (r_lt, sw_lt) = make_switch_row("Büyük Metin (+3pt)", "Tüm GTK arayüzlerinde yazı boyutunu artırır.", s.a11y_large_text);
    {
        let c = ctx.clone();
        sw_lt.connect_state_set(move |_, st| {
            let snap = {
                let mut x = c.settings.borrow_mut();
                x.a11y_large_text = st;
                let _ = x.save();
                x.clone()
            };
            let _ = config::sync_gtk_settings(&get_active_theme(), &snap, &config::xdg_config_home());
            glib::Propagation::Proceed
        });
    }
    let (r_rm, sw_rm) = make_switch_row("Hareketi Azalt", "GTK animasyonlarını kapatır ve Wayfire animasyon süresini 0ms yapar.", s.a11y_reduce_motion);
    {
        let c = ctx.clone();
        sw_rm.connect_state_set(move |_, st| {
            let snap = {
                let mut x = c.settings.borrow_mut();
                x.a11y_reduce_motion = st;
                let _ = x.save();
                x.clone()
            };
            let _ = config::sync_gtk_settings(&get_active_theme(), &snap, &config::xdg_config_home());
            let mut ini = c.wayfire_ini.borrow_mut();
            let dur = if st { "0ms circle" } else { "200ms circle" };
            ini.set("animate", "duration", dur);
            let _ = ini.save_atomic();
            let _ = wayfire::set_wayfire_option_live("animate", "duration", dur.into());
            glib::Propagation::Proceed
        });
    }
    let (r_hc, sw_hc) = make_switch_row("Yüksek Kontrast", "Tercih olarak kaydeder.", s.a11y_high_contrast);
    {
        let c = ctx.clone();
        sw_hc.connect_state_set(move |_, st| {
            let mut x = c.settings.borrow_mut();
            x.a11y_high_contrast = st;
            let _ = x.save();
            glib::Propagation::Proceed
        });
    }
    nin.append(&r_dnd);
    nin.append(&r_lt);
    nin.append(&r_rm);
    nin.append(&r_hc);
    box_.append(&ncard);

    // Wayfire Autostart
    let (ascard, asin) = make_card("Başlangıç Uygulamaları (wayfire.ini [autostart])");
    let add_as = GtkBox::new(Orientation::Horizontal, 8);
    let ak = Entry::new();
    ak.set_placeholder_text(Some("anahtar (örn: muzik)"));
    ak.set_width_chars(14);
    let ac = Entry::new();
    ac.set_placeholder_text(Some("komut"));
    ac.set_hexpand(true);
    let ab = make_btn("Ekle", "primary");
    {
        let c = ctx.clone();
        let ak2 = ak.clone();
        let ac2 = ac.clone();
        ab.connect_clicked(move |_| {
            let k = ak2.text().trim().to_string();
            let cmd = ac2.text().trim().to_string();
            if !k.is_empty() && !cmd.is_empty() {
                let mut ini = c.wayfire_ini.borrow_mut();
                ini.set_autostart_enabled(&k, &cmd, true);
                let _ = ini.save_atomic();
                ak2.set_text("");
                ac2.set_text("");
                refresh_autostart(&c);
            }
        });
    }
    add_as.append(&ak);
    add_as.append(&ac);
    add_as.append(&ab);
    asin.append(&add_as);
    asin.append(&ctx.sys_autostart_box);
    box_.append(&ascard);

    // Hardware & DMI
    let dmi = sysfs::read_hardware_dmi();
    let uname = ffi::uname_info();
    let (scard, sin) = make_card("Sistem & Donanım Özeti");
    sin.append(&make_kv_row("İşletim Sistemi", &dmi.os_release));
    sin.append(&make_kv_row("Çekirdek / Mimari", &format!("{} {} ({})", uname.sysname, uname.release, uname.machine)));
    sin.append(&make_kv_row("Cihaz / Üretici", &format!("{} {}", dmi.vendor, dmi.product)));
    sin.append(&make_kv_row("Anakart / BIOS", &format!("{} • {}", dmi.board_name, dmi.bios_version)));
    sin.append(&make_kv_row("Grafik (GPU)", &if dmi.gpus.is_empty() { "—".into() } else { dmi.gpus.join(" | ") }));
    sin.append(&make_kv_row("Çalışma Süresi", &sysfs::format_uptime(sysfs::read_uptime_secs())));
    box_.append(&scard);

    // Btrfs OTA
    let (ocard, oin) = make_card("Btrfs Anlık Görüntü & Geri Dönüş (boru-ota)");
    ctx.sys_ota_view.set_editable(false);
    ctx.sys_ota_view.set_monospace(true);
    ctx.sys_ota_view.set_wrap_mode(gtk4::WrapMode::WordChar);
    ctx.sys_ota_view.add_css_class("boru-ayar-row");
    oin.append(&ctx.sys_ota_view);

    let obtn = GtkBox::new(Orientation::Horizontal, 8);
    for (sub, lbl, style, elev) in [
        ("check", "Güncelleme Kontrol Et", "default", false),
        ("snapshot", "Anlık Görüntü Al (Polkit)", "primary", true),
        ("rollback", "Son Noktaya Geri Dön (Polkit)", "danger", true),
    ] {
        let b = make_btn(lbl, style);
        let c = ctx.clone();
        if sub == "rollback" {
            let armed = Rc::new(Cell::new(false));
            let b_ref = b.clone();
            b.connect_clicked(move |_| {
                if !armed.get() {
                    armed.set(true);
                    b_ref.set_label("Onay için tekrar tıklayın (5sn)");
                    c.shell.show_toast("Geri dönüşü başlatmak için 5sn içinde tekrar tıklayın.", "warn");
                    let a_reset = armed.clone();
                    let br = b_ref.clone();
                    glib::timeout_add_local_once(Duration::from_secs(5), move || {
                        if a_reset.get() {
                            a_reset.set(false);
                            br.set_label("Son Noktaya Geri Dön (Polkit)");
                        }
                    });
                    return;
                }
                armed.set(false);
                b_ref.set_label("Son Noktaya Geri Dön (Polkit)");
                c.shell.show_toast("boru-ota rollback çalıştırılıyor...", "info");
                let c2 = c.clone();
                spawn_bg(
                    move || privileged::run_ota_command("rollback", elev),
                    move |res| {
                        match res {
                            Ok(out) => {
                                c2.sys_ota_view.buffer().set_text(&out);
                                c2.shell.show_toast("boru-ota rollback tamamlandı.", "ok");
                            }
                            Err(e) => c2.shell.show_toast(&e, "warn"),
                        }
                    },
                );
            });
        } else {
            b.connect_clicked(move |_| {
                c.shell.show_toast(&format!("boru-ota {sub} çalıştırılıyor..."), "info");
                let c2 = c.clone();
                spawn_bg(
                    move || privileged::run_ota_command(sub, elev),
                    move |res| {
                        match res {
                            Ok(out) => {
                                c2.sys_ota_view.buffer().set_text(&out);
                                c2.shell.show_toast(&format!("boru-ota {sub} tamamlandı."), "ok");
                            }
                            Err(e) => c2.shell.show_toast(&e, "warn"),
                        }
                    },
                );
            });
        }
        obtn.append(&b);
    }
    oin.append(&obtn);
    box_.append(&ocard);

    box_
}

fn refresh_autostart(ctx: &AppCtx) {
    clear_box(&ctx.sys_autostart_box);
    let entries = ctx.wayfire_ini.borrow().list_autostart();
    for ent in entries {
        let r = GtkBox::new(Orientation::Horizontal, 10);
        r.add_css_class("boru-ayar-row");
        let l = Label::new(Some(&format!("{} → {}", ent.key, ent.command)));
        l.set_hexpand(true);
        l.set_xalign(0.0);
        l.set_ellipsize(pango::EllipsizeMode::End);
        let sw = Switch::new();
        sw.set_active(ent.enabled);
        {
            let c = ctx.clone();
            let k = ent.key.clone();
            let cmd = ent.command.clone();
            sw.connect_state_set(move |_, st| {
                let mut ini = c.wayfire_ini.borrow_mut();
                ini.set_autostart_enabled(&k, &cmd, st);
                let _ = ini.save_atomic();
                glib::Propagation::Proceed
            });
        }
        let rm = make_btn("Sil", "danger");
        {
            let c = ctx.clone();
            let k = ent.key.clone();
            rm.connect_clicked(move |_| {
                {
                    let mut ini = c.wayfire_ini.borrow_mut();
                    ini.remove_key("autostart", &k);
                    let _ = ini.save_atomic();
                }
                refresh_autostart(&c);
            });
        }
        r.append(&l);
        r.append(&sw);
        r.append(&rm);
        ctx.sys_autostart_box.append(&r);
    }
}

fn refresh_system(ctx: &AppCtx) {
    refresh_autostart(ctx);
    let c = ctx.clone();
    spawn_bg(
        || privileged::run_ota_command("status", false),
        move |res| {
            let txt = res.unwrap_or_else(|e| format!("boru-ota yanıt vermedi: {e}"));
            c.sys_ota_view.buffer().set_text(&txt);
        },
    );
}
