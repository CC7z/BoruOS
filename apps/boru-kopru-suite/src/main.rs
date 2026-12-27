//! `boru-kopru-suite` — Multicall Rust + GTK4 + TLS binary for BörüKöprü v2.0:
//!   - `boru-koprud`: TLS-only HTTPS/WSS + UDP + uinput + Avahi mDNS + SHA-256 auto-clipboard daemon
//!   - `boru-kopru`: GTK4 Control Center (boru-ui-rs v2.0 20px sheet + connected sidebar + Cairo QR)
//!   - `boru-kopru-overlay`: GTK4 live drawing overlay via runtime `dlopen("libgtk4-layer-shell.so.0")`

mod common;
mod daemon;
mod overlay;
mod tls;
mod uinput;
mod ui;

use std::env;
use std::path::Path;
use std::process::ExitCode;

fn print_suite_help() {
    println!(
        "boru-kopru-suite v2.0.0 — BörüKöprü Çoklu-Çağrı İkilisi (Saf Rust + GTK4 + Gerçek TLS)\n\
         \n\
         Kullanım:\n\
           boru-koprud [seçenekler]             TLS HTTPS/WSS + UDP arka plan motoru\n\
           boru-kopru [seçenekler]              GTK4 Kontrol Merkezi (QR + TLS Parmak İzi)\n\
           boru-kopru-overlay [seçenekler]      Canlı ekran üzeri çizim katmanı\n\
           boru-kopru-suite <applet> [arg...]   Doğrudan alt bileşen çağrısı\n\
           boru-kopru-suite --check             Tüm bileşenlerin duman testlerini çalıştırır\n\
           boru-kopru-suite --help              Bu yardım metnini gösterir"
    );
}

fn run_all_checks() -> ExitCode {
    if let Err(e) = daemon::run_self_check() {
        eprintln!("[boru-kopru-suite] boru-koprud check HATA: {e}");
        return ExitCode::FAILURE;
    }
    if let Err(e) = ui::run_self_check() {
        eprintln!("[boru-kopru-suite] boru-kopru check HATA: {e}");
        return ExitCode::FAILURE;
    }
    if let Err(e) = overlay::run_self_check() {
        eprintln!("[boru-kopru-suite] boru-kopru-overlay check HATA: {e}");
        return ExitCode::FAILURE;
    }
    println!("[boru-kopru-suite] ALL CHECKS OK");
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().collect();
    let invoked = raw_args
        .first()
        .and_then(|s| Path::new(s).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("boru-kopru-suite");

    match invoked {
        "boru-koprud" => return daemon::run(&raw_args[1..]),
        "boru-kopru" => return ui::run(&raw_args[1..]),
        "boru-kopru-overlay" => return overlay::run(&raw_args[1..]),
        _ => {}
    }

    let rest = &raw_args[1..];
    let Some(first) = rest.first().map(String::as_str) else {
        return ui::run(&[]);
    };

    match first {
        "boru-koprud" | "daemon" => daemon::run(&rest[1..]),
        "boru-kopru" | "ui" => ui::run(&rest[1..]),
        "boru-kopru-overlay" | "overlay" => overlay::run(&rest[1..]),
        "--check" => run_all_checks(),
        "--help" | "-h" => {
            print_suite_help();
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("[boru-kopru-suite] Bilinmeyen alt bileşen: {other}");
            print_suite_help();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::mem::size_of;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::time::Duration;

    use futures_util::{SinkExt, StreamExt};
    use rustls::pki_types::ServerName;
    use serde_json::{json, Value};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::{TlsAcceptor, TlsConnector};
    use tokio_tungstenite::tungstenite::protocol::Role;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::WebSocketStream;

    use crate::common::{
        append_archive_record, build_apk_url, build_pairing_uri, constant_time_eq,
        is_auto_clipboard_enabled, load_archive, parse_kopru_message, random_hex,
        sanitize_filename, set_auto_clipboard_enabled, ClipboardLoopGuard,
    };
    use crate::daemon::{spawn_tls_accept_loop, DaemonConfig, DaemonState};
    use crate::overlay::{
        estimate_vertical_scroll_delta, parse_focused_view_json, parse_ppm_vertical_luma,
    };
    use crate::tls::{
        build_pinned_client_config, fingerprint_sha256_hex, format_fingerprint_grouped,
        TlsIdentity,
    };
    use crate::ui::QrMatrix;
    use crate::uinput::{UinputSetup, UI_DEV_CREATE, UI_DEV_DESTROY, UI_SET_EVBIT};

    struct TempDirGuard(std::path::PathBuf);

    impl std::ops::Deref for TempDirGuard {
        type Target = std::path::Path;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl AsRef<std::path::Path> for TempDirGuard {
        fn as_ref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_temp_dir(tag: &str) -> TempDirGuard {
        let p = env::temp_dir().join(format!(
            "boru-kopru-test-{tag}-{}-{}",
            std::process::id(),
            random_hex(4)
        ));
        fs::create_dir_all(&p).expect("temp dir");
        TempDirGuard(p)
    }

    #[test]
    fn tls_identity_generates_ecdsa_p256_cert_with_0600_key_and_stable_fingerprint() {
        let dir = make_temp_dir("tls");
        let id1 = TlsIdentity::load_or_create(&dir).expect("generate tls identity");
        assert!(id1.cert_path.is_file());
        assert!(id1.key_path.is_file());
        assert_eq!(id1.fingerprint.len(), 64);
        assert!(id1
            .fingerprint
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
        assert_eq!(id1.fingerprint, fingerprint_sha256_hex(&id1.cert_der));

        let mode = fs::metadata(&id1.key_path)
            .expect("key metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "server.key must be mode 0600");

        // Reloading must preserve the exact same certificate and SHA-256 fingerprint.
        let id2 = TlsIdentity::load_or_create(&dir).expect("reload tls identity");
        assert_eq!(id1.fingerprint, id2.fingerprint);
        assert_eq!(id1.cert_der, id2.cert_der);

        let grouped = format_fingerprint_grouped(&id1.fingerprint);
        assert_eq!(grouped.split(':').count(), 16);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pairing_uri_and_qr_matrix_include_sha256_fp_and_https_apk() {
        let fp = "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789";
        let uri = build_pairing_uri("192.168.1.25", 8765, 8766, "123456", fp);
        assert_eq!(
            uri,
            format!("borukopru://192.168.1.25:8765?pin=123456&udp=8766&fp={fp}")
        );
        let qr = QrMatrix::encode(&uri).expect("encode pairing QR");
        assert!(qr.width >= 29);
        assert_eq!(qr.dark.len(), qr.width * qr.width);

        let apk_url = build_apk_url("192.168.1.25", 8765);
        assert_eq!(apk_url, "https://192.168.1.25:8765/download/boru-kopru.apk");
    }

    #[test]
    fn clipboard_loop_guard_config_archive_and_filename_sanitization() {
        let mut guard = ClipboardLoopGuard::new();
        let (ok1, h1) = guard.should_accept("Merhaba BörüOS", None);
        let (ok2, h2) = guard.should_accept("Merhaba BörüOS", None);
        let (ok3, h3) = guard.should_accept("Yeni Pano Metni", None);
        assert!(ok1 && !ok2 && h1 == h2 && ok3 && h3 != h1);
        assert!(!guard.should_accept("", None).0);

        assert!(constant_time_eq(b"123456", b"123456"));
        assert!(!constant_time_eq(b"123456", b"123457"));
        assert!(!constant_time_eq(b"12345", b"123456"));

        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename(".."), "dosya.bin");
        assert_eq!(sanitize_filename("rapor.pdf"), "rapor.pdf");

        let dir = make_temp_dir("cfg");
        let cfg = dir.join("kopru-config.json");
        assert!(is_auto_clipboard_enabled(Some(&cfg)));
        set_auto_clipboard_enabled(false, Some(&cfg));
        assert!(!is_auto_clipboard_enabled(Some(&cfg)));

        let arch = dir.join("archive.json");
        let rec = append_archive_record("not.txt", "file", 42, "/tmp/not.txt", "phone->pc", Some(&arch));
        assert_eq!(rec.name, "not.txt");
        assert_eq!(load_archive(Some(&arch)).len(), 1);
        assert!(parse_kopru_message(r#"{"type":"clear"}"#).is_some());
        assert!(parse_kopru_message("not-json").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlay_scroll_estimation_ppm_parser_and_uinput_abi() {
        let prev: Vec<u8> = (0..200).map(|i| (((i * 7) % 180) + 20) as u8).collect();
        assert_eq!(estimate_vertical_scroll_delta(&prev, &prev, 360), 0);

        let down: Vec<u8> = (0..200).map(|i| prev[(i + 24).min(199)]).collect();
        let dy_down = estimate_vertical_scroll_delta(&prev, &down, 360);
        assert!((-28..=-20).contains(&dy_down), "dy_down={dy_down}");

        let up: Vec<u8> = (0usize..200).map(|i| prev[i.saturating_sub(24)]).collect();
        let dy_up = estimate_vertical_scroll_delta(&prev, &up, 360);
        assert!((20..=28).contains(&dy_up), "dy_up={dy_up}");

        let ppm = b"P6\n# comment\n2 2\n255\n\xff\xff\xff\xff\xff\xff\x00\x00\x00\x00\x00\x00";
        let luma = parse_ppm_vertical_luma(ppm);
        assert_eq!(luma.len(), 2);
        assert!(luma[0] > 200);
        assert_eq!(luma[1], 0);

        let fv = parse_focused_view_json(r#"{"x":100,"y":50,"width":1440,"height":900}"#)
            .expect("focused view");
        assert_eq!(fv.width, 1440);

        // Verify Linux uinput struct size and ioctl values match linux/uinput.h
        assert_eq!(size_of::<UinputSetup>(), 92);
        assert_eq!(UI_DEV_CREATE, 0x5501);
        assert_eq!(UI_DEV_DESTROY, 0x5502);
        assert_eq!(UI_SET_EVBIT, 0x4004_5564);
    }

    async fn pinned_https_request(
        port: u16,
        fp: &str,
        raw_req: &str,
    ) -> Result<String, String> {
        let cfg = build_pinned_client_config(fp)?;
        let connector = TlsConnector::from(cfg);
        let tcp = TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| e.to_string())?;
        let sni = ServerName::try_from("localhost").map_err(|e| e.to_string())?;
        let mut tls = connector
            .connect(sni, tcp)
            .await
            .map_err(|e| e.to_string())?;
        tls.write_all(raw_req.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        tls.flush().await.map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        tls.read_to_end(&mut buf).await.map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    #[tokio::test]
    async fn end_to_end_tls_https_wss_and_fail_closed_pinning() {
        let dir = make_temp_dir("e2e");
        let tls = TlsIdentity::load_or_create(&dir).expect("tls");
        let server_cfg = tls.build_server_config().expect("server cfg");
        let acceptor = TlsAcceptor::from(server_cfg);

        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
        let port = listener.local_addr().expect("addr").port();

        let apk_file = dir.join("boru-kopru.apk");
        fs::write(&apk_file, b"PK\x03\x04FAKEAPK").expect("apk");

        let state = Arc::new(DaemonState::new(DaemonConfig {
            http_port: port,
            udp_port: 8766,
            pin: "654321".into(),
            tls: tls.clone(),
            config_path: dir.join("kopru-config.json"),
            archive_path: dir.join("archive.json"),
            receive_dir: dir.join("recv"),
            apk_path: apk_file,
            enable_system_side_effects: false,
        }));

        let task = spawn_tls_accept_loop(listener, acceptor, state.clone());

        // 1. Plain HTTP client must be rejected (no plain HTTP served!)
        {
            let mut plain = TcpStream::connect(("127.0.0.1", port)).await.expect("tcp");
            let _ = plain
                .write_all(b"GET /api/info HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .await;
            let mut resp = Vec::new();
            let _ = tokio::time::timeout(Duration::from_millis(500), plain.read_to_end(&mut resp))
                .await;
            let text = String::from_utf8_lossy(&resp);
            assert!(
                !text.contains("HTTP/1.1 200"),
                "Plain HTTP must never receive 200 OK"
            );
        }

        // 2. Wrong TLS fingerprint must fail closed during TLS handshake!
        let wrong_fp = "0000000000000000000000000000000000000000000000000000000000000000";
        let wrong_res = pinned_https_request(
            port,
            wrong_fp,
            "GET /api/info HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .await;
        assert!(wrong_res.is_err(), "Mismatched TLS fingerprint must be rejected");

        // 3. Matching pinned fingerprint succeeds for /api/info, /download/boru-kopru.apk, /api/upload, /api/files/{id}, /api/archive, /api/clipboard, /api/clipboard-sync
        let info_raw = pinned_https_request(
            port,
            &tls.fingerprint,
            "GET /api/info HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .await
        .expect("pinned /api/info");
        assert!(info_raw.starts_with("HTTP/1.1 200 OK"));
        let info_body = info_raw.split("\r\n\r\n").nth(1).expect("body");
        let info_json: Value = serde_json::from_str(info_body).expect("json");
        assert_eq!(info_json["tls"], json!(true));
        assert_eq!(info_json["tls_fingerprint"], json!(tls.fingerprint));
        assert!(info_json["pairing_uri"]
            .as_str()
            .expect("uri")
            .contains(&format!("&fp={}", tls.fingerprint)));

        let apk_raw = pinned_https_request(
            port,
            &tls.fingerprint,
            "GET /download/boru-kopru.apk HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .await
        .expect("apk");
        assert!(apk_raw.starts_with("HTTP/1.1 200 OK"));
        assert!(apk_raw.contains("FAKEAPK"));

        // Unauthenticated upload rejected with 401
        let unauth = pinned_https_request(
            port,
            &tls.fingerprint,
            "POST /api/upload?filename=test.txt HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nhello",
        )
        .await
        .expect("unauth upload");
        assert!(unauth.starts_with("HTTP/1.1 401"));

        // Multipart authenticated upload succeeds & can be downloaded by ID
        let mp_body = "--BoruBound\r\nContent-Disposition: form-data; name=\"file\"; filename=\"selam.txt\"\r\nContent-Type: text/plain\r\n\r\nBoruKopru\r\n--BoruBound--\r\n";
        let mp_req = format!(
            "POST /api/upload HTTP/1.1\r\nHost: localhost\r\nX-Boru-Pin: 654321\r\nContent-Type: multipart/form-data; boundary=BoruBound\r\nContent-Length: {}\r\n\r\n{mp_body}",
            mp_body.len()
        );
        let upload = pinned_https_request(port, &tls.fingerprint, &mp_req)
            .await
            .expect("upload");
        assert!(upload.starts_with("HTTP/1.1 200 OK"));
        let up_json: Value =
            serde_json::from_str(upload.split("\r\n\r\n").nth(1).expect("body")).expect("json");
        let fid = up_json["item"]["id"].as_str().expect("file id");
        let dl = pinned_https_request(
            port,
            &tls.fingerprint,
            &format!("GET /api/files/{fid} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
        )
        .await
        .expect("download");
        assert!(dl.starts_with("HTTP/1.1 200 OK"));
        assert!(dl.ends_with("BoruKopru"));

        let arch_raw = pinned_https_request(
            port,
            &tls.fingerprint,
            "GET /api/archive HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .await
        .expect("archive");
        assert!(arch_raw.contains("selam.txt"));

        // Clipboard REST + loop guard + clipboard-sync toggle over HTTPS
        let clip_body = r#"{"text":"HTTPS Pano"}"#;
        let clip_req = format!(
            "POST /api/clipboard HTTP/1.1\r\nHost: localhost\r\nX-Boru-Pin: 654321\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{clip_body}",
            clip_body.len()
        );
        let clip1 = pinned_https_request(port, &tls.fingerprint, &clip_req)
            .await
            .expect("clip1");
        assert!(clip1.contains("\"applied\":true"));
        let clip2 = pinned_https_request(port, &tls.fingerprint, &clip_req)
            .await
            .expect("clip2");
        assert!(clip2.contains("\"applied\":false"), "SHA-256 loop guard must block duplicate");

        let sync_off_body = r#"{"enabled":false}"#;
        let sync_off_req = format!(
            "POST /api/clipboard-sync HTTP/1.1\r\nHost: localhost\r\nX-Boru-Pin: 654321\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sync_off_body}",
            sync_off_body.len()
        );
        let sync_off = pinned_https_request(port, &tls.fingerprint, &sync_off_req)
            .await
            .expect("sync off");
        assert!(sync_off.contains("\"enabled\":false"));
        let sync_get = pinned_https_request(
            port,
            &tls.fingerprint,
            "GET /api/clipboard-sync HTTP/1.1\r\nHost: localhost\r\n\r\n",
        )
        .await
        .expect("sync get");
        assert!(sync_get.contains("\"enabled\":false"));

        // Re-enable auto_clipboard before WSS test
        let sync_on_body = r#"{"enabled":true}"#;
        let sync_on_req = format!(
            "POST /api/clipboard-sync HTTP/1.1\r\nHost: localhost\r\nX-Boru-Pin: 654321\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{sync_on_body}",
            sync_on_body.len()
        );
        let _ = pinned_https_request(port, &tls.fingerprint, &sync_on_req)
            .await
            .expect("sync on");

        // 4. WSS over pinned TLS succeeds, sends `paired`, and enforces clipboard loop guard
        {
            let cfg = build_pinned_client_config(&tls.fingerprint).expect("client cfg");
            let connector = TlsConnector::from(cfg);
            let tcp = TcpStream::connect(("127.0.0.1", port)).await.expect("tcp");
            let sni = ServerName::try_from("localhost").expect("sni");
            let mut tls_s = connector.connect(sni, tcp).await.expect("tls");
            let ws_req = "GET /ws?pin=654321 HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
            tls_s.write_all(ws_req.as_bytes()).await.expect("ws req");
            tls_s.flush().await.expect("flush");

            let mut hdr_buf = Vec::new();
            let mut b = [0u8; 1];
            while !hdr_buf.ends_with(b"\r\n\r\n") {
                tls_s.read_exact(&mut b).await.expect("hdr byte");
                hdr_buf.push(b[0]);
            }
            let hdr_str = String::from_utf8_lossy(&hdr_buf);
            assert!(hdr_str.starts_with("HTTP/1.1 101"), "hdr={hdr_str}");

            let mut ws = WebSocketStream::from_raw_socket(tls_s, Role::Client, None).await;
            let first = ws.next().await.expect("frame").expect("ok");
            let Message::Text(txt) = first else {
                panic!("expected paired text frame");
            };
            let paired: Value = serde_json::from_str(&txt).expect("paired json");
            assert_eq!(paired["type"], json!("paired"));
            assert_eq!(paired["ok"], json!(true));
            assert_eq!(paired["tls"], json!(true));

            // Send clipboard_set via WSS
            ws.send(Message::Text(
                json!({"type": "clipboard_set", "text": "TLS Pano Testi"}).to_string(),
            ))
            .await
            .expect("send clip");
            let update = ws.next().await.expect("archive_update").expect("ok");
            let Message::Text(utxt) = update else {
                panic!("expected archive_update frame");
            };
            assert!(utxt.contains("archive_update"));
            let _ = ws.close(None).await;
        }

        task.abort();
        let _ = fs::remove_dir_all(&dir);
    }
}
