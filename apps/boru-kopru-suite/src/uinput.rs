//! Pure Rust + libc Linux `/dev/uinput` virtual touchpad injector (pointer movement, scroll, clicks).

use std::ffi::CString;
use std::mem::{self, size_of};
use std::os::unix::io::RawFd;

use serde_json::Value;

pub const UINPUT_MAX_NAME_SIZE: usize = 80;

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const SYN_REPORT: u16 = 0x00;

pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;

pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_WHEEL: u16 = 0x08;

pub const BUS_VIRTUAL: u16 = 0x06;

const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> libc::Ioctl {
    (((dir) << 30) | ((ty as u32) << 8) | (nr as u32) | (((size as u32) & 0x3fff) << 16))
        as libc::Ioctl
}

const IOC_NONE: u32 = 0;
const IOC_WRITE: u32 = 1;

pub const UI_DEV_CREATE: libc::Ioctl = ioc(IOC_NONE, b'U', 1, 0);
pub const UI_DEV_DESTROY: libc::Ioctl = ioc(IOC_NONE, b'U', 2, 0);
pub const UI_DEV_SETUP: libc::Ioctl = ioc(IOC_WRITE, b'U', 3, size_of::<UinputSetup>());
pub const UI_SET_EVBIT: libc::Ioctl = ioc(IOC_WRITE, b'U', 100, size_of::<libc::c_int>());
pub const UI_SET_KEYBIT: libc::Ioctl = ioc(IOC_WRITE, b'U', 101, size_of::<libc::c_int>());
pub const UI_SET_RELBIT: libc::Ioctl = ioc(IOC_WRITE, b'U', 102, size_of::<libc::c_int>());

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InputId {
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct UinputSetup {
    pub id: InputId,
    pub name: [libc::c_char; UINPUT_MAX_NAME_SIZE],
    pub ff_effects_max: u32,
}

/// Lazy `/dev/uinput` virtual touchpad injector (pointer movement, wheel scroll, and clicks only).
#[derive(Debug, Default)]
pub struct VirtualTouchpadBridge {
    fd: Option<RawFd>,
    init_attempted: bool,
    pub uinput_error: String,
}

impl VirtualTouchpadBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ensure_device(&mut self) -> bool {
        if self.init_attempted {
            return self.fd.is_some();
        }
        self.init_attempted = true;

        let Ok(dev_path) = CString::new("/dev/uinput") else {
            return false;
        };

        let mut setup = UinputSetup {
            id: InputId {
                bustype: BUS_VIRTUAL,
                vendor: 0x1209,
                product: 0xB021,
                version: 2,
            },
            name: [0; UINPUT_MAX_NAME_SIZE],
            ff_effects_max: 0,
        };
        let label = b"BoruKopru Sanal Touchpad";
        for (dst, &src) in setup.name.iter_mut().zip(label.iter()) {
            *dst = src as libc::c_char;
        }

        // SAFETY: Direct Linux uinput ioctl sequence on an owned file descriptor.
        let res = unsafe {
            let fd = libc::open(dev_path.as_ptr(), libc::O_WRONLY | libc::O_NONBLOCK);
            if fd < 0 {
                Err("`/dev/uinput` açılamadı (izin veya modül eksik)".to_string())
            } else {
                let mut ok = true;
                for ev in [EV_KEY, EV_REL, EV_SYN] {
                    if libc::ioctl(fd, UI_SET_EVBIT, ev as libc::c_int) < 0 {
                        ok = false;
                    }
                }
                for key in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
                    if libc::ioctl(fd, UI_SET_KEYBIT, key as libc::c_int) < 0 {
                        ok = false;
                    }
                }
                for rel in [REL_X, REL_Y, REL_WHEEL] {
                    if libc::ioctl(fd, UI_SET_RELBIT, rel as libc::c_int) < 0 {
                        ok = false;
                    }
                }
                if ok && libc::ioctl(fd, UI_DEV_SETUP, &setup as *const UinputSetup) < 0 {
                    ok = false;
                }
                if ok && libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                    ok = false;
                }
                if ok {
                    Ok(fd)
                } else {
                    libc::close(fd);
                    Err("`/dev/uinput` sanal touchpad kurulumu başarısız".to_string())
                }
            }
        };

        match res {
            Ok(fd) => {
                self.fd = Some(fd);
                true
            }
            Err(err) => {
                self.uinput_error = err;
                false
            }
        }
    }

    fn emit_events(&self, events: &[(u16, u16, i32)]) {
        let Some(fd) = self.fd else {
            return;
        };
        // SAFETY: Writes packed `libc::input_event` structs to the owned uinput fd.
        unsafe {
            for &(ev_type, code, value) in events {
                let mut ev: libc::input_event = mem::zeroed();
                ev.type_ = ev_type;
                ev.code = code;
                ev.value = value;
                let _ = libc::write(
                    fd,
                    (&ev as *const libc::input_event).cast::<libc::c_void>(),
                    size_of::<libc::input_event>(),
                );
            }
        }
    }

    pub fn handle_touchpad(&mut self, msg: &Value) {
        if !self.ensure_device() {
            return;
        }
        let dx = msg
            .get("dx")
            .and_then(Value::as_f64)
            .map(|v| v.round() as i32)
            .unwrap_or(0);
        let dy = msg
            .get("dy")
            .and_then(Value::as_f64)
            .map(|v| v.round() as i32)
            .unwrap_or(0);
        let wheel = msg
            .get("wheel")
            .and_then(Value::as_f64)
            .map(|v| v.round() as i32)
            .unwrap_or(0);

        let mut batch: Vec<(u16, u16, i32)> = Vec::with_capacity(8);
        if dx != 0 {
            batch.push((EV_REL, REL_X, dx));
        }
        if dy != 0 {
            batch.push((EV_REL, REL_Y, dy));
        }
        if wheel != 0 {
            batch.push((EV_REL, REL_WHEEL, wheel));
        }
        if let Some(click) = msg.get("click").and_then(Value::as_str) {
            let btn = match click {
                "left" => Some(BTN_LEFT),
                "right" => Some(BTN_RIGHT),
                "middle" => Some(BTN_MIDDLE),
                _ => None,
            };
            if let Some(code) = btn {
                batch.push((EV_KEY, code, 1));
                batch.push((EV_SYN, SYN_REPORT, 0));
                batch.push((EV_KEY, code, 0));
            }
        }
        if !batch.is_empty() {
            batch.push((EV_SYN, SYN_REPORT, 0));
            self.emit_events(&batch);
        }
    }

    pub fn close(&mut self) {
        if let Some(fd) = self.fd.take() {
            // SAFETY: Destroys and closes the owned uinput fd exactly once.
            unsafe {
                let _ = libc::ioctl(fd, UI_DEV_DESTROY);
                libc::close(fd);
            }
        }
    }
}

impl Drop for VirtualTouchpadBridge {
    fn drop(&mut self) {
        self.close();
    }
}
