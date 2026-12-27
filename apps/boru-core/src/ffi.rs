//! Safe Rust wrappers around `c/boru_core_ffi.c` (libpam, V4L2, SO_PEERCRED, flock, POSIX).

use std::ffi::{c_char, c_int, CStr, CString};
use std::path::Path;

extern "C" {
    fn boru_pam_verify(username: *const c_char, password: *const c_char) -> c_int;
    fn boru_v4l2_probe(
        dev_path: *const c_char,
        card_out: *mut c_char,
        card_cap: usize,
        is_capture_out: *mut c_int,
        is_ir_fmt_out: *mut c_int,
    ) -> c_int;
    fn boru_v4l2_capture_gray(
        dev_path: *const c_char,
        out_gray: *mut u8,
        max_w: c_int,
        max_h: c_int,
        out_w: *mut c_int,
        out_h: *mut c_int,
        timeout_ms: c_int,
    ) -> c_int;
    fn boru_setup_wheel_socket(sock_path: *const c_char) -> c_int;
    fn boru_peer_is_wheel_or_root(sock_fd: c_int) -> c_int;
    fn boru_flock_fd(fd: c_int, lock_ex: c_int) -> c_int;
    fn boru_read_password_tty(prompt: *const c_char, out_buf: *mut c_char, cap: usize) -> c_int;
    fn boru_isatty_stdin() -> c_int;
    fn boru_get_uid() -> u32;
    fn boru_get_euid() -> u32;
    fn boru_get_gid() -> u32;
    fn boru_sync();
    fn boru_kill_pid(pid: c_int, sig: c_int) -> c_int;
    fn boru_statvfs_avail_bytes(path: *const c_char) -> u64;
    fn boru_uname_info(
        sysname: *mut c_char,
        s_cap: usize,
        release: *mut c_char,
        r_cap: usize,
    ) -> c_int;
}

macro_rules! ffi_call {
    ($expr:expr) => {{
        unsafe { $expr }
    }};
}

/// Verify credentials natively via `libpam.so.0` (`dlopen`).
pub fn pam_verify(username: &str, password: &str) -> bool {
    if username.is_empty() || password.is_empty() {
        return false;
    }
    let Ok(c_user) = CString::new(username) else {
        return false;
    };
    let Ok(c_pass) = CString::new(password) else {
        return false;
    };
    ffi_call!(boru_pam_verify(c_user.as_ptr(), c_pass.as_ptr())) == 1
}

/// Probe a V4L2 video device node. Returns `(card_name, is_capture, is_ir_fmt)`.
pub fn v4l2_probe(dev_path: &str) -> Option<(String, bool, bool)> {
    let c_dev = CString::new(dev_path).ok()?;
    let mut card = [0u8; 128];
    let mut is_cap: c_int = 0;
    let mut is_ir: c_int = 0;
    let rc = ffi_call!(boru_v4l2_probe(
        c_dev.as_ptr(),
        card.as_mut_ptr().cast::<c_char>(),
        card.len(),
        &mut is_cap,
        &mut is_ir,
    ));
    if rc != 0 {
        return None;
    }
    let nul = card.iter().position(|&b| b == 0).unwrap_or(card.len());
    let name = String::from_utf8_lossy(&card[..nul]).trim().to_string();
    Some((name, is_cap != 0, is_ir != 0))
}

/// Capture a grayscale frame via pure C11 V4L2 MMAP/read. Returns `(width, height, pixels)`.
pub fn v4l2_capture_gray(
    dev_path: &str,
    max_w: usize,
    max_h: usize,
    timeout_ms: i32,
) -> Option<(usize, usize, Vec<u8>)> {
    let c_dev = CString::new(dev_path).ok()?;
    let mut buf = vec![0u8; max_w.saturating_mul(max_h)];
    let mut out_w: c_int = 0;
    let mut out_h: c_int = 0;
    let rc = ffi_call!(boru_v4l2_capture_gray(
        c_dev.as_ptr(),
        buf.as_mut_ptr(),
        max_w as c_int,
        max_h as c_int,
        &mut out_w,
        &mut out_h,
        timeout_ms as c_int,
    ));
    if rc != 0 || out_w <= 0 || out_h <= 0 {
        return None;
    }
    let w = out_w as usize;
    let h = out_h as usize;
    buf.truncate(w.saturating_mul(h));
    Some((w, h, buf))
}

/// Set Unix socket permissions to 0660 and group to `wheel` if present.
pub fn setup_wheel_socket(path: &Path) -> bool {
    let Ok(c_path) = CString::new(path.to_string_lossy().as_bytes()) else {
        return false;
    };
    ffi_call!(boru_setup_wheel_socket(c_path.as_ptr())) == 0
}

/// Authorize Unix socket peer via SO_PEERCRED (root or `wheel` group member).
pub fn peer_is_wheel_or_root(fd: i32) -> bool {
    ffi_call!(boru_peer_is_wheel_or_root(fd as c_int)) == 1
}

/// Acquire or release an advisory exclusive lock (`flock`).
pub fn flock_fd(fd: i32, lock_ex: bool) -> bool {
    ffi_call!(boru_flock_fd(fd as c_int, i32::from(lock_ex))) == 0
}

/// Read password from stdin with terminal ECHO disabled.
pub fn read_password_tty(prompt: &str) -> Option<String> {
    let c_prompt = CString::new(prompt).ok()?;
    let mut buf = [0u8; 512];
    let n = ffi_call!(boru_read_password_tty(
        c_prompt.as_ptr(),
        buf.as_mut_ptr().cast::<c_char>(),
        buf.len(),
    ));
    if n < 0 {
        return None;
    }
    let nul = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let s = String::from_utf8_lossy(&buf[..nul]).to_string();
    buf.fill(0);
    Some(s)
}

pub fn isatty_stdin() -> bool {
    ffi_call!(boru_isatty_stdin()) != 0
}

pub fn get_uid() -> u32 {
    ffi_call!(boru_get_uid())
}

pub fn get_euid() -> u32 {
    ffi_call!(boru_get_euid())
}

pub fn get_gid() -> u32 {
    ffi_call!(boru_get_gid())
}

pub fn sync_fs() {
    ffi_call!(boru_sync());
}

pub fn kill_pid(pid: i32, sig: i32) -> bool {
    ffi_call!(boru_kill_pid(pid as c_int, sig as c_int)) == 0
}

pub fn statvfs_avail_bytes(path: &Path) -> u64 {
    let Ok(c_path) = CString::new(path.to_string_lossy().as_bytes()) else {
        return 0;
    };
    ffi_call!(boru_statvfs_avail_bytes(c_path.as_ptr()))
}

pub fn uname_info() -> (String, String) {
    let mut sys = [0u8; 128];
    let mut rel = [0u8; 128];
    let rc = ffi_call!(boru_uname_info(
        sys.as_mut_ptr().cast::<c_char>(),
        sys.len(),
        rel.as_mut_ptr().cast::<c_char>(),
        rel.len(),
    ));
    if rc != 0 {
        return ("Linux".to_string(), "unknown".to_string());
    }
    let s_str = CStr::from_bytes_until_nul(&sys)
        .ok()
        .and_then(|c| c.to_str().ok())
        .unwrap_or("Linux")
        .to_string();
    let r_str = CStr::from_bytes_until_nul(&rel)
        .ok()
        .and_then(|c| c.to_str().ok())
        .unwrap_or("unknown")
        .to_string();
    (s_str, r_str)
}
