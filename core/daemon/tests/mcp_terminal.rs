//! Terminal untuk AI lewat MCP: izin yang dipilih user (lokal, jarak jauh,
//! batas folder), isolasi sesi, dan perilaku nyata di beberapa shell.
//! Unix saja: butuh shell sungguhan.
#![cfg(unix)]

use flow12d::daemon;
use flow12d::ipc::{send, Request, Response};
use flow12d::mcp::{handle_as, Access};
use flow12d::term::Origin;
use flow12d::term_ai::{self, TerminalAi};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Sesi terminal hidup di proses ini, dipakai bersama semua tes; jalankan satu per satu.
static SERIAL: Mutex<()> = Mutex::new(());

struct Daemon {
    root: PathBuf,
    _tmp: tempfile::TempDir,
}

fn start() -> Daemon {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let dir = root.clone();
    std::thread::spawn(move || daemon::serve(&dir));
    let begin = Instant::now();
    while send(&root, &Request::Ping).is_err() {
        assert!(begin.elapsed() < Duration::from_secs(10), "daemon tidak naik");
        std::thread::sleep(Duration::from_millis(50));
    }
    Daemon { root, _tmp: tmp }
}

impl Daemon {
    fn allow(&self, settings: TerminalAi) {
        term_ai::save(&self.root, &settings).unwrap();
    }

    fn local(&self) {
        self.allow(TerminalAi { local: true, ..Default::default() });
    }

    fn restricted_to(&self, dirs: &[&Path]) {
        self.allow(TerminalAi {
            local: true,
            restrict_dirs: true,
            dirs: dirs.iter().map(|d| d.display().to_string()).collect(),
            ..Default::default()
        });
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Ok(Response::TermList { sessions }) = send(&self.root, &Request::TermList) {
            for s in sessions {
                let _ = send(&self.root, &Request::TermKill { id: s.id });
            }
        }
        let _ = send(&self.root, &Request::Stop);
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

fn tool_names(root: &Path, access: Access) -> Vec<String> {
    let m = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
    let reply = handle_as(root, &m.to_string(), access).unwrap();
    reply["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

/// Terminal milik AI dengan shell dan folder awal tertentu (terminal_open tidak memilih shell).
fn ai_session_in(root: &Path, shell: &str, cwd: &str) -> String {
    let request = Request::TermCreate { cwd: Some(cwd.into()), shell: Some(shell.into()), cols: 120, rows: 30, origin: Origin::Mcp };
    match send(root, &request).unwrap() {
        Response::TermCreated { session } => session.id,
        other => panic!("{other:?}"),
    }
}

fn ai_session(root: &Path, shell: &str) -> String {
    ai_session_in(root, shell, "/tmp")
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
fn bawaan_mati_dan_alatnya_tidak_ditawarkan() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    for access in [Access::Local, Access::Remote] {
        assert!(tool_names(&d.root, access).iter().all(|n| !n.starts_with("terminal_")), "tidak boleh ditawarkan");
    }
    for name in ["terminal_run", "terminal_open", "terminal_list"] {
        let (error, text) = tool(&d.root, name, json!({ "command": "echo hai" }));
        assert!(error && text.contains("belum mengizinkan"), "{name}: {text}");
    }
    assert!(matches!(send(&d.root, &Request::TermList).unwrap(), Response::TermList { sessions } if sessions.is_empty()));

    // Menyalakan = langsung berlaku; mematikan lagi juga.
    d.local();
    assert_eq!(out(&ok_json(&d.root, "terminal_run", json!({ "command": "echo hai" }))), "hai");
    d.allow(TerminalAi::default());
    assert!(tool(&d.root, "terminal_run", json!({ "command": "echo hai" })).0);
}

#[test]
fn lokal_dan_jarak_jauh_dicentang_terpisah() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    let args = json!({ "command": "echo dari-sini" });

    d.local();
    assert!(tool_names(&d.root, Access::Local).contains(&"terminal_run".to_string()));
    assert!(tool_names(&d.root, Access::Remote).iter().all(|n| !n.starts_with("terminal_")));
    let (error, text) = tool_as(&d.root, Access::Remote, "terminal_run", args.clone());
    assert!(error && text.contains("AI jarak jauh"), "{text}");

    d.allow(TerminalAi { remote: true, ..Default::default() });
    assert!(tool_names(&d.root, Access::Remote).contains(&"terminal_run".to_string()));
    assert!(tool_names(&d.root, Access::Local).iter().all(|n| !n.starts_with("terminal_")));
    let (error, text) = tool_as(&d.root, Access::Remote, "terminal_run", args.clone());
    assert!(!error, "{text}");
    assert!(text.contains("dari-sini"), "{text}");
    let (error, text) = tool(&d.root, "terminal_run", args);
    assert!(error && text.contains("AI di komputer ini"), "{text}");
}

#[test]
fn perintah_berjalan_benar_di_tiap_shell_yang_ada() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    d.local();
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
        assert_eq!(out(&run(&d.root, &id, "pwd")), "/tmp", "{}", ctx("folder bertahan"));
        run(&d.root, &id, "X=5");
        assert_eq!(out(&run(&d.root, &id, "echo $X")), "5", "{}", ctx("variabel bertahan"));

        // Komentar di ujung tidak menelan penanda; beberapa baris jalan semua.
        let r = run(&d.root, &id, "echo ok # komentar");
        assert_eq!((r["exit_code"].as_i64(), out(&r)), (Some(0), "ok"), "{}", ctx("komentar"));
        let r = run(&d.root, &id, "echo satu\necho dua");
        assert_eq!(out(&r), "satu\ndua", "{}", ctx("banyak baris"));
        assert!(!out(&r).contains("F12"), "{}", ctx("penanda bocor"));

        ok_json(&d.root, "terminal_close", json!({ "session": id }));
    }
}

#[test]
fn batas_folder_menjaga_tempat_buka_dan_tempat_berhenti() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    let area = tempfile::tempdir().unwrap();
    // Nama folder sengaja berisi spasi dan tanda kutip, supaya pengutipan shell ikut teruji.
    let proj = area.path().join("proyek saya's");
    let sub = proj.join("src");
    let luar = area.path().join("luar");
    for dir in [&sub, &luar] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let proj_c = std::fs::canonicalize(&proj).unwrap().display().to_string();
    let sub_c = std::fs::canonicalize(&sub).unwrap().display().to_string();
    let luar_c = std::fs::canonicalize(&luar).unwrap().display().to_string();
    d.restricted_to(&[&proj]);

    // Membuka terminal: hanya di dalam folder yang diizinkan.
    let (error, text) = tool(&d.root, "terminal_open", json!({ "cwd": luar_c }));
    assert!(error && text.contains("di luar folder"), "{text}");
    let (error, text) = tool(&d.root, "terminal_open", json!({ "cwd": "/" }));
    assert!(error && text.contains(&proj_c), "pesan harus menyebut folder yang boleh: {text}");
    let opened = ok_json(&d.root, "terminal_open", json!({}));
    assert_eq!(opened["cwd"], proj_c.as_str(), "bawaan = folder yang diizinkan");
    let in_sub = ok_json(&d.root, "terminal_open", json!({ "cwd": sub_c }));
    assert_eq!(in_sub["cwd"], sub_c.as_str());

    for shell in shells() {
        let id = ai_session_in(&d.root, shell, &proj_c);
        let ctx = |what: &str| format!("[{shell}] {what}");

        // Pindah di dalam area itu bebas, tanpa catatan.
        let r = run(&d.root, &id, "cd src && pwd");
        assert_eq!(out(&r), sub_c, "{}: {r}", ctx("subfolder"));

        // Keluar dari area: perintahnya jalan, lalu folder dikembalikan dan dilaporkan.
        let r = run(&d.root, &id, &format!("cd '{luar_c}' && pwd"));
        assert!(out(&r).starts_with(&luar_c), "{}: {r}", ctx("perintah tetap jalan"));
        assert!(out(&r).contains("dikembalikan ke"), "{}: {r}", ctx("dilaporkan"));
        let r = run(&d.root, &id, "pwd");
        assert_eq!(out(&r), proj_c, "{}: {r}", ctx("sudah kembali"));

        // Seseorang (mis. user di tab itu) memindahkan shell keluar di antara dua perintah:
        // perintah berikutnya mulai dari folder yang diizinkan.
        send(&d.root, &Request::TermWrite { id: id.clone(), data: format!("cd '{luar_c}'\r") }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let r = run(&d.root, &id, "pwd");
        assert!(out(&r).contains("dipindah ke") && out(&r).ends_with(&proj_c), "{}: {r}", ctx("dijaga sebelum jalan"));
        assert_eq!(r["exit_code"].as_i64(), Some(0));

        ok_json(&d.root, "terminal_close", json!({ "session": id }));
    }

    // Ketikan mentah tidak bisa dijaga, jadi tidak tersedia selama folder dibatasi.
    let id = ai_session_in(&d.root, "/bin/sh", &proj_c);
    let (error, text) = tool(&d.root, "terminal_send", json!({ "session": id, "input": "ls\n" }));
    assert!(error && text.contains("terminal_run"), "{text}");
}

#[test]
fn dibatasi_tanpa_folder_berarti_tidak_ada_yang_boleh_dan_root_berarti_bebas() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    d.allow(TerminalAi { local: true, restrict_dirs: true, ..Default::default() });
    for (name, args) in [("terminal_open", json!({})), ("terminal_run", json!({ "command": "pwd" }))] {
        let (error, text) = tool(&d.root, name, args);
        assert!(error && text.contains("belum memilih"), "{name}: {text}");
    }
    assert!(matches!(send(&d.root, &Request::TermList).unwrap(), Response::TermList { sessions } if sessions.is_empty()));

    d.allow(TerminalAi { local: true, restrict_dirs: true, dirs: vec!["/".into()], ..Default::default() });
    let r = ok_json(&d.root, "terminal_run", json!({ "command": "cd / && pwd" }));
    assert_eq!(out(&r), "/", "{r}");
}

#[test]
fn terminal_user_tidak_bisa_disentuh_ai() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    d.local();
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
    assert!(matches!(send(&d.root, &Request::TermList).unwrap(), Response::TermList { sessions } if sessions.iter().any(|s| s.id == user_id && s.running)));
}

#[test]
fn timeout_menghentikan_perintah_dan_sesi_tetap_bisa_dipakai() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    d.local();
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
fn terminal_send_untuk_program_interaktif_dan_ctrl_c() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    d.local();
    let id = ai_session(&d.root, "/bin/sh");

    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "read -p 'nama? ' n; echo halo-$n\n", "wait_ms": 800 }));
    assert!(out(&r).contains("nama?"), "{r}");
    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "budi\n", "wait_ms": 800 }));
    assert!(out(&r).contains("halo-budi"), "{r}");

    ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "sleep 30\n", "wait_ms": 300 }));
    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "\u{3}", "wait_ms": 800 }));
    assert!(out(&r).contains("^C"), "{r}");
    assert_eq!(out(&run(&d.root, &id, "echo pulih")), "pulih", "sesi sehat sesudah diinterupsi");

    // Lewat `keys`, tanpa karakter kontrol di argumen.
    ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "sleep 30\n", "wait_ms": 300 }));
    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "keys": ["ctrl_c"], "wait_ms": 800 }));
    assert!(out(&r).contains("^C"), "{r}");
    let r = ok_json(&d.root, "terminal_send", json!({ "session": id, "input": "echo lewat-keys", "keys": ["enter"], "wait_ms": 800 }));
    assert!(out(&r).contains("lewat-keys"), "{r}");
    for bad in [json!({ "session": id }), json!({ "session": id, "keys": ["ctrl_q"] })] {
        let (error, text) = tool(&d.root, "terminal_send", bad);
        assert!(error, "{text}");
    }
}

#[test]
fn terminal_read_memberi_ekor_lalu_hanya_yang_baru() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    d.local();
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
    let d = start();
    d.local();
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
    let d = start();
    d.local();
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
fn powershell_menjalankan_perintah_dengan_benar() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(pwsh) = powershell() else {
        eprintln!("pwsh tidak terpasang; tes dilewati");
        return;
    };
    let d = start();
    d.local();
    let id = ai_session(&d.root, pwsh);
    let code = |r: &Value| r["exit_code"].as_i64();

    let r = run(&d.root, &id, "$a = 'satu \'\' \"dua\"'\nWrite-Output $a # komentar");
    assert_eq!((&out(&r)[..], code(&r)), ("satu ' \"dua\"", Some(0)), "{r}");
    assert_eq!(out(&run(&d.root, &id, "$a.Length")), "12", "variabel bertahan");
    let r = run(&d.root, &id, &format!("('{}').Length", "x".repeat(5000)));
    assert_eq!(out(&r), "5000", "{r}");
    let r = run(&d.root, &id, "[pscustomobject]@{ Nama = 'tabel' } | Format-Table");
    assert!(out(&r).contains("tabel"), "{r}");
    assert_eq!(code(&run(&d.root, &id, "/bin/sh -c 'exit 7'")), Some(7));
    assert_eq!(code(&run(&d.root, &id, "throw 'gagal'")), Some(1));
    assert_eq!(code(&run(&d.root, &id, "echo )")), Some(1));
    let r = ok_json(&d.root, "terminal_run", json!({ "session": id, "command": "Start-Sleep 30", "timeout_secs": 2 }));
    assert_eq!(r["timed_out"], true, "{r}");
    assert_eq!(out(&run(&d.root, &id, "'hidup'")), "hidup");

    let tmp = tempfile::tempdir().unwrap();
    d.restricted_to(&[tmp.path()]);
    let r = run(&d.root, &id, "Set-Location /");
    assert!(out(&r).contains("[Flow12]"), "{r}");
    let dir = std::fs::canonicalize(tmp.path()).unwrap();
    assert_eq!(out(&run(&d.root, &id, "(Get-Location).Path")), dir.display().to_string());
}

#[test]
fn perintah_panjang_dijalankan_utuh_dan_salah_sintaks_tidak_menggantung() {
    let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    let d = start();
    d.local();
    let long = "x".repeat(3000);
    for shell in shells() {
        let id = ai_session(&d.root, shell);
        let r = run(&d.root, &id, &format!("A={long}; echo ${{#A}}"));
        assert_eq!(out(&r), "3000", "[{shell}] {r}");
        let r = run(&d.root, &id, &format!("echo {long} )"));
        assert_eq!(r["timed_out"], false, "[{shell}] {r}");
        assert_ne!(r["exit_code"].as_i64(), Some(0), "[{shell}] {r}");
        assert_eq!(out(&run(&d.root, &id, "echo ${#A}")), "3000", "[{shell}]");
        ok_json(&d.root, "terminal_close", json!({ "session": id }));
    }
    assert!(std::fs::read_dir(&d.root).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().starts_with(".term-")));
}
