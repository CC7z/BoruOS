//! boru-kalem — BörüKalem: Compact 20px Floating Sheet Cairo Canvas Drawing & Screen Annotation Tool.

use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::{send_to_borudrop, BoruWindowShell, ThemeController};
use chrono::Local;
use gtk4::cairo;
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Application, Box as GtkBox, Button, DrawingArea, Entry, FileDialog, GestureDrag, Label,
    Orientation, SpinButton,
};

use crate::ui_common::{
    home_dir, make_btn, make_floating_sheet, parse_hex_rgb, run_cmd_status, which_exists,
    write_cairo_surface_png,
};

const PALETTE_SWATCHES: &[(&str, &str)] = &[
    ("Koyu Antrasit", "#2B3033"),
    ("Kum Beji", "#FAF4EC"),
    ("Kırmızı", "#C84B31"),
    ("Kehribar", "#D49B35"),
    ("Yeşil", "#5E8B7E"),
    ("Çelik Mavi", "#35536B"),
];

#[derive(Clone, Debug)]
pub struct Stroke {
    pub tool: String,
    pub color: String,
    pub width: f64,
    pub points: Vec<(f64, f64)>,
    pub text: String,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn export_strokes_svg(strokes: &[Stroke], width: i32, height: i32, bg_hex: &str) -> String {
    let mut lines = vec![
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">"
        ),
        format!("  <rect width=\"100%\" height=\"100%\" fill=\"{}\" />", xml_escape(bg_hex)),
    ];

    for st in strokes {
        let color = xml_escape(&st.color);
        let lw = st.width;
        match st.tool.as_str() {
            "pen" | "eraser" if st.points.len() >= 2 => {
                let sc = if st.tool == "eraser" {
                    xml_escape(bg_hex)
                } else {
                    color
                };
                let d: Vec<String> = st
                    .points
                    .iter()
                    .map(|(x, y)| format!("{x:.1} {y:.1}"))
                    .collect();
                lines.push(format!(
                    "  <path d=\"M {}\" fill=\"none\" stroke=\"{sc}\" stroke-width=\"{lw:.1}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" />",
                    d.join(" L ")
                ));
            }
            "line" if st.points.len() >= 2 => {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[st.points.len() - 1];
                lines.push(format!(
                    "  <line x1=\"{x1:.1}\" y1=\"{y1:.1}\" x2=\"{x2:.1}\" y2=\"{y2:.1}\" stroke=\"{color}\" stroke-width=\"{lw:.1}\" stroke-linecap=\"round\" />"
                ));
            }
            "arrow" if st.points.len() >= 2 => {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[st.points.len() - 1];
                let ang = (y2 - y1).atan2(x2 - x1);
                let head = (lw * 3.5).max(10.0);
                let ax1 = x2 - head * (ang - 0.45).cos();
                let ay1 = y2 - head * (ang - 0.45).sin();
                let ax2 = x2 - head * (ang + 0.45).cos();
                let ay2 = y2 - head * (ang + 0.45).sin();
                lines.push(format!(
                    "  <line x1=\"{x1:.1}\" y1=\"{y1:.1}\" x2=\"{x2:.1}\" y2=\"{y2:.1}\" stroke=\"{color}\" stroke-width=\"{lw:.1}\" stroke-linecap=\"round\" />"
                ));
                lines.push(format!(
                    "  <polygon points=\"{x2:.1},{y2:.1} {ax1:.1},{ay1:.1} {ax2:.1},{ay2:.1}\" fill=\"{color}\" />"
                ));
            }
            "rect" if st.points.len() >= 2 => {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[st.points.len() - 1];
                let rx = x1.min(x2);
                let ry = y1.min(y2);
                let rw = (x2 - x1).abs();
                let rh = (y2 - y1).abs();
                lines.push(format!(
                    "  <rect x=\"{rx:.1}\" y=\"{ry:.1}\" width=\"{rw:.1}\" height=\"{rh:.1}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{lw:.1}\" />"
                ));
            }
            "text" if !st.points.is_empty() => {
                let (x, y) = st.points[0];
                let fsz = ((lw * 5.0) as i32).max(14);
                lines.push(format!(
                    "  <text x=\"{x:.1}\" y=\"{y:.1}\" fill=\"{color}\" font-family=\"IBM Plex Sans, sans-serif\" font-size=\"{fsz}\" font-weight=\"600\">{}</text>",
                    xml_escape(&st.text)
                ));
            }
            _ => {}
        }
    }
    lines.push("</svg>".into());
    lines.join("\n") + "\n"
}

pub fn render_strokes_cairo(cr: &cairo::Context, strokes: &[Stroke], bg_hex: &str) {
    for st in strokes {
        let hex = if st.tool == "eraser" {
            bg_hex
        } else {
            &st.color
        };
        let (r, g, b) = parse_hex_rgb(hex);
        cr.set_source_rgb(r, g, b);
        cr.set_line_width(st.width);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);

        match st.tool.as_str() {
            "pen" | "eraser" if st.points.len() >= 2 => {
                cr.move_to(st.points[0].0, st.points[0].1);
                for &(x, y) in &st.points[1..] {
                    cr.line_to(x, y);
                }
                let _ = cr.stroke();
            }
            "line" if st.points.len() >= 2 => {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[st.points.len() - 1];
                cr.move_to(x1, y1);
                cr.line_to(x2, y2);
                let _ = cr.stroke();
            }
            "arrow" if st.points.len() >= 2 => {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[st.points.len() - 1];
                cr.move_to(x1, y1);
                cr.line_to(x2, y2);
                let _ = cr.stroke();
                let ang = (y2 - y1).atan2(x2 - x1);
                let head = (st.width * 3.5).max(10.0);
                cr.move_to(x2, y2);
                cr.line_to(x2 - head * (ang - 0.45).cos(), y2 - head * (ang - 0.45).sin());
                cr.line_to(x2 - head * (ang + 0.45).cos(), y2 - head * (ang + 0.45).sin());
                cr.close_path();
                let _ = cr.fill();
            }
            "rect" if st.points.len() >= 2 => {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[st.points.len() - 1];
                cr.rectangle(x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs());
                let _ = cr.stroke();
            }
            "text" if !st.points.is_empty() => {
                cr.select_font_face(
                    "IBM Plex Sans",
                    cairo::FontSlant::Normal,
                    cairo::FontWeight::Bold,
                );
                cr.set_font_size((st.width * 5.0).max(14.0));
                cr.move_to(st.points[0].0, st.points[0].1);
                let _ = cr.show_text(&st.text);
            }
            _ => {}
        }
    }
}

struct KalemState {
    tool: String,
    color: String,
    stroke_width: f64,
    bg_hex: String,
    bg_surface: Option<cairo::ImageSurface>,
    strokes: Vec<Stroke>,
    redo_stack: Vec<Stroke>,
    active_idx: Option<usize>,
}

impl KalemState {
    fn new() -> Self {
        Self {
            tool: "pen".into(),
            color: "#C84B31".into(),
            stroke_width: 4.0,
            bg_hex: "#FAF4EC".into(),
            bg_surface: None,
            strokes: Vec::new(),
            redo_stack: Vec::new(),
            active_idx: None,
        }
    }

    fn paint(&self, cr: &cairo::Context, w: i32, h: i32) {
        let (r, g, b) = parse_hex_rgb(&self.bg_hex);
        cr.set_source_rgb(r, g, b);
        cr.rectangle(0.0, 0.0, f64::from(w), f64::from(h));
        let _ = cr.fill();
        if let Some(ref surf) = self.bg_surface {
            let _ = cr.set_source_surface(surf, 0.0, 0.0);
            let _ = cr.paint();
        }
        render_strokes_cairo(cr, &self.strokes, &self.bg_hex);
    }

    fn load_png_bg(&mut self, path: &Path) -> Result<(), String> {
        let tex = gdk::Texture::from_filename(path).map_err(|e| e.to_string())?;
        let w = tex.width();
        let h = tex.height();
        let stride = cairo::Format::ARgb32
            .stride_for_width(w as u32)
            .map_err(|e| e.to_string())?;
        let mut bgra = vec![0u8; (stride as usize) * (h as usize)];
        tex.download(&mut bgra, stride as usize);
        let surf =
            cairo::ImageSurface::create_for_data(bgra, cairo::Format::ARgb32, w, h, stride)
                .map_err(|e| e.to_string())?;
        self.bg_surface = Some(surf);
        Ok(())
    }
}

fn launch_gui(initial_bg: Option<String>) -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.kalem")
        .build();
    app.connect_activate(move |a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüKalem",
            "Çizim • Diyagram • Ekran İşaretleme (Cairo)",
            1160,
            760,
            true,
        );

        let state = Rc::new(RefCell::new(KalemState::new()));
        if let Some(ref p) = initial_bg {
            let _ = state.borrow_mut().load_png_bg(Path::new(p));
        }

        let root = GtkBox::new(Orientation::Vertical, 6);

        // Toolbar 1: Drawing tools & palette
        let tb1 = GtkBox::new(Orientation::Horizontal, 6);
        tb1.add_css_class("boru-toolbar");
        let tool_btns: Rc<RefCell<HashMap<String, Button>>> = Rc::new(RefCell::new(HashMap::new()));
        for (key, lbl) in [
            ("pen", "Kalem"),
            ("arrow", "Ok"),
            ("rect", "Kutu"),
            ("line", "Çizgi"),
            ("text", "Metin"),
            ("eraser", "Silgi"),
        ] {
            let b = make_btn(lbl, "default");
            b.add_css_class("boru-tab");
            let k_owned = key.to_string();
            let st_r = state.clone();
            let btns_r = tool_btns.clone();
            b.connect_clicked(move |_| {
                st_r.borrow_mut().tool = k_owned.clone();
                for (tk, tb) in btns_r.borrow().iter() {
                    if tk == &k_owned {
                        tb.add_css_class("boru-tab-active");
                    } else {
                        tb.remove_css_class("boru-tab-active");
                    }
                }
            });
            tool_btns.borrow_mut().insert(key.to_string(), b.clone());
            tb1.append(&b);
        }
        if let Some(pb) = tool_btns.borrow().get("pen") {
            pb.add_css_class("boru-tab-active");
        }

        let text_entry = Entry::new();
        text_entry.set_placeholder_text(Some("Metin notu..."));
        text_entry.set_width_chars(14);
        tb1.append(&text_entry);

        tb1.append(&Label::new(Some("Kalınlık:")));
        let width_spin = SpinButton::with_range(2.0, 20.0, 1.0);
        width_spin.set_value(4.0);
        {
            let st_r = state.clone();
            width_spin.connect_value_changed(move |s| {
                st_r.borrow_mut().stroke_width = s.value();
            });
        }
        tb1.append(&width_spin);

        for &(nm, hex) in PALETTE_SWATCHES {
            let short: String = nm.chars().take(3).collect();
            let cb = make_btn(&short, "flat");
            cb.set_tooltip_text(Some(&format!("{nm} ({hex})")));
            let st_r = state.clone();
            let hx = hex.to_string();
            cb.connect_clicked(move |_| {
                st_r.borrow_mut().color = hx.clone();
            });
            tb1.append(&cb);
        }

        let sp1 = GtkBox::new(Orientation::Horizontal, 0);
        sp1.set_hexpand(true);
        tb1.append(&sp1);
        let btn_undo = make_btn("Geri Al", "default");
        let btn_redo = make_btn("İleri Al", "default");
        let btn_clear = make_btn("Temizle", "danger");
        tb1.append(&btn_undo);
        tb1.append(&btn_redo);
        tb1.append(&btn_clear);
        root.append(&tb1);

        // Toolbar 2: Capture & Export
        let tb2 = GtkBox::new(Orientation::Horizontal, 6);
        tb2.add_css_class("boru-toolbar");
        let btn_cap = make_btn("Ekran Kesiti Al", "primary");
        let btn_open = make_btn("PNG Aç...", "default");
        let btn_bg = make_btn("Zemin: Aydınlık/Koyu", "default");
        let sp2 = GtkBox::new(Orientation::Horizontal, 0);
        sp2.set_hexpand(true);
        let btn_png = make_btn("PNG → BörüDrop", "ok");
        let btn_svg = make_btn("SVG → BörüDrop", "primary");
        tb2.append(&btn_cap);
        tb2.append(&btn_open);
        tb2.append(&btn_bg);
        tb2.append(&sp2);
        tb2.append(&btn_png);
        tb2.append(&btn_svg);
        root.append(&tb2);

        // Cairo Canvas
        let canvas = DrawingArea::new();
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        {
            let st_r = state.clone();
            canvas.set_draw_func(move |_, cr, w, h| {
                st_r.borrow().paint(cr, w, h);
            });
        }

        let drag = GestureDrag::new();
        {
            let st_r = state.clone();
            let te = text_entry.clone();
            let c_ref = canvas.clone();
            drag.connect_drag_begin(move |_, x, y| {
                let mut st = st_r.borrow_mut();
                if st.tool == "text" {
                    let txt = te.text().trim().to_string();
                    let label = if txt.is_empty() { "Not".into() } else { txt };
                    let stroke = Stroke {
                        tool: "text".into(),
                        color: st.color.clone(),
                        width: st.stroke_width,
                        points: vec![(x, y)],
                        text: label,
                    };
                    st.strokes.push(stroke);
                    st.redo_stack.clear();
                    st.active_idx = None;
                } else {
                    let stroke = Stroke {
                        tool: st.tool.clone(),
                        color: st.color.clone(),
                        width: st.stroke_width,
                        points: vec![(x, y)],
                        text: String::new(),
                    };
                    st.strokes.push(stroke);
                    st.active_idx = Some(st.strokes.len() - 1);
                    st.redo_stack.clear();
                }
                c_ref.queue_draw();
            });
        }
        {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            drag.connect_drag_update(move |g, dx, dy| {
                let mut st = st_r.borrow_mut();
                let Some(idx) = st.active_idx else { return };
                let Some((sx, sy)) = g.start_point() else { return };
                let (nx, ny) = (sx + dx, sy + dy);
                if let Some(stroke) = st.strokes.get_mut(idx) {
                    if matches!(stroke.tool.as_str(), "pen" | "eraser") {
                        stroke.points.push((nx, ny));
                    } else {
                        stroke.points = vec![(sx, sy), (nx, ny)];
                    }
                }
                c_ref.queue_draw();
            });
        }
        {
            let st_r = state.clone();
            drag.connect_drag_end(move |_, _, _| {
                st_r.borrow_mut().active_idx = None;
            });
        }
        canvas.add_controller(drag);
        root.append(&canvas);

        // Button actions
        {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            btn_undo.connect_clicked(move |_| {
                let mut st = st_r.borrow_mut();
                if let Some(s) = st.strokes.pop() {
                    st.redo_stack.push(s);
                }
                c_ref.queue_draw();
            });
        }
        {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            btn_redo.connect_clicked(move |_| {
                let mut st = st_r.borrow_mut();
                if let Some(s) = st.redo_stack.pop() {
                    st.strokes.push(s);
                }
                c_ref.queue_draw();
            });
        }
        {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            btn_clear.connect_clicked(move |_| {
                let mut st = st_r.borrow_mut();
                st.strokes.clear();
                st.redo_stack.clear();
                c_ref.queue_draw();
            });
        }
        {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            btn_bg.connect_clicked(move |_| {
                let mut st = st_r.borrow_mut();
                st.bg_hex = if st.bg_hex == "#FAF4EC" {
                    "#2B3033".into()
                } else {
                    "#FAF4EC".into()
                };
                st.bg_surface = None;
                c_ref.queue_draw();
            });
        }
        {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            let sw = shell_win.clone();
            btn_cap.connect_clicked(move |_| {
                if !which_exists("slurp") || !which_exists("grim") {
                    sw.show_toast("Ekran kesiti için slurp ve grim gerekli.", "warn");
                    return;
                }
                sw.window.set_visible(false);
                let sw2 = sw.clone();
                let st2 = st_r.clone();
                let c2 = c_ref.clone();
                glib::timeout_add_local_once(Duration::from_millis(220), move || {
                    let (rc, geom, _) =
                        run_cmd_status("slurp", &["-b", "#2B303344", "-c", "#FAF4ECFF"]);
                    if rc == 0 && !geom.trim().is_empty() {
                        let out_p = env::temp_dir()
                            .join(format!("kalem-bg-{}.png", std::process::id()));
                        let out_s = out_p.display().to_string();
                        let (rc2, _, _) = run_cmd_status("grim", &["-g", geom.trim(), &out_s]);
                        if rc2 == 0 {
                            let _ = st2.borrow_mut().load_png_bg(&out_p);
                            let _ = fs::remove_file(&out_p);
                            c2.queue_draw();
                        }
                    }
                    sw2.window.set_visible(true);
                    sw2.present();
                });
            });
        }
        {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            let sw = shell_win.clone();
            btn_open.connect_clicked(move |_| {
                let dlg = FileDialog::builder()
                    .title("Arka Plan PNG Seçin")
                    .build();
                let st2 = st_r.clone();
                let c2 = c_ref.clone();
                let sw2 = sw.clone();
                dlg.open(Some(&sw.window), None::<&gtk4::gio::Cancellable>, move |res| {
                    if let Ok(file) = res {
                        if let Some(path) = file.path() {
                            match st2.borrow_mut().load_png_bg(&path) {
                                Ok(()) => c2.queue_draw(),
                                Err(e) => sw2.show_toast(&e, "danger"),
                            }
                        }
                    }
                });
            });
        }

        let wire_export = |btn: &Button, is_svg: bool| {
            let st_r = state.clone();
            let c_ref = canvas.clone();
            let sw = shell_win.clone();
            btn.connect_clicked(move |_| {
                let out_dir = home_dir().join("Pictures").join("BoruKalem");
                let _ = fs::create_dir_all(&out_dir);
                let ts = Local::now().format("%Y%m%d-%H%M%S");
                let w = c_ref.width().max(800);
                let h = c_ref.height().max(500);
                let st = st_r.borrow();

                let out_p = if is_svg {
                    let p = out_dir.join(format!("kalem-{ts}.svg"));
                    let svg = export_strokes_svg(&st.strokes, w, h, &st.bg_hex);
                    if let Err(e) = fs::write(&p, svg) {
                        sw.show_toast(&e.to_string(), "danger");
                        return;
                    }
                    p
                } else {
                    let p = out_dir.join(format!("kalem-{ts}.png"));
                    let Ok(mut surf) = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)
                    else {
                        sw.show_toast("PNG yüzeyi oluşturulamadı.", "danger");
                        return;
                    };
                    if let Ok(cr) = cairo::Context::new(&surf) {
                        st.paint(&cr, w, h);
                    }
                    if let Err(e) = write_cairo_surface_png(&mut surf, &p) {
                        sw.show_toast(&e, "danger");
                        return;
                    }
                    p
                };
                let fname = out_p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("kalem");
                let msg = send_to_borudrop(std::slice::from_ref(&out_p), "boru-kalem")
                    .unwrap_or_else(|_| format!("Kaydedildi: {}", out_p.display()));
                sw.show_toast(&format!("{fname} → {msg}"), "ok");
            });
        };
        wire_export(&btn_png, false);
        wire_export(&btn_svg, true);

        shell_win.set_body(&make_floating_sheet(&root, 12));
        shell_win.present();
    });

    if app.run_with_args::<&str>(&[]) == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub fn run_self_check() -> Result<(), String> {
    let strokes = vec![
        Stroke {
            tool: "pen".into(),
            color: "#C84B31".into(),
            width: 4.0,
            points: vec![(10.0, 10.0), (50.0, 50.0)],
            text: String::new(),
        },
        Stroke {
            tool: "arrow".into(),
            color: "#2B3033".into(),
            width: 3.0,
            points: vec![(20.0, 80.0), (140.0, 80.0)],
            text: String::new(),
        },
        Stroke {
            tool: "rect".into(),
            color: "#5E8B7E".into(),
            width: 2.0,
            points: vec![(30.0, 30.0), (90.0, 90.0)],
            text: String::new(),
        },
        Stroke {
            tool: "text".into(),
            color: "#2B3033".into(),
            width: 3.0,
            points: vec![(40.0, 120.0)],
            text: "BoruKalem".into(),
        },
    ];
    let svg = export_strokes_svg(&strokes, 800, 600, "#FAF4EC");
    if !svg.contains("<svg")
        || !svg.contains("<path")
        || !svg.contains("<polygon")
        || !svg.contains("<rect")
        || !svg.contains("BoruKalem")
    {
        return Err("SVG vektör dışa aktarımı eksik.".into());
    }
    println!("[boru-kalem] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-kalem — BörüKalem: GTK4 + Cairo Çizim, Diyagram & Ekran İşaretleme Aracı\n\
         \n\
         Kullanım:\n\
           boru-kalem [görsel.png]    Çizim tuvalini açar\n\
           boru-kalem --check         SVG vektör dışa aktarım duman testi\n\
           boru-kalem --help          Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut bg = None;
    for arg in args {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                return match run_self_check() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("[boru-kalem] HATA: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            other if !other.starts_with('-') => bg = Some(other.to_string()),
            other => {
                eprintln!("[boru-kalem] Bilinmeyen argüman: {other}");
                return ExitCode::FAILURE;
            }
        }
    }
    launch_gui(bg)
}
