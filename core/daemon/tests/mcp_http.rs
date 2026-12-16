//! Server MCP lewat HTTP: diuji lewat socket TCP sungguhan ke 127.0.0.1.

use flow12d::mcp_http::{Server, Supervisor};
use flow12d::model::Workflow;
use flow12d::remote::{self, RemoteAccess};
use flow12d::storage::WorkflowStore;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

struct Env {
    tmp: tempfile::TempDir,
    server: Server,
    port: u16,
    token: String,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let mut access = RemoteAccess::default();
    access.set_enabled(true);
    let token = access.ensure_token().to_string();
    remote::save(tmp.path(), &access).unwrap();
    let server = Server::start(tmp.path(), 0).unwrap();
    let port = server.addr().port();
    Env { tmp, server, port, token }
}

struct Reply {
    status: u16,
    head: String,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("bukan JSON: {:?}", self.body))
    }
    fn has_header(&self, line: &str) -> bool {
        self.head.to_lowercase().contains(&line.to_lowercase())
    }
}

fn send(port: u16, raw: &[u8]) -> Reply {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(raw).unwrap();
    let mut out = Vec::new();
    let _ = stream.read_to_end(&mut out);
    let text = String::from_utf8_lossy(&out).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    Reply { status, head: head.to_string(), body: body.to_string() }
}

/// POST /mcp dengan token dan Host yang benar kecuali diubah lewat parameter.
fn post(e: &Env, token: Option<&str>, extra: &[(&str, &str)], body: &str) -> Reply {
    post_to(e, "/mcp", token, &format!("127.0.0.1:{}", e.port), extra, body)
}

fn post_to(e: &Env, path: &str, token: Option<&str>, host: &str, extra: &[(&str, &str)], body: &str) -> Reply {
    let mut raw = format!("POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n", body.len());
    if let Some(token) = token {
        raw.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    for (name, value) in extra {
        raw.push_str(&format!("{name}: {value}\r\n"));
    }
    raw.push_str("\r\n");
    raw.push_str(body);
    send(e.port, raw.as_bytes())
}

fn rpc(method: &str, params: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
}

fn tool(name: &str, arguments: Value) -> String {
    rpc("tools/call", json!({ "name": name, "arguments": arguments }))
}

fn simpan(root: &Path) -> Workflow {
    let mut wf = Workflow::new_empty("Tes HTTP");
    wf.enabled = true;
    WorkflowStore::new(root).save(&mut wf).unwrap();
    wf
}

fn ubah(root: &Path, change: impl FnOnce(&mut RemoteAccess)) {
    let mut access = remote::load(root).unwrap();
    change(&mut access);
    remote::save(root, &access).unwrap();
}

fn tool_text(reply: &Reply) -> String {
    reply.json()["result"]["content"][0]["text"].as_str().unwrap().to_string()
}

#[test]
fn tanpa_token_ditolak() {
    let e = env();
    let reply = post(&e, None, &[], &rpc("ping", json!({})));
    assert_eq!(reply.status, 401);
    assert!(reply.has_header("www-authenticate: bearer"));
}

#[test]
fn token_salah_ditolak_termasuk_yang_hampir_benar() {
    let e = env();
    assert_eq!(post(&e, Some("f12_salah"), &[], &rpc("ping", json!({}))).status, 401);
    let mut hampir = e.token.clone();
    hampir.pop();
    hampir.push(if e.token.ends_with('0') { '1' } else { '0' });
    let reply = post(&e, Some(&hampir), &[], &rpc("ping", json!({})));
    assert_eq!(reply.status, 401);
    assert!(!reply.body.contains(&e.token));
}

#[test]
fn initialize_dengan_token_benar() {
    let e = env();
    let reply = post(&e, Some(&e.token), &[], &rpc("initialize", json!({})));
    assert_eq!(reply.status, 200);
    assert!(reply.has_header("content-type: application/json"));
    assert_eq!(reply.json()["result"]["serverInfo"]["name"], "flow12");
}

#[test]
fn hanya_workflow_yang_diizinkan_terlihat_dan_bisa_dijalankan() {
    let e = env();
    let boleh = simpan(e.tmp.path());
    let rahasia = simpan(e.tmp.path());
    ubah(e.tmp.path(), |a| {
        a.allow(boleh.id);
    });

    let list = post(&e, Some(&e.token), &[], &tool("list_workflows", json!({})));
    let text = tool_text(&list);
    assert!(text.contains(&boleh.id.to_string()));
    assert!(!text.contains(&rahasia.id.to_string()));

    let ditolak = post(&e, Some(&e.token), &[], &tool("run_workflow", json!({ "id": rahasia.id })));
    assert_eq!(ditolak.json()["result"]["isError"], true);

    let jalan = post(&e, Some(&e.token), &[], &tool("run_workflow", json!({ "id": boleh.id })));
    assert_eq!(jalan.json()["result"]["isError"], false);
}

#[test]
fn host_asing_ditolak_walau_token_benar() {
    let e = env();
    let reply = post_to(&e, "/mcp", Some(&e.token), "evil.example", &[], &rpc("ping", json!({})));
    assert_eq!(reply.status, 403);
}

#[test]
fn host_publik_yang_diatur_diterima_dan_yang_lain_tidak() {
    let e = env();
    ubah(e.tmp.path(), |a| a.set_public_host(Some("https://Demo.Example.com/mcp")).unwrap());
    let ok = post_to(&e, "/mcp", Some(&e.token), "demo.example.com", &[], &rpc("ping", json!({})));
    assert_eq!(ok.status, 200);
    let salah = post_to(&e, "/mcp", Some(&e.token), "lain.example.com", &[], &rpc("ping", json!({})));
    assert_eq!(salah.status, 403);
}

#[test]
fn origin_hanya_boleh_milik_host_publik() {
    let e = env();
    ubah(e.tmp.path(), |a| a.set_public_host(Some("demo.example.com")).unwrap());
    let body = rpc("ping", json!({}));
    let host = "demo.example.com";
    let asing = post_to(&e, "/mcp", Some(&e.token), host, &[("Origin", "https://evil.example")], &body);
    assert_eq!(asing.status, 403);
    let sendiri = post_to(&e, "/mcp", Some(&e.token), host, &[("Origin", "https://demo.example.com")], &body);
    assert_eq!(sendiri.status, 200);
}

#[test]
fn method_dan_path_lain_ditolak() {
    let e = env();
    let get = format!("GET /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n\r\n", e.port, e.token);
    let reply = send(e.port, get.as_bytes());
    assert_eq!(reply.status, 405);
    assert!(reply.has_header("allow: post"));
    let delete = get.replace("GET", "DELETE");
    assert_eq!(send(e.port, delete.as_bytes()).status, 405);
    assert_eq!(post_to(&e, "/lain", Some(&e.token), &format!("127.0.0.1:{}", e.port), &[], "{}").status, 404);
}

#[test]
fn notifikasi_dibalas_202_tanpa_isi() {
    let e = env();
    let body = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string();
    let reply = post(&e, Some(&e.token), &[], &body);
    assert_eq!(reply.status, 202);
    assert!(reply.body.is_empty());
}

#[test]
fn json_rusak_dan_batch_ditolak() {
    let e = env();
    assert_eq!(post(&e, Some(&e.token), &[], "{ rusak").status, 400);
    assert_eq!(post(&e, Some(&e.token), &[], &json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]).to_string()).status, 400);
}

#[test]
fn isi_terlalu_besar_dan_permintaan_aneh_ditolak() {
    let e = env();
    let host = format!("127.0.0.1:{}", e.port);
    let besar = format!("POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Length: 300000\r\n\r\n");
    assert_eq!(send(e.port, besar.as_bytes()).status, 413);

    let chunked = format!("POST /mcp HTTP/1.1\r\nHost: {host}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n");
    assert_eq!(send(e.port, chunked.as_bytes()).status, 501);

    let ganda = format!("POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Length: 2\r\nContent-Length: 5\r\n\r\n{{}}");
    assert_eq!(send(e.port, ganda.as_bytes()).status, 400);

    let tanpa_panjang = format!("POST /mcp HTTP/1.1\r\nHost: {host}\r\n\r\n");
    assert_eq!(send(e.port, tanpa_panjang.as_bytes()).status, 411);

    let sampah = send(e.port, b"\x00\x01\x02 bukan http\r\n\r\n");
    assert_eq!(sampah.status, 400);
}

#[test]
fn dimatikan_lewat_pengaturan_langsung_berlaku() {
    let e = env();
    ubah(e.tmp.path(), |a| a.set_enabled(false));
    assert_eq!(post(&e, Some(&e.token), &[], &rpc("ping", json!({}))).status, 503);
    ubah(e.tmp.path(), |a| a.set_enabled(true));
    assert_eq!(post(&e, Some(&e.token), &[], &rpc("ping", json!({}))).status, 200);
}

#[test]
fn token_baru_langsung_mencabut_token_lama() {
    let e = env();
    ubah(e.tmp.path(), |a| {
        a.new_token();
    });
    assert_eq!(post(&e, Some(&e.token), &[], &rpc("ping", json!({}))).status, 401);
}

#[test]
fn koneksi_menggantung_tidak_menghalangi_yang_lain() {
    let e = env();
    let mut gantung = TcpStream::connect(("127.0.0.1", e.port)).unwrap();
    gantung.write_all(b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1").unwrap();
    assert_eq!(post(&e, Some(&e.token), &[], &rpc("ping", json!({}))).status, 200);
}

#[test]
fn server_berhenti_melepas_port() {
    let e = env();
    let port = e.port;
    drop(e.server);
    assert!(TcpListener::bind(("127.0.0.1", port)).is_ok());
}

fn port_bebas() -> u16 {
    TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
}

#[test]
fn supervisor_menyalakan_mematikan_dan_memindahkan_server() {
    let tmp = tempfile::tempdir().unwrap();
    let mut supervisor = Supervisor::new(tmp.path());

    supervisor.tick();
    assert!(supervisor.addr().is_none(), "bawaannya mati");

    let (satu, dua) = (port_bebas(), port_bebas());
    ubah(tmp.path(), |a| {
        a.set_enabled(true);
        a.set_port(satu).unwrap();
    });
    supervisor.tick();
    assert!(supervisor.addr().is_none(), "tanpa token tidak dinyalakan");

    ubah(tmp.path(), |a| {
        a.ensure_token();
    });
    supervisor.tick();
    assert_eq!(supervisor.addr().unwrap().port(), satu);

    ubah(tmp.path(), |a| a.set_port(dua).unwrap());
    supervisor.tick();
    assert_eq!(supervisor.addr().unwrap().port(), dua);
    assert!(TcpListener::bind(("127.0.0.1", satu)).is_ok(), "port lama dilepas");

    ubah(tmp.path(), |a| a.set_enabled(false));
    supervisor.tick();
    assert!(supervisor.addr().is_none());
}

#[test]
fn supervisor_tidak_runtuh_kalau_port_dipakai_proses_lain() {
    let tmp = tempfile::tempdir().unwrap();
    let pemakai = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = pemakai.local_addr().unwrap().port();
    ubah(tmp.path(), |a| {
        a.set_enabled(true);
        a.set_port(port).unwrap();
        a.ensure_token();
    });
    let mut supervisor = Supervisor::new(tmp.path());
    supervisor.tick();
    supervisor.tick();
    assert!(supervisor.addr().is_none());
    drop(pemakai);
    supervisor.tick();
    assert_eq!(supervisor.addr().unwrap().port(), port, "mencoba lagi setelah port bebas");
}
