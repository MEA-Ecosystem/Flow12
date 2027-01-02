// Di Windows, hilangkan jendela konsol pada build release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Aplikasi desktop Flow12.
//!
//! UI hanya membaca dan menyimpan file workflow. Semua eksekusi diteruskan ke
//! daemon lewat IPC. Daemon adalah proses terpisah: file program yang sama,
//! dijalankan dengan argumen `--daemon`.

mod tray;
mod update;

use flow12d::alert;
use flow12d::executor::Execution;
use flow12d::ipc::{is_unknown_request, send, Request, Response};
use flow12d::model::Workflow;
use flow12d::storage::{data_dir, WorkflowStore};
use flow12d::variables::{Variable, VariableStore};
use flow12d::term::{self, TermInfo};
use flow12d::screen_ai::ScreenAi;
use flow12d::term_ai::TerminalAi;
use flow12d::{cloudflared, daemon, live_log, mcp, remote, run_log, scheduler, tailscale, transfer, tunnel};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tauri::Emitter;
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

type CmdResult<T> = Result<T, String>;

fn root() -> CmdResult<PathBuf> {
    data_dir().map_err(|e| e.to_string())
}

fn store() -> CmdResult<WorkflowStore> {
    Ok(WorkflowStore::new(root()?))
}

fn send_stop() -> CmdResult<()> {
    send(&root()?, &Request::Stop).map(|_| ()).map_err(|e| e.to_string())
}

fn daemon_up() -> bool {
    root().is_ok_and(|root| send(&root, &Request::Ping).is_ok())
}

fn spawn_daemon() -> CmdResult<()> {
    if daemon_up() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command
        .arg("--daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // Proses daemon harus tetap hidup setelah jendela ditutup.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0208);

    command.spawn().map_err(|e| e.to_string())?;

    let mulai = Instant::now();
    while mulai.elapsed() < Duration::from_secs(5) {
        if daemon_up() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("daemon tidak kunjung aktif".into())
}

#[tauri::command]
fn list_workflows() -> CmdResult<Vec<Workflow>> {
    let mut all = store()?.load_all().map_err(|e| e.to_string())?;
    all.sort_by_key(|w| std::cmp::Reverse(w.updated_at));
    Ok(all)
}

#[tauri::command]
fn new_workflow(name: String) -> CmdResult<Workflow> {
    let mut workflow = Workflow::new_empty(name);
    store()?.save(&mut workflow).map_err(|e| e.to_string())?;
    Ok(workflow)
}

/// Menolak workflow yang tidak valid (mis. alur berputar) sebelum disimpan.
#[tauri::command]
fn save_workflow(mut workflow: Workflow) -> CmdResult<Workflow> {
    workflow.validate().map_err(|e| e.to_string())?;
    // Aplikasi ini adalah user: mengaktifkan berarti sudah memeriksa (menghapus tanda pending_review).
    store()?.save_for_user(&mut workflow).map_err(|e| e.to_string())?;
    Ok(workflow)
}

#[tauri::command]
fn delete_workflow(id: Uuid) -> CmdResult<()> {
    // Menolak kalau workflow ini masih dipakai sebagai anak oleh workflow lain.
    store()?.delete_checked(id).map_err(|e| e.to_string())
}

/// Menyalin workflow ke file JSON yang dipilih user.
#[tauri::command]
fn export_workflow(id: Uuid, path: PathBuf) -> CmdResult<()> {
    transfer::export(&store()?, id, &path)
}

/// Hasil impor selalu nonaktif; lihat `transfer::import`.
#[tauri::command]
fn import_workflow(path: PathBuf) -> CmdResult<Workflow> {
    transfer::import(&store()?, &path)
}

/// Pratinjau tiga waktu jalan berikutnya, atau pesan error kalau cron tidak valid.
#[tauri::command]
fn check_cron(expr: String) -> CmdResult<Vec<String>> {
    let runs = scheduler::next_runs(&expr, chrono::Local::now(), 3)?;
    Ok(runs.iter().map(|t| t.to_rfc3339()).collect())
}

#[tauri::command]
fn history(id: Uuid) -> CmdResult<Vec<Execution>> {
    run_log::recent(&root()?, id, 20).map_err(|e| e.to_string())
}

/// Kode error yang dikenali UI: daemon yang berjalan lebih lama dari
/// aplikasi ini dan belum mengenal permintaan `Events`.
const DAEMON_LAMA: &str = "daemon_lama";

/// Log real-time: peristiwa eksekusi dengan nomor urut di atas `since`.
/// Tidak menyalakan daemon; kalau daemon mati, balasannya kosong.
#[tauri::command]
async fn live_events(since: u64) -> CmdResult<live_log::Batch> {
    tauri::async_runtime::spawn_blocking(move || {
        match send(&root()?, &Request::Events { since }) {
            Ok(Response::Events { epoch, next, events }) => Ok(live_log::Batch { epoch, next, events }),
            Ok(Response::Error { message }) if is_unknown_request(&message) => Err(DAEMON_LAMA.into()),
            Ok(Response::Error { message }) => Err(message),
            Ok(_) => Err("balasan daemon tidak dikenal".into()),
            Err(_) => Ok(live_log::Batch { epoch: 0, next: 0, events: Vec::new() }),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---- Terminal terintegrasi -------------------------------------------------
//
// Sesi PTY hidup di daemon (lihat `core/daemon/src/term.rs`). Bagian ini hanya
// jembatan tipis: meneruskan perintah lewat IPC dan tidak menyimpan apa pun.

/// Satu panggilan IPC terminal. Daemon yang belum mengenal perintah terminal
/// (aplikasi baru diperbarui, daemon lama belum dimulai ulang) dilaporkan
/// sebagai `daemon_lama`, sama seperti log real-time.
fn term_call(request: Request) -> CmdResult<Response> {
    match send(&root()?, &request) {
        Ok(Response::Error { message }) if is_unknown_request(&message) => Err(DAEMON_LAMA.into()),
        Ok(Response::Error { message }) => Err(message),
        Ok(response) => Ok(response),
        Err(_) => Err("daemon tidak aktif".into()),
    }
}

async fn term_blocking<T, F>(job: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> CmdResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|e| e.to_string())?
}

/// Membuka terminal baru. Menyalakan daemon kalau belum aktif.
#[tauri::command]
async fn term_create(cwd: Option<String>, cols: u16, rows: u16) -> CmdResult<TermInfo> {
    term_blocking(move || {
        spawn_daemon()?;
        let request = Request::TermCreate {
            cwd,
            shell: None,
            cols,
            rows,
            origin: term::Origin::User,
        };
        match term_call(request)? {
            Response::TermCreated { session } => Ok(session),
            _ => Err("balasan daemon tidak dikenal".into()),
        }
    })
    .await
}

/// Daftar terminal yang sedang hidup di daemon (kosong kalau daemon mati).
#[tauri::command]
async fn term_list() -> CmdResult<Vec<TermInfo>> {
    term_blocking(|| {
        if !daemon_up() {
            return Ok(Vec::new());
        }
        match term_call(Request::TermList)? {
            Response::TermList { sessions } => Ok(sessions),
            _ => Err("balasan daemon tidak dikenal".into()),
        }
    })
    .await
}

/// Output terminal sejak `since`. Menunggu sampai `wait_ms` kalau belum ada yang baru.
#[tauri::command]
async fn term_read(id: String, since: u64, wait_ms: u64) -> CmdResult<term::Chunk> {
    term_blocking(move || match term_call(Request::TermRead { id, since, wait_ms })? {
        Response::TermOutput { next, data, truncated, exited } => Ok(term::Chunk { next, data, truncated, exited }),
        _ => Err("balasan daemon tidak dikenal".into()),
    })
    .await
}

#[tauri::command]
async fn term_write(id: String, data: String) -> CmdResult<()> {
    term_blocking(move || term_call(Request::TermWrite { id, data }).map(|_| ())).await
}

#[tauri::command]
async fn term_resize(id: String, cols: u16, rows: u16) -> CmdResult<()> {
    term_blocking(move || term_call(Request::TermResize { id, cols, rows }).map(|_| ())).await
}

#[tauri::command]
async fn term_kill(id: String) -> CmdResult<()> {
    term_blocking(move || term_call(Request::TermKill { id }).map(|_| ())).await
}

// ---- Terminal untuk AI ------------------------------------------------------
//
// Pilihan user: centang untuk AI lokal dan AI jarak jauh, dan batas folder
// kerja AI. Disimpan di terminal-ai.json; AI lewat MCP tidak bisa mengubahnya.

// ---- Persetujuan ------------------------------------------------------------

#[tauri::command]
async fn approvals_list() -> CmdResult<Vec<flow12d::approval::Pending>> {
    term_blocking(|| Ok(flow12d::approval::pending(&root()?))).await
}

#[tauri::command]
async fn approval_decide(id: String, approve: bool) -> CmdResult<()> {
    term_blocking(move || {
        let id = id.parse().map_err(|_| "ID tidak valid".to_string())?;
        flow12d::approval::decide(&root()?, id, approve)
    })
    .await
}

// ---- Browser AI -------------------------------------------------------------

#[tauri::command]
async fn browser_state() -> CmdResult<serde_json::Value> {
    term_blocking(|| {
        use flow12d::browser;
        let root = root()?;
        let profiles: Vec<_> = browser::load(&root)?
            .profiles
            .into_iter()
            .map(|(name, p)| {
                serde_json::json!({ "open": browser::running_port(&root, &name).is_some(), "activity": browser::activity(&root, &name),
                    "name": name, "local": p.local, "remote": p.remote, "paused": p.paused })
            })
            .collect();
        Ok(serde_json::json!({ "installed": flow12d::browser_install::detect(&root).is_some(), "profiles": profiles }))
    })
    .await
}

#[tauri::command]
async fn browser_plan() -> CmdResult<serde_json::Value> {
    term_blocking(|| {
        let p = flow12d::browser_install::plan()?;
        Ok(serde_json::json!({ "name": p.name, "url": p.url, "bytes": p.bytes, "needsAdmin": p.needs_admin }))
    })
    .await
}

/// Dipanggil hanya sesudah user menekan "Pasang" di dialog konfirmasi.
#[tauri::command]
async fn browser_install() -> CmdResult<()> {
    term_blocking(|| {
        let plan = flow12d::browser_install::plan()?;
        flow12d::browser_install::install(&root()?, &plan).map(|_| ())
    })
    .await
}

#[tauri::command]
async fn browser_profile(name: String, action: String, on: bool) -> CmdResult<()> {
    term_blocking(move || {
        use flow12d::{browser, mcp::Access};
        let root = root()?;
        match action.as_str() {
            "add" => browser::add(&root, &name),
            "remove" => browser::remove(&root, &name),
            "open" => browser::launch(&root, &name).map(|_| ()),
            "local" => browser::allow(&root, &name, Access::Local, on),
            "remote" => browser::allow(&root, &name, Access::Remote, on),
            "pause" => browser::set_paused(&root, &name, on),
            // Stop: AI dijeda dulu supaya tidak langsung membuka lagi.
            "stop" => browser::set_paused(&root, &name, true).and_then(|_| browser::close(&root, &name)),
            _ => Err("aksi tidak dikenal".into()),
        }
    })
    .await
}

#[tauri::command]
async fn browser_view(name: String) -> CmdResult<Option<flow12d::browser::View>> {
    term_blocking(move || flow12d::browser::view(&root()?, &name)).await
}

#[tauri::command]
async fn browser_input(name: String, input: flow12d::browser::Input) -> CmdResult<()> {
    term_blocking(move || flow12d::browser::input(&root()?, &name, input)).await
}

// ---- Server MCP lain --------------------------------------------------------

/// Tanpa nilai env: bisa berisi token.
#[tauri::command]
async fn mcp_servers_list() -> CmdResult<serde_json::Value> {
    term_blocking(|| {
        let root = root()?;
        let all = flow12d::mcp_hub::load(&root)?;
        Ok(all
            .servers
            .into_iter()
            .map(|(name, s)| {
                let logged_in = s.url.as_deref().is_some_and(|u| flow12d::mcp_oauth::logged_in(&root, &name, u));
                serde_json::json!({ "name": name, "url": s.url, "loggedIn": logged_in, "command": s.command, "args": s.args, "local": s.local, "remote": s.remote, "disabled": s.disabled })
            })
            .collect())
    })
    .await
}

#[tauri::command]
async fn mcp_servers_import(text: String) -> CmdResult<Vec<String>> {
    term_blocking(move || flow12d::mcp_hub::import(&root()?, &text)).await
}

#[tauri::command]
async fn mcp_server_update(name: String, local: bool, remote: bool, disabled: std::collections::BTreeSet<String>) -> CmdResult<()> {
    term_blocking(move || {
        let root = root()?;
        let mut all = flow12d::mcp_hub::load(&root)?;
        let server = all.servers.get_mut(&name).ok_or("server tidak ada")?;
        (server.local, server.remote, server.disabled) = (local, remote, disabled);
        flow12d::mcp_hub::save(&root, &all)
    })
    .await
}

#[tauri::command]
async fn mcp_server_remove(name: String) -> CmdResult<()> {
    term_blocking(move || {
        let root = root()?;
        let mut all = flow12d::mcp_hub::load(&root)?;
        all.servers.remove(&name);
        flow12d::mcp_oauth::forget(&root, &name)?;
        flow12d::mcp_hub::save(&root, &all)
    })
    .await
}

/// Membuka halaman izin di browser lalu menunggu sampai user menyetujui.
#[tauri::command]
async fn mcp_server_login(app: tauri::AppHandle, name: String) -> CmdResult<()> {
    term_blocking(move || {
        let root = root()?;
        let all = flow12d::mcp_hub::load(&root)?;
        let url = all.servers.get(&name).and_then(|s| s.url.clone()).ok_or("server URL tidak ada")?;
        flow12d::mcp_oauth::login(&root, &name, &url, |page| app.opener().open_url(page, None::<&str>).map_err(|e| e.to_string()))
    })
    .await
}

/// Menjalankan server sebentar untuk mengambil daftar tool-nya.
#[tauri::command]
async fn mcp_server_test(name: String) -> CmdResult<Vec<serde_json::Value>> {
    term_blocking(move || {
        let root = root()?;
        let tools = flow12d::mcp_hub::list(&root, &name);
        flow12d::mcp_hub::close(&root, &name);
        tools
    })
    .await
}

#[tauri::command]
async fn screen_ai_get() -> CmdResult<ScreenAi> {
    term_blocking(|| Ok(flow12d::screen_ai::load(&root()?))).await
}

#[tauri::command]
async fn screen_ai_set(settings: ScreenAi) -> CmdResult<ScreenAi> {
    term_blocking(move || flow12d::screen_ai::save(&root()?, &settings)).await
}

#[tauri::command]
async fn term_ai_get() -> CmdResult<TerminalAi> {
    // Pengaturan ada di file; tidak perlu daemon untuk membacanya.
    term_blocking(|| Ok(flow12d::term_ai::load(&root()?))).await
}

/// Menyimpan pengaturan; mengembalikan yang tersimpan (folder sudah dirapikan).
#[tauri::command]
async fn term_ai_set(settings: TerminalAi) -> CmdResult<TerminalAi> {
    term_blocking(move || flow12d::term_ai::save(&root()?, &settings)).await
}

#[tauri::command]
fn daemon_running() -> bool {
    daemon_up()
}

/// Apakah daemon terdaftar untuk menyala saat user login.
#[tauri::command]
fn autostart_enabled(app: tauri::AppHandle) -> CmdResult<bool> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart(app: tauri::AppHandle, enabled: bool) -> CmdResult<()> {
    let autolaunch = app.autolaunch();
    let result = if enabled {
        autolaunch.enable()
    } else {
        autolaunch.disable()
    };
    result.map_err(|e| e.to_string())
}

/// Potongan konfigurasi untuk didaftarkan di aplikasi AI, dengan lokasi
/// program yang benar di komputer ini.
#[tauri::command]
fn mcp_config() -> CmdResult<String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let config = serde_json::json!({
        "mcpServers": { "flow12": { "command": exe, "args": ["--mcp"] } }
    });
    serde_json::to_string_pretty(&config).map_err(|e| e.to_string())
}

/// Pengaturan MCP jarak jauh untuk halaman Pengaturan. `listening` berarti
/// daemon sudah benar-benar melayani port itu (daemon menyesuaikan diri
/// dengan `remote-access.json` tiap beberapa detik). Token tidak ikut.
#[derive(serde::Serialize)]
struct RemoteView {
    #[serde(flatten)]
    status: remote::RemoteStatus,
    listening: bool,
    /// Keadaan tunnel yang dilaporkan daemon (`tunnel-state.json`).
    tunnel_state: tunnel::TunnelState,
}

fn remote_view(root: &std::path::Path, status: remote::RemoteStatus) -> RemoteView {
    let listening = status.enabled && remote::is_listening(status.port);
    RemoteView {
        status,
        listening,
        tunnel_state: tunnel::read_state(root),
    }
}

fn remote_change(
    change: impl FnOnce(&mut remote::RemoteAccess) -> Result<(), String>,
) -> CmdResult<RemoteView> {
    let root = root()?;
    remote::update(&root, |access| {
        change(access)?;
        Ok(access.status())
    })
    .map(|status| remote_view(&root, status))
}

#[tauri::command]
async fn remote_status() -> CmdResult<RemoteView> {
    tauri::async_runtime::spawn_blocking(|| {
        let root = root()?;
        let access = remote::load(&root).map_err(|e| e.to_string())?;
        Ok(remote_view(&root, access.status()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Menyalakan membuat token kalau belum ada: server menolak jalan tanpa token.
#[tauri::command]
fn remote_set_enabled(enabled: bool) -> CmdResult<RemoteView> {
    remote_change(|access| {
        if enabled {
            access.ensure_token();
        }
        access.set_enabled(enabled);
        Ok(())
    })
}

#[tauri::command]
fn remote_set_port(port: u16) -> CmdResult<RemoteView> {
    remote_change(|access| access.set_port(port))
}

/// Teks kosong menghapus host publik.
#[tauri::command]
fn remote_set_host(host: String) -> CmdResult<RemoteView> {
    remote_change(|access| {
        let host = host.trim();
        access.set_public_host((!host.is_empty()).then_some(host))
    })
}

#[tauri::command]
fn remote_set_workflow(id: Uuid, allowed: bool) -> CmdResult<RemoteView> {
    remote_change(|access| {
        if allowed {
            access.allow(id);
        } else {
            access.deny(id);
        }
        Ok(())
    })
}

/// Menyalakan atau mematikan tunnel cloudflared. Yang menjalankannya daemon;
/// perintah ini hanya mencatat niat di `remote-access.json`.
#[tauri::command]
fn remote_set_tunnel(enabled: bool) -> CmdResult<RemoteView> {
    remote_change(|access| {
        access.set_tunnel(enabled);
        Ok(())
    })
}

/// Meminta daemon memulai ulang tunnel (alamat quick tunnel akan berganti).
#[tauri::command]
fn remote_restart_tunnel() -> CmdResult<RemoteView> {
    remote_change(|access| {
        access.restart_tunnel();
        Ok(())
    })
}

/// Memilih cara menjangkau server: `try` (quick tunnel tanpa akun) atau `normal`
/// (tunnel milik akun user). Pindah ke `normal` menghentikan quick tunnel oleh daemon.
#[tauri::command]
fn remote_set_mode(mode: remote::Mode) -> CmdResult<RemoteView> {
    remote_change(|access| {
        access.set_mode(mode);
        Ok(())
    })
}

/// Penyedia tunnel untuk mode `normal` (Cloudflare atau Tailscale).
#[tauri::command]
fn remote_set_provider(provider: remote::Provider) -> CmdResult<RemoteView> {
    remote_change(|access| {
        access.set_provider(provider);
        Ok(())
    })
}

/// Token tunnel Cloudflare dari dashboard. Teks kosong menghapusnya. Token tidak
/// pernah dikembalikan ke UI (status hanya memuat `has_tunnel_token`).
#[tauri::command]
fn remote_set_tunnel_token(token: String) -> CmdResult<RemoteView> {
    remote_change(|access| {
        let token = token.trim();
        access.set_tunnel_token((!token.is_empty()).then_some(token))
    })
}

/// Menyalakan atau mematikan tunnel bernama (mode normal + Cloudflare). Yang
/// menjalankannya daemon; perintah ini hanya mencatat niat.
#[tauri::command]
fn remote_set_named_tunnel(enabled: bool) -> CmdResult<RemoteView> {
    remote_change(|access| {
        access.set_named_tunnel(enabled);
        Ok(())
    })
}

/// Token hanya keluar lewat perintah ini, saat user menekan tampilkan atau salin.
#[tauri::command]
fn remote_token() -> CmdResult<Option<String>> {
    let access = remote::load(&root()?).map_err(|e| e.to_string())?;
    Ok(access.token().map(str::to_string))
}

/// Mengganti token: konektor di sisi AI harus dihapus lalu ditambah ulang.
#[tauri::command]
fn remote_new_token() -> CmdResult<String> {
    remote::update(&root()?, |access| Ok(access.new_token().to_string()))
}

#[tauri::command]
async fn cloudflared_status() -> CmdResult<cloudflared::Status> {
    tauri::async_runtime::spawn_blocking(|| Ok(cloudflared::status(&root()?)))
        .await
        .map_err(|e| e.to_string())?
}

/// Rencana pemasangan untuk ditampilkan ke user. Belum mengunduh apa pun.
#[tauri::command]
async fn cloudflared_plan() -> CmdResult<cloudflared::InstallPlan> {
    tauri::async_runtime::spawn_blocking(|| {
        let platform = cloudflared::Platform::current().ok_or("sistem ini belum didukung")?;
        cloudflared::fetch_plan(&root()?, platform)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Mengunduh dan memasang versi yang baru saja disetujui user.
#[tauri::command]
async fn cloudflared_install(version: String) -> CmdResult<cloudflared::Status> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = root()?;
        let platform = cloudflared::Platform::current().ok_or("sistem ini belum didukung")?;
        cloudflared::install(&root, platform, &version)?;
        Ok(cloudflared::status(&root))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Menghapus hanya salinan yang dipasang Flow12.
#[tauri::command]
async fn cloudflared_remove() -> CmdResult<cloudflared::Status> {
    tauri::async_runtime::spawn_blocking(|| {
        let root = root()?;
        cloudflared::remove(&root)?;
        Ok(cloudflared::status(&root))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Keadaan Tailscale di komputer ini (terpasang, login, alamat). Hanya membaca.
#[tauri::command]
async fn tailscale_status() -> CmdResult<tailscale::Status> {
    tauri::async_runtime::spawn_blocking(|| Ok(tailscale::status()))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
struct TailscaleLogin {
    done: bool,
    url: Option<String>,
}

/// Memulai login Tailscale. Mengembalikan tautan untuk dibuka di browser, atau `done`
/// kalau komputer ini sudah masuk.
#[tauri::command]
async fn tailscale_login() -> CmdResult<TailscaleLogin> {
    tauri::async_runtime::spawn_blocking(|| {
        let bin = tailscale::locate().ok_or_else(|| tailscale::Problem::NotInstalled.message())?;
        match tailscale::login(&bin) {
            Ok(tailscale::LoginOutcome::Done) => Ok(TailscaleLogin { done: true, url: None }),
            Ok(tailscale::LoginOutcome::Url(url)) => Ok(TailscaleLogin { done: false, url: Some(url) }),
            Err(problem) => Err(problem.message()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Memberi akun ini izin mengendalikan Tailscale tanpa sudo (Linux, lewat dialog kata sandi sistem).
#[tauri::command]
async fn tailscale_grant_operator() -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(|| {
        let bin = tailscale::locate().ok_or_else(|| tailscale::Problem::NotInstalled.message())?;
        tailscale::grant_operator(&bin)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Membuka halaman Tailscale (unduhan, login, pengaktifan Funnel) di browser. Hanya domain tailscale.com.
#[tauri::command]
fn open_tailscale_url(app: tauri::AppHandle, url: String) -> CmdResult<()> {
    if !tailscale::is_tailscale_url(&url) {
        return Err("hanya tautan tailscale.com yang bisa dibuka dari sini".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// Membuka halaman App Password Google di browser. Alamatnya tetap, tidak menerima input.
#[tauri::command]
fn open_app_password_page(app: tauri::AppHandle) -> CmdResult<()> {
    app.opener()
        .open_url("https://myaccount.google.com/apppasswords", None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_daemon() -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(spawn_daemon)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn stop_daemon() -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(|| {
        send(&root()?, &Request::Stop)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn run_workflow(id: Uuid) -> CmdResult<Execution> {
    tauri::async_runtime::spawn_blocking(move || {
        spawn_daemon()?;
        match send(&root()?, &Request::Run { id }).map_err(|e| e.to_string())? {
            Response::Run { execution } => Ok(execution),
            Response::Error { message } => Err(message),
            _ => Err("balasan daemon tidak dikenal".into()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Titik lanjut eksekusi terakhir yang gagal.
#[tauri::command]
fn resume_plan(id: Uuid) -> CmdResult<flow12d::resume::Plan> {
    let root = root()?;
    let workflow = flow12d::storage::WorkflowStore::new(&root).load(id).map_err(|e| e.to_string())?;
    flow12d::resume::plan(&root, &workflow)
}

#[tauri::command]
async fn resume_workflow(id: Uuid) -> CmdResult<Execution> {
    tauri::async_runtime::spawn_blocking(move || {
        spawn_daemon()?;
        match send(&root()?, &Request::Resume { id }).map_err(|e| e.to_string())? {
            Response::Run { execution } => Ok(execution),
            Response::Error { message } => Err(message),
            _ => Err("balasan daemon tidak dikenal".into()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Mode bayangan: menguji isi editor (belum tersimpan pun bisa) tanpa efek nyata.
/// Tidak lewat daemon, jadi eksekusi yang sedang berjalan tidak tersentuh.
#[tauri::command]
async fn shadow_run(workflow: Workflow, nodes: Vec<String>) -> CmdResult<flow12d::shadow::Report> {
    tauri::async_runtime::spawn_blocking(move || flow12d::shadow::run(&root()?, &workflow, &nodes, "", false))
        .await
        .map_err(|e| e.to_string())?
}

/// Selama aplikasi dalam mode bayangan, alat MCP yang berefek ikut terkunci.
/// Penanda diperbarui dari Rust (bukan webview) supaya tetap jalan saat jendela
/// diminimalkan, dan kedaluwarsa sendiri kalau aplikasi mati.
#[tauri::command]
fn shadow_mode(active: bool) -> CmdResult<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    let mine = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let root = root()?;
    flow12d::shadow::set_gui(&root, active).map_err(|e| e.to_string())?;
    if active {
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            if GENERATION.load(Ordering::SeqCst) != mine {
                break;
            }
            let _ = flow12d::shadow::set_gui(&root, true);
        });
    }
    Ok(())
}

static DEBUG: std::sync::Mutex<Option<flow12d::debug::Session>> = std::sync::Mutex::new(None);
/// Penanda henti sesi aktif; dipisah supaya Stop tidak menunggu node selesai.
static DEBUG_STOP: std::sync::Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> =
    std::sync::Mutex::new(None);

#[tauri::command]
async fn debug_start(workflow: Workflow, breakpoints: Vec<String>, real: bool) -> CmdResult<flow12d::debug::State> {
    tauri::async_runtime::spawn_blocking(move || {
        let (session, state) = flow12d::debug::Session::start(&root()?, &workflow, breakpoints, real, false)?;
        *DEBUG_STOP.lock().unwrap_or_else(|p| p.into_inner()) = Some(session.stopper());
        *DEBUG.lock().unwrap_or_else(|p| p.into_inner()) = Some(session);
        Ok(state)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn debug_next(resume: bool, input: Option<String>, breakpoints: Vec<String>) -> CmdResult<flow12d::debug::State> {
    tauri::async_runtime::spawn_blocking(move || {
        let guard = DEBUG.lock().unwrap_or_else(|p| p.into_inner());
        guard.as_ref().ok_or("tidak ada sesi debug")?.advance(resume, input, breakpoints)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn debug_stop() {
    if let Some(flag) = DEBUG_STOP.lock().unwrap_or_else(|p| p.into_inner()).take() {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    // Kalau kunci sedang dipakai langkah berjalan, penanda di atas sudah cukup.
    if let Ok(mut session) = DEBUG.try_lock() {
        *session = None;
    }
}

/// Daftar seluruh variable global ("Secret"). Nilai variable secret
/// TIDAK PERNAH ikut di sini (lihat `Variable::value`) — hanya namanya,
/// jadi panel UI tidak bisa menampilkan isi secret sama sekali.
#[tauri::command]
fn list_variables() -> CmdResult<Vec<Variable>> {
    VariableStore::new(root()?).list().map_err(|e| e.to_string())
}

/// Membuat atau memperbarui satu variable. `is_secret: true` menyimpan
/// `value` ke OS keychain (Keychain/Credential Manager/Secret Service);
/// sebaliknya `value` tersimpan apa adanya di `variables.json`.
#[tauri::command]
fn set_variable(name: String, is_secret: bool, value: String) -> CmdResult<()> {
    VariableStore::new(root()?)
        .set(&name, is_secret, &value)
        .map_err(|e| e.to_string())
}

/// Menghapus satu variable, termasuk nilainya di keychain kalau secret.
#[tauri::command]
fn delete_variable(name: String) -> CmdResult<()> {
    VariableStore::new(root()?)
        .delete(&name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_alerts() -> CmdResult<alert::Settings> {
    Ok(alert::load(&root()?))
}

#[tauri::command]
fn set_alerts(settings: alert::Settings) -> CmdResult<()> {
    alert::save(&root()?, &settings).map_err(|e| e.to_string())
}

#[tauri::command]
fn alarm_ringing() -> bool {
    root().is_ok_and(|root| {
        matches!(
            send(&root, &Request::Alarm),
            Ok(Response::Alarm { ringing: true })
        )
    })
}

#[tauri::command]
fn silence_alarm() -> CmdResult<()> {
    send(&root()?, &Request::Silence)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn test_alert() -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(|| {
        spawn_daemon()?;
        send(&root()?, &Request::TestAlert)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// URL login web MEA Ecosystem. `next=` custom scheme `flow12://` yang
/// membuat browser mengembalikan user ke aplikasi ini setelah login
/// (lihat `docs/architecture.md` bagian "Auth MEA Ecosystem").
const LOGIN_URL: &str = "https://meaecosystem.com/auth/login/?next=flow12%3A%2F%2Fauth%2Fcallback";

/// Membuka halaman login MEA Ecosystem di browser default OS (BUKAN
/// webview di dalam aplikasi). Browser eksternal dipakai sengaja supaya
/// provider OAuth (Google, dst) tidak menolak login sebagai
/// "disallowed_useragent", dan supaya user melihat address bar asli
/// meaecosystem.com, bukan form login yang dirender aplikasi pihak ketiga.
#[tauri::command]
fn open_login(app: tauri::AppHandle) -> CmdResult<()> {
    app.opener()
        .open_url(LOGIN_URL, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Dipanggil saat OS membawa URL `flow12://auth/callback?code=...` ke
/// aplikasi ini (baik dari instance baru yang langsung dibuka OS, maupun
/// lewat callback `single_instance` kalau Flow12 sudah berjalan — lihat
/// `setup()` di bawah untuk penanganan kasus start-up pertama).
fn handle_deep_link(app: &tauri::AppHandle, url: &tauri::Url) {
    if url.scheme() != "flow12" {
        return;
    }
    let code = url
        .query_pairs()
        .find(|(k, _)| k == "code")
        .map(|(_, v)| v.into_owned());

    let Some(code) = code else {
        eprintln!("[deep-link] flow12:// dibuka tanpa parameter code, diabaikan");
        return;
    };

    tray::show_window(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let result = root().and_then(|r| {
            send(&r, &Request::AuthCallback { code })
                .map_err(|e| e.to_string())
        });
        let payload = match result {
            Ok(Response::Ok) => Ok(()),
            Ok(Response::Error { message }) => Err(message),
            Ok(_) => Err("balasan daemon tidak dikenal".into()),
            Err(e) => Err(e),
        };
        // UI (React) mendengarkan event ini untuk memperbarui status
        // login tanpa perlu polling auth_status terus-menerus.
        let _ = app.emit("flow12://login-result", payload);
    });
}

/// Dikirim ke React sebagai hasil `auth_status` -- status login dan data
/// tampilan (kalau sudah berhasil diambil) sekaligus dalam satu
/// panggilan, supaya React tidak perlu dua round-trip terpisah.
#[derive(serde::Serialize)]
struct AuthStatusPayload {
    logged_in: bool,
    profile: Option<flow12d::auth::Profile>,
}

#[tauri::command]
fn auth_status() -> CmdResult<AuthStatusPayload> {
    match send(&root()?, &Request::AuthStatus) {
        Ok(Response::AuthStatus { logged_in, profile }) => {
            Ok(AuthStatusPayload { logged_in, profile })
        }
        Ok(Response::Error { message }) => Err(message),
        Ok(_) => Err("balasan daemon tidak dikenal".into()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
fn auth_logout() -> CmdResult<()> {
    match send(&root()?, &Request::AuthLogout) {
        Ok(Response::Ok) => Ok(()),
        Ok(Response::Error { message }) => Err(message),
        Ok(_) => Err("balasan daemon tidak dikenal".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// File penanda: ada berarti ikon tray dimatikan.
fn set_flag(name: &str, enabled: bool) -> CmdResult<()> {
    let path = root()?.join(name);
    let result = if enabled {
        std::fs::create_dir_all(root()?).and_then(|()| std::fs::write(&path, ""))
    } else if path.exists() {
        std::fs::remove_file(&path)
    } else {
        Ok(())
    };
    result.map_err(|e| e.to_string())
}

#[tauri::command]
fn get_show_tray() -> bool {
    !root().is_ok_and(|root| root.join("tray-mati").exists())
}

#[tauri::command]
fn set_show_tray(app: tauri::AppHandle, enabled: bool) -> CmdResult<()> {
    set_flag("tray-mati", !enabled)?;
    tray::set_visible(&app, enabled);
    Ok(())
}

/// File penanda: ada berarti tombol tutup hanya menyembunyikan jendela.
fn tray_flag() -> CmdResult<PathBuf> {
    Ok(root()?.join("tetap-di-tray"))
}

#[tauri::command]
fn get_close_to_tray() -> bool {
    tray_flag().is_ok_and(|path| path.exists())
}

#[tauri::command]
fn set_close_to_tray(enabled: bool) -> CmdResult<()> {
    set_flag("tetap-di-tray", enabled)
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--daemon") {
        let result = root().and_then(|root| daemon::serve(&root).map_err(|e| e.to_string()));
        std::process::exit(i32::from(result.is_err()));
    }

    if std::env::args().nth(1).as_deref() == Some("--mcp") {
        let result = root().and_then(|root| {
            mcp::serve(&root, std::io::stdin().lock(), std::io::stdout().lock())
                .map_err(|e| e.to_string())
        });
        std::process::exit(i32::from(result.is_err()));
    }

    // Dijalankan saat login: daemon dan ikon tray saja, jendela disembunyikan.
    let tray_only = std::env::args().nth(1).as_deref() == Some("--tray");

    // Ikon tray dimatikan: saat login cukup daemon, aplikasi tidak perlu hidup.
    if tray_only && !get_show_tray() {
        std::process::exit(i32::from(spawn_daemon().is_err()));
    }

    tauri::Builder::default()
        // Harus paling awal: membuka aplikasi lagi cukup memunculkan yang sudah ada.
        // Fitur "deep-link" di Cargo.toml membuat plugin ini otomatis
        // meneruskan argumen instance kedua ke plugin deep-link (yang
        // lalu memicu on_open_url di setup() di bawah) SEBELUM callback
        // ini jalan -- jadi callback ini cukup tetap fokus ke tugas
        // aslinya: memunculkan jendela yang sudah ada.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_window(app)
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Pending::default())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--tray"]),
        ))
        .setup(move |app| {
            // Windows & Linux (dev build, belum lewat installer
            // .deb/.AppImage/.msi): tidak otomatis terdaftar sebagai
            // handler flow12:// ke OS -- register_all() mendaftarkannya
            // saat ini juga. macOS mendaftar lewat Info.plist otomatis
            // (tidak perlu, dan plugin tidak menyediakan fungsi ini di
            // sana).
            #[cfg(any(windows, target_os = "linux"))]
            {
                if let Err(e) = app.deep_link().register_all() {
                    eprintln!("gagal mendaftarkan flow12:// sebagai URL handler: {e}");
                }
            }

            // macOS & kasus app baru dibuka pertama kali lewat
            // flow12://... (bukan lewat single-instance callback).
            app.deep_link().on_open_url({
                let app_handle = app.handle().clone();
                move |event| {
                    // OpenUrlEvent::urls(self) -> Vec<Url> (owned), jadi
                    // `url` di sini adalah Url langsung, bukan referensi.
                    for url in event.urls() {
                        handle_deep_link(&app_handle, &url);
                    }
                }
            });

            let _ = spawn_daemon();
            // Tanpa tray aplikasi tetap bisa dipakai.
            let tray = tray::setup(app.handle());
            if let Err(e) = &tray {
                eprintln!("ikon tray tidak bisa dibuat: {e}");
            }
            // Jendela dibuat tersembunyi supaya tidak berkedip saat login.
            if !tray_only || tray.is_err() {
                tray::show_window(app.handle());
            }
            // Tulis ulang entri login lama yang hanya menjalankan daemon.
            let autolaunch = app.autolaunch();
            if autolaunch.is_enabled().unwrap_or(false) {
                if let Err(e) = autolaunch.enable() {
                    eprintln!("gagal memperbarui autostart: {e}");
                }
            }
            Ok(())
        })
        .on_window_event(move |window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if get_show_tray() && (tray_only || get_close_to_tray()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            update::update_check,
            update::update_download,
            update::update_install,
            approvals_list,
            approval_decide,
            browser_state,
            browser_plan,
            browser_install,
            browser_profile,
            browser_view,
            browser_input,
            list_workflows,
            new_workflow,
            save_workflow,
            delete_workflow,
            export_workflow,
            import_workflow,
            check_cron,
            history,
            live_events,
            term_create,
            term_list,
            term_read,
            term_write,
            term_resize,
            term_kill,
            mcp_servers_list,
            mcp_servers_import,
            mcp_server_update,
            mcp_server_remove,
            mcp_server_test,
            mcp_server_login,
            screen_ai_get,
            screen_ai_set,
            term_ai_get,
            term_ai_set,
            daemon_running,
            list_variables,
            set_variable,
            delete_variable,
            autostart_enabled,
            set_autostart,
            mcp_config,
            remote_status,
            remote_set_enabled,
            remote_set_port,
            remote_set_host,
            remote_set_workflow,
            remote_token,
            remote_new_token,
            remote_set_tunnel,
            remote_restart_tunnel,
            remote_set_mode,
            remote_set_provider,
            remote_set_tunnel_token,
            remote_set_named_tunnel,
            cloudflared_status,
            cloudflared_plan,
            cloudflared_install,
            cloudflared_remove,
            tailscale_status,
            tailscale_login,
            tailscale_grant_operator,
            open_tailscale_url,
            open_app_password_page,
            start_daemon,
            stop_daemon,
            run_workflow,
            shadow_run,
            resume_plan,
            resume_workflow,
            debug_start,
            debug_next,
            debug_stop,
            shadow_mode,
            get_alerts,
            set_alerts,
            alarm_ringing,
            silence_alarm,
            test_alert,
            get_show_tray,
            set_show_tray,
            get_close_to_tray,
            set_close_to_tray,
            open_login,
            auth_status,
            auth_logout,
        ])
        .run(tauri::generate_context!())
        .expect("gagal menjalankan Flow12");
}
