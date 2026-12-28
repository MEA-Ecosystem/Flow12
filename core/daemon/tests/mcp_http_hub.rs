//! Hub ke server URL tiruan: 401 → penemuan OAuth → login → token → panggil tool (SSE & JSON).
use flow12d::mcp_hub::{self as hub, Server, Servers};
use flow12d::mcp_oauth;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

fn serve(stream: TcpStream, base: &str) {
    let mut reader = BufReader::new(&stream);
    let (mut first, mut length, mut auth) = (String::new(), 0, String::new());
    reader.read_line(&mut first).unwrap();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        let lower = line.to_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
        if lower.starts_with("authorization:") {
            auth = line.trim().to_string();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let text = String::from_utf8_lossy(&body);
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let (status, kind, reply) = match path {
        "/.well-known/oauth-authorization-server" => ("200 OK", "application/json", json!({ "authorization_endpoint": format!("{base}/auth"), "token_endpoint": format!("{base}/token"), "registration_endpoint": format!("{base}/reg") }).to_string()),
        "/reg" => ("201 Created", "application/json", json!({ "client_id": "c1" }).to_string()),
        "/token" => {
            assert!(text.contains("code=abc") && text.contains("code_verifier="));
            ("200 OK", "application/json", json!({ "access_token": "T1", "expires_in": 3600 }).to_string())
        }
        "/mcp" if auth.ends_with("Bearer T1") => {
            let request: Value = serde_json::from_str(&text).unwrap();
            let result = match request["method"].as_str().unwrap() {
                "tools/list" => json!({ "tools": [{ "name": "halo" }] }),
                _ => json!({ "content": [{ "type": "text", "text": "hai" }] }),
            };
            let message = json!({ "jsonrpc": "2.0", "id": request["id"], "result": result });
            match request["id"].is_null() {
                true => ("202 Accepted", "application/json", String::new()),
                false if request["method"] == "tools/list" => ("200 OK", "text/event-stream", format!("event: message\ndata: {message}\n\n")),
                false => ("200 OK", "application/json", message.to_string()),
            }
        }
        "/mcp" => ("401 Unauthorized", "application/json", "{}".into()),
        _ => ("404 Not Found", "application/json", "{}".into()),
    };
    let _ = write!(&stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
}

#[test]
fn login_oauth_lalu_panggil_tool() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let copy = base.clone();
    std::thread::spawn(move || listener.incoming().for_each(|s| serve(s.unwrap(), &copy)));

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let url = format!("{base}/mcp");
    let mut all = Servers::default();
    all.servers.insert("jauh".into(), Server { url: Some(url.clone()), ..Default::default() });
    hub::save(root, &all).unwrap();
    assert!(hub::list(root, "jauh").unwrap_err().contains("login"));

    mcp_oauth::login(root, "jauh", &url, |page| {
        let pick = |key: &str| page.split(&format!("{key}=")).nth(1).unwrap().split('&').next().unwrap().replace("%3A", ":").replace("%2F", "/");
        let (redirect, state) = (pick("redirect_uri"), pick("state"));
        std::thread::spawn(move || {
            let host = redirect.strip_prefix("http://").unwrap().split('/').next().unwrap().to_string();
            let mut stream = TcpStream::connect(host).unwrap();
            write!(stream, "GET /callback?code=abc&state={state} HTTP/1.1\r\n\r\n").unwrap();
            let _ = stream.read_to_string(&mut String::new());
        });
        Ok(())
    })
    .unwrap();

    assert!(mcp_oauth::logged_in(root, "jauh", &url));
    assert_eq!(mcp_oauth::access_token(root, "jauh", "https://lain.example").unwrap(), None);
    assert_eq!(hub::list(root, "jauh").unwrap()[0]["name"], "halo");
    assert_eq!(hub::invoke(root, "jauh", "halo", &json!({})).unwrap()["content"][0]["text"], "hai");
    assert!(!mcp_oauth::safe_url("http://contoh.com/mcp") && !mcp_oauth::safe_url("http://localhost@contoh.com/"));
}
