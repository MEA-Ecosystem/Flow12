//! OAuth 2.1 (kode + PKCE) untuk server MCP lewat URL: penemuan metadata,
//! pendaftaran klien dinamis, login lewat browser, dan penyegaran token.
//! Token disimpan di `<data_dir>/mcp-oauth.json` (hanya bisa dibaca user).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FILE: &str = "mcp-oauth.json";
const LOGIN_WAIT: Duration = Duration::from_secs(180);
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone)]
struct Token {
    /// URL server saat login; token tidak pernah dikirim ke URL lain.
    server: String,
    access: String,
    refresh: Option<String>,
    expires: u64,
    token_endpoint: String,
    client_id: String,
    client_secret: Option<String>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// HTTPS saja, kecuali server di komputer sendiri.
pub fn safe_url(url: &str) -> bool {
    let local = url.strip_prefix("http://").map(|rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
    url.starts_with("https://")
        || local.is_some_and(|host| !host.contains('@') && ["127.0.0.1", "localhost"].contains(&host.split(':').next().unwrap_or("")))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).build().into()
}

fn read_json(mut response: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
    let status = response.status();
    let text = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("HTTP {}: {}", status.as_u16(), text.chars().take(200).collect::<String>()));
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn get_json(url: &str) -> Result<Value, String> {
    if !safe_url(url) {
        return Err(format!("alamat tidak aman: {url}"));
    }
    read_json(agent().get(url).header("Accept", "application/json").call().map_err(|e| e.to_string())?)
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn decode(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        match b {
            b'%' => {
                let hex: String = bytes.by_ref().take(2).map(char::from).collect();
                out.extend(u8::from_str_radix(&hex, 16).ok());
            }
            b'+' => out.push(b' '),
            _ => out.push(b),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&")
}

/// Alamat `.well-known` menurut RFC 8414/9728: di akar host, path asli disambung di belakang.
fn well_known(url: &str, kind: &str) -> Vec<String> {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let start = clean.find("://").map_or(0, |i| i + 3);
    let cut = clean[start..].find('/').map_or(clean.len(), |i| start + i);
    let (origin, path) = (&clean[..cut], clean[cut..].trim_end_matches('/'));
    let mut list = vec![format!("{origin}/.well-known/{kind}{path}")];
    if !path.is_empty() {
        list.push(format!("{origin}{path}/.well-known/{kind}"));
        list.push(format!("{origin}/.well-known/{kind}"));
    }
    list
}

fn first_json(urls: &[String]) -> Option<Value> {
    urls.iter().find_map(|u| get_json(u).ok())
}

struct Endpoints {
    authorize: String,
    token: String,
    register: Option<String>,
    scope: Option<String>,
    resource: String,
}

fn discover(server: &str) -> Result<Endpoints, String> {
    // Server memberi tahu letak metadata lewat header balasan 401.
    let probe = agent().post(server).header("Accept", "application/json, text/event-stream").header("Content-Type", "application/json").send("{}").map_err(|e| e.to_string())?;
    let hint = probe
        .headers()
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split("resource_metadata=\"").nth(1))
        .and_then(|v| v.split('"').next())
        .map(str::to_string);
    let mut places: Vec<String> = hint.into_iter().collect();
    places.extend(well_known(server, "oauth-protected-resource"));
    let resource = first_json(&places);
    let issuer = resource.as_ref().and_then(|r| r["authorization_servers"][0].as_str()).unwrap_or(server).to_string();
    let mut places = well_known(&issuer, "oauth-authorization-server");
    places.extend(well_known(&issuer, "openid-configuration"));
    let meta = first_json(&places).ok_or("server ini tidak mengumumkan OAuth; pakai header Authorization")?;
    let endpoint = |key: &str| meta[key].as_str().filter(|u| safe_url(u)).map(str::to_string);
    let scope = resource
        .as_ref()
        .and_then(|r| r["scopes_supported"].as_array())
        .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty());
    Ok(Endpoints {
        authorize: endpoint("authorization_endpoint").ok_or("authorization_endpoint tidak ada")?,
        token: endpoint("token_endpoint").ok_or("token_endpoint tidak ada")?,
        register: endpoint("registration_endpoint"),
        scope,
        resource: resource.as_ref().and_then(|r| r["resource"].as_str()).unwrap_or(server).to_string(),
    })
}

fn request_token(endpoint: &str, pairs: &[(&str, &str)]) -> Result<Value, String> {
    let response = agent()
        .post(endpoint)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .send(form(pairs))
        .map_err(|e| e.to_string())?;
    read_json(response)
}

fn load(root: &Path) -> BTreeMap<String, Token> {
    std::fs::read_to_string(root.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn store(root: &Path, name: &str, token: Option<Token>) -> Result<(), String> {
    let mut all = load(root);
    match token {
        Some(t) => all.insert(name.to_string(), t),
        None => all.remove(name),
    };
    let text = serde_json::to_string(&all).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(root.join(FILE)).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string())
}

pub fn logged_in(root: &Path, name: &str, server: &str) -> bool {
    load(root).get(name).is_some_and(|t| t.server == server)
}

pub fn forget(root: &Path, name: &str) -> Result<(), String> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    store(root, name, None)
}

fn updated(mut token: Token, reply: &Value) -> Result<Token, String> {
    token.access = reply["access_token"].as_str().ok_or("balasan tanpa access_token")?.to_string();
    if let Some(refresh) = reply["refresh_token"].as_str() {
        token.refresh = Some(refresh.to_string());
    }
    token.expires = now() + reply["expires_in"].as_u64().unwrap_or(3600);
    Ok(token)
}

/// Token akses yang masih berlaku; disegarkan bila perlu. `None` = belum login.
pub fn access_token(root: &Path, name: &str, server: &str) -> Result<Option<String>, String> {
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(token) = load(root).remove(name).filter(|t| t.server == server) else {
        return Ok(None);
    };
    if token.expires > now() + 60 {
        return Ok(Some(token.access));
    }
    let refresh = token.refresh.clone().ok_or("sesi habis; masuk lagi")?;
    let mut pairs = vec![("grant_type", "refresh_token"), ("refresh_token", refresh.as_str()), ("client_id", token.client_id.as_str())];
    if let Some(secret) = &token.client_secret {
        pairs.push(("client_secret", secret));
    }
    let reply = request_token(&token.token_endpoint, &pairs).map_err(|e| format!("sesi habis, masuk lagi ({e})"))?;
    let token = updated(token.clone(), &reply)?;
    let access = token.access.clone();
    store(root, name, Some(token))?;
    Ok(Some(access))
}

/// Menunggu browser kembali ke `http://127.0.0.1:<port>/callback`.
fn wait_code(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + LOGIN_WAIT;
    while Instant::now() < deadline {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut line = String::new();
        if BufReader::new(&stream).read_line(&mut line).is_err() {
            continue;
        }
        let query = line.split_whitespace().nth(1).and_then(|p| p.strip_prefix("/callback?")).unwrap_or("");
        let values: BTreeMap<&str, String> = query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k, decode(v))).collect();
        // Permintaan lain (atau state palsu) diabaikan.
        let ours = values.get("state").is_some_and(|s| s == state);
        let body = if ours { "Selesai. Kembali ke Flow12." } else { "Permintaan diabaikan." };
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        if ours {
            return values.get("code").cloned().ok_or_else(|| format!("login ditolak: {}", values.get("error").map_or("tanpa kode", String::as_str)));
        }
    }
    Err("waktu login habis".into())
}

/// Login lewat browser. `open` menerima alamat halaman izin.
pub fn login(root: &Path, name: &str, server: &str, open: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
    let ends = discover(server)?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let redirect = format!("http://127.0.0.1:{}/callback", listener.local_addr().map_err(|e| e.to_string())?.port());
    let register = ends.register.as_deref().ok_or("server tidak mendukung pendaftaran otomatis; pakai header Authorization")?;
    let client = read_json(
        agent()
            .post(register)
            .header("Content-Type", "application/json")
            .send(json!({ "client_name": "Flow12", "redirect_uris": [redirect], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none" }).to_string())
            .map_err(|e| e.to_string())?,
    )?;
    let client_id = client["client_id"].as_str().ok_or("pendaftaran tanpa client_id")?.to_string();
    let random = || uuid::Uuid::new_v4().simple().to_string();
    let (verifier, state) = (random() + &random(), random());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut pairs = vec![
        ("response_type", "code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("state", state.as_str()),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("resource", ends.resource.as_str()),
    ];
    if let Some(scope) = &ends.scope {
        pairs.push(("scope", scope));
    }
    let joiner = if ends.authorize.contains('?') { '&' } else { '?' };
    open(&format!("{}{joiner}{}", ends.authorize, form(&pairs)))?;
    let code = wait_code(&listener, &state)?;
    let secret = client["client_secret"].as_str().map(str::to_string);
    let mut pairs = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("client_id", client_id.as_str()),
        ("code_verifier", verifier.as_str()),
        ("resource", ends.resource.as_str()),
    ];
    if let Some(secret) = &secret {
        pairs.push(("client_secret", secret));
    }
    let reply = request_token(&ends.token, &pairs)?;
    let blank = Token { server: server.into(), access: String::new(), refresh: None, expires: 0, token_endpoint: ends.token.clone(), client_id: client_id.clone(), client_secret: secret.clone() };
    let token = updated(blank, &reply)?;
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    store(root, name, Some(token))
}
