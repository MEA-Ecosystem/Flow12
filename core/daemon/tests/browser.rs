use flow12d::browser;
use flow12d::mcp::{handle_as, Access};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::Path;

fn tool(root: &Path, access: Access, name: &str, arguments: Value) -> (bool, String) {
    let line = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } }).to_string();
    let reply = handle_as(root, &line, access).unwrap();
    let result = &reply["result"];
    let first = &result["content"][0];
    let text = first["text"].as_str().or(first["mimeType"].as_str()).unwrap_or_default();
    (result["isError"] == true, text.to_string())
}

#[test]
fn profil_mati_bawaan_dan_url_dibatasi() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    browser::add(root, "kerja").unwrap();
    assert!(browser::add(root, "../x").is_err());
    assert!(!browser::available(root, Access::Local));
    assert!(tool(root, Access::Local, "browser_open", json!({ "profile": "kerja", "url": "https://a.test" })).0);

    browser::allow(root, "kerja", Access::Local, true).unwrap();
    assert!(browser::available(root, Access::Local));
    assert!(!browser::available(root, Access::Remote));
    assert!(tool(root, Access::Remote, "browser_read", json!({ "profile": "kerja" })).1.contains("belum diizinkan"));
    assert!(tool(root, Access::Local, "browser_open", json!({ "profile": "kerja", "url": "file:///etc/passwd" })).0);
}

/// Butuh browser asli: FLOW12_BROWSER_BIN=... cargo test --test browser -- --ignored
#[test]
#[ignore]
fn buka_baca_isi_klik_tutup() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            let mut stream = stream;
            std::thread::spawn(move || {
                let _ = stream.read(&mut [0; 2048]);
                let page = "<title>Uji</title><input id=n placeholder=Nama><input type=password><select aria-label=Kota><option>Cirebon</option><option>Bandung</option></select><label><input type=radio name=s>Kecil</label>\
                    <button onclick=\"document.getElementById('h').textContent='Halo '+n.value\">Kirim</button><p id=h></p>";
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    browser::add(root, "uji").unwrap();
    browser::allow(root, "uji", Access::Local, true).unwrap();
    let run = |name: &str, mut args: Value| {
        args["profile"] = json!("uji");
        tool(root, Access::Local, name, args)
    };

    let opened = run("browser_open", json!({ "url": url }));
    assert!(!opened.0, "{}", opened.1);
    let page = run("browser_read", json!({})).1;
    assert!(page.contains("[1] input:text Nama") && page.contains("Kecil (belum dipilih)") && page.contains("[5] button:submit Kirim"), "{page}");
    assert!(run("browser_type", json!({ "ref": 2, "text": "x" })).1.contains("password"));
    assert!(!run("browser_type", json!({ "ref": 1, "text": "Kudo" })).0);
    assert!(!run("browser_click", json!({ "ref": 5 })).0);
    assert!(run("browser_read", json!({})).1.contains("Halo Kudo"));
    assert_eq!(run("browser_screenshot", json!({})).1, "image/jpeg");
    browser::input(root, "uji", browser::Input::Click { x: 0.99, y: 0.99 }).unwrap();
    browser::input(root, "uji", browser::Input::Key { key: "Tab".into() }).unwrap();
    assert!(!browser::view(root, "uji").unwrap().unwrap().image.is_empty());
    browser::set_paused(root, "uji", true).unwrap();
    assert!(run("browser_read", json!({})).1.contains("menjeda"));
    browser::set_paused(root, "uji", false).unwrap();
    let nodes = flow12d::variables::VariableStore::new(root);
    let node = |v: Value| browser::run_node(&serde_json::from_value(v).unwrap(), "Flow", &nodes);
    node(json!({ "type": "BrowserOpen", "profile": "uji", "url": url })).unwrap();
    node(json!({ "type": "BrowserType", "profile": "uji", "target": "Nama", "text": "{{prev.output}}12" })).unwrap();
    node(json!({ "type": "BrowserClick", "profile": "uji", "target": "Kirim" })).unwrap();
    assert_eq!(node(json!({ "type": "BrowserRead", "profile": "uji", "selector": "#h" })).unwrap(), "Halo Flow12");
    node(json!({ "type": "BrowserSelect", "profile": "uji", "target": "Kota", "option": "bandung" })).unwrap();
    assert_eq!(node(json!({ "type": "BrowserRead", "profile": "uji", "selector": "select option:checked" })).unwrap(), "Bandung");
    node(json!({ "type": "BrowserWait", "profile": "uji", "target": "Halo Flow12", "seconds": 2 })).unwrap();
    assert!(node(json!({ "type": "BrowserWait", "profile": "uji", "target": "#tidak-ada", "seconds": 1 })).is_err());
    let shot = root.join("foto/a.png");
    node(json!({ "type": "BrowserScreenshot", "profile": "uji", "path": shot })).unwrap();
    assert!(std::fs::read(shot).unwrap().starts_with(b"\x89PNG"));
    assert!(!run("browser_close", json!({})).0);
    assert!(run("browser_read", json!({})).1.contains("belum terbuka"));
}
