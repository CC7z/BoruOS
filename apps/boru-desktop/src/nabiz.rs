//! boru-nabiz — Sistem Nabız: Live `/proc/stat`, `/proc/meminfo`, `/sys/class/thermal`,
//! `/proc/<pid>`, disk mounts, network sockets (`ss`), and LAN control monitor.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use boru_ui_rs::{format_bytes, load_palette, BoruWindowShell, ThemeController};
use gtk4::glib;
use gtk4::pango;
use gtk4::prelude::*;
use gtk4::{
    Application, Box as GtkBox, Button, DrawingArea, Entry, Label, ListBox, ListBoxRow,
    Orientation, ProgressBar,
};
use serde_json::Value;

use crate::ffi::statvfs_bytes;
use crate::ui_common::{
    clear_box, clear_listbox, format_rate, is_root, make_badge, make_btn, make_card,
    make_empty_state, make_kv_row, make_metric_card, make_page_box, parse_hex_rgb, run_cmd_status,
    run_json_cmd, which_exists, wrap_scroll, V2ShellLayout,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct CpuTimes {
    pub total: u64,
    pub idle: u64,
}

pub fn read_cpu_times() -> CpuTimes {
    let Ok(raw) = fs::read_to_string("/proc/stat") else {
        return CpuTimes::default();
    };
    let Some(first) = raw.lines().next() else {
        return CpuTimes::default();
    };
    let nums: Vec<u64> = first
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if nums.len() < 4 {
        return CpuTimes::default();
    }
    let idle = nums[3].saturating_add(nums.get(4).copied().unwrap_or(0));
    let total: u64 = nums.iter().copied().sum();
    CpuTimes { total, idle }
}

pub fn compute_cpu_pct(prev: CpuTimes, cur: CpuTimes) -> f64 {
    let dt = cur.total.saturating_sub(prev.total);
    let di = cur.idle.saturating_sub(prev.idle);
    if dt == 0 {
        0.0
    } else {
        ((dt.saturating_sub(di)) as f64 / (dt as f64) * 100.0).clamp(0.0, 100.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MemStats {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub pct: f64,
}

pub fn read_meminfo() -> MemStats {
    let Ok(raw) = fs::read_to_string("/proc/meminfo") else {
        return MemStats::default();
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    let mut free_kb = 0u64;
    for line in raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else { continue };
        let val = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        match k {
            "MemTotal:" => total_kb = val,
            "MemAvailable:" => avail_kb = val,
            "MemFree:" => free_kb = val,
            _ => {}
        }
    }
    if avail_kb == 0 {
        avail_kb = free_kb;
    }
    let total_bytes = total_kb.saturating_mul(1024);
    let avail_bytes = avail_kb.saturating_mul(1024).min(total_bytes);
    let used_bytes = total_bytes.saturating_sub(avail_bytes);
    let pct = if total_bytes > 0 {
        (used_bytes as f64 / total_bytes as f64) * 100.0
    } else {
        0.0
    };
    MemStats {
        total_bytes,
        used_bytes,
        pct,
    }
}

pub fn read_thermal_zones() -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let dir = Path::new("/sys/class/thermal");
    if let Ok(rd) = fs::read_dir(dir) {
        let mut paths: Vec<_> = rd.filter_map(|e| e.ok().map(|x| x.path())).collect();
        paths.sort();
        for p in paths {
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !fname.starts_with("thermal_zone") {
                continue;
            }
            let Ok(temp_raw) = fs::read_to_string(p.join("temp")) else {
                continue;
            };
            let Ok(milli) = temp_raw.trim().parse::<f64>() else {
                continue;
            };
            if !(0.0..=150_000.0).contains(&milli) {
                continue;
            }
            let ztype = fs::read_to_string(p.join("type"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| fname.to_string());
            out.push((ztype, milli / 1000.0));
        }
    }
    out
}

pub fn read_net_totals() -> (u64, u64) {
    let Ok(raw) = fs::read_to_string("/proc/net/dev") else {
        return (0, 0);
    };
    let mut rx_sum = 0u64;
    let mut tx_sum = 0u64;
    for line in raw.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if cols.len() >= 9 {
            rx_sum = rx_sum.saturating_add(cols[0]);
            tx_sum = tx_sum.saturating_add(cols[8]);
        }
    }
    (rx_sum, tx_sum)
}

#[derive(Clone, Debug)]
pub struct DiskMount {
    pub device: String,
    pub mountpoint: String,
    pub fstype: String,
    pub total: u64,
    pub used: u64,
}

pub fn read_disk_mounts() -> Vec<DiskMount> {
    let Ok(raw) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let (dev, mp, fstype) = (cols[0], cols[1], cols[2]);
        if !dev.starts_with("/dev/") || !seen.insert(mp.to_string()) {
            continue;
        }
        if let Some((total, avail)) = statvfs_bytes(mp) {
            if total == 0 {
                continue;
            }
            out.push(DiskMount {
                device: dev.to_string(),
                mountpoint: mp.to_string(),
                fstype: fstype.to_string(),
                total,
                used: total.saturating_sub(avail),
            });
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct ProcEntry {
    pub pid: i32,
    pub name: String,
    pub user: String,
    pub rss_bytes: u64,
    pub state: String,
    pub cpu_ticks: u64,
}

fn load_uid_map() -> HashMap<u32, String> {
    let mut map = HashMap::new();
    if let Ok(raw) = fs::read_to_string("/etc/passwd") {
        for line in raw.lines() {
            let mut parts = line.split(':');
            if let (Some(name), Some(_), Some(uid_s)) = (parts.next(), parts.next(), parts.next()) {
                if let Ok(uid) = uid_s.parse::<u32>() {
                    map.insert(uid, name.to_string());
                }
            }
        }
    }
    map
}

pub fn collect_processes(limit: usize) -> Vec<ProcEntry> {
    let uid_map = load_uid_map();
    let Ok(rd) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in rd.flatten() {
        let fname = entry.file_name();
        let Some(pid_str) = fname.to_str() else { continue };
        let Ok(pid) = pid_str.parse::<i32>() else { continue };
        let pdir = entry.path();

        let name = fs::read_to_string(pdir.join("comm"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "?".into());

        let mut rss_kb = 0u64;
        let mut uid = 0u32;
        let mut state = String::from("?");
        if let Ok(status) = fs::read_to_string(pdir.join("status")) {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    rss_kb = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                } else if let Some(rest) = line.strip_prefix("Uid:") {
                    uid = rest
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                } else if let Some(rest) = line.strip_prefix("State:") {
                    state = rest.split_whitespace().next().unwrap_or("?").to_string();
                }
            }
        }

        let mut cpu_ticks = 0u64;
        if let Ok(stat) = fs::read_to_string(pdir.join("stat")) {
            if let Some(rparen) = stat.rfind(')') {
                let after: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
                let utime = after.get(11).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                let stime = after.get(12).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                cpu_ticks = utime.saturating_add(stime);
            }
        }

        let user = uid_map
            .get(&uid)
            .cloned()
            .unwrap_or_else(|| uid.to_string());
        items.push(ProcEntry {
            pid,
            name,
            user,
            rss_bytes: rss_kb.saturating_mul(1024),
            state,
            cpu_ticks,
        });
    }
    items.sort_by(|a, b| {
        b.rss_bytes
            .cmp(&a.rss_bytes)
            .then_with(|| b.cpu_ticks.cmp(&a.cpu_ticks))
    });
    items.truncate(limit);
    items
}

#[derive(Clone, Debug)]
pub struct SocketRow {
    pub proto: String,
    pub state: String,
    pub local: String,
    pub remote: String,
    pub process: String,
    pub pid: Option<i32>,
}

pub fn parse_ss_output(raw: &str) -> Vec<SocketRow> {
    let mut rows = Vec::new();
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.len() < 5 {
            continue;
        }
        let proto = parts[0].to_ascii_uppercase();
        let state = parts[1].to_string();
        let local = parts[4].to_string();
        let remote = parts.get(5).copied().unwrap_or("*").to_string();
        let mut process = String::from("sistem");
        let mut pid = None;
        if let Some(idx) = s.find("((\"") {
            let tail = &s[idx + 3..];
            if let Some(end_q) = tail.find('"') {
                process = tail[..end_q].to_string();
            }
            if let Some(pidx) = tail.find("pid=") {
                let ptail = &tail[pidx + 4..];
                let num: String = ptail.chars().take_while(|c| c.is_ascii_digit()).collect();
                pid = num.parse::<i32>().ok();
            }
        }
        rows.push(SocketRow {
            proto,
            state,
            local,
            remote,
            process,
            pid,
        });
    }
    rows
}

fn collect_sockets() -> Vec<SocketRow> {
    if !which_exists("ss") {
        return Vec::new();
    }
    let (rc, out, _) = run_cmd_status("ss", &["-tunapH"]);
    if rc == 0 {
        parse_ss_output(&out)
    } else {
        Vec::new()
    }
}

fn kill_pid(pid: i32, force: bool) -> (bool, String) {
    let sig = if force { "-9" } else { "-15" };
    let pid_s = pid.to_string();
    let (rc, _, err) = run_cmd_status("kill", &[sig, &pid_s]);
    if rc == 0 {
        return (true, format!("PID {pid} sonlandırıldı"));
    }
    if !is_root() && which_exists("pkexec") {
        let (rc2, _, err2) = run_cmd_status("pkexec", &["kill", sig, &pid_s]);
        if rc2 == 0 {
            return (true, format!("PID {pid} yetkili olarak sonlandırıldı"));
        }
        return (
            false,
            if err2.trim().is_empty() {
                "Yetki reddedildi".into()
            } else {
                err2.trim().to_string()
            },
        );
    }
    (false, err.trim().to_string())
}

fn build_sparkline(history: Rc<RefCell<Vec<f64>>>, theme: ThemeController, role: &'static str) -> DrawingArea {
    let da = DrawingArea::new();
    da.set_content_height(68);
    da.set_hexpand(true);
    da.set_draw_func(move |_area, cr, w, h| {
        let pal = load_palette(&theme.mode());
        let (br, bg, bb) = parse_hex_rgb(&pal.input);
        let (fr, fg, fb) = parse_hex_rgb(if role == "ok" { &pal.ok } else { &pal.info });

        // Flat matte 0px borderless canvas
        cr.set_source_rgb(br, bg, bb);
        cr.rectangle(0.0, 0.0, f64::from(w), f64::from(h));
        let _ = cr.fill();

        let vals = history.borrow();
        if vals.len() < 2 {
            return;
        }
        cr.set_source_rgb(fr, fg, fb);
        cr.set_line_width(2.2);
        let step = f64::from(w) / ((vals.len() - 1) as f64);
        for (idx, &v) in vals.iter().enumerate() {
            let x = (idx as f64) * step;
            let y = f64::from(h) - 6.0 - (v.clamp(0.0, 100.0) / 100.0) * f64::from((h - 12).max(1));
            if idx == 0 {
                cr.move_to(x, y);
            } else {
                cr.line_to(x, y);
            }
        }
        let _ = cr.stroke();
    });
    da
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.nabiz")
        .build();
    app.connect_activate(|a| {
        let theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "Sistem Nabız",
            "Canlı Donanım, Süreç, Termal & Ağ Röntgeni",
            1160,
            740,
            true,
        );

        let active_tab = Rc::new(RefCell::new(String::from("overview")));
        let prev_cpu = Rc::new(RefCell::new(read_cpu_times()));
        let prev_net = Rc::new(RefCell::new(read_net_totals()));
        let cpu_hist = Rc::new(RefCell::new(vec![0.0f64; 40]));
        let ram_hist = Rc::new(RefCell::new(vec![0.0f64; 40]));

        let footer = GtkBox::new(Orientation::Vertical, 6);
        let btn_refresh = make_btn("Yenile", "primary");
        footer.append(&btn_refresh);

        let active_tab_cb = active_tab.clone();
        let layout = V2ShellLayout::new(
            &[
                ("overview", "Genel Bakış"),
                ("procs", "Süreçler"),
                ("disk", "Disk & Termal"),
                ("xray", "Ağ & Port Röntgeni"),
                ("lan", "Yerel Ağ Kontrolü"),
            ],
            "Sistem Nabız",
            "Canlı Telemetri",
            Some(footer.upcast_ref()),
            210,
            Some(Rc::new(move |k| {
                *active_tab_cb.borrow_mut() = k.to_string();
            })),
        );

        // ---- Tab 1: Overview ----
        let p_ov = make_page_box();
        let mrow = GtkBox::new(Orientation::Horizontal, 10);
        let (c_cpu, m_cpu, m_cpu_sub) = make_metric_card("CPU Kullanımı", "--%", "Sıcaklık: —");
        let (c_ram, m_ram, m_ram_sub) = make_metric_card("Bellek (RAM)", "--%", "-- / --");
        let (c_pwr, m_pwr, m_pwr_sub) = make_metric_card("Güç & Profil", "—", "Profil: —");
        let (c_net, m_net, m_net_sub) = make_metric_card("Ağ Hızı", "↓ 0 B/s", "↑ 0 B/s");
        mrow.append(&c_cpu);
        mrow.append(&c_ram);
        mrow.append(&c_pwr);
        mrow.append(&c_net);
        p_ov.append(&mrow);

        let charts = GtkBox::new(Orientation::Horizontal, 10);
        let (cc1, cc1_in) = make_card(Some("CPU Yük Geçmişi"), true);
        cc1.set_hexpand(true);
        let cpu_spark = build_sparkline(cpu_hist.clone(), theme.clone(), "info");
        cc1_in.append(&cpu_spark);

        let (cc2, cc2_in) = make_card(Some("RAM Kullanım Geçmişi"), true);
        cc2.set_hexpand(true);
        let ram_spark = build_sparkline(ram_hist.clone(), theme.clone(), "ok");
        cc2_in.append(&ram_spark);
        charts.append(&cc1);
        charts.append(&cc2);
        p_ov.append(&charts);

        let (node_card, node_box) = make_card(Some("BörüNode Sunucu Düğümleri (cgroups v2)"), true);
        p_ov.append(&node_card);
        layout.stack.add_named(&wrap_scroll(&p_ov), Some("overview"));

        // ---- Tab 2: Processes ----
        let p_procs = make_page_box();
        let pbar = GtkBox::new(Orientation::Horizontal, 8);
        let proc_search = Entry::new();
        proc_search.set_placeholder_text(Some("Süreç adı veya PID filtrele..."));
        proc_search.set_hexpand(true);
        let btn_proc_ref = make_btn("Yenile", "default");
        pbar.append(&proc_search);
        pbar.append(&btn_proc_ref);
        p_procs.append(&pbar);
        let proc_list = ListBox::new();
        p_procs.append(&wrap_scroll(&proc_list));
        layout.stack.add_named(&p_procs, Some("procs"));

        // ---- Tab 3: Disk & Thermal ----
        let p_dt = make_page_box();
        let (th_card, thermal_box) = make_card(Some("Termal Sensörler (/sys/class/thermal)"), true);
        let (dk_card, disk_box) = make_card(Some("Bağlı Disk Bölümleri (/proc/mounts)"), true);
        p_dt.append(&th_card);
        p_dt.append(&dk_card);
        layout.stack.add_named(&wrap_scroll(&p_dt), Some("disk"));

        // ---- Tab 4: X-Ray Sockets ----
        let p_xray = make_page_box();
        let xbar = GtkBox::new(Orientation::Horizontal, 8);
        let xray_search = Entry::new();
        xray_search.set_placeholder_text(Some("Port, IP veya süreç filtrele..."));
        xray_search.set_hexpand(true);
        let btn_xray_ref = make_btn("Portları Tara", "primary");
        xbar.append(&xray_search);
        xbar.append(&btn_xray_ref);
        p_xray.append(&xbar);
        let xray_list = ListBox::new();
        p_xray.append(&wrap_scroll(&xray_list));
        layout.stack.add_named(&p_xray, Some("xray"));

        // ---- Tab 5: LAN Control ----
        let p_lan = make_page_box();
        let lbar = GtkBox::new(Orientation::Horizontal, 8);
        let btn_lan_scan = make_btn("Komşuları Tara", "primary");
        let btn_lan_reset = make_btn("Kuralları Sıfırla (pkexec)", "danger");
        let lan_ip = Entry::new();
        lan_ip.set_placeholder_text(Some("Hedef IPv4 (örn: 192.168.1.50)"));
        lan_ip.set_hexpand(true);
        let btn_lan_blk = make_btn("Engelle", "danger");
        let btn_lan_unblk = make_btn("Engeli Kaldır", "ok");
        lbar.append(&btn_lan_scan);
        lbar.append(&lan_ip);
        lbar.append(&btn_lan_blk);
        lbar.append(&btn_lan_unblk);
        lbar.append(&btn_lan_reset);
        p_lan.append(&lbar);
        let lan_list = ListBox::new();
        p_lan.append(&wrap_scroll(&lan_list));
        layout.stack.add_named(&p_lan, Some("lan"));

        let sb = GtkBox::new(Orientation::Horizontal, 10);
        let sb_lbl = Label::new(Some("Telemetri aktif"));
        sb_lbl.add_css_class("boru-mono");
        sb_lbl.set_xalign(0.0);
        sb_lbl.set_hexpand(true);
        sb.append(&sb_lbl);
        shell_win.set_statusbar(Some(&sb));

        let refresh_procs = {
            let proc_list = proc_list.clone();
            let proc_search = proc_search.clone();
            let sw = shell_win.clone();
            Rc::new(move || {
                clear_listbox(&proc_list);
                let q = proc_search.text().trim().to_ascii_lowercase();
                let procs: Vec<ProcEntry> = collect_processes(80)
                    .into_iter()
                    .filter(|p| {
                        q.is_empty()
                            || p.name.to_ascii_lowercase().contains(&q)
                            || p.pid.to_string().contains(&q)
                    })
                    .collect();
                if procs.is_empty() {
                    proc_list.append(&make_empty_state(
                        "Süreç Yok",
                        "Filtreyle eşleşen çalışan süreç bulunamadı.",
                    ));
                    return;
                }
                for p in procs {
                    let row = ListBoxRow::new();
                    let b = GtkBox::new(Orientation::Horizontal, 8);
                    let pid_l = Label::new(Some(&p.pid.to_string()));
                    pid_l.add_css_class("boru-mono");
                    pid_l.set_size_request(68, -1);
                    let nm_l = Label::new(Some(&p.name));
                    nm_l.set_xalign(0.0);
                    nm_l.set_hexpand(true);
                    nm_l.set_ellipsize(pango::EllipsizeMode::End);
                    let usr_l = Label::new(Some(&format!("{} [{}]", p.user, p.state)));
                    usr_l.add_css_class("boru-caption");
                    usr_l.set_size_request(100, -1);
                    let ram_l = Label::new(Some(&format_bytes(p.rss_bytes)));
                    ram_l.add_css_class("boru-mono");
                    ram_l.set_size_request(82, -1);

                    let btn_t = make_btn("Sonlandır", "default");
                    let btn_k = make_btn("Zorla", "danger");
                    let pid = p.pid;
                    let sw1 = sw.clone();
                    btn_t.connect_clicked(move |_| {
                        let (ok, msg) = kill_pid(pid, false);
                        sw1.show_toast(&msg, if ok { "ok" } else { "danger" });
                    });
                    let sw2 = sw.clone();
                    btn_k.connect_clicked(move |_| {
                        let (ok, msg) = kill_pid(pid, true);
                        sw2.show_toast(&msg, if ok { "ok" } else { "danger" });
                    });
                    b.append(&pid_l);
                    b.append(&nm_l);
                    b.append(&usr_l);
                    b.append(&ram_l);
                    b.append(&btn_t);
                    b.append(&btn_k);
                    row.set_child(Some(&b));
                    proc_list.append(&row);
                }
            })
        };

        let refresh_xray = {
            let xray_list = xray_list.clone();
            let xray_search = xray_search.clone();
            let sw = shell_win.clone();
            Rc::new(move || {
                clear_listbox(&xray_list);
                let q = xray_search.text().trim().to_ascii_lowercase();
                let sockets: Vec<SocketRow> = collect_sockets()
                    .into_iter()
                    .filter(|s| {
                        q.is_empty()
                            || s.local.to_ascii_lowercase().contains(&q)
                            || s.remote.to_ascii_lowercase().contains(&q)
                            || s.process.to_ascii_lowercase().contains(&q)
                    })
                    .collect();
                if sockets.is_empty() {
                    xray_list.append(&make_empty_state(
                        "Açık Soket Yok",
                        "Eşleşen TCP/UDP soketi bulunamadı.",
                    ));
                    return;
                }
                for s in sockets.into_iter().take(80) {
                    let row = ListBoxRow::new();
                    let b = GtkBox::new(Orientation::Horizontal, 8);
                    b.append(&make_badge(&s.proto, "info"));
                    b.append(&make_badge(
                        &s.state,
                        if s.state == "LISTEN" { "ok" } else { "neutral" },
                    ));
                    let addr = Label::new(Some(&format!("{} → {}", s.local, s.remote)));
                    addr.set_xalign(0.0);
                    addr.set_hexpand(true);
                    addr.set_ellipsize(pango::EllipsizeMode::End);
                    addr.add_css_class("boru-mono");
                    b.append(&addr);
                    let pt = match s.pid {
                        Some(pid) => format!("{} (PID {pid})", s.process),
                        None => s.process.clone(),
                    };
                    let pl = Label::new(Some(&pt));
                    pl.add_css_class("boru-caption");
                    b.append(&pl);
                    if let Some(pid) = s.pid {
                        let bk = make_btn("Kes", "danger");
                        let sw1 = sw.clone();
                        bk.connect_clicked(move |_| {
                            let (ok, msg) = kill_pid(pid, false);
                            sw1.show_toast(&msg, if ok { "ok" } else { "danger" });
                        });
                        b.append(&bk);
                    }
                    row.set_child(Some(&b));
                    xray_list.append(&row);
                }
            })
        };

        let tick_fn = {
            let prev_cpu = prev_cpu.clone();
            let prev_net = prev_net.clone();
            let cpu_hist = cpu_hist.clone();
            let ram_hist = ram_hist.clone();
            let cpu_spark = cpu_spark.clone();
            let ram_spark = ram_spark.clone();
            let m_cpu = m_cpu.clone();
            let m_cpu_sub = m_cpu_sub.clone();
            let m_ram = m_ram.clone();
            let m_ram_sub = m_ram_sub.clone();
            let m_pwr = m_pwr.clone();
            let m_pwr_sub = m_pwr_sub.clone();
            let m_net = m_net.clone();
            let m_net_sub = m_net_sub.clone();
            let node_box = node_box.clone();
            let thermal_box = thermal_box.clone();
            let disk_box = disk_box.clone();
            let sb_lbl = sb_lbl.clone();
            let active_tab = active_tab.clone();
            let refresh_procs = refresh_procs.clone();
            let refresh_xray = refresh_xray.clone();

            Rc::new(move || {
                let cur_cpu = read_cpu_times();
                let cpu_pct = compute_cpu_pct(*prev_cpu.borrow(), cur_cpu);
                *prev_cpu.borrow_mut() = cur_cpu;

                let mem = read_meminfo();
                let (rx, tx) = read_net_totals();
                let (prx, ptx) = *prev_net.borrow();
                let rx_rate = if prx > 0 {
                    rx.saturating_sub(prx) as f64 / 1.5
                } else {
                    0.0
                };
                let tx_rate = if ptx > 0 {
                    tx.saturating_sub(ptx) as f64 / 1.5
                } else {
                    0.0
                };
                *prev_net.borrow_mut() = (rx, tx);

                let thermals = read_thermal_zones();
                let max_temp = thermals
                    .iter()
                    .map(|(_, t)| *t)
                    .fold(f64::NEG_INFINITY, f64::max);

                m_cpu.set_label(&format!("{cpu_pct:.1}%"));
                if max_temp.is_finite() {
                    m_cpu_sub.set_label(&format!("Sıcaklık: {max_temp:.1} °C"));
                } else {
                    m_cpu_sub.set_label("Sıcaklık: —");
                }
                m_ram.set_label(&format!("{:.1}%", mem.pct));
                m_ram_sub.set_label(&format!(
                    "{} / {}",
                    format_bytes(mem.used_bytes),
                    format_bytes(mem.total_bytes)
                ));
                m_net.set_label(&format!("↓ {}", format_rate(rx_rate)));
                m_net_sub.set_label(&format!("↑ {}", format_rate(tx_rate)));

                {
                    let mut h = cpu_hist.borrow_mut();
                    h.push(cpu_pct);
                    if h.len() > 40 {
                        h.remove(0);
                    }
                }
                {
                    let mut h = ram_hist.borrow_mut();
                    h.push(mem.pct);
                    if h.len() > 40 {
                        h.remove(0);
                    }
                }
                cpu_spark.queue_draw();
                ram_spark.queue_draw();

                let pwr = run_json_cmd("boru-power", &["status", "--json"]).unwrap_or(Value::Null);
                let prof = pwr
                    .get("profile")
                    .and_then(Value::as_str)
                    .unwrap_or("balanced")
                    .to_ascii_uppercase();
                let watts = pwr
                    .pointer("/power/watts")
                    .and_then(Value::as_f64);
                m_pwr.set_label(&match watts {
                    Some(w) => format!("{w:.1} W"),
                    None => prof.clone(),
                });
                let gov = pwr
                    .pointer("/cpu/governor")
                    .and_then(Value::as_str)
                    .unwrap_or("—");
                m_pwr_sub.set_label(&format!("Profil: {prof} • Gov: {gov}"));

                clear_box(&node_box);
                let nodes = run_json_cmd("boru-node", &["status", "--json"])
                    .and_then(|v| v.get("nodes").and_then(Value::as_array).cloned())
                    .unwrap_or_default();
                if nodes.is_empty() {
                    node_box.append(&make_kv_row("BörüNode", "Aktif sunucu düğümü yok", false));
                } else {
                    for nd in nodes {
                        let nm = nd.get("name").and_then(Value::as_str).unwrap_or("node");
                        let st = nd
                            .get("active_state")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        node_box.append(&make_kv_row(nm, st, true));
                    }
                }

                clear_box(&thermal_box);
                if thermals.is_empty() {
                    thermal_box.append(&make_kv_row("Termal", "Sensör algılanmadı", false));
                } else {
                    for (z, t) in thermals.iter().take(12) {
                        thermal_box.append(&make_kv_row(z, &format!("{t:.1} °C"), true));
                    }
                }

                clear_box(&disk_box);
                let mounts = read_disk_mounts();
                if mounts.is_empty() {
                    disk_box.append(&make_kv_row("Disk", "Bağlı /dev bölümü bulunamadı", false));
                } else {
                    for m in mounts.iter().take(10) {
                        let frac = if m.total > 0 {
                            m.used as f64 / m.total as f64
                        } else {
                            0.0
                        };
                        disk_box.append(&make_kv_row(
                            &format!("{} ({} • {})", m.mountpoint, m.device, m.fstype),
                            &format!("{} / {}", format_bytes(m.used), format_bytes(m.total)),
                            true,
                        ));
                        let pb = ProgressBar::new();
                        pb.set_fraction(frac.clamp(0.0, 1.0));
                        disk_box.append(&pb);
                    }
                }

                sb_lbl.set_label(&format!(
                    "CPU %{cpu_pct:.1}  •  RAM %{:.1}  •  Profil {prof}  •  ↓ {} ↑ {}",
                    mem.pct,
                    format_rate(rx_rate),
                    format_rate(tx_rate)
                ));

                match active_tab.borrow().as_str() {
                    "procs" => refresh_procs(),
                    "xray" => refresh_xray(),
                    _ => {}
                }
            })
        };

        {
            let t = tick_fn.clone();
            btn_refresh.connect_clicked(move |_| t());
        }
        {
            let rp = refresh_procs.clone();
            btn_proc_ref.connect_clicked(move |_| rp());
            let rp2 = refresh_procs.clone();
            proc_search.connect_changed(move |_| rp2());
        }
        {
            let rx = refresh_xray.clone();
            btn_xray_ref.connect_clicked(move |_| rx());
            let rx2 = refresh_xray.clone();
            xray_search.connect_changed(move |_| rx2());
        }
        {
            let lan_list = lan_list.clone();
            let lan_ip = lan_ip.clone();
            btn_lan_scan.connect_clicked(move |_| {
                clear_listbox(&lan_list);
                let data = run_json_cmd("boru-netctl", &["scan", "--json"]);
                let devs = data
                    .as_ref()
                    .and_then(|v| v.get("devices").and_then(Value::as_array))
                    .cloned()
                    .unwrap_or_default();
                if devs.is_empty() {
                    lan_list.append(&make_empty_state(
                        "Cihaz Bulunamadı",
                        "Yerel ağda aktif komşu algılanmadı.",
                    ));
                    return;
                }
                for dev in devs {
                    let ip = dev.get("ip").and_then(Value::as_str).unwrap_or("").to_string();
                    let mac = dev.get("mac").and_then(Value::as_str).unwrap_or("—");
                    let row = ListBoxRow::new();
                    let b = GtkBox::new(Orientation::Horizontal, 8);
                    let l1 = Label::new(Some(&ip));
                    l1.add_css_class("boru-mono");
                    l1.set_hexpand(true);
                    l1.set_xalign(0.0);
                    let l2 = Label::new(Some(mac));
                    l2.add_css_class("boru-mono");
                    let sel_btn = make_btn("Seç", "default");
                    let ip_e = lan_ip.clone();
                    let ip_c = ip.clone();
                    sel_btn.connect_clicked(move |_| ip_e.set_text(&ip_c));
                    b.append(&l1);
                    b.append(&l2);
                    b.append(&sel_btn);
                    row.set_child(Some(&b));
                    lan_list.append(&row);
                }
            });
        }

        let wire_netctl = |btn: &Button, action: &'static str, needs_ip: bool| {
            let lan_ip = lan_ip.clone();
            let sw = shell_win.clone();
            btn.connect_clicked(move |_| {
                let ip = lan_ip.text().trim().to_string();
                if needs_ip && ip.is_empty() {
                    sw.show_toast("Önce hedef IPv4 seçin.", "warn");
                    return;
                }
                let mut cmd: Vec<String> = vec!["/usr/local/bin/boru-netctl".into(), action.into()];
                if needs_ip {
                    cmd.push("--ip".into());
                    cmd.push(ip);
                }
                cmd.push("--json".into());
                let (prog, arg_refs): (&str, Vec<&str>) = if !is_root() && which_exists("pkexec") {
                    ("pkexec", cmd.iter().map(String::as_str).collect())
                } else {
                    (&cmd[0], cmd[1..].iter().map(String::as_str).collect())
                };
                let (rc, out, err) = run_cmd_status(prog, &arg_refs);
                sw.show_toast(
                    if rc == 0 {
                        "Ağ kuralı uygulandı."
                    } else if !err.trim().is_empty() {
                        err.trim()
                    } else {
                        out.trim()
                    },
                    if rc == 0 { "ok" } else { "danger" },
                );
            });
        };
        wire_netctl(&btn_lan_blk, "block", true);
        wire_netctl(&btn_lan_unblk, "unblock", true);
        wire_netctl(&btn_lan_reset, "reset", false);

        tick_fn();
        {
            let t = tick_fn.clone();
            glib::timeout_add_local(Duration::from_millis(1500), move || {
                t();
                glib::ControlFlow::Continue
            });
        }

        layout.set_active("overview");
        shell_win.set_body(&layout.root);
        shell_win.present();
    });

    if app.run_with_args::<&str>(&[]) == gtk4::glib::ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub fn run_self_check() -> Result<(), String> {
    let mem = read_meminfo();
    if mem.total_bytes == 0 {
        return Err("/proc/meminfo okunamadı.".into());
    }
    let sample = "tcp LISTEN 0 128 127.0.0.1:8080 0.0.0.0:* users:((\"boru-serv\",pid=4321,fd=5))\n";
    let parsed = parse_ss_output(sample);
    if parsed.len() != 1 || parsed[0].proto != "TCP" || parsed[0].pid != Some(4321) {
        return Err("ss soket ayrıştırıcı başarısız.".into());
    }
    let _ = read_cpu_times();
    let _ = read_thermal_zones();
    let _ = collect_processes(10);
    println!("[boru-nabiz] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-nabiz — Sistem Nabız: Canlı Donanım, Termal, Süreç & Ağ İzleyicisi\n\
         \n\
         Kullanım:\n\
           boru-nabiz             GTK4 sistem monitörünü açar\n\
           boru-nabiz --check     /proc ve soket ayrıştırıcı duman testi\n\
           boru-nabiz --help      Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    if let Some(arg) = args.first() {
        return match arg.as_str() {
            "--help" | "-h" => {
                print_help();
                ExitCode::SUCCESS
            }
            "--check" => match run_self_check() {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("[boru-nabiz] HATA: {e}");
                    ExitCode::FAILURE
                }
            },
            other => {
                eprintln!("[boru-nabiz] Bilinmeyen argüman: {other}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui()
}
