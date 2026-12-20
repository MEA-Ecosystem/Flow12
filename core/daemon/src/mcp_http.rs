//! Server MCP lewat HTTP untuk AI berbasis web (mis. konektor kustom Claude).
//!
//! Hanya mendengarkan 127.0.0.1. Agar bisa dijangkau dari internet, user
//! memasang tunnel (Cloudflare Tunnel, Tailscale Funnel, dll.) yang meneruskan
//! HTTPS publik ke port ini; Flow12 tidak membundel atau menjalankan tunnel apa pun.
//!
//! Sengaja kecil dan kaku, karena menghadap internet: satu permintaan per
//! koneksi (`Connection: close`), batas ukuran header dan isi, batas koneksi
//! bersamaan, batas waktu baca, tanpa chunked, keep-alive, atau SSE. Balasannya
//! JSON biasa (Streamable HTTP mengizinkan itu), jadi jalan juga di tunnel yang
//! tidak mendukung SSE.
//!
//! Urutan pemeriksaan tiap permintaan: path, server dinyalakan, header `Host`,
//! header `Origin`, token `Bearer` (dibandingkan constant-time), method, isi.
//! Apa yang boleh dilakukan AI ditentukan `mcp::handle_as(.., Access::Remote)`
//! dan daftar izin di `remote.rs`; token di sini hanya pintu masuknya.

use crate::mcp::{handle_as, Access};
use crate::remote::{self, RemoteAccess};
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 256 * 1024;
const MAX_CONNECTIONS: usize = 8;
const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const REQUEST_DEADLINE: Duration = Duration::from_secs(15);
const ACCEPT_POLL: Duration = Duration::from_millis(50);

/// Server yang sedang mendengarkan; berhenti dan melepas port saat di-drop.
pub struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Port 0 memilih port bebas (dipakai tes).
    pub fn start(root: &Path, port: u16) -> io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new().name("mcp-http".into()).spawn({
            let (root, stop) = (root.to_path_buf(), stop.clone());
            move || accept_loop(&listener, &root, &stop)
        })?;
        Ok(Server {
            addr,
            stop,
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Menyamakan server dengan `remote-access.json`; dipanggil berkala oleh daemon.
pub struct Supervisor {
    root: PathBuf,
    server: Option<Server>,
    last_failure: Option<String>,
}

impl Supervisor {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            server: None,
            last_failure: None,
        }
    }

    pub fn addr(&self) -> Option<SocketAddr> {
        self.server.as_ref().map(Server::addr)
    }

    pub fn tick(&mut self) {
        let config = match remote::load(&self.root) {
            Ok(config) => config,
            Err(e) => {
                self.report_failure(&format!("pengaturan tidak terbaca: {e}"));
                self.server = None;
                return;
            }
        };
        // Tanpa token server tidak dinyalakan: tidak ada pintu yang tidak berkunci.
        if !(config.enabled() && config.token().is_some()) {
            if self.server.take().is_some() {
                tracing::info!("server MCP jarak jauh dimatikan");
            }
            self.last_failure = None;
            return;
        }
        if let Some(server) = &self.server {
            if config.port() == 0 || server.addr().port() == config.port() {
                return;
            }
            tracing::info!("port MCP jarak jauh berubah, server dimulai ulang");
            self.server = None;
        }
        match Server::start(&self.root, config.port()) {
            Ok(server) => {
                tracing::info!("server MCP jarak jauh aktif di {}", server.addr());
                self.server = Some(server);
                self.last_failure = None;
            }
            Err(e) => self.report_failure(&format!(
                "tidak bisa menyalakan server MCP jarak jauh di port {}: {e}",
                config.port()
            )),
        }
    }

    /// Dicatat sekali per jenis kegagalan supaya log tidak banjir tiap 2 detik.
    fn report_failure(&mut self, message: &str) {
        if self.last_failure.as_deref() != Some(message) {
            tracing::warn!("{message}");
        }
        self.last_failure = Some(message.to_string());
    }
}

/// Melepas jatah koneksi saat selesai, termasuk kalau thread-nya panik.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn accept_loop(listener: &TcpListener, root: &Path, stop: &AtomicBool) {
    let port = listener.local_addr().map_or(0, |a| a.port());
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                if active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    active.fetch_sub(1, Ordering::SeqCst);
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                    write_response(&mut stream, &Resp::error(503, "server sibuk"));
                    continue;
                }
                let slot = Slot(active.clone());
                let root = root.to_path_buf();
                let spawned = thread::Builder::new()
                    .name("mcp-http-conn".into())
                    .spawn(move || {
                        let _slot = slot;
                        serve_connection(&root, stream, port);
                    });
                if let Err(e) = spawned {
                    tracing::warn!("gagal membuat thread koneksi MCP: {e}");
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
            Err(e) => {
                tracing::warn!("accept MCP jarak jauh gagal: {e}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

fn serve_connection(root: &Path, mut stream: TcpStream, local_port: u16) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let response = match read_request(&mut stream) {
        Ok(request) => route(root, &request, local_port),
        Err(Some(response)) => response,
        Err(None) => return,
    };
    write_response(&mut stream, &response);

    // Tutup dengan sopan: sisa kiriman klien dibuang dulu, supaya balasan
    // (mis. 401) tidak hilang karena koneksi di-reset saat masih ada data masuk.
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let (mut sink, mut drained) = ([0u8; 4096], 0);
    while drained < 64 * 1024 {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

struct Req {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Req {
    fn header_values(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

#[derive(Debug)]
struct Resp {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn json(status: u16, value: &Value) -> Resp {
        Resp {
            status,
            headers: vec![("Content-Type", "application/json".into())],
            body: value.to_string().into_bytes(),
        }
    }

    fn error(status: u16, message: &str) -> Resp {
        Resp::json(status, &json!({ "error": message }))
    }

    fn empty(status: u16) -> Resp {
        Resp {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn with_header(mut self, name: &'static str, value: &str) -> Resp {
        self.headers.push((name, value.to_string()));
        self
    }
}

fn rpc_error(code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": code, "message": message } })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Payload Too Large",
        417 => "Expectation Failed",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

fn write_response(stream: &mut TcpStream, response: &Resp) {
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, reason(response.status));
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        response.body.len()
    ));
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&response.body))
        .and_then(|()| stream.flush());
}

struct Head {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    len: usize,
}

/// `Ok(None)`: belum lengkap, baca lagi.
fn parse_head(buf: &[u8]) -> Result<Option<Head>, Resp> {
    let mut slots = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut slots);
    match parsed.parse(buf) {
        Ok(httparse::Status::Complete(len)) => Ok(Some(Head {
            method: parsed.method.unwrap_or("").to_string(),
            path: parsed.path.unwrap_or("").to_string(),
            headers: parsed
                .headers
                .iter()
                .map(|h| (h.name.to_string(), String::from_utf8_lossy(h.value).trim().to_string()))
                .collect(),
            len,
        })),
        Ok(httparse::Status::Partial) => Ok(None),
        Err(httparse::Error::TooManyHeaders) => Err(Resp::error(431, "terlalu banyak header")),
        Err(_) => Err(Resp::error(400, "permintaan tidak valid")),
    }
}

/// Menambah `buf` dengan satu bacaan. `Err(None)` berarti tutup tanpa membalas.
fn read_more(stream: &mut TcpStream, buf: &mut Vec<u8>, deadline: Instant) -> Result<(), Option<Resp>> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(Some(Resp::error(408, "waktu habis")));
    }
    let _ = stream.set_read_timeout(Some(remaining.min(READ_TIMEOUT)));
    let mut chunk = [0u8; 4096];
    match stream.read(&mut chunk) {
        Ok(0) => Err(None),
        Ok(n) => {
            buf.extend_from_slice(&chunk[..n]);
            Ok(())
        }
        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
            Err(Some(Resp::error(408, "waktu habis")))
        }
        Err(_) => Err(None),
    }
}

fn read_request(stream: &mut TcpStream) -> Result<Req, Option<Resp>> {
    let deadline = Instant::now() + REQUEST_DEADLINE;
    let mut buf = Vec::with_capacity(2048);
    let head = loop {
        if let Some(head) = parse_head(&buf).map_err(Some)? {
            break head;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(Some(Resp::error(431, "header terlalu besar")));
        }
        read_more(stream, &mut buf, deadline)?;
    };
    if head.len > MAX_HEADER_BYTES {
        return Err(Some(Resp::error(431, "header terlalu besar")));
    }

    let has = |name: &str| head.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
    if has("transfer-encoding") {
        return Err(Some(Resp::error(501, "Transfer-Encoding tidak didukung")));
    }
    if has("expect") {
        return Err(Some(Resp::error(417, "Expect tidak didukung")));
    }
    let mut lengths = Vec::new();
    for (name, value) in &head.headers {
        if name.eq_ignore_ascii_case("content-length") {
            match value.parse::<usize>() {
                Ok(n) => lengths.push(n),
                Err(_) => return Err(Some(Resp::error(400, "Content-Length tidak valid"))),
            }
        }
    }
    lengths.dedup();
    if lengths.len() > 1 {
        return Err(Some(Resp::error(400, "Content-Length ganda")));
    }
    let length = match lengths.first() {
        Some(&n) => n,
        None if head.method == "POST" => return Err(Some(Resp::error(411, "Content-Length wajib"))),
        None => 0,
    };
    if length > MAX_BODY_BYTES {
        return Err(Some(Resp::error(413, "isi terlalu besar")));
    }

    let mut body = buf[head.len..].to_vec();
    while body.len() < length {
        read_more(stream, &mut body, deadline)?;
    }
    body.truncate(length);
    let (path, query) = match head.path.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (head.path.clone(), String::new()),
    };
    Ok(Req {
        method: head.method,
        path,
        query,
        headers: head.headers,
        body,
    })
}

/// Perbandingan waktu-tetap; panjang yang berbeda langsung salah (panjang token tidak rahasia).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Tepat satu header `Authorization: Bearer <token>`.
fn authorized(req: &Req, token: &str) -> bool {
    let values = req.header_values("authorization");
    let [value] = values.as_slice() else {
        return false;
    };
    match (value.get(..7), value.get(7..)) {
        (Some(scheme), Some(given)) if scheme.eq_ignore_ascii_case("bearer ") => {
            ct_eq(given.trim().as_bytes(), token.as_bytes())
        }
        _ => false,
    }
}

fn host_allowed(req: &Req, config: &RemoteAccess, local_port: u16) -> bool {
    let hosts = req.header_values("host");
    let [host] = hosts.as_slice() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == format!("127.0.0.1:{local_port}")
        || host == format!("localhost:{local_port}")
        || config.public_host().is_some_and(|public| host == public)
}

/// Klien yang sah (server AI) tidak mengirim `Origin`; browser selalu mengirimnya.
fn origin_allowed(req: &Req, config: &RemoteAccess) -> bool {
    match req.header_values("origin").as_slice() {
        [] => true,
        [origin] => config
            .public_host()
            .is_some_and(|public| origin.eq_ignore_ascii_case(&format!("https://{public}"))),
        _ => false,
    }
}

/// Webhook: `POST /hook/<path>?key=<kunci>` (atau header `X-Flow12-Key`).
/// Kunci diperiksa di `webhook::accept`; jalur tak dikenal dan kunci salah
/// dijawab sama (401).
fn route_hook(root: &Path, req: &Req, name: &str, local_port: u16) -> Resp {
    let config = match remote::load(root) {
        Ok(config) => config,
        Err(_) => return Resp::error(503, "pengaturan tidak terbaca"),
    };
    if !config.enabled() {
        return Resp::error(503, "akses jarak jauh sedang nonaktif");
    }
    if !host_allowed(req, &config, local_port) {
        return Resp::error(403, "host tidak diizinkan");
    }
    if req.method != "POST" {
        return Resp::error(405, "gunakan POST").with_header("Allow", "POST");
    }
    let from_query = req
        .query
        .split('&')
        .find_map(|pair| pair.strip_prefix("key="))
        .unwrap_or("");
    let from_header = req.header_values("x-flow12-key");
    let key = match from_header.as_slice() {
        [one] => one.trim(),
        _ => from_query,
    };
    match crate::webhook::accept(root, name, key, &req.body) {
        202 => Resp::json(202, &json!({"ok": true})),
        429 => Resp::error(429, "antrean penuh, coba lagi nanti"),
        _ => Resp::error(401, "tidak diizinkan").with_header("WWW-Authenticate", "Key"),
    }
}

fn route(root: &Path, req: &Req, local_port: u16) -> Resp {
    if let Some(name) = req.path.strip_prefix("/hook/") {
        return route_hook(root, req, name, local_port);
    }
    if req.path != "/mcp" {
        return Resp::error(404, "tidak ditemukan");
    }
    let config = match remote::load(root) {
        Ok(config) => config,
        Err(e) => {
            tracing::warn!("pengaturan MCP jarak jauh tidak terbaca: {e}");
            return Resp::error(503, "pengaturan tidak terbaca");
        }
    };
    let Some(token) = config.token().filter(|_| config.enabled()) else {
        return Resp::error(503, "akses jarak jauh sedang nonaktif");
    };
    if !host_allowed(req, &config, local_port) {
        return Resp::error(403, "host tidak diizinkan");
    }
    if !origin_allowed(req, &config) {
        return Resp::error(403, "origin tidak diizinkan");
    }
    if !authorized(req, token) {
        return Resp::error(401, "token tidak valid").with_header("WWW-Authenticate", "Bearer");
    }
    if req.method != "POST" {
        return Resp::error(405, "gunakan POST").with_header("Allow", "POST");
    }

    let Ok(message) = serde_json::from_slice::<Value>(&req.body) else {
        return Resp::json(400, &rpc_error(-32700, "pesan bukan JSON"));
    };
    if message.is_array() {
        return Resp::json(400, &rpc_error(-32600, "batch tidak didukung"));
    }
    let method = message["method"].as_str().unwrap_or("?");
    let tool = message["params"]["name"].as_str().unwrap_or("");
    tracing::info!(
        "mcp jarak jauh: {} {}",
        method.chars().take(64).collect::<String>(),
        tool.chars().take(64).collect::<String>()
    );
    match handle_as(root, &message.to_string(), Access::Remote) {
        None => Resp::empty(202),
        Some(reply) => Resp::json(200, &reply),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perbandingan_waktu_tetap_benar() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"abcd"));
        assert!(ct_eq(b"", b""));
    }

    #[test]
    fn kepala_permintaan_dibaca_bertahap() {
        assert!(parse_head(b"POST /mcp HTT").unwrap().is_none());
        let raw = b"POST /mcp?x=1 HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\n{}";
        let head = parse_head(raw).unwrap().unwrap();
        assert_eq!((head.method.as_str(), head.path.as_str()), ("POST", "/mcp?x=1"));
        assert_eq!(&raw[head.len..], b"{}");
        assert!(parse_head(b"\x00\x01 bukan http\r\n\r\n").is_err());
    }

    fn req_with(headers: &[(&str, &str)]) -> Req {
        Req {
            query: String::new(),
            method: "POST".into(),
            path: "/mcp".into(),
            headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
            body: Vec::new(),
        }
    }

    #[test]
    fn hanya_bearer_tunggal_yang_benar_diterima() {
        let ok = |headers: &[(&str, &str)]| authorized(&req_with(headers), "f12_rahasia");
        assert!(ok(&[("Authorization", "Bearer f12_rahasia")]));
        assert!(ok(&[("authorization", "bearer f12_rahasia")]));
        assert!(!ok(&[]));
        assert!(!ok(&[("Authorization", "f12_rahasia")]));
        assert!(!ok(&[("Authorization", "Basic f12_rahasia")]));
        assert!(!ok(&[("Authorization", "Bearer salah")]));
        assert!(!ok(&[("Authorization", "Bearer f12_rahasia"), ("Authorization", "Bearer f12_rahasia")]));
        assert!(!ok(&[("Authorization", "Bearer")]));
    }
}
