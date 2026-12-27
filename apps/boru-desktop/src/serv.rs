//! boru-serv — BörüServ: systemd Service & BörüNode cgroups v2 Manager, Local Port Tunnel,
//! and Live HTTP Webhook Inspector.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, Command, ExitCode, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use boru_ui_rs::{copy_text_to_clipboard, BoruWindowShell, ThemeController};
use chrono::Local;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, Box as GtkBox, DropDown, Entry, Grid, Label, Orientation, Paned,
    SpinButton, TextView,
};
use serde_json::{json, Value};

use crate::ui_common::{
    clear_box, is_root, make_badge, make_btn, make_card, make_empty_state, make_heading,
    make_kv_row, make_page_box, run_cmd_status, run_json_cmd, which_exists, wrap_scroll,
    RefreshSlot, V2ShellLayout,
};

#[derive(Clone, Debug)]
pub struct SystemdUnit {
    pub unit: String,
    pub active: String,
    pub sub: String,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct WebhookEvent {
    pub id: usize,
    pub time: String,
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub client: String,
}

pub fn list_systemd_units(user_scope: bool, filter: &str) -> Vec<SystemdUnit> {
    if !which_exists("systemctl") {
        return Vec::new();
    }
    let mut args = vec![
        "list-units",
        "--type=service",
        "--all",
        "--no-pager",
        "--no-legend",
        "--plain",
    ];
    if user_scope {
        args.insert(0, "--user");
    }
    let (rc, out, _) = run_cmd_status("systemctl", &args);
    if rc != 0 {
        return Vec::new();
    }
    let q = filter.trim().to_ascii_lowercase();
    let mut units = Vec::new();
    for line in out.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let unit = parts[0].to_string();
        let active = parts[2].to_string();
        let sub = parts[3].to_string();
        let desc = parts[4..].join(" ");
        if !q.is_empty()
            && !unit.to_ascii_lowercase().contains(&q)
            && !desc.to_ascii_lowercase().contains(&q)
        {
            continue;
        }
        units.push(SystemdUnit {
            unit,
            active,
            sub,
            description: desc,
        });
        if units.len() >= 80 {
            break;
        }
    }
    units
}

fn control_systemd_unit(unit: &str, action: &str, user_scope: bool) -> (bool, String) {
    let (rc, out, err) = if user_scope {
        run_cmd_status("systemctl", &["--user", action, unit])
    } else if is_root() || !which_exists("pkexec") {
        run_cmd_status("systemctl", &[action, unit])
    } else {
        run_cmd_status("pkexec", &["systemctl", action, unit])
    };
    if rc == 0 {
        (true, format!("{unit}: {action} tamamlandı"))
    } else {
        let msg = if !err.trim().is_empty() {
            err.trim().to_string()
        } else {
            out.trim().to_string()
        };
        (false, if msg.is_empty() { format!("Hata kodu {rc}") } else { msg })
    }
}

pub fn build_tunnel_command(
    local_port: u16,
    provider: &str,
    ssh_target: &str,
    remote_port: u16,
) -> Vec<String> {
    let lp = local_port.max(1);
    if provider == "cloudflared" {
        return vec![
            "cloudflared".into(),
            "tunnel".into(),
            "--url".into(),
            format!("http://127.0.0.1:{lp}"),
        ];
    }
    let rp = remote_port.max(1);
    let target = if ssh_target.trim().is_empty() {
        "nokey@localhost.run"
    } else {
        ssh_target.trim()
    };
    vec![
        "ssh".into(),
        "-N".into(),
        "-o".into(),
        "StrictHostKeyChecking=accept-new".into(),
        "-o".into(),
        "ExitOnForwardFailure=yes".into(),
        "-o".into(),
        "ServerAliveInterval=30".into(),
        "-R".into(),
        format!("{rp}:127.0.0.1:{lp}"),
        target.into(),
    ]
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

pub fn build_curl_command(ev: &WebhookEvent, target_base: &str) -> String {
    let path = if ev.path.starts_with('/') {
        ev.path.clone()
    } else {
        format!("/{}", ev.path)
    };
    let url = format!("{}{path}", target_base.trim_end_matches('/'));
    let mut parts = vec![
        "curl".into(),
        "-i".into(),
        "-X".into(),
        shell_quote(&ev.method),
        shell_quote(&url),
    ];
    for (k, v) in &ev.headers {
        let low = k.to_ascii_lowercase();
        if matches!(low.as_str(), "host" | "content-length" | "connection") {
            continue;
        }
        parts.push("-H".into());
        parts.push(shell_quote(&format!("{k}: {v}")));
    }
    if !ev.body.is_empty() {
        parts.push("--data-raw".into());
        parts.push(shell_quote(&ev.body));
    }
    parts.join(" ")
}

struct WebhookHandle {
    stop: Arc<AtomicBool>,
    port: u16,
}

impl WebhookHandle {
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn start_webhook_server(
    port: u16,
    events: Arc<Mutex<Vec<WebhookEvent>>>,
) -> Result<WebhookHandle, String> {
    let listener =
        TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("Port açılamadı: {e}"))?;
    let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = stop.clone();

    thread::spawn(move || {
        for stream_res in listener.incoming() {
            if stop_bg.load(Ordering::Relaxed) {
                break;
            }
            let Ok(mut stream) = stream_res else { continue };
            let client = stream
                .peer_addr()
                .map(|a| a.ip().to_string())
                .unwrap_or_else(|_| "127.0.0.1".into());
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut reader = BufReader::new(match stream.try_clone() {
                Ok(s) => s,
                Err(_) => continue,
            });
            let mut req_line = String::new();
            if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                continue;
            }
            let mut rparts = req_line.split_whitespace();
            let method = rparts.next().unwrap_or("GET").to_ascii_uppercase();
            let path = rparts.next().unwrap_or("/").to_string();

            let mut headers = BTreeMap::new();
            let mut content_len = 0usize;
            loop {
                let mut hline = String::new();
                if reader.read_line(&mut hline).unwrap_or(0) == 0 {
                    break;
                }
                let trimmed = hline.trim();
                if trimmed.is_empty() {
                    break;
                }
                if let Some((k, v)) = trimmed.split_once(':') {
                    let key = k.trim().to_string();
                    let val = v.trim().to_string();
                    if key.eq_ignore_ascii_case("content-length") {
                        content_len = val.parse::<usize>().unwrap_or(0).min(512 * 1024);
                    }
                    headers.insert(key, val);
                }
            }

            let mut body_bytes = vec![0u8; content_len];
            if content_len > 0 {
                let _ = reader.read_exact(&mut body_bytes);
            }
            let body = String::from_utf8_lossy(&body_bytes).to_string();

            if let Ok(mut list) = events.lock() {
                let id = list.len() + 1;
                list.insert(
                    0,
                    WebhookEvent {
                        id,
                        time: Local::now().format("%H:%M:%S").to_string(),
                        method,
                        path: path.clone(),
                        headers,
                        body,
                        client,
                    },
                );
                list.truncate(200);
            }

            let resp_body =
                json!({"ok": true, "captured": true, "path": path}).to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    Ok(WebhookHandle {
        stop,
        port: bound_port,
    })
}

fn launch_gui() -> ExitCode {
    let app = Application::builder()
        .application_id("org.boruos.serv")
        .build();
    app.connect_activate(|a| {
        let _theme = ThemeController::install();
        let shell_win = BoruWindowShell::new(
            a,
            "BörüServ",
            "systemd Servisleri • BörüNode • Tünel • Webhook",
            1140,
            740,
            true,
        );

        let tunnel_child: Rc<RefCell<Option<Child>>> = Rc::new(RefCell::new(None));
        let webhook_events: Arc<Mutex<Vec<WebhookEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let webhook_handle: Rc<RefCell<Option<WebhookHandle>>> = Rc::new(RefCell::new(None));
        let selected_wh: Rc<RefCell<Option<WebhookEvent>>> = Rc::new(RefCell::new(None));

        let layout = V2ShellLayout::new(
            &[
                ("systemd", "systemd Servisleri"),
                ("nodes", "BörüNode Düğümleri"),
                ("tunnel", "Yerel Port Tüneli"),
                ("webhook", "Webhook & API"),
            ],
            "BörüServ",
            "Servis • Düğüm • API",
            None,
            214,
            None,
        );

        // ---- Tab 1: systemd Services ----
        let p_sys = make_page_box();
        let sbar = GtkBox::new(Orientation::Horizontal, 8);
        let sys_filter = Entry::new();
        sys_filter.set_placeholder_text(Some("Servis adı veya açıklama filtrele..."));
        sys_filter.set_hexpand(true);
        let sys_scope_dd = DropDown::from_strings(&["Sistem Servisleri", "Kullanıcı Servisleri (--user)"]);
        let btn_sys_ref = make_btn("Yenile", "primary");
        sbar.append(&sys_filter);
        sbar.append(&sys_scope_dd);
        sbar.append(&btn_sys_ref);
        p_sys.append(&sbar);
        let sys_list_box = GtkBox::new(Orientation::Vertical, 6);
        p_sys.append(&wrap_scroll(&sys_list_box));
        layout.stack.add_named(&p_sys, Some("systemd"));

        // ---- Tab 2: BörüNode ----
        let p_nodes = make_page_box();
        let (ncard, nin) = make_card(Some("Yeni İzole Sunucu Düğümü Başlat (boru-node cgroups v2)"), true);
        let ng = Grid::new();
        ng.set_row_spacing(8);
        ng.set_column_spacing(8);
        let n_name = Entry::new();
        n_name.set_placeholder_text(Some("Düğüm adı (örn: dev-api)"));
        let n_cmd = Entry::new();
        n_cmd.set_placeholder_text(Some("Komut (örn: boru-serv --check)"));
        n_cmd.set_hexpand(true);
        let n_ram = SpinButton::with_range(128.0, 32768.0, 256.0);
        n_ram.set_value(2048.0);
        let n_cpu = SpinButton::with_range(10.0, 800.0, 10.0);
        n_cpu.set_value(100.0);
        ng.attach(&Label::new(Some("Ad:")), 0, 0, 1, 1);
        ng.attach(&n_name, 1, 0, 1, 1);
        ng.attach(&Label::new(Some("RAM (MB):")), 2, 0, 1, 1);
        ng.attach(&n_ram, 3, 0, 1, 1);
        ng.attach(&Label::new(Some("Komut:")), 0, 1, 1, 1);
        ng.attach(&n_cmd, 1, 1, 1, 1);
        ng.attach(&Label::new(Some("CPU %:")), 2, 1, 1, 1);
        ng.attach(&n_cpu, 3, 1, 1, 1);
        nin.append(&ng);

        let nbrow = GtkBox::new(Orientation::Horizontal, 8);
        nbrow.set_halign(Align::End);
        let btn_node_ref = make_btn("Yenile", "default");
        let btn_node_start = make_btn("Düğümü Başlat", "primary");
        nbrow.append(&btn_node_ref);
        nbrow.append(&btn_node_start);
        nin.append(&nbrow);
        p_nodes.append(&ncard);

        let nsplit = Paned::new(Orientation::Horizontal);
        nsplit.set_vexpand(true);
        nsplit.set_position(520);
        let nodes_box = GtkBox::new(Orientation::Vertical, 8);
        nsplit.set_start_child(Some(&wrap_scroll(&nodes_box)));

        let (lcard, lin) = make_card(Some("Düğüm Günlükleri"), true);
        lcard.set_margin_start(10);
        let node_logs_tv = TextView::new();
        node_logs_tv.set_editable(false);
        node_logs_tv.set_monospace(true);
        lin.append(&wrap_scroll(&node_logs_tv));
        nsplit.set_end_child(Some(&lcard));
        p_nodes.append(&nsplit);
        layout.stack.add_named(&p_nodes, Some("nodes"));

        // ---- Tab 3: Local Port Tunnel ----
        let p_tun = make_page_box();
        let (tcard, tin) = make_card(Some("Yerel Portu Dışa Aç (SSH Reverse Tunnel / Cloudflared)"), true);
        let tg = Grid::new();
        tg.set_row_spacing(8);
        tg.set_column_spacing(8);
        let t_port = SpinButton::with_range(1.0, 65535.0, 1.0);
        t_port.set_value(3000.0);
        let providers = ["ssh-localhost-run", "ssh-custom", "cloudflared"];
        let t_prov = DropDown::from_strings(&providers);
        let t_host = Entry::new();
        t_host.set_text("nokey@localhost.run");
        t_host.set_hexpand(true);
        let t_rport = SpinButton::with_range(1.0, 65535.0, 1.0);
        t_rport.set_value(80.0);
        tg.attach(&Label::new(Some("Yerel Port:")), 0, 0, 1, 1);
        tg.attach(&t_port, 1, 0, 1, 1);
        tg.attach(&Label::new(Some("Sağlayıcı:")), 2, 0, 1, 1);
        tg.attach(&t_prov, 3, 0, 1, 1);
        tg.attach(&Label::new(Some("SSH Hedef:")), 0, 1, 1, 1);
        tg.attach(&t_host, 1, 1, 1, 1);
        tg.attach(&Label::new(Some("Uzak Port:")), 2, 1, 1, 1);
        tg.attach(&t_rport, 3, 1, 1, 1);
        tin.append(&tg);

        let tbrow = GtkBox::new(Orientation::Horizontal, 8);
        let btn_tun_start = make_btn("Tüneli Başlat", "primary");
        let btn_tun_stop = make_btn("Durdur", "danger");
        let t_status = make_badge("HAZIR", "neutral");
        tbrow.append(&t_status);
        let tsp = GtkBox::new(Orientation::Horizontal, 0);
        tsp.set_hexpand(true);
        tbrow.append(&tsp);
        tbrow.append(&btn_tun_start);
        tbrow.append(&btn_tun_stop);
        tin.append(&tbrow);
        p_tun.append(&tcard);

        let (tlcard, tlin) = make_card(Some("Tünel Komutu"), true);
        let t_log_tv = TextView::new();
        t_log_tv.set_editable(false);
        t_log_tv.set_monospace(true);
        tlin.append(&wrap_scroll(&t_log_tv));
        p_tun.append(&tlcard);
        layout.stack.add_named(&p_tun, Some("tunnel"));

        // ---- Tab 4: Webhook Catcher ----
        let p_wh = make_page_box();
        let wbar = GtkBox::new(Orientation::Horizontal, 8);
        wbar.append(&Label::new(Some("Port:")));
        let wh_port = SpinButton::with_range(1024.0, 65535.0, 1.0);
        wh_port.set_value(8787.0);
        let wh_badge = make_badge("KAPALI", "neutral");
        let btn_wh_start = make_btn("Dinleyiciyi Başlat", "primary");
        let btn_wh_stop = make_btn("Durdur", "danger");
        let btn_wh_clear = make_btn("Temizle", "flat");
        let wh_target = Entry::new();
        wh_target.set_text("http://127.0.0.1:8080");
        wh_target.set_hexpand(true);
        wbar.append(&wh_port);
        wbar.append(&wh_badge);
        wbar.append(&btn_wh_start);
        wbar.append(&btn_wh_stop);
        wbar.append(&btn_wh_clear);
        wbar.append(&wh_target);
        p_wh.append(&wbar);

        let wsplit = Paned::new(Orientation::Horizontal);
        wsplit.set_vexpand(true);
        wsplit.set_position(420);
        let wh_list_box = GtkBox::new(Orientation::Vertical, 6);
        wsplit.set_start_child(Some(&wrap_scroll(&wh_list_box)));

        let (wdcard, wdin) = make_card(Some("İstek Detayı & cURL"), true);
        wdcard.set_margin_start(10);
        let btn_wh_curl = make_btn("cURL Kopyala", "default");
        wdin.append(&btn_wh_curl);
        let wh_detail_tv = TextView::new();
        wh_detail_tv.set_editable(false);
        wh_detail_tv.set_monospace(true);
        wdin.append(&wrap_scroll(&wh_detail_tv));
        wsplit.set_end_child(Some(&wdcard));
        p_wh.append(&wsplit);
        layout.stack.add_named(&p_wh, Some("webhook"));

        // Refresh systemd units
        let refresh_systemd: RefreshSlot = Rc::new(RefCell::new(None));
        {
            let box_ref = sys_list_box.clone();
            let filter_ref = sys_filter.clone();
            let scope_ref = sys_scope_dd.clone();
            let sw = shell_win.clone();
            let self_ref = refresh_systemd.clone();
            let cb: Rc<dyn Fn()> = Rc::new(move || {
                clear_box(&box_ref);
                let user_scope = scope_ref.selected() == 1;
                let units = list_systemd_units(user_scope, filter_ref.text().as_str());
                if units.is_empty() {
                    box_ref.append(&make_empty_state(
                        "Servis Bulunamadı",
                        "systemctl çıktısı boş veya filtreyle eşleşen servis yok.",
                    ));
                    return;
                }
                for u in units {
                    let (card, cin) = make_card(None, true);
                    let row = GtkBox::new(Orientation::Horizontal, 8);
                    let nm = Label::new(Some(&u.unit));
                    nm.add_css_class("boru-mono");
                    nm.set_xalign(0.0);
                    nm.set_hexpand(true);
                    let st_badge = make_badge(
                        &format!("{}/{}", u.active, u.sub),
                        if u.active == "active" {
                            "ok"
                        } else if u.active == "failed" {
                            "danger"
                        } else {
                            "neutral"
                        },
                    );
                    row.append(&nm);
                    row.append(&st_badge);
                    for (lbl, act, style) in [
                        ("Başlat", "start", "ok"),
                        ("Yeniden", "restart", "default"),
                        ("Durdur", "stop", "danger"),
                    ] {
                        let b = make_btn(lbl, style);
                        let uname = u.unit.clone();
                        let sw1 = sw.clone();
                        let rcb = self_ref.clone();
                        b.connect_clicked(move |_| {
                            let (ok, msg) = control_systemd_unit(&uname, act, user_scope);
                            sw1.show_toast(&msg, if ok { "ok" } else { "danger" });
                            if let Some(f) = rcb.borrow().as_ref() {
                                f();
                            }
                        });
                        row.append(&b);
                    }
                    cin.append(&row);
                    if !u.description.is_empty() {
                        cin.append(&make_kv_row("Açıklama", &u.description, false));
                    }
                    box_ref.append(&card);
                }
            });
            *refresh_systemd.borrow_mut() = Some(cb);
        }

        // Refresh BörüNode list
        let refresh_nodes: RefreshSlot = Rc::new(RefCell::new(None));
        {
            let nb = nodes_box.clone();
            let logs = node_logs_tv.clone();
            let sw = shell_win.clone();
            let self_ref = refresh_nodes.clone();
            let cb: Rc<dyn Fn()> = Rc::new(move || {
                clear_box(&nb);
                let nodes = run_json_cmd("boru-node", &["status", "--user", "--json"])
                    .and_then(|v| v.get("nodes").and_then(Value::as_array).cloned())
                    .unwrap_or_default();
                if nodes.is_empty() {
                    nb.append(&make_empty_state(
                        "Aktif Düğüm Yok",
                        "Yukarıdan RAM/CPU izoleli sunucu düğümü başlatabilirsiniz.",
                    ));
                    return;
                }
                for n in nodes {
                    let nm = n.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    let st = n.get("active_state").and_then(Value::as_str).unwrap_or("unknown");
                    let cmd_s = n.get("command").and_then(Value::as_str).unwrap_or("—");
                    let (card, cin) = make_card(None, true);
                    let row = GtkBox::new(Orientation::Horizontal, 8);
                    row.append(&make_heading(&nm));
                    row.append(&make_badge(&st.to_ascii_uppercase(), if st == "active" { "ok" } else { "warn" }));
                    let sp = GtkBox::new(Orientation::Horizontal, 0);
                    sp.set_hexpand(true);
                    row.append(&sp);
                    let b_log = make_btn("Log", "default");
                    let b_stop = make_btn("Durdur", "danger");
                    let nm1 = nm.clone();
                    let logs1 = logs.clone();
                    b_log.connect_clicked(move |_| {
                        let (_, out, err) =
                            run_cmd_status("boru-node", &["logs", &nm1, "--lines", "80", "--user"]);
                        logs1.buffer().set_text(if !out.is_empty() {
                            &out
                        } else if !err.is_empty() {
                            &err
                        } else {
                            "Log yok."
                        });
                    });
                    let nm2 = nm.clone();
                    let sw2 = sw.clone();
                    let rcb = self_ref.clone();
                    b_stop.connect_clicked(move |_| {
                        let res = run_json_cmd("boru-node", &["stop", &nm2, "--user", "--json"]);
                        let ok = res
                            .as_ref()
                            .and_then(|v| v.get("ok").and_then(Value::as_bool))
                            .unwrap_or(false);
                        sw2.show_toast(
                            if ok { "Düğüm durduruldu." } else { "Durdurulamadı." },
                            if ok { "ok" } else { "warn" },
                        );
                        if let Some(f) = rcb.borrow().as_ref() {
                            f();
                        }
                    });
                    row.append(&b_log);
                    row.append(&b_stop);
                    cin.append(&row);
                    cin.append(&make_kv_row("Komut", cmd_s, true));
                    nb.append(&card);
                }
            });
            *refresh_nodes.borrow_mut() = Some(cb);
        }

        // Wire buttons
        {
            let r = refresh_systemd.clone();
            btn_sys_ref.connect_clicked(move |_| {
                if let Some(f) = r.borrow().as_ref() {
                    f();
                }
            });
            let r2 = refresh_systemd.clone();
            sys_scope_dd.connect_selected_notify(move |_| {
                if let Some(f) = r2.borrow().as_ref() {
                    f();
                }
            });
        }
        {
            let r = refresh_nodes.clone();
            btn_node_ref.connect_clicked(move |_| {
                if let Some(f) = r.borrow().as_ref() {
                    f();
                }
            });
        }
        {
            let sw = shell_win.clone();
            let rn = refresh_nodes.clone();
            btn_node_start.connect_clicked(move |_| {
                let nm = n_name.text().trim().to_string();
                let cmd = n_cmd.text().trim().to_string();
                if nm.is_empty() || cmd.is_empty() {
                    sw.show_toast("Düğüm adı ve komut gerekli.", "warn");
                    return;
                }
                let ram = format!("{}M", n_ram.value() as u32);
                let cpu = format!("{}%", n_cpu.value() as u32);
                let res = run_json_cmd(
                    "boru-node",
                    &["start", &nm, "--cmd", &cmd, "--ram", &ram, "--cpu", &cpu, "--user", "--json"],
                );
                if res.as_ref().and_then(|v| v.get("ok").and_then(Value::as_bool)) == Some(true) {
                    sw.show_toast(&format!("Düğüm başlatıldı: {nm}"), "ok");
                    if let Some(f) = rn.borrow().as_ref() {
                        f();
                    }
                } else {
                    sw.show_toast("Düğüm başlatılamadı.", "danger");
                }
            });
        }
        {
            let tc = tunnel_child.clone();
            let sw = shell_win.clone();
            let t_log_tv = t_log_tv.clone();
            let t_status = t_status.clone();
            btn_tun_start.connect_clicked(move |_| {
                if let Some(mut ch) = tc.borrow_mut().take() {
                    let _ = ch.kill();
                }
                let prov = providers
                    .get(t_prov.selected() as usize)
                    .copied()
                    .unwrap_or("ssh-localhost-run");
                let argv = build_tunnel_command(
                    t_port.value() as u16,
                    prov,
                    t_host.text().as_str(),
                    t_rport.value() as u16,
                );
                t_log_tv.buffer().set_text(&format!("$ {}\n", argv.join(" ")));
                match Command::new(&argv[0])
                    .args(&argv[1..])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(ch) => {
                        *tc.borrow_mut() = Some(ch);
                        t_status.set_label("AKTİF");
                        sw.show_toast("Port tüneli başlatıldı.", "ok");
                    }
                    Err(e) => sw.show_toast(&format!("Tünel başlatılamadı: {e}"), "danger"),
                }
            });
        }
        {
            let tc = tunnel_child.clone();
            let t_status = t_status.clone();
            let sw = shell_win.clone();
            btn_tun_stop.connect_clicked(move |_| {
                if let Some(mut ch) = tc.borrow_mut().take() {
                    let _ = ch.kill();
                }
                t_status.set_label("DURDURULDU");
                sw.show_toast("Tünel durduruldu.", "info");
            });
        }
        {
            let wh_h = webhook_handle.clone();
            let wh_ev = webhook_events.clone();
            let wh_b = wh_badge.clone();
            let sw = shell_win.clone();
            btn_wh_start.connect_clicked(move |_| {
                if let Some(old) = wh_h.borrow_mut().take() {
                    old.stop();
                }
                let port = wh_port.value() as u16;
                match start_webhook_server(port, wh_ev.clone()) {
                    Ok(h) => {
                        wh_b.set_label(&format!("127.0.0.1:{}", h.port));
                        sw.show_toast(&format!("Webhook dinleyici aktif: http://127.0.0.1:{}", h.port), "ok");
                        *wh_h.borrow_mut() = Some(h);
                    }
                    Err(e) => sw.show_toast(&e, "danger"),
                }
            });
        }
        {
            let wh_h = webhook_handle.clone();
            let wh_b = wh_badge.clone();
            btn_wh_stop.connect_clicked(move |_| {
                if let Some(old) = wh_h.borrow_mut().take() {
                    old.stop();
                }
                wh_b.set_label("KAPALI");
            });
        }
        {
            let wh_ev = webhook_events.clone();
            let sel = selected_wh.clone();
            btn_wh_clear.connect_clicked(move |_| {
                if let Ok(mut list) = wh_ev.lock() {
                    list.clear();
                }
                *sel.borrow_mut() = None;
            });
        }
        {
            let sel = selected_wh.clone();
            let target = wh_target.clone();
            let sw = shell_win.clone();
            btn_wh_curl.connect_clicked(move |_| {
                if let Some(ev) = sel.borrow().as_ref() {
                    let cmd = build_curl_command(ev, target.text().as_str());
                    let _ = copy_text_to_clipboard(&cmd);
                    sw.show_toast("cURL komutu panoya kopyalandı.", "ok");
                }
            });
        }

        // Poll webhook events cleanly every 900ms
        {
            let wh_ev = webhook_events.clone();
            let wh_box = wh_list_box.clone();
            let sel = selected_wh.clone();
            let detail_tv = wh_detail_tv.clone();
            let target = wh_target.clone();
            let last_count = Rc::new(RefCell::new(usize::MAX));
            glib::timeout_add_local(Duration::from_millis(900), move || {
                let items = wh_ev.lock().map(|v| v.clone()).unwrap_or_default();
                if *last_count.borrow() == items.len() {
                    return glib::ControlFlow::Continue;
                }
                *last_count.borrow_mut() = items.len();
                clear_box(&wh_box);
                if items.is_empty() {
                    wh_box.append(&make_empty_state(
                        "Henüz İstek Yok",
                        "Dinleyiciyi başlatıp POST/GET gönderin.",
                    ));
                } else {
                    for ev in items.into_iter().take(60) {
                        let b = make_btn(
                            &format!("[{}] {} {}", ev.time, ev.method, ev.path),
                            "flat",
                        );
                        b.add_css_class("boru-mono");
                        let sel_c = sel.clone();
                        let dtv = detail_tv.clone();
                        let tgt = target.clone();
                        b.connect_clicked(move |_| {
                            let curl = build_curl_command(&ev, tgt.text().as_str());
                            let txt = format!(
                                "Event: #{}\nMethod: {}\nPath: {}\nClient: {}\nHeaders: {:?}\n\nBody:\n{}\n\n# cURL:\n{curl}",
                                ev.id, ev.method, ev.path, ev.client, ev.headers, ev.body
                            );
                            dtv.buffer().set_text(&txt);
                            *sel_c.borrow_mut() = Some(ev.clone());
                        });
                        wh_box.append(&b);
                    }
                }
                glib::ControlFlow::Continue
            });
        }

        if let Some(f) = refresh_systemd.borrow().as_ref() {
            f();
        }
        if let Some(f) = refresh_nodes.borrow().as_ref() {
            f();
        }
        layout.set_active("systemd");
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
    let tcmd = build_tunnel_command(25565, "ssh-localhost-run", "nokey@localhost.run", 80);
    if !tcmd.iter().any(|x| x == "80:127.0.0.1:25565") {
        return Err("SSH tünel komutu bekleneni üretmedi.".into());
    }
    let store = Arc::new(Mutex::new(Vec::new()));
    let handle = start_webhook_server(0, store.clone())?;
    {
        let mut sock = std::net::TcpStream::connect(("127.0.0.1", handle.port))
            .map_err(|e| e.to_string())?;
        let req = "POST /hook/test HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 13\r\n\r\n{\"ping\":true}";
        sock.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut resp = String::new();
        let _ = sock.read_to_string(&mut resp);
        if !resp.contains("200 OK") {
            handle.stop();
            return Err("Webhook test yanıtı 200 OK değil.".into());
        }
    }
    handle.stop();
    let evs = store.lock().map_err(|e| e.to_string())?;
    if evs.len() != 1 || evs[0].path != "/hook/test" {
        return Err("Webhook yakalama testi başarısız.".into());
    }
    let curl = build_curl_command(&evs[0], "http://127.0.0.1:9000");
    if !curl.contains("curl -i -X 'POST'") || !curl.contains("{\"ping\":true}") {
        return Err("cURL komutu üretimi başarısız.".into());
    }
    println!("[boru-serv] self-check OK");
    Ok(())
}

fn print_help() {
    println!(
        "boru-serv — BörüServ: systemd Servis, BörüNode, Port Tüneli & Webhook Stüdyosu\n\
         \n\
         Kullanım:\n\
           boru-serv             GTK4 servis ve düğüm yöneticisini açar\n\
           boru-serv --check     Tünel ve webhook duman testi\n\
           boru-serv --help      Bu yardım metnini gösterir"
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
                    eprintln!("[boru-serv] HATA: {e}");
                    ExitCode::FAILURE
                }
            },
            other => {
                eprintln!("[boru-serv] Bilinmeyen argüman: {other}");
                ExitCode::FAILURE
            }
        };
    }
    launch_gui()
}
