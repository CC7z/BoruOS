//! Safe Rust wrappers around the C11 kernel/hardware/audio bridge (`c/hw_bridge.c`).
#![allow(dead_code)]

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_float, c_int};

const MAX_AUDIO_SINKS: usize = 16;
const MAX_AUDIO_SOURCES: usize = 16;
const MAX_SINK_INPUTS: usize = 32;
const MAX_AUDIO_CARDS: usize = 12;
const MAX_CARD_PROFILES: usize = 16;

#[repr(C)]
#[derive(Clone, Copy)]
struct RawV4l2Device {
    path: [c_char; 64],
    name: [c_char; 128],
    driver: [c_char; 64],
    bus_info: [c_char; 64],
    is_ir: c_int,
    has_yuyv: c_int,
    has_grey: c_int,
    has_mjpeg: c_int,
}

#[repr(C)]
struct RawV4l2Stream {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawAudioSink {
    index: u32,
    card_index: u32,
    name: [c_char; 128],
    description: [c_char; 192],
    active_port: [c_char; 128],
    volume_pct: u32,
    balance: c_float,
    muted: c_int,
    is_default: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawAudioSource {
    index: u32,
    card_index: u32,
    name: [c_char; 128],
    description: [c_char; 192],
    volume_pct: u32,
    muted: c_int,
    is_default: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawAudioSinkInput {
    index: u32,
    sink_index: u32,
    app_name: [c_char; 128],
    media_name: [c_char; 192],
    volume_pct: u32,
    muted: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawAudioCardProfile {
    name: [c_char; 128],
    description: [c_char; 192],
    available: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawAudioCard {
    index: u32,
    name: [c_char; 128],
    description: [c_char; 192],
    active_profile: [c_char; 128],
    profile_count: u32,
    profiles: [RawAudioCardProfile; MAX_CARD_PROFILES],
}

#[repr(C)]
struct RawAudioSnapshot {
    connected: c_int,
    default_sink: [c_char; 128],
    default_source: [c_char; 128],
    sink_count: u32,
    sinks: [RawAudioSink; MAX_AUDIO_SINKS],
    source_count: u32,
    sources: [RawAudioSource; MAX_AUDIO_SOURCES],
    sink_input_count: u32,
    sink_inputs: [RawAudioSinkInput; MAX_SINK_INPUTS],
    card_count: u32,
    cards: [RawAudioCard; MAX_AUDIO_CARDS],
}

#[repr(C)]
struct RawAudioClient {
    _private: [u8; 0],
}

extern "C" {
    fn boru_v4l2_list_devices(out: *mut RawV4l2Device, max_count: c_int) -> c_int;
    fn boru_v4l2_stream_open(dev_path: *const c_char, req_w: u32, req_h: u32) -> *mut RawV4l2Stream;
    fn boru_v4l2_stream_grab_rgba(
        stream: *mut RawV4l2Stream,
        rgba_out: *mut u8,
        max_bytes: usize,
        out_w: *mut u32,
        out_h: *mut u32,
    ) -> c_int;
    fn boru_v4l2_stream_close(stream: *mut RawV4l2Stream);

    fn boru_rfkill_set_type(rf_type: u8, blocked: u8) -> c_int;

    fn boru_statvfs_info(
        mount_path: *const c_char,
        total_out: *mut u64,
        avail_out: *mut u64,
        free_out: *mut u64,
    ) -> c_int;

    fn boru_uname_info(
        sysname: *mut c_char,
        release: *mut c_char,
        machine: *mut c_char,
        nodename: *mut c_char,
        buf_len: usize,
    ) -> c_int;

    fn boru_audio_new() -> *mut RawAudioClient;
    fn boru_audio_free(client: *mut RawAudioClient);
    fn boru_audio_is_connected(client: *mut RawAudioClient) -> c_int;
    fn boru_audio_get_snapshot(client: *mut RawAudioClient, out: *mut RawAudioSnapshot) -> c_int;

    fn boru_audio_set_sink_volume(client: *mut RawAudioClient, idx: u32, pct: u32, balance: c_float) -> c_int;
    fn boru_audio_set_sink_mute(client: *mut RawAudioClient, idx: u32, muted: c_int) -> c_int;
    fn boru_audio_set_default_sink(client: *mut RawAudioClient, name: *const c_char) -> c_int;

    fn boru_audio_set_source_volume(client: *mut RawAudioClient, idx: u32, pct: u32) -> c_int;
    fn boru_audio_set_source_mute(client: *mut RawAudioClient, idx: u32, muted: c_int) -> c_int;
    fn boru_audio_set_default_source(client: *mut RawAudioClient, name: *const c_char) -> c_int;

    fn boru_audio_set_sink_input_volume(client: *mut RawAudioClient, idx: u32, pct: u32) -> c_int;
    fn boru_audio_set_sink_input_mute(client: *mut RawAudioClient, idx: u32, muted: c_int) -> c_int;

    fn boru_audio_set_card_profile(
        client: *mut RawAudioClient,
        card_idx: u32,
        profile_name: *const c_char,
    ) -> c_int;
    fn boru_audio_play_test_tone(
        client: *mut RawAudioClient,
        sink_name: *const c_char,
        channel: c_int,
    ) -> c_int;
}

fn c_buf_to_string(buf: &[c_char]) -> String {
    unsafe {
        CStr::from_ptr(buf.as_ptr())
            .to_string_lossy()
            .trim()
            .to_string()
    }
}

#[derive(Clone, Debug)]
pub struct V4l2DeviceInfo {
    pub path: String,
    pub name: String,
    pub driver: String,
    pub bus_info: String,
    pub is_ir: bool,
    pub has_yuyv: bool,
    pub has_grey: bool,
    pub has_mjpeg: bool,
}

impl V4l2DeviceInfo {
    pub fn kind_label(&self) -> &'static str {
        if self.is_ir {
            "IR"
        } else {
            "RGB"
        }
    }
}

pub fn list_v4l2_devices() -> Vec<V4l2DeviceInfo> {
    let mut raw = vec![
        RawV4l2Device {
            path: [0; 64],
            name: [0; 128],
            driver: [0; 64],
            bus_info: [0; 64],
            is_ir: 0,
            has_yuyv: 0,
            has_grey: 0,
            has_mjpeg: 0,
        };
        32
    ];
    let count = unsafe { boru_v4l2_list_devices(raw.as_mut_ptr(), raw.len() as c_int) };
    let mut out = Vec::new();
    for item in raw.into_iter().take(count.max(0) as usize) {
        out.push(V4l2DeviceInfo {
            path: c_buf_to_string(&item.path),
            name: c_buf_to_string(&item.name),
            driver: c_buf_to_string(&item.driver),
            bus_info: c_buf_to_string(&item.bus_info),
            is_ir: item.is_ir != 0,
            has_yuyv: item.has_yuyv != 0,
            has_grey: item.has_grey != 0,
            has_mjpeg: item.has_mjpeg != 0,
        });
    }
    out
}

pub struct V4l2Stream {
    ptr: *mut RawV4l2Stream,
}

// V4l2Stream wraps an owned file descriptor & mmap buffers accessed sequentially from one thread.
unsafe impl Send for V4l2Stream {}

impl V4l2Stream {
    pub fn open(dev_path: &str, width: u32, height: u32) -> Result<Self, String> {
        let cpath = CString::new(dev_path).map_err(|_| "Geçersiz kamera yolu".to_string())?;
        let ptr = unsafe { boru_v4l2_stream_open(cpath.as_ptr(), width, height) };
        if ptr.is_null() {
            Err(format!("V4L2 kamera akışı açılamadı: {dev_path}"))
        } else {
            Ok(Self { ptr })
        }
    }

    pub fn grab_rgba(&mut self, buf: &mut [u8]) -> Result<(u32, u32), i32> {
        let mut w = 0u32;
        let mut h = 0u32;
        let rc = unsafe {
            boru_v4l2_stream_grab_rgba(self.ptr, buf.as_mut_ptr(), buf.len(), &mut w, &mut h)
        };
        if rc == 0 {
            Ok((w, h))
        } else {
            Err(rc)
        }
    }
}

impl Drop for V4l2Stream {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { boru_v4l2_stream_close(self.ptr) };
            self.ptr = std::ptr::null_mut();
        }
    }
}

/// RFKill type constants matching Linux `<linux/rfkill.h>`.
pub const RFKILL_TYPE_ALL: u8 = 0;
pub const RFKILL_TYPE_WLAN: u8 = 1;
pub const RFKILL_TYPE_BLUETOOTH: u8 = 2;

pub fn rfkill_set_type(rf_type: u8, blocked: bool) -> Result<(), String> {
    let rc = unsafe { boru_rfkill_set_type(rf_type, if blocked { 1 } else { 0 }) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!(
            "RFKill çekirdek yazma hatası (errno {}): {}",
            -rc,
            std::io::Error::from_raw_os_error(-rc)
        ))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StatvfsInfo {
    pub total: u64,
    pub avail: u64,
    pub free: u64,
}

impl StatvfsInfo {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    pub fn used_ratio(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            (self.used() as f64 / self.total as f64).clamp(0.0, 1.0)
        }
    }
}

pub fn statvfs_info(mount_path: &str) -> Result<StatvfsInfo, String> {
    let cpath = CString::new(mount_path).map_err(|_| "Geçersiz bağlama noktası".to_string())?;
    let mut total = 0u64;
    let mut avail = 0u64;
    let mut free = 0u64;
    let rc = unsafe { boru_statvfs_info(cpath.as_ptr(), &mut total, &mut avail, &mut free) };
    if rc == 0 {
        Ok(StatvfsInfo { total, avail, free })
    } else {
        Err(format!("statvfs({mount_path}) başarısız: errno {}", -rc))
    }
}

#[derive(Clone, Debug)]
pub struct UnameInfo {
    pub sysname: String,
    pub release: String,
    pub machine: String,
    pub nodename: String,
}

pub fn uname_info() -> UnameInfo {
    let mut sysname = [0 as c_char; 128];
    let mut release = [0 as c_char; 128];
    let mut machine = [0 as c_char; 128];
    let mut nodename = [0 as c_char; 128];
    let rc = unsafe {
        boru_uname_info(
            sysname.as_mut_ptr(),
            release.as_mut_ptr(),
            machine.as_mut_ptr(),
            nodename.as_mut_ptr(),
            128,
        )
    };
    if rc == 0 {
        UnameInfo {
            sysname: c_buf_to_string(&sysname),
            release: c_buf_to_string(&release),
            machine: c_buf_to_string(&machine),
            nodename: c_buf_to_string(&nodename),
        }
    } else {
        UnameInfo {
            sysname: "Linux".into(),
            release: "—".into(),
            machine: std::env::consts::ARCH.into(),
            nodename: "boruos".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudioSink {
    pub index: u32,
    pub card_index: u32,
    pub name: String,
    pub description: String,
    pub active_port: String,
    pub volume_pct: u32,
    pub balance: f32,
    pub muted: bool,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct AudioSource {
    pub index: u32,
    pub card_index: u32,
    pub name: String,
    pub description: String,
    pub volume_pct: u32,
    pub muted: bool,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct AudioSinkInput {
    pub index: u32,
    pub sink_index: u32,
    pub app_name: String,
    pub media_name: String,
    pub volume_pct: u32,
    pub muted: bool,
}

#[derive(Clone, Debug)]
pub struct AudioCardProfile {
    pub name: String,
    pub description: String,
    pub available: bool,
}

#[derive(Clone, Debug)]
pub struct AudioCard {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub active_profile: String,
    pub profiles: Vec<AudioCardProfile>,
}

#[derive(Clone, Debug, Default)]
pub struct AudioSnapshot {
    pub connected: bool,
    pub default_sink: String,
    pub default_source: String,
    pub sinks: Vec<AudioSink>,
    pub sources: Vec<AudioSource>,
    pub sink_inputs: Vec<AudioSinkInput>,
    pub cards: Vec<AudioCard>,
}

pub struct AudioClient {
    ptr: *mut RawAudioClient,
}

impl AudioClient {
    pub fn connect() -> Self {
        let ptr = unsafe { boru_audio_new() };
        Self { ptr }
    }

    pub fn is_connected(&self) -> bool {
        if self.ptr.is_null() {
            return false;
        }
        unsafe { boru_audio_is_connected(self.ptr) != 0 }
    }

    pub fn snapshot(&self) -> AudioSnapshot {
        if self.ptr.is_null() {
            return AudioSnapshot::default();
        }
        let mut raw: Box<RawAudioSnapshot> = Box::new(unsafe { std::mem::zeroed() });
        let rc = unsafe { boru_audio_get_snapshot(self.ptr, raw.as_mut()) };
        if rc != 0 || raw.connected == 0 {
            return AudioSnapshot::default();
        }
        let mut snap = AudioSnapshot {
            connected: true,
            default_sink: c_buf_to_string(&raw.default_sink),
            default_source: c_buf_to_string(&raw.default_source),
            sinks: Vec::new(),
            sources: Vec::new(),
            sink_inputs: Vec::new(),
            cards: Vec::new(),
        };
        for s in raw.sinks.iter().take(raw.sink_count.min(MAX_AUDIO_SINKS as u32) as usize) {
            snap.sinks.push(AudioSink {
                index: s.index,
                card_index: s.card_index,
                name: c_buf_to_string(&s.name),
                description: c_buf_to_string(&s.description),
                active_port: c_buf_to_string(&s.active_port),
                volume_pct: s.volume_pct,
                balance: s.balance,
                muted: s.muted != 0,
                is_default: s.is_default != 0,
            });
        }
        for s in raw.sources.iter().take(raw.source_count.min(MAX_AUDIO_SOURCES as u32) as usize) {
            snap.sources.push(AudioSource {
                index: s.index,
                card_index: s.card_index,
                name: c_buf_to_string(&s.name),
                description: c_buf_to_string(&s.description),
                volume_pct: s.volume_pct,
                muted: s.muted != 0,
                is_default: s.is_default != 0,
            });
        }
        for si in raw
            .sink_inputs
            .iter()
            .take(raw.sink_input_count.min(MAX_SINK_INPUTS as u32) as usize)
        {
            snap.sink_inputs.push(AudioSinkInput {
                index: si.index,
                sink_index: si.sink_index,
                app_name: c_buf_to_string(&si.app_name),
                media_name: c_buf_to_string(&si.media_name),
                volume_pct: si.volume_pct,
                muted: si.muted != 0,
            });
        }
        for c in raw.cards.iter().take(raw.card_count.min(MAX_AUDIO_CARDS as u32) as usize) {
            let mut profiles = Vec::new();
            for p in c
                .profiles
                .iter()
                .take(c.profile_count.min(MAX_CARD_PROFILES as u32) as usize)
            {
                profiles.push(AudioCardProfile {
                    name: c_buf_to_string(&p.name),
                    description: c_buf_to_string(&p.description),
                    available: p.available != 0,
                });
            }
            snap.cards.push(AudioCard {
                index: c.index,
                name: c_buf_to_string(&c.name),
                description: c_buf_to_string(&c.description),
                active_profile: c_buf_to_string(&c.active_profile),
                profiles,
            });
        }
        snap
    }

    pub fn set_sink_volume(&self, idx: u32, pct: u32, balance: f32) -> Result<(), String> {
        let rc = unsafe { boru_audio_set_sink_volume(self.ptr, idx, pct, balance) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Ses çıkışı seviyesi ayarlanamadı (hata {rc})"))
        }
    }

    pub fn set_sink_mute(&self, idx: u32, muted: bool) -> Result<(), String> {
        let rc = unsafe { boru_audio_set_sink_mute(self.ptr, idx, if muted { 1 } else { 0 }) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Ses sessize alma başarısız (hata {rc})"))
        }
    }

    pub fn set_default_sink(&self, name: &str) -> Result<(), String> {
        let c = CString::new(name).map_err(|_| "Geçersiz çıkış adı".to_string())?;
        let rc = unsafe { boru_audio_set_default_sink(self.ptr, c.as_ptr()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Varsayılan hoparlör değiştirilemedi (hata {rc})"))
        }
    }

    pub fn set_source_volume(&self, idx: u32, pct: u32) -> Result<(), String> {
        let rc = unsafe { boru_audio_set_source_volume(self.ptr, idx, pct) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Mikrofon seviyesi ayarlanamadı (hata {rc})"))
        }
    }

    pub fn set_source_mute(&self, idx: u32, muted: bool) -> Result<(), String> {
        let rc = unsafe { boru_audio_set_source_mute(self.ptr, idx, if muted { 1 } else { 0 }) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Mikrofon sessize alma başarısız (hata {rc})"))
        }
    }

    pub fn set_default_source(&self, name: &str) -> Result<(), String> {
        let c = CString::new(name).map_err(|_| "Geçersiz mikrofon adı".to_string())?;
        let rc = unsafe { boru_audio_set_default_source(self.ptr, c.as_ptr()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Varsayılan mikrofon değiştirilemedi (hata {rc})"))
        }
    }

    pub fn set_sink_input_volume(&self, idx: u32, pct: u32) -> Result<(), String> {
        let rc = unsafe { boru_audio_set_sink_input_volume(self.ptr, idx, pct) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Uygulama sesi ayarlanamadı (hata {rc})"))
        }
    }

    pub fn set_sink_input_mute(&self, idx: u32, muted: bool) -> Result<(), String> {
        let rc = unsafe { boru_audio_set_sink_input_mute(self.ptr, idx, if muted { 1 } else { 0 }) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Uygulama sessize alınamadı (hata {rc})"))
        }
    }

    pub fn set_card_profile(&self, card_idx: u32, profile: &str) -> Result<(), String> {
        let c = CString::new(profile).map_err(|_| "Geçersiz profil adı".to_string())?;
        let rc = unsafe { boru_audio_set_card_profile(self.ptr, card_idx, c.as_ptr()) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Ses kartı profili uygulanamadı (hata {rc})"))
        }
    }

    /// Plays a pure PCM cosine-faded test chime: channel 0 = Left, 1 = Right, 2 = Stereo.
    pub fn play_test_tone(&self, sink_name: &str, channel: i32) -> Result<(), String> {
        let c = CString::new(sink_name).unwrap_or_else(|_| CString::new("").unwrap());
        let rc = unsafe { boru_audio_play_test_tone(self.ptr, c.as_ptr(), channel) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Hoparlör testi oynatılamadı (hata {rc})"))
        }
    }
}

impl Drop for AudioClient {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { boru_audio_free(self.ptr) };
            self.ptr = std::ptr::null_mut();
        }
    }
}
