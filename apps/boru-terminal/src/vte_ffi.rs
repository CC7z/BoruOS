//! Safe Rust wrapper around the C11 libvte-2.91-gtk4 bridge.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int, c_long, c_void};
use std::ptr;

use gtk4::glib::translate::from_glib_none;
use gtk4::prelude::*;
use gtk4::Widget;

use crate::profiles::{CursorShape, VteThemeColors};

type SpawnedCb = extern "C" fn(c_int, *const c_char, *mut c_void);
type TitleCb = extern "C" fn(*mut c_void);
type ExitCb = extern "C" fn(c_int, *mut c_void);
type DestroyCb = extern "C" fn(*mut c_void);

extern "C" {
    fn boru_vte_new() -> *mut c_void;
    fn boru_vte_set_font(w: *mut c_void, family: *const c_char, size_pt: c_double);
    fn boru_vte_set_colors(
        w: *mut c_void,
        fg_hex: *const c_char,
        bg_hex: *const c_char,
        bg_alpha: c_double,
        cursor_hex: *const c_char,
        palette16: *const *const c_char,
    );
    fn boru_vte_set_cursor_shape(w: *mut c_void, shape_idx: c_int);
    fn boru_vte_set_scrollback(w: *mut c_void, lines: c_long);
    fn boru_vte_spawn_async(
        w: *mut c_void,
        cwd: *const c_char,
        argv: *const *const c_char,
        envv: *const *const c_char,
        on_spawned: SpawnedCb,
        destroy: DestroyCb,
        user_data: *mut c_void,
    );
    fn boru_vte_feed_child(w: *mut c_void, data: *const c_char, len: usize);
    fn boru_vte_copy(w: *mut c_void);
    fn boru_vte_paste(w: *mut c_void);
    fn boru_vte_reset(w: *mut c_void, clear_history: c_int);
    fn boru_vte_get_title(w: *mut c_void) -> *mut c_char;
    fn boru_vte_get_cwd_uri(w: *mut c_void) -> *mut c_char;
    fn boru_vte_free_str(s: *mut c_char);
    fn boru_vte_search_set_pattern(
        w: *mut c_void,
        pattern: *const c_char,
        case_sensitive: c_int,
    ) -> c_int;
    fn boru_vte_search_find_prev(w: *mut c_void) -> c_int;
    fn boru_vte_search_find_next(w: *mut c_void) -> c_int;
    fn boru_vte_setup_url_matches(w: *mut c_void);
    fn boru_vte_check_link_at(w: *mut c_void, x: c_double, y: c_double) -> *mut c_char;
    fn boru_vte_connect_title_changed(
        w: *mut c_void,
        cb: TitleCb,
        destroy: DestroyCb,
        user_data: *mut c_void,
    );
    fn boru_vte_connect_child_exited(
        w: *mut c_void,
        cb: ExitCb,
        destroy: DestroyCb,
        user_data: *mut c_void,
    );
}

#[derive(Clone)]
pub struct VteTerminalWidget {
    widget: Widget,
}

impl VteTerminalWidget {
    pub fn new() -> Self {
        let raw = unsafe { boru_vte_new() };
        assert!(!raw.is_null(), "VteTerminal oluşturulamadı");
        let widget: Widget = unsafe { from_glib_none(raw as *mut gtk4::ffi::GtkWidget) };
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        Self { widget }
    }

    pub fn widget(&self) -> &Widget {
        &self.widget
    }

    fn raw_ptr(&self) -> *mut c_void {
        self.widget.as_ptr() as *mut c_void
    }

    pub fn set_font(&self, family: &str, size_pt: f64) {
        let Ok(c_fam) = CString::new(family) else {
            return;
        };
        unsafe { boru_vte_set_font(self.raw_ptr(), c_fam.as_ptr(), size_pt) };
    }

    pub fn set_colors(&self, colors: &VteThemeColors, bg_alpha: f64) {
        let Ok(fg) = CString::new(colors.fg) else {
            return;
        };
        let Ok(bg) = CString::new(colors.bg) else {
            return;
        };
        let Ok(cur) = CString::new(colors.cursor) else {
            return;
        };
        let mut pal_owned: Vec<CString> = Vec::with_capacity(16);
        for hex in colors.palette {
            pal_owned.push(CString::new(hex).unwrap_or_else(|_| CString::new("#F2E6D8").unwrap()));
        }
        let pal_ptrs: Vec<*const c_char> = pal_owned.iter().map(|s| s.as_ptr()).collect();
        unsafe {
            boru_vte_set_colors(
                self.raw_ptr(),
                fg.as_ptr(),
                bg.as_ptr(),
                bg_alpha,
                cur.as_ptr(),
                pal_ptrs.as_ptr(),
            );
        }
    }

    pub fn set_cursor_shape(&self, shape: CursorShape) {
        unsafe { boru_vte_set_cursor_shape(self.raw_ptr(), shape as c_int) };
    }

    pub fn set_scrollback(&self, lines: i64) {
        unsafe { boru_vte_set_scrollback(self.raw_ptr(), lines as c_long) };
    }

    pub fn spawn_async<F>(&self, cwd: Option<&str>, argv: &[String], envv: &[String], on_spawned: F)
    where
        F: Fn(i32, Option<&str>) + 'static,
    {
        let c_cwd = cwd.and_then(|s| CString::new(s).ok());
        let c_argv: Vec<CString> = argv
            .iter()
            .filter_map(|s| CString::new(s.as_str()).ok())
            .collect();
        let mut argv_ptrs: Vec<*const c_char> = c_argv.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(ptr::null());

        let c_envv: Vec<CString> = envv
            .iter()
            .filter_map(|s| CString::new(s.as_str()).ok())
            .collect();
        let mut envv_ptrs: Vec<*const c_char> = c_envv.iter().map(|s| s.as_ptr()).collect();
        envv_ptrs.push(ptr::null());

        let boxed: Box<Box<dyn Fn(i32, Option<&str>)>> = Box::new(Box::new(on_spawned));
        let user_data = Box::into_raw(boxed) as *mut c_void;

        extern "C" fn spawned_trampoline(pid: c_int, err: *const c_char, data: *mut c_void) {
            if data.is_null() {
                return;
            }
            let cb = unsafe { &*(data as *const Box<dyn Fn(i32, Option<&str>)>) };
            let err_opt = if err.is_null() {
                None
            } else {
                unsafe { CStr::from_ptr(err).to_str().ok() }
            };
            cb(pid as i32, err_opt);
        }

        extern "C" fn destroy_spawn(data: *mut c_void) {
            if !data.is_null() {
                unsafe {
                    drop(Box::from_raw(data as *mut Box<dyn Fn(i32, Option<&str>)>));
                }
            }
        }

        unsafe {
            boru_vte_spawn_async(
                self.raw_ptr(),
                c_cwd.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
                argv_ptrs.as_ptr(),
                envv_ptrs.as_ptr(),
                spawned_trampoline,
                destroy_spawn,
                user_data,
            );
        }
    }

    pub fn feed_child(&self, text: &str) {
        let bytes = text.as_bytes();
        if bytes.is_empty() {
            return;
        }
        unsafe {
            boru_vte_feed_child(
                self.raw_ptr(),
                bytes.as_ptr() as *const c_char,
                bytes.len(),
            );
        }
    }

    pub fn copy(&self) {
        unsafe { boru_vte_copy(self.raw_ptr()) };
    }

    pub fn paste(&self) {
        unsafe { boru_vte_paste(self.raw_ptr()) };
    }

    pub fn reset(&self, clear_history: bool) {
        unsafe { boru_vte_reset(self.raw_ptr(), if clear_history { 1 } else { 0 }) };
    }

    pub fn window_title(&self) -> Option<String> {
        let ptr = unsafe { boru_vte_get_title(self.raw_ptr()) };
        take_owned_cstr(ptr)
    }

    pub fn current_directory_uri(&self) -> Option<String> {
        let ptr = unsafe { boru_vte_get_cwd_uri(self.raw_ptr()) };
        take_owned_cstr(ptr)
    }

    pub fn search_set_pattern(&self, pattern: &str, case_sensitive: bool) -> bool {
        let Ok(c_pat) = CString::new(pattern) else {
            return false;
        };
        let ok = unsafe {
            boru_vte_search_set_pattern(
                self.raw_ptr(),
                c_pat.as_ptr(),
                if case_sensitive { 1 } else { 0 },
            )
        };
        ok != 0
    }

    pub fn search_find_prev(&self) -> bool {
        unsafe { boru_vte_search_find_prev(self.raw_ptr()) != 0 }
    }

    pub fn search_find_next(&self) -> bool {
        unsafe { boru_vte_search_find_next(self.raw_ptr()) != 0 }
    }

    pub fn setup_url_matches(&self) {
        unsafe { boru_vte_setup_url_matches(self.raw_ptr()) };
    }

    pub fn check_link_at(&self, x: f64, y: f64) -> Option<String> {
        let ptr = unsafe { boru_vte_check_link_at(self.raw_ptr(), x, y) };
        take_owned_cstr(ptr)
    }

    pub fn connect_title_changed<F: Fn() + 'static>(&self, cb: F) {
        let boxed: Box<Box<dyn Fn()>> = Box::new(Box::new(cb));
        let user_data = Box::into_raw(boxed) as *mut c_void;

        extern "C" fn title_trampoline(data: *mut c_void) {
            if !data.is_null() {
                let f = unsafe { &*(data as *const Box<dyn Fn()>) };
                f();
            }
        }

        extern "C" fn destroy_title(data: *mut c_void) {
            if !data.is_null() {
                unsafe {
                    drop(Box::from_raw(data as *mut Box<dyn Fn()>));
                }
            }
        }

        unsafe {
            boru_vte_connect_title_changed(
                self.raw_ptr(),
                title_trampoline,
                destroy_title,
                user_data,
            );
        }
    }

    pub fn connect_child_exited<F: Fn(i32) + 'static>(&self, cb: F) {
        let boxed: Box<Box<dyn Fn(i32)>> = Box::new(Box::new(cb));
        let user_data = Box::into_raw(boxed) as *mut c_void;

        extern "C" fn exit_trampoline(status: c_int, data: *mut c_void) {
            if !data.is_null() {
                let f = unsafe { &*(data as *const Box<dyn Fn(i32)>) };
                f(status as i32);
            }
        }

        extern "C" fn destroy_exit(data: *mut c_void) {
            if !data.is_null() {
                unsafe {
                    drop(Box::from_raw(data as *mut Box<dyn Fn(i32)>));
                }
            }
        }

        unsafe {
            boru_vte_connect_child_exited(self.raw_ptr(), exit_trampoline, destroy_exit, user_data);
        }
    }

    pub fn grab_focus(&self) {
        self.widget.grab_focus();
    }
}

fn take_owned_cstr(ptr: *mut c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() };
    unsafe { boru_vte_free_str(ptr) };
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}
