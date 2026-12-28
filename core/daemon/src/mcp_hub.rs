//! Perantara ke server MCP lain: stdio (mis. Blender) atau URL HTTPS (mis. Supabase).
//!
//! Daftar server ada di `<data_dir>/mcp-servers.json`. Tiap server mati secara
//! bawaan untuk AI (lokal maupun jarak jauh) sampai user mengizinkannya.
//! Perintahnya dijalankan lewat shell login user, jadi PATH-nya sama dengan terminal.

use crate::mcp::Access;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const FILE: &str = "mcp-servers.json";
const SEPARATOR: &str = "__";
const START_WAIT: Duration = Duration::from_secs(30);
const CALL_WAIT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Server {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Diisi untuk server lewat HTTP; `command` diabaikan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub remote: bool,
    /// Tool yang dimatikan user; tidak ditawarkan dan tidak bisa dipanggil AI.
    #[serde(default)]
    pub disabled: BTreeSet<String>,
}

impl Server {
    fn allows(&self, access: Access) -> bool {
        match access {
            Access::Local => self.local,
            Access::Remote => self.remote,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Servers {
    #[serde(default)]
    pub servers: BTreeMap<String, Server>,
}

/// File tidak ada = kosong. File rusak = galat, supaya tidak tertimpa diam-diam.
pub fn load(root: &Path) -> Result<Servers, String> {
    match std::fs::read_to_string(root.join(FILE)) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{FILE} tidak valid: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Servers::default()),
        Err(e) => Err(format!("gagal membaca {FILE}: {e}")),
    }
}

pub fn save(root: &Path, servers: &Servers) -> Result<(), String> {
    let text = serde_json::to_string_pretty(servers).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(root.join(FILE)).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string())
}

pub fn valid_name(name: &str) -> bool {
    (1..=20).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

enum Link {
    Stdio { child: Child, input: ChildStdin, output: Receiver<Value> },
    Http(Http),
}

struct Http {
    url: String,
    headers: BTreeMap<String, String>,
    /// (data_dir, nama server) untuk mengambil token OAuth.
    owner: (PathBuf, String),
    session: Option<String>,
}

impl Http {
    /// Mengirim satu pesan; `id` = None untuk notifikasi (balasan diabaikan).
    fn send(&mut self, message: &Value, id: Option<u64>, wait: Duration) -> Result<Value, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(wait)).http_status_as_error(false).max_redirects(0).build().into();
        let mut request = agent
            .post(&self.url)
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18");
        for (key, value) in &self.headers {
            request = request.header(key, value);
        }
        if !self.headers.keys().any(|k| k.eq_ignore_ascii_case("authorization")) {
            if let Some(token) = crate::mcp_oauth::access_token(&self.owner.0, &self.owner.1, &self.url)? {
                request = request.header("Authorization", format!("Bearer {token}"));
            }
        }
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session);
        }
        let mut response = request.header("Content-Type", "application/json").send(message.to_string()).map_err(|e| format!("tidak bisa menghubungi server: {e}"))?;
        let status = response.status().as_u16();
        if status == 401 {
            return Err("server minta login: tekan Masuk di Pengaturan → Server MCP".into());
        }
        if !(200..300).contains(&status) {
            return Err(format!("server membalas HTTP {status}"));
        }
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        if let Some(session) = header("mcp-session-id") {
            self.session = Some(session);
        }
        let stream = header("content-type").is_some_and(|t| t.starts_with("text/event-stream"));
        let Some(id) = id else { return Ok(Value::Null) };
        if stream {
            // Satu pesan JSON per baris `data:`; berhenti di balasan yang ditunggu.
            for line in BufReader::new(response.body_mut().as_reader()).lines() {
                let line = line.map_err(|e| format!("aliran terputus: {e}"))?;
                if let Some(value) = line.strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d.trim()).ok()) {
                    if value["id"].as_u64() == Some(id) && value.get("method").is_none() {
                        return Ok(value);
                    }
                }
            }
            return Err("server tidak membalas".into());
        }
        serde_json::from_reader(response.body_mut().as_reader()).map_err(|e| format!("balasan bukan JSON: {e}"))
    }
}

fn result_of(mut reply: Value) -> Result<Value, String> {
    if let Some(error) = reply.get("error") {
        return Err(error["message"].as_str().unwrap_or("galat dari server").to_string());
    }
    Ok(reply["result"].take())
}

struct Client {
    link: Link,
    next_id: u64,
    config: Server,
    tools: Vec<Value>,
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Link::Stdio { child, .. } = &mut self.link {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Argumen tidak diurai shell, jadi `~/` di depan diluaskan di sini.
fn expand(text: &str) -> String {
    match (text.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => text.to_string(),
    }
}

/// Izin dan saklar tool tidak perlu menjalankan ulang server.
fn same_process(a: &Server, b: &Server) -> bool {
    (&a.command, &a.args, &a.env, &a.url, &a.headers) == (&b.command, &b.args, &b.env, &b.url, &b.headers)
}

fn command(config: &Server) -> Command {
    #[cfg(unix)]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let mut command = Command::new(shell);
        // Argumen diteruskan sebagai parameter posisi, tidak diurai ulang oleh shell.
        command.args(["-l", "-c", r#"exec "$0" "$@""#]).arg(expand(&config.command)).args(config.args.iter().map(|a| expand(a)));
        command
    }
    #[cfg(not(unix))]
    {
        let mut command = Command::new(expand(&config.command));
        command.args(config.args.iter().map(|a| expand(a)));
        command
    }
}

impl Client {
    fn alive(&mut self) -> bool {
        match &mut self.link {
            Link::Stdio { child, .. } => matches!(child.try_wait(), Ok(None)),
            Link::Http(_) => true,
        }
    }

    fn spawn(config: &Server) -> Result<Link, String> {
        let mut child = command(config)
            .envs(&config.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("gagal menjalankan server: {e}"))?;
        let input = child.stdin.take().ok_or("stdin tidak tersedia")?;
        let stdout = child.stdout.take().ok_or("stdout tidak tersedia")?;
        let (send, output) = channel();
        std::thread::spawn(move || {
            // Baris bukan JSON (mis. sapaan shell) dilewati.
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line) {
                    if send.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Link::Stdio { child, input, output })
    }

    fn start(root: &Path, name: &str, config: &Server) -> Result<Self, String> {
        let link = match &config.url {
            Some(url) if crate::mcp_oauth::safe_url(url) => Link::Http(Http { url: url.clone(), headers: config.headers.clone(), owner: (root.to_path_buf(), name.to_string()), session: None }),
            Some(_) => return Err("URL harus https:// (http hanya untuk localhost)".into()),
            None => Self::spawn(config)?,
        };
        let mut client = Self { link, next_id: 0, config: config.clone(), tools: Vec::new() };
        client.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "flow12", "version": env!("CARGO_PKG_VERSION") } }),
            START_WAIT,
        )?;
        client.write(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        let mut cursor = Value::Null;
        for _ in 0..20 {
            let params = if cursor.is_null() { json!({}) } else { json!({ "cursor": cursor }) };
            let mut page = client.request("tools/list", params, START_WAIT)?;
            if let Some(list) = page["tools"].as_array_mut() {
                client.tools.append(list);
            }
            cursor = page["nextCursor"].take();
            if cursor.is_null() {
                break;
            }
        }
        Ok(client)
    }

    fn write(&mut self, message: &Value) -> Result<(), String> {
        match &mut self.link {
            Link::Stdio { input, .. } => writeln!(input, "{message}").and_then(|()| input.flush()).map_err(|e| format!("server terputus: {e}")),
            Link::Http(http) => http.send(message, None, START_WAIT).map(drop),
        }
    }

    fn request(&mut self, method: &str, params: Value, wait: Duration) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Link::Http(http) = &mut self.link {
            return result_of(http.send(&message, Some(id), wait)?);
        }
        self.write(&message)?;
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Link::Stdio { output, .. } = &self.link else { return Err("sambungan tidak valid".into()) };
            let reply = output.recv_timeout(left).map_err(|_| format!("server tidak membalas {method}"))?;
            if reply.get("method").is_some() {
                // Permintaan dari server ditolak supaya ia tidak menunggu; notifikasi diabaikan.
                if let Some(other) = reply.get("id") {
                    self.write(&json!({ "jsonrpc": "2.0", "id": other, "error": { "code": -32601, "message": "tidak didukung" } }))?;
                }
                continue;
            }
            if reply["id"].as_u64() == Some(id) {
                return result_of(reply);
            }
        }
    }
}

type Slot = Arc<Mutex<Option<Client>>>;
static CLIENTS: Mutex<BTreeMap<(PathBuf, String), Slot>> = Mutex::new(BTreeMap::new());

/// Memakai sambungan yang ada; dijalankan ulang kalau pengaturannya berubah atau prosesnya mati.
fn with_client<T>(root: &Path, name: &str, config: &Server, work: impl FnOnce(&mut Client) -> Result<T, String>) -> Result<T, String> {
    let slot = CLIENTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry((root.to_path_buf(), name.to_string()))
        .or_default()
        .clone();
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    let stale = slot.as_mut().is_none_or(|c| !same_process(&c.config, config) || !c.alive());
    if stale {
        *slot = None;
        *slot = Some(Client::start(root, name, config)?);
    }
    let client = slot.as_mut().ok_or("server tidak tersedia")?;
    let result = work(client);
    if result.is_err() {
        // Sambungan yang bermasalah dibuang; panggilan berikutnya memulai dari awal.
        *slot = None;
    }
    result
}

/// Menambah server dari konfigurasi `{"mcpServers": {...}}`. Semuanya mati untuk AI.
pub fn import(root: &Path, text: &str) -> Result<Vec<String>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("JSON tidak valid: {e}"))?;
    let list = value["mcpServers"].as_object().filter(|l| !l.is_empty()).ok_or("tidak ada isi \"mcpServers\"")?;
    let mut all = load(root)?;
    let mut added = Vec::new();
    for (name, item) in list {
        if !valid_name(name) {
            return Err(format!("nama '{name}': huruf kecil, angka, atau '-', maksimal 20"));
        }
        if all.servers.contains_key(name) {
            return Err(format!("server '{name}' sudah ada; hapus dulu"));
        }
        let mut server: Server = serde_json::from_value(item.clone()).map_err(|e| format!("server '{name}': {e}"))?;
        (server.local, server.remote) = (false, false);
        match &server.url {
            Some(url) if !crate::mcp_oauth::safe_url(url) => return Err(format!("server '{name}': URL harus https://")),
            None if server.command.is_empty() => return Err(format!("server '{name}': isi \"command\" atau \"url\"")),
            _ => {}
        }
        all.servers.insert(name.clone(), server);
        added.push(name.clone());
    }
    save(root, &all)?;
    Ok(added)
}

/// Menghentikan proses server yang sedang berjalan di proses ini.
pub fn close(root: &Path, name: &str) {
    CLIENTS.lock().unwrap_or_else(PoisonError::into_inner).remove(&(root.to_path_buf(), name.to_string()));
}

/// Daftar tool asli satu server.
pub fn list(root: &Path, name: &str) -> Result<Vec<Value>, String> {
    let servers = load(root)?;
    let config = servers.servers.get(name).ok_or_else(|| format!("server '{name}' tidak ada"))?;
    with_client(root, name, config, |c| Ok(c.tools.clone()))
}

/// Balasan `tools/call` apa adanya.
pub fn invoke(root: &Path, name: &str, tool: &str, arguments: &Value) -> Result<Value, String> {
    let servers = load(root)?;
    let config = servers.servers.get(name).ok_or_else(|| format!("server '{name}' tidak ada"))?;
    with_client(root, name, config, |c| c.request("tools/call", json!({ "name": tool, "arguments": arguments }), CALL_WAIT))
}

/// Tool semua server yang diizinkan, diberi awalan `server__`. Server yang gagal dilewati.
pub fn tool_defs(root: &Path, access: Access) -> Vec<Value> {
    let servers = load(root).unwrap_or_else(|e| {
        tracing::warn!("{e}");
        Servers::default()
    });
    let mut all = Vec::new();
    for (name, config) in servers.servers.iter().filter(|(n, s)| valid_name(n) && s.allows(access)) {
        match with_client(root, name, config, |c| Ok(c.tools.clone())) {
            Ok(tools) => all.extend(tools.into_iter().filter_map(|mut tool| {
                let full = format!("{name}{SEPARATOR}{}", tool["name"].as_str()?);
                if full.len() > 64 || config.disabled.contains(tool["name"].as_str()?) {
                    return None;
                }
                tool["name"] = json!(full);
                // Petunjuk dari server luar tidak dipercaya: semua dianggap bisa mengubah sesuatu.
                tool["annotations"] = json!({ "readOnlyHint": false, "destructiveHint": true });
                Some(tool)
            })),
            Err(e) => tracing::warn!("server MCP {name}: {e}"),
        }
    }
    all
}

pub fn is_hub_tool(name: &str) -> bool {
    name.contains(SEPARATOR)
}

/// Panggilan dari AI: izin diperiksa lagi di sini, bukan hanya saat mendaftar.
pub fn call(root: &Path, access: Access, full: &str, arguments: &Value) -> Result<(Vec<Value>, bool), String> {
    let (name, tool) = full.split_once(SEPARATOR).ok_or("nama tool tidak valid")?;
    if !load(root)?.servers.get(name).is_some_and(|s| s.allows(access) && !s.disabled.contains(tool)) {
        return Err(format!("server '{name}' tidak diizinkan untuk AI ini. Minta user mengizinkannya di Flow12."));
    }
    let arguments = if arguments.is_null() { json!({}) } else { arguments.clone() };
    let mut result = invoke(root, name, tool, &arguments)?;
    let is_error = result["isError"].as_bool().unwrap_or(false);
    let content = result["content"].as_array_mut().map(std::mem::take).unwrap_or_default();
    Ok((content, is_error))
}
