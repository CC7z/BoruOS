//! Shared Börü OS v2.0 GTK4 UI helpers and headless utilities for all 14 boru-desktop applets.

use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Adjustment, Align, Box as GtkBox, Button, Justification, Label, ListBox, Orientation,
    PolicyType, Scale, ScrolledWindow, Stack, StackTransitionType, Widget,
};
use serde_json::Value;

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn xdg_config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
}

pub fn xdg_data_dir() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
}

pub fn xdg_runtime_dir() -> PathBuf {
    if let Some(d) = env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(d);
    }
    let uid = current_uid();
    PathBuf::from(format!("/run/user/{uid}"))
}

pub fn current_uid() -> u32 {
    if let Ok(status) = fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                if let Some(first) = rest.split_whitespace().next() {
                    if let Ok(uid) = first.parse::<u32>() {
                        return uid;
                    }
                }
            }
        }
    }
    1000
}

pub fn is_root() -> bool {
    current_uid() == 0
}

pub fn current_username() -> String {
    env::var("USER")
        .or_else(|_| env::var("LOGNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "boru".into())
}

pub fn which_exists(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    let path_var = env::var_os("PATH").unwrap_or_default();
    for dir in env::split_paths(&path_var) {
        if dir.join(program).is_file() {
            return true;
        }
    }
    false
}

pub fn run_cmd_status(program: &str, args: &[&str]) -> (i32, String, String) {
    match Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) => (
            out.status.code().unwrap_or(1),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        ),
        Err(e) => (127, String::new(), format!("{program}: {e}")),
    }
}

pub fn run_json_cmd(program: &str, args: &[&str]) -> Option<Value> {
    let (rc, out, _) = run_cmd_status(program, args);
    if rc != 0 {
        return None;
    }
    serde_json::from_str(out.trim()).ok()
}

pub fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, content).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// Safe POSIX-like shell word tokenizer that avoids invoking any external shell.
pub fn split_cmd_args(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                cur.push(ch);
            }
            continue;
        }
        if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => {
                    if let Some(&nxt) = chars.peek() {
                        if nxt == '"' || nxt == '\\' {
                            cur.push(chars.next().unwrap());
                        } else {
                            cur.push('\\');
                        }
                    } else {
                        cur.push('\\');
                    }
                }
                _ => cur.push(ch),
            }
            continue;
        }
        match ch {
            '\'' => in_single = true,
            '"' => in_double = true,
            '\\' => {
                if let Some(nxt) = chars.next() {
                    cur.push(nxt);
                }
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn format_rate(bytes_per_sec: f64) -> String {
    let b = bytes_per_sec.max(0.0);
    if b < 1024.0 {
        format!("{b:.0} B/s")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", b / 1024.0)
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB/s", b / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB/s", b / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn parse_hex_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return (f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0);
        }
    }
    (0.17, 0.19, 0.20)
}

pub fn set_active_theme_file(mode: &str) -> Result<(), String> {
    let clean = if mode.eq_ignore_ascii_case("dark") {
        "dark"
    } else {
        "light"
    };
    let user_file = xdg_config_dir().join("boru-os").join("theme");
    write_atomic(&user_file, &format!("{clean}\n"))?;
    let _ = run_cmd_status("boru-theme", &[clean]);
    Ok(())
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    let crc = crc32_ieee(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Pure safe Rust PNG writer (RGBA8, uncompressed zlib stored blocks — valid standard PNG, zero display required).
pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return Err("Geçersiz PNG piksel tamponu.".into());
    }
    let mut raw_scanlines = Vec::with_capacity(h * (1 + w * 4));
    for y in 0..h {
        raw_scanlines.push(0u8); // Filter type 0 (None)
        let row_start = y * w * 4;
        raw_scanlines.extend_from_slice(&rgba[row_start..row_start + w * 4]);
    }

    // Wrap raw scanlines in a valid zlib stream using uncompressed DEFLATE stored blocks
    let mut zlib = Vec::with_capacity(raw_scanlines.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut pos = 0usize;
    while pos < raw_scanlines.len() {
        let chunk_len = (raw_scanlines.len() - pos).min(65535);
        let is_last = pos + chunk_len >= raw_scanlines.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len_u16 = chunk_len as u16;
        let nlen_u16 = !len_u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&nlen_u16.to_le_bytes());
        zlib.extend_from_slice(&raw_scanlines[pos..pos + chunk_len]);
        pos += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw_scanlines).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 128);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // RGBA
    ihdr.push(0); // deflate
    ihdr.push(0); // filter
    ihdr.push(0); // no interlace
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write_cairo_surface_png(
    surf: &mut gtk4::cairo::ImageSurface,
    path: &Path,
) -> Result<(), String> {
    surf.flush();
    let w = surf.width() as u32;
    let h = surf.height() as u32;
    let stride = surf.stride() as usize;
    let data = surf.data().map_err(|e| e.to_string())?;
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..(h as usize) {
        for x in 0..(w as usize) {
            let si = y * stride + x * 4;
            let di = (y * (w as usize) + x) * 4;
            let b = data[si];
            let g = data[si + 1];
            let r = data[si + 2];
            let a = data[si + 3];
            rgba[di] = r;
            rgba[di + 1] = g;
            rgba[di + 2] = b;
            rgba[di + 3] = a;
        }
    }
    drop(data);
    write_rgba_png(path, w, h, &rgba)
}

// -------- GTK4 v2.0 Widget Builders --------

pub fn clear_box(b: &GtkBox) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

pub fn clear_listbox(lb: &ListBox) {
    while let Some(c) = lb.first_child() {
        lb.remove(&c);
    }
}

pub fn make_heading(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-heading");
    l.set_xalign(0.0);
    l.set_ellipsize(pango::EllipsizeMode::End);
    l
}

pub fn make_section(text: &str) -> Label {
    let l = Label::new(Some(&text.to_uppercase()));
    l.add_css_class("boru-section-label");
    l.set_xalign(0.0);
    l
}

pub fn make_muted(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-muted");
    l.add_css_class("boru-caption");
    l.set_xalign(0.0);
    l.set_wrap(true);
    l
}

pub fn make_badge(text: &str, level: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("boru-badge");
    match level {
        "ok" => l.add_css_class("boru-badge-ok"),
        "warn" => l.add_css_class("boru-badge-warn"),
        "danger" => l.add_css_class("boru-badge-danger"),
        "info" => l.add_css_class("boru-badge-info"),
        _ => {}
    }
    l.set_valign(Align::Center);
    l
}

pub fn make_btn(label: &str, style: &str) -> Button {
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

pub fn make_card(title: Option<&str>, tight: bool) -> (GtkBox, GtkBox) {
    let outer = GtkBox::new(Orientation::Vertical, 8);
    outer.add_css_class(if tight { "boru-card-tight" } else { "boru-card" });
    if let Some(t) = title.filter(|s| !s.is_empty()) {
        outer.append(&make_section(t));
    }
    let inner = GtkBox::new(Orientation::Vertical, 8);
    outer.append(&inner);
    (outer, inner)
}

pub fn make_metric_card(title: &str, initial_val: &str, subtext: &str) -> (GtkBox, Label, Label) {
    let card = GtkBox::new(Orientation::Vertical, 4);
    card.add_css_class("boru-card-tight");
    card.set_hexpand(true);

    card.append(&make_section(title));

    let val = Label::new(Some(initial_val));
    val.set_xalign(0.0);
    val.set_ellipsize(pango::EllipsizeMode::End);
    val.add_css_class("boru-display");
    val.add_css_class("boru-mono");
    card.append(&val);

    let sub = Label::new(Some(subtext));
    sub.set_xalign(0.0);
    sub.set_ellipsize(pango::EllipsizeMode::End);
    sub.add_css_class("boru-caption");
    sub.set_visible(!subtext.is_empty());
    card.append(&sub);

    (card, val, sub)
}

pub fn make_kv_row(key: &str, value: &str, mono_value: bool) -> GtkBox {
    let row = GtkBox::new(Orientation::Horizontal, 10);
    let k = Label::new(Some(key));
    k.set_xalign(0.0);
    k.set_hexpand(true);
    k.set_ellipsize(pango::EllipsizeMode::End);
    k.add_css_class("boru-muted");

    let v = Label::new(Some(value));
    v.set_xalign(1.0);
    v.set_selectable(true);
    v.set_ellipsize(pango::EllipsizeMode::Middle);
    if mono_value {
        v.add_css_class("boru-mono");
    }
    row.append(&k);
    row.append(&v);
    row
}

pub fn make_empty_state(title: &str, desc: &str) -> GtkBox {
    let b = GtkBox::new(Orientation::Vertical, 6);
    b.add_css_class("boru-empty-state");
    b.set_valign(Align::Center);
    b.set_halign(Align::Center);

    let t = make_heading(title);
    t.set_halign(Align::Center);
    let d = make_muted(desc);
    d.set_halign(Align::Center);
    d.set_justify(Justification::Center);
    b.append(&t);
    b.append(&d);
    b
}

pub fn make_knobless_slider(min: f64, max: f64, step: f64, val: f64) -> Scale {
    let adj = Adjustment::new(val.clamp(min, max), min, max, step, step * 2.0, 0.0);
    let sc = Scale::new(Orientation::Horizontal, Some(&adj));
    sc.set_draw_value(false);
    sc.set_hexpand(true);
    sc.set_valign(Align::Center);
    sc.set_size_request(150, -1);
    sc
}

pub fn wrap_scroll(widget: &impl IsA<Widget>) -> ScrolledWindow {
    let sc = ScrolledWindow::new();
    sc.set_policy(PolicyType::Never, PolicyType::Automatic);
    sc.set_hexpand(true);
    sc.set_vexpand(true);
    sc.set_child(Some(widget));
    sc
}

pub fn make_page_box() -> GtkBox {
    let b = GtkBox::new(Orientation::Vertical, 12);
    b.set_margin_start(18);
    b.set_margin_end(18);
    b.set_margin_top(16);
    b.set_margin_bottom(18);
    b
}

/// Compact v2.0 20px floating content sheet over the 82% translucent shell.
pub fn make_floating_sheet(child: &impl IsA<Widget>, padding: i32) -> GtkBox {
    let sheet = GtkBox::new(Orientation::Vertical, 0);
    sheet.add_css_class("boru-sheet");
    sheet.set_margin_start(10);
    sheet.set_hexpand(true);
    sheet.set_vexpand(true);
    if padding > 0 {
        child.set_margin_start(padding);
        child.set_margin_end(padding);
        child.set_margin_top(padding);
        child.set_margin_bottom(padding);
    }
    child.set_hexpand(true);
    child.set_vexpand(true);
    sheet.append(child);
    sheet
}

pub type RefreshSlot = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
pub type NavCallback = Rc<dyn Fn(&str)>;

/// Multi-tab v2.0 shell: translucent sidebar + connected active tab + 20px floating content sheet.
pub struct V2ShellLayout {
    pub root: GtkBox,
    pub stack: Stack,
    nav_buttons: Rc<RefCell<HashMap<String, Button>>>,
}

impl V2ShellLayout {
    pub fn new(
        nav_items: &[(&str, &str)],
        sidebar_title: &str,
        sidebar_subtitle: &str,
        sidebar_footer: Option<&Widget>,
        sidebar_width: i32,
        on_select: Option<NavCallback>,
    ) -> Self {
        let root = GtkBox::new(Orientation::Horizontal, 0);
        root.set_hexpand(true);
        root.set_vexpand(true);

        let sidebar = GtkBox::new(Orientation::Vertical, 6);
        sidebar.add_css_class("boru-sidebar");
        sidebar.set_size_request(sidebar_width, -1);
        sidebar.set_hexpand(false);
        sidebar.set_vexpand(true);

        if !sidebar_title.is_empty() || !sidebar_subtitle.is_empty() {
            let head = GtkBox::new(Orientation::Vertical, 2);
            head.set_margin_start(10);
            head.set_margin_end(14);
            head.set_margin_top(4);
            head.set_margin_bottom(10);
            if !sidebar_title.is_empty() {
                head.append(&make_heading(sidebar_title));
            }
            if !sidebar_subtitle.is_empty() {
                let sl = Label::new(Some(sidebar_subtitle));
                sl.set_xalign(0.0);
                sl.set_ellipsize(pango::EllipsizeMode::End);
                sl.add_css_class("boru-muted");
                sl.add_css_class("boru-caption");
                head.append(&sl);
            }
            sidebar.append(&head);
        }

        let stack = Stack::new();
        stack.set_transition_type(StackTransitionType::Crossfade);
        stack.set_transition_duration(180);
        stack.set_hexpand(true);
        stack.set_vexpand(true);

        let nav_buttons: Rc<RefCell<HashMap<String, Button>>> =
            Rc::new(RefCell::new(HashMap::new()));

        for (key, label) in nav_items {
            let btn = Button::with_label(label);
            btn.add_css_class("boru-nav-item");
            btn.set_hexpand(true);
            if let Some(lbl) = btn.child().and_then(|w| w.downcast::<Label>().ok()) {
                lbl.set_xalign(0.0);
                lbl.set_ellipsize(pango::EllipsizeMode::End);
            }
            let key_owned = (*key).to_string();
            let btns_ref = nav_buttons.clone();
            let stack_ref = stack.clone();
            let cb_ref = on_select.clone();
            btn.connect_clicked(move |_| {
                activate_nav(&stack_ref, &btns_ref, &key_owned);
                if let Some(cb) = &cb_ref {
                    cb(&key_owned);
                }
            });
            nav_buttons.borrow_mut().insert((*key).to_string(), btn.clone());
            sidebar.append(&btn);
        }

        let spacer = GtkBox::new(Orientation::Vertical, 0);
        spacer.set_vexpand(true);
        sidebar.append(&spacer);

        if let Some(footer) = sidebar_footer {
            footer.set_margin_end(10);
            footer.set_margin_bottom(6);
            sidebar.append(footer);
        }

        let sheet = GtkBox::new(Orientation::Vertical, 0);
        sheet.add_css_class("boru-sheet");
        sheet.set_hexpand(true);
        sheet.set_vexpand(true);
        sheet.append(&stack);

        root.append(&sidebar);
        root.append(&sheet);

        Self {
            root,
            stack,
            nav_buttons,
        }
    }

    pub fn set_active(&self, key: &str) {
        activate_nav(&self.stack, &self.nav_buttons, key);
    }
}

fn activate_nav(stack: &Stack, nav_buttons: &Rc<RefCell<HashMap<String, Button>>>, key: &str) {
    if stack.child_by_name(key).is_some() {
        stack.set_visible_child_name(key);
    }
    for (k, btn) in nav_buttons.borrow().iter() {
        if k == key {
            btn.add_css_class("boru-nav-item-active");
        } else {
            btn.remove_css_class("boru-nav-item-active");
        }
    }
}

pub fn spawn_bg<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = mpsc::channel::<T>();
    thread::spawn(move || {
        let _ = tx.send(work());
    });
    let done_opt = RefCell::new(Some(done));
    glib::timeout_add_local(Duration::from_millis(35), move || match rx.try_recv() {
        Ok(res) => {
            if let Some(cb) = done_opt.borrow_mut().take() {
                cb(res);
            }
            glib::ControlFlow::Break
        }
        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
    });
}
