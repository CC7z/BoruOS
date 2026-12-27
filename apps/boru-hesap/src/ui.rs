//! BörüHesap GTK4 v2.0 UI — 7 connected sidebar tabs:
//! Normal, Bilimsel, Desmos Grafik, Bluebook, Birimler, Kur Çevirici, Geçmiş.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use boru_ui_rs::helpers::copy_text_to_clipboard;
use boru_ui_rs::tokens::get_active_theme;
use boru_ui_rs::BoruWindowShell;
use gtk4::gio;
use gtk4::glib;
use gtk4::pango::EllipsizeMode;
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Application, Box as GtkBox, Button, CssProvider, DrawingArea, DropDown,
    Entry, EventControllerScroll, EventControllerScrollFlags, FileDialog, FlowBox, GestureClick,
    GestureDrag, Grid, Label, ListBox, ListBoxRow, Orientation, Paned, PolicyType, Revealer,
    RevealerTransitionType, Scale, ScrolledWindow, SelectionMode, Stack, StackTransitionType,
};

use crate::currency::{
    clear_manual_overrides, convert_currency, effective_rate_in_try, fetch_live_rates,
    is_cache_fresh, load_currency_cache, set_manual_rate, CurrencyState, CURRENCIES,
};
use crate::graph::{
    evaluate_workspace, export_graph_png, graph_color_hex, graph_presets, render_graph_to_cairo,
    GraphEvaluation, GraphItem, GraphRenderOptions, ParsedStmt, RegressionKind, TableData,
    Viewport,
};
use crate::history::{load_history, load_prefs, save_history, save_prefs, HistoryEntry, Prefs};
use crate::math_engine::{
    eval_str, format_as_fraction_or_decimal, format_number, normalize_expr, parse_expr,
    EvalContext, UserFunc,
};
use crate::units::{convert_all_in_category, convert_unit, CATEGORIES};

enum RateMsg {
    Updated(CurrencyState),
    Failed(String),
}

// ---- Reusable Desmos / Bluebook Graph Workspace ----

struct GraphWsState {
    items: Vec<GraphItem>,
    next_id: usize,
    table: TableData,
    viewport: Viewport,
    degrees: bool,
    show_grid: bool,
    show_axes: bool,
    default_fraction: bool,
    selected_poi: Option<usize>,
    last_eval: Option<GraphEvaluation>,
    focused_entry: Option<Entry>,
    drag_origin: (f64, f64),
    drag_start_vp: Viewport,
}

#[derive(Clone)]
struct GraphWs {
    root: GtkBox,
    state: Rc<RefCell<GraphWsState>>,
    expr_list_box: GtkBox,
    table_revealer: Revealer,
    table_rows_box: GtkBox,
    canvas: DrawingArea,
    xmin_e: Entry,
    xmax_e: Entry,
    ymin_e: Entry,
    ymax_e: Entry,
    deg_btn: Button,
    grid_btn: Button,
    axis_btn: Button,
    kb_revealer: Revealer,
    shell: BoruWindowShell,
    range_guard: Rc<Cell<bool>>,
}

impl GraphWs {
    fn new(
        shell: BoruWindowShell,
        is_bluebook: bool,
        initial_exprs: &[&str],
        initial_deg: bool,
    ) -> Self {
        let mut items = Vec::new();
        let mut next_id = 1usize;
        for (i, ex) in initial_exprs.iter().enumerate() {
            items.push(GraphItem::new(next_id, *ex, i));
            next_id += 1;
        }
        if items.is_empty() {
            items.push(GraphItem::new(next_id, "y = x^2 - 4", 0));
            next_id += 1;
        }

        let vp = Viewport::default_centered();
        let state = Rc::new(RefCell::new(GraphWsState {
            items,
            next_id,
            table: TableData::default(),
            viewport: vp,
            degrees: initial_deg,
            show_grid: true,
            show_axes: true,
            default_fraction: is_bluebook,
            selected_poi: None,
            last_eval: None,
            focused_entry: None,
            drag_origin: (0.0, 0.0),
            drag_start_vp: vp,
        }));

        let root = GtkBox::new(Orientation::Vertical, 8);
        root.set_margin_start(14);
        root.set_margin_end(14);
        root.set_margin_top(12);
        root.set_margin_bottom(12);
        root.set_hexpand(true);
        root.set_vexpand(true);

        // Top bar
        let topbar = GtkBox::new(Orientation::Horizontal, 6);
        if is_bluebook {
            let pill = Label::new(Some("BLUEBOOK SINAV MODU"));
            pill.add_css_class("boru-bluebook-pill");
            topbar.append(&pill);
        } else {
            let title = Label::new(Some("Desmos Grafik"));
            title.add_css_class("boru-heading");
            topbar.append(&title);
        }

        let presets_box = GtkBox::new(Orientation::Horizontal, 4);
        presets_box.set_margin_start(6);
        let presets_scroll = ScrolledWindow::new();
        presets_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
        presets_scroll.set_hexpand(true);
        presets_scroll.set_child(Some(&presets_box));
        topbar.append(&presets_scroll);

        let deg_btn = Button::with_label(if initial_deg { "DEG" } else { "RAD" });
        deg_btn.add_css_class("boru-seg-btn");
        deg_btn.add_css_class("boru-seg-btn-active");
        let grid_btn = Button::with_label("Izgara");
        grid_btn.add_css_class("boru-seg-btn");
        grid_btn.add_css_class("boru-seg-btn-active");
        let axis_btn = Button::with_label("Eksen");
        axis_btn.add_css_class("boru-seg-btn");
        axis_btn.add_css_class("boru-seg-btn-active");
        let btn_home = Button::with_label("Ev");
        let btn_png = Button::with_label("PNG");
        let btn_kb = Button::with_label("Klavye");
        let btn_exam_reset = Button::with_label("Sınavı Sıfırla");
        btn_exam_reset.add_css_class("boru-btn-danger");

        for w in [
            deg_btn.upcast_ref::<gtk4::Widget>(),
            grid_btn.upcast_ref(),
            axis_btn.upcast_ref(),
            btn_home.upcast_ref(),
            btn_png.upcast_ref(),
            btn_kb.upcast_ref(),
        ] {
            topbar.append(w);
        }
        if is_bluebook {
            topbar.append(&btn_exam_reset);
        }
        root.append(&topbar);

        // Split pane: Expressions + Table (left) | Cairo Canvas (right)
        let paned = Paned::new(Orientation::Horizontal);
        paned.set_hexpand(true);
        paned.set_vexpand(true);

        let left_col = GtkBox::new(Orientation::Vertical, 8);
        left_col.set_size_request(350, -1);
        left_col.set_margin_end(10);

        let add_row = GtkBox::new(Orientation::Horizontal, 6);
        let btn_add_expr = Button::with_label("+ İfade");
        btn_add_expr.add_css_class("boru-btn-primary");
        let btn_add_table = Button::with_label("+ Tablo");
        let btn_add_slider = Button::with_label("+ Kaydırıcı");
        add_row.append(&btn_add_expr);
        add_row.append(&btn_add_table);
        add_row.append(&btn_add_slider);
        left_col.append(&add_row);

        let sat_strip_opt = if is_bluebook {
            let sat_strip = GtkBox::new(Orientation::Horizontal, 4);
            let sat_sc = ScrolledWindow::new();
            sat_sc.set_policy(PolicyType::Automatic, PolicyType::Never);
            sat_sc.set_child(Some(&sat_strip));
            left_col.append(&sat_sc);
            Some(sat_strip)
        } else {
            None
        };

        let expr_scroll = ScrolledWindow::new();
        expr_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
        expr_scroll.set_vexpand(true);
        let expr_list_box = GtkBox::new(Orientation::Vertical, 8);
        expr_scroll.set_child(Some(&expr_list_box));
        left_col.append(&expr_scroll);

        // Collapsible Data Table (x1 | y1)
        let table_revealer = Revealer::new();
        table_revealer.set_transition_type(RevealerTransitionType::SlideUp);
        let table_card = GtkBox::new(Orientation::Vertical, 6);
        table_card.add_css_class("boru-card-tight");
        let tbl_hdr = GtkBox::new(Orientation::Horizontal, 6);
        let tbl_lbl = Label::new(Some("VERİ TABLOSU (x1 | y1)"));
        tbl_lbl.add_css_class("boru-section-label");
        tbl_lbl.set_hexpand(true);
        tbl_lbl.set_xalign(0.0);
        let btn_tbl_add = Button::with_label("+ Satır");
        btn_tbl_add.add_css_class("boru-pad-mini");
        let btn_tbl_clr = Button::with_label("Temizle");
        btn_tbl_clr.add_css_class("boru-pad-mini");
        tbl_hdr.append(&tbl_lbl);
        tbl_hdr.append(&btn_tbl_add);
        tbl_hdr.append(&btn_tbl_clr);
        table_card.append(&tbl_hdr);
        let tbl_sc = ScrolledWindow::new();
        tbl_sc.set_max_content_height(150);
        tbl_sc.set_propagate_natural_height(true);
        let table_rows_box = GtkBox::new(Orientation::Vertical, 4);
        tbl_sc.set_child(Some(&table_rows_box));
        table_card.append(&tbl_sc);
        table_revealer.set_child(Some(&table_card));
        left_col.append(&table_revealer);

        paned.set_start_child(Some(&left_col));

        // Right column: Interactive Cairo canvas + range bar
        let right_col = GtkBox::new(Orientation::Vertical, 6);
        right_col.set_hexpand(true);
        right_col.set_vexpand(true);

        let canvas = DrawingArea::new();
        canvas.add_css_class("boru-graph-canvas");
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        canvas.set_content_width(480);
        canvas.set_content_height(380);
        right_col.append(&canvas);

        let range_bar = GtkBox::new(Orientation::Horizontal, 6);
        let make_rng = |lbl_txt: &str, init: f64| -> (Label, Entry) {
            let l = Label::new(Some(lbl_txt));
            l.add_css_class("boru-caption");
            let e = Entry::new();
            e.add_css_class("boru-mono");
            e.set_width_chars(6);
            e.set_text(&format!("{init:.1}"));
            (l, e)
        };
        let (lx1, xmin_e) = make_rng("xMin", vp.x_min);
        let (lx2, xmax_e) = make_rng("xMax", vp.x_max);
        let (ly1, ymin_e) = make_rng("yMin", vp.y_min);
        let (ly2, ymax_e) = make_rng("yMax", vp.y_max);
        let btn_zout = Button::with_label("−");
        btn_zout.add_css_class("boru-pad-mini");
        let btn_zin = Button::with_label("+");
        btn_zin.add_css_class("boru-pad-mini");
        let rng_sp = GtkBox::new(Orientation::Horizontal, 0);
        rng_sp.set_hexpand(true);
        for w in [
            lx1.upcast_ref::<gtk4::Widget>(),
            xmin_e.upcast_ref(),
            lx2.upcast_ref(),
            xmax_e.upcast_ref(),
            ly1.upcast_ref(),
            ymin_e.upcast_ref(),
            ly2.upcast_ref(),
            ymax_e.upcast_ref(),
            rng_sp.upcast_ref(),
            btn_zout.upcast_ref(),
            btn_zin.upcast_ref(),
        ] {
            range_bar.append(w);
        }
        right_col.append(&range_bar);
        paned.set_end_child(Some(&right_col));
        paned.set_position(370);
        root.append(&paned);

        // Collapsible bottom Math Keyboard
        let kb_revealer = Revealer::new();
        kb_revealer.set_transition_type(RevealerTransitionType::SlideUp);
        let kb_flow = FlowBox::new();
        kb_flow.set_selection_mode(SelectionMode::None);
        kb_flow.set_max_children_per_line(12);
        kb_flow.set_row_spacing(4);
        kb_flow.set_column_spacing(4);
        kb_flow.add_css_class("boru-card-tight");
        kb_revealer.set_child(Some(&kb_flow));
        root.append(&kb_revealer);

        let ws = Self {
            root,
            state,
            expr_list_box,
            table_revealer,
            table_rows_box,
            canvas,
            xmin_e,
            xmax_e,
            ymin_e,
            ymax_e,
            deg_btn,
            grid_btn,
            axis_btn,
            kb_revealer,
            shell,
            range_guard: Rc::new(Cell::new(false)),
        };

        // Wire SAT Bluebook quick-function strip
        if let Some(sat_strip) = sat_strip_opt {
            for (lbl, snippet) in [
                ("mean", "mean(x1)"),
                ("median", "median(x1)"),
                ("stdev", "stdev(x1)"),
                ("mad", "mad(x1)"),
                ("nCr", "nCr(10,3)"),
                ("nPr", "nPr(5,2)"),
                ("Doğrusal", "y1 ~ m*x1 + b"),
                ("Kuadratik", "y1 ~ a*x1^2 + b*x1 + c"),
            ] {
                let b = Button::with_label(lbl);
                b.add_css_class("boru-pad-mini");
                let w = ws.clone();
                let snip = snippet.to_string();
                b.connect_clicked(move |_| w.insert_token(&snip));
                sat_strip.append(&b);
            }
        }

        // Populate presets
        let preset_list = graph_presets();
        for p in preset_list {
            if is_bluebook && !matches!(p.name, "Sistem Çözümü" | "Parabol & Kökler" | "Regresyon") {
                continue;
            }
            let b = Button::with_label(p.name);
            b.add_css_class("boru-pad-mini");
            let w = ws.clone();
            let exprs: Vec<String> = p.exprs.iter().map(|s| s.to_string()).collect();
            let pts: Vec<(f64, f64)> = p.table_points.to_vec();
            let pvp = p.viewport;
            b.connect_clicked(move |_| {
                w.apply_preset(&exprs, &pts, pvp);
            });
            presets_box.append(&b);
        }

        // Populate math keyboard
        for (lbl, tok) in [
            ("x", "x"), ("y", "y"), ("t", "t"), ("θ", "theta"), ("^", "^"), ("√", "sqrt("),
            ("π", "pi"), ("|x|", "||"), ("≤", "<="), ("≥", ">="), ("~", " ~ "),
            ("sin(", "sin("), ("cos(", "cos("), ("tan(", "tan("), ("ln(", "ln("), ("log(", "log("),
            ("mean(", "mean(x1)"), ("median(", "median(x1)"), ("stdev(", "stdev(x1)"),
            ("mad(", "mad(x1)"), ("nCr(", "nCr("), ("nPr(", "nPr("), ("x1", "x1"), ("y1", "y1"),
        ] {
            let b = Button::with_label(lbl);
            b.add_css_class("boru-pad-mini");
            let w = ws.clone();
            let t = tok.to_string();
            b.connect_clicked(move |_| w.insert_token(&t));
            kb_flow.insert(&b, -1);
        }

        // Cairo Draw Func
        {
            let w = ws.clone();
            ws.canvas.set_draw_func(move |_, cr, width, height| {
                let dark = get_active_theme() == "dark";
                let st = w.state.borrow();
                if let Some(eval) = &st.last_eval {
                    render_graph_to_cairo(
                        cr,
                        width as f64,
                        height as f64,
                        st.viewport,
                        eval,
                        &st.table,
                        GraphRenderOptions {
                            show_grid: st.show_grid,
                            show_axes: st.show_axes,
                            dark,
                            selected_poi: st.selected_poi,
                        },
                    );
                }
            });
        }

        // Pan drag
        {
            let drag = GestureDrag::new();
            let w1 = ws.clone();
            drag.connect_drag_begin(move |_, x, y| {
                let mut st = w1.state.borrow_mut();
                st.drag_origin = (x, y);
                st.drag_start_vp = st.viewport;
            });
            let w2 = ws.clone();
            drag.connect_drag_update(move |_, dx, dy| {
                let cw = w2.canvas.width() as f64;
                let ch = w2.canvas.height() as f64;
                let mut vp = w2.state.borrow().drag_start_vp;
                vp.pan(dx, dy, cw, ch);
                w2.state.borrow_mut().viewport = vp;
                w2.sync_range_entries();
                w2.recompute_and_draw(false);
            });
            ws.canvas.add_controller(drag);
        }

        // Wheel zoom
        {
            let sc = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
            let w = ws.clone();
            sc.connect_scroll(move |_, _, dy| {
                let cw = w.canvas.width() as f64;
                let ch = w.canvas.height() as f64;
                let factor = if dy < 0.0 { 0.85 } else { 1.18 };
                w.state.borrow_mut().viewport.zoom_at(factor, cw * 0.5, ch * 0.5, cw, ch);
                w.sync_range_entries();
                w.recompute_and_draw(false);
                glib::Propagation::Stop
            });
            ws.canvas.add_controller(sc);
        }

        // Click to inspect nearest POI
        {
            let click = GestureClick::new();
            let w = ws.clone();
            click.connect_released(move |_, _, cx, cy| {
                let cw = w.canvas.width() as f64;
                let ch = w.canvas.height() as f64;
                let picked = {
                    let st = w.state.borrow();
                    let Some(eval) = &st.last_eval else { return };
                    let mut best: Option<(usize, f64)> = None;
                    for (idx, poi) in eval.pois.iter().enumerate() {
                        let (sx, sy) = st.viewport.world_to_screen(poi.x, poi.y, cw, ch);
                        let dist = ((sx - cx).powi(2) + (sy - cy).powi(2)).sqrt();
                        if dist < 20.0 && best.map(|(_, d)| dist < d).unwrap_or(true) {
                            best = Some((idx, dist));
                        }
                    }
                    best.map(|(i, _)| i)
                };
                w.state.borrow_mut().selected_poi = picked;
                w.canvas.queue_draw();
            });
            ws.canvas.add_controller(click);
        }

        // Toolbar buttons
        {
            let w = ws.clone();
            ws.deg_btn.connect_clicked(move |_| {
                let d = {
                    let mut st = w.state.borrow_mut();
                    st.degrees = !st.degrees;
                    st.degrees
                };
                w.deg_btn.set_label(if d { "DEG" } else { "RAD" });
                w.recompute_and_draw(true);
            });
        }
        {
            let w = ws.clone();
            ws.grid_btn.connect_clicked(move |_| {
                let g = {
                    let mut st = w.state.borrow_mut();
                    st.show_grid = !st.show_grid;
                    st.show_grid
                };
                if g { w.grid_btn.add_css_class("boru-seg-btn-active"); } else { w.grid_btn.remove_css_class("boru-seg-btn-active"); }
                w.canvas.queue_draw();
            });
        }
        {
            let w = ws.clone();
            ws.axis_btn.connect_clicked(move |_| {
                let a = {
                    let mut st = w.state.borrow_mut();
                    st.show_axes = !st.show_axes;
                    st.show_axes
                };
                if a { w.axis_btn.add_css_class("boru-seg-btn-active"); } else { w.axis_btn.remove_css_class("boru-seg-btn-active"); }
                w.canvas.queue_draw();
            });
        }
        {
            let w = ws.clone();
            btn_home.connect_clicked(move |_| {
                w.state.borrow_mut().viewport = Viewport::default_centered();
                w.sync_range_entries();
                w.recompute_and_draw(false);
            });
        }
        {
            let w = ws.clone();
            btn_zin.connect_clicked(move |_| {
                let cw = w.canvas.width() as f64;
                let ch = w.canvas.height() as f64;
                w.state.borrow_mut().viewport.zoom_at(0.75, cw * 0.5, ch * 0.5, cw, ch);
                w.sync_range_entries();
                w.recompute_and_draw(false);
            });
        }
        {
            let w = ws.clone();
            btn_zout.connect_clicked(move |_| {
                let cw = w.canvas.width() as f64;
                let ch = w.canvas.height() as f64;
                w.state.borrow_mut().viewport.zoom_at(1.33, cw * 0.5, ch * 0.5, cw, ch);
                w.sync_range_entries();
                w.recompute_and_draw(false);
            });
        }
        {
            let w = ws.clone();
            btn_png.connect_clicked(move |_| {
                let dlg = FileDialog::builder()
                    .title("Grafiği PNG Kaydet")
                    .initial_name("boru-grafik.png")
                    .build();
                let w2 = w.clone();
                dlg.save(Some(&w.shell.window), gio::Cancellable::NONE, move |res| {
                    if let Ok(file) = res {
                        if let Some(dest) = file.path() {
                            let dark = get_active_theme() == "dark";
                            let st = w2.state.borrow();
                            if let Some(eval) = &st.last_eval {
                                match export_graph_png(
                                    &dest,
                                    1200,
                                    800,
                                    st.viewport,
                                    eval,
                                    &st.table,
                                    GraphRenderOptions {
                                        show_grid: st.show_grid,
                                        show_axes: st.show_axes,
                                        dark,
                                        selected_poi: None,
                                    },
                                ) {
                                    Ok(()) => w2.shell.show_toast("Grafik PNG olarak kaydedildi.", "ok"),
                                    Err(e) => w2.shell.show_toast(&e, "danger"),
                                }
                            }
                        }
                    }
                });
            });
        }
        {
            let rev = ws.kb_revealer.clone();
            btn_kb.connect_clicked(move |_| rev.set_reveal_child(!rev.reveals_child()));
        }
        {
            let w = ws.clone();
            btn_add_expr.connect_clicked(move |_| {
                {
                    let mut st = w.state.borrow_mut();
                    let id = st.next_id;
                    st.next_id += 1;
                    let c = st.items.len();
                    st.items.push(GraphItem::new(id, "", c));
                }
                w.rebuild_expr_list();
                w.recompute_and_draw(false);
            });
        }
        {
            let w = ws.clone();
            btn_add_slider.connect_clicked(move |_| {
                {
                    let mut st = w.state.borrow_mut();
                    let name = ["a", "b", "c", "k", "m", "p"]
                        .iter()
                        .find(|&&n| !st.items.iter().any(|i| i.raw.trim_start().starts_with(&format!("{n}=")) || i.raw.trim_start().starts_with(&format!("{n} ="))))
                        .copied()
                        .unwrap_or("a");
                    let id = st.next_id;
                    st.next_id += 1;
                    let c = st.items.len();
                    st.items.push(GraphItem::new(id, format!("{name} = 1"), c));
                }
                w.rebuild_expr_list();
                w.recompute_and_draw(false);
            });
        }
        {
            let w = ws.clone();
            btn_add_table.connect_clicked(move |_| {
                {
                    let mut st = w.state.borrow_mut();
                    st.table.visible = !st.table.visible;
                    if st.table.visible && st.table.points.is_empty() {
                        st.table.points = vec![(1.0, 2.0), (2.0, 4.1), (3.0, 5.9)];
                    }
                }
                w.table_revealer.set_reveal_child(w.state.borrow().table.visible);
                w.rebuild_table_rows();
                w.recompute_and_draw(true);
            });
        }
        {
            let w = ws.clone();
            btn_tbl_add.connect_clicked(move |_| {
                {
                    let mut st = w.state.borrow_mut();
                    let nx = st.table.points.last().map(|p| p.0 + 1.0).unwrap_or(0.0);
                    st.table.points.push((nx, nx));
                }
                w.rebuild_table_rows();
                w.recompute_and_draw(true);
            });
        }
        {
            let w = ws.clone();
            btn_tbl_clr.connect_clicked(move |_| {
                w.state.borrow_mut().table.points.clear();
                w.rebuild_table_rows();
                w.recompute_and_draw(true);
            });
        }
        {
            let w = ws.clone();
            btn_exam_reset.connect_clicked(move |_| {
                w.reset_workspace();
                w.shell.show_toast("Bluebook sınav çalışma alanı sıfırlandı.", "ok");
            });
        }

        // Range entry apply
        for e in [&ws.xmin_e, &ws.xmax_e, &ws.ymin_e, &ws.ymax_e] {
            let w = ws.clone();
            e.connect_activate(move |_| {
                if w.range_guard.get() {
                    return;
                }
                if let (Ok(x1), Ok(x2), Ok(y1), Ok(y2)) = (
                    w.xmin_e.text().trim().parse::<f64>(),
                    w.xmax_e.text().trim().parse::<f64>(),
                    w.ymin_e.text().trim().parse::<f64>(),
                    w.ymax_e.text().trim().parse::<f64>(),
                ) {
                    if x2 > x1 && y2 > y1 {
                        w.state.borrow_mut().viewport = Viewport {
                            x_min: x1,
                            x_max: x2,
                            y_min: y1,
                            y_max: y2,
                        };
                        w.recompute_and_draw(false);
                    }
                }
            });
        }

        // Slider animation timer (45ms)
        {
            let w = ws.clone();
            glib::timeout_add_local(Duration::from_millis(45), move || {
                let mut changed = false;
                {
                    let mut st = w.state.borrow_mut();
                    for item in &mut st.items {
                        if !item.slider_playing {
                            continue;
                        }
                        if let Some((lhs, rhs)) = item.raw.split_once('=') {
                            if let Ok(cur) = rhs.trim().parse::<f64>() {
                                let step = (item.slider_max - item.slider_min).max(0.1) * 0.015;
                                let mut next = cur + step * item.slider_dir;
                                if next >= item.slider_max {
                                    next = item.slider_max;
                                    item.slider_dir = -1.0;
                                } else if next <= item.slider_min {
                                    next = item.slider_min;
                                    item.slider_dir = 1.0;
                                }
                                item.raw = format!("{} = {next:.2}", lhs.trim());
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    w.recompute_and_draw(false);
                    w.rebuild_expr_list();
                }
                glib::ControlFlow::Continue
            });
        }

        ws.recompute_and_draw(true);
        ws.rebuild_expr_list();
        ws
    }

    fn apply_preset(&self, exprs: &[String], pts: &[(f64, f64)], vp: Viewport) {
        {
            let mut st = self.state.borrow_mut();
            st.items.clear();
            for (i, ex) in exprs.iter().enumerate() {
                let id = st.next_id;
                st.next_id += 1;
                st.items.push(GraphItem::new(id, ex.clone(), i));
            }
            st.table.points = pts.to_vec();
            st.table.visible = !pts.is_empty();
            st.viewport = vp;
            st.selected_poi = None;
        }
        self.table_revealer.set_reveal_child(!pts.is_empty());
        self.sync_range_entries();
        self.rebuild_table_rows();
        self.recompute_and_draw(true);
        self.rebuild_expr_list();
    }

    fn reset_workspace(&self) {
        {
            let mut st = self.state.borrow_mut();
            let id = st.next_id;
            st.next_id += 1;
            st.items = vec![GraphItem::new(id, "", 0)];
            st.table = TableData::default();
            st.viewport = Viewport::default_centered();
            st.selected_poi = None;
        }
        self.table_revealer.set_reveal_child(false);
        self.sync_range_entries();
        self.rebuild_table_rows();
        self.recompute_and_draw(true);
        self.rebuild_expr_list();
    }

    fn insert_token(&self, tok: &str) {
        let target = self.state.borrow().focused_entry.clone();
        if let Some(entry) = target {
            let mut pos = entry.position();
            entry.insert_text(tok, &mut pos);
            entry.set_position(pos);
            entry.grab_focus();
        } else {
            let mut st = self.state.borrow_mut();
            let id = st.next_id;
            st.next_id += 1;
            let c = st.items.len();
            st.items.push(GraphItem::new(id, tok, c));
            drop(st);
            self.rebuild_expr_list();
            self.recompute_and_draw(false);
        }
    }

    fn sync_range_entries(&self) {
        let vp = self.state.borrow().viewport;
        self.range_guard.set(true);
        self.xmin_e.set_text(&format!("{:.2}", vp.x_min));
        self.xmax_e.set_text(&format!("{:.2}", vp.x_max));
        self.ymin_e.set_text(&format!("{:.2}", vp.y_min));
        self.ymax_e.set_text(&format!("{:.2}", vp.y_max));
        self.range_guard.set(false);
    }

    fn recompute_and_draw(&self, _rebuild_list: bool) {
        let eval = {
            let st = self.state.borrow();
            evaluate_workspace(&st.items, &st.table, st.degrees, st.viewport)
        };
        self.state.borrow_mut().last_eval = Some(eval);
        self.canvas.queue_draw();
    }

    fn rebuild_table_rows(&self) {
        while let Some(c) = self.table_rows_box.first_child() {
            self.table_rows_box.remove(&c);
        }
        let pts = self.state.borrow().table.points.clone();
        for (idx, (x, y)) in pts.into_iter().enumerate() {
            let row = GtkBox::new(Orientation::Horizontal, 4);
            let xe = Entry::new();
            xe.add_css_class("boru-mono");
            xe.set_hexpand(true);
            xe.set_text(&format_number(x));
            let ye = Entry::new();
            ye.add_css_class("boru-mono");
            ye.set_hexpand(true);
            ye.set_text(&format_number(y));
            let del = Button::with_label("×");
            del.add_css_class("boru-pad-mini");

            let w1 = self.clone();
            xe.connect_changed(move |e| {
                if let Ok(v) = e.text().trim().parse::<f64>() {
                    if let Some(p) = w1.state.borrow_mut().table.points.get_mut(idx) {
                        p.0 = v;
                    }
                    w1.recompute_and_draw(false);
                }
            });
            let w2 = self.clone();
            ye.connect_changed(move |e| {
                if let Ok(v) = e.text().trim().parse::<f64>() {
                    if let Some(p) = w2.state.borrow_mut().table.points.get_mut(idx) {
                        p.1 = v;
                    }
                    w2.recompute_and_draw(false);
                }
            });
            let w3 = self.clone();
            del.connect_clicked(move |_| {
                let mut st = w3.state.borrow_mut();
                if idx < st.table.points.len() {
                    st.table.points.remove(idx);
                }
                drop(st);
                w3.rebuild_table_rows();
                w3.recompute_and_draw(false);
            });
            row.append(&xe);
            row.append(&ye);
            row.append(&del);
            self.table_rows_box.append(&row);
        }
    }

    fn rebuild_expr_list(&self) {
        while let Some(c) = self.expr_list_box.first_child() {
            self.expr_list_box.remove(&c);
        }
        let snapshot = {
            let st = self.state.borrow();
            let eval_rows = st.last_eval.as_ref().map(|e| e.rows.clone()).unwrap_or_default();
            (st.items.clone(), eval_rows, st.default_fraction)
        };
        for (idx, item) in snapshot.0.iter().enumerate() {
            let stmt = snapshot.1.get(idx).map(|r| &r.stmt);
            let card = GtkBox::new(Orientation::Vertical, 6);
            card.add_css_class("boru-graph-row");

            let top = GtkBox::new(Orientation::Horizontal, 6);
            let dot = Button::new();
            dot.add_css_class("boru-graph-color-dot");
            dot.set_valign(Align::Center);
            let dot_css = CssProvider::new();
            let hex = graph_color_hex(item.color_idx);
            let opacity = if item.visible { "1.0" } else { "0.28" };
            dot_css.load_from_string(&format!(
                "button.boru-graph-color-dot {{ background-color: {hex}; opacity: {opacity}; }}"
            ));
            #[allow(deprecated)]
            dot.style_context().add_provider(&dot_css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 2);
            let w_vis = self.clone();
            let item_id = item.id;
            dot.connect_clicked(move |_| {
                if let Some(it) = w_vis.state.borrow_mut().items.iter_mut().find(|i| i.id == item_id) {
                    it.visible = !it.visible;
                }
                w_vis.recompute_and_draw(false);
                w_vis.rebuild_expr_list();
            });

            let entry = Entry::new();
            entry.add_css_class("boru-mono");
            entry.set_hexpand(true);
            entry.set_placeholder_text(Some("y = ..., x²+y²=9, r=sin(3θ), y1~mx1+b"));
            entry.set_text(&item.raw);
            let w_foc = self.clone();
            let e_ref = entry.clone();
            let foc_ctrl = gtk4::EventControllerFocus::new();
            foc_ctrl.connect_enter(move |_| {
                w_foc.state.borrow_mut().focused_entry = Some(e_ref.clone());
            });
            entry.add_controller(foc_ctrl);

            let res_lbl = Label::new(Some(""));
            res_lbl.add_css_class("boru-mono");
            res_lbl.add_css_class("boru-caption");
            res_lbl.set_ellipsize(EllipsizeMode::End);

            let btn_del = Button::with_label("×");
            btn_del.add_css_class("boru-pad-mini");
            let w_del = self.clone();
            btn_del.connect_clicked(move |_| {
                {
                    let mut st = w_del.state.borrow_mut();
                    st.items.retain(|i| i.id != item_id);
                    if st.items.is_empty() {
                        let nid = st.next_id;
                        st.next_id += 1;
                        st.items.push(GraphItem::new(nid, "", 0));
                    }
                }
                w_del.recompute_and_draw(false);
                w_del.rebuild_expr_list();
            });

            top.append(&dot);
            top.append(&entry);
            top.append(&btn_del);
            card.append(&top);

            let out_row = GtkBox::new(Orientation::Horizontal, 6);
            let show_frac = item.as_fraction || snapshot.2;
            let mut has_output = false;
            match stmt {
                Some(ParsedStmt::Scalar { value }) => {
                    res_lbl.set_label(&format!("= {}", format_as_fraction_or_decimal(*value, show_frac)));
                    has_output = true;
                    let fb = Button::with_label(if show_frac { "0.5" } else { "a/b" });
                    fb.add_css_class("boru-pad-mini");
                    let wf = self.clone();
                    fb.connect_clicked(move |_| {
                        if let Some(it) = wf.state.borrow_mut().items.iter_mut().find(|i| i.id == item_id) {
                            it.as_fraction = !it.as_fraction;
                        }
                        wf.rebuild_expr_list();
                    });
                    out_row.append(&res_lbl);
                    out_row.append(&fb);
                }
                Some(ParsedStmt::Solve1Var { roots }) => {
                    if roots.is_empty() {
                        res_lbl.set_label("Reel kök yok");
                    } else {
                        let txt = roots
                            .iter()
                            .take(6)
                            .map(|r| format_as_fraction_or_decimal(*r, show_frac))
                            .collect::<Vec<_>>()
                            .join(", ");
                        res_lbl.set_label(&format!("x = {txt}"));
                    }
                    has_output = true;
                    out_row.append(&res_lbl);
                }
                Some(ParsedStmt::Regression { kind, params, r2, .. }) => {
                    let kname = match kind {
                        RegressionKind::Linear => "Doğrusal",
                        RegressionKind::Quadratic => "Kuadratik",
                        RegressionKind::Cubic => "Kübik",
                        RegressionKind::Exponential => "Üstel",
                    };
                    let ps = params
                        .iter()
                        .map(|(k, v)| format!("{k}={:.4}", v))
                        .collect::<Vec<_>>()
                        .join("  ");
                    res_lbl.set_label(&format!("{kname} • R²={r2:.4} • {ps}"));
                    has_output = true;
                    out_row.append(&res_lbl);
                }
                Some(ParsedStmt::Error(msg)) => {
                    res_lbl.set_label(msg);
                    res_lbl.add_css_class("boru-danger-text");
                    has_output = true;
                    out_row.append(&res_lbl);
                }
                _ => {}
            }
            if has_output {
                card.append(&out_row);
            }

            // Automatic 12px knobless parameter slider for `VarAssign` rows
            if let Some(ParsedStmt::VarAssign { name, value: Some(v) }) = stmt {
                let s_row = GtkBox::new(Orientation::Horizontal, 6);
                let play_b = Button::with_label(if item.slider_playing { "⏸" } else { "▶" });
                play_b.add_css_class("boru-pad-mini");
                let w_pl = self.clone();
                play_b.connect_clicked(move |_| {
                    if let Some(it) = w_pl.state.borrow_mut().items.iter_mut().find(|i| i.id == item_id) {
                        it.slider_playing = !it.slider_playing;
                    }
                    w_pl.rebuild_expr_list();
                });
                let min_v = item.slider_min.min(*v - 1.0);
                let max_v = item.slider_max.max(*v + 1.0);
                let adj = Adjustment::new(*v, min_v, max_v, 0.05, 0.5, 0.0);
                let sc = Scale::new(Orientation::Horizontal, Some(&adj));
                sc.set_draw_value(false);
                sc.set_hexpand(true);
                sc.set_size_request(-1, 12);
                let val_lbl = Label::new(Some(&format!("{v:.2}")));
                val_lbl.add_css_class("boru-mono");
                val_lbl.set_width_chars(6);

                let w_sc = self.clone();
                let n_c = name.clone();
                let v_lbl_c = val_lbl.clone();
                sc.connect_value_changed(move |s| {
                    let nv = s.value();
                    v_lbl_c.set_label(&format!("{nv:.2}"));
                    if let Some(it) = w_sc.state.borrow_mut().items.iter_mut().find(|i| i.id == item_id) {
                        it.raw = format!("{n_c} = {nv:.2}");
                    }
                    w_sc.recompute_and_draw(false);
                });
                s_row.append(&play_b);
                s_row.append(&sc);
                s_row.append(&val_lbl);
                card.append(&s_row);
            }

            let w_chg = self.clone();
            let res_lbl_c = res_lbl.clone();
            entry.connect_changed(move |e| {
                let txt = e.text().to_string();
                if let Some(it) = w_chg.state.borrow_mut().items.iter_mut().find(|i| i.id == item_id) {
                    it.raw = txt;
                }
                w_chg.recompute_and_draw(false);
                let st = w_chg.state.borrow();
                if let Some(ev) = &st.last_eval {
                    if let Some(row) = ev.rows.iter().find(|r| r.id == item_id) {
                        if let ParsedStmt::Scalar { value } = &row.stmt {
                            res_lbl_c.set_label(&format!(
                                "= {}",
                                format_as_fraction_or_decimal(*value, st.default_fraction)
                            ));
                        }
                    }
                }
            });
            let w_act = self.clone();
            entry.connect_activate(move |_| {
                w_act.recompute_and_draw(false);
                w_act.rebuild_expr_list();
            });

            self.expr_list_box.append(&card);
        }
    }
}

// ---- Main 7-tab BörüHesap Window ----

pub fn build_and_present(app: &Application) {
    let prefs = load_prefs();
    let shell = BoruWindowShell::new(app, "Hesap", "Normal • Bilimsel • Desmos • Bluebook", 1260, 820, true);

    let active_tab = Rc::new(RefCell::new(prefs.last_tab.clone()));
    let degrees = Rc::new(Cell::new(prefs.degrees));
    let memory = Rc::new(Cell::new(0.0_f64));
    let last_ans = Rc::new(Cell::new(0.0_f64));
    let as_fraction_norm = Rc::new(Cell::new(false));
    let as_fraction_sci = Rc::new(Cell::new(false));
    let sci_ctx = Rc::new(RefCell::new(EvalContext::new(prefs.degrees)));
    let history = Rc::new(RefCell::new(load_history(None)));
    let curr_state = Rc::new(RefCell::new(load_currency_cache()));
    let (rate_tx, rate_rx) = mpsc::channel::<RateMsg>();

    let root = GtkBox::new(Orientation::Horizontal, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);

    // ---- Left translucent sidebar (7 connected tabs) ----
    let sidebar = GtkBox::new(Orientation::Vertical, 6);
    sidebar.add_css_class("boru-sidebar");
    sidebar.set_size_request(224, -1);

    let brand = Label::new(Some("BörüHesap"));
    brand.add_css_class("boru-heading");
    brand.set_xalign(0.0);
    brand.set_margin_start(12);
    brand.set_margin_top(4);
    brand.set_margin_bottom(6);
    sidebar.append(&brand);

    let tab_defs = [
        ("normal", "Normal"),
        ("scientific", "Bilimsel"),
        ("desmos", "Desmos Grafik"),
        ("bluebook", "Bluebook"),
        ("units", "Birimler"),
        ("currency", "Kur Çevirici"),
        ("history", "Geçmiş"),
    ];
    let mut nav_btns: Vec<(&'static str, Button)> = Vec::new();
    let hist_cnt = Label::new(Some(&history.borrow().len().to_string()));
    hist_cnt.add_css_class("boru-badge");

    for (key, title) in tab_defs {
        let b = Button::new();
        b.add_css_class("boru-nav-item");
        let row = GtkBox::new(Orientation::Horizontal, 8);
        let l = Label::new(Some(title));
        l.set_xalign(0.0);
        l.set_hexpand(true);
        row.append(&l);
        if key == "history" {
            row.append(&hist_cnt);
        }
        b.set_child(Some(&row));
        sidebar.append(&b);
        nav_btns.push((key, b));
    }

    let sb_spacer = GtkBox::new(Orientation::Vertical, 0);
    sb_spacer.set_vexpand(true);
    sidebar.append(&sb_spacer);

    let mem_badge = Label::new(Some("M = 0"));
    mem_badge.add_css_class("boru-badge");
    mem_badge.set_halign(Align::Start);
    mem_badge.set_margin_start(10);
    mem_badge.set_margin_bottom(6);
    sidebar.append(&mem_badge);
    root.append(&sidebar);

    // ---- Floating 20px Sheet ----
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);

    let stack = Stack::new();
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(140);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    // Helper: push history & refresh badge
    let hist_list_box = ListBox::new();
    hist_list_box.set_selection_mode(SelectionMode::None);
    let hist_search = Entry::new();
    let hist_pinned_only = Rc::new(Cell::new(false));
    let normal_entry = Entry::new();
    let sci_entry = Entry::new();

    let render_history_fn: Rc<dyn Fn()> = {
        let h_ref = history.clone();
        let lb = hist_list_box.clone();
        let se = hist_search.clone();
        let po = hist_pinned_only.clone();
        let cnt = hist_cnt.clone();
        let sh = shell.clone();
        let ne = normal_entry.clone();
        let sce = sci_entry.clone();
        let st_c = stack.clone();
        Rc::new(move || {
            let list = h_ref.borrow().clone();
            cnt.set_label(&list.len().to_string());
            let q = se.text().trim().to_lowercase();
            let only_pin = po.get();
            while let Some(c) = lb.first_child() {
                lb.remove(&c);
            }
            let filtered: Vec<(usize, HistoryEntry)> = list
                .into_iter()
                .enumerate()
                .filter(|(_, e)| !only_pin || e.pinned)
                .filter(|(_, e)| q.is_empty() || e.expr.to_lowercase().contains(&q) || e.result.to_lowercase().contains(&q))
                .collect();
            if filtered.is_empty() {
                let empty = Label::new(Some("Henüz eşleşen hesaplama geçmişi yok."));
                empty.add_css_class("boru-caption");
                empty.set_margin_top(20);
                let row = ListBoxRow::new();
                row.set_selectable(false);
                row.set_child(Some(&empty));
                lb.append(&row);
                return;
            }
            for (idx, it) in filtered {
                let row = ListBoxRow::new();
                let bx = GtkBox::new(Orientation::Horizontal, 8);
                let left = GtkBox::new(Orientation::Vertical, 2);
                left.set_hexpand(true);
                let ex = Label::new(Some(&it.expr));
                ex.add_css_class("boru-mono");
                ex.add_css_class("boru-caption");
                ex.set_xalign(0.0);
                let rs = Label::new(Some(&format!("= {}", it.result)));
                rs.add_css_class("boru-mono");
                rs.add_css_class("boru-heading");
                rs.set_xalign(0.0);
                left.append(&ex);
                left.append(&rs);

                let mb = Label::new(Some(&it.mode));
                mb.add_css_class("boru-badge");
                let pin_b = Button::with_label(if it.pinned { "★" } else { "☆" });
                pin_b.add_css_class("boru-pad-mini");
                let load_b = Button::with_label("Yükle");
                load_b.add_css_class("boru-pad-mini");
                let copy_b = Button::with_label("Kopyala");
                copy_b.add_css_class("boru-pad-mini");
                let del_b = Button::with_label("×");
                del_b.add_css_class("boru-pad-mini");

                {
                    let hr = h_ref.clone();
                    let lbc = lb.clone();
                    let c_lbl = cnt.clone();
                    pin_b.connect_clicked(move |_| {
                        if let Some(e) = hr.borrow_mut().get_mut(idx) {
                            e.pinned = !e.pinned;
                        }
                        let _ = save_history(&hr.borrow(), None);
                        c_lbl.set_label(&hr.borrow().len().to_string());
                        let _ = &lbc;
                    });
                }
                {
                    let ex_s = it.expr.clone();
                    let mode_s = it.mode.clone();
                    let ne_c = ne.clone();
                    let sce_c = sce.clone();
                    let st_cc = st_c.clone();
                    load_b.connect_clicked(move |_| {
                        if mode_s == "Bilimsel" {
                            sce_c.set_text(&ex_s);
                            st_cc.set_visible_child_name("scientific");
                        } else {
                            ne_c.set_text(&ex_s);
                            st_cc.set_visible_child_name("normal");
                        }
                    });
                }
                {
                    let r_s = it.result.clone();
                    let sh_c = sh.clone();
                    copy_b.connect_clicked(move |_| {
                        if copy_text_to_clipboard(&r_s) {
                            sh_c.show_toast("Sonuç panoya kopyalandı.", "ok");
                        } else {
                            sh_c.show_toast("wl-copy bulunamadı.", "warn");
                        }
                    });
                }
                {
                    let hr = h_ref.clone();
                    let c_lbl = cnt.clone();
                    del_b.connect_clicked(move |_| {
                        if idx < hr.borrow().len() {
                            hr.borrow_mut().remove(idx);
                            let _ = save_history(&hr.borrow(), None);
                            c_lbl.set_label(&hr.borrow().len().to_string());
                        }
                    });
                }

                bx.append(&left);
                bx.append(&mb);
                bx.append(&pin_b);
                bx.append(&load_b);
                bx.append(&copy_b);
                bx.append(&del_b);
                row.set_child(Some(&bx));
                lb.append(&row);
            }
        })
    };

    let push_hist = {
        let h_ref = history.clone();
        let rf = render_history_fn.clone();
        Rc::new(move |expr: &str, result: &str, mode: &str| {
            let mut list = h_ref.borrow_mut();
            list.insert(0, HistoryEntry::new(expr, result, mode));
            list.truncate(200);
            let _ = save_history(&list, None);
            drop(list);
            rf();
        })
    };

    // ==== PAGE 1: NORMAL CALCULATOR ====
    let norm_page = GtkBox::new(Orientation::Vertical, 12);
    norm_page.set_margin_start(22);
    norm_page.set_margin_end(22);
    norm_page.set_margin_top(18);
    norm_page.set_margin_bottom(18);

    let norm_disp = GtkBox::new(Orientation::Vertical, 6);
    norm_disp.add_css_class("boru-calc-display");
    normal_entry.add_css_class("boru-mono");
    normal_entry.set_placeholder_text(Some("0  (örn. 100 + 10%, (15+5)/4)"));
    let norm_preview = Label::new(Some(""));
    norm_preview.add_css_class("boru-calc-preview");
    norm_preview.set_xalign(1.0);
    let norm_res_row = GtkBox::new(Orientation::Horizontal, 8);
    let norm_res_lbl = Label::new(Some("0"));
    norm_res_lbl.add_css_class("boru-calc-result");
    norm_res_lbl.set_xalign(1.0);
    norm_res_lbl.set_hexpand(true);
    norm_res_lbl.set_selectable(true);
    let btn_norm_frac = Button::with_label("a/b");
    btn_norm_frac.add_css_class("boru-seg-btn");
    let btn_norm_copy = Button::with_label("Kopyala");
    norm_res_row.append(&norm_res_lbl);
    norm_res_row.append(&btn_norm_frac);
    norm_res_row.append(&btn_norm_copy);
    norm_disp.append(&normal_entry);
    norm_disp.append(&norm_preview);
    norm_disp.append(&norm_res_row);
    norm_page.append(&norm_disp);

    let norm_mem_row = GtkBox::new(Orientation::Horizontal, 6);
    for m_tok in ["MC", "MR", "M+", "M-"] {
        let b = Button::with_label(m_tok);
        b.add_css_class("boru-pad-mini");
        let mem_c = memory.clone();
        let ans_c = last_ans.clone();
        let mb_c = mem_badge.clone();
        let ne_c = normal_entry.clone();
        let t = m_tok;
        b.connect_clicked(move |_| {
            match t {
                "MC" => mem_c.set(0.0),
                "MR" => {
                    let cur = ne_c.text().to_string();
                    ne_c.set_text(&format!("{cur}{}", format_number(mem_c.get())));
                }
                "M+" => mem_c.set(mem_c.get() + ans_c.get()),
                "M-" => mem_c.set(mem_c.get() - ans_c.get()),
                _ => {}
            }
            mb_c.set_label(&format!("M = {}", format_number(mem_c.get())));
        });
        norm_mem_row.append(&b);
    }
    norm_page.append(&norm_mem_row);

    let eval_normal_fn = {
        let ne = normal_entry.clone();
        let nl = norm_res_lbl.clone();
        let np = norm_preview.clone();
        let af = as_fraction_norm.clone();
        let ans_c = last_ans.clone();
        let ph = push_hist.clone();
        let deg_c = degrees.clone();
        let sh = shell.clone();
        Rc::new(move |commit: bool| {
            let txt = ne.text().trim().to_string();
            if txt.is_empty() {
                nl.set_label("0");
                np.set_label("");
                return;
            }
            let mut ctx = EvalContext::new(deg_c.get());
            ctx.vars.insert("ans".into(), ans_c.get());
            match eval_str(&txt, &ctx) {
                Ok(val) => {
                    let formatted = format_as_fraction_or_decimal(val, af.get());
                    if commit {
                        ans_c.set(val);
                        nl.set_label(&formatted);
                        np.set_label(&txt);
                        ph(&txt, &formatted, "Normal");
                    } else {
                        np.set_label(&format!("= {formatted}"));
                    }
                }
                Err(err) => {
                    if commit {
                        sh.show_toast(&err, "danger");
                    } else {
                        np.set_label("");
                    }
                }
            }
        })
    };
    { let f = eval_normal_fn.clone(); normal_entry.connect_changed(move |_| f(false)); }
    { let f = eval_normal_fn.clone(); normal_entry.connect_activate(move |_| f(true)); }
    {
        let af = as_fraction_norm.clone();
        let f = eval_normal_fn.clone();
        btn_norm_frac.connect_clicked(move |b| {
            let n = !af.get();
            af.set(n);
            if n { b.add_css_class("boru-seg-btn-active"); } else { b.remove_css_class("boru-seg-btn-active"); }
            f(false);
        });
    }
    {
        let nl = norm_res_lbl.clone();
        let sh = shell.clone();
        btn_norm_copy.connect_clicked(move |_| {
            if copy_text_to_clipboard(&nl.text()) {
                sh.show_toast("Panoya kopyalandı.", "ok");
            }
        });
    }

    let norm_grid = Grid::new();
    norm_grid.set_row_spacing(8);
    norm_grid.set_column_spacing(8);
    norm_grid.set_vexpand(true);
    let norm_keys = [
        ["C", "⌫", "(", ")", "÷"],
        ["7", "8", "9", "%", "×"],
        ["4", "5", "6", "x²", "−"],
        ["1", "2", "3", "√", "+"],
        ["0", "00", ".", "ans", "="],
    ];
    for (r, row) in norm_keys.iter().enumerate() {
        for (c, &tok) in row.iter().enumerate() {
            let b = Button::with_label(tok);
            b.add_css_class("boru-calc-key");
            if tok == "=" {
                b.add_css_class("boru-calc-key-eq");
            } else if matches!(tok, "C" | "⌫" | "÷" | "×" | "−" | "+") {
                b.add_css_class("boru-calc-key-op");
            } else if matches!(tok, "%" | "x²" | "√" | "ans" | "(" | ")") {
                b.add_css_class("boru-calc-key-fn");
            }
            b.set_hexpand(true);
            b.set_vexpand(true);
            let ne = normal_entry.clone();
            let ev = eval_normal_fn.clone();
            b.connect_clicked(move |_| {
                match tok {
                    "C" => { ne.set_text(""); }
                    "⌫" => {
                        let mut s = ne.text().to_string();
                        s.pop();
                        ne.set_text(&s);
                    }
                    "=" => ev(true),
                    "x²" => ne.set_text(&format!("({})^2", ne.text())),
                    "√" => ne.set_text(&format!("sqrt({})", ne.text())),
                    other => ne.set_text(&format!("{}{other}", ne.text())),
                }
            });
            norm_grid.attach(&b, c as i32, r as i32, 1, 1);
        }
    }
    norm_page.append(&norm_grid);
    stack.add_named(&norm_page, Some("normal"));

    // ==== PAGE 2: SCIENTIFIC CALCULATOR (variables + user functions + full keypad) ====
    let sci_page = GtkBox::new(Orientation::Vertical, 10);
    sci_page.set_margin_start(22);
    sci_page.set_margin_end(22);
    sci_page.set_margin_top(16);
    sci_page.set_margin_bottom(16);

    let sci_top = GtkBox::new(Orientation::Horizontal, 8);
    let sci_deg_btn = Button::with_label(if prefs.degrees { "DEG" } else { "RAD" });
    sci_deg_btn.add_css_class("boru-seg-btn");
    sci_deg_btn.add_css_class("boru-seg-btn-active");
    let sci_vars_lbl = Label::new(Some("a=5 veya f(x)=2x+1 tanımlayabilirsiniz"));
    sci_vars_lbl.add_css_class("boru-caption");
    sci_vars_lbl.set_hexpand(true);
    sci_vars_lbl.set_xalign(1.0);
    sci_top.append(&sci_deg_btn);
    sci_top.append(&sci_vars_lbl);
    sci_page.append(&sci_top);

    let sci_disp = GtkBox::new(Orientation::Vertical, 6);
    sci_disp.add_css_class("boru-calc-display");
    sci_entry.add_css_class("boru-mono");
    sci_entry.set_placeholder_text(Some("sin(30) + log(100), a=5, f(x)=2x+1, nCr(10,3)"));
    let sci_preview = Label::new(Some(""));
    sci_preview.add_css_class("boru-calc-preview");
    sci_preview.set_xalign(1.0);
    let sci_res_row = GtkBox::new(Orientation::Horizontal, 8);
    let sci_res_lbl = Label::new(Some("0"));
    sci_res_lbl.add_css_class("boru-calc-result");
    sci_res_lbl.set_xalign(1.0);
    sci_res_lbl.set_hexpand(true);
    sci_res_lbl.set_selectable(true);
    let btn_sci_frac = Button::with_label("a/b");
    btn_sci_frac.add_css_class("boru-seg-btn");
    let btn_sci_copy = Button::with_label("Kopyala");
    sci_res_row.append(&sci_res_lbl);
    sci_res_row.append(&btn_sci_frac);
    sci_res_row.append(&btn_sci_copy);
    sci_disp.append(&sci_entry);
    sci_disp.append(&sci_preview);
    sci_disp.append(&sci_res_row);
    sci_page.append(&sci_disp);

    let eval_sci_fn = {
        let sce = sci_entry.clone();
        let sl = sci_res_lbl.clone();
        let sp = sci_preview.clone();
        let sv = sci_vars_lbl.clone();
        let af = as_fraction_sci.clone();
        let ctx_ref = sci_ctx.clone();
        let ans_c = last_ans.clone();
        let ph = push_hist.clone();
        let sh = shell.clone();
        Rc::new(move |commit: bool| {
            let txt = sce.text().trim().to_string();
            if txt.is_empty() {
                sl.set_label("0");
                sp.set_label("");
                return;
            }
            let norm = normalize_expr(&txt);
            // Variable or function definition (`a = 5` / `f(x) = 2x + 1`)
            if let Some((lhs, rhs)) = norm.split_once('=') {
                if commit {
                    let l = lhs.trim();
                    let r = rhs.trim();
                    if let Some(open) = l.find('(') {
                        if l.ends_with(')') {
                            let fname = l[..open].trim().to_string();
                            let params: Vec<String> = l[open + 1..l.len() - 1]
                                .split(',')
                                .map(|p| p.trim().to_string())
                                .filter(|p| !p.is_empty())
                                .collect();
                            let mut tmp = ctx_ref.borrow().clone();
                            for p in &params {
                                tmp.vars.entry(p.clone()).or_insert(0.0);
                            }
                            match parse_expr(r, &tmp) {
                                Ok(body) => {
                                    ctx_ref.borrow_mut().funcs.insert(fname.clone(), UserFunc { params, body });
                                    sp.set_label(&format!("{fname} tanımlandı"));
                                    sv.set_label(&format!("Tanımlı: {l}"));
                                    ph(&txt, "tanımlandı", "Bilimsel");
                                }
                                Err(e) => sh.show_toast(&e, "danger"),
                            }
                            return;
                        }
                    } else if !l.is_empty() {
                        let res = {
                            let c = ctx_ref.borrow();
                            eval_str(r, &c)
                        };
                        match res {
                            Ok(v) => {
                                ctx_ref.borrow_mut().vars.insert(l.to_string(), v);
                                ans_c.set(v);
                                let fmt = format_as_fraction_or_decimal(v, af.get());
                                sl.set_label(&fmt);
                                sv.set_label(&format!("{l} = {fmt}"));
                                ph(&txt, &fmt, "Bilimsel");
                            }
                            Err(e) => sh.show_toast(&e, "danger"),
                        }
                        return;
                    }
                }
                return;
            }
            ctx_ref.borrow_mut().vars.insert("ans".into(), ans_c.get());
            let res = {
                let c = ctx_ref.borrow();
                eval_str(&txt, &c)
            };
            match res {
                Ok(v) => {
                    let fmt = format_as_fraction_or_decimal(v, af.get());
                    if commit {
                        ans_c.set(v);
                        sl.set_label(&fmt);
                        sp.set_label(&txt);
                        ph(&txt, &fmt, "Bilimsel");
                    } else {
                        sp.set_label(&format!("= {fmt}"));
                    }
                }
                Err(e) => {
                    if commit {
                        sh.show_toast(&e, "danger");
                    } else {
                        sp.set_label("");
                    }
                }
            }
        })
    };
    { let f = eval_sci_fn.clone(); sci_entry.connect_changed(move |_| f(false)); }
    { let f = eval_sci_fn.clone(); sci_entry.connect_activate(move |_| f(true)); }
    {
        let deg_c = degrees.clone();
        let ctx_r = sci_ctx.clone();
        let f = eval_sci_fn.clone();
        sci_deg_btn.connect_clicked(move |b| {
            let n = !deg_c.get();
            deg_c.set(n);
            ctx_r.borrow_mut().degrees = n;
            b.set_label(if n { "DEG" } else { "RAD" });
            f(false);
        });
    }
    {
        let af = as_fraction_sci.clone();
        let f = eval_sci_fn.clone();
        btn_sci_frac.connect_clicked(move |b| {
            let n = !af.get();
            af.set(n);
            if n { b.add_css_class("boru-seg-btn-active"); } else { b.remove_css_class("boru-seg-btn-active"); }
            f(false);
        });
    }
    {
        let sl = sci_res_lbl.clone();
        let sh = shell.clone();
        btn_sci_copy.connect_clicked(move |_| {
            if copy_text_to_clipboard(&sl.text()) {
                sh.show_toast("Panoya kopyalandı.", "ok");
            }
        });
    }

    let sci_grid = Grid::new();
    sci_grid.set_row_spacing(6);
    sci_grid.set_column_spacing(6);
    sci_grid.set_vexpand(true);
    let sci_keys = [
        ["sin(", "cos(", "tan(", "asin(", "acos(", "atan("],
        ["sinh(", "cosh(", "tanh(", "ln(", "log(", "log2("],
        ["√", "∛", "^2", "^3", "^", "1/("],
        ["fact(", "mod(", "|x|", "nCr(", "nPr(", "÷"],
        ["7", "8", "9", "(", ")", "×"],
        ["4", "5", "6", "π", "e", "−"],
        ["1", "2", "3", "τ", "C", "+"],
        ["0", ".", "ans", "⌫", "=", "="],
    ];
    for (r, row) in sci_keys.iter().enumerate() {
        let mut c = 0usize;
        while c < row.len() {
            let tok = row[c];
            let span = if tok == "=" && c + 1 < row.len() && row[c + 1] == "=" { 2 } else { 1 };
            let b = Button::with_label(tok);
            b.add_css_class("boru-calc-key");
            if tok == "=" {
                b.add_css_class("boru-calc-key-eq");
            } else if matches!(tok, "C" | "⌫" | "÷" | "×" | "−" | "+") {
                b.add_css_class("boru-calc-key-op");
            } else if tok.len() > 1 || matches!(tok, "√" | "∛" | "^" | "π" | "e" | "τ") {
                b.add_css_class("boru-calc-key-fn");
            }
            b.set_hexpand(true);
            b.set_vexpand(true);
            let sce = sci_entry.clone();
            let ev = eval_sci_fn.clone();
            b.connect_clicked(move |_| match tok {
                "C" => sce.set_text(""),
                "⌫" => {
                    let mut s = sce.text().to_string();
                    s.pop();
                    sce.set_text(&s);
                }
                "=" => ev(true),
                "|x|" => sce.set_text(&format!("abs({})", sce.text())),
                "√" => sce.set_text(&format!("{}sqrt(", sce.text())),
                "∛" => sce.set_text(&format!("{}cbrt(", sce.text())),
                other => sce.set_text(&format!("{}{other}", sce.text())),
            });
            sci_grid.attach(&b, c as i32, r as i32, span as i32, 1);
            c += span;
        }
    }
    sci_page.append(&sci_grid);
    stack.add_named(&sci_page, Some("scientific"));

    // ==== PAGE 3: DESMOS GRAPHING CALCULATOR ====
    let desmos_ws = GraphWs::new(
        shell.clone(),
        false,
        &["f(x) = x^2 - 4", "y = x - 1"],
        prefs.degrees,
    );
    stack.add_named(&desmos_ws.root, Some("desmos"));

    // ==== PAGE 4: SAT BLUEBOOK CALCULATOR ====
    let bluebook_ws = GraphWs::new(
        shell.clone(),
        true,
        &["2x + 3y = 12", "x - y = 1"],
        prefs.degrees,
    );
    stack.add_named(&bluebook_ws.root, Some("bluebook"));

    // ==== PAGE 5: UNIT CONVERTER (12 categories) ====
    let units_page = GtkBox::new(Orientation::Vertical, 14);
    units_page.set_margin_start(22);
    units_page.set_margin_end(22);
    units_page.set_margin_top(18);
    units_page.set_margin_bottom(18);
    let u_hdr = Label::new(Some("Birim Dönüştürücü (12 Kategori)"));
    u_hdr.add_css_class("boru-display");
    u_hdr.set_xalign(0.0);
    units_page.append(&u_hdr);

    let cat_flow = FlowBox::new();
    cat_flow.set_selection_mode(SelectionMode::None);
    cat_flow.set_max_children_per_line(6);
    cat_flow.set_row_spacing(6);
    cat_flow.set_column_spacing(6);
    units_page.append(&cat_flow);

    let u_card = GtkBox::new(Orientation::Horizontal, 10);
    u_card.add_css_class("boru-card");
    let u_val_entry = Entry::new();
    u_val_entry.add_css_class("boru-mono");
    u_val_entry.set_text("1");
    u_val_entry.set_hexpand(true);
    let u_from_dd = DropDown::from_strings(&["m"]);
    let btn_u_swap = Button::with_label("⇄");
    btn_u_swap.add_css_class("boru-btn");
    let u_to_dd = DropDown::from_strings(&["km"]);
    let u_res_lbl = Label::new(Some("0.001"));
    u_res_lbl.add_css_class("boru-calc-result");
    u_res_lbl.set_selectable(true);
    u_card.append(&u_val_entry);
    u_card.append(&u_from_dd);
    u_card.append(&btn_u_swap);
    u_card.append(&u_to_dd);
    u_card.append(&u_res_lbl);
    units_page.append(&u_card);

    let u_all_scroll = ScrolledWindow::new();
    u_all_scroll.set_vexpand(true);
    let u_all_list = ListBox::new();
    u_all_list.set_selection_mode(SelectionMode::None);
    u_all_scroll.set_child(Some(&u_all_list));
    units_page.append(&u_all_scroll);

    let active_cat = Rc::new(Cell::new(0usize));
    let u_guard = Rc::new(Cell::new(false));
    let recalc_units = {
        let ac = active_cat.clone();
        let ve = u_val_entry.clone();
        let fd = u_from_dd.clone();
        let td = u_to_dd.clone();
        let rl = u_res_lbl.clone();
        let al = u_all_list.clone();
        let ug = u_guard.clone();
        Rc::new(move || {
            if ug.get() {
                return;
            }
            let val = ve.text().trim().replace(',', ".").parse::<f64>().unwrap_or(0.0);
            let ci = ac.get();
            let fi = fd.selected() as usize;
            let ti = td.selected() as usize;
            rl.set_label(&format_number(convert_unit(ci, fi, ti, val)));
            while let Some(c) = al.first_child() {
                al.remove(&c);
            }
            for (name, sym, res) in convert_all_in_category(ci, fi, val) {
                let row = ListBoxRow::new();
                let r = GtkBox::new(Orientation::Horizontal, 8);
                let n = Label::new(Some(&format!("{name} ({sym})")));
                n.set_xalign(0.0);
                n.set_hexpand(true);
                let v = Label::new(Some(&format_number(res)));
                v.add_css_class("boru-mono");
                v.set_selectable(true);
                r.append(&n);
                r.append(&v);
                row.set_child(Some(&r));
                al.append(&row);
            }
        })
    };

    let cat_btns: Rc<RefCell<Vec<Button>>> = Rc::new(RefCell::new(Vec::new()));
    let load_cat = {
        let ac = active_cat.clone();
        let fd = u_from_dd.clone();
        let td = u_to_dd.clone();
        let ug = u_guard.clone();
        let rc = recalc_units.clone();
        let cbs = cat_btns.clone();
        Rc::new(move |ci: usize| {
            ac.set(ci);
            for (i, b) in cbs.borrow().iter().enumerate() {
                if i == ci { b.add_css_class("boru-seg-btn-active"); } else { b.remove_css_class("boru-seg-btn-active"); }
            }
            let labels: Vec<&str> = CATEGORIES[ci].units.iter().map(|u| u.symbol).collect();
            let model = gtk4::StringList::new(&labels);
            ug.set(true);
            fd.set_model(Some(&model));
            td.set_model(Some(&model));
            fd.set_selected(0);
            td.set_selected(if labels.len() > 1 { 1 } else { 0 });
            ug.set(false);
            rc();
        })
    };
    for (ci, cat) in CATEGORIES.iter().enumerate() {
        let b = Button::with_label(cat.title);
        b.add_css_class("boru-seg-btn");
        let lc = load_cat.clone();
        b.connect_clicked(move |_| lc(ci));
        cat_btns.borrow_mut().push(b.clone());
        cat_flow.insert(&b, -1);
    }
    load_cat(0);
    { let rc = recalc_units.clone(); u_val_entry.connect_changed(move |_| rc()); }
    { let rc = recalc_units.clone(); u_from_dd.connect_selected_notify(move |_| rc()); }
    { let rc = recalc_units.clone(); u_to_dd.connect_selected_notify(move |_| rc()); }
    {
        let fd = u_from_dd.clone();
        let td = u_to_dd.clone();
        let rc = recalc_units.clone();
        btn_u_swap.connect_clicked(move |_| {
            let a = fd.selected();
            let b = td.selected();
            fd.set_selected(b);
            td.set_selected(a);
            rc();
        });
    }
    stack.add_named(&units_page, Some("units"));

    // ==== PAGE 6: CURRENCY CONVERTER (TCMB XML + Frankfurter + 6h Cache + Manual Edit) ====
    let cur_page = GtkBox::new(Orientation::Vertical, 14);
    cur_page.set_margin_start(22);
    cur_page.set_margin_end(22);
    cur_page.set_margin_top(18);
    cur_page.set_margin_bottom(18);

    let cur_hdr = GtkBox::new(Orientation::Horizontal, 10);
    let cur_title = Label::new(Some("Kur Çevirici"));
    cur_title.add_css_class("boru-display");
    cur_title.set_hexpand(true);
    cur_title.set_xalign(0.0);
    let cur_src_badge = Label::new(Some(&curr_state.borrow().source_label));
    cur_src_badge.add_css_class("boru-badge");
    let btn_cur_refresh = Button::with_label("Kurları Yenile");
    btn_cur_refresh.add_css_class("boru-btn-primary");
    let btn_cur_reset_manual = Button::with_label("Elle Kurları Sıfırla");
    cur_hdr.append(&cur_title);
    cur_hdr.append(&cur_src_badge);
    cur_hdr.append(&btn_cur_refresh);
    cur_hdr.append(&btn_cur_reset_manual);
    cur_page.append(&cur_hdr);

    let cur_codes: Vec<&str> = CURRENCIES.iter().map(|(c, _)| *c).collect();
    let cur_card = GtkBox::new(Orientation::Vertical, 10);
    cur_card.add_css_class("boru-card");
    let cur_in_row = GtkBox::new(Orientation::Horizontal, 10);
    let cur_amt = Entry::new();
    cur_amt.add_css_class("boru-mono");
    cur_amt.set_text("100");
    cur_amt.set_hexpand(true);
    let cur_from = DropDown::from_strings(&cur_codes);
    cur_from.set_selected(1); // USD
    let btn_cur_swap = Button::with_label("⇄");
    let cur_to = DropDown::from_strings(&cur_codes);
    cur_to.set_selected(0); // TRY
    let cur_out_lbl = Label::new(Some("0"));
    cur_out_lbl.add_css_class("boru-calc-result");
    cur_out_lbl.set_selectable(true);
    cur_in_row.append(&cur_amt);
    cur_in_row.append(&cur_from);
    cur_in_row.append(&btn_cur_swap);
    cur_in_row.append(&cur_to);
    cur_in_row.append(&cur_out_lbl);
    cur_card.append(&cur_in_row);

    let quick_row = GtkBox::new(Orientation::Horizontal, 6);
    for q in ["1", "10", "50", "100", "500", "1000"] {
        let b = Button::with_label(q);
        b.add_css_class("boru-pad-mini");
        let ae = cur_amt.clone();
        b.connect_clicked(move |_| ae.set_text(q));
        quick_row.append(&b);
    }
    cur_card.append(&quick_row);
    cur_page.append(&cur_card);

    let rates_sc = ScrolledWindow::new();
    rates_sc.set_vexpand(true);
    let rates_list = ListBox::new();
    rates_list.set_selection_mode(SelectionMode::None);
    rates_sc.set_child(Some(&rates_list));
    cur_page.append(&rates_sc);

    let refresh_cur_ui: Rc<dyn Fn()> = {
        let cs = curr_state.clone();
        let ae = cur_amt.clone();
        let fd = cur_from.clone();
        let td = cur_to.clone();
        let ol = cur_out_lbl.clone();
        let sb = cur_src_badge.clone();
        let rl = rates_list.clone();
        Rc::new(move || {
            let st = cs.borrow().clone();
            let amt = ae.text().trim().replace(',', ".").parse::<f64>().unwrap_or(0.0);
            let fc = CURRENCIES.get(fd.selected() as usize).map(|c| c.0).unwrap_or("USD");
            let tc = CURRENCIES.get(td.selected() as usize).map(|c| c.0).unwrap_or("TRY");
            let converted = convert_currency(&st, amt, fc, tc);
            ol.set_label(&format!("{converted:.4} {tc}"));
            let man_suffix = if st.manual_overrides.is_empty() { "" } else { " + Manuel" };
            sb.set_label(&format!("{}{man_suffix}", st.source_label));

            while let Some(c) = rl.first_child() {
                rl.remove(&c);
            }
            for &(code, name) in CURRENCIES {
                if code == "TRY" {
                    continue;
                }
                let row = ListBoxRow::new();
                let bx = GtkBox::new(Orientation::Horizontal, 8);
                let l = Label::new(Some(&format!("{code} — {name}")));
                l.set_xalign(0.0);
                l.set_hexpand(true);
                let val = effective_rate_in_try(&st, code);
                let is_man = st.manual_overrides.contains_key(code);
                if is_man {
                    bx.append(&l);
                    let mb = Label::new(Some("MANUEL"));
                    mb.add_css_class("boru-badge");
                    mb.add_css_class("boru-badge-warn");
                    bx.append(&mb);
                } else {
                    bx.append(&l);
                }
                let e = Entry::new();
                e.add_css_class("boru-mono");
                e.set_width_chars(10);
                e.set_text(&format!("{val:.4}"));
                let cs_c = cs.clone();
                let ol_c = ol.clone();
                let ae_c = ae.clone();
                let fd_c = fd.clone();
                let td_c = td.clone();
                let sb_c = sb.clone();
                let code_s = code.to_string();
                e.connect_activate(move |ent| {
                    if let Ok(nv) = ent.text().trim().replace(',', ".").parse::<f64>() {
                        set_manual_rate(&mut cs_c.borrow_mut(), &code_s, nv);
                        let st2 = cs_c.borrow().clone();
                        let am = ae_c.text().trim().replace(',', ".").parse::<f64>().unwrap_or(0.0);
                        let fcc = CURRENCIES.get(fd_c.selected() as usize).map(|c| c.0).unwrap_or("USD");
                        let tcc = CURRENCIES.get(td_c.selected() as usize).map(|c| c.0).unwrap_or("TRY");
                        ol_c.set_label(&format!("{:.4} {tcc}", convert_currency(&st2, am, fcc, tcc)));
                        sb_c.set_label(&format!("{} + Manuel", st2.source_label));
                    }
                });
                let unit_l = Label::new(Some("TRY"));
                unit_l.add_css_class("boru-caption");
                bx.append(&e);
                bx.append(&unit_l);
                row.set_child(Some(&bx));
                rl.append(&row);
            }
        })
    };
    refresh_cur_ui();
    { let f = refresh_cur_ui.clone(); cur_amt.connect_changed(move |_| f()); }
    { let f = refresh_cur_ui.clone(); cur_from.connect_selected_notify(move |_| f()); }
    { let f = refresh_cur_ui.clone(); cur_to.connect_selected_notify(move |_| f()); }
    {
        let fd = cur_from.clone();
        let td = cur_to.clone();
        let f = refresh_cur_ui.clone();
        btn_cur_swap.connect_clicked(move |_| {
            let a = fd.selected();
            let b = td.selected();
            fd.set_selected(b);
            td.set_selected(a);
            f();
        });
    }
    {
        let cs = curr_state.clone();
        let f = refresh_cur_ui.clone();
        let sh = shell.clone();
        btn_cur_reset_manual.connect_clicked(move |_| {
            clear_manual_overrides(&mut cs.borrow_mut());
            f();
            sh.show_toast("Manuel kur düzenlemeleri sıfırlandı.", "ok");
        });
    }
    let trigger_rate_fetch = {
        let cs = curr_state.clone();
        let tx = rate_tx.clone();
        Rc::new(move || {
            let snapshot = cs.borrow().clone();
            let tx_c = tx.clone();
            thread::spawn(move || match fetch_live_rates(&snapshot) {
                Ok(updated) => { let _ = tx_c.send(RateMsg::Updated(updated)); }
                Err(err) => { let _ = tx_c.send(RateMsg::Failed(err)); }
            });
        })
    };
    {
        let tr = trigger_rate_fetch.clone();
        let sh = shell.clone();
        btn_cur_refresh.connect_clicked(move |_| {
            sh.show_toast("Canlı kurlar (TCMB / Frankfurter) çekiliyor…", "info");
            tr();
        });
    }
    // Auto-refresh in background if cache older than 6 hours
    if !is_cache_fresh(&curr_state.borrow()) {
        trigger_rate_fetch();
    }
    {
        let cs = curr_state.clone();
        let f = refresh_cur_ui.clone();
        let sh = shell.clone();
        glib::timeout_add_local(Duration::from_millis(120), move || {
            while let Ok(msg) = rate_rx.try_recv() {
                match msg {
                    RateMsg::Updated(st) => {
                        let lbl = st.source_label.clone();
                        *cs.borrow_mut() = st;
                        f();
                        sh.show_toast(&format!("Kurlar güncellendi ({lbl})."), "ok");
                    }
                    RateMsg::Failed(e) => {
                        sh.show_toast(&e, "warn");
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }
    stack.add_named(&cur_page, Some("currency"));

    // ==== PAGE 7: HISTORY ====
    let hist_page = GtkBox::new(Orientation::Vertical, 12);
    hist_page.set_margin_start(22);
    hist_page.set_margin_end(22);
    hist_page.set_margin_top(18);
    hist_page.set_margin_bottom(18);
    let h_top = GtkBox::new(Orientation::Horizontal, 8);
    let h_title = Label::new(Some("Hesaplama Geçmişi"));
    h_title.add_css_class("boru-display");
    h_title.set_xalign(0.0);
    h_title.set_hexpand(true);
    let btn_h_pin = Button::with_label("Sabitlenenler");
    btn_h_pin.add_css_class("boru-seg-btn");
    let btn_h_clear = Button::with_label("Temizle");
    btn_h_clear.add_css_class("boru-btn-danger");
    h_top.append(&h_title);
    h_top.append(&btn_h_pin);
    h_top.append(&btn_h_clear);
    hist_page.append(&h_top);

    hist_search.add_css_class("boru-entry");
    hist_search.set_placeholder_text(Some("Geçmişte ara…"));
    hist_page.append(&hist_search);
    let h_sc = ScrolledWindow::new();
    h_sc.set_vexpand(true);
    h_sc.set_child(Some(&hist_list_box));
    hist_page.append(&h_sc);
    { let rf = render_history_fn.clone(); hist_search.connect_changed(move |_| rf()); }
    {
        let po = hist_pinned_only.clone();
        let rf = render_history_fn.clone();
        btn_h_pin.connect_clicked(move |b| {
            let n = !po.get();
            po.set(n);
            if n { b.add_css_class("boru-seg-btn-active"); } else { b.remove_css_class("boru-seg-btn-active"); }
            rf();
        });
    }
    {
        let hr = history.clone();
        let rf = render_history_fn.clone();
        btn_h_clear.connect_clicked(move |_| {
            hr.borrow_mut().retain(|e| e.pinned);
            let _ = save_history(&hr.borrow(), None);
            rf();
        });
    }
    render_history_fn();
    stack.add_named(&hist_page, Some("history"));

    sheet.append(&stack);
    root.append(&sheet);
    shell.set_body(&root);

    // Tab switching & persistence
    let switch_tab = {
        let btns = nav_btns.clone();
        let st_c = stack.clone();
        let at = active_tab.clone();
        let deg_c = degrees.clone();
        Rc::new(move |target: &str| {
            *at.borrow_mut() = target.to_string();
            st_c.set_visible_child_name(target);
            for (k, b) in &btns {
                if *k == target {
                    b.add_css_class("boru-nav-item-active");
                } else {
                    b.remove_css_class("boru-nav-item-active");
                }
            }
            save_prefs(&Prefs {
                last_tab: target.to_string(),
                degrees: deg_c.get(),
            });
        })
    };
    for (k, b) in &nav_btns {
        let sw = switch_tab.clone();
        let key_s = *k;
        b.connect_clicked(move |_| sw(key_s));
    }

    // Restore last active tab (default: "normal")
    switch_tab(&prefs.last_tab);

    // Redraw graphs on theme toggle
    {
        let last_m = Rc::new(RefCell::new(get_active_theme()));
        let dw = desmos_ws.canvas.clone();
        let bw = bluebook_ws.canvas.clone();
        glib::timeout_add_local(Duration::from_millis(950), move || {
            let cur = get_active_theme();
            if cur != *last_m.borrow() {
                *last_m.borrow_mut() = cur;
                dw.queue_draw();
                bw.queue_draw();
            }
            glib::ControlFlow::Continue
        });
    }

    shell.present();
}
