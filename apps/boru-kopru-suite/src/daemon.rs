//! `boru-koprud` — Pure Rust TLS-only HTTPS/WSS + UDP + Avahi mDNS + SHA-256 Auto-Clipboard Daemon.
//!
//! Plain HTTP / WS is never served: every TCP connection is wrapped in `tokio-rustls` using
//! the ECDSA P-256 certificate in `~/.local/share/boru-kopru/server.crt`.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use boru_ui_rs::{copy_text_to_clipboard, send_text_to_borudrop, send_to_borudrop};
use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::ServerName;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use crate::common::{
    append_archive_record, archive_file_path, build_apk_url, build_pairing_uri, constant_time_eq,
    data_dir, detect_lan_ip, forward_to_overlay, get_hostname, get_or_create_pin,
    is_auto_clipboard_enabled, kopru_config_path, load_archive, parse_kopru_message, receive_dir,
    sanitize_filename, set_auto_clipboard_enabled, truncate_chars, which_program,
    ClipboardLoopGuard, APK_SYSTEM_PATH, DEFAULT_HTTP_PORT, DEFAULT_UDP_PORT,
};
use crate::tls::{build_pinned_client_config, TlsIdentity};
use crate::uinput::VirtualTouchpadBridge;

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 256 * 1024 * 1024;

pub struct DaemonState {
    pub http_port: u16,
    pub udp_port: u16,
    pub pin: String,
    pub tls: TlsIdentity,
    pub config_path: PathBuf,
    pub archive_path: PathBuf,
    pub receive_dir: PathBuf,
    pub apk_path: PathBuf,
    pub enable_system_side_effects: bool,
    pub clip_guard: Mutex<ClipboardLoopGuard>,
    pub touchpad: Mutex<VirtualTouchpadBridge>,
    pub ws_clients: Mutex<HashMap<u64, mpsc::UnboundedSender<String>>>,
    pub next_ws_id: AtomicU64,
}

pub struct DaemonConfig {
    pub http_port: u16,
    pub udp_port: u16,
    pub pin: String,
    pub tls: TlsIdentity,
    pub config_path: PathBuf,
    pub archive_path: PathBuf,
    pub receive_dir: PathBuf,
    pub apk_path: PathBuf,
    pub enable_system_side_effects: bool,
}

impl DaemonState {
    pub fn new(cfg: DaemonConfig) -> Self {
        Self {
            http_port: cfg.http_port,
            udp_port: cfg.udp_port,
            pin: cfg.pin,
            tls: cfg.tls,
            config_path: cfg.config_path,
            archive_path: cfg.archive_path,
            receive_dir: cfg.receive_dir,
            apk_path: cfg.apk_path,
            enable_system_side_effects: cfg.enable_system_side_effects,
            clip_guard: Mutex::new(ClipboardLoopGuard::new()),
            touchpad: Mutex::new(VirtualTouchpadBridge::new()),
            ws_clients: Mutex::new(HashMap::new()),
            next_ws_id: AtomicU64::new(1),
        }
    }

    pub fn verify_pin(&self, candidate: &str) -> bool {
        !candidate.is_empty() && constant_time_eq(candidate.as_bytes(), self.pin.as_bytes())
    }

    pub fn broadcast_ws(&self, payload: &Value, exclude_id: Option<u64>) {
        let Ok(raw) = serde_json::to_string(payload) else {
            return;
        };
        let mut map = self.ws_clients.lock().unwrap_or_else(|e| e.into_inner());
        let mut stale = Vec::new();
        for (&id, tx) in map.iter() {
            if Some(id) == exclude_id {
                continue;
            }
            if tx.send(raw.clone()).is_err() {
                stale.push(id);
            }
        }
        for id in stale {
            map.remove(&id);
        }
    }

    pub fn paired_client_count(&self) -> usize {
        self.ws_clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    pub fn apply_incoming_clipboard(
        &self,
        text: &str,
        incoming_hash: Option<&str>,
        exclude_ws: Option<u64>,
    ) -> bool {
        if !is_auto_clipboard_enabled(Some(&self.config_path)) {
            return false;
        }
        let (accept, final_hash) = {
            let mut guard = self.clip_guard.lock().unwrap_or_else(|e| e.into_inner());
            guard.should_accept(text, incoming_hash)
        };
        if !accept {
            return false;
        }
        if self.enable_system_side_effects {
            let clip_copy = text.to_string();
            tokio::task::spawn_blocking(move || {
                let _ = copy_text_to_clipboard(&clip_copy);
                let _ = send_text_to_borudrop(&clip_copy, "boru-kopru");
            });
        }
        let preview = truncate_chars(text, 48);
        append_archive_record(
            &preview,
            "clipboard",
            text.len() as u64,
            "",
            "phone->pc",
            Some(&self.archive_path),
        );
        self.broadcast_ws(
            &json!({ "type": "clipboard", "text": text, "sha256": final_hash }),
            exclude_ws,
        );
        self.broadcast_ws(&json!({ "type": "archive_update" }), None);
        true
    }
}

/// Async stream wrapper prepending bytes already buffered during HTTP upgrade header parsing.
struct PrefixedStream<S> {
    prefix: Vec<u8>,
    pos: usize,
    inner: S,
}

impl<S: AsyncRead + Unpin> AsyncRead for PrefixedStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.pos < self.prefix.len() {
            let rem = &self.prefix[self.pos..];
            let n = rem.len().min(buf.remaining());
            buf.put_slice(&rem[..n]);
            self.pos += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PrefixedStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

struct HttpRequestHead {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query_string(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(pair), String::new()),
        };
        map.insert(k, v);
    }
    map
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

async fn read_http_head<S: AsyncRead + Unpin>(
    stream: &mut S,
) -> Result<Option<(HttpRequestHead, Vec<u8>)>, String> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() >= MAX_HEADER_BYTES {
            return Err("HTTP başlığı çok büyük".into());
        }
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|e| format!("Okuma hatası: {e}"))?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err("Eksik HTTP isteği".into());
        }
        buf.extend_from_slice(&chunk[..n]);
    };

    let head_bytes = &buf[..header_end];
    let leftover = buf[header_end + 4..].to_vec();
    let head_str = String::from_utf8_lossy(head_bytes);
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().ok_or_else(|| "Boş HTTP istek satırı".to_string())?;
    let mut parts = req_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| "HTTP metodu eksik".to_string())?
        .to_ascii_uppercase();
    let target = parts
        .next()
        .ok_or_else(|| "HTTP yolu eksik".to_string())?;

    let (raw_path, query) = match target.split_once('?') {
        Some((p, q)) => (p, parse_query_string(q)),
        None => (target, HashMap::new()),
    };

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    Ok(Some((
        HttpRequestHead {
            method,
            path: raw_path.to_string(),
            query,
            headers,
        },
        leftover,
    )))
}

async fn read_chunked_body<S: AsyncRead + Unpin>(
    stream: &mut S,
    initial: Vec<u8>,
) -> Result<Vec<u8>, String> {
    let mut buf = initial;
    let mut out = Vec::new();
    let mut tmp = [0u8; 8192];

    loop {
        let line_end = loop {
            if let Some(pos) = find_subsequence(&buf, b"\r\n") {
                break pos;
            }
            let n = stream
                .read(&mut tmp)
                .await
                .map_err(|e| format!("Chunked okuma hatası: {e}"))?;
            if n == 0 {
                return Err("Eksik chunked gövde".into());
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.len() > MAX_BODY_BYTES {
                return Err("İstek gövdesi sınırını aştı".into());
            }
        };

        let size_line = String::from_utf8_lossy(&buf[..line_end]).to_string();
        buf.drain(..line_end + 2);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(size_hex, 16)
            .map_err(|_| "Geçersiz chunked uzunluk".to_string())?;
        if chunk_len == 0 {
            break;
        }
        if out.len().saturating_add(chunk_len) > MAX_BODY_BYTES {
            return Err("İstek gövdesi 256 MB sınırını aştı".into());
        }
        while buf.len() < chunk_len + 2 {
            let n = stream
                .read(&mut tmp)
                .await
                .map_err(|e| format!("Chunked veri okuma hatası: {e}"))?;
            if n == 0 {
                return Err("Kesik chunked veri".into());
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        out.extend_from_slice(&buf[..chunk_len]);
        buf.drain(..chunk_len + 2);
    }
    Ok(out)
}

async fn read_http_body<S: AsyncRead + Unpin>(
    stream: &mut S,
    headers: &HashMap<String, String>,
    mut leftover: Vec<u8>,
) -> Result<Vec<u8>, String> {
    if headers
        .get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false)
    {
        return read_chunked_body(stream, leftover).await;
    }

    let content_len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return Err("İstek gövdesi 256 MB sınırını aştı".into());
    }
    if content_len == 0 {
        return Ok(Vec::new());
    }
    if leftover.len() > content_len {
        leftover.truncate(content_len);
        return Ok(leftover);
    }
    leftover.reserve(content_len - leftover.len());
    while leftover.len() < content_len {
        let mut buf = [0u8; 16384];
        let to_read = (content_len - leftover.len()).min(buf.len());
        let n = stream
            .read(&mut buf[..to_read])
            .await
            .map_err(|e| format!("Gövde okuma hatası: {e}"))?;
        if n == 0 {
            break;
        }
        leftover.extend_from_slice(&buf[..n]);
    }
    Ok(leftover)
}

fn extract_multipart_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';').skip(1) {
        let trimmed = part.trim();
        if let Some(rest) = trimmed
            .strip_prefix("boundary=")
            .or_else(|| trimmed.strip_prefix("BOUNDARY="))
        {
            let unquoted = rest.trim().trim_matches('"');
            if !unquoted.is_empty() {
                return Some(unquoted.to_string());
            }
        }
    }
    None
}

fn parse_multipart_file(content_type: &str, body: &[u8]) -> Option<(String, Vec<u8>)> {
    let boundary = extract_multipart_boundary(content_type)?;
    let delim = format!("--{boundary}").into_bytes();
    let mut cursor = find_subsequence(body, &delim)?;
    while cursor < body.len() {
        cursor += delim.len();
        if body[cursor..].starts_with(b"--") {
            break;
        }
        if body[cursor..].starts_with(b"\r\n") {
            cursor += 2;
        }
        let next_pos = find_subsequence(&body[cursor..], &delim)
            .map(|rel| cursor + rel)
            .unwrap_or(body.len());
        let part = &body[cursor..next_pos];
        if let Some(hdr_end) = find_subsequence(part, b"\r\n\r\n") {
            let hdr_txt = String::from_utf8_lossy(&part[..hdr_end]);
            let mut payload = &part[hdr_end + 4..];
            if payload.ends_with(b"\r\n") {
                payload = &payload[..payload.len() - 2];
            }
            let is_file_field = hdr_txt.contains("name=\"file\"") || hdr_txt.contains("name=file");
            if is_file_field {
                let mut fname = String::from("dosya.bin");
                if let Some(idx) = hdr_txt.find("filename=\"") {
                    let rest = &hdr_txt[idx + 10..];
                    if let Some(end_q) = rest.find('"') {
                        fname = rest[..end_q].to_string();
                    }
                }
                return Some((sanitize_filename(&fname), payload.to_vec()));
            }
        }
        cursor = next_pos;
    }
    None
}

async fn write_http_response<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: u16,
    reason: &str,
    content_type: &str,
    extra_headers: &[(&str, String)],
    body: &[u8],
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await?;
    stream.shutdown().await
}

async fn write_json_response<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: u16,
    reason: &str,
    val: &Value,
) -> io::Result<()> {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_http_response(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        &[],
        &body,
    )
    .await
}

async fn write_file_response<S: AsyncWrite + Unpin>(
    stream: &mut S,
    path: &Path,
    content_type: &str,
    download_name: &str,
) -> io::Result<()> {
    let meta = tokio::fs::metadata(path).await?;
    let safe_name = sanitize_filename(download_name);
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nContent-Disposition: attachment; filename=\"{safe_name}\"\r\nConnection: close\r\n\r\n",
        meta.len()
    );
    stream.write_all(head.as_bytes()).await?;
    let mut file = tokio::fs::File::open(path).await?;
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        stream.write_all(&buf[..n]).await?;
    }
    stream.flush().await?;
    stream.shutdown().await
}

fn request_pin(req: &HttpRequestHead) -> String {
    req.headers
        .get("x-boru-pin")
        .cloned()
        .or_else(|| req.query.get("pin").cloned())
        .unwrap_or_default()
}

async fn handle_ws_connection<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: S,
    req: HttpRequestHead,
    state: Arc<DaemonState>,
) {
    let mut ws = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
    let client_id = state.next_ws_id.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let mut authed = state.verify_pin(&request_pin(&req));
    if authed {
        state
            .ws_clients
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(client_id, tx.clone());
        let arch = load_archive(Some(&state.archive_path));
        let top: Vec<_> = arch.into_iter().take(30).collect();
        let paired_msg = json!({
            "type": "paired",
            "ok": true,
            "tls": true,
            "tls_fingerprint": state.tls.fingerprint,
            "auto_clipboard": is_auto_clipboard_enabled(Some(&state.config_path)),
            "archive": top,
        });
        if ws
            .send(Message::Text(paired_msg.to_string()))
            .await
            .is_err()
        {
            state
                .ws_clients
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&client_id);
            return;
        }
    }

    let mut ping_interval = tokio::time::interval(Duration::from_secs(20));
    ping_interval.tick().await;

    loop {
        tokio::select! {
            maybe_out = rx.recv() => {
                match maybe_out {
                    Some(msg) => {
                        if ws.send(Message::Text(msg)).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            _ = ping_interval.tick() => {
                if ws.send(Message::Ping(Vec::new())).await.is_err() {
                    break;
                }
            }
            maybe_in = ws.next() => {
                let Some(Ok(frame)) = maybe_in else {
                    break;
                };
                match frame {
                    Message::Text(raw) => {
                        let Some(msg) = parse_kopru_message(&raw) else {
                            continue;
                        };
                        let mtype = msg.get("type").and_then(Value::as_str).unwrap_or("");
                        if !authed {
                            let provided_pin = msg.get("pin").and_then(Value::as_str).unwrap_or("");
                            if mtype == "pair" && state.verify_pin(provided_pin) {
                                authed = true;
                                state
                                    .ws_clients
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .insert(client_id, tx.clone());
                                let arch = load_archive(Some(&state.archive_path));
                                let top: Vec<_> = arch.into_iter().take(30).collect();
                                let paired_msg = json!({
                                    "type": "paired",
                                    "ok": true,
                                    "tls": true,
                                    "tls_fingerprint": state.tls.fingerprint,
                                    "auto_clipboard": is_auto_clipboard_enabled(Some(&state.config_path)),
                                    "archive": top,
                                });
                                if ws.send(Message::Text(paired_msg.to_string())).await.is_err() {
                                    break;
                                }
                            } else {
                                let err = json!({"type": "error", "error": "Geçersiz PIN"});
                                let _ = ws.send(Message::Text(err.to_string())).await;
                            }
                            continue;
                        }

                        match mtype {
                            "clipboard_set" => {
                                let txt = msg.get("text").and_then(Value::as_str).unwrap_or("");
                                let digest = msg.get("sha256").and_then(Value::as_str);
                                state.apply_incoming_clipboard(txt, digest, Some(client_id));
                            }
                            "clipboard_sync_toggle" => {
                                let enabled = msg.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                                let saved = set_auto_clipboard_enabled(enabled, Some(&state.config_path));
                                state.broadcast_ws(&json!({"type": "clipboard_sync_state", "enabled": saved}), None);
                            }
                            "stroke_start" | "stroke_point" | "stroke_end" | "hover" | "clear" | "undo" | "set_mode" | "set_scroll_sync" => {
                                if state.enable_system_side_effects {
                                    forward_to_overlay(&msg);
                                }
                                state.broadcast_ws(&msg, Some(client_id));
                            }
                            "touchpad_move" | "touchpad_click" | "touchpad_scroll"
                                if state.enable_system_side_effects =>
                            {
                                let mut tp = state.touchpad.lock().unwrap_or_else(|e| e.into_inner());
                                tp.handle_touchpad(&msg);
                            }
                            _ => {}
                        }
                    }
                    Message::Ping(payload) => {
                        if ws.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        }
    }

    state
        .ws_clients
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&client_id);
}

async fn handle_tls_connection(
    tcp: TcpStream,
    peer: SocketAddr,
    acceptor: TlsAcceptor,
    state: Arc<DaemonState>,
) {
    let Ok(mut tls_stream) = acceptor.accept(tcp).await else {
        // Plain HTTP or invalid TLS handshake is dropped immediately.
        return;
    };

    let Ok(Some((req, leftover))) = read_http_head(&mut tls_stream).await else {
        return;
    };

    let is_ws_upgrade = req.method == "GET"
        && req.path == "/ws"
        && req
            .headers
            .get("upgrade")
            .map(|v| v.eq_ignore_ascii_case("websocket"))
            .unwrap_or(false);

    if is_ws_upgrade {
        let Some(ws_key) = req.headers.get("sec-websocket-key") else {
            let _ = write_json_response(
                &mut tls_stream,
                400,
                "Bad Request",
                &json!({"ok": false, "error": "Sec-WebSocket-Key eksik"}),
            )
            .await;
            return;
        };
        let accept = derive_accept_key(ws_key.as_bytes());
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        if tls_stream.write_all(resp.as_bytes()).await.is_err()
            || tls_stream.flush().await.is_err()
        {
            return;
        }
        let prefixed = PrefixedStream {
            prefix: leftover,
            pos: 0,
            inner: tls_stream,
        };
        handle_ws_connection(prefixed, req, state).await;
        return;
    }

    let is_loopback = peer.ip().is_loopback();
    let authed = state.verify_pin(&request_pin(&req));

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/info") => {
            let ip = detect_lan_ip();
            let apk_ok = state.apk_path.is_file();
            let apk_size = if apk_ok {
                fs::metadata(&state.apk_path).map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
            let mut info = json!({
                "host": ip,
                "http_port": state.http_port,
                "udp_port": state.udp_port,
                "tls": true,
                "tls_fingerprint": state.tls.fingerprint,
                "paired_clients": state.paired_client_count(),
                "auto_clipboard": is_auto_clipboard_enabled(Some(&state.config_path)),
                "apk_available": apk_ok,
                "apk_size": apk_size,
                "apk_url": build_apk_url(&ip, state.http_port),
            });
            if is_loopback || authed {
                if let Some(obj) = info.as_object_mut() {
                    obj.insert("pin".into(), Value::String(state.pin.clone()));
                    obj.insert(
                        "pairing_uri".into(),
                        Value::String(build_pairing_uri(
                            &ip,
                            state.http_port,
                            state.udp_port,
                            &state.pin,
                            &state.tls.fingerprint,
                        )),
                    );
                }
            }
            let _ = write_json_response(&mut tls_stream, 200, "OK", &info).await;
        }
        ("GET", "/download/boru-kopru.apk") => {
            if !state.apk_path.is_file() {
                let _ = write_http_response(
                    &mut tls_stream,
                    404,
                    "Not Found",
                    "text/plain; charset=utf-8",
                    &[],
                    "boru-kopru.apk henüz bulunamadı".as_bytes(),
                )
                .await;
            } else {
                let _ = write_file_response(
                    &mut tls_stream,
                    &state.apk_path,
                    "application/vnd.android.package-archive",
                    "boru-kopru.apk",
                )
                .await;
            }
        }
        ("GET", "/api/archive") => {
            let items = load_archive(Some(&state.archive_path));
            let _ = write_json_response(&mut tls_stream, 200, "OK", &json!({ "items": items })).await;
        }
        ("POST", "/api/upload") => {
            if !authed {
                let _ = write_json_response(
                    &mut tls_stream,
                    401,
                    "Unauthorized",
                    &json!({"ok": false, "error": "Geçersiz PIN"}),
                )
                .await;
                return;
            }
            let Ok(body) = read_http_body(&mut tls_stream, &req.headers, leftover).await else {
                let _ = write_json_response(
                    &mut tls_stream,
                    400,
                    "Bad Request",
                    &json!({"ok": false, "error": "Yükleme gövdesi okunamadı"}),
                )
                .await;
                return;
            };
            let ct = req
                .headers
                .get("content-type")
                .map(String::as_str)
                .unwrap_or("");
            let (fname, content) = if ct.to_ascii_lowercase().starts_with("multipart/") {
                parse_multipart_file(ct, &body)
                    .unwrap_or_else(|| ("aktarim.bin".to_string(), body))
            } else {
                let raw_name = req
                    .query
                    .get("filename")
                    .map(String::as_str)
                    .unwrap_or("dosya.bin");
                (sanitize_filename(raw_name), body)
            };

            if fs::create_dir_all(&state.receive_dir).is_err() {
                let _ = write_json_response(
                    &mut tls_stream,
                    500,
                    "Internal Server Error",
                    &json!({"ok": false, "error": "Hedef dizin oluşturulamadı"}),
                )
                .await;
                return;
            }

            let mut target = state.receive_dir.join(&fname);
            let stem = Path::new(&fname)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("dosya");
            let ext = Path::new(&fname)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let mut cnt = 1u32;
            while target.exists() {
                let next_name = if ext.is_empty() {
                    format!("{stem}_{cnt}")
                } else {
                    format!("{stem}_{cnt}.{ext}")
                };
                target = state.receive_dir.join(next_name);
                cnt += 1;
            }
            if tokio::fs::write(&target, &content).await.is_err() {
                let _ = write_json_response(
                    &mut tls_stream,
                    500,
                    "Internal Server Error",
                    &json!({"ok": false, "error": "Dosya yazılamadı"}),
                )
                .await;
                return;
            }
            if state.enable_system_side_effects {
                let p = target.clone();
                tokio::task::spawn_blocking(move || {
                    let _ = send_to_borudrop(&[p], "boru-kopru");
                });
            }
            let saved_name = target
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&fname);
            let rec = append_archive_record(
                saved_name,
                "file",
                content.len() as u64,
                &target.display().to_string(),
                "phone->pc",
                Some(&state.archive_path),
            );
            state.broadcast_ws(&json!({"type": "archive_update", "item": rec}), None);
            let _ = write_json_response(
                &mut tls_stream,
                200,
                "OK",
                &json!({"ok": true, "item": rec}),
            )
            .await;
        }
        ("GET", p) if p.starts_with("/api/files/") => {
            let fid = percent_decode(&p["/api/files/".len()..]);
            let items = load_archive(Some(&state.archive_path));
            if let Some(found) = items
                .into_iter()
                .find(|it| it.id == fid && !it.path.is_empty() && Path::new(&it.path).is_file())
            {
                let path = Path::new(&found.path);
                let _ = write_file_response(
                    &mut tls_stream,
                    path,
                    "application/octet-stream",
                    &found.name,
                )
                .await;
            } else {
                let _ = write_http_response(
                    &mut tls_stream,
                    404,
                    "Not Found",
                    "text/plain; charset=utf-8",
                    &[],
                    "Dosya bulunamadı".as_bytes(),
                )
                .await;
            }
        }
        ("POST", "/api/clipboard") => {
            if !authed {
                let _ = write_json_response(
                    &mut tls_stream,
                    401,
                    "Unauthorized",
                    &json!({"ok": false, "error": "Geçersiz PIN"}),
                )
                .await;
                return;
            }
            let Ok(body) = read_http_body(&mut tls_stream, &req.headers, leftover).await else {
                let _ = write_json_response(
                    &mut tls_stream,
                    400,
                    "Bad Request",
                    &json!({"ok": false, "error": "Gövde okunamadı"}),
                )
                .await;
                return;
            };
            let data: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
            let txt = data.get("text").and_then(Value::as_str).unwrap_or("");
            let digest = data
                .get("sha256")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let applied = state.apply_incoming_clipboard(txt, digest, None);
            let _ = write_json_response(
                &mut tls_stream,
                200,
                "OK",
                &json!({
                    "ok": true,
                    "applied": applied,
                    "auto_clipboard": is_auto_clipboard_enabled(Some(&state.config_path)),
                }),
            )
            .await;
        }
        ("GET", "/api/clipboard-sync") => {
            let _ = write_json_response(
                &mut tls_stream,
                200,
                "OK",
                &json!({"enabled": is_auto_clipboard_enabled(Some(&state.config_path))}),
            )
            .await;
        }
        ("POST", "/api/clipboard-sync") => {
            if !is_loopback && !authed {
                let _ = write_json_response(
                    &mut tls_stream,
                    401,
                    "Unauthorized",
                    &json!({"ok": false, "error": "Geçersiz PIN"}),
                )
                .await;
                return;
            }
            let Ok(body) = read_http_body(&mut tls_stream, &req.headers, leftover).await else {
                let _ = write_json_response(
                    &mut tls_stream,
                    400,
                    "Bad Request",
                    &json!({"ok": false, "error": "Gövde okunamadı"}),
                )
                .await;
                return;
            };
            let data: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
            let enabled = data.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let saved = set_auto_clipboard_enabled(enabled, Some(&state.config_path));
            state.broadcast_ws(&json!({"type": "clipboard_sync_state", "enabled": saved}), None);
            let _ = write_json_response(
                &mut tls_stream,
                200,
                "OK",
                &json!({"ok": true, "enabled": saved}),
            )
            .await;
        }
        _ => {
            let _ = write_json_response(
                &mut tls_stream,
                404,
                "Not Found",
                &json!({"ok": false, "error": "Uç nokta bulunamadı"}),
            )
            .await;
        }
    }
}

async fn process_pc_clipboard(state: &Arc<DaemonState>) {
    if !state.enable_system_side_effects {
        return;
    }
    if !is_auto_clipboard_enabled(Some(&state.config_path)) || state.paired_client_count() == 0 {
        return;
    }
    if which_program("wl-paste").is_none() {
        return;
    }
    let output = tokio::time::timeout(
        Duration::from_millis(1500),
        tokio::process::Command::new("wl-paste")
            .arg("--no-newline")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output(),
    )
    .await;

    let Ok(Ok(out)) = output else {
        return;
    };
    if !out.status.success() || out.stdout.is_empty() {
        return;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (accept, digest) = {
        let mut guard = state.clip_guard.lock().unwrap_or_else(|e| e.into_inner());
        guard.should_accept(&text, None)
    };
    if !accept {
        return;
    }
    let text_drop = text.clone();
    tokio::task::spawn_blocking(move || {
        let _ = send_text_to_borudrop(&text_drop, "boru-kopru");
    });
    let preview = truncate_chars(&text, 48);
    append_archive_record(
        &preview,
        "clipboard",
        text.len() as u64,
        "",
        "pc->phone",
        Some(&state.archive_path),
    );
    state.broadcast_ws(&json!({"type": "clipboard", "text": text, "sha256": digest}), None);
    state.broadcast_ws(&json!({"type": "archive_update"}), None);
}

async fn clipboard_watcher(state: Arc<DaemonState>) {
    loop {
        if which_program("wl-paste").is_some() && env::var_os("WAYLAND_DISPLAY").is_some() {
            if let Ok(mut child) = tokio::process::Command::new("wl-paste")
                .args(["--type", "text", "--watch", "printf", "BORU_CLIP_CHANGED\n"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
            {
                if let Some(stdout) = child.stdout.take() {
                    let mut lines = BufReader::new(stdout).lines();
                    while let Ok(Some(_)) = lines.next_line().await {
                        process_pc_clipboard(&state).await;
                    }
                }
                let _ = child.kill().await;
            }
        }
        tokio::time::sleep(Duration::from_millis(2500)).await;
        process_pc_clipboard(&state).await;
    }
}

async fn udp_listener_loop(sock: UdpSocket, state: Arc<DaemonState>) {
    let mut buf = vec![0u8; 65535];
    loop {
        let Ok((n, _addr)) = sock.recv_from(&mut buf).await else {
            break;
        };
        let raw = String::from_utf8_lossy(&buf[..n]);
        let Some(msg) = parse_kopru_message(&raw) else {
            continue;
        };
        let pkt_pin = msg.get("pin").and_then(Value::as_str).unwrap_or("");
        if !state.verify_pin(pkt_pin) {
            continue;
        }
        let mtype = msg.get("type").and_then(Value::as_str).unwrap_or("");
        match mtype {
            "touchpad_move" | "touchpad_click" | "touchpad_scroll"
                if state.enable_system_side_effects =>
            {
                let mut tp = state.touchpad.lock().unwrap_or_else(|e| e.into_inner());
                tp.handle_touchpad(&msg);
            }
            "stroke_start" | "stroke_point" | "stroke_end" | "hover" | "clear" | "undo"
                if state.enable_system_side_effects =>
            {
                forward_to_overlay(&msg);
            }
            _ => {}
        }
    }
}

struct ChildGuard(Option<Child>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn spawn_avahi_publisher(http_port: u16, udp_port: u16) -> ChildGuard {
    if which_program("avahi-publish-service").is_none() {
        return ChildGuard(None);
    }
    let service_name = format!("BoruKopru ({})", get_hostname());
    let child = Command::new("avahi-publish-service")
        .args([
            service_name,
            "_borukopru._tcp".into(),
            http_port.to_string(),
            format!("udp={udp_port}"),
            "tls=1".into(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok();
    ChildGuard(child)
}

/// Spawn TLS HTTPS/WSS accept loop on an existing bound `TcpListener` (shared by daemon & tests).
pub fn spawn_tls_accept_loop(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    state: Arc<DaemonState>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((tcp, peer)) = listener.accept().await else {
                break;
            };
            let acc = acceptor.clone();
            let st = state.clone();
            tokio::spawn(async move {
                handle_tls_connection(tcp, peer, acc, st).await;
            });
        }
    })
}

async fn serve_daemon(http_port: u16, udp_port: u16) -> Result<(), String> {
    let tls = TlsIdentity::load_or_create(&data_dir())?;
    let server_cfg = tls.build_server_config()?;
    let acceptor = TlsAcceptor::from(server_cfg);
    let pin = get_or_create_pin(None);

    let state = Arc::new(DaemonState::new(DaemonConfig {
        http_port,
        udp_port,
        pin: pin.clone(),
        tls: tls.clone(),
        config_path: kopru_config_path(),
        archive_path: archive_file_path(),
        receive_dir: receive_dir(),
        apk_path: PathBuf::from(APK_SYSTEM_PATH),
        enable_system_side_effects: true,
    }));

    let listener = TcpListener::bind(("0.0.0.0", http_port))
        .await
        .map_err(|e| format!("HTTPS/WSS portu ({http_port}) açılamadı: {e}"))?;
    let udp_sock = UdpSocket::bind(("0.0.0.0", udp_port))
        .await
        .map_err(|e| format!("UDP portu ({udp_port}) açılamadı: {e}"))?;

    let _mdns_guard = spawn_avahi_publisher(http_port, udp_port);
    let accept_task = spawn_tls_accept_loop(listener, acceptor, state.clone());
    let udp_task = tokio::spawn(udp_listener_loop(udp_sock, state.clone()));
    let watch_task = tokio::spawn(clipboard_watcher(state.clone()));

    println!(
        "[boru-koprud] Dinleniyor -> HTTPS/WSS :{http_port}, UDP :{udp_port}, PIN={pin}, TLS_FP={}, CERT={}",
        tls.fingerprint,
        tls.cert_path.display()
    );

    let _ = tokio::signal::ctrl_c().await;
    accept_task.abort();
    udp_task.abort();
    watch_task.abort();
    Ok(())
}

/// Send a pinned HTTPS `POST /api/clipboard-sync` to the local `boru-koprud` instance.
pub fn post_local_clipboard_sync(
    http_port: u16,
    pin: &str,
    expected_fp: &str,
    enabled: bool,
) -> Result<(), String> {
    let client_cfg = build_pinned_client_config(expected_fp)?;
    let connector = TlsConnector::from(client_cfg);
    let body = json!({ "enabled": enabled }).to_string();
    let req = format!(
        "POST /api/clipboard-sync HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nX-Boru-Pin: {pin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Tokio runtime hatası: {e}"))?;

    rt.block_on(async move {
        let tcp = tokio::time::timeout(
            Duration::from_millis(1500),
            TcpStream::connect(("127.0.0.1", http_port)),
        )
        .await
        .map_err(|_| "boru-koprud bağlantı zaman aşımı".to_string())?
        .map_err(|e| format!("boru-koprud bağlanılamadı: {e}"))?;

        let server_name = ServerName::try_from("localhost")
            .map_err(|e| format!("ServerName hatası: {e}"))?;
        let mut tls = tokio::time::timeout(
            Duration::from_millis(1500),
            connector.connect(server_name, tcp),
        )
        .await
        .map_err(|_| "TLS el sıkışma zaman aşımı".to_string())?
        .map_err(|e| format!("TLS doğrulama hatası: {e}"))?;

        tls.write_all(req.as_bytes())
            .await
            .map_err(|e| format!("HTTPS yazma hatası: {e}"))?;
        tls.flush()
            .await
            .map_err(|e| format!("HTTPS flush hatası: {e}"))?;
        let mut resp = [0u8; 256];
        let _ = tls.read(&mut resp).await;
        Ok(())
    })
}

pub fn run_self_check() -> Result<(), String> {
    let mut guard = ClipboardLoopGuard::new();
    let (ok1, h1) = guard.should_accept("Merhaba BoruOS", None);
    let (ok2, h2) = guard.should_accept("Merhaba BoruOS", None);
    let (ok3, h3) = guard.should_accept("Yeni Metin", None);
    if !ok1 || ok2 || h1 != h2 || !ok3 || h3 == h1 {
        return Err("ClipboardLoopGuard SHA-256 doğrulaması başarısız".into());
    }

    let parsed = parse_kopru_message(r#"{"type":"clipboard_sync_toggle","enabled":false}"#)
        .ok_or_else(|| "Geçerli JSON mesajı ayrıştırılamadı".to_string())?;
    if parsed.get("enabled").and_then(Value::as_bool) != Some(false) {
        return Err("clipboard_sync_toggle ayrıştırması hatalı".into());
    }
    if parse_kopru_message("invalid").is_some() {
        return Err("Geçersiz JSON kabul edildi".into());
    }

    let tmp = env::temp_dir().join(format!(
        "boru-koprud-check-{}-{}",
        std::process::id(),
        crate::common::random_hex(4)
    ));
    let tls_res = (|| -> Result<(), String> {
        let ident = TlsIdentity::load_or_create(&tmp)?;
        if !ident.cert_path.is_file() || !ident.key_path.is_file() || ident.cert_der.is_empty() {
            return Err("TLS sertifika/anahtar dosyaları oluşturulamadı".into());
        }
        if ident.fingerprint.len() != 64
            || !ident
                .fingerprint
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
        {
            return Err("TLS SHA-256 parmak izi 64 büyük harfli hex değil".into());
        }
        let _ = ident.build_server_config()?;
        let _ = build_pinned_client_config(&ident.fingerprint)?;

        let uri = build_pairing_uri("10.0.0.2", 8765, 8766, "123456", &ident.fingerprint);
        let expected_prefix = "borukopru://10.0.0.2:8765?pin=123456&udp=8766&fp=";
        if !uri.starts_with(expected_prefix) || uri.len() != expected_prefix.len() + 64 {
            return Err(format!("Eşleştirme URI biçimi hatalı: {uri}"));
        }

        let cfg_p = tmp.join("kopru-config.json");
        if !is_auto_clipboard_enabled(Some(&cfg_p)) {
            return Err("Varsayılan auto_clipboard true olmalı".into());
        }
        set_auto_clipboard_enabled(false, Some(&cfg_p));
        if is_auto_clipboard_enabled(Some(&cfg_p)) {
            return Err("auto_clipboard=false kaydedilemedi".into());
        }

        let arch_p = tmp.join("archive.json");
        let rec = append_archive_record(
            "foto.jpg",
            "file",
            1024,
            "/tmp/foto.jpg",
            "phone->pc",
            Some(&arch_p),
        );
        if rec.name != "foto.jpg" || load_archive(Some(&arch_p)).len() != 1 {
            return Err("Arşiv kaydı doğrulanamadı".into());
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&tmp);
    tls_res?;

    println!("[boru-koprud] self-check OK (Rust + TLS ECDSA P-256 + SHA-256 pinning)");
    Ok(())
}

pub fn print_help() {
    println!(
        "boru-koprud — BörüKöprü v2.0 Arka Plan PC Motoru (Rust + TLS HTTPS/WSS + UDP + uinput)\n\
         \n\
         Kullanım:\n\
           boru-koprud [--port <port>] [--udp-port <port>]  TLS HTTPS/WSS + UDP sunucusunu başlatır\n\
           boru-koprud --check                              TLS, SHA-256 pano ve protokol duman testi\n\
           boru-koprud --help                               Bu yardım metnini gösterir"
    );
}

pub fn run(args: &[String]) -> ExitCode {
    let mut http_port = DEFAULT_HTTP_PORT;
    let mut udp_port = DEFAULT_UDP_PORT;
    let mut check = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--check" => {
                check = true;
            }
            "--port" => {
                let Some(val) = args.get(i + 1).and_then(|s| s.parse::<u16>().ok()) else {
                    eprintln!("[boru-koprud] Geçersiz --port değeri");
                    return ExitCode::FAILURE;
                };
                http_port = val;
                i += 1;
            }
            "--udp-port" => {
                let Some(val) = args.get(i + 1).and_then(|s| s.parse::<u16>().ok()) else {
                    eprintln!("[boru-koprud] Geçersiz --udp-port değeri");
                    return ExitCode::FAILURE;
                };
                udp_port = val;
                i += 1;
            }
            other => {
                eprintln!("[boru-koprud] Bilinmeyen argüman: {other}");
                print_help();
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    if check {
        return match run_self_check() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("[boru-koprud] self-check HATA: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("[boru-koprud] Tokio runtime başlatılamadı: {e}");
            return ExitCode::FAILURE;
        }
    };

    match rt.block_on(serve_daemon(http_port, udp_port)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[boru-koprud] Hata: {e}");
            ExitCode::FAILURE
        }
    }
}
