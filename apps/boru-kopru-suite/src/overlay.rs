//! `boru-kopru-overlay` — Transparent live drawing overlay using runtime `dlopen` of
//! `libgtk4-layer-shell.so.0` + `boru-wf-ipc focused-view` smart scroll tracking.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CString};
use std::fs;
use std::mem::{self, size_of};
use std::os::unix::net::UnixDatagram;
use std::process::{Command, ExitCode, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use gtk4::cairo::{self, Operator, RectangleInt, Region};
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Application, CssProvider, DrawingArea, EventControllerScroll, EventControllerScrollFlags,
    Window,
};
use serde_json::Value;

use crate::common::{overlay_sock_path, runtime_dir, which_program};

const GTK_LAYER_SHELL_LAYER_OVERLAY: c_int = 3;
const GTK_LAYER_SHELL_EDGE_LEFT: c_int = 0;
const GTK_LAYER_SHELL_EDGE_RIGHT: c_int = 1;
const GTK_LAYER_SHELL_EDGE_TOP: c_int = 2;
const GTK_LAYER_SHELL_EDGE_BOTTOM: c_int = 3;
const GTK_LAYER_SHELL_KEYBOARD_MODE_NONE: c_int = 0;

type FnInitForWindow = extern "C" fn(*mut c_void);
type FnSetLayer = extern "C" fn(*mut c_void, c_int);
type FnSetNamespace = extern "C" fn(*mut c_void, *const c_char);
type FnSetExclusiveZone = extern "C" fn(*mut c_void, c_int);
type FnSetAnchor = extern "C" fn(*mut c_void, c_int, c_int);
type FnSetKeyboardMode = extern "C" fn(*mut c_void, c_int);

/// Runtime-loaded `libgtk4-layer-shell.so.0` symbol table (zero compile-time C headers needed).
#[derive(Clone, Copy)]
struct LayerShellLib {
    init_for_window: FnInitForWindow,
    set_layer: FnSetLayer,
    set_namespace: FnSetNamespace,
    set_exclusive_zone: FnSetExclusiveZone,
    set_anchor: FnSetAnchor,
    set_keyboard_mode: FnSetKeyboardMode,
}

impl LayerShellLib {
    fn load() -> Result<Self, String> {
        let lib_name = CString::new("libgtk4-layer-shell.so.0")
            .map_err(|e| format!("CString hatası: {e}"))?;
        let sym_names = [
            CString::new("gtk_layer_init_for_window").unwrap(),
            CString::new("gtk_layer_set_layer").unwrap(),
            CString::new("gtk_layer_set_namespace").unwrap(),
            CString::new("gtk_layer_set_exclusive_zone").unwrap(),
            CString::new("gtk_layer_set_anchor").unwrap(),
            CString::new("gtk_layer_set_keyboard_mode").unwrap(),
        ];

        // SAFETY: Loads `libgtk4-layer-shell.so.0` once for the process lifetime and resolves
        // standard C ABI symbols defined by gtk4-layer-shell.
        unsafe {
            let handle = libc::dlopen(lib_name.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
            if handle.is_null() {
                return Err(
                    "libgtk4-layer-shell.so.0 yüklenemedi (Arch/Börü OS üzerinde gtk4-layer-shell gereklidir)"
                        .into(),
                );
            }
            let mut ptrs = [std::ptr::null_mut::<c_void>(); 6];
            for (slot, name) in ptrs.iter_mut().zip(sym_names.iter()) {
                let p = libc::dlsym(handle, name.as_ptr());
                if p.is_null() {
                    return Err(format!(
                        "libgtk4-layer-shell.so.0 içinde sembol bulunamadı: {}",
                        name.to_string_lossy()
                    ));
                }
                *slot = p;
            }
            Ok(Self {
                init_for_window: mem::transmute::<*mut c_void, FnInitForWindow>(ptrs[0]),
                set_layer: mem::transmute::<*mut c_void, FnSetLayer>(ptrs[1]),
                set_namespace: mem::transmute::<*mut c_void, FnSetNamespace>(ptrs[2]),
                set_exclusive_zone: mem::transmute::<*mut c_void, FnSetExclusiveZone>(ptrs[3]),
                set_anchor: mem::transmute::<*mut c_void, FnSetAnchor>(ptrs[4]),
                set_keyboard_mode: mem::transmute::<*mut c_void, FnSetKeyboardMode>(ptrs[5]),
            })
        }
    }

    fn configure_overlay(&self, window: &Window) {
        let Ok(ns) = CString::new("boru-kopru-overlay") else {
            return;
        };
        let raw_win: *mut c_void = window.as_ptr().cast::<c_void>();
        // `raw_win` is a live `GtkWindow*` and all C symbols were verified non-null in `load()`.
        (self.init_for_window)(raw_win);
        (self.set_layer)(raw_win, GTK_LAYER_SHELL_LAYER_OVERLAY);
        (self.set_namespace)(raw_win, ns.as_ptr());
        (self.set_exclusive_zone)(raw_win, -1);
        for edge in [
            GTK_LAYER_SHELL_EDGE_TOP,
            GTK_LAYER_SHELL_EDGE_BOTTOM,
            GTK_LAYER_SHELL_EDGE_LEFT,
            GTK_LAYER_SHELL_EDGE_RIGHT,
        ] {
            (self.set_anchor)(raw_win, edge, 1);
        }
        (self.set_keyboard_mode)(raw_win, GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusedView {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn parse_focused_view_json(raw: &str) -> Option<FocusedView> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let x = v.get("x")?.as_i64()? as i32;
    let y = v.get("y")?.as_i64()? as i32;
    let width = v.get("width")?.as_i64()? as i32;
    let height = v.get("height")?.as_i64()? as i32;
    Some(FocusedView {
        x,
        y,
        width,
        height,
    })
}

pub fn query_focused_view() -> Option<FocusedView> {
    which_program("boru-wf-ipc")?;
    let out = Command::new("boru-wf-ipc")
        .arg("focused-view")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_focused_view_json(&String::from_utf8_lossy(&out.stdout))
}

/// Decode binary P6 PPM strip into 1D vertical luminance samples per row.
pub fn parse_ppm_vertical_luma(raw: &[u8]) -> Vec<u8> {
    if !raw.starts_with(b"P6") {
        return Vec::new();
    }
    let n = raw.len();
    let mut idx = 2usize;
    let mut tokens: Vec<&[u8]> = Vec::with_capacity(3);
    while tokens.len() < 3 && idx < n {
        while idx < n && matches!(raw[idx], b' ' | b'\t' | b'\r' | b'\n') {
            idx += 1;
        }
        if idx < n && raw[idx] == b'#' {
            while idx < n && raw[idx] != b'\n' {
                idx += 1;
            }
            continue;
        }
        let start = idx;
        while idx < n && !matches!(raw[idx], b' ' | b'\t' | b'\r' | b'\n') {
            idx += 1;
        }
        if idx > start {
            tokens.push(&raw[start..idx]);
        }
    }
    if idx < n && matches!(raw[idx], b' ' | b'\t' | b'\r' | b'\n') {
        idx += 1;
    }
    if tokens.len() < 3 {
        return Vec::new();
    }
    let Ok(w) = std::str::from_utf8(tokens[0]).unwrap_or("").parse::<usize>() else {
        return Vec::new();
    };
    let Ok(h) = std::str::from_utf8(tokens[1]).unwrap_or("").parse::<usize>() else {
        return Vec::new();
    };
    if w == 0 || h == 0 || idx.saturating_add(w.saturating_mul(h).saturating_mul(3)) > n {
        return Vec::new();
    }

    let mut luma = Vec::with_capacity(h);
    let mut pos = idx;
    for _y in 0..h {
        let mut acc: usize = 0;
        for _x in 0..w {
            let r = raw[pos] as usize;
            let g = raw[pos + 1] as usize;
            let b = raw[pos + 2] as usize;
            acc += (r * 3 + g * 6 + b) / 10;
            pos += 3;
        }
        luma.push((acc / w) as u8);
    }
    luma
}

/// Estimate vertical pixel displacement `dy` of on-screen content via SAD correlation.
///
/// - `dy < 0` when content scrolled UP (user scrolled down; drawings move up by `|dy|`)
/// - `dy > 0` when content scrolled DOWN (user scrolled up; drawings move down by `dy`)
/// - `0` when stationary or uncertain.
pub fn estimate_vertical_scroll_delta(prev_luma: &[u8], curr_luma: &[u8], max_shift: usize) -> i32 {
    let n = prev_luma.len().min(curr_luma.len());
    if n < 32 {
        return 0;
    }
    let zero_sad = prev_luma[..n]
        .iter()
        .zip(&curr_luma[..n])
        .map(|(&a, &b)| (a as i32 - b as i32).abs() as f64)
        .sum::<f64>()
        / n as f64;
    if zero_sad < 1.5 {
        return 0;
    }

    let limit = max_shift.min(n / 2) as i32;
    let mut best_dy = 0i32;
    let mut best_sad = zero_sad;

    let mut dy = -limit;
    while dy <= limit {
        if dy != 0 {
            let abs_dy = dy.unsigned_abs() as usize;
            let overlap = n.saturating_sub(abs_dy);
            if overlap >= 24 {
                let p_start = if dy < 0 { abs_dy } else { 0 };
                let c_start = if dy > 0 { abs_dy } else { 0 };
                let sad = prev_luma[p_start..p_start + overlap]
                    .iter()
                    .zip(&curr_luma[c_start..c_start + overlap])
                    .map(|(&a, &b)| (a as i32 - b as i32).abs() as f64)
                    .sum::<f64>()
                    / overlap as f64;
                if sad < best_sad {
                    best_sad = sad;
                    best_dy = dy;
                }
            }
        }
        dy += 2;
    }

    if best_sad < zero_sad * 0.55 && best_sad < 12.0 {
        best_dy
    } else {
        0
    }
}

/// Capture a lightweight 4px-wide center column strip of the Wayfire focused window.
pub fn capture_active_window_strip() -> Vec<u8> {
    if which_program("grim").is_none() {
        return Vec::new();
    }
    let Some(win) = query_focused_view() else {
        return Vec::new();
    };
    if win.width < 40 || win.height < 80 {
        return Vec::new();
    }
    let cx = win.x + win.width / 2;
    let cy = win.y + 36;
    let ch = (win.height - 48).max(40);
    let geom = format!("{cx},{cy} 4x{ch}");
    let Ok(out) = Command::new("grim")
        .args(["-g", &geom, "-t", "ppm", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if out.status.success() {
        parse_ppm_vertical_luma(&out.stdout)
    } else {
        Vec::new()
    }
}

#[derive(Clone, Debug)]
struct Stroke {
    color: (f64, f64, f64),
    width: f64,
    eraser: bool,
    points: Vec<(f64, f64, f64)>,
}

fn parse_hex_rgb(raw: &str) -> (f64, f64, f64) {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        ) {
            return (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
        }
    }
    (0xC8 as f64 / 255.0, 0x4B as f64 / 255.0, 0x31 as f64 / 255.0)
}

struct OverlayState {
    strokes: Vec<Stroke>,
    active_stroke: Option<usize>,
    hover_pos: Option<(f64, f64)>,
    click_through: bool,
    scroll_sync: bool,
    brush_scale: f64,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            strokes: Vec::new(),
            active_stroke: None,
            hover_pos: None,
            click_through: true,
            scroll_sync: true,
            brush_scale: 1.0,
        }
    }
}

fn apply_input_region(window: &Window, click_through: bool) {
    let Some(surface) = window.surface() else {
        return;
    };
    if click_through {
        surface.set_input_region(&Region::create());
    } else {
        let w = window.width().max(1);
        let h = window.height().max(1);
        let full = Region::create_rectangle(&RectangleInt::new(0, 0, w, h));
        surface.set_input_region(&full);
    }
}

fn draw_overlay(cr: &cairo::Context, state: &OverlayState) {
    cr.set_operator(Operator::Source);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.0);
    let _ = cr.paint();
    cr.set_operator(Operator::Over);

    for st in &state.strokes {
        if st.points.len() < 2 {
            continue;
        }
        if st.eraser {
            cr.set_operator(Operator::Clear);
            cr.set_line_width(st.width * 2.5);
        } else {
            cr.set_operator(Operator::Over);
            cr.set_source_rgba(st.color.0, st.color.1, st.color.2, 0.96);
        }
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        for pair in st.points.windows(2) {
            let (x0, y0, _) = pair[0];
            let (x1, y1, p1) = pair[1];
            if !st.eraser {
                cr.set_line_width((st.width * (0.45 + 1.1 * p1)).max(1.5));
            }
            cr.move_to(x0, y0);
            cr.line_to(x1, y1);
            let _ = cr.stroke();
        }
    }

    if let Some((hx, hy)) = state.hover_pos {
        cr.set_operator(Operator::Over);
        cr.set_source_rgba(0.83, 0.61, 0.21, 0.9);
        cr.set_line_width(1.5);
        cr.arc(hx, hy, 6.0, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
    }
}

const EV_REL: u16 = 0x02;
const REL_WHEEL: u16 = 0x08;
const REL_WHEEL_HI_RES: u16 = 0x0b;

const fn eviocgbit(ev: u8, len: usize) -> libc::Ioctl {
    ((2u32 << 30) | ((b'E' as u32) << 8) | (0x20u32 + ev as u32) | (((len as u32) & 0x3fff) << 16))
        as libc::Ioctl
}

fn spawn_evdev_wheel_watcher(
    scroll_sync_flag: Arc<AtomicBool>,
    click_through_flag: Arc<AtomicBool>,
    has_strokes_flag: Arc<AtomicBool>,
    prev_strip: Arc<Mutex<Vec<u8>>>,
    on_shift: Arc<dyn Fn(i32) + Send + Sync>,
) {
    thread::spawn(move || {
        let Ok(entries) = fs::read_dir("/dev/input") else {
            return;
        };
        let mut fds: Vec<libc::c_int> = Vec::new();
        // SAFETY: Opens read-only `/dev/input/event*` descriptors, queries capability bits via
        // `EVIOCGBIT`, polls them with `libc::poll`, reads `libc::input_event`, and closes on exit.
        unsafe {
            for ent in entries.flatten() {
                let fname = ent.file_name();
                if !fname.to_string_lossy().starts_with("event") {
                    continue;
                }
                let Ok(cpath) = CString::new(ent.path().to_string_lossy().as_bytes()) else {
                    continue;
                };
                let fd = libc::open(cpath.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK);
                if fd < 0 {
                    continue;
                }
                let mut rel_bits = [0u8; 8];
                let ok = libc::ioctl(
                    fd,
                    eviocgbit(EV_REL as u8, rel_bits.len()),
                    rel_bits.as_mut_ptr(),
                ) >= 0;
                let has_wheel = ok
                    && (rel_bits[(REL_WHEEL as usize) / 8] & (1 << ((REL_WHEEL as usize) % 8)))
                        != 0;
                if has_wheel {
                    fds.push(fd);
                } else {
                    libc::close(fd);
                }
            }
            if fds.is_empty() {
                return;
            }
            *prev_strip.lock().unwrap_or_else(|e| e.into_inner()) = capture_active_window_strip();

            let mut pollfds: Vec<libc::pollfd> = fds
                .iter()
                .map(|&fd| libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                })
                .collect();

            loop {
                let n = libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, 1000);
                if n <= 0 {
                    continue;
                }
                let mut scrolled = false;
                let mut ev: libc::input_event = mem::zeroed();
                for pfd in &mut pollfds {
                    if (pfd.revents & libc::POLLIN) == 0 {
                        continue;
                    }
                    loop {
                        let r = libc::read(
                            pfd.fd,
                            (&mut ev as *mut libc::input_event).cast::<libc::c_void>(),
                            size_of::<libc::input_event>(),
                        );
                        if r != size_of::<libc::input_event>() as isize {
                            break;
                        }
                        if ev.type_ == EV_REL
                            && (ev.code == REL_WHEEL || ev.code == REL_WHEEL_HI_RES)
                        {
                            scrolled = true;
                        }
                    }
                }

                if scrolled
                    && scroll_sync_flag.load(Ordering::Relaxed)
                    && click_through_flag.load(Ordering::Relaxed)
                    && has_strokes_flag.load(Ordering::Relaxed)
                {
                    thread::sleep(Duration::from_millis(50));
                    let cur = capture_active_window_strip();
                    if !cur.is_empty() {
                        let dy = {
                            let mut prev = prev_strip.lock().unwrap_or_else(|e| e.into_inner());
                            let d = if !prev.is_empty() {
                                estimate_vertical_scroll_delta(&prev, &cur, 360)
                            } else {
                                0
                            };
                            *prev = cur;
                            d
                        };
                        if dy != 0 {
                            on_shift(dy);
                        }
                    }
                }
            }
        }
    });
}

fn launch_overlay() -> ExitCode {
    let layer_shell = match LayerShellLib::load() {
        Ok(lib) => lib,
        Err(e) => {
            eprintln!("[boru-kopru-overlay] Hata: {e}");
            return ExitCode::FAILURE;
        }
    };

    let rdir = runtime_dir();
    let _ = fs::create_dir_all(&rdir);
    let sock_path = overlay_sock_path();
    if sock_path.exists() {
        let _ = fs::remove_file(&sock_path);
    }

    let app = Application::builder()
        .application_id("org.boruos.kopru.overlay")
        .build();

    app.connect_activate(move |a| {
        let window = Window::builder()
            .application(a)
            .title("BörüKöprü Çizim Katmanı")
            .build();

        layer_shell.configure_overlay(&window);

        let provider = CssProvider::new();
        provider.load_from_string(
            "window, drawingarea { background-color: transparent; background-image: none; border: none; }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let state = Rc::new(RefCell::new(OverlayState::default()));
        let click_through_flag = Arc::new(AtomicBool::new(true));
        let scroll_sync_flag = Arc::new(AtomicBool::new(true));
        let has_strokes_flag = Arc::new(AtomicBool::new(false));
        let prev_strip = Arc::new(Mutex::new(Vec::<u8>::new()));

        let da = DrawingArea::new();
        da.set_hexpand(true);
        da.set_vexpand(true);
        {
            let st = state.clone();
            da.set_draw_func(move |_area, cr, _w, _h| {
                draw_overlay(cr, &st.borrow());
            });
        }

        let scroll_ctrl = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
        {
            let st = state.clone();
            let da_c = da.clone();
            scroll_ctrl.connect_scroll(move |_ctrl, _dx, dy| {
                let mut s = st.borrow_mut();
                if !s.click_through {
                    let shift = (-dy * 32.0).round();
                    for stroke in &mut s.strokes {
                        for pt in &mut stroke.points {
                            pt.1 += shift;
                        }
                    }
                    da_c.queue_draw();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
        }
        da.add_controller(scroll_ctrl);
        window.set_child(Some(&da));

        {
            let st = state.clone();
            window.connect_realize(move |w| {
                apply_input_region(w, st.borrow().click_through);
            });
        }

        // Message channel drained on GTK main loop with zero idle polling
        let (msg_tx, msg_rx) = std::sync::mpsc::channel::<Value>();
        let rx_rc = Rc::new(RefCell::new(msg_rx));
        let drain_fn: Rc<dyn Fn()> = {
            let st = state.clone();
            let da_c = da.clone();
            let win_c = window.clone();
            let ct_flag = click_through_flag.clone();
            let ss_flag = scroll_sync_flag.clone();
            let hs_flag = has_strokes_flag.clone();
            let ps_arc = prev_strip.clone();
            let rx_c = rx_rc.clone();
            Rc::new(move || {
                while let Ok(msg) = rx_c.borrow().try_recv() {
                    let mtype = msg.get("type").and_then(Value::as_str).unwrap_or("");
                    let w = da_c.width().max(1) as f64;
                    let h = da_c.height().max(1) as f64;
                    let mut s = st.borrow_mut();
                    match mtype {
                        "stroke_start" => {
                            let x = msg.get("x").and_then(Value::as_f64).unwrap_or(0.5) * w;
                            let y = msg.get("y").and_then(Value::as_f64).unwrap_or(0.5) * h;
                            let pr = msg.get("pressure").and_then(Value::as_f64).unwrap_or(0.5);
                            let color =
                                parse_hex_rgb(msg.get("color").and_then(Value::as_str).unwrap_or("#C84B31"));
                            let width = msg.get("width").and_then(Value::as_f64).unwrap_or(4.0)
                                * s.brush_scale;
                            let eraser = msg.get("eraser").and_then(Value::as_bool).unwrap_or(false);
                            s.strokes.push(Stroke {
                                color,
                                width,
                                eraser,
                                points: vec![(x, y, pr)],
                            });
                            s.active_stroke = Some(s.strokes.len() - 1);
                            hs_flag.store(true, Ordering::Relaxed);
                            if s.scroll_sync
                                && ps_arc.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
                            {
                                let ps2 = ps_arc.clone();
                                thread::spawn(move || {
                                    let strip = capture_active_window_strip();
                                    *ps2.lock().unwrap_or_else(|e| e.into_inner()) = strip;
                                });
                            }
                        }
                        "stroke_point" => {
                            if let Some(idx) = s.active_stroke {
                                if let Some(stroke) = s.strokes.get_mut(idx) {
                                    let x = msg.get("x").and_then(Value::as_f64).unwrap_or(0.5) * w;
                                    let y = msg.get("y").and_then(Value::as_f64).unwrap_or(0.5) * h;
                                    let pr =
                                        msg.get("pressure").and_then(Value::as_f64).unwrap_or(0.5);
                                    stroke.points.push((x, y, pr));
                                }
                            }
                        }
                        "stroke_end" => {
                            s.active_stroke = None;
                        }
                        "hover" => {
                            let x = msg.get("x").and_then(Value::as_f64).unwrap_or(0.5) * w;
                            let y = msg.get("y").and_then(Value::as_f64).unwrap_or(0.5) * h;
                            s.hover_pos = Some((x, y));
                        }
                        "clear" => {
                            s.strokes.clear();
                            s.active_stroke = None;
                            hs_flag.store(false, Ordering::Relaxed);
                        }
                        "undo" => {
                            s.strokes.pop();
                            s.active_stroke = None;
                            hs_flag.store(!s.strokes.is_empty(), Ordering::Relaxed);
                        }
                        "set_mode" => {
                            s.click_through = msg
                                .get("click_through")
                                .and_then(Value::as_bool)
                                .unwrap_or(true);
                            ct_flag.store(s.click_through, Ordering::Relaxed);
                            apply_input_region(&win_c, s.click_through);
                        }
                        "set_scroll_sync" => {
                            s.scroll_sync =
                                msg.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                            ss_flag.store(s.scroll_sync, Ordering::Relaxed);
                        }
                        "shift_y" => {
                            let dy = msg.get("dy").and_then(Value::as_i64).unwrap_or(0) as f64;
                            for stroke in &mut s.strokes {
                                for pt in &mut stroke.points {
                                    pt.1 += dy;
                                }
                            }
                        }
                        _ => {}
                    }
                    da_c.queue_draw();
                }
            })
        };

        // Periodic lightweight drain for messages pushed from background threads
        {
            let drain_tick = drain_fn.clone();
            glib::timeout_add_local(Duration::from_millis(16), move || {
                drain_tick();
                glib::ControlFlow::Continue
            });
        }

        // Unix datagram socket listener
        let sp = sock_path.clone();
        let tx_sock = msg_tx.clone();
        thread::spawn(move || {
            let Ok(sock) = UnixDatagram::bind(&sp) else {
                return;
            };
            let mut buf = vec![0u8; 16384];
            while let Ok(n) = sock.recv(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]);
                for line in text.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(msg) = serde_json::from_str::<Value>(trimmed) {
                        if tx_sock.send(msg).is_err() {
                            return;
                        }
                    }
                }
            }
        });

        // Evdev wheel watcher for smart scroll sync
        let tx_scroll = msg_tx;
        spawn_evdev_wheel_watcher(
            scroll_sync_flag,
            click_through_flag,
            has_strokes_flag,
            prev_strip,
            Arc::new(move |dy| {
                let _ = tx_scroll.send(serde_json::json!({"type": "shift_y", "dy": dy}));
            }),
        );

        window.present();
    });

    let code = app.run_with_args::<&str>(&[]);
    if code == glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub fn run_self_check() -> Result<(), String> {
    let prev: Vec<u8> = (0..200).map(|i| (((i * 7) % 180) + 20) as u8).collect();
    if estimate_vertical_scroll_delta(&prev, &prev, 360) != 0 {
        return Err("Sabit ekran için dy=0 bekleniyordu".into());
    }
    let curr_down: Vec<u8> = (0..200).map(|i| prev[(i + 24).min(199)]).collect();
    let dy_down = estimate_vertical_scroll_delta(&prev, &curr_down, 360);
    if !(-28..=-20).contains(&dy_down) {
        return Err(format!("Beklenen ~-24, ölçülen {dy_down}"));
    }
    let curr_up: Vec<u8> = (0usize..200).map(|i| prev[i.saturating_sub(24)]).collect();
    let dy_up = estimate_vertical_scroll_delta(&prev, &curr_up, 360);
    if !(20..=28).contains(&dy_up) {
        return Err(format!("Beklenen ~+24, ölçülen {dy_up}"));
    }
    let ppm = b"P6\n2 2\n255\n\xff\xff\xff\xff\xff\xff\x00\x00\x00\x00\x00\x00";
    let luma = parse_ppm_vertical_luma(ppm);
    if luma.len() != 2 || luma[0] <= 200 || luma[1] != 0 {
        return Err(format!("PPM P6 luma ayrıştırma hatalı: {luma:?}"));
    }
    let fv = parse_focused_view_json(r#"{"x":10,"y":20,"width":1200,"height":800}"#)
        .ok_or_else(|| "focused-view JSON ayrıştırılamadı".to_string())?;
    if fv.width != 1200 || fv.height != 800 {
        return Err("focused-view boyutları uyuşmuyor".into());
    }
    let layer_status = if LayerShellLib::load().is_ok() {
        "libgtk4-layer-shell.so.0 hazır"
    } else {
        "libgtk4-layer-shell.so.0 çalışma zamanında bağlanacak"
    };
    println!("[boru-kopru-overlay] self-check OK ({layer_status})");
    Ok(())
}

pub fn print_help() {
    println!(
        "boru-kopru-overlay — BörüKöprü v2.0 Canlı Ekran Üzeri Çizim Katmanı (Rust + GTK4 + dlopen LayerShell)\n\
         \n\
         Kullanım:\n\
           boru-kopru-overlay          Şeffaf canlı çizim katmanını başlatır\n\
           boru-kopru-overlay --check  Akıllı kaydırma takip algoritması ve PPM duman testi\n\
           boru-kopru-overlay --help   Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut check = false;
    for arg in args {
        match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                check = true;
            }
            other => {
                eprintln!("[boru-kopru-overlay] Bilinmeyen argüman: {other}");
                print_help();
                return ExitCode::FAILURE;
            }
        }
    }

    if check {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-kopru-overlay] self-check HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }

    launch_overlay()
}
