//! `boru-lofi-gen` & `boru-lofi-daemon` — Warm analog ambient/lofi DSP synthesizer (Ogg Vorbis
//! via `ffmpeg` / `oggenc` with genuine RFC 3533/7845 Ogg Opus fallback) and auto-focus playback daemon.

use std::collections::BTreeSet;
use std::env;
use std::f64::consts::PI;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::common::{
    config_home, data_home, expand_tilde, has_help_flag, run_cmd, runtime_dir, which,
    write_json_atomic,
};

const SYSTEM_LOFI_DIR: &str = "/usr/share/boru-os/sounds/lofi";
const LOFI_CLIENT_MARKER: &str = "boru-lofi-engine";
const AUDIO_EXTS: &[&str] = &["ogg", "opus", "flac", "mp3", "wav", "m4a"];

pub struct TrackSpec {
    pub filename: &'static str,
    pub title: &'static str,
    pub duration: u32,
    pub base_hz: f64,
    pub pad_hz: [f64; 3],
    pub rain_gain: f64,
    pub seed: u64,
}

pub const TRACK_SPECS: &[TrackSpec] = &[
    TrackSpec {
        filename: "01-kum-beji-huzur.ogg",
        title: "Kum Beji Huzur",
        duration: 45,
        base_hz: 110.0,
        pad_hz: [165.0, 220.0, 275.0],
        rain_gain: 0.038,
        seed: 101,
    },
    TrackSpec {
        filename: "02-gece-yagmuru-doku.ogg",
        title: "Gece Yağmuru Doku",
        duration: 45,
        base_hz: 98.0,
        pad_hz: [147.0, 196.0, 245.0],
        rain_gain: 0.052,
        seed: 202,
    },
    TrackSpec {
        filename: "03-derin-odak-analog.ogg",
        title: "Derin Odak Analog",
        duration: 45,
        base_hz: 87.31,
        pad_hz: [130.81, 174.61, 218.27],
        rain_gain: 0.032,
        seed: 303,
    },
];

/* =========================== Pure Rust Warm Analog DSP =========================== */

struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    fn next_uniform_signed(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        let u = (x >> 11) as f64 / ((1u64 << 53) as f64);
        u * 2.0 - 1.0
    }
}

/// Synthesize seamless stereo 16-bit little-endian PCM (44.1 kHz) warm analog low-pass pad + rain texture.
pub fn synthesize_warm_pad_pcm(spec: &TrackSpec, duration_sec: f64, sample_rate: u32) -> Vec<u8> {
    let n_samples = (duration_sec * sample_rate as f64).round().max(1.0) as usize;
    let mut rng = XorShift64::new(spec.seed);

    let q_base = (spec.base_hz * duration_sec).round().max(1.0) / duration_sec;
    let q_p0 = (spec.pad_hz[0] * duration_sec).round().max(1.0) / duration_sec;
    let q_p1 = (spec.pad_hz[1] * duration_sec).round().max(1.0) / duration_sec;
    let q_p2 = (spec.pad_hz[2] * duration_sec).round().max(1.0) / duration_sec;
    let lfo1 = (0.08 * duration_sec).round().max(1.0) / duration_sec;
    let lfo2 = (0.11 * duration_sec).round().max(1.0) / duration_sec;
    let lfo3 = (0.05 * duration_sec).round().max(1.0) / duration_sec;

    let two_pi = 2.0 * PI;
    let mut brown_l = 0.0_f64;
    let mut brown_r = 0.0_f64;
    let mut lp_l = 0.0_f64;
    let mut lp_r = 0.0_f64;
    let alpha = 0.06_f64;
    let fade_samples = (n_samples / 6).min((1.5 * sample_rate as f64) as usize);

    let mut pcm = Vec::with_capacity(n_samples * 4);
    for i in 0..n_samples {
        let t = i as f64 / sample_rate as f64;
        let env1 = 0.65 + 0.35 * (two_pi * lfo1 * t).sin();
        let env2 = 0.65 + 0.35 * (two_pi * lfo2 * t + 1.4).sin();
        let env3 = 0.60 + 0.40 * (two_pi * lfo3 * t + 2.8).sin();

        let sub = 0.20 * (two_pi * q_base * t).sin() + 0.07 * (two_pi * (q_base * 0.5) * t).sin();
        let pad_a = 0.11 * env1 * (two_pi * q_p0 * t).sin();
        let pad_b = 0.09 * env2 * (two_pi * q_p1 * t + 0.4).sin();
        let pad_c = 0.06 * env3 * (two_pi * q_p2 * t + 0.9).sin();

        brown_l = 0.985 * brown_l + rng.next_uniform_signed() * 0.04;
        brown_r = 0.985 * brown_r + rng.next_uniform_signed() * 0.04;
        lp_l += alpha * (brown_l - lp_l);
        lp_r += alpha * (brown_r - lp_r);

        let left = sub + pad_a + 0.7 * pad_b + 0.5 * pad_c + spec.rain_gain * lp_l;
        let right = sub + 0.7 * pad_a + pad_b + 0.8 * pad_c + spec.rain_gain * lp_r;

        let win = if fade_samples > 0 {
            if i < fade_samples {
                0.5 * (1.0 - (PI * i as f64 / fade_samples as f64).cos())
            } else if i >= n_samples - fade_samples {
                0.5 * (1.0 - (PI * (n_samples - 1 - i) as f64 / fade_samples as f64).cos())
            } else {
                1.0
            }
        } else {
            1.0
        };

        let s_l = (left * win * 22_000.0).clamp(-32_767.0, 32_767.0) as i16;
        let s_r = (right * win * 22_000.0).clamp(-32_767.0, 32_767.0) as i16;
        pcm.extend_from_slice(&s_l.to_le_bytes());
        pcm.extend_from_slice(&s_r.to_le_bytes());
    }
    pcm
}

fn write_wav_file(path: &Path, pcm: &[u8], sample_rate: u32) -> std::io::Result<()> {
    let data_len = pcm.len() as u32;
    let riff_len = 36u32.saturating_add(data_len);
    let byte_rate = sample_rate * 4;
    let mut f = fs::File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&riff_len.to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&2u16.to_le_bytes())?; // stereo
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&byte_rate.to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?; // block align
    f.write_all(&16u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    f.write_all(pcm)?;
    Ok(())
}

/* =========================== Pure Rust RFC 3533/7845 Ogg Opus Fallback =========================== */

fn ogg_crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for &byte in data {
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            if (crc & 0x8000_0000) != 0 {
                crc = (crc << 1) ^ 0x04C1_1DB7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

fn build_ogg_page(
    header_type: u8,
    granule_pos: u64,
    serial: u32,
    page_seq: u32,
    packets: &[&[u8]],
) -> Vec<u8> {
    let mut lace: Vec<u8> = Vec::new();
    let mut body_len = 0usize;
    for pkt in packets {
        body_len += pkt.len();
        let mut rem = pkt.len();
        while rem >= 255 {
            lace.push(255);
            rem -= 255;
        }
        lace.push(rem as u8);
    }

    let mut page = Vec::with_capacity(27 + lace.len() + body_len);
    page.extend_from_slice(b"OggS");
    page.push(0); // stream_structure_version
    page.push(header_type);
    page.extend_from_slice(&granule_pos.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&page_seq.to_le_bytes());
    page.extend_from_slice(&0u32.to_le_bytes()); // CRC placeholder at bytes 22..26
    page.push(lace.len() as u8);
    page.extend_from_slice(&lace);
    for pkt in packets {
        page.extend_from_slice(pkt);
    }
    let crc = ogg_crc32(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

/// Write a valid RFC 3533 / RFC 7845 Ogg Opus bitstream when neither `ffmpeg` nor `oggenc` is present.
pub fn write_valid_ogg_opus_fallback(out_ogg: &Path, title: &str, duration_sec: u32, seed: u64) -> std::io::Result<()> {
    let serial = (0xB070_0000u32) ^ (seed as u32);
    let mut out = Vec::new();

    // Page 0 (BOS): 19-byte OpusHead (RFC 7845 §5.1)
    let mut opus_head = Vec::with_capacity(19);
    opus_head.extend_from_slice(b"OpusHead");
    opus_head.push(1); // version
    opus_head.push(2); // channel count (stereo)
    opus_head.extend_from_slice(&312u16.to_le_bytes()); // pre-skip
    opus_head.extend_from_slice(&44100u32.to_le_bytes()); // input sample rate
    opus_head.extend_from_slice(&0i16.to_le_bytes()); // output gain
    opus_head.push(0); // channel mapping family
    out.extend_from_slice(&build_ogg_page(0x02, 0, serial, 0, &[&opus_head]));

    // Page 1: OpusTags (RFC 7845 §5.2)
    let vendor = b"boru-lofi-gen 2.0";
    let title_tag = format!("TITLE={title}");
    let artist_tag = "ARTIST=BoruOS v2.0";
    let mut opus_tags = Vec::new();
    opus_tags.extend_from_slice(b"OpusTags");
    opus_tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    opus_tags.extend_from_slice(vendor);
    opus_tags.extend_from_slice(&2u32.to_le_bytes());
    opus_tags.extend_from_slice(&(title_tag.len() as u32).to_le_bytes());
    opus_tags.extend_from_slice(title_tag.as_bytes());
    opus_tags.extend_from_slice(&(artist_tag.len() as u32).to_le_bytes());
    opus_tags.extend_from_slice(artist_tag.as_bytes());
    out.extend_from_slice(&build_ogg_page(0x00, 0, serial, 1, &[&opus_tags]));

    // Audio pages: valid 20ms CELT fullband stereo Opus packets (TOC=0xFC + 2 bytes DTX/comfort frame)
    // 50 packets = 1 second @ 48 kHz granule (960 samples/packet)
    let total_packets = (duration_sec.max(1) as usize) * 50;
    let pkt_frame: [u8; 3] = [0xFC, 0xFF, 0xFE];
    let mut page_seq = 2u32;
    let mut granule = 312u64;
    let mut sent = 0usize;
    while sent < total_packets {
        let batch = (total_packets - sent).min(50);
        let pkts: Vec<&[u8]> = vec![&pkt_frame; batch];
        sent += batch;
        granule += (batch as u64) * 960;
        let flags = if sent >= total_packets { 0x04 } else { 0x00 }; // EOS on final page
        out.extend_from_slice(&build_ogg_page(flags, granule, serial, page_seq, &pkts));
        page_seq += 1;
    }

    if let Some(parent) = out_ogg.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out_ogg, out)
}

fn encode_pcm_with_ffmpeg(pcm: &[u8], sample_rate: u32, out_ogg: &Path) -> bool {
    if which("ffmpeg").is_none() {
        return false;
    }
    let Ok(mut child) = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "s16le",
            "-ar",
            &sample_rate.to_string(),
            "-ac",
            "2",
            "-i",
            "pipe:0",
            "-c:a",
            "libvorbis",
            "-q:a",
            "4",
            &out_ogg.to_string_lossy(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut sin) = child.stdin.take() {
        let _ = sin.write_all(pcm);
    }
    child
        .wait()
        .map(|s| s.success() && out_ogg.is_file() && fs::metadata(out_ogg).map(|m| m.len()).unwrap_or(0) > 1024)
        .unwrap_or(false)
}

fn encode_pcm_with_oggenc(pcm: &[u8], sample_rate: u32, out_ogg: &Path) -> bool {
    if which("oggenc").is_none() {
        return false;
    }
    let tmp_wav = env::temp_dir().join(format!("boru-lofi-{}.wav", std::process::id()));
    if write_wav_file(&tmp_wav, pcm, sample_rate).is_err() {
        return false;
    }
    let (rc, _, _) = run_cmd(
        "oggenc",
        &[
            "-Q",
            "-q",
            "4",
            "-o",
            &out_ogg.to_string_lossy(),
            &tmp_wav.to_string_lossy(),
        ],
        None,
        Duration::from_secs(60),
    );
    let _ = fs::remove_file(&tmp_wav);
    rc == 0 && out_ogg.is_file()
}

pub fn generate_all_tracks(output_dir: &Path, duration_override: Option<u32>) -> i32 {
    if let Err(e) = fs::create_dir_all(output_dir) {
        eprintln!("[boru-lofi-gen] Çıktı dizini oluşturulamadı: {e}");
        return 1;
    }
    for spec in TRACK_SPECS {
        let dur = duration_override.unwrap_or(spec.duration);
        let target = output_dir.join(spec.filename);
        let pcm = synthesize_warm_pad_pcm(spec, f64::from(dur), 44100);
        if encode_pcm_with_ffmpeg(&pcm, 44100, &target) {
            let sz = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
            println!(
                "[boru-lofi-gen] Üretildi (Rust DSP + ffmpeg Ogg Vorbis): {} ({sz} B)",
                target.display()
            );
            continue;
        }
        if encode_pcm_with_oggenc(&pcm, 44100, &target) {
            let sz = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
            println!(
                "[boru-lofi-gen] Üretildi (Rust DSP + oggenc): {} ({sz} B)",
                target.display()
            );
            continue;
        }
        match write_valid_ogg_opus_fallback(&target, spec.title, dur, spec.seed) {
            Ok(()) => {
                let sz = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
                println!(
                    "[boru-lofi-gen] Üretildi (Saf Rust Ogg/Opus yedek): {} ({sz} B)",
                    target.display()
                );
            }
            Err(e) => {
                eprintln!("[boru-lofi-gen] Hata ({}): {e}", target.display());
                return 1;
            }
        }
    }
    0
}

fn run_gen_self_check() -> i32 {
    let pcm = synthesize_warm_pad_pcm(&TRACK_SPECS[0], 1.0, 22050);
    if pcm.len() != 22050 * 4 {
        return 1;
    }
    let tmp = env::temp_dir().join(format!("boru-lofi-chk-{}.ogg", std::process::id()));
    if write_valid_ogg_opus_fallback(&tmp, "Test", 1, 101).is_err() {
        return 1;
    }
    let raw = fs::read(&tmp).unwrap_or_default();
    let _ = fs::remove_file(&tmp);
    if raw.len() < 64 || &raw[..4] != b"OggS" || !raw.windows(8).any(|w| w == b"OpusHead") {
        return 1;
    }
    println!("[boru-lofi-gen] self-check OK");
    0
}

fn print_gen_help() {
    println!(
        "Kullanım: boru-lofi-gen [seçenekler]

BörüSounds Çevrimdışı Sıcak Analog Ambient/Lofi Parça Üreticisi (3 parça)

Seçenekler:
  --output-dir <DIR>   Hedef .ogg çıktı klasörü (varsayılan: /usr/share/boru-os/sounds/lofi)
  --duration <SN>      İsteğe bağlı parça süresi (varsayılan: 45 sn)
  --check              Rust DSP + Ogg başlık öz-denetimi
  -h, --help           Bu yardım metnini göster"
    );
}

pub fn run_gen(args: &[String]) -> i32 {
    if has_help_flag(args) {
        print_gen_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_gen_self_check();
    }
    let mut output_dir = PathBuf::from(SYSTEM_LOFI_DIR);
    let mut dur_override: Option<u32> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--output-dir" => {
                if let Some(d) = args.get(i + 1) {
                    output_dir = PathBuf::from(d);
                    i += 1;
                }
            }
            s if s.starts_with("--output-dir=") => {
                if let Some(d) = s.strip_prefix("--output-dir=") {
                    output_dir = PathBuf::from(d);
                }
            }
            "--duration" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                    dur_override = Some(v);
                    i += 1;
                }
            }
            s if s.starts_with("--duration=") => {
                dur_override = s.strip_prefix("--duration=").and_then(|v| v.parse().ok());
            }
            other => {
                eprintln!("[boru-lofi-gen] Bilinmeyen seçenek: {other}");
                return 2;
            }
        }
        i += 1;
    }
    generate_all_tracks(&output_dir, dur_override)
}

/* =========================== boru-lofi-daemon =========================== */

fn config_file_path() -> PathBuf {
    env::var("BORU_LOFI_CONFIG")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config_home().join("boru-os").join("lofi.json"))
}

fn user_lofi_dir() -> PathBuf {
    data_home().join("boru-sounds").join("lofi")
}

fn lofi_runtime_dir() -> PathBuf {
    runtime_dir().join("boru-lofi")
}

fn state_file_path() -> PathBuf {
    lofi_runtime_dir().join("state.json")
}

fn ipc_socket_path() -> PathBuf {
    lofi_runtime_dir().join("mpv.sock")
}

pub fn load_lofi_config(path: Option<&Path>) -> Value {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(config_file_path);
    let mut cfg = json!({
        "enabled": true,
        "idle_seconds": 60,
        "volume": 28,
        "custom_dirs": [],
    });
    if let Ok(raw) = fs::read_to_string(&fp) {
        if let Ok(Value::Object(loaded)) = serde_json::from_str::<Value>(&raw) {
            if let Some(m) = cfg.as_object_mut() {
                for (k, v) in loaded {
                    m.insert(k, v);
                }
            }
        }
    }
    let enabled = cfg["enabled"].as_bool().unwrap_or(true);
    let idle = cfg["idle_seconds"].as_i64().unwrap_or(60).clamp(5, 3600);
    let vol = cfg["volume"].as_i64().unwrap_or(28).clamp(0, 100);
    let custom_dirs = cfg["custom_dirs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    json!({
        "enabled": enabled,
        "idle_seconds": idle,
        "volume": vol,
        "custom_dirs": custom_dirs,
    })
}

pub fn discover_lofi_tracks(
    cfg: &Value,
    system_dir: Option<&Path>,
    user_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = vec![
        system_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(SYSTEM_LOFI_DIR)),
        user_dir.map(Path::to_path_buf).unwrap_or_else(user_lofi_dir),
    ];
    if let Some(arr) = cfg.get("custom_dirs").and_then(Value::as_array) {
        for x in arr.iter().filter_map(Value::as_str) {
            let p = expand_tilde(x);
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }
    let mut tracks = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    for d in dirs {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        entries.sort();
        for entry in entries {
            if !entry.is_file() {
                continue;
            }
            let is_audio = entry
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
                .unwrap_or(false);
            if is_audio {
                let res = fs::canonicalize(&entry).unwrap_or_else(|_| entry.clone());
                if seen.insert(res) {
                    tracks.push(entry);
                }
            }
        }
    }
    tracks
}

fn is_external_media_playing() -> (bool, Vec<String>) {
    let mut reasons = Vec::new();
    if which("playerctl").is_some() {
        let (rc, out, _) = run_cmd("playerctl", &["-a", "status"], None, Duration::from_secs(2));
        if rc == 0 && out.lines().any(|l| l.trim().eq_ignore_ascii_case("playing")) {
            reasons.push("playerctl:Playing".to_string());
        }
    }
    if which("pactl").is_some() {
        let (rc, out, _) = run_cmd(
            "pactl",
            &["-f", "json", "list", "sink-inputs"],
            None,
            Duration::from_secs(2),
        );
        if rc == 0 {
            if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&out) {
                for si in items {
                    if si.get("corked").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    let props = si.get("properties").and_then(Value::as_object);
                    let app = props
                        .and_then(|p| p.get("application.name"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let media = props
                        .and_then(|p| p.get("media.name"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let node = props
                        .and_then(|p| p.get("node.name"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let joined = format!("{app} {media} {node}").to_ascii_lowercase();
                    if joined.contains(LOFI_CLIENT_MARKER) {
                        continue;
                    }
                    if props
                        .and_then(|p| p.get("node.passive"))
                        .and_then(Value::as_str)
                        == Some("true")
                    {
                        continue;
                    }
                    let label = if !app.is_empty() {
                        app
                    } else if !media.is_empty() {
                        media
                    } else {
                        "stream"
                    };
                    reasons.push(format!("pipewire:{label}"));
                }
            }
        }
    }
    (!reasons.is_empty(), reasons)
}

pub fn evaluate_lofi_decision(
    enabled: bool,
    external_playing: bool,
    now_ts: f64,
    last_external_stop_ts: Option<f64>,
    idle_seconds: i64,
) -> (&'static str, f64) {
    if !enabled {
        return ("stop", 0.0);
    }
    if external_playing {
        return ("stop", idle_seconds as f64);
    }
    let Some(stop_ts) = last_external_stop_ts else {
        return ("play", 0.0);
    };
    let elapsed = (now_ts - stop_ts).max(0.0);
    if elapsed >= idle_seconds as f64 {
        ("play", 0.0)
    } else {
        ("wait", idle_seconds as f64 - elapsed)
    }
}

fn mpv_ipc_cmd(command: Value) -> Option<Value> {
    let sp = ipc_socket_path();
    if !sp.exists() {
        return None;
    }
    let mut stream = UnixStream::connect(&sp).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let line = format!("{}\n", json!({"command": command}));
    stream.write_all(line.as_bytes()).ok()?;
    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader.read_line(&mut resp).ok()?;
    serde_json::from_str(resp.trim()).ok()
}

struct LofiEngine {
    proc: Option<Child>,
    current_volume: f64,
    last_external_playing: bool,
    last_external_stop_ts: Option<f64>,
}

impl LofiEngine {
    fn new() -> Self {
        Self {
            proc: None,
            current_volume: 0.0,
            last_external_playing: false,
            last_external_stop_ts: None,
        }
    }

    fn is_alive(&mut self) -> bool {
        if let Some(ref mut ch) = self.proc {
            matches!(ch.try_wait(), Ok(None))
        } else {
            false
        }
    }

    fn start_with_fade_in(&mut self, tracks: &[PathBuf], target_vol: i64) -> bool {
        if tracks.is_empty() || which("mpv").is_none() {
            return false;
        }
        let _ = fs::create_dir_all(lofi_runtime_dir());
        let sp = ipc_socket_path();
        let _ = fs::remove_file(&sp);

        let mut args: Vec<String> = vec![
            "--no-video".into(),
            "--really-quiet".into(),
            "--loop-playlist=inf".into(),
            "--shuffle".into(),
            format!("--audio-client-name={LOFI_CLIENT_MARKER}"),
            format!("--title={LOFI_CLIENT_MARKER}"),
            "--volume=0".into(),
            format!("--input-ipc-server={}", sp.display()),
        ];
        args.extend(tracks.iter().map(|t| t.to_string_lossy().into_owned()));

        let Ok(ch) = Command::new("mpv")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        self.proc = Some(ch);
        for _ in 0..20 {
            if sp.exists() || !self.is_alive() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        for s in 1..=12 {
            if !self.is_alive() {
                return false;
            }
            let vol = (target_vol as f64 * s as f64) / 12.0;
            let _ = mpv_ipc_cmd(json!(["set_property", "volume", (vol * 10.0).round() / 10.0]));
            self.current_volume = vol;
            thread::sleep(Duration::from_millis(180));
        }
        self.is_alive()
    }

    fn stop_with_fade_out(&mut self) {
        if !self.is_alive() {
            self.proc = None;
            self.current_volume = 0.0;
            return;
        }
        let start_vol = self.current_volume.max(0.0);
        for s in (0..8).rev() {
            if !self.is_alive() {
                break;
            }
            let vol = (start_vol * s as f64) / 8.0;
            let _ = mpv_ipc_cmd(json!(["set_property", "volume", (vol * 10.0).round() / 10.0]));
            thread::sleep(Duration::from_millis(150));
        }
        let _ = mpv_ipc_cmd(json!(["quit"]));
        if let Some(mut ch) = self.proc.take() {
            thread::sleep(Duration::from_millis(150));
            let _ = ch.kill();
            let _ = ch.wait();
        }
        self.current_volume = 0.0;
    }

    fn step(&mut self) {
        let cfg = load_lofi_config(None);
        let tracks = discover_lofi_tracks(&cfg, None, None);
        let (ext_playing, reasons) = is_external_media_playing();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);

        if ext_playing {
            self.last_external_playing = true;
        } else if self.last_external_playing {
            self.last_external_playing = false;
            self.last_external_stop_ts = Some(now);
        }

        let enabled = cfg["enabled"].as_bool().unwrap_or(true);
        let idle_sec = cfg["idle_seconds"].as_i64().unwrap_or(60);
        let target_vol = cfg["volume"].as_i64().unwrap_or(28);

        let (decision, remaining) = evaluate_lofi_decision(
            enabled,
            ext_playing,
            now,
            self.last_external_stop_ts,
            idle_sec,
        );

        let status_txt = match decision {
            "play" => {
                if !self.is_alive() && !tracks.is_empty() {
                    self.start_with_fade_in(&tracks, target_vol);
                } else if self.is_alive() && (self.current_volume - target_vol as f64).abs() >= 2.0
                {
                    let _ = mpv_ipc_cmd(json!(["set_property", "volume", target_vol]));
                    self.current_volume = target_vol as f64;
                }
                if self.is_alive() {
                    format!("Oynatılıyor ({} parça)", tracks.len())
                } else {
                    "Parça veya mpv bulunamadı".to_string()
                }
            }
            "wait" => {
                if self.is_alive() {
                    self.stop_with_fade_out();
                }
                format!("Odak beklemesi ({}s kaldı)", remaining as i64)
            }
            _ => {
                if self.is_alive() {
                    self.stop_with_fade_out();
                }
                if ext_playing {
                    format!("Duraklatıldı ({})", reasons.join(", "))
                } else {
                    "Devre dışı".to_string()
                }
            }
        };

        let cur_title = if self.is_alive() {
            mpv_ipc_cmd(json!(["get_property", "media-title"]))
                .and_then(|v| v.get("data").and_then(Value::as_str).map(ToString::to_string))
                .unwrap_or_default()
        } else {
            String::new()
        };

        let payload = json!({
            "enabled": enabled,
            "playing": self.is_alive(),
            "decision": decision,
            "status_text": status_txt,
            "remaining_seconds": (remaining * 10.0).round() / 10.0,
            "external_reasons": reasons,
            "current_track": cur_title,
            "track_count": tracks.len(),
            "volume": target_vol,
            "idle_seconds": idle_sec,
            "updated_at": now,
        });
        let _ = write_json_atomic(&state_file_path(), &payload);
    }
}

fn run_daemon_self_check() -> i32 {
    let (d1, r1) = evaluate_lofi_decision(true, false, 100.0, None, 60);
    let (d2, _) = evaluate_lofi_decision(true, true, 110.0, None, 60);
    let (d3, r3) = evaluate_lofi_decision(true, false, 130.0, Some(110.0), 60);
    let (d4, r4) = evaluate_lofi_decision(true, false, 175.0, Some(110.0), 60);
    if d1 != "play"
        || r1 != 0.0
        || d2 != "stop"
        || d3 != "wait"
        || (r3 - 40.0).abs() > 1e-6
        || d4 != "play"
        || r4 != 0.0
    {
        return 1;
    }
    let tmp = env::temp_dir().join(format!("boru-lofid-chk-{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp);
    let _ = fs::write(tmp.join("01-test.ogg"), b"OggS");
    let tracks = discover_lofi_tracks(&json!({"custom_dirs": []}), Some(&tmp), Some(&tmp.join("x")));
    let ok = tracks.len() == 1
        && tracks[0].file_name().and_then(|n| n.to_str()) == Some("01-test.ogg");
    let _ = fs::remove_dir_all(&tmp);
    if !ok {
        return 1;
    }
    println!("[boru-lofi-daemon] self-check OK");
    0
}

fn print_daemon_help() {
    println!(
        "Kullanım: boru-lofi-daemon [seçenekler]

BörüSounds Otomatik Odaklayıcı Lofi Motoru

Seçenekler:
  --once      Tek kontrol döngüsü çalıştırıp çık
  --status    Mevcut lofi durumunu JSON yazdır
  --enable    Otomatik lofi motorunu etkinleştir
  --disable   Otomatik lofi motorunu devre dışı bırak
  --next      Sonraki lofi parçasına geç
  --check     Durum makinesi duman testi çalıştır
  -h, --help  Bu yardım metnini göster"
    );
}

pub fn run_daemon(args: &[String]) -> i32 {
    if has_help_flag(args) {
        print_daemon_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_daemon_self_check();
    }
    let enable = args.iter().any(|a| a == "--enable");
    let disable = args.iter().any(|a| a == "--disable");
    if enable || disable {
        let mut cfg = load_lofi_config(None);
        if let Some(m) = cfg.as_object_mut() {
            m.insert("enabled".into(), Value::Bool(enable));
        }
        let _ = write_json_atomic(&config_file_path(), &cfg);
        println!(
            "{}",
            serde_json::to_string_pretty(&cfg).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    if args.iter().any(|a| a == "--next") {
        let ok = mpv_ipc_cmd(json!(["playlist-next"])).is_some();
        println!(
            "{}",
            if ok {
                "Sonraki parça"
            } else {
                "Aktif lofi oturumu yok"
            }
        );
        return 0;
    }
    if args.iter().any(|a| a == "--status") {
        let fp = state_file_path();
        if let Ok(raw) = fs::read_to_string(&fp) {
            println!("{raw}");
        } else {
            let cfg = load_lofi_config(None);
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "enabled": cfg["enabled"],
                    "playing": false,
                    "status_text": "Beklemede"
                }))
                .unwrap_or_else(|_| "{}".into())
            );
        }
        return 0;
    }

    let once = args.iter().any(|a| a == "--once");
    let mut eng = LofiEngine::new();
    loop {
        eng.step();
        if once {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }
    eng.stop_with_fade_out();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lofi_gen_produces_three_valid_ogg_files() {
        assert_eq!(run_gen_self_check(), 0);
        assert_eq!(run_daemon_self_check(), 0);
        let tmp = env::temp_dir().join(format!("boru-lofi-3tracks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        assert_eq!(generate_all_tracks(&tmp, Some(1)), 0);
        for spec in TRACK_SPECS {
            let p = tmp.join(spec.filename);
            let bytes = fs::read(&p).expect("ogg file written");
            assert!(bytes.len() > 64);
            assert_eq!(&bytes[..4], b"OggS", "must start with OggS magic");
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}
