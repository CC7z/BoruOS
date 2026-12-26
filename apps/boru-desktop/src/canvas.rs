use super::*;
use gtk::{
    cairo::{self, Context},
    gdk::RGBA,
    gdk_pixbuf::Pixbuf,
    DrawingArea,
};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::{cell::RefCell, os::unix::net::UnixDatagram, rc::Rc};
struct Stroke {
    tool: u32,
    color: RGBA,
    width: f64,
    text: String,
    points: Vec<(f64, f64, f64)>,
}
#[derive(Default)]
struct Drawing {
    lines: Vec<Stroke>,
    image: Option<Pixbuf>,
    active: bool,
    hover: Option<(f64, f64)>,
    scroll_sync: bool,
}
impl Drawing {
    fn paint(
        &self,
        ctx: &Context,
        w: i32,
        h: i32,
        overlay: bool,
    ) -> std::result::Result<(), cairo::Error> {
        ctx.set_operator(cairo::Operator::Source);
        if overlay {
            ctx.set_source_rgba(0., 0., 0., 0.)
        } else {
            ctx.set_source_rgb(0.98, 0.957, 0.925)
        }
        ctx.paint()?;
        ctx.set_operator(cairo::Operator::Over);
        if let Some(img) = &self.image {
            ctx.save()?;
            let scale = (w as f64 / img.width() as f64).min(h as f64 / img.height() as f64);
            ctx.scale(scale, scale);
            ctx.set_source_pixbuf(img, 0., 0.);
            ctx.paint()?;
            ctx.restore()?;
        }
        ctx.push_group();
        ctx.set_line_cap(cairo::LineCap::Round);
        for line in &self.lines {
            let (x, y, _) = line.points[0];
            let &(u, v, _) = line.points.last().unwrap();
            ctx.set_operator(if line.tool == 5 {
                cairo::Operator::Clear
            } else {
                cairo::Operator::Over
            });
            ctx.set_source_color(&line.color);
            ctx.set_line_width(line.width);
            ctx.move_to(x, y);
            match line.tool {
                1 | 2 => {
                    ctx.line_to(u, v);
                    if line.tool == 2 {
                        let angle = (v - y).atan2(u - x);
                        for a in [angle - 0.5, angle + 0.5] {
                            ctx.move_to(u, v);
                            ctx.line_to(u - 18. * a.cos(), v - 18. * a.sin())
                        }
                    }
                }
                3 => ctx.rectangle(x, y, u - x, v - y),
                4 => {
                    ctx.select_font_face(
                        "IBM Plex Sans",
                        cairo::FontSlant::Normal,
                        cairo::FontWeight::Normal,
                    );
                    ctx.set_font_size(14. + line.width);
                    ctx.show_text(&line.text)?
                }
                _ => {
                    for &(xx, yy, pressure) in &line.points {
                        ctx.set_line_width(line.width * pressure);
                        ctx.line_to(xx, yy);
                        ctx.stroke()?;
                        ctx.move_to(xx, yy)
                    }
                }
            }
            ctx.stroke()?;
        }
        if let Some((x, y)) = self.hover {
            ctx.set_operator(cairo::Operator::Over);
            ctx.set_source_rgba(0.78, 0.29, 0.19, 0.9);
            ctx.arc(x, y, 5., 0., std::f64::consts::TAU);
            ctx.fill()?;
        }
        ctx.pop_group_to_source()?;
        ctx.set_operator(cairo::Operator::Over);
        ctx.paint()
    }
    fn message(&mut self, m: &Value, w: i32, h: i32) {
        let pos = |key: &str| m[key].as_f64().unwrap_or(0.5).clamp(0., 1.);
        let point = (
            pos("x") * w as f64,
            pos("y") * h as f64,
            0.25 + 1.5 * pos("pressure"),
        );
        match m["type"].as_str().unwrap_or("") {
            "hover" => self.hover = Some((point.0, point.1)),
            "set_scroll_sync" => self.scroll_sync = m["enabled"] == true,
            "stroke_start" => {
                self.hover = None;
                self.active = true;
                self.lines.push(Stroke {
                    tool: if m["eraser"] == true { 5 } else { 0 },
                    width: m["width"].as_f64().unwrap_or(4.).clamp(1., 100.),
                    color: RGBA::parse(m["color"].as_str().unwrap_or("#C84B31"))
                        .unwrap_or(RGBA::RED),
                    text: String::new(),
                    points: vec![point],
                })
            }
            "stroke_point" if self.active => {
                if let Some(s) = self.lines.last_mut() {
                    s.points.push(point)
                }
            }
            "stroke_end" => self.active = false,
            "clear" => {
                self.active = false;
                self.hover = None;
                self.lines.clear()
            }
            "undo" => {
                self.active = false;
                self.lines.pop();
            }
            _ => (),
        }
    }
}
fn area(state: &Rc<RefCell<Drawing>>, overlay: bool) -> DrawingArea {
    let a = DrawingArea::builder().hexpand(true).vexpand(true).build();
    let s = state.clone();
    a.set_draw_func(move |_, ctx, w, h| {
        if let Err(e) = s.borrow().paint(ctx, w, h, overlay) {
            eprintln!("{e}")
        }
    });
    a.set_accessible_role(gtk::AccessibleRole::Img);
    a
}
pub fn draw(p: &Panel, args: &[String]) {
    let r = row(p);
    let tool = choice(&r, &["Kalem", "Çizgi", "Ok", "Kutu", "Metin", "Silgi"]);
    let color = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
    color.set_rgba(&RGBA::parse("#2B3033").unwrap());
    r.append(&color);
    let width = number(&r, "Kalınlık", 1., 60., 4.);
    let text = entry(&r, "Metin");
    let controls = row(p);
    let msg = label(p, "");
    let state = Rc::new(RefCell::new(Drawing::default()));
    if let Some(file) = args.first() {
        match Pixbuf::from_file(file) {
            Ok(i) => state.borrow_mut().image = Some(i),
            Err(e) => msg.set_label(&e.to_string()),
        }
    }
    let a = area(&state, false);
    a.set_content_height(420);
    p.append(&a);
    let gesture = gtk::GestureDrag::new();
    let s = state.clone();
    gesture.connect_drag_begin(move |_, x, y| {
        s.borrow_mut().lines.push(Stroke {
            tool: tool.selected(),
            color: color.rgba(),
            width: width.value(),
            text: text.text().replace('\0', ""),
            points: vec![(x, y, 1.)],
        })
    });
    let s = state.clone();
    let canvas = a.clone();
    gesture.connect_drag_update(move |g, dx, dy| {
        if let (Some((x, y)), Some(line)) = (g.start_point(), s.borrow_mut().lines.last_mut()) {
            line.points.push((x + dx, y + dy, 1.));
            canvas.queue_draw()
        }
    });
    let canvas = a.clone();
    gesture.connect_drag_end(move |_, _, _| canvas.queue_draw());
    a.add_controller(gesture);
    for (name, all) in [("Geri al", false), ("Temizle", true)] {
        let s = state.clone();
        let canvas = a.clone();
        button(&controls, name, move || {
            if all {
                s.borrow_mut().lines.clear()
            } else {
                s.borrow_mut().lines.pop();
            }
            canvas.queue_draw()
        });
    }
    for ext in ["png", "svg"] {
        let s = state.clone();
        let canvas = a.clone();
        let l = msg.clone();
        button(
            &controls,
            &format!("{} → BörüDrop", ext.to_uppercase()),
            move || {
                let (w, h) = (canvas.width(), canvas.height());
                let file = glib::home_dir().join(format!(
                    "Pictures/BoruKalem/{}.{}",
                    glib::uuid_string_random(),
                    ext
                ));
                let export = || -> std::result::Result<(), Box<dyn std::error::Error>> {
                    fs::create_dir_all(file.parent().unwrap())?;
                    if ext == "png" {
                        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)?;
                        s.borrow().paint(&Context::new(&surf)?, w, h, false)?;
                        surf.write_to_png(&mut fs::File::create(&file)?)?
                    } else {
                        let surf = cairo::SvgSurface::new(w as f64, h as f64, Some(&file))?;
                        s.borrow().paint(&Context::new(&surf)?, w, h, false)?;
                        surf.finish();
                        surf.status()?
                    }
                    Ok(())
                };
                match export() {
                    Err(e) => l.set_label(&e.to_string()),
                    Ok(()) => task(&l, move || {
                        let status =
                            boru_ui_rs::send_to_borudrop(std::slice::from_ref(&file), "boru-kalem")
                                .unwrap_or_else(|e| e);
                        Ok(format!("{} • {status}", file.display()))
                    }),
                }
            },
        );
    }
}
// Compare luminance strips in memory. Only enabled explicitly while ink is visible.
fn displacement(old: &[u8], new: &[u8]) -> i32 {
    if old.len() != new.len() || old.len() < 64 {
        return 0;
    }
    let len = old.len() as i32;
    let score = |dy: i32| {
        let a = &old[(-dy).max(0) as usize..];
        let b = &new[dy.max(0) as usize..];
        a.iter()
            .zip(b)
            .map(|(x, y)| x.abs_diff(*y) as u64)
            .sum::<u64>() as f64
            / (len - dy.abs()) as f64
    };
    let zero = score(0);
    if zero < 1.5 {
        return 0;
    }
    let limit = 360.min(len / 2);
    let mut best = (zero, 0);
    for dy in -limit..=limit {
        let v = score(dy);
        if v < best.0 {
            best = (v, dy)
        }
    }
    if best.0 < 12. && best.0 < zero * 0.55 {
        best.1
    } else {
        0
    }
}
fn capture_strip() -> Result<(String, Vec<u8>)> {
    let raw = call(&["timeout", "1", "hyprctl", "activewindow", "-j"])?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let coord = |k: &str, i: usize| v[k][i].as_i64().ok_or("Pencere geometrisi okunamadı");
    let x = coord("at", 0)? + coord("size", 0)? / 2;
    let y = coord("at", 1)? + 36;
    let h = coord("size", 1)? - 48;
    if !(64..=16384).contains(&h) {
        return Err("Geçersiz yükseklik".into());
    }
    let data = output(Command::new("timeout").args([
        "2",
        "grim",
        "-s",
        "1",
        "-g",
        &format!("{x},{y} 4x{h}"),
        "-t",
        "ppm",
        "-",
    ]))?;
    let start = data
        .len()
        .checked_sub(12 * h as usize)
        .ok_or("Eksik görüntü")?;
    let rows = data[start..]
        .chunks_exact(12)
        .map(|row| (row.iter().map(|n| *n as u32).sum::<u32>() / 12) as u8)
        .collect();
    Ok((v["address"].to_string(), rows))
}
fn track_scroll(area: &DrawingArea, state: &Rc<RefCell<Drawing>>) {
    let area = area.downgrade();
    let state = state.clone();
    let busy = Rc::new(std::cell::Cell::new(false));
    let previous = Rc::new(RefCell::new(None::<(String, Vec<u8>)>));
    glib::timeout_add_local(Duration::from_millis(240), move || {
        let Some(a) = area.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if !state.borrow().scroll_sync || state.borrow().lines.is_empty() {
            previous.take();
            return glib::ControlFlow::Continue;
        }
        if !busy.replace(true) {
            let busy = busy.clone();
            let state = state.clone();
            let previous = previous.clone();
            background(capture_strip, move |res| {
                busy.set(false);
                let Ok((win, strip)) = res else {
                    previous.take();
                    return;
                };
                let mut d = state.borrow_mut();
                if !d.scroll_sync || d.active {
                    return;
                }
                if let Some((last, prev)) = previous.take() {
                    if last == win {
                        let dy = displacement(&prev, &strip);
                        if dy != 0 {
                            for line in &mut d.lines {
                                for pt in &mut line.points {
                                    pt.1 += dy as f64
                                }
                            }
                            a.queue_draw()
                        }
                    }
                }
                previous.replace(Some((win, strip)));
            });
        }
        glib::ControlFlow::Continue
    });
}
pub fn overlay(app: &gtk::Application) {
    if !gtk4_layer_shell::is_supported() {
        eprintln!("Wayland katman desteği gerekli");
        return;
    }
    let path = glib::user_runtime_dir().join("boru-kopru/overlay.sock");
    let bind = || -> std::io::Result<UnixDatagram> {
        fs::create_dir_all(path.parent().unwrap())?;
        if path.exists() {
            let probe = UnixDatagram::unbound()?;
            if let Err(e) = probe.connect(&path) {
                if e.kind() == std::io::ErrorKind::ConnectionRefused {
                    fs::remove_file(&path)?
                }
            }
        }
        let sock = UnixDatagram::bind(&path)?;
        sock.set_nonblocking(true)?;
        Ok(sock)
    };
    let sock = match bind() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    let win = gtk::ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .build();
    win.init_layer_shell();
    win.set_layer(Layer::Overlay);
    win.set_namespace("boru-kopru-overlay");
    for edge in [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom] {
        win.set_anchor(edge, true)
    }
    let provider = gtk::CssProvider::new();
    provider.load_from_string("window.overlay {background: transparent;}");
    gtk::style_context_add_provider_for_display(
        &WidgetExt::display(&win),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    win.add_css_class("overlay");
    let state = Rc::new(RefCell::new(Drawing::default()));
    let a = area(&state, true);
    win.set_child(Some(&a));
    win.connect_map(|w| {
        if let Some(s) = w.surface() {
            s.set_input_region(&cairo::Region::create())
        }
    });
    win.present();
    track_scroll(&a, &state);
    let weak = win.downgrade();
    glib::timeout_add_local(Duration::from_millis(8), move || {
        let Some(w) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let mut buf = [0; 16384];
        let mut dirty = false;
        for _ in 0..128 {
            let Ok(n) = sock.recv(&mut buf) else { break };
            for line in buf[..n].split(|b| *b == b'\n') {
                if let Ok(m) = serde_json::from_slice::<Value>(line) {
                    if m["type"] == "close" {
                        w.close();
                        return glib::ControlFlow::Break;
                    }
                    if m["type"] == "set_mode" {
                        if let Some(s) = w.surface() {
                            let region = cairo::Region::create();
                            if m["click_through"] == false {
                                let _ = region.union_rectangle(&cairo::RectangleInt::new(
                                    0,
                                    0,
                                    a.width(),
                                    a.height(),
                                ));
                            }
                            s.set_input_region(&region)
                        }
                    }
                    state.borrow_mut().message(&m, a.width(), a.height());
                    dirty = true;
                }
            }
        }
        if dirty {
            a.queue_draw()
        }
        glib::ControlFlow::Continue
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follow_scroll() {
        let a: Vec<u8> = (0..180).map(|i| ((i * i + 31 * i) % 251) as u8).collect();
        let mut b = a.clone();
        b.rotate_left(17);
        assert_eq!(displacement(&a, &b), -17);
        assert_eq!(displacement(&b, &a), 17);
        assert_eq!(displacement(&a, &a), 0);
    }
    #[test]
    fn remote_pen() {
        let mut d = Drawing::default();
        d.message(&json!({"type":"stroke_start","x":0.25,"y":0.5}), 800, 600);
        assert_eq!(d.lines[0].points[0], (200., 300., 1.));
        d.message(&json!({"type":"undo"}), 800, 600);
        assert!(d.lines.is_empty());
    }
}
