//! Thin safe FFI wrappers around the pure C11 V4L2 camera, TTY password, and statvfs bridge.

use std::ffi::{CStr, CString};
use std::ptr::NonNull;

use libc::{c_char, c_int};

#[repr(C)]
#[derive(Clone)]
struct RawV4l2DeviceInfo {
    path: [c_char; 64],
    name: [c_char; 128],
    driver: [c_char; 64],
    bus_info: [c_char; 64],
    index: u32,
    is_ir: i32,
    has_grey: i32,
    has_yuyv: i32,
    has_mjpeg: i32,
}

#[repr(C)]
struct BoruV4l2Cam {
    _private: [u8; 0],
}

extern "C" {
    fn boru_v4l2_list_devices(out: *mut RawV4l2DeviceInfo, max_count: c_int) -> c_int;
    fn boru_v4l2_cam_open(dev_path: *const c_char, req_w: u32, req_h: u32) -> *mut BoruV4l2Cam;
    fn boru_v4l2_cam_grab(
        cam: *mut BoruV4l2Cam,
        rgba_out: *mut u8,
        rgba_cap: usize,
        gray_out: *mut u8,
        gray_cap: usize,
        out_w: *mut u32,
        out_h: *mut u32,
    ) -> c_int;
    fn boru_v4l2_cam_close(cam: *mut BoruV4l2Cam);
    fn boru_tty_read_password(prompt: *const c_char, out_buf: *mut c_char, buf_len: usize)
        -> c_int;
    fn boru_statvfs_bytes(
        path: *const c_char,
        total_bytes: *mut u64,
        avail_bytes: *mut u64,
    ) -> c_int;
}

#[derive(Clone, Debug)]
pub struct V4l2Device {
    pub path: String,
    pub name: String,
    pub driver: String,
    pub bus_info: String,
    pub index: u32,
    pub is_ir: bool,
    pub has_grey: bool,
    pub has_yuyv: bool,
}

fn cbuf_to_string(buf: &[c_char]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| b as u8)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

pub fn list_v4l2_devices() -> Vec<V4l2Device> {
    let mut raw = vec![
        RawV4l2DeviceInfo {
            path: [0; 64],
            name: [0; 128],
            driver: [0; 64],
            bus_info: [0; 64],
            index: 0,
            is_ir: 0,
            has_grey: 0,
            has_yuyv: 0,
            has_mjpeg: 0,
        };
        32
    ];
    let n = unsafe { boru_v4l2_list_devices(raw.as_mut_ptr(), raw.len() as c_int) };
    if n <= 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n as usize);
    for item in &raw[..(n as usize).min(raw.len())] {
        let path = cbuf_to_string(&item.path);
        let name = cbuf_to_string(&item.name);
        out.push(V4l2Device {
            path: path.clone(),
            name: if name.is_empty() { path } else { name },
            driver: cbuf_to_string(&item.driver),
            bus_info: cbuf_to_string(&item.bus_info),
            index: item.index,
            is_ir: item.is_ir != 0,
            has_grey: item.has_grey != 0,
            has_yuyv: item.has_yuyv != 0,
        });
    }
    out.sort_by_key(|d| (!d.is_ir, d.index));
    out
}

pub struct V4l2Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub gray: Vec<u8>,
}

pub struct V4l2Camera {
    ptr: NonNull<BoruV4l2Cam>,
}

impl V4l2Camera {
    pub fn open(dev_path: &str, req_w: u32, req_h: u32) -> Result<Self, String> {
        let cpath = CString::new(dev_path).map_err(|_| "Geçersiz aygıt yolu.".to_string())?;
        let raw = unsafe { boru_v4l2_cam_open(cpath.as_ptr(), req_w, req_h) };
        NonNull::new(raw)
            .map(|ptr| Self { ptr })
            .ok_or_else(|| format!("V4L2 kamera açılamadı: {dev_path}"))
    }

    pub fn grab(&mut self, max_w: u32, max_h: u32) -> Result<V4l2Frame, i32> {
        let px = (max_w as usize).saturating_mul(max_h as usize).max(640 * 480);
        let mut rgba = vec![0u8; px * 4];
        let mut gray = vec![0u8; px];
        let mut out_w: u32 = 0;
        let mut out_h: u32 = 0;
        let rc = unsafe {
            boru_v4l2_cam_grab(
                self.ptr.as_ptr(),
                rgba.as_mut_ptr(),
                rgba.len(),
                gray.as_mut_ptr(),
                gray.len(),
                &mut out_w,
                &mut out_h,
            )
        };
        if rc != 0 {
            return Err(rc);
        }
        let actual_px = (out_w as usize).saturating_mul(out_h as usize);
        rgba.truncate(actual_px * 4);
        gray.truncate(actual_px);
        Ok(V4l2Frame {
            width: out_w,
            height: out_h,
            rgba,
            gray,
        })
    }
}

impl Drop for V4l2Camera {
    fn drop(&mut self) {
        unsafe {
            boru_v4l2_cam_close(self.ptr.as_ptr());
        }
    }
}

pub fn read_password_tty(prompt: &str) -> Result<String, String> {
    let cprompt = CString::new(prompt).map_err(|_| "Geçersiz istem metni.".to_string())?;
    let mut buf = vec![0 as c_char; 512];
    let s = unsafe {
        let n = boru_tty_read_password(cprompt.as_ptr(), buf.as_mut_ptr(), buf.len());
        if n < 0 {
            return Err(
                "Etkileşimli TTY bulunamadı; parola için --password-stdin kullanın.".into(),
            );
        }
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    };
    buf.fill(0);
    Ok(s)
}

pub fn statvfs_bytes(path: &str) -> Option<(u64, u64)> {
    let cpath = CString::new(path).ok()?;
    let mut total: u64 = 0;
    let mut avail: u64 = 0;
    let rc = unsafe { boru_statvfs_bytes(cpath.as_ptr(), &mut total, &mut avail) };
    if rc == 0 {
        Some((total, avail))
    } else {
        None
    }
}
