//! Terminal untuk AI lewat MCP: pengaman (mode, persetujuan, isolasi sesi) dan
//! perilaku nyata di beberapa shell. Unix saja: butuh shell sungguhan.
#![cfg(unix)]

use flow12d::daemon;
use flow12d::ipc::{send, Request, Response};
use flow12d::mcp::{handle_as, Access};
use flow12d::term::Origin;
use flow12d::term_ai::{self, Approval, Mode};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Antrean persetujuan dan sesi terminal hidup di proses ini, dipakai bersama
/// semua tes. Tes dijalankan satu per satu supaya persetujuan tidak tertukar.
static SERIAL: Mutex<()> = Mutex::new(());

struct Daemon {
    root: PathBuf,
    _tmp: tempfile::TempDir,
}

fn start(mode: Mode) -> Daemon {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let dir = root.clone();
    std::thread::spawn(move || daemon::serve(&dir));
    let begin = Instant::now();
    while send(&root, &Request::Ping).is_err() {
        assert!(begin.elapsed() < Duration::from_secs(10), "daemon tidak naik");
        std::thread::sleep(Duration::from_millis(50));
    }
    term_ai::save(&root, mode).unwrap();
    Daemon { root, _tmp: tmp }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Rapikan sesi yang tersisa, lalu hentikan daemon.
        if let Ok(Response::TermList { sessions }) = send(&self.root, &Request::TermList) {
            for s in sessions {
                let _ = send(&self.root, &Request::TermKill { id: s.id });
            }
        }
        let _ = send(&self.root, &Request::Stop);
    }
}

/// Meniru user yang menekan Izinkan atau Tolak di aplikasi.
struct Approver {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<Approval>>>,
    handle: Option<JoinHandle<()>>,
}

impl Approver {
    fn start(root: &Path, allow: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::<Approval>::new()));
        let (root, flag, log) = (root.to_path_buf(), stop.clone(), seen.clone());
        let handle = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                if let Ok(Response::TermApprovals { items }) = send(&root, &Request::TermApprovals) {
                    for item in items {
                        let id = item.id.clone();
                        log.lock().unwrap_or_else(PoisonError::into_inner).push(item);
                        let _ = send(&root, &Request::TermDecide { id, allow });
                    }
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        });
        Self { stop, seen, handle: Some(handle) }
    }

    fn texts(&self) -> Vec<String> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|a| a.text.clone()).collect()
    }
}

impl Drop for Approver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn tool_as(root: &Path, access: Access, name: &str, arguments: Value) -> (bool, String) {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
    let reply = handle_as(root, &message.to_string(), access).unwrap();
    let result = &reply["result"];
    (result["isError"].as_bool().unwrap(), result["content"][0]["text"].as_str().unwrap().to_string())
}

fn tool(root: &Path, name: &str, arguments: Value) -> (bool, String) {
    tool_as(root, Access::Local, name, arguments)
}

fn ok_json(root: &Path, name: &str, arguments: Value) -> Value {
    let (error, text) = tool(root, name, arguments);
    assert!(!error, "{name} gagal: {text}");
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("bukan JSON ({e}): {text}"))
}

/// Terminal milik AI dengan shell tertentu (alat terminal_open tidak memilih shell).
fn ai_session(root: &Path, shell: &str) -> String {
    let request = Request::TermCreate { cwd: Some("/tmp".into()), shell: Some(shell.into()), cols: 120, rows: 30, origin: Origin::Mcp };
    match send(root, &request).unwrap() {
        Response::TermCreated { session } => session.id,
        other => panic!("{other:?}"),
    }
}

fn run(root: &Path, session: &str, command: &str) -> Value {
    ok_json(root, "terminal_run", json!({ "command": command, "session": session }))
}

fn out(v: &Value) -> &str {
    v["output"].as_str().unwrap()
}

fn shells() -> Vec<&'static str> {
    ["/bin/sh", "/bin/bash", "/usr/bin/zsh", "/bin/zsh"].into_iter().filter(|path| Path::new(path).exists()).collect()
}

fn powershell() -> Option<&'static str> {
    ["/opt/pwsh/pwsh", "/usr/bin/pwsh", "/usr/local/bin/pwsh"].into_iter().find(|path| Path::new(path).exists())
}

#[test]
fn bawaan_mati_dan_hanya_user_yang_bisa_menyalakan() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Off);
    let args = json!({ "command": "echo hai" });
    for name in ["terminal_run", "terminal_open", "terminal_list"] {
        let (error, text) = tool(&d.root, name, args.clone());
        assert!(error && text.contains("mati"), "{name}: {text}");
    }
    // Tidak ada sesi yang terbentuk diam-diam.
    assert!(matches!(send(&d.root, &Request::TermList).unwrap(), Response::TermList { sessions } if sessions.is_empty()));
    // Lapisan daemon ikut menolak permintaan persetujuan saat mati.
    let ask = Request::TermAsk { kind: term_ai::Kind::Run, session: "x".into(), text: "ls".into(), wait_ms: 50 };
    assert!(matches!(send(&d.root, &ask).unwrap(), Response::Error { .. }));

    term_ai::save(&d.root, Mode::Ask).unwrap();
    let _a = Approver::start(&d.root, true);
    assert_eq!(out(&ok_json(&d.root, "terminal_run", args.clone())), "hai");
    // Dimatikan lagi = langsung berlaku, tanpa memulai ulang apa pun.
    term_ai::save(&d.root, Mode::Off).unwrap();
    assert!(tool(&d.root, "terminal_run", args).0);
}

#[test]
fn akses_jarak_jauh_tidak_melihat_dan_tidak_bisa_memakai_terminal() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let list = |access| {
        let m = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
        let reply = handle_as(&d.root, &m.to_string(), access).unwrap();
        reply["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let local = list(Access::Local);
    for name in ["terminal_open", "terminal_run", "terminal_send", "terminal_read", "terminal_list", "terminal_close"] {
        assert!(local.contains(&name.to_string()), "{name} hilang dari akses lokal");
    }
    assert!(list(Access::Remote).iter().all(|n| !n.starts_with("terminal_")));
    // Walau mode Ask, panggilan dari jauh ditolak.
    let (error, text) = tool_as(&d.root, Access::Remote, "terminal_run", json!({ "command": "echo bocor" }));
    assert!(error && text.contains("jarak jauh"), "{text}");
}

#[test]
fn perintah_berjalan_benar_di_tiap_shell_yang_ada() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let approver = Approver::start(&d.root, true);
    let found = shells();
    assert!(!found.is_empty());
    for shell in found {
        let id = ai_session(&d.root, shell);
        let ctx = |what: &str| format!("[{shell}] {what}");

        let r = run(&d.root, &id, "echo halo");
        assert_eq!((r["exit_code"].as_i64(), out(&r)), (Some(0), "halo"), "{}", ctx("echo"));
        assert_eq!(r["timed_out"], false);

        let r = run(&d.root, &id, "sh -c 'echo gagal >&2; exit 3'");
        assert_eq!(r["exit_code"].as_i64(), Some(3), "{}: {r}", ctx("kode keluar"));
        assert!(out(&r).contains("gagal"), "{}: {r}", ctx("stderr ikut terbaca"));

        // Folder dan variabel bertahan antar perintah.
        run(&d.root, &id, "cd /tmp");
        let r = run(&d.root, &id, "pwd");
        assert_eq!(out(&r), "/tmp", "{}", ctx("folder bertahan"));
        run(&d.root, &id, "X=5");
        let r = run(&d.root, &id, "echo $X");
        assert_eq!(out(&r), "5", "{}", ctx("variabel bertahan"));

        // Komentar di ujung tidak menelan penanda; beberapa baris jalan semua.
        let r = run(&d.root, &id, "echo ok # komentar");
        assert_eq!((r["exit_code"].as_i64(), out(&r)), (Some(0), "ok"), "{}", ctx("komentar"));
        let r = run(&d.root, &id, "echo satu\necho dua");
        assert_eq!(out(&r), "satu\ndua", "{}", ctx("banyak baris"));
        assert!(!out(&r).contains("F12"), "{}", ctx("penanda bocor"));

        ok_json(&d.root, "terminal_close", json!({ "session": id }));
    }
    // Yang dilihat user di dialog persis perintah yang dijalankan.
    assert!(approver.texts().iter().any(|t| t == "echo halo"));
}

#[test]
fn ditolak_berarti_tidak_berjalan_dan_diizinkan_berarti_berjalan() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let flag = d.root.join("bendera");
    let id = ai_session(&d.root, "/bin/sh");
    let args = json!({ "command": format!("touch {}", flag.display()), "session": id });

    let denier = Approver::start(&d.root, false);
    let (error, text) = tool(&d.root, "terminal_run", args.clone());
    assert!(error && text.contains("menolak"), "{text}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!flag.exists(), "perintah yang ditolak tidak boleh berjalan");
    assert_eq!(denier.texts().len(), 1);
    drop(denier);

    let _allower = Approver::start(&d.root, true);
    let r = ok_json(&d.root, "terminal_run", args);
    assert_eq!(r["exit_code"].as_i64(), Some(0));
    assert!(flag.exists());
}

#[test]
fn terminal_user_tidak_bisa_disentuh_ai() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let approver = Approver::start(&d.root, true);
    let request = Request::TermCreate { cwd: None, shell: Some("/bin/sh".into()), cols: 80, rows: 24, origin: Origin::User };
    let user_id = match send(&d.root, &request).unwrap() {
        Response::TermCreated { session } => session.id,
        other => panic!("{other:?}"),
    };
    send(&d.root, &Request::TermWrite { id: user_id.clone(), data: "echo rahasia-user\n".into() }).unwrap();

    for (name, args) in [
        ("terminal_read", json!({ "session": user_id })),
        ("terminal_send", json!({ "session": user_id, "input": "id\n" })),
        ("terminal_run", json!({ "session": user_id, "command": "id" })),
        ("terminal_close", json!({ "session": user_id })),
    ] {
        let (error, text) = tool(&d.root, name, args);
        assert!(error && text.contains("tidak ditemukan") && !text.contains("rahasia-user"), "{name}: {text}");
    }
    let listed = ok_json(&d.root, "terminal_list", json!({}));
    assert!(listed.as_array().unwrap().is_empty(), "{listed}");
    // Tidak ada permintaan persetujuan yang sempat dibuat, dan sesi user utuh.
    assert!(approver.texts().is_empty());
    assert!(matches!(send(&d.root, &Request::TermList).unwrap(), Response::TermList { sessions } if sessions.iter().any(|s| s.id == user_id && s.running)));
}

#[test]
fn timeout_menghentikan_perintah_dan_sesi_tetap_bisa_dipakai() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let _a = Approver::start(&d.root, true);
    let id = ai_session(&d.root, "/bin/sh");
    let began = Instant::now();
    let r = ok_json(&d.root, "terminal_run", json!({ "command": "echo mulai; sleep 30", "session": id, "timeout_secs": 1 }));
    assert!(began.elapsed() < Duration::from_secs(10), "tidak menunggu sampai sleep selesai");
    assert_eq!(r["timed_out"], true);
    assert!(r["exit_code"].is_null());
    assert!(out(&r).contains("mulai") && r["note"].as_str().unwrap().contains("Ctrl+C"), "{r}");
    let r = run(&d.root, &id, "echo pulih");
    assert_eq!((r["exit_code"].as_i64(), out(&r)), (Some(0), "pulih"));
}

#[test]
fn terminal_send_untuk_program_interaktif_dan_ctrl_c_tanpa_persetujuan() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let approver = Approver::start(&d.root, true);
    let id = ai_session(&d.root, "/bin/sh");

    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "read -p 'nama? ' n; echo halo-$n\n", "wait_ms": 800 }));
    assert!(out(&r).contains("nama?"), "{r}");
    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "budi\n", "wait_ms": 800 }));
    assert!(out(&r).contains("halo-budi"), "{r}");

    ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "sleep 30\n", "wait_ms": 300 }));
    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "\u{3}", "wait_ms": 800 }));
    assert!(out(&r).contains("^C"), "{r}");
    // Ctrl+C tidak minta persetujuan; yang lain minta, dan tampil terbaca (bukan karakter kontrol mentah).
    let texts = approver.texts();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert!(texts.iter().all(|t| !t.contains('\u{3}')));
    // Sesi masih sehat sesudah diinterupsi.
    assert_eq!(out(&run(&d.root, &id, "echo pulih")), "pulih");
}

#[test]
fn terminal_read_memberi_ekor_lalu_hanya_yang_baru() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let _a = Approver::start(&d.root, true);
    let id = ai_session(&d.root, "/bin/sh");
    run(&d.root, &id, "echo jejak-pertama");
    let first = ok_json(&d.root, "terminal_read", json!({ "session": id }));
    assert!(out(&first).contains("jejak-pertama"), "{first}");
    let next = first["next"].as_u64().unwrap();
    let again = ok_json(&d.root, "terminal_read", json!({ "session": id, "since": next }));
    assert_eq!((out(&again), again["next"].as_u64()), ("", Some(next)));
    run(&d.root, &id, "echo jejak-kedua");
    let fresh = ok_json(&d.root, "terminal_read", json!({ "session": id, "since": next }));
    assert!(out(&fresh).contains("jejak-kedua") && !out(&fresh).contains("jejak-pertama"), "{fresh}");
}

#[test]
fn output_besar_dipotong_dan_token_disensor() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let _a = Approver::start(&d.root, true);
    let id = ai_session(&d.root, "/bin/sh");
    let r = run(&d.root, &id, "i=1; while [ $i -le 6000 ]; do echo baris-$i; i=$((i+1)); done");
    assert_eq!(r["output_truncated"], true);
    let text = out(&r);
    assert!(text.starts_with("baris-1\n") && text.ends_with("baris-6000") && text.contains("dipotong"), "{}", &text[..80]);
    assert!(text.chars().count() < 16_200);

    let r = run(&d.root, &id, "echo token=123456789:AAAbbbCCCdddEEEfffGGGhhhIIIjjjKKK");
    assert!(!out(&r).contains("AAAbbbCCC"), "token tidak disensor: {r}");
}

#[test]
fn batas_jumlah_terminal_dan_peringatan_folder_salah() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start(Mode::Ask);
    let mut ids = Vec::new();
    for _ in 0..4 {
        ids.push(ok_json(&d.root, "terminal_open", json!({}))["session"].as_str().unwrap().to_string());
    }
    let (error, text) = tool(&d.root, "terminal_open", json!({}));
    assert!(error && text.contains("terminal_close"), "{text}");
    ok_json(&d.root, "terminal_close", json!({ "session": ids[0] }));
    let reopened = ok_json(&d.root, "terminal_open", json!({ "cwd": "/folder/ngawur" }));
    assert!(reopened["warning"].as_str().unwrap().contains("/folder/ngawur"), "{reopened}");
    assert_eq!(ok_json(&d.root, "terminal_list", json!({})).as_array().unwrap().len(), 4);
}

#[test]
fn powershell_ditolak_karena_ketikannya_bisa_rusak() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(pwsh) = powershell() else {
        eprintln!("pwsh tidak terpasang; tes dilewati");
        return;
    };
    let d = start(Mode::Ask);
    let approver = Approver::start(&d.root, true);
    let id = ai_session(&d.root, pwsh);
    for (name, args) in [
        ("terminal_run", json!({ "session": id, "command": "Get-Date" })),
        ("terminal_send", json!({ "session": id, "input": "Get-Date\n" })),
    ] {
        let (error, text) = tool(&d.root, name, args);
        assert!(error && text.contains("PowerShell"), "{name}: {text}");
    }
    // Ditolak sebelum menanyakan persetujuan, jadi user tidak ditanya soal sesuatu yang tidak akan jalan.
    assert!(approver.texts().is_empty());
}
