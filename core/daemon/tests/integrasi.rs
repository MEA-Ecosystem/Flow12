//! Node DownloadFile dan Email, tanpa jaringan luar.

use flow12d::integrations::{download, send_email};
use flow12d::model::NodeKind;
use flow12d::variables::VariableStore;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};

fn server(body: &'static str) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/f", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0u8; 2048]);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(format!("{head}{body}").as_bytes());
        }
    });
    url
}

#[test]
fn unduh_lalu_tidak_menimpa_tanpa_izin() {
    let tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(tmp.path());
    let url = server("halo");
    let dest = tmp.path().join("sub/hasil.txt").display().to_string();
    let run = |overwrite| download(&url, &dest, &HashMap::new(), overwrite, 1, "", &vars);
    assert_eq!(run(false).unwrap(), dest);
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "halo");
    assert!(run(false).unwrap_err().contains("sudah ada"));
    assert!(run(true).is_ok());
    assert_eq!(std::fs::read_dir(tmp.path().join("sub")).unwrap().count(), 1);
}

#[test]
fn unduh_menolak_skema_lain() {
    let tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(tmp.path());
    assert!(download("file:///etc/passwd", "x", &HashMap::new(), false, 1, "", &vars).is_err());
}

#[test]
fn email_gagal_jelas_kalau_variable_tidak_ada() {
    let tmp = tempfile::tempdir().unwrap();
    let vars = VariableStore::new(tmp.path());
    let kind: NodeKind = serde_json::from_value(json!({
        "type": "Email", "host": "smtp.contoh.com", "username": "a@contoh.com",
        "password_var": "TIDAK_ADA", "to": "b@contoh.com", "subject": "s", "body": "b"
    }))
    .unwrap();
    assert!(send_email(&kind, "", &vars).unwrap_err().contains("TIDAK_ADA"));
}
