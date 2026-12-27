//! `boru-golged` — Gölge hardware-accelerated rolling replay buffer daemon (`wf-recorder` + `ffmpeg`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use chrono::Local;
use serde_json::{json, Value};

use crate::common::{
    config_home, has_help_flag, home_dir, read_trimmed, run_cmd, runtime_dir, which, SIGTERM,
};
use crate::{dropd, ffi};

fn config_path() -> PathBuf {
    config_home().join("boru-os").join("golge.json")
}

fn golge_runtime_dir() -> PathBuf {
    runtime_dir().join("boru-golge")
}

fn segments_dir() -> PathBuf {
    golge_runtime_dir().join("segments")
}

fn pid_file_path() -> PathBuf {
    golge_runtime_dir().join("golged.pid")
}

fn videos_dir() -> PathBuf {
    env::var("BORU_GOLGE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join("Videos").join("BoruGolge"))
}

pub fn load_config(path: Option<&Path>) -> Value {
    let fp = path.map(Path::to_path_buf).unwrap_or_else(config_path);
    let mut cfg = json!({
        "duration_seconds": 60,
        "segment_seconds": 5,
        "fps": 60,
        "audio": true,
        "encoder": "auto",
        "auto_drop": true,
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
    let dur = cfg["duration_seconds"]
        .as_i64()
        .unwrap_or(60)
        .clamp(15, 300);
    let seg = cfg["segment_seconds"].as_i64().unwrap_or(5).clamp(2, 10);
    let fps = cfg["fps"].as_i64().unwrap_or(60).clamp(30, 144);
    if let Some(m) = cfg.as_object_mut() {
        m.insert("duration_seconds".into(), json!(dur));
        m.insert("segment_seconds".into(), json!(seg));
        m.insert("fps".into(), json!(fps));
    }
    cfg
}

fn first_render_node() -> String {
    if let Ok(rd) = fs::read_dir("/dev/dri") {
        let mut nodes: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("renderD"))
                    .unwrap_or(false)
            })
            .collect();
        nodes.sort();
        if let Some(first) = nodes.into_iter().next() {
            return first.to_string_lossy().into_owned();
        }
    }
    "/dev/dri/renderD128".to_string()
}

pub fn select_hw_encoder(
    preferred: &str,
    available_encoders_text: Option<&str>,
    has_vaapi_dev: Option<bool>,
    has_nvidia_dev: Option<bool>,
) -> (&'static str, Vec<String>) {
    match preferred {
        "h264_vaapi" | "vaapi" => {
            return (
                "h264_vaapi",
                vec!["-c".into(), "h264_vaapi".into(), "-d".into(), first_render_node()],
            );
        }
        "h264_nvenc" | "nvenc" => {
            return ("h264_nvenc", vec!["-c".into(), "h264_nvenc".into()]);
        }
        "libx264" | "cpu" => {
            return (
                "libx264",
                vec![
                    "-c".into(),
                    "libx264".into(),
                    "-p".into(),
                    "preset=ultrafast".into(),
                    "-p".into(),
                    "tune=zerolatency".into(),
                ],
            );
        }
        _ => {}
    }

    let queried;
    let enc_txt = match available_encoders_text {
        Some(t) => t,
        None => {
            if which("ffmpeg").is_some() {
                let (_, out, _) = run_cmd(
                    "ffmpeg",
                    &["-hide_banner", "-encoders"],
                    None,
                    Duration::from_secs(4),
                );
                queried = out;
                &queried
            } else {
                ""
            }
        }
    };
    let enc_low = enc_txt.to_ascii_lowercase();

    let vaapi_ok = match has_vaapi_dev {
        Some(v) => v,
        None => fs::read_dir("/dev/dri")
            .ok()
            .map(|rd| {
                rd.filter_map(Result::ok).any(|e| {
                    e.file_name()
                        .to_str()
                        .map(|n| n.starts_with("renderD"))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false),
    };
    let nvidia_ok = match has_nvidia_dev {
        Some(v) => v,
        None => Path::new("/dev/nvidia0").exists() || which("nvidia-smi").is_some(),
    };

    if vaapi_ok && enc_low.contains("h264_vaapi") {
        let dev = if has_vaapi_dev == Some(true) {
            "/dev/dri/renderD128".to_string()
        } else {
            first_render_node()
        };
        return (
            "h264_vaapi",
            vec!["-c".into(), "h264_vaapi".into(), "-d".into(), dev],
        );
    }
    if nvidia_ok && enc_low.contains("h264_nvenc") {
        return ("h264_nvenc", vec!["-c".into(), "h264_nvenc".into()]);
    }
    (
        "libx264",
        vec![
            "-c".into(),
            "libx264".into(),
            "-p".into(),
            "preset=ultrafast".into(),
            "-p".into(),
            "tune=zerolatency".into(),
        ],
    )
}

pub fn prune_ring_segments(seg_dir: &Path, max_keep: usize) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(seg_dir) else {
        return Vec::new();
    };
    let mut segs: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("seg_") && n.ends_with(".ts"))
                .unwrap_or(false)
        })
        .collect();
    segs.sort();
    if segs.len() > max_keep {
        let drop_n = segs.len() - max_keep;
        for old in &segs[..drop_n] {
            let _ = fs::remove_file(old);
        }
        segs = segs[drop_n..].to_vec();
    }
    segs
}

pub fn build_concat_manifest(segments: &[PathBuf], manifest_path: &Path) -> std::io::Result<PathBuf> {
    let mut lines = Vec::new();
    for p in segments {
        if p.is_file() && fs::metadata(p).map(|m| m.len()).unwrap_or(0) > 0 {
            let abs = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            lines.push(format!("file '{}'", abs.display()));
        }
    }
    fs::write(manifest_path, format!("{}\n", lines.join("\n")))?;
    Ok(manifest_path.to_path_buf())
}

pub fn save_replay_clip(cfg_opt: Option<&Value>) -> (bool, Option<PathBuf>, String) {
    let owned_cfg;
    let cfg = match cfg_opt {
        Some(c) => c,
        None => {
            owned_cfg = load_config(None);
            &owned_cfg
        }
    };
    let dur = cfg["duration_seconds"].as_u64().unwrap_or(60) as usize;
    let seg_sec = cfg["segment_seconds"].as_u64().unwrap_or(5).max(1) as usize;
    let max_segs = ((dur / seg_sec) + 1).max(2);

    let sdir = segments_dir();
    let segs = prune_ring_segments(&sdir, max_segs + 1);
    let usable_slice = if segs.len() > 2 {
        &segs[..segs.len() - 1]
    } else {
        &segs[..]
    };
    let usable: Vec<PathBuf> = usable_slice
        .iter()
        .filter(|s| s.is_file() && fs::metadata(s).map(|m| m.len()).unwrap_or(0) > 1024)
        .cloned()
        .collect();
    if usable.is_empty() {
        return (
            false,
            None,
            "Tamponda henüz birleştirilecek Gölge segmenti yok.".to_string(),
        );
    }
    if which("ffmpeg").is_none() {
        return (false, None, "ffmpeg kurulu değil.".to_string());
    }
    let out_dir = videos_dir();
    let _ = fs::create_dir_all(&out_dir);
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let out_mp4 = out_dir.join(format!("golge-{stamp}.mp4"));
    let manifest = golge_runtime_dir().join(format!("concat-{}.txt", std::process::id()));
    let tail_start = usable.len().saturating_sub(max_segs);
    if let Err(e) = build_concat_manifest(&usable[tail_start..], &manifest) {
        return (false, None, format!("Manifest yazılamadı: {e}"));
    }

    let m_str = manifest.to_string_lossy().into_owned();
    let o_str = out_mp4.to_string_lossy().into_owned();
    let (rc, _, err) = run_cmd(
        "ffmpeg",
        &[
            "-y",
            "-v",
            "error",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
            &m_str,
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            &o_str,
        ],
        None,
        Duration::from_secs(30),
    );
    let _ = fs::remove_file(&manifest);
    if rc != 0 || !out_mp4.is_file() {
        return (
            false,
            None,
            if err.trim().is_empty() {
                "Klip birleştirilemedi".to_string()
            } else {
                err.trim().to_string()
            },
        );
    }
    if cfg.get("auto_drop").and_then(Value::as_bool).unwrap_or(true) {
        let _ = dropd::push_paths(std::slice::from_ref(&out_mp4), "boru-golge");
    }
    let fname = out_mp4
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("golge.mp4");
    (
        true,
        Some(out_mp4.clone()),
        format!("Son {dur}s klip kaydedildi: {fname}"),
    )
}

fn stop_child(child: &mut Option<Child>) {
    if let Some(mut ch) = child.take() {
        let _ = ch.kill();
        let _ = ch.wait();
    }
}

fn cmd_run_daemon() -> i32 {
    if which("wf-recorder").is_none() || which("ffmpeg").is_none() {
        eprintln!("[boru-golged] Hata: wf-recorder ve ffmpeg gereklidir.");
        return 1;
    }
    let cfg = load_config(None);
    let sdir = segments_dir();
    let _ = fs::create_dir_all(&sdir);
    if let Ok(rd) = fs::read_dir(&sdir) {
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("seg_") && n.ends_with(".ts"))
                .unwrap_or(false)
            {
                let _ = fs::remove_file(p);
            }
        }
    }
    let _ = fs::write(pid_file_path(), format!("{}\n", std::process::id()));

    let preferred = cfg["encoder"].as_str().unwrap_or("auto");
    let (enc_name, enc_args) = select_hw_encoder(preferred, None, None, None);
    let seg_sec = cfg["segment_seconds"].as_u64().unwrap_or(5).max(1) as usize;
    let dur = cfg["duration_seconds"].as_u64().unwrap_or(60) as usize;
    let max_keep = ((dur / seg_sec) + 2).max(3);
    let fps = cfg["fps"].as_u64().unwrap_or(60).to_string();

    let mut wf_args: Vec<String> = Vec::new();
    if cfg.get("audio").and_then(Value::as_bool).unwrap_or(true) {
        wf_args.push("-a".into());
    }
    wf_args.extend(enc_args);
    wf_args.extend([
        "-r".into(),
        fps,
        "-m".into(),
        "mpegts".into(),
        "-f".into(),
        "-".into(),
    ]);

    let seg_pattern = sdir.join("seg_%05d.ts").to_string_lossy().into_owned();
    let ff_args = [
        "-y",
        "-v",
        "error",
        "-i",
        "pipe:0",
        "-c",
        "copy",
        "-f",
        "segment",
        "-segment_time",
        &seg_sec.to_string(),
        "-reset_timestamps",
        "1",
        &seg_pattern,
    ];

    let mut wf_proc = match Command::new("wf-recorder")
        .args(&wf_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("[boru-golged] wf-recorder başlatılamadı: {e}");
            let _ = fs::remove_file(pid_file_path());
            return 1;
        }
    };

    let wf_stdout = wf_proc.as_mut().and_then(|c| c.stdout.take());
    let mut ff_proc = match wf_stdout {
        Some(out) => Command::new("ffmpeg")
            .args(ff_args)
            .stdin(Stdio::from(out))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok(),
        None => None,
    };

    if ff_proc.is_none() {
        stop_child(&mut wf_proc);
        let _ = fs::remove_file(pid_file_path());
        eprintln!("[boru-golged] ffmpeg segment borusu başlatılamadı.");
        return 1;
    }

    println!("[boru-golged] Tampon aktif ({enc_name}, {dur}s halka)");
    loop {
        let _ = prune_ring_segments(&sdir, max_keep);
        let wf_dead = wf_proc
            .as_mut()
            .and_then(|c| c.try_wait().ok())
            .flatten()
            .is_some();
        let ff_dead = ff_proc
            .as_mut()
            .and_then(|c| c.try_wait().ok())
            .flatten()
            .is_some();
        if wf_dead || ff_dead {
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }

    stop_child(&mut wf_proc);
    stop_child(&mut ff_proc);
    let _ = fs::remove_file(pid_file_path());
    0
}

fn cmd_stop_daemon() -> i32 {
    let pf = pid_file_path();
    let Some(pid_str) = read_trimmed(&pf) else {
        println!("[boru-golged] Çalışan örnek bulunamadı.");
        return 0;
    };
    let Ok(pid) = pid_str.parse::<i32>() else {
        let _ = fs::remove_file(&pf);
        return 0;
    };
    let cmdline = fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    if cmdline.contains("boru-golged") || cmdline.contains("boru-core") {
        let _ = ffi::kill_pid(pid, SIGTERM);
        println!("[boru-golged] Durdurma sinyali gönderildi (PID {pid}).");
    }
    let _ = fs::remove_file(&pf);
    0
}

pub fn run_self_check() -> i32 {
    let (e1, a1) = select_hw_encoder(
        "auto",
        Some(" V.... h264_vaapi  h264_nvenc "),
        Some(true),
        Some(false),
    );
    let (e2, _) = select_hw_encoder("auto", Some(" V.... h264_nvenc "), Some(false), Some(true));
    let (e3, _) = select_hw_encoder("auto", Some(""), Some(false), Some(false));
    if e1 != "h264_vaapi" || !a1.iter().any(|x| x == "-c") || e2 != "h264_nvenc" || e3 != "libx264"
    {
        return 1;
    }
    let tmp = env::temp_dir().join(format!("boru-golge-chk-{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp);
    for i in 0..16 {
        let _ = fs::write(tmp.join(format!("seg_{i:05}.ts")), b"TSDATA");
    }
    let kept = prune_ring_segments(&tmp, 13);
    let mf = tmp.join("list.txt");
    let mf_ok = build_concat_manifest(&kept, &mf).is_ok()
        && fs::read_to_string(&mf)
            .map(|s| s.lines().count() == 13)
            .unwrap_or(false);
    let first_ok = kept
        .first()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        == Some("seg_00003.ts");
    let _ = fs::remove_dir_all(&tmp);
    if kept.len() != 13 || !first_ok || !mf_ok {
        return 1;
    }
    println!("[boru-golged] self-check OK");
    0
}

fn print_help() {
    println!(
        "Kullanım: boru-golged [komut] [seçenekler]

Gölge — Donanım Hızlandırmalı Son 60 Saniye Döngüsel Replay Tamponu

Komutlar:
  run | start    60 sn döngüsel tamponu başlat (varsayılan)
  stop           Çalışan boru-golged tamponunu durdur
  save           Son 60 saniyeyi MP4 olarak kaydet ve BörüDrop'a gönder
  status         Tampon ve donanım kodlayıcı durumunu JSON yazdır

Seçenekler:
  --check        Tampon & kodlayıcı duman testi çalıştır
  -h, --help     Bu yardım metnini göster"
    );
}

pub fn run(args: &[String]) -> i32 {
    if has_help_flag(args) {
        print_help();
        return 0;
    }
    if args.iter().any(|a| a == "--check") {
        return run_self_check();
    }
    match args.first().map(String::as_str) {
        Some("save") => {
            let (ok, path, msg) = save_replay_clip(None);
            if ok {
                if let Some(p) = path {
                    println!("{}", p.display());
                } else {
                    println!("{msg}");
                }
                0
            } else {
                eprintln!("{msg}");
                1
            }
        }
        Some("stop") => cmd_stop_daemon(),
        Some("status") => {
            let cfg = load_config(None);
            let (enc, _) =
                select_hw_encoder(cfg["encoder"].as_str().unwrap_or("auto"), None, None, None);
            let pid = read_trimmed(&pid_file_path()).and_then(|s| s.parse::<i32>().ok());
            let alive = pid.map(|p| ffi::kill_pid(p, 0)).unwrap_or(false);
            let segs = prune_ring_segments(&segments_dir(), 1000).len();
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "running": alive,
                    "pid": pid,
                    "encoder": enc,
                    "segments": segs,
                    "config": cfg,
                }))
                .unwrap_or_else(|_| "{}".into())
            );
            0
        }
        None | Some("run") | Some("start") => cmd_run_daemon(),
        Some(other) => {
            eprintln!("[boru-golged] Bilinmeyen komut: '{other}'. Yardım için: boru-golged --help");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golged_encoder_and_ring_buffer() {
        assert_eq!(run_self_check(), 0);
    }
}
