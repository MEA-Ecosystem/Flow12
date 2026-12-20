//! Test terminal terintegrasi lewat IPC, dari sisi UI (Unix saja: butuh /bin/sh).
#![cfg(unix)]

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use flow12d::daemon;
use flow12d::ipc::{send, Request, Response};
use std::path::Path;
use std::time::{Duration, Instant};

fn nyalakan_daemon(root: &Path) {
    let dir = root.to_path_buf();
    std::thread::spawn(move || daemon::serve(&dir));
    let mulai = Instant::now();
    while send(root, &Request::Ping).is_err() {
        assert!(mulai.elapsed() < Duration::from_secs(10), "daemon tidak naik");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn baca_sampai(root: &Path, id: &str, needle: &str) -> String {
    let mut since = 0;
    let mut semua = Vec::new();
    let batas = Instant::now() + Duration::from_secs(10);
    while Instant::now() < batas {
        let req = Request::TermRead { id: id.into(), since, wait_ms: 300 };
        match send(root, &req).unwrap() {
            Response::TermOutput { next, data, .. } => {
                since = next;
                semua.extend(B64.decode(data).unwrap());
            }
            other => panic!("{other:?}"),
        }
        let teks = String::from_utf8_lossy(&semua).to_string();
        if teks.contains(needle) {
            return teks;
        }
    }
    panic!("'{needle}' tidak muncul; output: {}", String::from_utf8_lossy(&semua));
}

#[test]
fn terminal_dari_buat_ketik_ubah_ukuran_sampai_tutup_lewat_ipc() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    nyalakan_daemon(&root);

    // `origin` boleh dihilangkan: JSON dari UI lama/ringkas tetap diterima.
    let baris = r#"{"cmd":"termcreate","cwd":null,"shell":"/bin/sh","cols":120,"rows":40}"#;
    let req: Request = serde_json::from_str(baris).unwrap();
    let info = match send(&root, &req).unwrap() {
        Response::TermCreated { session } => session,
        other => panic!("{other:?}"),
    };
    assert!(info.running);

    let tulis = |data: &str| {
        let r = Request::TermWrite { id: info.id.clone(), data: data.into() };
        assert!(matches!(send(&root, &r).unwrap(), Response::Ok));
    };
    tulis("echo halo-$((6*7)); stty size\n");
    let keluar = baca_sampai(&root, &info.id, "40 120");
    assert!(keluar.contains("halo-42"), "{keluar}");

    let r = Request::TermResize { id: info.id.clone(), cols: 70, rows: 20 };
    assert!(matches!(send(&root, &r).unwrap(), Response::Ok));

    match send(&root, &Request::TermList).unwrap() {
        Response::TermList { sessions } => assert!(sessions.iter().any(|s| s.id == info.id)),
        other => panic!("{other:?}"),
    }

    let r = Request::TermKill { id: info.id.clone() };
    assert!(matches!(send(&root, &r).unwrap(), Response::Ok));
    // Sesi yang sudah ditutup dijawab sebagai error, bukan membuat daemon panik.
    let r = Request::TermRead { id: info.id.clone(), since: 0, wait_ms: 0 };
    assert!(matches!(send(&root, &r).unwrap(), Response::Error { .. }));

    send(&root, &Request::Stop).unwrap();
}
